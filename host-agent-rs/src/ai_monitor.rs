//! Native zero-dependency AI Beacon & Quota/Token Monitor for Monolith OS (04 AI + 05 TKN).
//!
//! Read-only data sources (zero API keys, zero secret access):
//!   1. `%USERPROFILE%\.t3\userdata\statev2.sqlite` (via native Windows `winsqlite3.dll`, strict read-only)
//!      — authoritative T3 Code running turns, exact start/completion timestamps, active models, pending approvals/inputs
//!   2. `%USERPROFILE%\.t3\caches\*.json` — Codex (5H/7D) & Antigravity (4 windows) live quota & reset timers
//!   3. `%USERPROFILE%\.t3\userdata\usage-summary-cache-v1.json` — 90D/7D/1D tokens, cost, savings, Top 3 models, 30D curve, 98D heatmap
//!   4. Codex Desktop thread_history_1.sqlite + state_5.sqlite (turn metadata only)
//!   5. Optional localhost-only HTTP webhook `POST http://127.0.0.1:17440/ai`

use crate::metrics::wrap_frame;
use crate::serial_link::LinkSender;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// Fixed wire order: beacon, six quotas, three usage periods, three models and history.
pub const FRAME_COUNT: usize = 14;
const HEARTBEAT: Duration = Duration::from_secs(5);
const SOURCE_GRACE: Duration = Duration::from_secs(15);
const AI_STATE_STANDBY: u8 = 0;
const AI_STATE_WORKING: u8 = 1;
const AI_STATE_READY: u8 = 2;
const AI_STATE_ATTN: u8 = 3;

const PROV_CODEX: u8 = 0;
const PROV_AGY: u8 = 1;

// ---------------- Minimal Zero-Dependency JSON Parser ----------------

#[derive(Debug, Clone)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        if let Json::Obj(entries) = self {
            entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
        } else {
            None
        }
    }
    fn as_str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s.as_str()) } else { None }
    }
    fn as_f64(&self) -> Option<f64> {
        if let Json::Num(n) = self { Some(*n) } else { None }
    }
    fn as_u64(&self) -> Option<u64> {
        self.as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n as u64)
    }
    fn as_bool(&self) -> Option<bool> {
        if let Json::Bool(b) = self { Some(*b) } else { None }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        if let Json::Arr(a) = self { Some(a.as_slice()) } else { None }
    }
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(input: &'a str) -> Option<Json> {
        let mut p = Self { b: input.as_bytes(), i: 0 };
        p.value()
    }
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.b.get(self.i).copied()
    }
    fn value(&mut self) -> Option<Json> {
        match self.peek()? {
            b'"' => self.string().map(Json::Str),
            b'{' => self.object(),
            b'[' => self.array(),
            b't' => self.lit(b"true").map(|_| Json::Bool(true)),
            b'f' => self.lit(b"false").map(|_| Json::Bool(false)),
            b'n' => self.lit(b"null").map(|_| Json::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }
    fn lit(&mut self, expected: &[u8]) -> Option<()> {
        if self.b.get(self.i..self.i + expected.len()) == Some(expected) {
            self.i += expected.len();
            Some(())
        } else {
            None
        }
    }
    fn string(&mut self) -> Option<String> {
        if self.b.get(self.i) != Some(&b'"') { return None; }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return Some(out),
                b'\\' => {
                    let esc = *self.b.get(self.i)?;
                    self.i += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0c'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
                            let code = u32::from_str_radix(hex, 16).ok()?;
                            self.i += 4;
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                            }
                        }
                        _ => out.push(esc as char),
                    }
                }
                _ => {
                    // Preserve UTF-8 multi-byte slices directly
                    let start = self.i - 1;
                    if c < 0x80 {
                        out.push(c as char);
                    } else {
                        let width = if c & 0xE0 == 0xC0 { 2 } else if c & 0xF0 == 0xE0 { 3 } else { 4 };
                        let end = (start + width).min(self.b.len());
                        if let Ok(s) = std::str::from_utf8(&self.b[start..end]) {
                            out.push_str(s);
                        }
                        self.i = end;
                    }
                }
            }
        }
        None
    }
    fn number(&mut self) -> Option<Json> {
        let start = self.i;
        while self.i < self.b.len()
            && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).ok()?;
        s.parse::<f64>().ok().map(Json::Num)
    }
    fn array(&mut self) -> Option<Json> {
        self.i += 1;
        let mut arr = Vec::new();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Some(Json::Arr(arr));
        }
        loop {
            arr.push(self.value()?);
            match self.peek()? {
                b',' => self.i += 1,
                b']' => { self.i += 1; return Some(Json::Arr(arr)); }
                _ => return None,
            }
        }
    }
    fn object(&mut self) -> Option<Json> {
        self.i += 1;
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Some(Json::Obj(entries));
        }
        loop {
            self.skip_ws();
            let k = self.string()?;
            if self.peek() != Some(b':') { return None; }
            self.i += 1;
            let v = self.value()?;
            entries.push((k, v));
            match self.peek()? {
                b',' => self.i += 1,
                b'}' => { self.i += 1; return Some(Json::Obj(entries)); }
                _ => return None,
            }
        }
    }
}

// ---------------- Civil Date & ISO-8601 Helpers ----------------

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = (y as i64) - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + (d as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + (doe as i64) - 719468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y as i32, m as u32, d as u32)
}

fn parse_ymd(s: &str) -> Option<i64> {
    let mut it = s.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    Some(days_from_civil(y, m, d))
}

fn parse_iso8601_utc(s: &str) -> Option<i64> {
    // "2026-12-13T16:54:52.000Z"
    if s.len() < 19 { return None; }
    let days = parse_ymd(&s[0..10])?;
    let hh: i64 = s[11..13].parse().ok()?;
    let mm: i64 = s[14..16].parse().ok()?;
    let ss: i64 = s[17..19].parse().ok()?;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

fn local_today_days() -> i64 {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        days_from_civil(st.wYear as i32, st.wMonth as u32, st.wDay as u32)
    }
}

fn month_abbr(m: u32) -> &'static str {
    match m {
        1 => "JAN", 2 => "FEB", 3 => "MAR", 4 => "APR",
        5 => "MAY", 6 => "JUN", 7 => "JUL", 8 => "AUG",
        9 => "SEP", 10 => "OCT", 11 => "NOV", _ => "DEC",
    }
}

fn fmt_reset_short(rem_secs: i64) -> String {
    if rem_secs <= 0 {
        return "NOW".to_string();
    }
    let mins = (rem_secs + 59) / 60;
    if mins < 60 {
        format!("{}m", mins)
    } else if mins < 60 * 24 {
        let h = mins / 60;
        let m = mins % 60;
        if m == 0 { format!("{}h", h) } else { format!("{}h{}m", h, m) }
    } else {
        let d = mins / (60 * 24);
        let h = (mins % (60 * 24)) / 60;
        if h == 0 { format!("{}d", d) } else { format!("{}d{}h", d, h) }
    }
}

