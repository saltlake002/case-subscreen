//! Native zero-injection Windows ETW FPS & 1% Low telemetry engine.
//!
//! Subscribes exclusively to lightweight present providers:
//! - `Microsoft-Windows-DXGI` (`Present_Start` ID 42, `PresentMultiplaneOverlay_Start` ID 55)
//! - `Microsoft-Windows-D3D9` (`Present_Start` ID 1)
//!
//! Architecture designed for 300~1000+ FPS competitive games (e.g. Naraka: Bladepoint on 9850X3D):
//! - Kernel session uses 64KB buffers (min 4, max 16 = 1 MB capacity) with `FlushTimer = 1s`,
//!   so even at 500 FPS the consumer thread wakes only ~1-2 times/sec with zero dropped events.
//! - Tracks per-SwapChain timestamps inside a fixed 2048-frame ring buffer (zero heap allocs in
//!   the hot callback), covering 3~4+ full seconds even at 500+ FPS.
//! - Computes true frame-by-frame average FPS (1s window) and PresentMon/CapFrameX-grade 1% Low
//!   (average of slowest 1% frame times over up to 2s / 2048 frames).
//! - Requires Administrator privileges (which the agent already holds for PawnIO); degrades
//!   gracefully to `available = false` when non-elevated so `RtssReader` acts as fallback.

use std::mem;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
    CONTROLTRACE_HANDLE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
    PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
    WNODE_FLAG_TRACED_GUID,
};
use windows_sys::Win32::System::Performance::{
    QueryPerformanceCounter, QueryPerformanceFrequency,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const SESSION_NAME: &str = "CaseSubscreenEtwFps";

// Microsoft-Windows-DXGI: {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}
const GUID_DXGI: GUID = GUID {
    data1: 0xCA11_C036,
    data2: 0x0102,
    data3: 0x4A2D,
    data4: [0xA6, 0xAD, 0xF0, 0x3C, 0xFE, 0xD5, 0xD3, 0xC9],
};

// Microsoft-Windows-D3D9: {783ACA0A-790E-4D7F-8451-AA850511C6B9}
const GUID_D3D9: GUID = GUID {
    data1: 0x783A_CA0A,
    data2: 0x790E,
    data3: 0x4D7F,
    data4: [0x84, 0x51, 0xAA, 0x85, 0x05, 0x11, 0xC6, 0xB9],
};

const TRACE_LEVEL_INFORMATION: u8 = 4;

// High-FPS capacity: 2048 frames covers ~4.1 seconds at 500 FPS and ~2.0 seconds at 1000 FPS.
const RING_CAP: usize = 2048;
const MAX_SWAPCHAINS: usize = 8;

/// Global active foreground PID allowed for ETW tracking (0 = none / ignored desktop process).
static ALLOWED_FG_PID: AtomicU32 = AtomicU32::new(0);
static SELF_PID: AtomicU32 = AtomicU32::new(0);
static QPC_FREQ: AtomicU64 = AtomicU64::new(10_000_000);
static ETW_RUNNING: AtomicBool = AtomicBool::new(false);

struct SwapChainRing {
    pid: u32,
    swapchain: u64,
    last_qpc: i64,
    write_idx: usize,
    len: usize,
    /// `(qpc_timestamp, frame_time_ms)`
    samples: [(i64, f32); RING_CAP],
}

impl SwapChainRing {
    fn new() -> Self {
        Self {
            pid: 0,
            swapchain: 0,
            last_qpc: 0,
            write_idx: 0,
            len: 0,
            samples: [(0, 0.0); RING_CAP],
        }
    }

    fn reset(&mut self, pid: u32, swapchain: u64, qpc: i64) {
        self.pid = pid;
        self.swapchain = swapchain;
        self.last_qpc = qpc;
        self.write_idx = 0;
        self.len = 0;
    }

    #[inline]
    fn push(&mut self, qpc: i64, dt_ms: f32) {
        self.samples[self.write_idx] = (qpc, dt_ms);
        self.write_idx = (self.write_idx + 1) % RING_CAP;
        if self.len < RING_CAP {
            self.len += 1;
        }
    }
}

struct EtwTracker {
    chains: Vec<SwapChainRing>,
    active_pid: u32,
    total_events: u64,
}

impl EtwTracker {
    fn new() -> Self {
        let mut chains = Vec::with_capacity(MAX_SWAPCHAINS);
        for _ in 0..MAX_SWAPCHAINS {
            chains.push(SwapChainRing::new());
        }
        Self {
            chains,
            active_pid: 0,
            total_events: 0,
        }
    }

    #[inline]
    fn record_present(&mut self, pid: u32, swapchain: u64, qpc: i64) {
        self.total_events = self.total_events.wrapping_add(1);
        if self.active_pid != pid {
            self.active_pid = pid;
            for c in &mut self.chains {
                c.pid = 0;
                c.len = 0;
                c.last_qpc = 0;
            }
        }

        // Find existing swapchain slot, or pick an empty / oldest slot
        let mut slot_idx = None;
        let mut empty_idx = None;
        let mut oldest_idx = 0usize;
        let mut oldest_qpc = i64::MAX;

        for (i, c) in self.chains.iter().enumerate() {
            if c.pid == pid && c.swapchain == swapchain {
                slot_idx = Some(i);
                break;
            }
            if c.pid == 0 && empty_idx.is_none() {
                empty_idx = Some(i);
            }
            if c.last_qpc < oldest_qpc {
                oldest_qpc = c.last_qpc;
                oldest_idx = i;
            }
        }

        let idx = match slot_idx {
            Some(i) => i,
            None => {
                let target = empty_idx.unwrap_or(oldest_idx);
                self.chains[target].reset(pid, swapchain, qpc);
                return;
            }
        };

        let c = &mut self.chains[idx];
        let dqpc = qpc.saturating_sub(c.last_qpc);
        c.last_qpc = qpc;
        if dqpc <= 0 {
            return;
        }
        let freq = QPC_FREQ.load(Ordering::Relaxed).max(1) as f64;
        let dt_ms = (dqpc as f64 * 1000.0 / freq) as f32;
        // Accept valid frame intervals from 0.25 ms (4000 FPS) to 500 ms (2 FPS)
        if (0.25..=500.0).contains(&dt_ms) {
            c.push(qpc, dt_ms);
        }
    }
}

static TRACKER: OnceLock<Arc<Mutex<EtwTracker>>> = OnceLock::new();

fn global_tracker() -> &'static Arc<Mutex<EtwTracker>> {
    TRACKER.get_or_init(|| Arc::new(Mutex::new(EtwTracker::new())))
}

