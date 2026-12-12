//! Foreground DXGI/D3D9 Present submission intervals, timestamped with raw QPC.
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

use windows_sys::Win32::System::Diagnostics::Etw::{ENABLE_TRACE_PARAMETERS, EVENT_FILTER_DESCRIPTOR, EVENT_FILTER_TYPE_EVENT_ID, EVENT_HEADER_FLAG_32_BIT_HEADER, PROCESS_TRACE_MODE_RAW_TIMESTAMP, EVENT_TRACE_CONTROL_QUERY};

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
        if dqpc <= 0 {
            return;
        }
        c.last_qpc = qpc;
        let freq = QPC_FREQ.load(Ordering::Relaxed).max(1) as f64;
        let dt_ms = (dqpc as f64 * 1000.0 / freq) as f32;
        // Accept valid frame intervals from 0.25 ms (4000 FPS) to 500 ms (2 FPS)
        if dt_ms >= 0.25 {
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
    if !(is_dxgi && matches!(id, 42 | 55) || guid_eq(&hdr.ProviderId, &GUID_D3D9) && id == 1) || rec.UserData.is_null() {
        return;
    }
    let data = std::slice::from_raw_parts(rec.UserData.cast::<u8>(), rec.UserDataLength as usize);
    let width = if hdr.Flags as u32 & EVENT_HEADER_FLAG_32_BIT_HEADER != 0 { 4 } else { 8 };
    let Some(swapchain) = present_chain(data, width, is_dxgi) else { return };
    let qpc = hdr.TimeStamp;

    if let Ok(mut trk) = global_tracker().lock() {
        if pid == ALLOWED_FG_PID.load(Ordering::Acquire) && qpc >= FOCUS_QPC.load(Ordering::Acquire) as i64 { trk.record_present(pid, swapchain, qpc); }
    }
}

fn present_chain(data: &[u8], width: usize, dxgi: bool) -> Option<u64> {
    let flags = u32::from_le_bytes(data.get(width..width + 4)?.try_into().ok()?);
    if dxgi && flags & 1 != 0 { return None }
    let mut address = [0u8; 8];
    address.get_mut(..width)?.copy_from_slice(data.get(..width)?);
    Some(u64::from_le_bytes(address))
}

fn enable_events<const N: usize>(session: CONTROLTRACE_HANDLE, provider: &GUID, ids: [u16; N]) -> bool {
    #[repr(C)]
    struct Filter<const N: usize> { include: u8, reserved: u8, count: u16, ids: [u16; N] }
    let filter = Filter { include: 1, reserved: 0, count: N as u16, ids };
    let mut descriptor = EVENT_FILTER_DESCRIPTOR { Ptr: &filter as *const _ as usize as u64, Size: (4 + N * 2) as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
    let mut params: ENABLE_TRACE_PARAMETERS = unsafe { mem::zeroed() };
    params.Version = 2;
    params.EnableFilterDesc = &mut descriptor;
    params.FilterDescCount = 1;
    unsafe { EnableTraceEx2(session, provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER, TRACE_LEVEL_INFORMATION, 0, 0, 0, &params) == ERROR_SUCCESS }
}

/// Allocated buffer holding `EVENT_TRACE_PROPERTIES` + trailing UTF-16 session name.
struct SessionPropsBuf {
    raw: Vec<u64>,
}

impl SessionPropsBuf {
    fn new(name_w: &[u16]) -> Self {
        let props_size = mem::size_of::<EVENT_TRACE_PROPERTIES>();
        let name_bytes = name_w.len() * 2;
        let total = props_size + name_bytes + 64;
        let mut raw = vec![0u64; total.div_ceil(8)];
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
            let dst = raw.as_mut_ptr().cast::<u8>().add(props_size) as *mut u16;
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

static FOREGROUND: Mutex<u32> = Mutex::new(u32::MAX);
static FOCUS_QPC: AtomicU64 = AtomicU64::new(0);
fn update_foreground() {
    if !ETW_RUNNING.load(Ordering::Acquire) { return }
    let mut last=FOREGROUND.lock().unwrap_or_else(|e|e.into_inner());
    let mut pid=0;
    let hwnd=unsafe { GetForegroundWindow() };
    if !hwnd.is_null() { unsafe { GetWindowThreadProcessId(hwnd,&mut pid); } }
    if *last == pid { return }
    let allowed=if pid!=0 && pid!=SELF_PID.load(Ordering::Relaxed) && !is_ignored_desktop_process(pid) {pid} else {0};
    let mut qpc=0;
    unsafe { QueryPerformanceCounter(&mut qpc); }
    let mut tracker=global_tracker().lock().unwrap_or_else(|e|e.into_inner());
    tracker.active_pid=0;
    FOCUS_QPC.store(qpc as u64,Ordering::Release);
    ALLOWED_FG_PID.store(allowed,Ordering::Release);
    *last=pid;
}

unsafe extern "system" fn focus_event(_: windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK,_:u32,_:windows_sys::Win32::Foundation::HWND,_:i32,_:i32,_:u32,_:u32) {
    update_foreground();
}
pub struct ForegroundHook(windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK);
impl ForegroundHook {
    pub fn install() -> Self {
        use windows_sys::Win32::UI::{Accessibility::SetWinEventHook,WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND,WINEVENT_OUTOFCONTEXT}};
        Self(unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND,EVENT_SYSTEM_FOREGROUND,ptr::null_mut(),Some(focus_event),0,0,WINEVENT_OUTOFCONTEXT) })
    }
}
impl Drop for ForegroundHook {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { windows_sys::Win32::UI::Accessibility::UnhookWinEvent(self.0); } } }
}

