use super::*;

pub const SMALL_W: i32 = 312;
pub const SMALL_H: i32 = 94;
#[derive(Default)]
pub struct Card {
    pub target: Option<usize>,
    pub title: String,
    pub message: String,
    pub line: String,
    pub tone: u8,
    pub test: bool,
    pub painted: bool,
    pub started: u64,
    pub before: usize,
}
#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBeep(kind: u32) -> i32;
}
pub fn compact(m: &Monitor) -> String {
    if !m.online() {
        return "打印状态已中断，请检查网络连接".into();
    }
    let r = &m.value;
    if matches!(r.state.as_str(), "PAUSE" | "PAUSED")
        && r.live.stage.is_some_and(telemetry::pause_stage)
    {
        return r.phase();
    }
    m.detail
        .split(" / ")
        .find(|part| !matches!(*part, "打印失败" | "打印已暂停"))
        .unwrap_or(&m.detail)
        .split("  ·  ")
        .next()
        .unwrap_or("设备异常")
        .to_string()
}
fn progress(m: &Monitor) -> String {
    let r = &m.value;
    let mut line = vec![];
    if r.active() || r.state == "FAILED" {
        if let Some(p) = r.percent {
            line.push(format!("{p}%"))
        }
        if r.live.total.unwrap_or_default() > 0 {
            line.push(r.live.layers())
        }
        if r.live.source.is_some_and(|n| n < 255) {
            line.push(r.live.tray())
        }
    }
    if line.is_empty() {
        line.push("点击查看详情".to_string())
    }
    line.join("  ·  ")
}
impl Card {
    pub fn from_monitor(m: &Monitor, target: Option<usize>, title: String, warning: bool) -> Self {
        let message = if warning {
            compact(m)
        } else {
            m.value.label().into()
        };
        Self {
            target,
            title,
            message,
            line: progress(m),
            tone: if warning { m.severity } else { 2 },
            test: target.is_none(),
            ..Self::default()
        }
    }
}
impl App {
    pub fn present(&mut self, mut card: Card) -> bool {
        if !self.cfg.popup || (self.visible() && self.page != Mini) {
            return self.balloon(
                &card.title,
                &format!("{}\n{}", card.message, card.line),
                card.tone >= 3,
            );
        }
        // A new fault can supersede a success. A recovery on another printer cannot cover a fault.
        if self.page == Mini
            && self.card.tone >= 3
            && card.tone < 3
            && self.card.target != card.target
        {
            return false;
        }
        if !card.test && card.tone >= 3 {
            let count = self
                .slots
                .iter()
                .filter(|s| s.monitor.severity >= 3)
                .count();
            if count > 1 {
                card.line = format!("共 {count} 台异常  ·  点击查看全部");
                card.target = None;
            }
        }
        card.started = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
        card.before = unsafe { GetForegroundWindow() } as usize;
        self.card = card;
        self.go(Mini);
        self.show(false);
        unsafe {
            SetTimer(self.hwnd, 2, 8000, None);
            if self.cfg.sound && self.muted <= now() {
                MessageBeep(if self.card.tone >= 3 {
                    MB_ICONEXCLAMATION
                } else {
                    MB_ICONINFORMATION
                });
            }
        }
        self.visible()
    }
    pub fn draw_card(&self, c: &mut Canvas) {
        let b = &self.card;
        let t = c.theme;
        let color = t.tone(b.tone);
        c.fill(0, 0, SMALL_W, SMALL_H, 0, t.bg);
        c.fill(0, 0, 4, SMALL_H, 0, color);
        c.fill(17, 16, 8, 8, 4, color);
        c.text(32, 6, 238, 27, &b.title, 13, true, color);
        c.text(17, 33, 280, 28, &b.message, 16, true, t.fg);
        c.text(17, 62, 280, 23, &b.line, 12, false, t.sub);
        c.hit(
            0,
            0,
            SMALL_W,
            SMALL_H,
            Go(b.target
                .map(Detail)
                .unwrap_or(if b.test { History } else { Home })),
        );
        c.icon(SMALL_W - 37, 4, '\u{e8bb}', Hide);
    }
    pub fn test_alert(&mut self) {
        // Exercise the production decoder, alarm state machine and UI without touching real slots.
        let mut m = Monitor::default();
        let mut r = status::Reading::default();
        let t = now();
        r.update(br#"{"print":{"gcode_state":"RUNNING","mc_percent":52,"layer_num":156,"total_layer_num":300}}"#);
        m.ingest(r.clone(), t);
        r.update(br#"{"print":{"gcode_state":"PAUSE","stg_cur":6,"print_error":117473297,"ams":{"tray_now":"1"}}}"#);
        if !m.ingest(r.clone(), t).contains(&Notice::Problem) {
            return;
        }
        let repeated = m.ingest(r.clone(), t).contains(&Notice::Problem);
        let card = Card::from_monitor(&m, None, "竹哨 · 模拟提醒（不影响打印）".into(), true);
        let text = format!("{} · {}", card.message, card.line);
        r.update(br#"{"print":{"gcode_state":"RUNNING","stg_cur":0,"print_error":0}}"#);
        let recovered = m.ingest(r, t + 1).contains(&Notice::Recovered);
        if self.page == Options && self.cfg.popup {
            self.hide()
        }
        if self.page == Mini && !self.card.test {
            return;
        }
        let accepted = self.present(card);
        let _ = store::log(&format!(
            "本机演练 · 模拟断料  提醒提交{}，去重{}，恢复识别{}  {}",
            pass(accepted),
            pass(!repeated),
            pass(recovered),
            text
        ));
    }
    pub fn audit(&mut self) {
        self.audit_until = 0;
        for (i, s) in self.slots.iter().enumerate() {
            let m = &s.monitor;
            let _ = store::log(&format!(
                "{} · 监控自检  累计 {} 条上报 · 最近 {} 秒前 · {} · {} 条保养 · {} · {}",
                self.cfg.devices[i].name,
                m.reports,
                m.last.map(|at| now().saturating_sub(at)).unwrap_or(999),
                m.value.context(),
                m.value.maintenance().len(),
                m.label(),
                m.value.live.left_right()
            ));
        }
    }
}
fn pass(ok: bool) -> &'static str {
    if ok { "通过" } else { "失败" }
}
