use crate::d2d_loader::{
    create_d2d_factory_single_threaded, create_dwrite_factory_shared,
};
use crate::desktop_widget::WidgetHandle;
use crate::serial_link::list_com_ports;
use crate::sys_info::is_elevated;
use crate::taskbar_pixel::{TaskbarHandle, TASKBAR_STYLE_NAMES};
use crate::tray::{
    relaunch_elevated_async, run_autostart_script, run_deploy_update_script, ControlCmd,
    SharedState,
};
use crate::widget_state::ACCENT_PRESETS;
use std::cell::RefCell;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use windows::core::{w, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_LIGHT,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetClientRect, GetMessageW, GetSystemMetrics, IsIconic, IsWindow,
    LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
    SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage, ASFW_ANY, HICON, HTCAPTION,
    ICON_BIG, ICON_SMALL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MSG, SM_CXICON,
    SM_CXSCREEN, SM_CXSMICON, SM_CYICON, SM_CYSCREEN, SM_CYSMICON, SW_MINIMIZE, SW_RESTORE,
    SW_SHOW, WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_PAINT, WM_SETICON, WM_SIZE,
    WM_TIMER, WNDCLASSEXW, WS_MINIMIZEBOX, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

const STUDIO_W: f32 = 960.0;
const STUDIO_H: f32 = 688.0;
const TOP_H: f32 = 48.0;
const RAIL_W: f32 = 212.0;

const TIMER_REFRESH_ID: usize = 3001;
const WM_S_QUIT: u32 = WM_APP + 40;
const WM_S_REFRESH: u32 = WM_APP + 43;
const WM_S_FOCUS: u32 = WM_APP + 41;
const WM_S_INVENTORY_READY: u32 = WM_APP + 42;
const WM_S_STATUS: u32 = WM_APP + 44;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const DEFAULT_ESP_IDF_PYTHON: &str =
    r"D:\Tool\Espressif\tools\python_env\idf6.1_py3.12_env\Scripts\python.exe";

fn resolve_esptool_python() -> String {
    if let Ok(env_dir) = std::env::var("IDF_PYTHON_ENV_PATH") {
        let cand = PathBuf::from(env_dir).join("Scripts").join("python.exe");
        if cand.exists() {
            return cand.to_string_lossy().into_owned();
        }
    }
    if Path::new(DEFAULT_ESP_IDF_PYTHON).exists() {
        return DEFAULT_ESP_IDF_PYTHON.to_string();
    }
    if let Ok(rd) = fs::read_dir(r"D:\Tool\Espressif\tools\python_env") {
        let mut envs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        envs.sort();
        envs.reverse();
        for dir in envs {
            let cand = dir.join("Scripts").join("python.exe");
            if cand.exists() {
                return cand.to_string_lossy().into_owned();
            }
        }
    }
    "python.exe".to_string()
}

// Monolith palette tokens
#[inline]
const fn hex_color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

const COL_BG: D2D1_COLOR_F = hex_color(0x060607, 1.0);
const COL_RAIL: D2D1_COLOR_F = hex_color(0x0B0B0D, 1.0);
const COL_SURFACE: D2D1_COLOR_F = hex_color(0x0E0E11, 1.0);
const COL_HOVER: D2D1_COLOR_F = hex_color(0x151519, 1.0);
const COL_ACTIVE: D2D1_COLOR_F = hex_color(0x131317, 1.0);
const COL_RULE: D2D1_COLOR_F = hex_color(0x232328, 1.0);
const COL_RULE_DIM: D2D1_COLOR_F = hex_color(0x18181C, 1.0);
const COL_TRACK: D2D1_COLOR_F = hex_color(0x1D1D22, 1.0);
const COL_WHITE: D2D1_COLOR_F = hex_color(0xF5F5F3, 1.0);
const COL_SILVER: D2D1_COLOR_F = hex_color(0xA6A6A4, 1.0);
const COL_MUTED: D2D1_COLOR_F = hex_color(0x68686C, 1.0);
const COL_DIM: D2D1_COLOR_F = hex_color(0x424246, 1.0);
const COL_RED: D2D1_COLOR_F = hex_color(0xE52521, 1.0);
const COL_GREEN: D2D1_COLOR_F = hex_color(0x22C55E, 1.0);
const COL_AMBER: D2D1_COLOR_F = hex_color(0xF59E0B, 1.0);

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragSlider {
    None,
    CpuAlert,
    GpuAlert,
    Brightness,
}

#[derive(Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

// Layout hitboxes
const BTN_MINIMIZE: RectF = RectF::new(864.0, 0.0, 48.0, TOP_H);
const BTN_CLOSE: RectF = RectF::new(912.0, 0.0, 48.0, TOP_H);

const TAB_RECTS: [RectF; 3] = [
    RectF::new(0.0, 68.0, RAIL_W, 64.0),
    RectF::new(0.0, 132.0, RAIL_W, 64.0),
    RectF::new(0.0, 196.0, RAIL_W, 64.0),
];

// Tab 0 (APPEARANCE) geometry — strict Swiss grid: 240..576 | 18px gutter | 594..930 (total 690px)
fn mode_pill_rect(i: usize) -> RectF {
    RectF::new(594.0 + (i as f32) * 68.0, 60.0, 64.0, 26.0)
}
fn face_rect(i: usize) -> RectF {
    RectF::new(240.0 + (i as f32) * 175.5, 98.0, 163.5, 72.0)
}
fn accent_rect(i: usize) -> RectF {
    RectF::new(240.0 + (i as f32) * 140.0, 220.0, 130.0, 44.0)
}
const SLIDER_CPU_ALERT: RectF = RectF::new(240.0, 334.0, 336.0, 24.0);
const SLIDER_GPU_ALERT: RectF = RectF::new(240.0, 392.0, 336.0, 24.0);
const SLIDER_BRIGHTNESS: RectF = RectF::new(594.0, 334.0, 336.0, 24.0);
fn opacity_rect(i: usize) -> RectF {
    RectF::new(594.0 + (i as f32) * 86.0, 390.0, 78.0, 28.0)
}
// Twin symmetrical 3-row module cards (y = 470..628)
const CARD_TASKBAR: RectF = RectF::new(240.0, 470.0, 336.0, 158.0);
const CARD_STRIP: RectF = RectF::new(594.0, 470.0, 336.0, 158.0);
const TOGGLE_TASKBAR: RectF = RectF::new(241.0, 496.0, 334.0, 44.0);
const TOGGLE_TASKBAR_FS: RectF = RectF::new(241.0, 540.0, 334.0, 44.0);
const BTN_TASKBAR_STYLE: RectF = RectF::new(241.0, 584.0, 334.0, 43.0);
const TOGGLE_STRIP: RectF = RectF::new(595.0, 496.0, 334.0, 44.0);
const TOGGLE_TOPMOST: RectF = RectF::new(595.0, 540.0, 334.0, 44.0);
const TOGGLE_CLICKTHROUGH: RectF = RectF::new(595.0, 584.0, 334.0, 43.0);
const TOGGLE_AUTO_PILOT: RectF = RectF::new(240.0, 646.0, 184.0, 28.0);
const BTN_PAD_PROFILE: RectF = RectF::new(432.0, 646.0, 168.0, 28.0);
const TOGGLE_LIGHT_THEME: RectF = RectF::new(608.0, 646.0, 164.0, 28.0);
const TOGGLE_DEMO: RectF = RectF::new(780.0, 646.0, 150.0, 28.0);

// Tab 1 (DEVICE & LINK) geometry
const BTN_RESCAN_USB: RectF = RectF::new(636.0, 356.0, 294.0, 38.0);
const BTN_ELEVATE_ADMIN: RectF = RectF::new(636.0, 404.0, 294.0, 38.0);
const BTN_UPLOAD_POSTER: RectF = RectF::new(606.0, 466.0, 182.0, 30.0);
const BTN_CLEAR_GALLERY: RectF = RectF::new(796.0, 466.0, 134.0, 30.0);

// Tab 2 (FIRMWARE LAB) geometry
const BTN_REFRESH_PORTS: RectF = RectF::new(798.0, 94.0, 132.0, 34.0);
fn port_pill_rect(i: usize) -> RectF {
    RectF::new(240.0 + (i as f32) * 110.0, 94.0, 102.0, 34.0)
}
const BTN_BACKUP_FLASH: RectF = RectF::new(240.0, 240.0, 336.0, 42.0);
const BTN_RESTORE_FLASH: RectF = RectF::new(594.0, 240.0, 336.0, 42.0);
const BTN_FLASH_MONOLITH: RectF = RectF::new(240.0, 384.0, 690.0, 44.0);
const BTN_UPDATE_INSTALL: RectF = RectF::new(240.0, 544.0, 222.0, 40.0);
const BTN_AUTOSTART_ON: RectF = RectF::new(474.0, 544.0, 222.0, 40.0);
const BTN_AUTOSTART_OFF: RectF = RectF::new(708.0, 544.0, 222.0, 40.0);

#[derive(Clone)]
pub struct StudioHandle {
    hwnd_raw: Arc<AtomicIsize>,
    spawning: Arc<AtomicBool>,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    widget: WidgetHandle,
    taskbar: TaskbarHandle,
}

impl StudioHandle {
    pub fn new(
        state: Arc<Mutex<SharedState>>,
        tx: mpsc::Sender<ControlCmd>,
        widget: WidgetHandle,
        taskbar: TaskbarHandle,
    ) -> Self {
        Self {
            hwnd_raw: Arc::new(AtomicIsize::new(0)),
            spawning: Arc::new(AtomicBool::new(false)),
            state,
            tx,
            widget,
            taskbar,
        }
    }

    /// On-demand launch: posts async focus message to existing Studio window (never blocks caller thread)
    /// or spawns a fresh native Direct2D thread.
    pub fn open_or_focus(&self) {
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        let raw = self.hwnd_raw.load(Ordering::Acquire);
        if raw != 0 {
            let hwnd = HWND(raw as *mut _);
            unsafe {
                if IsWindow(hwnd).as_bool() {
                    let _ = PostMessageW(hwnd, WM_S_FOCUS, WPARAM(0), LPARAM(0));
                    return;
                }
            }
            let _ = self.hwnd_raw.compare_exchange(raw, 0, Ordering::AcqRel, Ordering::Acquire);
        }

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
        let widget = self.widget.clone();
        let taskbar = self.taskbar.clone();

        crate::ui_threads::spawn(move || {
            run_studio_thread(hwnd_slot, spawning_slot, state, tx, widget, taskbar);
        });
    }

    pub fn refresh_inventory(&self) {
        let raw = self.hwnd_raw.load(Ordering::Acquire);
        if raw != 0 { unsafe { let _ = PostMessageW(HWND(raw as _), WM_S_REFRESH, WPARAM(0), LPARAM(0)); } }
    }

    pub fn quit(&self) {
        let raw = self.hwnd_raw.load(Ordering::Acquire);
        if raw != 0 {
            let hwnd = HWND(raw as *mut _);
            unsafe {
                let _ = PostMessageW(hwnd, WM_S_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

struct StudioFonts {
    title: IDWriteTextFormat,
    section: IDWriteTextFormat,
    body_semi: IDWriteTextFormat,
    small: IDWriteTextFormat,
    metric_lg: IDWriteTextFormat,
    mono: IDWriteTextFormat,
    mono_sm: IDWriteTextFormat,
}

struct StudioRenderer {
    text_buffer: std::cell::RefCell<crate::d2d_loader::TextBuffer>,
    d2d: ID2D1Factory,
    #[allow(dead_code)]
    dw: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    fonts: StudioFonts,
}

impl StudioRenderer {
    fn new() -> Result<Self, String> {
        unsafe {
            let d2d: ID2D1Factory = create_d2d_factory_single_threaded()
                .map_err(|e| format!("D2D1CreateFactory: {:?}", e))?;
            let dw: IDWriteFactory = create_dwrite_factory_shared()
                .map_err(|e| format!("DWriteCreateFactory: {:?}", e))?;

            let mk = |family: PCWSTR, size: f32, weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat, String> {
                dw.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
                .map_err(|e| format!("CreateTextFormat: {:?}", e))
            };

            let fonts = StudioFonts {
                title: mk(w!("Segoe UI"), 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                section: mk(w!("Segoe UI"), 11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                body_semi: mk(w!("Segoe UI"), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                small: mk(w!("Segoe UI"), 11.5, DWRITE_FONT_WEIGHT_NORMAL)?,
                metric_lg: mk(w!("Bahnschrift"), 34.0, DWRITE_FONT_WEIGHT_LIGHT)?,
                mono: mk(w!("Consolas"), 12.5, DWRITE_FONT_WEIGHT_NORMAL)?,
                mono_sm: mk(w!("Consolas"), 11.0, DWRITE_FONT_WEIGHT_BOLD)?,
            };

            Ok(Self {
                text_buffer: Default::default(),
            d2d,
                dw,
                rt: None,
                brush: None,
                fonts,
            })
        }
    }

    fn ensure_target(&mut self, hwnd: HWND, w: u32, h: u32) -> bool {
        let w = w.max(1);
        let h = h.max(1);
        if let Some(rt) = &self.rt {
            let cur = unsafe { rt.GetPixelSize() };
            if cur.width != w || cur.height != h {
                if unsafe { rt.Resize(&D2D_SIZE_U { width: w, height: h }) }.is_err() {self.discard_target(); return false}
            }
            return true;
        }
        unsafe {
            // Pure Direct2D SOFTWARE (WARP) + IMMEDIATE present: 0 VRAM, 0 GPU driver interaction,
            // immune to AMD/NVIDIA GPU TDR even when opened alongside fullscreen games or layered widgets.
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 0.0,
                dpiY: 0.0,
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width: w, height: h },
                presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
            };
            match self.d2d.CreateHwndRenderTarget(&rt_props, &hwnd_props) {
                Ok(rt) => {
                    rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                    let Ok(brush) = rt.CreateSolidColorBrush(&COL_WHITE, None) else { return false };
                    self.rt = Some(rt);
                    self.brush = Some(brush);
                    true
                }
                Err(_) => false,
            }
        }
    }

    fn discard_target(&mut self) {
        self.brush = None;
        self.rt = None;
    }

    fn fill_rect(&self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush, r: RectF, c: D2D1_COLOR_F) {
        unsafe {
            b.SetColor(&c);
            rt.FillRectangle(&r.d2d(), b);
        }
    }

    fn stroke_rect(&self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush, r: RectF, c: D2D1_COLOR_F, w: f32) {
        unsafe {
            b.SetColor(&c);
            rt.DrawRectangle(&r.d2d(), b, w, None);
        }
    }

    fn line(&self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush, x1: f32, y1: f32, x2: f32, y2: f32, c: D2D1_COLOR_F, w: f32) {
        unsafe {
            b.SetColor(&c);
            rt.DrawLine(
                D2D_POINT_2F { x: x1, y: y1 },
                D2D_POINT_2F { x: x2, y: y2 },
                b,
                w,
                None,
            );
        }
    }

    fn text(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        fmt: &IDWriteTextFormat,
        s: &str,
        r: RectF,
        c: D2D1_COLOR_F,
        align: Align,
        v_center: bool,
    ) {
        let mut buffer = self.text_buffer.borrow_mut();
        let wide = buffer.encode(s);
        unsafe {
            let _ = fmt.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = fmt.SetParagraphAlignment(if v_center {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            });
            b.SetColor(&c);
            rt.DrawText(
                wide,
                fmt,
                &r.d2d(),
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn draw_view(&mut self, hwnd: HWND, w: u32, h: u32, rt_state: &StudioView<'_>, st: &SharedState) {
        if !self.ensure_target(hwnd, w, h) {
            return;
        }
        let Some(rt) = self.rt.clone() else { return };
        let Some(b) = self.brush.clone() else { return };

        let accent = hex_color(st.accent_rgb, 1.0);
        let accent_soft = hex_color(st.accent_rgb, 0.09);
        let hover = rt_state.hover;

        unsafe {
            rt.BeginDraw();
            let dip = rt.GetSize();
            let sx = dip.width / STUDIO_W;
            let sy = dip.height / STUDIO_H;
            rt.SetTransform(&Matrix3x2 {
                M11: sx,
                M12: 0.0,
                M21: 0.0,
                M22: sy,
                M31: 0.0,
                M32: 0.0,
            });
            rt.Clear(Some(&COL_BG));
        }

        // Left rail + top bar background
        self.fill_rect(&rt, &b, RectF::new(0.0, 0.0, RAIL_W, STUDIO_H), COL_RAIL);
        self.fill_rect(&rt, &b, RectF::new(RAIL_W, 0.0, STUDIO_W - RAIL_W, TOP_H), COL_BG);

        // Structural hairlines
        self.line(&rt, &b, 0.0, TOP_H, STUDIO_W, TOP_H, COL_RULE, 1.0);
        self.line(&rt, &b, RAIL_W, 0.0, RAIL_W, STUDIO_H, COL_RULE, 1.0);
        self.stroke_rect(&rt, &b, RectF::new(0.5, 0.5, STUDIO_W - 1.0, STUDIO_H - 1.0), COL_RULE, 1.0);

        // Top-left brand mark
        self.fill_rect(&rt, &b, RectF::new(20.0, 21.0, 7.0, 7.0), accent);
        self.text(
            &rt,
            &b,
            &self.fonts.title,
            "MONOLITH",
            RectF::new(36.0, 0.0, 100.0, TOP_H),
            COL_WHITE,
            Align::Left,
            true,
        );
        self.text(
            &rt,
            &b,
            &self.fonts.section,
            "STUDIO",
            RectF::new(124.0, 1.0, 74.0, TOP_H),
            COL_MUTED,
            Align::Left,
            true,
        );

        // Top status readout in draggable titlebar
        let (dot_col, link_txt) = match &st.connected_port {
            Some(p) => (COL_GREEN, format!("USB LINKED · {}", p)),
            None => (accent, "DESKTOP MODE · USB STANDBY".to_string()),
        };
        self.fill_rect(&rt, &b, RectF::new(240.0, 21.0, 6.0, 6.0), dot_col);
        self.text(
            &rt,
            &b,
            &self.fonts.mono_sm,
            &link_txt,
            RectF::new(254.0, 0.0, 270.0, TOP_H),
            COL_SILVER,
            Align::Left,
            true,
        );

        let m = st.metrics;
        let quick = if m.fps > 0.5 {
            format!(
                "CPU {:.0}°C  ·  GPU {:.0}°C  ·  {:.0} FPS",
                m.reading(crate::metrics::CPU_TEMP, m.cpu_temp),
                m.reading(crate::metrics::GPU_TEMP, m.gpu_temp),
                m.reading(crate::metrics::FPS, m.fps)
            )
        } else {
            format!(
                "CPU {:.0}°C  ·  GPU {:.0}°C  ·  {:.0}W",
                m.reading(crate::metrics::CPU_TEMP, m.cpu_temp),
                m.reading(crate::metrics::GPU_TEMP, m.gpu_temp),
                m.total_power()
            )
        };
        self.text(
            &rt,
            &b,
            &self.fonts.mono_sm,
            &quick,
            RectF::new(540.0, 0.0, 304.0, TOP_H),
            COL_MUTED,
            Align::Right,
            true,
        );

        // Titlebar Minimize & Close buttons
        self.line(&rt, &b, BTN_MINIMIZE.x, 0.0, BTN_MINIMIZE.x, TOP_H, COL_RULE_DIM, 1.0);
        if hover.map(|(x, y)| BTN_MINIMIZE.contains(x, y)).unwrap_or(false) {
            self.fill_rect(&rt, &b, BTN_MINIMIZE, COL_HOVER);
        }
        self.line(&rt, &b, 882.0, 25.0, 894.0, 25.0, COL_SILVER, 1.4);

        let close_hov = hover.map(|(x, y)| BTN_CLOSE.contains(x, y)).unwrap_or(false);
        if close_hov {
            self.fill_rect(&rt, &b, BTN_CLOSE, COL_RED);
        }
        let xc = if close_hov { COL_WHITE } else { COL_SILVER };
        self.line(&rt, &b, 930.0, 18.0, 942.0, 30.0, xc, 1.5);
        self.line(&rt, &b, 942.0, 18.0, 930.0, 30.0, xc, 1.5);

        // Left navigation rail tabs
        let tabs = [
            ("01", "APPEARANCE", "表盘 · 主题色 · 温控预警"),
            ("02", "DEVICE & LINK", "实时传感 · 串口 · 协议帧"),
            ("03", "FIRMWARE LAB", "原厂备份 · 刷机 · 自启"),
        ];
        for (i, (num, title, sub)) in tabs.iter().enumerate() {
            let r = TAB_RECTS[i];
            let active = rt_state.tab == i;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            if active {
                self.fill_rect(&rt, &b, r, COL_ACTIVE);
                self.fill_rect(&rt, &b, RectF::new(0.0, r.y, 3.0, r.h), accent);
            } else if hov {
                self.fill_rect(&rt, &b, r, COL_HOVER);
            }
            self.text(
                &rt,
                &b,
                &self.fonts.mono_sm,
                num,
                RectF::new(20.0, r.y + 13.0, 26.0, 18.0),
                if active { accent } else { COL_MUTED },
                Align::Left,
                true,
            );
            self.text(
                &rt,
                &b,
                &self.fonts.body_semi,
                title,
                RectF::new(48.0, r.y + 11.0, 154.0, 22.0),
                if active { COL_WHITE } else { COL_SILVER },
                Align::Left,
                true,
            );
            self.text(
                &rt,
                &b,
                &self.fonts.small,
                sub,
                RectF::new(48.0, r.y + 34.0, 154.0, 18.0),
                COL_MUTED,
                Align::Left,
                true,
            );
            self.line(&rt, &b, 16.0, r.y + r.h, RAIL_W - 16.0, r.y + r.h, COL_RULE_DIM, 1.0);
        }

        // Left rail bottom hardware plate
        self.line(&rt, &b, 16.0, 534.0, RAIL_W - 16.0, 534.0, COL_RULE, 1.0);
        self.text(
            &rt,
            &b,
            &self.fonts.section,
            "HARDWARE",
            RectF::new(20.0, 544.0, 170.0, 18.0),
            COL_MUTED,
            Align::Left,
            true,
        );
        let cpu_s = if st.cpu_short.is_empty() { "CPU" } else { &st.cpu_short };
        let gpu_s = if st.gpu_short.is_empty() { "GPU" } else { &st.gpu_short };
        let priv_txt = if rt_state.is_admin { "ADMIN" } else { "STANDARD" };
        let priv_col = if rt_state.is_admin { COL_GREEN } else { COL_AMBER };
        let rows = [
            ("CPU", cpu_s, COL_WHITE),
            ("GPU", gpu_s, COL_WHITE),
            ("PRIV", priv_txt, priv_col),
            ("CORE", "NATIVE D2D", COL_MUTED),
        ];
        for (idx, (k, v, vc)) in rows.iter().enumerate() {
            let y = 570.0 + (idx as f32) * 24.0;
            self.text(&rt, &b, &self.fonts.mono_sm, k, RectF::new(20.0, y, 48.0, 20.0), COL_MUTED, Align::Left, true);
            self.text(&rt, &b, &self.fonts.mono_sm, v, RectF::new(68.0, y, 128.0, 20.0), *vc, Align::Right, true);
        }

        // Main page content
        match rt_state.tab {
            0 => self.draw_tab_appearance(&rt, &b, rt_state, st, accent, accent_soft),
            1 => self.draw_tab_device(&rt, &b, rt_state, st, accent, accent_soft),
            _ => self.draw_tab_firmware(&rt, &b, rt_state, st, accent, accent_soft),
        }

        unsafe {
            if rt.EndDraw(None, None).is_err() {
                self.discard_target();
            }
        }
    }

    fn draw_section_header(&self, rt: &ID2D1HwndRenderTarget, b: &ID2D1SolidColorBrush, y: f32, label: &str, right_hint: &str) {
        self.text(
            rt,
            b,
            &self.fonts.section,
            label,
            RectF::new(240.0, y, 420.0, 18.0),
            COL_MUTED,
            Align::Left,
            true,
        );
        if !right_hint.is_empty() {
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                right_hint,
                RectF::new(640.0, y, 290.0, 18.0),
                COL_DIM,
                Align::Right,
                true,
            );
        }
        self.line(rt, b, 240.0, y + 22.0, 930.0, y + 22.0, COL_RULE_DIM, 1.0);
    }

    fn draw_slider(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        rect: RectF,
        title: &str,
        val_txt: &str,
        frac: f32,
        accent: D2D1_COLOR_F,
    ) {
        self.text(
            rt,
            b,
            &self.fonts.small,
            title,
            RectF::new(rect.x, rect.y - 20.0, rect.w - 70.0, 18.0),
            COL_SILVER,
            Align::Left,
            true,
        );
        self.text(
            rt,
            b,
            &self.fonts.mono,
            val_txt,
            RectF::new(rect.x + rect.w - 72.0, rect.y - 21.0, 72.0, 18.0),
            COL_WHITE,
            Align::Right,
            true,
        );

        let cy = rect.y + rect.h * 0.5;
        let fill_w = (rect.w * frac.clamp(0.0, 1.0)).max(2.0);
        self.fill_rect(rt, b, RectF::new(rect.x, cy - 1.5, rect.w, 3.0), COL_TRACK);
        self.fill_rect(rt, b, RectF::new(rect.x, cy - 1.5, fill_w, 3.0), accent);

        // Sleek machined Braun slider cap
        let tx = (rect.x + fill_w - 3.5).clamp(rect.x, rect.x + rect.w - 7.0);
        self.fill_rect(rt, b, RectF::new(tx, cy - 8.0, 7.0, 16.0), COL_WHITE);
        self.stroke_rect(rt, b, RectF::new(tx, cy - 8.0, 7.0, 16.0), COL_BG, 1.0);
    }

    fn draw_rocker(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        on: bool,
        dimmed: bool,
        accent: D2D1_COLOR_F,
    ) {
        let track = RectF::new(x, y, 36.0, 18.0);
        let on_col = if dimmed {
            D2D1_COLOR_F {
                r: accent.r,
                g: accent.g,
                b: accent.b,
                a: 0.34,
            }
        } else {
            accent
        };
        self.fill_rect(rt, b, track, if on { on_col } else { COL_TRACK });
        if !on {
            self.stroke_rect(rt, b, track, if dimmed { COL_RULE_DIM } else { COL_RULE }, 1.0);
        }
        let thumb_x = if on { x + 21.0 } else { x + 3.0 };
        let thumb_col = if on {
            if dimmed { COL_SILVER } else { COL_WHITE }
        } else if dimmed {
            COL_DIM
        } else {
            COL_MUTED
        };
        self.fill_rect(
            rt,
            b,
            RectF::new(thumb_x, y + 3.0, 12.0, 12.0),
            thumb_col,
        );
    }

    fn draw_panel_row_toggle(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        r: RectF,
        title: &str,
        sub: &str,
        on: bool,
        hov: bool,
        dimmed: bool,
        accent: D2D1_COLOR_F,
    ) {
        if hov {
            self.fill_rect(rt, b, r, COL_HOVER);
        }
        let title_col = if dimmed {
            if hov { COL_SILVER } else { COL_MUTED }
        } else if on || hov {
            COL_WHITE
        } else {
            COL_SILVER
        };
        let sub_col = if dimmed { COL_DIM } else { COL_MUTED };
        self.text(
            rt,
            b,
            &self.fonts.body_semi,
            title,
            RectF::new(r.x + 14.0, r.y + 6.0, r.w - 72.0, 17.0),
            title_col,
            Align::Left,
            true,
        );
        self.text(
            rt,
            b,
            &self.fonts.small,
            sub,
            RectF::new(r.x + 14.0, r.y + 23.0, r.w - 72.0, 16.0),
            sub_col,
            Align::Left,
            true,
        );
        self.draw_rocker(rt, b, r.x + r.w - 50.0, r.y + (r.h - 18.0) * 0.5, on, dimmed, accent);
    }

    fn draw_button(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        r: RectF,
        label: &str,
        hov: bool,
        enabled: bool,
        primary_accent: Option<D2D1_COLOR_F>,
    ) {
        let bg = if !enabled {
            COL_RAIL
        } else if hov {
            COL_HOVER
        } else {
            COL_SURFACE
        };
        let border = if !enabled {
            COL_RULE_DIM
        } else if let Some(ac) = primary_accent {
            ac
        } else if hov {
            COL_SILVER
        } else {
            COL_RULE
        };
        let fg = if !enabled {
            COL_DIM
        } else if primary_accent.is_some() {
            COL_WHITE
        } else {
            COL_SILVER
        };

        self.fill_rect(rt, b, r, bg);
        self.stroke_rect(rt, b, r, border, 1.0);
        if enabled {
            if let Some(ac) = primary_accent {
                self.fill_rect(rt, b, RectF::new(r.x, r.y, 4.0, r.h), ac);
            }
        }
        self.text(rt, b, &self.fonts.body_semi, label, r, fg, Align::Center, true);
    }

    fn draw_tab_appearance(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        rt_state: &StudioView<'_>,
        st: &SharedState,
        accent: D2D1_COLOR_F,
        accent_soft: D2D1_COLOR_F,
    ) {
        let hover = rt_state.hover;

        // 01 WATCHFACE & 5-MODE DOCK
        self.draw_section_header(rt, b, 66.0, "01 · MONOLITH DOCK & WATCHFACE / 模态与表盘", "");
        let modes = ["MON", "AUD", "GAL", "PAD", "LIF"];
        for (i, label) in modes.iter().enumerate() {
            let r = mode_pill_rect(i);
            let active = st.device_mode as usize == i;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            self.fill_rect(rt, b, r, if active { accent_soft } else if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if active { COL_SILVER } else { COL_RULE }, 1.0);
            if active {
                self.fill_rect(rt, b, RectF::new(r.x, r.y, r.w, 2.5), accent);
            }
            self.text(rt, b, &self.fonts.mono_sm, label, r, if active { COL_WHITE } else { COL_MUTED }, Align::Center, true);
        }
        let faces = [
            ("01", "SWISS", "瑞士印刷大数字"),
            ("02", "BRAUN", "博朗工业游标尺"),
            ("03", "MATRIX", "点阵阵列先锋"),
            ("04", "AVIONICS", "航电光轴姿态仪"),
        ];
        for (i, (num, name, desc)) in faces.iter().enumerate() {
            let r = face_rect(i);
            let active = st.widget_active_face as usize == i;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            self.fill_rect(rt, b, r, if active { accent_soft } else if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if active { COL_SILVER } else { COL_RULE }, 1.0);
            if active {
                self.fill_rect(rt, b, RectF::new(r.x, r.y, r.w, 2.5), accent);
            }
            self.text(rt, b, &self.fonts.mono_sm, num, RectF::new(r.x + 12.0, r.y + 11.0, 28.0, 16.0), if active { accent } else { COL_MUTED }, Align::Left, true);
            self.text(rt, b, &self.fonts.body_semi, name, RectF::new(r.x + 12.0, r.y + 27.0, r.w - 24.0, 20.0), COL_WHITE, Align::Left, true);
            self.text(rt, b, &self.fonts.small, desc, RectF::new(r.x + 12.0, r.y + 47.0, r.w - 24.0, 16.0), COL_MUTED, Align::Left, true);
        }

        // 02 ACCENT PALETTE
        self.draw_section_header(rt, b, 188.0, "02 · SIGNAL ACCENT / 主题信号色", "SAVED TO WIDGET.INI");
        for (i, (rgb, name)) in ACCENT_PRESETS.iter().enumerate() {
            let r = accent_rect(i);
            let active = (st.accent_rgb & 0x00FF_FFFF) == *rgb;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            let sw_col = hex_color(*rgb, 1.0);
            self.fill_rect(rt, b, r, if active { COL_ACTIVE } else if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if active { COL_SILVER } else { COL_RULE }, 1.0);
            self.fill_rect(rt, b, RectF::new(r.x + 12.0, r.y + 16.0, 12.0, 12.0), sw_col);
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                name,
                RectF::new(r.x + 32.0, r.y, r.w - 38.0, r.h),
                if active { COL_WHITE } else { COL_SILVER },
                Align::Left,
                true,
            );
            if active {
                self.fill_rect(rt, b, RectF::new(r.x, r.y + r.h - 2.0, r.w, 2.0), sw_col);
            }
        }

        // 03 THERMAL ALERTS & BRIGHTNESS (exact same 240..576 | 594..930 grid)
        self.draw_section_header(rt, b, 282.0, "03 · THERMAL & LUMINANCE / 温控预警与亮度", "DRAG SLIDERS");
        let cpu_t = st.cpu_alert_c.clamp(60, 100);
        let gpu_t = st.gpu_alert_c.clamp(60, 100);
        let br = st.widget_brightness.clamp(15, 100);
        self.draw_slider(
            rt,
            b,
            SLIDER_CPU_ALERT,
            "CPU 红警温度阈值",
            &format!("{}°C", cpu_t),
            (cpu_t as f32 - 60.0) / 40.0,
            COL_RED,
        );
        self.draw_slider(
            rt,
            b,
            SLIDER_GPU_ALERT,
            "GPU 红警温度阈值",
            &format!("{}°C", gpu_t),
            (gpu_t as f32 - 60.0) / 40.0,
            COL_RED,
        );
        self.draw_slider(
            rt,
            b,
            SLIDER_BRIGHTNESS,
            "副屏亮度 (USB + 桌面模拟)",
            &format!("{}%", br),
            (br as f32 - 15.0) / 85.0,
            accent,
        );

        self.text(
            rt,
            b,
            &self.fonts.small,
            "桌面悬浮副屏不透明度",
            RectF::new(594.0, 371.0, 220.0, 18.0),
            COL_SILVER,
            Align::Left,
            true,
        );
        let opacities: [u8; 4] = [100, 92, 82, 70];
        for (i, pct) in opacities.iter().enumerate() {
            let r = opacity_rect(i);
            let active = st.widget_opacity == *pct;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            self.fill_rect(rt, b, r, if active { COL_ACTIVE } else if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if active { COL_SILVER } else { COL_RULE }, 1.0);
            if active {
                self.fill_rect(rt, b, RectF::new(r.x, r.y + r.h - 2.0, r.w, 2.0), accent);
            }
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                &format!("{}%", pct),
                r,
                if active { COL_WHITE } else { COL_SILVER },
                Align::Center,
                true,
            );
        }

        // 04 DISPLAY MODULES — Twin symmetrical 3-row panels (Taskbar Pixel Bar | Desktop Strip)
        let fs_hint = if st.taskbar_hide_fullscreen {
            "FULLSCREEN: AUTO-HIDE"
        } else {
            "FULLSCREEN: GAME HUD (CLICK-THROUGH)"
        };
        self.draw_section_header(rt, b, 438.0, "04 · DISPLAY MODULES / 桌面显示模块", fs_hint);

        // Left Panel: Taskbar Pixel Bar
        self.fill_rect(rt, b, CARD_TASKBAR, COL_SURFACE);
        self.fill_rect(rt, b, RectF::new(CARD_TASKBAR.x, CARD_TASKBAR.y, CARD_TASKBAR.w, 26.0), COL_RAIL);
        self.line(rt, b, CARD_TASKBAR.x, CARD_TASKBAR.y + 26.0, CARD_TASKBAR.x + CARD_TASKBAR.w, CARD_TASKBAR.y + 26.0, COL_RULE_DIM, 1.0);
        self.fill_rect(rt, b, RectF::new(CARD_TASKBAR.x + 14.0, CARD_TASKBAR.y + 10.0, 5.0, 5.0), if st.taskbar_visible { COL_GREEN } else { COL_DIM });
        self.text(rt, b, &self.fonts.mono_sm, "TASKBAR PIXEL BAR · 任务栏像素条", RectF::new(CARD_TASKBAR.x + 26.0, CARD_TASKBAR.y, CARD_TASKBAR.w - 36.0, 26.0), COL_SILVER, Align::Left, true);

        let tb_dim = !st.taskbar_visible;
        self.draw_panel_row_toggle(
            rt, b, TOGGLE_TASKBAR,
            "任务栏像素条", "底部任务栏左侧常驻显示",
            st.taskbar_visible,
            hover.map(|(x, y)| TOGGLE_TASKBAR.contains(x, y)).unwrap_or(false),
            false,
            accent,
        );
        self.line(rt, b, CARD_TASKBAR.x + 14.0, 540.0, CARD_TASKBAR.x + CARD_TASKBAR.w - 14.0, 540.0, COL_RULE_DIM, 1.0);
        self.draw_panel_row_toggle(
            rt, b, TOGGLE_TASKBAR_FS,
            "全屏游戏保持显示", "进入全屏自动防误触鼠标穿透",
            !st.taskbar_hide_fullscreen,
            hover.map(|(x, y)| TOGGLE_TASKBAR_FS.contains(x, y)).unwrap_or(false),
            tb_dim,
            accent,
        );
        self.line(rt, b, CARD_TASKBAR.x + 14.0, 584.0, CARD_TASKBAR.x + CARD_TASKBAR.w - 14.0, 584.0, COL_RULE_DIM, 1.0);
        {
            let r = BTN_TASKBAR_STYLE;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            let style_idx = (st.taskbar_style as usize).min(2);
            if hov {
                self.fill_rect(rt, b, r, COL_HOVER);
            }
            self.text(
                rt,
                b,
                &self.fonts.body_semi,
                "像素底衬风格",
                RectF::new(r.x + 14.0, r.y + 6.0, r.w - 140.0, 17.0),
                if tb_dim { if hov { COL_SILVER } else { COL_MUTED } } else { COL_WHITE },
                Align::Left,
                true,
            );
            self.text(
                rt,
                b,
                &self.fonts.small,
                "点击循环切换 3 种风格",
                RectF::new(r.x + 14.0, r.y + 23.0, r.w - 140.0, 16.0),
                if tb_dim { COL_DIM } else { COL_MUTED },
                Align::Left,
                true,
            );
            let pill = RectF::new(r.x + r.w - 118.0, r.y + 10.0, 104.0, 22.0);
            self.fill_rect(rt, b, pill, if tb_dim { COL_RAIL } else { COL_ACTIVE });
            self.stroke_rect(rt, b, pill, if hov { COL_SILVER } else if tb_dim { COL_RULE_DIM } else { COL_RULE }, 1.0);
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                &format!("{} ›", TASKBAR_STYLE_NAMES[style_idx]),
                pill,
                if tb_dim { COL_MUTED } else { COL_WHITE },
                Align::Center,
                true,
            );
        }
        self.stroke_rect(rt, b, CARD_TASKBAR, COL_RULE, 1.0);

        // Right Panel: Desktop Strip
        self.fill_rect(rt, b, CARD_STRIP, COL_SURFACE);
        self.fill_rect(rt, b, RectF::new(CARD_STRIP.x, CARD_STRIP.y, CARD_STRIP.w, 26.0), COL_RAIL);
        self.line(rt, b, CARD_STRIP.x, CARD_STRIP.y + 26.0, CARD_STRIP.x + CARD_STRIP.w, CARD_STRIP.y + 26.0, COL_RULE_DIM, 1.0);
        self.fill_rect(rt, b, RectF::new(CARD_STRIP.x + 14.0, CARD_STRIP.y + 10.0, 5.0, 5.0), if st.widget_visible { COL_GREEN } else { COL_DIM });
        self.text(rt, b, &self.fonts.mono_sm, "DESKTOP STRIP · 440:1920 竖屏浮窗", RectF::new(CARD_STRIP.x + 26.0, CARD_STRIP.y, CARD_STRIP.w - 36.0, 26.0), COL_SILVER, Align::Left, true);

        let strip_dim = !st.widget_visible;
        self.draw_panel_row_toggle(
            rt, b, TOGGLE_STRIP,
            "竖屏桌面悬浮副屏", "无框 Direct2D 1:1 实时预览",
            st.widget_visible,
            hover.map(|(x, y)| TOGGLE_STRIP.contains(x, y)).unwrap_or(false),
            false,
            accent,
        );
        self.line(rt, b, CARD_STRIP.x + 14.0, 540.0, CARD_STRIP.x + CARD_STRIP.w - 14.0, 540.0, COL_RULE_DIM, 1.0);
        self.draw_panel_row_toggle(
            rt, b, TOGGLE_TOPMOST,
            "始终置顶", "固定显示于普通应用窗口上方",
            st.widget_topmost,
            hover.map(|(x, y)| TOGGLE_TOPMOST.contains(x, y)).unwrap_or(false),
            strip_dim,
            accent,
        );
        self.line(rt, b, CARD_STRIP.x + 14.0, 584.0, CARD_STRIP.x + CARD_STRIP.w - 14.0, 584.0, COL_RULE_DIM, 1.0);
        self.draw_panel_row_toggle(
            rt, b, TOGGLE_CLICKTHROUGH,
            "鼠标穿透（防误触）", "点击直接穿透至底层窗口",
            st.widget_click_through,
            hover.map(|(x, y)| TOGGLE_CLICKTHROUGH.contains(x, y)).unwrap_or(false),
            strip_dim,
            accent,
        );
        self.stroke_rect(rt, b, CARD_STRIP, COL_RULE, 1.0);

        // Footer utility strip: 4-pill symmetrical Swiss bar (Auto-Pilot | PAD Profile | Theme | Demo)
        self.line(rt, b, 240.0, 638.0, 930.0, 638.0, COL_RULE_DIM, 1.0);
        {
            let r = TOGGLE_AUTO_PILOT;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            self.fill_rect(rt, b, r, if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if st.auto_pilot { accent } else if hov { COL_SILVER } else { COL_RULE }, 1.0);
            let ap_txt = if st.auto_pilot {
                format!("AI 导演 · {}", st.auto_pilot_scene)
            } else {
                "智能场景导演".to_string()
            };
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                &ap_txt,
                RectF::new(r.x + 10.0, r.y, r.w - 54.0, r.h),
                if st.auto_pilot || hov { COL_WHITE } else { COL_SILVER },
                Align::Left,
                true,
            );
            self.draw_rocker(rt, b, r.x + r.w - 42.0, r.y + (r.h - 18.0) * 0.5, st.auto_pilot, false, accent);
        }
        {
            let r = BTN_PAD_PROFILE;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            let p_idx = (st.pad_profile as usize).min(2);
            let pname = ["WORK", "GAMING", "CREATE"][p_idx];
            self.fill_rect(rt, b, r, if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if hov { COL_SILVER } else { COL_RULE }, 1.0);
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                &format!("PAD 方案: {pname} ›"),
                r,
                if hov || p_idx > 0 { COL_WHITE } else { COL_SILVER },
                Align::Center,
                true,
            );
        }
        {
            let r = TOGGLE_LIGHT_THEME;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            self.fill_rect(rt, b, r, if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if hov { COL_SILVER } else { COL_RULE }, 1.0);
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                if st.light_theme { "副屏白色主题" } else { "副屏纯黑主题" },
                RectF::new(r.x + 10.0, r.y, r.w - 54.0, r.h),
                if st.light_theme || hov { COL_WHITE } else { COL_SILVER },
                Align::Left,
                true,
            );
            self.draw_rocker(rt, b, r.x + r.w - 42.0, r.y + (r.h - 18.0) * 0.5, st.light_theme, false, accent);
        }
        {
            let r = TOGGLE_DEMO;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            self.fill_rect(rt, b, r, if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if hov { COL_SILVER } else { COL_RULE }, 1.0);
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                "DEMO 演示",
                RectF::new(r.x + 10.0, r.y, r.w - 54.0, r.h),
                if st.demo_mode || hov { COL_WHITE } else { COL_SILVER },
                Align::Left,
                true,
            );
            self.draw_rocker(rt, b, r.x + r.w - 42.0, r.y + (r.h - 18.0) * 0.5, st.demo_mode, false, accent);
        }
    }

    fn draw_tab_device(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        rt_state: &StudioView<'_>,
        st: &SharedState,
        accent: D2D1_COLOR_F,
        _accent_soft: D2D1_COLOR_F,
    ) {
        let hover = rt_state.hover;
        let m = st.metrics;

        // 01 LIVE TELEMETRY MATRIX
        self.draw_section_header(
            rt,
            b,
            66.0,
            "01 · LIVE TELEMETRY MATRIX / 实时硬件传感器",
            &format!("#{} · {:.1} Hz · {:.0} ms · age {:.0} ms",st.sample_count,st.sample_hz,st.actual_period_ms,st.sampled_at.map_or(0.0,|t| t.elapsed().as_secs_f64()*1000.0)),
        );

        let cols = [240.0, 415.0, 590.0, 765.0];
        let col_w = 165.0;
        for &cx in &cols[1..] {
            self.line(rt, b, cx - 6.0, 98.0, cx - 6.0, 206.0, COL_RULE_DIM, 1.0);
        }

        // Col 0: CPU
        let cpu_hot = m.cpu_temp >= st.cpu_alert_c as f32;
        self.text(rt, b, &self.fonts.mono_sm, "CPU TEMP", RectF::new(cols[0], 98.0, col_w, 16.0), COL_MUTED, Align::Left, true);
        self.text(rt, b, &self.fonts.metric_lg, &if m.valid & crate::metrics::CPU_TEMP != 0 { format!("{:.1}°",m.cpu_temp) } else { "--".into() }, RectF::new(cols[0], 116.0, col_w, 40.0), if cpu_hot { COL_RED } else { COL_WHITE }, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("LOAD  {:.0}%", m.reading(crate::metrics::CPU_USAGE,m.cpu_usage)), RectF::new(cols[0], 162.0, col_w, 16.0), COL_SILVER, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("{:.0} MHz · {:.1} W", m.reading(crate::metrics::CPU_CLOCK_MHZ,m.cpu_clock_mhz), m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w)), RectF::new(cols[0], 182.0, col_w, 16.0), COL_MUTED, Align::Left, true);

        // Col 1: GPU
        let gpu_hot = m.gpu_temp >= st.gpu_alert_c as f32;
        self.text(rt, b, &self.fonts.mono_sm, "GPU TEMP", RectF::new(cols[1], 98.0, col_w, 16.0), COL_MUTED, Align::Left, true);
        self.text(rt, b, &self.fonts.metric_lg, &if m.valid & crate::metrics::GPU_TEMP != 0 { format!("{:.1}°",m.gpu_temp) } else { "--".into() }, RectF::new(cols[1], 116.0, col_w, 40.0), if gpu_hot { COL_RED } else { COL_WHITE }, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("LOAD  {:.0}%", m.reading(crate::metrics::GPU_USAGE,m.gpu_usage)), RectF::new(cols[1], 162.0, col_w, 16.0), COL_SILVER, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("{:.0} MHz · {:.1} W", m.reading(crate::metrics::GPU_CLOCK_MHZ,m.gpu_clock_mhz), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w)), RectF::new(cols[1], 182.0, col_w, 16.0), COL_MUTED, Align::Left, true);

        // Col 2: MEM & FPS
        self.text(rt, b, &self.fonts.mono_sm, "FRAME RATE (ETW)", RectF::new(cols[2], 98.0, col_w, 16.0), COL_MUTED, Align::Left, true);
        let fps_txt = if m.fps > 0.5 { format!("{:.0}", m.reading(crate::metrics::FPS,m.fps)) } else { "--".to_string() };
        self.text(rt, b, &self.fonts.metric_lg, &fps_txt, RectF::new(cols[2], 116.0, col_w, 40.0), if m.fps > 0.5 { accent } else { COL_DIM }, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("RAM   {:.1}/{:.0} GB", m.reading(crate::metrics::RAM_USED_GB,m.ram_used_gb), m.reading(crate::metrics::RAM_TOTAL_GB,m.ram_total_gb)), RectF::new(cols[2], 162.0, col_w, 16.0), COL_SILVER, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("VRAM  {:.1}/{:.0} GB", m.reading(crate::metrics::VRAM_USED_GB,m.vram_used_gb), m.reading(crate::metrics::VRAM_TOTAL_GB,m.vram_total_gb)), RectF::new(cols[2], 182.0, col_w, 16.0), COL_MUTED, Align::Left, true);

        // Col 3: POWER & TX
        self.text(rt, b, &self.fonts.mono_sm, "TOTAL DRAW", RectF::new(cols[3], 98.0, col_w, 16.0), COL_MUTED, Align::Left, true);
        self.text(rt, b, &self.fonts.metric_lg, &format!("{:.0}W", m.total_power()), RectF::new(cols[3], 116.0, col_w, 40.0), COL_WHITE, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("TX OK   {}", st.tx_packets), RectF::new(cols[3], 162.0, col_w, 16.0), COL_SILVER, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &format!("TX ERR  {}", st.tx_errors), RectF::new(cols[3], 182.0, col_w, 16.0), if st.tx_errors > 0 { COL_AMBER } else { COL_MUTED }, Align::Left, true);

        // Sensor source line
        self.line(rt, b, 240.0, 214.0, 930.0, 214.0, COL_RULE_DIM, 1.0);
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &format!("CPU SRC: {}    |    GPU SRC: {}", st.cpu_source, st.gpu_source),
            RectF::new(240.0, 222.0, 690.0, 18.0),
            COL_MUTED,
            Align::Left,
            true,
        );

        // 02 SERIAL PORTS & LINK DIAGNOSTICS
        self.draw_section_header(rt, b, 258.0, "02 · SERIAL PORTS & LINK DIAGNOSTICS / 串口与链路诊断", "AUTO-PROBE 10S · RTS=0 SAFE");

        // Left port list box
        let port_box = RectF::new(240.0, 290.0, 376.0, 152.0);
        self.fill_rect(rt, b, port_box, COL_SURFACE);
        self.stroke_rect(rt, b, port_box, COL_RULE, 1.0);
        self.text(rt, b, &self.fonts.mono_sm, "DETECTED WINDOWS COM PORTS", RectF::new(252.0, 298.0, 350.0, 16.0), COL_MUTED, Align::Left, true);
        self.line(rt, b, 252.0, 318.0, 604.0, 318.0, COL_RULE_DIM, 1.0);

        if rt_state.com_ports.is_empty() {
            self.text(
                rt,
                b,
                &self.fonts.small,
                "未检测到可用 COM 串口（插入 ESP32-P4 USB 线后自动识别）",
                RectF::new(252.0, 336.0, 352.0, 44.0),
                COL_MUTED,
                Align::Left,
                false,
            );
        } else {
            for (idx, (port, is_usb)) in rt_state.com_ports.iter().take(4).enumerate() {
                let y = 326.0 + (idx as f32) * 28.0;
                let linked = st.connected_port.as_deref() == Some(port.as_str());
                self.fill_rect(rt, b, RectF::new(254.0, y + 7.0, 6.0, 6.0), if linked { COL_GREEN } else if *is_usb { accent } else { COL_DIM });
                self.text(rt, b, &self.fonts.mono, port, RectF::new(268.0, y, 88.0, 20.0), COL_WHITE, Align::Left, true);
                self.text(
                    rt,
                    b,
                    &self.fonts.mono_sm,
                    if *is_usb { "USB CDC (USBSER)" } else { "LEGACY UART" },
                    RectF::new(360.0, y, 148.0, 20.0),
                    COL_MUTED,
                    Align::Left,
                    true,
                );
                self.text(
                    rt,
                    b,
                    &self.fonts.mono_sm,
                    if linked { "LINKED" } else { "IDLE" },
                    RectF::new(512.0, y, 90.0, 20.0),
                    if linked { COL_GREEN } else { COL_DIM },
                    Align::Right,
                    true,
                );
            }
        }

        // Right diagnostic status + buttons
        let link_str = match (&st.connected_port, &st.device_firmware) {
            (Some(p), Some(fw)) => format!("{}  ·  {}", p, fw),
            (Some(p), None) => format!("CONNECTED ({})", p),
            _ => "STANDBY · POLLING".to_string(),
        };
        self.text(rt, b, &self.fonts.mono_sm, "USB / FW", RectF::new(636.0, 294.0, 82.0, 18.0), COL_MUTED, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &link_str, RectF::new(718.0, 294.0, 212.0, 18.0), if st.connected_port.is_some() { COL_GREEN } else { COL_WHITE }, Align::Right, true);

        self.text(rt, b, &self.fonts.mono_sm, "PRIVILEGE", RectF::new(636.0, 322.0, 90.0, 18.0), COL_MUTED, Align::Left, true);
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            if rt_state.is_admin { "ADMINISTRATOR" } else { "STANDARD USER" },
            RectF::new(726.0, 322.0, 204.0, 18.0),
            if rt_state.is_admin { COL_GREEN } else { COL_AMBER },
            Align::Right,
            true,
        );

        self.draw_button(
            rt,
            b,
            BTN_RESCAN_USB,
            "RE-SCAN USB PORTS / 立即重扫串口",
            hover.map(|(x, y)| BTN_RESCAN_USB.contains(x, y)).unwrap_or(false),
            true,
            Some(accent),
        );
        if rt_state.is_admin {
            self.draw_button(
                rt,
                b,
                BTN_ELEVATE_ADMIN,
                if st.rot180 { "FLIP 180° (PPA) · 当前: 180° 倒装" } else { "FLIP 180° (PPA) · 当前: 0° 正装" },
                hover.map(|(x, y)| BTN_ELEVATE_ADMIN.contains(x, y)).unwrap_or(false),
                true,
                if st.rot180 { Some(accent) } else { None },
            );
        } else {
            self.draw_button(
                rt,
                b,
                BTN_ELEVATE_ADMIN,
                "ELEVATE TO ADMIN / 以管理员身份重启",
                hover.map(|(x, y)| BTN_ELEVATE_ADMIN.contains(x, y)).unwrap_or(false),
                true,
                Some(COL_AMBER),
            );
        }

        // 03 LIVE PROTOCOL FRAME + GALLERY POSTER UPLOADER (drag & drop supported!)
        self.draw_section_header(rt, b, 474.0, "03 · TELEMETRY & 7MB GALLERY / 协议与画廊传图", "");
        self.draw_button(
            rt,
            b,
            BTN_UPLOAD_POSTER,
            "POSTER / GIF 传图",
            hover.map(|(x, y)| BTN_UPLOAD_POSTER.contains(x, y)).unwrap_or(false),
            st.connected_port.is_some(),
            Some(accent),
        );
        self.draw_button(
            rt,
            b,
            BTN_CLEAR_GALLERY,
            "CLEAR / 清空",
            hover.map(|(x, y)| BTN_CLEAR_GALLERY.contains(x, y)).unwrap_or(false),
            st.connected_port.is_some(),
            None,
        );
        let frame_box = RectF::new(240.0, 508.0, 690.0, 92.0);
        self.fill_rect(rt, b, frame_box, COL_RAIL);
        self.stroke_rect(rt, b, frame_box, COL_RULE, 1.0);
        let mut latency = {
            let t=st.timings.lock().unwrap_or_else(|e|e.into_inner());
            format!("ms P50/95/99 (n)  SAMPLE {}  USB {}  UI {}  SKIP {}", t.collection.summary(),t.sent.summary(),t.painted.summary(),st.missed_ticks)
        };
        if crate::widget_state::SAVE_FAILED.load(Ordering::Acquire) {latency.push_str(" · 配置保存失败");}
        let frame_txt = if st.last_frame.is_empty() {
            "Waiting for first telemetry sample..."
        } else {
            st.last_frame.trim_end()
        };
        self.text(
            rt,
            b,
            &self.fonts.mono,
            frame_txt,
            RectF::new(254.0, 514.0, 662.0, 44.0),
            COL_WHITE,
            Align::Left,
            true,
        );
        self.line(rt, b, 254.0, 566.0, 916.0, 566.0, COL_RULE_DIM, 1.0);
        self.text(rt, b, &self.fonts.mono_sm, &latency, RectF::new(254.0, 574.0, 662.0, 18.0), COL_SILVER, Align::Left, true);

        self.line(rt, b, 240.0, 638.0, 930.0, 638.0, COL_RULE_DIM, 1.0);
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &rt_state.status_msg,
            RectF::new(240.0, 648.0, 690.0, 22.0),
            accent,
            Align::Left,
            true,
        );

    }

    fn draw_tab_firmware(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        rt_state: &StudioView<'_>,
        _st: &SharedState,
        accent: D2D1_COLOR_F,
        accent_soft: D2D1_COLOR_F,
    ) {
        let hover = rt_state.hover;

        // 01 TARGET UART PORT
        self.draw_section_header(rt, b, 66.0, "01 · TARGET UART PORT / 选择 ESP32-P4 烧录串口", "ESP32-P4 · 460800 BAUD");

        if rt_state.com_ports.is_empty() {
            let empty_box = RectF::new(240.0, 94.0, 544.0, 34.0);
            self.fill_rect(rt, b, empty_box, COL_SURFACE);
            self.stroke_rect(rt, b, empty_box, COL_RULE_DIM, 1.0);
            self.text(
                rt,
                b,
                &self.fonts.small,
                "未发现 COM 串口 — 副屏到货后插入数据线并点击右侧 REFRESH",
                RectF::new(252.0, 94.0, 520.0, 34.0),
                COL_MUTED,
                Align::Left,
                true,
            );
        } else {
            for (i, (port, is_usb)) in rt_state.com_ports.iter().take(5).enumerate() {
                let r = port_pill_rect(i);
                let sel = rt_state.selected_port == Some(port.as_str());
                let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
                self.fill_rect(rt, b, r, if sel { accent_soft } else if hov { COL_HOVER } else { COL_SURFACE });
                self.stroke_rect(rt, b, r, if sel { accent } else { COL_RULE }, 1.0);
                let lbl = if *is_usb { format!("{}*", port) } else { port.clone() };
                self.text(rt, b, &self.fonts.mono_sm, &lbl, r, if sel { COL_WHITE } else { COL_SILVER }, Align::Center, true);
            }
        }
        self.draw_button(
            rt,
            b,
            BTN_REFRESH_PORTS,
            "REFRESH PORTS",
            hover.map(|(x, y)| BTN_REFRESH_PORTS.contains(x, y)).unwrap_or(false),
            true,
            None,
        );

        // 02 FACTORY FLASH BACKUP & RESTORE
        self.draw_section_header(rt, b, 154.0, "02 · FACTORY FLASH BACKUP & RESTORE / 原厂固件整片备份与恢复", "16 MB FULL DUMP");
        let backup_summary = match rt_state.latest_backup {
            Some((name, mb)) => format!("已保存 {} 份原厂备份  ·  最新: {} ({:.1} MB)", rt_state.backup_count, name, mb),
            None => format!("尚无备份文件  ·  目录: {}", rt_state.project_root.join("backups").display()),
        };
        self.text(rt, b, &self.fonts.small, &backup_summary, RectF::new(240.0, 186.0, 690.0, 20.0), COL_SILVER, Align::Left, true);
        self.text(
            rt,
            b,
            &self.fonts.small,
            "首次刷机前请先执行「原厂整片备份」，刷入前会自动暂停串口监控防止端口占用。",
            RectF::new(240.0, 208.0, 690.0, 20.0),
            COL_MUTED,
            Align::Left,
            true,
        );
        self.draw_button(
            rt,
            b,
            BTN_BACKUP_FLASH,
            "BACKUP FACTORY FLASH / 备份原厂固件",
            hover.map(|(x, y)| BTN_BACKUP_FLASH.contains(x, y)).unwrap_or(false),
            rt_state.selected_port.is_some(),
            Some(accent),
        );
        self.draw_button(
            rt,
            b,
            BTN_RESTORE_FLASH,
            "SELECT BACKUP / 选择备份恢复",
            hover.map(|(x, y)| BTN_RESTORE_FLASH.contains(x, y)).unwrap_or(false),
            rt_state.selected_port.is_some(),
            None,
        );

        // 03 MONOLITH FIRMWARE FLASH
        self.draw_section_header(rt, b, 304.0, "03 · MONOLITH FIRMWARE FLASH / 一键刷入 5 页 Monolith 固件", "ESP-IDF 6.1 USB OTA");
        let fw_line = match rt_state.firmware_kb {
            Some(kb) => match rt_state.firmware_tag {
                Some(tag) => format!("固件已就绪: case_subscreen_monitor.bin  ({:.1} KB · {})", kb, tag),
                None => format!("固件已就绪: firmware/build/case_subscreen_monitor.bin  ({:.1} KB · 0 ERRORS)", kb),
            },
            None => "未检测到已编译固件: firmware/build/case_subscreen_monitor.bin".to_string(),
        };
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &fw_line,
            RectF::new(240.0, 336.0, 690.0, 20.0),
            if rt_state.firmware_kb.is_some() { COL_GREEN } else { COL_AMBER },
            Align::Left,
            true,
        );
        let target_lbl = match rt_state.selected_port {
            Some(p) => format!("FLASH MONOLITH FIRMWARE  →  {}  (打开终端显示烧录进度)", p),
            None => "FLASH MONOLITH FIRMWARE  (请先连接 ESP32-P4 并选择 COM 串口)".to_string(),
        };
        self.draw_button(
            rt,
            b,
            BTN_FLASH_MONOLITH,
            &target_lbl,
            hover.map(|(x, y)| BTN_FLASH_MONOLITH.contains(x, y)).unwrap_or(false),
            rt_state.selected_port.is_some() && rt_state.firmware_kb.is_some(),
            Some(accent),
        );

        // 04 WINDOWS AUTOSTART & DEPLOY
        self.draw_section_header(
            rt,
            b,
            462.0,
            "04 · AUTOSTART & DEPLOY / 开机自启与安装件更新",
            "PROGRAM FILES · SHA-256",
        );
        let auto_txt = if rt_state.autostart_enabled {
            "自启任务: 已启用 (CaseSubscreenAgent · 最高权限无 UAC)"
        } else {
            "自启任务: 未启用（开机不会自动启动后台监控守护）"
        };
        self.text(
            rt,
            b,
            &self.fonts.small,
            auto_txt,
            RectF::new(240.0, 492.0, 690.0, 20.0),
            if rt_state.autostart_enabled { COL_GREEN } else { COL_SILVER },
            Align::Left,
            true,
        );
        let deploy = rt_state.install_status;
        let update_ready = deploy.update_available();
        let (deploy_txt, deploy_col) = deploy.summary_line();
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &deploy_txt,
            RectF::new(240.0, 515.0, 690.0, 18.0),
            deploy_col,
            Align::Left,
            true,
        );
        let update_lbl = if update_ready {
            if deploy.installed_hash.is_none() {
                "INSTALL TO PROGRAM FILES".to_string()
            } else {
                format!(
                    "UPDATE & RESTART ({})",
                    short_hash(deploy.candidate_hash.as_deref())
                )
            }
        } else {
            "UP TO DATE / 已是最新".to_string()
        };
        self.draw_button(
            rt,
            b,
            BTN_UPDATE_INSTALL,
            &update_lbl,
            hover.map(|(x, y)| BTN_UPDATE_INSTALL.contains(x, y)).unwrap_or(false),
            update_ready,
            if update_ready { Some(accent) } else { None },
        );
        self.draw_button(
            rt,
            b,
            BTN_AUTOSTART_ON,
            if rt_state.autostart_enabled {
                "AUTOSTART ON / 已启用自启"
            } else {
                "ENABLE AUTOSTART / 启用自启"
            },
            hover.map(|(x, y)| BTN_AUTOSTART_ON.contains(x, y)).unwrap_or(false),
            !rt_state.autostart_enabled,
            if !rt_state.autostart_enabled && !update_ready { Some(accent) } else { None },
        );
        self.draw_button(
            rt,
            b,
            BTN_AUTOSTART_OFF,
            "DISABLE / 取消自启",
            hover.map(|(x, y)| BTN_AUTOSTART_OFF.contains(x, y)).unwrap_or(false),
            rt_state.autostart_enabled,
            None,
        );

        // Status line at bottom
        self.line(rt, b, 240.0, 638.0, 930.0, 638.0, COL_RULE_DIM, 1.0);
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &rt_state.status_msg,
            RectF::new(240.0, 648.0, 690.0, 22.0),
            accent,
            Align::Left,
            true,
        );
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct InstallStatus {
    running_in_install_dir: bool,
    running_hash: Option<String>,
    installed_hash: Option<String>,
    candidate_path: Option<PathBuf>,
    candidate_hash: Option<String>,
}

