use crate::tray::{ControlCmd, SharedState};
use crate::widget_state::WidgetPrefs;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetForegroundWindow,
    GetMessageW, GetSystemMetrics, GetWindow, GetWindowLongW, GetWindowRect, IsIconic,
    IsWindowVisible, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW,
    SetForegroundWindow, SetTimer, SetWindowLongW, SetWindowPos, ShowWindow, TrackPopupMenu,
    TranslateMessage, UpdateLayeredWindow, ASFW_ANY, GWL_EXSTYLE, GW_HWNDPREV, HWND_TOPMOST,
    IDC_ARROW, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, ULW_ALPHA, WM_APP, WM_CAPTURECHANGED, WM_COMMAND, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NULL, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const LOGICAL_W_FULL: usize = 604;
const LOGICAL_W_COMPACT: usize = 478;
const LOGICAL_H: usize = 40;
const SPARK_LEN: usize = 28;

const TIMER_TASKBAR_ID: usize = 4001;
const WM_TB_TOGGLE: u32 = WM_APP + 60;
const WM_TB_SET_STYLE: u32 = WM_APP + 62;
const WM_TB_REFRESH: u32 = WM_APP + 65;
const WM_TB_SET_HIDE_FS: u32 = WM_APP + 66;
const WM_TB_SAMPLE: u32 = WM_APP + 67;
const WM_TB_QUIT: u32 = WM_APP + 69;

// Right-click menu IDs
const TCMD_STYLE_GLASS: usize = 4100;
const TCMD_STYLE_OBSIDIAN: usize = 4101;
const TCMD_STYLE_MATRIX: usize = 4102;
const TCMD_TOGGLE_COMPACT: usize = 4110;
const TCMD_TOGGLE_LOCK: usize = 4111;
const TCMD_RESET_POS: usize = 4112;
const TCMD_TOGGLE_HIDE_FS: usize = 4113;
const TCMD_OPEN_STUDIO: usize = 4120;
const TCMD_HIDE: usize = 4121;

pub const TASKBAR_STYLE_NAMES: [&str; 3] = ["GLASS PIXEL", "OBSIDIAN BAY", "CRT MATRIX"];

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