#[inline]
fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn etw_event_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    let rec = &*record;
    let hdr = &rec.EventHeader;
    let pid = hdr.ProcessId;
    if pid == 0 || pid == SELF_PID.load(Ordering::Relaxed) {
        return;
    }

    // Ultra-fast foreground PID gate (~5ns reject for all non-foreground processes)
    let allowed = ALLOWED_FG_PID.load(Ordering::Relaxed);
    if allowed == 0 || pid != allowed {
        return;
    }

    let id = hdr.EventDescriptor.Id;
    let is_dxgi = guid_eq(&hdr.ProviderId, &GUID_DXGI);
    let is_present = if is_dxgi {
        // 42 = Present_Start, 55 = PresentMultiplaneOverlay_Start
        if id == 42 {
            // Skip DXGI_PRESENT_TEST (Flags bit 0 at offset +8 on x64)
            if !rec.UserData.is_null() && rec.UserDataLength >= 12 {
                let flags = ptr::read_unaligned((rec.UserData as *const u8).add(8) as *const u32);
                if (flags & 1) != 0 {
                    return;
                }
            }
            true
        } else {
            id == 55
        }
    } else if guid_eq(&hdr.ProviderId, &GUID_D3D9) {
        // 1 = Present_Start
        id == 1
    } else {
        false
    };
    if !is_present {
        return;
    }

    // Both DXGI (42/55) and D3D9 (1) start their payload with the SwapChain pointer (8 bytes on x64)
    let swapchain = if !rec.UserData.is_null() && rec.UserDataLength >= 8 {
        ptr::read_unaligned(rec.UserData as *const u64)
    } else {
        0
    };
    let qpc = hdr.TimeStamp;

    if let Ok(mut trk) = global_tracker().lock() {
        trk.record_present(pid, swapchain, qpc);
    }
}

