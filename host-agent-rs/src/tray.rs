use crate::desktop_widget::WidgetHandle;
use crate::metrics::Metrics;
use crate::studio_window::StudioHandle;
use crate::sys_info::is_elevated;
use crate::taskbar_pixel::TaskbarHandle;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFOHEADER, BITMAPV5HEADER, BI_BITFIELDS,
    DIB_RGB_COLORS, HBITMAP,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, ChangeWindowMessageFilterEx, CreateIconIndirect,
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, PostMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow,
    SetMenuDefaultItem, SetTimer, TrackPopupMenu, TranslateMessage, ASFW_ANY, HICON, ICONINFO,
    MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW, SM_CXSMICON,
    SW_SHOWNORMAL, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_TRAY_QUIT: u32 = WM_APP + 2;
const WM_POWERBROADCAST: u32 = 0x0218;
const PBT_APMSUSPEND: usize = 0x0004;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
const WM_DEVICECHANGE: u32 = 0x0219;
const DBT_DEVNODES_CHANGED: usize = 0x0007;
const DBT_DEVICEARRIVAL: usize = 0x8000;
const TRAY_UID: u32 = 1;
const TIMER_TOOLTIP_ID: usize = 1001;

// WM_POWERBROADCAST must never imply a WTS unlock.
static WTS_LOCKED: AtomicBool = AtomicBool::new(false);
static SUSPENDED: AtomicBool = AtomicBool::new(false);
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static WM_OPEN_STUDIO_IPC: AtomicU32 = AtomicU32::new(0);

fn open_studio_ipc_msg() -> u32 {
    let cached = WM_OPEN_STUDIO_IPC.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    let msg = unsafe { RegisterWindowMessageW(to_wide("CaseSubscreenOpenStudio").as_ptr()) };
    if msg != 0 {
        WM_OPEN_STUDIO_IPC.store(msg, Ordering::Relaxed);
    }
    msg
}

/// Signals an already-running CaseSubscreen instance to open/focus Monolith Studio
/// when the user double-clicks the desktop shortcut or launches the EXE again.
pub fn notify_existing_open_studio() -> bool {
    let msg = open_studio_ipc_msg();
    if msg == 0 {
        return false;
    }
    unsafe {
        let hwnd = FindWindowW(to_wide("CaseSubscreenTrayWnd").as_ptr(), ptr::null());
        if hwnd.is_null() {
            return false;
        }
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(hwnd, msg, 0, 0) != 0
    }
}

unsafe fn add_tray_icon(hwnd: HWND, hicon: HICON, tip: &str) -> bool {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_ICON;
    nid.hIcon = hicon;
    fill_tooltip(&mut nid, tip);
    Shell_NotifyIconW(NIM_ADD, &nid) != 0
}

pub fn request_tray_quit() {
    let raw = TRAY_HWND.load(Ordering::Acquire);
    if raw != 0 {
        unsafe {
            PostMessageW(raw as HWND, WM_TRAY_QUIT, 0, 0);
        }
    }
}

const CMD_OPEN_STUDIO: usize = 1996;
const CMD_TOGGLE_TASKBAR: usize = 1995;
const CMD_TOGGLE_WIDGET: usize = 1997;
const CMD_TOGGLE_TOPMOST: usize = 1998;
const CMD_TOGGLE_CLICKTHROUGH: usize = 1999;
const CMD_PAGE_0: usize = 2000;
const CMD_PAGE_1: usize = 2001;
const CMD_PAGE_2: usize = 2002;
const CMD_PAGE_3: usize = 2003;
const CMD_MODE_0: usize = 2005;
const CMD_MODE_1: usize = 2006;
const CMD_MODE_2: usize = 2007;
const CMD_MODE_3: usize = 2008;
const CMD_MODE_4: usize = 2009;
const CMD_BRIGHT_15: usize = 2010;
const CMD_BRIGHT_45: usize = 2011;
const CMD_BRIGHT_75: usize = 2012;
const CMD_BRIGHT_100: usize = 2013;
const CMD_TOGGLE_DEMO: usize = 2020;
const CMD_ELEVATE: usize = 2021;
const CMD_INSTALL_AUTOSTART: usize = 2022;
const CMD_UNINSTALL_AUTOSTART: usize = 2023;
const CMD_QUIT: usize = 2099;