fn short_hash(h: Option<&str>) -> &str {
    match h {
        Some(s) if s.len() >= 8 => &s[..8],
        Some(s) => s,
        None => "--------",
    }
}

impl InstallStatus {
    fn from_paths(
        running_path: Option<PathBuf>,
        installed_path: Option<PathBuf>,
        dev_release_path: Option<PathBuf>,
        hash_fn: impl Fn(&Path) -> Option<String>,
    ) -> Self {
        let running_hash = running_path.as_deref().and_then(&hash_fn);
        let installed_hash = installed_path.as_deref().and_then(&hash_fn);
        let running_in_install_dir = match (&running_path, &installed_path) {
            (Some(r), Some(i)) => {
                r.to_string_lossy().eq_ignore_ascii_case(&i.to_string_lossy())
            }
            _ => false,
        };
        let (candidate_path, candidate_hash) = if !running_in_install_dir {
            (running_path, running_hash.clone())
        } else if let Some(dev) = dev_release_path {
            let h = hash_fn(&dev);
            if h.is_some() {
                (Some(dev), h)
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };
        Self {
            running_in_install_dir,
            running_hash,
            installed_hash,
            candidate_path,
            candidate_hash,
        }
    }

    fn update_available(&self) -> bool {
        self.candidate_path.is_some()
            && self.candidate_hash.is_some()
            && self.candidate_hash != self.installed_hash
    }

    fn summary_line(&self) -> (String, D2D1_COLOR_F) {
        let cur = short_hash(self.running_hash.as_deref());
        let inst = short_hash(self.installed_hash.as_deref());
        let cand = short_hash(self.candidate_hash.as_deref());
        if self.update_available() {
            if self.installed_hash.is_none() {
                (
                    format!("安装目录尚无副本 · 可部署当前/新构建 ({cand}) 到 Program Files 并热重启"),
                    COL_AMBER,
                )
            } else if self.running_in_install_dir {
                (
                    format!("发现本地新构建 {cand}（当前安装件 {inst}）· 点击左侧原子替换并热重启"),
                    COL_AMBER,
                )
            } else {
                (
                    format!("当前正从开发目录运行 ({cur})，与安装件 ({inst}) 不同 · 点击左侧更新"),
                    COL_AMBER,
                )
            }
        } else if self.installed_hash.is_some() {
            let loc = if self.running_in_install_dir {
                "Program Files"
            } else {
                "开发目录（已同步）"
            };
            (
                format!("安装件已是最新 · SHA256: {inst} · 运行位置: {loc}"),
                COL_MUTED,
            )
        } else {
            (
                format!("尚未部署到 Program Files · 当前运行 SHA256: {cur}"),
                COL_MUTED,
            )
        }
    }
}

#[derive(Clone, Default)]
struct InventorySnapshot {
    com_ports: Vec<(String, bool)>,
    backup_count: usize,
    latest_backup: Option<(String, f64)>,
    latest_backup_path: Option<PathBuf>,
    firmware_kb: Option<f64>,
    firmware_tag: Option<String>,
    autostart_enabled: bool,
    install_status: InstallStatus,
}

#[derive(Clone, PartialEq, Eq)]
struct StudioDisplayKey {
    port: Option<Arc<str>>,
    cpu_temp_i: Option<i32>,
    gpu_temp_i: Option<i32>,
    fps_or_pwr: (bool, Option<i32>),
    cpu_short: Arc<str>,
    gpu_short: Arc<str>,
    cpu_full: Arc<str>,
    gpu_full: Arc<str>,
    active_face: u8,
    device_mode: u8,
    light_theme: bool,
    rot180: bool,
    accent_rgb: u32,
    cpu_alert_c: u8,
    gpu_alert_c: u8,
    brightness: u8,
    opacity: u8,
    taskbar_visible: bool,
    taskbar_hide_fs: bool,
    taskbar_style: u8,
    widget_visible: bool,
    widget_topmost: bool,
    widget_click_through: bool,
    demo_mode: bool,
    auto_pilot: bool,
    auto_pilot_scene: Arc<str>,
    pad_profile: u8,
}

impl StudioDisplayKey {
    fn from_state(st: &SharedState) -> Self {
        let m = st.metrics;
        let opt_i = |mask: u16, v: f32| -> Option<i32> {
            (m.valid & mask == mask && v.is_finite()).then(|| v.round() as i32)
        };
        let fps_or_pwr = if m.fps > 0.5 {
            (true, opt_i(crate::metrics::FPS, m.fps))
        } else {
            (
                false,
                opt_i(
                    crate::metrics::CPU_POWER_W | crate::metrics::GPU_POWER_W,
                    m.cpu_power_w + m.gpu_power_w,
                ),
            )
        };
        Self {
            port: st.connected_port.clone(),
            cpu_temp_i: opt_i(crate::metrics::CPU_TEMP, m.cpu_temp),
            gpu_temp_i: opt_i(crate::metrics::GPU_TEMP, m.gpu_temp),
            fps_or_pwr,
            cpu_short: st.cpu_short.clone(),
            gpu_short: st.gpu_short.clone(),
            cpu_full: st.cpu_full.clone(),
            gpu_full: st.gpu_full.clone(),
            active_face: st.widget_active_face,
            device_mode: st.device_mode,
            light_theme: st.light_theme,
            rot180: st.rot180,
            accent_rgb: st.accent_rgb,
            cpu_alert_c: st.cpu_alert_c,
            gpu_alert_c: st.gpu_alert_c,
            brightness: st.widget_brightness,
            opacity: st.widget_opacity,
            taskbar_visible: st.taskbar_visible,
            taskbar_hide_fs: st.taskbar_hide_fullscreen,
            taskbar_style: st.taskbar_style,
            widget_visible: st.widget_visible,
            widget_topmost: st.widget_topmost,
            widget_click_through: st.widget_click_through,
            demo_mode: st.demo_mode,
            auto_pilot: st.auto_pilot,
            auto_pilot_scene: st.auto_pilot_scene.clone(),
            pad_profile: st.pad_profile,
        }
    }
}

struct StudioRuntime {
    hwnd: HWND,
    hwnd_slot: Arc<AtomicIsize>,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    widget: WidgetHandle,
    taskbar: TaskbarHandle,
    renderer: StudioRenderer,
    tab: usize,
    hover: Option<(f32, f32)>,
    tracking_leave: bool,
    last_hover_inv: Instant,
    dragging: DragSlider,
    is_admin: bool,
    com_ports: Vec<(String, bool)>,
    selected_port: Option<String>,
    project_root: PathBuf,
    backup_count: usize,
    latest_backup: Option<(String, f64)>,
    latest_backup_path: Option<PathBuf>,
    firmware_kb: Option<f64>,
    firmware_tag: Option<String>,
    autostart_enabled: bool,
    install_status: InstallStatus,
    inv_box: Arc<Mutex<InventorySnapshot>>,
    inv_busy: Arc<AtomicBool>,
    pending_status: Arc<Mutex<Option<String>>>,
    status_msg: String,
    next_poster_slot: u8,
    last_sample: u64,
    last_display_key: Option<StudioDisplayKey>,
}

#[derive(Default)]
struct StudioWinAction {
    minimize: bool,
    close: bool,
    invalidate: bool,
    start_drag: bool,
    capture: Option<bool>,
}

fn detect_project_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors() {
            if anc.join("firmware").is_dir() && anc.join("tools").is_dir() {
                return anc.to_path_buf();
            }
        }
    }
    if let Some(root)=std::env::var_os("CASE_SUBSCREEN_PROJECT_DIR") {return PathBuf::from(root)}
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_owned()
}

