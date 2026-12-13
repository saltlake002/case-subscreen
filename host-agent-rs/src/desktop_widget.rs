use crate::desktop_render::MonolithRenderer;
use crate::tray::{ControlCmd, SharedState};
use crate::widget_state::{RenderSnapshot, SmoothTelemetry, WidgetPrefs, HEADER_H, LOGICAL_H, LOGICAL_W};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowLongW, GetWindowRect, IsWindow, KillTimer, LoadCursorW, MoveWindow,
    PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongW, SetWindowPos, ShowWindow, TrackPopupMenu,
    TranslateMessage, ASFW_ANY, GWL_EXSTYLE, HTCAPTION, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW,
    LWA_ALPHA, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, TPM_LEFTALIGN,
    TPM_TOPALIGN, WM_APP, WM_CAPTURECHANGED, WM_COMMAND, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_NULL, WM_PAINT,
    WM_RBUTTONUP, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const TIMER_RENDER_ID: usize = 2001;
const WM_W_SHOW: u32 = WM_APP + 10;
const WM_W_HIDE: u32 = WM_APP + 11;
const WM_W_TOGGLE: u32 = WM_APP + 12;
const WM_W_SET_PAGE: u32 = WM_APP + 13;
const WM_W_SET_BL: u32 = WM_APP + 14;
const WM_W_TOGGLE_TOP: u32 = WM_APP + 15;
const WM_W_SET_CLICKTHROUGH: u32 = WM_APP + 16;
const WM_W_SET_OPACITY: u32 = WM_APP + 17;
const WM_W_SET_ACCENT: u32 = WM_APP + 18;
const WM_W_SET_ALERTS: u32 = WM_APP + 20;
const WM_W_WAKE: u32 = WM_APP + 21;
const WM_W_LOCKED: u32 = WM_APP + 22;
const WM_W_SET_LIGHT: u32 = WM_APP + 23;
const WM_W_DIM: u32 = WM_APP + 25;
const WM_W_SET_FACE: u32 = WM_APP + 24;
const WM_W_QUIT: u32 = WM_APP + 19;

// Right-click menu IDs
const WCMD_PAGE_0: usize = 3000;
const WCMD_PAGE_1: usize = 3001;
const WCMD_PAGE_2: usize = 3002;
const WCMD_PAGE_3: usize = 3003;
const WCMD_PAGE_4: usize = 3004;
const WCMD_TOPMOST: usize = 3010;
const WCMD_CLICKTHROUGH: usize = 3011;
const WCMD_OPA_100: usize = 3020;
const WCMD_OPA_92: usize = 3021;
const WCMD_OPA_82: usize = 3022;
const WCMD_OPA_70: usize = 3023;
const WCMD_RESET_SIZE: usize = 3030;
const WCMD_HIDE: usize = 3031;
const WCMD_OPEN_STUDIO: usize = 3032;

#[derive(Clone)]
pub struct WidgetHandle {
    hwnd_raw: Arc<AtomicIsize>,
    spawning: Arc<AtomicBool>,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    stop_flag: Arc<AtomicBool>,
}

fn sync_prefs_to_shared(state: &Arc<Mutex<SharedState>>, prefs: &WidgetPrefs, visible: bool) {
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    st.widget_visible = visible;
    st.widget_topmost = prefs.topmost;
    st.widget_click_through = prefs.click_through;
    st.widget_page = prefs.page;
    st.widget_active_face = prefs.active_face;
    st.widget_brightness = prefs.brightness;
    st.widget_opacity = prefs.opacity;
    st.accent_rgb = prefs.accent_rgb;
    st.cpu_alert_c = prefs.cpu_alert_c;
    st.gpu_alert_c = prefs.gpu_alert_c;
}

impl WidgetHandle {
    /// True on-demand widget lifecycle: seeds SharedState from `widget.ini` with ZERO Direct2D/WARP
    /// DLLs loaded until the user actually shows the vertical floating subscreen (`--open-screen`
    /// or `toggle_visible()`). Closing/hiding destroys the Direct2D thread completely.
    pub fn spawn(
        state: Arc<Mutex<SharedState>>,
        tx: mpsc::Sender<ControlCmd>,
        stop_flag: Arc<AtomicBool>,
        start_visible: bool,
    ) -> Self {
        let prefs = WidgetPrefs::load();
        sync_prefs_to_shared(&state, &prefs, start_visible);

        let handle = Self {
            hwnd_raw: Arc::new(AtomicIsize::new(0)),
            spawning: Arc::new(AtomicBool::new(false)),
            state,
            tx,
            stop_flag,
        };
        if start_visible {
            handle.open_thread();
        }
        handle
    }

    fn open_thread(&self) {
        if self
            .spawning
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let hwnd_slot = Arc::clone(&self.hwnd_raw);
        let spawning_slot = Arc::clone(&self.spawning);
        let state = Arc::clone(&self.state);
        let tx = self.tx.clone();
        let stop_flag = Arc::clone(&self.stop_flag);
        crate::ui_threads::spawn(move || {
            run_widget_thread(hwnd_slot, spawning_slot, state, tx, stop_flag);
        });
    }