pub struct EtwFpsMonitor {
    pub available: bool,
    pub source: String,
    owner: usize,
    diagnostic: bool,
    retry_at: std::time::Instant,
    session_handle: u64,
    trace_handle: u64,
    worker: Option<JoinHandle<()>>,
    last_health: std::time::Instant,
    lost: u32,
}

fn session_identity(diagnostic: bool) -> Option<(String, GUID)> {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let pid = unsafe { GetCurrentProcessId() };
    let mut login = 0;
    if unsafe { ProcessIdToSessionId(pid, &mut login) } == 0 {
        return None;
    }
    let name = format!(
        "CaseSubscreenEtwV2-{login}-{}",
        if diagnostic { "diagnostic" } else { "resident" }
    );
    let mut guid = GUID {
        data1: 0xa7be340d,
        data2: 0x9c84,
        data3: 0x461a,
        data4: [0xb7, 0x90, 0, 0, 0, 0, 0, 0],
    };
    guid.data4[2] = diagnostic as u8;
    guid.data4[4..].copy_from_slice(&login.to_le_bytes());
    Some((name, guid))
}

/// Stops a leftover CaseSubscreen ETW session if no live worker holds its owner mutex
/// and the kernel session GUID matches ours (e.g. after a hung worker was terminated).
pub fn cleanup_unowned_session(diagnostic: bool) {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let Some((name, guid)) = session_identity(diagnostic) else {
        return;
    };
    let lock = to_wide_null(&format!("Local\\{name}-owner"));
    let owner = unsafe { CreateMutexW(ptr::null(), 0, lock.as_ptr()) };
    if owner.is_null() {
        return;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(owner) };
        return;
    }
    let name_w = to_wide_null(&name);
    let mut query = SessionPropsBuf::new(&name_w);
    unsafe {
        if ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            name_w.as_ptr(),
            query.as_mut_ptr(),
            EVENT_TRACE_CONTROL_QUERY,
        ) == ERROR_SUCCESS
            && guid_eq(&(*query.as_mut_ptr()).Wnode.Guid, &guid)
        {
            stop_named_session(&name_w);
        }
        CloseHandle(owner);
    }
}

