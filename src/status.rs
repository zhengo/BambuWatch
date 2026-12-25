use serde_json::Value;
use std::{collections::HashMap, fs, path::PathBuf, sync::OnceLock};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub state: String,
    pub file: String,
    pub percent: Option<u8>,
    pub minutes: Option<u32>,
    pub nozzle: Option<i32>,
    pub bed: Option<i32>,
    pub error: u32,
    pub hms: Vec<String>,
    pub live: crate::telemetry::Live,
}
pub(crate) fn number(v: &Value) -> Option<u32> {
    v.as_u64()
        .and_then(|n| n.try_into().ok())
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}
impl Reading {
    pub fn update(&mut self, data: &[u8]) -> bool {
        let Ok(root) = serde_json::from_slice::<Value>(data) else {
            return false;
        };
        let p = &root["print"];
        if !p.is_object()
            || (!matches!(p["command"].as_str(), Some("push_status") | None)
                && p.get("gcode_state").is_none())
        {
            return false;
        }
        if let Some(v) = p["gcode_state"].as_str() {
            if !self.active() && matches!(v, "RUNNING" | "PREPARE") {
                // A new task must not erase device health and sensor deltas.
                self.file.clear();
                self.percent = None;
                self.minutes = None;
                self.error = 0;
                self.live.stage = None;
                self.live.layer = None;
                self.live.total = None;
                self.live.codes = [0; 6];
            }
            self.state = v.to_ascii_uppercase();
        }
        self.live.update(p);
        if let Some(v) = p["subtask_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| p["gcode_file"].as_str())
        {
            self.file = v
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(100)
                .collect();
        }
        if let Some(v) = number(&p["mc_percent"]) {
            self.percent = (v <= 100).then_some(v as u8)
        }
        if let Some(v) = number(&p["mc_remaining_time"]) {
            self.minutes = (v < 100000).then_some(v)
        }
        if let Some(v) = p["nozzle_temper"].as_f64() {
            self.nozzle = Some(v.round() as i32)
        }
        if let Some(v) = p["bed_temper"].as_f64() {
            self.bed = Some(v.round() as i32)
        }
        if let Some(v) = word(&p["print_error"]) {
            self.error = v
        }
        if let Some(list) = p["hms"].as_array() {
            self.hms = list
                .iter()
                .filter_map(|h| {
                    let (a, c) = (word(&h["attr"])?, word(&h["code"])?);
                    if c == 0 {
                        return None;
                    }
                    Some(format!("{a:08X}{c:08X}"))
                })
                .take(128)
                .collect();
            self.hms
                .sort_unstable_by(|a, b| a[8..12].cmp(&b[8..12]).then(a.cmp(b)));
            self.hms.dedup();
        }
        !self.state.is_empty() || self.error != 0 || !self.hms.is_empty()
    }
    pub fn active(&self) -> bool {
        matches!(
            self.state.as_str(),
            "RUNNING" | "PREPARE" | "PAUSE" | "PAUSED" | "SLICING"
        )
    }
    pub fn cancelled(&self) -> bool {
        matches!(self.error, 0x0300400C | 0x0500400E)
            || matches!(self.state.as_str(), "CANCELLED" | "CANCELED")
    }
    pub fn label(&self) -> &'static str {
        if self.cancelled() {
            return "已取消";
        }
        match self.state.as_str() {
            "RUNNING" => "打印中",
            "PAUSE" | "PAUSED" => "已暂停",
            "PREPARE" => "准备中",
            "SLICING" => "切片中",
            "FINISH" => "已完成",
            "FAILED" => "打印失败",
            "IDLE" => "空闲",
            _ => "同步中",
        }
    }