fn sanitize_field(s: &str, max_len: usize) -> String {
    s.chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .map(|c| match c {
            ',' | '|' | '*' | '$' | '\r' | '\n' => ' ',
            _ => c.to_ascii_uppercase(),
        })
        .take(max_len)
        .collect::<String>()
        .trim()
        .to_string()
}

fn b36_char(v: u8) -> char {
    let v = v.min(35);
    if v < 10 { (b'0' + v) as char } else { (b'A' + (v - 10)) as char }
}

// ---------------- Data Collector & State ----------------

#[derive(Clone, Default)]
struct WebhookOverride {
    state: Option<u8>,
    headline: Option<String>,
    agent: Option<String>,
    until: Option<Instant>,
}

#[derive(Default)]
struct SharedAiControl {
    acked: bool,
    force_resync: bool,
    webhook: WebhookOverride,
}

#[derive(Clone)]
pub struct AiMonitorHandle {
    ctrl: Arc<Mutex<SharedAiControl>>,
}

impl AiMonitorHandle {
    pub fn handle_action(&self, act: &str) -> bool {
        match act {
            "AI_FOCUS_T3" => {
                if let Ok(mut c) = self.ctrl.lock() {
                    c.acked = true;
                    c.force_resync = true;
                }
                focus_t3_window();
                true
            }
            "AI_ACK" => {
                if let Ok(mut c) = self.ctrl.lock() {
                    c.acked = true;
                    c.webhook.state = None;
                    c.force_resync = true;
                }
                true
            }
            _ => false,
        }
    }

    pub fn request_resync(&self) {
        if let Ok(mut c) = self.ctrl.lock() {
            c.force_resync = true;
        }
    }
}

pub fn is_ai_action(act: &str) -> bool {
    matches!(act, "AI_FOCUS_T3" | "AI_ACK")
}

fn user_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

#[derive(Clone)]
struct QuotaRow {
    provider: u8,
    rem_pct: i8,
    pace_pct: i8,
    reset_str: String,
    label: String,
}

impl Default for QuotaRow {
    fn default() -> Self {
        Self {
            provider: PROV_CODEX,
            rem_pct: -1,
            pace_pct: -1,
            reset_str: "--".to_string(),
            label: "--".to_string(),
        }
    }
}

fn scan_quotas(home: &Path, now_epoch: i64) -> [QuotaRow; 6] {
    let mut out = [
        QuotaRow { provider: PROV_CODEX, label: "SESSION 5H".into(), ..Default::default() },
        QuotaRow { provider: PROV_CODEX, label: "WEEKLY 7D".into(), ..Default::default() },
        QuotaRow { provider: PROV_AGY,   label: "GEMINI 5H".into(), ..Default::default() },
        QuotaRow { provider: PROV_AGY,   label: "GEMINI 7D".into(), ..Default::default() },
        QuotaRow { provider: PROV_AGY,   label: "CLAUDE/GPT 5H".into(), ..Default::default() },
        QuotaRow { provider: PROV_AGY,   label: "CLAUDE/GPT 7D".into(), ..Default::default() },
    ];
    let cache_dir = home.join(".t3").join("caches");
    let Ok(entries) = fs::read_dir(&cache_dir) else { return out; };

    let mut best_codex_ts = String::new();
    let mut best_agy_ts = String::new();

    for ent in entries.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
        let Ok(raw) = fs::read_to_string(&p) else { continue; };
        let Some(root) = JsonParser::parse(&raw) else { continue; };
        if root.get("enabled").and_then(|v| v.as_bool()) != Some(true) { continue; }
        let Some(driver) = root.get("driver").and_then(|v| v.as_str()) else { continue; };
        let Some(limits) = root.get("usageLimits") else { continue; };
        let Some(windows) = limits.get("windows").and_then(|v| v.as_arr()) else { continue; };
        if windows.is_empty() { continue; }
        let checked = limits.get("checkedAt").and_then(|v| v.as_str()).unwrap_or("").to_string();

        // Never turn an outdated local quota sample into a fresh low-quota alarm.
        if parse_iso8601_utc(&checked).is_none_or(|at| !(0..=3600).contains(&(now_epoch-at))) {continue;}
        let parse_win = |w: &Json, prov: u8, def_label: &str| -> QuotaRow {
            let unavailable=QuotaRow{provider:prov,label:def_label.into(),..Default::default()};
            let Some(used) = w.get("usedPercent").and_then(|v| v.as_f64()) else {return unavailable;};
            let rem = (100.0 - used).round().clamp(0.0, 100.0) as i8;
            let dur_mins = w.get("windowDurationMins").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let (pace, rst) = if let Some(rs) = w.get("resetsAt").and_then(|v| v.as_str()) {
                if let Some(ep) = parse_iso8601_utc(rs) {
                    if ep<=now_epoch{return unavailable;}
                    let diff = ep - now_epoch;
                    let p_pct = if dur_mins > 0.0 {
                        ((diff as f64 / (dur_mins * 60.0)) * 100.0).round().clamp(0.0, 100.0) as i8
                    } else {
                        -1
                    };
                    (p_pct, fmt_reset_short(diff))
                } else {
                    (-1, "--".to_string())
                }
            } else {
                (-1, if rem >= 100 { "FULL".to_string() } else { "--".to_string() })
            };
            QuotaRow {
                provider: prov,
                rem_pct: rem,
                pace_pct: pace,
                reset_str: rst,
                label: def_label.to_string(),
            }
        };

        if driver == "codex" && checked >= best_codex_ts {
            best_codex_ts = checked;
            for w in windows {
                let id = w.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let kind = w.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                // 明确忽略 Monthly credit limit，仅保留 Session 5H & Weekly 7D
                if id == "primary" || kind == "session" {
                    out[0] = parse_win(w, PROV_CODEX, "SESSION 5H");
                } else if id == "secondary" || kind == "weekly" {
                    out[1] = parse_win(w, PROV_CODEX, "WEEKLY 7D");
                }
            }
        } else if driver == "antigravity" && checked >= best_agy_ts {
            best_agy_ts = checked;
            for w in windows {
                let id = w.get("id").and_then(|v| v.as_str()).unwrap_or("");
                match id {
                    "gemini-5h" => out[2] = parse_win(w, PROV_AGY, "GEMINI 5H"),
                    "gemini-weekly" => out[3] = parse_win(w, PROV_AGY, "GEMINI 7D"),
                    "3p-5h" => out[4] = parse_win(w, PROV_AGY, "CLAUDE/GPT 5H"),
                    "3p-weekly" => out[5] = parse_win(w, PROV_AGY, "CLAUDE/GPT 7D"),
                    _ => {}
                }
            }
        }
    }
    out
}