/// Allocated buffer holding `EVENT_TRACE_PROPERTIES` + trailing UTF-16 session name.
struct SessionPropsBuf {
    raw: Vec<u8>,
}

impl SessionPropsBuf {
    fn new(name_w: &[u16]) -> Self {
        let props_size = mem::size_of::<EVENT_TRACE_PROPERTIES>();
        let name_bytes = name_w.len() * 2;
        let total = props_size + name_bytes + 64;
        let mut raw = vec![0u8; total];
        unsafe {
            let p = raw.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
            (*p).Wnode.BufferSize = total as u32;
            (*p).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            // 1 = QPC high-resolution clock
            (*p).Wnode.ClientContext = 1;
            (*p).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
            // High-FPS sizing: 64KB x up to 16 buffers = 1 MB -> handles 1000+ FPS with zero drops
            (*p).BufferSize = 64;
            (*p).MinimumBuffers = 4;
            (*p).MaximumBuffers = 16;
            // Batch flush every 1s -> consumer thread wakes only ~1-2x/sec even at 500 FPS
            (*p).FlushTimer = 1;
            (*p).LoggerNameOffset = props_size as u32;
            let dst = raw.as_mut_ptr().add(props_size) as *mut u16;
            ptr::copy_nonoverlapping(name_w.as_ptr(), dst, name_w.len());
        }
        Self { raw }
    }

