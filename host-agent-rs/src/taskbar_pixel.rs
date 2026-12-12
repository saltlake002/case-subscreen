use crate::tray::{ControlCmd, SharedState};
use crate::widget_state::WidgetPrefs;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
    MonitorFromWindow, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowExW, FindWindowW, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindow, GetWindowLongW,
    GetWindowRect, IsIconic, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    SetWindowLongW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage,
    UpdateLayeredWindow, ASFW_ANY, CS_DBLCLKS, GWL_EXSTYLE, GW_HWNDPREV, HWND_TOPMOST, IDC_ARROW,
    MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, ULW_ALPHA, WM_APP, WM_CAPTURECHANGED, WM_COMMAND, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NULL, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

// Base pixel grid in integer unit `u` (at 100% DPI u=2 => 604x40 full / 478x40 compact).
const GRID_W_FULL: usize = 302;
const GRID_W_COMPACT: usize = 239;
const GRID_H: usize = 20;
const SPARK_LEN: usize = 28;
const DOCK_LEFT: i32 = -1;
const DOCK_RIGHT_TRAY: i32 = -2;
const FPS_HOLD_DURATION: Duration = Duration::from_millis(2500);
const SHELL_CHECK_MIN_INTERVAL: Duration = Duration::from_millis(400);

const TIMER_TASKBAR_ID: usize = 4001;
const WM_TB_TOGGLE: u32 = WM_APP + 60;
const WM_TB_SET_STYLE: u32 = WM_APP + 62;
const WM_TB_REFRESH: u32 = WM_APP + 65;
const WM_TB_SET_HIDE_FS: u32 = WM_APP + 66;
const WM_TB_SAMPLE: u32 = WM_APP + 67;
const WM_TB_ZORDER_CHECK: u32 = WM_APP + 68;
const WM_TB_QUIT: u32 = WM_APP + 69;
const WM_TB_SET_LOCKED: u32 = WM_APP + 70;
const WM_TB_POWER_RESUME: u32 = WM_APP + 71;

// Right-click menu IDs
const TCMD_STYLE_GLASS: usize = 4100;
const TCMD_STYLE_OBSIDIAN: usize = 4101;
const TCMD_STYLE_MATRIX: usize = 4102;
const TCMD_TOGGLE_COMPACT: usize = 4110;
const TCMD_TOGGLE_LOCK: usize = 4111;
const TCMD_DOCK_LEFT: usize = 4112;
const TCMD_TOGGLE_HIDE_FS: usize = 4113;
const TCMD_DOCK_RIGHT: usize = 4114;
const TCMD_OPEN_STUDIO: usize = 4120;
const TCMD_HIDE: usize = 4121;

pub const TASKBAR_STYLE_NAMES: [&str; 3] = ["GLASS PIXEL", "OBSIDIAN BAY", "CRT MATRIX"];

static MSG_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static ACTIVE_TASKBAR_HWND: AtomicIsize = AtomicIsize::new(0);
static ZORDER_CHECK_PENDING: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
pub struct TaskbarHandle {
    hwnd_raw: Arc<AtomicIsize>,
}

impl TaskbarHandle {
    pub fn spawn(
        state: Arc<Mutex<SharedState>>,
        tx: mpsc::Sender<ControlCmd>,
        stop_flag: Arc<AtomicBool>,
        force_visible: bool,
    ) -> Self {
        let hwnd_raw = Arc::new(AtomicIsize::new(0));
        let slot = Arc::clone(&hwnd_raw);
        crate::ui_threads::spawn(move || {
            run_taskbar_thread(slot, state, tx, stop_flag, force_visible);
        });
        Self { hwnd_raw }
    }

    fn post(&self, msg: u32, wp: usize, lp: isize) {
        let raw = self.hwnd_raw.load(Ordering::Acquire);
        if raw != 0 {
            let hwnd = HWND(raw as *mut _);
            unsafe {
                let _ = PostMessageW(hwnd, msg, WPARAM(wp), LPARAM(lp));
            }
        }
    }

    pub fn toggle_visible(&self) {
        self.post(WM_TB_TOGGLE, 0, 0);
    }

    pub fn set_style(&self, style: u8) {
        self.post(WM_TB_SET_STYLE, (style.min(2)) as usize, 0);
    }

    pub fn set_hide_fullscreen(&self, hide: bool) {
        self.post(WM_TB_SET_HIDE_FS, if hide { 1 } else { 0 }, 0);
    }

    pub fn refresh(&self) {
        self.post(WM_TB_REFRESH, 0, 0);
    }

    pub fn notify_sample(&self) {
        self.post(WM_TB_SAMPLE, 0, 0);
    }

    pub fn set_session_locked(&self, locked: bool) {
        self.post(WM_TB_SET_LOCKED, if locked { 1 } else { 0 }, 0);
    }

    pub fn power_resume(&self) {
        self.post(WM_TB_POWER_RESUME, 0, 0);
    }

    pub fn quit(&self) {
        self.post(WM_TB_QUIT, 0, 0);
    }
}

// ---------------------------------------------------------------------------
// Hand-crafted crisp pixel-art bitmap fonts (5x7 bold digits & 3x5 micro tags)
// ---------------------------------------------------------------------------

/// Crisp 5x7 pixel font for large telemetry numbers & symbols.
/// Each byte encodes 5 bits (bit 4 = leftmost pixel, bit 0 = rightmost pixel).
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '°' => [0b01100, 0b10010, 0b01100, 0b00000, 0b00000, 0b00000, 0b00000],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '%' => [0b11001, 0b11010, 0b00100, 0b00100, 0b01011, 0b10011, 0b00000],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        _ => [0; 7],
    }
}

/// Ultra-crisp 3x5 / 5x5 micro pixel font for labels & secondary metrics.
/// Each byte encodes up to 5 bits (bit 4 = leftmost pixel, bit 0 = rightmost).
/// Returns (width_cols, rows).
fn glyph_micro(ch: char) -> (usize, [u8; 5]) {
    match ch.to_ascii_uppercase() {
        '0' => (3, [0b11100, 0b10100, 0b10100, 0b10100, 0b11100]),
        '1' => (3, [0b01000, 0b11000, 0b01000, 0b01000, 0b11100]),
        '2' => (3, [0b11100, 0b00100, 0b11100, 0b10000, 0b11100]),
        '3' => (3, [0b11100, 0b00100, 0b11100, 0b00100, 0b11100]),
        '4' => (3, [0b10100, 0b10100, 0b11100, 0b00100, 0b00100]),
        '5' => (3, [0b11100, 0b10000, 0b11100, 0b00100, 0b11100]),
        '6' => (3, [0b11100, 0b10000, 0b11100, 0b10100, 0b11100]),
        '7' => (3, [0b11100, 0b00100, 0b00100, 0b01000, 0b01000]),
        '8' => (3, [0b11100, 0b10100, 0b11100, 0b10100, 0b11100]),
        '9' => (3, [0b11100, 0b10100, 0b11100, 0b00100, 0b11100]),
        'A' => (3, [0b11100, 0b10100, 0b11100, 0b10100, 0b10100]),
        'B' => (3, [0b11000, 0b10100, 0b11000, 0b10100, 0b11000]),
        'C' => (3, [0b11100, 0b10000, 0b10000, 0b10000, 0b11100]),
        'D' => (3, [0b11000, 0b10100, 0b10100, 0b10100, 0b11000]),
        'E' => (3, [0b11100, 0b10000, 0b11000, 0b10000, 0b11100]),
        'F' => (3, [0b11100, 0b10000, 0b11000, 0b10000, 0b10000]),
        'G' => (4, [0b01110, 0b10000, 0b10110, 0b10010, 0b01110]),
        'H' => (3, [0b10100, 0b10100, 0b11100, 0b10100, 0b10100]),
        'I' => (3, [0b11100, 0b01000, 0b01000, 0b01000, 0b11100]),
        'K' => (3, [0b10100, 0b10100, 0b11000, 0b10100, 0b10100]),
        'L' => (3, [0b10000, 0b10000, 0b10000, 0b10000, 0b11100]),
        'M' => (5, [0b10001, 0b11011, 0b10101, 0b10001, 0b10001]),
        'N' => (4, [0b10010, 0b11010, 0b10110, 0b10010, 0b10010]),
        'O' => (3, [0b11100, 0b10100, 0b10100, 0b10100, 0b11100]),
        'P' => (3, [0b11100, 0b10100, 0b11100, 0b10000, 0b10000]),
        'R' => (3, [0b11100, 0b10100, 0b11000, 0b10100, 0b10100]),
        'S' => (3, [0b11100, 0b10000, 0b11100, 0b00100, 0b11100]),
        'T' => (3, [0b11100, 0b01000, 0b01000, 0b01000, 0b01000]),
        'U' => (3, [0b10100, 0b10100, 0b10100, 0b10100, 0b11100]),
        'V' => (3, [0b10100, 0b10100, 0b10100, 0b10100, 0b01000]),
        'W' => (5, [0b10001, 0b10001, 0b10101, 0b10101, 0b01010]),
        'X' => (3, [0b10100, 0b10100, 0b01000, 0b10100, 0b10100]),
        'Y' => (3, [0b10100, 0b10100, 0b01000, 0b01000, 0b01000]),
        '%' => (4, [0b10010, 0b00100, 0b01000, 0b10010, 0b00000]),
        '.' => (2, [0b00000, 0b00000, 0b00000, 0b00000, 0b10000]),
        ':' => (2, [0b00000, 0b10000, 0b00000, 0b10000, 0b00000]),
        '/' => (3, [0b00100, 0b00100, 0b01000, 0b10000, 0b10000]),
        '-' => (3, [0b00000, 0b00000, 0b11100, 0b00000, 0b00000]),
        ' ' => (2, [0; 5]),
        _ => (2, [0; 5]),
    }
}

