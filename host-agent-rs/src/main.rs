#![windows_subsystem = "windows"]

mod ai_monitor;
mod amd_adl;
mod amd_pawnio;
mod audio_engine;
mod d2d_loader;
mod desktop_render;
mod desktop_widget;
mod etw_fps;
mod gallery_upload;
mod macro_pad;
mod metrics;
mod nvml;
mod serial_link;
mod studio_window;
mod sys_info;
mod taskbar_pixel;
mod tray;
mod widget_state;
mod windows_process;
mod ui_threads;
mod collector;

use amd_adl::AmdAdlReader;
use amd_pawnio::AmdPawnIoReader;
use desktop_widget::WidgetHandle;
use etw_fps::EtwFpsMonitor;
use metrics::Metrics;
use nvml::NvmlReader;
use serial_link::Link;
use std::env;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use studio_window::StudioHandle;
use sys_info::SysInfoReader;
use taskbar_pixel::TaskbarHandle;
use tray::{ControlCmd, SharedState};
use widget_state::{format_cpu_nameplates, format_gpu_nameplates};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Console::{AllocConsole, AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::Threading::CreateMutexW;

struct Config {
    port: Option<String>,
    hz: f64,
    demo: bool,
    dry_run: bool,
    once: bool,
    console: bool,
    open_screen: bool,
    studio: bool,
    taskbar: bool,
    relaunch: bool,
    parent: Option<u32>,
    show_help: bool,
}

fn parse_args() -> Config {
    let mut cfg = Config {
        port: None,
        hz: 1.0,
        demo: false,
        dry_run: false,
        once: false,
        console: false,
        open_screen: false,
        studio: false,
        taskbar: false,
        relaunch: false,
        parent: None,
        show_help: false,
    };

    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" | "-p" if i + 1 < args.len() => {
                cfg.port = Some(args[i + 1].clone());
                i += 1;
            }
            "--hz" if i + 1 < args.len() => {
                if let Ok(v) = args[i + 1].parse::<f64>() {
                    if v.is_finite() { cfg.hz = v.clamp(0.2, 10.0); }
                }
                i += 1;
            }
            "--demo" => cfg.demo = true,
            "--dry-run" => cfg.dry_run = true,
            "--once" => {
                cfg.dry_run = true;
                cfg.once = true;
            }
            "--console" => cfg.console = true,
            "--open-screen" => cfg.open_screen = true,
            "--studio" => cfg.studio = true,
            "--taskbar" => cfg.taskbar = true,
            "--relaunch" => cfg.relaunch = true,
            "--handoff-from" if i + 1 < args.len() => {
                cfg.parent = args[i+1].parse().ok();
                i += 1;
            }
            "--help" | "-h" => cfg.show_help = true,
            _ => {}
        }
        i += 1;
    }
    cfg
}

fn attach_cli_console(force_alloc: bool) {
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 && force_alloc {
            AllocConsole();
        }
    }
}

fn print_help() {
    println!("CaseSubscreen Agent (Pure Native Rust, v{})", env!("CARGO_PKG_VERSION"));
    println!("用法: case-subscreen-agent.exe [选项]");
    println!("  (无参数)        后台托盘模式运行（无黑框窗口，自动探测副屏 USB 端口）");
    println!("  --port COMx     手动指定副屏串口");
    println!("  --hz <1.0>      采集推送频率 Hz（默认 1.0，范围 0.2~10）");
    println!("  --demo          发送平滑模拟监控数据");
    println!("  --dry-run       仅在终端打印采集协议帧，不连接串口");
    println!("  --once          采样 2 次（校准差值后）输出 1 帧并退出");
    println!("  --console       强制开启控制台日志窗口");
    println!("  --open-screen   启动后直接显示原生 Direct2D 无框桌面悬浮副屏");
    println!("  --studio        启动后直接打开 Monolith Studio 原生控制中心");
    println!("  --taskbar       强制启用 Windows 底部任务栏像素风监控条");
}

