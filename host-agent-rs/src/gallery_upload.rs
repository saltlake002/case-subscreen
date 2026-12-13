//! Native Windows WIC image/GIF converter + 4KB ACK-paced USB-CDC uploader for ESP32-P4 7MB FATFS.
//! - Static JPG/PNG/BMP/WEBP -> exact 432x1840 (16x16 MCU-aligned) baseline JPEG (`$GAL_PUT`)
//! - Animated GIF -> composited multi-frame `MCLP` MJPEG loop (`$CLIP_PUT`, hardware-decoded on P4)
//! - SMTC Cover Art -> 144x144 JPEG (for ESP32-P4)

use crate::metrics::{encode_clip_put_cmd, encode_gal_clear_cmd, encode_gal_put_cmd};
use crate::serial_link::SerialPort;
use crate::windows_process::sha256_bytes_hex;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnLoad, WICRect,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW,
};

pub const POSTER_W: u32 = 432;
pub const POSTER_H: u32 = 1840;
pub const COVER_ART_SIZE: u32 = 144;
const CHUNK_BYTES: usize = 4096;
const MAX_CLIP_BYTES: usize = 3400 * 1024; // Leave headroom under 3.5 MB firmware cap
const MAX_CLIP_FRAMES: usize = 72;

/// Computes exact center-crop source rectangle to match target aspect ratio without distortion.
pub fn compute_center_crop(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> (i32, i32, i32, i32) {
    let sw = src_w.max(1) as f64;
    let sh = src_h.max(1) as f64;
    let target_aspect = (dst_w.max(1) as f64) / (dst_h.max(1) as f64);
    let src_aspect = sw / sh;

    if src_aspect > target_aspect {
        let crop_w = (sh * target_aspect).round().clamp(1.0, sw) as i32;
        let x = ((src_w as i32 - crop_w) / 2).max(0);
        (x, 0, crop_w, src_h as i32)
    } else {
        let crop_h = (sw / target_aspect).round().clamp(1.0, sh) as i32;
        let y = ((src_h as i32 - crop_h) / 2).max(0);
        (0, y, src_w as i32, crop_h)
    }
}

unsafe fn encode_wic_source_to_jpeg(
    wic: &IWICImagingFactory,
    source: &IWICBitmapSource,
    dst_w: u32,
    dst_h: u32,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut sw = 0u32;
    let mut sh = 0u32;
    source
        .GetSize(&mut sw, &mut sh)
        .map_err(|e| format!("获取尺寸失败: {e}"))?;
    if sw == 0 || sh == 0 {
        return Err("无效的空图片".into());
    }

    let (cx, cy, cw, ch) = compute_center_crop(sw, sh, dst_w, dst_h);
    let clipper = wic
        .CreateBitmapClipper()
        .map_err(|e| format!("创建裁切器失败: {e}"))?;
    let crop_rect = WICRect {
        X: cx,
        Y: cy,
        Width: cw,
        Height: ch,
    };
    clipper
        .Initialize(source, &crop_rect)
        .map_err(|e| format!("裁切图片失败: {e}"))?;

    let scaler = wic
        .CreateBitmapScaler()
        .map_err(|e| format!("创建缩放器失败: {e}"))?;
    scaler
        .Initialize(
            &clipper,
            dst_w,
            dst_h,
            WICBitmapInterpolationModeHighQualityCubic,
        )
        .map_err(|e| format!("缩放图片失败: {e}"))?;

    let converter = wic
        .CreateFormatConverter()
        .map_err(|e| format!("创建色彩转换器失败: {e}"))?;
    converter
        .Initialize(
            &scaler,
            &GUID_WICPixelFormat24bppBGR,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .map_err(|e| format!("转换 RGB24 失败: {e}"))?;

    let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
        .map_err(|e| format!("创建内存流失败: {e}"))?;
    let encoder = wic
        .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
        .map_err(|e| format!("创建 JPEG 编码器失败: {e}"))?;
    encoder
        .Initialize(&stream, WICBitmapEncoderNoCache)
        .map_err(|e| format!("初始化 JPEG 编码器失败: {e}"))?;

    let mut out_frame = None;
    encoder
        .CreateNewFrame(&mut out_frame, std::ptr::null_mut())
        .map_err(|e| format!("创建 JPEG 输出帧失败: {e}"))?;
    let out_frame = out_frame.ok_or_else(|| "JPEG 输出帧为空".to_string())?;
    out_frame
        .Initialize(None)
        .map_err(|e| format!("初始化输出帧失败: {e}"))?;
    out_frame
        .SetSize(dst_w, dst_h)
        .map_err(|e| format!("设置输出尺寸失败: {e}"))?;
    let mut fmt = GUID_WICPixelFormat24bppBGR;
    out_frame
        .SetPixelFormat(&mut fmt)
        .map_err(|e| format!("设置像素格式失败: {e}"))?;
    out_frame
        .WriteSource(&converter, std::ptr::null())
        .map_err(|e| format!("编码 JPEG 失败: {e}"))?;
    out_frame
        .Commit()
        .map_err(|e| format!("提交 JPEG 帧失败: {e}"))?;
    encoder
        .Commit()
        .map_err(|e| format!("完成 JPEG 编码失败: {e}"))?;

    let hglobal = GetHGlobalFromStream(&stream).map_err(|e| format!("提取内存句柄失败: {e}"))?;
    let size = windows_sys::Win32::System::Memory::GlobalSize(hglobal.0 as _);
    if size == 0 || size > max_bytes {
        return Err(format!("编码后的 JPEG 大小异常 ({size} B)"));
    }
    let ptr = windows_sys::Win32::System::Memory::GlobalLock(hglobal.0 as _);
    if ptr.is_null() {
        return Err("锁定内存流失败".into());
    }
    let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
    windows_sys::Win32::System::Memory::GlobalUnlock(hglobal.0 as _);
    Ok(bytes)
}

/// Converts raw SMTC thumbnail bytes (PNG/JPEG/BMP/WEBP) into a 144x144 JPEG (<= 32KB).
/// Caller's thread must already have COM initialized.
pub fn convert_cover_art_bytes(raw_bytes: &[u8]) -> Option<Vec<u8>> {
    let (wic,src)=cover_source(raw_bytes)?;
    unsafe { encode_wic_source_to_jpeg(&wic, &src, COVER_ART_SIZE, COVER_ART_SIZE, 32 * 1024).ok() }
}

fn cover_source(raw_bytes:&[u8])->Option<(IWICImagingFactory,IWICBitmapSource)> {
    if raw_bytes.len() < 32 || raw_bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let mem = windows_sys::Win32::System::Memory::GlobalAlloc(
            windows_sys::Win32::System::Memory::GMEM_MOVEABLE,
            raw_bytes.len(),
        );
        if mem.is_null() {
            return None;
        }
        let ptr = windows_sys::Win32::System::Memory::GlobalLock(mem);
        if ptr.is_null() {
            windows_sys::Win32::Foundation::GlobalFree(mem);
            return None;
        }
        std::ptr::copy_nonoverlapping(raw_bytes.as_ptr(), ptr as *mut u8, raw_bytes.len());
        windows_sys::Win32::System::Memory::GlobalUnlock(mem);

        let stream = match CreateStreamOnHGlobal(HGLOBAL(mem as _), true) {
            Ok(s) => s,
            Err(_) => {
                windows_sys::Win32::Foundation::GlobalFree(mem);
                return None;
            }
        };
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let src: IWICBitmapSource = windows::core::Interface::cast(&frame).ok()?;

        Some((wic,src))
    }
}

#[cfg(test)]
fn cover_test_pixels(raw_bytes:&[u8])->Option<Vec<u8>> {
    let (wic,src)=cover_source(raw_bytes)?;
    unsafe {
        let mut sw = 0u32;
        let mut sh = 0u32;
        src.GetSize(&mut sw, &mut sh).ok()?;
        let (cx, cy, cw, ch) = compute_center_crop(sw, sh, COVER_ART_SIZE, COVER_ART_SIZE);
        let clipper = wic.CreateBitmapClipper().ok()?;
        clipper
            .Initialize(&src, &WICRect { X: cx, Y: cy, Width: cw, Height: ch })
            .ok()?;
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(
                &clipper,
                COVER_ART_SIZE,
                COVER_ART_SIZE,
                WICBitmapInterpolationModeHighQualityCubic,
            )
            .ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        let stride = COVER_ART_SIZE * 4;
        let mut bgra = vec![0u8; (stride * COVER_ART_SIZE) as usize];
        conv.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;

        Some(bgra)
    }
}

/// Converts any WIC-supported image file into an exact 432x1840 baseline JPEG byte buffer.
pub fn convert_image_to_poster_jpeg(path: &Path) -> Result<Vec<u8>, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = convert_image_inner(path);
        CoUninitialize();
        res
    }
}

