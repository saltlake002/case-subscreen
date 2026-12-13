use std::ptr;
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::Communication::{
    ClearCommError, GetCommState, PurgeComm, SetCommState, SetCommTimeouts, COMMTIMEOUTS, COMSTAT,
    DCB, PURGE_RXCLEAR, PURGE_TXCLEAR,
};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
};

// Ownership is thread-affine. The kernel releases it on process death.
struct PortLease(HANDLE);
impl PortLease {
    fn acquire(port:&str)->Result<Self,String>{
        use windows_sys::Win32::System::Threading::{CreateMutexW,WaitForSingleObject};
        let port=port.trim_start_matches(r"\\.\").to_ascii_uppercase();
        if !port.strip_prefix("COM").is_some_and(|n| !n.is_empty() && n.bytes().all(|b|b.is_ascii_digit())) {return Err("无效串口".into())}
        let name:Vec<u16>=format!(r"Global\CaseSubscreen.Port.{port}").encode_utf16().chain(Some(0)).collect();
        let h=unsafe{CreateMutexW(ptr::null(),0,name.as_ptr())};
        if h.is_null(){return Err(std::io::Error::last_os_error().to_string())}
        if matches!(unsafe{WaitForSingleObject(h,0)},0|0x80){Ok(Self(h))}else{unsafe{CloseHandle(h)};Err("串口维护中".into())}
    }
}
impl Drop for PortLease {
    fn drop(&mut self){unsafe{windows_sys::Win32::System::Threading::ReleaseMutex(self.0); CloseHandle(self.0);}}
}
#[derive(Default)]
struct RxLines {
    partial: Vec<u8>,
    queued: std::collections::VecDeque<String>,
}

impl RxLines {
    fn feed(&mut self, bytes: &[u8]) -> Result<(), String> {
        for &byte in bytes {
            match byte {
                b'$' => { self.partial.clear(); self.partial.push(byte); }
                b'\n' => {
                    if let Ok(line) = std::str::from_utf8(&self.partial) {
                        if line.starts_with('$') {
                            if self.queued.len() >= 128 { return Err("串口消息积压".into()); }
                            self.queued.push_back(line.to_owned());
                        }
                    }
                    self.partial.clear();
                }
                b'\r' => {}
                _ if self.partial.len() < 256 => self.partial.push(byte),
                _ => self.partial.clear(),
            }
        }
        Ok(())
    }

    fn take(&mut self, prefix: &str) -> Option<String> {
        let i = self.queued.iter().position(|s| s.starts_with(prefix))?;
        self.queued.remove(i)
    }
}

pub struct SerialPort {
    rx: std::cell::RefCell<RxLines>,
    extended: bool,
    _lease:PortLease,
    handle: HANDLE,
    pub port_name: String,
}



impl SerialPort {
    pub fn open(port_name: &str, read_timeout_ms: u32) -> Result<Self, String> {
        let lease=PortLease::acquire(port_name)?;
        let dev_path = if port_name.starts_with(r"\\.\") {
            port_name.to_string()
        } else {
            format!(r"\\.\{}", port_name)
        };
        let wide: Vec<u16> = dev_path.encode_utf16().chain(std::iter::once(0)).collect();

        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(format!("无法打开串口 {}", port_name));
        }

        unsafe {
            let mut dcb: DCB = std::mem::zeroed();
            dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
            if GetCommState(handle, &mut dcb) == 0 {
                CloseHandle(handle);
                return Err("GetCommState 失败".to_string());
            }

            dcb.BaudRate = 115200;
            dcb.ByteSize = 8;
            dcb.Parity = 0; // NOPARITY
            dcb.StopBits = 0; // ONESTOPBIT
            // fBinary=1 (bit 0), fDtrControl=1 DTR_CONTROL_ENABLE (bits 4..5), fRtsControl=0 (RTS off)
            // Keeping RTS=0 prevents accidentally triggering ESP32-P4 auto-reset if UART cable is also connected.
            dcb._bitfield = (1 << 0) | (1 << 4);

            if SetCommState(handle, &dcb) == 0 {
                CloseHandle(handle);
                return Err("SetCommState 失败".to_string());
            }

            let timeouts = COMMTIMEOUTS {
                ReadIntervalTimeout: 30,
                ReadTotalTimeoutMultiplier: 0,
                ReadTotalTimeoutConstant: read_timeout_ms,
                WriteTotalTimeoutMultiplier: 0,
                WriteTotalTimeoutConstant: 500,
            };
            if SetCommTimeouts(handle, &timeouts) == 0 {
                CloseHandle(handle);
                return Err("SetCommTimeouts 失败".to_string());
            }

            PurgeComm(handle, PURGE_RXCLEAR | PURGE_TXCLEAR);
        }

