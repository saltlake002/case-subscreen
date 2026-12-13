//! Native Rust WASAPI Loopback 32-band FFT + Core Audio Master Volume + Windows SMTC Now Playing.
//! Zero third-party audio crates, zero heap allocations in the FFT hot loop, and automatic
//! 0%-CPU hibernation whenever neither the hardware subscreen nor desktop widget is in AUD mode.

use crate::metrics::{encode_audio_cmd, encode_media_cmd};
use crate::serial_link::LinkSender;
use crate::tray::SharedState;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};

const FFT_N: usize = 1024;
const NUM_BANDS: usize = 32;
const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT_D1: u32 = 0x0000_0003;

#[derive(Clone, Debug)]
pub struct AudioTelemetry {
    pub live: bool,
    pub bands: [u8; NUM_BANDS], // 0..35
    pub peak_l: u8,             // 0..100
    pub peak_r: u8,             // 0..100
    pub volume_pct: u8,         // 0..100
    pub muted: bool,
    pub playing: bool,
    pub pos_sec: u32,
    pub dur_sec: u32,
    pub title: String,
    pub artist: String,
    pub source: String,
    pub cover_bgra: Option<Arc<[u8]>>,
    pub cover_ver: u64,
}

impl PartialEq for AudioTelemetry {
    fn eq(&self, other: &Self) -> bool {
        self.live == other.live
            && self.bands == other.bands
            && self.peak_l == other.peak_l
            && self.peak_r == other.peak_r
            && self.volume_pct == other.volume_pct
            && self.muted == other.muted
            && self.playing == other.playing
            && self.pos_sec == other.pos_sec
            && self.dur_sec == other.dur_sec
            && self.title == other.title
            && self.artist == other.artist
            && self.source == other.source
            && self.cover_ver == other.cover_ver
    }
}

impl Default for AudioTelemetry {
    fn default() -> Self {
        Self {
            live: false,
            bands: [0; NUM_BANDS],
            peak_l: 0,
            peak_r: 0,
            volume_pct: 50,
            muted: false,
            playing: false,
            pos_sec: 0,
            dur_sec: 0,
            title: "AUDIO STANDBY".to_string(),
            artist: "PLAY MEDIA ON PC".to_string(),
            source: "WASAPI".to_string(),
            cover_bgra: None,
            cover_ver: 0,
        }
    }
}

pub enum AudioCmd {
    Action(String),
    SessionLocked(bool),
}

pub struct AudioEngine {
    tx: mpsc::Sender<AudioCmd>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl AudioEngine {
    pub fn start(
        state: Arc<Mutex<SharedState>>,
        link: LinkSender,
        widget: crate::desktop_widget::WidgetHandle,
        stop: Arc<AtomicBool>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop_clone = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            run_audio_thread(state, link, widget, rx, stop_clone);
        });
        Self {
            tx,
            stop,
            worker: Some(worker),
        }
    }

    pub fn send_action(&self, act: String) {
        let _ = self.tx.send(AudioCmd::Action(act));
    }

    pub fn set_session_locked(&self, locked: bool) {
        let _ = self.tx.send(AudioCmd::SessionLocked(locked));
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.worker.take() {
            // A stuck third-party COM provider must not hold process shutdown.
            let deadline = Instant::now() + Duration::from_millis(500);
            while !h.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if h.is_finished() { let _ = h.join(); }
        }
    }
}

// ============================================================================
// Pure-Rust Zero-Alloc 1024-Point Radix-2 FFT + 32-Band Logarithmic Analyzer
// ============================================================================

struct FftWorkspace {
    window: [f32; FFT_N],
    re: [f32; FFT_N],
    im: [f32; FFT_N],
    mags: [f32; FFT_N / 2],
    band_ranges: [(usize, usize); NUM_BANDS],
    band_gain: [f32; NUM_BANDS],
    ring: [f32; FFT_N],
    ring_pos: usize,
    smooth_bands: [f32; NUM_BANDS],
    sample_rate: u32,
}

