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
        devices.devices_changed |= request == "rescan";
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
        })
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = writeln!(self.input, "quit");
        let until = Instant::now() + Duration::from_millis(150);
        while Instant::now() < until {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        // Never wait indefinitely for a kernel driver on the agent thread.
        let _ = self.child.try_wait();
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
    pub fn display_changed(&mut self) {
        self.rescan = true;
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
        let mut parts = line.split('\t');
        let mut values = [f32::NAN; 14];
        let mut numbers = parts.next().ok_or(())?.split_ascii_whitespace();
        for v in &mut values {
            *v =
                f32::from_bits(u32::from_str_radix(numbers.next().ok_or(())?, 16).map_err(|_| ())?);
        }
        if let Some(cpu) = parts.next() {
            let names = [
                cpu,
                parts.next().ok_or(())?,
                parts.next().ok_or(())?,
                parts.next().ok_or(())?,
                parts.next().ok_or(())?,
            ];
            if self.names[2] != names[2] {
                self.sensors.invalidate_gpu();
            }
            self.names = names.map(str::to_owned);
        }
        Ok(Metrics::from_fields(values))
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
