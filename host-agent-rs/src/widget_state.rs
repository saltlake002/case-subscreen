use crate::metrics::Metrics;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use std::sync::{Condvar, OnceLock};
use std::time::{Duration, Instant};

struct Preferences {
    value: WidgetPrefs,
    dirty_since: Option<Instant>,
    last_change: Instant,
    stopping: bool,
    next_retry: Option<Instant>,
    writer: Option<std::thread::JoinHandle<()>>,
}
pub static SAVE_FAILED:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
static PREFS: OnceLock<(Mutex<Preferences>, Condvar)> = OnceLock::new();
fn preferences() -> &'static (Mutex<Preferences>, Condvar) {
    PREFS.get_or_init(|| (Mutex::new(Preferences {
        value: WidgetPrefs::load_unlocked(), dirty_since: None,
        last_change: Instant::now(), stopping: false, next_retry:None, writer: None,
    }), Condvar::new()))
}
fn write_preferences() {
    let (lock, wake) = preferences();
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut backoff=Duration::from_secs(1);
    loop {
        if let Some(first) = state.dirty_since {
            let deadline = (first + Duration::from_secs(2)).min(state.last_change + Duration::from_millis(400));
            let deadline=state.next_retry.map_or(deadline,|retry|deadline.max(retry));
            if !state.stopping && Instant::now() < deadline {
                state = wake.wait_timeout(state, deadline.saturating_duration_since(Instant::now())).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            let prefs = state.value.clone();
            state.dirty_since = None;
            drop(state);
            let result = prefs.write_all_unlocked();
            state = lock.lock().unwrap_or_else(|e| e.into_inner());
            SAVE_FAILED.store(result.is_err(),std::sync::atomic::Ordering::Release);
            if let Err(error)=result {
                if state.stopping {
                    eprintln!("配置保存失败：{error}");
                    break;
                }
                state.next_retry=Some(Instant::now()+backoff);
                backoff=(backoff*2).min(Duration::from_secs(60));
                state.dirty_since.get_or_insert(Instant::now());
                state.last_change = Instant::now();
            } else { state.next_retry=None; backoff=Duration::from_secs(1); }
        } else if state.stopping { break }
        else { state = wake.wait(state).unwrap_or_else(|e| e.into_inner()); }
    }
}
pub fn flush_on_exit() {
    if let Some((lock, wake)) = PREFS.get() {
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.stopping = true;
        wake.notify_one();
        let thread = state.writer.take();
        drop(state);
        if let Some(t) = thread { let _ = t.join(); }
    }
}

pub const LOGICAL_W: f32 = 440.0;
pub const LOGICAL_H: f32 = 1920.0;
pub const HEADER_H: f32 = 0.0;
pub const FOOTER_H: f32 = 76.0;
pub const CONTENT_H: f32 = LOGICAL_H - HEADER_H - FOOTER_H; // 1844.0
pub const HISTORY_LEN: usize = 60;

pub const ACCENT_PRESETS: [(u32, &str); 5] = [
    (0xE52521, "LEICA RED"),
    (0xF59E0B, "BRAUN AMBER"),
    (0xF5F5F3, "TITANIUM WHITE"),
    (0x38BDF8, "COBALT"),
    (0x22C55E, "PHOSPHOR"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetPrefs {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub page: u8,        // 0=MON, 1=AUD, 2=GAL, 3=PAD, 4=LIF (desktop widget mode)
    pub mode: u8,        // 0=MON, 1=AUD, 2=GAL, 3=PAD, 4=LIF (synced dock mode)
    pub active_face: u8, // 0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS (inside MON)
    pub brightness: u8,
    pub opacity: u8, // 65..100 (%)
    pub topmost: bool,
    pub click_through: bool,
    pub has_saved_pos: bool,
    pub accent_rgb: u32,
    pub light_theme: bool,
    pub rot180: bool,
    pub cpu_alert_c: u8,
    pub gpu_alert_c: u8,
    pub taskbar_enabled: bool,
    pub taskbar_x: i32,
    pub taskbar_style: u8, // 0=GLASS PIXEL, 1=OBSIDIAN BAY, 2=CRT MATRIX
    pub taskbar_compact: bool,
    pub taskbar_locked: bool,
    pub taskbar_hide_fullscreen: bool,
    pub auto_pilot: bool,
    pub idle_timeout_sec: u16,
    pub pad_profile: u8, // 0=WORK, 1=GAMING, 2=CREATOR
}

impl Default for WidgetPrefs {
    fn default() -> Self {
        Self {
            x: 60,
            y: 48,
            width: 216, // 216 x 943 exact 440:1920
            page: 0,
            mode: 0,
            active_face: 0,
            brightness: 100,
            opacity: 100,
            topmost: true,
            click_through: false,
            has_saved_pos: false,
            accent_rgb: 0xE52521,
            light_theme: false,
            rot180: false,
            cpu_alert_c: 82,
            gpu_alert_c: 82,
            taskbar_enabled: true,
            taskbar_x: -1,
            taskbar_style: 0,
            taskbar_compact: false,
            taskbar_locked: false,
            taskbar_hide_fullscreen: true,
            auto_pilot: false,
            idle_timeout_sec: 180,
            pad_profile: 0,
        }
    }
}

impl WidgetPrefs {
    pub fn height_for_width(w: i32) -> i32 {
        ((w as f64) * (LOGICAL_H as f64) / (LOGICAL_W as f64)).round() as i32
    }

    fn config_path() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        let mut p = PathBuf::from(base);
        p.push("CaseSubscreen");
        p.push("widget.ini");
        Some(p)
    }

    pub fn load() -> Self {
        preferences().0.lock().unwrap_or_else(|e| e.into_inner()).value.clone()
    }

    pub fn update(change: impl FnOnce(&mut WidgetPrefs)) -> Self {
        let (lock,wake) = preferences();
        let mut state=lock.lock().unwrap_or_else(|e| e.into_inner());
        let before=state.value.clone();
        change(&mut state.value);
        if before != state.value {
            let now=Instant::now();
            state.dirty_since.get_or_insert(now);
            state.last_change=now;
            if state.writer.is_none() { state.writer=Some(std::thread::spawn(write_preferences)); }
            wake.notify_one();
        }
        state.value.clone()
    }

    fn load_unlocked() -> Self {
        let mut prefs = Self::default();
        let Some(path) = Self::config_path() else {
            return prefs;
        };
        let Ok(txt) = fs::read_to_string(path) else {
            return prefs;
        };
        for line in txt.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            match k {
                "x" => {
                    if let Ok(n) = v.parse::<i32>() {
                        prefs.x = n;
                        prefs.has_saved_pos = true;
                    }
                }
                "y" => {
                    if let Ok(n) = v.parse::<i32>() {
                        prefs.y = n;
                        prefs.has_saved_pos = true;
                    }
                }
                "width" => {
                    if let Ok(n) = v.parse::<i32>() {
                        prefs.width = n.clamp(150, 420);
                    }
                }
                "active_face" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.active_face = n.min(3);
                    }
                }
                "mode" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.mode = n.min(4);
                        prefs.page = prefs.mode;
                    }
                }
                "brightness" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.brightness = n.clamp(15, 100);
                    }
                }
                "opacity" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.opacity = n.clamp(55, 100);
                    }
                }
                "topmost" => prefs.topmost = v == "1" || v.eq_ignore_ascii_case("true"),
                "accent_rgb" => {
                    if let Ok(n) = u32::from_str_radix(v.trim_start_matches("0x"), 16) {
                        prefs.accent_rgb = n & 0x00FF_FFFF;
                    }
                }
                "light_theme" => prefs.light_theme = v == "1" || v.eq_ignore_ascii_case("true"),
                "rot180" => prefs.rot180 = v == "1" || v.eq_ignore_ascii_case("true"),
                "cpu_alert_c" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.cpu_alert_c = n.clamp(60, 100);
                    }
                }
                "gpu_alert_c" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.gpu_alert_c = n.clamp(60, 100);
                    }
                }
                "taskbar_enabled" => prefs.taskbar_enabled = v == "1" || v.eq_ignore_ascii_case("true"),
                "taskbar_x" => {
                    if let Ok(n) = v.parse::<i32>() {
                        prefs.taskbar_x = n;
                    }
                }
                "taskbar_style" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.taskbar_style = n.min(2);
                    }
                }
                "taskbar_compact" => prefs.taskbar_compact = v == "1" || v.eq_ignore_ascii_case("true"),
                "taskbar_locked" => prefs.taskbar_locked = v == "1" || v.eq_ignore_ascii_case("true"),
                "taskbar_hide_fullscreen" => {
                    prefs.taskbar_hide_fullscreen = v == "1" || v.eq_ignore_ascii_case("true")
                }
                "auto_pilot" => prefs.auto_pilot = v == "1" || v.eq_ignore_ascii_case("true"),
                "idle_timeout_sec" => {
                    if let Ok(n) = v.parse::<u16>() {
                        prefs.idle_timeout_sec = n.clamp(30, 3600);
                    }
                }
                "pad_profile" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.pad_profile = n.min(2);
                    }
                }
                _ => {}
            }
        }
        prefs
    }

    fn write_all_unlocked(&self) -> std::io::Result<()> {
        let Some(path) = Self::config_path() else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let body = format!(
            "x={}\ny={}\nwidth={}\nactive_face={}\nmode={}\nbrightness={}\nopacity={}\ntopmost={}\naccent_rgb={:06X}\nlight_theme={}\nrot180={}\ncpu_alert_c={}\ngpu_alert_c={}\ntaskbar_enabled={}\ntaskbar_x={}\ntaskbar_style={}\ntaskbar_compact={}\ntaskbar_locked={}\ntaskbar_hide_fullscreen={}\nauto_pilot={}\nidle_timeout_sec={}\npad_profile={}\n",
            self.x,
            self.y,
            self.width,
            self.active_face.min(3),
            self.mode.min(4),
            self.brightness.clamp(15, 100),
            self.opacity.clamp(55, 100),
            if self.topmost { 1 } else { 0 },
            self.accent_rgb & 0x00FF_FFFF,
            if self.light_theme { 1 } else { 0 },
            if self.rot180 { 1 } else { 0 },
            self.cpu_alert_c.clamp(60, 100),
            self.gpu_alert_c.clamp(60, 100),
            if self.taskbar_enabled { 1 } else { 0 },
            self.taskbar_x,
            self.taskbar_style.min(2),
            if self.taskbar_compact { 1 } else { 0 },
            if self.taskbar_locked { 1 } else { 0 },
            if self.taskbar_hide_fullscreen { 1 } else { 0 },
            if self.auto_pilot { 1 } else { 0 },
            self.idle_timeout_sec.clamp(30, 3600),
            self.pad_profile.min(2),
        );
        // Atomic write via sibling temp file so concurrent/crash writes never truncate widget.ini.
        let tmp = path.with_extension(format!("ini.{}.tmp",std::process::id()));
        fs::write(&tmp, &body)?;
        fs::rename(&tmp, &path).inspect_err(|_| { let _ = fs::remove_file(&tmp); })
    }

    pub fn save_light_theme(light: bool) {
        Self::update(|merged| {
            merged.light_theme = light;
        });
    }

    pub fn save_rot180(rot180: bool) {
        Self::update(|merged| {
            merged.rot180 = rot180;
        });
    }

    pub fn save_mode(mode: u8) {
        Self::update(|merged| {
            merged.mode = mode.min(4);
            merged.page = merged.mode;
        });
    }

    pub fn save_active_face(face: u8) {
        Self::update(|merged| {
            merged.active_face = face.min(3);
        });
    }

    pub fn save_auto_pilot(enabled: bool) {
        Self::update(|merged| {
            merged.auto_pilot = enabled;
        });
    }

    pub fn save_pad_profile(profile: u8) {
        Self::update(|merged| {
            merged.pad_profile = profile.min(2);
        });
    }

    pub fn save_device_sync(face: u8, mode: Option<u8>, brightness: u8, light_theme: bool, rot180: bool) {
        Self::update(|merged| {
            if face < 4 {
                merged.active_face = face;
            }
            if let Some(m) = mode {
                merged.mode = m.min(4);
                merged.page = merged.mode;
            }
            merged.brightness = brightness.clamp(15, 100);
            merged.light_theme = light_theme;
            merged.rot180 = rot180;
        });
    }

    /// Saves vertical desktop-widget settings while preserving current taskbar keys on disk.
    pub fn save(&self) {
        Self::update(|merged| {
        merged.x = self.x;
        merged.y = self.y;
        merged.width = self.width;
        merged.active_face = self.active_face;
        merged.mode = self.mode;
        merged.brightness = self.brightness;
        merged.opacity = self.opacity;
        merged.topmost = self.topmost;
        merged.click_through = self.click_through;
        merged.page = self.page;
        merged.has_saved_pos = self.has_saved_pos;
        merged.accent_rgb = self.accent_rgb;
        merged.cpu_alert_c = self.cpu_alert_c;
        merged.gpu_alert_c = self.gpu_alert_c;
        });
    }

    /// Saves taskbar pixel-strip settings while preserving current vertical-widget keys on disk.
    pub fn save_taskbar_fields(&self) {
        Self::update(|merged| {
        merged.taskbar_enabled = self.taskbar_enabled;
        merged.taskbar_x = self.taskbar_x;
        merged.taskbar_style = self.taskbar_style;
        merged.taskbar_compact = self.taskbar_compact;
        merged.taskbar_locked = self.taskbar_locked;
        merged.taskbar_hide_fullscreen = self.taskbar_hide_fullscreen;
        });
    }
}