fn check_autostart_enabled() -> bool {
    let Some((ps, cmd)) = crate::tray::autostart_command("Check") else { return false };
    Command::new(ps).args(["-NoProfile", "-Command", &cmd]).creation_flags(CREATE_NO_WINDOW)
        .output().is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "enabled")
}

fn format_file_mtime_local(meta: &fs::Metadata) -> Option<String> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows_sys::Win32::System::Time::FileTimeToSystemTime;
    let ft_u64 = meta.last_write_time();
    let utc = FILETIME {
        dwLowDateTime: (ft_u64 & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ft_u64 >> 32) as u32,
    };
    let mut local = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let mut st = SYSTEMTIME {
        wYear: 0, wMonth: 0, wDayOfWeek: 0, wDay: 0,
        wHour: 0, wMinute: 0, wSecond: 0, wMilliseconds: 0,
    };
    unsafe {
        if FileTimeToLocalFileTime(&utc, &mut local) == 0 || FileTimeToSystemTime(&local, &mut st) == 0 {
            return None;
        }
    }
    Some(format!("{:02}-{:02} {:02}:{:02}", st.wMonth, st.wDay, st.wHour, st.wMinute))
}

fn collect_inventory_blocking(project_root: &Path) -> InventorySnapshot {
    let com_ports = list_com_ports();

    let backups_dir = project_root.join("backups");
    let mut bins: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&backups_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("bin"))
                .unwrap_or(false)
            {
                if !p.with_extension("bin.sha256").is_file() || !p.with_extension("bin.txt").is_file() { continue }
                if let Ok(meta) = entry.metadata() {
                    let mt = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    bins.push((p, mt, meta.len()));
                }
            }
        }
    }
    bins.sort_by(|a, b| b.1.cmp(&a.1));
    let backup_count = bins.len();
    let (latest_backup, latest_backup_path) = if let Some((path, _, len)) = bins.first() {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("backup.bin")
            .to_string();
        (Some((name, (*len as f64) / (1024.0 * 1024.0))), Some(path.clone()))
    } else {
        (None, None)
    };

    let fw_bin = project_root
        .join("firmware")
        .join("build")
        .join("case_subscreen_monitor.bin");
    let (firmware_kb, firmware_tag) = match fs::metadata(&fw_bin) {
        Ok(meta) => {
            let kb = (meta.len() as f64) / 1024.0;
            let sha8 = crate::windows_process::sha256_file_hex(&fw_bin)
                .map(|h| h.chars().take(8).collect::<String>());
            let mtime_str = format_file_mtime_local(&meta);
            let tag = match (sha8, mtime_str) {
                (Some(s), Some(t)) => Some(format!("SHA {s} · {t}")),
                (Some(s), None) => Some(format!("SHA {s}")),
                (None, Some(t)) => Some(t),
                (None, None) => None,
            };
            (Some(kb), tag)
        }
        Err(_) => (None, None),
    };
    let autostart_enabled = check_autostart_enabled();
    let installed_exe = crate::program_files()
        .map(|p| p.join("CaseSubscreen").join("case-subscreen-agent.exe"));
    let dev_release = project_root
        .join("host-agent-rs")
        .join("target")
        .join("release")
        .join("case-subscreen-agent.exe");
    let install_status = InstallStatus::from_paths(
        std::env::current_exe().ok(),
        installed_exe,
        Some(dev_release),
        crate::windows_process::sha256_file_hex,
    );

    InventorySnapshot {
        com_ports,
        backup_count,
        latest_backup,
        latest_backup_path,
        firmware_kb,
        firmware_tag,
        autostart_enabled,
        install_status,
    }
}