    fn active_hwnd(&self) -> Option<HWND> {
        let raw = self.hwnd_raw.load(Ordering::Acquire);
        if raw != 0 {
            let hwnd = HWND(raw as *mut _);
            unsafe {
                if IsWindow(hwnd).as_bool() {
                    return Some(hwnd);
                }
            }
            let _ = self.hwnd_raw.compare_exchange(raw, 0, Ordering::AcqRel, Ordering::Acquire);
        }
        None
    }

    fn post_if_open(&self, msg: u32, wparam: usize, lparam: isize) -> bool {
        if let Some(hwnd) = self.active_hwnd() {
            unsafe {
                let _ = PostMessageW(hwnd, msg, WPARAM(wparam), LPARAM(lparam));
            }
            true
        } else {
            false
        }
    }

    pub fn toggle_visible(&self) {
        if self.active_hwnd().is_some() {
            let _ = self.post_if_open(WM_W_QUIT, 0, 0);
        } else {
            self.open_thread();
        }
    }

    pub fn set_page(&self, page: u8) {
        let p = page.min(4);
        if !self.post_if_open(WM_W_SET_PAGE, p as usize, 0) {
            let prefs = WidgetPrefs::update(|prefs| {
                prefs.page = p;
                prefs.mode = p;
            });
            sync_prefs_to_shared(&self.state, &prefs, false);
        }
    }

    pub fn set_active_face(&self, face: u8) {
        let f = face.min(3);
        if !self.post_if_open(WM_W_SET_FACE, f as usize, 0) {
            let prefs = WidgetPrefs::update(|prefs| {
                prefs.active_face = f;
            });
            sync_prefs_to_shared(&self.state, &prefs, false);
        }
    }

    pub fn set_idle_dim(&self, dim: bool) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).idle_dimmed = dim;
        self.post_if_open(WM_W_DIM, 0, 0);
    }

    pub fn set_brightness(&self, pct: u8) {
        let b = pct.clamp(15, 100);
        if !self.post_if_open(WM_W_SET_BL, b as usize, 0) {
            let prefs = WidgetPrefs::update(|prefs| {
            prefs.brightness = b;
            });
            sync_prefs_to_shared(&self.state, &prefs, false);
        }
    }

    pub fn toggle_topmost(&self) {
        if !self.post_if_open(WM_W_TOGGLE_TOP, 0, 0) {
            let prefs = WidgetPrefs::update(|prefs| {
            prefs.topmost = !prefs.topmost;
            });
            sync_prefs_to_shared(&self.state, &prefs, false);
        }
    }

    pub fn set_click_through(&self, on: bool) {
        if !self.post_if_open(WM_W_SET_CLICKTHROUGH, if on { 1 } else { 0 }, 0) {
            WidgetPrefs::update(|p| p.click_through = on);
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.widget_click_through = on;
        }
    }

    pub fn set_opacity(&self, pct: u8) {
        let opa = pct.clamp(55, 100);
        if !self.post_if_open(WM_W_SET_OPACITY, opa as usize, 0) {
            let prefs = WidgetPrefs::update(|prefs| {
            prefs.opacity = opa;
            });
            sync_prefs_to_shared(&self.state, &prefs, false);
        }
    }

    pub fn set_accent(&self, rgb: u32) {
        let col = rgb & 0x00FF_FFFF;
        if !self.post_if_open(WM_W_SET_ACCENT, col as usize, 0) {
            let prefs = WidgetPrefs::update(|prefs| {
            prefs.accent_rgb = col;
            });
            sync_prefs_to_shared(&self.state, &prefs, false);
        }
    }

    pub fn set_alerts(&self, cpu_c: u8, gpu_c: u8) {
        let c = cpu_c.clamp(60, 100);
        let g = gpu_c.clamp(60, 100);
        let packed = ((c as usize) << 8) | (g as usize);
        if !self.post_if_open(WM_W_SET_ALERTS, packed, 0) {
            let prefs = WidgetPrefs::update(|prefs| {
            prefs.cpu_alert_c = c;
            prefs.gpu_alert_c = g;
            });
            sync_prefs_to_shared(&self.state, &prefs, false);
        }
    }

    pub fn set_light_theme(&self, light: bool) {
        if !self.post_if_open(WM_W_SET_LIGHT, if light { 1 } else { 0 }, 0) {
            WidgetPrefs::save_light_theme(light);
        }
    }

    pub fn notify_sample(&self) {
        let _ = self.post_if_open(WM_W_WAKE, 0, 0);
    }

    pub fn set_session_locked(&self, locked: bool) {
        let _ = self.post_if_open(WM_W_LOCKED, if locked { 1 } else { 0 }, 0);
    }

    pub fn quit(&self) {
        let _ = self.post_if_open(WM_W_QUIT, 0, 0);
    }
}

/// Deferred Win32 side-effects executed strictly AFTER releasing `WIDGET_RT` RefCell borrow.
/// Prevents any Win32 re-entrant callback (`WM_SIZE`, `WM_PAINT`, `WM_TIMER`) from double-borrowing.
#[derive(Default)]
struct WinAction {
    move_rect: Option<(i32, i32, i32, i32)>,
    show: Option<bool>,
    close: bool,
    topmost: Option<bool>,
    click_through: Option<bool>,
    opacity: Option<u8>,
    capture: Option<bool>,
    invalidate: bool,
}