/// Produces concise display nameplates from raw CPUID / ADL2 strings.
/// Example: `"AMD Ryzen 7 9850X3D 8-Core Processor"` -> `("9850X3D", "RYZEN 7 9850X3D")`.
pub fn format_cpu_nameplates(raw_brand: &str) -> (String, String) {
    let clean = raw_brand
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(r)", "")
        .replace("(tm)", "");
    let tokens: Vec<&str> = clean
        .split_whitespace()
        .take_while(|w| {
            let low = w.to_ascii_lowercase();
            !low.ends_with("-core")
                && low != "processor"
                && low != "cpu"
                && low != "with"
                && !low.starts_with('@')
        })
        .filter(|w| {
            let low = w.to_ascii_lowercase();
            low != "amd" && low != "intel" && low != "core"
        })
        .collect();
    let full = if tokens.is_empty() {
        "CPU".to_string()
    } else {
        tokens.join(" ").to_ascii_uppercase()
    };
    let short = full
        .split_whitespace()
        .last()
        .unwrap_or("CPU")
        .to_string();
    (short, full)
}

pub fn format_gpu_nameplates(raw_gpu: &str) -> (String, String) {
    let clean = raw_gpu
        .replace("(TM)", "")
        .replace("(R)", "")
        .replace("AMD ", "")
        .replace("NVIDIA ", "")
        .replace("GeForce ", "");
    let full = clean
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    let full = if full.is_empty() {
        "GPU".to_string()
    } else {
        full
    };
    let short = full
        .strip_prefix("RADEON ")
        .unwrap_or(&full)
        .to_string();
    (short, full)
}

