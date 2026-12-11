use crate::d2d_loader::{
    create_d2d_factory_single_threaded, create_dwrite_factory_shared,
};
use crate::desktop_widget::WidgetHandle;
use crate::serial_link::list_com_ports;
use crate::sys_info::is_elevated;
use crate::taskbar_pixel::{TaskbarHandle, TASKBAR_STYLE_NAMES};
use crate::tray::{relaunch_elevated_async, run_autostart_script, ControlCmd, SharedState};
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
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetSystemMetrics, IsWindow, LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage,
    HICON, HTCAPTION, ICON_BIG, ICON_SMALL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MSG,
    SM_CXICON, SM_CXSCREEN, SM_CXSMICON, SM_CYICON, SM_CYSCREEN, SM_CYSMICON, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_PAINT,
    WM_SETICON, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_MINIMIZEBOX, WS_POPUP,
};

const STUDIO_W: f32 = 960.0;
const STUDIO_H: f32 = 640.0;
const TOP_H: f32 = 48.0;
const RAIL_W: f32 = 212.0;

const TIMER_REFRESH_ID: usize = 3001;
const WM_S_QUIT: u32 = WM_APP + 40;
const WM_S_REFRESH: u32 = WM_APP + 43;
const WM_S_FOCUS: u32 = WM_APP + 41;
const WM_S_INVENTORY_READY: u32 = WM_APP + 42;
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

// Tab 0 (APPEARANCE) geometry
fn face_rect(i: usize) -> RectF {
    RectF::new(240.0 + (i as f32) * 175.0, 96.0, 165.0, 74.0)
}
fn accent_rect(i: usize) -> RectF {
    RectF::new(240.0 + (i as f32) * 140.0, 210.0, 130.0, 48.0)
}
const SLIDER_CPU_ALERT: RectF = RectF::new(240.0, 316.0, 326.0, 26.0);
const SLIDER_GPU_ALERT: RectF = RectF::new(240.0, 372.0, 326.0, 26.0);
const SLIDER_BRIGHTNESS: RectF = RectF::new(602.0, 316.0, 328.0, 26.0);
fn opacity_rect(i: usize) -> RectF {
    RectF::new(602.0 + (i as f32) * 84.0, 370.0, 76.0, 30.0)
}
const TOGGLE_TASKBAR: RectF = RectF::new(240.0, 438.0, 222.0, 38.0);
const TOGGLE_TASKBAR_FS: RectF = RectF::new(472.0, 438.0, 222.0, 38.0);
const BTN_TASKBAR_STYLE: RectF = RectF::new(704.0, 438.0, 226.0, 38.0);
const TOGGLE_STRIP: RectF = RectF::new(240.0, 482.0, 336.0, 38.0);
const TOGGLE_TOPMOST: RectF = RectF::new(594.0, 482.0, 336.0, 38.0);
const TOGGLE_CLICKTHROUGH: RectF = RectF::new(240.0, 526.0, 336.0, 38.0);
const TOGGLE_DEMO: RectF = RectF::new(594.0, 526.0, 336.0, 38.0);

// Tab 1 (DEVICE & LINK) geometry
const BTN_RESCAN_USB: RectF = RectF::new(636.0, 356.0, 294.0, 38.0);
const BTN_ELEVATE_ADMIN: RectF = RectF::new(636.0, 404.0, 294.0, 38.0);