unsafe fn convert_image_inner(path: &Path) -> Result<Vec<u8>, String> {
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WIC 初始化失败: {e}"))?;

    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let decoder = wic
        .CreateDecoderFromFilename(
            PCWSTR(wide.as_ptr()),
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnLoad,
        )
        .map_err(|e| format!("无法读取图片文件: {e}"))?;

    let frame = decoder
        .GetFrame(0)
        .map_err(|e| format!("读取图像帧失败: {e}"))?;
    let src: IWICBitmapSource = windows::core::Interface::cast(&frame)
        .map_err(|e| format!("帧接口转换失败: {e}"))?;

    encode_wic_source_to_jpeg(&wic, &src, POSTER_W, POSTER_H, 600 * 1024)
}

/// Packs JPEG frames into the ESP32-P4 `MCLP` v1 animated poster container.
pub fn pack_mclp_clip(frames: &[Vec<u8>], fps: u16) -> Result<Vec<u8>, String> {
    if frames.is_empty() || frames.len() > 128 {
        return Err("动态海报帧数无效".into());
    }
    let fps = fps.clamp(1, 30);
    let total = 8 + frames.iter().map(|f| 4 + f.len()).sum::<usize>();
    if total > MAX_CLIP_BYTES {
        return Err("动态海报超出 3.4 MB 上限".into());
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"MCLP");
    out.extend_from_slice(&fps.to_le_bytes());
    out.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    for f in frames {
        out.extend_from_slice(&(f.len() as u32).to_le_bytes());
        out.extend_from_slice(f);
    }
    Ok(out)
}