impl StudioRuntime {
    fn launch_maintenance(&self, command: &str, directory: &Path) -> Result<(), String> {
        static BUSY: AtomicBool = AtomicBool::new(false);
        if BUSY.swap(true, Ordering::AcqRel) { return Err("已有设备操作正在进行".into()); }
        let (ack, ready) = mpsc::channel();
        if self.tx.send(ControlCmd::LeaseUsb(ack)).is_err() {
            BUSY.store(false, Ordering::Release);
            return Err("采集线程不可用".into());
        }
        let command = command.to_owned();
        let directory = directory.to_path_buf();
        let tx=self.tx.clone();
        thread::spawn(move || {
            let result = ready.recv_timeout(std::time::Duration::from_secs(10))
                .map_err(|_| "等候串口释放超时".to_string())
                .and_then(|lease| {
                    let result = crate::windows_process::maintenance(&command, &directory);
                    drop(lease);
                    result
                });
            BUSY.store(false, Ordering::Release);
            let _=tx.send(ControlCmd::RefreshInventory);
            if let Err(reason) = result { crate::windows_process::notice(&reason); }
        });
        Ok(())
    }

    /// Non-blocking inventory refresh: executes COM scan, backup folder scan, and `schtasks /Query`
    /// on a background thread so Studio's Win32 UI thread NEVER blocks (`AppHangB1`-proof).
    fn request_async_inventory(&self) {
        if self
            .inv_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let root = self.project_root.clone();
        let inv_box = Arc::clone(&self.inv_box);
        let inv_busy = Arc::clone(&self.inv_busy);
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            let snap = collect_inventory_blocking(&root);
            *inv_box.lock().unwrap_or_else(|e| e.into_inner()) = snap;
            inv_busy.store(false, Ordering::Release);
            let hwnd = HWND(hwnd_raw as *mut _);
            unsafe {
                if IsWindow(hwnd).as_bool() {
                    let _ = PostMessageW(hwnd, WM_S_INVENTORY_READY, WPARAM(0), LPARAM(0));
                }
            }
        });
    }

    fn apply_inventory_snapshot(&mut self) {
        let snap = self.inv_box.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.com_ports = snap.com_ports;
        self.backup_count = snap.backup_count;
        self.latest_backup = snap.latest_backup;
        self.latest_backup_path = snap.latest_backup_path;
        self.firmware_kb = snap.firmware_kb;
        self.firmware_tag = snap.firmware_tag;
        self.autostart_enabled = snap.autostart_enabled;
        self.install_status = snap.install_status;

        if let Some(ref sel) = self.selected_port {
            if !self.com_ports.iter().any(|(p, _)| p == sel) {
                self.selected_port = None;
            }
        }
        if self.selected_port.is_none() {
            let linked = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .connected_port
                .clone();
            if let Some(ref lp) = linked {
                if self.com_ports.iter().any(|(p, _)| p == lp.as_ref()) {
                    self.selected_port = Some(lp.to_string());
                }
            }
            if self.selected_port.is_none() {
                let usb_ports: Vec<&String> = self
                    .com_ports
                    .iter()
                    .filter(|(_, is_usb)| *is_usb)
                    .map(|(p, _)| p)
                    .collect();
                if usb_ports.len() == 1 {
                    self.selected_port = Some(usb_ports[0].clone());
                } else if self.com_ports.len() == 1 {
                    self.selected_port = Some(self.com_ports[0].0.clone());
                }
            }
        }
        if self.status_msg.starts_with("正在后台刷新")
            || self.status_msg.starts_with("已触发后台 USB")
        {
            self.status_msg = if self.com_ports.is_empty() {
                "刷新完成 · 暂未检测到可用 COM 串口".to_string()
            } else {
                format!("刷新完成 · 检测到 {} 个可用 COM 串口", self.com_ports.len())
            };
        }
    }

    fn client_to_logical(&self, mx: i32, my: i32) -> (f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let cw = (rc.right - rc.left).max(1) as f32;
        let ch = (rc.bottom - rc.top).max(1) as f32;
        ((mx as f32) * STUDIO_W / cw, (my as f32) * STUDIO_H / ch)
    }

    fn start_poster_upload(&mut self, img_path: PathBuf) {
        let port = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected_port
            .as_deref()
            .map(|s| s.to_string());
        let Some(port) = port else {
            self.status_msg = "请先通过右侧 USB 口连接 ESP32-P4 副屏后再上传海报".to_string();
            return;
        };
        let is_gif = crate::gallery_upload::is_animated_gif(&img_path);
        let slot = self.next_poster_slot % 10;
        if !is_gif {
            self.next_poster_slot = (slot + 1) % 10;
        }
        let fname = img_path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".into());
        self.status_msg = if is_gif {
            format!("正在编码动态 GIF 壁纸 [{fname}] -> 硬件 MJPEG 通道...")
        } else {
            format!("正在裁切并上传海报 [{fname}] -> 槽位 #{}...", slot + 1)
        };

        let tx = self.tx.clone();
        let pending = Arc::clone(&self.pending_status);
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            let report = |msg: String| {
                *pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg);
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_S_STATUS, WPARAM(0), LPARAM(0));
                }
            };
            enum Payload {
                Static(Vec<u8>),
                Clip(Vec<u8>, u16, u16),
            }
            let payload = if is_gif {
                match crate::gallery_upload::convert_gif_to_mclp_clip(&img_path) {
                    Ok((bin, frames, fps)) => Payload::Clip(bin, frames, fps),
                    Err(e) => {
                        report(format!("GIF 动态壁纸编码失败: {e}"));
                        return;
                    }
                }
            } else {
                match crate::gallery_upload::convert_image_to_poster_jpeg(&img_path) {
                    Ok(b) => Payload::Static(b),
                    Err(e) => {
                        report(format!("海报转换失败: {e}"));
                        return;
                    }
                }
            };
            let (lease_tx, lease_rx) = mpsc::channel();
            if tx.send(ControlCmd::LeaseUsb(lease_tx)).is_err() {
                report("无法请求串口租约".into());
                return;
            }
            let Ok(release_guard) = lease_rx.recv_timeout(Duration::from_secs(3)) else {
                report("等待串口租约超时".into());
                return;
            };
            let res = match payload {
                Payload::Static(jpeg) => crate::gallery_upload::upload_poster_via_usb(&port, slot, &jpeg),
                Payload::Clip(bin, frames, fps) => crate::gallery_upload::upload_clip_via_usb(&port, &bin, frames, fps),
            };
            drop(release_guard);
            match res {
                Ok(ok_msg) => report(ok_msg),
                Err(err) => report(format!("画廊上传失败: {err}")),
            }
        });
    }

    fn start_clear_gallery(&mut self) {
        let port = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected_port
            .as_deref()
            .map(|s| s.to_string());
        let Some(port) = port else {
            self.status_msg = "副屏未连接，无法清空画廊".to_string();
            return;
        };
        self.next_poster_slot = 0;
        self.status_msg = "正在清空副屏 7MB 画廊槽位...".to_string();
        let tx = self.tx.clone();
        let pending = Arc::clone(&self.pending_status);
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            let report = |msg: String| {
                *pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg);
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_S_STATUS, WPARAM(0), LPARAM(0));
                }
            };
            let (lease_tx, lease_rx) = mpsc::channel();
            if tx.send(ControlCmd::LeaseUsb(lease_tx)).is_err() {
                return;
            }
            let Ok(release_guard) = lease_rx.recv_timeout(Duration::from_secs(3)) else {
                report("等待串口租约超时".into());
                return;
            };
            let res = crate::gallery_upload::clear_gallery_via_usb(&port);
            drop(release_guard);
            match res {
                Ok(()) => report("已清空副屏 7MB 画廊全部海报槽位".into()),
                Err(e) => report(format!("清空失败: {e}")),
            }
        });
    }

    fn apply_slider(&mut self, which: DragSlider, lx: f32) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match which {
            DragSlider::CpuAlert => {
                let frac = ((lx - SLIDER_CPU_ALERT.x) / SLIDER_CPU_ALERT.w).clamp(0.0, 1.0);
                let next_cpu = (60.0 + frac * 40.0).round() as u8;
                if next_cpu != st.cpu_alert_c {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).cpu_alert_c = next_cpu;
                    self.widget.set_alerts(next_cpu, st.gpu_alert_c);
                    let _ = self.tx.send(ControlCmd::SetTheme(st.accent_rgb, next_cpu, st.gpu_alert_c));
                    self.taskbar.refresh();
                }
            }
            DragSlider::GpuAlert => {
                let frac = ((lx - SLIDER_GPU_ALERT.x) / SLIDER_GPU_ALERT.w).clamp(0.0, 1.0);
                let next_gpu = (60.0 + frac * 40.0).round() as u8;
                if next_gpu != st.gpu_alert_c {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).gpu_alert_c = next_gpu;
                    self.widget.set_alerts(st.cpu_alert_c, next_gpu);
                    let _ = self.tx.send(ControlCmd::SetTheme(st.accent_rgb, st.cpu_alert_c, next_gpu));
                    self.taskbar.refresh();
                }
            }
            DragSlider::Brightness => {
                let frac = ((lx - SLIDER_BRIGHTNESS.x) / SLIDER_BRIGHTNESS.w).clamp(0.0, 1.0);
                let next_b = (15.0 + frac * 85.0).round() as u8;
                if next_b != st.widget_brightness {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).widget_brightness = next_b;
                    let _ = self.tx.send(ControlCmd::SetBrightness(next_b));
                }
            }
            DragSlider::None => {}
        }
    }

    fn handle_left_down(&mut self, mx: i32, my: i32) -> StudioWinAction {
        let (lx, ly) = self.client_to_logical(mx, my);
        let mut act = StudioWinAction::default();

        // Top bar buttons
        if BTN_MINIMIZE.contains(lx, ly) {
            act.minimize = true;
            return act;
        }
        if BTN_CLOSE.contains(lx, ly) {
            act.close = true;
            return act;
        }
        if ly <= TOP_H {
            act.start_drag = true;
            return act;
        }

        // Left rail tab switching
        for (i, r) in TAB_RECTS.iter().enumerate() {
            if r.contains(lx, ly) {
                if self.tab != i {
                    self.tab = i;
                    if i >= 1 {
                        self.request_async_inventory();
                    }
                    act.invalidate = true;
                }
                return act;
            }
        }

        let st = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();

        match self.tab {
            0 => {
                // 5-Mode Dock pills (MON / AUD / GAL / PAD / LIF)
                for i in 0..5 {
                    if mode_pill_rect(i).contains(lx, ly) {
                        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.device_mode = i as u8;
                        guard.widget_page = i as u8;
                        drop(guard);
                        let _ = self.tx.send(ControlCmd::SetMode(i as u8));
                        act.invalidate = true;
                        return act;
                    }
                }
                // Watchfaces (inside MON)
                for i in 0..4 {
                    if face_rect(i).contains(lx, ly) {
                        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.widget_active_face = i as u8;
                        guard.device_mode = 0;
                        guard.widget_page = 0;
                        drop(guard);
                        let _ = self.tx.send(ControlCmd::SetPage(i as u8));
                        act.invalidate = true;
                        return act;
                    }
                }
                // Accent swatches
                for (i, (rgb, _)) in ACCENT_PRESETS.iter().enumerate() {
                    if accent_rect(i).contains(lx, ly) {
                        self.state.lock().unwrap_or_else(|e| e.into_inner()).accent_rgb = *rgb;
                        self.widget.set_accent(*rgb);
                        let _ = self.tx.send(ControlCmd::SetTheme(*rgb, st.cpu_alert_c, st.gpu_alert_c));
                        self.taskbar.refresh();
                        act.invalidate = true;
                        return act;
                    }
                }
                // Sliders
                if SLIDER_CPU_ALERT.contains(lx, ly) {
                    self.dragging = DragSlider::CpuAlert;
                    self.apply_slider(DragSlider::CpuAlert, lx);
                    act.capture = Some(true);
                    act.invalidate = true;
                    return act;
                }
                if SLIDER_GPU_ALERT.contains(lx, ly) {
                    self.dragging = DragSlider::GpuAlert;
                    self.apply_slider(DragSlider::GpuAlert, lx);
                    act.capture = Some(true);
                    act.invalidate = true;
                    return act;
                }
                if SLIDER_BRIGHTNESS.contains(lx, ly) {
                    self.dragging = DragSlider::Brightness;
                    self.apply_slider(DragSlider::Brightness, lx);
                    act.capture = Some(true);
                    act.invalidate = true;
                    return act;
                }
                // Opacity presets
                let opacities: [u8; 4] = [100, 92, 82, 70];
                for (i, pct) in opacities.iter().enumerate() {
                    if opacity_rect(i).contains(lx, ly) {
                        self.state.lock().unwrap_or_else(|e| e.into_inner()).widget_opacity = *pct;
                        self.widget.set_opacity(*pct);
                        act.invalidate = true;
                        return act;
                    }
                }
                // Taskbar Pixel Bar controls
                if TOGGLE_TASKBAR.contains(lx, ly) {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).taskbar_visible = !st.taskbar_visible;
                    self.taskbar.toggle_visible();
                    act.invalidate = true;
                    return act;
                }
                if TOGGLE_TASKBAR_FS.contains(lx, ly) {
                    let next_hide = !st.taskbar_hide_fullscreen;
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).taskbar_hide_fullscreen = next_hide;
                    self.taskbar.set_hide_fullscreen(next_hide);
                    act.invalidate = true;
                    return act;
                }
                if BTN_TASKBAR_STYLE.contains(lx, ly) {
                    let next_style = (st.taskbar_style + 1) % 3;
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).taskbar_style = next_style;
                    self.taskbar.set_style(next_style);
                    act.invalidate = true;
                    return act;
                }
                // Toggles
                if TOGGLE_STRIP.contains(lx, ly) {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).widget_visible = !st.widget_visible;
                    self.widget.toggle_visible();
                    act.invalidate = true;
                    return act;
                }
                if TOGGLE_TOPMOST.contains(lx, ly) {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).widget_topmost = !st.widget_topmost;
                    self.widget.toggle_topmost();
                    act.invalidate = true;
                    return act;
                }
                if TOGGLE_CLICKTHROUGH.contains(lx, ly) {
                    let next = !st.widget_click_through;
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).widget_click_through = next;
                    self.widget.set_click_through(next);
                    act.invalidate = true;
                    return act;
                }
                if TOGGLE_AUTO_PILOT.contains(lx, ly) {
                    let next = !st.auto_pilot;
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).auto_pilot = next;
                    let _ = self.tx.send(ControlCmd::SetAutoPilot(next));
                    act.invalidate = true;
                    return act;
                }
                if BTN_PAD_PROFILE.contains(lx, ly) {
                    let next = (st.pad_profile + 1) % 3;
                    {
                        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        g.pad_profile = next;
                        g.pad.profile = next;
                    }
                    let _ = self.tx.send(ControlCmd::SetPadProfile(next));
                    act.invalidate = true;
                    return act;
                }
                if TOGGLE_LIGHT_THEME.contains(lx, ly) {
                    let next = !st.light_theme;
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).light_theme = next;
                    let _ = self.tx.send(ControlCmd::SetLightTheme(next));
                    act.invalidate = true;
                    return act;
                }
                if TOGGLE_DEMO.contains(lx, ly) {
                    let next = !st.demo_mode;
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).demo_mode = next;
                    let _ = self.tx.send(ControlCmd::SetDemo(next));
                    act.invalidate = true;
                    return act;
                }
            }
            1 => {
                if BTN_RESCAN_USB.contains(lx, ly) {
                    let _ = self.tx.send(ControlCmd::RescanUsb);
                    self.request_async_inventory();
                    self.status_msg = "已触发后台 USB 串口重扫...".to_string();
                    act.invalidate = true;
                    return act;
                }
                if BTN_ELEVATE_ADMIN.contains(lx, ly) {
                    if !self.is_admin {
                        relaunch_elevated_async(self.tx.clone(), true);
                        self.status_msg = "已弹出 UAC 提权确认（同意后自动以管理员重启并恢复控制中心）".to_string();
                    } else {
                        let next = !st.rot180;
                        self.state.lock().unwrap_or_else(|e| e.into_inner()).rot180 = next;
                        let _ = self.tx.send(ControlCmd::SetRot180(next));
                        self.status_msg = if next {
                            "已切换副屏为 180° 倒装（PPA 硬件零开销）".to_string()
                        } else {
                            "已恢复副屏为 0° 正装方向".to_string()
                        };
                    }
                    act.invalidate = true;
                    return act;
                }
                if BTN_UPLOAD_POSTER.contains(lx, ly) && st.connected_port.is_some() {
                    if let Some(path) = crate::gallery_upload::pick_image_file(self.hwnd) {
                        self.start_poster_upload(path);
                        act.invalidate = true;
                    }
                    return act;
                }
                if BTN_CLEAR_GALLERY.contains(lx, ly) && st.connected_port.is_some() {
                    self.start_clear_gallery();
                    act.invalidate = true;
                    return act;
                }
            }
            2 => {
                if BTN_REFRESH_PORTS.contains(lx, ly) {
                    self.request_async_inventory();
                    self.status_msg = "正在后台刷新串口与备份清单...".to_string();
                    act.invalidate = true;
                    return act;
                }
                for (i, (port, _)) in self.com_ports.iter().take(5).enumerate() {
                    if port_pill_rect(i).contains(lx, ly) {
                        self.selected_port = Some(port.clone());
                        self.status_msg = format!("已选中目标串口: {}", port);
                        act.invalidate = true;
                        return act;
                    }
                }
                if BTN_BACKUP_FLASH.contains(lx, ly) {
                    if let Some(port) = self.selected_port.clone() {
                        let script = self.project_root.join("tools").join("backup_factory_flash.ps1");
                        if script.exists() {
                            let cmd = format!(
                                "& '{}' -Port '{}'; Write-Host ''; Read-Host '备份完成，按回车键关闭窗口' | Out-Null",
                                script.display().to_string().replace('\'', "''"),
                                port
                            );
                            match self.launch_maintenance(&cmd, &self.project_root) {
                                Ok(()) => {
                                    self.status_msg = format!(
                                        "正在交接串口并启动原厂备份 ({}) — 请在弹出的终端中查看进度",
                                        port
                                    );
                                }
                                Err(e) => self.status_msg = e,
                            }
                        } else {
                            self.status_msg = format!("未找到备份脚本: {}", script.display());
                        }
                    } else {
                        self.status_msg = "请先连接 ESP32-P4 并选择一个 COM 串口".to_string();
                    }
                    act.invalidate = true;
                    return act;
                }
                if BTN_RESTORE_FLASH.contains(lx, ly) {
                    if let Some(port) = self.selected_port.clone()
                    {
                        let script = self.project_root.join("tools").join("restore_factory_flash.ps1");
                        if script.exists() {
                            let backups_dir = self.project_root.join("backups").display().to_string().replace('\'', "''");
                            let cmd = format!(
                                "Add-Type -AssemblyName System.Windows.Forms; $picker=New-Object Windows.Forms.OpenFileDialog; \
                                 $picker.Filter='Flash backup (*.bin)|*.bin'; \
                                 if (Test-Path -LiteralPath '{backups_dir}') {{ $picker.InitialDirectory='{backups_dir}' }}; \
                                 if ($picker.ShowDialog() -eq 'OK') {{ & '{}' -Port '{}' -BackupFile $picker.FileName; Write-Host ''; Read-Host '恢复流程结束，按回车键关闭窗口' | Out-Null }}",
                                script.display().to_string().replace('\'', "''"),
                                port
                            );
                            match self.launch_maintenance(&cmd, &self.project_root) {
                                Ok(()) => {
                                    self.status_msg = format!(
                                        "正在交接串口并准备恢复 ({}) — 请在终端中确认",
                                        port
                                    );
                                }
                                Err(e) => self.status_msg = e,
                            }
                        } else {
                            self.status_msg = format!("未找到恢复脚本: {}", script.display());
                        }
                    } else {
                        self.status_msg = "请先连接 ESP32-P4 并选择一个 COM 串口".to_string();
                    }
                    act.invalidate = true;
                    return act;
                }
                if BTN_FLASH_MONOLITH.contains(lx, ly) {
                    if let Some(port) = self.selected_port.clone() {
                        let flash_script = self.project_root.join("tools").join("flash_monolith.ps1");
                        let build_dir = self.project_root.join("firmware").join("build");
                        let flash_args = build_dir.join("flash_args");
                        if flash_script.exists() && flash_args.exists() {
                            let cmd = format!(
                                "& '{}' -Port '{}'; Write-Host ''; Read-Host '按回车键关闭窗口' | Out-Null",
                                flash_script.display().to_string().replace('\'', "''"),
                                port
                            );
                            match self.launch_maintenance(&cmd, &self.project_root) {
                                Ok(()) => {
                                    self.status_msg = format!(
                                        "正在交接串口并启动 Monolith 刷机/OTA ({}) — 请在终端查看进度",
                                        port
                                    );
                                }
                                Err(e) => self.status_msg = e,
                            }
                        } else if flash_args.exists() {
                            let py_exe = resolve_esptool_python();
                            let cmd = format!(
                                "Write-Host '=== CaseSubscreen Monolith Firmware Flash ({}) ===' -ForegroundColor Cyan; \
                                 . '{}'; Invoke-WithPortLease '{}' {{ & '{}' -m esptool --chip esp32p4 -p '{}' -b 460800 --before default-reset --after hard-reset write-flash '@flash_args'; \
                                 if ($LASTEXITCODE -ne 0) {{ throw '刷写失败' }} }}; Write-Host '`n烧录流程结束。如成功，拔插或切换至右侧 USB 口即可生效。' -ForegroundColor Green; Write-Host ''; Read-Host '按回车键关闭窗口' | Out-Null",
                                port,
                                self.project_root.join("tools/with_port_lease.ps1").display().to_string().replace('\'',"''"), port,
                                py_exe.replace('\'', "''"),
                                port
                            );
                            match self.launch_maintenance(&cmd, &build_dir) {
                                Ok(()) => {
                                    self.status_msg = format!(
                                        "正在交接串口并启动 Monolith 刷机 ({}) — 请在终端查看进度",
                                        port
                                    );
                                }
                                Err(e) => self.status_msg = e,
                            }
                        } else {
                            self.status_msg = format!("未找到 flash_args: {}", flash_args.display());
                        }
                    } else {
                        self.status_msg = "请先连接 ESP32-P4 并选择一个 COM 串口".to_string();
                    }
                    act.invalidate = true;
                    return act;
                }
                if BTN_UPDATE_INSTALL.contains(lx, ly) && self.install_status.update_available() {
                    if let (Some(src), Some(hash)) = (
                        self.install_status.candidate_path.clone(),
                        self.install_status.candidate_hash.clone(),
                    ) {
                        let old_short = short_hash(self.install_status.installed_hash.as_deref()).to_string();
                        let new_short = short_hash(Some(&hash)).to_string();
                        let enable_auto = self.autostart_enabled;
                        let pending = Arc::clone(&self.pending_status);
                        let hwnd_raw = self.hwnd.0 as isize;
                        thread::spawn(move || {
                            let prompt = format!(
                                "确认将新构建原子部署到 Program Files 并热重启？\n\n源文件: {}\n目标: C:\\Program Files\\CaseSubscreen\\case-subscreen-agent.exe\n版本变更: {} -> {}\nSHA-256: {}",
                                src.display(),
                                old_short,
                                new_short,
                                hash
                            );
                            if crate::windows_process::confirm(&prompt) {
                                run_deploy_update_script(src, hash, enable_auto, true);
                            } else {
                                *pending.lock().unwrap_or_else(|e| e.into_inner()) =
                                    Some("已取消安装件更新".to_string());
                                let hwnd = HWND(hwnd_raw as *mut _);
                                unsafe {
                                    if IsWindow(hwnd).as_bool() {
                                        let _ = PostMessageW(hwnd, WM_S_STATUS, WPARAM(0), LPARAM(0));
                                    }
                                }
                            }
                        });
                        self.status_msg = format!(
                            "等待确认更新安装件 ({} -> {})，确认后将校验哈希并无缝热重启",
                            short_hash(self.install_status.installed_hash.as_deref()),
                            short_hash(self.install_status.candidate_hash.as_deref())
                        );
                    }
                    act.invalidate = true;
                    return act;
                }
                if BTN_AUTOSTART_ON.contains(lx, ly) && !self.autostart_enabled {
                    run_autostart_script(true);
                    self.status_msg = "已请求注册开机静默自启任务（若弹出 UAC 请允许，约 2 秒后自动刷新）".to_string();
                    act.invalidate = true;
                    return act;
                }
                if BTN_AUTOSTART_OFF.contains(lx, ly) && self.autostart_enabled {
                    run_autostart_script(false);
                    self.status_msg = "已请求移除开机自启任务（约 2 秒后自动刷新状态）".to_string();
                    act.invalidate = true;
                    return act;
                }
            }
            _ => {}
        }

        act
    }
}