impl FftWorkspace {
    fn new(sample_rate: u32) -> Self {
        let mut window = [0.0f32; FFT_N];
        for (i, w) in window.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * PI * (i as f32) / ((FFT_N - 1) as f32)).cos());
        }
        let mut ws = Self {
            window,
            re: [0.0; FFT_N],
            im: [0.0; FFT_N],
            mags: [0.0; FFT_N / 2],
            band_ranges: [(1, 2); NUM_BANDS],
            band_gain: [1.0; NUM_BANDS],
            ring: [0.0; FFT_N],
            ring_pos: 0,
            smooth_bands: [0.0; NUM_BANDS],
            sample_rate: 0,
        };
        ws.configure_rate(sample_rate);
        ws
    }

    fn configure_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8000, 192_000);
        if sr == self.sample_rate {
            return;
        }
        self.sample_rate = sr;
        let f_min = 32.0f32;
        let f_max = (sr as f32 * 0.45).min(16_000.0);
        let ratio = (f_max / f_min).powf(1.0 / (NUM_BANDS as f32));
        let bin_hz = (sr as f32) / (FFT_N as f32);
        let max_bin = (FFT_N / 2) - 1;

        let mut prev_hi = 1usize;
        for i in 0..NUM_BANDS {
            let f0 = f_min * ratio.powi(i as i32);
            let f1 = f0 * ratio;
            let mut b0 = (f0 / bin_hz).floor() as usize;
            let mut b1 = (f1 / bin_hz).ceil() as usize;
            if b0 < 1 {
                b0 = 1;
            }
            if b0 < prev_hi && i > 0 {
                // Allow gentle overlap in low bass where bin spacing is ~47Hz
                b0 = b0.max(1);
            }
            if b1 <= b0 {
                b1 = b0 + 1;
            }
            if b1 > max_bin {
                b1 = max_bin;
            }
            prev_hi = b1;
            self.band_ranges[i] = (b0, b1);
            // Gentle perceptual tilt: tame booming sub-bass, lift crisp highs
            let t = i as f32 / (NUM_BANDS - 1) as f32;
            self.band_gain[i] = 0.78 + t * 1.15;
        }
    }

    fn push_sample(&mut self, mono: f32) {
        self.ring[self.ring_pos] = mono;
        self.ring_pos = (self.ring_pos + 1) & (FFT_N - 1);
    }

    fn decay_silence(&mut self) {
        for s in &mut self.ring {
            *s *= 0.6;
        }
    }

    fn compute_bands(&mut self) -> [u8; NUM_BANDS] {
        // Copy circular ring into windowed complex buffer
        for i in 0..FFT_N {
            let s = self.ring[(self.ring_pos + i) & (FFT_N - 1)];
            self.re[i] = s * self.window[i];
            self.im[i] = 0.0;
        }
        fft_radix2_inplace(&mut self.re, &mut self.im);

        let inv_n = 2.0 / (FFT_N as f32);
        for k in 0..(FFT_N / 2) {
            self.mags[k] = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt() * inv_n;
        }

        let mut out = [0u8; NUM_BANDS];
        for i in 0..NUM_BANDS {
            let (b0, b1) = self.band_ranges[i];
            let mut peak = 0.0f32;
            let mut sum = 0.0f32;
            let count = (b1 - b0).max(1) as f32;
            for k in b0..b1 {
                let m = self.mags[k];
                if m > peak {
                    peak = m;
                }
                sum += m;
            }
            let avg = sum / count;
            let amp = (peak * 0.65 + avg * 0.35) * self.band_gain[i];
            // Convert linear magnitude to perceptual dB scale (-58 dB .. -4 dB -> 0..1)
            let norm = if amp <= 1e-4 {
                0.0
            } else {
                let db = 20.0 * amp.log10();
                ((db + 58.0) / 54.0).clamp(0.0, 1.0)
            };
            // Light temporal smoothing on host so 30Hz packets feel rock-solid
            let cur = &mut self.smooth_bands[i];
            if norm > *cur {
                *cur = *cur * 0.25 + norm * 0.75;
            } else {
                *cur = *cur * 0.55 + norm * 0.45;
            }
            if *cur < 0.015 {
                *cur = 0.0;
            }
            out[i] = (*cur * 35.0).round().clamp(0.0, 35.0) as u8;
        }
        out
    }
}

fn fft_radix2_inplace(re: &mut [f32; FFT_N], im: &mut [f32; FFT_N]) {
    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..FFT_N {
        let mut bit = FFT_N >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // Cooley-Tukey iterative butterfly
    let mut len = 2usize;
    while len <= FFT_N {
        let half = len >> 1;
        let ang = -2.0 * PI / (len as f32);
        let wlen_r = ang.cos();
        let wlen_i = ang.sin();
        let mut i = 0usize;
        while i < FFT_N {
            let mut wr = 1.0f32;
            let mut wi = 0.0f32;
            for k in 0..half {
                let u_r = re[i + k];
                let u_i = im[i + k];
                let v_r = re[i + k + half] * wr - im[i + k + half] * wi;
                let v_i = re[i + k + half] * wi + im[i + k + half] * wr;
                re[i + k] = u_r + v_r;
                im[i + k] = u_i + v_i;
                re[i + k + half] = u_r - v_r;
                im[i + k + half] = u_i - v_i;
                let next_wr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = next_wr;
            }
            i += len;
        }
        len <<= 1;
    }
}

// ============================================================================
// WASAPI Loopback + Master Endpoint Volume
// ============================================================================

#[derive(Clone, Copy)]
enum SampleFmt {
    Float32,
    Pcm16,
}

struct WasapiCapture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    volume: Option<IAudioEndpointVolume>,
    channels: usize,
    sample_rate: u32,
    fmt: SampleFmt,
}