/// Checks if a file is a multi-frame GIF suitable for live MJPEG poster encoding.
pub fn is_animated_gif(path: &Path) -> bool {
    let ext_ok = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    if !ext_ok {
        return false;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let ok = (|| -> Option<bool> {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let wide: Vec<u16> = path
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let dec = wic
                .CreateDecoderFromFilename(
                    PCWSTR(wide.as_ptr()),
                    None,
                    windows::Win32::Foundation::GENERIC_READ,
                    WICDecodeMetadataCacheOnLoad,
                )
                .ok()?;
            let cnt = dec.GetFrameCount().ok()?;
            Some(cnt > 1)
        })()
        .unwrap_or(false);
        CoUninitialize();
        ok
    }
}

/// Decodes a multi-frame GIF via Windows WIC and encodes an ESP32-P4 hardware-JPEG `MCLP` clip.
pub fn convert_gif_to_mclp_clip(path: &Path) -> Result<(Vec<u8>, u16, u16), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = convert_gif_inner(path);
        CoUninitialize();
        res
    }
}

unsafe fn gif_number(reader: &windows::Win32::Graphics::Imaging::IWICMetadataQueryReader, name: PCWSTR) -> Option<u32> {
    let mut v = windows::core::PROPVARIANT::default();
    reader.GetMetadataByName(name, &mut v).ok()?;
    u32::try_from(&v).ok()
}

// MCLP has one integer frame rate. Prefer the lowest exact rate, otherwise
// sample the original timeline at the highest rate within both budgets.
fn gif_timing(delays: &[u32]) -> Result<(u16, Vec<usize>), String> {
    let duration: u64 = delays.iter().map(|&x| u64::from(x)).sum();
    if duration == 0 || duration > MAX_CLIP_FRAMES as u64 * 100 {
        return Err("GIF 时长超出动态壁纸容量".into());
    }
    let max_fps = (MAX_CLIP_FRAMES as u64 * 100 / duration).min(12);
    let fps = (1..=max_fps).find(|&f| delays.iter().all(|&d| d as u64 * f % 100 == 0)).unwrap_or(max_fps);
    let count = ((duration * fps + 50) / 100).clamp(2, MAX_CLIP_FRAMES as u64);
    let mut end = 0;
    let mut samples = 0;
    let repeats = delays.iter().map(|&d| {
        end += d as u64;
        let next = (end * count + duration / 2) / duration;
        let n = next - samples;
        samples = next;
        n as usize
    }).collect();
    Ok((fps as u16, repeats))
}