#[derive(Default, Clone)]
struct PeriodAgg {
    total_tokens: u64,
    agy_tokens: u64,
    codex_tokens: u64,
    input_tokens: u64,
    cache_tokens: u64,
    output_tokens: u64,
    sessions: u32,
    cost_cents: u32,
    saved_cents: u32,
}

#[derive(Default, Clone)]
struct UsageDigest {
    expires_at: i64,
    periods: [PeriodAgg; 3],
    models: Vec<(u8, u64, u32, u8, String)>, // (prov, tokens, cost_cents, pct, name)
    curve_agy: String,
    curve_cdx: String,
    heat_98: String,
    months: [String; 4],
    latest_agy_model: String,
    latest_cdx_model: String,
}

fn scan_usage_summary(home: &Path) -> Option<UsageDigest> {
    let path = home.join(".t3").join("userdata").join("usage-summary-cache-v1.json");
    let raw = fs::read_to_string(&path).ok()?;
    let root = JsonParser::parse(&raw)?;
    let entries = root.get("entries")?.as_arr()?;

    // Pick the entry with the latest summary.readAt
    let mut best_summary: Option<&Json> = None;
    let mut best_read_at = "";
    for e in entries {
        if let Some(s) = e.get("summary") {
            let ra = s.get("readAt").and_then(|v| v.as_str()).unwrap_or("");
            if best_summary.is_none() || ra >= best_read_at {
                best_summary = Some(s);
                best_read_at = ra;
            }
        }
    }
    let summary = best_summary?;
    let buckets = summary.get("buckets")?.as_arr()?;

    let today = local_today_days();
    let read_at = parse_iso8601_utc(best_read_at)?;
    let now = today_epoch();
    if !(now - 86_400..=now + 5).contains(&read_at) {
        return None;
    }
    let mut usage = aggregate_usage(buckets, today)?;
    usage.expires_at = read_at + 86_400;
    Some(usage)
}

fn today_epoch()->i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

fn aggregate_usage(buckets:&[Json],today:i64)->Option<UsageDigest>{
    let mut periods = [PeriodAgg::default(), PeriodAgg::default(), PeriodAgg::default()];
    let mut model_map: HashMap<(u8, String), (u64, f64)> = HashMap::new();
    let mut day_agy: HashMap<i64, u64> = HashMap::new();
    let mut day_cdx: HashMap<i64, u64> = HashMap::new();
    let mut day_tot: HashMap<i64, u64> = HashMap::new();
    let mut latest_agy_day: i64 = -1;
    let mut latest_cdx_day: i64 = -1;
    let mut latest_agy_model = String::from("--");
    let mut latest_cdx_model = String::from("--");

    for b in buckets {
        let Some(day_str) = b.get("day").and_then(|v| v.as_str()) else { continue; };
        let Some(day_num) = parse_ymd(day_str) else { continue; };
        if day_num > today || day_num < today-97 {continue;}
        let prov_str = b.get("provider").and_then(|v| v.as_str()).unwrap_or("");
        let prov = if prov_str == "antigravity" { PROV_AGY } else { PROV_CODEX };
        let model = b.get("model").and_then(|v| v.as_str()).unwrap_or("UNKNOWN");
        let Some(tot) = b.get("totals") else { continue; };

        let uncached = tot.get("uncachedInputTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let cached = tot.get("cachedInputTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let cache_w = tot.get("cacheCreationTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let out_t = tot.get("outputTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let sum_tok = uncached + cached + cache_w + out_t;
        let cost = b.get("costUsd").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let saved = b.get("cacheSavingsUsd").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let sess = b.get("sessions").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

        if prov == PROV_AGY && day_num >= latest_agy_day && sum_tok > 0 {
            latest_agy_day = day_num;
            latest_agy_model = sanitize_field(model, 20);
        } else if prov == PROV_CODEX && day_num >= latest_cdx_day && sum_tok > 0 {
            latest_cdx_day = day_num;
            latest_cdx_model = sanitize_field(model, 20);
        }

        *day_agy.entry(day_num).or_default() += if prov==PROV_AGY {sum_tok} else {0};
        *day_cdx.entry(day_num).or_default() += if prov==PROV_CODEX {sum_tok} else {0};
        *day_tot.entry(day_num).or_default() += sum_tok;
        if day_num<today-89 {continue;}
        let add_to = |p: &mut PeriodAgg| {
            p.total_tokens = p.total_tokens.saturating_add(sum_tok);
            if prov == PROV_AGY {
                p.agy_tokens = p.agy_tokens.saturating_add(sum_tok);
            } else {
                p.codex_tokens = p.codex_tokens.saturating_add(sum_tok);
            }
            p.input_tokens = p.input_tokens.saturating_add(uncached + cache_w);
            p.cache_tokens = p.cache_tokens.saturating_add(cached);
            p.output_tokens = p.output_tokens.saturating_add(out_t);
            p.sessions = p.sessions.saturating_add(sess);
            p.cost_cents = p.cost_cents.saturating_add((cost * 100.0).round().max(0.0) as u32);
            p.saved_cents = p.saved_cents.saturating_add((saved * 100.0).round().max(0.0) as u32);
        };

        add_to(&mut periods[0]); // 90D
        if day_num >= today - 6 && day_num <= today {
            add_to(&mut periods[1]); // 7D
        }
        if day_num == today {
            add_to(&mut periods[2]); // TODAY
        }

        let entry = model_map.entry((prov, sanitize_field(model, 22))).or_insert((0, 0.0));
        entry.0 = entry.0.saturating_add(sum_tok);
        entry.1 += cost;

    }

    // Top 3 models by token count
    let mut mvec: Vec<(u8, String, u64, f64)> = model_map
        .into_iter()
        .map(|((prov, name), (tk, c))| (prov, name, tk, c))
        .collect();
    mvec.sort_by(|a, b| b.2.cmp(&a.2));
    let tot_90_k = periods[0].total_tokens.max(1);
    let models = mvec
        .into_iter()
        .take(3)
        .map(|(prov, name, tk, c)| {
            let pct = ((tk * 100) / tot_90_k).min(100) as u8;
            (prov, tk, (c * 100.0).round().max(0.0) as u32, pct, name)
        })
        .collect();

    // 30-day dual-series curve (base36: 0..Z)
    let mut max_30 = 1u64;
    for d in (today - 29)..=today {
        max_30 = max_30
            .max(*day_agy.get(&d).unwrap_or(&0))
            .max(*day_cdx.get(&d).unwrap_or(&0));
    }
    let mut curve_agy = String::with_capacity(30);
    let mut curve_cdx = String::with_capacity(30);
    for d in (today - 29)..=today {
        let va = *day_agy.get(&d).unwrap_or(&0);
        let vc = *day_cdx.get(&d).unwrap_or(&0);
        let ba = if va == 0 { 0 } else { (((va as f64 / max_30 as f64) * 35.0).ceil() as u8).clamp(1, 35) };
        let bc = if vc == 0 { 0 } else { (((vc as f64 / max_30 as f64) * 35.0).ceil() as u8).clamp(1, 35) };
        curve_agy.push(b36_char(ba));
        curve_cdx.push(b36_char(bc));
    }

    // 98-day (14 weeks x 7 days) heatmap, log-scaled to levels 0..4
    // Align end of column 13 to Saturday of current week (1970-01-01 was Thursday=4)
    let today_dow = ((today + 4).rem_euclid(7)) as i64; // 0=Sun..6=Sat
    let end_sat = today + (6 - today_dow);
    let start_sun = end_sat - 97;

    let mut max_98 = 1u64;
    for d in start_sun..=end_sat {
        max_98 = max_98.max(*day_tot.get(&d).unwrap_or(&0));
    }
    let log_max = (max_98 as f64).ln_1p().max(1.0);
    let mut heat_98 = String::with_capacity(98);
    for col in 0..14i64 {
        for row in 0..7i64 {
            let d = start_sun + col * 7 + row;
            let v = if d > today { 0 } else { *day_tot.get(&d).unwrap_or(&0) };
            let lvl = if v == 0 {
                0u8
            } else {
                let r = (v as f64).ln_1p() / log_max;
                if r < 0.45 { 1 } else if r < 0.68 { 2 } else if r < 0.86 { 3 } else { 4 }
            };
            heat_98.push((b'0' + lvl) as char);
        }
    }

    let months = [
        month_abbr(civil_from_days(start_sun + 7).1).to_string(),
        month_abbr(civil_from_days(start_sun + 35).1).to_string(),
        month_abbr(civil_from_days(start_sun + 63).1).to_string(),
        month_abbr(civil_from_days(today).1).to_string(),
    ];

    Some(UsageDigest {
        expires_at: 0,
        periods,
        models,
        curve_agy,
        curve_cdx,
        heat_98,
        months,
        latest_agy_model,
        latest_cdx_model,
    })
}

// ---------------- Native Windows winsqlite3.dll Read-Only T3 State Reader ----------------

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
const SQLITE_OPEN_URI: c_int = 0x0000_0040;
const SQLITE_OPEN_NOMUTEX: c_int = 0x0000_8000;

struct WinSqliteApi {
    open_v2: unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int,
    close_v2: unsafe extern "C" fn(*mut c_void) -> c_int,
    busy_timeout: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    prepare_v2: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        c_int,
        *mut *mut c_void,
        *mut *const c_char,
    ) -> c_int,
    step: unsafe extern "C" fn(*mut c_void) -> c_int,
    column_text: unsafe extern "C" fn(*mut c_void, c_int) -> *const u8,
    column_bytes: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    finalize: unsafe extern "C" fn(*mut c_void) -> c_int,
}

static WIN_SQLITE: OnceLock<Option<WinSqliteApi>> = OnceLock::new();

fn sqlite_api() -> Option<&'static WinSqliteApi> {
    WIN_SQLITE
        .get_or_init(|| unsafe {
            use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
            let wide: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
            let hmod = LoadLibraryW(wide.as_ptr());
            if hmod.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:literal) => {{
                    let p = GetProcAddress(hmod, concat!($name, "\0").as_ptr());
                    if p.is_none() {
                        return None;
                    }
                    std::mem::transmute(p.unwrap())
                }};
            }
            Some(WinSqliteApi {
                open_v2: sym!("sqlite3_open_v2"),
                close_v2: sym!("sqlite3_close_v2"),
                busy_timeout: sym!("sqlite3_busy_timeout"),
                prepare_v2: sym!("sqlite3_prepare_v2"),
                step: sym!("sqlite3_step"),
                column_text: sym!("sqlite3_column_text"),
                column_bytes: sym!("sqlite3_column_bytes"),
                finalize: sym!("sqlite3_finalize"),
            })
        })
        .as_ref()
}