// Tab 2 (FIRMWARE LAB) geometry
const BTN_REFRESH_PORTS: RectF = RectF::new(798.0, 94.0, 132.0, 34.0);
fn port_pill_rect(i: usize) -> RectF {
    RectF::new(240.0 + (i as f32) * 110.0, 94.0, 102.0, 34.0)
}
const BTN_BACKUP_FLASH: RectF = RectF::new(240.0, 240.0, 336.0, 42.0);
const BTN_RESTORE_FLASH: RectF = RectF::new(594.0, 240.0, 336.0, 42.0);
const BTN_FLASH_MONOLITH: RectF = RectF::new(240.0, 384.0, 690.0, 44.0);
const BTN_AUTOSTART_ON: RectF = RectF::new(240.0, 520.0, 336.0, 40.0);
const BTN_AUTOSTART_OFF: RectF = RectF::new(594.0, 520.0, 336.0, 40.0);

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
        let accent_soft = hex_color(st.accent_rgb, 0.16);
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
            format!("CPU {:.0}°C  ·  GPU {:.0}°C  ·  {:.0} FPS", m.cpu_temp, m.gpu_temp, m.reading(crate::metrics::FPS,m.fps))
        } else {
            format!("CPU {:.0}°C  ·  GPU {:.0}°C  ·  {:.0}W", m.cpu_temp, m.gpu_temp, m.total_power())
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
        self.line(&rt, &b, 16.0, 488.0, RAIL_W - 16.0, 488.0, COL_RULE, 1.0);
        self.text(
            &rt,
            &b,
            &self.fonts.section,
            "HARDWARE",
            RectF::new(20.0, 498.0, 170.0, 18.0),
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
            let y = 524.0 + (idx as f32) * 24.0;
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
        self.fill_rect(rt, b, RectF::new(rect.x, cy - 2.0, rect.w, 4.0), COL_TRACK);
        self.fill_rect(rt, b, RectF::new(rect.x, cy - 2.0, fill_w, 4.0), accent);

        // Crisp rectangular Braun thumb
        let tx = (rect.x + fill_w - 5.0).clamp(rect.x, rect.x + rect.w - 10.0);
        self.fill_rect(rt, b, RectF::new(tx, cy - 9.0, 10.0, 18.0), COL_WHITE);
        self.stroke_rect(rt, b, RectF::new(tx, cy - 9.0, 10.0, 18.0), COL_BG, 1.0);
    }

    fn draw_toggle(
        &self,
        rt: &ID2D1HwndRenderTarget,
        b: &ID2D1SolidColorBrush,
        r: RectF,
        title: &str,
        sub: &str,
        on: bool,
        hov: bool,
        accent: D2D1_COLOR_F,
    ) {
        let bg = if hov { COL_HOVER } else { COL_SURFACE };
        self.fill_rect(rt, b, r, bg);
        self.stroke_rect(rt, b, r, if on { accent } else { COL_RULE }, 1.0);
        self.text(
            rt,
            b,
            &self.fonts.body_semi,
            title,
            RectF::new(r.x + 12.0, r.y + 3.0, r.w - 92.0, 17.0),
            COL_WHITE,
            Align::Left,
            true,
        );
        self.text(
            rt,
            b,
            &self.fonts.small,
            sub,
            RectF::new(r.x + 12.0, r.y + 19.0, r.w - 92.0, 16.0),
            COL_MUTED,
            Align::Left,
            true,
        );

        // Sharp geometric ON/OFF pill
        let sw = RectF::new(r.x + r.w - 64.0, r.y + (r.h - 22.0) * 0.5, 52.0, 22.0);
        self.fill_rect(rt, b, sw, if on { accent } else { COL_TRACK });
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            if on { "ON" } else { "OFF" },
            sw,
            if on { COL_BG } else { COL_MUTED },
            Align::Center,
            true,
        );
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

        // 01 WATCHFACE
        self.draw_section_header(rt, b, 66.0, "01 · WATCHFACE LAYOUT / 表盘风格", "SYNCED WITH USB + STRIP");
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
            self.stroke_rect(rt, b, r, if active { accent } else { COL_RULE }, 1.0);
            if active {
                self.fill_rect(rt, b, RectF::new(r.x, r.y, r.w, 3.0), accent);
            }
            self.text(rt, b, &self.fonts.mono_sm, num, RectF::new(r.x + 12.0, r.y + 12.0, 28.0, 16.0), if active { accent } else { COL_MUTED }, Align::Left, true);
            self.text(rt, b, &self.fonts.body_semi, name, RectF::new(r.x + 12.0, r.y + 28.0, r.w - 24.0, 20.0), COL_WHITE, Align::Left, true);
            self.text(rt, b, &self.fonts.small, desc, RectF::new(r.x + 12.0, r.y + 49.0, r.w - 24.0, 16.0), COL_MUTED, Align::Left, true);
        }

        // 02 ACCENT PALETTE
        self.draw_section_header(rt, b, 182.0, "02 · SIGNAL ACCENT / 主题信号色", "SAVED TO WIDGET.INI");
        for (i, (rgb, name)) in ACCENT_PRESETS.iter().enumerate() {
            let r = accent_rect(i);
            let active = (st.accent_rgb & 0x00FF_FFFF) == *rgb;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            let sw_col = hex_color(*rgb, 1.0);
            self.fill_rect(rt, b, r, if active { COL_ACTIVE } else if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if active { sw_col } else { COL_RULE }, 1.0);
            self.fill_rect(rt, b, RectF::new(r.x + 12.0, r.y + 17.0, 14.0, 14.0), sw_col);
            self.text(
                rt,
                b,
                &self.fonts.mono_sm,
                name,
                RectF::new(r.x + 34.0, r.y, r.w - 40.0, r.h),
                if active { COL_WHITE } else { COL_SILVER },
                Align::Left,
                true,
            );
            if active {
                self.fill_rect(rt, b, RectF::new(r.x, r.y + r.h - 2.0, r.w, 2.0), sw_col);
            }
        }

        // 03 THERMAL ALERTS & BRIGHTNESS
        self.draw_section_header(rt, b, 270.0, "03 · THERMAL ALERTS & LUMINANCE / 温控预警与亮度", "DRAG SLIDERS");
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
            RectF::new(602.0, 350.0, 220.0, 18.0),
            COL_SILVER,
            Align::Left,
            true,
        );
        let opacities: [u8; 4] = [100, 92, 82, 70];
        for (i, pct) in opacities.iter().enumerate() {
            let r = opacity_rect(i);
            let active = st.widget_opacity == *pct;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            self.fill_rect(rt, b, r, if active { accent_soft } else if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if active { accent } else { COL_RULE }, 1.0);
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

        // 04 DESKTOP & TASKBAR CONTROLS
        let fs_hint = if st.taskbar_hide_fullscreen {
            "FULLSCREEN: AUTO-HIDE"
        } else {
            "FULLSCREEN: GAME HUD (CLICK-THROUGH)"
        };
        self.draw_section_header(rt, b, 410.0, "04 · TASKBAR PIXEL BAR & DESKTOP STRIP / 任务栏像素条与竖屏浮窗", fs_hint);
        self.draw_toggle(
            rt,
            b,
            TOGGLE_TASKBAR,
            "任务栏像素条",
            "底部任务栏左侧",
            st.taskbar_visible,
            hover.map(|(x, y)| TOGGLE_TASKBAR.contains(x, y)).unwrap_or(false),
            accent,
        );
        self.draw_toggle(
            rt,
            b,
            TOGGLE_TASKBAR_FS,
            "全屏保持显示",
            "游戏内自动防误触穿透",
            !st.taskbar_hide_fullscreen,
            hover.map(|(x, y)| TOGGLE_TASKBAR_FS.contains(x, y)).unwrap_or(false),
            accent,
        );
        // Taskbar background style cycler tile
        {
            let r = BTN_TASKBAR_STYLE;
            let hov = hover.map(|(x, y)| r.contains(x, y)).unwrap_or(false);
            let style_idx = (st.taskbar_style as usize).min(2);
            self.fill_rect(rt, b, r, if hov { COL_HOVER } else { COL_SURFACE });
            self.stroke_rect(rt, b, r, if hov { accent } else { COL_RULE }, 1.0);
            self.text(rt, b, &self.fonts.body_semi, "像素底衬", RectF::new(r.x + 10.0, r.y + 3.0, r.w - 118.0, 17.0), COL_WHITE, Align::Left, true);
            self.text(rt, b, &self.fonts.small, "点击切换风格", RectF::new(r.x + 10.0, r.y + 19.0, r.w - 118.0, 16.0), COL_MUTED, Align::Left, true);
            let pill = RectF::new(r.x + r.w - 106.0, r.y + 8.0, 96.0, 22.0);
            self.fill_rect(rt, b, pill, COL_ACTIVE);
            self.stroke_rect(rt, b, pill, accent, 1.0);
            self.text(rt, b, &self.fonts.mono_sm, TASKBAR_STYLE_NAMES[style_idx], pill, COL_WHITE, Align::Center, true);
        }
        self.draw_toggle(
            rt,
            b,
            TOGGLE_STRIP,
            "竖屏桌面悬浮副屏",
            "440:1920 无框 Direct2D 副屏预览",
            st.widget_visible,
            hover.map(|(x, y)| TOGGLE_STRIP.contains(x, y)).unwrap_or(false),
            accent,
        );
        self.draw_toggle(
            rt,
            b,
            TOGGLE_TOPMOST,
            "竖屏副屏始终置顶",
            "固定于普通应用窗口上方",
            st.widget_topmost,
            hover.map(|(x, y)| TOGGLE_TOPMOST.contains(x, y)).unwrap_or(false),
            accent,
        );
        self.draw_toggle(
            rt,
            b,
            TOGGLE_CLICKTHROUGH,
            "竖屏鼠标穿透（防误触）",
            "点击直接穿透至底层窗口",
            st.widget_click_through,
            hover.map(|(x, y)| TOGGLE_CLICKTHROUGH.contains(x, y)).unwrap_or(false),
            accent,
        );
        self.draw_toggle(
            rt,
            b,
            TOGGLE_DEMO,
            "模拟演示模式 (DEMO)",
            "输出平滑模拟曲线用于视觉预览",
            st.demo_mode,
            hover.map(|(x, y)| TOGGLE_DEMO.contains(x, y)).unwrap_or(false),
            accent,
        );

        // 05 AUTO-DETECTED HARDWARE NAMEPLATE STRIP
        self.line(rt, b, 240.0, 574.0, 930.0, 574.0, COL_RULE, 1.0);
        let cpu_full = if st.cpu_full.is_empty() { "AUTO-DETECTING..." } else { &st.cpu_full };
        let gpu_full = if st.gpu_full.is_empty() { "AUTO-DETECTING..." } else { &st.gpu_full };
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &format!("AUTO NAMEPLATE  ·  CPU: {}   |   GPU: {}", cpu_full, gpu_full),
            RectF::new(240.0, 582.0, 690.0, 20.0),
            COL_MUTED,
            Align::Left,
            true,
        );
        self.text(
            rt,
            b,
            &self.fonts.small,
            "关闭控制中心即释放 Direct2D 渲染资源（任务栏像素条 & 采集守护常驻内存极低）",
            RectF::new(240.0, 604.0, 690.0, 18.0),
            COL_DIM,
            Align::Left,
            true,
        );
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
        let link_str = match &st.connected_port {
            Some(p) => format!("CONNECTED ({})", p),
            None => "STANDBY · POLLING".to_string(),
        };
        self.text(rt, b, &self.fonts.mono_sm, "USB LINK", RectF::new(636.0, 294.0, 90.0, 18.0), COL_MUTED, Align::Left, true);
        self.text(rt, b, &self.fonts.mono_sm, &link_str, RectF::new(726.0, 294.0, 204.0, 18.0), if st.connected_port.is_some() { COL_GREEN } else { COL_WHITE }, Align::Right, true);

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
        self.draw_button(
            rt,
            b,
            BTN_ELEVATE_ADMIN,
            if rt_state.is_admin { "ALREADY ADMINISTRATOR / 已是管理员权限" } else { "ELEVATE TO ADMIN / 以管理员身份重启" },
            hover.map(|(x, y)| BTN_ELEVATE_ADMIN.contains(x, y)).unwrap_or(false),
            !rt_state.is_admin,
            if rt_state.is_admin { None } else { Some(COL_AMBER) },
        );

        // 03 LIVE PROTOCOL FRAME
        self.draw_section_header(rt, b, 466.0, "03 · LIVE TELEMETRY FRAME / 实时下行协议帧 ($M)", "115200 8N1 · XOR CHECKSUM");
        let frame_box = RectF::new(240.0, 498.0, 690.0, 74.0);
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
            RectF::new(254.0, 501.0, 662.0, 47.0),
            COL_WHITE,
            Align::Left,
            true,
        );

        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &rt_state.status_msg,
            RectF::new(240.0, 586.0, 690.0, 22.0),
            accent,
            Align::Left,
            true,
        );
        self.text(rt, b, &self.fonts.mono_sm, &latency, RectF::new(248.0, 551.0, 676.0, 16.0), COL_SILVER, Align::Left, true);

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
        self.draw_section_header(rt, b, 304.0, "03 · MONOLITH FIRMWARE FLASH / 一键刷入 5 页 Monolith 固件", "ESP-IDF 6.1 ESPTOOL");
        let fw_line = match rt_state.firmware_kb {
            Some(kb) => format!("固件已就绪: firmware/build/case_subscreen_monitor.bin  ({:.1} KB · 0 ERRORS)", kb),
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

        // 04 WINDOWS AUTOSTART
        self.draw_section_header(rt, b, 452.0, "04 · WINDOWS AUTOSTART / 开机最高权限静默自启", "TASK SCHEDULER");
        let auto_txt = if rt_state.autostart_enabled {
            "当前状态: 已启用 (CaseSubscreenAgent · 最高权限无 UAC 弹窗)"
        } else {
            "当前状态: 未启用（开机不会自动启动后台监控守护）"
        };
        self.text(
            rt,
            b,
            &self.fonts.small,
            auto_txt,
            RectF::new(240.0, 484.0, 690.0, 22.0),
            if rt_state.autostart_enabled { COL_GREEN } else { COL_SILVER },
            Align::Left,
            true,
        );
        self.draw_button(
            rt,
            b,
            BTN_AUTOSTART_ON,
            "ENABLE AUTOSTART / 启用开机静默自启",
            hover.map(|(x, y)| BTN_AUTOSTART_ON.contains(x, y)).unwrap_or(false),
            true,
            if !rt_state.autostart_enabled { Some(accent) } else { None },
        );
        self.draw_button(
            rt,
            b,
            BTN_AUTOSTART_OFF,
            "DISABLE AUTOSTART / 取消开机自启",
            hover.map(|(x, y)| BTN_AUTOSTART_OFF.contains(x, y)).unwrap_or(false),
            rt_state.autostart_enabled,
            None,
        );

        // Status line at bottom
        self.line(rt, b, 240.0, 578.0, 930.0, 578.0, COL_RULE_DIM, 1.0);
        self.text(
            rt,
            b,
            &self.fonts.mono_sm,
            &rt_state.status_msg,
            RectF::new(240.0, 588.0, 690.0, 24.0),
            accent,
            Align::Left,
            true,
        );
    }
}