#[test]
fn gif_timing_preserves_delays() {
    assert_eq!(gif_timing(&[50, 50]).unwrap(), (2, vec![1, 1]));
    assert_eq!(gif_timing(&[10, 30, 20]).unwrap(), (10, vec![1, 3, 2]));
    assert!(gif_timing(&[65535, 65535]).is_err());
}

unsafe fn convert_gif_inner(path: &Path) -> Result<(Vec<u8>, u16, u16), String> {
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WIC 初始化失败: {e}"))?;

    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let decoder = wic
        .CreateDecoderFromFilename(
            PCWSTR(wide.as_ptr()),
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnLoad,
        )
        .map_err(|e| format!("无法打开 GIF: {e}"))?;

    let count = decoder
        .GetFrameCount()
        .map_err(|e| format!("读取 GIF 帧数失败: {e}"))? as usize;
    if count < 2 {
        return Err("GIF 仅包含单帧，请作为静态海报上传".into());
    }

    use windows::core::w;
    let meta = decoder.GetMetadataQueryReader().map_err(|e| e.to_string())?;
    let canvas_w = gif_number(&meta, w!("/logscrdesc/Width")).unwrap_or(0);
    let canvas_h = gif_number(&meta, w!("/logscrdesc/Height")).unwrap_or(0);
    if canvas_w == 0 || canvas_h == 0 || u64::from(canvas_w) * u64::from(canvas_h) > 16_777_216 || count > 4096 {
        return Err("GIF 画布或帧数超出限制".into());
    }
    // Global palette colors are ARGB words, BGRA in little-endian memory.
    let mut background = [0, 0, 0, 255];
    if let Some(index) = gif_number(&meta, w!("/logscrdesc/BackgroundColorIndex")) {
        let palette = wic.CreatePalette().map_err(|e| e.to_string())?;
        let mut colors = [0u32; 256];
        let mut used = 0;
        if decoder.CopyPalette(&palette).is_ok() && palette.GetColors(&mut colors, &mut used).is_ok()
            && index < used {
            background = colors[index as usize].to_le_bytes();
            background[3] = 255;
        }
    }
    let mut layout = Vec::with_capacity(count);
    let mut delays = Vec::with_capacity(count);
    for i in 0..count {
        let frame = decoder.GetFrame(i as u32).map_err(|e| e.to_string())?;
        let m = frame.GetMetadataQueryReader().map_err(|e| e.to_string())?;
        let left = gif_number(&m, w!("/imgdesc/Left")).ok_or("缺少 GIF 横向偏移")?;
        let top = gif_number(&m, w!("/imgdesc/Top")).ok_or("缺少 GIF 纵向偏移")?;
        let disposal = gif_number(&m, w!("/grctlext/Disposal")).unwrap_or(0);
        let delay = gif_number(&m, w!("/grctlext/Delay")).unwrap_or(0);
        delays.push(if delay == 0 { 10 } else { delay });
        layout.push((left, top, disposal));
    }
    let (target_fps, repeats) = gif_timing(&delays)?;
    let stride = canvas_w * 4;
    let mut canvas = background.repeat((canvas_w * canvas_h) as usize);
    let mut frame_buf = Vec::new();
    let mut jpegs: Vec<Vec<u8>> = Vec::new();
    let mut total_bytes: usize = 8;

    for idx in 0..count {
        let frame = decoder
            .GetFrame(idx as u32)
            .map_err(|e| format!("读取 GIF 第 {idx} 帧失败: {e}"))?;
        let mut fw = 0u32;
        let mut fh = 0u32;
        frame.GetSize(&mut fw, &mut fh).map_err(|e| format!("{e}"))?;

        let (left, top, disposal) = layout[idx];
        if fw == 0 || fh == 0 || fw > canvas_w || fh > canvas_h ||
            left > canvas_w - fw || top > canvas_h - fh {
            return Err("GIF 局部帧超出画布".into());
        }
        let previous = (disposal == 3).then(|| canvas.clone());
        let conv = wic
            .CreateFormatConverter()
            .map_err(|e| format!("转换帧格式失败: {e}"))?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .map_err(|e| format!("帧 BGRA 转换失败: {e}"))?;

        let fstride = fw * 4;
        frame_buf.resize((fstride * fh) as usize, 0);
        conv.CopyPixels(std::ptr::null(), fstride, &mut frame_buf)
            .map_err(|e| format!("拷贝 GIF 像素失败: {e}"))?;

        // Alpha-over composite onto running canvas
        let cw = fw.min(canvas_w) as usize;
        let ch = fh.min(canvas_h) as usize;
        for y in 0..ch {
            let src_row = &frame_buf[y * (fstride as usize)..];
            let dst_row = &mut canvas[(y + top as usize) * stride as usize + left as usize * 4..];
            for x in 0..cw {
                let s = x * 4;
                let a = src_row[s + 3];
                if a == 255 {
                    dst_row[s..s + 4].copy_from_slice(&src_row[s..s + 4]);
                } else if a > 0 {
                    let af = a as u16;
                    let ia = 255 - af;
                    dst_row[s] = ((src_row[s] as u16 * af + dst_row[s] as u16 * ia) / 255) as u8;
                    dst_row[s + 1] = ((src_row[s + 1] as u16 * af + dst_row[s + 1] as u16 * ia) / 255) as u8;
                    dst_row[s + 2] = ((src_row[s + 2] as u16 * af + dst_row[s + 2] as u16 * ia) / 255) as u8;
                    dst_row[s + 3] = 255;
                }
            }
        }

        if repeats[idx] > 0 {
            let bmp = wic.CreateBitmapFromMemory(canvas_w, canvas_h, &GUID_WICPixelFormat32bppBGRA, stride, &canvas)
                .map_err(|e| format!("创建合成帧位图失败: {e}"))?;
            let src: IWICBitmapSource = windows::core::Interface::cast(&bmp).map_err(|e| e.to_string())?;
            let jpg = encode_wic_source_to_jpeg(&wic, &src, POSTER_W, POSTER_H, 512 * 1024)?;
            total_bytes += (4 + jpg.len()) * repeats[idx];
            if total_bytes > MAX_CLIP_BYTES {
                return Err("完整动画超过 3.4 MB，请缩短 GIF 时长".into());
            }
            jpegs.extend(std::iter::repeat_n(jpg, repeats[idx]));
        }
        if disposal == 2 {
            for y in top..top + fh {
                let start = (y * stride + left * 4) as usize;
                for px in canvas[start..start + fw as usize * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&background);
                }
            }
        } else if let Some(before) = previous {
            canvas = before;
        }
    }

    if jpegs.len() < 2 {
        return Err("动态海报帧体积过大，无法装入 3.4 MB 缓冲".into());
    }
    let nframes = jpegs.len() as u16;
    let clip = pack_mclp_clip(&jpegs, target_fps)?;
    Ok((clip, nframes, target_fps))
}