        Ok(Self {
            _lease:lease,handle, rx: Default::default(), extended: false,
            port_name: port_name.to_string(),
        })
    }

    pub fn write_all(&self, data: &[u8]) -> Result<(), String> {
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                self.handle,
                data.as_ptr(),
                data.len() as u32,
                &mut written,
                ptr::null_mut(),
            )
        };
        if ok == 0 || written as usize != data.len() {
            return Err("串口写入失败".to_string());
        }
        Ok(())
    }

    fn handshake(&mut self) -> Option<String> {
        if self.write_all(b"$PING\n").is_err() { return None }
        let line = self.wait_for_prefix("$PONG,", Duration::from_millis(250)).ok()?;
        self.extended = line.split(',').skip(5).any(|cap| cap == "M2");
        parse_pong_firmware(&line)
    }

    pub fn wait_for_prefix(&self, prefix: &str, timeout: Duration) -> Result<String, String> {
        let end = Instant::now() + timeout;
        let mut buf = [0u8; 128];
        let mut rx = self.rx.borrow_mut();
        loop {
            if let Some(line) = rx.take(prefix) { return Ok(line); }
            if Instant::now() >= end { return Err(format!("等待 {prefix} 超时")); }
            let mut count = 0;
            if unsafe { ReadFile(self.handle, buf.as_mut_ptr(), buf.len() as u32, &mut count, ptr::null_mut()) } == 0 {
                return Err("串口读取失败".into());
            }
            rx.feed(&buf[..count as usize])?;
        }
    }

    fn drain_rx(&self, mut on_line: impl FnMut(&str)) {
        let mut rx = self.rx.borrow_mut();
        while let Some(line) = rx.queued.pop_front() { on_line(&line); }
        let mut stat: COMSTAT = unsafe { std::mem::zeroed() };
        let mut errs = 0u32;
        if unsafe { ClearCommError(self.handle, &mut errs, &mut stat) } == 0 || stat.cbInQue == 0 {
            return;
        }
        let mut remaining = (stat.cbInQue as usize).min(1024);
        let mut buf = [0u8; 128];
        while remaining > 0 {
            let want = remaining.min(buf.len()) as u32;
            let mut got = 0u32;
            if unsafe { ReadFile(self.handle, buf.as_mut_ptr(), want, &mut got, ptr::null_mut()) } == 0 || got == 0 {
                break;
            }
            remaining = remaining.saturating_sub(got as usize);
            if rx.feed(&buf[..got as usize]).is_err() { break; }
            while let Some(line) = rx.queued.pop_front() { on_line(&line); }
        }
    }

}

impl Drop for SerialPort {
    fn drop(&mut self) {
        if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Lists active Windows COM ports from `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM`,
/// prioritizing USB CDC ACM devices (`USBSER*`) before motherboard legacy COM ports.
pub fn list_com_ports() -> Vec<(String, bool)> {
    let subkey: Vec<u16> = r"HARDWARE\DEVICEMAP\SERIALCOMM"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut key: HKEY = ptr::null_mut();
    let mut ports = Vec::new();

    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return ports;
        }
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = [0u16; 64];
            let mut data_bytes = (data_buf.len() * 2) as u32;
            let mut val_type = 0u32;

            let rc = RegEnumValueW(
                key,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null_mut(),
                &mut val_type,
                data_buf.as_mut_ptr() as *mut u8,
                &mut data_bytes,
            );
            if rc != 0 {
                break;
            }
            idx += 1;

            if val_type == REG_SZ && data_bytes >= 2 {
                let dev_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let wlen = (data_bytes as usize) / 2;
                let port = String::from_utf16_lossy(&data_buf[..wlen])
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
                if port.strip_prefix("COM").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
                    let up = dev_name.to_ascii_uppercase();
                    // Skip Windows Bluetooth SPP virtual ports (opening them blocks kernel for 5~15s)
                    if up.contains("BTHMODEM") {
                        continue;
                    }
                    let is_usb = up.contains("USBSER")
                        || up.contains("SILABSER")
                        || up.contains("CH341")
                        || up.contains("VCP")
                        || up.contains("FTDI");
                    ports.push((port, is_usb));
                }
            }
        }
        RegCloseKey(key);
    }

    ports.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ports
}


