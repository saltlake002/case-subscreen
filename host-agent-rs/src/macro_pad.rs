//! Native Windows 11 Macro Pad action executor:
//! - Audio Output Switcher (Headset <-> Speakers via Windows PolicyConfigClient COM)
//! - Hardware Microphone Mute toggle (Core Audio eCapture IAudioEndpointVolume)
//! - System Hotkeys (Win+Shift+S Snip, Win+D Desktop, Ctrl+Shift+Esc TaskMgr, Win+G Game Bar)
//! - Power Plan switcher (Balanced <-> High Performance via hidden powercfg)
//! - Lock Workstation (LockWorkStation)

use crate::metrics::encode_pad_cfg_cmd;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Arc;

use windows::core::{GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, ERole, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_C, VK_CONTROL, VK_D, VK_E, VK_ESCAPE, VK_G, VK_LMENU, VK_LWIN, VK_M, VK_O, VK_S, VK_SHIFT,
    VK_V, VK_Z,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SCHEME_BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const SCHEME_HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

// Windows undocumented but stable COM PolicyConfigClient used by EarTrumpet / SoundSwitch
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[derive(Clone, Debug, PartialEq)]
pub struct PadSlotDef {
    pub title: &'static str,
    pub sub: &'static str,
    pub action: &'static str,
    pub custom: bool,
}

pub fn pad_profile_slots(profile: u8) -> [PadSlotDef; 10] {
    match profile {
        1 => [
            PadSlotDef { title: "AUDIO OUT", sub: "DEFAULT", action: "PAD_AUDIO_NEXT", custom: false },
            PadSlotDef { title: "MIC MUTE", sub: "LIVE", action: "PAD_MIC_MUTE", custom: false },
            PadSlotDef { title: "REC CLIP", sub: "WIN+ALT+G", action: "KEY:WIN+ALT+G", custom: true },
            PadSlotDef { title: "GAME BAR", sub: "WIN+G", action: "PAD_GAMEBAR", custom: true },
            PadSlotDef { title: "DC MUTE", sub: "CTRL+SHF+M", action: "KEY:CTRL+SHIFT+M", custom: true },
            PadSlotDef { title: "GPU HUD", sub: "CTRL+SHF+O", action: "KEY:CTRL+SHIFT+O", custom: true },
            PadSlotDef { title: "PWR PLAN", sub: "BALANCED", action: "PAD_POWER_PLAN", custom: false },
            PadSlotDef { title: "TASK MGR", sub: "CTRL+SHF+ESC", action: "PAD_TASKMGR", custom: true },
            PadSlotDef { title: "SNIP SHOT", sub: "WIN+SHF+S", action: "PAD_SNIP", custom: true },
            PadSlotDef { title: "SLEEP LCD", sub: "TAP TO WAKE", action: "LOCAL_SLEEP", custom: false },
        ],
        2 => [
            PadSlotDef { title: "AUDIO OUT", sub: "DEFAULT", action: "PAD_AUDIO_NEXT", custom: false },
            PadSlotDef { title: "MIC MUTE", sub: "LIVE", action: "PAD_MIC_MUTE", custom: false },
            PadSlotDef { title: "SNIP SHOT", sub: "WIN+SHF+S", action: "PAD_SNIP", custom: true },
            PadSlotDef { title: "EXPLORER", sub: "WIN+E", action: "KEY:WIN+E", custom: true },
            PadSlotDef { title: "TERMINAL", sub: "WT.EXE", action: "APP:wt.exe", custom: true },
            PadSlotDef { title: "CALC", sub: "CALC.EXE", action: "APP:calc.exe", custom: true },
            PadSlotDef { title: "COPY", sub: "CTRL+C", action: "KEY:CTRL+C", custom: true },
            PadSlotDef { title: "PASTE", sub: "CTRL+V", action: "KEY:CTRL+V", custom: true },
            PadSlotDef { title: "UNDO", sub: "CTRL+Z", action: "KEY:CTRL+Z", custom: true },
            PadSlotDef { title: "SLEEP LCD", sub: "TAP TO WAKE", action: "LOCAL_SLEEP", custom: false },
        ],
        _ => [
            PadSlotDef { title: "AUDIO OUT", sub: "DEFAULT", action: "PAD_AUDIO_NEXT", custom: false },
            PadSlotDef { title: "MIC MUTE", sub: "LIVE", action: "PAD_MIC_MUTE", custom: false },
            PadSlotDef { title: "SNIP SHOT", sub: "WIN+SHF+S", action: "PAD_SNIP", custom: false },
            PadSlotDef { title: "DESKTOP", sub: "WIN+D", action: "PAD_DESKTOP", custom: false },
            PadSlotDef { title: "TASK MGR", sub: "CTRL+SHF+ESC", action: "PAD_TASKMGR", custom: false },
            PadSlotDef { title: "GAME BAR", sub: "WIN+G", action: "PAD_GAMEBAR", custom: false },
            PadSlotDef { title: "PWR PLAN", sub: "BALANCED", action: "PAD_POWER_PLAN", custom: false },
            PadSlotDef { title: "THEME", sub: "PURE BLACK", action: "LOCAL_THEME", custom: false },
            PadSlotDef { title: "LOCK PC", sub: "LOCK WIN", action: "PAD_LOCK_PC", custom: false },
            PadSlotDef { title: "SLEEP LCD", sub: "TAP TO WAKE", action: "LOCAL_SLEEP", custom: false },
        ],
    }
}

pub fn encode_pad_profile_frames(profile: u8) -> Arc<[String]> {
    let slots = pad_profile_slots(profile);
    let frames: Vec<String> = slots
        .iter()
        .enumerate()
        .map(|(i, s)| encode_pad_cfg_cmd(i as u8, s.custom, s.title, s.sub))
        .collect();
    Arc::from(frames)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PadState {
    pub mic_muted: Option<bool>,
    pub high_perf: bool,
    pub audio_out: String,
    pub profile: u8,
}

impl Default for PadState {
    fn default() -> Self {
        Self {
            mic_muted: None,
            high_perf: false,
            audio_out: "DEFAULT".to_string(),
            profile: 0,
        }
    }
}

pub fn is_pad_action(act: &str) -> bool {
    act.starts_with("PAD_")
}

/// Queries live Windows mic mute state, active power scheme, and default audio output label.
pub fn query_pad_state(profile: u8) -> PadState {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let st = PadState {
        mic_muted: unsafe { read_mic_muted() },
        high_perf: query_is_high_perf(),
        audio_out: unsafe { read_default_output_label().unwrap_or_else(|| "DEFAULT".into()) },
        profile: profile.min(2),
    };
    unsafe {
        CoUninitialize();
    }
    st
}

fn launch_app(target: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn parse_key_chord(spec: &str) -> Vec<VIRTUAL_KEY> {
    spec.split('+')
        .filter_map(|tok| match tok.trim().to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => Some(VK_CONTROL),
            "SHIFT" | "SHF" => Some(VK_SHIFT),
            "ALT" => Some(VK_LMENU),
            "WIN" => Some(VK_LWIN),
            "ESC" | "ESCAPE" => Some(VK_ESCAPE),
            "C" => Some(VK_C),
            "D" => Some(VK_D),
            "E" => Some(VK_E),
            "G" => Some(VK_G),
            "M" => Some(VK_M),
            "O" => Some(VK_O),
            "S" => Some(VK_S),
            "V" => Some(VK_V),
            "Z" => Some(VK_Z),
            _ => None,
        })
        .collect()
}

fn dispatch_action_inner(act: &str, profile: u8) -> bool {
    if let Some(slot_str) = act.strip_prefix("PAD_SLOT,") {
        if let Ok(idx) = slot_str.trim().parse::<usize>() {
            let slots = pad_profile_slots(profile);
            if let Some(def) = slots.get(idx) {
                return dispatch_action_inner(def.action, profile);
            }
        }
    }
    if let Some(spec) = act.strip_prefix("KEY:") {
        let chord = parse_key_chord(spec);
        if !chord.is_empty() {
            send_chord(&chord);
        }
        return true;
    }
    if let Some(app) = act.strip_prefix("APP:") {
        launch_app(app.trim());
        return true;
    }
    match act {
        "PAD_AUDIO_NEXT" => unsafe {
            let _ = cycle_default_audio_output();
        },
        "PAD_MIC_MUTE" => unsafe {
            return toggle_mic_mute().is_some();
        },
        "PAD_SNIP" => send_chord(&[VK_LWIN, VK_SHIFT, VK_S]),
        "PAD_DESKTOP" => send_chord(&[VK_LWIN, VK_D]),
        "PAD_TASKMGR" => send_chord(&[VK_CONTROL, VK_SHIFT, VK_ESCAPE]),
        "PAD_GAMEBAR" => send_chord(&[VK_LWIN, VK_G]),
        "PAD_POWER_PLAN" => toggle_power_plan(),
        "PAD_LOCK_PC" => unsafe {
            let _ = LockWorkStation();
        },
        _ => {}
    }
    true
}

/// Executes a `PAD_*` touchscreen command and returns the refreshed `PadState`.
pub fn execute_pad_action(act: &str, profile: u8) -> PadState {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let succeeded = dispatch_action_inner(act, profile);
    let st = PadState {
        mic_muted: if succeeded { unsafe { read_mic_muted() } } else { None },
        high_perf: query_is_high_perf(),
        audio_out: unsafe { read_default_output_label().unwrap_or_else(|| "DEFAULT".into()) },
        profile: profile.min(2),
    };
    unsafe {
        CoUninitialize();
    }
    st
}

fn send_chord(keys: &[VIRTUAL_KEY]) {
    let mut inputs = Vec::with_capacity(keys.len() * 2);
    for &vk in keys {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            },
        });
    }
    for &vk in keys.iter().rev() {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        });
    }
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn query_is_high_perf() -> bool {
    Command::new("powercfg")
        .args(["/getactivescheme"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .map(|o| {
            let s = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
            s.contains(SCHEME_HIGH_PERF) || s.contains("high") || s.contains("ultimate")
        })
        .unwrap_or(false)
}

fn toggle_power_plan() {
    let target = if query_is_high_perf() {
        SCHEME_BALANCED
    } else {
        SCHEME_HIGH_PERF
    };
    let _ = Command::new("powercfg")
        .args(["/setactive", target])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

pub fn refresh_mic() -> Option<bool> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = read_mic_muted();
        if init.is_ok() { CoUninitialize(); }
        result
    }
}

unsafe fn read_mic_muted() -> Option<bool> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let device = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole).ok()?;
    let vol: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
    vol.GetMute().ok().map(|b| b.as_bool())
}

