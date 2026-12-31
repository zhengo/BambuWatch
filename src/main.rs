#![windows_subsystem = "windows"]
mod camera;
mod decoder;
mod diagnostics;
use diagnostics::{Code as Diag, record as record_diag};
mod discovery;
mod drill;
mod mqtt;
mod paint;
mod panel;
mod rtsp;
mod status;
mod store;
mod telemetry;
mod tls;
#[cfg(feature = "pairing")]
mod transfer;
mod tray_hover;
mod wall;
mod win;
use discovery::Found;
use paint::*;
use status::{Monitor, Notice};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};
use store::{Config, Device, now, wide};
use win::*;
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};
const NEAR: usize = 1000;
const ADD: usize = 9999;
const STEP: usize = 3;
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Page {
    Home,
    Devices,
    #[cfg(feature = "pairing")]
    FromPhone,
    #[cfg(feature = "pairing")]
    ToPhone,
    Edit(usize),
    Options,
    Diagnostics,
    History,
    Detail(usize),
    Camera(usize),
    Wall,
    Metrics(usize),
    Health(usize),
    Fields(usize),
    Record(usize),
    Mini,
}
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
struct AlarmRef {
    index: usize,
    slot: u64,
    occurrence: u64,
}
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Action {
    #[cfg(feature = "pairing")]
    Pair(transfer::PairAction),
    Go(Page),
    Scan,
    Hide,
    Back,
    Save,
    Remove,
    Test,
    CopyDiagnostics,
    ClearDiagnostics,
    AllCameras,
    FocusFeed(usize),
    RetryFeed(usize),
    StepFeed(isize),
    FitVideo,
    ExitFocus,
    WallBar,
    SortMenu,
    SortByName(bool),
    Switch(usize),
    Move(i32),
    Mute,
    OpenAlarm(AlarmRef),
    Inspect(AlarmRef),
    ReadAlarm(AlarmRef),
    Handle(AlarmRef),
    Snooze(AlarmRef),
    Retry(usize),
    Exit,
}
use Action::*;
use Page::*;
enum Event {
    #[cfg(any(feature = "simulation", feature = "lab"))]
    Transfer(u64, transfer::Progress),
    Seen(Found),
    Done(usize),
    Address(u64, Found),
    Status(u64, mqtt::Update),
}
struct Slot {
    id: u64,
    monitor: Monitor,
    stop: mqtt::Cancel,
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}
#[derive(Clone)]
struct SenderUI {
    hwnd: usize,
    tx: Sender<Event>,
}
impl SenderUI {
    fn send(&self, msg: Event) {
        if self.tx.send(msg).is_ok() {
            unsafe {
                PostMessageW(self.hwnd as HWND, WAKE, 0, 0);
            }
        }
    }
}
struct App {
    hwnd: HWND,
    tx: SenderUI,
    rx: Receiver<Event>,
    cfg: Config,
    slots: Vec<Slot>,
    seq: u64,
    near: Vec<Found>,
    scanning: bool,
    last_scan: u64,
    scan_count: usize,
    dpi: i32,
    theme: Theme,
    page: Page,
    video: Option<camera::Session>,
    wall: Option<wall::Grid>,
    diagnostics_origin: Page,
    camera_origin: Page,
    camera_offset: usize,
    #[cfg(feature = "pairing")]
    transfer: transfer::Panel,
    offset: usize,
    history: Vec<String>,
    report: Vec<diagnostics::Row>,
    memory_only: bool,
    sort_open: bool,
    hover: Option<Action>,
    alarm_press: Option<Action>,
    hits: Vec<(RECT, Action)>,
    edits: Vec<HWND>,
    input_font: HFONT,
    edit_brush: HBRUSH,
    error: String,
    muted: u64,
    startup: bool,
    tray_hover: tray_hover::Hover,
    tray_rank: u8,
    tray_ready: bool,
    taskbar: u32,

