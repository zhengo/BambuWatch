use serde_json::Value;
use std::{collections::HashMap, fs, path::PathBuf, sync::OnceLock};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub state: String,
    pub subtask_name: String,
    pub gcode_file: String,
    pub percent: Option<u8>,
    pub minutes: Option<u32>,
    pub nozzle: Option<i32>,
    pub bed: Option<i32>,
    pub error: u32,
    pub hms: Vec<String>,
    pub awaiting_hms: bool,
    pub live: crate::telemetry::Live,
}
pub(crate) fn number(v: &Value) -> Option<u32> {
    v.as_u64()
        .and_then(|n| n.try_into().ok())
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}
impl Reading {
    // A reconnect can start with deltas. Carry only unresolved health and task
    // alarms for this printer, never the previous job's progress or sensors.
    pub fn pending_alarms(&self) -> Self {
        let mut next = Self {
            error: self.error,
            hms: self.hms.clone(),
            awaiting_hms: self.hms.iter().any(|s| !is_service(s) && !is_info(s)),
            ..Self::default()
        };
        next.live.codes = self.live.codes;
        if matches!(self.state.as_str(), "PAUSE" | "PAUSED" | "FAILED") {
            next.state.clone_from(&self.state);
            next.live.stage = self.live.stage;
        }
        next
    }