impl WasapiCapture {
    unsafe fn open_default() -> Option<Self> {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let volume = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok();
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;

        let mix_ptr = client.GetMixFormat().ok()?;
        if mix_ptr.is_null() {
            return None;
        }
        let wf = *mix_ptr;
        let channels = (wf.nChannels as usize).max(1);
        let sample_rate = wf.nSamplesPerSec.max(8000);
        let fmt = if wf.wFormatTag == WAVE_FORMAT_IEEE_FLOAT && wf.wBitsPerSample == 32 {
            SampleFmt::Float32
        } else if wf.wFormatTag == WAVE_FORMAT_PCM && wf.wBitsPerSample == 16 {
            SampleFmt::Pcm16
        } else if wf.wFormatTag == WAVE_FORMAT_EXTENSIBLE && wf.cbSize >= 22 {
            let ext = *(mix_ptr as *const WAVEFORMATEXTENSIBLE);
            if ext.SubFormat.data1 == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT_D1 && wf.wBitsPerSample == 32 {
                SampleFmt::Float32
            } else if wf.wBitsPerSample == 16 {
                SampleFmt::Pcm16
            } else {
                CoTaskMemFree(Some(mix_ptr as *const _));
                return None;
            }
        } else {
            CoTaskMemFree(Some(mix_ptr as *const _));
            return None;
        };

        // 100ms ring buffer (1000000 * 100ns)
        let init_res = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            1_000_000,
            0,
            mix_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_ptr as *const _));
        init_res.ok()?;

        let capture: IAudioCaptureClient = client.GetService().ok()?;
        client.Start().ok()?;

        Some(Self {
            client,
            capture,
            volume,
            channels,
            sample_rate,
            fmt,
        })
    }

    unsafe fn drain_into(&self, ws: &mut FftWorkspace) -> Result<(u8, u8, bool), ()> {
        let mut sum_sq_l = 0.0f64;
        let mut sum_sq_r = 0.0f64;
        let mut total_frames = 0usize;

        loop {
            let pkt_len = self.capture.GetNextPacketSize().map_err(|_| ())?;
            if pkt_len == 0 {
                break;
            }
            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames = 0u32;
            let mut flags = 0u32;
            self.capture
                .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                .map_err(|_| ())?;

            let silent = (flags & 0x2) != 0 || data_ptr.is_null(); // AUDCLNT_BUFFERFLAGS_SILENT
            let nf = num_frames as usize;
            if silent {
                for _ in 0..nf.min(FFT_N) {
                    ws.push_sample(0.0);
                }
            } else {
                match self.fmt {
                    SampleFmt::Float32 => {
                        let floats = std::slice::from_raw_parts(
                            data_ptr as *const f32,
                            nf * self.channels,
                        );
                        for f in 0..nf {
                            let base = f * self.channels;
                            let l = floats[base];
                            let r = if self.channels > 1 { floats[base + 1] } else { l };
                            sum_sq_l += (l as f64) * (l as f64);
                            sum_sq_r += (r as f64) * (r as f64);
                            ws.push_sample(0.5 * (l + r));
                        }
                    }
                    SampleFmt::Pcm16 => {
                        let ints = std::slice::from_raw_parts(
                            data_ptr as *const i16,
                            nf * self.channels,
                        );
                        let inv = 1.0f32 / 32768.0;
                        for f in 0..nf {
                            let base = f * self.channels;
                            let l = ints[base] as f32 * inv;
                            let r = if self.channels > 1 { ints[base + 1] as f32 * inv } else { l };
                            sum_sq_l += (l as f64) * (l as f64);
                            sum_sq_r += (r as f64) * (r as f64);
                            ws.push_sample(0.5 * (l + r));
                        }
                    }
                }
            }
            total_frames += nf;
            let _ = self.capture.ReleaseBuffer(num_frames);
        }

        if total_frames == 0 {
            ws.decay_silence();
            return Ok((0, 0, false));
        }

        let rms_l = (sum_sq_l / total_frames as f64).sqrt() as f32;
        let rms_r = (sum_sq_r / total_frames as f64).sqrt() as f32;
        Ok((rms_to_vu(rms_l), rms_to_vu(rms_r), true))
    }

    unsafe fn read_volume(&self) -> (u8, bool) {
        let Some(v) = &self.volume else {
            return (50, false);
        };
        let pct = v
            .GetMasterVolumeLevelScalar()
            .map(|s| (s * 100.0).round().clamp(0.0, 100.0) as u8)
            .unwrap_or(50);
        let muted = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        (pct, muted)
    }
}