unsafe fn apply_win_action(hwnd: HWND, act: WinAction) {
    if act.close {
        let _ = DestroyWindow(hwnd);
        return;
    }
    if let Some(cap) = act.capture {
        if cap {
            let _ = SetCapture(hwnd);
        } else {
            let _ = ReleaseCapture();
        }
    }
    if let Some((x, y, w, h)) = act.move_rect {
        let _ = MoveWindow(hwnd, x, y, w, h, true);
    }
    if let Some(vis) = act.show {
        let _ = ShowWindow(hwnd, if vis { SW_SHOW } else { SW_HIDE });
        // Only tick at 15Hz while the desktop widget is visible; idle at 1Hz when hidden.
        SetTimer(hwnd, TIMER_RENDER_ID, if vis { 66 } else { 1000 }, None);
    }
    if let Some(top) = act.topmost {
        let z = if top { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(hwnd, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    if let Some(ct) = act.click_through {
        let mut ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ct {
            ex |= WS_EX_TRANSPARENT.0;
        } else {
            ex &= !WS_EX_TRANSPARENT.0;
        }
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
        // Preserve Z-order (SWP_NOZORDER) and avoid SWP_FRAMECHANGED DWM surface churn.
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
    if let Some(opa) = act.opacity {
        let alpha = ((opa as f32 / 100.0) * 255.0).round().clamp(120.0, 255.0) as u8;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
    if act.invalidate {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

struct WidgetRuntime {
    hwnd: HWND,
    hwnd_slot: Arc<AtomicIsize>,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    prefs: WidgetPrefs,
    visible: bool,
    renderer: MonolithRenderer,
    smooth: SmoothTelemetry,
    last_tick: Instant,
    last_painted_sample: u64,
    last_sample_count: u64,
    last_audio: crate::audio_engine::AudioTelemetry,
    dragging_slider: bool,
    in_menu: bool,
    dirty_save_since: Option<Instant>,
    timer_active: bool,
    session_locked: bool,
    telemetry_paint: bool,
}

thread_local! {
    static WIDGET_RT: RefCell<Option<WidgetRuntime>> = const { RefCell::new(None) };
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl WidgetRuntime {
    fn sync_shared_flags(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.widget_visible = self.visible;
            st.widget_topmost = self.prefs.topmost;
            st.widget_click_through = self.prefs.click_through;
            st.widget_page = self.prefs.page;
            st.device_mode = self.prefs.mode;
            st.widget_active_face = self.prefs.active_face;
            st.widget_brightness = self.prefs.brightness;
            st.widget_opacity = self.prefs.opacity;
            st.accent_rgb = self.prefs.accent_rgb;
            st.cpu_alert_c = self.prefs.cpu_alert_c;
            st.gpu_alert_c = self.prefs.gpu_alert_c;
        }
    }

    fn plan_visible(&mut self, vis: bool) -> WinAction {
        if !vis {
            self.visible = false;
            self.flush_dirty_save_if_ready(true);
            self.sync_shared_flags();
            return WinAction {
                close: true,
                ..Default::default()
            };
        }
        self.visible = true;
        self.sync_shared_flags();
        WinAction {
            show: Some(true),
            topmost: Some(self.prefs.topmost),
            invalidate: true,
            ..Default::default()
        }
    }

    fn plan_page(&mut self, page: u8, notify_host: bool) -> WinAction {
        let p = page.min(4);
        self.prefs.page = p;
        self.prefs.mode = p;
        self.prefs.save();
        self.sync_shared_flags();
        if notify_host {
            let _ = self.tx.send(ControlCmd::SetMode(p));
        }
        WinAction {
            invalidate: true,
            ..Default::default()
        }
    }

    fn plan_active_face(&mut self, face: u8, notify_host: bool) -> WinAction {
        let f = face.min(3);
        self.prefs.active_face = f;
        self.prefs.save();
        self.sync_shared_flags();
        if notify_host {
            let _ = self.tx.send(ControlCmd::SetPage(f));
        }
        WinAction {
            invalidate: true,
            ..Default::default()
        }
    }

    fn ensure_timer(&mut self) {
        if self.session_locked { return; }
        if !self.timer_active {
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_RENDER_ID, 66, None);
            }
            self.timer_active = true;
        }
    }

    fn sleep_timer(&mut self) {
        if self.timer_active {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_RENDER_ID);
            }
            self.timer_active = false;
        }
    }

    fn mark_dirty_save(&mut self) {
        self.dirty_save_since = Some(Instant::now());
        self.ensure_timer();
    }

    fn flush_dirty_save_if_ready(&mut self, force: bool) {
        if let Some(since) = self.dirty_save_since {
            if force || since.elapsed() >= Duration::from_millis(400) {
                self.dirty_save_since = None;
                self.prefs.save();
            }
        }
    }

    fn plan_brightness(&mut self, pct: u8, notify_host: bool) -> WinAction {
        let b = pct.clamp(15, 100);
        self.prefs.brightness = b;
        self.mark_dirty_save();
        self.sync_shared_flags();
        if notify_host {
            let _ = self.tx.send(ControlCmd::SetBrightness(b));
        }
        WinAction {
            invalidate: true,
            ..Default::default()
        }
    }

    fn plan_resize(&mut self, new_w: i32) -> WinAction {
        let mut rc = RECT::default();
        let mon_rc = unsafe {
            let _ = GetWindowRect(self.hwnd, &mut rc);
            let hmon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                mi.rcWork
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: GetSystemMetrics(SM_CXSCREEN),
                    bottom: GetSystemMetrics(SM_CYSCREEN),
                }
            }
        };
        let mon_w = (mon_rc.right - mon_rc.left).max(640);
        let mon_h = (mon_rc.bottom - mon_rc.top).max(480);
        let max_w_for_scr = (((mon_h - 32).max(400) as f64) * (LOGICAL_W as f64) / (LOGICAL_H as f64))
            .floor() as i32;
        let max_w = max_w_for_scr.clamp(160, 420);
        let w = new_w.clamp(150, max_w);
        let h = WidgetPrefs::height_for_width(w);

        let mut x = rc.left;
        let mon_mid_x = mon_rc.left + mon_w / 2;
        if rc.left + (rc.right - rc.left) / 2 > mon_mid_x {
            x = rc.right - w;
        }
        let max_x = (mon_rc.right - w).max(mon_rc.left);
        let max_y = (mon_rc.bottom - h).max(mon_rc.top);
        let x = x.clamp(mon_rc.left, max_x);
        let y = rc.top.clamp(mon_rc.top, max_y);

        self.prefs.x = x;
        self.prefs.y = y;
        self.prefs.width = w;
        self.prefs.has_saved_pos = true;
        self.mark_dirty_save();

        WinAction {
            move_rect: Some((x, y, w, h)),
            invalidate: true,
            ..Default::default()
        }
    }

    fn client_to_logical(&self, mx: i32, my: i32) -> (f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let w = (rc.right - rc.left).max(1) as f32;
        let h = (rc.bottom - rc.top).max(1) as f32;
        let scale = (w / LOGICAL_W).min(h / LOGICAL_H);
        let ox = (w - LOGICAL_W * scale) * 0.5;
        let oy = (h - LOGICAL_H * scale) * 0.5;
        ((mx as f32 - ox) / scale, (my as f32 - oy) / scale)
    }

    fn handle_paint_inner(&mut self) {
        if self.session_locked { return; }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let w = (rc.right - rc.left).max(1) as u32;
        let h = (rc.bottom - rc.top).max(1) as u32;

        let st = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (hist_cpu, hist_gpu) = self.smooth.copy_history();
        let snap = RenderSnapshot {
            clock: crate::widget_state::local_clock(),
            smooth: self.smooth.smooth,
            hist_cpu,
            hist_gpu,
            page: self.prefs.page,
            active_face: self.prefs.active_face,
            brightness: if st.idle_dimmed { self.prefs.brightness.min(35) } else { self.prefs.brightness },
            accent_rgb: self.prefs.accent_rgb,
            light_theme: self.prefs.light_theme,
            cpu_alert_c: self.prefs.cpu_alert_c as f32,
            gpu_alert_c: self.prefs.gpu_alert_c as f32,
            cpu_short: st.cpu_short,
            cpu_full: st.cpu_full,
            gpu_short: st.gpu_short,
            gpu_full: st.gpu_full,
            demo_mode: st.demo_mode,
            has_data: st.sampled_at.is_some_and(|t| t.elapsed() < Duration::from_secs(7)),
            cpu_source: st.cpu_source,
            gpu_source: st.gpu_source,
            usb_port: st.connected_port,
            sample_count: st.sample_count,
            audio: st.audio,
            pad: st.pad,
        };

        let force_full = !std::mem::replace(&mut self.telemetry_paint, false);
        if self.renderer.render(self.hwnd, w, h, &snap, force_full) && self.last_sample_count == st.sample_count && self.last_painted_sample != st.sample_count {
            if let Some(t)=st.sampled_at {
                st.timings.lock().unwrap_or_else(|e|e.into_inner()).painted.push(t.elapsed());
            }
            self.last_painted_sample = st.sample_count;
        }
    }

    fn handle_tick(&mut self) -> bool {
        if self.session_locked { self.sleep_timer(); return false; }
        self.flush_dirty_save_if_ready(false);
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;

        let (raw, sample_count, audio_changed) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let ac = self.prefs.page == 1 && st.audio != self.last_audio;
            if ac {
                self.last_audio = st.audio.clone();
            }
            (st.metrics, st.sample_count, ac)
        };
        let has_data = sample_count > 0;
        let sample_bumped = sample_count != self.last_sample_count;
        if sample_bumped {
            self.last_sample_count = sample_count;
        }
        let changed = self.smooth.tick(&raw, has_data, dt);
        if !changed && !audio_changed && self.prefs.page != 1 && self.dirty_save_since.is_none() {
            // Completely settled: stop the 15Hz timer so the UI thread sleeps at 0Hz until WM_W_WAKE
            self.sleep_timer();
            if self.visible && self.prefs.page == 2 {
                // A clock needs a second tick even at sub-Hz telemetry rates.
                unsafe { SetTimer(self.hwnd, TIMER_RENDER_ID, 1000, None); }
                self.timer_active = true;
            }
        }
        self.visible && !self.in_menu && (changed || sample_bumped || audio_changed || matches!(self.prefs.page, 2 | 3))
    }

    /// Returns `(hit_interactive_control, action)`.
    fn handle_left_down(&mut self, mx: i32, my: i32) -> (bool, WinAction) {
        let (lx, ly) = self.client_to_logical(mx, my);

        // 1. Bottom 5-Mode Dock (MON | AUD | GAL | PAD | LIF)
        if ly >= LOGICAL_H - 76.0 {
            let tab = ((lx / (LOGICAL_W / 5.0)).floor() as i32).clamp(0, 4) as u8;
            if tab == 0 && self.prefs.page == 0 {
                let next_face = (self.prefs.active_face + 1) % 4;
                return (true, self.plan_active_face(next_face, true));
            }
            return (true, self.plan_page(tab, true));
        }

        // 2. Interactive Hi-Fi Audio controls on Mode 1 (AUD)
        if self.prefs.page == 1 {
            let cy = ly - HEADER_H;
            // Transport console (y: 1235..1350): PREV (32..140), PLAY disc (164..276), NEXT (300..408)
            if (1235.0..=1352.0).contains(&cy) {
                if (32.0..=142.0).contains(&lx) {
                    let _ = self.tx.send(ControlCmd::DeviceAction("MEDIA_PREV".into()));
                    return (true, WinAction { invalidate: true, ..Default::default() });
                }
                if (162.0..=278.0).contains(&lx) {
                    let _ = self.tx.send(ControlCmd::DeviceAction("MEDIA_PLAY_PAUSE".into()));
                    return (true, WinAction { invalidate: true, ..Default::default() });
                }
                if (298.0..=408.0).contains(&lx) {
                    let _ = self.tx.send(ControlCmd::DeviceAction("MEDIA_NEXT".into()));
                    return (true, WinAction { invalidate: true, ..Default::default() });
                }
            }
            // Mute chip (x: 316..412, y: 1400..1442)
            if (316.0..=412.0).contains(&lx) && (1400.0..=1442.0).contains(&cy) {
                let _ = self.tx.send(ControlCmd::DeviceAction("VOL_MUTE".into()));
                return (true, WinAction { invalidate: true, ..Default::default() });
            }
            // Master volume potentiometer (x: 24..416, y: 1656..1716)
            if (24.0..=416.0).contains(&lx) && (1656.0..=1716.0).contains(&cy) {
                self.dragging_slider = true;
                let frac = ((lx - 32.0) / 376.0).clamp(0.0, 1.0);
                let pct = (frac * 100.0).round() as u8;
                let _ = self.tx.send(ControlCmd::DeviceAction(format!("VOL_SET,{pct}")));
                return (true, WinAction { capture: Some(true), invalidate: true, ..Default::default() });
            }
        }

        // 3. Interactive 2x5 Macro Pad on Mode 3 (PAD) — seamless hairline grid (x: 32..408, y: 468..1628)
        if self.prefs.page == 3 {
            let cy = ly - HEADER_H;
            let profile = self.state.lock().unwrap_or_else(|e| e.into_inner()).pad.profile;
            let defs = crate::macro_pad::pad_profile_slots(profile);
            for (i, def) in defs.iter().enumerate() {
                let col = (i % 2) as f32;
                let row = (i / 2) as f32;
                let bx = 32.0 + col * 188.0;
                let by = 468.0 + row * 232.0;
                if lx >= bx && lx <= bx + 188.0 && cy >= by && cy <= by + 232.0 {
                    if !def.custom && def.action == "LOCAL_THEME" {
                        let next = !self.prefs.light_theme;
                        self.prefs.light_theme = next;
                        self.mark_dirty_save();
                        self.sync_shared_flags();
                        let _ = self.tx.send(ControlCmd::SetLightTheme(next));
                        return (true, WinAction { invalidate: true, ..Default::default() });
                    } else if !def.custom && def.action == "LOCAL_SLEEP" {
                        return (true, self.plan_visible(false));
                    } else if def.custom {
                        let _ = self.tx.send(ControlCmd::DeviceAction(format!("PAD_SLOT,{i}")));
                        return (true, WinAction { invalidate: true, ..Default::default() });
                    } else {
                        let _ = self.tx.send(ControlCmd::DeviceAction(def.action.into()));
                        return (true, WinAction { invalidate: true, ..Default::default() });
                    }
                }
            }
        }

        (false, WinAction::default())
    }
}