/// Choose an integer pixel unit `u` so every glyph stroke and LED dot renders
/// 1:1 on physical pixels with zero fractional nearest-neighbor shimmer.
/// - 100% DPI (48px taskbar) => u = 2 (40px tall)
/// - 125% DPI (60px taskbar) => u = 2 (40px tall, crisp native 1:1 pixels)
/// - 150% DPI (72px taskbar) => u = 3 (60px tall, exact 1.5x native grid)
/// - 175% DPI (84px taskbar) => u = 4 (80px tall)
/// - 200% DPI (96px taskbar) => u = 4 (80px tall, exact 2.0x native grid)
fn choose_pixel_unit(dpi: u32, tb_h: i32) -> i32 {
    let ideal = ((dpi.max(96) as f32 / 96.0) * 2.0).round() as i32;
    let max_fit = ((tb_h - 4) / GRID_H as i32).max(2);
    ideal.clamp(2, 6).min(max_fit)
}

#[derive(Clone, Copy)]
struct StripPalette {
    shadow_enabled: bool,
    shadow_rgb: u32,
    shadow_alpha: u8,
    fg_primary: u32,
    fg_secondary: u32,
    fg_muted: u32,
    fg_dim: u32,
    dot_lit_base: u32,
    dot_off_rgb: u32,
    dot_off_alpha: u8,
    spark_off_rgb: u32,
    spark_off_alpha: u8,
    divider_rgb: u32,
    divider_alpha: u8,
    stem_rgb: u32,
    stem_alpha: u8,
    hover_rgb: u32,
    hover_alpha: u8,
}

impl StripPalette {
    fn for_style(style: u8, light_taskbar: bool) -> Self {
        let glass = style == 0;
        if glass && light_taskbar {
            // Adaptive light Windows 11 taskbar palette: high-contrast deep ink + subtle bright halo
            Self {
                shadow_enabled: true,
                shadow_rgb: 0xFFFFFF,
                shadow_alpha: 135,
                fg_primary: 0x141418,
                fg_secondary: 0x282830,
                fg_muted: 0x50505C,
                fg_dim: 0x60606C,
                dot_lit_base: 0x1C1C22,
                dot_off_rgb: 0x000000,
                dot_off_alpha: 34,
                spark_off_rgb: 0x000000,
                spark_off_alpha: 30,
                divider_rgb: 0x4A4A54,
                divider_alpha: 95,
                stem_rgb: 0x62626E,
                stem_alpha: 115,
                hover_rgb: 0x000000,
                hover_alpha: 55,
            }
        } else if glass {
            // Classic translucent dark Windows 11 taskbar palette
            Self {
                shadow_enabled: true,
                shadow_rgb: 0x000000,
                shadow_alpha: 175,
                fg_primary: 0xF5F5F3,
                fg_secondary: 0xE8E8E6,
                fg_muted: 0xA8A8A6,
                fg_dim: 0x8E8E92,
                dot_lit_base: 0xF2F2EF,
                dot_off_rgb: 0xFFFFFF,
                dot_off_alpha: 36,
                spark_off_rgb: 0xFFFFFF,
                spark_off_alpha: 34,
                divider_rgb: 0x7A7A80,
                divider_alpha: 110,
                stem_rgb: 0x383840,
                stem_alpha: 120,
                hover_rgb: 0xFFFFFF,
                hover_alpha: 72,
            }
        } else {
            // OBSIDIAN BAY & CRT MATRIX own their dark chassis regardless of OS theme
            Self {
                shadow_enabled: false,
                shadow_rgb: 0x000000,
                shadow_alpha: 0,
                fg_primary: 0xF5F5F3,
                fg_secondary: 0xE8E8E6,
                fg_muted: 0xA8A8A6,
                fg_dim: 0x8E8E92,
                dot_lit_base: 0xF2F2EF,
                dot_off_rgb: 0x26262C,
                dot_off_alpha: 95,
                spark_off_rgb: 0x24242A,
                spark_off_alpha: 85,
                divider_rgb: 0x3A3A40,
                divider_alpha: 180,
                stem_rgb: 0x383840,
                stem_alpha: 180,
                hover_rgb: 0x52525C,
                hover_alpha: 225,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Premultiplied BGRA Pixel Canvas (1:1 native physical pixel art buffer)
// ---------------------------------------------------------------------------

struct PixelCanvas {
    w: usize,
    h: usize,
    pixels: Vec<u32>, // Premultiplied 0xAARRGGBB
}

impl PixelCanvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            pixels: vec![0u32; w * h],
        }
    }

    fn clear(&mut self, argb_premul: u32) {
        self.pixels.fill(argb_premul);
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, rgb: u32, alpha: u8) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || alpha == 0 {
            return;
        }
        let idx = (y as usize) * self.w + (x as usize);
        let sa = alpha as u32;
        let sr = (((rgb >> 16) & 0xFF) * sa + 127) / 255;
        let sg = (((rgb >> 8) & 0xFF) * sa + 127) / 255;
        let sb = ((rgb & 0xFF) * sa + 127) / 255;

        if sa == 255 {
            self.pixels[idx] = (255 << 24) | (sr << 16) | (sg << 8) | sb;
            return;
        }

        let dst = self.pixels[idx];
        let da = (dst >> 24) & 0xFF;
        let dr = (dst >> 16) & 0xFF;
        let dg = (dst >> 8) & 0xFF;
        let db = dst & 0xFF;
        let inv = 255 - sa;

        let oa = (sa + (da * inv + 127) / 255).min(255);
        let or = (sr + (dr * inv + 127) / 255).min(255);
        let og = (sg + (dg * inv + 127) / 255).min(255);
        let ob = (sb + (db * inv + 127) / 255).min(255);
        self.pixels[idx] = (oa << 24) | (or << 16) | (og << 8) | ob;
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32, alpha: u8) {
        for py in y..(y + h) {
            for px in x..(x + w) {
                self.blend_px(px, py, rgb, alpha);
            }
        }
    }

    /// Draws a crisp pixel block with an optional subtle translucent shadow/halo for glass legibility.
    fn dot_shadowed(
        &mut self,
        x: i32,
        y: i32,
        size: i32,
        rgb: u32,
        alpha: u8,
        pal: &StripPalette,
        shadow_off: i32,
    ) {
        if pal.shadow_enabled {
            let sa = ((alpha as u32 * pal.shadow_alpha as u32) / 255) as u8;
            self.fill_rect(x + shadow_off, y + shadow_off, size, size, pal.shadow_rgb, sa);
        }
        self.fill_rect(x, y, size, size, rgb, alpha);
    }