impl Drop for WasapiCapture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

fn rms_to_vu(rms: f32) -> u8 {
    if rms <= 1e-4 {
        return 0;
    }
    // Map -48 dB .. -1 dB to 0..100
    let db = 20.0 * rms.log10();
    (((db + 48.0) / 47.0) * 100.0).round().clamp(0.0, 100.0) as u8
}

// ============================================================================
// Windows SMTC Now Playing + Touch Transport & Volume Control
// ============================================================================

fn friendly_source_name(app_id: &str) -> String {
    let low = app_id.to_ascii_lowercase();
    if low.contains("spotify") {
        "SPOTIFY".into()
    } else if low.contains("cloudmusic") || low.contains("netease") {
        "NETEASE".into()
    } else if low.contains("qqmusic") {
        "QQ MUSIC".into()
    } else if low.contains("apple") || low.contains("itunes") {
        "APPLE MUSIC".into()
    } else if low.contains("chrome") {
        "CHROME".into()
    } else if low.contains("msedge") || low.contains("edge") {
        "EDGE".into()
    } else if low.contains("firefox") {
        "FIREFOX".into()
    } else if low.contains("vlc") {
        "VLC".into()
    } else if low.contains("foobar") {
        "FOOBAR2000".into()
    } else if low.contains("potplayer") {
        "POTPLAYER".into()
    } else if low.contains("bilibili") {
        "BILIBILI".into()
    } else if low.contains("music.ui") || low.contains("zunemusic") {
        "MEDIA PLAYER".into()
    } else {
        let base = app_id
            .rsplit(|c| c == '\\' || c == '/' || c == '!')
            .next()
            .unwrap_or(app_id)
            .trim_end_matches(".exe")
            .trim_end_matches(".EXE");
        let clean: String = base
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-')
            .take(14)
            .collect();
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            "MEDIA".into()
        } else {
            trimmed.to_ascii_uppercase()
        }
    }
}

struct MediaPollResult {
    playing: bool,
    pos_sec: u32,
    dur_sec: u32,
    title: String,
    artist: String,
    source: String,
}

// Avoid WinRT's unbounded .get() on the WASAPI worker.
fn media_result<T: windows::core::RuntimeType + 'static>(
    op: windows::Foundation::IAsyncOperation<T>, stop: &AtomicBool,
) -> Option<T> {
    use windows::Foundation::AsyncStatus;
    let deadline = Instant::now() + Duration::from_millis(350);
    loop {
        if stop.load(Ordering::Acquire) || Instant::now() >= deadline {
            let _ = op.Cancel();
            return None;
        }
        match op.Status().ok()? {
            AsyncStatus::Completed => return op.GetResults().ok(),
            AsyncStatus::Started => thread::sleep(Duration::from_millis(5)),
            _ => return None,
        }
    }
}

fn poll_smtc(stop: &AtomicBool, mgr: &Option<GlobalSystemMediaTransportControlsSessionManager>) -> Option<MediaPollResult> {
    let mgr = mgr.as_ref()?;
    let session = mgr.GetCurrentSession().ok()?;
    let source = session
        .SourceAppUserModelId()
        .map(|s| friendly_source_name(&s.to_string_lossy()))
        .unwrap_or_else(|_| "MEDIA".into());

    let playing = session
        .GetPlaybackInfo()
        .and_then(|pi| pi.PlaybackStatus())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (pos_sec, dur_sec) = session
        .GetTimelineProperties()
        .map(|tl| {
            let pos = tl.Position().map(|t| (t.Duration.max(0) / 10_000_000) as u32).unwrap_or(0);
            let dur = tl.EndTime().map(|t| (t.Duration.max(0) / 10_000_000) as u32).unwrap_or(0);
            (pos, dur)
        })
        .unwrap_or((0, 0));

    let (title, artist) = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| media_result(op, &stop))
        .map(|props| {
            let t = props.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
            let a = props.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();
            (t.trim().to_string(), a.trim().to_string())
        })
        .unwrap_or_default();

    Some(MediaPollResult {
        playing,
        pos_sec,
        dur_sec,
        title: if title.is_empty() {
            if playing { "NOW PLAYING".into() } else { "AUDIO STANDBY".into() }
        } else {
            title
        },
        artist: if artist.is_empty() { source.clone() } else { artist },
        source,
    })
}