pub enum ControlCmd {
    SetPage(u8),
    SetMode(u8),
    SetBrightness(u8),
    SetTheme(u32, u8, u8),
    SetLightTheme(bool),
    SetRot180(bool),
    DeviceStateSync { face: u8, mode: Option<u8>, brightness: u8, light_theme: bool, rot180: bool },
    DeviceAction(String),
    SetAutoPilot(bool),
    SetPadProfile(u8),
    SetDemo(bool),
    RescanUsb,
    UsbDeviceChanged,
    DisplayChanged,
    PowerResume(bool),
    RefreshPad,
    SessionLocked(bool),
    DeviceReady,
    RefreshInventory,
    LeaseUsb(crate::serial_link::LeaseRequest),
    OpenStudio,
    Quit,
}

#[derive(Clone)]
pub struct SharedState {
    pub connected_port: Option<Arc<str>>,
    pub device_firmware: Option<Arc<str>>,
    pub cpu_source: Arc<str>,
    pub gpu_source: Arc<str>,
    pub fps_source: Arc<str>,
    pub cpu_short: Arc<str>,
    pub cpu_full: Arc<str>,
    pub gpu_short: Arc<str>,
    pub gpu_full: Arc<str>,
    pub demo_mode: bool,
    pub metrics: Metrics,
    pub actual_period_ms: f64,
    pub sample_hz: f64,
    pub sample_count: u64,
    pub sampled_at: Option<std::time::Instant>,
    pub timings: Arc<Mutex<crate::metrics::Timings>>,
    pub missed_ticks: u64,
    pub tx_packets: u64,
    pub tx_errors: u64,
    pub last_frame: Arc<str>,
    pub widget_visible: bool,
    pub widget_topmost: bool,
    pub widget_click_through: bool,
    pub widget_page: u8,
    pub widget_active_face: u8,
    pub device_mode: u8,
    pub audio: crate::audio_engine::AudioTelemetry,
    pub pad: crate::macro_pad::PadState,
    pub widget_brightness: u8,
    pub idle_dimmed: bool,
    pub widget_opacity: u8,
    pub accent_rgb: u32,
    pub light_theme: bool,
    pub rot180: bool,
    pub cpu_alert_c: u8,
    pub gpu_alert_c: u8,
    pub taskbar_visible: bool,
    pub taskbar_style: u8,
    pub taskbar_compact: bool,
    pub taskbar_hide_fullscreen: bool,
    pub auto_pilot: bool,
    pub auto_pilot_scene: Arc<str>,
    pub pad_profile: u8,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            connected_port: None,
            device_firmware: None,
            cpu_source: Arc::from(""),
            gpu_source: Arc::from(""),
            fps_source: Arc::from("Initializing"),
            cpu_short: Arc::from("CPU"),
            cpu_full: Arc::from("CPU"),
            gpu_short: Arc::from("GPU"),
            gpu_full: Arc::from("GPU"),
            demo_mode: false,
            metrics: Metrics::default(),
            sample_count: 0,
            sample_hz: 1.0, actual_period_ms:0.0,
            sampled_at: None, timings: Default::default(), missed_ticks: 0,
            tx_packets: 0,
            tx_errors: 0,
            last_frame: Arc::from(""),
            widget_visible: false,
            widget_topmost: true,
            widget_click_through: false,
            widget_page: 0,
            widget_active_face: 0,
            device_mode: 0,
            audio: crate::audio_engine::AudioTelemetry::default(),
            pad: crate::macro_pad::PadState::default(),
            idle_dimmed: false,
            widget_brightness: 100,
            widget_opacity: 100,
            accent_rgb: 0xE52521,
            light_theme: false,
            rot180: false,
            cpu_alert_c: 82,
            gpu_alert_c: 82,
            taskbar_visible: true,
            taskbar_style: 0,
            taskbar_compact: false,
            taskbar_hide_fullscreen: true,
            auto_pilot: false,
            auto_pilot_scene: Arc::from("MANUAL"),
            pad_profile: 0,
        }
    }
}

struct TrayContext {
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    stop_flag: Arc<AtomicBool>,
    widget: WidgetHandle,
    studio: StudioHandle,
    taskbar: TaskbarHandle,
    hicon: HICON,
    tray_added: bool,
    last_tooltip: String,
}

unsafe impl Send for TrayContext {}