    pub fn phase(&self) -> String {
        if self.active() || self.state == "FAILED" {
            if let Some(n) = self.live.stage.filter(|n| *n > 0 && *n != 255) {
                return crate::telemetry::stage(n);
            }
        }
        if self.label() == "同步中" && !self.state.is_empty() {
            format!("设备状态 {}", self.state)
        } else {
            self.label().into()
        }
    }
    pub fn maintenance(&self) -> Vec<&str> {
        self.hms
            .iter()
            .filter(|k| is_service(k))
            .map(String::as_str)
            .collect()
    }
    pub fn service_brief(&self) -> String {
        self.maintenance()
            .into_iter()
            .map(|s| match s {
                "0501040000030002" => "丝杆润滑",
                "0501040000030003" => "光杆清洁润滑",
                "0501040000030004" => "导轨清洁润滑",
                _ => "设备保养",
            })
            .collect::<Vec<_>>()
            .join("、")
    }
    fn errors(&self) -> Vec<String> {
        let mut errors = vec![];
        for (i, e) in std::iter::once(self.error)
            .chain(self.live.codes)
            .enumerate()
        {
            if e == 0 || e == u32::MAX || matches!(e, 0x0300400C | 0x0500400E) {
                continue;
            }
            if i == 3 && (self.state != "FAILED" || self.cancelled()) {
                continue;
            }
            let s = format!("{e:08X}");
            if !errors.contains(&s) {
                errors.push(s)
            }
        }
        errors
    }
    pub fn problem(&self) -> Option<(u8, String)> {
        let mut codes = self.errors();
        let mut level = if codes.is_empty() { 0 } else { 4 };
        for k in self.hms.iter().filter(|s| !is_service(s) && !is_info(s)) {
            level = level.max(if k.get(8..12).is_some_and(|x| x <= "0002") {
                4
            } else {
                3
            });
            codes.push(k.clone())
        }
        let paused = matches!(self.state.as_str(), "PAUSE" | "PAUSED");
        let failed = self.state == "FAILED" && !self.cancelled();
        if failed || paused {
            level = level.max(if failed { 4 } else { 3 });
            // Keep pause/failure transitions distinct even if a warning was already present.
            codes.insert(
                0,
                if failed {
                    "FAILED".into()
                } else if let Some(n) = self
                    .live
                    .stage
                    .filter(|&n| crate::telemetry::pause_stage(n))
                {
                    format!("PAUSE{n}")
                } else {
                    "PAUSE".into()
                },
            )
        }
        (level > 0).then(|| (level, codes.join(" ")))
    }
    pub fn context(&self) -> String {
        let mut parts = vec![self.phase()];
        if self.active() || self.state == "FAILED" {
            if let Some(p) = self.percent {
                parts.push(format!("{p}%"))
            }
            if self.live.total.is_some_and(|v| v > 0) {
                parts.push(self.live.layers())
            }
            if self.live.source.is_some_and(|v| v < 255) {
                parts.push(self.live.tray())
            }
        }
        parts.join(" · ")
    }
    pub fn messages(&self) -> Vec<(String, String)> {
        let mut rows = vec![];
        if let Some((_, k)) = self.problem() {
            for code in k.split_whitespace() {
                if matches!(code, "PAUSE" | "FAILED") && k.contains(' ') {
                    continue;
                }
                let (head, desc) = if code.starts_with("PAUSE") || code == "FAILED" {
                    ("任务状态".to_owned(), explain(code))
                } else {
                    (
                        format!(
                            "{}  ·  {code}",
                            if code.len() == 16 { "HMS" } else { "错误码" }
                        ),
                        translation(code),
                    )
                };
                rows.push((head, desc))
            }
        }
        for k in self.hms.iter().filter(|k| is_service(k) || is_info(k)) {
            rows.push((
                format!("{}  ·  {k}", if is_service(k) { "保养" } else { "提示" }),
                translation(k),
            ))
        }
        if self.cancelled() {
            rows.push(("任务".into(), "本次打印已取消".into()))
        }
        rows
    }
}
fn word(v: &Value) -> Option<u32> {
    number(v)
        .or_else(|| {
            v.as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .map(|n| n as u32)
        })
        .or_else(|| u32::from_str_radix(v.as_str()?.trim_start_matches("0x"), 16).ok())
}
fn is_service(c: &str) -> bool {
    matches!(
        c,
        "0501040000030002" | "0501040000030003" | "0501040000030004"
    )
}
fn is_info(c: &str) -> bool {
    matches!(
        c,
        "0C0003000003000B" | "0500040000030054" | "0500040000030057"
    ) || c.get(8..12) == Some("0004")
}

