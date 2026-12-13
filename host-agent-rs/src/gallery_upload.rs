//! Native Windows WIC image/GIF converter + 4KB ACK-paced USB-CDC uploader for ESP32-P4 7MB FATFS.
//! - Static JPG/PNG/BMP/WEBP -> exact 432x1840 (16x16 MCU-aligned) baseline JPEG (`$GAL_PUT`)
//! - Animated GIF -> composited multi-frame `MCLP` MJPEG loop (`$CLIP_PUT`, hardware-decoded on P4)
//! - SMTC Cover Art -> 144x144 JPEG (for ESP32-P4) + 144x144 BGRA (for Desktop Direct2D)

use crate::metrics::{encode_clip_put_cmd, encode_gal_clear_cmd, encode_gal_put_cmd};
use crate::serial_link::SerialPort;
use crate::windows_process::sha256_bytes_hex;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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

/// Converts raw SMTC thumbnail bytes (PNG/JPEG/BMP/WEBP) into a 144x144 JPEG (<= 32KB) and 144x144 BGRA buffer.
/// Caller's thread must already have COM initialized.
pub fn convert_cover_art_bytes(raw_bytes: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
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

        // 1. Produce 144x144 JPEG for ESP32-P4 HW decoder
        let jpeg = encode_wic_source_to_jpeg(&wic, &src, COVER_ART_SIZE, COVER_ART_SIZE, 32 * 1024).ok()?;

        // 2. Produce 144x144 BGRA for Desktop Direct2D preview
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

        Some((jpeg, bgra))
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

    // Determine canvas dimensions from frame 0
    let f0 = decoder.GetFrame(0).map_err(|e| format!("读取首帧失败: {e}"))?;
    let mut canvas_w = 0u32;
    let mut canvas_h = 0u32;
    f0.GetSize(&mut canvas_w, &mut canvas_h)
        .map_err(|e| format!("读取 GIF 尺寸失败: {e}"))?;
    if canvas_w == 0 || canvas_h == 0 {
        return Err("GIF 尺寸无效".into());
    }

    let step = ((count + MAX_CLIP_FRAMES - 1) / MAX_CLIP_FRAMES).max(1);
    let target_fps: u16 = if step >= 2 { 10 } else { 12 };
    let stride = canvas_w * 4;
    let mut canvas = vec![0u8; (stride * canvas_h) as usize];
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
            let dst_row = &mut canvas[y * (stride as usize)..];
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

        if idx % step != 0 {
            continue;
        }

        let bmp = wic
            .CreateBitmapFromMemory(canvas_w, canvas_h, &GUID_WICPixelFormat32bppBGRA, stride, &canvas)
            .map_err(|e| format!("创建合成帧位图失败: {e}"))?;
        let src: IWICBitmapSource = windows::core::Interface::cast(&bmp)
            .map_err(|e| format!("接口转换失败: {e}"))?;
        let jpg = encode_wic_source_to_jpeg(&wic, &src, POSTER_W, POSTER_H, 512 * 1024)?;

        if total_bytes + 4 + jpg.len() > MAX_CLIP_BYTES {
            break;
        }
        total_bytes += 4 + jpg.len();
        jpegs.push(jpg);
        if jpegs.len() >= MAX_CLIP_FRAMES {
            break;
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

fn stream_gallery_payload_via_usb(
    port_name: &str,
    begin_cmd: &str,
    payload: &[u8],
    ok_msg: String,
) -> Result<String, String> {
    let sp = SerialPort::open(port_name, 120)?;
    sp.write_all(begin_cmd.as_bytes())?;

    let ready = sp.wait_for_prefix("$GAL_", Duration::from_secs(5))?;
    if !ready.starts_with("$GAL_READY") {
        return Err(format!("副屏拒绝上传: {ready}"));
    }

    for chunk in payload.chunks(CHUNK_BYTES) {
        sp.write_all(chunk)?;
        let ack = sp.wait_for_prefix("$GAL_", Duration::from_secs(6))?;
        if ack.starts_with("$GAL_ERR") {
            return Err(format!("上传中断: {ack}"));
        }
        if !ack.starts_with("$GAL_ACK") && !ack.starts_with("$GAL_OK") {
            return Err(format!("意外响应: {ack}"));
        }
    }

    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Ok(line) = sp.wait_for_prefix("$GAL_", Duration::from_secs(2)) {
            if line.starts_with("$GAL_OK") {
                return Ok(ok_msg);
            }
            if line.starts_with("$GAL_ERR") {
                return Err(format!("副屏校验失败: {line}"));
            }
        }
    }
    Err("等待副屏写入确认超时".into())
}

/// Streams a converted JPEG buffer to ESP32-P4 `/storage/p<slot>.jpg` using 4KB ACK-paced USB-CDC.
pub fn upload_poster_via_usb(port_name: &str, slot: u8, jpeg: &[u8]) -> Result<String, String> {
    if slot >= 10 || jpeg.len() < 128 || jpeg.len() > 600 * 1024 {
        return Err("无效的海报槽位或体积".into());
    }
    let sha = sha256_bytes_hex(jpeg);
    let begin_cmd = encode_gal_put_cmd(slot, jpeg.len() as u32, &sha);
    stream_gallery_payload_via_usb(
        port_name,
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
    let sha = sha256_bytes_hex(clip);
    let begin_cmd = encode_clip_put_cmd(clip.len() as u32, &sha);
    stream_gallery_payload_via_usb(
        port_name,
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
    sp.write_all(encode_gal_clear_cmd().as_bytes())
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