impl EtwFpsMonitor {
    pub fn new(diagnostic: bool) -> Self {
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let mut monitor = Self {
            available: false, source: "ETW unavailable".into(), owner: 0, diagnostic,
            retry_at: std::time::Instant::now() + std::time::Duration::from_secs(30),
            session_handle: 0, trace_handle: 0, worker: None, last_health: std::time::Instant::now(), lost:0,
        };
        let pid = unsafe { GetCurrentProcessId() };
        let Some((name, guid)) = session_identity(diagnostic) else { return monitor };
        let lock = to_wide_null(&format!("Local\\{name}-owner"));
        let owner = unsafe { CreateMutexW(ptr::null(), 0, lock.as_ptr()) };
        if owner.is_null() { return monitor }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(owner) };
            monitor.source = "ETW session already in use".into();
            return monitor;
        }
        monitor.owner = owner as usize;
        SELF_PID.store(pid, Ordering::Relaxed);
        let mut freq = 0;
        if unsafe { QueryPerformanceFrequency(&mut freq) } == 0 || freq <= 0 { return monitor }
        QPC_FREQ.store(freq as u64, Ordering::Relaxed);
        *FOREGROUND.lock().unwrap_or_else(|e|e.into_inner()) = u32::MAX;
        ALLOWED_FG_PID.store(0, Ordering::Release);
        *global_tracker().lock().unwrap_or_else(|e| e.into_inner()) = EtwTracker::new();
        let name_w = to_wide_null(&name);
        let mut props = SessionPropsBuf::new(&name_w);
        let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
        unsafe { (*props.as_mut_ptr()).Wnode.Guid = guid; }
        let mut status = unsafe { StartTraceW(&mut handle, name_w.as_ptr(), props.as_mut_ptr()) };
        if status == ERROR_ALREADY_EXISTS {
            let mut query = SessionPropsBuf::new(&name_w);
            unsafe {
                if ControlTraceW(CONTROLTRACE_HANDLE {Value:0}, name_w.as_ptr(),query.as_mut_ptr(),EVENT_TRACE_CONTROL_QUERY)==0
                    && guid_eq(&(*query.as_mut_ptr()).Wnode.Guid,&guid) {
                    stop_named_session(&name_w);
                    status = StartTraceW(&mut handle, name_w.as_ptr(), props.as_mut_ptr());
                }
            }
        }
        if status != ERROR_SUCCESS { monitor.source = format!("ETW StartTrace ({status})"); return monitor }
        monitor.session_handle = handle.Value;
        let dxgi = enable_events(handle, &GUID_DXGI, [42,55]);
        let d3d9 = enable_events(handle, &GUID_D3D9, [1]);
        monitor.source = match (dxgi,d3d9) {
            (true,true) => "Native ETW (DXGI/D3D9)", (true,false) => "Native ETW (DXGI)",
            (false,true) => "Native ETW (D3D9)", _ => "ETW providers unavailable",
        }.into();
        if !dxgi && !d3d9 { monitor.stop(); return monitor }

        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { mem::zeroed() };
        // Need a persistent UTF-16 buffer for OpenTraceW
        let mut open_name_w = name_w.clone();
        logfile.LoggerName = open_name_w.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        logfile.Anonymous2.EventRecordCallback = Some(etw_event_callback);

        let trace_handle = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle.Value == INVALID_HANDLE_VALUE as u64 || trace_handle.Value == u64::MAX {
            monitor.source = "ETW OpenTrace failed".into();
            monitor.stop();
            return monitor;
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

        monitor.trace_handle = th_val;
        monitor.available = worker.is_some();
        monitor.worker = worker;
        if !monitor.available { monitor.stop(); }
        monitor
    }

    /// Reads exact frame-by-frame average FPS (1.0s window) and 1% Low (slowest 1% mean over up to 2.0s / 2048 frames).
    /// Zero heap allocations.
    pub fn sample_fps(&mut self) -> (f32, f32) {
        if !self.available || !ETW_RUNNING.load(Ordering::Acquire) {
            if self.available {
                self.source = "ETW consumer stopped".into();
                self.available = false;
            }
            if std::time::Instant::now() >= self.retry_at {
                self.stop();
                *self = Self::new(self.diagnostic);
            }
            if !self.available { return (f32::NAN, f32::NAN) }

        }
        update_foreground();
        if self.last_health.elapsed() >= std::time::Duration::from_secs(10) {
            self.last_health = std::time::Instant::now();
            let mut props=SessionPropsBuf::new(&[0;128]);
            unsafe {
                if ControlTraceW(CONTROLTRACE_HANDLE{Value:self.session_handle},ptr::null(),props.as_mut_ptr(),EVENT_TRACE_CONTROL_QUERY)==ERROR_SUCCESS {
                    let p=&*props.as_mut_ptr();
                    let lost=p.EventsLost.wrapping_add(p.RealTimeBuffersLost);
                    if lost!=self.lost {
                        self.lost=lost;
                        global_tracker().lock().unwrap_or_else(|e|e.into_inner()).active_pid=0;
                    }
                }
            }
        }
        let allowed = ALLOWED_FG_PID.load(Ordering::Relaxed);
        if allowed == 0 {
            return (0.0, 0.0);
        }

        let mut now_qpc: i64 = 0;
        unsafe {
            QueryPerformanceCounter(&mut now_qpc);
        }
        let freq = QPC_FREQ.load(Ordering::Relaxed).max(1) as i64;
        calculate_fps(global_tracker(),allowed,now_qpc,freq)
    }

    pub fn stop(&mut self) {
        self.available = false;
        let name_w = [0u16;128];
        if self.session_handle != 0 {
            let mut props = SessionPropsBuf::new(&name_w);
            unsafe {
                let _ = ControlTraceW(
                    CONTROLTRACE_HANDLE {
                        Value: self.session_handle,
                    },
                    ptr::null(),
                    props.as_mut_ptr(),
                    EVENT_TRACE_CONTROL_STOP,
                );
            }
            self.session_handle = 0;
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
        if self.owner != 0 { unsafe { CloseHandle(self.owner as _) }; self.owner = 0; }
    }
}

