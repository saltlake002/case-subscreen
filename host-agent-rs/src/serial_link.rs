use std::ptr;
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::Communication::{
    GetCommState, PurgeComm, SetCommState, SetCommTimeouts, COMMTIMEOUTS, DCB, PURGE_RXCLEAR,
    PURGE_TXCLEAR,
};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
};

pub struct SerialPort {
    handle: HANDLE,
    pub port_name: String,
}

unsafe impl Send for SerialPort {}

impl SerialPort {
    pub fn open(port_name: &str, read_timeout_ms: u32) -> Result<Self, String> {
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
            handle,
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
        unsafe {
            FlushFileBuffers(self.handle);
        }
        Ok(())
    }

    pub fn read_line_deadline(&self, max_len: usize, deadline: Instant) -> String {
        let mut buf = Vec::with_capacity(max_len);
        let mut byte = [0u8; 1];
        for _ in 0..max_len {
            if Instant::now() >= deadline {
                break;
            }
            let mut n = 0u32;
            let ok = unsafe { ReadFile(self.handle, byte.as_mut_ptr(), 1, &mut n, ptr::null_mut()) };
            if ok == 0 || n == 0 {
                break;
            }
            if byte[0] == b'\n' {
                break;
            }
            if byte[0] != b'\r' {
                buf.push(byte[0]);
            }
        }
        String::from_utf8_lossy(&buf).trim().to_string()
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
                if !port.is_empty() {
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

/// Probes serial ports with `$PING\n` until CaseSubscreen responds with `$PONG,case-subscreen`.
pub fn probe_device_port(explicit_port: Option<&str>) -> Option<SerialPort> {
    if let Some(p) = explicit_port {
        return SerialPort::open(p, 200).ok();
    }

    for (port_name, is_usb) in list_com_ports() {
        // Only auto-probe USB serial adapters; never blindly open legacy motherboard/virtual COM ports.
        if !is_usb {
            continue;
        }
        if let Ok(sp) = SerialPort::open(&port_name, 80) {
            if sp.write_all(b"$PING\n").is_ok() {
                let deadline = Instant::now() + Duration::from_millis(220);
                for _ in 0..3 {
                    let reply = sp.read_line_deadline(96, deadline);
                    if reply.contains("$PONG,case-subscreen") {
                        return Some(sp);
                    }
                    if reply.is_empty() || Instant::now() >= deadline {
                        break;
                    }
                }
            }
        }
    }
    None
}