    // Human-readable titles and G-code filenames are independent aliases.
    // Compare only like fields; a missing alias cannot signal a new job.
    pub fn file(&self) -> &str {
        if self.subtask_name.is_empty() {
            &self.gcode_file
        } else {
            &self.subtask_name
        }
    }
    fn changed_job_name(&self, title: &str, file: &str) -> bool {
        if !self.subtask_name.is_empty() && !title.is_empty() {
            self.subtask_name != title
        } else {
            !self.gcode_file.is_empty() && !file.is_empty() && self.gcode_file != file
        }
    }
    fn update_job_names(&mut self, p: &Value) {
        let name = |key: &str| -> String {
            p[key]
                .as_str()
                .unwrap_or_default()
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .take(100)
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let title = name("subtask_name");
        let file = name("gcode_file");
        // When aliases arrive in separate packets for a real new task, do
        // not compare the second alias with a stale value from the old one.
        let changed = self.changed_job_name(&title, &file);
        if changed || !title.is_empty() {
            self.subtask_name = title;
        }
        if changed || !file.is_empty() {
            self.gcode_file = file;
        }
    }
    pub fn update(&mut self, data: &[u8]) -> bool {
        let Ok(root) = serde_json::from_slice::<Value>(data) else {
            return false;
        };
        let p = &root["print"];
        if !p.is_object() || p.get("command").is_some_and(|c| c != "push_status") {
            return false;
        }
        let had_health = self.has_health();
        if let Some(v) = p["gcode_state"].as_str().filter(|s| !s.is_empty()) {
            if !self.active() && matches!(v, "RUNNING" | "PREPARE") {
                // A new task must not erase device health and sensor deltas.
                self.subtask_name.clear();
                self.gcode_file.clear();
                self.percent = None;
                self.minutes = None;
                if matches!(
                    self.state.as_str(),
                    "IDLE" | "FINISH" | "FAILED" | "CANCELLED" | "CANCELED"
                ) || self.cancelled()
                {
                    // A known task boundary retires job codes, never device alarms.
                    self.error = 0;
                    self.live.codes[..3].fill(0);
                }
                self.live.stage = None;
                self.live.layer = None;
                self.live.total = None;
            }
            self.state = v.to_ascii_uppercase();
        }
        self.update_telemetry(p);
        self.update_job_names(p);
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
        if let Some(list) = p["hms"].as_array() {
            self.update_hms(list);
        }
        // Deliver the final clear even before the first gcode_state arrives.
        !self.state.is_empty() || had_health || self.has_health()
    }
    fn has_health(&self) -> bool {
        self.error != 0 || !self.hms.is_empty() || self.live.codes.iter().any(|&n| n != 0)
    }
    fn update_telemetry(&mut self, p: &Value) {
        let old = [self.error, self.live.codes[0], self.live.codes[1]];
        self.live.update(p);
        if let Some(v) = word(&p["print_error"]).filter(|&n| n != u32::MAX) {
            self.error = v;
        }
        // Only an explicit nonzero -> zero transition can retire a cached
        // duplicate of that exact print code. A fresh report always wins.
        let new = [self.error, self.live.codes[0], self.live.codes[1]];
        let fields = ["print_error", "err2", "mc_print_error_code"];
        let mut merged = new;
        for (i, code) in old.iter().enumerate() {
            if *code != 0
                && p.get(fields[i]).is_none()
                && old
                    .iter()
                    .zip(new)
                    .any(|(prev, now)| prev == code && now == 0)
            {
                merged[i] = 0;
            }
        }
        [self.error, self.live.codes[0], self.live.codes[1]] = merged;
    }
    fn update_hms(&mut self, list: &[Value]) {
        // Only a complete list (including []) supersedes the last snapshot.
        // Keep valid new warnings even if another entry was malformed.
        let mut next = Vec::new();
        let mut complete = list.len() <= 128;
        for item in list.iter().take(128) {
            match (word(&item["attr"]), word(&item["code"])) {
                (Some(_), Some(0)) => {}
                (Some(a), Some(c)) => next.push(format!("{a:08X}{c:08X}")),
                _ => complete = false,
            }
        }
        if complete {
            self.awaiting_hms = false;
        } else {
            next.append(&mut self.hms);
        }
        next.sort_unstable_by(|a, b| a[8..12].cmp(&b[8..12]).then(a.cmp(b)));
        next.dedup();
        next.truncate(128);
        self.hms = next;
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
    fn problems(&self) -> Vec<(u8, String)> {
        let mut codes: Vec<_> = self.errors().into_iter().map(|s| (4, s)).collect();
        for k in self.hms.iter().filter(|s| !is_service(s) && !is_info(s)) {
            let level = if k.get(8..12).is_some_and(|x| x <= "0002") {
                4
            } else {
                3
            };
            codes.push((level, k.clone()));
        }
        // State and hardware codes can clear independently.
        if self.state == "FAILED" && !self.cancelled() {
            codes.push((4, "FAILED".into()));
        } else if matches!(self.state.as_str(), "PAUSE" | "PAUSED") {
            let reason = self
                .live
                .stage
                .filter(|&n| crate::telemetry::pause_stage(n))
                .map(|n| format!("PAUSE{n}"))
                .unwrap_or_else(|| "PAUSE".into());
            codes.push((3, reason));
        }
        codes
    }
    #[cfg(test)]
    pub fn problem(&self) -> Option<(u8, String)> {
        let problems = self.problems();
        let level = problems.iter().map(|p| p.0).max()?;
        Some((
            level,
            problems
                .into_iter()
                .map(|p| p.1)
                .collect::<Vec<_>>()
                .join(" "),
        ))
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
    pub fn messages(&self) -> Vec<(String, String, Option<String>)> {
        let mut rows = vec![];
        for (_, code) in self.problems() {
            let (head, desc) = if code.starts_with("PAUSE") || code == "FAILED" {
                ("任务状态".to_owned(), explain(&code))
            } else {
                (
                    format!(
                        "{}  ·  {code}",
                        if code.len() == 16 { "HMS" } else { "错误码" }
                    ),
                    translation(&code),
                )
            };
            rows.push((head, desc, Some(code)));
        }
        for k in self.hms.iter().filter(|k| is_service(k) || is_info(k)) {
            rows.push((
                format!("{}  ·  {k}", if is_service(k) { "保养" } else { "提示" }),
                translation(k),
                None,
            ))
        }
        if self.cancelled() {
            rows.push(("任务".into(), "本次打印已取消".into(), None))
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
const LINK: &str = "打印中断开连接，请检查网络和设备";

#[derive(Debug)]
pub struct Alarm {
    // Unique within a monitor, including a recurrence of exactly the same code.
    pub id: u64,
    pub code: String,
    severity: u8,
    next: Option<u64>,
    pub handled: bool,
}
impl Alarm {
    pub fn connection(&self) -> bool {
        self.code == LINK
    }
    pub fn read(&self) -> bool {
        self.next.is_none()
    }
    fn new(id: u64, code: String, severity: u8, now: u64) -> Self {
        Self {
            id,
            code,
            severity,
            next: Some(now + 300),
            handled: false,
        }
    }
}

#[derive(Default)]
pub struct Monitor {
    pub value: Reading,
    pub last: Option<u64>,
    pub down: Option<u64>,
    pub reason: String,
    pub severity: u8,
    pub detail: String,
    pub reports: u64,
    pub alarms: Vec<Alarm>,
    serial: u64,
    focus: Option<u64>,
    repeat_after: u64,
    recheck: bool,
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
    pub fn current(&self) -> Option<&Alarm> {
        self.alarms.iter().find(|a| Some(a.id) == self.focus)
    }
    pub fn quiet(&self) -> bool {
        self.severity == 0 && !self.alarms.is_empty()
    }
    fn select(&mut self, preferred: Option<u64>) {
        self.severity = self
            .alarms
            .iter()
            .filter(|a| !a.handled)
            .map(|a| a.severity)
            .max()
            .unwrap_or(0);
        let primary = self
            .alarms
            .iter()
            .filter(|a| !a.handled)
            .max_by_key(|a| {
                (
                    Some(a.id) == preferred,
                    !a.read(),
                    a.severity,
                    a.code.len() >= 8,
                    std::cmp::Reverse(a.id),
                )
            })
            .or(self.alarms.first());
        self.focus = primary.map(|a| a.id);
        self.detail = primary.map(|a| explain(&a.code)).unwrap_or_default();
    }
    pub fn read(&mut self, id: u64) {
        if let Some(a) = self.alarms.iter_mut().find(|a| a.id == id) {
            a.next = None;
        }
    }
    pub fn snooze(&mut self, id: u64, now: u64) -> bool {
        let Some(a) = self.alarms.iter_mut().find(|a| a.id == id && !a.handled) else {
            return false;
        };
        a.next = Some(now + 300);
        true
    }
    pub fn handle(&mut self, id: u64) -> bool {
        if !self.online() {
            return false;
        }
        let Some(a) = self
            .alarms
            .iter_mut()
            .find(|a| a.id == id && a.read() && !a.handled)
        else {
            return false;
        };
        a.handled = true;
        self.select(None);
        true
    }
    pub fn ingest(&mut self, r: Reading, t: u64) -> Vec<Notice> {
        let old_active = self.value.active();
        let old_label = self.value.label();
        let was = self.online();
        let job_changed = self.value.changed_job_name(&r.subtask_name, &r.gcode_file)
            || (matches!(
                self.value.state.as_str(),
                "FINISH" | "IDLE" | "FAILED" | "CANCELLED" | "CANCELED"
            ) && matches!(r.state.as_str(), "PREPARE" | "RUNNING"));
        let maintenance_changed = r.maintenance() != self.value.maintenance();
        self.reports += 1;
        self.value = r;
        self.last = Some(t);
        self.down = None;
        self.reason.clear();
        // Reconcile exact codes, not one composite string per printer. A partial
        // clear must not reset the read state of siblings or signal recovery.
        let mut old = std::mem::take(&mut self.alarms);
        let had_alarm = !old.is_empty();
        let serial = self.serial;
        for (severity, code) in self.value.problems() {
            let alarm = if !job_changed && let Some(i) = old.iter().position(|a| a.code == code) {
                old.swap_remove(i)
            } else {
                self.serial += 1;
                Alarm::new(self.serial, code, severity, t)
            };
            self.alarms.push(alarm);
        }
        let added = self.serial != serial;
        let recheck = std::mem::take(&mut self.recheck);
        let mut out = vec![];
        if added || !old.is_empty() || recheck {
            let preferred = self
                .alarms
                .iter()
                .filter(|a| a.id > serial)
                .max_by_key(|a| (a.severity, a.code.len() >= 8, std::cmp::Reverse(a.id)))
                .map(|a| a.id);
            self.select(preferred);
            if added || (recheck && self.alarms.iter().any(|a| !a.read())) {
                out.push(Notice::Problem);
            } else if had_alarm && self.alarms.is_empty() {
                out.push(Notice::Recovered);
            }
        }
        if maintenance_changed && !self.value.maintenance().is_empty() {
            out.push(Notice::Maintenance)
        }
        if old_active && self.value.state == "FINISH" && self.alarms.is_empty() {
            out.push(Notice::Complete)
        } else if !was {
            out.push(Notice::Log("监控已连接"))
        } else if old_label != self.value.label() {
            out.push(Notice::Log(self.value.label()))
        }
        out
    }
    pub fn disconnect(&mut self, reason: String, t: u64) {
        if self.down.is_none() {
            // Invalidate outstanding UI actions even on an automatic reconnect.
            for a in &mut self.alarms {
                self.serial += 1;
                a.id = self.serial;
                if a.handled {
                    self.recheck = true;
                    a.handled = false;
                    a.next = Some(t + 300);
                }
            }
            self.select(None);
        }
        self.reason = reason;
        self.down.get_or_insert(t);
    }
    pub fn tick(&mut self, t: u64, repeat: bool) -> Option<Notice> {
        if let Some(since) = self.down {
            if t >= since + 30 && self.value.active() && !self.alarms.iter().any(|a| a.code == LINK)
            {
                self.serial += 1;
                self.alarms
                    .insert(0, Alarm::new(self.serial, LINK.into(), 3, t));
                self.select(Some(self.serial));
                return Some(Notice::Problem);
            }
        }
        // One repeat per printer per interval. Keep unseen siblings due.
        // Oldest deadline wins. Break ties after the current occurrence.
        if repeat && t >= self.repeat_after {
            let cursor = self.focus.unwrap_or_default();
            let due = self
                .alarms
                .iter_mut()
                .filter(|a| {
                    a.next.is_some_and(|at| at <= t) && (self.down.is_none() || a.connection())
                })
                .min_by_key(|a| (a.next, a.id <= cursor, a.id));
            if let Some(a) = due {
                let id = a.id;
                a.next = Some(t + 300);
                self.repeat_after = t + 300;
                self.select(Some(id));
                return Some(Notice::Problem);
            }
        }
        None
    }
    #[cfg(test)]
    pub fn ack(&mut self) {
        self.read(self.focus.unwrap());
    }
    #[cfg(test)]
    pub fn acknowledged(&self) -> bool {
        self.current().is_some_and(Alarm::read)
    }
    #[cfg(test)]
    pub fn handle_current(&mut self) -> bool {
        self.handle(self.focus.unwrap())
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
    fn resume_clears_duplicate_print_alarm() {
        let mut r = running();
        let mut m = Monitor::default();
        assert!(r.update(br#"{"print":{"gcode_state":"PAUSE","print_error":117473297,"err2":{"err_code":"117473297"}}}"#));
        assert!(m.ingest(r.clone(), 1).contains(&Notice::Problem));
        m.ack();
        assert_eq!(m.rank(), 4);
        assert!(r.update(br#"{"print":{"gcode_state":"RUNNING","print_error":0}}"#));
        let events = m.ingest(r, 2);
        assert_eq!((m.label(), m.rank()), ("打印中", 2));
        assert!(events.contains(&Notice::Recovered));
    }
    const AMS: &[u8] = br#"{"print":{"hms":[{"attr":117448704,"code":131109}]}}"#;
    const AMS_RESISTANCE: &str = "0700200000020025";
    const CLEAR: &[u8] = br#"{"print":{"hms":[]}}"#;

    fn handled_ams() -> (Reading, Monitor) {
        let mut r = running();
        let mut m = Monitor::default();
        r.update(AMS);
        m.ingest(r.clone(), 1);
        assert!(!m.handle_current());
        m.ack();
        assert_eq!(m.rank(), 4);
        assert!(m.handle_current());
        assert_eq!((m.label(), m.rank()), ("打印中", 2));
        assert_eq!(m.value.problem().unwrap().1, AMS_RESISTANCE);
        (r, m)
    }

    #[test]
    fn feed_resistance_exact_slot_rearm() {
        for family in [0x07, 0x18] {
            for unit in 0..8 {
                for slot in 0x20..=0x23 {
                    let mut r = running();
                    r.hms = vec![format!("{family:02X}{unit:02X}{slot:02X}0000020025")];
                    let mut m = Monitor::default();
                    m.ingest(r.clone(), 1);
                    m.ack();
                    assert!(m.handle_current());
                    assert!(m.ingest(r, 2).is_empty());
                    assert!(m.quiet());
                }
            }
        }
        let (mut r, mut m) = handled_ams();
        r.update(br#"{"print":{"hms":[{"attr":"0x18072300","code":131109}]}}"#);
        assert_eq!(m.ingest(r.clone(), 2), [Notice::Problem]);
        assert_eq!(m.value.problem().unwrap().1, "1807230000020025");
        m.ack();
        assert!(m.handle_current());
        r.update(br#"{"print":{"hms":[{"attr":"0x18072300","code":131110}]}}"#);
        assert_eq!(m.ingest(r, 3), [Notice::Problem]);
        assert!(!m.handle_current());
        m.ack();
        assert!(m.handle_current());
    }

    #[test]
    fn local_handling_after_recheck_waits_for_device_confirmation() {
        let mut r = running();
        let mut m = Monitor::default();
        r.update(br#"{"print":{"hms":[{"attr":117448704,"code":131109},{"attr":"0x05010400","code":"0x00030002"},{"attr":"0x05010400","code":"0x00030004"}]}}"#);
        m.ingest(r.clone(), 1);
        m.ack();
        m.disconnect("offline".into(), 2);
        assert!(!m.handle_current());
        let mut r = r.pending_alarms();
        r.update(br#"{"print":{"gcode_state":"RUNNING","mc_percent":45}}"#);
        assert!(!m.ingest(r.clone(), 3).contains(&Notice::Recovered));
        assert!(r.awaiting_hms);
        assert_eq!(m.rank(), 4);
        assert!(m.handle_current());
        for delta in [
            r#"{"print":{"mc_percent":46}}"#,
            r#"{"print":{"print_error":0}}"#,
            r#"{"print":{"hms":null}}"#,
            r#"{"print":{"hms":[{}]}}"#,
        ] {
            r.update(delta.as_bytes());
            assert!(m.ingest(r.clone(), 4).is_empty());
            assert_eq!(m.rank(), 2);
            assert!(m.quiet() && !m.handle_current());
            assert_eq!(m.value.messages().len(), 3);
        }
        assert_eq!(m.tick(3600, true), None);
        r.update(br#"{"print":{"hms":[{"attr":"0x05010400","code":"0x00030002"}]}}"#);
        assert!(m.ingest(r.clone(), 3601).contains(&Notice::Recovered));
        assert!(!m.quiet());
        assert_eq!(m.value.messages().len(), 1);
        assert!(m.ingest(r.clone(), 3602).is_empty());
        r.update(AMS);
        assert_eq!(m.ingest(r, 3603), [Notice::Problem]);
        assert_eq!(m.rank(), 4);
    }

    #[test]
    fn f001_review_alias_delta_keeps_read_and_handled_state() {
        for handled in [true, false] {
            let mut r = Reading::default();
            let mut m = Monitor::default();
            r.update(br#"{"print":{"gcode_state":"RUNNING","subtask_name":"A","gcode_file":"A.gcode","print_error":17}}"#);
            m.ingest(r.clone(), 1);
            m.ack();
            if handled {
                assert!(m.handle_current());
            }
            let id = m.current().unwrap().id;
            for delta in [
                r#"{"print":{"gcode_file":"A.gcode"}}"#,
                r#"{"print":{"mc_percent":30}}"#,
                r#"{"print":{"subtask_name":"A"}}"#,
                r#"{"print":{"gcode_file":null,"subtask_name":""}}"#,
                r#"{"print":{"gcode_file":"dir/A.gcode","print_error":17}}"#,
            ] {
                r.update(delta.as_bytes());
                let events = m.ingest(r.clone(), 2);
                assert!(
                    !events.contains(&Notice::Problem),
                    "unexpected rearm on {delta}"
                );
                assert_eq!(m.current().unwrap().id, id);
                assert!(m.acknowledged());
                assert_eq!(m.quiet(), handled);
                assert_eq!(m.tick(301, true), None);
            }
            r.update(br#"{"print":{"subtask_name":"B"}}"#);
            assert!(m.ingest(r.clone(), 302).contains(&Notice::Problem));
            assert!(!m.acknowledged() && !m.quiet());
            assert_ne!(m.current().unwrap().id, id);
            r.update(br#"{"print":{"gcode_file":"B.gcode"}}"#);
            assert!(m.ingest(r, 303).is_empty());
        }
    }

    #[test]
    fn f001_review_partial_names_and_real_job_boundaries() {
        let mut m = Monitor::default();
        let mut r = Reading::default();
        r.update(
            br#"{"print":{"gcode_state":"RUNNING","gcode_file":"/a/A.gcode","print_error":17}}"#,
        );
        m.ingest(r.clone(), 1);
        m.ack();
        assert!(m.handle_current());
        for delta in [
            r#"{"print":{"subtask_name":"A"}}"#,
            r#"{"print":{"gcode_file":"A.gcode"}}"#,
            r#"{"print":{"subtask_name":"A","gcode_file":"other/path/A.gcode"}}"#,
        ] {
            r.update(delta.as_bytes());
            assert!(m.ingest(r.clone(), 2).is_empty());
            assert_eq!(m.value.file(), "A");
            assert!(m.quiet());
        }
        r.update(br#"{"print":{"gcode_file":"B.gcode"}}"#);
        assert!(m.ingest(r.clone(), 3).contains(&Notice::Problem));
        assert_eq!(m.value.file(), "B.gcode");
        m.ack();
        r.update(br#"{"print":{"subtask_name":"B"}}"#);
        assert!(m.ingest(r.clone(), 4).is_empty() && m.acknowledged());
        r.update(br#"{"print":{"gcode_state":"FINISH"}}"#);
        m.ingest(r.clone(), 5);
        r.update(br#"{"print":{"gcode_state":"RUNNING","subtask_name":"B","print_error":17}}"#);
        assert!(m.ingest(r, 6).contains(&Notice::Problem));
        assert!(!m.acknowledged());
    }

    #[test]
    fn f001_review_three_overdue_rotate_and_keep_unseen_deadlines() {
        let mut m = Monitor::default();
        let mut r = running();
        r.update(br#"{"print":{"print_error":17,"err2":{"err_code":18},"hms":[{"attr":1,"code":196613}]}}"#);
        m.ingest(r, 1);
        assert_eq!(m.alarms.len(), 3);
        let ids: Vec<_> = m.alarms.iter().map(|a| a.id).collect();
        for n in 1..=6 {
            let at = 1 + 300 * n;
            assert_eq!(m.tick(at, true), Some(Notice::Problem));
            assert_eq!(m.current().unwrap().id, ids[n as usize % 3]);
            if n == 1 {
                assert_eq!(m.alarms[0].next, Some(301));
                assert_eq!(m.alarms[2].next, Some(301));
            }
            assert_eq!(m.tick(at + 3, true), None);
        }
    }

    #[test]
    fn f001_review_simultaneous_alarms_rotate_once_per_interval() {
        let mut r = Reading::default();
        let mut m = Monitor::default();
        r.update(br#"{"print":{"print_error":17,"hms":[{"attr":1,"code":196613}]}}"#);
        m.ingest(r.clone(), 1);
        let mut seen = vec![m.current().unwrap().code.clone()];
        for t in [301, 601, 901] {
            assert_eq!(m.tick(t, true), Some(Notice::Problem));
            seen.push(m.current().unwrap().code.clone());
            assert_eq!(m.tick(t + 3, true), None);
            assert_eq!(m.tick(t + 299, true), None);
            assert!(m.ingest(r.clone(), t + 299).is_empty());
        }
        assert_eq!(
            seen,
            [
                "00000011",
                "0000000100030005",
                "00000011",
                "0000000100030005"
            ]
        );
        m.ack();
        assert!(m.handle_current());
        assert_eq!(m.tick(1201, true), Some(Notice::Problem));
        assert_eq!(m.current().unwrap().code, "00000011");
        m.ack();
        assert_eq!(m.tick(1501, true), None);
    }

    #[test]
    fn f001_independent_alarms_keep_their_own_timers_and_history() {
        let mut m = Monitor::default();
        let mut r = running();
        r.update(br#"{"print":{"print_error":17,"hms":[{"attr":1,"code":196613}]}}"#);
        m.ingest(r.clone(), 1);
        let (one, two) = (m.alarms[0].id, m.alarms[1].id);
        assert!(!m.handle(one));
        m.read(one);
        assert!(m.handle(one));
        assert_eq!(m.rank(), 3);
        assert_eq!(m.current().unwrap().id, two);
        assert_eq!(m.tick(301, true), Some(Notice::Problem));
        m.read(two);
        assert_eq!(m.tick(601, true), None);
        assert!(m.snooze(two, 602));
        assert_eq!(m.tick(901, true), None);
        assert_eq!(m.tick(902, true), Some(Notice::Problem));
        m.read(two);
        assert!(m.handle(two));
        assert_eq!(m.rank(), 2);
        assert_eq!(m.value.messages().len(), 2);
        for (t, json) in [
            (903, r#"{"print":{"mc_percent":50}}"#),
            (
                904,
                r#"{"print":{"print_error":17,"hms":[{"attr":1,"code":196613}]}}"#,
            ),
            (905, r#"{"print":{"hms":null}}"#),
            (906, r#"{"print":{"hms":[]}}"#),
        ] {
            r.update(json.as_bytes());
            assert!(m.ingest(r.clone(), t).is_empty());
            assert!(m.quiet());
        }
        r.update(br#"{"print":{"hms":[{"attr":1,"code":196613}]}}"#);
        assert_eq!(m.ingest(r.clone(), 907), [Notice::Problem]);
        assert_ne!(m.current().unwrap().id, two);
        m.read(two);
        assert!(!m.acknowledged() && !m.handle(two));
        assert_eq!(m.rank(), 3);
        r.update(br#"{"print":{"print_error":0}}"#);
        assert!(m.ingest(r.clone(), 908).is_empty());
        assert_eq!(m.tick(1207, true), Some(Notice::Problem));
        r.update(CLEAR);
        assert_eq!(m.ingest(r, 1208), [Notice::Recovered]);
    }
    #[test]
    fn f001_paused_failed_and_disconnect_do_not_claim_recovery() {
        let mut m = Monitor::default();
        let mut r = running();
        r.update(br#"{"print":{"gcode_state":"PAUSE"}}"#);
        m.ingest(r.clone(), 1);
        m.ack();
        assert!(m.handle_current() && m.quiet());
        assert_eq!(m.label(), "已暂停");
        assert!(m.ingest(r.clone(), 2).is_empty());
        let old = m.current().unwrap().id;
        m.disconnect("offline".into(), 3);
        assert!(!m.handle(old));
        assert_eq!(m.tick(33, true), Some(Notice::Problem));
        m.ack();
        assert!(!m.handle_current());
        assert_eq!(m.label(), "失去连接");
        assert_eq!(m.tick(333, true), None);
        assert!(m.ingest(r.clone(), 334).contains(&Notice::Problem));
        assert!(!m.acknowledged() && !m.handle(old));
        r.update(br#"{"print":{"gcode_state":"FAILED"}}"#);
        assert!(m.ingest(r, 335).contains(&Notice::Problem));
        m.ack();
        assert!(m.handle_current());
        assert_eq!(m.label(), "打印失败");
        assert_eq!(m.rank(), 1);
    }
    #[test]
    fn continuous_reports_do_not_rearm_but_new_faults_do() {
        let (mut r, mut m) = handled_ams();
        for delta in [
            AMS,
            br#"{"print":{"hms":[{"attr":117448704,"code":131109},{}]}}"#,
        ] {
            r.update(delta);
            assert!(m.ingest(r.clone(), 2).is_empty());
            assert!(m.quiet());
        }
        for delta in [
            br#"{"print":{"hms":[{"attr":117448704,"code":131109},{"attr":1,"code":131073}]}}"#
                .as_slice(),
            br#"{"print":{"hms":[{"attr":1,"code":131073}]}}"#,
            br#"{"print":{"print_error":117473297}}"#,
            br#"{"print":{"gcode_state":"PAUSE"}}"#,
            br#"{"print":{"gcode_state":"FAILED"}}"#,
            br#"{"print":{"subtask_name":"another.3mf"}}"#,
        ] {
            let (mut r, mut m) = handled_ams();
            assert!(r.update(delta));
            assert!(m.ingest(r, 2).contains(&Notice::Problem));
            assert!(m.rank() >= 3 && !m.quiet() && !m.acknowledged());
            assert_eq!(m.tick(302, true), Some(Notice::Problem));
        }
    }

    #[test]
    fn local_handling_ends_on_disconnect_even_without_a_new_hms() {
        for clear in [false, true] {
            let (r, mut m) = handled_ams();
            m.disconnect("offline".into(), 2);
            assert!(!m.quiet() && !m.handle_current());
            assert_eq!(m.rank(), 4);
            let mut next = r.pending_alarms();
            next.update(br#"{"print":{"gcode_state":"RUNNING"}}"#);
            if clear {
                next.update(CLEAR);
            }
            let events = m.ingest(next, 3);
            assert_eq!(events.contains(&Notice::Recovered), clear);
            assert_eq!(events.contains(&Notice::Problem), !clear);
            assert_eq!(m.rank(), if clear { 2 } else { 4 });
        }
    }

    #[test]
    fn new_job_retires_only_previous_job_codes() {
        let mut r = running();
        r.update(br#"{"print":{"gcode_state":"FAILED","print_error":17,"err2":{"err_code":18},"mc_print_error_code":19,"fail_reason":20,"ap_err":21}}"#);
        r.update(AMS);
        r.update(br#"{"print":{"gcode_state":"PREPARE"}}"#);
        assert_eq!(r.problem().unwrap().1, "00000015 0700200000020025");
        r.update(br#"{"print":{"gcode_state":"RUNNING","ap_err":0,"hms":[]}}"#);
        assert_eq!(r.problem(), None);
    }

    #[test]
    fn ams_clear_without_task_state_reaches_monitor() {
        let mut r = Reading::default();
        let mut m = Monitor::default();
        assert!(r.update(AMS));
        assert!(m.ingest(r.clone(), 1).contains(&Notice::Problem));
        assert_eq!(m.value.problem().unwrap().1, "0700200000020025");
        m.ack();
        assert!(r.update(CLEAR), "MQTT would drop the last HMS clear");
        assert_eq!(m.ingest(r, 2), [Notice::Recovered]);
        assert_eq!(m.rank(), 1);
    }

    #[test]
    fn acknowledged_ams_waits_for_valid_hms_then_rearms() {
        let mut r = running();
        let mut m = Monitor::default();
        assert!(r.update(br#"{"print":{"hms":[{"attr":117448704,"code":131109},{"attr":"0x05010400","code":"0x00030002"},{"attr":"0x05010400","code":"0x00030004"}]}}"#));
        assert!(m.ingest(r.clone(), 1).contains(&Notice::Problem));
        assert_eq!(m.value.messages().len(), 3);
        assert_eq!(m.value.problem().unwrap().1, "0700200000020025");
        m.ack();
        for delta in [
            r#"{"print":{"mc_percent":50,"print_error":0}}"#,
            r#"{"print":{"gcode_state":"RUNNING","err2":{"err_code":0}}}"#,
            r#"{"print":{"hms":null}}"#,
            r#"{"print":{"hms":[{}]}}"#,
            r#"{"print":{"hms":[{"attr":117448704,"code":131109}]}}"#,
        ] {
            assert!(r.update(delta.as_bytes()));
            assert!(m.ingest(r.clone(), 2).is_empty());
            assert_eq!((m.label(), m.rank()), ("设备告警", 4));
            assert!(m.acknowledged());
        }
        assert_eq!(m.tick(3600, true), None);
        assert!(r.update(br#"{"print":{"hms":[{"attr":"0x05010400","code":"0x00030002"}]}}"#));
        assert!(m.ingest(r.clone(), 3601).contains(&Notice::Recovered));
        assert_eq!((m.label(), m.rank()), ("打印中", 2));
        assert_eq!(r.maintenance().len(), 1);
        assert!(m.ingest(r.clone(), 3602).is_empty());
        assert!(r.update(AMS));
        assert_eq!(m.ingest(r.clone(), 3603), [Notice::Problem]);
        assert!(!m.acknowledged());
        assert!(r.update(CLEAR));
        assert_eq!(m.ingest(r, 3604), [Notice::Recovered]);
    }

    #[test]
    fn standalone_error_deltas_are_delivered_in_both_directions() {
        let mut r = Reading::default();
        assert!(r.update(br#"{"print":{"err2":{"err_code":117473297}}}"#));
        assert_eq!(r.problem().unwrap().0, 4);
        assert!(r.update(br#"{"print":{"err2":{"err_code":0}}}"#));
        assert_eq!(r.problem(), None);
        assert!(r.update(br#"{"print":{"print_error":117473297}}"#));
        assert!(r.update(br#"{"print":{"print_error":"0"}}"#));
        assert_eq!(r.problem(), None);
    }

    #[test]
    fn clearing_one_source_does_not_silence_independent_alarms() {
        let mut r = running();
        r.update(AMS);
        r.update(br#"{"print":{"print_error":117473297,"err2":{"err_code":117473297},"mc_print_error_code":17,"ap_err":117473297}}"#);
        r.update(br#"{"print":{"err2":{"err_code":"0x0"}}}"#);
        assert_eq!(r.error, 0);
        assert_eq!(r.problem().unwrap().1, "00000011 07008011 0700200000020025");
        r.update(CLEAR);
        assert_eq!(r.problem().unwrap().1, "00000011 07008011");
        r.update(br#"{"print":{"ap_err":0,"mc_print_error_code":0}}"#);
        assert_eq!(r.problem(), None);
    }

    #[test]
    fn fresh_error_beats_clear_and_unrelated_zero() {
        let mut r = running();
        r.update(br#"{"print":{"print_error":117473297,"err2":{"err_code":117473297}}}"#);
        r.update(br#"{"print":{"print_error":0,"err2":{"err_code":117473297}}}"#);
        r.update(br#"{"print":{"print_error":0,"hms":[],"mc_percent":55}}"#);
        assert_eq!(r.problem().unwrap().1, "07008011");
        r.update(br#"{"print":{"err2":{"err_code":0},"gcode_state":"PAUSE"}}"#);
        assert_eq!(r.problem().unwrap().1, "PAUSE");
        r.update(br#"{"print":{"gcode_state":"RUNNING"}}"#);
        assert_eq!(r.problem(), None);
    }

    #[test]
    fn reconnect_keeps_alarms_until_each_source_updates() {
        let mut r = running();
        r.update(AMS);
        r.update(br#"{"print":{"print_error":117473297,"mc_print_error_code":117473297}}"#);
        let mut m = Monitor::default();
        m.ingest(r.clone(), 1);
        m.disconnect("offline".into(), 2);
        assert_eq!(m.tick(32, true), Some(Notice::Problem));
        assert_eq!(m.rank(), 4);
        let mut retry = m.value.pending_alarms();
        assert!(!retry.update(
            br#"{"print":{"command":"other","gcode_state":"RUNNING","hms":[],"print_error":0}}"#
        ));
        assert!(retry.update(br#"{"print":{"gcode_state":"RUNNING","hms":[{}]}}"#));
        assert!(retry.awaiting_hms);
        assert_eq!(retry.problem(), r.problem());
        assert!(!m.ingest(retry.clone(), 33).contains(&Notice::Recovered));
        retry.update(br#"{"print":{"mc_print_error_code":0}}"#);
        assert_eq!(retry.problem().unwrap().1, "0700200000020025");
        retry.update(AMS);
        assert!(!retry.awaiting_hms);
        assert_eq!(retry.problem().unwrap().0, 4);
        retry.update(CLEAR);
        assert_eq!(m.ingest(retry, 34), [Notice::Recovered]);
    }

    #[test]
    fn acknowledged_alarm_does_not_hide_another_hms() {
        let mut r = running();
        let mut m = Monitor::default();
        r.update(AMS);
        m.ingest(r.clone(), 1);
        m.ack();
        r.update(br#"{"print":{"hms":[{},{"attr":1,"code":131073}]}}"#);
        assert_eq!(m.ingest(r.clone(), 2), [Notice::Problem]);
        assert!(!m.acknowledged());
        assert_eq!(
            m.value.problem().unwrap().1,
            "0000000100020001 0700200000020025"
        );
        r.update(br#"{"print":{"hms":[{"attr":1,"code":131073}]}}"#);
        assert!(!m.ingest(r, 3).contains(&Notice::Recovered));
        assert_eq!(m.value.problem().unwrap().1, "0000000100020001");
        assert_eq!(m.rank(), 4);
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
        assert_eq!(r.messages().len(), 2);
        assert!(r.messages()[0].1.contains("耗材用尽"));
        assert!(r.messages()[1].1.contains("暂停"));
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
