#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Metrics {
    pub valid: u16,
    pub cpu_usage: f32,
    pub cpu_temp: f32,
    pub cpu_clock_mhz: f32,
    pub cpu_power_w: f32,
    pub gpu_usage: f32,
    pub gpu_temp: f32,
    pub gpu_clock_mhz: f32,
    pub gpu_power_w: f32,
    pub vram_used_gb: f32,
    pub vram_total_gb: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub fps: f32,
    pub fps_1p_low: f32,
}

pub const CPU_USAGE: u16 = 1 << 0;
pub const CPU_TEMP: u16 = 1 << 1;
pub const CPU_CLOCK_MHZ: u16 = 1 << 2;
pub const CPU_POWER_W: u16 = 1 << 3;
pub const GPU_USAGE: u16 = 1 << 4;
pub const GPU_TEMP: u16 = 1 << 5;
pub const GPU_CLOCK_MHZ: u16 = 1 << 6;
pub const GPU_POWER_W: u16 = 1 << 7;
pub const VRAM_USED_GB: u16 = 1 << 8;
pub const VRAM_TOTAL_GB: u16 = 1 << 9;
pub const RAM_USED_GB: u16 = 1 << 10;
pub const RAM_TOTAL_GB: u16 = 1 << 11;
pub const FPS: u16 = 1 << 12;
pub const FPS_1P_LOW: u16 = 1 << 13;
pub struct Reading(Option<f32>);
impl std::fmt::Display for Reading {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        match self.0 {Some(v)=>std::fmt::Display::fmt(&v,f),None=>f.write_str("--")}
    }
}
impl Metrics {
    pub fn reading(&self, mask:u16,value:f32)->Reading {
        Reading((self.valid & mask == mask && value.is_finite()).then_some(value))
    }
    pub fn total_power(&self)->Reading {self.reading(CPU_POWER_W|GPU_POWER_W,self.cpu_power_w+self.gpu_power_w)}
}


/// Per-field last successful sensor read. Wire v1 retains its numeric fallback.
pub struct SensorCache {
    values: Metrics,
    good: [Option<std::time::Instant>; 14],
}
impl SensorCache {
    pub fn new() -> Self { Self { values: Metrics::default(), good: [None;14] } }
    #[cfg(test)]
    pub fn update(&mut self, sample: Metrics, now: std::time::Instant) -> Metrics {
        self.update_at(sample,now,now)
    }
    pub fn update_at(&mut self,sample:Metrics,now:std::time::Instant,device_at:std::time::Instant)->Metrics {
        let mut mask = 0;
        let fields = [
            (&mut self.values.cpu_usage, sample.cpu_usage),
            (&mut self.values.cpu_temp, sample.cpu_temp),
            (&mut self.values.cpu_clock_mhz, sample.cpu_clock_mhz),
            (&mut self.values.cpu_power_w, sample.cpu_power_w),
            (&mut self.values.gpu_usage, sample.gpu_usage),
            (&mut self.values.gpu_temp, sample.gpu_temp),
            (&mut self.values.gpu_clock_mhz, sample.gpu_clock_mhz),
            (&mut self.values.gpu_power_w, sample.gpu_power_w),
            (&mut self.values.vram_used_gb, sample.vram_used_gb),
            (&mut self.values.vram_total_gb, sample.vram_total_gb),
            (&mut self.values.ram_used_gb, sample.ram_used_gb),
            (&mut self.values.ram_total_gb, sample.ram_total_gb),
            (&mut self.values.fps, sample.fps),
            (&mut self.values.fps_1p_low, sample.fps_1p_low),
        ];
        for (i,(stored,value)) in fields.into_iter().enumerate() {
            if value.is_finite() && value >= 0.0 {
                *stored = value;
                self.good[i] = Some(if matches!(i,0|10|11) {now} else {device_at});
            }
            if self.good[i].is_some_and(|t| now.saturating_duration_since(t).as_secs_f32() <= 6.0) { mask |= 1 << i; }
            else { *stored = 0.0; }
        }
        self.values.valid = mask;
        self.values
    }
    pub fn invalidate_gpu(&mut self) { self.good[4..10].fill(None); }
}
impl Metrics {
    pub fn fields(self) -> [f32;14] { [self.cpu_usage, self.cpu_temp, self.cpu_clock_mhz, self.cpu_power_w, self.gpu_usage, self.gpu_temp, self.gpu_clock_mhz, self.gpu_power_w, self.vram_used_gb, self.vram_total_gb, self.ram_used_gb, self.ram_total_gb, self.fps, self.fps_1p_low] }
    pub fn from_fields(v:[f32;14]) -> Self {Self {valid:0, cpu_usage:v[0], cpu_temp:v[1], cpu_clock_mhz:v[2], cpu_power_w:v[3], gpu_usage:v[4], gpu_temp:v[5], gpu_clock_mhz:v[6], gpu_power_w:v[7], vram_used_gb:v[8], vram_total_gb:v[9], ram_used_gb:v[10], ram_total_gb:v[11], fps:v[12], fps_1p_low:v[13]}}
    pub fn missing() -> Self {
        Self {
            valid: 0,
            cpu_usage: f32::NAN,
            cpu_temp: f32::NAN,
            cpu_clock_mhz: f32::NAN,
            cpu_power_w: f32::NAN,
            gpu_usage: f32::NAN,
            gpu_temp: f32::NAN,
            gpu_clock_mhz: f32::NAN,
            gpu_power_w: f32::NAN,
            vram_used_gb: f32::NAN,
            vram_total_gb: f32::NAN,
            ram_used_gb: f32::NAN,
            ram_total_gb: f32::NAN,
            fps: f32::NAN,
            fps_1p_low: f32::NAN,
        }
    }
}

