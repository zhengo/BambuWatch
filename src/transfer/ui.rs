#[path = "draw.rs"]
mod draw;
#[cfg(any(feature = "simulation", feature = "lab"))]
use super::{Command, Job, Progress, model, network, wire};
use super::{Fault, Result, pd2};
use crate::{App, Page, store};
#[cfg(any(feature = "simulation", feature = "lab"))]
use std::ptr::{null, null_mut};
#[cfg(feature = "simulation")]
use std::sync::atomic::Ordering;
use std::time::Instant;
use windows_sys::Win32::{System::RemoteDesktop::*, UI::WindowsAndMessaging::*};
#[cfg(any(feature = "simulation", feature = "lab"))]
use windows_sys::{
    Win32::{System::LibraryLoader::GetModuleHandleW, UI::Input::KeyboardAndMouse::SetFocus},
    core::w,
};
#[cfg(any(feature = "simulation", feature = "lab"))]
use zeroize::Zeroizing;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Connect,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Network,
    Select(usize),
    Move(i32),
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Approve,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Replace(bool),
    #[cfg(feature = "simulation")]
    Phone,
    Restart,
    Build,
    Reveal,
    Next,
    All,
}
use Action::*;
#[derive(Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Input,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Working,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Review,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    ConfirmReplacement,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Waiting,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Committing,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Complete,
    Failed,
}
#[derive(Default)]
pub struct Panel {
    #[cfg(any(feature = "simulation", feature = "lab"))]
    id: u64,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    job: Option<Job>,
    stage: Stage,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    networks: Vec<model::Scope>,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    index: usize,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    plan: Option<Box<model::Plan>>,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    display: String,
    #[cfg(any(feature = "simulation", feature = "lab"))]
    summary: Option<wire::Outcome>,
    message: String,
    selected: Vec<bool>,
    card: Option<pd2::Card>,
    batch: usize,
    original: Option<store::Config>,
}
fn note(f: Fault) -> String {
    f.message().to_owned()
}
fn seconds(end: Instant) -> u64 {
    end.saturating_duration_since(Instant::now()).as_secs()
}
impl Panel {
    fn fail(&mut self, f: Fault) {
        self.stage = Stage::Failed;
        self.message = note(f);
        #[cfg(any(feature = "simulation", feature = "lab"))]
        {
            self.job = None;
            self.plan = None;
        }
        self.card = None;
    }
    #[cfg(any(feature = "simulation", feature = "lab"))]
    fn approve(&mut self) -> Result<()> {
        let job = self.job.as_ref().ok_or(Fault::Cancelled)?;
        job.gate.current()?;
        let plan = self.plan.as_ref().ok_or(Fault::Invalid)?;
        plan.selected()?;
        job.tx
            .send(Command::Accept(plan.clone()))
            .map_err(|_| Fault::Connection)?;
        self.stage = Stage::Waiting;
        Ok(())
    }
    fn build(&mut self, cfg: &store::Config) -> Result<()> {
        self.card = None;
        if self.original.as_ref() != Some(cfg) {
            return Err(Fault::Conflict);
        }
        let items: Vec<_> = cfg
            .devices
            .iter()
            .enumerate()
            .filter(|(i, _)| self.selected[*i])
            .skip(self.batch * pd2::BATCH)
            .take(pd2::BATCH)
            .collect();
        self.card = Some(pd2::Card::new(&items)?);
        Ok(())
    }
    #[cfg(any(feature = "simulation", feature = "lab"))]
    fn choose(&mut self, i: usize) {
        if let Some(p) = self.plan.as_mut()
            && i < p.choices.len()
        {
            use wire::Op::*;
            p.choices[i] = match (p.existing(i), p.choices[i]) {
                (None, None) => Some(Add),
                (Some(_), None) => Some(Update),
                (Some(_), Some(Update)) => Some(ReplaceAccess),
                _ => None,
            };
        }
    }
}
impl App {
    pub(crate) fn end_pair(&mut self) {
        // Clear the sensitive surface before removing capture protection.
        if self.transfer.card.is_some() && !self.hwnd.is_null() && self.visible() {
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
        self.transfer = Panel::default();
        if !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, 8);
                WTSUnRegisterSessionNotification(self.hwnd);
                SetWindowDisplayAffinity(self.hwnd, 0);
            }
        }
    }
    pub(crate) fn open_pair(&mut self) {
        self.transfer = Panel::default();
        #[cfg(not(any(feature = "simulation", feature = "lab")))]
        if self.page == Page::FromPhone {
            // Information only: no form, timer, discovery, worker, or config snapshot.
            return;
        }
        #[cfg(any(feature = "simulation", feature = "lab"))]
        {
            self.seq += 1;
            self.transfer.id = self.seq;
        }
        if !self.hwnd.is_null() {
            unsafe {
                let protected = SetWindowDisplayAffinity(self.hwnd, 0x11) != 0;
                let locked =
                    WTSRegisterSessionNotification(self.hwnd, NOTIFY_FOR_THIS_SESSION) != 0;
                if (!protected || !locked) && !cfg!(any(test, feature = "simulation")) {
                    self.transfer.fail(Fault::Privacy);
                    return;
                }
            }
        }
        if self.page == Page::ToPhone {
            self.transfer.original = Some(self.cfg.clone());
            self.transfer.selected = vec![false; self.cfg.devices.len()];
            return;
        }
        #[cfg(any(feature = "simulation", feature = "lab"))]
        {
            self.transfer.networks = network::list();
            if self.hwnd.is_null() {
                return;
            }
            unsafe {
                let p = |n| crate::paint::scaled(n, self.dpi);
                self.input_font = crate::paint::font(p(20), false, false);
                let h = CreateWindowExW(
                    0,
                    w!("EDIT"),
                    w!(""),
                    WS_VISIBLE | WS_CHILD | WS_TABSTOP | ES_PASSWORD as u32 | ES_AUTOHSCROLL as u32,
                    p(37),
                    p(202),
                    p(328),
                    p(31),
                    self.hwnd,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                if h.is_null() {
                    self.transfer.fail(Fault::Code);
                    return;
                }
                SendMessageW(h, WM_SETFONT, self.input_font as usize, 1);
                SendMessageW(h, 0xc5, 24, 0);
                self.edits.push(h);
                SetFocus(h);
            }
        }
    }
    pub(crate) fn pair_tick(&mut self) {
        if !matches!(self.page, Page::FromPhone | Page::ToPhone) {
            return;
        }
        let p = &mut self.transfer;
        if p.card.is_some() && p.original.as_ref() != Some(&self.cfg) {
            p.fail(Fault::Conflict)
        }
        if p.card.as_ref().is_some_and(|c| Instant::now() >= c.until) {
            p.fail(Fault::Expired)
        }
        #[cfg(any(feature = "simulation", feature = "lab"))]
        if let Some(j) = &p.job
            && p.summary.is_none()
            && let Err(f) = j.gate.current()
        {
            p.fail(f)
        }
        let active = p.card.is_some();
        #[cfg(any(feature = "simulation", feature = "lab"))]
        let active = active || p.job.is_some();
        if !active && !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, 8);
            }
        }
        self.refresh();
    }
    #[cfg(any(feature = "simulation", feature = "lab"))]
    fn begin_phone(&mut self) -> Result<()> {
        let net = self
            .transfer
            .networks
            .get(self.transfer.index)
            .copied()
            .ok_or(Fault::Network)?;
        if !network::available(net) {
            return Err(Fault::Network);
        }
        let h = *self.edits.first().ok_or(Fault::Code)?;
        let mut raw = Zeroizing::new([0u16; 28]);
        let n = unsafe { GetWindowTextW(h, raw.as_mut_ptr(), 28) }.max(0) as usize;
        unsafe {
            SetWindowTextW(h, w!(""));
            SendMessageW(h, 0xcd, 0, 0);
        }
        let (hint, pin) = wire::code(&raw[..n])?;
        self.clear_edits();
        if unsafe { SetTimer(self.hwnd, 8, 500, None) } == 0 {
            return Err(Fault::Privacy);
        }
        let panel = &mut self.transfer;
        panel.job = Some(Job::begin(
            net,
            hint,
            pin,
            self.cfg.clone(),
            self.tx.clone(),
            panel.id,
        ));
        panel.stage = Stage::Working;
        Ok(())
    }
    pub(crate) fn pair_action(&mut self, a: Action) {
        if !matches!(self.page, Page::FromPhone | Page::ToPhone) {
            return;
        }
        #[cfg(not(any(feature = "simulation", feature = "lab")))]
        if self.page != Page::ToPhone {
            return;
        }
        if a == Restart {
            self.go(self.page);
            return;
        }
        if self.transfer.stage == Stage::Failed {
            return;
        }
        self.transfer.message.clear();
        let sending = self.page == Page::ToPhone;
        let p = &mut self.transfer;
        let mut r = Ok(());
        match a {
            #[cfg(any(feature = "simulation", feature = "lab"))]
            Network if !p.networks.is_empty() => p.index = (p.index + 1) % p.networks.len(),
            #[cfg(any(feature = "simulation", feature = "lab"))]
            Connect if p.stage == Stage::Input && !sending => r = self.begin_phone(),
            All if sending && p.card.is_none() => {
                let checked = p.selected.iter().all(|v| *v);
                p.selected.fill(!checked);
            }
            #[cfg(any(feature = "simulation", feature = "lab"))]
            All if p.stage == Stage::Review => {
                if let Some(plan) = p.plan.as_mut() {
                    let clear = plan.choices.iter().any(|o| *o == Some(wire::Op::Add));
                    for i in 0..plan.choices.len() {
                        if plan.existing(i).is_none() {
                            plan.choices[i] = if clear { None } else { Some(wire::Op::Add) }
                        }
                    }
                }
            }
            Select(i) if sending && p.card.is_none() && i < p.selected.len() => {
                p.selected[i] = !p.selected[i]
            }
            #[cfg(any(feature = "simulation", feature = "lab"))]
            Select(i) if p.stage == Stage::Review => p.choose(i),
            Move(by) => self.offset = self.offset.saturating_add_signed(by as isize),
            #[cfg(any(feature = "simulation", feature = "lab"))]
            Approve if p.stage == Stage::Review => {
                if p.plan
                    .as_ref()
                    .is_some_and(|q| q.choices.contains(&Some(wire::Op::ReplaceAccess)))
                {
                    p.stage = Stage::ConfirmReplacement
                } else {
                    r = p.approve()
                }
            }
            #[cfg(any(feature = "simulation", feature = "lab"))]
            Replace(v) if p.stage == Stage::ConfirmReplacement => {
                if v {
                    r = p.approve()
                } else {
                    p.stage = Stage::Review
                }
            }
            #[cfg(feature = "simulation")]
            Phone if p.stage == Stage::Waiting => {
                if let Some(j) = &p.job {
                    j.gate.phone.store(true, Ordering::Release)
                }
            }
            Build if sending && p.card.is_none() && p.selected.contains(&true) => {
                p.batch = 0;
                r = p.build(&self.cfg);
                if r.is_ok()
                    && !self.hwnd.is_null()
                    && unsafe { SetTimer(self.hwnd, 8, 500, None) } == 0
                {
                    r = Err(Fault::Privacy);
                }
            }
            Reveal if sending => {
                if let Some(c) = &mut p.card {
                    if c.until > Instant::now() {
                        c.reveal = !c.reveal
                    } else {
                        p.fail(Fault::Expired)
                    }
                }
            }
            Next if sending
                && p.card
                    .as_ref()
                    .is_some_and(|card| card.until > Instant::now())
                && (p.batch + 1) * pd2::BATCH < p.selected.iter().filter(|v| **v).count() =>
            {
                p.batch += 1;
                r = p.build(&self.cfg)
            }
            _ => {}
        }
        if let Err(f) = r {
            if matches!(f, Fault::Code | Fault::Empty) {
                self.transfer.message = note(f)
            } else {
                self.transfer.fail(f);
                if sending {
                    self.transfer.message = match f {
                        Fault::Save => "无法在本机生成加密二维码，请检查所选设备的配对状态。",
                        Fault::Invalid => "所选设备资料格式不受支持，请检查本机配对资料。",
                        _ => f.message(),
                    }
                    .into();
                }
                self.clear_edits()
            }
        }
        self.hits.clear();
        self.refresh()
    }
    #[cfg(any(feature = "simulation", feature = "lab"))]
    fn save_transfer(&mut self, prepared: &model::Prepared) -> Result<()> {
        let panel = &mut self.transfer;
        let source = &panel.plan.as_ref().ok_or(Fault::Invalid)?.original;
        let job = panel.job.as_ref().ok_or(Fault::Cancelled)?;
        job.gate.current()?;
        prepared.commit(source, &mut self.cfg, |_| job.gate.current())?;
        panel.summary = Some(prepared.result.clone());
        panel.stage = Stage::Committing;
        self.near.retain(|v| {
            !self
                .cfg
                .devices
                .iter()
                .any(|d| d.sn.eq_ignore_ascii_case(&v.sn))
        });
        for &idx in &prepared.changed {
            if idx == self.slots.len() {
                self.slots.push(crate::Slot {
                    id: idx as u64,
                    monitor: Default::default(),
                    stop: Default::default(),
                });
            }
        }
        Ok(())
    }
    #[cfg(any(feature = "simulation", feature = "lab"))]
    pub(crate) fn pair_event(&mut self, id: u64, msg: Progress) {
        if self.page != Page::FromPhone || self.transfer.id != id || self.transfer.job.is_none() {
            return;
        }
        let p = &mut self.transfer;
        match msg {
            Progress::Preview(q, display) => {
                if q.original != self.cfg {
                    p.fail(Fault::Conflict)
                } else {
                    p.plan = Some(q);
                    p.display = display;
                    p.stage = Stage::Review;
                }
            }
            Progress::Phone => p.stage = Stage::Waiting,
            Progress::Save(batch) => {
                if self.transfer.stage != Stage::Waiting {
                    return;
                }
                let status = self.save_transfer(&batch);
                if let Some(j) = &self.transfer.job {
                    let _ = j.tx.send(Command::Saved(status));
                }
            }
            Progress::End(status) => {
                if p.summary.is_some() {
                    p.stage = Stage::Complete;
                    p.job = None;
                    p.plan = None;
                    if status.is_err() {
                        p.message = "电脑已保存，手机可能未收到回执".into()
                    }
                } else {
                    p.fail(status.err().unwrap_or(Fault::Invalid))
                }
            }
        }
        self.hits.clear();
        self.refresh()
    }
}