unsafe fn sqlite_col_str(api: &WinSqliteApi, stmt: *mut c_void, col: c_int) -> Option<String> {
    let ptr = (api.column_text)(stmt, col);
    if ptr.is_null() {
        return None;
    }
    let len = (api.column_bytes)(stmt, col).max(0) as usize;
    let slice = std::slice::from_raw_parts(ptr, len);
    Some(String::from_utf8_lossy(slice).into_owned())
}

fn sqlite_uri_for_path(path: &Path) -> Option<CString> {
    let raw = path.to_str()?;
    let mut uri = String::from("file:///");
    for ch in raw.chars() {
        match ch {
            '\\' => uri.push('/'),
            '%' => uri.push_str("%25"),
            '?' => uri.push_str("%3F"),
            '#' => uri.push_str("%23"),
            ' ' => uri.push_str("%20"),
            _ => uri.push(ch),
        }
    }
    uri.push_str("?mode=ro");
    CString::new(uri).ok()
}

#[derive(Default, Clone, PartialEq, Eq)]
struct FileSig {
    len: u64,
    mtime_ms: u128,
}

fn file_sig(path: &Path) -> FileSig {
    fs::metadata(path)
        .ok()
        .map(|md| {
            let mtime_ms = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
                .unwrap_or(0);
            FileSig { len: md.len(), mtime_ms }
        })
        .unwrap_or_default()
}

fn t3_db_signature(home: &Path) -> (FileSig, FileSig) {
    let ud = home.join(".t3").join("userdata");
    (
        file_sig(&ud.join("statev2.sqlite")),
        file_sig(&ud.join("statev2.sqlite-wal")),
    )
}

#[derive(Default, Clone)]
struct T3Snapshot {
    valid: bool,
    agy_running_cnt: u8,
    agy_started_epoch: Option<i64>,
    agy_last_done_epoch: Option<i64>,
    agy_last_failed: bool,
    agy_live_model: Option<String>,
    pending_req_kind: Option<String>,
    pending_req_epoch: Option<i64>,
}

fn extract_run_model(payload_json: &str) -> Option<String> {
    let root = JsonParser::parse(payload_json)?;
    let model = root
        .get("modelSelection")
        .and_then(|m| m.get("model"))
        .and_then(|v| v.as_str())?;
    let clean = sanitize_field(model, 20);
    if clean.is_empty() { None } else { Some(clean) }
}

fn extract_run_started_epoch(payload_json: &str, fallback_iso: &str) -> Option<i64> {
    if let Some(root) = JsonParser::parse(payload_json) {
        if let Some(s) = root.get("startedAt").and_then(|v| v.as_str()) {
            if let Some(ep) = parse_iso8601_utc(s) {
                return Some(ep);
            }
        }
    }
    parse_iso8601_utc(fallback_iso)
}