/// Opens a native Windows file dialog to pick a static poster or animated GIF.
pub fn pick_image_file(owner: HWND) -> Option<PathBuf> {
    let mut file_buf = vec![0u16; 1024];
    let filter: Vec<u16> = "海报 / 动态 GIF (*.jpg;*.jpeg;*.png;*.bmp;*.webp;*.gif)\0*.jpg;*.jpeg;*.png;*.bmp;*.webp;*.gif\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "选择海报图片或 GIF 动态壁纸上传到副屏 7MB 画廊\0"
        .encode_utf16()
        .collect();

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            if end > 0 {
                return Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..end])));
            }
        }
    }
    None
}

fn gallery_target(port: &str, clip: bool) -> Result<(SerialPort, u8), String> {
    let sp = SerialPort::open(port, 120)?;
    sp.write_all(crate::metrics::wrap_frame("GAL_LIST").as_bytes())?;
    let line = sp.wait_for_prefix("$GAL_", Duration::from_secs(3))
        .map_err(|_| "未收到画廊清单，请先更新副屏固件".to_string())?;
    let Some((mask, has_clip)) = line.strip_prefix("$GAL_LIST,").and_then(|v| v.split_once(',')) else {
        return Err(format!("无法读取画廊清单 {line}"));
    };
    let mask = mask.parse::<u16>().ok().filter(|m| *m < 1024)
        .ok_or_else(|| "无效的画廊槽位".to_string())?;
    if !matches!(has_clip, "0" | "1") { return Err("无效的动态壁纸状态".into()); }
    let slot = if clip { 255 } else { (0..10).find(|i| mask & (1 << i) == 0).unwrap_or(0) };
    let overwrite = if clip { has_clip == "1" } else { mask == 1023 };
    if overwrite {
        let prompt = if clip { "确认替换现有动态壁纸？" } else { "画廊已满，确认覆盖第 1 张海报？" };
        if !crate::windows_process::confirm(prompt) { return Err("已取消覆盖".into()); }
    }
    Ok((sp, slot))
}

