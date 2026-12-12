use crate::d2d_loader::{create_d2d_factory_single_threaded, create_dwrite_factory_shared};
use crate::widget_state::{
    RenderSnapshot, CONTENT_H, FOOTER_H, HEADER_H, LOGICAL_H, LOGICAL_W,
};
use windows::core::{w, Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1GeometrySink, ID2D1HwndRenderTarget, ID2D1RenderTarget,
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout, IDWriteTextLayout1,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_METRICS, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

const TAB_LABELS: [&str; 5] = ["01", "02", "03", "04", "CTL"];
const CARD_R: f32 = 22.0;

#[inline]
const fn hex_color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

#[inline]
const fn with_alpha(col: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: col.r, g: col.g, b: col.b, a }
}

const COL_BG: D2D1_COLOR_F = hex_color(0x000000, 1.0);
const COL_BG_PURE: D2D1_COLOR_F = hex_color(0x000000, 1.0);
const COL_BG_BRAUN: D2D1_COLOR_F = hex_color(0x000000, 1.0);
const COL_BG_HUD: D2D1_COLOR_F = hex_color(0x000000, 1.0);
const COL_SPINE_BG: D2D1_COLOR_F = hex_color(0x0B0C10, 1.0);
const COL_SURFACE: D2D1_COLOR_F = hex_color(0x111216, 1.0);
const COL_SURFACE_HI: D2D1_COLOR_F = hex_color(0x1A1C22, 1.0);
const COL_BORDER: D2D1_COLOR_F = hex_color(0x22242C, 1.0);
const COL_BORDER_HI: D2D1_COLOR_F = hex_color(0x323540, 1.0);
const COL_CARD_SHEEN: D2D1_COLOR_F = hex_color(0xFFFFFF, 0.065);
const COL_RULE: D2D1_COLOR_F = hex_color(0x252730, 1.0);
const COL_RULE_DIM: D2D1_COLOR_F = hex_color(0x191A20, 1.0);
const COL_TRACK: D2D1_COLOR_F = hex_color(0x1D1F26, 1.0);
const COL_DOT_OFF: D2D1_COLOR_F = hex_color(0x17181D, 1.0);
const COL_DOT_DIM: D2D1_COLOR_F = hex_color(0x121318, 1.0);
const COL_WHITE: D2D1_COLOR_F = hex_color(0xF5F5F2, 1.0);
const COL_SILVER: D2D1_COLOR_F = hex_color(0xA6A8B0, 1.0);
const COL_MUTED: D2D1_COLOR_F = hex_color(0x6E717C, 1.0);
const COL_DIM: D2D1_COLOR_F = hex_color(0x4D505C, 1.0);
const COL_TICK_MINOR: D2D1_COLOR_F = hex_color(0x2E303A, 1.0);
const COL_RED: D2D1_COLOR_F = hex_color(0xE52521, 1.0);

#[inline]
fn accent_col(snap: &RenderSnapshot) -> D2D1_COLOR_F {
    let rgb = snap.accent_rgb & 0x00FF_FFFF;
    if snap.light_theme {
        let r = (rgb >> 16) & 0xFF;
        let g = (rgb >> 8) & 0xFF;
        let b = rgb & 0xFF;
        if r * 299 + g * 587 + b * 114 > 200_000 {
            return hex_color(0x141416, 1.0);
        }
        return match rgb {
            0xF59E0B => hex_color(0xD97706, 1.0),
            0x38BDF8 => hex_color(0x0284C7, 1.0),
            0x22C55E => hex_color(0x16A34A, 1.0),
            _ => hex_color(rgb, 1.0),
        };
    }
    hex_color(rgb, 1.0)
}

#[inline]
fn map_theme_color(col: D2D1_COLOR_F, light: bool) -> D2D1_COLOR_F {
    if !light {
        return col;
    }
    let max_c = col.r.max(col.g).max(col.b);
    let min_c = col.r.min(col.g).min(col.b);
    if (max_c - min_c) <= 0.06 {
        let l = (0.299 * col.r + 0.587 * col.g + 0.114 * col.b).clamp(0.0, 1.0);
        let mapped = ((1.0 - l).powf(1.25) * 0.94 + 0.06).clamp(0.06, 1.0);
        D2D1_COLOR_F { r: mapped, g: mapped, b: mapped, a: col.a }
    } else {
        col
    }
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

struct Fonts {
    f144: IDWriteTextFormat,
    f96: IDWriteTextFormat,
    f44: IDWriteTextFormat,
    f28: IDWriteTextFormat,
    f24: IDWriteTextFormat,
    f20: IDWriteTextFormat,
    f20_bold: IDWriteTextFormat,
    f16: IDWriteTextFormat,
    f16_semi: IDWriteTextFormat,
    f14: IDWriteTextFormat,
    lbl16: IDWriteTextFormat,
    lbl14: IDWriteTextFormat,
    f13_mono: IDWriteTextFormat,
}

#[inline]
fn vis_round(v: f32, ok: bool) -> i32 {
    if ok && v.is_finite() { v.round() as i32 } else { i32::MIN }
}

#[inline]
fn vis_scale(v: f32, ok: bool, mult: f32) -> i32 {
    if ok && v.is_finite() { (v * mult).round() as i32 } else { i32::MIN }
}

#[inline]
fn band_intersects(clip: (f32, f32), y_top: f32, y_bot: f32) -> bool {
    y_bot > clip.0 && y_top < clip.1
}

fn matrix_hist_changed(old: &[f32; 60], new: &[f32; 60], red_above: f32) -> bool {
    let q = |v: f32| -> u8 {
        let vc = v.clamp(0.0, 100.0);
        let mut rows = ((vc / 100.0) * 14.0).round() as i32;
        if vc > 0.5 && rows < 1 {
            rows = 1;
        }
        ((rows as u8) & 0x0F) | if vc >= red_above { 0x80 } else { 0 }
    };
    let start = old.len().saturating_sub(32);
    old[start..].iter().zip(&new[start..]).any(|(&a, &b)| q(a) != q(b))
}

fn scope_hist_changed(old: &[f32; 60], new: &[f32; 60]) -> bool {
    old.iter().zip(new.iter()).any(|(&a, &b)| {
        (a.clamp(0.0, 100.0) * 2.0).round() as i32 != (b.clamp(0.0, 100.0) * 2.0).round() as i32
    })
}

#[derive(Default)]
struct DirtyBands {
    items: [(f32, f32); 4],
    len: usize,
}

impl DirtyBands {
    fn include(&mut self, a: f32, b: f32) {
        let a = a.clamp(0.0, CONTENT_H);
        let b = b.clamp(0.0, CONTENT_H);
        if b <= a {
            return;
        }
        // Merge with any overlapping or near-adjacent band (within 10px)
        let mut lo = a;
        let mut hi = b;
        let mut i = 0;
        while i < self.len {
            let (ia, ib) = self.items[i];
            if hi + 10.0 >= ia && lo <= ib + 10.0 {
                lo = lo.min(ia);
                hi = hi.max(ib);
                self.len -= 1;
                self.items[i] = self.items[self.len];
            } else {
                i += 1;
            }
        }
        if self.len < self.items.len() {
            self.items[self.len] = (lo, hi);
            self.len += 1;
        } else {
            // Merge into the nearest existing band if already full
            let mut best = 0;
            let mut best_gap = f32::MAX;
            for idx in 0..self.len {
                let (ia, ib) = self.items[idx];
                let gap = (lo - ib).max(ia - hi).max(0.0);
                if gap < best_gap {
                    best_gap = gap;
                    best = idx;
                }
            }
            self.items[best].0 = self.items[best].0.min(lo);
            self.items[best].1 = self.items[best].1.max(hi);
        }
    }

    fn as_slice(&self) -> &[(f32, f32)] {
        &self.items[..self.len]
    }
}

/// Computes minimal disjoint dirty Y-bands based strictly on *visible rendered output*.
/// Sub-unit float jitter (e.g. 25.1W -> 25.4W) produces zero bands and skips WARP rendering.
fn dirty_bands(old: &RenderSnapshot, new: &RenderSnapshot) -> DirtyBands {
    let mut out = DirtyBands::default();
    if new.page == 4 {
        if old.active_face != new.active_face { out.include(430.0, 805.0); }
        if old.usb_port != new.usb_port || old.sample_count != new.sample_count { out.include(1020.0, 1125.0); }
        if old.cpu_source != new.cpu_source || old.gpu_source != new.gpu_source { out.include(1230.0, 1565.0); }
        return out;
    }

    use crate::metrics::*;
    let (om, nm) = (&old.smooth, &new.smooth);
    let ok = |m: &Metrics, bit: u16| (m.valid & bit) != 0;

    let old_has_fps = om.fps > 1.0;
    let new_has_fps = nm.fps > 1.0;
    let fps_changed = old_has_fps != new_has_fps
        || (new_has_fps && (
            vis_round(om.fps, ok(om, FPS)) != vis_round(nm.fps, ok(nm, FPS))
                || vis_round(om.fps_1p_low, ok(om, FPS_1P_LOW)) != vis_round(nm.fps_1p_low, ok(nm, FPS_1P_LOW))
                || vis_scale(1000.0 / om.fps.max(1.0), ok(om, FPS), 10.0)
                    != vis_scale(1000.0 / nm.fps.max(1.0), ok(nm, FPS), 10.0)
                || (new.page == 1 && vis_scale(om.fps, ok(om, FPS), 2.0) != vis_scale(nm.fps, ok(nm, FPS), 2.0))
        ));

    let cpu_w_changed = vis_round(om.cpu_power_w, ok(om, CPU_POWER_W)) != vis_round(nm.cpu_power_w, ok(nm, CPU_POWER_W));
    let gpu_w_changed = vis_round(om.gpu_power_w, ok(om, GPU_POWER_W)) != vis_round(nm.gpu_power_w, ok(nm, GPU_POWER_W));
    let tot_w_changed = vis_round(om.cpu_power_w + om.gpu_power_w, ok(om, CPU_POWER_W | GPU_POWER_W))
        != vis_round(nm.cpu_power_w + nm.gpu_power_w, ok(nm, CPU_POWER_W | GPU_POWER_W));
    let any_w_changed = cpu_w_changed || gpu_w_changed || tot_w_changed;

    let temp_mult = if new.page == 1 { 4.0 } else { 1.0 }; // Braun ruler needle has 0.25°C precision
    let cpu_temp_changed = vis_scale(om.cpu_temp, ok(om, CPU_TEMP), temp_mult) != vis_scale(nm.cpu_temp, ok(nm, CPU_TEMP), temp_mult)
        || (om.cpu_temp >= old.cpu_alert_c) != (nm.cpu_temp >= new.cpu_alert_c)
        || old.cpu_alert_c != new.cpu_alert_c;
    let gpu_temp_changed = vis_scale(om.gpu_temp, ok(om, GPU_TEMP), temp_mult) != vis_scale(nm.gpu_temp, ok(nm, GPU_TEMP), temp_mult)
        || (om.gpu_temp >= old.gpu_alert_c) != (nm.gpu_temp >= new.gpu_alert_c)
        || old.gpu_alert_c != new.gpu_alert_c;

    let cpu_usage_changed = vis_round(om.cpu_usage, ok(om, CPU_USAGE)) != vis_round(nm.cpu_usage, ok(nm, CPU_USAGE));
    let gpu_usage_changed = vis_round(om.gpu_usage, ok(om, GPU_USAGE)) != vis_round(nm.gpu_usage, ok(nm, GPU_USAGE));
    let cpu_clk_changed = vis_scale(om.cpu_clock_mhz / 1000.0, ok(om, CPU_CLOCK_MHZ), 100.0)
        != vis_scale(nm.cpu_clock_mhz / 1000.0, ok(nm, CPU_CLOCK_MHZ), 100.0);
    let gpu_clk_changed = vis_round(om.gpu_clock_mhz, ok(om, GPU_CLOCK_MHZ)) != vis_round(nm.gpu_clock_mhz, ok(nm, GPU_CLOCK_MHZ));

    let ram_changed = vis_scale(om.ram_used_gb, ok(om, RAM_USED_GB), 10.0) != vis_scale(nm.ram_used_gb, ok(nm, RAM_USED_GB), 10.0)
        || vis_round(om.ram_total_gb, ok(om, RAM_TOTAL_GB)) != vis_round(nm.ram_total_gb, ok(nm, RAM_TOTAL_GB));
    let vram_changed = vis_scale(om.vram_used_gb, ok(om, VRAM_USED_GB), 10.0) != vis_scale(nm.vram_used_gb, ok(nm, VRAM_USED_GB), 10.0)
        || vis_round(om.vram_total_gb, ok(om, VRAM_TOTAL_GB)) != vis_round(nm.vram_total_gb, ok(nm, VRAM_TOTAL_GB));

    if fps_changed || (!new_has_fps && any_w_changed) {
        out.include(0.0, if new.page == 2 { 332.0 } else { 410.0 });
    }

    if new.page == 2 {
        // Matrix: isolate header/temp stats from the heavy 32x14 dot equalizers
        let cpu_top_changed = cpu_temp_changed || cpu_usage_changed || cpu_clk_changed || cpu_w_changed || old.cpu_short != new.cpu_short;
        let gpu_top_changed = gpu_temp_changed || gpu_usage_changed || gpu_clk_changed || gpu_w_changed || vram_changed || old.gpu_short != new.gpu_short;
        if cpu_top_changed { out.include(350.0, 508.0); }
        if matrix_hist_changed(&old.hist_cpu, &new.hist_cpu, 72.0) { out.include(510.0, 742.0); }
        if gpu_top_changed { out.include(830.0, 988.0); }
        if matrix_hist_changed(&old.hist_gpu, &new.hist_gpu, 80.0) { out.include(990.0, 1222.0); }
        if ram_changed || vram_changed { out.include(1312.0, 1612.0); }
        if any_w_changed { out.include(1620.0, CONTENT_H); }
    } else {
        let cpu_changed = cpu_temp_changed || cpu_usage_changed || cpu_clk_changed || cpu_w_changed
            || old.cpu_full != new.cpu_full || old.cpu_short != new.cpu_short
            || scope_hist_changed(&old.hist_cpu, &new.hist_cpu);
        let gpu_changed = gpu_temp_changed || gpu_usage_changed || gpu_clk_changed || gpu_w_changed
            || old.gpu_full != new.gpu_full || old.gpu_short != new.gpu_short
            || scope_hist_changed(&old.hist_gpu, &new.hist_gpu);
        if cpu_changed { out.include(325.0, 945.0); }
        if gpu_changed { out.include(860.0, 1475.0); }
        if new.page == 3 && (cpu_usage_changed || gpu_usage_changed) { out.include(455.0, 1415.0); }
        if ram_changed || vram_changed { out.include(1390.0, 1715.0); }
        if any_w_changed { out.include(1620.0, CONTENT_H); }
    }
    out
}

pub struct MonolithRenderer {
    previous:Option<RenderSnapshot>,
    text_buffer: std::cell::RefCell<crate::d2d_loader::TextBuffer>,
    light: std::cell::Cell<bool>,
    d2d: ID2D1Factory,
    #[allow(dead_code)]
    dw: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    fonts: Fonts,
    chrome: Option<(u8, u8, u32, bool, bool, bool, u32, u32)>,
    pixel_w: u32,
    pixel_h: u32,
}

fn make_fmt(
    dw: &IDWriteFactory,
    family: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
) -> windows::core::Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dw.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )?;
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        Ok(fmt)
    }
}

