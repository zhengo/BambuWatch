//! PD3 exports wait for desktop approval. For imports the user authorizes one foreground invitation.
use super::*;
use crate::transfer::pd2;
use crate::{
    Action::{Go, Pair},
    App, Canvas, Page,
    store::Device,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows_sys::Win32::{System::RemoteDesktop::*, UI::WindowsAndMessaging::*};
use zeroize::Zeroizing;

const LIMIT: usize = 16;
const PAGE: usize = 4;
pub(super) fn interfaces() -> Vec<Scope> {
    #[cfg(test)]
    {
        vec![DEMO]
    }
    #[cfg(not(test))]
    {
        crate::transfer::scope::list()
    }
}
struct Batch(Vec<(usize, Device)>);
impl Batch {
    fn selected(devices: &[Device], mask: &[bool], scope: Scope) -> Result<Self> {
        if devices.len() != mask.len()
            || !(1..=LIMIT).contains(&mask.iter().filter(|v| **v).count())
        {
            return Err(Error::Invalid);
        }
        let mut out: Vec<(usize, Device)> = Vec::new();
        for (i, d) in devices.iter().enumerate().filter(|(i, _)| mask[*i]) {
            if !scope.permits(d.ip) {
                return Err(Error::Network);
            }
            if !(10..=24).contains(&d.sn.len())
                || !d
                    .sn
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                || d.model.trim().is_empty()
                || d.model.len() > 32
                || d.model.chars().any(char::is_control)
                || d.protected.is_empty()
                || out.iter().any(|(_, v)| v.sn == d.sn || v.ip == d.ip)
            {
                return Err(Error::Credentials);
            }
            out.push((i + 1, d.clone()))
        }
        Ok(Self(out))
    }
    // The worker invokes this once, after the encrypted request and local approval.
    fn grant(self) -> Result<Grant> {
        let mut devices = Vec::with_capacity(self.0.len());
        for (ordinal, d) in self.0 {
            let mut secret = Zeroizing::new(
                crate::store::crypt(&d.protected, false).map_err(|_| Error::Credentials)?,
            );
            if secret.len() != 8 || !secret.iter().all(u8::is_ascii_alphanumeric) {
                return Err(Error::Credentials);
            }
            let code =
                String::from_utf8(std::mem::take(&mut *secret)).map_err(|_| Error::Credentials)?;
            devices.push(Record {
                code,
                ip: d.ip,
                model: d.model,
                name: format!("{ordinal:02} 号机"),
                sn: d.sn,
            });
        }
        Ok(Grant { devices })
    }
}
impl Job {
    fn start_live(scope: Scope, batch: Batch) -> Result<Self> {
        let gate = Arc::new(Gate::new(scope));
        #[cfg(not(test))]
        let endpoint = lan::Listener::new(scope)?;
        #[cfg(not(test))]
        let port = endpoint.port()?;
        #[cfg(test)]
        let port = 51582;
        let session = Session::live(scope, port)?;
        let encoded = session.offer.encode()?;
        let qr = qrcodegen::QrCode::encode_binary(encoded.as_bytes(), qrcodegen::QrCodeEcc::Medium)
            .map_err(|_| Error::Invalid)?;
        let (tx, updates) = mpsc::channel();
        let (commands, rx) = mpsc::channel();
        let g = gate.clone();
        record_diag(Diag::Invitation);
        let count = batch.0.len();
        thread::Builder::new().spawn(move || {
            #[cfg(not(test))]
            let result = endpoint.accept(g.clone()).and_then(|socket| {
                let check = socket.check_peer()?;
                serve_with(socket, session, count, &g, &tx, &rx, check, move || {
                    batch.grant()
                })
            });
            #[cfg(test)]
            let result = {
                let (host, mobile) = demo::pipe(g.clone());
                let der = session.der.clone();
                let phone = thread::spawn(move || tests::phone(mobile, &encoded, der));
                let r = serve_with(
                    host,
                    session,
                    count,
                    &g,
                    &tx,
                    &rx,
                    || Ok(()),
                    move || batch.grant(),
                );
                let got = phone.join();
                if r.is_ok() && !matches!(got,Ok(Ok(ref receipt)) if Some(receipt)==r.as_ref().ok())
                {
                    Err(Error::Invalid)
                } else {
                    r
                }
            };
            finish(result, &g, &tx)
        })?;
        Ok(Job {
            gate,
            updates,
            commands,
            qr: Some(qr),
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairAction {
    Select(usize),
    All,
    PageBy(i32),
    Mode,
    Build,
    Offline,
    CreateCard,
    Reveal,
    NextBatch,
    ClearCard,
    Reselect,
    Allow,
    Reject,
    Restart,
}
use PairAction::*;
#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Step {
    #[default]
    Select,
    Invitation,
    OfflineReview,
    OfflineCard,
    Confirm,
    Sending,
    Done,
    Failed,
}
#[derive(Default)]
pub struct Panel {
    step: Step,
    receiving: bool,
    incoming: usize,
    rendered_second: u64,
    original: Vec<Device>,
    selected: Vec<bool>,
    first: usize,
    scope: Option<Scope>,
    job: Option<Job>,
    card: Option<pd2::Card>,
    batch: usize,
    identity: String,
    result: Option<Receipt>,
    message: String,
    pub(crate) pressed: Option<PairAction>,
    // Successive screens can have controls at the same position.
    transition_until: Option<Instant>,
}
impl Panel {
    fn count(&self) -> usize {
        self.selected.iter().filter(|b| **b).count()
    }
    fn batches(&self) -> usize {
        self.count().div_ceil(pd2::BATCH)
    }
    fn make_card(&mut self, batch: usize) -> Result<()> {
        self.card = None;
        let selected: Vec<_> = self
            .original
            .iter()
            .enumerate()
            .filter(|(i, _)| self.selected[*i])
            .skip(batch * pd2::BATCH)
            .take(pd2::BATCH)
            .collect();
        self.card = Some(pd2::Card::new(&selected).map_err(|_| Error::Credentials)?);
        self.batch = batch;
        self.step = Step::OfflineCard;
        record_diag(Diag::OfflineCode);
        Ok(())
    }
    fn remaining(&self) -> u64 {
        self.card
            .as_ref()
            .map(|card| card.until)
            .or_else(|| self.job.as_ref().map(|j| j.gate.end))
            .map(|t| {
                t.saturating_duration_since(Instant::now())
                    .as_millis()
                    .div_ceil(1000) as u64
            })
            .unwrap_or_default()
    }
    fn switch_mode(&mut self) {
        let nets = interfaces();
        self.scope = if let Some(i) = nets.iter().position(|s| Some(*s) == self.scope) {
            Some(nets[(i + 1) % nets.len()])
        } else {
            nets.into_iter()
                .max_by_key(|s| self.original.iter().filter(|d| s.permits(d.ip)).count())
        };
        if self.scope.is_none() {
            record_diag(Diag::NoInterface);
        }
    }
    fn start(&self) -> Result<Job> {
        let scope = self.scope.ok_or(Error::Network)?;
        if self.receiving {
            return Job::receive(scope);
        }
        let batch = Batch::selected(&self.original, &self.selected, scope)?;
        Job::start_live(scope, batch)
    }
    fn fail(&mut self, e: Error) {
        self.card = None;
        self.job = None;
        self.identity.clear();
        record_diag(match e {
            Error::Network => Diag::Network,
            Error::Credentials => Diag::DataError,
            Error::Tls => Diag::BadTls,
            Error::Expired if self.step == Step::OfflineCard => Diag::OfflineTimeout,
            Error::Expired => Diag::Expired,
            Error::Invalid => Diag::Invalid,
            Error::Conflict if self.receiving => Diag::IncomingConflict,
            Error::Save => Diag::SaveFailed,
            Error::Changed => Diag::Changed,
            Error::Conflict => Diag::Conflict,
            Error::Cancelled => Diag::Cancelled,
            Error::Disconnected => Diag::Lost,
            Error::Unknown => Diag::NoReceipt,
            Error::Privacy => Diag::Privacy,
        });
        self.step = Step::Failed;
        self.message = match e {
            Error::Save => "无法加密或保存设备，原配置未更改。",
            Error::Changed => "电脑上的设备或设置已变化，请重新发起接收。",
            Error::Conflict if self.receiving => "设备重复或地址冲突。本批未导入，请核对后重试。",
            Error::Expired if self.receiving => "接收邀请已过期，未导入设备。",
            Error::Disconnected if self.receiving => "手机连接已断开，未导入设备。",
            Error::Invalid if self.receiving => "手机资料或请求无效，请确认版本、网段及设备信息。",
            Error::Network => "请检查网卡，确保电脑、手机与所选打印机在同一个内网网段。",
            Error::Credentials => "所选设备资料无效或无法解密。请检查序列号、地址和访问码。",
            Error::Tls => "手机连接验证失败。请在两端重新发起。",
            Error::Expired => "邀请已过期，未发送设备资料。",
            Error::Invalid => "邀请或手机请求无效，已结束本次配对。",
            Error::Conflict => "手机已有相同地址的设备，本次未导入。",
            Error::Cancelled => "本次邀请已取消。",
            Error::Disconnected => "手机连接已断开，未发送设备资料。",
            Error::Unknown => "设备资料已发出，回执未确认。请在手机查看结果。",
            Error::Privacy => "无法启用配对窗口保护，请在电脑本机重试。",
        }
        .into()
    }
    fn progress(&mut self, cfg: &mut crate::Config) {
        let Some(j) = &mut self.job else { return };
        match j.updates.try_recv() {
            Ok(Update::Incoming(who, count)) if self.receiving && self.step == Step::Invitation => {
                j.qr = None;
                self.identity = who;
                self.incoming = count;
                self.pressed = None;
                // Only this foreground receive invitation may signal readiness.
                // The sender still has to confirm before sending a grant.
                if let Err(e) = j.gate.check() {
                    self.fail(e)
                } else if j.commands.send(Input::ReceiverReady).is_err() {
                    self.fail(Error::Disconnected)
                } else {
                    self.step = Step::Sending;
                    record_diag(Diag::WaitingGrant);
                }
            }
            Ok(Update::Prepared(batch, reply))
                if self.receiving && self.step == Step::Sending && self.result.is_none() =>
            {
                let result = receive::commit(cfg, &self.original, &j.gate, batch, self.incoming);
                if let Ok(r) = &result {
                    self.result = Some(r.clone());
                }
                let _ = reply.send(result);
                if self.result.is_some() {
                    record_diag(Diag::Imported)
                }
            }
            Ok(Update::Pending(who))
                if !self.receiving && matches!(self.step, Step::Invitation) =>
            {
                j.qr = None;
                self.identity = who;
                record_diag(Diag::Pending);
                self.step = Step::Confirm
            }
            Ok(Update::Finished(Ok(r))) if self.step == Step::Sending => {
                self.job = None;
                self.step = Step::Done;
                if !self.receiving {
                    record_diag(Diag::Done);
                }
                self.identity.clear();
                self.result = Some(r)
            }
            Ok(Update::Finished(Err(_))) | Err(mpsc::TryRecvError::Disconnected)
                if self.receiving && self.result.is_some() =>
            {
                self.job = None;
                self.step = Step::Done;
                self.identity.clear();
                record_diag(Diag::ReplyLost);
            }
            Ok(Update::Finished(Err(e))) => self.fail(e),
            Err(mpsc::TryRecvError::Empty) => {
                if self.result.is_none()
                    && let Err(e) = j.gate.check()
                {
                    let sent = j.gate.transferred.load(Ordering::Acquire);
                    self.fail(if sent { Error::Unknown } else { e });
                }
            }
            _ => self.fail(Error::Disconnected),
        }
    }
}
impl App {
    pub(crate) fn open_pair(&mut self) {
        self.transfer = Panel::default();
        self.transfer.receiving = self.page == Page::FromPhone;
        self.transfer.original = self.cfg.devices.clone();
        self.transfer.selected = vec![false; self.cfg.devices.len()];
        self.transfer.switch_mode();
        if self.hwnd.is_null() {
            return;
        }
        unsafe {
            let protected = SetWindowDisplayAffinity(self.hwnd, 0x11) != 0;
            let locked = WTSRegisterSessionNotification(self.hwnd, NOTIFY_FOR_THIS_SESSION) != 0;
            if (!protected || !locked) && !cfg!(test) {
                self.transfer.fail(Error::Privacy);
            }
        }
    }
    pub(crate) fn end_pair(&mut self) {
        // Clear the sensitive surface before removing capture protection.
        if matches!(self.page, Page::ToPhone | Page::FromPhone)
            && !self.hwnd.is_null()
            && self.visible()
        {
            unsafe {
                use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};
                let dc = GetDC(self.hwnd);
                if !dc.is_null() {
                    let mut rect = RECT::default();
                    GetClientRect(self.hwnd, &mut rect);
                    let brush = CreateSolidBrush(crate::paint::bgr(self.theme.bg));
                    FillRect(dc, &rect, brush);
                    DeleteObject(brush);
                    GdiFlush();
                    ReleaseDC(self.hwnd, dc);
                }
            }
        }
        let ending = if self.transfer.receiving && self.transfer.result.is_some() {
            None
        } else if self.transfer.card.is_some() {
            Some(Diag::OfflineEnd)
        } else {
            self.transfer.job.as_ref().map(|job| {
                if job.gate.transferred.load(Ordering::Acquire) {
                    Diag::NoReceipt
                } else {
                    Diag::Cancelled
                }
            })
        };
        self.transfer = Panel::default();
        if let Some(code) = ending {
            record_diag(code);
        }
        if !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, 8);
                WTSUnRegisterSessionNotification(self.hwnd);
                SetWindowDisplayAffinity(self.hwnd, 0);
            }
        }
    }
    pub(crate) fn pair_tick(&mut self) {
        if !matches!(self.page, Page::ToPhone | Page::FromPhone) {
            return;
        }
        if self.transfer.receiving
            && !cfg!(test)
            && (!self.visible() || unsafe { GetForegroundWindow() } != self.hwnd)
        {
            self.hide();
            return;
        }
        let prev = self.transfer.step;
        let is_busy = matches!(
            prev,
            Step::Sending | Step::Confirm | Step::Invitation | Step::OfflineCard
        );
        if !is_busy {
            return;
        }
        if self.transfer.receiving
            && self.transfer.result.is_none()
            && self.cfg.devices != self.transfer.original
        {
            self.transfer.fail(Error::Changed);
        } else if prev != Step::Sending && self.cfg.devices != self.transfer.original {
            self.transfer.fail(Error::Credentials);
        } else if prev == Step::OfflineCard && self.transfer.remaining() == 0 {
            self.transfer.fail(Error::Expired);
            self.transfer.message = "本批离线加密码已过期，临时口令已清除。请重新生成。".into();
        } else {
            let old_count = self.cfg.devices.len();
            self.transfer.progress(&mut self.cfg);
            if self.cfg.devices.len() > old_count {
                self.near.retain(|n| {
                    !self.cfg.devices[old_count..]
                        .iter()
                        .any(|d| d.sn.eq_ignore_ascii_case(&n.sn))
                });
                for i in old_count..self.cfg.devices.len() {
                    self.start(i);
                }
                self.tray(false);
            }
        }
        let left = self.transfer.remaining();
        if self.transfer.step == prev && self.transfer.rendered_second == left {
            return;
        }
        self.transfer.rendered_second = left;
        if self.transfer.step != prev {
            self.hits.clear();
            self.hover = None;
        }
        if self.transfer.job.is_none() && self.transfer.card.is_none() && !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, 8);
            }
        }
        self.refresh()
    }
    pub(crate) fn pair_action(&mut self, a: PairAction) {
        if !matches!(self.page, Page::ToPhone | Page::FromPhone) {
            return;
        }
        if self.transfer.receiving
            && !cfg!(test)
            && (!self.visible() || unsafe { GetForegroundWindow() } != self.hwnd)
        {
            self.hide();
            return;
        }
        let p = &mut self.transfer;
        p.pressed = None;
        if p.receiving && !matches!(a, Build | Mode | Restart) {
            return;
        }
        if matches!(
            a,
            Offline | CreateCard | Reveal | NextBatch | ClearCard | Reselect
        ) && p.transition_until.is_some_and(|t| Instant::now() < t)
        {
            return;
        }
        let previous = p.step;
        if matches!(a, Build | Allow | Offline | CreateCard | Reveal | NextBatch)
            && self.cfg.devices != p.original
        {
            p.fail(if p.receiving {
                Error::Changed
            } else {
                Error::Credentials
            });
            if !self.hwnd.is_null() {
                unsafe {
                    KillTimer(self.hwnd, 8);
                }
            }
            self.hits.clear();
            self.refresh();
            return;
        }
        match a {
            Restart if p.step == Step::Failed => {
                self.go(self.page);
                return;
            }
            Select(n) if p.step == Step::Select && n < p.selected.len() => {
                if p.selected[n] || p.count() < LIMIT {
                    p.selected[n] ^= true;
                }
            }
            All if p.step == Step::Select => {
                if p.count() == p.selected.len() || p.selected.len() > LIMIT {
                    p.selected.fill(false)
                } else {
                    p.selected.fill(true)
                }
            }
            PageBy(delta) if p.step == Step::Select => {
                if delta < 0 {
                    p.first = p.first.saturating_sub(PAGE)
                } else if p.first + PAGE < p.selected.len() {
                    p.first += PAGE
                }
            }
            Mode if p.step == Step::Select => p.switch_mode(),
            Build if p.step == Step::Select && (p.receiving || p.count() > 0) => match p.start() {
                Ok(job) => {
                    p.job = Some(job);
                    p.step = Step::Invitation;
                    if !self.hwnd.is_null() && unsafe { SetTimer(self.hwnd, 8, 150, None) } == 0 {
                        p.fail(Error::Privacy)
                    }
                }
                Err(e) => p.fail(e),
            },
            Offline if matches!(p.step, Step::Select | Step::Invitation) && p.count() > 0 => {
                // Drop the live invitation before offering a separate, user-confirmed export.
                p.job = None;
                p.step = Step::OfflineReview;
                record_diag(Diag::Offline);
            }
            ClearCard if p.step == Step::OfflineCard => {
                self.go(Page::Devices);
                return;
            }
            Reselect if p.step == Step::OfflineReview => {
                p.step = Step::Select;
            }
            CreateCard if p.step == Step::OfflineReview && p.count() > 0 => {
                if self.hwnd.is_null() || unsafe { SetTimer(self.hwnd, 8, 250, None) } == 0 {
                    p.fail(Error::Privacy)
                } else if let Err(e) = p.make_card(0) {
                    p.fail(e)
                }
            }
            Reveal | NextBatch if p.step == Step::OfflineCard => {
                if p.remaining() == 0 {
                    p.fail(Error::Expired);
                    p.message = "本批离线加密码已过期，临时口令已清除。请重新生成。".into();
                } else if a == Reveal {
                    if let Some(card) = &mut p.card {
                        card.reveal = !card.reveal;
                    }
                } else if p.batch + 1 < p.batches() && p.card.as_ref().is_some_and(|c| c.reveal) {
                    if let Err(e) = p.make_card(p.batch + 1) {
                        p.fail(e);
                    }
                }
            }
            Allow | Reject if !p.receiving && p.step == Step::Confirm => {
                if let Some(j) = &p.job {
                    if j.gate.check().is_err() {
                        p.fail(Error::Expired)
                    } else if j
                        .commands
                        .send(if a == Allow {
                            Input::Allow
                        } else {
                            Input::Reject
                        })
                        .is_err()
                    {
                        p.fail(Error::Disconnected)
                    } else {
                        record_diag(if a == Allow {
                            Diag::Allow
                        } else {
                            Diag::Refused
                        });
                        p.step = Step::Sending
                    }
                }
            }
            _ => return,
        }
        if previous != p.step || matches!(a, Reveal | NextBatch) {
            p.transition_until = Some(
                Instant::now()
                    + Duration::from_millis(unsafe { GetDoubleClickTime() }.clamp(200, 650) as u64),
            );
        }
        if p.job.is_none() && p.card.is_none() && !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, 8);
            }
        }
        self.hits.clear();
        self.hover = None;
        self.refresh()
    }
    pub(crate) fn draw_pair(&self, c: &mut Canvas) {
        let t = c.theme;
        let p = &self.transfer;
        let done = Go(Page::Devices);
        let receiving = p.receiving;
        if receiving && p.step == Step::Select {
            c.center(20, 76, 364, 42, "添加手机上的打印机", 19, true, t.fg);
            c.center(
                10,
                120,
                384,
                29,
                "每次 1 至 16 台，已有设备保留原配置。",
                13,
                false,
                t.sub,
            );
            c.fill(20, 166, 364, 157, 12, t.tint);
            for (i, (title, detail)) in [
                ("在手机选择设备", "打开「发送到电脑」，选好后点「下一步」。"),
                ("用手机扫码", "只让自己的手机扫描本次接收码。"),
                ("在手机确认发送", "电脑会自动导入，已有设备不覆盖。"),
            ]
            .iter()
            .enumerate()
            {
                let y = 172 + 49 * i as i32;
                c.center(29, y, 32, 43, &format!("{}", i + 1), 17, true, t.accent);
                c.text(70, y, 303, 22, title, 14, true, t.fg);
                c.text(70, y + 22, 303, 21, detail, 12, false, t.sub);
            }
            let mode = match p.scope {
                Some(n) => format!("本机内网   ·   {}/{}   ·   切换", n.ip, n.mask.count_ones()),
                None => "未找到内网网卡   ·   重新检测".into(),
            };
            c.button(20, 349, 364, 38, &mode, false, Pair(Mode));
            c.center(
                8,
                401,
                388,
                30,
                "生成即允许一次导入，2 分钟有效，退出即取消。",
                13,
                false,
                t.sub,
            );
            if p.scope.is_some() {
                c.button(20, 469, 364, 41, "生成接收二维码", true, Pair(Build));
            } else {
                c.button(20, 469, 364, 41, "返回设备管理", false, done);
            }
            return;
        }
        let count = if receiving { p.incoming } else { p.count() };
        let total = p.original.len();
        let left = p.remaining();
        match p.step {
            Step::Select => {
                c.text(
                    20,
                    66,
                    265,
                    34,
                    &format!("选择打印机  ·  已选 {count} 台"),
                    15,
                    true,
                    t.fg,
                );
                if total > 0 && (total <= LIMIT || count > 0) {
                    c.button(
                        298,
                        68,
                        86,
                        31,
                        if count == total || total > LIMIT {
                            "清空"
                        } else {
                            "全选"
                        },
                        false,
                        Pair(All),
                    );
                }
                if total == 0 {
                    c.center(20, 173, 364, 35, "请先添加打印机", 16, true, t.fg);
                    c.center(
                        20,
                        218,
                        364,
                        30,
                        "返回设备管理，发现设备或手动添加。",
                        14,
                        false,
                        t.sub,
                    );
                }
                for (i, d) in p.original.iter().enumerate().skip(p.first).take(PAGE) {
                    let y = 109 + (i - p.first) as i32 * 56;
                    let sel = p.selected[i];
                    c.line(y);
                    c.text(22, y + 5, 254, 25, &d.name, 15, true, t.fg);
                    c.text(
                        22,
                        y + 29,
                        254,
                        21,
                        &format!("{}    ·    手机显示为 {:02} 号机", d.model, i + 1),
                        12,
                        false,
                        t.sub,
                    );
                    if sel || count < LIMIT {
                        c.button(
                            291,
                            y + 11,
                            93,
                            34,
                            if sel { "已选择" } else { "选择" },
                            sel,
                            Pair(Select(i)),
                        );
                    }
                }
                c.line(333);
                if total > PAGE {
                    if p.first > 0 {
                        c.button(20, 341, 89, 29, "上一页", false, Pair(PageBy(-1)))
                    }
                    if p.first + PAGE < total {
                        c.button(295, 341, 89, 29, "下一页", false, Pair(PageBy(1)))
                    }
                    c.center(
                        110,
                        341,
                        184,
                        29,
                        &format!("{} / {} 页", p.first / PAGE + 1, total.div_ceil(PAGE)),
                        13,
                        false,
                        t.sub,
                    );
                }
                if total > 0 {
                    let mode = match p.scope {
                        None => "未找到内网网卡   ·   重新检测".into(),
                        Some(n) => {
                            format!("本机内网   ·   {}/{}   ·   切换", n.ip, n.mask.count_ones())
                        }
                    };
                    c.button(20, 380, 364, 35, &mode, false, Pair(Mode));
                    let help = if count == 0 {
                        "选择打印机后，可免口令扫码或使用离线加密码。"
                    } else if p.scope.is_none() {
                        "没有可用的内网网卡，可使用离线加密码。"
                    } else if count == LIMIT {
                        "已选 16 台，更多设备请分次导入。"
                    } else {
                        "同一网段直接扫码，无法连接时用离线加密码。"
                    };
                    c.center(10, 424, 384, 30, help, 13, false, t.sub);
                }
                if count == 0 {
                    c.button(20, 469, 364, 41, "返回设备管理", false, done);
                } else if p.scope.is_some() {
                    c.button(20, 469, 157, 41, "离线加密码", false, Pair(Offline));
                    c.button(189, 469, 195, 41, "生成扫码邀请", true, Pair(Build));
                } else {
                    c.button(20, 469, 364, 41, "离线加密码", true, Pair(Offline))
                }
            }
            Step::OfflineReview => {
                c.center(20, 85, 364, 40, "离线加密码", 20, true, t.fg);
                c.center(
                    20,
                    133,
                    364,
                    30,
                    &format!(
                        "已选 {count} 台  ·  分 {} 批  ·  每批最多 3 台",
                        p.batches()
                    ),
                    14,
                    false,
                    t.sub,
                );
                c.fill(20, 188, 364, 155, 12, t.tint);
                c.text(
                    38,
                    200,
                    328,
                    32,
                    "1. 用手机竹哨扫描加密二维码",
                    15,
                    true,
                    t.fg,
                );
                c.text(
                    38,
                    242,
                    328,
                    32,
                    "2. 在电脑上点「显示临时口令」",
                    15,
                    true,
                    t.fg,
                );
                c.text(
                    38,
                    284,
                    328,
                    32,
                    "3. 在手机输入 12 位口令并确认导入",
                    15,
                    true,
                    t.fg,
                );
                c.center(
                    10,
                    360,
                    384,
                    32,
                    "无需手机连接电脑。每批有效期 5 分钟。",
                    13,
                    false,
                    t.sub,
                );
                c.center(
                    10,
                    399,
                    384,
                    32,
                    "二维码内含加密的访问码，请勿拍照或转发。",
                    13,
                    false,
                    t.sub,
                );
                c.button(20, 469, 151, 41, "返回选择", false, Pair(Reselect));
                c.button(183, 469, 201, 41, "生成加密二维码", true, Pair(CreateCard));
            }
            Step::OfflineCard => {
                let Some(card) = p.card.as_ref().filter(|_| left > 0) else {
                    return;
                };
                let batches = p.batches();
                c.center(
                    12,
                    62,
                    380,
                    36,
                    &format!(
                        "离线导入  ·  第 {} / {} 批  ·  {:02}:{:02}",
                        p.batch + 1,
                        batches,
                        left / 60,
                        left % 60
                    ),
                    15,
                    true,
                    t.fg,
                );
                if card.reveal {
                    c.center(20, 158, 364, 40, "在手机上输入本批临时口令", 16, true, t.fg);
                    let mut grouped = Zeroizing::new(String::with_capacity(16));
                    for part in card.phrase.as_bytes().chunks(4) {
                        if !grouped.is_empty() {
                            grouped.push(' ')
                        }
                        grouped.push_str(std::str::from_utf8(part).unwrap());
                    }
                    c.fill(20, 220, 364, 76, 12, t.tint);
                    c.center(20, 220, 364, 76, &grouped, 26, true, t.accent);
                    c.center(
                        20,
                        317,
                        364,
                        30,
                        "无需输入空格。请勿拍照或转发。",
                        14,
                        false,
                        t.sub,
                    );
                    c.center(
                        12,
                        413,
                        380,
                        38,
                        "请先确认手机已导入本批设备。",
                        13,
                        false,
                        t.sub,
                    );
                    c.button(20, 469, 168, 41, "返回二维码", false, Pair(Reveal));
                    if p.batch + 1 < batches {
                        c.button(200, 469, 184, 41, "生成下一批", true, Pair(NextBatch));
                    } else {
                        c.button(200, 469, 184, 41, "完成并清除", true, Pair(ClearCard));
                    }
                } else {
                    crate::transfer::qr::paint(c, &card.qr);
                    c.center(
                        8,
                        421,
                        388,
                        35,
                        "用手机竹哨扫码，出现口令输入框后再显示口令。",
                        13,
                        false,
                        t.sub,
                    );
                    c.button(20, 469, 148, 41, "取消并清除", false, Pair(ClearCard));
                    c.button(180, 469, 204, 41, "显示临时口令", true, Pair(Reveal));
                }
            }
            Step::Invitation => {
                c.center(
                    18,
                    62,
                    368,
                    36,
                    &if receiving {
                        format!("用手机扫码发送   ·   {left} 秒内有效")
                    } else {
                        format!("{count} 台打印机   ·   {left} 秒内有效")
                    },
                    15,
                    true,
                    t.fg,
                );
                if left > 0
                    && let Some(qr) = p.job.as_ref().and_then(|j| j.qr.as_ref())
                {
                    crate::transfer::qr::paint(c, qr)
                }
                c.center(
                    8,
                    421,
                    388,
                    35,
                    if receiving {
                        "仅限本人扫码。手机确认发送后将自动导入。"
                    } else {
                        "用手机竹哨「扫描配对二维码」扫码，请勿转发。"
                    },
                    13,
                    false,
                    t.sub,
                );
                if receiving {
                    c.button(20, 469, 364, 41, "取消接收", false, done);
                    return;
                }
                c.button(20, 469, 147, 41, "取消邀请", false, done);
                c.button(179, 469, 205, 41, "改用离线加密码", false, Pair(Offline))
            }
            Step::Sending => {
                if receiving {
                    c.fill(171, 101, 62, 62, 31, t.tint);
                    c.glyph(171, 101, 62, 62, '\u{e8ea}', 28, t.accent);
                    c.center(
                        20,
                        179,
                        364,
                        40,
                        if p.result.is_some() {
                            "已完成导入"
                        } else {
                            "请在手机上确认发送"
                        },
                        19,
                        true,
                        t.fg,
                    );
                    c.center(
                        20,
                        226,
                        364,
                        29,
                        &format!("{count} 台打印机   ·   剩余 {left} 秒"),
                        14,
                        false,
                        t.sub,
                    );
                    c.center(
                        20,
                        273,
                        364,
                        32,
                        "电脑会自动接收，请保持此窗口打开。",
                        13,
                        false,
                        t.fg,
                    );
                    // Older phones can still display a comparison identifier.
                    c.center(
                        20,
                        341,
                        364,
                        26,
                        &format!("连接标识   {}  {}", &p.identity[..4], &p.identity[4..]),
                        12,
                        false,
                        t.sub,
                    );
                    if p.result.is_none() {
                        c.button(20, 469, 364, 41, "取消接收", false, done)
                    }
                    return;
                }
                c.center(20, 189, 364, 45, "正在等待手机确认结果…", 18, true, t.fg);
                c.center(20, 242, 364, 31, "请保持两端开启", 14, false, t.sub);
                c.button(20, 469, 364, 41, "返回设备管理", false, done)
            }
            Step::Confirm => {
                c.center(20, 83, 364, 43, "允许这部手机导入吗？", 19, true, t.fg);
                c.center(
                    20,
                    130,
                    364,
                    31,
                    &format!("{count} 台打印机   ·   剩余 {left} 秒"),
                    14,
                    false,
                    t.sub,
                );
                c.fill(20, 186, 364, 99, 12, t.tint);
                c.center(
                    20,
                    194,
                    364,
                    30,
                    "本次手机标识  ·  无需输入",
                    13,
                    true,
                    t.accent,
                );
                c.center(
                    20,
                    222,
                    364,
                    49,
                    &format!("{}  {}", &p.identity[..4], &p.identity[4..]),
                    25,
                    true,
                    t.fg,
                );
                c.center(
                    10,
                    299,
                    384,
                    29,
                    "请核对手机上的标识，不一致请点拒绝。",
                    13,
                    false,
                    t.sub,
                );
                c.center(
                    10,
                    331,
                    384,
                    28,
                    "允许后加密发送所选设备及访问码。",
                    13,
                    false,
                    t.sub,
                );
                c.button(20, 386, 171, 44, "拒绝", false, Pair(Reject));
                if left > 0 {
                    c.button(203, 386, 181, 44, "允许", true, Pair(Allow))
                }
            }
            Step::Done => {
                let r = p.result.as_ref().unwrap();
                c.center(
                    20,
                    128,
                    364,
                    46,
                    if receiving {
                        "电脑已完成导入"
                    } else {
                        "手机已完成导入"
                    },
                    21,
                    true,
                    t.accent,
                );
                c.fill(20, 201, 364, 70, 11, t.tint);
                c.center(
                    20,
                    201,
                    364,
                    70,
                    &format!("新增 {} 台     ·     保留已有 {} 台", r.added, r.skipped),
                    16,
                    true,
                    t.fg,
                );
                c.center(
                    20,
                    298,
                    364,
                    31,
                    if receiving {
                        if r.added > 0 {
                            "已有记录未覆盖，新增设备已开始监控。"
                        } else {
                            "设备已在电脑上，原有配置未更改。"
                        }
                    } else {
                        "手机上的已有记录和电脑配置均已保留。"
                    },
                    14,
                    false,
                    t.sub,
                );
                c.button(20, 469, 364, 41, "完成", true, done)
            }
            Step::Failed => {
                c.center(20, 139, 364, 45, "本次邀请已结束", 19, true, t.fg);
                c.wrap(42, 207, 320, 87, &p.message, 14, t.sub);
                c.button(
                    80,
                    340,
                    244,
                    39,
                    "查看诊断日志",
                    false,
                    Go(Page::Diagnostics),
                );
                c.button(20, 469, 166, 41, "设备管理", false, done);
                c.button(
                    198,
                    469,
                    186,
                    41,
                    if receiving {
                        "重新发起"
                    } else {
                        "重新选择"
                    },
                    true,
                    Pair(Restart),
                )
            }
        }
    }
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
