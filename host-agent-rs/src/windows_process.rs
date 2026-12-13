use std::path::{Path, PathBuf};
use std::os::windows::ffi::OsStrExt;
use std::{ffi::OsStr, ptr};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TokenLinkedToken, TokenPrimary,
    TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
    TOKEN_LINKED_TOKEN, TOKEN_QUERY,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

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

pub fn confirm(message: &str) -> bool {
    let text = wide(OsStr::new(message));
    let title = wide(OsStr::new("CaseSubscreen"));
    // MB_OKCANCEL (0x01) | MB_ICONQUESTION (0x20) | MB_SETFOREGROUND (0x10000); IDOK = 1
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            0x0001_0021,
        ) == 1
    }
}

/// FIPS 180-4 SHA-256 without external dependencies (keeps offline locked build zero-dep).
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let compress = |h: &mut [u32; 8], block: &[u8]| {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (dst, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *dst = dst.wrapping_add(v);
        }
    };
    let mut chunks = data.chunks_exact(64);
    for chunk in &mut chunks {
        compress(&mut h, chunk);
    }
    let rem = chunks.remainder();
    let mut tail = [0u8; 128];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    let total_len = if rem.len() < 56 { 64 } else { 128 };
    let bit_len = (data.len() as u64).wrapping_mul(8);
    tail[total_len - 8..total_len].copy_from_slice(&bit_len.to_be_bytes());
    compress(&mut h, &tail[..64]);
    if total_len == 128 {
        compress(&mut h, &tail[64..128]);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let digest = sha256_bytes(bytes);
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xF) as usize] as char);
    }
    out
}

pub fn sha256_file_hex(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(sha256_bytes_hex(&bytes))
}

pub fn encode_powershell_utf16_b64(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn maintenance_script(body: &str, directory: &Path) -> String {
    let dir = directory.to_string_lossy().replace('\'', "''");
    format!(
        "$ErrorActionPreference='Stop'; \
         Set-Location -LiteralPath '{dir}'; \
         try {{ {body} }} catch {{ \
             Write-Host ''; \
             Write-Host \"[ERROR] $($_.Exception.Message)\" -ForegroundColor Red; \
             Read-Host '发生错误，按回车键关闭窗口' | Out-Null; \
             exit 1 \
         }}"
    )
}

const PRIMARY_TOKEN_ACCESS: u32 = TOKEN_ASSIGN_PRIMARY
    | TOKEN_DUPLICATE
    | TOKEN_QUERY
    | TOKEN_ADJUST_DEFAULT
    | TOKEN_ADJUST_SESSIONID;

/// Acquires a Medium-IL primary token for launching interactive maintenance scripts from an
/// elevated agent without `SeTcbPrivilege`.
///
/// Prefers the desktop shell (`explorer.exe`) token duplicated to `TokenPrimary` (Microsoft's
/// recommended pattern), because `TokenLinkedToken` without `SeTcbPrivilege` returns an
/// identification-level impersonation token that `CreateProcessWithTokenW` rejects (often with
/// `ERROR_DIRECTORY` / `ERROR_ACCESS_DENIED`).
unsafe fn interactive_user_primary_token() -> Result<Handle, String> {
    let shell_hwnd = GetShellWindow();
    if !shell_hwnd.is_null() {
        let mut shell_pid: u32 = 0;
        GetWindowThreadProcessId(shell_hwnd, &mut shell_pid);
        if shell_pid != 0 {
            let proc_raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, shell_pid);
            if !proc_raw.is_null() {
                let shell_proc = Handle(proc_raw);
                let mut tok_raw = ptr::null_mut();
                if OpenProcessToken(shell_proc.0, TOKEN_DUPLICATE, &mut tok_raw) != 0 {
                    let shell_tok = Handle(tok_raw);
                    let mut primary = ptr::null_mut();
                    if DuplicateTokenEx(
                        shell_tok.0,
                        PRIMARY_TOKEN_ACCESS,
                        ptr::null(),
                        SecurityImpersonation,
                        TokenPrimary,
                        &mut primary,
                    ) != 0
                    {
                        return Ok(Handle(primary));
                    }
                }
            }
        }
    }

    let mut raw = ptr::null_mut();
    if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 {
        return Err(error());
    }
    let token = Handle(raw);
    let mut linked: TOKEN_LINKED_TOKEN = std::mem::zeroed();
    let mut size = 0;
    if GetTokenInformation(
        token.0,
        TokenLinkedToken,
        (&mut linked as *mut TOKEN_LINKED_TOKEN).cast(),
        std::mem::size_of_val(&linked) as u32,
        &mut size,
    ) == 0
    {
        let cause = std::io::Error::last_os_error();
        if cause.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_NO_SUCH_LOGON_SESSION as i32) {
            return Err("当前管理员会话没有关联的普通用户令牌。请在普通用户会话中运行 Agent 后再执行维护。".into());
        }
        return Err(format!("无法获取维护所需的普通用户令牌：{cause}"));
    }
    let limited = Handle(linked.LinkedToken);
    let mut primary = ptr::null_mut();
    if DuplicateTokenEx(
        limited.0,
        PRIMARY_TOKEN_ACCESS,
        ptr::null(),
        SecurityImpersonation,
        TokenPrimary,
        &mut primary,
    ) != 0
    {
        return Ok(Handle(primary));
    }
    Err("无法从桌面 Shell 获取普通用户主令牌（请确认资源管理器正在运行）。".into())
}