enum GpuReader {
    Radeon(AmdAdlReader),
    Nvidia(NvmlReader),
}
impl GpuReader {
    fn detect() -> Option<Self> {
        let amd = AmdAdlReader::new();
        let mut first = Metrics::missing();
        amd.read(&mut first);
        let amd_ok = amd.available && (first.gpu_usage.is_finite() || first.gpu_temp.is_finite() || first.gpu_clock_mhz.is_finite());
        if amd_ok && amd.discrete { return Some(Self::Radeon(amd)) }
        let nv = NvmlReader::new();
        let mut first = Metrics::missing();
        nv.read(&mut first);
        if nv.available && (first.gpu_usage.is_finite() || first.gpu_temp.is_finite() || first.gpu_clock_mhz.is_finite()) {
            Some(Self::Nvidia(nv))
        } else if amd_ok { Some(Self::Radeon(amd)) } else { None }
    }
    fn read(&self, m: &mut Metrics) {
        match self { Self::Radeon(a)=>a.read(m), Self::Nvidia(n)=>n.read(m) }
    }
    fn name(&self) -> &str {
        match self { Self::Radeon(a)=>&a.gpu_name, Self::Nvidia(n)=>&n.gpu_name }
    }
    fn source(&self) -> String {
        format!("{} ({})",match self {Self::Radeon(_)=>"AMD ADL2", Self::Nvidia(_)=>"NVML"},self.name())
    }
}

struct DeviceReaders {
    amd_cpu: AmdPawnIoReader,
    gpu: Option<GpuReader>,
    etw: EtwFpsMonitor,
    next_hardware: Instant,
    retry_gpu: Instant,
    devices_changed: bool,
    last_enum: Instant,
    retry_cpu: Instant,
    gpu_source: String,
}

impl DeviceReaders {
    fn new(diagnostic: bool) -> Self {
        let gpu = GpuReader::detect();
        let gpu_source = gpu.as_ref().map(GpuReader::source).unwrap_or_else(||"GPU unavailable".into());
        let now=Instant::now();
        Self {
            amd_cpu: AmdPawnIoReader::new(), gpu, gpu_source,
            etw:EtwFpsMonitor::new(diagnostic),
            devices_changed:false, last_enum:now, next_hardware: now, retry_gpu: now + Duration::from_secs(30), retry_cpu: now + Duration::from_secs(30),
        }
    }

    fn on_power_resume(&mut self) {
        self.amd_cpu.reset_baselines();
        let now = Instant::now();
        self.next_hardware = now;
        self.devices_changed = true;
        self.last_enum = now.checked_sub(Duration::from_secs(15)).unwrap_or(now);
    }

    fn sample(&mut self) -> Metrics {
        let now=Instant::now();
        let mut m=Metrics::missing();

        if now >= self.next_hardware {
            self.next_hardware = now + Duration::from_millis(950);
            let hw=self.amd_cpu.sample();
            (m.cpu_temp,m.cpu_power_w,m.cpu_clock_mhz)=(hw.temp_c,hw.power_w,hw.clock_mhz);
            if hw.temp_c.is_finite() || hw.power_w.is_finite() {
                self.retry_cpu=now+Duration::from_secs(30);
            } else if now>=self.retry_cpu && !self.amd_cpu.status.starts_with("非 AMD") && self.amd_cpu.status != "PawnIO 需要管理员权限" {
                self.amd_cpu=AmdPawnIoReader::new();
                self.retry_cpu=now+Duration::from_secs(30);
            }
            if now>=self.retry_gpu || (self.devices_changed && now.duration_since(self.last_enum)>=Duration::from_secs(10)) {
                self.devices_changed=false;
                self.last_enum=now;
                self.gpu=None; // Destroy the old driver context before allocating a replacement.
                self.gpu=GpuReader::detect();
                self.gpu_source=self.gpu.as_ref().map(GpuReader::source).unwrap_or_else(||"GPU unavailable".into());

                self.retry_gpu=now+Duration::from_secs(30);
            }
            if let Some(g)=&self.gpu { g.read(&mut m); }
            if m.gpu_usage.is_finite() || m.gpu_temp.is_finite() || m.gpu_clock_mhz.is_finite() {
                self.retry_gpu=now+Duration::from_secs(30);
            }
        }
        (m.fps,m.fps_1p_low)=self.etw.sample_fps();
        m
    }
}