    ignore_click_until: u64,
    asking: bool,
    card: drill::Card,
    audit_until: u64,
}
impl App {
    fn new(hwnd: HWND, cfg: Config) -> Self {
        let (tx, rx) = mpsc::channel();
        let theme = Theme::get(is_dark());
        Self {
            hwnd,
            tx: SenderUI {
                hwnd: hwnd as usize,
                tx,
            },
            rx,
            cfg,
            slots: vec![],
            seq: 0,
            near: vec![],
            scanning: false,
            last_scan: 0,
            scan_count: 0,
            dpi: 96,
            theme,
            page: Home,
            video: None,
            wall: None,
            diagnostics_origin: Options,
            camera_origin: Home,
            camera_offset: 0,
            #[cfg(feature = "pairing")]
            transfer: Default::default(),
            offset: 0,
            history: vec![],
            report: vec![],
            memory_only: false,
            sort_open: false,
            hover: None,
            alarm_press: None,
            hits: vec![],
            edits: vec![],
            input_font: null_mut(),
            edit_brush: unsafe { CreateSolidBrush(bgr(theme.dim)) },
            error: String::new(),
            muted: 0,
            startup: !cfg!(any(
                test,
                feature = "simulation",
                feature = "lab",
                feature = "scan"
            )) && store::startup(),
            tray_hover: Default::default(),
            tray_rank: 0,
            tray_ready: false,
            taskbar: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },

            ignore_click_until: 0,
            asking: false,
            card: Default::default(),
            audit_until: 0,
        }
    }
    fn start(&mut self, i: usize) {
        if cfg!(any(
            feature = "simulation",
            feature = "lab",
            feature = "scan"
        )) {
            return;
        }
        self.seq += 1;
        let id = self.seq;
        let tx = self.tx.clone();
        let d = self.cfg.devices[i].clone();
        let pending = self
            .slots
            .get(i)
            .map(|s| s.monitor.value.pending_alarms())
            .unwrap_or_default();
        let stop = mqtt::spawn(d, pending, move |v| tx.send(Event::Status(id, v)));
        if i == self.slots.len() {
            self.slots.push(Slot {
                id,
                monitor: Monitor::default(),
                stop,
            })
        } else {
            let mut monitor = std::mem::take(&mut self.slots[i].monitor);
            monitor.disconnect(String::new(), now());
            self.slots[i] = Slot { id, monitor, stop }
        }
    }
    fn scan(&mut self) {
        if cfg!(any(
            feature = "simulation",
            feature = "lab",
            feature = "scan"
        )) {
            return;
        }
        if self.scanning {
            return;
        }
        self.scanning = true;
        self.last_scan = now();
        self.near.clear();
        self.offset = 0;
        self.hits.clear();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let n = discovery::scan(15, |d| tx.send(Event::Seen(d)));
            tx.send(Event::Done(n));
        });
        self.refresh()
    }
    fn receive(&mut self) {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                #[cfg(any(feature = "simulation", feature = "lab"))]
                Event::Transfer(id, event) => self.pair_event(id, event),
                Event::Seen(d) => {
                    if let Some(i) = self.cfg.devices.iter().position(|v| v.sn == d.sn) {
                        if self.cfg.devices[i].ip != d.ip && !self.slots[i].monitor.online() {
                            // Confirm the newly advertised IP by TLS before updating credentials' destination.
                            let tx = self.tx.clone();
                            let id = self.slots[i].id;
                            thread::spawn(move || {
                                if tls::connect(d.ip, &d.sn).is_ok() {
                                    tx.send(Event::Address(id, d))
                                }
                            });
                        }
                    } else if !self.near.iter().any(|v| v.sn == d.sn) {
                        self.near.push(d);
                        changed = true
                    }
                }
                Event::Address(id, d) => {
                    if let Some(i) = self.slots.iter().position(|v| v.id == id) {
                        self.cfg.devices[i].ip = d.ip;
                        if store::save(&self.cfg).is_err() {
                            self.error = "无法保存设备地址".into()
                        }
                        self.start(i);
                        changed = true;
                    }
                }
                Event::Done(count) => {
                    record_diag(if count == 0 {
                        Diag::DiscoveryEmpty
                    } else {
                        Diag::DiscoveryOk
                    });
                    self.scan_count = count;
                    self.scanning = false;
                    changed = true
                }
                Event::Status(id, msg) => {
                    let Some(i) = self.slots.iter().position(|v| v.id == id) else {
                        continue;
                    };
                    let m = &mut self.slots[i].monitor;
                    match msg {
                        Ok(r) => {
                            if !m.online() {
                                record_diag(Diag::Connected);
                            }
                            changed |= !m.online() || m.value != r;
                            let events = m.ingest(r, now());
                            // A timed or newly identified occurrence may reuse the same readings.
                            changed |= !events.is_empty();
                            for n in events {
                                self.notify(i, n)
                            }
                        }
                        Err(s) => {
                            let was = m.online();
                            if was || m.reason != s {
                                record_diag(if s.contains("访问码") || s.contains("授权") {
                                    Diag::Permission
                                } else if s.contains("证书") {
                                    Diag::Certificate
                                } else if s.contains("超时") || s.contains("未收到") {
                                    Diag::NoReport
                                } else {
                                    Diag::Disconnected
                                });
                            }
                            changed |= was || m.reason != s;
                            m.disconnect(s, now());
                            if was {
                                self.notify(i, Notice::Log("连接中断"))
                            }
                        }
                    }
                }
            }
        }
        if changed {
            self.tray(false);
            self.refresh()
        }
    }
    fn notify(&mut self, i: usize, event: Notice) {
        let d = &self.cfg.devices[i];
        let m = &self.slots[i].monitor;
        let warning = event == Notice::Problem;
        let name = match event {
            Notice::Maintenance => {
                let _ = store::log(&format!(
                    "{} · 保养提醒  {}",
                    d.name,
                    status::explain(&m.value.maintenance().join(" "))
                ));
                if self.page == History {
                    self.history = store::history()
                }
                return;
            }
            Notice::Problem => m.label(),
            Notice::Recovered => "告警已解除",
            Notice::Complete => "打印完成",
            Notice::Log(s) => s,
        };
        let msg = if warning {
            let codes = m
                .alarms
                .iter()
                .filter(|a| !a.handled)
                .map(|a| status::explain(&a.code))
                .collect::<Vec<_>>();
            format!("{}\n{}", codes.join(" / "), m.value.context())
        } else if m.value.file.is_empty() {
            String::from("点击查看设备状态")
        } else {
            m.value.file.clone()
        };
        let title = format!("{} · {}", d.name, name);
        let _ = store::log(&if warning {
            format!("{title}  {msg}")
        } else {
            title.clone()
        });
        if self.page == History {
            self.history = store::history()
        }
        if matches!(event, Notice::Log(_)) || event == Notice::Complete && !self.cfg.completion {
            return;
        }
        let card = drill::Card::from_monitor(m, Some((i, self.slots[i].id)), title, warning);
        self.present(card);
    }
    fn tick(&mut self) {
        let t = now();
        if !self.tray_ready {
            self.tray(true)
        }
        if self.audit_until > 0 && t >= self.audit_until {
            self.audit();
        }
        if matches!(self.page, Detail(_) | Metrics(_) | Health(_) | Fields(_)) {
            self.refresh()
        }

        if self.muted > 0 && self.muted <= t {
            self.muted = 0;
            self.refresh()
        }
        for i in 0..self.slots.len() {
            let m = &mut self.slots[i].monitor;
            if m.online() && m.value.active() && m.last.is_some_and(|last| t >= last + 30) {
                record_diag(Diag::NoReport);
                m.disconnect("状态长时间未更新，正在等待重连".into(), m.last.unwrap_or(t));
            }
            if let Some(n) = m.tick(t, self.cfg.repeat) {
                self.notify(i, n);
                self.tray(false);
                self.refresh()
            }
        }
        if !self.scanning
            && !matches!(self.page, Edit(_))
            && t >= self.last_scan + 120
            && self.slots.iter().any(|s| s.monitor.down.is_some())
        {
            self.scan()
        }
    }
    // Only sort display indices. Slots, selected camera, credentials and export ordinals
    // must always refer to the same printer, even during a status change.
    fn sorted_printers(&self) -> Vec<usize> {
        let mut ids: Vec<_> = (0..self.slots.len()).collect();
        if ids.len() < 2 {
            return ids;
        }
        let names: Vec<_> = ids
            .iter()
            .map(|&i| wide(&self.cfg.devices[i].name))
            .collect();
        ids.sort_by(|&i, &j| {
            let priority = if self.cfg.sort_by_name {
                std::cmp::Ordering::Equal
            } else {
                self.slots[j]
                    .monitor
                    .rank()
                    .cmp(&self.slots[i].monitor.rank())
            };
            priority.then_with(|| {
                unsafe { StrCmpLogicalW(names[i].as_ptr(), names[j].as_ptr()) }.cmp(&0)
            })
        });
        ids
    }
    fn ids(&self) -> Vec<usize> {
        let mut ids = if self.page == Home {
            self.sorted_printers()
        } else {
            (0..self.slots.len()).collect()
        };
        ids.extend((0..self.near.len()).map(|i| i + NEAR));
        ids
    }
    fn go(&mut self, p: Page) {
        #[cfg(feature = "pairing")]
        if matches!(self.page, FromPhone | ToPhone) {
            self.end_pair();
        }

        if p == Diagnostics && self.page != Diagnostics {
            self.diagnostics_origin = match self.page {
                History => History,
                #[cfg(feature = "pairing")]
                ToPhone | FromPhone => Devices,
                _ => Options,
            };
        }
        // Reconnecting must keep the original entry point.
        if let Camera(i) = p
            && self.page != p
        {
            self.camera_origin = if self.page == Detail(i) {
                Detail(i)
            } else {
                Home
            };
            self.camera_offset = if self.page == Home { self.offset } else { 0 };
        }
        let leaving_wall = self.page == Wall && p != Wall;
        let restoring_home = p == Home
            && (leaving_wall || matches!(self.page, Camera(_)) && self.camera_origin == Home);
        if leaving_wall {
            self.close_grid();
        }
        self.video.take();
        if let Camera(i) = p
            && !cfg!(any(
                feature = "simulation",
                feature = "lab",
                feature = "scan"
            ))
        {
            self.video = Some(camera::Session::start(
                self.cfg.devices[i].clone(),
                self.hwnd,
            ));
        }
        let expand = self.page == Mini && p != Mini && self.visible();
        if self.page == Mini && p != Mini {
            unsafe {
                KillTimer(self.hwnd, 2);
            }
        }
        self.clear_edits();
        self.alarm_press = None;
        self.page = p;
        self.offset = if restoring_home {
            self.camera_offset
                .min(self.ids().len().saturating_sub(1) / STEP * STEP)
        } else {
            0
        };
        self.sort_open = false;
        self.hover = None;
        self.error.clear();
        self.asking = false;
        self.hits.clear();
        if p == Diagnostics {
            (self.report, self.memory_only) = diagnostics::snapshot()
        } else if !self.report.is_empty() {
            self.report = Vec::new();
        }
        if p == History {
            self.history = store::history()
        } else if !matches!(p, Record(_)) {
            self.history.clear()
        }
        if expand || (leaving_wall && self.visible()) {
            self.show(true)
        }
        #[cfg(feature = "pairing")]
        if matches!(p, FromPhone | ToPhone) {
            self.open_pair();
        }
        if let Edit(i) = p {
            self.create_edits(i)
        }
        self.refresh()
    }
    fn save_device(&mut self, i: usize) {
        let fields: Vec<String> = self.edits.iter().map(|&h| read_edit(h)).collect();
        if fields.len() != 4 {
            return;
        }
        let [name, ip, sn, pass] = &fields[..] else {
            return;
        };
        let sn = sn.to_uppercase();
        let ip = ip.parse().ok().filter(|a| discovery::local(*a));
        let bad = if name.is_empty() {
            "请输入设备名称"
        } else if ip.is_none() {
            "请填写局域网 IPv4 地址"
        } else if !discovery::serial(&sn) {
            "请核对机身序列号 SN"
        } else if self
            .cfg
            .devices
            .iter()
            .enumerate()
            .any(|(n, d)| n != i && d.sn == sn)
        {
            "这台设备已添加，请直接编辑"
        } else if !(pass.is_empty() && i < NEAR) && !(pass.len() == 8 && pass.is_ascii()) {
            "需要打印机屏幕上的 8 位访问码"
        } else {
            ""
        };
        if !bad.is_empty() {
            self.error = bad.into();
            self.refresh();
            return;
        }
        let protected = if pass.is_empty() {
            self.cfg.devices[i].protected.clone()
        } else {
            let Ok(p) = store::crypt(pass.as_bytes(), true) else {
                self.error = "Windows 账户加密失败".into();
                self.refresh();
                return;
            };
            p
        };
        let model = self
            .near
            .iter()
            .find(|d| d.sn == sn)
            .map(|d| d.model.clone())
            .unwrap_or_else(|| discovery::model("", &sn));
        let device = Device {
            name: name.clone(),
            ip: ip.unwrap(),
            sn: sn.clone(),
            protected,
            model,
        };
        let mut cfg = self.cfg.clone();
        let idx = if i < NEAR {
            cfg.devices[i] = device;
            i
        } else {
            cfg.devices.push(device);
            cfg.devices.len() - 1
        };
        if store::save(&cfg).is_err() {
            self.error = "无法写入本机配置，请检查目录权限".into();
            self.refresh();
            return;
        }
        self.near.retain(|d| d.sn != sn);
        if i < NEAR && self.cfg.devices[i].sn != sn {
            // Replacing a device must not seed it with the previous one's alarms.
            self.slots[i].monitor = Monitor::default();
        }
        self.cfg = cfg;
        self.start(idx);
        self.go(Home);
        self.tray(false);
    }
    fn option(&self, index: usize) -> bool {
        match index {
            0 => self.startup,
            1 => self.cfg.sound,
            2 => self.cfg.completion,
            3 => self.cfg.repeat,
            _ => self.cfg.popup,
        }
    }
    fn toggle(&mut self, index: usize) {
        self.error.clear();
        if index == 0 {
            if store::set_startup(!self.startup).is_err() {
                self.error = "Windows 未允许更改登录启动项".into()
            }
            self.startup = store::startup()
        } else {
            let mut c = self.cfg.clone();
            match index {
                1 => c.sound = !c.sound,
                2 => c.completion = !c.completion,
                3 => c.repeat = !c.repeat,
                _ => c.popup = !c.popup,
            }
            if store::save(&c).is_ok() {
                self.cfg = c
            } else {
                self.error = "设置保存失败".into()
            }
        }
        self.refresh()
    }
    fn current_alarm(&self, index: usize) -> Option<AlarmRef> {
        let slot = self.slots.get(index)?;
        let m = &slot.monitor;
        let alarm = m.current()?;
        (!alarm.handled && (m.online() || alarm.connection())).then_some(AlarmRef {
            index,
            slot: slot.id,
            occurrence: alarm.id,
        })
    }
    fn shown_alarm(&self, index: usize) -> Option<AlarmRef> {
        match self.page {
            Detail(i) if i == index => self.current_alarm(i),
            Health(i) if i == index => {
                let pages = self.health_pages(i);
                pages.get(self.offset.min(pages.len().saturating_sub(1)))?.2
            }
            _ => None,
        }
    }
    fn read_shown(&mut self, r: AlarmRef) {
        if self.shown_alarm(r.index) == Some(r) {
            self.slots[r.index].monitor.read(r.occurrence);
            self.refresh()
        }
    }
    fn act(&mut self, a: Action) {
        #[cfg(any(feature = "simulation", feature = "lab", feature = "scan"))]
        if !matches!(
            a,
            Go(FromPhone | ToPhone | Devices) | Pair(_) | Hide | Exit | Back | Move(_)
        ) {
            return;
        }
        #[cfg(any(feature = "simulation", feature = "lab", feature = "scan"))]
        if a == Back && self.page == Devices {
            self.act(Exit);
            return;
        }
        match a {
            #[cfg(feature = "pairing")]
            Pair(cmd) => self.pair_action(cmd),
            AllCameras => self.open_grid(),
            FocusFeed(i) => self.focus_grid(Some(i)),
            RetryFeed(i) => self.retry_feed(i),
            StepFeed(delta) => self.grid_step(delta),
            FitVideo => self.grid_fit(),
            ExitFocus => self.grid_back(),
            WallBar => self.grid_mouse(),
            Back if self.page == Wall => self.grid_back(),
            Go(p) => self.go(p),
            Back => self.go(match self.page {
                #[cfg(feature = "pairing")]
                FromPhone | ToPhone => Devices,
                Edit(_) => Devices,
                Camera(_) => self.camera_origin,
                Metrics(i) | Fields(i) | Health(i) => Detail(i),
                Record(_) => History,
                Diagnostics => self.diagnostics_origin,
                _ => Home,
            }),
            Scan => {
                self.offset = 0;
                self.scan()
            }
            Save => {
                if let Edit(i) = self.page {
                    self.save_device(i)
                }
            }
            Hide => self.hide(),
            Exit => unsafe { PostQuitMessage(0) },
            Remove => {
                if let Edit(i) = self.page {
                    if !self.asking {
                        self.asking = true;
                        self.refresh();
                        return;
                    }
                    if i >= self.slots.len() {
                        return;
                    }
                    let mut cfg = self.cfg.clone();
                    cfg.devices.remove(i);
                    if store::save(&cfg).is_err() {
                        self.error = "移除失败，无法写入配置".into();
                        self.refresh();
                        return;
                    }
                    self.slots.remove(i);
                    self.cfg = cfg;
                    self.go(Devices);
                    self.tray(false);
                    self.scan();
                }
            }
            CopyDiagnostics if self.page == Diagnostics => {
                self.asking = false;
                self.error = if diagnostics::copy(self.hwnd, &self.report) {
                    "已复制诊断记录，请检查后再分享"
                } else {
                    "剪贴板不可用，请重试"
                }
                .into();
                self.refresh()
            }
            ClearDiagnostics if self.page == Diagnostics => {
                if self.asking {
                    self.asking = false;
                    if diagnostics::clear() {
                        self.report.clear();
                        self.offset = 0;
                        self.memory_only = false;
                        self.hits.clear();
                        self.error = "已清空本机诊断，打印事件仍保留".into()
                    } else {
                        self.error = "清空失败，请检查本机写入权限".into()
                    }
                } else {
                    self.asking = true;
                    self.error.clear();
                }
                self.refresh()
            }
            CopyDiagnostics | ClearDiagnostics => {}
            SortMenu => {
                self.sort_open = self.page == Home && !self.sort_open;
                self.hover = None;
                self.hits.clear();
                self.refresh()
            }
            SortByName(by_name) => {
                self.sort_open = false;
                self.hover = None;
                self.hits.clear();
                self.refresh();
                if self.page != Home || by_name == self.cfg.sort_by_name {
                    return;
                }
                let mut cfg = self.cfg.clone();
                cfg.sort_by_name = by_name;
                if store::save_checked(&cfg, || {
                    if store::load()? != self.cfg {
                        return Err(std::io::Error::other("settings changed"));
                    }
                    Ok(())
                })
                .is_ok()
                {
                    self.cfg = cfg;
                    self.offset = 0;
                    self.error.clear();
                    self.hits.clear();
                    self.tray(false);
                } else {
                    self.error = "未能保存排序，已保留原顺序".into();
                }
                self.refresh()
            }
            Switch(i) => self.toggle(i),
            Move(n) => {
                let (len, step) = match self.page {
                    History => (self.history.len(), 8),
                    Diagnostics => (self.report.len(), diagnostics::PER_PAGE),
                    Metrics(i) => (self.metrics(i).len(), 9),
                    Fields(i) => (self.slots[i].monitor.value.live.other.len(), 9),
                    Health(i) => (self.health_pages(i).len(), 1),
                    Record(i) => (self.record_pages(i).len(), 1),
                    _ => (self.ids().len(), STEP),
                };
                let old = self.offset;
                self.offset = (self.offset as i32 + n * step as i32).max(0) as usize;
                self.offset = self.offset.min(len.saturating_sub(1) / step * step);
                if let Health(i) = self.page
                    && old != self.offset
                    && let Some(r) = self.shown_alarm(i)
                {
                    self.read_shown(r);
                }
                self.refresh()
            }
            Mute => {
                self.muted = if self.muted > now() { 0 } else { now() + 1800 };
                self.refresh()
            }
            OpenAlarm(r) => {
                // A notification can outlive its slot, or a clear and recurrence.
                if !matches!(self.page, Home | Mini)
                    || self.current_alarm(r.index) != Some(r)
                    || (self.page == Mini
                        && (self.card.open_action() != a
                            || self.slots.iter().filter(|s| s.monitor.severity > 0).count() != 1))
                {
                    self.go(Home);
                    return;
                }
                self.go(Detail(r.index));
                self.read_shown(r);
            }
            Inspect(r) => {
                if self.page == Detail(r.index)
                    && self.current_alarm(r.index) == Some(r)
                    && let Some(page) = self
                        .health_pages(r.index)
                        .iter()
                        .position(|row| row.2 == Some(r))
                {
                    self.go(Health(r.index));
                    self.offset = page;
                    self.read_shown(r);
                }
            }
            ReadAlarm(r) => self.read_shown(r),
            Handle(r) => {
                if self.shown_alarm(r.index) != Some(r) {
                    return;
                }
                let m = &mut self.slots[r.index].monitor;
                if m.handle(r.occurrence) {
                    #[cfg(not(test))]
                    if let Some(alarm) = m.alarms.iter().find(|v| v.id == r.occurrence) {
                        let _ = store::log(&format!(
                            "{} · 本机已处理，待设备确认  {}",
                            self.cfg.devices[r.index].name,
                            status::explain(&alarm.code)
                        ));
                    }
                    self.hits.clear();
                    if !self.hwnd.is_null() {
                        self.tray(false);
                    }
                    self.refresh();
                }
            }
            Snooze(r) => {
                if self.cfg.repeat
                    && self.shown_alarm(r.index) == Some(r)
                    && self.slots[r.index].monitor.snooze(r.occurrence, now())
                {
                    self.go(Home);
                }
            }
            Retry(i) => {
                self.start(i);
                self.tray(false);
                self.refresh()
            }
            Test => self.test_alert(),
        }
    }
}
fn main() {
    win::run()
}
#[cfg(test)]
mod preview;
