use crate::metrics::Metrics;
use std::ffi::c_void;
use std::ptr;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};

#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnNvmlInit = unsafe extern "C" fn() -> i32;
type FnNvmlShutdown = unsafe extern "C" fn() -> i32;
type FnNvmlGetHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type FnNvmlGetName = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
type FnNvmlGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type FnNvmlGetTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlGetClock = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlGetPower = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type FnNvmlGetMemory = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;

pub struct NvmlReader {
    dll: HMODULE,
    device: *mut c_void,
    fn_shutdown: Option<FnNvmlShutdown>,
    fn_util: Option<FnNvmlGetUtil>,
    fn_temp: Option<FnNvmlGetTemp>,
    fn_clock: Option<FnNvmlGetClock>,
    fn_power: Option<FnNvmlGetPower>,
    fn_mem: Option<FnNvmlGetMemory>,
    pub gpu_name: String,
    pub available: bool,
}

unsafe impl Send for NvmlReader {}

impl NvmlReader {
    pub fn new() -> Self {
        let mut r = Self {
            dll: ptr::null_mut(),
            device: ptr::null_mut(),
            fn_shutdown: None,
            fn_util: None,
            fn_temp: None,
            fn_clock: None,
            fn_power: None,
            fn_mem: None,
            gpu_name: String::new(),
            available: false,
        };
        r.init();
        r
    }

    fn init(&mut self) {
        let wide: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
        let mut dll = unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if dll.is_null() {
            if let Some(root) = crate::program_files() {
                use std::os::windows::ffi::OsStrExt;
                let path = root.join(r"NVIDIA Corporation\NVSMI\nvml.dll");
                let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
                dll = unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
            }
        }
        if dll.is_null() {
            return;
        }
        self.dll = dll;
        unsafe {
            let fn_init: Option<FnNvmlInit> = get_proc(dll, b"nvmlInit_v2\0")
                .or_else(|| get_proc(dll, b"nvmlInit\0"));
            let fn_shutdown: Option<FnNvmlShutdown> = get_proc(dll, b"nvmlShutdown\0");
            let fn_handle: Option<FnNvmlGetHandle> = get_proc(dll, b"nvmlDeviceGetHandleByIndex_v2\0")
                .or_else(|| get_proc(dll, b"nvmlDeviceGetHandleByIndex\0"));
            let fn_name: Option<FnNvmlGetName> = get_proc(dll, b"nvmlDeviceGetName\0");

            let (Some(init), Some(get_handle)) = (fn_init, fn_handle) else {
                return;
            };
            if init() != 0 {
                return;
            }
            self.fn_shutdown = fn_shutdown;

            type Count = unsafe extern "C" fn(*mut u32) -> i32;
            let count_fn: Option<Count> = get_proc(dll,b"nvmlDeviceGetCount_v2\0").or_else(||get_proc(dll,b"nvmlDeviceGetCount\0"));
            let memory: Option<FnNvmlGetMemory> = get_proc(dll,b"nvmlDeviceGetMemoryInfo\0");
            let mut count = 1;
            if let Some(f) = count_fn { if f(&mut count)!=0 { return } }
            self.fn_util = get_proc(dll, b"nvmlDeviceGetUtilizationRates\0");
            self.fn_temp = get_proc(dll, b"nvmlDeviceGetTemperature\0");
            self.fn_clock = get_proc(dll, b"nvmlDeviceGetClockInfo\0");
            self.fn_power = get_proc(dll, b"nvmlDeviceGetPowerUsage\0");
            self.fn_mem = get_proc(dll, b"nvmlDeviceGetMemoryInfo\0");
            self.available = true;
            let mut best = None;
            for index in 0..count {
                let mut device=ptr::null_mut();
                if get_handle(index,&mut device)!=0 || device.is_null() { continue }
                self.device = device;
                let mut probe = Metrics::missing();
                self.read(&mut probe);
                if !(probe.gpu_usage.is_finite() || probe.gpu_temp.is_finite() || probe.gpu_clock_mhz.is_finite()) {continue}
                let mut mem=NvmlMemory {total:0,free:0,used:0};
                let size = memory.filter(|f| f(device,&mut mem)==0).map_or(0,|_| mem.total);
                if best.is_none_or(|(bytes,_)| size>bytes) { best=Some((size,device)); }
            }
            let Some((_,dev))=best else {self.available=false;return};
            self.device = dev;

            if let Some(name_fn) = fn_name {
                let mut buf = [0u8; 96];
                if name_fn(dev, buf.as_mut_ptr(), buf.len() as u32) == 0 {
                    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                    self.gpu_name = String::from_utf8_lossy(&buf[..end]).trim().to_string();
                }
            }


        }
    }

    pub fn read(&self, m: &mut Metrics) {
        if !self.available {
            return;
        }
        unsafe {
            if let Some(f) = self.fn_util {
                let mut u = NvmlUtilization { gpu: 0, memory: 0 };
                if f(self.device, &mut u) == 0 {
                    m.gpu_usage = u.gpu as f32;
                }
            }
            if let Some(f) = self.fn_temp {
                let mut t = 0u32;
                if f(self.device, 0, &mut t) == 0 {
                    m.gpu_temp = t as f32;
                }
            }
            if let Some(f) = self.fn_clock {
                let mut clk = 0u32;
                if f(self.device, 0, &mut clk) == 0 {
                    m.gpu_clock_mhz = clk as f32;
                }
            }
            if let Some(f) = self.fn_power {
                let mut mw = 0u32;
                if f(self.device, &mut mw) == 0 {
                    m.gpu_power_w = (mw as f32) / 1000.0;
                }
            }
            if let Some(f) = self.fn_mem {
                let mut mem = NvmlMemory { total: 0, free: 0, used: 0 };
                if f(self.device, &mut mem) == 0 {
                    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
                    m.vram_used_gb = (mem.used as f64 / GIB) as f32;
                    m.vram_total_gb = (mem.total as f64 / GIB) as f32;
                }
            }
        }
    }
}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        unsafe {
            if let Some(shutdown) = self.fn_shutdown {
                let _ = shutdown();
            }
            if !self.dll.is_null() {
                FreeLibrary(self.dll);
            }
        }
    }
}

unsafe fn get_proc<T: Copy>(dll: HMODULE, name: &[u8]) -> Option<T> {
    let p = GetProcAddress(dll, name.as_ptr());
    p.map(|f| std::mem::transmute_copy::<_, T>(&f))
}