fn maintenance_cmdline(ps: &Path, script_path: &Path) -> String {
    format!(
        "{} -STA -NoProfile -ExecutionPolicy Bypass -File {}",
        quote(&ps.to_string_lossy()),
        quote(&script_path.to_string_lossy())
    )
}

struct TempScriptGuard(PathBuf);
impl Drop for TempScriptGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn write_temp_maintenance_script(script: &str) -> Result<TempScriptGuard, String> {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let base = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("CaseSubscreen"))
        .unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&base);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = base.join(format!("maint-{}-{seq}.ps1", std::process::id()));
    // UTF-8 BOM ensures Windows PowerShell 5.1 parses Chinese prompts/paths cleanly without mojibake.
    let mut bytes = Vec::with_capacity(3 + script.len());
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(script.as_bytes());
    std::fs::write(&path, bytes).map_err(|e| format!("写入临时维护脚本失败：{e}"))?;
    Ok(TempScriptGuard(path))
}

/// Always run editable maintenance scripts at interactive user integrity.
pub fn maintenance(body: &str, directory: &Path) -> Result<(), String> {
    if !directory.is_dir() {
        return Err(format!("维护工作目录不存在：{}", directory.display()));
    }
    let ps = powershell()?;
    let script = maintenance_script(body, directory);
    // CreateProcessWithTokenW enforces a 1024-char legacy limit on lpCommandLine (returns
    // E_INVALIDARG / 0x80070057 if exceeded). Using a short UTF-8 BOM -File keeps lpCommandLine
    // ~160 chars while supporting arbitrary script length and UTF-8 Chinese messages.
    let _guard = write_temp_maintenance_script(&script)?;
    let cmdline = maintenance_cmdline(&ps, &_guard.0);
    let exe = wide(ps.as_os_str());
    // Pass a universally accessible local System32 directory to CreateProcessWithTokenW so
    // `seclogon` never fails with ERROR_DIRECTORY (267); PowerShell immediately `Set-Location`s
    // into `directory` in the interactive user context.
    let safe_cwd = wide(ps.parent().unwrap_or(directory).as_os_str());
    let mut args = wide(OsStr::new(&cmdline));
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of_val(&si) as u32;
    unsafe {
        let ok = if crate::sys_info::is_elevated() {
            let primary = interactive_user_primary_token()?;
            let first = CreateProcessWithTokenW(
                primary.0,
                LOGON_WITH_PROFILE,
                exe.as_ptr(),
                args.as_mut_ptr(),
                CREATE_NEW_CONSOLE,
                ptr::null(),
                safe_cwd.as_ptr(),
                &si,
                &mut pi,
            );
            if first != 0 {
                first
            } else {
                let mut retry_args = wide(OsStr::new(&cmdline));
                CreateProcessWithTokenW(
                    primary.0,
                    0,
                    exe.as_ptr(),
                    retry_args.as_mut_ptr(),
                    CREATE_NEW_CONSOLE,
                    ptr::null(),
                    safe_cwd.as_ptr(),
                    &si,
                    &mut pi,
                )
            }
        } else {
            CreateProcessW(
                exe.as_ptr(),
                args.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                CREATE_NEW_CONSOLE,
                ptr::null(),
                safe_cwd.as_ptr(),
                &si,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err(error());
        }
        let child = Handle(pi.hProcess);
        let _thread = Handle(pi.hThread);
        WaitForSingleObject(child.0, INFINITE);
        let mut code = 0;
        if GetExitCodeProcess(child.0, &mut code) == 0 {
            return Err(error());
        }
        if code != 0 {
            return Err(format!("设备操作退出码 {code}"));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    fn hex(d: [u8; 32]) -> String {
        d.iter().map(|b| format!("{b:02X}")).collect()
    }
    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            hex(sha256_bytes(b"")),
            "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855"
        );
        assert_eq!(
            hex(sha256_bytes(b"abc")),
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        );
        assert_eq!(
            hex(sha256_bytes(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248D6A61D20638B8E5C026930C3E6039A33CE45964FF2167F6ECEDD419DB06C1"
        );
    }

    #[test]
    fn powershell_utf16_b64_matches_standard() {
        // "hi" -> UTF-16LE [0x68, 0x00, 0x69, 0x00] -> Base64 "aABpAA=="
        assert_eq!(encode_powershell_utf16_b64("hi"), "aABpAA==");
    }

    #[test]
    fn maintenance_script_escapes_single_quotes_and_sets_location() {
        let s = maintenance_script("Write-Host 'ok'", Path::new(r"D:\O'Brien\case-subscreen"));
        assert!(s.contains("Set-Location -LiteralPath 'D:\\O''Brien\\case-subscreen'"));
        assert!(s.contains("Write-Host 'ok'"));
        assert!(s.contains("exit 1"));
    }

    #[test]
    fn maintenance_cmdline_stays_well_under_create_process_with_token_limit() {
        let cmd = maintenance_cmdline(
            Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            Path::new(r"C:\Users\admin\AppData\Local\CaseSubscreen\maint-12345-1.ps1"),
        );
        assert!(cmd.len() < 256, "cmdline too long for CreateProcessWithTokenW: {}", cmd.len());
        assert!(cmd.contains(" -File "));
    }
}