fn xor_checksum(payload: &str) -> u8 {
    payload.bytes().fold(0u8, |acc, b| acc ^ b)
}

fn wrap_frame(body: &str) -> String {
    format!("${}*{:02X}\n", body, xor_checksum(body))
}

impl Metrics {
    /// Matches firmware `protocol.c`:
    /// `$M,cpu_u,cpu_t,cpu_f,cpu_p,gpu_u,gpu_t,gpu_f,gpu_p,vram_u,vram_t,ram_u,ram_t,fps,fps1*XX\n`
    pub fn encode_frame(&self) -> String {
        let body = format!(
            "M,{:.1},{:.1},{:.0},{:.1},{:.1},{:.1},{:.0},{:.1},{:.2},{:.1},{:.2},{:.1},{:.0},{:.0}",
            self.cpu_usage.clamp(0.0, 100.0),
            self.cpu_temp.clamp(0.0, 150.0),
            self.cpu_clock_mhz.max(0.0),
            self.cpu_power_w.max(0.0),
            self.gpu_usage.clamp(0.0, 100.0),
            self.gpu_temp.clamp(0.0, 150.0),
            self.gpu_clock_mhz.max(0.0),
            self.gpu_power_w.max(0.0),
            self.vram_used_gb.max(0.0),
            self.vram_total_gb.max(0.0),
            self.ram_used_gb.max(0.0),
            self.ram_total_gb.max(0.0),
            self.fps.max(0.0),
            self.fps_1p_low.max(0.0),
        );
        wrap_frame(&body)
    }

    pub fn demo(t: f32) -> Self {
        let w1 = (t * 0.55).sin();
        let w2 = (t * 1.30).sin();
        let w3 = (t * 0.35).cos();
        let fps = (148.0 + 24.0 * w2).max(60.0);
        Self {
            valid: u16::MAX,
            cpu_usage: (42.0 + 18.0 * w1 + 5.0 * w2).clamp(5.0, 98.0),
            cpu_temp: 56.0 + 9.0 * w1,
            cpu_clock_mhz: 4950.0 + 350.0 * w1,
            cpu_power_w: 58.0 + 26.0 * w1,
            gpu_usage: (76.0 + 14.0 * w3).clamp(10.0, 99.0),
            gpu_temp: 64.0 + 7.0 * w3,
            gpu_clock_mhz: 2560.0 + 140.0 * w3,
            gpu_power_w: 215.0 + 45.0 * w3,
            vram_used_gb: 10.4 + 1.1 * w3,
            vram_total_gb: 16.0,
            ram_used_gb: 16.8 + 0.9 * w1,
            ram_total_gb: 32.0,
            fps,
            fps_1p_low: fps * 0.82,
        }
    }
}

pub fn encode_brightness_cmd(pct: u8) -> String {
    let body = format!("B,{}", pct.min(100));
    wrap_frame(&body)
}

