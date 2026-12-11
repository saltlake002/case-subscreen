use std::mem::size_of;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetSystemTimes, OpenProcessToken,
};
use windows_sys::Win32::Foundation::CloseHandle;

#[inline]
fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub struct SysInfoReader {
    groups: Option<(isize,isize)>,
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    initialized: bool,
    multi_group: bool,
    retry_at: std::time::Instant,
}

impl SysInfoReader {
    pub fn new() -> Self {
        let mut s = Self {
            groups: group_counter(),
            multi_group: unsafe { windows_sys::Win32::System::Threading::GetActiveProcessorGroupCount() } > 1,
            retry_at: std::time::Instant::now()+std::time::Duration::from_secs(30),
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            initialized: false,
        };
        let _ = s.read_cpu_usage();
        s
    }

    pub fn read_cpu_usage(&mut self) -> f32 {
        if self.multi_group && self.groups.is_none() {
            if std::time::Instant::now() >= self.retry_at {
                self.groups = group_counter();
                self.retry_at = std::time::Instant::now()+std::time::Duration::from_secs(30);
            }
            if self.groups.is_none() {return f32::NAN}
        }
        if let Some((query, counter)) = self.groups {
            use windows_sys::Win32::System::Performance::*;
            let mut v: PDH_FMT_COUNTERVALUE = unsafe { std::mem::zeroed() };
            return unsafe {
                if PdhCollectQueryData(query)==0 && PdhGetFormattedCounterValue(counter,PDH_FMT_DOUBLE,std::ptr::null_mut(),&mut v)==0 && v.CStatus<=1 {
                    (v.Anonymous.doubleValue as f32).clamp(0.0,100.0)
                } else { f32::NAN }
            }
        }
        let mut idle = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut kernel = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut user = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };

        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if ok == 0 {
            return f32::NAN;
        }

        let i = ft_to_u64(idle);
        let k = ft_to_u64(kernel);
        let u = ft_to_u64(user);

        if !self.initialized {
            self.prev_idle = i;
            self.prev_kernel = k;
            self.prev_user = u;
            self.initialized = true;
            return f32::NAN;
        }

        let di = i.saturating_sub(self.prev_idle);
        let dk = k.saturating_sub(self.prev_kernel);
        let du = u.saturating_sub(self.prev_user);

        self.prev_idle = i;
        self.prev_kernel = k;
        self.prev_user = u;

        let total = dk.saturating_add(du);
        if total == 0 {
            return f32::NAN;
        }
        let busy = total.saturating_sub(di);
        ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }

    pub fn read_ram_gb(&self) -> (f32, f32) {
        let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut mem) } == 0 {
            return (f32::NAN, f32::NAN);
        }
        const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
        let total = mem.ullTotalPhys as f64 / GIB;
        let used = mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys) as f64 / GIB;
        (used as f32, total as f32)
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elev as *mut _ as *mut _,
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

fn group_counter() -> Option<(isize,isize)> {
    use windows_sys::Win32::System::{Performance::*,Threading::GetActiveProcessorGroupCount};
    if unsafe { GetActiveProcessorGroupCount() } <= 1 { return None }
    let mut query = 0;
    let mut counter = 0;
    let path:Vec<u16> = r"\Processor Information(_Total)\% Processor Time".encode_utf16().chain(Some(0)).collect();
    unsafe {
        if PdhOpenQueryW(std::ptr::null(),0,&mut query)!=0 { return None }
        if PdhAddEnglishCounterW(query,path.as_ptr(),0,&mut counter)!=0 { PdhCloseQuery(query); return None }
    }
    Some((query,counter))
}
impl Drop for SysInfoReader {
    fn drop(&mut self) {
        if let Some((q,_))=self.groups { unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(q); } }
    }
}