    fn measure_5x7(&self, s: &str, scale: i32) -> i32 {
        let mut w = 0i32;
        for (i, ch) in s.chars().enumerate() {
            if i > 0 {
                w += scale;
            }
            let gw = match ch {
                '.' => 3,
                '°' => 4,
                ' ' => 3,
                _ => 5,
            };
            w += gw * scale;
        }
        w
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_5x7(
        &mut self,
        x: i32,
        y: i32,
        s: &str,
        scale: i32,
        rgb: u32,
        alpha: u8,
        pal: &StripPalette,
        shadow_off: i32,
    ) {
        let mut cx = x;
        for ch in s.chars() {
            if ch == ' ' {
                cx += 4 * scale;
                continue;
            }
            let rows = glyph_5x7(ch);
            let gw = match ch {
                '.' => 3,
                '°' => 4,
                _ => 5,
            };
            if pal.shadow_enabled {
                for (r, &bits) in rows.iter().enumerate() {
                    for c in 0..gw {
                        if (bits & (1 << (4 - c))) != 0 {
                            self.fill_rect(
                                cx + (c as i32) * scale + shadow_off,
                                y + (r as i32) * scale + shadow_off,
                                scale,
                                scale,
                                pal.shadow_rgb,
                                pal.shadow_alpha,
                            );
                        }
                    }
                }
            }
            for (r, &bits) in rows.iter().enumerate() {
                for c in 0..gw {
                    if (bits & (1 << (4 - c))) != 0 {
                        self.fill_rect(
                            cx + (c as i32) * scale,
                            y + (r as i32) * scale,
                            scale,
                            scale,
                            rgb,
                            alpha,
                        );
                    }
                }
            }
            cx += (gw as i32 + 1) * scale;
        }
    }

    fn measure_micro(&self, s: &str, scale: i32) -> i32 {
        let mut w = 0i32;
        for (i, ch) in s.chars().enumerate() {
            let (gw, _) = glyph_micro(ch);
            if i > 0 {
                w += scale;
            }
            w += (gw as i32) * scale;
        }
        w
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_micro(
        &mut self,
        x: i32,
        y: i32,
        s: &str,
        scale: i32,
        rgb: u32,
        alpha: u8,
        pal: &StripPalette,
        shadow_off: i32,
    ) {
        let mut cx = x;
        for ch in s.chars() {
            let (gw, rows) = glyph_micro(ch);
            if pal.shadow_enabled {
                let sa = pal.shadow_alpha.saturating_sub(10);
                for (r, &bits) in rows.iter().enumerate() {
                    for c in 0..gw {
                        if (bits & (1 << (4 - c))) != 0 {
                            self.fill_rect(
                                cx + (c as i32) * scale + shadow_off,
                                y + (r as i32) * scale + shadow_off,
                                scale,
                                scale,
                                pal.shadow_rgb,
                                sa,
                            );
                        }
                    }
                }
            }
            for (r, &bits) in rows.iter().enumerate() {
                for c in 0..gw {
                    if (bits & (1 << (4 - c))) != 0 {
                        self.fill_rect(
                            cx + (c as i32) * scale,
                            y + (r as i32) * scale,
                            scale,
                            scale,
                            rgb,
                            alpha,
                        );
                    }
                }
            }
            cx += (gw as i32 + 1) * scale;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_micro_right(
        &mut self,
        right_x: i32,
        y: i32,
        s: &str,
        scale: i32,
        rgb: u32,
        alpha: u8,
        pal: &StripPalette,
        shadow_off: i32,
    ) {
        let w = self.measure_micro(s, scale);
        self.draw_micro(right_x - w, y, s, scale, rgb, alpha, pal, shadow_off);
    }

    /// 20-column x 3-row Braun/Nothing dot-matrix LED load meter, uniform integer dots at every DPI.
    #[allow(clippy::too_many_arguments)]
    fn draw_dot_meter(
        &mut self,
        slot_x: i32,
        slot_y: i32,
        u: i32,
        pct: f32,
        accent_rgb: u32,
        alert_hot: bool,
        pal: &StripPalette,
        shadow_off: i32,
    ) {
        const COLS: i32 = 20;
        const ROWS: i32 = 3;
        let dot = (3 * u) / 2;
        let pitch = dot + u;
        let meter_w = (COLS - 1) * pitch + dot;
        let meter_h = (ROWS - 1) * pitch + dot;
        let x0 = slot_x + ((49 * u - meter_w).max(0) / 2);
        let y0 = slot_y + ((7 * u - meter_h).max(0) / 2);

        let p = pct.clamp(0.0, 100.0);
        let lit_cols = if p > 0.5 {
            ((p / 100.0) * (COLS as f32)).ceil().clamp(1.0, COLS as f32) as i32
        } else {
            0
        };

        for c in 0..COLS {
            let is_lit = c < lit_cols;
            let is_red_zone = c >= 17;
            let col_rgb = if !is_lit {
                pal.dot_off_rgb
            } else if alert_hot || is_red_zone {
                0xE52521
            } else if c >= 12 {
                accent_rgb
            } else {
                pal.dot_lit_base
            };
            let col_a = if is_lit { 255 } else { pal.dot_off_alpha };
            for r in 0..ROWS {
                let dx = x0 + c * pitch;
                let dy = y0 + r * pitch;
                if is_lit {
                    self.dot_shadowed(dx, dy, dot, col_rgb, col_a, pal, shadow_off);
                } else {
                    self.fill_rect(dx, dy, dot, dot, col_rgb, col_a);
                }
            }
        }
    }

    fn draw_pixel_divider(&mut self, x: i32, u: i32, pal: &StripPalette) {
        let mut y = 3 * u + u / 2;
        let y_end = 16 * u;
        while y <= y_end {
            self.fill_rect(x, y, u, u, pal.divider_rgb, pal.divider_alpha);
            y += 2 * u;
        }
    }

    fn copy_to_dib(&self, dst: &mut [u32]) {
        if dst.len() == self.pixels.len() {
            dst.copy_from_slice(&self.pixels);
        }
    }
}

/// Zero-allocation stack string formatter for the taskbar render loop.
struct StackFmt {
    buf: [u8; 24],
    len: usize,
}

impl StackFmt {
    #[inline]
    fn new() -> Self {
        Self {
            buf: [0; 24],
            len: 0,
        }
    }

    #[inline]
    fn push_str(&mut self, s: &str) {
        let bytes = s.as_bytes();
        let avail = self.buf.len() - self.len;
        let mut n = bytes.len().min(avail);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
    }

    #[inline]
    fn push_u32(&mut self, mut v: u32) {
        let mut tmp = [0u8; 10];
        let mut n = 0usize;
        if v == 0 {
            tmp[0] = b'0';
            n = 1;
        } else {
            while v > 0 && n < tmp.len() {
                tmp[n] = b'0' + (v % 10) as u8;
                v /= 10;
                n += 1;
            }
        }
        for i in (0..n).rev() {
            if self.len < self.buf.len() {
                self.buf[self.len] = tmp[i];
                self.len += 1;
            }
        }
    }

    #[inline]
    fn fmt_int_suffix(val: f32, max_val: f32, suffix: &str) -> Self {
        let mut f = Self::new();
        if !val.is_finite() {
            f.push_str("--");
            return f;
        }
        f.push_u32(val.clamp(0.0, max_val).round() as u32);
        f.push_str(suffix);
        f
    }

    #[inline]
    fn fmt_one_dec_suffix(val: f32, max_val: f32, suffix: &str) -> Self {
        let mut f = Self::new();
        if !val.is_finite() {
            f.push_str("--");
            return f;
        }
        let tenths = (val.clamp(0.0, max_val) * 10.0).round() as u32;
        f.push_u32(tenths / 10);
        f.push_str(".");
        f.push_u32(tenths % 10);
        f.push_str(suffix);
        f
    }

    #[inline]
    fn as_str(&self) -> &str {
        unsafe { std::str::from_utf8_unchecked(&self.buf[..self.len]) }
    }
}

#[inline]
fn quantize_spark_level(val: f32) -> u8 {
    let v = val.clamp(0.0, 100.0);
    if v > 0.5 {
        ((v / 100.0) * 7.0).ceil().clamp(1.0, 7.0) as u8
    } else {
        0
    }
}

fn pack_sparkline(hist_cpu: &VecDeque<f32>, hist_gpu: &VecDeque<f32>) -> [u8; SPARK_LEN] {
    let mut out = [0u8; SPARK_LEN];
    for c in 0..SPARK_LEN {
        let cpu_l = quantize_spark_level(hist_cpu.get(c).copied().unwrap_or(0.0));
        let gpu_l = quantize_spark_level(hist_gpu.get(c).copied().unwrap_or(0.0));
        out[c] = (gpu_l << 4) | (cpu_l & 0x0F);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_pixel_strip(
    canvas: &mut PixelCanvas,
    st: &SharedState,
    spark_packed: &[u8; SPARK_LEN],
    u: i32,
    style: u8,
    compact: bool,
    light_taskbar: bool,
    hovered: bool,
    fps_display: Option<(f32, f32, u16)>,
) {
    let w = canvas.w as i32;
    let h = canvas.h as i32;
    let accent = st.accent_rgb & 0x00FF_FFFF;
    let pal = StripPalette::for_style(style, light_taskbar);
    let shadow_off = (u / 2).max(1);
    let bw = (u / 2).max(1);
    let notch = u;
    let m = st.metrics;

    // 1. Background treatment
    match style {
        // 0 = GLASS PIXEL: alpha=1 invisible hit plane so clicks/drags work anywhere
        // while keeping the translucent Windows 11 taskbar 100% pure underneath.
        0 => {
            canvas.clear(0x0100_0000);
            if hovered {
                // Subtle corner pixel brackets on hover to hint draggability cleanly
                let brk = 3 * u;
                canvas.fill_rect(0, 0, brk, bw, pal.hover_rgb, pal.hover_alpha);
                canvas.fill_rect(0, 0, bw, brk, pal.hover_rgb, pal.hover_alpha);
                canvas.fill_rect(w - brk, 0, brk, bw, pal.hover_rgb, pal.hover_alpha);
                canvas.fill_rect(w - bw, 0, bw, brk, pal.hover_rgb, pal.hover_alpha);
                canvas.fill_rect(0, h - bw, brk, bw, pal.hover_rgb, pal.hover_alpha);
                canvas.fill_rect(0, h - brk, bw, brk, pal.hover_rgb, pal.hover_alpha);
                canvas.fill_rect(w - brk, h - bw, brk, bw, pal.hover_rgb, pal.hover_alpha);
                canvas.fill_rect(w - bw, h - brk, bw, brk, pal.hover_rgb, pal.hover_alpha);
            }
        }
        // 1 = OBSIDIAN BAY: crisp notched pixel chassis with structural border
        1 => {
            canvas.clear(0x0000_0000);
            let border_col = if hovered { pal.hover_rgb } else { 0x2E2E34 };
            canvas.fill_rect(notch, 0, w - notch * 2, h, 0x070709, 205);
            canvas.fill_rect(0, notch, notch, h - notch * 2, 0x070709, 205);
            canvas.fill_rect(w - notch, notch, notch, h - notch * 2, 0x070709, 205);
            canvas.fill_rect(notch, 0, w - notch * 2, bw, border_col, 225);
            canvas.fill_rect(notch, h - bw, w - notch * 2, bw, border_col, 225);
            canvas.fill_rect(0, notch, bw, h - notch * 2, border_col, 225);
            canvas.fill_rect(w - bw, notch, bw, h - notch * 2, border_col, 225);
            // Corner pixel notches
            canvas.fill_rect(bw, bw, bw, bw, border_col, 225);
            canvas.fill_rect(w - bw * 2, bw, bw, bw, border_col, 225);
            canvas.fill_rect(bw, h - bw * 2, bw, bw, border_col, 225);
            canvas.fill_rect(w - bw * 2, h - bw * 2, bw, bw, border_col, 225);
        }
        // 2 = CRT MATRIX: dark translucent backplane + uniform unlit LED dot matrix grid
        _ => {
            canvas.clear(0x0000_0000);
            let border_col = if hovered { pal.hover_rgb } else { 0x2B2B30 };
            canvas.fill_rect(notch, 0, w - notch * 2, h, 0x050507, 215);
            canvas.fill_rect(0, notch, notch, h - notch * 2, 0x050507, 215);
            canvas.fill_rect(w - notch, notch, notch, h - notch * 2, 0x050507, 215);
            let mut gy = u + u / 2;
            while gy < h - u {
                let mut gx = 2 * u;
                while gx < w - u - u / 2 {
                    canvas.fill_rect(gx, gy, u, u, 0x1A1A1F, 125);
                    gx += 2 * u;
                }
                gy += 2 * u;
            }
            canvas.fill_rect(notch, 0, w - notch * 2, bw, border_col, 225);
            canvas.fill_rect(notch, h - bw, w - notch * 2, bw, border_col, 225);
            canvas.fill_rect(0, notch, bw, h - notch * 2, border_col, 225);
            canvas.fill_rect(w - bw, notch, bw, h - notch * 2, border_col, 225);
        }
    }

    // Left telemetry status beacon (steady zero-blink LED: green=USB linked, accent=desktop live, dim=starting)
    let beacon_col = if st.connected_port.is_some() {
        0x22C55E
    } else if st.sample_count > 0 {
        accent
    } else {
        pal.fg_dim
    };
    canvas.dot_shadowed(4 * u, 3 * u + u / 2, 2 * u, beacon_col, 255, &pal, shadow_off);
    canvas.fill_rect(4 * u + u / 2, 7 * u, u, 9 * u + u / 2, pal.stem_rgb, pal.stem_alpha);

    let top_y = 2 * u + u / 2;
    let bot_y = 9 * u + u / 2;

    // ==================== MODULE 1: CPU (9u .. 87u) ====================
    let cpu_hot = (m.valid & crate::metrics::CPU_TEMP != 0) && m.cpu_temp >= st.cpu_alert_c as f32;
    let cpu_temp_col = if cpu_hot { 0xE52521 } else { pal.fg_primary };
    let cpu_temp_fmt = StackFmt::fmt_int_suffix(
        if m.valid & crate::metrics::CPU_TEMP != 0 { m.cpu_temp } else { f32::NAN },
        125.0,
        "°",
    );
    let cpu_w_fmt = StackFmt::fmt_int_suffix(
        if m.valid & crate::metrics::CPU_POWER_W != 0 { m.cpu_power_w } else { f32::NAN },
        999.0,
        "W",
    );
    let cpu_u_fmt = StackFmt::fmt_int_suffix(
        if m.valid & crate::metrics::CPU_USAGE != 0 { m.cpu_usage } else { f32::NAN },
        100.0,
        "%",
    );

    canvas.draw_micro(9 * u, top_y, "CPU", u, accent, 255, &pal, shadow_off);
    canvas.draw_micro(38 * u, top_y, cpu_u_fmt.as_str(), u, pal.fg_secondary, 255, &pal, shadow_off);
    canvas.draw_micro_right(87 * u, top_y, cpu_w_fmt.as_str(), u, pal.fg_muted, 235, &pal, shadow_off);
    canvas.draw_text_5x7(9 * u, bot_y, cpu_temp_fmt.as_str(), u, cpu_temp_col, 255, &pal, shadow_off);
    canvas.draw_dot_meter(38 * u, bot_y, u, m.cpu_usage, accent, cpu_hot, &pal, shadow_off);

    canvas.draw_pixel_divider(92 * u, u, &pal);

    // ==================== MODULE 2: GPU (97u .. 175u) ====================
    let gpu_hot = (m.valid & crate::metrics::GPU_TEMP != 0) && m.gpu_temp >= st.gpu_alert_c as f32;
    let gpu_temp_col = if gpu_hot { 0xE52521 } else { pal.fg_primary };
    let gpu_temp_fmt = StackFmt::fmt_int_suffix(
        if m.valid & crate::metrics::GPU_TEMP != 0 { m.gpu_temp } else { f32::NAN },
        125.0,
        "°",
    );
    let gpu_w_fmt = StackFmt::fmt_int_suffix(
        if m.valid & crate::metrics::GPU_POWER_W != 0 { m.gpu_power_w } else { f32::NAN },
        999.0,
        "W",
    );
    let gpu_u_fmt = StackFmt::fmt_int_suffix(
        if m.valid & crate::metrics::GPU_USAGE != 0 { m.gpu_usage } else { f32::NAN },
        100.0,
        "%",
    );

    let gpu_tag_col = if style == 0 && light_taskbar { pal.fg_secondary } else { 0xD2D2D0 };
    canvas.draw_micro(97 * u, top_y, "GPU", u, gpu_tag_col, 255, &pal, shadow_off);
    canvas.draw_micro(126 * u, top_y, gpu_u_fmt.as_str(), u, pal.fg_secondary, 255, &pal, shadow_off);
    canvas.draw_micro_right(175 * u, top_y, gpu_w_fmt.as_str(), u, pal.fg_muted, 235, &pal, shadow_off);
    canvas.draw_text_5x7(97 * u, bot_y, gpu_temp_fmt.as_str(), u, gpu_temp_col, 255, &pal, shadow_off);
    canvas.draw_dot_meter(126 * u, bot_y, u, m.gpu_usage, accent, gpu_hot, &pal, shadow_off);

    canvas.draw_pixel_divider(180 * u, u, &pal);

    // ==================== MODULE 3: FPS (in-game, debounced) or RAM/VRAM (185u .. 233u) ====================
    if let Some((fps_v, low_v, fps_valid)) = fps_display {
        let fps_fmt = StackFmt::fmt_int_suffix(
            if fps_valid & crate::metrics::FPS != 0 { fps_v } else { f32::NAN },
            999.0,
            "",
        );
        let low_fmt = StackFmt::fmt_int_suffix(
            if fps_valid & crate::metrics::FPS_1P_LOW != 0 { low_v } else { f32::NAN },
            999.0,
            "",
        );
        canvas.draw_micro(185 * u, top_y, "FPS", u, accent, 255, &pal, shadow_off);
        canvas.draw_micro_right(233 * u, top_y, low_fmt.as_str(), u, pal.fg_muted, 225, &pal, shadow_off);
        let fw = canvas.measure_5x7(fps_fmt.as_str(), u);
        canvas.draw_text_5x7(
            185 * u + ((48 * u - fw).max(0) / 2),
            bot_y,
            fps_fmt.as_str(),
            u,
            pal.fg_primary,
            255,
            &pal,
            shadow_off,
        );
    } else {
        let ram_fmt = StackFmt::fmt_one_dec_suffix(
            if m.valid & crate::metrics::RAM_USED_GB != 0 { m.ram_used_gb } else { f32::NAN },
            999.0,
            "G",
        );
        let vrm_fmt = StackFmt::fmt_one_dec_suffix(
            if m.valid & crate::metrics::VRAM_USED_GB != 0 { m.vram_used_gb } else { f32::NAN },
            999.0,
            "G",
        );
        let row1_y = 3 * u + u / 2;
        let row2_y = 11 * u + u / 2;
        canvas.draw_micro(185 * u, row1_y, "RAM", u, pal.fg_muted, 240, &pal, shadow_off);
        canvas.draw_micro_right(233 * u, row1_y, ram_fmt.as_str(), u, pal.fg_primary, 255, &pal, shadow_off);
        canvas.draw_micro(185 * u, row2_y, "VRM", u, pal.fg_dim, 235, &pal, shadow_off);
        canvas.draw_micro_right(233 * u, row2_y, vrm_fmt.as_str(), u, pal.fg_secondary, 245, &pal, shadow_off);
    }

    // ==================== MODULE 4: 28-COL PIXEL SPARKLINE (243u .. 298u) ====================
    if !compact && w >= (GRID_W_FULL as i32 * u) {
        canvas.draw_pixel_divider(238 * u, u, &pal);
        let sx0 = 243 * u;
        let sy0 = 3 * u + u / 2;
        const ROWS: i32 = 7;
        let dot = u;
        let pitch = 2 * u;

        for (c, &packed) in spark_packed.iter().enumerate() {
            let cpu_lvl = (packed & 0x0F) as i32;
            let gpu_lvl = (packed >> 4) as i32;

            for r in 0..ROWS {
                let row_from_bottom = ROWS - 1 - r;
                let dx = sx0 + (c as i32) * pitch;
                let dy = sy0 + r * pitch;

                let is_gpu_peak = gpu_lvl > 0 && row_from_bottom == (gpu_lvl - 1);
                let is_cpu_fill = row_from_bottom < cpu_lvl;
                let is_gpu_fill = row_from_bottom < gpu_lvl;

                if is_gpu_peak {
                    canvas.dot_shadowed(dx, dy, dot, accent, 255, &pal, shadow_off);
                } else if is_cpu_fill {
                    let bright = if row_from_bottom == cpu_lvl - 1 { 255 } else { 185 };
                    canvas.dot_shadowed(dx, dy, dot, pal.fg_primary, bright, &pal, shadow_off);
                } else if is_gpu_fill {
                    canvas.dot_shadowed(dx, dy, dot, accent, 150, &pal, shadow_off);
                } else {
                    canvas.fill_rect(dx, dy, dot, dot, pal.spark_off_rgb, pal.spark_off_alpha);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Win32 Taskbar Docking, Theme/DPI/Fullscreen Detection & Layered Runtime
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
struct RenderKey {
    displayed: [i32; 10],
    valid: u16,
    showing_fps: bool,
    spark_packed: [u8; SPARK_LEN],
    accent_rgb: u32,
    cpu_alert_c: u8,
    gpu_alert_c: u8,
    beacon_state: u8, // 0=starting, 1=desktop, 2=usb linked
    style: u8,
    compact: bool,
    light_taskbar: bool,
    hovered: bool,
    x: i32,
    y: i32,
    phys_w: usize,
    phys_h: usize,
}

struct TaskbarRuntime {
    hwnd: HWND,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    stop_flag: Arc<AtomicBool>,
    prefs: WidgetPrefs,
    visible: bool,
    session_locked: bool,
    hidden_for_fullscreen: bool,
    fs_click_through: bool,
    light_taskbar: bool,
    hovered: bool,
    hist_cpu: VecDeque<f32>,
    hist_gpu: VecDeque<f32>,
    hist_seeded: bool,
    fps_hold_until: Option<Instant>,
    held_fps: f32,
    held_fps_1p: f32,
    held_fps_valid: u16,
    canvas: PixelCanvas,
    px_unit: i32,
    mem_dc: HDC,
    old_bmp: HGDIOBJ,
    dib_bmp: HBITMAP,
    dib_bits: *mut u32,
    phys_w: usize,
    phys_h: usize,
    history_clock: Instant,
    last_history_sec: u64,
    last_shell_check: Instant,
    last_render_key: Option<RenderKey>,
    dragging: bool,
    drag_moved: bool,
    drag_start_x: i32,
    in_menu: bool,
    drag_offset_x: i32,
    cur_x: i32,
    cur_y: i32,
}

impl Drop for TaskbarRuntime {
    fn drop(&mut self) {
        self.release_surface();
    }
}

impl TaskbarRuntime {
    fn release_surface(&mut self) {
        self.dib_bits = std::ptr::null_mut();
        self.phys_w = 0;
        self.phys_h = 0;
        self.last_render_key = None;
        unsafe {
            // Restore stock bitmap into mem_dc BEFORE deleting dib_bmp (Win32 GDI requirement)
            if !self.mem_dc.0.is_null() && !self.old_bmp.0.is_null() {
                SelectObject(self.mem_dc, self.old_bmp);
                self.old_bmp = HGDIOBJ::default();
            }
            if !self.dib_bmp.0.is_null() {
                let _ = DeleteObject(self.dib_bmp);
                self.dib_bmp = HBITMAP::default();
            }
            if !self.mem_dc.0.is_null() {
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            }
        }
    }
}

#[derive(Default)]
struct TbWinAction {
    show: Option<bool>,
    reassert_topmost: bool,
    click_through: Option<bool>,
    capture: Option<bool>,
    render_now: bool,
    force_render: bool,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads Windows 10/11 `SystemUsesLightTheme` (1 = light taskbar, 0 = dark taskbar).
fn query_system_light_taskbar() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
    };
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let val_name: Vec<u16> = "SystemUsesLightTheme\0".encode_utf16().collect();
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut data: u32 = 0;
        let mut data_len: u32 = std::mem::size_of::<u32>() as u32;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            (&mut data as *mut u32).cast::<u8>(),
            &mut data_len,
        );
        let _ = RegCloseKey(hkey);
        rc == 0 && ty == REG_DWORD && data != 0
    }
}

fn query_taskbar_rect() -> Option<(HWND, RECT)> {
    unsafe {
        let Ok(tb) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) else {
            return None;
        };
        if tb.0.is_null() {
            return None;
        }
        let mut rc = RECT::default();
        if GetWindowRect(tb, &mut rc).is_ok() {
            Some((tb, rc))
        } else {
            None
        }
    }
}

fn query_tray_notify_left(tb: HWND) -> Option<i32> {
    unsafe {
        let Ok(tray) = FindWindowExW(tb, None, w!("TrayNotifyWnd"), PCWSTR::null()) else {
            return None;
        };
        if tray.0.is_null() {
            return None;
        }
        let mut rc = RECT::default();
        if GetWindowRect(tray, &mut rc).is_ok() && rc.left > 0 {
            Some(rc.left)
        } else {
            None
        }
    }
}

fn monitor_rect_for_window(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon.0.is_null() {
            return None;
        }
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            Some(mi.rcMonitor)
        } else {
            None
        }
    }
}

fn class_name_matches(hwnd: HWND, candidates: &[&str]) -> bool {
    let mut cls = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut cls) };
    let n = (len.max(0) as usize).min(cls.len());
    let slice = &cls[..n];
    candidates.iter().any(|&name| {
        slice.len() == name.len()
            && slice.iter().zip(name.bytes()).all(|(&w, b)| w == b as u16)
    })
}

/// Windows 11 Start Menu / Search / Quick Settings / System Tray flyouts.
/// We must neither mistake them for fullscreen apps nor jump above them in Z-order.
fn is_shell_overlay_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    class_name_matches(
        hwnd,
        &[
            "Windows.UI.Core.CoreWindow",
            "XamlExplorerHostIslandWindow",
            "TopLevelWindowForOverflowXamlIsland",
            "Shell_InputSwitchTopLevelWindow",
            "NotifyIconOverflowWindow",
        ],
    )
}

fn is_desktop_shell_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    class_name_matches(hwnd, &["Progman", "WorkerW", "Shell_TrayWnd"])
}

/// Known browser / media player window classes whose fullscreen mode is typically
/// video playback (YouTube, Bilibili, PotPlayer, VLC, mpv, UWP Movies) rather than a 3D game.
fn is_video_or_browser_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    class_name_matches(
        hwnd,
        &[
            "Chrome_WidgetWin_1",
            "MozillaWindowClass",
            "ApplicationFrameWindow",
            "PotPlayer64",
            "PotPlayer",
            "mpv",
            "QWidget",
            "MediaPlayerClassicW",
            "WMPlayerApp",
        ],
    )
}