/// Fetches current SMTC album cover thumbnail bytes and converts them to 144x144 JPEG + 144x144 BGRA.
fn poll_smtc_cover_art(
    stop: &AtomicBool,
    mgr: &Option<GlobalSystemMediaTransportControlsSessionManager>,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let mgr = mgr.as_ref()?;
    let session = mgr.GetCurrentSession().ok()?;
    let props = media_result(session.TryGetMediaPropertiesAsync().ok()?, stop)?;
    let thumb_ref = props.Thumbnail().ok()?;
    let stream = media_result(thumb_ref.OpenReadAsync().ok()?, stop)?;
    let size = stream.Size().ok()? as usize;
    if size < 64 || size > 6 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let load = reader.LoadAsync(size as u32).ok()?;
    let op = windows::core::Interface::cast::<windows::Foundation::IAsyncOperation<u32>>(&load).ok()?;
    let loaded = media_result(op, stop)? as usize;
    if loaded < 64 {
        return None;
    }
    let mut raw = vec![0u8; loaded];
    reader.ReadBytes(&mut raw).ok()?;
    crate::gallery_upload::convert_cover_art_bytes(&raw)
}

/// Pure-GDI zero-bloat 216x72 A4 anti-aliased rasterizer for CJK/Unicode track title + artist.
/// Never loads Direct2D/WARP; uses Microsoft YaHei UI so Chinese/Japanese/Korean render razor-sharp on ESP32-P4.
pub fn rasterize_now_playing_a4(title: &str, artist: &str) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
        SelectObject, SetBkMode, SetTextColor, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
        DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_BOLD, FW_NORMAL,
        OUT_TT_PRECIS, TRANSPARENT,
    };

    const W: usize = 216;
    const H: usize = 72;
    unsafe {
        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        if hdc.is_null() {
            return None;
        }
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: W as i32,
            biHeight: -(H as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if hbm.is_null() || bits.is_null() {
            DeleteDC(hdc);
            return None;
        }
        let old_bm = SelectObject(hdc, hbm);
        std::ptr::write_bytes(bits as *mut u8, 0, W * H * 4);
        SetBkMode(hdc, TRANSPARENT as i32);

        let face: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
        let f_title = CreateFontW(
            -22, 0, 0, 0, FW_BOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
            OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32,
            DEFAULT_PITCH as u32, face.as_ptr(),
        );
        let f_artist = CreateFontW(
            -15, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
            OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32,
            DEFAULT_PITCH as u32, face.as_ptr(),
        );

        let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;

        if !f_title.is_null() {
            let old_f = SelectObject(hdc, f_title);
            SetTextColor(hdc, 0x00FF_FFFF);
            let mut rc = RECT { left: 0, top: 2, right: W as i32, bottom: 38 };
            let mut tw: Vec<u16> = title.encode_utf16().collect();
            if !tw.is_empty() {
                DrawTextW(hdc, tw.as_mut_ptr(), tw.len() as i32, &mut rc, flags);
            }
            SelectObject(hdc, old_f);
            DeleteObject(f_title);
        }

        if !f_artist.is_null() {
            let old_f = SelectObject(hdc, f_artist);
            // Slightly softer alpha (72% luminance) for artist subtitle hierarchy
            SetTextColor(hdc, 0x00B8_B8B8);
            let mut rc = RECT { left: 0, top: 40, right: W as i32, bottom: 70 };
            let mut aw: Vec<u16> = artist.encode_utf16().collect();
            if !aw.is_empty() {
                DrawTextW(hdc, aw.as_mut_ptr(), aw.len() as i32, &mut rc, flags);
            }
            SelectObject(hdc, old_f);
            DeleteObject(f_artist);
        }

        let px = std::slice::from_raw_parts(bits as *const u8, W * H * 4);
        let mut a4 = vec![0u8; (W * H) / 2];
        for i in 0..((W * H) / 2) {
            let p0 = i * 8;
            let l0 = ((px[p0] as u16 + px[p0 + 1] as u16 + px[p0 + 2] as u16) / 3) as u8;
            let p1 = p0 + 4;
            let l1 = ((px[p1] as u16 + px[p1 + 1] as u16 + px[p1 + 2] as u16) / 3) as u8;
            let n0 = ((l0 as u16 + 8) / 17).min(15) as u8;
            let n1 = ((l1 as u16 + 8) / 17).min(15) as u8;
            a4[i] = (n0 << 4) | n1;
        }

        SelectObject(hdc, old_bm);
        DeleteObject(hbm);
        DeleteDC(hdc);
        Some(a4)
    }
}

