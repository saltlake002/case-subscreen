use crate::d2d_loader::{create_d2d_factory_single_threaded, create_dwrite_factory_shared};
use crate::widget_state::{
    RenderSnapshot, CONTENT_H, FOOTER_H, HEADER_H, LOGICAL_H, LOGICAL_W,
};
use windows::core::{w, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_EXTRA_LIGHT, DWRITE_FONT_WEIGHT_LIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

const PAGE_TITLES: [&str; 5] = [
    "01 / SWISS",
    "02 / BRAUN",
    "03 / MATRIX",
    "04 / HUD",
    "05 / CONTROL",
];
const TAB_LABELS: [&str; 5] = ["01", "02", "03", "04", "CTL"];

#[inline]
const fn hex_color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

const COL_BG: D2D1_COLOR_F = hex_color(0x040404, 1.0);
const COL_BG_PURE: D2D1_COLOR_F = hex_color(0x000000, 1.0);
const COL_BG_BRAUN: D2D1_COLOR_F = hex_color(0x090909, 1.0);
const COL_BG_HUD: D2D1_COLOR_F = hex_color(0x030304, 1.0);
const COL_SPINE_BG: D2D1_COLOR_F = hex_color(0x08080A, 1.0);
const COL_RULE: D2D1_COLOR_F = hex_color(0x262626, 1.0);
const COL_RULE_DIM: D2D1_COLOR_F = hex_color(0x18181A, 1.0);
const COL_TRACK: D2D1_COLOR_F = hex_color(0x1C1C1E, 1.0);
const COL_DOT_OFF: D2D1_COLOR_F = hex_color(0x151515, 1.0);
const COL_DOT_DIM: D2D1_COLOR_F = hex_color(0x111111, 1.0);
const COL_WHITE: D2D1_COLOR_F = hex_color(0xF5F5F3, 1.0);
const COL_SILVER: D2D1_COLOR_F = hex_color(0xA0A09E, 1.0);
const COL_MUTED: D2D1_COLOR_F = hex_color(0x666666, 1.0);
const COL_DIM: D2D1_COLOR_F = hex_color(0x444444, 1.0);
const COL_TICK_MINOR: D2D1_COLOR_F = hex_color(0x303030, 1.0);
const COL_RED: D2D1_COLOR_F = hex_color(0xE52521, 1.0);

#[inline]
fn accent_col(snap: &RenderSnapshot) -> D2D1_COLOR_F {
    hex_color(snap.accent_rgb, 1.0)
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
    f24: IDWriteTextFormat,
    f20: IDWriteTextFormat,
    f20_bold: IDWriteTextFormat,
    f16: IDWriteTextFormat,
    f16_semi: IDWriteTextFormat,
    f14: IDWriteTextFormat,
    f13_mono: IDWriteTextFormat,
}

// Conservative bands shared by the four gauges. Coordinates are relative to
// the body. Overlap deliberately includes the avionics spine and dot labels.
fn dirty_band(old:&RenderSnapshot,new:&RenderSnapshot)->Option<(f32,f32)> {
    let mut top=CONTENT_H;
    let mut bottom=0.0f32;
    let mut include=|a:f32,b:f32| { top=top.min(a); bottom=bottom.max(b); };
    if new.page==4 {
        if old.active_face!=new.active_face { include(410.0,780.0); }
        if old.usb_port!=new.usb_port || old.sample_count!=new.sample_count { include(990.0,1090.0); }
        if old.cpu_source!=new.cpu_source || old.gpu_source!=new.gpu_source {include(1200.0,1500.0);}
    } else {
        use crate::metrics::*;
        let (a,b)=(old.smooth.fields(),new.smooth.fields());
        let mut changes=old.smooth.valid ^ new.smooth.valid;
        for i in 0..a.len() { if a[i]!=b[i] {changes|=1<<i;} }
        if changes & (FPS|FPS_1P_LOW)!=0 {include(0.0,360.0);}
        if changes & (CPU_POWER_W|GPU_POWER_W)!=0 {include(0.0,CONTENT_H);}
        if changes & (CPU_USAGE|CPU_TEMP|CPU_CLOCK_MHZ)!=0 || old.hist_cpu!=new.hist_cpu ||
            old.cpu_alert_c!=new.cpu_alert_c || old.cpu_full!=new.cpu_full || old.cpu_short!=new.cpu_short {include(250.0,870.0);}
        if changes & (GPU_USAGE|GPU_TEMP|GPU_CLOCK_MHZ)!=0 || old.hist_gpu!=new.hist_gpu ||
            old.gpu_alert_c!=new.gpu_alert_c || old.gpu_full!=new.gpu_full || old.gpu_short!=new.gpu_short {include(710.0,1390.0);}
        if new.page==3 && changes & (CPU_USAGE|GPU_USAGE)!=0 {include(445.0,1350.0);}
        if changes & (VRAM_USED_GB|VRAM_TOTAL_GB|RAM_USED_GB|RAM_TOTAL_GB)!=0 {include(if new.page==2 {750.0} else {1180.0},CONTENT_H);}
    }
    (bottom>top).then_some((HEADER_H+top,HEADER_H+bottom))
}

pub struct MonolithRenderer {
    previous:Option<RenderSnapshot>,
    text_buffer: std::cell::RefCell<crate::d2d_loader::TextBuffer>,
    d2d: ID2D1Factory,
    #[allow(dead_code)]
    dw: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    fonts: Fonts,
    chrome: Option<(u8, u8, u32, bool, bool, u32, u32)>,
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
                f144: make_fmt(&dw, w!("Segoe UI"), DWRITE_FONT_WEIGHT_EXTRA_LIGHT, 138.0)?,
                f96: make_fmt(&dw, w!("Segoe UI"), DWRITE_FONT_WEIGHT_EXTRA_LIGHT, 94.0)?,
                f44: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_LIGHT, 42.0)?,
                f24: make_fmt(&dw, w!("Segoe UI"), DWRITE_FONT_WEIGHT_LIGHT, 24.0)?,
                f20: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_NORMAL, 20.0)?,
                f20_bold: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 20.0)?,
                f16: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_NORMAL, 16.0)?,
                f16_semi: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_MEDIUM, 16.0)?,
                f14: make_fmt(&dw, w!("Bahnschrift"), DWRITE_FONT_WEIGHT_NORMAL, 14.0)?,
                f13_mono: make_fmt(&dw, w!("Consolas"), DWRITE_FONT_WEIGHT_NORMAL, 13.0)?,
            };

        Ok(Self {
            text_buffer: Default::default(),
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

    pub fn render(&mut self, hwnd: HWND, w: u32, h: u32, snap: &RenderSnapshot) -> bool {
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


            let bg = match snap.page {
                1 => COL_BG_BRAUN,
                2 => COL_BG_PURE,
                3 => COL_BG_HUD,
                _ => COL_BG,
            };
            let key = (snap.page, snap.brightness, snap.accent_rgb, snap.demo_mode, snap.has_data, w, h);
            let whole = self.chrome != Some(key);
            let band = if whole {Some((0.0,LOGICAL_H))} else {
                self.previous.as_ref().and_then(|old|dirty_band(old,snap))
            };
            let Some((top,bottom))=band else {return false};
            rt.BeginDraw();
            rt.SetTransform(&xform);
            if !whole {
                rt.PushAxisAlignedClip(&D2D_RECT_F {left:0.0, top, right:LOGICAL_W, bottom},
                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED);
            }
            rt.Clear(Some(&bg));

            // Page body in logical y = HEADER_H .. HEADER_H + CONTENT_H
            match snap.page {
                0 => self.draw_swiss(&rt, &brush, snap),
                1 => self.draw_braun(&rt, &brush, snap),
                2 => self.draw_matrix(&rt, &brush, snap),
                3 => self.draw_avionics(&rt, &brush, snap),
                _ => self.draw_control(&rt, &brush, snap),
            }

            // Shared Top Header & Bottom 5-Tab Bar
            if whole { self.draw_header(&rt, &brush, snap); self.draw_footer(&rt, &brush, snap); }

            // Subtle hardware dimming overlay when brightness < 100%
            if snap.brightness < 100 {
                let dim_alpha = ((100 - snap.brightness) as f32 / 100.0) * 0.72;
                let dim_col = D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: dim_alpha,
                };
                self.fill_rect(&rt, &brush, 0.0, 0.0, LOGICAL_W, LOGICAL_H, dim_col);
            }

            // Subtle machined titanium 1px hairline border around the entire strip
            self.stroke_rect(
                &rt,
                &brush,
                0.5,
                0.5,
                LOGICAL_W - 1.0,
                LOGICAL_H - 1.0,
                hex_color(0x28282C, 1.0),
                1.0,
            );

            if !whole { rt.PopAxisAlignedClip(); }
            self.previous=Some(snap.clone());
            self.chrome = Some(key);
            if rt.EndDraw(None, None).is_err() {
                self.discard_target();
                return false;
            }
        }
        true
    }

    // ==================== Primitive Drawing Helpers ====================

    fn fill_rect(
        &self,
        rt: &ID2D1HwndRenderTarget,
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
        unsafe {
            brush.SetColor(&col);
            let r = D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            rt.FillRectangle(&r, brush);
        }
    }

    fn stroke_rect(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2D1_COLOR_F,
        stroke_w: f32,
    ) {
        unsafe {
            brush.SetColor(&col);
            let r = D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            rt.DrawRectangle(&r, brush, stroke_w, None);
        }
    }

    fn draw_line(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        col: D2D1_COLOR_F,
        width: f32,
    ) {
        unsafe {
            brush.SetColor(&col);
            rt.DrawLine(
                D2D_POINT_2F { x: x1, y: y1 },
                D2D_POINT_2F { x: x2, y: y2 },
                brush,
                width,
                None,
            );
        }
    }

    fn fill_circle(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        r: f32,
        col: D2D1_COLOR_F,
    ) {
        unsafe {
            brush.SetColor(&col);
            let el = D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            };
            rt.FillEllipse(&el, brush);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &self,
        rt: &ID2D1HwndRenderTarget,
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
            brush.SetColor(&col);
            let rect = D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            rt.DrawText(
                wide,
                fmt,
                &rect,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn draw_hairline(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        col: D2D1_COLOR_F,
    ) {
        self.fill_rect(rt, brush, x, y, w, 1.0, col);
    }

    fn draw_rule_bar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        pct: f32,
        col: D2D1_COLOR_F,
    ) {
        self.fill_rect(rt, brush, x, y + 2.0, w, 1.0, COL_RULE);
        let fw = (pct.clamp(0.0, 100.0) / 100.0) * w;
        if fw > 0.5 {
            self.fill_rect(rt, brush, x, y, fw.max(2.0), 3.0, col);
        }
    }

    fn draw_thin_bar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        pct: f32,
        col: D2D1_COLOR_F,
    ) {
        self.fill_rect(rt, brush, x, y, w, 2.0, COL_TRACK);
        let fw = (pct.clamp(0.0, 100.0) / 100.0) * w;
        if fw > 0.5 {
            self.fill_rect(rt, brush, x, y, fw.max(2.0), 2.0, col);
        }
    }

    fn draw_scope(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        data: &[f32],
        col: D2D1_COLOR_F,
    ) {
        // Subtle mid grid hairline
        self.draw_hairline(rt, brush, x, y + h * 0.5, w, COL_RULE_DIM);
        if data.len() < 2 {
            return;
        }
        unsafe {
            let Ok(geo) = self.d2d.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geo.Open() else {
                return;
            };
            let n = (data.len() - 1) as f32;
            let mut last_pt = D2D_POINT_2F { x, y: y + h - 4.0 };
            for (i, &val) in data.iter().enumerate() {
                let px = x + 2.0 + ((i as f32) / n) * (w - 4.0);
                let py = y + h - 4.0 - (val.clamp(0.0, 100.0) / 100.0) * (h - 8.0);
                let pt = D2D_POINT_2F { x: px, y: py };
                if i == 0 {
                    sink.BeginFigure(pt, D2D1_FIGURE_BEGIN_HOLLOW);
                } else {
                    sink.AddLine(pt);
                }
                last_pt = pt;
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            brush.SetColor(&col);
            rt.DrawGeometry(&geo, brush, 2.0, None);
            self.fill_circle(rt, brush, last_pt.x, last_pt.y, 3.0, col);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_ruler(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        frac: f32,
        hot_from: f32,
        accent: D2D1_COLOR_F,
    ) {
        let ticks = 40;
        for i in 0..=ticks {
            let f = i as f32 / ticks as f32;
            let tx = x + 2.0 + f * (w - 4.0);
            let major = i % 10 == 0;
            let mid = i % 5 == 0;
            let th = if major { 28.0 } else if mid { 19.0 } else { 11.0 };
            let col = if f >= hot_from {
                accent
            } else if major {
                COL_WHITE
            } else if mid {
                COL_MUTED
            } else {
                COL_TICK_MINOR
            };
            self.draw_line(
                rt,
                brush,
                tx,
                y + h - th,
                tx,
                y + h,
                col,
                if major { 2.0 } else { 1.1 },
            );
        }

        // Sliding accent inverted triangle pointer + vertical needle
        let cx = x + 2.0 + frac.clamp(0.0, 1.0) * (w - 4.0);
        unsafe {
            if let Ok(geo) = self.d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(D2D_POINT_2F { x: cx - 7.0, y }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(D2D_POINT_2F { x: cx + 7.0, y });
                    sink.AddLine(D2D_POINT_2F { x: cx, y: y + 12.0 });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    brush.SetColor(&accent);
                    rt.FillGeometry(&geo, brush, None);
                }
            }
        }
        self.draw_line(rt, brush, cx, y + 12.0, cx, y + h, accent, 2.0);
    }

    // ==================== Shared Header & Footer ====================

    fn draw_header(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        self.fill_rect(rt, brush, 0.0, 0.0, LOGICAL_W, HEADER_H, COL_BG);
        self.draw_hairline(rt, brush, 0.0, HEADER_H - 1.0, LOGICAL_W, COL_RULE);

        let acc = accent_col(snap);
        let (dot_col, mode_txt, mode_col) = if snap.demo_mode {
            (COL_WHITE, "DEMO", COL_SILVER)
        } else if snap.has_data {
            (acc, "LIVE", COL_WHITE)
        } else {
            (COL_DIM, "WAIT", COL_MUTED)
        };

        self.fill_circle(rt, brush, 33.0, HEADER_H * 0.5, 5.0, dot_col);
        self.draw_text(
            rt,
            brush,
            &self.fonts.f14,
            mode_txt,
            46.0,
            0.0,
            90.0,
            HEADER_H,
            mode_col,
            Align::Left,
            true,
        );
        self.draw_text(
            rt,
            brush,
            &self.fonts.f16_semi,
            PAGE_TITLES[snap.page.min(4) as usize],
            110.0,
            0.0,
            220.0,
            HEADER_H,
            COL_WHITE,
            Align::Center,
            true,
        );
        let bl = format!("BL {}%", snap.brightness);
        self.draw_text(
            rt,
            brush,
            &self.fonts.f14,
            &bl,
            310.0,
            0.0,
            102.0,
            HEADER_H,
            COL_MUTED,
            Align::Right,
            true,
        );
    }

    fn draw_footer(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        let fy = LOGICAL_H - FOOTER_H;
        self.fill_rect(rt, brush, 0.0, fy, LOGICAL_W, FOOTER_H, COL_BG);
        self.draw_hairline(rt, brush, 0.0, fy, LOGICAL_W, COL_RULE);

        let tab_w = LOGICAL_W / 5.0;
        for (i, label) in TAB_LABELS.iter().enumerate() {
            let active = i as u8 == snap.page;
            let tx = i as f32 * tab_w;
            self.draw_text(
                rt,
                brush,
                &self.fonts.f16_semi,
                label,
                tx,
                fy,
                tab_w,
                FOOTER_H - 12.0,
                if active { COL_WHITE } else { COL_MUTED },
                Align::Center,
                true,
            );
            if active {
                self.fill_rect(
                    rt,
                    brush,
                    tx + (tab_w - 32.0) * 0.5,
                    LOGICAL_H - 13.0,
                    32.0,
                    3.0,
                    accent_col(snap),
                );
            }
        }
    }

    // ==================== PAGE 0: 01 / SWISS ====================

    fn draw_swiss(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let mx = 32.0;
        let iw = LOGICAL_W - mx * 2.0; // 376
        let y0 = HEADER_H;

        let has_fps = m.fps > 1.0;
        let total_w = (m.cpu_power_w + m.gpu_power_w).round() as i32;

        // HERO
        if has_fps {
            self.draw_text(rt, brush, &self.fonts.f14, "FRAME RATE", mx, y0 + 32.0, 200.0, 22.0, COL_MUTED, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, "ETW", mx, y0 + 32.0, iw, 22.0, COL_DIM, Align::Right, false);
            let v = format!("{}", m.reading(crate::metrics::FPS,m.fps.round()));
            self.draw_text(rt, brush, &self.fonts.f144, &v, mx - 6.0, y0 + 48.0, 380.0, 165.0, COL_WHITE, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f20_bold, "FPS", mx, y0 + 224.0, 120.0, 28.0, acc, Align::Left, false);
            let sub = if m.fps_1p_low > 1.0 {
                format!("1% LOW  {}", m.reading(crate::metrics::FPS_1P_LOW,m.fps_1p_low.round()))
            } else {
                "1% LOW  --".to_string()
            };
            self.draw_text(rt, brush, &self.fonts.f20, &sub, mx, y0 + 224.0, iw, 28.0, COL_SILVER, Align::Right, false);
            self.draw_rule_bar(rt, brush, mx, y0 + 286.0, iw, (m.fps / 240.0) * 100.0, acc);
            self.draw_text(rt, brush, &self.fonts.f14, "0", mx, y0 + 302.0, 60.0, 20.0, COL_DIM, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, "120", mx, y0 + 302.0, iw, 20.0, COL_DIM, Align::Center, false);
            self.draw_text(rt, brush, &self.fonts.f14, "240", mx, y0 + 302.0, iw, 20.0, COL_DIM, Align::Right, false);
        } else {
            self.draw_text(rt, brush, &self.fonts.f14, "SYSTEM POWER", mx, y0 + 32.0, 220.0, 22.0, COL_MUTED, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, "IDLE", mx, y0 + 32.0, iw, 22.0, COL_DIM, Align::Right, false);
            let v = format!("{:.0}", m.total_power());
            self.draw_text(rt, brush, &self.fonts.f144, &v, mx - 6.0, y0 + 48.0, 380.0, 165.0, COL_WHITE, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f20_bold, "WATTS", mx, y0 + 224.0, 120.0, 28.0, COL_WHITE, Align::Left, false);
            let sub = format!("CPU {}W  GPU {}W", m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round()), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round()));
            self.draw_text(rt, brush, &self.fonts.f20, &sub, mx, y0 + 224.0, iw, 28.0, COL_SILVER, Align::Right, false);
            self.draw_rule_bar(rt, brush, mx, y0 + 286.0, iw, (total_w as f32 / 400.0) * 100.0, COL_WHITE);
            self.draw_text(rt, brush, &self.fonts.f14, "0", mx, y0 + 302.0, 60.0, 20.0, COL_DIM, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, "200", mx, y0 + 302.0, iw, 20.0, COL_DIM, Align::Center, false);
            self.draw_text(rt, brush, &self.fonts.f14, "400W", mx, y0 + 302.0, iw, 20.0, COL_DIM, Align::Right, false);
        }
        self.draw_hairline(rt, brush, mx, y0 + 356.0, iw, COL_RULE);

        // 01 CPU
        let cpu_t = m.cpu_temp.round() as i32;
        let cpu_u = m.cpu_usage.round() as i32;
        let cpu_hot = m.cpu_temp >= snap.cpu_alert_c || m.cpu_usage >= 88.0;
        self.draw_text(rt, brush, &self.fonts.f14, "01", mx, y0 + 388.0, 34.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, "CPU", mx + 34.0, y0 + 386.0, 120.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &snap.cpu_short, mx, y0 + 388.0, iw, 22.0, COL_DIM, Align::Right, false);

        let ct_str = format!("{}", m.reading(crate::metrics::CPU_TEMP,cpu_t as f32));
        self.draw_text(rt, brush, &self.fonts.f96, &ct_str, mx - 4.0, y0 + 428.0, 180.0, 120.0, if m.cpu_temp >= snap.cpu_alert_c { COL_RED } else { COL_WHITE }, Align::Left, false);
        let deg_x = mx + if cpu_t >= 100 { 150.0 } else if cpu_t >= 10 { 104.0 } else { 58.0 };
        self.draw_text(rt, brush, &self.fonts.f24, "°C", deg_x, y0 + 448.0, 44.0, 32.0, COL_MUTED, Align::Left, false);

        self.draw_text(rt, brush, &self.fonts.f20, &format!("LOAD  {}%", m.reading(crate::metrics::CPU_USAGE,cpu_u as f32)), mx, y0 + 444.0, iw, 28.0, COL_WHITE, Align::Right, false);
        self.draw_text(rt, brush, &self.fonts.f20, &format!("CLK  {:.2}G", m.reading(crate::metrics::CPU_CLOCK_MHZ,m.cpu_clock_mhz / 1000.0)), mx, y0 + 480.0, iw, 28.0, COL_SILVER, Align::Right, false);
        self.draw_text(rt, brush, &self.fonts.f20, &format!("PWR  {}W", m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round())), mx, y0 + 516.0, iw, 28.0, COL_SILVER, Align::Right, false);

        self.draw_rule_bar(rt, brush, mx, y0 + 588.0, iw, m.cpu_usage, if cpu_hot { acc } else { COL_WHITE });
        self.draw_text(rt, brush, &self.fonts.f14, "0", mx, y0 + 604.0, 40.0, 20.0, COL_DIM, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &format!("LOAD {}%", m.reading(crate::metrics::CPU_USAGE,cpu_u as f32)), mx, y0 + 604.0, iw, 20.0, COL_MUTED, Align::Center, false);
        self.draw_text(rt, brush, &self.fonts.f14, "100", mx, y0 + 604.0, iw, 20.0, COL_DIM, Align::Right, false);
        self.draw_scope(rt, brush, mx, y0 + 650.0, iw, 152.0, &snap.hist_cpu, COL_WHITE);
        self.draw_hairline(rt, brush, mx, y0 + 834.0, iw, COL_RULE);

        // 02 GPU
        let gpu_t = m.gpu_temp.round() as i32;
        let gpu_u = m.gpu_usage.round() as i32;
        let gpu_hot = m.gpu_temp >= snap.gpu_alert_c || m.gpu_usage >= 75.0;
        self.draw_text(rt, brush, &self.fonts.f14, "02", mx, y0 + 866.0, 34.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, "GPU", mx + 34.0, y0 + 864.0, 120.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &snap.gpu_short, mx, y0 + 866.0, iw, 22.0, COL_DIM, Align::Right, false);

        let gt_str = format!("{}", m.reading(crate::metrics::GPU_TEMP,gpu_t as f32));
        self.draw_text(rt, brush, &self.fonts.f96, &gt_str, mx - 4.0, y0 + 906.0, 180.0, 120.0, if m.gpu_temp >= snap.gpu_alert_c { COL_RED } else { COL_WHITE }, Align::Left, false);
        let gdeg_x = mx + if gpu_t >= 100 { 150.0 } else if gpu_t >= 10 { 104.0 } else { 58.0 };
        self.draw_text(rt, brush, &self.fonts.f24, "°C", gdeg_x, y0 + 926.0, 44.0, 32.0, COL_MUTED, Align::Left, false);

        self.draw_text(rt, brush, &self.fonts.f20, &format!("LOAD  {}%", m.reading(crate::metrics::GPU_USAGE,gpu_u as f32)), mx, y0 + 922.0, iw, 28.0, COL_WHITE, Align::Right, false);
        self.draw_text(rt, brush, &self.fonts.f20, &format!("CLK  {}M", m.reading(crate::metrics::GPU_CLOCK_MHZ,m.gpu_clock_mhz.round())), mx, y0 + 958.0, iw, 28.0, COL_SILVER, Align::Right, false);
        self.draw_text(rt, brush, &self.fonts.f20, &format!("PWR  {}W", m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round())), mx, y0 + 994.0, iw, 28.0, COL_SILVER, Align::Right, false);

        self.draw_rule_bar(rt, brush, mx, y0 + 1066.0, iw, m.gpu_usage, if gpu_hot { acc } else { COL_WHITE });
        self.draw_text(rt, brush, &self.fonts.f14, "0", mx, y0 + 1082.0, 40.0, 20.0, COL_DIM, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &format!("LOAD {}%", m.reading(crate::metrics::GPU_USAGE,gpu_u as f32)), mx, y0 + 1082.0, iw, 20.0, COL_MUTED, Align::Center, false);
        self.draw_text(rt, brush, &self.fonts.f14, "100", mx, y0 + 1082.0, iw, 20.0, COL_DIM, Align::Right, false);
        self.draw_scope(rt, brush, mx, y0 + 1128.0, iw, 152.0, &snap.hist_gpu, acc);
        self.draw_hairline(rt, brush, mx, y0 + 1312.0, iw, COL_RULE);

        // 03 MEMORY TWIN
        let ram_p = if m.ram_total_gb > 0.1 { (m.ram_used_gb / m.ram_total_gb) * 100.0 } else { 0.0 };
        let vram_p = if m.vram_total_gb > 0.1 { (m.vram_used_gb / m.vram_total_gb) * 100.0 } else { 0.0 };
        let col_w = 172.0;
        let rx = LOGICAL_W - mx - col_w;

        self.draw_text(rt, brush, &self.fonts.f14, "RAM", mx, y0 + 1352.0, col_w, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f44, &format!("{}%", m.reading(crate::metrics::RAM_USED_GB | crate::metrics::RAM_TOTAL_GB,ram_p.round())), mx, y0 + 1390.0, col_w, 54.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("{:.1} / {:.0} GB", m.reading(crate::metrics::RAM_USED_GB,m.ram_used_gb), m.reading(crate::metrics::RAM_TOTAL_GB,m.ram_total_gb)), mx, y0 + 1460.0, col_w, 24.0, COL_SILVER, Align::Left, false);
        self.draw_rule_bar(rt, brush, mx, y0 + 1502.0, col_w, ram_p, if ram_p >= 85.0 { acc } else { COL_WHITE });

        self.fill_rect(rt, brush, LOGICAL_W * 0.5, y0 + 1354.0, 1.0, 156.0, COL_RULE_DIM);

        self.draw_text(rt, brush, &self.fonts.f14, "VRAM", rx, y0 + 1352.0, col_w, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f44, &format!("{}%", m.reading(crate::metrics::VRAM_USED_GB | crate::metrics::VRAM_TOTAL_GB,vram_p.round())), rx, y0 + 1390.0, col_w, 54.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("{:.1} / {:.0} GB", m.reading(crate::metrics::VRAM_USED_GB,m.vram_used_gb), m.reading(crate::metrics::VRAM_TOTAL_GB,m.vram_total_gb)), rx, y0 + 1460.0, col_w, 24.0, COL_SILVER, Align::Left, false);
        self.draw_rule_bar(rt, brush, rx, y0 + 1502.0, col_w, vram_p, if vram_p >= 85.0 { acc } else { COL_WHITE });

        self.draw_hairline(rt, brush, mx, y0 + 1562.0, iw, COL_RULE);
        self.draw_text(rt, brush, &self.fonts.f14, "SYSTEM DRAW", mx, y0 + 1608.0, 220.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, "CPU + GPU PACKAGE", mx, y0 + 1638.0, 220.0, 22.0, COL_DIM, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f44, &format!("{:.0}W", m.total_power()), mx, y0 + 1604.0, iw, 54.0, COL_WHITE, Align::Right, false);
    }

    // ==================== PAGE 1: 02 / BRAUN ====================

    fn draw_pill(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        right_x: f32,
        y: f32,
        w: f32,
        text: &str,
        border_col: D2D1_COLOR_F,
        text_col: D2D1_COLOR_F,
    ) {
        self.stroke_rect(rt, brush, right_x - w, y, w, 28.0, border_col, 1.0);
        self.draw_text(rt, brush, &self.fonts.f14, text, right_x - w, y, w, 28.0, text_col, Align::Center, true);
    }

    fn draw_scale5(
        &self,
        rt: &ID2D1HwndRenderTarget,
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
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let mx = 28.0;
        let iw = LOGICAL_W - mx * 2.0; // 384
        let y0 = HEADER_H;
        let has_fps = m.fps > 1.0;
        let total_w = (m.cpu_power_w + m.gpu_power_w).round() as i32;

        // 01 FPS / PWR
        if has_fps {
            self.draw_text(rt, brush, &self.fonts.f16_semi, "01  FRAME RATE", mx, y0 + 28.0, 240.0, 24.0, COL_WHITE, Align::Left, false);
            self.draw_pill(rt, brush, mx + iw, y0 + 24.0, 68.0, "ETW", acc, acc);
            let v = format!("{}", m.reading(crate::metrics::FPS,m.fps.round()));
            self.draw_text(rt, brush, &self.fonts.f96, &v, mx - 4.0, y0 + 58.0, 210.0, 120.0, COL_WHITE, Align::Left, false);
            let ux = mx + if m.fps >= 99.5 { 154.0 } else if m.fps >= 9.5 { 108.0 } else { 62.0 };
            self.draw_text(rt, brush, &self.fonts.f20, "FPS", ux, y0 + 132.0, 60.0, 28.0, COL_MUTED, Align::Left, false);
            let side = if m.fps_1p_low > 1.0 {
                format!("1% LOW\n{} FPS", m.reading(crate::metrics::FPS_1P_LOW,m.fps_1p_low.round()))
            } else {
                "1% LOW\n-- FPS".to_string()
            };
            self.draw_text(rt, brush, &self.fonts.f16, &side, mx, y0 + 92.0, iw, 58.0, COL_SILVER, Align::Right, false);
            self.draw_ruler(rt, brush, mx, y0 + 198.0, iw, 54.0, m.fps / 240.0, 1.1, acc);
            self.draw_scale5(rt, brush, mx, y0 + 260.0, iw, ["0", "60", "120", "180", "240"], false);
        } else {
            self.draw_text(rt, brush, &self.fonts.f16_semi, "01  SYS POWER", mx, y0 + 28.0, 240.0, 24.0, COL_WHITE, Align::Left, false);
            self.draw_pill(rt, brush, mx + iw, y0 + 24.0, 68.0, "IDLE", COL_RULE, COL_SILVER);
            let v = format!("{:.0}", m.total_power());
            self.draw_text(rt, brush, &self.fonts.f96, &v, mx - 4.0, y0 + 58.0, 210.0, 120.0, COL_WHITE, Align::Left, false);
            let ux = mx + if total_w >= 100 { 154.0 } else if total_w >= 10 { 108.0 } else { 62.0 };
            self.draw_text(rt, brush, &self.fonts.f20, "W", ux, y0 + 132.0, 40.0, 28.0, COL_MUTED, Align::Left, false);
            let side = format!("CPU {}W\nGPU {}W", m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round()), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round()));
            self.draw_text(rt, brush, &self.fonts.f16, &side, mx, y0 + 92.0, iw, 58.0, COL_SILVER, Align::Right, false);
            self.draw_ruler(rt, brush, mx, y0 + 198.0, iw, 54.0, total_w as f32 / 400.0, 1.1, acc);
            self.draw_scale5(rt, brush, mx, y0 + 260.0, iw, ["0", "100", "200", "300", "400W"], false);
        }
        self.draw_hairline(rt, brush, mx, y0 + 304.0, iw, COL_RULE);

        // 02 CPU
        let ct = m.cpu_temp.round() as i32;
        let cpu_hot_frac = ((snap.cpu_alert_c - 20.0) / 80.0).clamp(0.4, 0.95);
        self.draw_text(rt, brush, &self.fonts.f16_semi, &format!("02  CPU / {}", snap.cpu_short), mx, y0 + 334.0, 220.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_pill(rt, brush, mx + iw, y0 + 330.0, 152.0, &format!("{:.2} GHz / {}W", m.reading(crate::metrics::CPU_CLOCK_MHZ,m.cpu_clock_mhz / 1000.0), m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round())), COL_RULE, COL_SILVER);
        self.draw_text(rt, brush, &self.fonts.f96, &format!("{}", m.reading(crate::metrics::CPU_TEMP,ct as f32)), mx - 4.0, y0 + 366.0, 180.0, 120.0, if m.cpu_temp >= snap.cpu_alert_c { COL_RED } else { COL_WHITE }, Align::Left, false);
        let cdx = mx + if ct >= 100 { 150.0 } else if ct >= 10 { 104.0 } else { 58.0 };
        self.draw_text(rt, brush, &self.fonts.f24, "°C", cdx, y0 + 388.0, 44.0, 32.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("LOAD  {}%\nTCTL  {}", m.reading(crate::metrics::CPU_USAGE,m.cpu_usage.round()), if m.valid & crate::metrics::CPU_TEMP == 0 {"--"} else if m.cpu_temp >= snap.cpu_alert_c { "HOT" } else { "OK" }), mx, y0 + 400.0, iw, 58.0, COL_SILVER, Align::Right, false);
        self.draw_ruler(rt, brush, mx, y0 + 504.0, iw, 54.0, (m.cpu_temp - 20.0) / 80.0, cpu_hot_frac, acc);
        self.draw_scale5(rt, brush, mx, y0 + 566.0, iw, ["20°", "40°", "60°", "80°", "100°"], true);
        self.draw_hairline(rt, brush, mx, y0 + 608.0, iw, COL_RULE_DIM);
        self.draw_scope(rt, brush, mx, y0 + 616.0, iw, 174.0, &snap.hist_cpu, COL_WHITE);
        self.draw_hairline(rt, brush, mx, y0 + 796.0, iw, COL_RULE_DIM);
        self.draw_hairline(rt, brush, mx, y0 + 826.0, iw, COL_RULE);

        // 03 GPU
        let gt = m.gpu_temp.round() as i32;
        let gpu_hot_frac = ((snap.gpu_alert_c - 20.0) / 80.0).clamp(0.4, 0.95);
        self.draw_text(rt, brush, &self.fonts.f16_semi, &format!("03  GPU / {}", snap.gpu_short), mx, y0 + 856.0, 220.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_pill(rt, brush, mx + iw, y0 + 852.0, 152.0, &format!("{} MHz / {}W", m.reading(crate::metrics::GPU_CLOCK_MHZ,m.gpu_clock_mhz.round()), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round())), COL_RULE, COL_SILVER);
        self.draw_text(rt, brush, &self.fonts.f96, &format!("{}", m.reading(crate::metrics::GPU_TEMP,gt as f32)), mx - 4.0, y0 + 888.0, 180.0, 120.0, if m.gpu_temp >= snap.gpu_alert_c { COL_RED } else { COL_WHITE }, Align::Left, false);
        let gdx = mx + if gt >= 100 { 150.0 } else if gt >= 10 { 104.0 } else { 58.0 };
        self.draw_text(rt, brush, &self.fonts.f24, "°C", gdx, y0 + 910.0, 44.0, 32.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("LOAD  {}%\nEDGE  {}", m.reading(crate::metrics::GPU_USAGE,m.gpu_usage.round()), if m.valid & crate::metrics::GPU_TEMP == 0 {"--"} else if m.gpu_temp >= snap.gpu_alert_c { "HOT" } else { "OK" }), mx, y0 + 922.0, iw, 58.0, COL_SILVER, Align::Right, false);
        self.draw_ruler(rt, brush, mx, y0 + 1026.0, iw, 54.0, (m.gpu_temp - 20.0) / 80.0, gpu_hot_frac, acc);
        self.draw_scale5(rt, brush, mx, y0 + 1088.0, iw, ["20°", "40°", "60°", "80°", "100°"], true);
        self.draw_hairline(rt, brush, mx, y0 + 1130.0, iw, COL_RULE_DIM);
        self.draw_scope(rt, brush, mx, y0 + 1138.0, iw, 174.0, &snap.hist_gpu, acc);
        self.draw_hairline(rt, brush, mx, y0 + 1318.0, iw, COL_RULE_DIM);
        self.draw_hairline(rt, brush, mx, y0 + 1348.0, iw, COL_RULE);

        // 04 MEMORY
        let ram_f = if m.ram_total_gb > 0.1 { (m.ram_used_gb / m.ram_total_gb).clamp(0.0, 1.0) } else { 0.0 };
        let vram_f = if m.vram_total_gb > 0.1 { (m.vram_used_gb / m.vram_total_gb).clamp(0.0, 1.0) } else { 0.0 };
        self.draw_text(rt, brush, &self.fonts.f16_semi, "04  MEMORY", mx, y0 + 1380.0, 160.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &format!("RAM {:.1}G / VRAM {:.1}G", m.reading(crate::metrics::RAM_USED_GB,m.ram_used_gb), m.reading(crate::metrics::VRAM_USED_GB,m.vram_used_gb)), mx, y0 + 1382.0, iw, 22.0, COL_SILVER, Align::Right, false);

        let r_on = (ram_f * 32.0).round() as usize;
        let v_on = (vram_f * 32.0).round() as usize;
        for i in 0..32 {
            let sx = mx + i as f32 * 12.0;
            let rc = if i < r_on { if i >= 27 { acc } else { COL_WHITE } } else { COL_TRACK };
            self.fill_rect(rt, brush, sx, y0 + 1428.0, 8.0, 24.0, rc);
            let vc = if i < v_on { if i >= 25 { acc } else { COL_WHITE } } else { COL_TRACK };
            self.fill_rect(rt, brush, sx, y0 + 1466.0, 8.0, 24.0, vc);
        }

        self.draw_text(rt, brush, &self.fonts.f14, &format!("RAM  {}%   {:.1} / {:.0} GB", m.reading(crate::metrics::RAM_USED_GB | crate::metrics::RAM_TOTAL_GB,(ram_f * 100.0).round()), m.reading(crate::metrics::RAM_USED_GB,m.ram_used_gb), m.reading(crate::metrics::RAM_TOTAL_GB,m.ram_total_gb)), mx, y0 + 1514.0, iw, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &format!("VRAM  {}%  {:.1} / {:.0} GB", m.reading(crate::metrics::VRAM_USED_GB | crate::metrics::VRAM_TOTAL_GB,(vram_f * 100.0).round()), m.reading(crate::metrics::VRAM_USED_GB,m.vram_used_gb), m.reading(crate::metrics::VRAM_TOTAL_GB,m.vram_total_gb)), mx, y0 + 1544.0, iw, 22.0, COL_MUTED, Align::Left, false);

        self.draw_hairline(rt, brush, mx, y0 + 1592.0, iw, COL_RULE);
        self.draw_text(rt, brush, &self.fonts.f14, "TOTAL POWER", mx, y0 + 1630.0, 200.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, "CS-440 MK.II", mx, y0 + 1658.0, 200.0, 22.0, COL_DIM, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f44, &format!("{:.0}W", m.total_power()), mx, y0 + 1622.0, iw, 54.0, COL_WHITE, Align::Right, false);
    }

    // ==================== PAGE 2: 03 / MATRIX ====================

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
        rt: &ID2D1HwndRenderTarget,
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
                    let col = if on {
                        if is_acc { accent_col } else { COL_WHITE }
                    } else {
                        COL_DOT_OFF
                    };
                    self.fill_circle(
                        rt,
                        brush,
                        ox + c as f32 * pitch + rad,
                        y + 4.0 + r as f32 * pitch + rad,
                        rad,
                        col,
                    );
                }
            }
            ox += (cols + 1) as f32 * pitch;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dot_bar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        frac: f32,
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
            for row_i in 0..3 {
                self.fill_circle(
                    rt,
                    brush,
                    x + 5.0 + col_i as f32 * 10.0,
                    y + 5.0 + row_i as f32 * 10.0,
                    3.0,
                    col,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dot_hist(
        &self,
        rt: &ID2D1HwndRenderTarget,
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
                    COL_MUTED
                };
                self.fill_circle(
                    rt,
                    brush,
                    x + 5.5 + xi as f32 * 12.0,
                    y + 7.5 + yi as f32 * 14.0,
                    3.5,
                    col,
                );
            }
        }
    }

    fn draw_matrix(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let mx = 28.0;
        let iw = LOGICAL_W - mx * 2.0; // 384
        let y0 = HEADER_H;
        let has_fps = m.fps > 1.0;
        let total_w = (m.cpu_power_w + m.gpu_power_w).round() as i32;

        // Hero
        if has_fps {
            self.draw_text(rt, brush, &self.fonts.f13_mono, "FPS // ETW", mx, y0 + 32.0, 180.0, 20.0, COL_MUTED, Align::Left, false);
            let low = if m.fps_1p_low > 1.0 {
                format!("1% LOW  {}", m.reading(crate::metrics::FPS_1P_LOW,m.fps_1p_low.round()))
            } else {
                "1% LOW  --".to_string()
            };
            self.draw_text(rt, brush, &self.fonts.f13_mono, &low, mx, y0 + 32.0, iw, 20.0, acc, Align::Right, false);
            let s = format!("{} FPS", m.reading(crate::metrics::FPS,m.fps.round()));
            let idx = s.find(' ').map(|i| i + 1);
            self.draw_dot_text(rt, brush, mx, y0 + 76.0, &s, 9.0, 3.0, idx, acc);
            self.draw_dot_bar(rt, brush, mx, y0 + 182.0, m.fps / 240.0, 32, acc);
        } else {
            self.draw_text(rt, brush, &self.fonts.f13_mono, "POWER // IDLE", mx, y0 + 32.0, 180.0, 20.0, COL_MUTED, Align::Left, false);
            let sub = format!("CPU {}W  GPU {}W", m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round()), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round()));
            self.draw_text(rt, brush, &self.fonts.f13_mono, &sub, mx, y0 + 32.0, iw, 20.0, COL_SILVER, Align::Right, false);
            let s = format!("{:.0} W", m.total_power());
            let idx = s.find(' ').map(|i| i + 1);
            self.draw_dot_text(rt, brush, mx, y0 + 76.0, &s, 9.0, 3.0, idx, acc);
            self.draw_dot_bar(rt, brush, mx, y0 + 182.0, total_w as f32 / 400.0, 32, acc);
        }
        self.draw_hairline(rt, brush, mx, y0 + 256.0, iw, COL_RULE);

        // CPU
        let ct = m.cpu_temp.round() as i32;
        let cpu_alarm = m.cpu_temp >= snap.cpu_alert_c;
        self.draw_text(rt, brush, &self.fonts.f13_mono, &format!("CPU // {}", snap.cpu_short), mx, y0 + 290.0, 200.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f13_mono, &format!("{:.2} GHZ  {}W", m.reading(crate::metrics::CPU_CLOCK_MHZ,m.cpu_clock_mhz / 1000.0), m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round())), mx, y0 + 290.0, iw, 20.0, COL_SILVER, Align::Right, false);
        let cstr = format!("{}°C", m.reading(crate::metrics::CPU_TEMP,ct as f32));
        let cacc = if cpu_alarm { Some(0) } else { cstr.chars().position(|c| c == '°') };
        self.draw_dot_text(rt, brush, mx, y0 + 336.0, &cstr, 8.0, 3.0, cacc, if cpu_alarm { COL_RED } else { acc });
        self.draw_text(rt, brush, &self.fonts.f16, &format!("LOAD  {}%\nTCTL  {}", m.reading(crate::metrics::CPU_USAGE,m.cpu_usage.round()), if m.valid & crate::metrics::CPU_TEMP == 0 {"--"} else if cpu_alarm { "HOT" } else { "OK" }), mx, y0 + 342.0, iw, 58.0, COL_SILVER, Align::Right, false);
        self.draw_dot_hist(rt, brush, mx, y0 + 444.0, &snap.hist_cpu, 72.0, acc);
        self.draw_text(rt, brush, &self.fonts.f13_mono, "LOAD EQUALIZER // 32-SAMPLE MATRIX", mx, y0 + 672.0, iw, 20.0, COL_DIM, Align::Left, false);
        self.draw_hairline(rt, brush, mx, y0 + 720.0, iw, COL_RULE);

        // GPU
        let gt = m.gpu_temp.round() as i32;
        let gpu_alarm = m.gpu_temp >= snap.gpu_alert_c;
        self.draw_text(rt, brush, &self.fonts.f13_mono, &format!("GPU // {}", snap.gpu_short), mx, y0 + 754.0, 200.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f13_mono, &format!("{} MHZ  {}W", m.reading(crate::metrics::GPU_CLOCK_MHZ,m.gpu_clock_mhz.round()), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round())), mx, y0 + 754.0, iw, 20.0, COL_SILVER, Align::Right, false);
        let gstr = format!("{}°C", m.reading(crate::metrics::GPU_TEMP,gt as f32));
        let gacc = if gpu_alarm { Some(0) } else { gstr.chars().position(|c| c == '°') };
        self.draw_dot_text(rt, brush, mx, y0 + 800.0, &gstr, 8.0, 3.0, gacc, if gpu_alarm { COL_RED } else { acc });
        self.draw_text(rt, brush, &self.fonts.f16, &format!("LOAD  {}%\nVRAM  {:.1}G", m.reading(crate::metrics::GPU_USAGE,m.gpu_usage.round()), m.reading(crate::metrics::VRAM_USED_GB,m.vram_used_gb)), mx, y0 + 806.0, iw, 58.0, COL_SILVER, Align::Right, false);
        self.draw_dot_hist(rt, brush, mx, y0 + 908.0, &snap.hist_gpu, 80.0, acc);
        self.draw_text(rt, brush, &self.fonts.f13_mono, "GPU ENGINE // 32-SAMPLE MATRIX", mx, y0 + 1136.0, iw, 20.0, COL_DIM, Align::Left, false);
        self.draw_hairline(rt, brush, mx, y0 + 1184.0, iw, COL_RULE);

        // Memory
        let ram_f = if m.ram_total_gb > 0.1 { m.ram_used_gb / m.ram_total_gb } else { 0.0 };
        let vram_f = if m.vram_total_gb > 0.1 { m.vram_used_gb / m.vram_total_gb } else { 0.0 };
        self.draw_text(rt, brush, &self.fonts.f13_mono, &format!("RAM // {:.1} / {:.0} GB", m.reading(crate::metrics::RAM_USED_GB,m.ram_used_gb), m.reading(crate::metrics::RAM_TOTAL_GB,m.ram_total_gb)), mx, y0 + 1226.0, 280.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, &format!("{}%", m.reading(crate::metrics::RAM_USED_GB | crate::metrics::RAM_TOTAL_GB,(ram_f * 100.0).round())), mx, y0 + 1224.0, iw, 22.0, COL_WHITE, Align::Right, false);
        self.draw_dot_bar(rt, brush, mx, y0 + 1268.0, ram_f, 32, acc);

        self.draw_text(rt, brush, &self.fonts.f13_mono, &format!("VRAM // {:.1} / {:.0} GB", m.reading(crate::metrics::VRAM_USED_GB,m.vram_used_gb), m.reading(crate::metrics::VRAM_TOTAL_GB,m.vram_total_gb)), mx, y0 + 1368.0, 280.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, &format!("{}%", m.reading(crate::metrics::VRAM_USED_GB | crate::metrics::VRAM_TOTAL_GB,(vram_f * 100.0).round())), mx, y0 + 1366.0, iw, 22.0, COL_WHITE, Align::Right, false);
        self.draw_dot_bar(rt, brush, mx, y0 + 1410.0, vram_f, 30, acc);

        self.draw_hairline(rt, brush, mx, y0 + 1520.0, iw, COL_RULE);
        self.draw_text(rt, brush, &self.fonts.f13_mono, "TOTAL POWER // PACKAGE", mx, y0 + 1580.0, 260.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f13_mono, "NOTHING MATRIX EDITION", mx, y0 + 1612.0, 260.0, 20.0, COL_DIM, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f44, &format!("{:.0}W", m.total_power()), mx, y0 + 1574.0, iw, 54.0, COL_WHITE, Align::Right, false);
    }

    // ==================== PAGE 3: 04 / AVIONICS HUD ====================

    fn draw_avionics(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        let m = &snap.smooth;
        let acc = accent_col(snap);
        let y0 = HEADER_H;
        let spine_w = 84.0;
        let rx = 112.0;
        let rw = LOGICAL_W - rx - 26.0; // 302
        let has_fps = m.fps > 1.0;
        let total_w = (m.cpu_power_w + m.gpu_power_w).round() as i32;
        let cpu_hot = m.cpu_temp >= snap.cpu_alert_c || m.cpu_usage >= 85.0;
        let gpu_hot = m.gpu_temp >= snap.gpu_alert_c || m.gpu_usage >= 75.0;
        let ram_p = if m.ram_total_gb > 0.1 { (m.ram_used_gb / m.ram_total_gb) * 100.0 } else { 0.0 };
        let vram_p = if m.vram_total_gb > 0.1 { (m.vram_used_gb / m.vram_total_gb) * 100.0 } else { 0.0 };

        // Left vertical telemetry spine
        self.fill_rect(rt, brush, 0.0, y0, spine_w, CONTENT_H, COL_SPINE_BG);
        self.draw_line(rt, brush, spine_w, y0, spine_w, y0 + CONTENT_H, hex_color(0x242428, 1.0), 1.0);

        let mut y = 24.0;
        while y < CONTENT_H - 24.0 {
            let idx = (y - 24.0).round() as i32;
            let major = idx % 80 == 0;
            let mid = idx % 40 == 0;
            let len = if major { 28.0 } else if mid { 16.0 } else { 8.0 };
            self.draw_line(
                rt,
                brush,
                spine_w - len,
                y0 + y,
                spine_w,
                y0 + y,
                if major { COL_MUTED } else { hex_color(0x26262A, 1.0) },
                if major { 2.0 } else { 1.0 },
            );
            if idx % 160 == 0 {
                let s = format!("{:03}", idx / 8);
                self.draw_text(rt, brush, &self.fonts.f13_mono, &s, 10.0, y0 + y - 9.0, 42.0, 18.0, hex_color(0x4A4A52, 1.0), Align::Left, false);
            }
            y += 16.0;
        }

        // Dynamic Leica-red active telemetry zone on spine
        let (ry1, ry2) = if m.gpu_usage >= m.cpu_usage {
            (960.0, 960.0 + 60.0 + (m.gpu_usage.clamp(0.0, 100.0) / 100.0) * 320.0)
        } else {
            (450.0, 450.0 + 60.0 + (m.cpu_usage.clamp(0.0, 100.0) / 100.0) * 320.0)
        };
        self.fill_rect(rt, brush, spine_w - 4.0, y0 + ry1, 4.0, ry2 - ry1, acc);

        // 4 callout nodes & leader lines
        let node_ys = [92.0, 466.0, 978.0, 1480.0];
        let node_hot = [has_fps, cpu_hot, gpu_hot, ram_p >= 85.0 || vram_p >= 85.0];
        for i in 0..4 {
            let ny = y0 + node_ys[i];
            let hot = node_hot[i];
            self.draw_line(rt, brush, spine_w, ny, spine_w + if hot { 22.0 } else { 18.0 }, ny, if hot { acc } else { COL_MUTED }, if hot { 2.0 } else { 1.0 });
            self.fill_circle(rt, brush, spine_w, ny, 4.0, if hot { acc } else { COL_WHITE });
        }

        // Node 01
        self.draw_text(rt, brush, &self.fonts.f14, "01", rx, y0 + 82.0, 30.0, 20.0, acc, Align::Left, false);
        if has_fps {
            self.draw_text(rt, brush, &self.fonts.f14, "FRAME RATE", rx + 32.0, y0 + 82.0, 220.0, 20.0, COL_MUTED, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f96, &format!("{}", m.reading(crate::metrics::FPS,m.fps.round())), rx - 4.0, y0 + 100.0, 220.0, 120.0, COL_WHITE, Align::Left, false);
            let ux = rx + if m.fps >= 99.5 { 154.0 } else if m.fps >= 9.5 { 108.0 } else { 62.0 };
            self.draw_text(rt, brush, &self.fonts.f20, "FPS", ux, y0 + 174.0, 60.0, 26.0, COL_MUTED, Align::Left, false);
            let meta = if m.fps_1p_low > 1.0 {
                format!("1% LOW {}   ETW ACTIVE", m.reading(crate::metrics::FPS_1P_LOW,m.fps_1p_low.round()))
            } else {
                "1% LOW --   ETW ACTIVE".to_string()
            };
            self.draw_text(rt, brush, &self.fonts.f16, &meta, rx, y0 + 244.0, rw, 24.0, COL_SILVER, Align::Left, false);
            self.draw_thin_bar(rt, brush, rx, y0 + 282.0, rw, (m.fps / 240.0) * 100.0, acc);
        } else {
            self.draw_text(rt, brush, &self.fonts.f14, "SYSTEM POWER", rx + 32.0, y0 + 82.0, 220.0, 20.0, COL_MUTED, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f96, &format!("{:.0}", m.total_power()), rx - 4.0, y0 + 100.0, 220.0, 120.0, COL_WHITE, Align::Left, false);
            let ux = rx + if total_w >= 100 { 154.0 } else if total_w >= 10 { 108.0 } else { 62.0 };
            self.draw_text(rt, brush, &self.fonts.f20, "W", ux, y0 + 174.0, 40.0, 26.0, COL_MUTED, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f16, &format!("CPU {}W   GPU {}W", m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round()), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round())), rx, y0 + 244.0, rw, 24.0, COL_SILVER, Align::Left, false);
            self.draw_thin_bar(rt, brush, rx, y0 + 282.0, rw, (total_w as f32 / 400.0) * 100.0, COL_WHITE);
        }

        // Node 02 CPU
        let ct = m.cpu_temp.round() as i32;
        self.draw_text(rt, brush, &self.fonts.f14, "02", rx, y0 + 456.0, 30.0, 20.0, acc, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &snap.cpu_full, rx + 32.0, y0 + 456.0, 240.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f96, &format!("{}", m.reading(crate::metrics::CPU_TEMP,ct as f32)), rx - 4.0, y0 + 474.0, 180.0, 120.0, if m.cpu_temp >= snap.cpu_alert_c { COL_RED } else { COL_WHITE }, Align::Left, false);
        let cdx = rx + if ct >= 100 { 150.0 } else if ct >= 10 { 104.0 } else { 58.0 };
        self.draw_text(rt, brush, &self.fonts.f24, "°C", cdx, y0 + 496.0, 44.0, 32.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("LOAD {}%  {:.2}GHz  {}W", m.reading(crate::metrics::CPU_USAGE,m.cpu_usage.round()), m.reading(crate::metrics::CPU_CLOCK_MHZ,m.cpu_clock_mhz / 1000.0), m.reading(crate::metrics::CPU_POWER_W,m.cpu_power_w.round())), rx, y0 + 616.0, rw, 24.0, COL_SILVER, Align::Left, false);
        self.draw_thin_bar(rt, brush, rx, y0 + 652.0, rw, m.cpu_usage, if cpu_hot { acc } else { COL_WHITE });
        self.draw_scope(rt, brush, rx, y0 + 678.0, rw, 170.0, &snap.hist_cpu, COL_WHITE);

        // Node 03 GPU
        let gt = m.gpu_temp.round() as i32;
        self.draw_text(rt, brush, &self.fonts.f14, "03", rx, y0 + 968.0, 30.0, 20.0, acc, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, &snap.gpu_full, rx + 32.0, y0 + 968.0, 240.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f96, &format!("{}", m.reading(crate::metrics::GPU_TEMP,gt as f32)), rx - 4.0, y0 + 986.0, 180.0, 120.0, if m.gpu_temp >= snap.gpu_alert_c { COL_RED } else { COL_WHITE }, Align::Left, false);
        let gdx = rx + if gt >= 100 { 150.0 } else if gt >= 10 { 104.0 } else { 58.0 };
        self.draw_text(rt, brush, &self.fonts.f24, "°C", gdx, y0 + 1008.0, 44.0, 32.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("LOAD {}%  {}MHz  {}W", m.reading(crate::metrics::GPU_USAGE,m.gpu_usage.round()), m.reading(crate::metrics::GPU_CLOCK_MHZ,m.gpu_clock_mhz.round()), m.reading(crate::metrics::GPU_POWER_W,m.gpu_power_w.round())), rx, y0 + 1128.0, rw, 24.0, COL_SILVER, Align::Left, false);
        self.draw_thin_bar(rt, brush, rx, y0 + 1164.0, rw, m.gpu_usage, if gpu_hot { acc } else { COL_WHITE });
        self.draw_scope(rt, brush, rx, y0 + 1190.0, rw, 170.0, &snap.hist_gpu, acc);

        // Node 04 Memory & Power
        self.draw_text(rt, brush, &self.fonts.f14, "04", rx, y0 + 1470.0, 30.0, 20.0, acc, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, "MEMORY & POWER", rx + 32.0, y0 + 1470.0, 240.0, 20.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("RAM   {:.1}/{:.0}G  {}%", m.reading(crate::metrics::RAM_USED_GB,m.ram_used_gb), m.reading(crate::metrics::RAM_TOTAL_GB,m.ram_total_gb), m.reading(crate::metrics::RAM_USED_GB | crate::metrics::RAM_TOTAL_GB,ram_p.round())), rx, y0 + 1514.0, rw, 24.0, COL_WHITE, Align::Left, false);
        self.draw_thin_bar(rt, brush, rx, y0 + 1546.0, rw, ram_p, if ram_p >= 85.0 { acc } else { COL_WHITE });
        self.draw_text(rt, brush, &self.fonts.f16, &format!("VRAM  {:.1}/{:.0}G  {}%", m.reading(crate::metrics::VRAM_USED_GB,m.vram_used_gb), m.reading(crate::metrics::VRAM_TOTAL_GB,m.vram_total_gb), m.reading(crate::metrics::VRAM_USED_GB | crate::metrics::VRAM_TOTAL_GB,vram_p.round())), rx, y0 + 1576.0, rw, 24.0, COL_WHITE, Align::Left, false);
        self.draw_thin_bar(rt, brush, rx, y0 + 1608.0, rw, vram_p, if vram_p >= 85.0 { acc } else { COL_WHITE });
        self.draw_text(rt, brush, &self.fonts.f14, "TOTAL DRAW", rx, y0 + 1662.0, 150.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f44, &format!("{:.0}W", m.total_power()), rx, y0 + 1644.0, rw, 54.0, COL_WHITE, Align::Right, false);
    }

    // ==================== PAGE 4: 05 / CONTROL ====================

    fn draw_control(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        snap: &RenderSnapshot,
    ) {
        let acc = accent_col(snap);
        let mx = 32.0;
        let iw = LOGICAL_W - mx * 2.0; // 376
        let y0 = HEADER_H;

        // 01 BRIGHTNESS
        self.draw_text(rt, brush, &self.fonts.f14, "01", mx, y0 + 32.0, 34.0, 22.0, acc, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, "BRIGHTNESS", mx + 34.0, y0 + 30.0, 180.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, "SYNC PWM", mx, y0 + 32.0, iw, 22.0, COL_DIM, Align::Right, false);

        let b_str = format!("{}", snap.brightness);
        self.draw_text(rt, brush, &self.fonts.f96, &b_str, mx - 4.0, y0 + 66.0, 200.0, 120.0, COL_WHITE, Align::Left, false);
        let px_off = mx + if snap.brightness >= 100 { 154.0 } else { 108.0 };
        self.draw_text(rt, brush, &self.fonts.f24, "%", px_off, y0 + 92.0, 40.0, 32.0, COL_MUTED, Align::Left, false);

        // Blade slider (logical y: y0+224, h=14)
        let sy = y0 + 224.0;
        self.fill_rect(rt, brush, mx, sy, iw, 14.0, COL_TRACK);
        let frac = ((snap.brightness as f32 - 15.0) / 85.0).clamp(0.0, 1.0);
        let fill_w = frac * iw;
        self.fill_rect(rt, brush, mx, sy, fill_w, 14.0, COL_WHITE);
        let knob_x = (mx + fill_w - 9.0).clamp(mx, mx + iw - 18.0);
        self.fill_rect(rt, brush, knob_x, sy - 13.0, 18.0, 40.0, acc);

        // 4 preset tiles
        let presets: [(u8, &str); 4] = [(15, "NIGHT"), (45, "SOFT"), (75, "DAY"), (100, "MAX")];
        for (i, &(pct, name)) in presets.iter().enumerate() {
            let bx = mx + i as f32 * 96.0;
            let by = y0 + 286.0;
            let active = snap.brightness == pct;
            self.stroke_rect(rt, brush, bx, by, 88.0, 84.0, if active { acc } else { COL_RULE }, if active { 2.0 } else { 1.0 });
            self.draw_text(rt, brush, &self.fonts.f20, &format!("{}%", pct), bx, by + 16.0, 88.0, 28.0, if active { COL_WHITE } else { COL_SILVER }, Align::Center, false);
            self.draw_text(rt, brush, &self.fonts.f14, name, bx, by + 50.0, 88.0, 22.0, COL_DIM, Align::Center, false);
        }
        self.draw_hairline(rt, brush, mx, y0 + 412.0, iw, COL_RULE);

        // 02 WATCHFACE
        self.draw_text(rt, brush, &self.fonts.f14, "02", mx, y0 + 448.0, 34.0, 22.0, acc, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, "WATCHFACE", mx + 34.0, y0 + 446.0, 180.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f14, "AUTO SAVE", mx, y0 + 448.0, iw, 22.0, COL_DIM, Align::Right, false);

        let faces = [
            ("01", "SWISS", "EDITORIAL"),
            ("02", "BRAUN", "CALIPER"),
            ("03", "MATRIX", "DOT MATRIX"),
            ("04", "AVIONICS", "HUD SPINE"),
        ];
        for (i, &(num, name, sub)) in faces.iter().enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let bx = mx + col * 194.0;
            let by = y0 + 498.0 + row * 126.0;
            let active = snap.active_face == i as u8;
            self.stroke_rect(rt, brush, bx, by, 182.0, 114.0, if active { acc } else { COL_RULE }, if active { 2.0 } else { 1.0 });
            self.draw_text(rt, brush, &self.fonts.f14, num, bx + 16.0, by + 14.0, 150.0, 20.0, if active { acc } else { COL_MUTED }, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f20, name, bx + 16.0, by + 44.0, 150.0, 28.0, if active { COL_WHITE } else { COL_SILVER }, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, sub, bx + 16.0, by + 80.0, 150.0, 20.0, COL_DIM, Align::Left, false);
        }
        self.draw_hairline(rt, brush, mx, y0 + 774.0, iw, COL_RULE);

        // 03 TELEMETRY LINK
        self.draw_text(rt, brush, &self.fonts.f14, "03", mx, y0 + 810.0, 34.0, 22.0, acc, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, "TELEMETRY LINK", mx + 34.0, y0 + 808.0, 220.0, 24.0, COL_WHITE, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f20, "FORCE DEMO MODE", mx, y0 + 872.0, 260.0, 28.0, COL_WHITE, Align::Left, false);

        // Toggle switch (x: 340..408, y: y0+868..902)
        let sw_x = mx + iw - 68.0;
        let sw_y = y0 + 868.0;
        self.fill_rect(rt, brush, sw_x, sw_y, 68.0, 34.0, if snap.demo_mode { acc } else { COL_TRACK });
        let kx = if snap.demo_mode { sw_x + 37.0 } else { sw_x + 3.0 };
        self.fill_rect(rt, brush, kx, sw_y + 3.0, 28.0, 28.0, COL_WHITE);

        self.draw_hairline(rt, brush, mx, y0 + 930.0, iw, COL_RULE_DIM);

        let (st_txt, st_col) = if snap.demo_mode {
            ("DEMO / SIMULATED", COL_WHITE)
        } else if snap.has_data {
            ("LIVE / DIRECT2D", acc)
        } else {
            ("STARTING...", COL_MUTED)
        };
        self.draw_text(rt, brush, &self.fonts.f14, "STATUS", mx, y0 + 956.0, 120.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, st_txt, mx, y0 + 954.0, iw, 24.0, st_col, Align::Right, false);

        let usb_txt = snap
            .usb_port
            .as_deref()
            .unwrap_or("DESKTOP ONLY");
        self.draw_text(rt, brush, &self.fonts.f14, "USB LINK", mx, y0 + 1002.0, 120.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, usb_txt, mx, y0 + 1000.0, iw, 24.0, COL_SILVER, Align::Right, false);

        self.draw_text(rt, brush, &self.fonts.f14, "SAMPLES", mx, y0 + 1048.0, 120.0, 22.0, COL_MUTED, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16, &format!("{}", snap.sample_count), mx, y0 + 1046.0, iw, 24.0, COL_SILVER, Align::Right, false);

        self.draw_hairline(rt, brush, mx, y0 + 1114.0, iw, COL_RULE);

        // 04 SPECIFICATION PLATE
        self.draw_text(rt, brush, &self.fonts.f14, "04", mx, y0 + 1150.0, 34.0, 22.0, acc, Align::Left, false);
        self.draw_text(rt, brush, &self.fonts.f16_semi, "SPECIFICATION", mx + 34.0, y0 + 1148.0, 200.0, 24.0, COL_WHITE, Align::Left, false);

        let cpu_short = snap.cpu_source.as_ref();
        let gpu_short = snap.gpu_source.as_ref();
        let specs = [
            ("ENGINE", "RUST + DIRECT2D"),
            ("CPU SRC", cpu_short),
            ("GPU SRC", gpu_short),
            ("CANVAS", "440 x 1920 LOCKED"),
            ("UI", "MONOLITH SUITE v2.0"),
            ("TIPS", "WHEEL SCALE / R-CLICK"),
        ];
        for (i, &(k, v)) in specs.iter().enumerate() {
            let ry = y0 + 1212.0 + i as f32 * 54.0;
            self.draw_text(rt, brush, &self.fonts.f14, k, mx, ry, 110.0, 22.0, COL_MUTED, Align::Left, false);
            self.draw_text(rt, brush, &self.fonts.f14, v, mx + 100.0, ry, iw - 100.0, 22.0, COL_SILVER, Align::Right, false);
            self.draw_hairline(rt, brush, mx, ry + 32.0, iw, COL_RULE_DIM);
        }

        self.draw_text(rt, brush, &self.fonts.f14, "CASE SUBSCREEN // NATIVE DESKTOP", 0.0, y0 + CONTENT_H - 64.0, LOGICAL_W, 24.0, COL_DIM, Align::Center, false);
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
                active_face:0,brightness:70,accent_rgb:0xff2211,cpu_alert_c:82.0,gpu_alert_c:82.0,
                cpu_short:"CPU".into(),cpu_full:"CPU".into(),gpu_short:"GPU".into(),gpu_full:"GPU".into(),
                demo_mode:false,has_data:true,cpu_source:"PawnIO 需要管理员权限".into(),gpu_source:"显卡设备驱动暂时不可用".into(),
                usb_port:None,sample_count:2
            };
            for page in 0..5 { snap.page=page; r.render(hwnd,216,943,&snap); r.render(hwnd,216,943,&snap); assert!(r.rt.is_some()); }
            drop(r);
            DestroyWindow(hwnd).unwrap();
            CoUninitialize();
        }
    }
}