fn is_d3d_or_presentation_fullscreen() -> bool {
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    let mut state: i32 = 0;
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    hr == 0 && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
}

/// Returns `(is_fullscreen_or_hidden, shell_overlay_active, is_video_or_browser_fs)`.
/// Scoped strictly to the monitor hosting `Shell_TrayWnd` so secondary-monitor fullscreen
/// apps never falsely hide or click-through the primary taskbar strip.
fn inspect_shell_state(my_hwnd: HWND) -> (bool, bool, bool) {
    unsafe {
        let Some((tb, tb_rc)) = query_taskbar_rect() else {
            return (false, false, false);
        };
        let mon_rc = monitor_rect_for_window(tb).unwrap_or(RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN).max(640),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(480),
        });
        if !IsWindowVisible(tb).as_bool() || tb_rc.top >= mon_rc.bottom - 4 {
            return (true, false, false);
        }

        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == my_hwnd || fg == tb {
            return (false, false, false);
        }
        if is_shell_overlay_window(fg) {
            return (false, true, false);
        }
        if is_desktop_shell_window(fg) || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return (false, false, false);
        }

        let tb_mon = MonitorFromWindow(tb, MONITOR_DEFAULTTONEAREST);
        let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if fg_mon != tb_mon {
            return (false, false, false);
        }

        let video_cls = is_video_or_browser_window(fg);
        if is_d3d_or_presentation_fullscreen() {
            return (true, false, video_cls);
        }

        let mut fr = RECT::default();
        if GetWindowRect(fg, &mut fr).is_ok() {
            let covers = fr.left <= mon_rc.left
                && fr.top <= mon_rc.top
                && fr.right >= mon_rc.right
                && fr.bottom >= mon_rc.bottom;
            if covers {
                return (true, false, video_cls);
            }
        }
        (false, false, false)
    }
}