static TRAY_CTX: Mutex<Option<TrayContext>> = Mutex::new(None);

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Procedurally builds a DPI-exact, pixel-aligned Monolith 5x5 dot-matrix "M" tray icon
/// on a pure transparent background (Titanium White pillars + Leica Red #E52521 focal dot).
/// Renders at exact `SM_CXSMICON` (16px @ 100%, 20px @ 125%, 24px @ 150%, 32px @ 200%) for zero blur.
fn create_tray_icon() -> HICON {
    const GRID: [[u8; 5]; 5] = [
        [1, 0, 0, 0, 1],
        [1, 1, 0, 1, 1],
        [1, 0, 2, 0, 1],
        [1, 0, 0, 0, 1],
        [1, 0, 0, 0, 1],
    ];
    unsafe {
        let sz = GetSystemMetrics(SM_CXSMICON).clamp(16, 48);
        let (dot, pitch) = if sz <= 17 {
            (2, 3) // 5*2 + 4*1 = 14px centered in 16px (1px crisp margin)
        } else if sz <= 21 {
            (3, 4) // 19px in 20px
        } else if sz <= 27 {
            (3, 5) // 23px in 24px
        } else {
            (4, 6) // 28px in 32px
        };
        let total = 4 * pitch + dot;
        let off = ((sz - total) / 2).max(0);

        let mut bi: BITMAPV5HEADER = std::mem::zeroed();
        bi.bV5Size = std::mem::size_of::<BITMAPV5HEADER>() as u32;
        bi.bV5Width = sz;
        bi.bV5Height = -sz; // top-down
        bi.bV5Planes = 1;
        bi.bV5BitCount = 32;
        bi.bV5Compression = BI_BITFIELDS;
        bi.bV5RedMask = 0x00FF_0000;
        bi.bV5GreenMask = 0x0000_FF00;
        bi.bV5BlueMask = 0x0000_00FF;
        bi.bV5AlphaMask = 0xFF00_0000;

        let mut bits: *mut c_void = ptr::null_mut();
        let hbm_color: HBITMAP = CreateDIBSection(
            ptr::null_mut(),
            &bi as *const BITMAPV5HEADER as *const _ as *const windows_sys::Win32::Graphics::Gdi::BITMAPINFO,
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        if hbm_color.is_null() || bits.is_null() {
            return ptr::null_mut();
        }

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (sz * sz) as usize);
        pixels.fill(0x0000_0000);

        for gy in 0..5 {
            for gx in 0..5 {
                let cell = GRID[gy][gx];
                if cell == 0 {
                    continue;
                }
                let col: u32 = if cell == 1 {
                    0xFFF5_F5F3 // Titanium White
                } else {
                    0xFFE5_2521 // Leica Red core LED
                };
                let x0 = off + (gx as i32) * pitch;
                let y0 = off + (gy as i32) * pitch;
                for dy in 0..dot {
                    for dx in 0..dot {
                        let px = x0 + dx;
                        let py = y0 + dy;
                        if px >= 0 && px < sz && py >= 0 && py < sz {
                            pixels[(py * sz + px) as usize] = col;
                        }
                    }
                }
            }
        }

        let hbm_mask: HBITMAP = CreateBitmap(sz, sz, 1, 1, ptr::null());
        let mut ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&mut ii);
        DeleteObject(hbm_color as _);
        DeleteObject(hbm_mask as _);
        let _ = std::mem::size_of::<BITMAPINFOHEADER>();
        icon
    }
}

fn fill_tooltip(nid: &mut NOTIFYICONDATAW, text: &str) {
    nid.szTip.fill(0);
    for (i, ch) in text.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
        nid.szTip[i] = ch;
    }
}

fn format_tooltip(st: &SharedState) -> String {
    let m = st.metrics;
    let link = match &st.connected_port {
        Some(p) => p.as_ref(),
        None => "待连接",
    };
    if m.fps > 0.5 {
        format!(
            "CaseSubscreen [{}]\nCPU {:.0}C {:.0}W | GPU {:.0}C | {:.0} FPS",
            link, m.reading(crate::metrics::CPU_TEMP,m.cpu_temp), m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w), m.reading(crate::metrics::GPU_TEMP,m.gpu_temp), m.reading(crate::metrics::FPS,m.fps)
        )
    } else {
        format!(
            "CaseSubscreen [{}]\nCPU {:.0}C {:.0}W | GPU {:.0}C {:.0}W",
            link, m.reading(crate::metrics::CPU_TEMP,m.cpu_temp), m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w), m.reading(crate::metrics::GPU_TEMP,m.gpu_temp), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w)
        )
    }
}