use std::sync::{Arc, Mutex, mpsc};
use std::sync::atomic::{AtomicBool, Ordering};
use crate::tray::{ControlCmd, SharedState};
use crate::metrics::{
    encode_art_clear_cmd, encode_art_put_cmd, encode_brightness_cmd, encode_light_theme_cmd,
    encode_local_time_cmd, encode_mode_cmd, encode_nameplates_cmd, encode_np_bmp_cmd,
    encode_np_clear_cmd, encode_page_cmd, encode_rot180_cmd, encode_sleep_cmd, encode_theme_cmd,
    parse_device_action, parse_device_state, parse_pong_firmware,
};

pub type LeaseRequest = mpsc::Sender<mpsc::Sender<()>>;

#[derive(Default)]
struct Outbox {
    frame: Option<(Arc<str>, Instant, u16)>,
    dim: bool,
    audio_frame: Option<Arc<str>>,
    media_frame: Option<Arc<str>>,
    pad_frame: Option<Arc<str>>,
    pad_cfg_frames: Option<Arc<[String]>>,
    ai_frames: Vec<String>,
    art_payload: Option<Option<Arc<[u8]>>>,
    np_bmp_payload: Option<Option<(u16, u16, Arc<[u8]>)>>,
    page: Option<u8>,
    mode: Option<u8>,
    brightness: Option<u8>,
    theme: Option<(u32, u8, u8)>,
    light_theme: Option<bool>,
    rot180: Option<bool>,
    sleep: Option<bool>,
    rescan: bool,
    hotplug: bool,
    lease: Option<LeaseRequest>,
}

#[derive(Clone)]
pub struct LinkSender {
    outbox: Arc<Mutex<Outbox>>,
    wake: mpsc::SyncSender<()>,
}

impl LinkSender {
    fn update(&self, f: impl FnOnce(&mut Outbox)) {
        f(&mut self.outbox.lock().unwrap_or_else(|e| e.into_inner()));
        let _ = self.wake.try_send(());
    }
    pub fn publish_audio(&self, frame: Arc<str>) { self.update(|o| o.audio_frame = Some(frame)); }
    pub fn publish_media(&self, frame: Arc<str>) { self.update(|o| o.media_frame = Some(frame)); }
    pub fn publish_pad(&self, frame: Arc<str>) { self.update(|o| o.pad_frame = Some(frame)); }
    pub fn publish_ai(&self, frames: Arc<[String]>) {
        self.update(|o| {
            // Keep queue bounded while preserving newest AI state/quota/usage frames
            if o.ai_frames.len() > 64 {
                o.ai_frames.clear();
            }
            o.ai_frames.extend(frames.iter().cloned());
        });
    }
    pub fn publish_art(&self, jpeg: Option<Arc<[u8]>>) { self.update(|o| o.art_payload = Some(jpeg)); }
    pub fn publish_np_bmp(&self, bmp: Option<(u16, u16, Arc<[u8]>)>) { self.update(|o| o.np_bmp_payload = Some(bmp)); }
}