/// Checks if Shell_TrayWnd or a borderless fullscreen foreground window jumped above us in Z-order.
fn window_is_above_us(my_hwnd: HWND, include_fg: bool) -> bool {
    unsafe {
        let tb = query_taskbar_rect().map(|(h, _)| h);
        let fg = if include_fg {
            let f = GetForegroundWindow();
            if !f.0.is_null() && f != my_hwnd && !is_shell_overlay_window(f) {
                Some(f)
            } else {
                None
            }
        } else {
            None
        };
        let mut cur = my_hwnd;
        for _ in 0..24 {
            let Ok(prev) = GetWindow(cur, GW_HWNDPREV) else {
                break;
            };
            if prev.0.is_null() {
                break;
            }
            if tb == Some(prev) || fg == Some(prev) {
                return true;
            }
            cur = prev;
        }
        false
    }
}

unsafe extern "system" fn foreground_event_hook(
    _hook: windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    _hwnd: windows_sys::Win32::Foundation::HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let raw = ACTIVE_TASKBAR_HWND.load(Ordering::Acquire);
    if raw != 0 && !ZORDER_CHECK_PENDING.swap(true, Ordering::AcqRel) {
        let _ = PostMessageW(HWND(raw as *mut _), WM_TB_ZORDER_CHECK, WPARAM(0), LPARAM(0));
    }
}

impl TaskbarRuntime {
    fn grid_width(&self) -> usize {
        if self.prefs.taskbar_compact {
            GRID_W_COMPACT
        } else {
            GRID_W_FULL
        }
    }

    fn ensure_surface(&mut self) {
        let dpi = unsafe {
            let d = GetDpiForWindow(self.hwnd);
            if d >= 96 { d } else { 96 }
        };
        let tb_h = query_taskbar_rect()
            .map(|(_, rc)| (rc.bottom - rc.top).max(36))
            .unwrap_or(((48.0 * dpi as f32) / 96.0).round() as i32);
        let u = choose_pixel_unit(dpi, tb_h);
        let target_w = self.grid_width() * u as usize;
        let target_h = GRID_H * u as usize;

        if self.canvas.w != target_w || self.canvas.h != target_h || self.px_unit != u {
            self.canvas = PixelCanvas::new(target_w, target_h);
            self.px_unit = u;
        }
        if self.phys_w == target_w && self.phys_h == target_h && !self.dib_bits.is_null() {
            return;
        }

        unsafe {
            // Deselect existing DIB before deleting it to satisfy GDI lifetime rules
            if !self.mem_dc.0.is_null() && !self.old_bmp.0.is_null() {
                SelectObject(self.mem_dc, self.old_bmp);
                self.old_bmp = HGDIOBJ::default();
            }
            if !self.dib_bmp.0.is_null() {
                let _ = DeleteObject(self.dib_bmp);
                self.dib_bmp = HBITMAP::default();
                self.dib_bits = std::ptr::null_mut();
            }
            if self.mem_dc.0.is_null() {
                self.mem_dc = CreateCompatibleDC(HDC::default());
            }

            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: target_w as i32,
                    biHeight: -(target_h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(self.mem_dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                self.old_bmp = SelectObject(self.mem_dc, bmp);
                self.dib_bmp = bmp;
                self.dib_bits = bits as *mut u32;
                self.phys_w = target_w;
                self.phys_h = target_h;
            }
        }
    }

    fn compute_dock_pos(&mut self) {
        let (tb_hwnd, tb_l, tb_t, tb_r, tb_b) = if let Some((h, rc)) = query_taskbar_rect() {
            (Some(h), rc.left, rc.top, rc.right, rc.bottom)
        } else {
            let sw = unsafe { GetSystemMetrics(SM_CXSCREEN).max(1280) };
            let sh = unsafe { GetSystemMetrics(SM_CYSCREEN).max(720) };
            (None, 0, sh - 48, sw, sh)
        };
        let tb_h = (tb_b - tb_t).max(36);
        let y = tb_t + ((tb_h - self.phys_h as i32) / 2).max(0);
        let raw_x = match self.prefs.taskbar_x {
            DOCK_LEFT => tb_l + 18,
            DOCK_RIGHT_TRAY => {
                if let Some(tray_left) = tb_hwnd.and_then(query_tray_notify_left) {
                    tray_left - self.phys_w as i32 - 12
                } else {
                    tb_r - self.phys_w as i32 - 220
                }
            }
            offset if offset >= 0 => tb_l.saturating_add(offset),
            _ => tb_l + 18,
        };
        self.cur_x = dock_x(raw_x, tb_l, tb_r, self.phys_w);
        self.cur_y = y;
    }

    fn sync_shared(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.taskbar_visible = self.visible;
            st.taskbar_style = self.prefs.taskbar_style;
            st.taskbar_compact = self.prefs.taskbar_compact;
            st.taskbar_hide_fullscreen = self.prefs.taskbar_hide_fullscreen;
        }
    }