#[cfg(all(test, any(feature = "simulation", feature = "lab")))]
#[test]
fn full_native_flow_uses_only_sample_devices() {
    use crate::{
        Action,
        paint::{H, W},
        preview::render,
    };
    use windows_sys::Win32::Graphics::Gdi::DeleteObject;
    unsafe {
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("BW mock"),
            WS_POPUP,
            0,
            0,
            W,
            H,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let mut app = App::new(h, super::simulation_config());
        for i in 0..app.cfg.devices.len() {
            app.slots.push(crate::Slot {
                id: i as u64,
                monitor: Default::default(),
                stop: Default::default(),
            });
        }
        app.theme = crate::paint::Theme::get(false);
        app.go(Page::Devices);
        render(&app, "pair_devices");
        app.act(Action::Go(Page::Camera(0)));
        assert!(app.video.is_none() && app.page == Page::Devices);
        assert!(app.transfer.job.is_none() && app.edits.is_empty());
        app.act(Action::Go(Page::FromPhone));
        render(&app, "pair_code");
        assert_eq!(app.edits.len(), 1);
        let field = app.edits[0];
        assert_ne!(
            GetWindowLongW(field, GWL_STYLE) as u32 & ES_PASSWORD as u32,
            0
        );
        SetWindowTextW(field, store::wide(super::mock::SAMPLE).as_ptr());
        app.act(Action::Pair(Connect));
        let wait = |app: &mut App, want: Stage| {
            let t = Instant::now();
            while app.transfer.stage != want {
                app.receive();
                assert!(
                    app.transfer.stage != Stage::Failed,
                    "{}",
                    app.transfer.message
                );
                assert!(t.elapsed().as_secs() < 10);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        wait(&mut app, Stage::Review);
        assert!(app.edits.is_empty());
        app.act(Action::Pair(Select(0)));
        render(&app, "pair_review");
        app.act(Action::Pair(Approve));
        wait(&mut app, Stage::Waiting);
        assert_eq!(app.cfg.devices.len(), 3);
        render(&app, "pair_phone");
        #[cfg(feature = "simulation")]
        app.act(Action::Pair(Phone));
        #[cfg(feature = "lab")]
        app.transfer
            .job
            .as_ref()
            .unwrap()
            .gate
            .phone
            .store(true, std::sync::atomic::Ordering::Release);
        wait(&mut app, Stage::Complete);
        assert!(app.transfer.message.is_empty());
        assert_eq!(app.cfg.devices.len(), 4);
        render(&app, "pair_done");
        app.act(Action::Back);
        app.act(Action::Go(Page::ToPhone));
        app.act(Action::Pair(All));
        render(&app, "pair_send");
        app.act(Action::Pair(Build));
        assert!(!app.transfer.card.as_ref().unwrap().reveal);
        app.act(Action::Pair(Reveal));
        assert!(app.transfer.card.as_ref().unwrap().reveal);
        app.act(Action::Pair(Next));
        assert_eq!(app.transfer.batch, 1);
        assert!(!app.transfer.card.as_ref().unwrap().reveal);
        app.act(Action::Back);
        assert!(app.transfer.card.is_none());
        // A fresh session with the same SN must require a distinct replacement confirmation.
        let before = app.cfg.clone();
        app.act(Action::Go(Page::FromPhone));
        SetWindowTextW(app.edits[0], store::wide(super::mock::SAMPLE).as_ptr());
        app.act(Action::Pair(Connect));
        wait(&mut app, Stage::Review);
        assert!(
            app.transfer
                .plan
                .as_ref()
                .unwrap()
                .choices
                .iter()
                .all(Option::is_none)
        );
        app.act(Action::Pair(Select(0)));
        app.act(Action::Pair(Select(0)));
        app.act(Action::Pair(Approve));
        assert!(app.transfer.stage == Stage::ConfirmReplacement);
        app.act(Action::Pair(Replace(false)));
        assert!(app.transfer.stage == Stage::Review);
        app.act(Action::Back);
        assert!(app.transfer.job.is_none() && app.cfg == before);
        DeleteObject(app.edit_brush);
        DestroyWindow(h);
    }
}
#[cfg(all(test, not(any(feature = "simulation", feature = "lab"))))]
#[test]
fn standard_only_exports_chosen_fixtures_and_clears_secrets() {
    use crate::{Action, Config, Device};
    use windows_sys::Win32::Graphics::Gdi::DeleteObject;
    let mut cfg = Config::default();
    for n in 1..=4u8 {
        cfg.devices.push(Device {
            name: format!("虚构备注 {n}"),
            model: "H2D Pro".into(),
            sn: format!("SIMULATED000{n}"),
            ip: [10, 77, 0, 50 + n].into(),
            protected: if n == 4 {
                store::crypt(b"TESTONLY", true).unwrap()
            } else {
                vec![]
            },
        });
    }
    let mut a = App::new(std::ptr::null_mut(), cfg.clone());
    a.go(Page::FromPhone);
    a.pair_action(Build);
    assert!(a.transfer.original.is_none() && a.transfer.card.is_none() && a.edits.is_empty());
    a.act(Action::Back);
    a.go(Page::ToPhone);
    a.pair_action(Build);
    assert!(a.transfer.card.is_none() && a.transfer.selected == vec![false; 4]);
    a.pair_action(Select(3));
    assert!(a.transfer.card.is_none());
    a.pair_action(Build);
    assert!(a.transfer.card.as_ref().is_some_and(|c| !c.reveal));
    a.pair_action(Reveal);
    assert!(a.transfer.card.as_ref().unwrap().reveal);
    a.transfer.card.as_mut().unwrap().until = Instant::now();
    a.pair_tick();
    assert!(a.transfer.card.is_none() && a.transfer.stage == Stage::Failed);
    a.act(Action::Back);
    assert!(a.transfer.original.is_none() && a.cfg == cfg);
    for d in &mut a.cfg.devices {
        d.protected = store::crypt(b"TESTONLY", true).unwrap();
    }
    a.go(Page::ToPhone);
    a.pair_action(All);
    assert!(a.transfer.card.is_none());
    a.pair_action(Build);
    let phrase = a.transfer.card.as_ref().unwrap().phrase.clone();
    a.pair_action(Next);
    assert_eq!(a.transfer.batch, 1);
    assert!(
        a.transfer
            .card
            .as_ref()
            .is_some_and(|c| !c.reveal && c.phrase != phrase)
    );
    a.act(Action::Back);
    assert!(a.transfer.card.is_none() && a.transfer.original.is_none());
    a.go(Page::ToPhone);
    a.pair_action(Select(0));
    a.cfg.devices[0].ip = [10, 77, 0, 89].into();
    a.pair_action(Build);
    assert!(a.transfer.card.is_none() && a.transfer.stage == Stage::Failed);
    unsafe {
        DeleteObject(a.edit_brush);
    }
}