unsafe fn toggle_mic_mute() -> Option<bool> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let device = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole).ok()?;
    let vol: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
    let cur = vol.GetMute().ok()?.as_bool();
    vol.SetMute(!cur, std::ptr::null()).ok()?;
    vol.GetMute().ok().map(|b| b.as_bool())
}

unsafe fn device_id_string(dev: &IMMDevice) -> Option<String> {
    let pw = dev.GetId().ok()?;
    if pw.is_null() {
        return None;
    }
    let s = pw.to_string().ok();
    CoTaskMemFree(Some(pw.0 as *const _));
    s
}

unsafe fn device_friendly_name(dev: &IMMDevice) -> Option<String> {
    let store = dev.OpenPropertyStore(STGM_READ).ok()?;
    let prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let s = prop.to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

pub fn shorten_audio_device_name(raw: &str) -> String {
    let low = raw.to_ascii_lowercase();
    if low.contains("headphone") || low.contains("headset") || low.contains("耳机") || low.contains("耳麦") {
        return "HEADSET".into();
    }
    if low.contains("speaker") || low.contains("扬声器") || low.contains("音箱") {
        return "SPEAKERS".into();
    }
    if low.contains("hdmi") || low.contains("displayport") || low.contains("amd high def") || low.contains("nvidia") {
        return "MONITOR".into();
    }
    if low.contains("dac") || low.contains("usb") || low.contains("focusrite") || low.contains("scarlett") {
        return "USB DAC".into();
    }
    if low.contains("bluetooth") || low.contains("airpods") || low.contains("bth") {
        return "BT AUDIO".into();
    }
    let ascii: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-')
        .take(14)
        .collect();
    let trimmed = ascii.trim();
    if trimmed.len() >= 2 {
        trimmed.to_ascii_uppercase()
    } else {
        "AUDIO OUT".into()
    }
}

unsafe fn read_default_output_label() -> Option<String> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
    let name = device_friendly_name(&dev)?;
    Some(shorten_audio_device_name(&name))
}

