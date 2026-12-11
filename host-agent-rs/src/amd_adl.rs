use crate::metrics::Metrics;
use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

// AMD ADL SDK (adl_defines.h) ADL_PMLOG_SENSORS
const SENS_CLK_GFX: usize = 1;
const SENS_TEMP_EDGE: usize = 8;
const SENS_ACT_GFX: usize = 19;
const SENS_ASIC_POWER: usize = 23;
const SENS_TEMP_HOTSPOT: usize = 27;
const SENS_BOARD_POWER: usize = 73;

#[repr(C)]
#[derive(Clone, Copy)]
struct AdapterInfo {
    i_size: i32,
    i_adapter_index: i32,
    str_udid: [u8; 256],
    i_bus_number: i32,
    i_device_number: i32,
    i_function_number: i32,
    i_vendor_id: i32,
    str_adapter_name: [u8; 256],
    str_display_name: [u8; 256],
    i_present: i32,
    i_exist: i32,
    str_driver_path: [u8; 256],
    str_driver_path_ext: [u8; 256],
    str_pnp_string: [u8; 256],
    i_os_display_index: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SingleSensorData {
    supported: i32,
    value: i32,
}

#[repr(C)]
struct PmLogDataOutput {
    size: i32,
    sensors: [SingleSensorData; 256],
}

#[repr(C)]
struct MemoryInfo2 {
    i_memory_size: i64,
    str_memory_type: [u8; 256],
    i_memory_bandwidth: i64,
    i_hyper_memory_size: i64,
    i_invisible_memory_size: i64,
    i_visible_memory_size: i64,
}

type AdlMallocCallback = unsafe extern "C" fn(i32) -> *mut c_void;
type FnMainControlCreate = unsafe extern "C" fn(AdlMallocCallback, i32, *mut *mut c_void) -> i32;
type FnMainControlDestroy = unsafe extern "C" fn(*mut c_void) -> i32;
type FnNumberOfAdaptersGet = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
type FnAdapterInfoGet = unsafe extern "C" fn(*mut c_void, *mut AdapterInfo, i32) -> i32;
type FnMemoryInfo2Get = unsafe extern "C" fn(*mut c_void, i32, *mut MemoryInfo2) -> i32;
type FnQueryPmLogDataGet = unsafe extern "C" fn(*mut c_void, i32, *mut PmLogDataOutput) -> i32;
type FnDedicatedVramUsageGet = unsafe extern "C" fn(*mut c_void, i32, *mut i32) -> i32;

static ADL_ALLOCS: Mutex<Vec<Box<[u8]>>> = Mutex::new(Vec::new());

unsafe extern "C" fn adl_malloc(size: i32) -> *mut c_void {
    let len = size.max(1) as usize;
    let mut buf = vec![0u8; len].into_boxed_slice();
    let ptr = buf.as_mut_ptr() as *mut c_void;
    let mut guard = ADL_ALLOCS.lock().unwrap_or_else(|e| e.into_inner());
    guard.push(buf);
    ptr
}

pub struct AmdAdlReader {
    dll: HMODULE,
    ctx: *mut c_void,
    adapter_idx: i32,
    vram_total_gb: f32,
    fn_destroy: Option<FnMainControlDestroy>,
    fn_pm_log: Option<FnQueryPmLogDataGet>,
    fn_vram_used: Option<FnDedicatedVramUsageGet>,
    pub gpu_name: String,
    pub discrete: bool,
    pub available: bool,
}

unsafe impl Send for AmdAdlReader {}

impl AmdAdlReader {
    pub fn new() -> Self {
        let mut r = Self {
            dll: ptr::null_mut(),
            ctx: ptr::null_mut(),
            adapter_idx: -1,
            vram_total_gb: 0.0,
            fn_destroy: None,
            fn_pm_log: None,
            fn_vram_used: None,
            gpu_name: String::new(),
            discrete: false,
            available: false,
        };
        r.init();
        r
    }

