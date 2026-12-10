use std::collections::VecDeque;
use std::mem::size_of;
use std::ptr;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
    MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const MAX_FPS_SAMPLES: usize = 120;
const RTSS_SIG: u32 = 0x5254_5353; // 'RTSS' multi-char DWORD (little-endian bytes "SSTR")

// Static UTF-16 "RTSSSharedMemoryV2\0" — zero heap allocation per poll
const RTSS_NAME_UTF16: [u16; 19] = [
    b'R' as u16, b'T' as u16, b'S' as u16, b'S' as u16, b'S' as u16, b'h' as u16, b'a' as u16,
    b'r' as u16, b'e' as u16, b'd' as u16, b'M' as u16, b'e' as u16, b'm' as u16, b'o' as u16,
    b'r' as u16, b'y' as u16, b'V' as u16, b'2' as u16, 0,
];

pub struct RtssReader {
    window: VecDeque<f32>,
    last_pid: u32,
    last_entry_idx: Option<usize>,
    last_full_scan: Instant,
    handle: HANDLE,
    view: *const u8,
    region_size: usize,
    next_open_attempt: Option<Instant>,
}

unsafe impl Send for RtssReader {}

impl Drop for RtssReader {
    fn drop(&mut self) {
        self.disconnect();
    }
}

impl RtssReader {
    pub fn new() -> Self {
        Self {
            window: VecDeque::with_capacity(MAX_FPS_SAMPLES),
            last_pid: 0,
            last_entry_idx: None,
            last_full_scan: Instant::now() - Duration::from_secs(5),
            handle: ptr::null_mut(),
            view: ptr::null(),
            region_size: 0,
            next_open_attempt: None,
        }
    }

