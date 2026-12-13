//! Only this short-lived, restartable process enters vendor drivers. One bounded
//! request in flight keeps a wedged driver from filling pipes or blocking the UI.
use super::*;
use std::io::{BufRead, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};

const TIMEOUT: Duration = Duration::from_secs(6);
const BACKOFF: Duration = Duration::from_secs(10);

pub fn serve() {
    let diagnostic = env::args().nth(2).as_deref() == Some("diagnostic");
    // An independent pipe reader also observes parent death while a driver hangs.
    let (send, requests) = mpsc::sync_channel(1);
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                return;
            }
        }
        std::process::exit(0);
    });
    thread::spawn(|| unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let _hook = etw_fps::ForegroundHook::install();
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    });
    let mut devices = DeviceReaders::new(diagnostic);
    let mut out = std::io::stdout().lock();
    let mut previous = String::new();
    for request in requests {
        if request == "quit" {
            break;
        }
        if request == "resume" {
            devices.on_power_resume();
        } else {
            devices.devices_changed |= request == "rescan";
        }
        let m = devices.sample();
        let names = [
            devices.amd_cpu.status.as_str(),
            devices.amd_cpu.cpu_brand.as_str(),
            devices.gpu_source.as_str(),
            devices.gpu.as_ref().map_or("", GpuReader::name),
            devices.etw.source.as_str(),
        ]
        .map(|s| s.replace(['\t', '\n', '\r'], " "))
        .join("\t");
        let mut line = m.fields().map(|v| format!("{:08x}", v.to_bits())).join(" ");
        if previous != names {
            line.push('\t');
            line.push_str(&names);
            previous = names;
        }
        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}