unsafe fn sqlite_query<F: FnMut(*mut c_void)>(
    api: &WinSqliteApi,
    db: *mut c_void,
    sql: &str,
    mut on_row: F,
) -> bool {
    let Ok(c_sql) = CString::new(sql) else { return false; };
    let mut stmt: *mut c_void = std::ptr::null_mut();
    let prc = (api.prepare_v2)(db, c_sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut());
    if prc != SQLITE_OK || stmt.is_null() {
        return false;
    }
    let ok = loop {
        let src = (api.step)(stmt);
        if src == SQLITE_ROW {
            on_row(stmt);
        } else {
            break src == 101; // SQLITE_DONE, never treat BUSY or IOERR as empty results
        }
    };
    (api.finalize)(stmt);
    ok
}

fn read_t3_db_snapshot(home: &Path, now_epoch: i64) -> T3Snapshot {
    let mut snap = T3Snapshot::default();
    let db_path = home.join(".t3").join("userdata").join("statev2.sqlite");
    if !db_path.is_file() {
        return snap;
    }
    let Some(api) = sqlite_api() else {
        return snap;
    };
    let Some(uri) = sqlite_uri_for_path(&db_path) else {
        return snap;
    };

    unsafe {
        let mut db: *mut c_void = std::ptr::null_mut();
        let rc = (api.open_v2)(
            uri.as_ptr(),
            &mut db,
            SQLITE_OPEN_READONLY | SQLITE_OPEN_URI | SQLITE_OPEN_NOMUTEX,
            std::ptr::null(),
        );
        if rc != SQLITE_OK || db.is_null() {
            if !db.is_null() {
                (api.close_v2)(db);
            }
            return snap;
        }

        (api.busy_timeout)(db, 150);

        // Q1: Authoritative active running runs
        let q1_ok = sqlite_query(
            api,
            db,
            "SELECT provider, requested_at, payload_json \
             FROM orchestration_v2_projection_runs \
             WHERE provider LIKE 'antigravity%' AND status = 'running' \
             ORDER BY requested_at ASC LIMIT 16",
            |stmt| {
                let Some(req_s) = sqlite_col_str(api, stmt, 1) else { return; };
                let payload_s = sqlite_col_str(api, stmt, 2).unwrap_or_default();
                let Some(start_ep) = extract_run_started_epoch(&payload_s, &req_s) else { return; };
                // Guard against stale zombie rows older than 12 hours
                if now_epoch - start_ep > 12 * 3600 || start_ep > now_epoch + 120 {
                    return;
                }
                let model = extract_run_model(&payload_s);
                {
                    snap.agy_running_cnt = snap.agy_running_cnt.saturating_add(1);
                    if snap.agy_started_epoch.map_or(true, |cur| start_ep < cur) {
                        snap.agy_started_epoch = Some(start_ep);
                    }
                    if model.is_some() {
                        snap.agy_live_model = model;
                    }
                }
            },
        );

        // Q2: Most recent completed/failed runs per provider
        let q2_ok = sqlite_query(
            api,
            db,
            "SELECT provider, status, completed_at, payload_json \
             FROM orchestration_v2_projection_runs \
             WHERE provider LIKE 'antigravity%' AND status != 'running' AND completed_at IS NOT NULL \
             ORDER BY completed_at DESC LIMIT 30",
            |stmt| {
                let status_s = sqlite_col_str(api, stmt, 1).unwrap_or_default();
                let Some(done_s) = sqlite_col_str(api, stmt, 2) else { return; };
                let payload_s = sqlite_col_str(api, stmt, 3).unwrap_or_default();
                let Some(done_ep) = parse_iso8601_utc(&done_s) else { return; };
                if snap.agy_last_done_epoch.is_none() {
                    snap.agy_last_done_epoch = Some(done_ep);
                    snap.agy_last_failed = status_s == "failed";
                    if snap.agy_live_model.is_none() {
                        snap.agy_live_model = extract_run_model(&payload_s);
                    }
                }
            },
        );

        // Q3: Unresolved user_input / approval requests waiting on human
        let q3_ok = sqlite_query(
            api,
            db,
            "SELECT kind, created_at \
             FROM orchestration_v2_projection_runtime_requests \
             WHERE resolved_at IS NULL \
             ORDER BY created_at DESC LIMIT 1",
            |stmt| {
                let Some(kind_s) = sqlite_col_str(api, stmt, 0) else { return; };
                let Some(created_s) = sqlite_col_str(api, stmt, 1) else { return; };
                if let Some(ep) = parse_iso8601_utc(&created_s) {
                    if now_epoch - ep <= 12 * 3600 {
                        snap.pending_req_kind = Some(kind_s);
                        snap.pending_req_epoch = Some(ep);
                    }
                }
            },
        );

        (api.close_v2)(db);
        snap.valid = q1_ok && q2_ok && q3_ok;
    }

    snap
}

#[derive(Default, Debug)]
struct DesktopTurns {
    running: u8,
    started: Option<i64>,
    last_result: Option<i64>,
    failed: bool,
    model: Option<String>,
}

// A newer interrupted turn supersedes older results in its thread. T3 also
// writes to these databases, so selecting by provider alone double counts.
const DESKTOP_TURNS: &str = "
SELECT t.status, t.started_at, t.completed_at, s.model
FROM desktop.threads AS s
JOIN main.thread_turns AS t ON t.thread_id = s.id
WHERE s.originator = 'Codex Desktop' AND s.thread_source = 'user'
  AND s.archived = 0
  AND t.rollout_ordinal = (SELECT MAX(r.rollout_ordinal)
      FROM main.thread_turns AS r WHERE r.thread_id = s.id)
ORDER BY COALESCE(t.completed_at, t.started_at) DESC";

impl DesktopTurns {
    fn observe(&mut self, now:i64, state:&str, start:i64, end:Option<i64>, model:Option<String>) {
        let model = model.map(|s|sanitize_field(&s,20)).filter(|s|!s.is_empty());
        match state {
            "inProgress" if end.is_none() && (now-43200..=now+5).contains(&start) => {
                if self.running == 0 { self.model = model; }
                self.running = self.running.saturating_add(1);
                self.started = Some(self.started.map_or(start, |v|v.min(start)));
            }
            "completed" | "failed" => {
                if let Some(ep) = end.filter(|&v|v >= start && v <= now+5 && v > self.last_result.unwrap_or(0)) {
                    self.last_result = Some(ep);
                    self.failed = state == "failed";
                    if self.running == 0 { self.model = model; }
                }
            }
            _ => {}
        }
    }
}

