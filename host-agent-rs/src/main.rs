#![windows_subsystem = "windows"]

mod amd_adl;
mod amd_pawnio;
mod d2d_loader;
mod desktop_render;
mod desktop_widget;
mod etw_fps;
mod metrics;
mod nvml;
mod rtss;
mod serial_link;
mod studio_window;
mod sys_info;
mod taskbar_pixel;
mod tray;
mod widget_state;

use amd_adl::AmdAdlReader;
use amd_pawnio::AmdPawnIoReader;
use desktop_widget::WidgetHandle;
use etw_fps::EtwFpsMonitor;
use metrics::{encode_brightness_cmd, encode_page_cmd, Metrics};
use nvml::NvmlReader;
use rtss::RtssReader;
use serial_link::{probe_device_port, SerialPort};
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
                    cfg.hz = v.clamp(0.2, 10.0);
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

struct TelemetryEngine {
    sys: SysInfoReader,
    amd_cpu: AmdPawnIoReader,
    amd_gpu: AmdAdlReader,
    nv_gpu: Option<NvmlReader>,
    etw: EtwFpsMonitor,
    rtss: RtssReader,
    last_fps: (f32, f32),
    rtss_active_game: bool,
    start: Instant,
    pub cpu_source: String,
    pub gpu_source: String,
    pub fps_source: String,
}

impl TelemetryEngine {
    fn new() -> Self {
        let sys = SysInfoReader::new();
        let amd_cpu = AmdPawnIoReader::new();
        let amd_gpu = AmdAdlReader::new();
        let nv_gpu = if !amd_gpu.available {
            let nv = NvmlReader::new();
            if nv.available { Some(nv) } else { None }
        } else {
            None
        };
        let etw = EtwFpsMonitor::new();

        let cpu_source = amd_cpu.status.clone();
        let gpu_source = if amd_gpu.available {
            format!("AMD ADL2 ({})", amd_gpu.gpu_name)
        } else if let Some(ref nv) = nv_gpu {
            format!("NVML ({})", nv.gpu_name)
        } else {
            "未检测到独立 GPU".to_string()
        };
        let fps_source = if etw.available {
            "Native ETW (DXGI/D3D9) + RTSS Fallback".to_string()
        } else {
            "RTSS SharedMemory (Run as Admin for Native ETW)".to_string()
        };

        Self {
            sys,
            amd_cpu,
            amd_gpu,
            nv_gpu,
            etw,
            rtss: RtssReader::new(),
            last_fps: (0.0, 0.0),
            rtss_active_game: false,
            start: Instant::now(),
            cpu_source,
            gpu_source,
            fps_source,
        }
    }

    fn poll_rtss(&mut self) {
        self.last_fps = self.rtss.poll();
        self.rtss_active_game = self.last_fps.0 > 0.5;
    }

    fn sample(&mut self, demo: bool) -> Metrics {
        if demo {
            return Metrics::demo(self.start.elapsed().as_secs_f32());
        }
        let mut m = Metrics::default();
        m.cpu_usage = self.sys.read_cpu_usage();
        let (ram_u, ram_t) = self.sys.read_ram_gb();
        m.ram_used_gb = ram_u;
        m.ram_total_gb = ram_t;

        let cpu_hw = self.amd_cpu.sample();
        m.cpu_temp = cpu_hw.temp_c;
        m.cpu_power_w = cpu_hw.power_w;
        m.cpu_clock_mhz = cpu_hw.clock_mhz;

        if self.amd_gpu.available {
            self.amd_gpu.read(&mut m);
        } else if let Some(ref nv) = self.nv_gpu {
            nv.read(&mut m);
        }

        // Primary: zero-injection native ETW (frame-by-frame accurate up to 1000+ FPS).
        // Fallback: RTSS shared memory (covers non-admin runs or pure OpenGL apps).
        let etw_fps = self.etw.sample_fps();
        if etw_fps.0 > 0.5 {
            self.last_fps = etw_fps;
            self.rtss_active_game = false;
        } else {
            self.poll_rtss();
        }
        m.fps = self.last_fps.0;
        m.fps_1p_low = self.last_fps.1;
        m
    }
}