fn check_ack(line: &str, end: usize) -> Result<(), String> {
    if line.strip_prefix("$GAL_ACK,").and_then(|v| v.parse::<usize>().ok()) == Some(end) {
        Ok(())
    } else {
        Err(format!("上传偏移应为 {end}，收到 {line}"))
    }
}

fn stream_gallery_payload_via_usb(
    sp: SerialPort,
    slot: u8,
    begin_cmd: &str,
    payload: &[u8],
    ok_msg: String,
) -> Result<String, String> {
    sp.write_all(begin_cmd.as_bytes())?;
    let ready = sp.wait_for_prefix("$GAL_", Duration::from_secs(5))?;
    if ready != format!("$GAL_READY,{CHUNK_BYTES},{slot}") {
        return Err(format!("副屏拒绝上传或槽位不符 {ready}"));
    }
    let mut sent = 0;
    for chunk in payload.chunks(CHUNK_BYTES) {
        sp.write_all(chunk)?;
        sent += chunk.len();
        check_ack(&sp.wait_for_prefix("$GAL_", Duration::from_secs(6))?, sent)?;
    }
    let line = sp.wait_for_prefix("$GAL_", Duration::from_secs(8))?;
    if !line.starts_with(&format!("$GAL_OK,{slot},")) {
        return Err(format!("副屏未确认写入目标槽位 {line}"));
    }
    Ok(ok_msg)
}

#[test]
fn ack_requires_exact_offset() {
    assert!(check_ack("$GAL_ACK,4096", 4096).is_ok());
    for bad in ["$GAL_ACK,4096", "$GAL_OK,1,2", "$GAL_ERR,WRITE_FAIL"] {
        assert!(check_ack(bad, 8192).is_err());
    }
}

/// Streams a converted JPEG buffer to ESP32-P4 `/storage/p<slot>.jpg` using 4KB ACK-paced USB-CDC.
pub fn upload_poster_via_usb(port_name: &str, jpeg: &[u8]) -> Result<String, String> {
    if jpeg.len() < 128 || jpeg.len() > 600 * 1024 {
        return Err("无效的海报槽位或体积".into());
    }
    let (sp, slot) = gallery_target(port_name, false)?;
    let sha = sha256_bytes_hex(jpeg);
    let begin_cmd = encode_gal_put_cmd(slot, jpeg.len() as u32, &sha);
    stream_gallery_payload_via_usb(
        sp, slot,
        &begin_cmd,
        jpeg,
        format!(
            "海报已写入槽位 #{} ({:.1} KiB · 432×1840 HW JPEG)",
            slot + 1,
            jpeg.len() as f64 / 1024.0
        ),
    )
}

/// Streams an encoded `MCLP` animated clip to ESP32-P4 `/storage/clip.mjp` using 4KB ACK-paced USB-CDC.
pub fn upload_clip_via_usb(
    port_name: &str,
    clip: &[u8],
    frames: u16,
    fps: u16,
) -> Result<String, String> {
    if clip.len() < 128 || clip.len() > MAX_CLIP_BYTES {
        return Err("无效的动态海报体积".into());
    }
    let (sp, slot) = gallery_target(port_name, true)?;
    let sha = sha256_bytes_hex(clip);
    let begin_cmd = encode_clip_put_cmd(clip.len() as u32, &sha);
    stream_gallery_payload_via_usb(
        sp, slot,
        &begin_cmd,
        clip,
        format!(
            "动态壁纸已写入 ({frames} 帧 @ {fps}fps · {:.0} KiB · HW JPEG)",
            clip.len() as f64 / 1024.0
        ),
    )
}