fn read_desktop(home:&Path, now:i64) -> Option<DesktopTurns> {
    let dir=home.join(".codex");
    let history=sqlite_uri_for_path(&dir.join("thread_history_1.sqlite"))?;
    let state=sqlite_uri_for_path(&dir.join("state_5.sqlite"))?;
    let attach=format!("ATTACH DATABASE '{}' AS desktop",state.to_str().ok()?.replace('\'',"''"));
    let api=sqlite_api()?;
    let mut result=DesktopTurns::default();
    unsafe {
        let mut db=std::ptr::null_mut();
        let rc=(api.open_v2)(history.as_ptr(),&mut db,SQLITE_OPEN_READONLY|SQLITE_OPEN_URI|SQLITE_OPEN_NOMUTEX,std::ptr::null());
        if db.is_null(){return None;}
        (api.busy_timeout)(db,100);
        let ok=rc==SQLITE_OK && sqlite_query(api,db,&attach,|_|{}) &&
            sqlite_query(api,db,DESKTOP_TURNS,|row| {
                let Some(status)=sqlite_col_str(api,row,0) else {return};
                let Some(start)=sqlite_col_str(api,row,1).and_then(|v| v.parse().ok()) else {return};
                let end=sqlite_col_str(api,row,2).and_then(|v| v.parse().ok());
                result.observe(now,&status,start,end,sqlite_col_str(api,row,3));
            });
        (api.close_v2)(db);
        ok.then_some(result)
    }
}

#[derive(Default)]
struct Source<T> {
    value:T,
    success:Option<Instant>,
}

impl<T:Default> Source<T> {
    fn record(&mut self,now:Instant, value:Option<T>) {
        if let Some(value)=value {
            self.value=value;
            self.success=Some(now);
        } else if self.success.is_some_and(|t|now.duration_since(t)>=SOURCE_GRACE) {
            self.value=T::default();
            self.success=None;
        }
    }
}

fn lane_state(running:bool, failed:bool, done:Option<i64>, now:i64) -> (u8,u32) {
    if running {return (AI_STATE_WORKING,0);}
    let age = done.map(|ep|(now-ep).clamp(0,604800) as u32).unwrap_or(604800);
    let state=if age>180 {AI_STATE_STANDBY} else if failed {AI_STATE_ATTN} else {AI_STATE_READY};
    (state,age)
}

fn focus_t3_window() {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow,
        SW_RESTORE, SW_SHOW,
    };

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
            if title.contains("t3 code") || title.contains("antigravity") {
                let target = lparam as *mut HWND;
                *target = hwnd;
                return 0; // stop
            }
        }
        1
    }

    unsafe {
        let mut found: HWND = std::ptr::null_mut();
        EnumWindows(Some(enum_cb), (&mut found as *mut HWND) as LPARAM);
        if !found.is_null() {
            if IsIconic(found) != 0 {
                ShowWindow(found, SW_RESTORE);
            } else {
                ShowWindow(found, SW_SHOW);
            }
            SetForegroundWindow(found);
        }
    }
}

fn spawn_webhook_server(ctrl: Arc<Mutex<SharedAiControl>>, stop: Arc<AtomicBool>) {
    let Ok(listener) = TcpListener::bind("127.0.0.1:17440") else {
        return;
    };
    let _ = listener.set_nonblocking(true);
    thread::spawn(move || {
        let mut buf = [0u8; 2048];
        while !stop.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    if let Ok(n) = stream.read(&mut buf) {
                        if let Ok(req) = std::str::from_utf8(&buf[..n]) {
                            if let Some((_, body)) = req.split_once("\r\n\r\n") {
                                if let Some(j) = JsonParser::parse(body.trim()) {
                                    if let Ok(mut c) = ctrl.lock() {
                                        if let Some(st) = j.get("state").and_then(|v| v.as_str()) {
                                            c.webhook.state = Some(match st.to_ascii_lowercase().as_str() {
                                                "working" | "running" => AI_STATE_WORKING,
                                                "ready" | "done" => AI_STATE_READY,
                                                "attn" | "wait" | "error" => AI_STATE_ATTN,
                                                _ => AI_STATE_STANDBY,
                                            });
                                            c.acked = false;
                                        }
                                        if let Some(h) = j.get("headline").and_then(|v| v.as_str()) {
                                            c.webhook.headline = Some(sanitize_field(h, 28));
                                        }
                                        if let Some(a) = j.get("agent").and_then(|v| v.as_str()) {
                                            c.webhook.agent = Some(a.to_ascii_lowercase());
                                        }
                                        c.webhook.until = Some(Instant::now() + Duration::from_secs(90));
                                        c.force_resync = true;
                                    }
                                }
                            }
                        }
                    }
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
                }
                Err(_) => thread::sleep(Duration::from_millis(200)),
            }
        }
    });
}