unsafe fn set_default_endpoint_policy_config(device_id: &str) -> bool {
    use windows::Win32::System::Com::CoCreateInstance as RawCoCreate;
    // Call raw COM CoCreateInstance via IUnknown, then QueryInterface for IID_IPOLICY_CONFIG
    let Ok(unk): windows::core::Result<windows::core::IUnknown> =
        RawCoCreate(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
    else {
        return false;
    };
    let mut iface: *mut c_void = std::ptr::null_mut();
    let hr = windows::core::Interface::query(&unk, &IID_IPOLICY_CONFIG, &mut iface);
    if hr.is_err() || iface.is_null() {
        return false;
    }

    // IPolicyConfig vtable:
    //  0: QueryInterface, 1: AddRef, 2: Release,
    //  3..12: GetMixFormat..SetPropertyValue (10 methods),
    // 13: SetDefaultEndpoint(PCWSTR wszDeviceId, ERole role) -> HRESULT
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    type SetDefaultFn = unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;

    let vtbl = *(iface as *const *const usize);
    let set_default: SetDefaultFn = std::mem::transmute(*vtbl.add(13));
    let release: ReleaseFn = std::mem::transmute(*vtbl.add(2));

    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    let r1 = set_default(iface, PCWSTR(wide.as_ptr()), eConsole).is_ok();
    let r2 = set_default(iface, PCWSTR(wide.as_ptr()), eMultimedia).is_ok();
    let _ = set_default(iface, PCWSTR(wide.as_ptr()), eCommunications);
    let _ = release(iface);
    r1 || r2
}

unsafe fn cycle_default_audio_output() -> Option<String> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let cur_id = enumerator
        .GetDefaultAudioEndpoint(eRender, eConsole)
        .ok()
        .and_then(|d| device_id_string(&d));

    let coll = enumerator
        .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
        .ok()?;
    let count = coll.GetCount().ok()?;
    if count < 2 {
        return read_default_output_label();
    }

    let mut ids = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(dev) = coll.Item(i) {
            if let Some(id) = device_id_string(&dev) {
                let name = device_friendly_name(&dev).unwrap_or_default();
                ids.push((id, name));
            }
        }
    }
    if ids.len() < 2 {
        return read_default_output_label();
    }
    let cur_idx = cur_id
        .as_deref()
        .and_then(|cid| ids.iter().position(|(id, _)| id == cid))
        .unwrap_or(0);
    let next_idx = (cur_idx + 1) % ids.len();
    let (next_id, next_name) = &ids[next_idx];
    if set_default_endpoint_policy_config(next_id) {
        Some(shorten_audio_device_name(next_name))
    } else {
        read_default_output_label()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_device_names_shorten_cleanly() {
        assert_eq!(shorten_audio_device_name("扬声器 (Realtek(R) Audio)"), "SPEAKERS");
        assert_eq!(shorten_audio_device_name("Headset Earphone (Logitech PRO X)"), "HEADSET");
        assert_eq!(shorten_audio_device_name("VG27AQ (AMD High Definition Audio Device)"), "MONITOR");
        assert_eq!(shorten_audio_device_name("Focusrite USB Audio"), "USB DAC");
    }

    #[test]
    fn pad_action_prefix_routes_correctly() {
        assert!(is_pad_action("PAD_AUDIO_NEXT"));
        assert!(is_pad_action("PAD_MIC_MUTE"));
        assert!(is_pad_action("PAD_SLOT,3"));
        assert!(!is_pad_action("MEDIA_PLAY_PAUSE"));
        assert!(!is_pad_action("VOL_SET,50"));
    }

    #[test]
    fn pad_profiles_and_key_chords_encode_cleanly() {
        let frames = encode_pad_profile_frames(1);
        assert_eq!(frames.len(), 10);
        assert!(frames[2].starts_with("$PAD_CFG,2,1,REC CLIP|WIN+ALT+G*"));
        let chord = parse_key_chord("CTRL+SHIFT+O");
        assert_eq!(chord, vec![VK_CONTROL, VK_SHIFT, VK_O]);
    }
}