fn run_dry_run(cfg: &Config) {
    attach_cli_console(cfg.console);
    let start = Instant::now();
    let mut engine = (!cfg.demo).then(|| collector::Client::new(true,Duration::from_secs_f64(1.0/cfg.hz)));
    let mut sample = || engine.as_mut().map(|e| e.sample()).unwrap_or_else(|| Metrics::demo(start.elapsed().as_secs_f32()));
    println!("[CaseSubscreen-RS] 权限: {}", if sys_info::is_elevated() { "管理员" } else { "普通用户" });

    let interval = Duration::from_secs_f64(1.0 / cfg.hz);
    // Warm up delta counters (CPU usage, RAPL energy, APERF/MPERF)
    let _ = sample();
    thread::sleep(Duration::from_millis(if cfg.demo { 0 } else { 1200 }));

    let count = if cfg.once { 1 } else { usize::MAX };
    for _ in 0..count {
        let m = sample();
        println!(
            "CPU {:4.1}% | {:4.1}C | {:4.0}MHz | {:5.1}W || GPU {:4.1}% | {:4.1}C | {:4.0}MHz | {:5.1}W | VRAM {:.2}/{:.0}G || RAM {:.1}/{:.0}G || FPS {:.0}/{:.0}",
m.reading(metrics::CPU_USAGE,m.cpu_usage),
            m.reading(metrics::CPU_TEMP,m.cpu_temp),
            m.reading(metrics::CPU_CLOCK_MHZ,m.cpu_clock_mhz),
            m.reading(metrics::CPU_POWER_W,m.cpu_power_w),
            m.reading(metrics::GPU_USAGE,m.gpu_usage),
            m.reading(metrics::GPU_TEMP,m.gpu_temp),
            m.reading(metrics::GPU_CLOCK_MHZ,m.gpu_clock_mhz),
            m.reading(metrics::GPU_POWER_W,m.gpu_power_w),
            m.reading(metrics::VRAM_USED_GB,m.vram_used_gb),
            m.reading(metrics::VRAM_TOTAL_GB,m.vram_total_gb),
            m.reading(metrics::RAM_USED_GB,m.ram_used_gb),
            m.reading(metrics::RAM_TOTAL_GB,m.ram_total_gb),
            m.reading(metrics::FPS,m.fps),
            m.reading(metrics::FPS_1P_LOW,m.fps_1p_low)
        );
        println!("FRAME: {}", m.encode_frame().trim_end());
        if cfg.once {
            break;
        }
        thread::sleep(interval);
    }
}

fn acquire_single_instance_mutex(wait_for_handoff: bool) -> Option<windows_sys::Win32::Foundation::HANDLE> {
    let name: Vec<u16> = "Local\\CaseSubscreenAgentRustSingleton\0"
        .encode_utf16()
        .collect();
    let max_tries = if wait_for_handoff { 100 } else { 1 };
    for attempt in 0..max_tries {
        unsafe {
            let h = CreateMutexW(ptr::null(), 0, name.as_ptr());
            if h.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(h);
                if attempt + 1 < max_tries {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
                return None;
            }
            return Some(h);
        }
    }
    None
}

fn install_panic_logger() {
    std::panic::set_hook(Box::new(|info| {
        let Some(base) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let mut dir = std::path::PathBuf::from(base);
        dir.push("CaseSubscreen");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("crash.log");
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".to_string()
        };
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = format!("[unix={}] PANIC at {}: {}\n", ts, loc, msg);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
            let _ = std::fs::write(&path, line.as_bytes());
        } else {
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
        }
    }));
}