pub struct Link {
    outbox: Arc<Mutex<Outbox>>,
    wake: mpsc::SyncSender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

impl Link {
    pub fn start(
        port: Option<String>,
        state: Arc<Mutex<SharedState>>,
        stop: Arc<AtomicBool>,
        cmd_tx: Option<mpsc::Sender<ControlCmd>>,
    ) -> Self {
        let prefs = crate::widget_state::WidgetPrefs::load();
        let outbox = Arc::new(Mutex::new(Outbox {
            page: Some(prefs.active_face.min(3)),
            mode: Some(prefs.mode.min(4)),
            brightness: Some(prefs.brightness),
            theme: Some((prefs.accent_rgb, prefs.cpu_alert_c, prefs.gpu_alert_c)),
            light_theme: Some(prefs.light_theme),
            rot180: Some(prefs.rot180),
            ..Default::default()
        }));
        let (wake, rx) = mpsc::sync_channel(1);
        let shared = outbox.clone();
        let stopping = stop.clone();
        let worker = std::thread::spawn(move || run_link(port, state, shared, rx, stopping, cmd_tx));
        Self {outbox, wake, worker: Some(worker), stop}
    }

    pub fn sender(&self) -> LinkSender {
        LinkSender {
            outbox: Arc::clone(&self.outbox),
            wake: self.wake.clone(),
        }
    }