unsafe fn show_context_menu(hwnd: HWND, page: u8, topmost: bool, opacity: u8) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let f_flag = |i: u8| if page == i { MF_STRING | MF_CHECKED } else { MF_STRING };

    let _ = AppendMenuW(menu, MF_STRING, WCMD_OPEN_STUDIO, windows::core::PCWSTR(to_wide("打开控制中心 (Monolith Studio)").as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());

    let _ = AppendMenuW(menu, f_flag(0), WCMD_PAGE_0, windows::core::PCWSTR(to_wide("01 · 硬件监控 (MON)").as_ptr()));
    let _ = AppendMenuW(menu, f_flag(1), WCMD_PAGE_1, windows::core::PCWSTR(to_wide("02 · 声学频谱 + Hi-Fi (AUD)").as_ptr()));
    let _ = AppendMenuW(menu, f_flag(2), WCMD_PAGE_2, windows::core::PCWSTR(to_wide("03 · 艺术画廊 (GAL)").as_ptr()));
    let _ = AppendMenuW(menu, f_flag(3), WCMD_PAGE_3, windows::core::PCWSTR(to_wide("04 · 工业按键 (PAD)").as_ptr()));
    let _ = AppendMenuW(menu, f_flag(4), WCMD_PAGE_4, windows::core::PCWSTR(to_wide("05 · 像素生态 (LIF)").as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());

    let top_flag = if topmost { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, top_flag, WCMD_TOPMOST, windows::core::PCWSTR(to_wide("始终置顶 (Always on Top)").as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, WCMD_CLICKTHROUGH, windows::core::PCWSTR(to_wide("开启鼠标穿透（可在控制中心或右键托盘解锁）").as_ptr()));

    if let Ok(opa_menu) = CreatePopupMenu() {
        let o_flag = |v: u8| if opacity == v { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(opa_menu, o_flag(100), WCMD_OPA_100, windows::core::PCWSTR(to_wide("100%（纯黑不透明）").as_ptr()));
        let _ = AppendMenuW(opa_menu, o_flag(92), WCMD_OPA_92, windows::core::PCWSTR(to_wide("92%（微透玻璃感）").as_ptr()));
        let _ = AppendMenuW(opa_menu, o_flag(82), WCMD_OPA_82, windows::core::PCWSTR(to_wide("82%（半透悬浮）").as_ptr()));
        let _ = AppendMenuW(opa_menu, o_flag(70), WCMD_OPA_70, windows::core::PCWSTR(to_wide("70%（轻透融入）").as_ptr()));
        let _ = AppendMenuW(menu, MF_POPUP, opa_menu.0 as usize, windows::core::PCWSTR(to_wide("窗口不透明度").as_ptr()));
    }

    let _ = AppendMenuW(menu, MF_STRING, WCMD_RESET_SIZE, windows::core::PCWSTR(to_wide("重置默认尺寸 (216×943)").as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, WCMD_HIDE, windows::core::PCWSTR(to_wide("隐藏桌面副屏（后台继续运行）").as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
}

unsafe extern "system" fn widget_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // ALWAYS BeginPaint + EndPaint unconditionally so Win32 never infinite-loops on WM_PAINT.
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            WIDGET_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        rt.handle_paint_inner();
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_RENDER_ID {
                let need_inv = WIDGET_RT.with(|cell| {
                    cell.try_borrow_mut()
                        .ok()
                        .and_then(|mut g| {
                            let rt = g.as_mut()?;
                            let inv = rt.handle_tick();
                            if inv {
                                rt.telemetry_paint = true;
                            }
                            Some(inv)
                        })
                        .unwrap_or(false)
                });
                if need_inv {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_W_WAKE => {
            let need_inv = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.ensure_timer();
                        let inv = rt.handle_tick();
                        if inv {
                            rt.telemetry_paint = true;
                        }
                        Some(inv)
                    })
                    .unwrap_or(false)
            });
            if need_inv {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mx = (lparam.0 & 0xFFFF) as i16 as i32;
            let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (handled, act) = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().map(|rt| rt.handle_left_down(mx, my)))
                    .unwrap_or((false, WinAction::default()))
            });
            apply_win_action(hwnd, act);

            if !handled {
                let _ = ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    WIDGET_RT.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(rt) = guard.as_mut() {
                                rt.prefs.x = rc.left;
                                rt.prefs.y = rc.top;
                                rt.prefs.has_saved_pos = true;
                                rt.prefs.save();
                            }
                        }
                    });
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mx = (lparam.0 & 0xFFFF) as i16 as i32;
            let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let act = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        if rt.dragging_slider && rt.prefs.page == 1 {
                            let (lx, _) = rt.client_to_logical(mx, my);
                            let frac = ((lx - 32.0) / 376.0).clamp(0.0, 1.0);
                            let pct = (frac * 100.0).round() as u8;
                            let _ = rt.tx.send(ControlCmd::DeviceAction(format!("VOL_SET,{pct}")));
                            Some(WinAction { invalidate: true, ..Default::default() })
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default()
            });
            apply_win_action(hwnd, act);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let act = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        if rt.dragging_slider {
                            rt.dragging_slider = false;
                            Some(WinAction {
                                capture: Some(false),
                                ..Default::default()
                            })
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default()
            });
            apply_win_action(hwnd, act);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            WIDGET_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        rt.dragging_slider = false;
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            let step = if delta > 0 { 16 } else { -16 };
            let act = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let next_w = rt.prefs.width + step;
                        Some(rt.plan_resize(next_w))
                    })
                    .unwrap_or_default()
            });
            apply_win_action(hwnd, act);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let menu_info = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut().ok().and_then(|mut g| {
                    let rt = g.as_mut()?;
                    rt.in_menu = true;
                    Some((rt.prefs.page, rt.prefs.topmost, rt.prefs.opacity))
                })
            });
            if let Some((page, topmost, opacity)) = menu_info {
                show_context_menu(hwnd, page, topmost, opacity);
                WIDGET_RT.with(|cell| {
                    if let Ok(mut g) = cell.try_borrow_mut() {
                        if let Some(rt) = g.as_mut() {
                            rt.in_menu = false;
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            let act = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let a = match vk {
                            0x25 if rt.prefs.page > 0 => {
                                let p = rt.prefs.page - 1;
                                rt.plan_page(p, true)
                            }
                            0x27 if rt.prefs.page < 4 => {
                                let p = rt.prefs.page + 1;
                                rt.plan_page(p, true)
                            }
                            0x31..=0x35 => rt.plan_page((vk - 0x31) as u8, true),
                            0x54 => {
                                rt.prefs.topmost = !rt.prefs.topmost;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction {
                                    topmost: Some(rt.prefs.topmost),
                                    ..Default::default()
                                }
                            }
                            0x1B => rt.plan_visible(false),
                            _ => WinAction::default(),
                        };
                        Some(a)
                    })
                    .unwrap_or_default()
            });
            apply_win_action(hwnd, act);
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            let act = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let a = match cmd {
                            WCMD_PAGE_0 => rt.plan_page(0, true),
                            WCMD_PAGE_1 => rt.plan_page(1, true),
                            WCMD_PAGE_2 => rt.plan_page(2, true),
                            WCMD_PAGE_3 => rt.plan_page(3, true),
                            WCMD_PAGE_4 => rt.plan_page(4, true),
                            WCMD_TOPMOST => {
                                rt.prefs.topmost = !rt.prefs.topmost;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction {
                                    topmost: Some(rt.prefs.topmost),
                                    ..Default::default()
                                }
                            }
                            WCMD_CLICKTHROUGH => {
                                rt.prefs.click_through = true;
                                WidgetPrefs::update(|p| p.click_through = true);
                                rt.sync_shared_flags();
                                WinAction {
                                    click_through: Some(true),
                                    ..Default::default()
                                }
                            }
                            WCMD_OPA_100 => {
                                rt.prefs.opacity = 100;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction { opacity: Some(100), ..Default::default() }
                            }
                            WCMD_OPA_92 => {
                                rt.prefs.opacity = 92;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction { opacity: Some(92), ..Default::default() }
                            }
                            WCMD_OPA_82 => {
                                rt.prefs.opacity = 82;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction { opacity: Some(82), ..Default::default() }
                            }
                            WCMD_OPA_70 => {
                                rt.prefs.opacity = 70;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction { opacity: Some(70), ..Default::default() }
                            }
                            WCMD_RESET_SIZE => rt.plan_resize(216),
                            WCMD_OPEN_STUDIO => {
                                let _ = AllowSetForegroundWindow(ASFW_ANY);
                                let _ = rt.tx.send(ControlCmd::OpenStudio);
                                WinAction::default()
                            }
                            WCMD_HIDE => rt.plan_visible(false),
                            _ => WinAction::default(),
                        };
                        Some(a)
                    })
                    .unwrap_or_default()
            });
            apply_win_action(hwnd, act);
            LRESULT(0)
        }
        WM_W_SHOW | WM_W_HIDE | WM_W_TOGGLE | WM_W_SET_PAGE | WM_W_SET_FACE | WM_W_SET_BL | WM_W_TOGGLE_TOP
        | WM_W_SET_CLICKTHROUGH | WM_W_SET_OPACITY | WM_W_SET_ACCENT | WM_W_SET_ALERTS
        | WM_W_SET_LIGHT => {
            let act = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let a = match msg {
                            WM_W_SHOW => rt.plan_visible(true),
                            WM_W_HIDE => rt.plan_visible(false),
                            WM_W_TOGGLE => {
                                let next = !rt.visible;
                                rt.plan_visible(next)
                            }
                            WM_W_SET_PAGE => rt.plan_page(wparam.0 as u8, false),
                            WM_W_SET_FACE => rt.plan_active_face(wparam.0 as u8, false),
                            WM_W_SET_BL => rt.plan_brightness(wparam.0 as u8, false),
                            WM_W_TOGGLE_TOP => {
                                rt.prefs.topmost = !rt.prefs.topmost;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction {
                                    topmost: Some(rt.prefs.topmost),
                                    ..Default::default()
                                }
                            }
                            WM_W_SET_CLICKTHROUGH => {
                                let on = wparam.0 != 0;
                                rt.prefs.click_through = on;
                                WidgetPrefs::update(|p| p.click_through = on);
                                rt.sync_shared_flags();
                                WinAction {
                                    click_through: Some(on),
                                    ..Default::default()
                                }
                            }
                            WM_W_SET_OPACITY => {
                                let opa = (wparam.0 as u8).clamp(55, 100);
                                rt.prefs.opacity = opa;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction {
                                    opacity: Some(opa),
                                    ..Default::default()
                                }
                            }
                            WM_W_SET_ACCENT => {
                                rt.prefs.accent_rgb = (wparam.0 as u32) & 0x00FF_FFFF;
                                rt.prefs.save();
                                rt.sync_shared_flags();
                                WinAction {
                                    invalidate: true,
                                    ..Default::default()
                                }
                            }
                            WM_W_SET_ALERTS => {
                                rt.prefs.cpu_alert_c = ((wparam.0 >> 8) as u8).clamp(60, 100);
                                rt.prefs.gpu_alert_c = ((wparam.0 & 0xFF) as u8).clamp(60, 100);
                                rt.mark_dirty_save();
                                rt.sync_shared_flags();
                                WinAction {
                                    invalidate: true,
                                    ..Default::default()
                                }
                            }
                            WM_W_SET_LIGHT => {
                                rt.prefs.light_theme = wparam.0 != 0;
                                rt.mark_dirty_save();
                                rt.sync_shared_flags();
                                WinAction {
                                    invalidate: true,
                                    ..Default::default()
                                }
                            }
                            _ => WinAction::default(),
                        };
                        Some(a)
                    })
                    .unwrap_or_default()
            });
            apply_win_action(hwnd, act);
            LRESULT(0)
        }
        WM_W_DIM => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_W_LOCKED => {
            let locked = wparam.0 != 0;
            let need_inv = WIDGET_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.session_locked = locked;
                        if locked {
                            rt.sleep_timer();
                            Some(false)
                        } else if rt.visible {
                            rt.ensure_timer();
                            Some(true)
                        } else {
                            Some(false)
                        }
                    })
                    .unwrap_or(false)
            });
            if need_inv {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_W_QUIT => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            WIDGET_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        rt.flush_dirty_save_if_ready(true);
                        rt.visible = false;
                        rt.sync_shared_flags();
                        rt.hwnd_slot.store(0, Ordering::Release);
                    }
                    *guard = None;
                }
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run_widget_thread(
    hwnd_slot: Arc<AtomicIsize>,
    spawning_slot: Arc<AtomicBool>,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    _stop_flag: Arc<AtomicBool>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let Ok(renderer) = MonolithRenderer::new() else {
            spawning_slot.store(false, Ordering::Release);
            CoUninitialize();
            return;
        };

        let cls_name = w!("CaseSubscreenMonolithWidget");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(widget_wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: cls_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let mut prefs = WidgetPrefs::load();
        prefs.click_through = state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .widget_click_through;
        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let max_w_for_scr = (((scr_h - 32).max(400) as f64) * (LOGICAL_W as f64) / (LOGICAL_H as f64))
            .floor() as i32;
        prefs.width = prefs.width.clamp(150, max_w_for_scr.clamp(160, 420));
        let w = prefs.width;
        let h = WidgetPrefs::height_for_width(w);
        if !prefs.has_saved_pos {
            prefs.x = (scr_w - w - 28).max(16);
            prefs.y = ((scr_h - h) / 2).max(16);
        } else {
            let saved = RECT {left:prefs.x, top:prefs.y,right:prefs.x.saturating_add(w),bottom:prefs.y.saturating_add(h)};
            let monitor = windows::Win32::Graphics::Gdi::MonitorFromRect(&saved, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {cbSize:std::mem::size_of::<MONITORINFO>() as u32,..Default::default()};
            if GetMonitorInfoW(monitor,&mut info).as_bool() {
                let area=info.rcWork;
                prefs.x=prefs.x.clamp(area.left,(area.right-w).max(area.left));
                prefs.y=prefs.y.clamp(area.top,(area.bottom-h).max(area.top));
            }
        }

        let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        if prefs.topmost {
            ex_style |= WS_EX_TOPMOST;
        }
        if prefs.click_through {
            ex_style |= WS_EX_TRANSPARENT;
        }

        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            cls_name,
            w!("MONOLITH"),
            WS_POPUP,
            prefs.x,
            prefs.y,
            w,
            h,
            None,
            None,
            None,
            None,
        ) else {
            spawning_slot.store(false, Ordering::Release);
            CoUninitialize();
            return;
        };

        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const _,
            std::mem::size_of_val(&corner_pref) as u32,
        );

        let init_opacity = prefs.opacity;
        let init_topmost = prefs.topmost;

        let runtime = WidgetRuntime {
            hwnd,
            hwnd_slot: Arc::clone(&hwnd_slot),
            state,
            tx,
            prefs,
            visible: true,
            renderer,
            smooth: SmoothTelemetry::new(),
            last_tick: Instant::now(),
            last_painted_sample: 0,
            last_sample_count: 0,
            last_audio: Default::default(),
            dragging_slider: false,
            in_menu: false,
            dirty_save_since: None,
            timer_active: true,
            session_locked: false,
            telemetry_paint: false,
        };
        runtime.sync_shared_flags();

        WIDGET_RT.with(|cell| {
            *cell.borrow_mut() = Some(runtime);
        });

        apply_win_action(
            hwnd,
            WinAction {
                opacity: Some(init_opacity),
                topmost: Some(init_topmost),
                show: Some(true),
                invalidate: true,
                ..Default::default()
            },
        );

        hwnd_slot.store(hwnd.0 as isize, Ordering::Release);
        spawning_slot.store(false, Ordering::Release);
        SetTimer(hwnd, TIMER_RENDER_ID, 66, None);

        let mut msg = MSG::default();
        if crate::ui_threads::closing() { let _ = PostMessageW(hwnd, WM_W_QUIT, WPARAM(0), LPARAM(0)); }
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = hwnd_slot.compare_exchange(hwnd.0 as isize, 0, Ordering::AcqRel, Ordering::Acquire);
        WIDGET_RT.with(|cell| {
            if let Ok(mut g) = cell.try_borrow_mut() {
                *g = None;
            }
        });
        CoUninitialize();
    }
}