pub fn encode_page_cmd(page: u8) -> String {
    let body = format!("P,{}", page.min(4));
    wrap_frame(&body)
}

pub fn encode_theme_cmd(accent_rgb: u32, cpu_alert_c: u8, gpu_alert_c: u8) -> String {
    let body = format!(
        "C,{:06X},{},{}",
        accent_rgb & 0x00FF_FFFF,
        cpu_alert_c.clamp(60, 100),
        gpu_alert_c.clamp(60, 100)
    );
    wrap_frame(&body)
}

fn sanitize_wire_label(s: &str, max_len: usize, fallback: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|&c| c.is_ascii() && !c.is_ascii_control() && c != ',' && c != '*' && c != '$')
        .take(max_len)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn encode_nameplates_cmd(cpu_short: &str, cpu_full: &str, gpu_short: &str, gpu_full: &str) -> String {
    let cs = sanitize_wire_label(cpu_short, 23, "CPU");
    let cf = sanitize_wire_label(cpu_full, 35, "CPU");
    let gs = sanitize_wire_label(gpu_short, 23, "GPU");
    let gf = sanitize_wire_label(gpu_full, 35, "GPU");
    let body = format!("N,{cs},{cf},{gs},{gf}");
    wrap_frame(&body)
}

pub fn encode_sleep_cmd(sleep: bool) -> String {
    wrap_frame(if sleep { "S,SLEEP" } else { "S,WAKE" })
}

pub fn encode_light_theme_cmd(light: bool) -> String {
    wrap_frame(if light { "S,LIGHT,1" } else { "S,LIGHT,0" })
}

pub fn encode_rot180_cmd(rot180: bool) -> String {
    wrap_frame(if rot180 { "S,ROT,1" } else { "S,ROT,0" })
}

/// Parses `$PONG,case-subscreen,440x1920,v3.0,ota_1` into a compact display label like `"v3.0 · ota_1"`.
pub fn parse_pong_firmware(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed == "$PONG,case-subscreen" {
        return Some("v1.0".to_string());
    }
    let rest = trimmed.strip_prefix("$PONG,case-subscreen,")?;
    let mut parts = rest.split(',');
    let _res = parts.next();
    let ver = parts.next().map(str::trim).filter(|s| !s.is_empty());
    let slot = parts.next().map(str::trim).filter(|s| !s.is_empty());
    match (ver, slot) {
        (Some(v), Some(s)) => Some(format!("{v} · {s}")),
        (Some(v), None) => Some(v.to_string()),
        _ => Some("v1.0".to_string()),
    }
}