struct Worker {
    child: Child,
    input: ChildStdin,
    replies: mpsc::Receiver<String>,
    pending: Option<Instant>,
    diagnostic: bool,
}
impl Worker {
    fn start(diagnostic: bool) -> std::io::Result<Self> {
        let mut child = Command::new(env::current_exe()?)
            .args([
                "--collector-worker",
                if diagnostic { "diagnostic" } else { "resident" },
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (tx, replies) = mpsc::sync_channel(1);
        thread::spawn(move || {
            for line in std::io::BufReader::new(output)
                .lines()
                .map_while(Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            replies,
            pending: None,
            diagnostic,
        })
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = writeln!(self.input, "quit");
        let until = Instant::now() + Duration::from_millis(150);
        let mut exited = false;
        while Instant::now() < until {
            if self.child.try_wait().ok().flatten().is_some() {
                exited = true;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        if !exited {
            let _ = self.child.kill();
            let kill_wait = Instant::now() + Duration::from_millis(60);
            while Instant::now() < kill_wait {
                if self.child.try_wait().ok().flatten().is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        // Always clean up any orphaned ETW session left behind if the worker was killed
        // or exited before running EtwFpsMonitor::stop().
        crate::etw_fps::cleanup_unowned_session(self.diagnostic);
    }
}
// A queued reply proves the worker is responsive even if the parent woke late.
fn receive_reply(rx: &mpsc::Receiver<String>, sent: Instant, budget: Duration) -> Result<Option<String>, ()> {
    let remaining = TIMEOUT.saturating_sub(sent.elapsed());
    match rx.recv_timeout(budget.min(remaining)) {
        Ok(line) => Ok(Some(line)),
        Err(mpsc::RecvTimeoutError::Timeout) if sent.elapsed() < TIMEOUT => Ok(None),
        Err(_) => Err(()),
    }
}

#[cfg(test)]
mod reply_tests {
    use super::*;
    #[test]
    fn late_poll_consumes_queued_reply_but_expires_empty_request() {
        let (tx,rx)=mpsc::channel();
        let old=Instant::now()-TIMEOUT-Duration::from_secs(1);
        tx.send("ready".into()).unwrap();
        assert_eq!(receive_reply(&rx,old,Duration::ZERO),Ok(Some("ready".into())));
        assert_eq!(receive_reply(&rx,old,Duration::ZERO),Err(()));
        assert_eq!(receive_reply(&rx,Instant::now(),Duration::ZERO),Ok(None));
    }
}
pub struct Client {
    worker: Option<Worker>,
    diagnostic: bool,
    wait_budget: Duration,
    device_sample_at: Instant,
    retry: Instant,
    rescan: bool,
    sys: SysInfoReader,
    sensors: metrics::SensorCache,
    names: [String; 5],
}
impl Client {
    pub fn new(diagnostic: bool, interval: Duration) -> Self {
        Self {
            worker: None,
            wait_budget: if diagnostic { Duration::from_secs(2) } else { (interval / 3).min(Duration::from_millis(80)) },
            device_sample_at: Instant::now(),
            diagnostic,
            retry: Instant::now(),
            rescan: false,
            sys: SysInfoReader::new(),
            sensors: metrics::SensorCache::new(),
            names: Default::default(),
        }
    }
    fn read_device(&mut self) -> Result<Metrics, ()> {
        let now = Instant::now();
        if self.worker.is_none() {
            if now < self.retry {
                return Ok(Metrics::missing());
            }
            self.worker = Some(Worker::start(self.diagnostic).map_err(|_| ())?);
        }
        let worker = self.worker.as_mut().unwrap();
        if worker.pending.is_none() {
            writeln!(
                worker.input,
                "{}",
                if self.rescan { "rescan" } else { "sample" }
            )
            .map_err(|_| ())?;
            self.rescan = false;
            worker.pending = Some(now);
        }
        let sent = worker.pending.unwrap();
        let Some(line) = receive_reply(&worker.replies, sent, self.wait_budget)? else {
            return Ok(Metrics::missing());
        };
        self.device_sample_at = sent;
        worker.pending = None;
        let (metrics, names_opt) = parse_worker_line(&line)?;
        if let Some(names) = names_opt {
            if self.names[2] != names[2] {
                self.sensors.invalidate_gpu();
            }
            self.names = names;
        }
        Ok(metrics)
    }
    pub fn sample(&mut self) -> Metrics {
        let mut sample = self.read_device().unwrap_or_else(|_| {
            self.worker = None;
            self.retry = Instant::now() + BACKOFF;
            self.sensors = metrics::SensorCache::new();
            self.names =
                ["采集进程无响应", "", "采集进程无响应", "", "采集进程无响应"].map(str::to_owned);
            Metrics::missing()
        });
        sample.cpu_usage = self.sys.read_cpu_usage();
        (sample.ram_used_gb, sample.ram_total_gb) = self.sys.read_ram_gb();
        self.sensors.update_at(sample, Instant::now(),self.device_sample_at)
    }
}

struct DeviceSnapshot {
    sensors: metrics::SensorCache,
    names: [String; 5],
    rescan: bool,
    resume: bool,
    locked: bool,
    stop: bool,
}

impl DeviceSnapshot {
    fn new() -> Self {
        Self {
            sensors: metrics::SensorCache::new(),
            names: Default::default(),
            rescan: false,
            resume: false,
            locked: false,
            stop: false,
        }
    }

    fn apply_worker_reply(&mut self, m: Metrics, names_opt: Option<[String; 5]>, at: Instant) {
        if let Some(names) = names_opt {
            if self.names[2] != names[2] {
                self.sensors.invalidate_gpu();
            }
            self.names = names;
        }
        let _ = self.sensors.update_at(m, at, at);
    }

    fn sample_with_host(&mut self, cpu_usage: f32, ram_used_gb: f32, ram_total_gb: f32, now: Instant) -> Metrics {
        let mut host = Metrics::missing();
        host.cpu_usage = cpu_usage;
        host.ram_used_gb = ram_used_gb;
        host.ram_total_gb = ram_total_gb;
        self.sensors.update_at(host, now, now)
    }
}

/// Non-blocking resident collector facade: runs the isolated `--collector-worker` process on a
/// dedicated supervisor thread so slow/wedged vendor drivers NEVER stall main scheduling or
/// control commands (`SetPage`, `SetBrightness`, `LeaseUsb`, `Quit`).
pub struct AsyncClient {
    shared: Arc<(Mutex<DeviceSnapshot>, std::sync::Condvar)>,
    supervisor: Option<thread::JoinHandle<()>>,
    sys: SysInfoReader,
    names: [String; 5],
}

fn parse_worker_line(line: &str) -> Result<(Metrics, Option<[String; 5]>), ()> {
    let mut parts = line.split('\t');
    let mut values = [f32::NAN; 14];
    let mut numbers = parts.next().ok_or(())?.split_ascii_whitespace();
    for v in &mut values {
        *v = f32::from_bits(u32::from_str_radix(numbers.next().ok_or(())?, 16).map_err(|_| ())?);
    }
    let names = if let Some(cpu) = parts.next() {
        Some(
            [
                cpu,
                parts.next().ok_or(())?,
                parts.next().ok_or(())?,
                parts.next().ok_or(())?,
                parts.next().ok_or(())?,
            ]
            .map(str::to_owned),
        )
    } else {
        None
    };
    Ok((Metrics::from_fields(values), names))
}

fn sample_anchor(due: Instant, started: Instant, reset: bool) -> Instant {
    if reset || started < due { started } else { due }
}

impl AsyncClient {
    pub fn new(interval: Duration, wake_on_first: Option<mpsc::Sender<ControlCmd>>) -> Self {
        let shared = Arc::new((Mutex::new(DeviceSnapshot::new()), std::sync::Condvar::new()));
        let bg = Arc::clone(&shared);
        let supervisor = thread::spawn(move || {
            let (lock, cv) = &*bg;
            let mut worker: Option<Worker> = None;
            let mut retry = Instant::now();
            let mut next_tick = Instant::now();
            let mut notified_first = false;
            loop {
                let (stop, rescan, resume, locked) = {
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    let r = std::mem::take(&mut st.rescan);
                    let p = std::mem::take(&mut st.resume);
                    (st.stop, r, p, st.locked)
                };
                if stop {
                    break;
                }

                // Notifications may interrupt a future deadline. Rebase once,
                // otherwise every lock/unlock or rescan adds another interval.
                let started = Instant::now();
                next_tick = sample_anchor(next_tick, started, resume || rescan);
                let mut failed = false;
                if worker.is_none() {
                    if Instant::now() >= retry {
                        match Worker::start(false) {
                            Ok(w) => worker = Some(w),
                            Err(_) => failed = true,
                        }
                    }
                }
                if let Some(w) = worker.as_mut() {
                    if w.pending.is_none() {
                        let req = if resume {
                            "resume"
                        } else if rescan {
                            "rescan"
                        } else {
                            "sample"
                        };
                        if writeln!(w.input, "{req}").is_err() {
                            failed = true;
                        } else {
                            w.pending = Some(Instant::now());
                        }
                    }
                    if !failed {
                        let sent = w.pending.unwrap();
                        loop {
                            if lock.lock().unwrap_or_else(|e| e.into_inner()).stop {
                                break;
                            }
                            match receive_reply(&w.replies, sent, Duration::from_millis(60)) {
                                Ok(Some(line)) => {
                                    w.pending = None;
                                    match parse_worker_line(&line) {
                                        Ok((m, names_opt)) => {
                                            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                                            st.apply_worker_reply(m, names_opt, Instant::now());
                                            drop(st);
                                            if !notified_first {
                                                notified_first = true;
                                                if let Some(tx) = &wake_on_first {
                                                    let _ = tx.send(ControlCmd::DeviceReady);
                                                }
                                            }
                                        }
                                        Err(()) => failed = true,
                                    }
                                    break;
                                }
                                Ok(None) => continue,
                                Err(()) => {
                                    failed = true;
                                    break;
                                }
                            }
                        }
                    }
                }
                if failed {
                    worker = None;
                    retry = Instant::now() + BACKOFF;
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    st.sensors = metrics::SensorCache::new();
                    st.names = ["采集进程无响应", "", "采集进程无响应", "", "采集进程无响应"]
                        .map(str::to_owned);
                }

                let step = if locked {
                    interval.max(Duration::from_secs(5))
                } else {
                    interval
                };
                next_tick = (next_tick + step).max(Instant::now() + Duration::from_millis(20));
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                while !st.stop && !st.rescan && !st.resume && st.locked == locked {
                    let wait = next_tick.saturating_duration_since(Instant::now());
                    if wait.is_zero() {
                        break;
                    }
                    st = cv.wait_timeout(st, wait).unwrap_or_else(|e| e.into_inner()).0;
                }
            }
            drop(worker);
        });
        Self {
            shared,
            supervisor: Some(supervisor),
            sys: SysInfoReader::new(),
            names: Default::default(),
        }
    }

    pub fn display_changed(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).rescan = true;
        cv.notify_one();
    }

    pub fn power_resume(&mut self, locked: bool) {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.sensors = metrics::SensorCache::new();
        st.resume = true;
        st.locked = locked;
        cv.notify_one();
    }

    pub fn set_session_locked(&mut self, locked: bool) {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if st.locked != locked {
            st.locked = locked;
            cv.notify_one();
        }
    }

    pub fn sample(&mut self) -> Metrics {
        let cpu_usage = self.sys.read_cpu_usage();
        let (ram_used_gb, ram_total_gb) = self.sys.read_ram_gb();
        let now = Instant::now();
        let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let out = st.sample_with_host(cpu_usage, ram_used_gb, ram_total_gb, now);
        self.names = st.names.clone();
        out
    }

    pub fn publish_sources(&self, st: &mut SharedState) {
        if st.cpu_source.as_ref() != self.names[0] {
            st.cpu_source = Arc::from(self.names[0].as_str());
            let (a, b) = format_cpu_nameplates(&self.names[1]);
            st.cpu_short = a.into();
            st.cpu_full = b.into();
        }
        if st.gpu_source.as_ref() != self.names[2] {
            st.gpu_source = Arc::from(self.names[2].as_str());
            let (a, b) = format_gpu_nameplates(&self.names[3]);
            st.gpu_short = a.into();
            st.gpu_full = b.into();
        }
        if st.fps_source.as_ref() != self.names[4] {
            st.fps_source = Arc::from(self.names[4].as_str());
        }
    }
}

impl Drop for AsyncClient {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
        cv.notify_one();
        if let Some(h) = self.supervisor.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn lock_then_unlock_rebases_future_deadline() {
        let start = Instant::now();
        let t = |ms| start + Duration::from_millis(ms);
        let lock_due = sample_anchor(t(1000), t(100), false) + Duration::from_secs(5);
        let next = sample_anchor(lock_due, t(200), false) + Duration::from_secs(1);
        assert_eq!(next, t(1200));
        assert_eq!(sample_anchor(next, t(1205), false), next);
        assert_eq!(sample_anchor(next, t(2000), true), t(2000));
    }

    #[test]
    fn fast_fps_reply_preserves_hardware_sample() {
        let t0 = Instant::now();
        let mut snap = DeviceSnapshot::new();

        // First reply at t0 includes hardware sensors (GPU 43°C) + FPS
        let mut hw = Metrics::missing();
        hw.gpu_temp = 43.0;
        hw.gpu_power_w = 22.0;
        hw.fps = 120.0;
        snap.apply_worker_reply(hw, None, t0);

        // Subsequent 10 Hz replies before the 950 ms hardware gate carry only FPS (hardware = NaN)
        let mut fps_only = Metrics::missing();
        fps_only.fps = 144.0;
        snap.apply_worker_reply(fps_only, None, t0 + Duration::from_millis(100));
        snap.apply_worker_reply(fps_only, None, t0 + Duration::from_millis(200));

        // Main thread samples 230 ms later: GPU reading must still be valid (43°C) and FPS updated (144)
        let merged = snap.sample_with_host(15.0, 12.5, 32.0, t0 + Duration::from_millis(230));
        assert_ne!(merged.valid & metrics::GPU_TEMP, 0);
        assert_eq!(merged.gpu_temp, 43.0);
        assert_ne!(merged.valid & metrics::FPS, 0);
        assert_eq!(merged.fps, 144.0);
        assert_ne!(merged.valid & metrics::CPU_USAGE, 0);
        assert_eq!(merged.cpu_usage, 15.0);
    }
}