thread_local! {
    static STUDIO_RT: RefCell<Option<StudioRuntime>> = const { RefCell::new(None) };
}

// Clean read-only view for rendering without overlapping &mut renderer / &StudioRuntime borrows
struct StudioView<'a> {
    tab: usize,
    hover: Option<(f32, f32)>,
    is_admin: bool,
    com_ports: &'a [(String, bool)],
    selected_port: Option<&'a str>,
    project_root: &'a Path,
    backup_count: usize,
    latest_backup: Option<(&'a str, f64)>,
    firmware_kb: Option<f64>,
    firmware_tag: Option<&'a str>,
    autostart_enabled: bool,
    install_status: &'a InstallStatus,
    status_msg: &'a str,
}

unsafe fn apply_studio_action(hwnd: HWND, act: StudioWinAction) {
    if let Some(cap) = act.capture {
        if cap {
            let _ = SetCapture(hwnd);
        } else {
            let _ = ReleaseCapture();
        }
    }
    if act.start_drag {
        let _ = ReleaseCapture();
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
    }
    if act.minimize {
        let _ = ShowWindow(hwnd, SW_MINIMIZE);
    }
    if act.close {
        let _ = DestroyWindow(hwnd);
        return;
    }
    if act.invalidate {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

unsafe extern "system" fn studio_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // ALWAYS BeginPaint + EndPaint unconditionally so Win32 never enters an infinite WM_PAINT loop.
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            STUDIO_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        let mut rc = RECT::default();
                        let _ = GetClientRect(rt.hwnd, &mut rc);
                        let w = (rc.right - rc.left).max(1) as u32;
                        let h = (rc.bottom - rc.top).max(1) as u32;
                        let st = rt.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        rt.last_sample = st.sample_count;
                        rt.last_display_key = Some(StudioDisplayKey::from_state(&st));
                        let view = StudioView {
                            tab: rt.tab,
                            hover: rt.hover,
                            is_admin: rt.is_admin,
                            com_ports: &rt.com_ports,
                            selected_port: rt.selected_port.as_deref(),
                            project_root: &rt.project_root,
                            backup_count: rt.backup_count,
                            latest_backup: rt.latest_backup.as_ref().map(|(n, m)| (n.as_str(), *m)),
                            firmware_kb: rt.firmware_kb,
                            firmware_tag: rt.firmware_tag.as_deref(),
                            autostart_enabled: rt.autostart_enabled,
                            install_status: &rt.install_status,
                            status_msg: &rt.status_msg,
                        };
                        rt.renderer.draw_view(rt.hwnd, w, h, &view, &st);
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_SIZE => {
            if wparam.0 == 1 {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, TIMER_REFRESH_ID);
            } else {
                SetTimer(hwnd, TIMER_REFRESH_ID, 500, None);
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_REFRESH_ID {
                let need_inv = STUDIO_RT.with(|cell| {
                    cell.try_borrow_mut()
                        .ok()
                        .and_then(|mut g| {
                            let rt = g.as_mut()?;
                            let (seq, key) = {
                                let st = rt.state.lock().unwrap_or_else(|e| e.into_inner());
                                (st.sample_count, StudioDisplayKey::from_state(&st))
                            };
                            let key_changed = rt.last_display_key.as_ref() != Some(&key);
                            let sample_changed = seq != rt.last_sample;
                            if rt.tab == 1 {
                                rt.last_sample = seq;
                                rt.last_display_key = Some(key);
                                Some(sample_changed || key_changed)
                            } else if key_changed {
                                rt.last_sample = seq;
                                rt.last_display_key = Some(key);
                                Some(true)
                            } else {
                                rt.last_sample = seq;
                                Some(false)
                            }
                        })
                        .unwrap_or(false)
                });
                if need_inv {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_S_REFRESH => {
            STUDIO_RT.with(|cell| { if let Ok(g) = cell.try_borrow() { if let Some(rt) = g.as_ref() { rt.request_async_inventory(); } } });
            LRESULT(0)
        }
        WM_S_INVENTORY_READY => {
            STUDIO_RT.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    if let Some(rt) = g.as_mut() {
                        rt.apply_inventory_snapshot();
                    }
                }
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_S_STATUS => {
            STUDIO_RT.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    if let Some(rt) = g.as_mut() {
                        if let Some(msg) = rt.pending_status.lock().unwrap_or_else(|e| e.into_inner()).take() {
                            rt.status_msg = msg;
                        }
                    }
                }
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_S_FOCUS => {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mx = (lparam.0 & 0xFFFF) as i16 as i32;
            let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let act = STUDIO_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().map(|rt| rt.handle_left_down(mx, my)))
                    .unwrap_or_default()
            });
            apply_studio_action(hwnd, act);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mx = (lparam.0 & 0xFFFF) as i16 as i32;
            let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (need_track, act) = STUDIO_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let need_track = !rt.tracking_leave;
                        rt.tracking_leave = true;
                        let (lx, ly) = rt.client_to_logical(mx, my);
                        rt.hover = Some((lx, ly));
                        let is_drag = rt.dragging != DragSlider::None;
                        if is_drag {
                            let which = rt.dragging;
                            rt.apply_slider(which, lx);
                        }
                        // Throttle non-drag hover repaints to <=60Hz (safe for 1000Hz-8000Hz gaming mice)
                        let should_inv = is_drag
                            || rt.last_hover_inv.elapsed() >= Duration::from_millis(16);
                        if should_inv {
                            rt.last_hover_inv = Instant::now();
                        }
                        Some((
                            need_track,
                            StudioWinAction {
                                invalidate: should_inv,
                                ..Default::default()
                            },
                        ))
                    })
                    .unwrap_or((false, StudioWinAction::default()))
            });
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            apply_studio_action(hwnd, act);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let had_hover = STUDIO_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.tracking_leave = false;
                        Some(rt.hover.take().is_some())
                    })
                    .unwrap_or(false)
            });
            if had_hover {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let act = STUDIO_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        if rt.dragging != DragSlider::None {
                            rt.dragging = DragSlider::None;
                            Some(StudioWinAction {
                                capture: Some(false),
                                invalidate: true,
                                ..Default::default()
                            })
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default()
            });
            apply_studio_action(hwnd, act);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            STUDIO_RT.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    if let Some(rt) = g.as_mut() {
                        rt.dragging = DragSlider::None;
                    }
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            let act = STUDIO_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let mut a = StudioWinAction::default();
                        match vk {
                            0x31 => {
                                rt.tab = 0;
                                a.invalidate = true;
                            }
                            0x32 => {
                                rt.tab = 1;
                                rt.request_async_inventory();
                                a.invalidate = true;
                            }
                            0x33 => {
                                rt.tab = 2;
                                rt.request_async_inventory();
                                a.invalidate = true;
                            }
                            0x1B => {
                                a.close = true;
                            }
                            _ => {}
                        }
                        Some(a)
                    })
                    .unwrap_or_default()
            });
            apply_studio_action(hwnd, act);
            LRESULT(0)
        }
        0x0233 => {
            // WM_DROPFILES: drag & drop any JPG/PNG/BMP/WEBP straight onto Monolith Studio!
            use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
            let hdrop = HDROP(wparam.0 as *mut _);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            let mut dropped_path: Option<PathBuf> = None;
            if count > 0 {
                let mut buf = vec![0u16; 1024];
                let len = DragQueryFileW(hdrop, 0, Some(&mut buf)) as usize;
                if len > 0 {
                    dropped_path = Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
                }
            }
            DragFinish(hdrop);
            if let Some(path) = dropped_path {
                STUDIO_RT.with(|cell| {
                    if let Ok(mut g) = cell.try_borrow_mut() {
                        if let Some(rt) = g.as_mut() {
                            rt.start_poster_upload(path);
                        }
                    }
                });
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_S_QUIT => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            STUDIO_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(rt) = guard.as_ref() {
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

fn run_studio_thread(
    hwnd_slot: Arc<AtomicIsize>,
    spawning_slot: Arc<AtomicBool>,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    widget: WidgetHandle,
    taskbar: TaskbarHandle,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let renderer = match StudioRenderer::new() {
        Ok(r) => r,
        Err(_) => {
            spawning_slot.store(false, Ordering::Release);
            unsafe { CoUninitialize() };
            return;
        }
    };

    let dpi = unsafe { GetDpiForSystem().max(96) };
    let win_w = ((STUDIO_W * (dpi as f32)) / 96.0).round() as i32;
    let win_h = ((STUDIO_H * (dpi as f32)) / 96.0).round() as i32;

    let hwnd = unsafe {
        let hinst_raw = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let hinst = HINSTANCE(hinst_raw as *mut _);
        let icon_big = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            LR_SHARED | LR_DEFAULTSIZE,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or_default();
        let icon_sm = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or(icon_big);

        let cls_name = w!("CaseSubscreenMonolithStudio");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(studio_wnd_proc),
            hInstance: hinst,
            hIcon: icon_big,
            hIconSm: icon_sm,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: cls_name,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let scr_w = GetSystemMetrics(SM_CXSCREEN).max(1024);
        let scr_h = GetSystemMetrics(SM_CYSCREEN).max(700);
        let x = ((scr_w - win_w) / 2).max(20);
        let y = ((scr_h - win_h) / 2).max(20);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            cls_name,
            w!("MONOLITH STUDIO"),
            WS_POPUP | WS_MINIMIZEBOX,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            hinst,
            None,
        ) else {
            spawning_slot.store(false, Ordering::Release);
            CoUninitialize();
            return;
        };

        if !icon_big.0.is_null() {
            SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(icon_big.0 as isize));
        }
        if !icon_sm.0.is_null() {
            SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(icon_sm.0 as isize));
        }

        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );
        // Enable drag & drop image upload even when Studio is elevated as Administrator (bypass UIPI filter)
        windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
        let _ = windows_sys::Win32::UI::WindowsAndMessaging::ChangeWindowMessageFilterEx(
            hwnd.0 as _,
            0x0233, // WM_DROPFILES
            windows_sys::Win32::UI::WindowsAndMessaging::MSGFLT_ALLOW,
            std::ptr::null_mut(),
        );
        let _ = windows_sys::Win32::UI::WindowsAndMessaging::ChangeWindowMessageFilterEx(
            hwnd.0 as _,
            0x0049, // WM_COPYGLOBALDATA
            windows_sys::Win32::UI::WindowsAndMessaging::MSGFLT_ALLOW,
            std::ptr::null_mut(),
        );
        hwnd
    };

    let rt = StudioRuntime {
        hwnd,
        hwnd_slot: Arc::clone(&hwnd_slot),
        state,
        tx,
        widget,
        taskbar,
        renderer,
        tab: 0,
        hover: None,
        tracking_leave: false,
        last_hover_inv: Instant::now(),
        dragging: DragSlider::None,
        is_admin: is_elevated(),
        com_ports: Vec::new(),
        selected_port: None,
        project_root: detect_project_root(),
        backup_count: 0,
        latest_backup: None,
        latest_backup_path: None,
        firmware_kb: None,
        firmware_tag: None,
        autostart_enabled: false,
        install_status: InstallStatus::default(),
        inv_box: Arc::new(Mutex::new(InventorySnapshot::default())),
        inv_busy: Arc::new(AtomicBool::new(false)),
        pending_status: Arc::new(Mutex::new(None)),
        status_msg: "READY · 所有更改均实时生效并持久化保存（支持直接拖拽图片上传海报）".to_string(),
        next_poster_slot: 0,
        last_sample: 0,
        last_display_key: None,
    };
    rt.request_async_inventory();

    STUDIO_RT.with(|cell| {
        *cell.borrow_mut() = Some(rt);
    });

    hwnd_slot.store(hwnd.0 as isize, Ordering::Release);
    spawning_slot.store(false, Ordering::Release);

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(hwnd, None, false);
        let _ = SetTimer(hwnd, TIMER_REFRESH_ID, 500, None);

        let mut msg = MSG::default();
        if crate::ui_threads::closing() { let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)); }
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Complete resource release on window close
    let _ = hwnd_slot.compare_exchange(hwnd.0 as isize, 0, Ordering::AcqRel, Ordering::Acquire);
    STUDIO_RT.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            *g = None;
        }
    });
    unsafe { CoUninitialize() };
}