#[derive(Clone, Default)]
struct InventorySnapshot {
    com_ports: Vec<(String, bool)>,
    backup_count: usize,
    latest_backup: Option<(String, f64)>,
    latest_backup_path: Option<PathBuf>,
    firmware_kb: Option<f64>,
    autostart_enabled: bool,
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
    autostart_enabled: bool,
    inv_box: Arc<Mutex<InventorySnapshot>>,
    inv_busy: Arc<AtomicBool>,
    status_msg: String,
    last_sample: u64,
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
    let firmware_kb = fs::metadata(&fw_bin)
        .ok()
        .map(|m| (m.len() as f64) / 1024.0);
    let autostart_enabled = check_autostart_enabled();

    InventorySnapshot {
        com_ports,
        backup_count,
        latest_backup,
        latest_backup_path,
        firmware_kb,
        autostart_enabled,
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
        self.autostart_enabled = snap.autostart_enabled;

        if let Some(ref sel) = self.selected_port {
            if !self.com_ports.iter().any(|(p, _)| p == sel) {
                self.selected_port = None;
            }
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

    fn apply_slider(&mut self, which: DragSlider, lx: f32) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match which {
            DragSlider::CpuAlert => {
                let frac = ((lx - SLIDER_CPU_ALERT.x) / SLIDER_CPU_ALERT.w).clamp(0.0, 1.0);
                let next_cpu = (60.0 + frac * 40.0).round() as u8;
                if next_cpu != st.cpu_alert_c {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).cpu_alert_c = next_cpu;
                    self.widget.set_alerts(next_cpu, st.gpu_alert_c);
                    self.taskbar.refresh();
                }
            }
            DragSlider::GpuAlert => {
                let frac = ((lx - SLIDER_GPU_ALERT.x) / SLIDER_GPU_ALERT.w).clamp(0.0, 1.0);
                let next_gpu = (60.0 + frac * 40.0).round() as u8;
                if next_gpu != st.gpu_alert_c {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).gpu_alert_c = next_gpu;
                    self.widget.set_alerts(st.cpu_alert_c, next_gpu);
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
                // Watchfaces
                for i in 0..4 {
                    if face_rect(i).contains(lx, ly) {
                        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.widget_active_face = i as u8;
                        guard.widget_page = i as u8;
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
                if BTN_ELEVATE_ADMIN.contains(lx, ly) && !self.is_admin {
                    relaunch_elevated_async(self.tx.clone());
                    self.status_msg = "已弹出 UAC 提权确认（同意后自动以管理员重启，取消则继续运行）".to_string();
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
                                "& '{}' -Port '{}'",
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
                            let cmd=format!(
                                "Add-Type -AssemblyName System.Windows.Forms; $picker=New-Object Windows.Forms.OpenFileDialog; \
                                 $picker.Filter='Flash backup (*.bin)|*.bin'; $picker.InitialDirectory='{}'; \
                                 if($picker.ShowDialog() -eq 'OK') {{ & '{}' -Port '{}' -BackupFile $picker.FileName }}",
                                self.project_root.join("backups").display().to_string().replace('\'',"''"),
                                script.display().to_string().replace('\'',"''"),port);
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
                    }
                    act.invalidate = true;
                    return act;
                }
                if BTN_FLASH_MONOLITH.contains(lx, ly) {
                    if let Some(port) = self.selected_port.clone() {
                        let build_dir = self.project_root.join("firmware").join("build");
                        let flash_args = build_dir.join("flash_args");
                        if flash_args.exists() {
                            let py_exe = resolve_esptool_python();
                            let cmd = format!(
                                "Write-Host '=== CaseSubscreen Monolith Firmware Flash ({}) ===' -ForegroundColor Cyan; \
                                 . '{}'; Invoke-WithPortLease '{}' {{ & '{}' -m esptool --chip esp32p4 -p '{}' -b 460800 --before default-reset --after hard-reset write-flash '@flash_args'; \
                                 if ($LASTEXITCODE -ne 0) {{ throw '刷写失败' }} }}; Write-Host '`n烧录流程结束。如成功，拔插或等待自动重启即可生效。' -ForegroundColor Green",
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
                if BTN_AUTOSTART_ON.contains(lx, ly) {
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
    autostart_enabled: bool,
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
                            autostart_enabled: rt.autostart_enabled,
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
                            let seq = rt.state.lock().unwrap_or_else(|e| e.into_inner()).sample_count;
                            let changed = seq != rt.last_sample;
                            rt.last_sample = seq;
                            Some(changed && rt.tab != 2)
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
        WM_S_FOCUS => {
            let _ = ShowWindow(hwnd, SW_RESTORE);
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
            let act = STUDIO_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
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
                        Some(StudioWinAction {
                            invalidate: should_inv,
                            ..Default::default()
                        })
                    })
                    .unwrap_or_default()
            });
            apply_studio_action(hwnd, act);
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
        autostart_enabled: false,
        inv_box: Arc::new(Mutex::new(InventorySnapshot::default())),
        inv_busy: Arc::new(AtomicBool::new(false)),
        status_msg: "READY · 所有更改均实时生效并持久化保存".to_string(),
        last_sample: 0,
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