    fn as_mut_ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.raw.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn stop_named_session(name_w: &[u16]) {
    let mut props = SessionPropsBuf::new(name_w);
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            name_w.as_ptr(),
            props.as_mut_ptr(),
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

/// Checks if a process basename is a known desktop shell / browser / chat / IDE app
/// whose occasional 60Hz video/UI repaints should NOT trigger the game FPS readout.
fn is_ignored_desktop_process(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 || len == 0 {
            return false;
        }
        let slice = &buf[..(len as usize).min(buf.len())];
        // Find last '\' or '/'
        let start = slice
            .iter()
            .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
            .map(|i| i + 1)
            .unwrap_or(0);
        let name = String::from_utf16_lossy(&slice[start..]).to_ascii_lowercase();
        matches!(
            name.as_str(),
            "explorer.exe"
                | "dwm.exe"
                | "shellexperiencehost.exe"
                | "startmenuexperiencehost.exe"
                | "searchhost.exe"
                | "searchapp.exe"
                | "applicationframehost.exe"
                | "textinputhost.exe"
                | "lockapp.exe"
                | "taskmgr.exe"
                | "systemsettings.exe"
                | "chrome.exe"
                | "msedge.exe"
                | "firefox.exe"
                | "brave.exe"
                | "opera.exe"
                | "vivaldi.exe"
                | "code.exe"
                | "cursor.exe"
                | "devenv.exe"
                | "windowsterminal.exe"
                | "powershell.exe"
                | "pwsh.exe"
                | "cmd.exe"
                | "wechat.exe"
                | "weixin.exe"
                | "qq.exe"
                | "tim.exe"
                | "discord.exe"
                | "telegram.exe"
                | "slack.exe"
                | "feishu.exe"
                | "lark.exe"
                | "dingtalk.exe"
                | "flclash.exe"
                | "clash-verge.exe"
                | "steamwebhelper.exe"
                | "epicwebhelper.exe"
                | "obs64.exe"
                | "case-subscreen-agent.exe"
        )
    }
}

pub struct EtwFpsMonitor {
    pub available: bool,
    session_handle: u64,
    trace_handle: u64,
    worker: Option<JoinHandle<()>>,
    cached_fg_pid: u32,
    cached_fg_allowed: bool,
}

impl EtwFpsMonitor {
    pub fn new() -> Self {
        unsafe {
            SELF_PID.store(GetCurrentProcessId(), Ordering::Relaxed);
            let mut freq: i64 = 0;
            if QueryPerformanceFrequency(&mut freq) != 0 && freq > 0 {
                QPC_FREQ.store(freq as u64, Ordering::Relaxed);
            }
        }
        let _ = global_tracker();

        let name_w = to_wide_null(SESSION_NAME);
        // Clean up any stale session from an earlier crashed/killed instance
        stop_named_session(&name_w);

        let mut props = SessionPropsBuf::new(&name_w);
        let mut session_handle = CONTROLTRACE_HANDLE { Value: 0 };
        let status = unsafe {
            StartTraceW(
                &mut session_handle,
                name_w.as_ptr(),
                props.as_mut_ptr(),
            )
        };
        if status != ERROR_SUCCESS && status != ERROR_ALREADY_EXISTS {
            return Self {
                available: false,
                session_handle: 0,
                trace_handle: 0,
                worker: None,
                cached_fg_pid: 0,
                cached_fg_allowed: false,
            };
        }

        // Enable ONLY DXGI and D3D9 providers (zero DxgKrnl scheduler spam)
        let st_dxgi = unsafe {
            EnableTraceEx2(
                session_handle,
                &GUID_DXGI,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_INFORMATION,
                0,
                0,
                0,
                ptr::null(),
            )
        };
        let _st_d3d9 = unsafe {
            EnableTraceEx2(
                session_handle,
                &GUID_D3D9,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_INFORMATION,
                0,
                0,
                0,
                ptr::null(),
            )
        };

        if st_dxgi != ERROR_SUCCESS {
            stop_named_session(&name_w);
            return Self {
                available: false,
                session_handle: 0,
                trace_handle: 0,
                worker: None,
                cached_fg_pid: 0,
                cached_fg_allowed: false,
            };
        }

        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { mem::zeroed() };
        // Need a persistent UTF-16 buffer for OpenTraceW
        let mut open_name_w = name_w.clone();
        logfile.LoggerName = open_name_w.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(etw_event_callback);

        let trace_handle = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle.Value == INVALID_HANDLE_VALUE as u64 || trace_handle.Value == u64::MAX {
            stop_named_session(&name_w);
            return Self {
                available: false,
                session_handle: 0,
                trace_handle: 0,
                worker: None,
                cached_fg_pid: 0,
                cached_fg_allowed: false,
            };
        }

        ETW_RUNNING.store(true, Ordering::Release);
        let th_val = trace_handle.Value;
        let worker = thread::Builder::new()
            .name("etw-fps".into())
            .spawn(move || {
                let mut h = PROCESSTRACE_HANDLE { Value: th_val };
                unsafe {
                    let _ = ProcessTrace(&mut h, 1, ptr::null(), ptr::null());
                }
                ETW_RUNNING.store(false, Ordering::Release);
            })
            .ok();

        Self {
            available: worker.is_some(),
            session_handle: session_handle.Value,
            trace_handle: th_val,
            worker,
            cached_fg_pid: 0,
            cached_fg_allowed: false,
        }
    }

