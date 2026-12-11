use std::path::{Path, PathBuf};
use std::os::windows::ffi::OsStrExt;
use std::{ffi::OsStr, ptr};
use windows_sys::Win32::Foundation::{CloseHandle,HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation,TokenLinkedToken,TOKEN_LINKED_TOKEN,TOKEN_QUERY};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

pub fn powershell() -> Result<PathBuf,String> {
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(),buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() { return Err("System32 路径不可用".into()) }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])).join(r"WindowsPowerShell\v1.0\powershell.exe"))
}
pub fn wide(s: &OsStr) -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() }

pub fn quote(arg: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '\\' { slashes += 1; continue }
        out.extend(std::iter::repeat_n('\\', if c == '"' {slashes*2+1} else {slashes}));
        out.push(c); slashes = 0;
    }
    out.extend(std::iter::repeat_n('\\',slashes*2));
    out.push('"');
    out
}

pub(crate) struct Handle(pub(crate) HANDLE);
impl Drop for Handle { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }
fn error() -> String { std::io::Error::last_os_error().to_string() }

pub fn notice(message: &str) {
    let text = wide(OsStr::new(message));
    let title = wide(OsStr::new("CaseSubscreen"));
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(ptr::null_mut(),text.as_ptr(), title.as_ptr(),0x10); }
}

/// Always run editable maintenance scripts at interactive user integrity.
pub fn maintenance(body: &str, directory: &Path) -> Result<(),String> {
    let ps = powershell()?;
    let body = format!("$ErrorActionPreference='Stop'; {body}");
    let exe = wide(ps.as_os_str());
    let cwd = wide(directory.as_os_str());
    let mut args = wide(OsStr::new(&format!("{} -STA -NoProfile -ExecutionPolicy Bypass -Command {}",quote(&ps.to_string_lossy()),quote(&body))));
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of_val(&si) as u32;
    unsafe {
        let ok = if crate::sys_info::is_elevated() {
            let mut raw = ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw)==0 { return Err(error()) }
            let token = Handle(raw);
            let mut linked: TOKEN_LINKED_TOKEN = std::mem::zeroed();
            let mut size = 0;
            if GetTokenInformation(token.0,TokenLinkedToken,(&mut linked as *mut TOKEN_LINKED_TOKEN).cast(),std::mem::size_of_val(&linked) as u32,&mut size)==0 {
                let cause=std::io::Error::last_os_error();
                if cause.raw_os_error()==Some(windows_sys::Win32::Foundation::ERROR_NO_SUCH_LOGON_SESSION as i32) {
                    return Err("当前管理员会话没有关联的普通用户令牌。请在普通用户会话中运行 Agent 后再执行维护。".into())
                }
                return Err(format!("无法获取维护所需的普通用户令牌：{cause}"))
            }
            let limited = Handle(linked.LinkedToken);
            CreateProcessWithTokenW(limited.0,0,exe.as_ptr(),args.as_mut_ptr(),CREATE_NEW_CONSOLE,ptr::null(),cwd.as_ptr(),&si,&mut pi)
        } else {
            CreateProcessW(exe.as_ptr(),args.as_mut_ptr(),ptr::null(),ptr::null(),0,CREATE_NEW_CONSOLE,ptr::null(),cwd.as_ptr(),&si,&mut pi)
        };
        if ok==0 { return Err(error()) }
        let child=Handle(pi.hProcess); let _thread=Handle(pi.hThread);
        WaitForSingleObject(child.0,INFINITE);
        let mut code=0;
        if GetExitCodeProcess(child.0,&mut code)==0 { return Err(error()) }
        if code!=0 { return Err(format!("设备操作退出码 {code}")) }
    }
    Ok(())
}

fn handoff_name(pid:u32) -> Vec<u16> { wide(OsStr::new(&format!(r"Local\CaseSubscreenHandoff-{pid}"))) }
pub fn handoff_event() -> Result<Handle,String> {
    let event=unsafe {CreateEventW(ptr::null(),1,0,handoff_name(std::process::id()).as_ptr())};
    if event.is_null() {Err(error())} else {Ok(Handle(event))}
}
pub fn wait_for_parent(pid:u32) -> bool {
    unsafe {
        let proc=Handle(OpenProcess(PROCESS_SYNCHRONIZE,0,pid));
        if proc.0.is_null() { return false }
        let event=Handle(OpenEventW(EVENT_MODIFY_STATE,0,handoff_name(pid).as_ptr()));
        if event.0.is_null() || SetEvent(event.0)==0 { return false }
        WaitForSingleObject(proc.0,30000)==0
    }
}