#[cfg(test)]
mod deploy_tests {
    use super::*;

    #[test]
    fn install_status_detects_dev_and_installed_updates() {
        let pf = PathBuf::from(r"C:\Program Files\CaseSubscreen\case-subscreen-agent.exe");
        let dev = PathBuf::from(r"D:\Project\case-subscreen\host-agent-rs\target\release\case-subscreen-agent.exe");

        // 1. Running from Program Files, newer dev build exists
        let st = InstallStatus::from_paths(Some(pf.clone()), Some(pf.clone()), Some(dev.clone()), |p| {
            if p == pf { Some("AAAA1111".into()) } else { Some("BBBB2222".into()) }
        });
        assert!(st.running_in_install_dir);
        assert!(st.update_available());
        assert_eq!(st.candidate_path.as_deref(), Some(dev.as_path()));

        // 2. Running from Program Files, already matches dev build
        let st = InstallStatus::from_paths(Some(pf.clone()), Some(pf.clone()), Some(dev.clone()), |_| {
            Some("BBBB2222".into())
        });
        assert!(st.running_in_install_dir);
        assert!(!st.update_available());

        // 3. Running directly from dev build, Program Files has older build
        let st = InstallStatus::from_paths(Some(dev.clone()), Some(pf.clone()), Some(dev.clone()), |p| {
            if p == pf { Some("AAAA1111".into()) } else { Some("CCCC3333".into()) }
        });
        assert!(!st.running_in_install_dir);
        assert!(st.update_available());
        assert_eq!(st.candidate_path.as_deref(), Some(dev.as_path()));

        // 4. Program Files not installed yet
        let st = InstallStatus::from_paths(Some(dev.clone()), Some(pf.clone()), Some(dev.clone()), |p| {
            if p == pf { None } else { Some("CCCC3333".into()) }
        });
        assert!(st.update_available());
    }
}