pub fn local_clock() -> windows_sys::Win32::Foundation::SYSTEMTIME {
    unsafe {
        let mut now = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now);
        now
    }
}

#[derive(Clone)]
pub struct RenderSnapshot {
    pub clock: windows_sys::Win32::Foundation::SYSTEMTIME,
    pub smooth: Metrics,
    pub hist_cpu: [f32; HISTORY_LEN],
    pub hist_gpu: [f32; HISTORY_LEN],
    pub page: u8,
    pub active_face: u8,
    pub brightness: u8,
    pub accent_rgb: u32,
    pub light_theme: bool,
    pub cpu_alert_c: f32,
    pub gpu_alert_c: f32,
    pub cpu_short: Arc<str>,
    pub cpu_full: Arc<str>,
    pub gpu_short: Arc<str>,
    pub gpu_full: Arc<str>,
    pub demo_mode: bool,
    pub has_data: bool,
    pub cpu_source: Arc<str>,
    pub gpu_source: Arc<str>,
    pub usb_port: Option<Arc<str>>,
    pub sample_count: u64,
    pub audio: crate::audio_engine::AudioTelemetry,
    pub pad: crate::macro_pad::PadState,
}

pub struct SmoothTelemetry {
    pub smooth: Metrics,
    pub seeded: bool,
    hist_cpu: VecDeque<f32>,
    hist_gpu: VecDeque<f32>,
    hist_accum_sec: f32,
}