/// Parses and checksum-verifies `$STATE,<page>,<bl>,<light>,<rot180>*XX` emitted on touchscreen edits.
pub fn parse_device_state(line: &str) -> Option<(u8, u8, bool, bool)> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix('$')?;
    let (body, chk_hex) = rest.split_once('*')?;
    if chk_hex.len() != 2 {
        return None;
    }
    let expect = u8::from_str_radix(chk_hex, 16).ok()?;
    if xor_checksum(body) != expect {
        return None;
    }
    let mut parts = body.split(',');
    if parts.next()? != "STATE" {
        return None;
    }
    let page = parts.next()?.parse::<u8>().ok()?;
    let bl = parts.next()?.parse::<u8>().ok()?;
    let light = parts.next()?.parse::<u8>().ok()?;
    let rot = parts.next()?.parse::<u8>().ok()?;
    if parts.next().is_some() || page > 4 || bl > 100 || light > 1 || rot > 1 {
        return None;
    }
    Some((page, bl, light == 1, rot == 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expired_and_genuine_zero_are_distinct() {
        let now=std::time::Instant::now();
        let mut cache=SensorCache::new();
        let mut reading=Metrics::missing();
        reading.gpu_temp=0.0;
        assert_ne!(cache.update(reading,now).valid & GPU_TEMP,0);
        assert_ne!(cache.update(Metrics::missing(),now+std::time::Duration::from_secs(2)).valid & GPU_TEMP,0);
        assert_eq!(cache.update(Metrics::missing(),now+std::time::Duration::from_secs(7)).valid & GPU_TEMP,0);
    }
    #[test]
    fn wire_v1_controls_and_checksum() {
        assert_eq!(encode_page_cmd(12),"$P,4*48\n");
        assert_eq!(encode_brightness_cmd(45),"$B,45*6F\n");
        let frame=Metrics::demo(0.0).encode_frame();
        let (body,checksum)=frame.trim().trim_start_matches('$').split_once('*').unwrap();
        assert_eq!(body.split(',').count(),15);
        assert_eq!(xor_checksum(body),u8::from_str_radix(checksum,16).unwrap());

        let theme = encode_theme_cmd(0xFF38BDF8, 50, 120);
        let (tbody, tchk) = theme.trim().trim_start_matches('$').split_once('*').unwrap();
        assert_eq!(tbody, "C,38BDF8,60,100");
        assert_eq!(xor_checksum(tbody), u8::from_str_radix(tchk, 16).unwrap());

        let names = encode_nameplates_cmd("9850,X3D*", "RYZEN$7\n 9850X3D", "", "RADEON RX 7800 XT");
        let (nbody, nchk) = names.trim().trim_start_matches('$').split_once('*').unwrap();
        assert_eq!(nbody, "N,9850X3D,RYZEN7 9850X3D,GPU,RADEON RX 7800 XT");
        assert_eq!(xor_checksum(nbody), u8::from_str_radix(nchk, 16).unwrap());

        for (flag, expect) in [(true, "S,SLEEP"), (false, "S,WAKE")] {
            let s = encode_sleep_cmd(flag);
            let (sb, sc) = s.trim().trim_start_matches('$').split_once('*').unwrap();
            assert_eq!(sb, expect);
            assert_eq!(xor_checksum(sb), u8::from_str_radix(sc, 16).unwrap());
        }
        for (flag, expect) in [(true, "S,LIGHT,1"), (false, "S,LIGHT,0")] {
            let s = encode_light_theme_cmd(flag);
            let (sb, sc) = s.trim().trim_start_matches('$').split_once('*').unwrap();
            assert_eq!(sb, expect);
            assert_eq!(xor_checksum(sb), u8::from_str_radix(sc, 16).unwrap());
        }
        for (flag, expect) in [(true, "S,ROT,1"), (false, "S,ROT,0")] {
            let s = encode_rot180_cmd(flag);
            let (sb, sc) = s.trim().trim_start_matches('$').split_once('*').unwrap();
            assert_eq!(sb, expect);
            assert_eq!(xor_checksum(sb), u8::from_str_radix(sc, 16).unwrap());
        }
        assert_eq!(
            parse_pong_firmware("$PONG,case-subscreen,440x1920,v3.0,ota_1").as_deref(),
            Some("v3.0 · ota_1")
        );
        assert_eq!(
            parse_pong_firmware("$PONG,case-subscreen,440x1920,v1.1").as_deref(),
            Some("v1.1")
        );
        let state_frame = wrap_frame("STATE,2,75,1,1");
        assert_eq!(parse_device_state(&state_frame), Some((2, 75, true, true)));
        assert_eq!(parse_device_state("$STATE,2,75,1,1*00\n"), None);
    }
}

/// Short bounded window; sorting is paid only by the diagnostics view.
#[derive(Clone)]
pub struct Latency {
    us: [u32;64],
    count: usize,
    next: usize,
}
impl Default for Latency {
    fn default() -> Self { Self {us:[0;64], count:0, next:0} }
}
impl Latency {
    pub fn push(&mut self, elapsed:std::time::Duration) {
        self.us[self.next]=elapsed.as_micros().min(u32::MAX as u128) as u32;
        self.next=(self.next+1)%self.us.len();
        self.count=(self.count+1).min(self.us.len());
    }
    pub fn summary(&self)->String {
        if self.count==0 {return "-- (0)".into()}
        let [a,b,c]=self.percentiles(); format!("{a:.1}/{b:.1}/{c:.1} ({})",self.count)
    }
    pub fn percentiles(&self) -> [f32;3] {
        if self.count==0 { return [0.0;3] }
        let mut sorted=self.us;
        sorted[..self.count].sort_unstable();
        [50,95,99].map(|p| sorted[(self.count*p).div_ceil(100)-1] as f32/1000.0)
    }
}

#[derive(Default)]
pub struct Timings {
    pub collection: Latency,
    pub painted: Latency,
    pub sent: Latency,
}