fn run_dry_run(cfg: &Config) {
    attach_cli_console(cfg.console);
    let mut engine = TelemetryEngine::new();
    println!("[CaseSubscreen-RS] CPU 源: {}", engine.cpu_source);
    println!("[CaseSubscreen-RS] GPU 源: {}", engine.gpu_source);
    println!("[CaseSubscreen-RS] FPS 源: {}", engine.fps_source);
    println!("[CaseSubscreen-RS] 权限: {}", if sys_info::is_elevated() { "管理员" } else { "普通用户" });

    let interval = Duration::from_secs_f64(1.0 / cfg.hz);
    // Warm up delta counters (CPU usage, RAPL energy, APERF/MPERF)
    let _ = engine.sample(cfg.demo);
    thread::sleep(Duration::from_millis(600));

    let count = if cfg.once { 1 } else { usize::MAX };
    for _ in 0..count {
        let m = engine.sample(cfg.demo);
        println!(
            "CPU {:4.1}% | {:4.1}C | {:4.0}MHz | {:5.1}W || GPU {:4.1}% | {:4.1}C | {:4.0}MHz | {:5.1}W | VRAM {:.2}/{:.0}G || RAM {:.1}/{:.0}G || FPS {:.0}/{:.0}",
            m.cpu_usage, m.cpu_temp, m.cpu_clock_mhz, m.cpu_power_w,
            m.gpu_usage, m.gpu_temp, m.gpu_clock_mhz, m.gpu_power_w,
            m.vram_used_gb, m.vram_total_gb,
            m.ram_used_gb, m.ram_total_gb,
            m.fps, m.fps_1p_low,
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
    let max_tries = if wait_for_handoff { 25 } else { 1 };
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
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
    }));
}