impl SmoothTelemetry {
    pub fn new() -> Self {
        let mut hist_cpu = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_gpu = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            hist_cpu.push_back(0.0);
            hist_gpu.push_back(0.0);
        }
        Self {
            smooth: Metrics::default(),
            seeded: false,
            hist_cpu,
            hist_gpu,
            hist_accum_sec: 0.0,
        }
    }

    /// Advances exponential damping toward `raw`.
    /// Returns `true` if any displayed value or history bar actually changed (needs repaint),
    /// allowing the WARP renderer to sleep at 0% CPU once settled between 1 Hz telemetry ticks.
    pub fn tick(&mut self, raw: &Metrics, has_data: bool, dt_sec: f32) -> bool {
        if !has_data {
            return false;
        }
        if !self.seeded {
            self.smooth = *raw;
            self.seeded = true;
            for v in &mut self.hist_cpu {
                *v = raw.cpu_usage.clamp(0.0, 100.0);
            }
            for v in &mut self.hist_gpu {
                *v = raw.gpu_usage.clamp(0.0, 100.0);
            }
            return true;
        }

        let validity_changed = self.smooth.valid != raw.valid;
        self.smooth.valid = raw.valid;
        let dt = dt_sec.clamp(0.005, 0.25);
        let alpha = 1.0 - (-dt / 0.14).exp();
        let mut changed = validity_changed;
        let step = |c: &mut f32, t: f32, eps: f32| -> bool {
            let diff = (t - *c).abs();
            if diff == 0.0 {
                return false;
            }
            if diff < eps {
                *c = t;
            } else {
                *c += (t - *c) * alpha;
            }
            true
        };

        // Per-metric snap thresholds matched to actual on-screen display resolution so damping
        // settles cleanly in ~0.3s and WARP sleeps between 1 Hz telemetry ticks.
        changed |= step(&mut self.smooth.cpu_usage, raw.cpu_usage, 0.4);
        changed |= step(&mut self.smooth.cpu_temp, raw.cpu_temp, 0.2);
        changed |= step(&mut self.smooth.cpu_clock_mhz, raw.cpu_clock_mhz, 8.0);
        changed |= step(&mut self.smooth.cpu_power_w, raw.cpu_power_w, 0.3);
        changed |= step(&mut self.smooth.gpu_usage, raw.gpu_usage, 0.4);
        changed |= step(&mut self.smooth.gpu_temp, raw.gpu_temp, 0.2);
        changed |= step(&mut self.smooth.gpu_clock_mhz, raw.gpu_clock_mhz, 8.0);
        changed |= step(&mut self.smooth.gpu_power_w, raw.gpu_power_w, 0.3);
        changed |= step(&mut self.smooth.vram_used_gb, raw.vram_used_gb, 0.05);
        if (self.smooth.vram_total_gb - raw.vram_total_gb).abs() > 0.01 {
            self.smooth.vram_total_gb = raw.vram_total_gb;
            changed = true;
        }
        changed |= step(&mut self.smooth.ram_used_gb, raw.ram_used_gb, 0.05);
        if (self.smooth.ram_total_gb - raw.ram_total_gb).abs() > 0.01 {
            self.smooth.ram_total_gb = raw.ram_total_gb;
            changed = true;
        }

        if raw.fps <= 0.5 {
            if self.smooth.fps != 0.0 {
                self.smooth.fps = 0.0;
                changed = true;
            }
        } else if self.smooth.fps <= 0.5 {
            self.smooth.fps = raw.fps;
            changed = true;
        } else {
            changed |= step(&mut self.smooth.fps, raw.fps, 0.4);
        }

        if raw.fps_1p_low <= 0.5 {
            if self.smooth.fps_1p_low != 0.0 {
                self.smooth.fps_1p_low = 0.0;
                changed = true;
            }
        } else if self.smooth.fps_1p_low <= 0.5 {
            self.smooth.fps_1p_low = raw.fps_1p_low;
            changed = true;
        } else {
            changed |= step(&mut self.smooth.fps_1p_low, raw.fps_1p_low, 0.4);
        }

        self.hist_accum_sec += dt_sec.max(0.0);
        if self.hist_accum_sec >= 1.0 {
            self.hist_accum_sec %= 1.0;
            self.hist_cpu.pop_front();
            self.hist_cpu.push_back(raw.cpu_usage.clamp(0.0, 100.0));
            self.hist_gpu.pop_front();
            self.hist_gpu.push_back(raw.gpu_usage.clamp(0.0, 100.0));
            changed = true;
        }

        changed
    }

    pub fn copy_history(&self) -> ([f32; HISTORY_LEN], [f32; HISTORY_LEN]) {
        let mut c = [0.0f32; HISTORY_LEN];
        let mut g = [0.0f32; HISTORY_LEN];
        for (i, &v) in self.hist_cpu.iter().enumerate() {
            c[i] = v;
        }
        for (i, &v) in self.hist_gpu.iter().enumerate() {
            g[i] = v;
        }
        (c, g)
    }
}