impl MonolithRenderer {
    pub fn new() -> windows::core::Result<Self> {
        let d2d: ID2D1Factory = create_d2d_factory_single_threaded()?;
        let dw: IDWriteFactory = create_dwrite_factory_shared()?;

        let fonts = Fonts {
            f144: make_fmt(&dw, w!("Segoe UI"), DWRITE_FONT_WEIGHT_LIGHT, 148.0)?,
            f96: make_fmt(&dw, w!("Segoe UI"), DWRITE_FONT_WEIGHT_LIGHT, 102.0)?,
            f44: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_LIGHT, 48.0)?,
            f28: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_NORMAL, 30.0)?,
            f24: make_fmt(&dw, w!("Segoe UI"), DWRITE_FONT_WEIGHT_LIGHT, 26.0)?,
            f20: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_NORMAL, 22.0)?,
            f20_bold: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 22.0)?,
            f16: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_NORMAL, 17.0)?,
            f16_semi: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_MEDIUM, 17.0)?,
            f14: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_NORMAL, 15.0)?,
            lbl16: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 16.0)?,
            lbl14: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_MEDIUM, 14.0)?,
            f13_mono: make_fmt(&dw, w!("Consolas"), DWRITE_FONT_WEIGHT_NORMAL, 14.0)?,
        };

        Ok(Self {
            text_buffer: Default::default(),
            light: std::cell::Cell::new(false),
            d2d,
            dw,
            rt: None,
            brush: None,
            fonts,
            chrome: None,
            previous:None,
            pixel_w: 0,
            pixel_h: 0,
        })
    }

    pub fn ensure_target(&mut self, hwnd: HWND, w: u32, h: u32) -> windows::core::Result<()> {
        let w = w.max(1);
        let h = h.max(1);
        if self.rt.is_none() {
            unsafe {
                // Pure Direct2D SOFTWARE (WARP) + IMMEDIATE present: 0 VRAM, 0 hardware DXGI
                // swapchain on a WS_EX_LAYERED window, completely immune to AMD/NVIDIA GPU TDR.
                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U { width: w, height: h },
                    presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY | windows::Win32::Graphics::Direct2D::D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS,
                };
                let rt = self.d2d.CreateHwndRenderTarget(&rt_props, &hwnd_props)?;
                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let brush = rt.CreateSolidColorBrush(&COL_WHITE, None)?;
                self.rt = Some(rt);
                self.brush = Some(brush);
                self.pixel_w = w;
                self.pixel_h = h;
            }
        } else if self.pixel_w != w || self.pixel_h != h {
            if let Some(ref rt) = self.rt {
                unsafe {
                    rt.Resize(&D2D_SIZE_U { width: w, height: h }).inspect_err(|_| self.discard_target())?;
                }
            }
            self.pixel_w = w;
            self.pixel_h = h;
        }
        Ok(())
    }

    pub fn discard_target(&mut self) {
        self.chrome = None;
        self.brush = None;
        self.rt = None;
    }

    pub fn render(&mut self, hwnd: HWND, w: u32, h: u32, snap: &RenderSnapshot, force_full: bool) -> bool {
        if self.ensure_target(hwnd, w, h).is_err() {
            return false;
        }
        let (Some(rt), Some(brush)) = (self.rt.clone(), self.brush.clone()) else {
            return false;
        };

        let sx = (w as f32) / LOGICAL_W;
        let sy = (h as f32) / LOGICAL_H;
        let scale = sx.min(sy);
        let ox = ((w as f32) - LOGICAL_W * scale) * 0.5;
        let oy = ((h as f32) - LOGICAL_H * scale) * 0.5;

        let xform = Matrix3x2 {
            M11: scale,
            M12: 0.0,
            M21: 0.0,
            M22: scale,
            M31: ox,
            M32: oy,
        };

        unsafe {
            let key = (snap.page, snap.brightness, snap.accent_rgb, snap.light_theme, snap.demo_mode, snap.has_data, w, h);
            let whole = force_full || self.chrome != Some(key) || self.previous.is_none();
            let bands = if whole {
                let mut b = DirtyBands::default();
                b.items[0] = (0.0, LOGICAL_H);
                b.len = 1;
                b
            } else {
                self.previous.as_ref().map(|old| dirty_bands(old, snap)).unwrap_or_default()
            };
            if bands.len == 0 {
                return false;
            }
            rt.BeginDraw();
            rt.SetTransform(&xform);
            if whole {
                self.draw_frame(&rt, &brush, snap, true, (0.0, LOGICAL_H));
            } else {
                for &(a, b) in bands.as_slice() {
                    let clip = (HEADER_H + a, HEADER_H + b);
                    rt.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: clip.0, right: LOGICAL_W, bottom: clip.1 },
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                    self.draw_frame(&rt, &brush, snap, false, clip);
                    rt.PopAxisAlignedClip();
                }
            }
            self.previous = Some(snap.clone());
            self.chrome = Some(key);
            if rt.EndDraw(None, None).is_err() {
                self.discard_target();
                return false;
            }
        }
        true
    }

    /// Draws one complete logical 440x1920 frame into any Direct2D target. The caller owns
    /// BeginDraw/EndDraw, the logical->pixel transform and the optional dirty-band clip.
    fn draw_frame(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
        whole: bool,
        clip: (f32, f32),
    ) {
        self.light.set(snap.light_theme);
        let bg = self.tcol(match snap.page {
            1 => COL_BG_BRAUN,
            2 => COL_BG_PURE,
            3 => COL_BG_HUD,
            _ => COL_BG,
        });
        unsafe { rt.Clear(Some(&bg)); }

        // Page body in logical y = HEADER_H .. HEADER_H + CONTENT_H
        match snap.page {
            0 => self.draw_swiss(rt, brush, snap),
            1 => self.draw_braun(rt, brush, snap),
            2 => self.draw_matrix(rt, brush, snap, clip),
            3 => self.draw_avionics(rt, brush, snap),
            _ => self.draw_control(rt, brush, snap),
        }

        // Shared Bottom 5-Tab Bar
        if whole { self.draw_footer(rt, brush, snap); }

        // Subtle hardware dimming overlay when brightness < 100% (always dark veil, never inverted)
        if snap.brightness < 100 {
            let dim_alpha = ((100 - snap.brightness) as f32 / 100.0) * 0.72;
            let dim_col = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: dim_alpha };
            unsafe {
                brush.SetColor(&dim_col);
                rt.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: LOGICAL_W, bottom: LOGICAL_H }, brush);
            }
        }

        // Subtle machined titanium 1px hairline border + faint top edge sheen
        self.stroke_rect(rt, brush, 0.5, 0.5, LOGICAL_W - 1.0, LOGICAL_H - 1.0, COL_BORDER_HI, 1.0);
        if whole || clip.0 <= 2.0 {
            self.fill_rect(rt, brush, 18.0, 1.0, LOGICAL_W - 36.0, 1.0, COL_CARD_SHEEN);
        }
    }

    // ==================== Primitive Drawing Helpers ====================

    #[inline]
    fn tcol(&self, col: D2D1_COLOR_F) -> D2D1_COLOR_F {
        map_theme_color(col, self.light.get())
    }

    fn fill_rect(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2D1_COLOR_F,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let col = self.tcol(col);
        unsafe {
            brush.SetColor(&col);
            rt.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, brush);
        }
    }

    #[allow(dead_code)]
    fn stroke_rect(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2D1_COLOR_F,
        stroke_w: f32,
    ) {
        let col = self.tcol(col);
        unsafe {
            brush.SetColor(&col);
            rt.DrawRectangle(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, brush, stroke_w, None);
        }
    }

    fn draw_line(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        col: D2D1_COLOR_F,
        width: f32,
    ) {
        let col = self.tcol(col);
        unsafe {
            brush.SetColor(&col);
            rt.DrawLine(D2D_POINT_2F { x: x1, y: y1 }, D2D_POINT_2F { x: x2, y: y2 }, brush, width, None);
        }
    }

    fn fill_circle(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        r: f32,
        col: D2D1_COLOR_F,
    ) {
        let col = self.tcol(col);
        unsafe {
            brush.SetColor(&col);
            let el = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r };
            rt.FillEllipse(&el, brush);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_round(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        col: D2D1_COLOR_F,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = r.min(w * 0.5).min(h * 0.5);
        let col = self.tcol(col);
        unsafe {
            brush.SetColor(&col);
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h },
                radiusX: r,
                radiusY: r,
            };
            rt.FillRoundedRectangle(&rr, brush);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke_round(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        col: D2D1_COLOR_F,
        sw: f32,
    ) {
        let i = sw * 0.5;
        let r = (r - i).max(0.0).min((w - sw) * 0.5).min((h - sw) * 0.5);
        let col = self.tcol(col);
        unsafe {
            brush.SetColor(&col);
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x + i, top: y + i, right: x + w - i, bottom: y + h - i },
                radiusX: r,
                radiusY: r,
            };
            rt.DrawRoundedRectangle(&rr, brush, sw, None);
        }
    }

    /// Raised module surface: soft fill, hairline border and a faint top highlight.
    fn card(&self, rt: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, x: f32, y: f32, w: f32, h: f32) {
        self.fill_round(rt, brush, x, y, w, h, CARD_R, COL_SURFACE);
        self.stroke_round(rt, brush, x, y, w, h, CARD_R, COL_BORDER, 1.0);
        self.fill_rect(rt, brush, x + CARD_R, y + 1.0, w - CARD_R * 2.0, 1.0, COL_CARD_SHEEN);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        fmt: &IDWriteTextFormat,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2D1_COLOR_F,
        align: Align,
        v_center: bool,
    ) {
        let mut buffer = self.text_buffer.borrow_mut();
        let wide = buffer.encode(text);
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
            let col = self.tcol(col);
            brush.SetColor(&col);
            let rect = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
            rt.DrawText(wide, fmt, &rect, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_layout(
        &self,
        fmt: &IDWriteTextFormat,
        text: &str,
        w: f32,
        h: f32,
        align: Align,
        v_center: bool,
        tracking: f32,
    ) -> Option<IDWriteTextLayout> {
        let mut buffer = self.text_buffer.borrow_mut();
        let wide = buffer.encode(text);
        unsafe {
            let layout = self.dw.CreateTextLayout(wide, fmt, w.max(1.0), h.max(1.0)).ok()?;
            let _ = layout.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = layout.SetParagraphAlignment(if v_center {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            });
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if tracking != 0.0 && !wide.is_empty() {
                if let Ok(l1) = layout.cast::<IDWriteTextLayout1>() {
                    let range = DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 };
                    let _ = l1.SetCharacterSpacing(0.0, tracking, 0.0, range);
                }
            }
            Some(layout)
        }
    }

    /// Tracked (letter-spaced) label. Trailing tracking is compensated so Right/Center
    /// alignment lands on the visible glyph edges.
    #[allow(clippy::too_many_arguments)]
    fn draw_label(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        fmt: &IDWriteTextFormat,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2D1_COLOR_F,
        align: Align,
        v_center: bool,
        tracking: f32,
    ) {
        let Some(layout) = self.text_layout(fmt, text, w + tracking, h, align, v_center, tracking) else { return };
        let col = self.tcol(col);
        unsafe {
            brush.SetColor(&col);
            rt.DrawTextLayout(D2D_POINT_2F { x, y }, &layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }

    fn measure(&self, fmt: &IDWriteTextFormat, text: &str, tracking: f32) -> f32 {
        let Some(layout) = self.text_layout(fmt, text, 2000.0, 400.0, Align::Left, false, tracking) else { return 0.0 };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            if layout.GetMetrics(&mut m).is_err() {
                return 0.0;
            }
        }
        (m.width - tracking).max(0.0)
    }

    fn baseline(layout: &IDWriteTextLayout) -> f32 {
        let mut lm = [DWRITE_LINE_METRICS::default(); 1];
        let mut n = 0u32;
        unsafe {
            let _ = layout.GetLineMetrics(Some(&mut lm), &mut n);
        }
        lm[0].baseline
    }

    /// Small uppercase eyebrow caption (the design system's only label style).
    #[allow(clippy::too_many_arguments)]
    fn eyebrow(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        col: D2D1_COLOR_F,
        align: Align,
    ) {
        self.draw_label(rt, brush, &self.fonts.lbl14, text, x, y, w, 20.0, col, align, false, 1.6);
    }

    /// Number + unit on a shared baseline (or cap-top aligned when `sup`, for "°C" / "%").
    /// `x` is the left edge, or the right edge when `right`. Returns the total width.
    #[allow(clippy::too_many_arguments)]
    fn draw_value(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        nfmt: &IDWriteTextFormat,
        num: &str,
        ufmt: &IDWriteTextFormat,
        unit: &str,
        x: f32,
        y: f32,
        ncol: D2D1_COLOR_F,
        ucol: D2D1_COLOR_F,
        gap: f32,
        sup: bool,
        right: bool,
    ) -> f32 {
        let Some(ln) = self.text_layout(nfmt, num, 1200.0, 400.0, Align::Left, false, 0.0) else { return 0.0 };
        let lu = if unit.is_empty() { None } else { self.text_layout(ufmt, unit, 600.0, 200.0, Align::Left, false, 0.3) };
        let mut mn = DWRITE_TEXT_METRICS::default();
        let mut mu = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = ln.GetMetrics(&mut mn);
            if let Some(l) = &lu {
                let _ = l.GetMetrics(&mut mu);
            }
            let total = mn.width + if lu.is_some() { gap + mu.width } else { 0.0 };
            let xs = if right { x - total } else { x };
            let ncol = self.tcol(ncol);
            let ucol = self.tcol(ucol);
            brush.SetColor(&ncol);
            rt.DrawTextLayout(D2D_POINT_2F { x: xs, y }, &ln, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            if let Some(lu) = &lu {
                let bn = Self::baseline(&ln);
                let bu = Self::baseline(lu);
                let uy = if sup {
                    y + bn - 0.70 * nfmt.GetFontSize() - (bu - 0.70 * ufmt.GetFontSize())
                } else {
                    y + bn - bu
                };
                brush.SetColor(&ucol);
                rt.DrawTextLayout(D2D_POINT_2F { x: xs + mn.width + gap, y: uy }, lu, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            total
        }
    }

    /// "01  TITLE ............ meta" section heading.
    #[allow(clippy::too_many_arguments)]
    fn section_head(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        idx: &str,
        title: &str,
        meta: &str,
        acc: D2D1_COLOR_F,
    ) {
        self.draw_label(rt, brush, &self.fonts.lbl14, idx, x, y + 1.0, 30.0, 20.0, acc, Align::Left, false, 1.0);
        self.draw_label(rt, brush, &self.fonts.lbl16, title, x + 30.0, y, w - 30.0, 22.0, COL_WHITE, Align::Left, false, 2.4);
        if !meta.is_empty() {
            self.eyebrow(rt, brush, meta, x, y + 1.0, w, COL_DIM, Align::Right);
        }
    }

    /// Key (eyebrow) on the left, value right-aligned.
    #[allow(clippy::too_many_arguments)]
    fn kv_row(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        key: &str,
        val: &str,
        val_col: D2D1_COLOR_F,
    ) {
        self.eyebrow(rt, brush, key, x, y + 5.0, w, COL_MUTED, Align::Left);
        self.draw_text(rt, brush, &self.fonts.f20, val, x, y, w, 28.0, val_col, Align::Right, false);
    }

    /// Eyebrow caption with a medium-size value + unit below it.
    #[allow(clippy::too_many_arguments)]
    fn stat(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        label: &str,
        val: &str,
        unit: &str,
        vcol: D2D1_COLOR_F,
    ) {
        self.eyebrow(rt, brush, label, x, y, 170.0, COL_MUTED, Align::Left);
        self.draw_value(rt, brush, &self.fonts.f28, val, &self.fonts.lbl14, unit, x, y + 22.0, vcol, COL_MUTED, 6.0, false, false);
    }

    fn draw_hairline(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        col: D2D1_COLOR_F,
    ) {
        self.fill_rect(rt, brush, x, y, w, 1.0, col);
    }

    /// Rounded capsule progress bar with subtle quarter micro-ticks.
    #[allow(clippy::too_many_arguments)]
    fn capsule_bar(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pct: f32,
        col: D2D1_COLOR_F,
    ) {
        self.fill_round(rt, brush, x, y, w, h, h * 0.5, COL_TRACK);
        let f = pct.clamp(0.0, 100.0) / 100.0;
        if f > 0.004 {
            self.fill_round(rt, brush, x, y, (f * w).max(h), h, h * 0.5, col);
        }
        if w >= 200.0 && h >= 5.0 {
            for q in 1..4 {
                let qx = (x + w * (q as f32 * 0.25)).round();
                self.fill_rect(rt, brush, qx, y, 1.5, h, with_alpha(COL_BG, 0.55));
            }
        }
    }

    unsafe fn add_smooth(sink: &ID2D1GeometrySink, p: &[D2D_POINT_2F], top: f32, bot: f32) {
        let last = p.len() - 1;
        for i in 0..last {
            let p0 = p[i.saturating_sub(1)];
            let p1 = p[i];
            let p2 = p[i + 1];
            let p3 = p[(i + 2).min(last)];
            let c1 = D2D_POINT_2F { x: p1.x + (p2.x - p0.x) / 6.0, y: (p1.y + (p2.y - p0.y) / 6.0).clamp(top, bot) };
            let c2 = D2D_POINT_2F { x: p2.x - (p3.x - p1.x) / 6.0, y: (p2.y - (p3.y - p1.y) / 6.0).clamp(top, bot) };
            sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: c1, point2: c2, point3: p2 });
        }
    }

    /// History chart: dotted quarter grid, smoothed curve, gradient area and a live end point.
    #[allow(clippy::too_many_arguments)]
    fn draw_scope(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        data: &[f32],
        col: D2D1_COLOR_F,
    ) {
        for i in 1..4 {
            let gy = (y + h * i as f32 / 4.0).round();
            if i == 2 {
                self.draw_hairline(rt, brush, x, gy, w, COL_RULE_DIM);
            } else {
                let mut gx = x;
                while gx < x + w {
                    self.fill_rect(rt, brush, gx, gy, 2.0, 1.0, COL_RULE_DIM);
                    gx += 7.0;
                }
            }
        }
        self.draw_hairline(rt, brush, x, y + h, w, COL_RULE);
        if data.len() < 2 {
            return;
        }
        let n = (data.len() - 1) as f32;
        let top = y + 10.0;
        let bot = y + h - 1.0;
        let pw = w - 10.0;
        let pts: Vec<D2D_POINT_2F> = data
            .iter()
            .enumerate()
            .map(|(i, &v)| D2D_POINT_2F {
                x: x + (i as f32 / n) * pw,
                y: bot - (v.clamp(0.0, 100.0) / 100.0) * (bot - top),
            })
            .collect();
        let last = pts[pts.len() - 1];
        unsafe {
            if let Ok(geo) = self.d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(D2D_POINT_2F { x: pts[0].x, y: bot }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(pts[0]);
                    Self::add_smooth(&sink, &pts, top, bot);
                    sink.AddLine(D2D_POINT_2F { x: last.x, y: bot });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    if sink.Close().is_ok() {
                        let sc = self.tcol(col);
                        let stops = [
                            D2D1_GRADIENT_STOP { position: 0.0, color: with_alpha(sc, if self.light.get() { 0.20 } else { 0.30 }) },
                            D2D1_GRADIENT_STOP { position: 1.0, color: with_alpha(sc, 0.0) },
                        ];
                        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F { x, y: top },
                            endPoint: D2D_POINT_2F { x, y: bot },
                        };
                        let grad = rt
                            .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                            .and_then(|c| rt.CreateLinearGradientBrush(&props, None, &c));
                        match grad {
                            Ok(gb) => rt.FillGeometry(&geo, &gb, None),
                            Err(_) => {
                                let sc = self.tcol(col);
                                brush.SetColor(&with_alpha(sc, 0.10));
                                rt.FillGeometry(&geo, brush, None);
                            }
                        }
                    }
                }
            }
            if let Ok(geo) = self.d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    Self::add_smooth(&sink, &pts, top, bot);
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    if sink.Close().is_ok() {
                        let sc = self.tcol(col);
                        brush.SetColor(&sc);
                        rt.DrawGeometry(&geo, brush, 2.0, None);
                    }
                }
            }
        }
        self.fill_circle(rt, brush, last.x, last.y, 8.0, with_alpha(col, 0.18));
        self.fill_circle(rt, brush, last.x, last.y, 3.5, col);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_ruler(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        frac: f32,
        hot_from: f32,
        accent: D2D1_COLOR_F,
    ) {
        let clamped = frac.clamp(0.0, 1.0);
        let in_hot = hot_from <= 1.0 && clamped >= hot_from;
        let needle_col = if in_hot { COL_RED } else { accent };
        let ticks = 40;
        for i in 0..=ticks {
            let f = i as f32 / ticks as f32;
            let tx = x + 2.0 + f * (w - 4.0);
            let major = i % 10 == 0;
            let mid = i % 5 == 0;
            let th = if major { 26.0 } else if mid { 17.0 } else { 10.0 };
            let col = if f >= hot_from {
                with_alpha(COL_RED, if major { 1.0 } else { 0.72 })
            } else if major {
                COL_WHITE
            } else if mid {
                COL_MUTED
            } else {
                COL_TICK_MINOR
            };
            self.draw_line(rt, brush, tx, y + h - th, tx, y + h, col, if major { 2.0 } else { 1.2 });
        }
        // Filled progress track under the ticks
        let cx = x + 2.0 + clamped * (w - 4.0);
        self.fill_round(rt, brush, x, y + h + 6.0, w, 3.0, 1.5, COL_TRACK);
        self.fill_round(rt, brush, x, y + h + 6.0, (cx - x).max(3.0), 3.0, 1.5, with_alpha(needle_col, 0.85));
        // Sliding pointer + needle
        unsafe {
            if let Ok(geo) = self.d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(D2D_POINT_2F { x: cx - 7.0, y }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(D2D_POINT_2F { x: cx + 7.0, y });
                    sink.AddLine(D2D_POINT_2F { x: cx, y: y + 11.0 });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    brush.SetColor(&needle_col);
                    rt.FillGeometry(&geo, brush, None);
                }
            }
        }
        self.draw_line(rt, brush, cx, y + 11.0, cx, y + h + 9.0, needle_col, 2.0);
    }

    // ==================== Shared Footer ====================

    fn draw_footer(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        let fy = LOGICAL_H - FOOTER_H;
        let acc = accent_col(snap);
        self.fill_rect(rt, brush, 0.0, fy, LOGICAL_W, FOOTER_H, COL_BG);
        self.draw_hairline(rt, brush, 0.0, fy, LOGICAL_W, COL_RULE_DIM);

        // Segmented control track (5 equal slots inside 12..428 so active pill never shifts text)
        let track_x = 12.0;
        let track_w = LOGICAL_W - 24.0;
        self.fill_round(rt, brush, track_x, fy + 13.0, track_w, 50.0, 25.0, COL_SURFACE);
        self.stroke_round(rt, brush, track_x, fy + 13.0, track_w, 50.0, 25.0, COL_BORDER, 1.0);

        let slot_w = track_w / 5.0;
        for (i, label) in TAB_LABELS.iter().enumerate() {
            let active = i as u8 == snap.page;
            let cx = track_x + (i as f32 + 0.5) * slot_w;
            if active {
                let hw = slot_w - 8.0;
                let hx = cx - hw * 0.5;
                self.fill_round(rt, brush, hx, fy + 18.0, hw, 40.0, 20.0, COL_SURFACE_HI);
                self.stroke_round(rt, brush, hx, fy + 18.0, hw, 40.0, 20.0, COL_BORDER_HI, 1.0);
                let tw = self.measure(&self.fonts.lbl14, label, 1.2);
                let tcx = cx + 4.5;
                self.fill_circle(rt, brush, tcx - tw * 0.5 - 8.5, fy + 38.0, 3.0, acc);
                self.draw_label(rt, brush, &self.fonts.lbl14, label, tcx - 40.0, fy + 18.0, 80.0, 40.0, COL_WHITE, Align::Center, true, 1.2);
            } else {
                self.draw_label(rt, brush, &self.fonts.lbl14, label, cx - 40.0, fy + 18.0, 80.0, 40.0, COL_MUTED, Align::Center, true, 1.2);
            }
        }
    }

    // ==================== PAGE 0: SWISS (editorial) ====================

    fn draw_swiss(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        use crate::metrics::*;
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let mx = 32.0;
        let iw = LOGICAL_W - mx * 2.0; // 376
        let y0 = HEADER_H;
        let has_fps = m.fps > 1.0;
        let total = m.cpu_power_w + m.gpu_power_w;

        // HERO
        if has_fps {
            self.eyebrow(rt, brush, "FRAME RATE", mx, y0 + 26.0, iw, COL_MUTED, Align::Left);
            self.eyebrow(rt, brush, "ETW / LIVE", mx, y0 + 26.0, iw, COL_DIM, Align::Right);
            let v = format!("{}", m.reading(FPS, m.fps.round()));
            self.draw_value(rt, brush, &self.fonts.f144, &v, &self.fonts.f20_bold, "FPS", mx - 6.0, y0 + 34.0, COL_WHITE, acc, 10.0, false, false);
            let low = if m.fps_1p_low > 1.0 { format!("{}", m.reading(FPS_1P_LOW, m.fps_1p_low.round())) } else { "--".to_string() };
            let ft = format!("{:.1}", m.reading(FPS, 1000.0 / m.fps.max(1.0)));
            self.stat(rt, brush, mx, y0 + 226.0, "1% LOW", &low, "FPS", COL_WHITE);
            self.stat(rt, brush, mx + 196.0, y0 + 226.0, "FRAME TIME", &ft, "MS", COL_WHITE);
            self.fill_rect(rt, brush, mx + 176.0, y0 + 230.0, 1.0, 52.0, COL_RULE_DIM);
            self.capsule_bar(rt, brush, mx, y0 + 310.0, iw, 6.0, (m.fps / 240.0) * 100.0, acc);
            self.draw_text(rt, brush, &self.fonts.f14, "0", mx, y0 + 328.0, 60.0, 22.0, COL_DIM, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, "120", mx, y0 + 328.0, iw, 22.0, COL_DIM, Align::Center, false);
            self.draw_text(rt, brush, &self.fonts.f14, "240", mx, y0 + 328.0, iw, 22.0, COL_DIM, Align::Right, false);
        } else {
            self.eyebrow(rt, brush, "SYSTEM POWER", mx, y0 + 26.0, iw, COL_MUTED, Align::Left);
            self.eyebrow(rt, brush, "IDLE", mx, y0 + 26.0, iw, COL_DIM, Align::Right);
            let v = format!("{:.0}", m.total_power());
            self.draw_value(rt, brush, &self.fonts.f144, &v, &self.fonts.f20_bold, "W", mx - 6.0, y0 + 34.0, COL_WHITE, acc, 10.0, false, false);
            let c = format!("{}", m.reading(CPU_POWER_W, m.cpu_power_w.round()));
            let g = format!("{}", m.reading(GPU_POWER_W, m.gpu_power_w.round()));
            self.stat(rt, brush, mx, y0 + 226.0, "CPU PACKAGE", &c, "W", COL_WHITE);
            self.stat(rt, brush, mx + 196.0, y0 + 226.0, "GPU BOARD", &g, "W", COL_WHITE);
            self.fill_rect(rt, brush, mx + 176.0, y0 + 230.0, 1.0, 52.0, COL_RULE_DIM);
            self.capsule_bar(rt, brush, mx, y0 + 310.0, iw, 6.0, (total / 400.0) * 100.0, COL_WHITE);
            self.draw_text(rt, brush, &self.fonts.f14, "0", mx, y0 + 328.0, 60.0, 22.0, COL_DIM, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, "200", mx, y0 + 328.0, iw, 22.0, COL_DIM, Align::Center, false);
            self.draw_text(rt, brush, &self.fonts.f14, "400 W", mx, y0 + 328.0, iw, 22.0, COL_DIM, Align::Right, false);
        }
        self.draw_hairline(rt, brush, mx, y0 + 374.0, iw, COL_RULE);

        // 01 CPU / 02 GPU share one editorial block layout
        let blocks = [
            (404.0, "01", "CPU", snap.cpu_short.as_ref(), m.cpu_temp, CPU_TEMP, snap.cpu_alert_c, m.cpu_usage, CPU_USAGE, 88.0,
                format!("{:.2} GHz", m.reading(CPU_CLOCK_MHZ, m.cpu_clock_mhz / 1000.0)),
                format!("{} W", m.reading(CPU_POWER_W, m.cpu_power_w.round())), &snap.hist_cpu, COL_WHITE),
            (908.0, "02", "GPU", snap.gpu_short.as_ref(), m.gpu_temp, GPU_TEMP, snap.gpu_alert_c, m.gpu_usage, GPU_USAGE, 75.0,
                format!("{} MHz", m.reading(GPU_CLOCK_MHZ, m.gpu_clock_mhz.round())),
                format!("{} W", m.reading(GPU_POWER_W, m.gpu_power_w.round())), &snap.hist_gpu, acc),
        ];
        for (b, idx, title, short, temp, tmask, alert, usage, umask, hot_u, clk, pwr, hist, line_col) in blocks.iter() {
            let by = y0 + *b;
            self.section_head(rt, brush, mx, by, iw, idx, title, short, acc);
            let alarm = *temp >= *alert;
            let t = format!("{}", m.reading(*tmask, temp.round()));
            self.draw_value(rt, brush, &self.fonts.f96, &t, &self.fonts.f24, "°C", mx - 4.0, by + 32.0, if alarm { COL_RED } else { COL_WHITE }, COL_MUTED, 4.0, true, false);
            let kx = mx + iw - 156.0;
            let state_col = if alarm { COL_RED } else if *usage >= *hot_u { acc } else { COL_WHITE };
            self.kv_row(rt, brush, kx, by + 44.0, 156.0, "LOAD", &format!("{}%", m.reading(*umask, usage.round())), state_col);
            self.kv_row(rt, brush, kx, by + 82.0, 156.0, "CLOCK", clk, COL_SILVER);
            self.kv_row(rt, brush, kx, by + 120.0, 156.0, "POWER", pwr, COL_SILVER);
            self.capsule_bar(rt, brush, mx, by + 198.0, iw, 6.0, *usage, state_col);
            self.draw_scope(rt, brush, mx, by + 232.0, iw, 192.0, &hist[..], *line_col);
            self.eyebrow(rt, brush, "LOAD / 60 S", mx, by + 436.0, iw, COL_DIM, Align::Left);
            self.eyebrow(rt, brush, "NOW", mx, by + 436.0, iw, COL_DIM, Align::Right);
            self.draw_hairline(rt, brush, mx, by + 474.0, iw, COL_RULE);
        }

        // 03 MEMORY
        let ram_p = if m.ram_total_gb > 0.1 { (m.ram_used_gb / m.ram_total_gb) * 100.0 } else { 0.0 };
        let vram_p = if m.vram_total_gb > 0.1 { (m.vram_used_gb / m.vram_total_gb) * 100.0 } else { 0.0 };
        self.section_head(rt, brush, mx, y0 + 1412.0, iw, "03", "MEMORY", "", acc);
        let col_w = 168.0;
        let rx = mx + iw - col_w;
        let mem = [
            (mx, "SYSTEM RAM", ram_p, RAM_USED_GB | RAM_TOTAL_GB, format!("{:.1} / {:.0} GB", m.reading(RAM_USED_GB, m.ram_used_gb), m.reading(RAM_TOTAL_GB, m.ram_total_gb))),
            (rx, "VIDEO RAM", vram_p, VRAM_USED_GB | VRAM_TOTAL_GB, format!("{:.1} / {:.0} GB", m.reading(VRAM_USED_GB, m.vram_used_gb), m.reading(VRAM_TOTAL_GB, m.vram_total_gb))),
        ];
        for (x, label, p, mask, detail) in mem.iter() {
            self.eyebrow(rt, brush, label, *x, y0 + 1458.0, col_w, COL_MUTED, Align::Left);
            let v = format!("{}", m.reading(*mask, p.round()));
            self.draw_value(rt, brush, &self.fonts.f44, &v, &self.fonts.f20, "%", *x - 2.0, y0 + 1482.0, COL_WHITE, COL_MUTED, 4.0, false, false);
            self.draw_text(rt, brush, &self.fonts.f16, detail, *x, y0 + 1544.0, col_w, 24.0, COL_SILVER, Align::Left, false);
            self.capsule_bar(rt, brush, *x, y0 + 1582.0, col_w, 4.0, *p, if *p >= 85.0 { acc } else { COL_WHITE });
        }
        self.fill_rect(rt, brush, LOGICAL_W * 0.5, y0 + 1462.0, 1.0, 124.0, COL_RULE_DIM);
        self.draw_hairline(rt, brush, mx, y0 + 1624.0, iw, COL_RULE);

        // 04 POWER
        self.draw_power_block(rt, brush, snap, mx, y0 + 1654.0, iw, "04");
    }

    /// Shared "POWER" summary: total, split percentages and a CPU/GPU split bar (~160 tall).
    #[allow(clippy::too_many_arguments)]
    fn draw_power_block(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
        x: f32,
        y: f32,
        w: f32,
        idx: &str,
    ) {
        use crate::metrics::*;
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let total = (m.cpu_power_w + m.gpu_power_w).max(0.0);
        self.section_head(rt, brush, x, y, w, idx, "POWER", "PACKAGE", acc);
        self.draw_value(rt, brush, &self.fonts.f44, &format!("{:.0}", m.total_power()), &self.fonts.f20, "W", x - 2.0, y + 34.0, COL_WHITE, COL_MUTED, 6.0, false, false);
        let cf = if total > 0.5 { (m.cpu_power_w / total).clamp(0.0, 1.0) } else { 0.5 };
        let split = format!("{}%  /  {}%", m.reading(CPU_POWER_W | GPU_POWER_W, (cf * 100.0).round()), m.reading(CPU_POWER_W | GPU_POWER_W, ((1.0 - cf) * 100.0).round()));
        self.draw_text(rt, brush, &self.fonts.f16, &split, x, y + 60.0, w, 24.0, COL_SILVER, Align::Right, false);
        let by = y + 104.0;
        let cw = (w * cf).clamp(6.0, w - 6.0);
        self.fill_round(rt, brush, x, by, cw - 2.0, 8.0, 4.0, COL_WHITE);
        self.fill_round(rt, brush, x + cw + 2.0, by, w - cw - 2.0, 8.0, 4.0, acc);
        let ly = by + 22.0;
        self.fill_circle(rt, brush, x + 4.0, ly + 10.0, 3.5, COL_WHITE);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("CPU  {} W", m.reading(CPU_POWER_W, m.cpu_power_w.round())), x + 14.0, ly, 160.0, 22.0, COL_SILVER, Align::Left, false);
        let g = format!("GPU  {} W", m.reading(GPU_POWER_W, m.gpu_power_w.round()));
        let gw = self.measure(&self.fonts.f16, &g, 0.0);
        self.fill_circle(rt, brush, x + w - gw - 10.0, ly + 10.0, 3.5, acc);
        self.draw_text(rt, brush, &self.fonts.f16, &g, x, ly, w, 22.0, COL_SILVER, Align::Right, false);
    }

    // ==================== PAGE 1: BRAUN (instrument modules) ====================

    fn draw_pill(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        right_x: f32,
        y: f32,
        text: &str,
        border_col: D2D1_COLOR_F,
        text_col: D2D1_COLOR_F,
    ) {
        let w = self.measure(&self.fonts.lbl14, text, 1.0) + 28.0;
        self.fill_round(rt, brush, right_x - w, y, w, 28.0, 14.0, COL_SURFACE_HI);
        self.stroke_round(rt, brush, right_x - w, y, w, 28.0, 14.0, border_col, 1.0);
        self.draw_label(rt, brush, &self.fonts.lbl14, text, right_x - w, y, w, 28.0, text_col, Align::Center, true, 1.0);
    }

    fn draw_scale5(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        labels: [&str; 5],
        last_red: bool,
    ) {
        for (i, &lbl) in labels.iter().enumerate() {
            let col = if last_red && i == 4 { COL_RED } else { COL_DIM };
            if i == 0 {
                self.draw_text(rt, brush, &self.fonts.f14, lbl, x, y, 60.0, 20.0, col, Align::Left, false);
            } else if i == 4 {
                self.draw_text(rt, brush, &self.fonts.f14, lbl, x + w - 70.0, y, 70.0, 20.0, col, Align::Right, false);
            } else {
                let cx = x + w * (i as f32 / 4.0);
                self.draw_text(rt, brush, &self.fonts.f14, lbl, cx - 35.0, y, 70.0, 20.0, col, Align::Center, false);
            }
        }
    }

    fn draw_braun(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        use crate::metrics::*;
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let cx0 = 14.0;
        let cw = LOGICAL_W - cx0 * 2.0; // 412
        let x = 36.0;
        let iw = LOGICAL_W - x * 2.0; // 368
        let y0 = HEADER_H;
        let has_fps = m.fps > 1.0;
        let total = m.cpu_power_w + m.gpu_power_w;

        // 01 FPS / PWR module (cy 16..316)
        let t = y0 + 16.0;
        self.card(rt, brush, cx0, t, cw, 300.0);
        if has_fps {
            self.section_head(rt, brush, x, t + 24.0, iw, "01", "FRAME RATE", "", acc);
            self.draw_pill(rt, brush, x + iw, t + 20.0, "ETW", with_alpha(acc, 0.7), acc);
            let v = format!("{}", m.reading(FPS, m.fps.round()));
            self.draw_value(rt, brush, &self.fonts.f96, &v, &self.fonts.f20, "FPS", x - 4.0, t + 48.0, COL_WHITE, COL_MUTED, 8.0, false, false);
            let low = if m.fps_1p_low > 1.0 { format!("{}", m.reading(FPS_1P_LOW, m.fps_1p_low.round())) } else { "--".to_string() };
            self.eyebrow(rt, brush, "1% LOW", x, t + 86.0, iw, COL_MUTED, Align::Right);
            self.draw_value(rt, brush, &self.fonts.f28, &low, &self.fonts.lbl14, "FPS", x + iw, t + 108.0, COL_WHITE, COL_MUTED, 5.0, false, true);
            self.draw_ruler(rt, brush, x, t + 180.0, iw, 54.0, m.fps / 240.0, 1.1, acc);
            self.draw_scale5(rt, brush, x, t + 254.0, iw, ["0", "60", "120", "180", "240"], false);
        } else {
            self.section_head(rt, brush, x, t + 24.0, iw, "01", "SYS POWER", "", acc);
            self.draw_pill(rt, brush, x + iw, t + 20.0, "IDLE", COL_BORDER_HI, COL_SILVER);
            let v = format!("{:.0}", m.total_power());
            self.draw_value(rt, brush, &self.fonts.f96, &v, &self.fonts.f20, "W", x - 4.0, t + 48.0, COL_WHITE, COL_MUTED, 8.0, false, false);
            self.kv_row(rt, brush, x + iw - 144.0, t + 86.0, 144.0, "CPU", &format!("{} W", m.reading(CPU_POWER_W, m.cpu_power_w.round())), COL_SILVER);
            self.kv_row(rt, brush, x + iw - 144.0, t + 122.0, 144.0, "GPU", &format!("{} W", m.reading(GPU_POWER_W, m.gpu_power_w.round())), COL_SILVER);
            self.draw_ruler(rt, brush, x, t + 180.0, iw, 54.0, total / 400.0, 1.1, acc);
            self.draw_scale5(rt, brush, x, t + 254.0, iw, ["0", "100", "200", "300", "400 W"], false);
        }

        // 02 CPU / 03 GPU modules
        let mods = [
            (330.0, "02", "CPU", snap.cpu_short.as_ref(), m.cpu_temp, CPU_TEMP, snap.cpu_alert_c, m.cpu_usage, CPU_USAGE, "TCTL",
                format!("{:.2} GHz / {} W", m.reading(CPU_CLOCK_MHZ, m.cpu_clock_mhz / 1000.0), m.reading(CPU_POWER_W, m.cpu_power_w.round())),
                &snap.hist_cpu, COL_WHITE),
            (864.0, "03", "GPU", snap.gpu_short.as_ref(), m.gpu_temp, GPU_TEMP, snap.gpu_alert_c, m.gpu_usage, GPU_USAGE, "EDGE",
                format!("{} MHz / {} W", m.reading(GPU_CLOCK_MHZ, m.gpu_clock_mhz.round()), m.reading(GPU_POWER_W, m.gpu_power_w.round())),
                &snap.hist_gpu, acc),
        ];
        for (top, idx, title, short, temp, tmask, alert, usage, umask, sensor, pill, hist, line_col) in mods.iter() {
            let t = y0 + *top;
            self.card(rt, brush, cx0, t, cw, 520.0);
            self.section_head(rt, brush, x, t + 24.0, iw, idx, title, "", acc);
            self.draw_pill(rt, brush, x + iw, t + 20.0, pill, COL_BORDER_HI, COL_SILVER);
            let alarm = *temp >= *alert;
            let tv = format!("{}", m.reading(*tmask, temp.round()));
            self.draw_value(rt, brush, &self.fonts.f96, &tv, &self.fonts.f24, "°C", x - 4.0, t + 48.0, if alarm { COL_RED } else { COL_WHITE }, COL_MUTED, 4.0, true, false);
            let state = if m.valid & *tmask == 0 { "--" } else if alarm { "HOT" } else { "OK" };
            self.kv_row(rt, brush, x + iw - 144.0, t + 86.0, 144.0, "LOAD", &format!("{}%", m.reading(*umask, usage.round())), COL_WHITE);
            self.kv_row(rt, brush, x + iw - 144.0, t + 122.0, 144.0, sensor, state, if alarm { COL_RED } else { COL_SILVER });
            let hot_frac = ((*alert - 20.0) / 80.0).clamp(0.4, 0.95);
            self.draw_ruler(rt, brush, x, t + 180.0, iw, 54.0, (*temp - 20.0) / 80.0, hot_frac, acc);
            self.draw_scale5(rt, brush, x, t + 254.0, iw, ["20°", "40°", "60°", "80°", "100°"], true);
            self.draw_scope(rt, brush, x, t + 300.0, iw, 170.0, &hist[..], *line_col);
            self.eyebrow(rt, brush, "LOAD / 60 S", x, t + 484.0, iw, COL_DIM, Align::Left);
            self.eyebrow(rt, brush, short, x, t + 484.0, iw, COL_DIM, Align::Right);
        }

        // 04 MEMORY module (cy 1398..1614)
        let t = y0 + 1398.0;
        self.card(rt, brush, cx0, t, cw, 216.0);
        self.section_head(rt, brush, x, t + 24.0, iw, "04", "MEMORY", "", acc);
        let ram_f = if m.ram_total_gb > 0.1 { (m.ram_used_gb / m.ram_total_gb).clamp(0.0, 1.0) } else { 0.0 };
        let vram_f = if m.vram_total_gb > 0.1 { (m.vram_used_gb / m.vram_total_gb).clamp(0.0, 1.0) } else { 0.0 };
        let rows = [
            (t + 68.0, "RAM", ram_f, RAM_USED_GB | RAM_TOTAL_GB, format!("{:.1} / {:.0} GB", m.reading(RAM_USED_GB, m.ram_used_gb), m.reading(RAM_TOTAL_GB, m.ram_total_gb))),
            (t + 134.0, "VRAM", vram_f, VRAM_USED_GB | VRAM_TOTAL_GB, format!("{:.1} / {:.0} GB", m.reading(VRAM_USED_GB, m.vram_used_gb), m.reading(VRAM_TOTAL_GB, m.vram_total_gb))),
        ];
        for (ry, label, f, mask, detail) in rows.iter() {
            self.eyebrow(rt, brush, label, x, *ry, 120.0, COL_MUTED, Align::Left);
            let pct = format!("{}%", m.reading(*mask, (f * 100.0).round()));
            self.draw_text(rt, brush, &self.fonts.f16_semi, &pct, x, *ry - 2.0, iw, 22.0, COL_WHITE, Align::Right, false);
            let pw = self.measure(&self.fonts.f16_semi, &pct, 0.0);
            self.draw_text(rt, brush, &self.fonts.f14, detail, x, *ry, iw - pw - 14.0, 20.0, COL_MUTED, Align::Right, false);
            let segs = 32;
            let pitch = iw / segs as f32;
            let on = (f * segs as f32).round() as usize;
            for i in 0..segs {
                let c = if i < on { if i >= 27 { acc } else { COL_WHITE } } else { COL_TRACK };
                self.fill_round(rt, brush, x + i as f32 * pitch, *ry + 28.0, pitch - 3.5, 22.0, 2.0, c);
            }
        }

        // 05 POWER module (cy 1628..1830)
        let t = y0 + 1628.0;
        self.card(rt, brush, cx0, t, cw, 202.0);
        self.draw_power_block(rt, brush, snap, x, t + 24.0, iw, "05");
    }

    // ==================== PAGE 2: MATRIX ====================

    fn glyph_5x7(ch: char) -> (&'static [u8; 7], usize) {
        const G_0: [u8; 7] = [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E];
        const G_1: [u8; 7] = [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E];
        const G_2: [u8; 7] = [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F];
        const G_3: [u8; 7] = [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E];
        const G_4: [u8; 7] = [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02];
        const G_5: [u8; 7] = [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E];
        const G_6: [u8; 7] = [0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E];
        const G_7: [u8; 7] = [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08];
        const G_8: [u8; 7] = [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E];
        const G_9: [u8; 7] = [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E];
        const G_D: [u8; 7] = [0x0C, 0x12, 0x0C, 0x00, 0x00, 0x00, 0x00];
        const G_C: [u8; 7] = [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E];
        const G_F: [u8; 7] = [0x1F, 0x10, 0x1E, 0x10, 0x10, 0x10, 0x10];
        const G_P: [u8; 7] = [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10];
        const G_S: [u8; 7] = [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E];
        const G_W: [u8; 7] = [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11];
        const G_M: [u8; 7] = [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00];
        const G_SP: [u8; 7] = [0; 7];

        match ch {
            '0' => (&G_0, 5),
            '1' => (&G_1, 5),
            '2' => (&G_2, 5),
            '3' => (&G_3, 5),
            '4' => (&G_4, 5),
            '5' => (&G_5, 5),
            '6' => (&G_6, 5),
            '7' => (&G_7, 5),
            '8' => (&G_8, 5),
            '9' => (&G_9, 5),
            '°' => (&G_D, 5),
            'C' => (&G_C, 5),
            'F' => (&G_F, 5),
            'P' => (&G_P, 5),
            'S' => (&G_S, 5),
            'W' => (&G_W, 5),
            '-' => (&G_M, 5),
            _ => (&G_SP, 2),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dot_text(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        text: &str,
        pitch: f32,
        rad: f32,
        accent_from: Option<usize>,
        accent_col: D2D1_COLOR_F,
    ) {
        let mut ox = x + 2.0;
        for (idx, ch) in text.chars().enumerate() {
            let (g, cols) = Self::glyph_5x7(ch);
            let is_acc = accent_from.map(|a| idx >= a).unwrap_or(false);
            for (r, &row) in g.iter().enumerate() {
                for c in 0..cols {
                    let on = cols == 5 && ((row & (1u8 << (4 - c))) != 0);
                    let cx = ox + c as f32 * pitch + rad;
                    let cy = y + 4.0 + r as f32 * pitch + rad;
                    if on {
                        let col = if is_acc { accent_col } else { COL_WHITE };
                        // Soft LED bloom behind every lit pixel
                        self.fill_circle(rt, brush, cx, cy, rad + 2.2, with_alpha(col, 0.14));
                        self.fill_circle(rt, brush, cx, cy, rad, col);
                    } else {
                        self.fill_circle(rt, brush, cx, cy, rad, COL_DOT_OFF);
                    }
                }
            }
            ox += (cols + 1) as f32 * pitch;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dot_bar(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        frac: f32,
        rows: usize,
        red_from: usize,
        accent: D2D1_COLOR_F,
    ) {
        let lit = (frac.clamp(0.0, 1.0) * 38.0).round() as usize;
        for col_i in 0..38 {
            let col = if col_i < lit {
                if col_i >= red_from { accent } else { COL_WHITE }
            } else {
                COL_DOT_OFF
            };
            for row_i in 0..rows {
                self.fill_circle(rt, brush, x + 5.0 + col_i as f32 * 10.0, y + 5.0 + row_i as f32 * 10.0, 3.0, col);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dot_hist(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        hist: &[f32],
        red_above: f32,
        accent: D2D1_COLOR_F,
    ) {
        let start = hist.len().saturating_sub(32);
        let slice = &hist[start..];
        for (xi, &val) in slice.iter().enumerate() {
            let v = val.clamp(0.0, 100.0);
            let mut h_rows = ((v / 100.0) * 14.0).round() as i32;
            if v > 0.5 && h_rows < 1 {
                h_rows = 1;
            }
            for yi in 0..14 {
                let from_bot = 13 - yi;
                let col = if from_bot >= h_rows {
                    COL_DOT_DIM
                } else if from_bot == h_rows - 1 {
                    if v >= red_above { accent } else { COL_WHITE }
                } else {
                    // Column body fades towards the floor for depth
                    with_alpha(COL_WHITE, 0.16 + 0.34 * (from_bot as f32 / h_rows.max(1) as f32))
                };
                self.fill_circle(rt, brush, x + 5.5 + xi as f32 * 12.0, y + 7.5 + yi as f32 * 15.0, 3.8, col);
            }
        }
    }

    fn draw_matrix(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
        clip: (f32, f32),
    ) {
        use crate::metrics::*;
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let mx = 28.0;
        let iw = LOGICAL_W - mx * 2.0; // 384
        let y0 = HEADER_H;
        let has_fps = m.fps > 1.0;
        let total = m.cpu_power_w + m.gpu_power_w;
        let mono = &self.fonts.f13_mono;

        // Hero (monumental dot-matrix readout matching Swiss/Braun/Avionics vertical weight)
        if band_intersects(clip, y0, y0 + 332.0) {
            let sx_hero = mx + iw - 108.0;
            if has_fps {
                self.draw_label(rt, brush, mono, "FPS // ETW", mx, y0 + 26.0, 180.0, 22.0, COL_MUTED, Align::Left, false, 1.0);
                self.draw_label(rt, brush, mono, "LIVE // SYNC", mx, y0 + 26.0, iw, 22.0, COL_DIM, Align::Right, false, 1.0);
                let num = format!("{}", m.reading(FPS, m.fps.round()));
                self.draw_dot_text(rt, brush, mx, y0 + 74.0, &num, 15.5, 5.2, None, acc);
                let low = if m.fps_1p_low > 1.0 {
                    format!("{}", m.reading(FPS_1P_LOW, m.fps_1p_low.round()))
                } else {
                    "--".to_string()
                };
                let ft = format!("{:.1}M", m.reading(FPS, 1000.0 / m.fps.max(1.0)));
                self.draw_label(rt, brush, mono, "1%L", sx_hero, y0 + 78.0, 48.0, 20.0, COL_MUTED, Align::Left, false, 0.8);
                self.draw_label(rt, brush, mono, &low, sx_hero, y0 + 78.0, 108.0, 20.0, COL_WHITE, Align::Right, false, 0.8);
                self.draw_label(rt, brush, mono, "FT", sx_hero, y0 + 104.0, 48.0, 20.0, COL_MUTED, Align::Left, false, 0.8);
                self.draw_label(rt, brush, mono, &ft, sx_hero, y0 + 104.0, 108.0, 20.0, COL_SILVER, Align::Right, false, 0.8);
                self.draw_dot_text(rt, brush, mx + iw - 96.0, y0 + 140.0, "FPS", 5.6, 2.0, Some(0), acc);
                self.draw_dot_bar(rt, brush, mx, y0 + 216.0, m.fps / 240.0, 4, 32, acc);
                self.draw_label(rt, brush, mono, "0", mx, y0 + 270.0, 60.0, 20.0, COL_DIM, Align::Left, false, 0.8);
                self.draw_label(rt, brush, mono, "120", mx, y0 + 270.0, iw, 20.0, COL_DIM, Align::Center, false, 0.8);
                self.draw_label(rt, brush, mono, "240 FPS", mx, y0 + 270.0, iw, 20.0, COL_DIM, Align::Right, false, 0.8);
            } else {
                self.draw_label(rt, brush, mono, "POWER // IDLE", mx, y0 + 26.0, 180.0, 22.0, COL_MUTED, Align::Left, false, 1.0);
                self.draw_label(rt, brush, mono, "PACKAGE DRAW", mx, y0 + 26.0, iw, 22.0, COL_DIM, Align::Right, false, 1.0);
                let num = format!("{:.0}", m.total_power());
                self.draw_dot_text(rt, brush, mx, y0 + 74.0, &num, 15.5, 5.2, None, acc);
                let cw = format!("{}W", m.reading(CPU_POWER_W, m.cpu_power_w.round()));
                let gw = format!("{}W", m.reading(GPU_POWER_W, m.gpu_power_w.round()));
                self.draw_label(rt, brush, mono, "CPU", sx_hero, y0 + 78.0, 48.0, 20.0, COL_MUTED, Align::Left, false, 0.8);
                self.draw_label(rt, brush, mono, &cw, sx_hero, y0 + 78.0, 108.0, 20.0, COL_WHITE, Align::Right, false, 0.8);
                self.draw_label(rt, brush, mono, "GPU", sx_hero, y0 + 104.0, 48.0, 20.0, COL_MUTED, Align::Left, false, 0.8);
                self.draw_label(rt, brush, mono, &gw, sx_hero, y0 + 104.0, 108.0, 20.0, COL_SILVER, Align::Right, false, 0.8);
                self.draw_dot_text(rt, brush, mx + iw - 40.0, y0 + 127.0, "W", 7.5, 2.6, Some(0), acc);
                self.draw_dot_bar(rt, brush, mx, y0 + 216.0, total / 400.0, 4, 32, acc);
                self.draw_label(rt, brush, mono, "0", mx, y0 + 270.0, 60.0, 20.0, COL_DIM, Align::Left, false, 0.8);
                self.draw_label(rt, brush, mono, "200", mx, y0 + 270.0, iw, 20.0, COL_DIM, Align::Center, false, 0.8);
                self.draw_label(rt, brush, mono, "400 W", mx, y0 + 270.0, iw, 20.0, COL_DIM, Align::Right, false, 0.8);
            }
            self.draw_dotted_rule(rt, brush, mx, y0 + 324.0, iw);
        }

        // CPU / GPU
        let blocks = [
            (356.0, format!("CPU // {}", snap.cpu_short), format!("{:.2} GHZ  {}W", m.reading(CPU_CLOCK_MHZ, m.cpu_clock_mhz / 1000.0), m.reading(CPU_POWER_W, m.cpu_power_w.round())),
                m.cpu_temp, CPU_TEMP, snap.cpu_alert_c,
                ("LOAD", format!("{}%", m.reading(CPU_USAGE, m.cpu_usage.round()))),
                ("TCTL", if m.valid & CPU_TEMP == 0 { "--".to_string() } else if m.cpu_temp >= snap.cpu_alert_c { "HOT".to_string() } else { "OK".to_string() }),
                &snap.hist_cpu, 72.0, "LOAD EQUALIZER // 32-SAMPLE MATRIX"),
            (836.0, format!("GPU // {}", snap.gpu_short), format!("{} MHZ  {}W", m.reading(GPU_CLOCK_MHZ, m.gpu_clock_mhz.round()), m.reading(GPU_POWER_W, m.gpu_power_w.round())),
                m.gpu_temp, GPU_TEMP, snap.gpu_alert_c,
                ("LOAD", format!("{}%", m.reading(GPU_USAGE, m.gpu_usage.round()))),
                ("VRAM", format!("{:.1}G", m.reading(VRAM_USED_GB, m.vram_used_gb))),
                &snap.hist_gpu, 80.0, "GPU ENGINE // 32-SAMPLE MATRIX"),
        ];
        for (b, title, meta, temp, tmask, alert, (k1, v1), (k2, v2), hist, red_above, caption) in blocks.iter() {
            let by = y0 + *b;
            if band_intersects(clip, by - 4.0, by + 150.0) {
                self.draw_label(rt, brush, mono, title, mx, by, 220.0, 22.0, COL_MUTED, Align::Left, false, 1.0);
                self.draw_label(rt, brush, mono, meta, mx, by, iw, 22.0, COL_SILVER, Align::Right, false, 1.0);
                let alarm = *temp >= *alert;
                let s = format!("{}°C", m.reading(*tmask, temp.round()));
                let a = if alarm { Some(0) } else { s.chars().position(|c| c == '°') };
                self.draw_dot_text(rt, brush, mx, by + 44.0, &s, 8.5, 3.2, a, if alarm { COL_RED } else { acc });
                let sx = mx + iw - 126.0;
                self.draw_label(rt, brush, mono, k1, sx, by + 56.0, 62.0, 22.0, COL_MUTED, Align::Left, false, 1.0);
                self.draw_label(rt, brush, mono, v1, sx, by + 56.0, 126.0, 22.0, COL_WHITE, Align::Right, false, 0.8);
                self.draw_label(rt, brush, mono, k2, sx, by + 86.0, 62.0, 22.0, COL_MUTED, Align::Left, false, 1.0);
                self.draw_label(rt, brush, mono, v2, sx, by + 86.0, 126.0, 22.0, if alarm && *k2 == "TCTL" { COL_RED } else { COL_SILVER }, Align::Right, false, 0.8);
            }
            if band_intersects(clip, by + 152.0, by + 388.0) {
                self.draw_dot_hist(rt, brush, mx, by + 158.0, &hist[..], *red_above, acc);
            }
            if band_intersects(clip, by + 390.0, by + 456.0) {
                self.draw_label(rt, brush, mono, caption, mx, by + 398.0, iw, 22.0, COL_DIM, Align::Left, false, 0.6);
                self.draw_dotted_rule(rt, brush, mx, by + 448.0, iw);
            }
        }

        // Memory
        if band_intersects(clip, y0 + 1312.0, y0 + 1622.0) {
            let ram_f = if m.ram_total_gb > 0.1 { m.ram_used_gb / m.ram_total_gb } else { 0.0 };
            let vram_f = if m.vram_total_gb > 0.1 { m.vram_used_gb / m.vram_total_gb } else { 0.0 };
            let mem = [
                (1320.0, format!("RAM // {:.1} / {:.0} GB", m.reading(RAM_USED_GB, m.ram_used_gb), m.reading(RAM_TOTAL_GB, m.ram_total_gb)), ram_f, RAM_USED_GB | RAM_TOTAL_GB, 32usize),
                (1464.0, format!("VRAM // {:.1} / {:.0} GB", m.reading(VRAM_USED_GB, m.vram_used_gb), m.reading(VRAM_TOTAL_GB, m.vram_total_gb)), vram_f, VRAM_USED_GB | VRAM_TOTAL_GB, 30usize),
            ];
            for (b, label, f, mask, red_from) in mem.iter() {
                let by = y0 + *b;
                self.draw_label(rt, brush, mono, label, mx, by, 300.0, 22.0, COL_MUTED, Align::Left, false, 1.0);
                self.draw_text(rt, brush, &self.fonts.f16_semi, &format!("{}%", m.reading(*mask, (f * 100.0).round())), mx, by - 2.0, iw, 24.0, COL_WHITE, Align::Right, false);
                self.draw_dot_bar(rt, brush, mx, by + 42.0, *f, 3, *red_from, acc);
            }
            self.draw_dotted_rule(rt, brush, mx, y0 + 1616.0, iw);
        }

        // Dot-matrix CPU / GPU power split strip
        if band_intersects(clip, y0 + 1618.0, y0 + CONTENT_H) {
            let cf = if total > 0.5 { (m.cpu_power_w / total).clamp(0.0, 1.0) } else { 0.5 };
            let cpu_dots = (cf * 38.0).round() as usize;
            for col_i in 0..38 {
                let c = if col_i < cpu_dots { COL_WHITE } else { acc };
                self.fill_circle(rt, brush, mx + 5.0 + col_i as f32 * 10.0, y0 + 1662.0, 3.2, c);
            }
            self.draw_label(rt, brush, mono, "TOTAL POWER // PACKAGE", mx, y0 + 1702.0, 260.0, 22.0, COL_MUTED, Align::Left, false, 1.0);
            let psub = format!("CPU {}W  /  GPU {}W", m.reading(CPU_POWER_W, m.cpu_power_w.round()), m.reading(GPU_POWER_W, m.gpu_power_w.round()));
            self.draw_label(rt, brush, mono, &psub, mx, y0 + 1736.0, 260.0, 22.0, COL_DIM, Align::Left, false, 1.0);
            self.draw_value(rt, brush, &self.fonts.f44, &format!("{:.0}", m.total_power()), &self.fonts.f20, "W", mx + iw, y0 + 1694.0, COL_WHITE, COL_MUTED, 4.0, false, true);
        }
    }

    fn draw_dotted_rule(&self, rt: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, x: f32, y: f32, w: f32) {
        let mut dx = x + 1.5;
        while dx < x + w {
            self.fill_circle(rt, brush, dx, y + 0.5, 1.2, COL_RULE);
            dx += 8.0;
        }
    }

    // ==================== PAGE 3: AVIONICS HUD ====================

    fn draw_avionics(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        use crate::metrics::*;
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let y0 = HEADER_H;
        let spine_w = 84.0;
        let rx = 112.0;
        let rw = LOGICAL_W - rx - 26.0; // 302
        let has_fps = m.fps > 1.0;
        let total = m.cpu_power_w + m.gpu_power_w;
        let cpu_alarm = m.cpu_temp >= snap.cpu_alert_c;
        let gpu_alarm = m.gpu_temp >= snap.gpu_alert_c;
        let cpu_hot = cpu_alarm || m.cpu_usage >= 85.0;
        let gpu_hot = gpu_alarm || m.gpu_usage >= 75.0;
        let ram_p = if m.ram_total_gb > 0.1 { (m.ram_used_gb / m.ram_total_gb) * 100.0 } else { 0.0 };
        let vram_p = if m.vram_total_gb > 0.1 { (m.vram_used_gb / m.vram_total_gb) * 100.0 } else { 0.0 };

        // Left vertical telemetry spine
        self.fill_rect(rt, brush, 0.0, y0, spine_w, CONTENT_H, COL_SPINE_BG);
        self.draw_line(rt, brush, spine_w, y0, spine_w, y0 + CONTENT_H, COL_BORDER_HI, 1.0);

        let mut y = 24.0;
        while y < CONTENT_H - 24.0 {
            let idx = (y - 24.0).round() as i32;
            let major = idx % 80 == 0;
            let mid = idx % 40 == 0;
            let len = if major { 28.0 } else if mid { 16.0 } else { 8.0 };
            self.draw_line(rt, brush, spine_w - len, y0 + y, spine_w, y0 + y, if major { COL_MUTED } else { COL_TICK_MINOR }, if major { 2.0 } else { 1.0 });
            if idx % 160 == 0 {
                let s = format!("{:03}", idx / 8);
                self.draw_text(rt, brush, &self.fonts.f13_mono, &s, 12.0, y0 + y - 9.0, 42.0, 18.0, COL_MUTED, Align::Left, false);
            }
            y += 16.0;
        }

        // Active telemetry zone on the spine, with a soft glow
        let (ry1, ry2) = if m.gpu_usage >= m.cpu_usage {
            (996.0, 996.0 + 64.0 + (m.gpu_usage.clamp(0.0, 100.0) / 100.0) * 336.0)
        } else {
            (460.0, 460.0 + 64.0 + (m.cpu_usage.clamp(0.0, 100.0) / 100.0) * 336.0)
        };
        self.fill_rect(rt, brush, spine_w - 14.0, y0 + ry1, 14.0, ry2 - ry1, with_alpha(acc, 0.08));
        self.fill_rect(rt, brush, spine_w - 4.0, y0 + ry1, 4.0, ry2 - ry1, acc);

        // 4 callout nodes & leader lines
        let node_ys = [84.0, 478.0, 1014.0, 1544.0];
        let node_alarm = [false, cpu_alarm, gpu_alarm, false];
        let node_hot = [has_fps, cpu_hot, gpu_hot, ram_p >= 85.0 || vram_p >= 85.0];
        for i in 0..4 {
            let ny = y0 + node_ys[i];
            let alarm = node_alarm[i];
            let hot = node_hot[i];
            let hi = if alarm { COL_RED } else { acc };
            let c = if hot { hi } else { COL_MUTED };
            self.draw_line(rt, brush, spine_w, ny, rx - 8.0, ny, with_alpha(c, if hot { 0.9 } else { 0.6 }), 1.0);
            if hot {
                self.fill_circle(rt, brush, spine_w, ny, 9.0, with_alpha(hi, 0.2));
            }
            self.fill_circle(rt, brush, spine_w, ny, 4.5, if hot { hi } else { COL_WHITE });
        }

        // Node 01
        self.draw_label(rt, brush, &self.fonts.lbl14, "01", rx, y0 + 74.0, 30.0, 20.0, acc, Align::Left, false, 1.0);
        if has_fps {
            self.eyebrow(rt, brush, "FRAME RATE", rx + 32.0, y0 + 74.0, 220.0, COL_MUTED, Align::Left);
            self.draw_value(rt, brush, &self.fonts.f96, &format!("{}", m.reading(FPS, m.fps.round())), &self.fonts.f20, "FPS", rx - 4.0, y0 + 96.0, COL_WHITE, acc, 8.0, false, false);
            let low = if m.fps_1p_low > 1.0 { format!("{}", m.reading(FPS_1P_LOW, m.fps_1p_low.round())) } else { "--".to_string() };
            let ft = format!("{:.1}", m.reading(FPS, 1000.0 / m.fps.max(1.0)));
            self.stat(rt, brush, rx, y0 + 240.0, "1% LOW", &low, "FPS", COL_WHITE);
            self.stat(rt, brush, rx + 158.0, y0 + 240.0, "FRAME TIME", &ft, "MS", COL_WHITE);
            self.fill_rect(rt, brush, rx + 140.0, y0 + 244.0, 1.0, 50.0, COL_RULE_DIM);
            self.capsule_bar(rt, brush, rx, y0 + 326.0, rw, 5.0, (m.fps / 240.0) * 100.0, acc);
        } else {
            self.eyebrow(rt, brush, "SYSTEM POWER", rx + 32.0, y0 + 74.0, 220.0, COL_MUTED, Align::Left);
            self.draw_value(rt, brush, &self.fonts.f96, &format!("{:.0}", m.total_power()), &self.fonts.f20, "W", rx - 4.0, y0 + 96.0, COL_WHITE, acc, 8.0, false, false);
            let c = format!("{}", m.reading(CPU_POWER_W, m.cpu_power_w.round()));
            let g = format!("{}", m.reading(GPU_POWER_W, m.gpu_power_w.round()));
            self.stat(rt, brush, rx, y0 + 240.0, "CPU PKG", &c, "W", COL_WHITE);
            self.stat(rt, brush, rx + 158.0, y0 + 240.0, "GPU BOARD", &g, "W", COL_WHITE);
            self.fill_rect(rt, brush, rx + 140.0, y0 + 244.0, 1.0, 50.0, COL_RULE_DIM);
            self.capsule_bar(rt, brush, rx, y0 + 326.0, rw, 5.0, (total / 400.0) * 100.0, COL_WHITE);
        }
        self.draw_dotted_rule(rt, brush, rx, y0 + 404.0, rw);

        // Node 02 CPU / Node 03 GPU
        let nodes = [
            (468.0, "02", snap.cpu_full.as_ref(), m.cpu_temp, CPU_TEMP, snap.cpu_alert_c,
                format!("{:.2} GHz", m.reading(CPU_CLOCK_MHZ, m.cpu_clock_mhz / 1000.0)),
                format!("{} W", m.reading(CPU_POWER_W, m.cpu_power_w.round())),
                m.cpu_usage, CPU_USAGE, "TCTL", cpu_hot, &snap.hist_cpu, COL_WHITE),
            (1004.0, "03", snap.gpu_full.as_ref(), m.gpu_temp, GPU_TEMP, snap.gpu_alert_c,
                format!("{} MHz", m.reading(GPU_CLOCK_MHZ, m.gpu_clock_mhz.round())),
                format!("{} W", m.reading(GPU_POWER_W, m.gpu_power_w.round())),
                m.gpu_usage, GPU_USAGE, "EDGE", gpu_hot, &snap.hist_gpu, acc),
        ];
        for (b, idx, name, temp, tmask, alert, clk, pwr, usage, umask, sensor, hot, hist, line_col) in nodes.iter() {
            let by = y0 + *b;
            self.draw_label(rt, brush, &self.fonts.lbl14, idx, rx, by, 30.0, 20.0, acc, Align::Left, false, 1.0);
            self.eyebrow(rt, brush, name, rx + 32.0, by, rw - 32.0, COL_MUTED, Align::Left);
            let alarm = *temp >= *alert;
            self.draw_value(rt, brush, &self.fonts.f96, &format!("{}", m.reading(*tmask, temp.round())), &self.fonts.f24, "°C", rx - 4.0, by + 20.0, if alarm { COL_RED } else { COL_WHITE }, COL_MUTED, 4.0, true, false);
            let state = if m.valid & *tmask == 0 { "--" } else if alarm { "HOT" } else { "OK" };
            let kx = rx + rw - 130.0;
            let state_col = if alarm { COL_RED } else if *hot { acc } else { COL_WHITE };
            self.kv_row(rt, brush, kx, by + 56.0, 130.0, "LOAD", &format!("{}%", m.reading(*umask, usage.round())), state_col);
            self.kv_row(rt, brush, kx, by + 92.0, 130.0, sensor, state, if alarm { COL_RED } else { COL_SILVER });
            self.draw_text(rt, brush, &self.fonts.f16, clk, rx, by + 168.0, rw, 24.0, COL_SILVER, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f16, pwr, rx, by + 168.0, rw, 24.0, COL_SILVER, Align::Right, false);
            self.capsule_bar(rt, brush, rx, by + 206.0, rw, 5.0, *usage, state_col);
            self.draw_scope(rt, brush, rx, by + 236.0, rw, 182.0, &hist[..], *line_col);
            self.draw_dotted_rule(rt, brush, rx, by + 468.0, rw);
        }

        // Node 04 Memory & Power
        self.draw_label(rt, brush, &self.fonts.lbl14, "04", rx, y0 + 1534.0, 30.0, 20.0, acc, Align::Left, false, 1.0);
        self.eyebrow(rt, brush, "MEMORY & POWER", rx + 32.0, y0 + 1534.0, 240.0, COL_MUTED, Align::Left);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("RAM   {:.1}/{:.0}G", m.reading(RAM_USED_GB, m.ram_used_gb), m.reading(RAM_TOTAL_GB, m.ram_total_gb)), rx, y0 + 1582.0, rw, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, &format!("{}%", m.reading(RAM_USED_GB | RAM_TOTAL_GB, ram_p.round())), rx, y0 + 1582.0, rw, 24.0, COL_WHITE, Align::Right, false);
        self.capsule_bar(rt, brush, rx, y0 + 1616.0, rw, 4.0, ram_p, if ram_p >= 85.0 { acc } else { COL_WHITE });
        self.draw_text(rt, brush, &self.fonts.f16, &format!("VRAM  {:.1}/{:.0}G", m.reading(VRAM_USED_GB, m.vram_used_gb), m.reading(VRAM_TOTAL_GB, m.vram_total_gb)), rx, y0 + 1648.0, rw, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, &format!("{}%", m.reading(VRAM_USED_GB | VRAM_TOTAL_GB, vram_p.round())), rx, y0 + 1648.0, rw, 24.0, COL_WHITE, Align::Right, false);
        self.capsule_bar(rt, brush, rx, y0 + 1682.0, rw, 4.0, vram_p, if vram_p >= 85.0 { acc } else { COL_WHITE });
        self.eyebrow(rt, brush, "TOTAL DRAW", rx, y0 + 1744.0, 150.0, COL_MUTED, Align::Left);
        self.draw_value(rt, brush, &self.fonts.f44, &format!("{:.0}", m.total_power()), &self.fonts.f20, "W", rx + rw, y0 + 1720.0, COL_WHITE, COL_MUTED, 4.0, false, true);
    }

    // ==================== PAGE 4: CONTROL ====================

    /// Tiny pictogram of each watch face for the selector tiles (box 40x30).
    fn face_icon(&self, rt: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, face: usize, x: f32, y: f32, col: D2D1_COLOR_F, acc: D2D1_COLOR_F) {
        match face {
            0 => {
                self.fill_round(rt, brush, x, y + 2.0, 26.0, 9.0, 1.5, col);
                self.fill_round(rt, brush, x, y + 16.0, 40.0, 3.0, 1.5, with_alpha(col, 0.6));
                self.fill_round(rt, brush, x, y + 24.0, 30.0, 3.0, 1.5, with_alpha(col, 0.6));
            }
            1 => {
                for i in 0..9 {
                    let tx = x + i as f32 * 5.0;
                    let th = if i % 4 == 0 { 14.0 } else { 8.0 };
                    self.fill_rect(rt, brush, tx, y + 28.0 - th, 1.5, th, if i >= 7 { acc } else { col });
                }
                self.fill_rect(rt, brush, x + 26.0, y + 4.0, 2.0, 24.0, acc);
            }
            2 => {
                for r in 0..4 {
                    for c in 0..5 {
                        let lit = (r + c) % 3 != 0 && r >= 4 - [1, 3, 2, 4, 3][c];
                        self.fill_circle(rt, brush, x + 4.0 + c as f32 * 8.0, y + 4.0 + r as f32 * 7.5, 2.4, if lit { col } else { with_alpha(col, 0.18) });
                    }
                }
            }
            _ => {
                self.fill_rect(rt, brush, x + 4.0, y, 1.5, 30.0, with_alpha(col, 0.6));
                for (i, &ny) in [5.0f32, 15.0, 25.0].iter().enumerate() {
                    let c = if i == 1 { acc } else { col };
                    self.fill_circle(rt, brush, x + 4.75, y + ny, 2.6, c);
                    self.fill_rect(rt, brush, x + 10.0, y + ny - 0.75, if i == 1 { 30.0 } else { 20.0 }, 1.5, with_alpha(c, 0.8));
                }
            }
        }
    }

    fn draw_control(
        &self,
        rt: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        // NOTE: interactive geometry (slider, presets, face tiles, toggle) must stay in sync
        // with `handle_left_down` in desktop_widget.rs.
        let acc = accent_col(snap);
        let mx = 32.0;
        let iw = LOGICAL_W - mx * 2.0; // 376
        let y0 = HEADER_H;
        let cx0 = 14.0;
        let cw = LOGICAL_W - cx0 * 2.0;

        // 01 BRIGHTNESS
        self.card(rt, brush, cx0, y0 + 16.0, cw, 400.0);
        self.section_head(rt, brush, mx, y0 + 40.0, iw, "01", "BRIGHTNESS", "SYNC PWM", acc);
        let b_str = format!("{}", snap.brightness);
        self.draw_value(rt, brush, &self.fonts.f96, &b_str, &self.fonts.f24, "%", mx - 4.0, y0 + 66.0, COL_WHITE, COL_MUTED, 6.0, false, false);
        let level_tag = match snap.brightness {
            15 => "NIGHT",
            45 => "SOFT",
            75 => "DAY",
            100 => "MAX",
            _ => "CUSTOM",
        };
        self.draw_pill(rt, brush, mx + iw, y0 + 140.0, level_tag, COL_BORDER_HI, COL_SILVER);

        // Slider (hit band cy 204..264)
        let sy = y0 + 230.0;
        let frac = ((snap.brightness as f32 - 15.0) / 85.0).clamp(0.0, 1.0);
        let knob_x = (mx + frac * iw).clamp(mx + 15.0, mx + iw - 15.0);
        self.fill_round(rt, brush, mx, sy, iw, 10.0, 5.0, COL_TRACK);
        self.fill_round(rt, brush, mx, sy, knob_x - mx, 10.0, 5.0, COL_WHITE);
        self.fill_circle(rt, brush, knob_x, sy + 5.0, 19.0, with_alpha(acc, 0.18));
        self.fill_circle(rt, brush, knob_x, sy + 5.0, 15.0, COL_WHITE);
        self.fill_circle(rt, brush, knob_x, sy + 5.0, 5.0, acc);

        // 4 preset tiles (cy 304..388, hit 300..392)
        let presets: [(u8, &str); 4] = [(15, "NIGHT"), (45, "SOFT"), (75, "DAY"), (100, "MAX")];
        for (i, &(pct, name)) in presets.iter().enumerate() {
            let bx = mx + i as f32 * 96.0;
            let by = y0 + 304.0;
            let active = snap.brightness == pct;
            self.fill_round(rt, brush, bx, by, 88.0, 84.0, 16.0, if active { COL_SURFACE_HI } else { COL_BG });
            self.stroke_round(rt, brush, bx, by, 88.0, 84.0, 16.0, if active { acc } else { COL_BORDER }, if active { 1.5 } else { 1.0 });
            self.draw_text(rt, brush, &self.fonts.f20, &format!("{}%", pct), bx, by + 16.0, 88.0, 28.0, if active { COL_WHITE } else { COL_SILVER }, Align::Center, false);
            self.draw_label(rt, brush, &self.fonts.lbl14, name, bx, by + 50.0, 88.0, 22.0, if active { acc } else { COL_DIM }, Align::Center, false, 1.4);
        }

        // 02 WATCHFACE (tiles at cy 516 + row*130, 182x118)
        self.card(rt, brush, cx0, y0 + 440.0, cw, 354.0);
        self.section_head(rt, brush, mx, y0 + 464.0, iw, "02", "WATCHFACE", "AUTO SAVE", acc);
        let faces = [("01", "SWISS", "EDITORIAL"), ("02", "BRAUN", "CALIPER"), ("03", "MATRIX", "DOT MATRIX"), ("04", "AVIONICS", "HUD SPINE")];
        for (i, &(num, name, sub)) in faces.iter().enumerate() {
            let bx = mx + (i % 2) as f32 * 194.0;
            let by = y0 + 516.0 + (i / 2) as f32 * 130.0;
            let active = snap.active_face == i as u8;
            self.fill_round(rt, brush, bx, by, 182.0, 118.0, 18.0, if active { COL_SURFACE_HI } else { COL_BG });
            self.stroke_round(rt, brush, bx, by, 182.0, 118.0, 18.0, if active { acc } else { COL_BORDER }, if active { 1.5 } else { 1.0 });
            self.draw_label(rt, brush, &self.fonts.lbl14, num, bx + 18.0, by + 16.0, 60.0, 20.0, if active { acc } else { COL_MUTED }, Align::Left, false, 1.0);
            self.draw_label(rt, brush, &self.fonts.lbl16, name, bx + 18.0, by + 48.0, 150.0, 24.0, if active { COL_WHITE } else { COL_SILVER }, Align::Left, false, 1.8);
            self.draw_label(rt, brush, &self.fonts.lbl14, sub, bx + 18.0, by + 80.0, 150.0, 20.0, COL_DIM, Align::Left, false, 1.2);
            self.face_icon(rt, brush, i, bx + 124.0, by + 16.0, if active { COL_WHITE } else { COL_MUTED }, if active { acc } else { COL_MUTED });
        }

        // 03 TELEMETRY LINK
        self.card(rt, brush, cx0, y0 + 818.0, cw, 316.0);
        self.section_head(rt, brush, mx, y0 + 842.0, iw, "03", "TELEMETRY LINK", "", acc);
        self.draw_label(rt, brush, &self.fonts.lbl16, "FORCE DEMO MODE", mx, y0 + 906.0, 260.0, 26.0, COL_WHITE, Align::Left, false, 1.4);

        // Toggle (hit x 332..412, cy 890..944)
        let sw_x = mx + iw - 68.0;
        let sw_y = y0 + 900.0;
        self.fill_round(rt, brush, sw_x, sw_y, 68.0, 34.0, 17.0, if snap.demo_mode { acc } else { COL_TRACK });
        let kx = if snap.demo_mode { sw_x + 51.0 } else { sw_x + 17.0 };
        self.fill_circle(rt, brush, kx, sw_y + 17.0, 13.0, COL_WHITE);

        self.draw_hairline(rt, brush, mx, y0 + 962.0, iw, COL_RULE_DIM);

        let (st_txt, st_col) = if snap.demo_mode {
            ("DEMO / SIMULATED", COL_WHITE)
        } else if snap.has_data {
            ("LIVE / DIRECT2D", acc)
        } else {
            ("STARTING...", COL_MUTED)
        };
        let usb_txt = snap.usb_port.as_deref().unwrap_or("DESKTOP ONLY");
        let samples = format!("{}", snap.sample_count);
        let rows = [("STATUS", st_txt, st_col), ("USB LINK", usb_txt, COL_SILVER), ("SAMPLES", samples.as_str(), COL_SILVER)];
        for (i, &(k, v, c)) in rows.iter().enumerate() {
            let ry = y0 + 988.0 + i as f32 * 48.0;
            self.eyebrow(rt, brush, k, mx, ry + 2.0, 140.0, COL_MUTED, Align::Left);
            self.draw_text(rt, brush, &self.fonts.f16, v, mx, ry, iw, 24.0, c, Align::Right, false);
        }

        // 04 SPECIFICATION PLATE
        self.card(rt, brush, cx0, y0 + 1158.0, cw, 424.0);
        self.section_head(rt, brush, mx, y0 + 1184.0, iw, "04", "SPECIFICATION", "", acc);
        let specs = [
            ("ENGINE", "RUST + DIRECT2D"),
            ("CPU SRC", snap.cpu_source.as_ref()),
            ("GPU SRC", snap.gpu_source.as_ref()),
            ("CANVAS", "440 x 1920 LOCKED"),
            ("UI", "MONOLITH SUITE v3.0"),
            ("TIPS", "WHEEL SCALE / R-CLICK"),
        ];
        for (i, &(k, v)) in specs.iter().enumerate() {
            let ry = y0 + 1248.0 + i as f32 * 54.0;
            self.eyebrow(rt, brush, k, mx, ry + 1.0, 110.0, COL_MUTED, Align::Left);
            self.draw_text(rt, brush, &self.fonts.f14, v, mx + 100.0, ry, iw - 100.0, 22.0, COL_SILVER, Align::Right, false);
            if i + 1 < specs.len() {
                self.draw_hairline(rt, brush, mx, ry + 36.0, iw, COL_RULE_DIM);
            }
        }

        self.draw_label(rt, brush, &self.fonts.lbl14, "CASE SUBSCREEN  /  NATIVE DESKTOP", 0.0, y0 + CONTENT_H - 64.0, LOGICAL_W, 24.0, COL_DIM, Align::Center, false, 2.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW,DestroyWindow,WS_POPUP};
    #[test]
    fn paint_all_pages_with_localized_sources() {
        unsafe {
            CoInitializeEx(None,COINIT_APARTMENTTHREADED).ok().unwrap();
            let hwnd=CreateWindowExW(Default::default(),w!("STATIC"),w!(""),WS_POPUP,0,0,216,943,None,None,None,None).unwrap();
            let mut r=MonolithRenderer::new().unwrap();
            let mut snap=RenderSnapshot {
                smooth: crate::metrics::Metrics::demo(1.0), hist_cpu:[50.0;60], hist_gpu:[60.0;60], page:0,
                active_face:0,brightness:70,accent_rgb:0xff2211,light_theme:false,cpu_alert_c:82.0,gpu_alert_c:82.0,
                cpu_short:"CPU".into(),cpu_full:"CPU".into(),gpu_short:"GPU".into(),gpu_full:"GPU".into(),
                demo_mode:false,has_data:true,cpu_source:"PawnIO 需要管理员权限".into(),gpu_source:"显卡设备驱动暂时不可用".into(),
                usb_port:None,sample_count:2
            };
            for light in [false, true] {
                snap.light_theme = light;
                for page in 0..5 {
                    snap.page = page;
                    assert!(r.render(hwnd, 216, 943, &snap, false));
                    assert!(!r.render(hwnd, 216, 943, &snap, false));
                    assert!(r.render(hwnd, 216, 943, &snap, true));
                    assert!(r.rt.is_some());
                }
            }
            drop(r);
            DestroyWindow(hwnd).unwrap();
            CoUninitialize();
        }
    }

    fn preview_snapshot(page: u8, fps: bool) -> RenderSnapshot {
        let mut smooth = crate::metrics::Metrics::demo(1.7);
        if !fps { smooth.fps = 0.0; smooth.fps_1p_low = 0.0; }
        let mut hist_cpu = [0.0f32; 60];
        let mut hist_gpu = [0.0f32; 60];
        for i in 0..60 {
            let t = i as f32 * 0.31;
            hist_cpu[i] = (42.0 + 18.0 * (t * 0.9).sin() + 9.0 * (t * 2.3).sin()).clamp(2.0, 98.0);
            hist_gpu[i] = (74.0 + 14.0 * (t * 0.6).cos() + 6.0 * (t * 1.7).sin()).clamp(2.0, 99.0);
        }
        RenderSnapshot {
            smooth, hist_cpu, hist_gpu, page,
            active_face: page.min(3), brightness: 100, accent_rgb: 0xE52521, light_theme: false, cpu_alert_c: 82.0, gpu_alert_c: 82.0,
            cpu_short: "9850X3D".into(), cpu_full: "RYZEN 7 9850X3D".into(),
            gpu_short: "RX 7800 XT".into(), gpu_full: "RADEON RX 7800 XT".into(),
            demo_mode: false, has_data: true,
            cpu_source: "PAWNIO ZEN5".into(), gpu_source: "AMD ADL2".into(),
            usb_port: Some("COM7".into()), sample_count: 4821,
        }
    }

    /// Design-review harness: renders every page to PNG at native 440x1920 and at the
    /// real desktop widget size. `cargo test export_ui_preview -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn export_ui_preview() {
        use windows::Win32::Graphics::Imaging::*;
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::Graphics::Direct2D::D2D1_RENDER_TARGET_TYPE_DEFAULT;
        let dir = std::env::var("UI_PREVIEW_DIR").unwrap_or_else(|_| "target/ui-preview".into());
        std::fs::create_dir_all(&dir).unwrap();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let r = MonolithRenderer::new().unwrap();
            let cases: [(&str, u8, bool); 7] = [
                ("p0", 0, true), ("p0idle", 0, false), ("p1", 1, true), ("p2", 2, true), ("p2idle", 2, false), ("p3", 3, false), ("p4", 4, true),
            ];
            for (w, h) in [(440u32, 1920u32), (240, 1047)] {
                for (name, page, fps) in cases {
                    let snap = preview_snapshot(page, fps);
                    let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand).unwrap();
                    let props = D2D1_RENDER_TARGET_PROPERTIES {
                        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                        dpiX: 96.0, dpiY: 96.0, ..Default::default()
                    };
                    let rt = r.d2d.CreateWicBitmapRenderTarget(&bmp, &props).unwrap();
                    rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                    let brush = rt.CreateSolidColorBrush(&COL_WHITE, None).unwrap();
                    let s = (w as f32 / LOGICAL_W).min(h as f32 / LOGICAL_H);
                    rt.BeginDraw();
                    rt.SetTransform(&Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: 0.0, M32: 0.0 });
                    r.draw_frame(&rt, &brush, &snap, true, (0.0, LOGICAL_H));
                    rt.EndDraw(None, None).unwrap();

                    let path = format!("{}/{}_{}.png", dir, name, w);
                    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
                    let stream = wic.CreateStream().unwrap();
                    stream.InitializeFromFilename(PCWSTR(wide.as_ptr()), 0x4000_0000).unwrap();
                    let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).unwrap();
                    enc.Initialize(&stream, WICBitmapEncoderNoCache).unwrap();
                    let mut frame = None;
                    enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).unwrap();
                    let frame = frame.unwrap();
                    frame.Initialize(None).unwrap();
                    frame.SetSize(w, h).unwrap();
                    let mut fmt = GUID_WICPixelFormat32bppPBGRA;
                    frame.SetPixelFormat(&mut fmt).unwrap();
                    frame.WriteSource(&bmp, std::ptr::null()).unwrap();
                    frame.Commit().unwrap();
                    enc.Commit().unwrap();
                    println!("wrote {path}");
                }
            }
            // COM objects must be released before the apartment is torn down.
            drop(r);
            drop(wic);
            CoUninitialize();
        }
    }

    #[test]
    fn matrix_dirty_bands_skip_subpixel_jitter_and_equalizers_on_power_tick() {
        let base = preview_snapshot(2, false);
        // 1) Sub-watt float jitter that rounds to the same displayed watt produces zero dirty bands
        let mut jitter = base.clone();
        jitter.smooth.cpu_power_w += 0.18;
        jitter.smooth.gpu_power_w -= 0.14;
        jitter.hist_cpu[59] += 0.3; // stays within same 14-row equalizer bucket
        assert_eq!(dirty_bands(&base, &jitter).len, 0);

        // 2) Real 1W power change on Matrix updates Hero + CPU header + Bottom Power, NOT equalizers
        let mut pwr = base.clone();
        pwr.smooth.cpu_power_w += 2.0;
        let bands = dirty_bands(&base, &pwr);
        assert!(bands.len >= 2);
        for &(a, b) in bands.as_slice() {
            assert!(!band_intersects((a, b), 514.0, 724.0), "CPU equalizer unexpectedly dirtied by power tick: ({a}, {b})");
            assert!(!band_intersects((a, b), 994.0, 1204.0), "GPU equalizer unexpectedly dirtied by power tick: ({a}, {b})");
        }
    }
}