pub fn start(sender: LinkSender, stop: Arc<AtomicBool>) -> AiMonitorHandle {
    let ctrl = Arc::new(Mutex::new(SharedAiControl {
        acked: false,
        force_resync: true,
        webhook: WebhookOverride::default(),
    }));
    let handle = AiMonitorHandle { ctrl: Arc::clone(&ctrl) };
    spawn_webhook_server(Arc::clone(&ctrl), Arc::clone(&stop));

    thread::spawn(move || {
        let mut last_frames: Vec<String> = Vec::new();
        let mut last_heavy_scan = Instant::now() - Duration::from_secs(60);
        let mut cached_quotas = [
            QuotaRow::default(), QuotaRow::default(), QuotaRow::default(),
            QuotaRow::default(), QuotaRow::default(), QuotaRow::default(),
        ];
        let mut cached_usage = UsageDigest::default();
        let mut desktop=Source::<DesktopTurns>::default();
        let mut t3=Source::<T3Snapshot>::default();
        let mut last_db_sig=None;
        let mut last_db_poll=Instant::now()-HEARTBEAT;
        let mut last_heartbeat=last_db_poll;
        let mut last_full=Instant::now()-Duration::from_secs(60);
        let mut usage_sig=None;
        let mut fallback_work_since: Option<Instant> = None;
        let mut prev_working = false;
        let mut last_seen_done_ep: i64 = 0;
        let mut last_seen_req_ep: i64 = 0;

        while !stop.load(Ordering::Acquire) {
            let now_inst = Instant::now();
            let now_epoch = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);

            if let Some(home) = user_home() {
                let need_heavy = now_inst.duration_since(last_heavy_scan) >= Duration::from_secs(5);
                if need_heavy {
                    last_heavy_scan = now_inst;
                    cached_quotas = scan_quotas(&home, now_epoch);
                    let key = (file_sig(&home.join(".t3/userdata/usage-summary-cache-v1.json")),
                               local_today_days());
                    if usage_sig.as_ref() != Some(&key) {
                        cached_usage = scan_usage_summary(&home).unwrap_or_default();
                        usage_sig = Some(key);
                    } else if cached_usage.expires_at != 0 && now_epoch > cached_usage.expires_at {
                        cached_usage = UsageDigest::default();
                    }
                }

                // WAL timestamps can be delayed on Windows while the writer keeps
                // a handle open. Poll actual turn state independently of file dates.
                desktop.record(now_inst,read_desktop(&home,now_epoch));
                let sig=t3_db_signature(&home);
                if last_db_sig.as_ref()!=Some(&sig) || now_inst.duration_since(last_db_poll)>=HEARTBEAT {
                    let snapshot=read_t3_db_snapshot(&home,now_epoch);
                    t3.record(now_inst,snapshot.valid.then_some(snapshot));
                    last_db_sig=Some(sig);
                    last_db_poll=now_inst;
                }
                let cached_db=&t3.value;
                let cdx=&desktop.value;
                let agy_working=cached_db.agy_running_cnt>0;
                let cdx_working=cdx.running>0;
                let active_cnt=cached_db.agy_running_cnt.saturating_add(cdx.running);
                let db_start_ep=cached_db.agy_started_epoch.into_iter().chain(cdx.started).min();
                let (mut agy_st,agy_age)=lane_state(agy_working,cached_db.agy_last_failed,cached_db.agy_last_done_epoch,now_epoch);
                let (mut cdx_st,cdx_age)=lane_state(cdx_working,cdx.failed,cdx.last_result,now_epoch);

                let low_quota = cached_quotas[0].rem_pct >= 0 && cached_quotas[0].rem_pct <= 15
                    || cached_quotas[2].rem_pct >= 0 && cached_quotas[2].rem_pct <= 15;

                let latest_done_ep = cached_db
                    .agy_last_done_epoch
                    .unwrap_or(0)
                    .max(cdx.last_result.unwrap_or(0));
                let cur_req_ep = cached_db.pending_req_epoch.unwrap_or(0);
                let any_working_raw = agy_working || cdx_working;
                let new_event = (any_working_raw && !prev_working)
                    || (latest_done_ep > last_seen_done_ep && last_seen_done_ep > 0)
                    || (cur_req_ep > last_seen_req_ep && cur_req_ep > 0);
                if latest_done_ep > last_seen_done_ep {
                    last_seen_done_ep = latest_done_ep;
                }
                if cur_req_ep > last_seen_req_ep {
                    last_seen_req_ep = cur_req_ep;
                }

                let (acked, force, hook_st, hook_head, hook_agent) = {
                    let mut c = ctrl.lock().unwrap_or_else(|e| e.into_inner());
                    if c.webhook.until.map_or(false, |u| now_inst > u) {
                        c.webhook = WebhookOverride::default();
                    }
                    let f = std::mem::take(&mut c.force_resync);
                    if new_event {
                        c.acked = false;
                    }
                    (c.acked, f, c.webhook.state, c.webhook.headline.clone(), c.webhook.agent.clone())
                };

                if let Some(hs) = hook_st {
                    match hook_agent.as_deref() {
                        Some("codex") => cdx_st = hs,
                        Some("antigravity") => agy_st = hs,
                        _ => {}
                    }
                }

                let any_working = active_cnt > 0 || hook_st == Some(AI_STATE_WORKING);
                if any_working {
                    if !prev_working {
                        fallback_work_since = Some(now_inst);
                    }
                } else {
                    fallback_work_since = None;
                }
                prev_working = any_working;
                let run_sec = if any_working {
                    if let Some(ep) = db_start_ep {
                        (now_epoch - ep).max(0).min(86_400) as u32
                    } else {
                        fallback_work_since.map(|s| s.elapsed().as_secs() as u32).unwrap_or(0)
                    }
                } else {
                    0
                };

                let has_pending_req = cached_db.pending_req_kind.is_some();
                let beacon_state = if let Some(hs) = hook_st {
                    if acked && (hs == AI_STATE_READY || hs == AI_STATE_ATTN) {
                        AI_STATE_STANDBY
                    } else {
                        hs
                    }
                } else if has_pending_req && !acked {
                    AI_STATE_ATTN
                } else if any_working {
                    AI_STATE_WORKING
                } else if !acked && (agy_st == AI_STATE_ATTN || cdx_st == AI_STATE_ATTN) {
                    AI_STATE_ATTN
                } else if !acked && (agy_st == AI_STATE_READY || cdx_st == AI_STATE_READY) {
                    AI_STATE_READY
                } else if !acked && low_quota {
                    AI_STATE_ATTN
                } else {
                    AI_STATE_STANDBY
                };

                if acked {
                    if agy_st == AI_STATE_READY || agy_st == AI_STATE_ATTN { agy_st = AI_STATE_STANDBY; }
                    if cdx_st == AI_STATE_READY || cdx_st == AI_STATE_ATTN { cdx_st = AI_STATE_STANDBY; }
                }

                let headline = hook_head.unwrap_or_else(|| match beacon_state {
                    AI_STATE_WORKING => {
                        if agy_working && cdx_working {
                            "AGY + CODEX RUNNING".into()
                        } else if agy_working {
                            if cached_db.agy_running_cnt > 1 {
                                format!("ANTIGRAVITY x{} RUNNING", cached_db.agy_running_cnt)
                            } else {
                                "ANTIGRAVITY RUNNING".into()
                            }
                        } else if cdx.running > 1 {
                            format!("CODEX x{} RUNNING", cdx.running)
                        } else {
                            "CODEX RUNNING".into()
                        }
                    }
                    AI_STATE_READY => "TASK READY • TAP TO FOCUS".into(),
                    AI_STATE_ATTN => {
                        if let Some(ref kind) = cached_db.pending_req_kind {
                            if kind.contains("approval") {
                                "APPROVAL REQUIRED • T3".into()
                            } else {
                                "WAITING FOR YOUR INPUT".into()
                            }
                        } else if agy_st==AI_STATE_ATTN || cdx_st==AI_STATE_ATTN {
                            "RUN FAILED • CHECK APP".into()
                        } else {
                            "LOW 5H QUOTA WARNING".into()
                        }
                    }
                    _ if desktop.success.is_none() && t3.success.is_none() => "SOURCES OFFLINE".into(),
                    _ if desktop.success.is_none() => "CODEX DATA UNAVAILABLE".into(),
                    _ if t3.success.is_none() => "T3 DATA UNAVAILABLE".into(),
                    _ => "AI STANDBY".into(),
                });

                let agy_model_name = cached_db
                    .agy_live_model
                    .as_deref()
                    .unwrap_or(&cached_usage.latest_agy_model);
                let cdx_model_name = cdx.model
                    .as_deref()
                    .unwrap_or(&cached_usage.latest_cdx_model);

                let agy_model_name=if agy_model_name.is_empty(){"--"}else{agy_model_name};
                let cdx_model_name=if cdx_model_name.is_empty(){"--"}else{cdx_model_name};
                let mut frames = Vec::with_capacity(FRAME_COUNT);
                let today_p = &cached_usage.periods[2];
                frames.push(wrap_frame(&format!(
                    "AI_BEACON,{},{},{},{},{},{},{},{},{},{}|{}|{}",
                    beacon_state,
                    active_cnt,
                    run_sec,
                    agy_st,
                    agy_age,
                    cdx_st,
                    cdx_age,
                    today_p.total_tokens / 1000,
                    today_p.cost_cents,
                    agy_model_name,
                    cdx_model_name,
                    headline
                )));

                for (idx, q) in cached_quotas.iter().enumerate() {
                    frames.push(wrap_frame(&format!(
                        "AI_QUOTA,{},{},{},{},{},{}",
                        idx, q.provider, q.rem_pct, q.pace_pct, q.reset_str, q.label
                    )));
                }

                for (pi, p) in cached_usage.periods.iter().enumerate() {
                    if cached_usage.expires_at == 0 {
                        frames.push(wrap_frame(&format!("AI_USAGE,{pi},NA")));
                        continue;
                    }
                    frames.push(wrap_frame(&format!(
                        "AI_USAGE,{},{},{},{},{},{},{},{},{},{}",
                        pi, p.total_tokens / 1000, p.agy_tokens / 1000, p.codex_tokens / 1000, p.input_tokens / 1000, p.cache_tokens / 1000, p.output_tokens / 1000,
                        p.sessions, p.cost_cents, p.saved_cents
                    )));
                }

                for idx in 0..3 {
                    if let Some((prov, tk, cost, pct, name)) = cached_usage.models.get(idx) {
                        frames.push(wrap_frame(&format!(
                            "AI_MODEL,{},{},{},{},{},{}",
                            idx, prov, tk / 1000, cost, pct, name
                        )));
                    } else {
                        frames.push(wrap_frame(&format!("AI_MODEL,{idx},0,0,0,0,--")));
                    }
                }

                if cached_usage.curve_agy.len() == 30 && cached_usage.heat_98.len() == 98 {
                    frames.push(wrap_frame(&format!(
                        "AI_HIST,{},{},{},{},{},{},{}",
                        cached_usage.curve_agy,
                        cached_usage.curve_cdx,
                        cached_usage.heat_98,
                        cached_usage.months[0],
                        cached_usage.months[1],
                        cached_usage.months[2],
                        cached_usage.months[3],
                    )));
                } else {
                    frames.push(wrap_frame("AI_HIST,NA"));
                }

                debug_assert_eq!(frames.len(), FRAME_COUNT);
                let full=force || now_inst.duration_since(last_full)>=Duration::from_secs(60);
                let beat=now_inst.duration_since(last_heartbeat)>=HEARTBEAT;
                let batch:Vec<_>=frames.iter().enumerate().filter(|(i,s)|full || (*i==0 && beat) ||
                    last_frames.get(*i)!=Some(*s)).map(|(i,s)|(i,s.clone())).collect();
                if !batch.is_empty() {sender.publish_ai(batch);}
                if full {last_full=now_inst;}
                if beat || full {last_heartbeat=now_inst;}
                last_frames=frames;
            }

            for _ in 0..10 {
                if stop.load(Ordering::Acquire) { break; }
                thread::sleep(Duration::from_millis(100));
            }
        }
    });

    handle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_turns_are_independent_of_gemini_and_writer_locks() {
        let mut turns=DesktopTurns::default();
        turns.observe(50000,"inProgress",1,None,None);
        turns.observe(50000,"interrupted",49900,Some(49990),None);
        assert_eq!(turns.running,0);
        assert_eq!(turns.last_result,None);
        turns.observe(50000,"completed",49800,Some(49980),None);
        assert_eq!(lane_state(false,turns.failed,turns.last_result,50000),(AI_STATE_READY,20));
        turns.observe(50000,"inProgress",49990,None,Some("gpt-test".to_string()));
        turns.observe(50000,"inProgress",49981,None,None);
        assert_eq!((turns.running,turns.started),(2,Some(49981)));
        assert_eq!(lane_state(true,false,None,50000).0,AI_STATE_WORKING);
        assert_eq!(lane_state(false,true,Some(49999),50000).0,AI_STATE_ATTN);
        assert_eq!(lane_state(false,false,Some(49999),50180).0,AI_STATE_STANDBY);
        let mut cached=Source::default();
        let t=Instant::now();
        cached.record(t,Some(turns));
        cached.record(t+Duration::from_secs(2),None);
        assert_eq!(cached.value.running,2);
        cached.record(t+SOURCE_GRACE,None);
        assert_eq!(cached.value.running,0);
    }

    #[test]
    fn aggregate_before_rounding_and_ignore_old_or_future_tokens(){
        let rows=["2026-12-14","2026-12-14","2026-09-15","2026-12-15"].map(|day|
            JsonParser::parse(&format!(r#"{{"day":"{day}","provider":"codex","model":"A","totals":{{"outputTokens":650}}}}"#)).unwrap());
        let u=aggregate_usage(&rows,parse_ymd("2026-12-14").unwrap()).unwrap();
        assert!(u.periods.iter().all(|p|p.total_tokens==1300 && p.output_tokens==1300));
        assert_eq!(u.models[0].1,1300);
    }

    #[test]
    fn desktop_database_if_present() {
        let Some(home)=user_home() else {return};
        if home.join(".codex/thread_history_1.sqlite").is_file() && home.join(".codex/state_5.sqlite").is_file(){
            let now=today_epoch();
            let d=read_desktop(&home,now).expect("native read-only Desktop turn query");
            eprintln!("Desktop running={} latest_result_age_s={:?}",d.running,d.last_result.map(|v|now-v));
        }
    }

    #[test]
    fn parses_real_local_caches_if_present() {
        if let Some(home) = user_home() {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
            let q = scan_quotas(&home, now);
            assert_eq!(q[0].label, "SESSION 5H");
            assert_eq!(q[1].label, "WEEKLY 7D");
            if let Some(u) = scan_usage_summary(&home) {
                assert_eq!(u.curve_agy.len(), 30);
                assert_eq!(u.curve_cdx.len(), 30);
                assert_eq!(u.heat_98.len(), 98);
            }
            if home.join(".t3").join("userdata").join("statev2.sqlite").is_file() {
                let db = read_t3_db_snapshot(&home, now);
                assert!(db.valid, "winsqlite3.dll should read T3 statev2.sqlite cleanly");
                assert!(
                    db.agy_running_cnt > 0 || db.agy_last_done_epoch.is_some(),
                    "expected live or historical Antigravity run in statev2.sqlite"
                );
            }
        }
    }
}