pub fn clear_gallery_via_usb(port_name: &str) -> Result<(), String> {
    let sp = SerialPort::open(port_name, 120)?;
    // Require support for confirmed deletes before issuing the destructive command.
    sp.write_all(crate::metrics::wrap_frame("GAL_LIST").as_bytes())?;
    sp.wait_for_prefix("$GAL_LIST,", Duration::from_secs(3))?;
    sp.write_all(encode_gal_clear_cmd().as_bytes())?;
    let result = sp.wait_for_prefix("$GAL_", Duration::from_secs(8))?;
    if result == "$GAL_CLEARED" { Ok(()) } else { Err(result) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_crop_preserves_target_aspect_for_landscape_and_portrait() {
        let (x, y, w, h) = compute_center_crop(1920, 1080, POSTER_W, POSTER_H);
        assert_eq!(y, 0);
        assert_eq!(h, 1080);
        assert!((w - 254).abs() <= 2);
        assert!((x - (1920 - w) / 2).abs() <= 1);

        assert_eq!(compute_center_crop(432, 1840, POSTER_W, POSTER_H), (0, 0, 432, 1840));
    }

    #[test]
    fn mclp_clip_container_packs_header_and_frame_lengths() {
        let f1 = vec![0xFF, 0xD8, 1, 2, 3];
        let f2 = vec![0xFF, 0xD8, 4, 5, 6, 7];
        let bin = pack_mclp_clip(&[f1.clone(), f2.clone()], 12).unwrap();
        assert_eq!(&bin[0..4], b"MCLP");
        assert_eq!(u16::from_le_bytes([bin[4], bin[5]]), 12);
        assert_eq!(u16::from_le_bytes([bin[6], bin[7]]), 2);
        assert_eq!(u32::from_le_bytes([bin[8], bin[9], bin[10], bin[11]]), 5);
        assert_eq!(&bin[12..17], &f1[..]);
        assert_eq!(u32::from_le_bytes([bin[17], bin[18], bin[19], bin[20]]), 6);
        assert_eq!(&bin[21..27], &f2[..]);
    }
}

#[test]
fn wic_gif_offset_transparency_and_disposal() {
    // 27x115 logical screen. Each 1x1 subframe expands to 16x16 on screen.
    let mut gif = b"GIF89a\x1b\0\x73\0\x80\0\0\0\0\0\xff\0\0".to_vec();
    let mut add = |x, y, flags, code| {
        gif.extend_from_slice(&[0x21, 0xf9, 4, flags, 50, 0, 0, 0,
            0x2c, x, 0, y, 0, 1, 0, 1, 0, 0, 2, 2, code, 1, 0]);
    };
    add(0, 0, 4, 0x44);     // black
    add(13, 57, 4, 0x4c);   // keep red in center
    add(13, 57, 5, 0x44);   // transparent black keeps red
    add(13, 57, 12, 0x44);  // black, restore previous
    add(0, 0, 4, 0x44);     // center red again
    add(13, 57, 8, 0x4c);   // red, restore background
    add(0, 0, 4, 0x44);     // center black again
    gif.push(0x3b);
    let path = std::env::temp_dir().join(format!("monolith-wic-{}.gif", std::process::id()));
    std::fs::write(&path, gif).unwrap();
    let result = convert_gif_to_mclp_clip(&path);
    let _ = std::fs::remove_file(&path);
    let (clip, frames, fps) = result.unwrap();
    assert_eq!((frames, fps), (7, 2));
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap(); }
    let mut offset = 8;
    for expected in [false, true, true, false, true, true, false] {
        let len = u32::from_le_bytes(clip[offset..offset + 4].try_into().unwrap()) as usize;
        offset += 4;
        let bgra = cover_test_pixels(&clip[offset..offset + len]).unwrap();
        assert_eq!(bgra[(72 * 144 + 72) * 4 + 2] > 160, expected);
        offset += len;
    }
    unsafe { CoUninitialize(); }
}