fn main() {
    install_panic_logger();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    if std::env::args().nth(1).as_deref()==Some("--collector-worker") {
        collector::serve();
        return;
    }
    let cfg = parse_args();
    if cfg.show_help {
        attach_cli_console(false);
        print_help();
        return;
    }

    if cfg.dry_run {
        run_dry_run(&cfg);
        return;
    }

    if cfg.console {
        attach_cli_console(true);
    }

    if let Some(parent) = cfg.parent {
        if !windows_process::wait_for_parent(parent) { return; }
    }
    let Some(singleton_mutex) = acquire_single_instance_mutex(cfg.relaunch) else {
        if !cfg.relaunch {
            tray::notify_existing_open_studio();
        }
        return;
    };

    let init_prefs = widget_state::WidgetPrefs::load();
    let init_auto_pilot = init_prefs.auto_pilot;
    let init_idle_sec = init_prefs.idle_timeout_sec;
    let init_pad_profile = init_prefs.pad_profile.min(2);
    let init_brightness = init_prefs.brightness;
    let state = Arc::new(Mutex::new(SharedState {
        demo_mode: cfg.demo,
        sample_hz: cfg.hz,
        device_mode: init_prefs.mode.min(4),
        widget_page: init_prefs.mode.min(4),
        widget_active_face: init_prefs.active_face.min(3),
        widget_brightness: init_brightness,
        light_theme: init_prefs.light_theme,
        rot180: init_prefs.rot180,
        auto_pilot: init_auto_pilot,
        auto_pilot_scene: Arc::from(if init_auto_pilot { "ARMED" } else { "MANUAL" }),
        pad_profile: init_pad_profile,
        pad: macro_pad::PadState { profile: init_pad_profile, ..Default::default() },
        ..Default::default()
    }));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<ControlCmd>();

    // Native Win32 + Direct2D frameless floating Monolith subscreen widget
    let widget = WidgetHandle::spawn(
        Arc::clone(&state),
        tx.clone(),
        Arc::clone(&stop_flag),
        cfg.open_screen,
    );

    // Native Win32 per-pixel transparent pixel-art Windows 11 taskbar strip
    let taskbar = TaskbarHandle::spawn(
        Arc::clone(&state),
        tx.clone(),
        Arc::clone(&stop_flag),
        cfg.taskbar,
    );

    // On-demand native Direct2D Monolith Studio control center (0 resources when closed)
    let studio = StudioHandle::new(
        Arc::clone(&state),
        tx.clone(),
        widget.clone(),
        taskbar.clone(),
    );
    if cfg.studio {
        studio.open_or_focus();
    }

    let worker_state = Arc::clone(&state);
    let worker_stop = Arc::clone(&stop_flag);
    let worker_widget = widget.clone();
    let worker_studio = studio.clone();
    let worker_taskbar = taskbar.clone();
    let worker_tx = tx.clone();
    let explicit_port = cfg.port.clone();
    let sample_interval = Duration::from_secs_f64(1.0 / cfg.hz);
    let worker = thread::spawn(move || {
        let link = Link::start(
            explicit_port,
            worker_state.clone(),
            worker_stop.clone(),
            Some(worker_tx.clone()),
        );
        let audio_engine = audio_engine::AudioEngine::start(
            worker_state.clone(),
            link.sender(),
            worker_widget.clone(),
            worker_stop.clone(),
        );
        let ai_monitor = ai_monitor::start(link.sender(), worker_stop.clone());
        // One FIFO worker orders actions and refreshes. Re-read the selected
        // profile when committing a result so an old query cannot undo a change.
        enum PadJob { Query, Mic, Action(String, u8) }
        let (pad_tx, pad_rx) = mpsc::channel();
        let mut next_mic = Instant::now();
        {
            let st = worker_state.clone();
            let ls = link.sender();
            let wid = worker_widget.clone();
            let stopping = worker_stop.clone();
            thread::spawn(move || {
                while let Ok(job) = pad_rx.recv() {
                    if stopping.load(Ordering::Acquire) { break; }
                    let mut ps = match job {
                        PadJob::Action(act, profile) => macro_pad::execute_pad_action(&act, profile),
                        PadJob::Query => macro_pad::query_pad_state(0),
                        PadJob::Mic => {
                            let mic = macro_pad::refresh_mic();
                            let mut pad = st.lock().unwrap_or_else(|e| e.into_inner()).pad.clone();
                            pad.mic_muted = mic;
                            pad
                        }
                    };
                    let wire = metrics::encode_pad_cmd(ps.mic_muted, ps.high_perf, &ps.audio_out);
                    {
                        let mut state = st.lock().unwrap_or_else(|e| e.into_inner());
                        ps.profile = state.pad_profile;
                        state.pad = ps;
                    }
                    ls.publish_pad(Arc::from(wire));
                    wid.notify_sample();
                }
            });
        }
        let mut pad_profile = init_pad_profile;
        let mut auto_pilot_enabled = init_auto_pilot;
        let mut ap_idle_dimmed = false;
        let mut ap_manual_override_until = Instant::now();
        let mut ap_last_music_seen = Instant::now() - Duration::from_secs(60);
        let mut ap_last_mode: Option<u8> = None;

        // Seed initial PAD profile & status (active audio output + mic mute + power plan)
        link.set_pad_cfg(macro_pad::encode_pad_profile_frames(pad_profile));
        let _ = pad_tx.send(PadJob::Query);
        let mut demo = cfg.demo;
        let mut session_locked = false;
        let start = Instant::now();
        let mut next = start;
        let mut engine: Option<collector::AsyncClient> = None;
        while !worker_stop.load(Ordering::Acquire) {
            let active_interval = if session_locked {
                sample_interval.max(Duration::from_secs(5))
            } else {
                sample_interval
            };
            if Instant::now() >= next {
                let sampled_at = Instant::now();
                let m = if demo {
                    Metrics::demo(start.elapsed().as_secs_f32())
                } else {
                    let e = engine.get_or_insert_with(|| {
                        collector::AsyncClient::new(sample_interval, Some(worker_tx.clone()))
                    });
                    e.sample()
                };
                let frame: Arc<str> = Arc::from(m.encode_frame());
                let taskbar_enabled = {
                    let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                    if !session_locked && st.device_mode == 3 && sampled_at >= next_mic {
                        next_mic = sampled_at + Duration::from_secs(2);
                        let _ = pad_tx.send(PadJob::Mic);
                    }
                    st.metrics = m;
                    if let Some(prev)=st.sampled_at {st.actual_period_ms=(sampled_at-prev).as_secs_f64()*1000.0;}
                    st.sampled_at = Some(sampled_at);
                    st.timings.lock().unwrap_or_else(|e|e.into_inner()).collection.push(sampled_at.elapsed());
                    st.sample_count = st.sample_count.wrapping_add(1);
                    st.last_frame = frame.clone();
                    if let Some(e) = &engine { e.publish_sources(&mut st); }
                    else if st.fps_source.as_ref() != "DEMO" {
                        st.fps_source = Arc::from("DEMO"); st.gpu_source = Arc::from("DEMO"); st.cpu_source = Arc::from("DEMO");
                    }
                    st.taskbar_visible
                };
                if !session_locked {
                    if taskbar_enabled { worker_taskbar.notify_sample(); }
                    worker_widget.notify_sample();
                }
                link.publish(frame, sampled_at, m.valid);

                // Context-Aware Auto-Pilot Scene Director (1Hz, zero extra threads)
                if auto_pilot_enabled && !session_locked {
                    let now_ap = Instant::now();
                    let (cur_mode, music_playing, cpu_alrt, gpu_alrt) = {
                        let st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        (st.device_mode, st.audio.playing, st.cpu_alert_c as f32, st.gpu_alert_c as f32)
                    };
                    if music_playing {
                        ap_last_music_seen = now_ap;
                    }
                    let idle_sec = query_idle_seconds();
                    let thermal_alert = ((m.valid & metrics::CPU_TEMP != 0) && m.cpu_temp >= cpu_alrt)
                        || ((m.valid & metrics::GPU_TEMP != 0) && m.gpu_temp >= gpu_alrt);
                    let in_game = (m.valid & metrics::FPS != 0) && m.fps >= 15.0;
                    let is_idle = idle_sec >= init_idle_sec as u32;
                    let music_recent = music_playing
                        || now_ap.duration_since(ap_last_music_seen) < Duration::from_secs(6);

                    let (want_mode, want_dim, scene_label): (u8, bool, &str) = if thermal_alert {
                        (0, false, "THERMAL ALERT")
                    } else if is_idle {
                        (2, true, "IDLE · CLOCK")
                    } else if in_game {
                        (0, false, "GAMING · MON")
                    } else if music_recent {
                        (1, false, "MUSIC · AUD")
                    } else {
                        (0, false, "DESKTOP · MON")
                    };

                    if want_dim != ap_idle_dimmed {
                        ap_idle_dimmed = want_dim;
                        link.set_idle_dim(want_dim);
                        worker_widget.set_idle_dim(want_dim);
                    }

                    let allow_switch = thermal_alert || now_ap >= ap_manual_override_until;
                    if allow_switch && cur_mode != want_mode && ap_last_mode != Some(want_mode) {
                        ap_last_mode = Some(want_mode);
                        {
                            let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                            st.device_mode = want_mode;
                            st.widget_page = want_mode;
                            st.auto_pilot_scene = Arc::from(scene_label);
                        }
                        worker_widget.set_page(want_mode);
                        link.set_mode(want_mode);
                    } else {
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        let tag = if !allow_switch { "OVERRIDE" } else { scene_label };
                        if st.auto_pilot_scene.as_ref() != tag {
                            st.auto_pilot_scene = Arc::from(tag);
                        }
                    }
                }

                next += active_interval;
                let now = Instant::now();
                if next <= now {
                    let skipped = ((now - next).as_nanos() / active_interval.as_nanos() + 1).min(u32::MAX as u128) as u32;
                    next += active_interval * skipped;
                    let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                    st.missed_ticks = st.missed_ticks.saturating_add(skipped as u64);
                }
            }
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(ControlCmd::SetPage(f)) => {
                    let face = f.min(3);
                    ap_manual_override_until = Instant::now() + Duration::from_secs(45);
                    ap_last_mode = None;
                    widget_state::WidgetPrefs::save_active_face(face);
                    widget_state::WidgetPrefs::save_mode(0);
                    {
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        st.widget_active_face = face;
                        st.device_mode = 0;
                        st.widget_page = 0;
                    }
                    worker_widget.set_active_face(face);
                    worker_widget.set_page(0);
                    link.set_page(face);
                }
                Ok(ControlCmd::SetMode(m)) => {
                    let mode = m.min(4);
                    ap_manual_override_until = Instant::now() + Duration::from_secs(45);
                    ap_last_mode = None;
                    widget_state::WidgetPrefs::save_mode(mode);
                    {
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        st.device_mode = mode;
                        st.widget_page = mode;
                    }
                    worker_widget.set_page(mode);
                    link.set_mode(mode);
                    if mode == 3 {
                        let _ = pad_tx.send(PadJob::Query);
                    }
                }
                Ok(ControlCmd::SetBrightness(b)) => {
                    ap_idle_dimmed = false;
                    link.set_idle_dim(false);
                    worker_widget.set_idle_dim(false);
                    worker_widget.set_brightness(b);
                    link.set_brightness(b);
                }
                Ok(ControlCmd::SetTheme(rgb, ca, ga)) => { link.set_theme(rgb, ca, ga); }
                Ok(ControlCmd::SetLightTheme(light)) => {
                    widget_state::WidgetPrefs::save_light_theme(light);
                    worker_widget.set_light_theme(light);
                    link.set_light_theme(light);
                }
                Ok(ControlCmd::SetRot180(rot180)) => {
                    widget_state::WidgetPrefs::save_rot180(rot180);
                    link.set_rot180(rot180);
                }
                Ok(ControlCmd::DeviceStateSync { face, mode, brightness, light_theme, rot180 }) => {
                    widget_state::WidgetPrefs::save_device_sync(face, mode, brightness, light_theme, rot180);
                    {
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        if face < 4 {
                            st.widget_active_face = face;
                        }
                        if let Some(m) = mode {
                            st.device_mode = m.min(4);
                            st.widget_page = st.device_mode;
                        }
                        st.widget_brightness = brightness;
                        st.light_theme = light_theme;
                        st.rot180 = rot180;
                    }
                    if face < 4 {
                        worker_widget.set_active_face(face);
                    }
                    if let Some(m) = mode {
                        ap_manual_override_until = Instant::now() + Duration::from_secs(45);
                        ap_last_mode = None;
                        worker_widget.set_page(m.min(4));
                        if m == 3 {
                            let _ = pad_tx.send(PadJob::Query);
                        }
                    }
                    worker_widget.set_brightness(brightness);
                    worker_widget.set_light_theme(light_theme);
                }
                Ok(ControlCmd::DeviceAction(act)) => {
                    if ai_monitor::is_ai_action(&act) {
                        ai_monitor.handle_action(&act);
                    } else if macro_pad::is_pad_action(&act) {
                        if act == "PAD_MIC_MUTE" {
                            worker_state.lock().unwrap_or_else(|e| e.into_inner()).pad.mic_muted = None;
                            worker_widget.notify_sample();
                        }
                        let _ = pad_tx.send(PadJob::Action(act, pad_profile));
                    } else {
                        audio_engine.send_action(act);
                    }
                }
                Ok(ControlCmd::SetAutoPilot(en)) => {
                    auto_pilot_enabled = en;
                    ap_last_mode = None;
                    ap_manual_override_until = Instant::now();
                    if !en && ap_idle_dimmed {
                        ap_idle_dimmed = false;
                        link.set_idle_dim(false);
                        worker_widget.set_idle_dim(false);
                    }
                    widget_state::WidgetPrefs::save_auto_pilot(en);
                    {
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        st.auto_pilot = en;
                        st.auto_pilot_scene = Arc::from(if en { "ARMED" } else { "MANUAL" });
                    }
                }
                Ok(ControlCmd::SetPadProfile(p)) => {
                    pad_profile = p.min(2);
                    widget_state::WidgetPrefs::save_pad_profile(pad_profile);
                    {
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        st.pad_profile = pad_profile;
                        st.pad.profile = pad_profile;
                    }
                    link.set_pad_cfg(macro_pad::encode_pad_profile_frames(pad_profile));
                    worker_widget.notify_sample();
                }
                Ok(ControlCmd::SetDemo(d)) => {
                    demo = d;
                    if demo { engine = None; }
                    worker_state.lock().unwrap_or_else(|e| e.into_inner()).demo_mode = d;
                    next = Instant::now();
                }
                Ok(ControlCmd::RescanUsb) => link.rescan(true),
                Ok(ControlCmd::UsbDeviceChanged) => {
                    link.rescan(false);
                    // GPU recovery is driven by display changes or failed telemetry.
                },
                Ok(ControlCmd::RefreshInventory) => worker_studio.refresh_inventory(),
                Ok(ControlCmd::DisplayChanged) => { if let Some(e)=engine.as_mut(){e.display_changed();} },
                Ok(ControlCmd::PowerResume(locked)) => {
                    session_locked = locked;
                    audio_engine.set_session_locked(locked);
                    if let Some(e) = engine.as_mut() { e.power_resume(locked); }
                    link.set_sleep(locked);
                    link.rescan(false);
                    next = Instant::now();
                }
                Ok(ControlCmd::SessionLocked(locked)) => {
                    session_locked = locked;
                    audio_engine.set_session_locked(locked);
                    if let Some(e) = engine.as_mut() { e.set_session_locked(locked); }
                    link.set_sleep(locked);
                    if !locked {
                        next = Instant::now();
                    }
                }
                Ok(ControlCmd::RefreshPad) => {
                    let _ = pad_tx.send(PadJob::Query);
                    ai_monitor.request_resync();
                }
                Ok(ControlCmd::DeviceReady) => {
                    if !demo {
                        next = Instant::now();
                    }
                }
                Ok(ControlCmd::LeaseUsb(req)) => link.lease(req),
                Ok(ControlCmd::OpenStudio) => worker_studio.open_or_focus(),
                Ok(ControlCmd::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    worker_stop.store(true,Ordering::Release);
                    tray::request_tray_quit();
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    });

    tray::run_tray_loop(
        state,
        tx,
        stop_flag.clone(),
        widget.clone(),
        studio.clone(),
        taskbar.clone(),
    );
    stop_flag.store(true, Ordering::Release);
    ui_threads::begin_shutdown();
    studio.quit();
    taskbar.quit();
    widget.quit();
    let _ = worker.join();
    ui_threads::join();
    widget_state::flush_on_exit();

    unsafe {
        CloseHandle(singleton_mutex);
    }
}

fn query_idle_seconds() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut lii = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if GetLastInputInfo(&mut lii).as_bool() {
            let now = windows_sys::Win32::System::SystemInformation::GetTickCount();
            return now.wrapping_sub(lii.dwTime) / 1000;
        }
    }
    0
}

fn program_files() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, CSIDL_PROGRAM_FILES};
    use std::os::windows::ffi::OsStringExt;
    let mut buffer = [0u16; 260];
    let hr = unsafe { SHGetFolderPathW(ptr::null_mut(), CSIDL_PROGRAM_FILES as i32, ptr::null_mut(), 0, buffer.as_mut_ptr()) };
    let end = buffer.iter().position(|c| *c == 0)?;
    (hr >= 0 && end > 0).then(|| std::ffi::OsString::from_wide(&buffer[..end]).into())
}

#[cfg(test)]
mod baseline;
