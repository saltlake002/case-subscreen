#[derive(Debug, Clone, Copy, Default)]
pub struct Metrics {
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
