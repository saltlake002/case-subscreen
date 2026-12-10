use std::arch::x86_64::__cpuid;
use std::ffi::c_void;
use std::ptr;
use std::time::Instant;
use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentThread, ReleaseMutex, SetThreadAffinityMask, WaitForSingleObject,
};

const AMDFAMILY17_BIN: &[u8] = include_bytes!("../assets/AMDFamily17.bin");

const SMN_THM_TCON_CUR_TMP: u64 = 0x0005_9800;
const TEMP_RANGE_SEL_MASK: u32 = 0x0008_0000;
const TEMP_TJ_SEL_MASK: u32 = 0x0003_0000;

const MSR_MPERF_RO: u64 = 0xC000_00E7;
const MSR_APERF_RO: u64 = 0xC000_00E8;
const MSR_PSTATE_0: u64 = 0xC001_0064;
const MSR_HARDWARE_PSTATE_STATUS: u64 = 0xC001_0293;
const MSR_PWR_UNIT: u64 = 0xC001_0299;
const MSR_PKG_ENERGY_STAT: u64 = 0xC001_029B;

type FnPawnioVersion = unsafe extern "system" fn(*mut u32) -> i32;
type FnPawnioOpen = unsafe extern "system" fn(*mut HANDLE) -> i32;
type FnPawnioLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type FnPawnioExecute = unsafe extern "system" fn(
    HANDLE,
    *const i8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
type FnPawnioClose = unsafe extern "system" fn(HANDLE) -> i32;

struct CoreSample {
    affinity_mask: usize,
    prev_mperf: u64,
    prev_aperf: u64,
    initialized: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuHardwareSample {
    pub temp_c: f32,
    pub power_w: f32,
    pub clock_mhz: f32,
}

pub struct AmdPawnIoReader {
    dll: HMODULE,
    handle: HANDLE,
    pci_mutex: HANDLE,
    fn_execute: Option<FnPawnioExecute>,
    fn_close: Option<FnPawnioClose>,
    family: u32,
    tctl_offset: f32,
    energy_unit_j: f64,
    p0_mhz: f64,
    prev_energy: u32,
    prev_energy_time: Option<Instant>,
    last_temp_c: f32,
    last_power_w: f32,
    last_clock_mhz: f32,
    cores: Vec<CoreSample>,
    pub status: String,
    pub cpu_brand: String,
    pub active: bool,
}

unsafe impl Send for AmdPawnIoReader {}

impl AmdPawnIoReader {
    pub fn new() -> Self {
        let mut reader = Self {
            dll: ptr::null_mut(),
            handle: ptr::null_mut(),
            pci_mutex: ptr::null_mut(),
            fn_execute: None,
            fn_close: None,
            family: 0,
            tctl_offset: 0.0,
            energy_unit_j: 0.0,
            p0_mhz: read_registry_base_mhz(),
            prev_energy: 0,
            prev_energy_time: None,
            last_temp_c: 0.0,
            last_power_w: 0.0,
            last_clock_mhz: 0.0,
            cores: Vec::new(),
            status: String::new(),
            cpu_brand: String::new(),
            active: false,
        };
        reader.init();
        reader
    }

    fn init(&mut self) {
        let (is_amd, family, brand) = detect_cpu_cpuid();
        self.family = family;
        self.cpu_brand = brand.clone();
        if !is_amd || !(0x17..=0x1A).contains(&family) {
            self.status = format!("非 AMD Zen CPU (Family 0x{:X})", family);
            return;
        }
        self.tctl_offset = detect_tctl_offset(&brand);

        let dll = load_pawnio_dll();
        if dll.is_null() {
            self.status = "未找到 PawnIOLib.dll".to_string();
            return;
        }
        self.dll = dll;

        unsafe {
            let fn_version: Option<FnPawnioVersion> = get_proc(dll, b"pawnio_version\0");
            let fn_open: Option<FnPawnioOpen> = get_proc(dll, b"pawnio_open\0");
            let fn_load: Option<FnPawnioLoad> = get_proc(dll, b"pawnio_load\0");
            let fn_execute: Option<FnPawnioExecute> = get_proc(dll, b"pawnio_execute\0");
            let fn_close: Option<FnPawnioClose> = get_proc(dll, b"pawnio_close\0");

            let (Some(open), Some(load), Some(execute), Some(close)) =
                (fn_open, fn_load, fn_execute, fn_close)
            else {
                self.status = "PawnIOLib.dll 缺少导出函数".to_string();
                return;
            };

            let mut ver: u32 = 0;
            if let Some(vfn) = fn_version {
                let _ = vfn(&mut ver);
            }

            let mut h: HANDLE = ptr::null_mut();
            let hr_open = open(&mut h);
            if hr_open < 0 || h.is_null() {
                if hr_open == -2147024891i32 {
                    // 0x80070005 E_ACCESSDENIED
                    self.status = "PawnIO 需要管理员权限".to_string();
                } else {
                    self.status = format!("PawnIO 打开失败 (0x{:08X})", hr_open as u32);
                }
                return;
            }

            let hr_load = load(h, AMDFAMILY17_BIN.as_ptr(), AMDFAMILY17_BIN.len());
            if hr_load < 0 {
                let _ = close(h);
                self.status = format!("AMDFamily17 模块加载失败 (0x{:08X})", hr_load as u32);
                return;
            }

            self.handle = h;
            self.fn_execute = Some(execute);
            self.fn_close = Some(close);

            // Cooperative PCI config mutex shared with HWiNFO64 / LHM / CPU-Z
            let mtx_name: Vec<u16> = "Global\\Access_PCI\0".encode_utf16().collect();
            self.pci_mutex = CreateMutexW(ptr::null(), 0, mtx_name.as_ptr());

            // Read RAPL energy unit
            if let Some(pwr_unit) = self.read_msr(MSR_PWR_UNIT) {
                let esu = ((pwr_unit >> 8) & 0x1F) as i32;
                self.energy_unit_j = 0.5_f64.powi(esu);
            }

            // Read P0 base frequency from MSR_PSTATE_0
            if let Some(p0) = self.read_msr(MSR_PSTATE_0) {
                let mhz = decode_pstate_mhz(self.family, p0);
                if mhz > 500.0 && mhz < 7000.0 {
                    self.p0_mhz = mhz;
                }
            }

            // Build physical core list (step by 2 when SMT is active; cap at 64 threads)
            let mut si: SYSTEM_INFO = std::mem::zeroed();
            GetSystemInfo(&mut si);
            let n_logical = (si.dwNumberOfProcessors as usize).clamp(1, 64);
            let step = if n_logical >= 4 && n_logical % 2 == 0 { 2 } else { 1 };
            for cpu_idx in (0..n_logical).step_by(step) {
                self.cores.push(CoreSample {
                    affinity_mask: 1usize << cpu_idx,
                    prev_mperf: 0,
                    prev_aperf: 0,
                    initialized: false,
                });
            }

            // Prime energy and clock counters
            if let Some(e) = self.read_msr(MSR_PKG_ENERGY_STAT) {
                self.prev_energy = (e & 0xFFFF_FFFF) as u32;
                self.prev_energy_time = Some(Instant::now());
            }
            let _ = self.read_clock_mhz();

            self.active = true;
            let gen_name = match self.family {
                0x1A => "Zen 5",
                0x19 => "Zen 3/4",
                0x17 => "Zen 1/2",
                _ => "Zen",
            };
            self.status = format!(
                "PawnIO v{}.{}.{} ({}, P0 {:.0}MHz)",
                (ver >> 16) & 0xFF,
                (ver >> 8) & 0xFF,
                ver & 0xFF,
                gen_name,
                self.p0_mhz
            );
        }
    }

    fn read_msr(&self, msr: u64) -> Option<u64> {
        let execute = self.fn_execute?;
        let input = [msr];
        let mut output = [0u64];
        let mut ret_size: usize = 0;
        let hr = unsafe {
            execute(
                self.handle,
                b"ioctl_read_msr\0".as_ptr() as *const i8,
                input.as_ptr(),
                1,
                output.as_mut_ptr(),
                1,
                &mut ret_size,
            )
        };
        if hr >= 0 && ret_size >= 1 {
            Some(output[0])
        } else {
            None
        }
    }

    fn read_smn(&self, addr: u64) -> Option<u32> {
        let execute = self.fn_execute?;
        let locked = if !self.pci_mutex.is_null() {
            // WAIT_OBJECT_0 (0x0) and WAIT_ABANDONED (0x80) both grant mutex ownership.
            // If WAIT_TIMEOUT occurs, skip this tick rather than racing PCI config registers.
            let rc = unsafe { WaitForSingleObject(self.pci_mutex, 25) };
            if rc == 0 || rc == 0x0000_0080 {
                true
            } else {
                return None;
            }
        } else {
            false
        };

        let input = [addr];
        let mut output = [0u64];
        let mut ret_size: usize = 0;
        let hr = unsafe {
            execute(
                self.handle,
                b"ioctl_read_smn\0".as_ptr() as *const i8,
                input.as_ptr(),
                1,
                output.as_mut_ptr(),
                1,
                &mut ret_size,
            )
        };

        if locked {
            unsafe { ReleaseMutex(self.pci_mutex) };
        }

        if hr >= 0 && ret_size >= 1 {
            Some((output[0] & 0xFFFF_FFFF) as u32)
        } else {
            None
        }
    }

    fn read_temp_c(&mut self) -> f32 {
        let Some(raw) = self.read_smn(SMN_THM_TCON_CUR_TMP) else {
            return self.last_temp_c;
        };
        let range_offset = (raw & TEMP_RANGE_SEL_MASK) != 0
            || (raw & TEMP_TJ_SEL_MASK) == TEMP_TJ_SEL_MASK;
        let mut temp = ((raw >> 21) as f32) * 0.125;
        if range_offset {
            temp -= 49.0;
        }
        temp += self.tctl_offset;
        let clamped = temp.clamp(0.0, 140.0);
        if clamped > 1.0 {
            self.last_temp_c = clamped;
        }
        self.last_temp_c
    }

    fn read_power_w(&mut self) -> f32 {
        if self.energy_unit_j <= 0.0 {
            return 0.0;
        }
        let now = Instant::now();
        let Some(raw) = self.read_msr(MSR_PKG_ENERGY_STAT) else {
            return self.last_power_w;
        };
        let cur = (raw & 0xFFFF_FFFF) as u32;
        if let Some(prev_t) = self.prev_energy_time {
            let dt = now.duration_since(prev_t).as_secs_f64();
            if dt > 10.0 {
                // System likely resumed from S3/Modern Standby: re-seed energy baseline to avoid wrap spike.
                self.prev_energy = cur;
                self.prev_energy_time = Some(now);
            } else if dt >= 0.05 {
                let delta = cur.wrapping_sub(self.prev_energy) as f64;
                let watts = (delta * self.energy_unit_j) / dt;
                if watts.is_finite() && (0.0..=500.0).contains(&watts) {
                    self.last_power_w = watts as f32;
                }
                self.prev_energy = cur;
                self.prev_energy_time = Some(now);
            }
        } else {
            self.prev_energy = cur;
            self.prev_energy_time = Some(now);
        }
        self.last_power_w
    }

    fn read_clock_mhz(&mut self) -> f32 {
        if !self.active || self.cores.is_empty() {
            return self.p0_mhz as f32;
        }

        let thread = unsafe { GetCurrentThread() };
        let mut weighted_sum = 0.0f64;
        let mut weight_total = 0.0f64;
        let mut fallback_sum = 0.0f64;
        let mut fallback_cnt = 0usize;

        let orig_mask = unsafe { SetThreadAffinityMask(thread, self.cores[0].affinity_mask) };

        for i in 0..self.cores.len() {
            let mask = self.cores[i].affinity_mask;
            unsafe {
                SetThreadAffinityMask(thread, mask);
            }
            let mperf = self.read_msr(MSR_MPERF_RO);
            let aperf = self.read_msr(MSR_APERF_RO);

            // Skip MSR_HARDWARE_PSTATE_STATUS once APERF/MPERF + P0 are active (-33% Ring-0 IOCTLs/s).
            let need_fallback = mperf.is_none() || aperf.is_none() || self.p0_mhz <= 500.0;
            let hw_mhz = if need_fallback {
                let m = self
                    .read_msr(MSR_HARDWARE_PSTATE_STATUS)
                    .map(|v| decode_pstate_mhz(self.family, v))
                    .unwrap_or(self.p0_mhz);
                if m > 400.0 && m < 7500.0 {
                    fallback_sum += m;
                    fallback_cnt += 1;
                }
                m
            } else {
                self.p0_mhz
            };

            if let (Some(mp), Some(ap)) = (mperf, aperf) {
                let core = &mut self.cores[i];
                if core.initialized && mp > core.prev_mperf && ap > core.prev_aperf {
                    let dm = mp - core.prev_mperf;
                    let da = ap - core.prev_aperf;
                    if dm > 0 && dm < 20_000_000_000 && da < 20_000_000_000 {
                        // On AMD Ryzen, MPERF counts at P0 base frequency and APERF counts at actual C0 frequency
                        // (including Precision Boost above P0).
                        let ratio = (da as f64) / (dm as f64);
                        let est = if self.p0_mhz > 500.0 {
                            self.p0_mhz * ratio
                        } else {
                            hw_mhz * ratio.min(1.0)
                        };
                        if (400.0..=7500.0).contains(&est) {
                            let w = dm as f64;
                            weighted_sum += est * w;
                            weight_total += w;
                        }
                    }
                }
                core.prev_mperf = mp;
                core.prev_aperf = ap;
                core.initialized = true;
            }
        }

        if orig_mask != 0 {
            unsafe {
                SetThreadAffinityMask(thread, orig_mask);
            }
        }

        let mhz = if weight_total > 0.0 {
            (weighted_sum / weight_total) as f32
        } else if fallback_cnt > 0 {
            (fallback_sum / fallback_cnt as f64) as f32
        } else {
            self.p0_mhz as f32
        };

        if mhz > 0.0 {
            self.last_clock_mhz = mhz;
        }
        self.last_clock_mhz
    }

    pub fn sample(&mut self) -> CpuHardwareSample {
        if !self.active {
            return CpuHardwareSample {
                temp_c: 0.0,
                power_w: 0.0,
                clock_mhz: self.p0_mhz as f32,
            };
        }
        CpuHardwareSample {
            temp_c: self.read_temp_c(),
            power_w: self.read_power_w(),
            clock_mhz: self.read_clock_mhz(),
        }
    }
}

impl Drop for AmdPawnIoReader {
    fn drop(&mut self) {
        unsafe {
            if let Some(close) = self.fn_close {
                if !self.handle.is_null() {
                    let _ = close(self.handle);
                }
            }
            if !self.pci_mutex.is_null() {
                CloseHandle(self.pci_mutex);
            }
            if !self.dll.is_null() {
                FreeLibrary(self.dll);
            }
        }
    }
}

fn decode_pstate_mhz(family: u32, msr: u64) -> f64 {
    if family == 0x1A {
        // Zen 5: CoreCOF = CpuFid[11:0] * 5 MHz
        ((msr & 0xFFF) as f64) * 5.0
    } else {
        // Zen 1..4: CoreCOF = (CpuFid[7:0] / CpuDfsId[13:8]) * 200 MHz
        let dfs = ((msr >> 8) & 0x3F) as f64;
        let fid = (msr & 0xFF) as f64;
        if dfs > 0.0 {
            (fid / dfs) * 200.0
        } else {
            0.0
        }
    }
}

fn detect_cpu_cpuid() -> (bool, u32, String) {
    let r0 = __cpuid(0);
    let mut vendor = [0u8; 12];
    vendor[0..4].copy_from_slice(&r0.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&r0.edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&r0.ecx.to_le_bytes());
    let is_amd = &vendor == b"AuthenticAMD";

    let r1 = __cpuid(1);
    let base_family = (r1.eax >> 8) & 0xF;
    let ext_family = (r1.eax >> 20) & 0xFF;
    let family = if base_family == 0xF {
        base_family + ext_family
    } else {
        base_family
    };

    let mut brand_bytes = [0u8; 48];
    let ext_max = __cpuid(0x8000_0000).eax;
    if ext_max >= 0x8000_0004 {
        for (idx, leaf) in [0x8000_0002u32, 0x8000_0003, 0x8000_0004].iter().enumerate() {
            let r = __cpuid(*leaf);
            let off = idx * 16;
            brand_bytes[off..off + 4].copy_from_slice(&r.eax.to_le_bytes());
            brand_bytes[off + 4..off + 8].copy_from_slice(&r.ebx.to_le_bytes());
            brand_bytes[off + 8..off + 12].copy_from_slice(&r.ecx.to_le_bytes());
            brand_bytes[off + 12..off + 16].copy_from_slice(&r.edx.to_le_bytes());
        }
    }
    let brand = String::from_utf8_lossy(&brand_bytes)
        .trim_end_matches('\0')
        .trim()
        .to_string();

    (is_amd, family, brand)
}

fn detect_tctl_offset(brand: &str) -> f32 {
    if brand.contains("1600X") || brand.contains("1700X") || brand.contains("1800X") {
        -20.0
    } else if brand.contains("Threadripper 19") || brand.contains("Threadripper 29") {
        -27.0
    } else if brand.contains("2700X") {
        -10.0
    } else {
        0.0
    }
}

fn load_pawnio_dll() -> HMODULE {
    let candidates = [
        r"C:\Program Files\PawnIO\PawnIOLib.dll",
        r"PawnIOLib.dll",
    ];
    for path in candidates {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let h = unsafe { LoadLibraryW(wide.as_ptr()) };
        if !h.is_null() {
            return h;
        }
    }
    ptr::null_mut()
}

unsafe fn get_proc<T: Copy>(dll: HMODULE, name: &[u8]) -> Option<T> {
    let p = GetProcAddress(dll, name.as_ptr());
    p.map(|f| std::mem::transmute_copy::<_, T>(&f))
}

fn read_registry_base_mhz() -> f64 {
    let subkey: Vec<u16> = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val_name: Vec<u16> = "~MHz\0".encode_utf16().collect();
    let mut key: HKEY = ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return 0.0;
        }
        let mut mhz: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            key,
            val_name.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            &mut mhz as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(key);
        if ok == 0 {
            mhz as f64
        } else {
            0.0
        }
    }
}

#[allow(dead_code)]
fn _assert_cvoid_used(_: *mut c_void) {}