    fn update(&self, f: impl FnOnce(&mut Outbox)) {
        f(&mut self.outbox.lock().unwrap_or_else(|e| e.into_inner()));
        let _ = self.wake.try_send(());
    }
    pub fn publish(&self, frame: Arc<str>, sampled_at: Instant, valid: u16) { self.update(|o| o.frame = Some((frame,sampled_at,valid))); }
    pub fn set_page(&self, p: u8) { self.update(|o| { o.page = Some(p.min(3)); o.mode = Some(0); }); }
    pub fn set_mode(&self, m: u8) { self.update(|o| o.mode = Some(m.min(4))); }
    pub fn set_brightness(&self, b: u8) { self.update(|o| o.brightness = Some(b)); }
    pub fn set_theme(&self, rgb: u32, cpu_alert_c: u8, gpu_alert_c: u8) {
        self.update(|o| o.theme = Some((rgb & 0x00FF_FFFF, cpu_alert_c.clamp(60, 100), gpu_alert_c.clamp(60, 100))));
    }
    pub fn set_light_theme(&self, light: bool) { self.update(|o| o.light_theme = Some(light)); }
    pub fn set_rot180(&self, rot180: bool) { self.update(|o| o.rot180 = Some(rot180)); }
    pub fn set_idle_dim(&self, dim: bool) { self.update(|o| o.dim = dim); }
    pub fn set_sleep(&self, sleep: bool) { self.update(|o| o.sleep = Some(sleep)); }
    pub fn set_pad_cfg(&self, frames: Arc<[String]>) { self.update(|o| o.pad_cfg_frames = Some(frames)); }
    pub fn rescan(&self, force: bool) { self.update(|o| { o.hotplug = true; o.rescan |= force; }); }
    pub fn lease(&self, req: LeaseRequest) { self.update(|o| { if o.lease.is_none() { o.lease = Some(req); } }); }
}

impl Drop for Link {
    fn drop(&mut self) {
        use std::os::windows::io::AsRawHandle;
        self.stop.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
        if let Some(thread) = self.worker.take() {
            let until = Instant::now() + Duration::from_secs(1);
            while !thread.is_finished() && Instant::now() < until {
                unsafe { windows_sys::Win32::System::IO::CancelSynchronousIo(thread.as_raw_handle()); }
                std::thread::sleep(Duration::from_millis(10));
            }
            if thread.is_finished() { let _ = thread.join(); }
        }
    }
}

fn run_link(explicit: Option<String>, state: Arc<Mutex<SharedState>>, shared: Arc<Mutex<Outbox>>,
            wake: mpsc::Receiver<()>, stop: Arc<AtomicBool>, cmd_tx: Option<mpsc::Sender<ControlCmd>>) {
    let mut port: Option<SerialPort> = None;
    let mut candidates = Vec::new().into_iter();
    let mut next_probe = Instant::now();
    let mut sent = (None, None);
    let mut sent_mode: Option<u8> = None;
    let mut sent_theme: Option<(u32, u8, u8)> = None;
    let mut sent_names: Option<(Arc<str>, Arc<str>, Arc<str>, Arc<str>)> = None;
    let mut sent_light: Option<bool> = None;
    let mut sent_rot180: Option<bool> = None;
    let mut sent_dim = None;
    let mut sent_sleep: Option<bool> = None;
    let mut sent_pad_cfg: Option<Arc<[String]>> = None;
    let mut next_time_sync = Instant::now();
    let mut latest = None;
    let mut latest_audio: Option<Arc<str>> = None;
    let mut latest_media: Option<Arc<str>> = None;
    let mut latest_pad: Option<Arc<str>> = None;
    let mut pending_ai: Vec<String> = Vec::new();
    let mut pending_art: Option<Option<Arc<[u8]>>> = None;
    let mut pending_np: Option<Option<(u16, u16, Arc<[u8]>)>> = None;
    while !stop.load(Ordering::Acquire) {
        let (mut page, mut mode, mut brightness, theme, mut light_theme, mut rot180, sleep, dim, pad_cfg, lease, hotplug, reset) = {
            let mut out = shared.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(frame) = out.frame.take() { latest = Some(frame); }
            if let Some(af) = out.audio_frame.take() { latest_audio = Some(af); }
            if let Some(mf) = out.media_frame.take() { latest_media = Some(mf); }
            if let Some(pf) = out.pad_frame.take() { latest_pad = Some(pf); }
            if !out.ai_frames.is_empty() { pending_ai.append(&mut out.ai_frames); }
            if let Some(ap) = out.art_payload.take() { pending_art = Some(ap); }
            if let Some(np) = out.np_bmp_payload.take() { pending_np = Some(np); }
            (out.page, out.mode, out.brightness, out.theme, out.light_theme, out.rot180, out.sleep, out.dim, out.pad_cfg_frames.clone(), out.lease.take(), std::mem::take(&mut out.hotplug), std::mem::take(&mut out.rescan))
        };
        if reset || lease.is_some() {
            port = None;
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.connected_port = None;
            st.device_firmware = None;
        }
        if let Some(req) = lease {
            let (release, done) = mpsc::channel();
            if req.send(release).is_ok() {
                while !stop.load(Ordering::Acquire) && matches!(done.recv_timeout(Duration::from_millis(200)),Err(mpsc::RecvTimeoutError::Timeout)) {}
            }
            candidates = Vec::new().into_iter();
            next_probe = Instant::now();
            continue;
        }
        if hotplug && port.is_none() { next_probe = Instant::now(); }
        if port.is_none() {
            if candidates.len() == 0 && Instant::now() >= next_probe {
                candidates = if let Some(p) = &explicit { vec![p.clone()] } else {
                    list_com_ports().into_iter().filter(|(_,usb)| *usb).map(|(p,_)| p).collect()
                }.into_iter();
                next_probe = Instant::now() + Duration::from_secs(10);
            }
            if let Some(p) = candidates.next() {
                if let Ok(mut sp) = SerialPort::open(&p, 40) {
                    if let Some(fw) = sp.handshake() {
                        {
                            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                            st.connected_port = Some(Arc::from(sp.port_name.as_str()));
                            st.device_firmware = Some(Arc::from(fw.as_str()));
                        }
                        port = Some(sp);
                        sent = (None, None);
                        sent_mode = None;
                        sent_theme = None;
                        sent_names = None;
                        sent_light = None;
                        sent_rot180 = None;
                        sent_sleep = None;
                        sent_dim = None;
                        latest_pad = None;
                        if let Some(tx) = &cmd_tx { let _ = tx.send(ControlCmd::RefreshPad); }
                        sent_pad_cfg = None;
                        next_time_sync = Instant::now();
                    }
                }
                continue;
            }
        }
        if let Some(sp) = &port {
            // Drain any asynchronous $STATE / $ACT updates emitted by local touchscreen actions before writing.
            sp.drain_rx(|line| {
                if let Some((dp, dbl, dlight, drot, dmode)) = parse_device_state(line) {
                    {
                        let mut out = shared.lock().unwrap_or_else(|e| e.into_inner());
                        out.page = Some(dp.min(3));
                        if let Some(m) = dmode {
                            out.mode = Some(m);
                        }
                        out.brightness = Some(dbl);
                        out.light_theme = Some(dlight);
                        out.rot180 = Some(drot);
                    }
                    page = Some(dp.min(3));
                    if let Some(m) = dmode {
                        mode = Some(m);
                        sent_mode = Some(m);
                    }
                    brightness = Some(dbl);
                    light_theme = Some(dlight);
                    rot180 = Some(drot);
                    sent = (Some(dp.min(3)), Some(dbl));
                    sent_light = Some(dlight);
                    sent_rot180 = Some(drot);
                    if let Some(tx) = &cmd_tx {
                        let _ = tx.send(ControlCmd::DeviceStateSync {
                            face: dp.min(3),
                            mode: dmode,
                            brightness: dbl,
                            light_theme: dlight,
                            rot180: drot,
                        });
                    }
                } else if let Some(act) = parse_device_action(line) {
                    if let Some(tx) = &cmd_tx {
                        let _ = tx.send(ControlCmd::DeviceAction(act));
                    }
                }
            });

            let cur_names = {
                let st = state.lock().unwrap_or_else(|e| e.into_inner());
                (st.cpu_short.clone(), st.cpu_full.clone(), st.gpu_short.clone(), st.gpu_full.clone())
            };
            let result = (|| {
                if page != sent.0 {
                    if let Some(p) = page { sp.write_all(encode_page_cmd(p).as_bytes())?; }
                    sent.0 = page;
                }
                if mode != sent_mode {
                    if let Some(m) = mode { sp.write_all(encode_mode_cmd(m).as_bytes())?; }
                    sent_mode = mode;
                }
                if brightness != sent.1 {
                    if let Some(b) = brightness { sp.write_all(encode_brightness_cmd(b).as_bytes())?; }
                    sent.1 = brightness;
                }
                if theme != sent_theme {
                    if let Some((rgb, ca, ga)) = theme {
                        sp.write_all(encode_theme_cmd(rgb, ca, ga).as_bytes())?;
                    }
                    sent_theme = theme;
                }
                if sent_names.as_ref() != Some(&cur_names) {
                    let cmd = encode_nameplates_cmd(&cur_names.0, &cur_names.1, &cur_names.2, &cur_names.3);
                    sp.write_all(cmd.as_bytes())?;
                    sent_names = Some(cur_names);
                }
                if light_theme != sent_light {
                    if let Some(l) = light_theme {
                        sp.write_all(encode_light_theme_cmd(l).as_bytes())?;
                    }
                    sent_light = light_theme;
                }
                if rot180 != sent_rot180 {
                    if let Some(r) = rot180 {
                        sp.write_all(encode_rot180_cmd(r).as_bytes())?;
                    }
                    sent_rot180 = rot180;
                }
                if sp.extended && sent_dim != Some(dim) {
                    let cmd = crate::metrics::wrap_frame(if dim { "DIM,1" } else { "DIM,0" });
                    sp.write_all(cmd.as_bytes())?;
                    sent_dim = Some(dim);
                }
                if sleep != sent_sleep {
                    if sent_sleep == Some(true) && sleep == Some(false) {
                        if let Some(tx) = &cmd_tx { let _ = tx.send(ControlCmd::RefreshPad); }
                    }
                    if let Some(s) = sleep {
                        sp.write_all(encode_sleep_cmd(s).as_bytes())?;
                    }
                    sent_sleep = sleep;
                }
                if pad_cfg.as_deref() != sent_pad_cfg.as_deref() {
                    if let Some(ref frames) = pad_cfg {
                        for f in frames.iter() {
                            sp.write_all(f.as_bytes())?;
                        }
                    }
                    sent_pad_cfg = pad_cfg.clone();
                }
                if sleep == Some(true) {
                    latest = None;
                    latest_audio = None;
                    latest_media = None;
                    latest_pad = None;
                    pending_ai.clear();
                    pending_art = None;
                    pending_np = None;
                } else {
                    if Instant::now() >= next_time_sync {
                        sp.write_all(encode_local_time_cmd().as_bytes())?;
                        next_time_sync = Instant::now() + Duration::from_secs(60);
                    }
                    if let Some((frame, sampled_at, valid)) = latest.take() {
                        if sp.extended {
                            sp.write_all(crate::metrics::extended_frame(&frame, valid)?.as_bytes())?;
                        } else {
                            sp.write_all(frame.as_bytes())?;
                        }
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        st.timings.lock().unwrap_or_else(|e|e.into_inner()).sent.push(sampled_at.elapsed());
                        st.tx_packets = st.tx_packets.wrapping_add(1);
                    }
                    if let Some(mf) = latest_media.take() {
                        sp.write_all(mf.as_bytes())?;
                    }
                    if let Some(pf) = latest_pad.take() {
                        sp.write_all(pf.as_bytes())?;
                    }
                    if !pending_ai.is_empty() {
                        for af in pending_ai.drain(..) {
                            sp.write_all(af.as_bytes())?;
                        }
                    }
                    if let Some(art_opt) = pending_art.take() {
                        match art_opt {
                            Some(bytes) if bytes.len() >= 128 && bytes.len() <= 32 * 1024 => {
                                sp.write_all(encode_art_put_cmd(bytes.len() as u32).as_bytes())?;
                                if let Ok(line) = sp.wait_for_prefix("$ART_", Duration::from_millis(600)) {
                                    if line.starts_with("$ART_READY") {
                                        for ch in bytes.chunks(1024) {
                                            sp.write_all(ch)?;
                                        }
                                        let _ = sp.wait_for_prefix("$ART_", Duration::from_millis(1200));
                                    }
                                }
                            }
                            _ => {
                                sp.write_all(encode_art_clear_cmd().as_bytes())?;
                            }
                        }
                    }
                    if let Some(np_opt) = pending_np.take() {
                        match np_opt {
                            Some((w, h, bytes)) if !bytes.is_empty() && bytes.len() <= 8192 => {
                                sp.write_all(encode_np_bmp_cmd(w, h, bytes.len() as u32).as_bytes())?;
                                if let Ok(line) = sp.wait_for_prefix("$NP_", Duration::from_millis(600)) {
                                    if line.starts_with("$NP_READY") {
                                        for ch in bytes.chunks(1024) {
                                            sp.write_all(ch)?;
                                        }
                                        let _ = sp.wait_for_prefix("$NP_", Duration::from_millis(1200));
                                    }
                                }
                            }
                            _ => {
                                sp.write_all(encode_np_clear_cmd().as_bytes())?;
                            }
                        }
                    }
                    if let Some(af) = latest_audio.take() {
                        sp.write_all(af.as_bytes())?;
                    }
                }
                Ok::<(),String>(())
            })();
            if result.is_err() {
                port = None;
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.connected_port = None;
                st.device_firmware = None;
                st.tx_errors = st.tx_errors.wrapping_add(1);
            }
        }
        // Poll RX every 80ms when connected so touchscreen $ACT/$STATE commands respond snappily.
        let wait = if port.is_some() {Duration::from_millis(80)} else {next_probe.saturating_duration_since(Instant::now())};
        if matches!(wake.recv_timeout(wait), Err(mpsc::RecvTimeoutError::Disconnected)) { break }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_link_acks_maintenance_and_stops() {
        let state = Arc::new(Mutex::new(SharedState::default()));
        let stop=Arc::new(AtomicBool::new(false));
        let link=Link::start(Some("COM999999".into()),state.clone(),stop,None);
        for p in 0..100 { link.set_brightness(p); link.publish(Arc::from("$M\n"),Instant::now(),0); }
        let (req,reply)=mpsc::channel();
        link.lease(req);
        let lease=reply.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(state.lock().unwrap().connected_port.is_none());
        link.rescan(true);
        drop(lease);
        let t=Instant::now(); drop(link);
        assert!(t.elapsed()<Duration::from_secs(2));
    }
}

#[test]
fn rx_preserves_split_replies_and_touch_events() {
    let wire = b"$GAL_ACK,4096\n$ACT,TEST\n$GAL_OK,1,3\n$STATE,0\r\n";
    for n in 1..=wire.len() {
        let mut rx = RxLines::default();
        for chunk in wire.chunks(n) { rx.feed(chunk).unwrap(); }
        assert_eq!(rx.take("$GAL_").as_deref(), Some("$GAL_ACK,4096"));
        assert_eq!(rx.take("$GAL_").as_deref(), Some("$GAL_OK,1,3"));
        assert_eq!(rx.take("").as_deref(), Some("$ACT,TEST"));
        assert_eq!(rx.take("").as_deref(), Some("$STATE,0"));
    }
}