    fn init(&mut self) {
        let wide: Vec<u16> = "atiadlxx.dll\0".encode_utf16().collect();
        let dll = unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if dll.is_null() {
            return;
        }
        self.dll = dll;

        unsafe {
            let fn_create: Option<FnMainControlCreate> =
                get_proc(dll, b"ADL2_Main_Control_Create\0");
            let fn_destroy: Option<FnMainControlDestroy> =
                get_proc(dll, b"ADL2_Main_Control_Destroy\0");
            let fn_num: Option<FnNumberOfAdaptersGet> =
                get_proc(dll, b"ADL2_Adapter_NumberOfAdapters_Get\0");
            let fn_info: Option<FnAdapterInfoGet> =
                get_proc(dll, b"ADL2_Adapter_AdapterInfo_Get\0");
            let fn_mem2: Option<FnMemoryInfo2Get> =
                get_proc(dll, b"ADL2_Adapter_MemoryInfo2_Get\0");
            let fn_pm_log: Option<FnQueryPmLogDataGet> =
                get_proc(dll, b"ADL2_New_QueryPMLogData_Get\0");
            let fn_vram_used: Option<FnDedicatedVramUsageGet> =
                get_proc(dll, b"ADL2_Adapter_DedicatedVRAMUsage_Get\0");

            let (Some(create), Some(destroy), Some(get_num), Some(get_info), Some(get_mem2)) =
                (fn_create, fn_destroy, fn_num, fn_info, fn_mem2)
            else {
                return;
            };

            let mut ctx: *mut c_void = ptr::null_mut();
            if create(adl_malloc, 1, &mut ctx) != 0 || ctx.is_null() {
                return;
            }
            self.ctx = ctx;
            self.fn_destroy = Some(destroy);

            let mut num_adapters: i32 = 0;
            if get_num(ctx, &mut num_adapters) != 0 || num_adapters <= 0 {
                return;
            }

            let mut infos: Vec<AdapterInfo> = vec![std::mem::zeroed(); num_adapters as usize];
            let infos_bytes = (num_adapters as usize * size_of::<AdapterInfo>()) as i32;
            if get_info(ctx, infos.as_mut_ptr(), infos_bytes) != 0 {
                return;
            }

            // Pick discrete Radeon GPU with largest dedicated VRAM (skip duplicate displays & iGPU)
            type AsicFamily = unsafe extern "C" fn(*mut c_void, i32, *mut i32, *mut i32) -> i32;
            let family: Option<AsicFamily> = get_proc(dll,b"ADL2_Adapter_ASICFamilyType_Get\0");
            let mut best_idx: i32 = -1;
            let mut best_vram: f64 = -1.0;
            let mut best_name = String::new();
            let mut seen_bus = HashSet::new();

            for inf in &infos {
                if seen_bus.contains(&(inf.i_bus_number, inf.i_device_number, inf.i_function_number)) {
                    continue;
                }
                let mut mem: MemoryInfo2 = std::mem::zeroed();
                let mut vram_gb = 0.0;
                if get_mem2(ctx, inf.i_adapter_index, &mut mem) == 0 && mem.i_memory_size > 0 {
                    vram_gb = (mem.i_memory_size as f64) / (1024.0 * 1024.0 * 1024.0);
                }
                let (mut flags, mut valid) = (0,0);
                let discrete = family.is_some_and(|f| f(ctx,inf.i_adapter_index,&mut flags,&mut valid)==0 && flags & valid & 1 != 0);
                if vram_gb > 0.0 && fn_pm_log.is_some() && (discrete, vram_gb) > (self.discrete, best_vram) {
                    let mut pm: PmLogDataOutput = std::mem::zeroed();
                    pm.size = size_of::<PmLogDataOutput>() as i32;
                    if !fn_pm_log.is_some_and(|read| read(ctx,inf.i_adapter_index,&mut pm)==0 &&
                        [SENS_ACT_GFX,SENS_TEMP_EDGE,SENS_TEMP_HOTSPOT,SENS_CLK_GFX].iter().any(|&i| pm.sensors[i].supported!=0 && pm.sensors[i].value>=0)) { continue }
                    seen_bus.insert((inf.i_bus_number,inf.i_device_number,inf.i_function_number));
                    self.discrete = discrete;
                    best_vram = vram_gb;
                    best_idx = inf.i_adapter_index;
                    best_name = c_bytes_to_string(&inf.str_adapter_name);
                }
            }

            if best_idx < 0 {
                return;
            }

            self.adapter_idx = best_idx;
            self.vram_total_gb = best_vram as f32;
            self.gpu_name = best_name;
            self.fn_pm_log = fn_pm_log;
            self.fn_vram_used = fn_vram_used;
            self.available = true;
        }
    }

    pub fn read(&self, m: &mut Metrics) {
        if !self.available {
            return;
        }
        unsafe {
            if let Some(pm_fn) = self.fn_pm_log {
                let mut pm: PmLogDataOutput = std::mem::zeroed();
                pm.size = size_of::<PmLogDataOutput>() as i32;
                if pm_fn(self.ctx, self.adapter_idx, &mut pm) == 0 {
                    let s = &pm.sensors;
                    if s[SENS_ACT_GFX].supported != 0 {
                        m.gpu_usage = s[SENS_ACT_GFX].value as f32;
                    }
                    if s[SENS_TEMP_EDGE].supported != 0 {
                        m.gpu_temp = s[SENS_TEMP_EDGE].value as f32;
                    } else if s[SENS_TEMP_HOTSPOT].supported != 0 {
                        m.gpu_temp = s[SENS_TEMP_HOTSPOT].value as f32;
                    }
                    if s[SENS_CLK_GFX].supported != 0 {
                        m.gpu_clock_mhz = s[SENS_CLK_GFX].value as f32;
                    }
                    if s[SENS_BOARD_POWER].supported != 0 {
                        m.gpu_power_w = s[SENS_BOARD_POWER].value as f32;
                    } else if s[SENS_ASIC_POWER].supported != 0 {
                        m.gpu_power_w = s[SENS_ASIC_POWER].value as f32;
                    }
                }
            }

            if let Some(vram_fn) = self.fn_vram_used {
                let mut used_mb: i32 = 0;
                if vram_fn(self.ctx, self.adapter_idx, &mut used_mb) == 0 && used_mb >= 0 {
                    m.vram_used_gb = (used_mb as f32) / 1024.0;
                }
            }
            m.vram_total_gb = self.vram_total_gb;
        }
    }
}

impl Drop for AmdAdlReader {
    fn drop(&mut self) {
        unsafe {
            if let Some(destroy) = self.fn_destroy {
                if !self.ctx.is_null() {
                    let _ = destroy(self.ctx);
                }
            }
            let mut guard = ADL_ALLOCS.lock().unwrap_or_else(|e| e.into_inner());
            guard.clear();
            if !self.dll.is_null() {
                FreeLibrary(self.dll);
            }
        }
    }
}

fn c_bytes_to_string(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

unsafe fn get_proc<T: Copy>(dll: HMODULE, name: &[u8]) -> Option<T> {
    let p = GetProcAddress(dll, name.as_ptr());
    p.map(|f| std::mem::transmute_copy::<_, T>(&f))
}