#[derive(serde::Deserialize)]
struct Dictionary {
    data: HashMap<String, Language>,
}
#[derive(serde::Deserialize)]
struct Language {
    #[serde(default, rename = "zh-cn")]
    rows: Vec<Entry>,
}
#[derive(serde::Deserialize)]
struct Entry {
    ecode: String,
    intro: String,
}
fn add_catalog(table: &mut HashMap<String, String>, path: PathBuf) {
    let Ok(bytes) = fs::read(path) else { return };
    let Ok(mut catalog) = serde_json::from_slice::<Dictionary>(
        bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes),
    ) else {
        return;
    };
    for k in ["device_hms", "device_error"] {
        if let Some(entries) = catalog.data.remove(k) {
            for row in entries.rows {
                if !row.intro.trim().is_empty() {
                    let key = row.ecode.replace(['_', '-'], "").to_ascii_uppercase();
                    table.insert(key, row.intro.replace(['\r', '\n'], " "));
                }
            }
        }
    }
}
fn messages() -> HashMap<String, String> {
    let mut table = HashMap::new();
    // The roaming cache is the updated dictionary, the installation is the fallback.
    for (var, path) in [
        ("ProgramFiles", "Bambu Studio/resources/hms"),
        ("APPDATA", "BambuStudio/hms"),
    ] {
        if let Some(base) = std::env::var_os(var) {
            add_catalog(
                &mut table,
                PathBuf::from(base).join(path).join("hms_zh-cn_239.json"),
            )
        }
    }
    table
}
fn translation(c: &str) -> String {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    match c {
        "0501040000030002" => "丝杆需要清洁和润滑。".into(),
        "0501040000030003" => "光杆需要清洁和润滑。".into(),
        "0501040000030004" => {
            "需要清洁和润滑 X 轴线轨、Y 轴光杆、Z 轴光杆及挤出机升降线轨。".into()
        }
        "07008011" => "AMS 耗材用尽，请在原料槽补料。".into(),
        "0300400C" | "0500400E" => "任务已取消".into(),
        "FAILED" => "打印失败".into(),
        "PAUSE" => "打印已暂停".into(),
        _ if c.starts_with("PAUSE") => format!(
            "暂停原因为{}",
            crate::telemetry::stage(c[5..].parse().unwrap_or(-1))
        ),
        _ => {
            if let Some(txt) = MAP.get_or_init(messages).get(c) {
                return txt.clone();
            }
            let module = match c.get(..2) {
                Some("07" | "12" | "18") => "耗材系统",
                Some("0C") => "视觉系统",
                Some("03") => "运动或温控系统",
                Some("05") => "设备系统",
                _ => "设备",
            };
            format!("{module}上报了未收录的代码，具体原因未知")
        }
    }
}
pub fn explain(code: &str) -> String {
    if !code.is_ascii() {
        return code.into();
    }
    let tokens: Vec<_> = code.split_whitespace().collect();
    if tokens.len() == 1 && matches!(tokens[0], "FAILED" | "PAUSE") {
        return format!("{}，未上报具体原因", translation(tokens[0]));
    }
    tokens
        .into_iter()
        .map(|c| {
            if c.starts_with("PAUSE") || c == "FAILED" {
                translation(c)
            } else {
                format!("{}  ·  {c}", translation(c))
            }
        })
        .collect::<Vec<_>>()
        .join(" / ")
}
pub fn translate_history(s: &str) -> String {
    let marker = "请查看打印机屏幕  ·  ";
    if !s.contains(marker) {
        return s.to_owned();
    }
    let mut out = String::new();
    for (i, chunk) in s.split(marker).enumerate() {
        if i > 0 {
            let n = chunk.bytes().take_while(|c| c.is_ascii_hexdigit()).count();
            if matches!(n, 8 | 16) {
                out.push_str(&translation(&chunk[..n]));
                out.push_str(" · ")
            }
        }
        out.push_str(chunk)
    }
    out.replace("设备告警", "设备记录")
}
#[derive(Default)]
pub struct Monitor {
    pub value: Reading,
    pub last: Option<u64>,
    pub down: Option<u64>,
    pub reason: String,
    pub severity: u8,
    pub key: String,
    pub detail: String,
    pub next: Option<u64>,
    pub acknowledged: bool,
    pub reports: u64,
}
#[derive(Debug, PartialEq)]
pub enum Notice {
    Problem,
    Recovered,
    Complete,
    Log(&'static str),
    Maintenance,
}
impl Monitor {
    pub fn online(&self) -> bool {
        self.last.is_some() && self.down.is_none()
    }
    pub fn label(&self) -> &str {
        if !self.online() {
            if self.severity >= 3 {
                "失去连接"
            } else if self.reason.is_empty() {
                "连接中"
            } else {
                "未连接"
            }
        } else if self.severity >= 3
            && !matches!(self.value.state.as_str(), "PAUSE" | "PAUSED" | "FAILED")
        {
            "设备告警"
        } else {
            self.value.label()
        }
    }
    pub fn rank(&self) -> u8 {
        if self.severity > 0 {
            self.severity
        } else if !self.online() {
            0
        } else if self.value.active() {
            2
        } else {
            1
        }
    }
    fn set_alarm(&mut self, sev: u8, key: String, now: u64) -> Option<Notice> {
        if self.key == key {
            return None;
        }
        self.severity = sev;
        self.detail = explain(&key);
        self.key = key;
        self.acknowledged = false;
        self.next = if sev > 0 { Some(now + 300) } else { None };
        Some(if sev > 0 {
            Notice::Problem
        } else {
            Notice::Recovered
        })
    }
    pub fn ingest(&mut self, r: Reading, t: u64) -> Vec<Notice> {
        let old_active = self.value.active();
        let old_label = self.value.label();
        let was = self.online();
        let maintenance_changed = r.maintenance() != self.value.maintenance();
        self.reports += 1;
        self.value = r;
        self.last = Some(t);
        self.down = None;
        self.reason.clear();
        let (sev, k) = self.value.problem().unwrap_or_default();
        let mut out = vec![];
        if let Some(n) = self.set_alarm(sev, k, t) {
            out.push(n)
        }
        if maintenance_changed && !self.value.maintenance().is_empty() {
            out.push(Notice::Maintenance)
        }
        if old_active && self.value.state == "FINISH" && sev == 0 {
            out.push(Notice::Complete)
        } else if !was {
            out.push(Notice::Log("监控已连接"))
        } else if old_label != self.value.label() {
            out.push(Notice::Log(self.value.label()))
        }
        out
    }
    pub fn disconnect(&mut self, reason: String, t: u64) {
        self.reason = reason;
        self.down.get_or_insert(t);
    }
    pub fn tick(&mut self, t: u64, repeat: bool) -> Option<Notice> {
        if let Some(since) = self.down {
            if t >= since + 30
                && self.value.active()
                && self.key != "打印中断开连接，请检查网络和设备"
            {
                return self.set_alarm(3, "打印中断开连接，请检查网络和设备".into(), t);
            }
        }
        if !self.acknowledged && self.next.is_some_and(|at| at <= t) && repeat {
            self.next = Some(t + 300);
            return Some(Notice::Problem);
        }
        None
    }
    pub fn ack(&mut self) {
        self.next = None;
        self.acknowledged = true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn running() -> Reading {
        let mut r = Reading::default();
        assert!(r.update(br#"{"print":{"gcode_state":"RUNNING","mc_percent":42,"nozzle_temper":218.5,"subtask_name":"part.3mf"}}"#));
        r
    }
    #[test]
    fn service_is_not_failure() {
        let mut m = Monitor::default();
        let mut r = running();
        r.hms = vec!["0501040000030002".into(), "0501040000030004".into()];
        assert!(m.ingest(r.clone(), 1).contains(&Notice::Maintenance));
        assert_eq!(m.label(), "打印中");
        assert_eq!(m.severity, 0);
        assert!(m.ingest(r.clone(), 4).is_empty());
        assert!(m.tick(601, true).is_none());
        assert!(r.messages()[0].1.contains("丝杆"));
        assert!(r.messages()[1].1.contains("挤出机"));
        r.state = "PAUSE".into();
        r.live.stage = Some(35);
        assert!(m.ingest(r.clone(), 602).contains(&Notice::Problem));
        assert!(m.detail.contains("喷嘴堵塞"));
        r.state = "RUNNING".into();
        r.live.stage = Some(0);
        assert!(m.ingest(r.clone(), 603).contains(&Notice::Recovered));
        r.state = "FINISH".into();
        assert_eq!(m.ingest(r, 604), vec![Notice::Complete]);
    }
    #[test]
    fn combined_and_other_codes() {
        let mut r = running();
        r.update(br#"{"print":{"err2":{"err_code":"117473297"},"hms":[{"attr":1,"code":131073},{"attr":2,"code":262145}]}}"#);
        let s = explain(&r.problem().unwrap().1);
        assert!(s.contains("耗材用尽") && s.contains("0000000100020001") && !s.contains("屏幕"));
        assert_eq!(r.messages().len(), 3);
        assert!(
            translate_history("设备告警  请查看打印机屏幕  ·  0501040000030002").contains("丝杆")
        );
    }
    #[test]
    fn header_order_is_stable() {
        let mut r = running();
        r.update(br#"{"print":{"hms":[{"attr":1,"code":131073},{"attr":2,"code":131073}]}}"#);
        let before = r.problem();
        r.update(br#"{"print":{"hms":[{"attr":2,"code":131073},{"attr":1,"code":131073}]}}"#);
        assert_eq!(r.problem(), before)
    }
    #[test]
    fn pause_reason_is_specific() {
        let mut r = running();
        r.update(br#"{"print":{"gcode_state":"PAUSE","print_error":117473297}}"#);
        assert_eq!(r.messages().len(), 1);
        assert!(r.messages()[0].1.contains("耗材用尽"));
        r.update(br#"{"print":{"gcode_state":"FAILED","print_error":0}}"#);
        assert!(r.messages()[0].1.contains("未上报具体原因"));
    }
    #[test]
    fn updates() {
        let mut r = running();
        r.update(br#"{"print":{"mc_remaining_time":25,"print_error":117473297}}"#);
        assert_eq!(r.percent, Some(42));
        assert_eq!(r.nozzle, Some(219));
        assert_eq!(r.minutes, Some(25));
        assert_eq!(r.problem().unwrap().0, 4);
        r.update(br#"{"print":{"gcode_state":"FAILED","print_error":50348044}}"#);
        assert!(r.cancelled());
        assert_eq!(r.problem(), None);
    }
    #[test]
    fn events() {
        let mut m = Monitor::default();
        let mut r = running();
        m.ingest(r.clone(), 0);
        r.state = "PAUSE".into();
        assert_eq!(m.ingest(r.clone(), 1)[0], Notice::Problem);
        assert!(m.ingest(r.clone(), 2).is_empty());
        assert_eq!(m.tick(300, true), None);
        assert_eq!(m.tick(301, true), Some(Notice::Problem));
        m.ack();
        assert_eq!(m.tick(700, true), None);
        assert_eq!(m.ingest(running(), 701)[0], Notice::Recovered);
        r.state = "FINISH".into();
        assert_eq!(m.ingest(r.clone(), 702), vec![Notice::Complete]);
        assert!(m.ingest(r, 703).is_empty());
    }
    #[test]
    fn delay() {
        let mut m = Monitor::default();
        m.ingest(running(), 1);
        m.disconnect("离线".into(), 2);
        m.disconnect("重试".into(), 25);
        assert_eq!(m.tick(31, true), None);
        assert_eq!(m.tick(32, true), Some(Notice::Problem));
        assert_eq!(m.tick(40, true), None);
        assert_eq!(m.ingest(running(), 50)[0], Notice::Recovered);
    }
    #[test]
    fn health() {
        let mut r = running();
        r.update(br#"{"print":{"hms":[{"attr":1,"code":262145}]}}"#);
        assert!(r.problem().is_none());
        r.update(br#"{"print":{"hms":[{"attr":1,"code":131073}]}}"#);
        assert_eq!(r.problem(), Some((4, "0000000100020001".into())));
        r.update(br#"{"print":{"hms":[]}}"#);
        assert_eq!(r.problem(), None);
    }
}

#[test]
#[ignore = "checks this PC's Bambu Studio H2D Pro dictionary"]
fn installed_catalog() {
    let catalog = messages();
    println!("{} H2D Pro message translations", catalog.len());
    assert!(
        catalog
            .get("0501040000030002")
            .is_some_and(|v| v.contains("丝杆"))
    );
    assert!(
        catalog
            .get("0501040000030004")
            .is_some_and(|v| v.contains("挤出机"))
    );
}