fn send_media_vk(vk: VIRTUAL_KEY) {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn execute_action(
    stop: &AtomicBool,
    act: &str,
    smtc: &Option<GlobalSystemMediaTransportControlsSessionManager>,
    cap: &Option<WasapiCapture>,
) {
    match act {
        "MEDIA_PREV" => {
            let ok = smtc
                .as_ref()
                .and_then(|m| m.GetCurrentSession().ok())
                .and_then(|s| s.TrySkipPreviousAsync().ok())
                .and_then(|op| media_result(op, &stop))
                .unwrap_or(false);
            if !ok && !stop.load(Ordering::Acquire) {
                send_media_vk(VK_MEDIA_PREV_TRACK);
            }
        }
        "MEDIA_PLAY_PAUSE" => {
            let ok = smtc
                .as_ref()
                .and_then(|m| m.GetCurrentSession().ok())
                .and_then(|s| s.TryTogglePlayPauseAsync().ok())
                .and_then(|op| media_result(op, &stop))
                .unwrap_or(false);
            if !ok && !stop.load(Ordering::Acquire) {
                send_media_vk(VK_MEDIA_PLAY_PAUSE);
            }
        }
        "MEDIA_NEXT" => {
            let ok = smtc
                .as_ref()
                .and_then(|m| m.GetCurrentSession().ok())
                .and_then(|s| s.TrySkipNextAsync().ok())
                .and_then(|op| media_result(op, &stop))
                .unwrap_or(false);
            if !ok && !stop.load(Ordering::Acquire) {
                send_media_vk(VK_MEDIA_NEXT_TRACK);
            }
        }
        "VOL_MUTE" => unsafe {
            let vol = cap
                .as_ref()
                .and_then(|c| c.volume.clone())
                .or_else(|| open_default_volume());
            if let Some(v) = vol {
                let cur = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let _ = v.SetMute(!cur, std::ptr::null());
            }
        },
        _ => {
            if let Some(rest) = act.strip_prefix("VOL_SET,") {
                if let Ok(pct) = rest.trim().parse::<u8>() {
                    let clamped = pct.min(100);
                    unsafe {
                        let vol = cap
                            .as_ref()
                            .and_then(|c| c.volume.clone())
                            .or_else(|| open_default_volume());
                        if let Some(v) = vol {
                            let _ = v.SetMasterVolumeLevelScalar(
                                (clamped as f32) / 100.0,
                                std::ptr::null(),
                            );
                            if clamped > 0 {
                                let _ = v.SetMute(false, std::ptr::null());
                            }
                        }
                    }
                }
            }
        }
    }
}

unsafe fn open_default_volume() -> Option<IAudioEndpointVolume> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
    device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
}

fn wire_ascii_or_fallback(raw: &str, max_len: usize, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| c.is_ascii() && !c.is_ascii_control() && c != '|' && c != '*' && c != '$' && c != ',')
        .take(max_len)
        .collect();
    let trimmed = cleaned.trim();
    let alnum = trimmed.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    if alnum >= 2 {
        trimmed.to_string()
    } else {
        fallback.to_string()
    }
}

// ============================================================================
// Dedicated Low-Overhead Background Thread
// ============================================================================