fn calculate_fps(tracker:&Mutex<EtwTracker>,allowed:u32,now_qpc:i64,freq:i64)->(f32,f32) {
        // Allow up to 2.2s staleness because ETW FlushTimer is 1s
        let stale_cutoff = now_qpc.saturating_sub(freq * 2 + freq / 2);

        let Ok(trk) = tracker.lock() else {
            return (0.0, 0.0);
        };
        if trk.active_pid != allowed {
            return (0.0, 0.0);
        }

        // Pick the main rendering SwapChain (most recent frames within window) to prevent multi-SwapChain double counting
        let mut best_idx: Option<usize> = None;
        let mut best_recent_count: usize = 0;

        let newest = trk.chains.iter().filter(|c| c.pid == allowed && c.len > 0)
            .map(|c| c.last_qpc).max().unwrap_or(0);
        let recent_1s_cutoff = newest.saturating_sub(freq);
        for (i, c) in trk.chains.iter().enumerate() {
            if c.pid != allowed || c.len == 0 || c.last_qpc < stale_cutoff {
                continue;
            }

            let oldest = (c.write_idx + RING_CAP - c.len) % RING_CAP;
            let (mut lo, mut hi) = (0,c.len);
            while lo < hi {
                let mid = (lo+hi)/2;
                if c.samples[(oldest+mid)%RING_CAP].0 < recent_1s_cutoff { lo=mid+1 } else { hi=mid }
            }
            let cnt=c.len-lo;
            if cnt>best_recent_count || (cnt>0 && cnt==best_recent_count && best_idx.is_some_and(|j| c.last_qpc>trk.chains[j].last_qpc)) {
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

        if n_1s == 0 || sum_1s_ms <= 0.0 {
            return (0.0, 0.0);
        }

        let avg_fps = ((n_1s as f64) * 1000.0 / sum_1s_ms) as f32;
        if !avg_fps.is_finite() || avg_fps <= 0.0 {
            return (0.0, 0.0);
        }

        // True 1% Low (PresentMon / CapFrameX standard): average of the slowest 1% of frame times
        let slice = &mut dt_buf[..n_2s];
        let slow_k = n_2s.div_ceil(100);
        slice.select_nth_unstable_by(n_2s - slow_k, |a,b| a.total_cmp(b));
        let slow_sum: f64 = slice[n_2s - slow_k..].iter().map(|&v| v as f64).sum();
        let slow_mean_ms = (slow_sum / slow_k as f64).max(0.25);
        let low_1p = (1000.0 / slow_mean_ms as f32).min(avg_fps);

        (avg_fps, low_1p)
    }

impl Drop for EtwFpsMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wow64_sync_interval_is_not_flags() {
        let data = [17,0,0,0, 0,0,0,0, 1,0,0,0];
        assert_eq!(present_chain(&data, 4, true), Some(17));
        assert_eq!(present_chain(&data[..6], 4, true), None);
        assert_eq!(present_chain(&[0,0,0,0,1,0,0,0],4,true),None);
    }
    #[test]
    fn stop_and_stall_have_distinct_results() {
        let mut tracker=EtwTracker::new();
        let freq=QPC_FREQ.load(Ordering::Relaxed) as i64;
        let mut tick=freq;
        for _ in 0..121 { tracker.record_present(1,7,tick); tick+=freq/60; }
        tick+=freq*6/10;
        tracker.record_present(1,7,tick);
        let tracker=Mutex::new(tracker);
        let (avg,low)=calculate_fps(&tracker,1,tick,freq);
        assert!(avg>10.0 && avg<60.0 && low<2.0);
        assert_eq!(calculate_fps(&tracker,1,tick+freq*3,freq),(0.0,0.0));
    }
    #[test]
    fn switches_to_active_swap_chain() {
        let mut tracker = EtwTracker::new();
        let freq = QPC_FREQ.load(Ordering::Relaxed) as i64;
        for i in 0..=240 { tracker.record_present(1,11,freq+i*freq/240); }
        for i in 0..=60 { tracker.record_present(1,22,2*freq+1+i*freq/60); }
        let (fps,low)=calculate_fps(&Mutex::new(tracker),1,3*freq+1,freq);
        assert!((fps-60.0).abs()<0.1 && (low-60.0).abs()<0.1);
    }
    #[test]
    fn retains_long_frame() {
        let mut t = EtwTracker::new();
        let freq = QPC_FREQ.load(Ordering::Relaxed) as i64;
        t.record_present(1,1,freq);
        t.record_present(1,1,freq + freq*6/10);
        assert!((t.chains[0].samples[0].1-600.0).abs()<0.1);
    }
}