    fn disconnect(&mut self) {
        unsafe {
            if !self.view.is_null() {
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.view as *mut _,
                });
                self.view = ptr::null();
            }
            if !self.handle.is_null() {
                CloseHandle(self.handle);
                self.handle = ptr::null_mut();
            }
        }
        self.region_size = 0;
    }

    fn ensure_connected(&mut self) -> bool {
        if !self.view.is_null() && self.region_size >= 20 {
            return true;
        }
        if let Some(next_at) = self.next_open_attempt {
            if Instant::now() < next_at {
                return false;
            }
        }
        // Back off 1s between retries when RTSS is not running
        self.next_open_attempt = Some(Instant::now() + Duration::from_secs(1));

        let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, RTSS_NAME_UTF16.as_ptr()) };
        if handle.is_null() {
            return false;
        }
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
        if view.Value.is_null() {
            unsafe { CloseHandle(handle) };
            return false;
        }
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let q = unsafe { VirtualQuery(view.Value, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>()) };
        let region_size = if q > 0 { mbi.RegionSize } else { 0 };
        if region_size < 20 {
            unsafe {
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.Value });
                CloseHandle(handle);
            }
            return false;
        }

        self.handle = handle;
        self.view = view.Value as *const u8;
        self.region_size = region_size;
        self.next_open_attempt = None;
        true
    }

    /// Reads current foreground 3D app FPS & 1% Low directly from a persistent `RTSSSharedMemoryV2` mapping.
    /// Zero kernel syscalls per 10Hz tick while connected; 1Hz backoff when RTSS is closed.
    pub fn poll(&mut self) -> (f32, f32) {
        if !self.ensure_connected() {
            self.window.clear();
            self.last_pid = 0;
            return (0.0, 0.0);
        }

        let sig = unsafe { read_u32(self.view) };
        if sig != RTSS_SIG {
            self.disconnect();
            self.next_open_attempt = Some(Instant::now() + Duration::from_secs(1));
            self.window.clear();
            self.last_pid = 0;
            return (0.0, 0.0);
        }

        self.parse_view(self.view, self.region_size)
    }

    fn parse_view(&mut self, base: *const u8, region_size: usize) -> (f32, f32) {
        unsafe {
            let entry_size = read_u32(base.add(8)) as usize;
            let arr_offset = read_u32(base.add(12)) as usize;
            let arr_size = read_u32(base.add(16)) as usize;

            // RTSS_SHARED_MEMORY_APP_ENTRY:
            //   0: dwProcessID (4), 4: szName (260), 264: dwFlags (4),
            //   268: dwTime0 (4), 272: dwTime1 (4), 276: dwFrames (4), 280: dwFrameTime (4)
            if entry_size < 284 || arr_size == 0 || arr_size > 256 {
                return (0.0, 0.0);
            }
            let Some(total_end) = arr_size
                .checked_mul(entry_size)
                .and_then(|bytes| arr_offset.checked_add(bytes))
            else {
                return (0.0, 0.0);
            };
            if total_end > region_size {
                return (0.0, 0.0);
            }

            let fg_hwnd = GetForegroundWindow();
            let mut fg_pid: u32 = 0;
            if !fg_hwnd.is_null() {
                GetWindowThreadProcessId(fg_hwnd, &mut fg_pid);
            }

            let now_tick = GetTickCount();
            let mut best_fps: f32 = 0.0;
            let mut best_inst_fps: f32 = 0.0;
            let mut best_priority: u8 = 0; // 2 = foreground match, 1 = active 3D game
            let mut best_age: u32 = u32::MAX;
            let mut best_pid: u32 = 0;
            let mut best_slot: Option<usize> = None;

            let inspect_slot = |i: usize| -> Option<(u8, u32, f32, f32, u32)> {
                let entry = base.add(arr_offset + i * entry_size);
                let pid = read_u32(entry);
                if pid == 0 {
                    return None;
                }
                let t0 = read_u32(entry.add(268));
                let t1 = read_u32(entry.add(272));
                let frames = read_u32(entry.add(276));
                let frame_time_us = read_u32(entry.add(280));

                let age = now_tick.wrapping_sub(t1);
                if t1 == 0 || age > 2500 {
                    return None;
                }

                let dt_ms = t1.wrapping_sub(t0);
                let avg_fps = if dt_ms > 0 && dt_ms < 60_000 && frames > 0 {
                    (frames as f32) * 1000.0 / (dt_ms as f32)
                } else {
                    0.0
                };
                let inst_fps = if frame_time_us >= 300 {
                    1_000_000.0 / (frame_time_us as f32)
                } else {
                    avg_fps
                };
                let fps = if avg_fps >= 1.0 { avg_fps } else { inst_fps };
                if !(1.0..=2000.0).contains(&fps) {
                    return None;
                }

                // Ignore low-FPS background desktop Electron/Flutter apps (e.g. 1~4 FPS tray apps)
                // unless they are actively rendering as a real 3D workload.
                let is_fg = fg_pid != 0 && pid == fg_pid;
                let looks_like_game = fps >= 12.0 && frames >= 6;
                if !is_fg && !looks_like_game {
                    return None;
                }
                if is_fg && fps < 6.0 && frames < 4 {
                    return None;
                }

                let prio: u8 = if is_fg { 2 } else { 1 };
                Some((prio, age, fps, inst_fps.clamp(1.0, 2000.0), pid))
            };

            // Fast path: peek the cached active game slot first to avoid scanning 256 x 12.4KB (~3.1 MB)
            // shared memory on every tick (prevents L3/V-Cache pollution during gaming).
            let mut fast_hit = false;
            if let Some(cached_i) = self.last_entry_idx {
                if cached_i < arr_size && self.last_full_scan.elapsed() < Duration::from_secs(1) {
                    if let Some((prio, age, fps, inst_fps, pid)) = inspect_slot(cached_i) {
                        if pid == self.last_pid && (prio == 2 || fg_pid == 0 || fg_pid == pid) {
                            best_priority = prio;
                            best_age = age;
                            best_fps = fps;
                            best_inst_fps = inst_fps;
                            best_pid = pid;
                            best_slot = Some(cached_i);
                            fast_hit = true;
                        }
                    }
                }
            }

            if !fast_hit {
                self.last_full_scan = Instant::now();
                for i in 0..arr_size {
                    if let Some((prio, age, fps, inst_fps, pid)) = inspect_slot(i) {
                        if prio > best_priority || (prio == best_priority && age <= best_age) {
                            best_priority = prio;
                            best_age = age;
                            best_fps = fps;
                            best_inst_fps = inst_fps;
                            best_pid = pid;
                            best_slot = Some(i);
                        }
                    }
                }
            }
            self.last_entry_idx = best_slot;

            if best_fps > 0.5 {
                if best_pid != self.last_pid {
                    self.window.clear();
                    self.last_pid = best_pid;
                }
                if self.window.len() >= MAX_FPS_SAMPLES {
                    self.window.pop_front();
                }
                self.window.push_back(best_inst_fps);

                // Zero-allocation stack sort for 1% Low
                let mut sorted = [0.0f32; MAX_FPS_SAMPLES];
                let n = self.window.len().min(MAX_FPS_SAMPLES);
                for (dst, &src) in sorted.iter_mut().zip(self.window.iter()) {
                    *dst = src;
                }
                let slice = &mut sorted[..n];
                slice.sort_unstable_by(|a, b| a.total_cmp(b));
                let idx = ((n as f32) * 0.01).floor() as usize;
                let low_1p = slice[idx.min(n - 1)].min(best_fps);
                (best_fps, low_1p)
            } else {
                self.window.clear();
                self.last_pid = 0;
                self.last_entry_idx = None;
                (0.0, 0.0)
            }
        }
    }
}

#[inline]
unsafe fn read_u32(p: *const u8) -> u32 {
    ptr::read_unaligned(p as *const u32)
}