/// Spawns UAC elevation off the UI thread so the UAC prompt NEVER freezes Windows message pumps.
/// Only tears down the current instance if the user approves UAC (ShellExecuteW > 32).
pub(crate) fn relaunch_elevated_async(tx: mpsc::Sender<ControlCmd>, reopen_studio: bool) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe_str = exe.to_string_lossy().into_owned();
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let verb = to_wide("runas");
        let file = to_wide(&exe_str);
        let Ok(ready) = crate::windows_process::handoff_event() else { return };
        let mut args = Vec::new();
        let mut has_studio = false;
        let mut original = std::env::args().skip(1);
        while let Some(arg) = original.next() {
            if arg == "--handoff-from" {
                original.next();
                continue;
            }
            if arg == "--studio" {
                has_studio = true;
            }
            if arg != "--relaunch" {
                args.push(crate::windows_process::quote(&arg));
            }
        }
        if reopen_studio && !has_studio {
            args.push("--studio".into());
        }
        args.push(format!("--handoff-from {}", std::process::id()));
        args.push("--relaunch".into());
        let params = to_wide(&args.join(" "));
        let rc = ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            ptr::null(),
            SW_SHOWNORMAL,
        ) as isize;
        CoUninitialize();
        if rc > 32 && windows_sys::Win32::System::Threading::WaitForSingleObject(ready.0, 30000)==0 {
            let _ = tx.send(ControlCmd::Quit);
            request_tray_quit();
        }
    });
}

pub(crate) fn autostart_command_for(
    mode: &str,
    exe_path: Option<&std::path::Path>,
    expected_hash: Option<&str>,
    restart: bool,
    open_studio: bool,
) -> Option<(std::path::PathBuf, String)> {
    let exe_owned = match exe_path {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe().ok()?,
    };
    let exe = exe_owned.to_string_lossy().replace('\'', "''");
    let script = include_str!("../scripts/install_autostart.ps1").trim_start_matches('\u{feff}');
    let ps = crate::windows_process::powershell().ok()?;
    let mut cmd = format!("& {{ {script} }} -ExePath '{exe}' -Mode {mode}");
    if let Some(hash) = expected_hash {
        cmd.push_str(&format!(" -ExpectedHash '{hash}'"));
    }
    if restart {
        cmd.push_str(" -Restart");
    }
    if open_studio {
        cmd.push_str(" -OpenStudio");
    }
    Some((ps, cmd))
}

pub(crate) fn autostart_command(mode: &str) -> Option<(std::path::PathBuf, String)> {
    autostart_command_for(mode, None, None, false, false)
}

fn spawn_elevated_install_script(cmd: String, ps: std::path::PathBuf, err_msg: &'static str) {
    thread::spawn(move || unsafe {
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
        use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
        let encoded = crate::windows_process::encode_powershell_utf16_b64(&cmd);
        let args = to_wide(&format!(
            "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand {encoded}"
        ));
        let path = crate::windows_process::wide(ps.as_os_str());
        let verb = to_wide("runas");
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of_val(&info) as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = path.as_ptr();
        info.lpParameters = args.as_ptr();
        let mut code = 1;
        if ShellExecuteExW(&mut info) != 0 && !info.hProcess.is_null() {
            WaitForSingleObject(info.hProcess, INFINITE);
            GetExitCodeProcess(info.hProcess, &mut code);
            windows_sys::Win32::Foundation::CloseHandle(info.hProcess);
        }
        if code != 0 {
            crate::windows_process::notice(err_msg);
        }
        with_studio(|s| s.refresh_inventory());
    });
}

pub(crate) fn run_autostart_script(install: bool) {
    let mode = if install { "Install" } else { "Remove" };
    let expected = if install {
        std::env::current_exe()
            .ok()
            .and_then(|p| crate::windows_process::sha256_file_hex(&p))
    } else {
        None
    };
    let Some((ps, cmd)) = autostart_command_for(mode, None, expected.as_deref(), false, false) else {
        return;
    };
    spawn_elevated_install_script(
        cmd,
        ps,
        "计划任务修改未完成。请核对管理员授权和安装目录权限。",
    );
}

pub(crate) fn run_deploy_update_script(
    source_exe: std::path::PathBuf,
    expected_hash: String,
    enable_autostart: bool,
    open_studio: bool,
) {
    let mode = if enable_autostart { "Install" } else { "Update" };
    let Some((ps, cmd)) = autostart_command_for(
        mode,
        Some(&source_exe),
        Some(&expected_hash),
        true,
        open_studio,
    ) else {
        return;
    };
    spawn_elevated_install_script(
        cmd,
        ps,
        "安装件更新未完成。请核对管理员授权、源文件哈希和安装目录权限。",
    );
}

