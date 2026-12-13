use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use std::sync::{Condvar, OnceLock};
use std::time::{Duration, Instant};

struct Preferences {
    value: AgentPrefs,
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
        value: AgentPrefs::load_unlocked(), dirty_since: None,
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

pub const ACCENT_PRESETS: [(u32, &str); 5] = [
    (0xE52521, "LEICA RED"),
    (0xF59E0B, "BRAUN AMBER"),
    (0xF5F5F3, "TITANIUM WHITE"),
    (0x38BDF8, "COBALT"),
    (0x22C55E, "PHOSPHOR"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct AgentPrefs {
    pub mode: u8,        // 0=MON, 1=AUD, 2=GAL, 3=AI, 4=TKN (synced dock mode)
    pub active_face: u8, // 0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS (inside MON)
    pub brightness: u8,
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
}

impl Default for AgentPrefs {
    fn default() -> Self {
        Self {
            mode: 0,
            active_face: 0,
            brightness: 100,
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
        }
    }
}

impl AgentPrefs {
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

    pub fn update(change: impl FnOnce(&mut AgentPrefs)) -> Self {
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
                "active_face" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.active_face = n.min(3);
                    }
                }
                "mode" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.mode = n.min(4);
                    }
                }
                "brightness" => {
                    if let Ok(n) = v.parse::<u8>() {
                        prefs.brightness = n.clamp(15, 100);
                    }
                }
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
            "active_face={}\nmode={}\nbrightness={}\naccent_rgb={:06X}\nlight_theme={}\nrot180={}\ncpu_alert_c={}\ngpu_alert_c={}\ntaskbar_enabled={}\ntaskbar_x={}\ntaskbar_style={}\ntaskbar_compact={}\ntaskbar_locked={}\ntaskbar_hide_fullscreen={}\nauto_pilot={}\nidle_timeout_sec={}\n",
            self.active_face.min(3),
            self.mode.min(4),
            self.brightness.clamp(15, 100),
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

    pub fn save_device_sync(face: u8, mode: Option<u8>, brightness: u8, light_theme: bool, rot180: bool) {
        Self::update(|merged| {
            if face < 4 {
                merged.active_face = face;
            }
            if let Some(m) = mode {
                merged.mode = m.min(4);
            }
            merged.brightness = brightness.clamp(15, 100);
            merged.light_theme = light_theme;
            merged.rot180 = rot180;
        });
    }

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