// ---------------------------------------------------------------------------
// Premultiplied BGRA Pixel Canvas (zero-bloat integer pixel art buffer)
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

    /// Draws a crisp pixel block with an optional subtle 1px translucent shadow for glass legibility.
    fn dot_shadowed(&mut self, x: i32, y: i32, size: i32, rgb: u32, alpha: u8, shadow: bool) {
        if shadow {
            self.fill_rect(x + 1, y + 1, size, size, 0x000000, ((alpha as u32 * 165) / 255) as u8);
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

    fn draw_text_5x7(&mut self, x: i32, y: i32, s: &str, scale: i32, rgb: u32, alpha: u8, shadow: bool) {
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
            // Shadow pass first so foreground pixels sit cleanly on top
            if shadow {
                for (r, &bits) in rows.iter().enumerate() {
                    for c in 0..gw {
                        if (bits & (1 << (4 - c))) != 0 {
                            self.fill_rect(
                                cx + (c as i32) * scale + 1,
                                y + (r as i32) * scale + 1,
                                scale,
                                scale,
                                0x000000,
                                175,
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

    fn draw_micro(&mut self, x: i32, y: i32, s: &str, scale: i32, rgb: u32, alpha: u8, shadow: bool) {
        let mut cx = x;
        for ch in s.chars() {
            let (gw, rows) = glyph_micro(ch);
            if shadow {
                for (r, &bits) in rows.iter().enumerate() {
                    for c in 0..gw {
                        if (bits & (1 << (4 - c))) != 0 {
                            self.fill_rect(
                                cx + (c as i32) * scale + 1,
                                y + (r as i32) * scale + 1,
                                scale,
                                scale,
                                0x000000,
                                165,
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

    fn draw_micro_right(&mut self, right_x: i32, y: i32, s: &str, scale: i32, rgb: u32, alpha: u8, shadow: bool) {
        let w = self.measure_micro(s, scale);
        self.draw_micro(right_x - w, y, s, scale, rgb, alpha, shadow);
    }

    /// 20-column x 3-row Braun/Nothing dot-matrix LED load meter (98px wide).
    fn draw_dot_meter(
        &mut self,
        x: i32,
        y: i32,
        pct: f32,
        accent_rgb: u32,
        alert_hot: bool,
        glass_mode: bool,
    ) {
        const COLS: i32 = 20;
        const ROWS: i32 = 3;
        const DOT: i32 = 3;
        const PITCH_X: i32 = 5;
        const PITCH_Y: i32 = 5;

        let p = pct.clamp(0.0, 100.0);
        let lit_cols = if p > 0.5 {
            ((p / 100.0) * (COLS as f32)).ceil().clamp(1.0, COLS as f32) as i32
        } else {
            0
        };
        let off_alpha: u8 = if glass_mode { 36 } else { 95 };
        let off_rgb: u32 = if glass_mode { 0xFFFFFF } else { 0x26262C };

        for c in 0..COLS {
            let is_lit = c < lit_cols;
            let is_red_zone = c >= 17;
            let col_rgb = if !is_lit {
                off_rgb
            } else if alert_hot || is_red_zone {
                0xE52521
            } else if c >= 12 {
                accent_rgb
            } else {
                0xF2F2EF
            };
            let col_a = if is_lit { 255 } else { off_alpha };
            for r in 0..ROWS {
                let dx = x + c * PITCH_X;
                let dy = y + r * PITCH_Y;
                if is_lit {
                    self.dot_shadowed(dx, dy, DOT, col_rgb, col_a, glass_mode);
                } else {
                    self.fill_rect(dx, dy, DOT, DOT, col_rgb, col_a);
                }
            }
        }
    }

    fn draw_pixel_divider(&mut self, x: i32, glass_mode: bool) {
        let col = if glass_mode { 0x7A7A80 } else { 0x3A3A40 };
        let a = if glass_mode { 110 } else { 180 };
        let mut y = 7;
        while y <= 32 {
            self.fill_rect(x, y, 2, 2, col, a);
            y += 4;
        }
    }

    /// Upscale integer-cleanly by nearest neighbor for HiDPI displays (e.g. 125%/150%/200%)
    /// so pixel edges stay razor sharp and never blur.
    fn blit_to_dib(&self, dst: &mut [u32], dst_w: usize, dst_h: usize) {
        if dst_w == self.w && dst_h == self.h {
            dst.copy_from_slice(&self.pixels);
            return;
        }
        for y in 0..dst_h {
            let sy = (y * self.h) / dst_h;
            let src_row = sy * self.w;
            let dst_row = y * dst_w;
            for x in 0..dst_w {
                let sx = (x * self.w) / dst_w;
                dst[dst_row + x] = self.pixels[src_row + sx];
            }
        }
    }
}

fn render_pixel_strip(
    canvas: &mut PixelCanvas,
    st: &SharedState,
    hist_cpu: &VecDeque<f32>,
    hist_gpu: &VecDeque<f32>,
    style: u8,
    compact: bool,
    pulse_on: bool,
) {
    let w = canvas.w as i32;
    let h = canvas.h as i32;
    let accent = st.accent_rgb & 0x00FF_FFFF;
    let glass = style == 0;
    let m = st.metrics;

    // 1. Background treatment
    match style {
        // 0 = GLASS PIXEL: invisible alpha=1 hit plane so clicks/drags work anywhere,
        // while keeping the translucent Windows 11 taskbar 100% pure underneath!
        0 => {
            canvas.clear(0x0100_0000);
        }
        // 1 = OBSIDIAN BAY: crisp notched pixel chassis with 1px structural border
        1 => {
            canvas.clear(0x0000_0000);
            // Notched corners (2px cut)
            canvas.fill_rect(2, 0, w - 4, h, 0x070709, 205);
            canvas.fill_rect(0, 2, 2, h - 4, 0x070709, 205);
            canvas.fill_rect(w - 2, 2, 2, h - 4, 0x070709, 205);
            // Top/bottom/side crisp 1px pixel border
            canvas.fill_rect(2, 0, w - 4, 1, 0x2E2E34, 225);
            canvas.fill_rect(2, h - 1, w - 4, 1, 0x2E2E34, 225);
            canvas.fill_rect(0, 2, 1, h - 4, 0x2E2E34, 225);
            canvas.fill_rect(w - 1, 2, 1, h - 4, 0x2E2E34, 225);
            // Corner pixel notches
            canvas.blend_px(1, 1, 0x2E2E34, 225);
            canvas.blend_px(w - 2, 1, 0x2E2E34, 225);
            canvas.blend_px(1, h - 2, 0x2E2E34, 225);
            canvas.blend_px(w - 2, h - 2, 0x2E2E34, 225);
        }
        // 2 = CRT MATRIX: dark translucent backplane + subtle unlit LED dot matrix grid
        _ => {
            canvas.clear(0x0000_0000);
            canvas.fill_rect(2, 0, w - 4, h, 0x050507, 215);
            canvas.fill_rect(0, 2, 2, h - 4, 0x050507, 215);
            canvas.fill_rect(w - 2, 2, 2, h - 4, 0x050507, 215);
            let mut gy = 3;
            while gy < h - 2 {
                let mut gx = 4;
                while gx < w - 3 {
                    canvas.fill_rect(gx, gy, 2, 2, 0x1A1A1F, 125);
                    gx += 4;
                }
                gy += 4;
            }
            canvas.fill_rect(2, 0, w - 4, 1, 0x2B2B30, 225);
            canvas.fill_rect(2, h - 1, w - 4, 1, 0x2B2B30, 225);
            canvas.fill_rect(0, 2, 1, h - 4, 0x2B2B30, 225);
            canvas.fill_rect(w - 1, 2, 1, h - 4, 0x2B2B30, 225);
        }
    }

    // Left live telemetry heartbeat beacon (4x4 pixel LED + dim vertical stem)
    let beacon_col = if st.connected_port.is_some() {
        0x22C55E
    } else {
        accent
    };
    canvas.dot_shadowed(8, 7, 4, beacon_col, if pulse_on { 255 } else { 145 }, glass);
    canvas.fill_rect(9, 14, 2, 19, 0x383840, if glass { 120 } else { 180 });

/// Zero-allocation stack string formatter for the 1 Hz taskbar render loop.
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
        while !s.is_char_boundary(n) {n-=1;}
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
        if !val.is_finite() {f.push_str("--");return f;}
        f.push_u32(val.clamp(0.0, max_val).round() as u32);
        f.push_str(suffix);
        f
    }

    #[inline]
    fn fmt_one_dec_suffix(val: f32, max_val: f32, suffix: &str) -> Self {
        let mut f = Self::new();
        if !val.is_finite() {f.push_str("--");return f;}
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

    // ==================== MODULE 1: CPU (x: 18..174) ====================
    let cpu_hot = m.cpu_temp >= st.cpu_alert_c as f32;
    let cpu_temp_col = if cpu_hot { 0xE52521 } else { 0xF5F5F3 };
    let cpu_temp_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::CPU_TEMP !=0 {m.cpu_temp} else {f32::NAN}, 125.0, "°");
    let cpu_temp_str = cpu_temp_fmt.as_str();
    let cpu_w_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::CPU_POWER_W !=0 {m.cpu_power_w} else {f32::NAN}, 999.0, "W");
    let cpu_w_str = cpu_w_fmt.as_str();
    let cpu_u_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::CPU_USAGE !=0 {m.cpu_usage} else {f32::NAN}, 100.0, "%");

    canvas.draw_micro(18, 5, "CPU", 2, accent, 255, glass);
    canvas.draw_micro(76, 5, cpu_u_fmt.as_str(), 2, 0xE8E8E6, 255, glass);
    canvas.draw_micro_right(174, 5, cpu_w_str, 2, 0xA8A8A6, 235, glass);
    canvas.draw_text_5x7(18, 19, cpu_temp_str, 2, cpu_temp_col, 255, glass);
    canvas.draw_dot_meter(76, 19, m.cpu_usage, accent, cpu_hot, glass);

    canvas.draw_pixel_divider(184, glass);

    // ==================== MODULE 2: GPU (x: 194..350) ====================
    let gpu_hot = m.gpu_temp >= st.gpu_alert_c as f32;
    let gpu_temp_col = if gpu_hot { 0xE52521 } else { 0xF5F5F3 };
    let gpu_temp_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::GPU_TEMP !=0 {m.gpu_temp} else {f32::NAN}, 125.0, "°");
    let gpu_temp_str = gpu_temp_fmt.as_str();
    let gpu_w_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::GPU_POWER_W !=0 {m.gpu_power_w} else {f32::NAN}, 999.0, "W");
    let gpu_w_str = gpu_w_fmt.as_str();
    let gpu_u_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::GPU_USAGE !=0 {m.gpu_usage} else {f32::NAN}, 100.0, "%");

    canvas.draw_micro(194, 5, "GPU", 2, 0xD2D2D0, 255, glass);
    canvas.draw_micro(252, 5, gpu_u_fmt.as_str(), 2, 0xE8E8E6, 255, glass);
    canvas.draw_micro_right(350, 5, gpu_w_str, 2, 0xA8A8A6, 235, glass);
    canvas.draw_text_5x7(194, 19, gpu_temp_str, 2, gpu_temp_col, 255, glass);
    canvas.draw_dot_meter(252, 19, m.gpu_usage, accent, gpu_hot, glass);

    canvas.draw_pixel_divider(360, glass);

    // ==================== MODULE 3: FPS (in-game) or RAM/VRAM (x: 370..466) ====================
    if m.fps > 0.5 {
        let fps_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::FPS !=0 {m.fps} else {f32::NAN}, 999.0, "");
        let low_fmt = StackFmt::fmt_int_suffix(if m.valid & crate::metrics::FPS_1P_LOW !=0 {m.fps_1p_low} else {f32::NAN}, 999.0, "");
        canvas.draw_micro(370, 5, "FPS", 2, accent, 255, glass);
        canvas.draw_micro_right(466, 5, low_fmt.as_str(), 2, 0x9C9C9A, 225, glass);
        let fw = canvas.measure_5x7(fps_fmt.as_str(), 2);
        canvas.draw_text_5x7(370 + ((96 - fw).max(0) / 2), 19, fps_fmt.as_str(), 2, 0xF5F5F3, 255, glass);
    } else {
        let ram_fmt = StackFmt::fmt_one_dec_suffix(if m.valid & crate::metrics::RAM_USED_GB !=0 {m.ram_used_gb} else {f32::NAN}, 999.0, "G");
        let vrm_fmt = StackFmt::fmt_one_dec_suffix(if m.valid & crate::metrics::VRAM_USED_GB !=0 {m.vram_used_gb} else {f32::NAN}, 999.0, "G");
        canvas.draw_micro(370, 7, "RAM", 2, 0xA8A8A6, 240, glass);
        canvas.draw_micro_right(466, 7, ram_fmt.as_str(), 2, 0xF5F5F3, 255, glass);
        canvas.draw_micro(370, 23, "VRM", 2, 0x8E8E92, 235, glass);
        canvas.draw_micro_right(466, 23, vrm_fmt.as_str(), 2, 0xD8D8D6, 245, glass);
    }

    // ==================== MODULE 4: 28-COL PIXEL SPARKLINE (x: 486..596) ====================
    if !compact && w >= LOGICAL_W_FULL as i32 {
        canvas.draw_pixel_divider(476, glass);
        let sx0 = 486;
        let sy0 = 6;
        const ROWS: i32 = 7;
        const DOT: i32 = 2;
        const PITCH_X: i32 = 4;
        const PITCH_Y: i32 = 4;

        let dim_a: u8 = if glass { 34 } else { 85 };
        let dim_rgb: u32 = if glass { 0xFFFFFF } else { 0x24242A };
        for c in 0..SPARK_LEN {
            let cpu_v = hist_cpu.get(c).copied().unwrap_or(0.0).clamp(0.0, 100.0);
            let gpu_v = hist_gpu.get(c).copied().unwrap_or(0.0).clamp(0.0, 100.0);
            let cpu_lvl = if cpu_v > 0.5 {
                ((cpu_v / 100.0) * (ROWS as f32)).ceil().clamp(1.0, ROWS as f32) as i32
            } else {
                0
            };
            let gpu_lvl = if gpu_v > 0.5 {
                ((gpu_v / 100.0) * (ROWS as f32)).ceil().clamp(1.0, ROWS as f32) as i32
            } else {
                0
            };

            for r in 0..ROWS {
                let row_from_bottom = ROWS - 1 - r;
                let dx = sx0 + (c as i32) * PITCH_X;
                let dy = sy0 + r * PITCH_Y;

                let is_gpu_peak = gpu_lvl > 0 && row_from_bottom == (gpu_lvl - 1);
                let is_cpu_fill = row_from_bottom < cpu_lvl;
                let is_gpu_fill = row_from_bottom < gpu_lvl;

                if is_gpu_peak {
                    canvas.dot_shadowed(dx, dy, DOT, accent, 255, glass);
                } else if is_cpu_fill {
                    let bright = if row_from_bottom == cpu_lvl - 1 { 255 } else { 185 };
                    canvas.dot_shadowed(dx, dy, DOT, 0xF5F5F3, bright, glass);
                } else if is_gpu_fill {
                    canvas.dot_shadowed(dx, dy, DOT, accent, 150, glass);
                } else {
                    canvas.fill_rect(dx, dy, DOT, DOT, dim_rgb, dim_a);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Win32 Taskbar Docking, Fullscreen Auto-Hide & UpdateLayeredWindow Runtime
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct RenderKey {
    displayed:[i32;10],
    valid:u16,
    history_tick:u64,
    pulse_on: bool,
    accent_rgb: u32,
    cpu_alert_c: u8,
    gpu_alert_c: u8,
    linked: bool,
    style: u8,
    compact: bool,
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
    hidden_for_fullscreen: bool,
    fs_click_through: bool,
    hist_cpu: VecDeque<f32>,
    hist_gpu: VecDeque<f32>,
    hist_seeded: bool,
    canvas: PixelCanvas,
    mem_dc: HDC,
    old_bmp: HGDIOBJ,
    dib_bmp: HBITMAP,
    dib_bits: *mut u32,
    phys_w: usize,
    phys_h: usize,
    history_clock:std::time::Instant,
    last_sample_count: u64,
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
    fn drop(&mut self) { self.release_surface(); }
}
impl TaskbarRuntime {
    fn release_surface(&mut self) {
        self.dib_bits=std::ptr::null_mut();
        self.phys_w=0;
        self.phys_h=0;
        self.last_render_key=None;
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
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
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

/// Returns true when a fullscreen app (game / video) covers the entire primary screen
/// or when the Windows taskbar is currently hidden (auto-hide collapsed).
fn is_fullscreen_or_taskbar_hidden(my_hwnd: HWND) -> bool {
    unsafe {
        let scr_w = GetSystemMetrics(SM_CXSCREEN).max(640);
        let scr_h = GetSystemMetrics(SM_CYSCREEN).max(480);

        if let Some((tb, rc)) = query_taskbar_rect() {
            if !IsWindowVisible(tb).as_bool() || rc.top >= scr_h - 4 {
                return true;
            }
            let fg = GetForegroundWindow();
            if !fg.0.is_null()
                && fg != my_hwnd
                && fg != tb
                && IsWindowVisible(fg).as_bool()
                && !IsIconic(fg).as_bool()
            {
                let mut fr = RECT::default();
                if GetWindowRect(fg, &mut fr).is_ok() {
                    let covers = fr.left <= 0 && fr.top <= 0 && fr.right >= scr_w && fr.bottom >= scr_h;
                    if covers {
                        // Exclude Windows desktop shell windows (Progman / WorkerW / Shell_TrayWnd) without heap alloc
                        const PROGMAN: [u16; 7] = [b'P' as u16, b'r' as u16, b'o' as u16, b'g' as u16, b'm' as u16, b'a' as u16, b'n' as u16];
                        const WORKERW: [u16; 7] = [b'W' as u16, b'o' as u16, b'r' as u16, b'k' as u16, b'e' as u16, b'r' as u16, b'W' as u16];
                        const SHELL_TRAY: [u16; 13] = [b'S' as u16, b'h' as u16, b'e' as u16, b'l' as u16, b'l' as u16, b'_' as u16, b'T' as u16, b'r' as u16, b'a' as u16, b'y' as u16, b'W' as u16, b'n' as u16, b'd' as u16];
                        let mut cls = [0u16; 32];
                        let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(fg, &mut cls);
                        let n = (len.max(0) as usize).min(cls.len());
                        let s = &cls[..n];
                        if s != PROGMAN && s != WORKERW && s != SHELL_TRAY {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// Checks if Shell_TrayWnd or a borderless fullscreen foreground window jumped above us in Z-order.
fn window_is_above_us(my_hwnd: HWND, include_fg: bool) -> bool {
    unsafe {
        let tb = query_taskbar_rect().map(|(h, _)| h);
        let fg = if include_fg {
            let f = GetForegroundWindow();
            if !f.0.is_null() && f != my_hwnd { Some(f) } else { None }
        } else {
            None
        };
        let mut cur = my_hwnd;
        for _ in 0..16 {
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

impl TaskbarRuntime {
    fn logical_width(&self) -> usize {
        if self.prefs.taskbar_compact {
            LOGICAL_W_COMPACT
        } else {
            LOGICAL_W_FULL
        }
    }

    fn ensure_surface(&mut self) {
        let dpi = unsafe {
            let d = GetDpiForWindow(self.hwnd);
            if d >= 96 { d } else { 96 }
        };
        let lw = self.logical_width();
        let target_w = ((lw as f32) * (dpi as f32) / 96.0).round() as usize;
        let target_h = ((LOGICAL_H as f32) * (dpi as f32) / 96.0).round() as usize;

        if self.canvas.w != lw || self.canvas.h != LOGICAL_H {
            self.canvas = PixelCanvas::new(lw, LOGICAL_H);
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
        let (tb_l, tb_t, tb_r, tb_b) = if let Some((_, rc)) = query_taskbar_rect() {
            (rc.left, rc.top, rc.right, rc.bottom)
        } else {
            let sw = unsafe { GetSystemMetrics(SM_CXSCREEN).max(1280) };
            let sh = unsafe { GetSystemMetrics(SM_CYSCREEN).max(720) };
            (0, sh - 48, sw, sh)
        };
        let tb_h = (tb_b - tb_t).max(36);
        let y = tb_t + ((tb_h - self.phys_h as i32) / 2).max(0);
        let default_x = tb_l + 18;
        let raw_x = if self.prefs.taskbar_x >= 0 {
            self.prefs.taskbar_x
        } else {
            default_x
        };
        self.cur_x = dock_x(raw_x,tb_l,tb_r,self.phys_w);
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

    fn render_and_push(&mut self, force: bool) {
        self.ensure_surface();
        if self.dib_bits.is_null() || self.mem_dc.0.is_null() {
            return;
        }
        if !self.dragging {
            self.compute_dock_pos();
        }

        let st = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // Sync heartbeat LED pulse to 1 Hz telemetry sample cadence (eliminates redundant sub-second redraws)
        let tick=self.history_clock.elapsed().as_secs();
        let pulse_on = tick%2==0;
        let m=&st.metrics;
        let key = RenderKey {
            displayed:[m.cpu_temp,m.cpu_usage,m.cpu_power_w,m.gpu_temp,m.gpu_usage,m.gpu_power_w,m.fps,m.fps_1p_low,m.ram_used_gb*10.0,m.vram_used_gb*10.0].map(|v|v.round() as i32),
            valid:m.valid, history_tick:tick,
            pulse_on,
            accent_rgb: st.accent_rgb,
            cpu_alert_c: st.cpu_alert_c,
            gpu_alert_c: st.gpu_alert_c,
            linked: st.connected_port.is_some(),
            style: self.prefs.taskbar_style,
            compact: self.prefs.taskbar_compact,
            x: self.cur_x,
            y: self.cur_y,
            phys_w: self.phys_w,
            phys_h: self.phys_h,
        };
        if !force && self.last_render_key == Some(key) {
            return;
        }


        if (tick != self.last_sample_count || !self.hist_seeded) && st.sample_count > 0 {
            self.last_sample_count = tick;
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

        render_pixel_strip(
            &mut self.canvas,
            &st,
            &self.hist_cpu,
            &self.hist_gpu,
            self.prefs.taskbar_style,
            self.prefs.taskbar_compact,
            pulse_on,
        );

        unsafe {
            let dst = std::slice::from_raw_parts_mut(self.dib_bits, self.phys_w * self.phys_h);
            self.canvas.blit_to_dib(dst, self.phys_w, self.phys_h);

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

    fn handle_tick(&mut self) -> TbWinAction {
        if self.stop_flag.load(Ordering::Relaxed) || self.in_menu {
            return TbWinAction::default();
        }

        if !self.visible {
            return TbWinAction::default();
        }

        let fs = is_fullscreen_or_taskbar_hidden(self.hwnd);
        if self.prefs.taskbar_hide_fullscreen {
            let mut act = TbWinAction::default();
            if self.fs_click_through {
                self.fs_click_through = false;
                act.click_through = Some(false);
            }
            if fs != self.hidden_for_fullscreen {
                self.hidden_for_fullscreen = fs;
                act.show = Some(!fs);
                act.render_now = !fs;
                act.reassert_topmost = !fs;
                return act;
            }
            if self.hidden_for_fullscreen {
                return act;
            }
            act.reassert_topmost = window_is_above_us(self.hwnd, false);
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
            act.reassert_topmost = true;
        }
        if fs != self.fs_click_through {
            self.fs_click_through = fs;
            act.click_through = Some(fs);
        }
        if !act.reassert_topmost {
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
                    rt.render_and_push(act.show.is_some());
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
    let _ = AppendMenuW(menu, MF_STRING, TCMD_RESET_POS, PCWSTR(to_wide("归位到任务栏左侧").as_ptr()));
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
    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_TASKBAR_ID {
                let act = TB_RT.with(|cell| {
                    cell.try_borrow_mut()
                        .ok()
                        .and_then(|mut g| g.as_mut().map(|rt| rt.handle_tick()))
                        .unwrap_or_default()
                });
                apply_tb_action(hwnd, act);
            }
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
            let act = TB_RT.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        let rt = g.as_mut()?;
                        if rt.dragging {
                            if !rt.drag_moved && (pt.x - rt.drag_start_x).abs() < 4 {
                                return None;
                            }
                            rt.drag_moved = true;
                            let (tb_l, tb_r) = if let Some((_, rc)) = query_taskbar_rect() {
                                (rc.left, rc.right)
                            } else {
                                (0, GetSystemMetrics(SM_CXSCREEN).max(1280))
                            };
                            rt.cur_x = dock_x(pt.x - rt.drag_offset_x,tb_l,tb_r,rt.phys_w);
                            Some(TbWinAction {
                                render_now: true,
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
                                rt.prefs.taskbar_x = rt.cur_x;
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
                    ))
                })
            });
            if let Some((style, compact, locked, hide_fs)) = info {
                show_taskbar_menu(hwnd, style, compact, locked, hide_fs);
                TB_RT.with(|cell| {
                    if let Ok(mut g) = cell.try_borrow_mut() {
                        if let Some(rt) = g.as_mut() {
                            rt.in_menu = false;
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
                            }
                            TCMD_RESET_POS => {
                                rt.prefs.taskbar_x = -1;
                                rt.prefs.save_taskbar_fields();
                                a.render_now = true;
                            }
                            TCMD_OPEN_STUDIO => {
                                let _ = AllowSetForegroundWindow(ASFW_ANY);
                                let _ = rt.tx.send(ControlCmd::OpenStudio);
                            }
                            TCMD_HIDE => {
                                rt.visible = false;
                                rt.release_surface();
                                rt.canvas = PixelCanvas::new(0,0);
                                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, TIMER_TASKBAR_ID);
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
                        if next { SetTimer(hwnd, TIMER_TASKBAR_ID, 1000, None); } else { rt.release_surface(); rt.canvas=PixelCanvas::new(0,0); let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, TIMER_TASKBAR_ID); }
                        rt.hidden_for_fullscreen = false;
                        rt.prefs.taskbar_enabled = next;
                        rt.prefs.save_taskbar_fields();
                        rt.sync_shared();
                        Some(TbWinAction {
                            show: Some(next),
                            render_now: next,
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
                    .and_then(|mut g| g.as_mut().map(|rt| rt.handle_tick()))
                    .unwrap_or_default()
            });
            apply_tb_action(hwnd, act);
            LRESULT(0)
        }
        WM_TB_REFRESH => {
            let act = TB_RT.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|rt| TbWinAction { render_now: rt.visible, ..Default::default() }))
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
        let cls = w!("CaseSubscreenTaskbarPixel");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: windows::Win32::UI::WindowsAndMessaging::CS_DBLCLKS,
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
            LOGICAL_W_FULL as i32,
            LOGICAL_H as i32,
            None,
            None,
            None,
            None,
        ) else {
            return;
        };
        hwnd
    };

    let mut hist_cpu = VecDeque::with_capacity(SPARK_LEN);
    let mut hist_gpu = VecDeque::with_capacity(SPARK_LEN);
    for _ in 0..SPARK_LEN {
        hist_cpu.push_back(0.0);
        hist_gpu.push_back(0.0);
    }

    let lw = if prefs.taskbar_compact {
        LOGICAL_W_COMPACT
    } else {
        LOGICAL_W_FULL
    };

    let mut rt = TaskbarRuntime {
        hwnd,
        state,
        tx,
        stop_flag,
        prefs,
        visible: start_visible,
        hidden_for_fullscreen: false,
        fs_click_through: false,
        hist_cpu,
        hist_gpu,
        hist_seeded: false,
        canvas: if start_visible { PixelCanvas::new(lw, LOGICAL_H) } else { PixelCanvas::new(0,0) },
        mem_dc: HDC::default(),
        old_bmp: HGDIOBJ::default(),
        dib_bmp: HBITMAP::default(),
        dib_bits: std::ptr::null_mut(),
        phys_w: 0,
        phys_h: 0,
        last_sample_count: 0,
        history_clock:std::time::Instant::now(),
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
    hwnd_slot.store(hwnd.0 as isize, Ordering::Release);

    unsafe {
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
        }
        if start_visible { let _ = SetTimer(hwnd, TIMER_TASKBAR_ID, 1000, None); }

        let mut msg = MSG::default();
        if crate::ui_threads::closing() { let _ = PostMessageW(hwnd, WM_TB_QUIT, WPARAM(0), LPARAM(0)); }
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    hwnd_slot.store(0, Ordering::Release);
    TB_RT.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            *g = None;
        }
    });
}

fn dock_x(x:i32,left:i32,right:i32,width:usize)->i32 {
    let min=left.saturating_add(4);
    let max=right.saturating_sub(width as i32).saturating_sub(8).max(min);
    x.clamp(min,max)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_taskbar_has_valid_bounds() {
        for w in [48,615,616] { assert_eq!(dock_x(100,0,w,604),4); }
        assert_eq!(dock_x(-5000,-1920,0,604),-1916);
    }
}