unsafe fn show_context_menu(hwnd: HWND) {
    let st = {
        let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ctx) = guard.as_ref() else {
            return;
        };
        let cloned = ctx.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cloned
    };

    let menu = CreatePopupMenu();
    let conn_label = match &st.connected_port {
        Some(p) => format!("● 副屏已连接：{}", p),
        None => "○ 等待副屏连接（插入 USB 口自动识别）".to_string(),
    };
    let m = st.metrics;
    let readout = format!(
        "CPU {:.0}%  {:.1}°C  {:.0}MHz  {:.0}W",
        m.reading(crate::metrics::CPU_USAGE, m.cpu_usage), m.reading(crate::metrics::CPU_TEMP, m.cpu_temp), m.reading(crate::metrics::CPU_CLOCK_MHZ, m.cpu_clock_mhz), m.reading(crate::metrics::CPU_POWER_W, m.cpu_power_w)
    );
    let gpu_readout = if m.fps > 0.5 {
        format!(
            "GPU {:.0}%  {:.0}°C  {:.0}W  |  FPS {:.0} (1% {:.0})",
            m.reading(crate::metrics::GPU_USAGE, m.gpu_usage), m.reading(crate::metrics::GPU_TEMP, m.gpu_temp), m.reading(crate::metrics::GPU_POWER_W, m.gpu_power_w), m.reading(crate::metrics::FPS, m.fps), m.reading(crate::metrics::FPS_1P_LOW, m.fps_1p_low)
        )
    } else {
        format!(
            "GPU {:.0}%  {:.0}°C  {:.0}MHz  {:.0}W",
            m.reading(crate::metrics::GPU_USAGE, m.gpu_usage), m.reading(crate::metrics::GPU_TEMP, m.gpu_temp), m.reading(crate::metrics::GPU_CLOCK_MHZ, m.gpu_clock_mhz), m.reading(crate::metrics::GPU_POWER_W, m.gpu_power_w)
        )
    };
    let src_label = format!("采集源：{} / {}", st.cpu_source, st.gpu_source);

    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, to_wide(&conn_label).as_ptr());
    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, to_wide(&readout).as_ptr());
    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, to_wide(&gpu_readout).as_ptr());
    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, to_wide(&src_label).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());

    AppendMenuW(
        menu,
        MF_STRING,
        CMD_OPEN_STUDIO,
        to_wide("打开控制中心 (Monolith Studio)").as_ptr(),
    );
    SetMenuDefaultItem(menu, CMD_OPEN_STUDIO as u32, 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());

    let tb_flags = if st.taskbar_visible { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(
        menu,
        tb_flags,
        CMD_TOGGLE_TASKBAR,
        to_wide("任务栏像素监控条 (Pixel Bar)").as_ptr(),
    );

    let wid_flags = if st.widget_visible { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(
        menu,
        wid_flags,
        CMD_TOGGLE_WIDGET,
        to_wide("桌面悬浮副屏 (Monolith)").as_ptr(),
    );

    if st.widget_visible || st.widget_click_through {
        let top_flags = if st.widget_topmost { MF_STRING | MF_CHECKED } else { MF_STRING };
        AppendMenuW(menu, top_flags, CMD_TOGGLE_TOPMOST, to_wide("桌面副屏始终置顶").as_ptr());

        let ct_flags = if st.widget_click_through { MF_STRING | MF_CHECKED } else { MF_STRING };
        let ct_label = if st.widget_click_through {
            "解除鼠标穿透（恢复拖拽）"
        } else {
            "桌面副屏鼠标穿透（防误触）"
        };
        AppendMenuW(menu, ct_flags, CMD_TOGGLE_CLICKTHROUGH, to_wide(ct_label).as_ptr());
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());

    // Submenu: Switch Mode (5-Mode Dock)
    let mode_menu = CreatePopupMenu();
    let m_flag = |m: u8| if st.device_mode == m { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(mode_menu, m_flag(0), CMD_MODE_0, to_wide("01 · 硬件监控 (MON)").as_ptr());
    AppendMenuW(mode_menu, m_flag(1), CMD_MODE_1, to_wide("02 · 声学频谱 + Hi-Fi (AUD)").as_ptr());
    AppendMenuW(mode_menu, m_flag(2), CMD_MODE_2, to_wide("03 · 艺术画廊 (GAL)").as_ptr());
    AppendMenuW(mode_menu, m_flag(3), CMD_MODE_3, to_wide("04 · 工业按键 (PAD)").as_ptr());
    AppendMenuW(mode_menu, m_flag(4), CMD_MODE_4, to_wide("05 · 像素生态 (LIF)").as_ptr());
    AppendMenuW(menu, MF_POPUP, mode_menu as usize, to_wide("切换功能模态 (Dock)").as_ptr());

    // Submenu: Switch Monitor Watchface
    let page_menu = CreatePopupMenu();
    let p_flag = |p: u8| if st.widget_active_face == p { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(page_menu, p_flag(0), CMD_PAGE_0, to_wide("01 · 瑞士印刷 (SWISS)").as_ptr());
    AppendMenuW(page_menu, p_flag(1), CMD_PAGE_1, to_wide("02 · 博朗游标 (BRAUN)").as_ptr());
    AppendMenuW(page_menu, p_flag(2), CMD_PAGE_2, to_wide("03 · 点阵先锋 (MATRIX)").as_ptr());
    AppendMenuW(page_menu, p_flag(3), CMD_PAGE_3, to_wide("04 · 航电光轴 (AVIONICS)").as_ptr());
    AppendMenuW(menu, MF_POPUP, page_menu as usize, to_wide("切换监控表盘 (MON)").as_ptr());

    // Submenu: Brightness
    let bright_menu = CreatePopupMenu();
    let b_flag = |v: u8| if st.widget_brightness == v { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(bright_menu, b_flag(15), CMD_BRIGHT_15, to_wide("15%（夜间微光）").as_ptr());
    AppendMenuW(bright_menu, b_flag(45), CMD_BRIGHT_45, to_wide("45%（默认推荐）").as_ptr());
    AppendMenuW(bright_menu, b_flag(75), CMD_BRIGHT_75, to_wide("75%（室内明亮）").as_ptr());
    AppendMenuW(bright_menu, b_flag(100), CMD_BRIGHT_100, to_wide("100%（最大亮度）").as_ptr());
    AppendMenuW(menu, MF_POPUP, bright_menu as usize, to_wide("远程调节亮度").as_ptr());

    let demo_flags = if st.demo_mode { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(menu, demo_flags, CMD_TOGGLE_DEMO, to_wide("发送模拟演示数据 (DEMO)").as_ptr());

    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());

    if !is_elevated() {
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_ELEVATE,
            to_wide("以管理员身份重启（启用 CPU 温度/功耗）").as_ptr(),
        );
    }

    let auto_menu = CreatePopupMenu();
    AppendMenuW(
        auto_menu,
        MF_STRING,
        CMD_INSTALL_AUTOSTART,
        to_wide("启用开机静默自启（最高权限无弹窗）").as_ptr(),
    );
    AppendMenuW(
        auto_menu,
        MF_STRING,
        CMD_UNINSTALL_AUTOSTART,
        to_wide("取消开机自启").as_ptr(),
    );
    AppendMenuW(menu, MF_POPUP, auto_menu as usize, to_wide("开机自启管理").as_ptr());

    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    AppendMenuW(menu, MF_STRING, CMD_QUIT, to_wide("退出 CaseSubscreen").as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, ptr::null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAY_ICON => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            } else if ev == WM_LBUTTONUP {
                with_studio(|s| s.open_or_focus());
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_TOOLTIP_ID {
                let work = {
                    let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
                    guard.as_ref().map(|ctx| {
                        let tip = {
                            let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                            format_tooltip(&st)
                        };
                        (ctx.hicon, ctx.tray_added, ctx.last_tooltip.clone(), tip)
                    })
                };
                if let Some((hicon, tray_added, prev_tip, tip)) = work {
                    let mut next_added = tray_added;
                    let mut next_tip = prev_tip.clone();
                    if !tray_added {
                        // Self-heal when boot Task Scheduler launches before explorer.exe creates Shell_TrayWnd
                        if add_tray_icon(hwnd, hicon, &tip) {
                            next_added = true;
                            next_tip = tip;
                        }
                    } else if tip != prev_tip {
                        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                        nid.hWnd = hwnd;
                        nid.uID = TRAY_UID;
                        nid.uFlags = NIF_TIP;
                        fill_tooltip(&mut nid, &tip);
                        if Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 {
                            next_tip = tip;
                        } else if add_tray_icon(hwnd, hicon, &tip) {
                            // Explorer restarted or dropped our icon despite TaskbarCreated
                            next_tip = tip;
                        } else {
                            next_added = false;
                        }
                    }
                    if next_added != tray_added || next_tip != prev_tip {
                        let mut guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(ctx) = guard.as_mut() {
                            ctx.tray_added = next_added;
                            ctx.last_tooltip = next_tip;
                        }
                    }
                }
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            match cmd {
                CMD_OPEN_STUDIO => with_studio(|s| s.open_or_focus()),
                CMD_TOGGLE_TASKBAR => with_taskbar(|t| t.toggle_visible()),
                CMD_TOGGLE_WIDGET => with_widget(|w| w.toggle_visible()),
                CMD_TOGGLE_TOPMOST => with_widget(|w| w.toggle_topmost()),
                CMD_TOGGLE_CLICKTHROUGH => {
                    let next = {
                        let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
                        guard
                            .as_ref()
                            .map(|c| !c.state.lock().unwrap_or_else(|e| e.into_inner()).widget_click_through)
                            .unwrap_or(false)
                    };
                    with_widget(|w| w.set_click_through(next));
                }
                CMD_PAGE_0 => send_cmd(ControlCmd::SetPage(0)),
                CMD_PAGE_1 => send_cmd(ControlCmd::SetPage(1)),
                CMD_PAGE_2 => send_cmd(ControlCmd::SetPage(2)),
                CMD_PAGE_3 => send_cmd(ControlCmd::SetPage(3)),
                CMD_MODE_0 => send_cmd(ControlCmd::SetMode(0)),
                CMD_MODE_1 => send_cmd(ControlCmd::SetMode(1)),
                CMD_MODE_2 => send_cmd(ControlCmd::SetMode(2)),
                CMD_MODE_3 => send_cmd(ControlCmd::SetMode(3)),
                CMD_MODE_4 => send_cmd(ControlCmd::SetMode(4)),
                CMD_BRIGHT_15 => send_cmd(ControlCmd::SetBrightness(15)),
                CMD_BRIGHT_45 => send_cmd(ControlCmd::SetBrightness(45)),
                CMD_BRIGHT_75 => send_cmd(ControlCmd::SetBrightness(75)),
                CMD_BRIGHT_100 => send_cmd(ControlCmd::SetBrightness(100)),
                CMD_TOGGLE_DEMO => {
                    let next = {
                        let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
                        guard
                            .as_ref()
                            .map(|c| !c.state.lock().unwrap_or_else(|e| e.into_inner()).demo_mode)
                            .unwrap_or(false)
                    };
                    send_cmd(ControlCmd::SetDemo(next));
                }
                CMD_ELEVATE => {
                    let tx_opt = {
                        let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
                        guard.as_ref().map(|c| c.tx.clone())
                    };
                    if let Some(tx) = tx_opt {
                        relaunch_elevated_async(tx, false);
                    }
                }
                CMD_INSTALL_AUTOSTART => run_autostart_script(true),
                CMD_UNINSTALL_AUTOSTART => run_autostart_script(false),
                CMD_QUIT => {
                    send_cmd(ControlCmd::Quit);
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        0x007e => { send_cmd(ControlCmd::DisplayChanged); 0 }
        WM_POWERBROADCAST => {
            if wparam == PBT_APMSUSPEND {
                SUSPENDED.store(true, Ordering::Relaxed);
                send_cmd(ControlCmd::SessionLocked(true));
                with_taskbar(|t| t.set_session_locked(true));
                with_widget(|w| w.set_session_locked(true));
            } else if wparam == PBT_APMRESUMEAUTOMATIC || wparam == PBT_APMRESUMESUSPEND {
                SUSPENDED.store(false, Ordering::Relaxed);
                let locked = WTS_LOCKED.load(Ordering::Relaxed);
                send_cmd(ControlCmd::PowerResume(locked));
                if !locked {
                    with_taskbar(|t| t.power_resume());
                    with_widget(|w| w.set_session_locked(false));
                }
            }
            1
        }
        WM_WTSSESSION_CHANGE => {
            if wparam == WTS_SESSION_LOCK {
                WTS_LOCKED.store(true, Ordering::Relaxed);
                send_cmd(ControlCmd::SessionLocked(true));
                with_taskbar(|t| t.set_session_locked(true));
                with_widget(|w| w.set_session_locked(true));
            } else if wparam == WTS_SESSION_UNLOCK {
                WTS_LOCKED.store(false, Ordering::Relaxed);
                if SUSPENDED.load(Ordering::Relaxed) { return 0; }
                send_cmd(ControlCmd::SessionLocked(false));
                with_taskbar(|t| t.set_session_locked(false));
                with_widget(|w| w.set_session_locked(false));
            }
            0
        }
        WM_DEVICECHANGE => {
            if wparam == DBT_DEVICEARRIVAL || wparam == DBT_DEVNODES_CHANGED {
                send_cmd(ControlCmd::UsbDeviceChanged);
                with_studio(|s| s.refresh_inventory());
            }
            1
        }
        WM_CLOSE | WM_TRAY_QUIT => {
            send_cmd(ControlCmd::Quit);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            let _ = windows_sys::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification(hwnd);
            TRAY_HWND.store(0, Ordering::Release);
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_UID;
            Shell_NotifyIconW(NIM_DELETE, &nid);

            let mut guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ctx) = guard.take() {
                ctx.stop_flag.store(true, Ordering::SeqCst);
                if !ctx.hicon.is_null() {
                    DestroyIcon(ctx.hicon);
                }
            }
            PostQuitMessage(0);
            0
        }
        _ => {
            let open_msg = WM_OPEN_STUDIO_IPC.load(Ordering::Relaxed);
            if open_msg != 0 && msg == open_msg {
                with_studio(|s| s.open_or_focus());
                return 0;
            }
            let tb_msg = WM_TASKBAR_CREATED.load(Ordering::Relaxed);
            if tb_msg != 0 && msg == tb_msg {
                let icon_and_tip = {
                    let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
                    guard.as_ref().map(|ctx| {
                        let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                        (ctx.hicon, format_tooltip(&st))
                    })
                };
                if let Some((hicon, tip)) = icon_and_tip {
                    let ok = add_tray_icon(hwnd, hicon, &tip);
                    let mut guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(ctx) = guard.as_mut() {
                        ctx.tray_added = ok;
                        if ok {
                            ctx.last_tooltip = tip;
                        }
                    }
                }
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

fn send_cmd(cmd: ControlCmd) {
    let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ctx) = guard.as_ref() {
        let _ = ctx.tx.send(cmd);
    }
}

fn with_widget<F: FnOnce(&WidgetHandle)>(f: F) {
    let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ctx) = guard.as_ref() {
        f(&ctx.widget);
    }
}

fn with_studio<F: FnOnce(&StudioHandle)>(f: F) {
    let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ctx) = guard.as_ref() {
        f(&ctx.studio);
    }
}

fn with_taskbar<F: FnOnce(&TaskbarHandle)>(f: F) {
    let guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ctx) = guard.as_ref() {
        f(&ctx.taskbar);
    }
}

pub fn run_tray_loop(
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    stop_flag: Arc<AtomicBool>,
    widget: WidgetHandle,
    studio: StudioHandle,
    taskbar: TaskbarHandle,
) {
    unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let cls_name = to_wide("CaseSubscreenTrayWnd");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: ptr::null_mut(),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            to_wide("CaseSubscreen").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        if hwnd.is_null() {
            stop_flag.store(true, Ordering::SeqCst);
            return;
        }

        let hicon = create_tray_icon();

        let initial_tip = "CaseSubscreen（左键打开控制中心 / 右键菜单）";
        let tb_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        WM_TASKBAR_CREATED.store(tb_msg, Ordering::Relaxed);
        if tb_msg != 0 {
            // Allow Medium-IL explorer.exe TaskbarCreated broadcast to reach our elevated tray window (UIPI).
            let _ = ChangeWindowMessageFilterEx(hwnd, tb_msg, MSGFLT_ALLOW, ptr::null_mut());
        }
        let open_ipc = open_studio_ipc_msg();
        if open_ipc != 0 {
            // Allow non-elevated second-instance launches to ask the elevated tray daemon
            // to open/focus Monolith Studio (no parameters accepted; UI focus only).
            let _ = ChangeWindowMessageFilterEx(hwnd, open_ipc, MSGFLT_ALLOW, ptr::null_mut());
        }

        let added = add_tray_icon(hwnd, hicon, initial_tip);
        {
            let mut guard = TRAY_CTX.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(TrayContext {
                state,
                tx,
                stop_flag,
                widget,
                studio,
                taskbar,
                hicon,
                tray_added: added,
                last_tooltip: if added { initial_tip.to_string() } else { String::new() },
            });
        }
        TRAY_HWND.store(hwnd as isize, Ordering::Release);

        SetTimer(hwnd, TIMER_TOOLTIP_ID, 2000, None);
        let _ = windows_sys::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
            hwnd,
            windows_sys::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
        );

        let _foreground_hook = crate::etw_fps::ForegroundHook::install();
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