fn run_audio_thread(
    state: Arc<Mutex<SharedState>>,
    link: LinkSender,
    widget: crate::desktop_widget::WidgetHandle,
    rx: mpsc::Receiver<AudioCmd>,
    stop: Arc<AtomicBool>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let mut smtc: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut next_smtc_init = Instant::now();
    let mut next_smtc_poll = Instant::now();
    let mut cap: Option<WasapiCapture> = None;
    let mut next_cap_retry = Instant::now();
    let mut ws = FftWorkspace::new(48_000);
    let mut session_locked = false;
    let mut last_media_wire = String::new();
    let mut last_track_key = String::new();
    let mut last_usb_connected = false;
    let mut cached_art_jpg: Option<Arc<[u8]>> = None;
    let mut cached_art_bgra: Option<Arc<[u8]>> = None;
    let mut cached_art_ver: u64 = 0;
    let mut cached_np_a4: Option<Arc<[u8]>> = None;
    let mut next_idle_smtc = Instant::now();
    let mut latest_media = MediaPollResult {
        playing: false,
        pos_sec: 0,
        dur_sec: 0,
        title: "AUDIO STANDBY".into(),
        artist: "PLAY MEDIA ON PC".into(),
        source: "WASAPI".into(),
    };

    while !stop.load(Ordering::Acquire) {
        // 1. Drain any pending commands from touchscreen or session lock
        let mut force_media_poll = false;
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                AudioCmd::SessionLocked(locked) => {
                    session_locked = locked;
                    if locked {
                        cap = None;
                    }
                }
                AudioCmd::Action(act) => {
                    if smtc.is_none() && Instant::now() >= next_smtc_init {
                        smtc = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                            .ok()
                            .and_then(|op| media_result(op, &stop));
                        next_smtc_init = Instant::now() + Duration::from_secs(5);
                    }
                    execute_action(&stop, &act, &smtc, &cap);
                    force_media_poll = true;
                }
            }
        }

        // 2. Check if AUD mode is actually visible on either USB hardware or Desktop widget
        let (want_audio, usb_connected, widget_on_aud, auto_pilot) = {
            let st = state.lock().unwrap_or_else(|e| e.into_inner());
            let usb_on_aud = st.connected_port.is_some() && st.device_mode == 1;
            let desk_on_aud = st.widget_visible && st.widget_page == 1;
            (
                !session_locked && (usb_on_aud || desk_on_aud),
                st.connected_port.is_some(),
                desk_on_aud,
                st.auto_pilot,
            )
        };

        if !want_audio {
            // Release WASAPI capture so idle CPU usage stays 0.0%
            cap = None;
            if !usb_connected {
                last_usb_connected = false;
            }
            // When Auto-Pilot is enabled, gently check SMTC playing status every 2s (no WASAPI)
            if auto_pilot && !session_locked && Instant::now() >= next_idle_smtc {
                next_idle_smtc = Instant::now() + Duration::from_secs(2);
                if smtc.is_none() && Instant::now() >= next_smtc_init {
                    smtc = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                        .ok()
                        .and_then(|op| media_result(op, &stop));
                    next_smtc_init = Instant::now() + Duration::from_secs(10);
                }
                let playing = poll_smtc(&stop, &smtc).map(|m| m.playing).unwrap_or(false);
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.audio.playing = playing;
            }
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(AudioCmd::SessionLocked(locked)) => session_locked = locked,
                Ok(AudioCmd::Action(act)) => {
                    execute_action(&stop, &act, &smtc, &cap);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            continue;
        }

        let now = Instant::now();
        let usb_just_connected = usb_connected && !last_usb_connected;
        last_usb_connected = usb_connected;

        // 3. Lazy-open SMTC manager & poll Now Playing (~1Hz)
        if smtc.is_none() && now >= next_smtc_init {
            smtc = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .ok()
                .and_then(|op| media_result(op, &stop));
            next_smtc_init = now + Duration::from_secs(10);
        }
        if force_media_poll || usb_just_connected || now >= next_smtc_poll {
            next_smtc_poll = now + Duration::from_millis(900);
            if let Some(m) = poll_smtc(&stop, &smtc) {
                latest_media = m;
            } else {
                latest_media.playing = false;
                latest_media.pos_sec = 0;
                latest_media.dur_sec = 0;
                latest_media.title = "AUDIO STANDBY".into();
                latest_media.artist = "PLAY MEDIA ON PC".into();
                latest_media.source = "WASAPI".into();
            }

            let track_key = format!("{}|{}|{}", latest_media.title, latest_media.artist, latest_media.source);
            let track_changed = track_key != last_track_key;
            if track_changed {
                last_track_key = track_key;
                // Extract album cover art ONLY on track change
                if latest_media.title != "AUDIO STANDBY" {
                    if let Some((jpg, bgra)) = poll_smtc_cover_art(&stop, &smtc) {
                        cached_art_jpg = Some(Arc::from(jpg));
                        cached_art_bgra = Some(Arc::from(bgra));
                    } else {
                        cached_art_jpg = None;
                        cached_art_bgra = None;
                    }
                } else {
                    cached_art_jpg = None;
                    cached_art_bgra = None;
                }
                cached_art_ver = cached_art_ver.wrapping_add(1);

                // Rasterize CJK/Unicode bitmap ONLY when title or artist contains non-ASCII
                let has_non_ascii = !latest_media.title.is_ascii() || !latest_media.artist.is_ascii();
                if has_non_ascii && latest_media.title != "AUDIO STANDBY" {
                    cached_np_a4 = rasterize_now_playing_a4(&latest_media.title, &latest_media.artist)
                        .map(Arc::from);
                } else {
                    cached_np_a4 = None;
                }
            }

            let fallback_title = if latest_media.playing {
                format!("PLAYING // {}", latest_media.source)
            } else {
                "AUDIO STANDBY".to_string()
            };
            let wire_title = wire_ascii_or_fallback(&latest_media.title, 56, &fallback_title);
            let wire_artist = wire_ascii_or_fallback(&latest_media.artist, 40, &latest_media.source);
            let media_cmd = encode_media_cmd(
                latest_media.playing,
                latest_media.pos_sec,
                latest_media.dur_sec,
                &wire_title,
                &wire_artist,
                &latest_media.source,
            );
            if usb_connected && (media_cmd != last_media_wire || force_media_poll || usb_just_connected) {
                last_media_wire = media_cmd.clone();
                link.publish_media(Arc::from(media_cmd));
            }
            if usb_connected && (track_changed || usb_just_connected) {
                link.publish_art(cached_art_jpg.clone());
                link.publish_np_bmp(cached_np_a4.clone().map(|b| (216u16, 72u16, b)));
            }
        }

        // 4. Open or drain WASAPI Loopback capture (~30Hz)
        if cap.is_none() && now >= next_cap_retry {
            cap = unsafe { WasapiCapture::open_default() };
            if let Some(c) = &cap {
                ws.configure_rate(c.sample_rate);
            } else {
                next_cap_retry = now + Duration::from_secs(2);
            }
        }

        let (bands, peak_l, peak_r, vol_pct, muted, live) = if let Some(c) = &cap {
            let drain = unsafe { c.drain_into(&mut ws) };
            match drain {
                Ok((pl, pr, _got_audio)) => {
                    let bands = ws.compute_bands();
                    let (vol, m) = unsafe { c.read_volume() };
                    (bands, pl, pr, vol, m, true)
                }
                Err(()) => {
                    // Default audio endpoint changed (e.g. headset <-> speakers); re-acquire next tick
                    cap = None;
                    next_cap_retry = now + Duration::from_millis(200);
                    ([0; NUM_BANDS], 0, 0, 50, false, false)
                }
            }
        } else {
            let (vol, m) = unsafe {
                open_default_volume()
                    .map(|v| {
                        let p = v
                            .GetMasterVolumeLevelScalar()
                            .map(|s| (s * 100.0).round().clamp(0.0, 100.0) as u8)
                            .unwrap_or(50);
                        let mu = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        (p, mu)
                    })
                    .unwrap_or((50, false))
            };
            ([0; NUM_BANDS], 0, 0, vol, m, false)
        };

        // 5. Publish to SharedState, USB Link, and Desktop Widget
        {
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.audio = AudioTelemetry {
                live,
                bands,
                peak_l,
                peak_r,
                volume_pct: vol_pct,
                muted,
                playing: latest_media.playing,
                pos_sec: latest_media.pos_sec,
                dur_sec: latest_media.dur_sec,
                title: latest_media.title.clone(),
                artist: latest_media.artist.clone(),
                source: latest_media.source.clone(),
                cover_bgra: cached_art_bgra.clone(),
                cover_ver: cached_art_ver,
            };
        }

        if usb_connected {
            let frame = encode_audio_cmd(&bands, peak_l, peak_r, vol_pct, muted);
            link.publish_audio(Arc::from(frame));
        }
        if widget_on_aud {
            widget.notify_sample();
        }

        thread::sleep(Duration::from_millis(33));
    }

    drop(cap);
    drop(smtc);
    unsafe {
        CoUninitialize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_1khz_sine_peak() {
        let mut ws = FftWorkspace::new(48_000);
        let freq = 1000.0f32;
        for i in 0..FFT_N {
            let s = (2.0 * PI * freq * (i as f32) / 48_000.0).sin() * 0.6;
            ws.push_sample(s);
        }
        let bands = ws.compute_bands();
        let (max_idx, &max_val) = bands
            .iter()
            .enumerate()
            .max_by_key(|&(_, v)| v)
            .unwrap();
        assert!(max_val >= 20, "expected strong 1kHz band, got {max_val} at band {max_idx}");
        assert!(
            (14..=21).contains(&max_idx),
            "expected 1kHz peak around mid bands 14..21, got {max_idx}"
        );
    }

    #[test]
    fn friendly_source_maps_known_players() {
        assert_eq!(friendly_source_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "SPOTIFY");
        assert_eq!(friendly_source_name("cloudmusic.exe"), "NETEASE");
        assert_eq!(friendly_source_name("chrome.exe"), "CHROME");
    }

    #[test]
    fn wire_ascii_fallback_protects_montserrat() {
        assert_eq!(wire_ascii_or_fallback("Instant Crush", 40, "FALLBACK"), "Instant Crush");
        assert_eq!(wire_ascii_or_fallback("晴天 - 周杰伦", 40, "PLAYING // NETEASE"), "PLAYING // NETEASE");
    }

    #[test]
    fn gdi_cjk_rasterizer_produces_valid_a4_bitmap() {
        let bmp = rasterize_now_playing_a4("夜曲 · Nocturne", "周杰伦 · Jay Chou").unwrap();
        assert_eq!(bmp.len(), (216 * 72) / 2);
        let lit_bytes = bmp.iter().filter(|&&b| b != 0).count();
        assert!(lit_bytes > 200, "expected rendered CJK glyph pixels, got only {lit_bytes} non-zero bytes");
    }
}

#[test]
fn shutdown_does_not_wait_forever_on_a_provider() {
    let (tx, _rx) = mpsc::channel();
    let (release, stuck) = mpsc::channel::<()>();
    let worker = thread::spawn(move || { let _ = stuck.recv_timeout(Duration::from_secs(5)); });
    let stop = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    drop(AudioEngine { tx, stop: stop.clone(), worker: Some(worker) });
    assert!(stop.load(Ordering::Acquire));
    assert!(start.elapsed() < Duration::from_secs(2));
    let _ = release.send(());
}