    fn resolve_fps_display(&mut self, m: &crate::metrics::Metrics, now: Instant) -> Option<(f32, f32, u16)> {
        let live_fps = (m.valid & crate::metrics::FPS != 0) && m.fps > 0.5;
        if live_fps {
            self.held_fps = m.fps;
            self.held_fps_1p = m.fps_1p_low;
            self.held_fps_valid = m.valid & (crate::metrics::FPS | crate::metrics::FPS_1P_LOW);
            self.fps_hold_until = Some(now + FPS_HOLD_DURATION);
            Some((self.held_fps, self.held_fps_1p, self.held_fps_valid))
        } else if let Some(until) = self.fps_hold_until {
            if now < until {
                Some((self.held_fps, self.held_fps_1p, self.held_fps_valid))
            } else {
                self.fps_hold_until = None;
                None
            }
        } else {
            None
        }
    }

    fn render_and_push(&mut self, force: bool) {
        self.ensure_surface();
        if self.dib_bits.is_null() || self.mem_dc.0.is_null() {
            return;
        }
        if !self.dragging {
            self.compute_dock_pos();
        }

        let now = Instant::now();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let tick = self.history_clock.elapsed().as_secs();

        // Advance sparkline history once per second (seeded immediately on first valid sample)
        if (tick != self.last_history_sec || !self.hist_seeded) && st.sample_count > 0 {
            self.last_history_sec = tick;
            let cu = st.metrics.cpu_usage.clamp(0.0, 100.0);
            let gu = st.metrics.gpu_usage.clamp(0.0, 100.0);
            if !self.hist_seeded {
                self.hist_seeded = true;
                for v in &mut self.hist_cpu {
                    *v = cu;
                }
                for v in &mut self.hist_gpu {
                    *v = gu;
                }
            } else {
                self.hist_cpu.pop_front();
                self.hist_cpu.push_back(cu);
                self.hist_gpu.pop_front();
                self.hist_gpu.push_back(gu);
            }
        }

        let m = &st.metrics;
        let fps_display = self.resolve_fps_display(m, now);
        let (disp_fps, disp_low) = fps_display.map(|(f, l, _)| (f, l)).unwrap_or((0.0, 0.0));
        let spark_packed = if self.prefs.taskbar_compact {
            [0u8; SPARK_LEN]
        } else {
            pack_sparkline(&self.hist_cpu, &self.hist_gpu)
        };
        let beacon_state = if st.connected_port.is_some() {
            2
        } else if st.sample_count > 0 {
            1
        } else {
            0
        };

        let key = RenderKey {
            displayed: [
                m.cpu_temp,
                m.cpu_usage,
                m.cpu_power_w,
                m.gpu_temp,
                m.gpu_usage,
                m.gpu_power_w,
                disp_fps,
                disp_low,
                m.ram_used_gb * 10.0,
                m.vram_used_gb * 10.0,
            ]
            .map(|v| v.round() as i32),
            valid: m.valid,
            showing_fps: fps_display.is_some(),
            spark_packed,
            accent_rgb: st.accent_rgb,
            cpu_alert_c: st.cpu_alert_c,
            gpu_alert_c: st.gpu_alert_c,
            beacon_state,
            style: self.prefs.taskbar_style,
            compact: self.prefs.taskbar_compact,
            light_taskbar: self.light_taskbar,
            hovered: self.hovered && !self.fs_click_through && !self.prefs.taskbar_locked,
            x: self.cur_x,
            y: self.cur_y,
            phys_w: self.phys_w,
            phys_h: self.phys_h,
        };
        if !force && self.last_render_key == Some(key) {
            return;
        }

        render_pixel_strip(
            &mut self.canvas,
            &st,
            &spark_packed,
            self.px_unit,
            self.prefs.taskbar_style,
            self.prefs.taskbar_compact,
            self.light_taskbar,
            key.hovered,
            fps_display,
        );

        unsafe {
            let dst = std::slice::from_raw_parts_mut(self.dib_bits, self.phys_w * self.phys_h);
            self.canvas.copy_to_dib(dst);

            let pt_dst = POINT {
                x: self.cur_x,
                y: self.cur_y,
            };
            let sz = SIZE {
                cx: self.phys_w as i32,
                cy: self.phys_h as i32,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let result = UpdateLayeredWindow(
                self.hwnd,
                HDC::default(),
                Some(&pt_dst),
                Some(&sz),
                self.mem_dc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            self.last_render_key = result.is_ok().then_some(key);
        }
    }

    fn handle_tick(&mut self, check_shell_now: bool) -> TbWinAction {
        if self.stop_flag.load(Ordering::Relaxed) || self.in_menu || !self.visible || self.session_locked {
            return TbWinAction::default();
        }

        let now = Instant::now();
        let should_check_shell = check_shell_now
            || now.saturating_duration_since(self.last_shell_check) >= SHELL_CHECK_MIN_INTERVAL;

        if !should_check_shell {
            // Fast path for high-rate 10Hz FPS samples: skip redundant shell/Z-order queries
            if self.hidden_for_fullscreen {
                return TbWinAction::default();
            }
            return TbWinAction {
                render_now: true,
                ..Default::default()
            };
        }
        self.last_shell_check = now;

        let (fs, overlay_active, video_fs) = inspect_shell_state(self.hwnd);
        let has_active_fps = {
            let live = self
                .state
                .lock()
                .map(|st| (st.metrics.valid & crate::metrics::FPS != 0) && st.metrics.fps > 0.5)
                .unwrap_or(false);
            live || self.fps_hold_until.is_some_and(|until| now < until)
        };
        // Hide in fullscreen either when user enabled Hide-Fullscreen, OR when in Game HUD mode
        // watching fullscreen browser/media video with no active 3D game FPS.
        let should_hide = fs && (self.prefs.taskbar_hide_fullscreen || (video_fs && !has_active_fps));
        if should_hide || self.prefs.taskbar_hide_fullscreen {
            let mut act = TbWinAction::default();
            if self.fs_click_through {
                self.fs_click_through = false;
                act.click_through = Some(false);
            }
            if should_hide != self.hidden_for_fullscreen {
                self.hidden_for_fullscreen = should_hide;
                act.show = Some(!should_hide);
                act.render_now = !should_hide;
                act.force_render = !should_hide;
                act.reassert_topmost = !should_hide && !overlay_active;
                return act;
            }
            if self.hidden_for_fullscreen {
                return act;
            }
            act.reassert_topmost = !overlay_active && window_is_above_us(self.hwnd, false);
            act.render_now = true;
            return act;
        }

        // Fullscreen Keep-Visible (Game HUD) mode: stay visible above borderless fullscreen games
        // and auto-enable WS_EX_TRANSPARENT click-through while fullscreen so game clicks never snag.
        let mut act = TbWinAction {
            render_now: true,
            ..Default::default()
        };
        if self.hidden_for_fullscreen {
            self.hidden_for_fullscreen = false;
            act.show = Some(true);
            act.force_render = true;
            act.reassert_topmost = !overlay_active;
        }
        if fs != self.fs_click_through {
            self.fs_click_through = fs;
            act.click_through = Some(fs);
        }
        if !act.reassert_topmost && !overlay_active {
            act.reassert_topmost = window_is_above_us(self.hwnd, fs);
        }
        act
    }
}

thread_local! {
    static TB_RT: RefCell<Option<TaskbarRuntime>> = const { RefCell::new(None) };
}

unsafe fn apply_tb_action(hwnd: HWND, act: TbWinAction) {
    if let Some(cap) = act.capture {
        if cap {
            let _ = SetCapture(hwnd);
        } else {
            let _ = ReleaseCapture();
        }
    }
    if act.render_now {
        TB_RT.with(|cell| {
            if let Ok(mut g) = cell.try_borrow_mut() {
                if let Some(rt) = g.as_mut() {
                    rt.render_and_push(act.force_render || act.show.is_some());
                }
            }
        });
    }
    if let Some(ct) = act.click_through {
        let mut ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ct {
            ex |= WS_EX_TRANSPARENT.0;
        } else {
            ex &= !WS_EX_TRANSPARENT.0;
        }
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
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
    if let Some(show) = act.show {
        let _ = ShowWindow(hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
    if act.reassert_topmost {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

unsafe fn show_taskbar_menu(
    hwnd: HWND,
    style: u8,
    compact: bool,
    locked: bool,
    hide_fs: bool,
    taskbar_x: i32,
) {
    let Ok(menu) = CreatePopupMenu() else { return };

    let _ = AppendMenuW(
        menu,
        MF_STRING,
        TCMD_OPEN_STUDIO,
        PCWSTR(to_wide("打开控制中心 (Monolith Studio)").as_ptr()),
    );
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

    if let Ok(bg_menu) = CreatePopupMenu() {
        let f = |i: u8| if style == i { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(bg_menu, f(0), TCMD_STYLE_GLASS, PCWSTR(to_wide("纯像素融入 (GLASS PIXEL)").as_ptr()));
        let _ = AppendMenuW(bg_menu, f(1), TCMD_STYLE_OBSIDIAN, PCWSTR(to_wide("黑曜石像素槽 (OBSIDIAN BAY)").as_ptr()));
        let _ = AppendMenuW(bg_menu, f(2), TCMD_STYLE_MATRIX, PCWSTR(to_wide("点阵背板 (CRT MATRIX)").as_ptr()));
        let _ = AppendMenuW(menu, MF_POPUP, bg_menu.0 as usize, PCWSTR(to_wide("任务栏像素风格").as_ptr()));
    }

    let c_flag = if compact { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, c_flag, TCMD_TOGGLE_COMPACT, PCWSTR(to_wide("紧凑模式（隐藏右侧像素波形）").as_ptr()));

    let fs_flag = if !hide_fs { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(
        menu,
        fs_flag,
        TCMD_TOGGLE_HIDE_FS,
        PCWSTR(to_wide("全屏时保持显示（游戏内自动穿透防误触）").as_ptr()),
    );

    let l_flag = if locked { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, l_flag, TCMD_TOGGLE_LOCK, PCWSTR(to_wide("锁定水平位置（防误拖）").as_ptr()));

    let dl_flag = if taskbar_x == DOCK_LEFT { MF_STRING | MF_CHECKED } else { MF_STRING };
    let dr_flag = if taskbar_x == DOCK_RIGHT_TRAY { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, dl_flag, TCMD_DOCK_LEFT, PCWSTR(to_wide("停靠到任务栏左侧").as_ptr()));
    let _ = AppendMenuW(menu, dr_flag, TCMD_DOCK_RIGHT, PCWSTR(to_wide("停靠到系统托盘左侧").as_ptr()));

    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, TCMD_HIDE, PCWSTR(to_wide("隐藏任务栏像素监控条").as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
}

unsafe extern "system" fn taskbar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tb_created = MSG_TASKBAR_CREATED.load(Ordering::Relaxed);
    if tb_created != 0 && msg == tb_created {
        let act = TB_RT.with(|cell| {
            cell.try_borrow_mut()
                .ok()
                .and_then(|mut g| {
                    let rt = g.as_mut()?;
                    rt.light_taskbar = query_system_light_taskbar();
                    rt.hidden_for_fullscreen = false;
                    rt.last_render_key = None;
                    Some(TbWinAction {
                        show: rt.visible.then_some(true),
                        render_now: rt.visible,
                        force_render: rt.visible,
                        reassert_topmost: rt.visible,
                        ..Default::default()
                    })
                })
                .unwrap_or_default()
        });
        apply_tb_action(hwnd, act);
        return LRESULT(0);
    }

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_TASKBAR_ID {
                let act = TB_RT.with(|cell| {
                    cell.try_borrow_mut()
                        .ok()
                        .and_then(|mut g| g.as_mut().map(|rt| rt.handle_tick(true)))
                        .unwrap_or_default()
                });
                apply_tb_action(hwnd, act);
            }
            LRESULT(0)
        }
        WM_TB_ZORDER_CHECK => {
            ZORDER_CHECK_PENDING.store(false, Ordering::Release);
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().map(|rt| rt.handle_tick(true)))
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.last_render_key = None;
                        Some(TbWinAction {
                            render_now: rt.visible,
                            force_render: rt.visible,
                            reassert_topmost: rt.visible && !rt.hidden_for_fullscreen,
                            ..Default::default()
                        })
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let new_light = query_system_light_taskbar();
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let changed = rt.light_taskbar != new_light;
                        rt.light_taskbar = new_light;
                        Some(TbWinAction {
                            render_now: rt.visible && changed,
                            force_render: rt.visible && changed,
                            ..Default::default()
                        })
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        if !rt.prefs.taskbar_locked {
                            rt.dragging = true;
                            rt.drag_moved = false;
                            rt.drag_start_x = pt.x;
                            rt.drag_offset_x = pt.x - rt.cur_x;
                            Some(TbWinAction {
                                capture: Some(true),
                                ..Default::default()
                            })
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mut need_track_leave = false;
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let mut a = TbWinAction::default();
                        if !rt.hovered {
                            rt.hovered = true;
                            need_track_leave = true;
                            if !rt.prefs.taskbar_locked && !rt.fs_click_through {
                                a.render_now = true;
                            }
                        }
                        if rt.dragging {
                            if !rt.drag_moved && (pt.x - rt.drag_start_x).abs() < 4 {
                                return Some(a);
                            }
                            rt.drag_moved = true;
                            let (tb_l, tb_r) = if let Some((_, rc)) = query_taskbar_rect() {
                                (rc.left, rc.right)
                            } else {
                                (0, GetSystemMetrics(SM_CXSCREEN).max(1280))
                            };
                            rt.cur_x = dock_x(pt.x - rt.drag_offset_x, tb_l, tb_r, rt.phys_w);
                            a.render_now = true;
                        }
                        Some(a)
                    })
                    .unwrap_or_default()
            });
            if need_track_leave {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        if rt.hovered {
                            rt.hovered = false;
                            return Some(TbWinAction {
                                render_now: rt.visible,
                                ..Default::default()
                            });
                        }
                        None
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        if rt.dragging {
                            let moved = rt.drag_moved;
                            rt.dragging = false;
                            rt.drag_moved = false;
                            if moved {
                                let tb_l = query_taskbar_rect().map(|(_, rc)| rc.left).unwrap_or(0);
                                rt.prefs.taskbar_x = (rt.cur_x - tb_l).max(0);
                                rt.prefs.save_taskbar_fields();
                            }
                            Some(TbWinAction {
                                capture: Some(false),
                                ..Default::default()
                            })
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            TB_RT.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    if let Some(rt) = g.as_mut() {
                        rt.dragging = false;
                        rt.drag_moved = false;
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            TB_RT.with(|cell| {
                if let Ok(g) = cell.try_borrow() {
                    if let Some(rt) = g.as_ref() {
                        let _ = rt.tx.send(ControlCmd::OpenStudio);
                    }
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let info = TB_RT.with(|cell| {
                cell.try_borrow_mut().ok().and_then(|mut g| {
                    let rt = g.as_mut()?;
                    rt.in_menu = true;
                    Some((
                        rt.prefs.taskbar_style,
                        rt.prefs.taskbar_compact,
                        rt.prefs.taskbar_locked,
                        rt.prefs.taskbar_hide_fullscreen,
                        rt.prefs.taskbar_x,
                    ))
                })
            });
            if let Some((style, compact, locked, hide_fs, taskbar_x)) = info {
                show_taskbar_menu(hwnd, style, compact, locked, hide_fs, taskbar_x);
                TB_RT.with(|cell| {
                    if let Ok(mut g) = cell.try_borrow_mut() {
                        if let Some(rt) = g.as_mut() {
                            rt.in_menu = false;
                            rt.hovered = false;
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let mut a = TbWinAction::default();
                        match cmd {
                            TCMD_STYLE_GLASS => {
                                rt.prefs.taskbar_style = 0;
                                rt.prefs.save_taskbar_fields();
                                rt.sync_shared();
                                a.render_now = true;
                            }
                            TCMD_STYLE_OBSIDIAN => {
                                rt.prefs.taskbar_style = 1;
                                rt.prefs.save_taskbar_fields();
                                rt.sync_shared();
                                a.render_now = true;
                            }
                            TCMD_STYLE_MATRIX => {
                                rt.prefs.taskbar_style = 2;
                                rt.prefs.save_taskbar_fields();
                                rt.sync_shared();
                                a.render_now = true;
                            }
                            TCMD_TOGGLE_COMPACT => {
                                rt.prefs.taskbar_compact = !rt.prefs.taskbar_compact;
                                rt.prefs.save_taskbar_fields();
                                rt.sync_shared();
                                a.render_now = true;
                            }
                            TCMD_TOGGLE_HIDE_FS => {
                                rt.prefs.taskbar_hide_fullscreen = !rt.prefs.taskbar_hide_fullscreen;
                                rt.prefs.save_taskbar_fields();
                                rt.sync_shared();
                                if !rt.prefs.taskbar_hide_fullscreen && rt.hidden_for_fullscreen {
                                    rt.hidden_for_fullscreen = false;
                                    a.show = Some(true);
                                    a.reassert_topmost = true;
                                }
                                a.render_now = true;
                            }
                            TCMD_TOGGLE_LOCK => {
                                rt.prefs.taskbar_locked = !rt.prefs.taskbar_locked;
                                rt.prefs.save_taskbar_fields();
                                a.render_now = true;
                            }
                            TCMD_DOCK_LEFT => {
                                rt.prefs.taskbar_x = DOCK_LEFT;
                                rt.prefs.save_taskbar_fields();
                                a.render_now = true;
                            }
                            TCMD_DOCK_RIGHT => {
                                rt.prefs.taskbar_x = DOCK_RIGHT_TRAY;
                                rt.prefs.save_taskbar_fields();
                                a.render_now = true;
                            }
                            TCMD_OPEN_STUDIO => {
                                let _ = AllowSetForegroundWindow(ASFW_ANY);
                                let _ = rt.tx.send(ControlCmd::OpenStudio);
                            }
                            TCMD_HIDE => {
                                rt.visible = false;
                                rt.hovered = false;
                                rt.release_surface();
                                rt.canvas = PixelCanvas::new(0, 0);
                                let _ = KillTimer(hwnd, TIMER_TASKBAR_ID);
                                rt.prefs.taskbar_enabled = false;
                                rt.prefs.save_taskbar_fields();
                                rt.sync_shared();
                                a.show = Some(false);
                            }
                            _ => {}
                        }
                        Some(a)
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_TOGGLE => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        let next = !rt.visible;
                        rt.visible = next;
                        rt.hovered = false;
                        if next {
                            rt.light_taskbar = query_system_light_taskbar();
                            SetTimer(hwnd, TIMER_TASKBAR_ID, 1000, None);
                        } else {
                            rt.release_surface();
                            rt.canvas = PixelCanvas::new(0, 0);
                            let _ = KillTimer(hwnd, TIMER_TASKBAR_ID);
                        }
                        rt.hidden_for_fullscreen = false;
                        rt.prefs.taskbar_enabled = next;
                        rt.prefs.save_taskbar_fields();
                        rt.sync_shared();
                        Some(TbWinAction {
                            show: Some(next),
                            render_now: next,
                            force_render: next,
                            reassert_topmost: next,
                            ..Default::default()
                        })
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_SET_STYLE => {
            let style = (wparam.0 as u8).min(2);
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.prefs.taskbar_style = style;
                        rt.prefs.save_taskbar_fields();
                        rt.sync_shared();
                        Some(TbWinAction {
                            render_now: rt.visible,
                            ..Default::default()
                        })
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_SET_HIDE_FS => {
            let hide = wparam.0 != 0;
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.prefs.taskbar_hide_fullscreen = hide;
                        rt.prefs.save_taskbar_fields();
                        rt.sync_shared();
                        let mut a = TbWinAction {
                            render_now: rt.visible,
                            ..Default::default()
                        };
                        if !hide && rt.hidden_for_fullscreen && rt.visible {
                            rt.hidden_for_fullscreen = false;
                            a.show = Some(true);
                            a.force_render = true;
                            a.reassert_topmost = true;
                        }
                        if hide && rt.fs_click_through {
                            rt.fs_click_through = false;
                            a.click_through = Some(false);
                        }
                        Some(a)
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_SAMPLE => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().map(|rt| rt.handle_tick(false)))
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_REFRESH => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| {
                        g.as_ref().map(|rt| TbWinAction {
                            render_now: rt.visible,
                            ..Default::default()
                        })
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_SET_LOCKED => {
            let locked = wparam.0 != 0;
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.session_locked = locked;
                        if locked {
                            let _ = KillTimer(hwnd, TIMER_TASKBAR_ID);
                            Some(TbWinAction::default())
                        } else if rt.visible {
                            rt.light_taskbar = query_system_light_taskbar();
                            rt.last_render_key = None;
                            SetTimer(hwnd, TIMER_TASKBAR_ID, 1000, None);
                            Some(rt.handle_tick(true))
                        } else {
                            Some(TbWinAction::default())
                        }
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_POWER_RESUME => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        rt.session_locked = false;
                        rt.hidden_for_fullscreen = false;
                        rt.light_taskbar = query_system_light_taskbar();
                        rt.last_render_key = None;
                        if rt.visible {
                            SetTimer(hwnd, TIMER_TASKBAR_ID, 1000, None);
                            let mut a = rt.handle_tick(true);
                            a.force_render = true;
                            Some(a)
                        } else {
                            Some(TbWinAction::default())
                        }
                    })
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_QUIT => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            TB_RT.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    *g = None;
                }
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run_taskbar_thread(
    hwnd_slot: Arc<AtomicIsize>,
    state: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<ControlCmd>,
    stop_flag: Arc<AtomicBool>,
    force_visible: bool,
) {
    let mut prefs = WidgetPrefs::load();
    if force_visible {
        prefs.taskbar_enabled = true;
    }
    let start_visible = prefs.taskbar_enabled;

    let hwnd = unsafe {
        let tb_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        if tb_msg != 0 {
            MSG_TASKBAR_CREATED.store(tb_msg, Ordering::Relaxed);
        }

        let cls = w!("CaseSubscreenTaskbarPixel");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(taskbar_wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: cls,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let Ok(hwnd) = CreateWindowExW(
            ex,
            cls,
            w!("MONOLITH TASKBAR"),
            WS_POPUP,
            18,
            1396,
            (GRID_W_FULL * 2) as i32,
            (GRID_H * 2) as i32,
            None,
            None,
            None,
            None,
        ) else {
            return;
        };
        if tb_msg != 0 {
            // Allow Medium-IL explorer.exe TaskbarCreated broadcast through UIPI when running elevated.
            let _ = windows_sys::Win32::UI::WindowsAndMessaging::ChangeWindowMessageFilterEx(
                hwnd.0 as windows_sys::Win32::Foundation::HWND,
                tb_msg,
                windows_sys::Win32::UI::WindowsAndMessaging::MSGFLT_ALLOW,
                std::ptr::null_mut(),
            );
        }
        hwnd
    };

    let mut hist_cpu = VecDeque::with_capacity(SPARK_LEN);
    let mut hist_gpu = VecDeque::with_capacity(SPARK_LEN);
    for _ in 0..SPARK_LEN {
        hist_cpu.push_back(0.0);
        hist_gpu.push_back(0.0);
    }

    let now = Instant::now();
    let mut rt = TaskbarRuntime {
        hwnd,
        state,
        tx,
        stop_flag,
        prefs,
        visible: start_visible,
        session_locked: false,
        hidden_for_fullscreen: false,
        fs_click_through: false,
        light_taskbar: query_system_light_taskbar(),
        hovered: false,
        hist_cpu,
        hist_gpu,
        hist_seeded: false,
        fps_hold_until: None,
        held_fps: 0.0,
        held_fps_1p: 0.0,
        held_fps_valid: 0,
        canvas: PixelCanvas::new(0, 0),
        px_unit: 2,
        mem_dc: HDC::default(),
        old_bmp: HGDIOBJ::default(),
        dib_bmp: HBITMAP::default(),
        dib_bits: std::ptr::null_mut(),
        phys_w: 0,
        phys_h: 0,
        history_clock: now,
        last_history_sec: 0,
        last_shell_check: now - SHELL_CHECK_MIN_INTERVAL,
        last_render_key: None,
        dragging: false,
        drag_moved: false,
        drag_start_x: 0,
        in_menu: false,
        drag_offset_x: 0,
        cur_x: 18,
        cur_y: 1396,
    };
    rt.sync_shared();
    if start_visible {
        rt.render_and_push(true);
    }

    TB_RT.with(|cell| {
        *cell.borrow_mut() = Some(rt);
    });
    ACTIVE_TASKBAR_HWND.store(hwnd.0 as isize, Ordering::Release);
    hwnd_slot.store(hwnd.0 as isize, Ordering::Release);

    unsafe {
        use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
        };
        let fg_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(foreground_event_hook),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        if start_visible {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetTimer(hwnd, TIMER_TASKBAR_ID, 1000, None);
        }

        let mut msg = MSG::default();
        if crate::ui_threads::closing() {
            let _ = PostMessageW(hwnd, WM_TB_QUIT, WPARAM(0), LPARAM(0));
        }
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !fg_hook.is_null() {
            let _ = UnhookWinEvent(fg_hook);
        }
    }

    ACTIVE_TASKBAR_HWND.store(0, Ordering::Release);
    hwnd_slot.store(0, Ordering::Release);
    TB_RT.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            *g = None;
        }
    });
}

fn dock_x(x: i32, left: i32, right: i32, width: usize) -> i32 {
    let min = left.saturating_add(4);
    let max = right.saturating_sub(width as i32).saturating_sub(8).max(min);
    x.clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_taskbar_has_valid_bounds() {
        for w in [48, 615, 616] {
            assert_eq!(dock_x(100, 0, w, 604), 4);
        }
        assert_eq!(dock_x(-5000, -1920, 0, 604), -1916);
    }

    #[test]
    fn integer_pixel_unit_avoids_fractional_scaling() {
        // 100% (48px taskbar) -> u=2 (40px)
        assert_eq!(choose_pixel_unit(96, 48), 2);
        // 125% (60px taskbar) -> u=2 (40px, crisp 1:1 instead of jagged 1.25x)
        assert_eq!(choose_pixel_unit(120, 60), 2);
        // 150% (72px taskbar) -> u=3 (60px, exact 1.5x integer pixel art)
        assert_eq!(choose_pixel_unit(144, 72), 3);
        // 175% (84px taskbar) -> u=4 (80px)
        assert_eq!(choose_pixel_unit(168, 84), 4);
        // 200% (96px taskbar) -> u=4 (80px)
        assert_eq!(choose_pixel_unit(192, 96), 4);
        // Very slim taskbar clamps safely to u=2
        assert_eq!(choose_pixel_unit(192, 40), 2);
    }

    #[test]
    fn sparkline_packing_is_stable_when_quantized_levels_unchanged() {
        let mut cpu = VecDeque::from(vec![10.0f32; SPARK_LEN]);
        let mut gpu = VecDeque::from(vec![20.0f32; SPARK_LEN]);
        let a = pack_sparkline(&cpu, &gpu);
        // Tiny idle noise that stays within the same 1..7 bucket produces identical packed bytes
        cpu[0] = 11.2;
        gpu[5] = 21.0;
        let b = pack_sparkline(&cpu, &gpu);
        assert_eq!(a, b);
        // Meaningful spike updates the corresponding column
        gpu[SPARK_LEN - 1] = 85.0;
        let c = pack_sparkline(&cpu, &gpu);
        assert_ne!(a, c);
    }

    #[test]
    fn pixel_strip_renders_cleanly_across_scales_styles_and_themes() {
        let st = SharedState::default();
        let spark = [0x32u8; SPARK_LEN];
        for u in [2, 3, 4] {
            for compact in [false, true] {
                let w = (if compact { GRID_W_COMPACT } else { GRID_W_FULL }) * u as usize;
                let h = GRID_H * u as usize;
                let mut canvas = PixelCanvas::new(w, h);
                for style in 0..=2 {
                    for light in [false, true] {
                        for hovered in [false, true] {
                            render_pixel_strip(
                                &mut canvas,
                                &st,
                                &spark,
                                u,
                                style,
                                compact,
                                light,
                                hovered,
                                Some((144.0, 112.0, crate::metrics::FPS | crate::metrics::FPS_1P_LOW)),
                            );
                            render_pixel_strip(
                                &mut canvas,
                                &st,
                                &spark,
                                u,
                                style,
                                compact,
                                light,
                                hovered,
                                None,
                            );
                        }
                    }
                }
            }
        }
    }
}