fn main() {
    install_panic_logger();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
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

    let Some(singleton_mutex) = acquire_single_instance_mutex(cfg.relaunch) else {
        return;
    };

    let state = Arc::new(Mutex::new(SharedState {
        demo_mode: cfg.demo,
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
    let explicit_port = cfg.port.clone();
    let sample_interval = Duration::from_secs_f64(1.0 / cfg.hz);
    let console_log = cfg.console;

    let worker = thread::spawn(move || {
        let mut engine = TelemetryEngine::new();
        let (cpu_short, cpu_full) = format_cpu_nameplates(&engine.amd_cpu.cpu_brand);
        let raw_gpu_name = if engine.amd_gpu.available {
            engine.amd_gpu.gpu_name.as_str()
        } else if let Some(ref nv) = engine.nv_gpu {
            nv.gpu_name.as_str()
        } else {
            ""
        };
        let (gpu_short, gpu_full) = format_gpu_nameplates(raw_gpu_name);
        {
            let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
            st.cpu_source = Arc::from(engine.cpu_source.as_str());
            st.gpu_source = Arc::from(engine.gpu_source.as_str());
            st.fps_source = Arc::from(engine.fps_source.as_str());
            st.cpu_short = Arc::from(cpu_short);
            st.cpu_full = Arc::from(cpu_full);
            st.gpu_short = Arc::from(gpu_short);
            st.gpu_full = Arc::from(gpu_full);
        }
        if console_log {
            println!(
                "[启动] CPU: {} | GPU: {} | FPS: {}",
                engine.cpu_source, engine.gpu_source, engine.fps_source
            );
        }

        let mut serial: Option<SerialPort> = None;
        let mut demo_mode = cfg.demo;
        let mut last_send: Option<Instant> = None;
        let mut last_probe: Option<Instant> = None;
        let mut usb_paused_until: Option<Instant> = None;
        let mut pending_cmds: Vec<String> = Vec::new();

        while !worker_stop.load(Ordering::Relaxed) {
            // Handle tray / desktop-widget / studio control commands immediately
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    ControlCmd::SetPage(p) => {
                        worker_widget.set_page(p);
                        pending_cmds.push(encode_page_cmd(p));
                    }
                    ControlCmd::SetBrightness(b) => {
                        worker_widget.set_brightness(b);
                        pending_cmds.push(encode_brightness_cmd(b));
                    }
                    ControlCmd::SetDemo(d) => {
                        demo_mode = d;
                        worker_state.lock().unwrap_or_else(|e| e.into_inner()).demo_mode = d;
                    }
                    ControlCmd::RescanUsb => {
                        usb_paused_until = None;
                        serial = None;
                        last_probe = None;
                        worker_state.lock().unwrap_or_else(|e| e.into_inner()).connected_port = None;
                    }
                    ControlCmd::UsbDeviceChanged => {
                        // Instant USB hotplug probe when Windows broadcasts WM_DEVICECHANGE
                        if serial.is_none() {
                            last_probe = None;
                        }
                    }
                    ControlCmd::PauseUsb(secs) => {
                        usb_paused_until = Some(Instant::now() + Duration::from_secs(secs));
                        serial = None;
                        worker_state.lock().unwrap_or_else(|e| e.into_inner()).connected_port = None;
                    }
                    ControlCmd::OpenStudio => {
                        worker_studio.open_or_focus();
                    }
                    ControlCmd::Quit => {
                        worker_stop.store(true, Ordering::SeqCst);
                        engine.etw.stop();
                        worker_studio.quit();
                        worker_taskbar.quit();
                        worker_widget.quit();
                        tray::request_tray_quit();
                        return;
                    }
                }
            }

            let usb_paused = usb_paused_until
                .map(|until| Instant::now() < until)
                .unwrap_or(false);

            // Event-driven hotplug via WM_DEVICECHANGE + gentle 10s fallback probe
            if !usb_paused
                && serial.is_none()
                && last_probe
                    .map(|t| t.elapsed() >= Duration::from_secs(10))
                    .unwrap_or(true)
            {
                last_probe = Some(Instant::now());
                if let Some(sp) = probe_device_port(explicit_port.as_deref()) {
                    if console_log {
                        println!("[USB] 已连接副屏：{}", sp.port_name);
                    }
                    worker_state.lock().unwrap_or_else(|e| e.into_inner()).connected_port =
                        Some(Arc::from(sp.port_name.as_str()));
                    serial = Some(sp);
                }
            }

            // Flush any instant tray/studio commands ($B / $P)
            if !pending_cmds.is_empty() {
                if let Some(ref sp) = serial {
                    let mut failed = false;
                    for cmd_frame in pending_cmds.drain(..) {
                        if sp.write_all(cmd_frame.as_bytes()).is_err() {
                            failed = true;
                            break;
                        }
                    }
                    if failed {
                        serial = None;
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        st.connected_port = None;
                        st.tx_errors = st.tx_errors.wrapping_add(1);
                    }
                } else {
                    pending_cmds.clear();
                }
            }

            // High-frequency RTSS peek is ONLY needed when ETW is unavailable AND RTSS is actively tracking a game.
            // When Native ETW is active, every frame is captured in kernel buffers at 1Hz worker wakeups.
            if !engine.etw.available && engine.rtss_active_game {
                engine.poll_rtss();
            }

            // Periodic hardware sample + USB frame push
            if last_send
                .map(|t| t.elapsed() >= sample_interval)
                .unwrap_or(true)
            {
                last_send = Some(Instant::now());
                let m = engine.sample(demo_mode);
                let frame = m.encode_frame();
                {
                    let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                    st.metrics = m;
                    st.sample_count = st.sample_count.wrapping_add(1);
                    st.last_frame = Arc::from(frame.trim());
                }
                // Event-driven wake for taskbar bar & desktop widget (zero sub-second polling lag)
                worker_taskbar.notify_sample();
                worker_widget.notify_sample();

                if let Some(ref sp) = serial {
                    if sp.write_all(frame.as_bytes()).is_err() {
                        if console_log {
                            println!("[USB] 连接断开，等待自动重连...");
                        }
                        serial = None;
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        st.connected_port = None;
                        st.tx_errors = st.tx_errors.wrapping_add(1);
                    } else {
                        let mut st = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                        st.tx_packets = st.tx_packets.wrapping_add(1);
                    }
                }
            }

            // Event-driven adaptive sleep via recv_timeout:
            // - Instant (<1ms) wakeup on any tray/Studio/USB hotplug command
            // - 1 Hz (1000ms) idle & Native ETW cadence (10x fewer wakeups for Ryzen deep C-states)
            // - 10 Hz (100ms) ONLY during non-admin RTSS fallback gameplay
            let next_sample_rem = last_send
                .map(|t| sample_interval.saturating_sub(t.elapsed()))
                .unwrap_or(Duration::ZERO);
            let wait_dur = if !engine.etw.available && engine.rtss_active_game {
                next_sample_rem.min(Duration::from_millis(100))
            } else {
                next_sample_rem.max(Duration::from_millis(5))
            };
            if let Ok(cmd) = rx.recv_timeout(wait_dur) {
                match cmd {
                    ControlCmd::SetPage(p) => {
                        worker_widget.set_page(p);
                        pending_cmds.push(encode_page_cmd(p));
                    }
                    ControlCmd::SetBrightness(b) => {
                        worker_widget.set_brightness(b);
                        pending_cmds.push(encode_brightness_cmd(b));
                    }
                    ControlCmd::SetDemo(d) => {
                        demo_mode = d;
                        worker_state.lock().unwrap_or_else(|e| e.into_inner()).demo_mode = d;
                    }
                    ControlCmd::RescanUsb => {
                        usb_paused_until = None;
                        serial = None;
                        last_probe = None;
                        worker_state.lock().unwrap_or_else(|e| e.into_inner()).connected_port = None;
                    }
                    ControlCmd::UsbDeviceChanged => {
                        if serial.is_none() {
                            last_probe = None;
                        }
                    }
                    ControlCmd::PauseUsb(secs) => {
                        usb_paused_until = Some(Instant::now() + Duration::from_secs(secs));
                        serial = None;
                        worker_state.lock().unwrap_or_else(|e| e.into_inner()).connected_port = None;
                    }
                    ControlCmd::OpenStudio => {
                        worker_studio.open_or_focus();
                    }
                    ControlCmd::Quit => {
                        worker_stop.store(true, Ordering::SeqCst);
                        engine.etw.stop();
                        worker_studio.quit();
                        worker_taskbar.quit();
                        worker_widget.quit();
                        tray::request_tray_quit();
                        return;
                    }
                }
            }
        }
        engine.etw.stop();
    });

    tray::run_tray_loop(
        state,
        tx,
        stop_flag,
        widget.clone(),
        studio.clone(),
        taskbar.clone(),
    );
    studio.quit();
    taskbar.quit();
    widget.quit();
    let _ = worker.join();

    unsafe {
        CloseHandle(singleton_mutex);
    }
}