    /// Updates the foreground PID gate (only queries process name when foreground PID changes).
    pub fn refresh_foreground_pid(&mut self) {
        if !self.available {
            return;
        }
        let fg_pid = unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                0
            } else {
                let mut pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                pid
            }
        };
        if fg_pid != self.cached_fg_pid {
            self.cached_fg_pid = fg_pid;
            self.cached_fg_allowed = fg_pid != 0
                && fg_pid != SELF_PID.load(Ordering::Relaxed)
                && !is_ignored_desktop_process(fg_pid);
            ALLOWED_FG_PID.store(
                if self.cached_fg_allowed { fg_pid } else { 0 },
                Ordering::Relaxed,
            );
        }
    }

    /// Reads exact frame-by-frame average FPS (1.0s window) and 1% Low (slowest 1% mean over up to 2.0s / 2048 frames).
    /// Zero heap allocations.
    pub fn sample_fps(&mut self) -> (f32, f32) {
        if !self.available {
            return (0.0, 0.0);
        }
        self.refresh_foreground_pid();
        let allowed = ALLOWED_FG_PID.load(Ordering::Relaxed);
        if allowed == 0 {
            return (0.0, 0.0);
        }

        let mut now_qpc: i64 = 0;
        unsafe {
            QueryPerformanceCounter(&mut now_qpc);
        }
        let freq = QPC_FREQ.load(Ordering::Relaxed).max(1) as i64;
        // Allow up to 2.2s staleness because ETW FlushTimer is 1s
        let stale_cutoff = now_qpc.saturating_sub(freq * 2 + freq / 2);

        let Ok(trk) = global_tracker().lock() else {
            return (0.0, 0.0);
        };
        if trk.active_pid != allowed {
            return (0.0, 0.0);
        }

        // Pick the main rendering SwapChain (most recent frames within window) to prevent multi-SwapChain double counting
        let mut best_idx: Option<usize> = None;
        let mut best_recent_count: usize = 0;

        for (i, c) in trk.chains.iter().enumerate() {
            if c.pid != allowed || c.len < 6 || c.last_qpc < stale_cutoff {
                continue;
            }
            let recent_1s_cutoff = c.last_qpc.saturating_sub(freq);
            let mut cnt = 0usize;
            for k in 0..c.len {
                let idx = (c.write_idx + RING_CAP - 1 - k) % RING_CAP;
                if c.samples[idx].0 >= recent_1s_cutoff {
                    cnt += 1;
                } else {
                    break;
                }
            }
            if cnt > best_recent_count {
                best_recent_count = cnt;
                best_idx = Some(i);
            }
        }

        let Some(idx) = best_idx else {
            return (0.0, 0.0);
        };
        let c = &trk.chains[idx];
        let latest_qpc = c.last_qpc;
        let win_1s_cutoff = latest_qpc.saturating_sub(freq);
        let win_2s_cutoff = latest_qpc.saturating_sub(freq * 2);

        // Collect 1s window for crisp average FPS + 2s (up to 2048 frames) for true 1% Low
        let mut dt_buf = [0.0f32; RING_CAP];
        let mut n_2s = 0usize;
        let mut sum_1s_ms: f64 = 0.0;
        let mut n_1s = 0usize;

        for k in 0..c.len {
            let pos = (c.write_idx + RING_CAP - 1 - k) % RING_CAP;
            let (ts, dt_ms) = c.samples[pos];
            if ts < win_2s_cutoff {
                break;
            }
            dt_buf[n_2s] = dt_ms;
            n_2s += 1;
            if ts >= win_1s_cutoff {
                sum_1s_ms += dt_ms as f64;
                n_1s += 1;
            }
        }
        drop(trk);

        if n_1s < 6 || sum_1s_ms <= 10.0 {
            return (0.0, 0.0);
        }

        let avg_fps = ((n_1s as f64) * 1000.0 / sum_1s_ms) as f32;
        if !(10.0..=2000.0).contains(&avg_fps) {
            return (0.0, 0.0);
        }

        // True 1% Low (PresentMon / CapFrameX standard): average of the slowest 1% of frame times
        let slice = &mut dt_buf[..n_2s];
        slice.sort_unstable_by(|a, b| a.total_cmp(b));
        let slow_k = (n_2s / 100).max(1);
        let slow_sum: f64 = slice[n_2s - slow_k..].iter().map(|&v| v as f64).sum();
        let slow_mean_ms = (slow_sum / slow_k as f64).max(0.25);
        let low_1p = (1000.0 / slow_mean_ms as f32).min(avg_fps);

        (avg_fps, low_1p)
    }

    pub fn stop(&mut self) {
        if !self.available {
            return;
        }
        self.available = false;
        let name_w = to_wide_null(SESSION_NAME);
        if self.session_handle != 0 {
            let mut props = SessionPropsBuf::new(&name_w);
            unsafe {
                let _ = ControlTraceW(
                    CONTROLTRACE_HANDLE {
                        Value: self.session_handle,
                    },
                    name_w.as_ptr(),
                    props.as_mut_ptr(),
                    EVENT_TRACE_CONTROL_STOP,
                );
            }
            self.session_handle = 0;
        } else {
            stop_named_session(&name_w);
        }
        if self.trace_handle != 0 {
            unsafe {
                let _ = CloseTrace(PROCESSTRACE_HANDLE {
                    Value: self.trace_handle,
                });
            }
            self.trace_handle = 0;
        }
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for EtwFpsMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}
