#![windows_subsystem = "windows"]
mod camera;
mod decoder;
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
    Edit(usize),
    Options,
    History,
    Detail(usize),
    Camera(usize),
    Metrics(usize),
    Health(usize),
    Fields(usize),
    Record(usize),
    Mini,
}
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Action {
    Go(Page),
    Scan,
    Hide,
    Back,
    Save,
    Remove,
    Test,
    Switch(usize),
    Move(i32),
    Mute,
    Ack(usize),
    Snooze(usize),
    Retry(usize),
    Exit,
}
use Action::*;
use Page::*;
enum Event {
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
    offset: usize,
    history: Vec<String>,
    hover: Option<Action>,
    hits: Vec<(RECT, Action)>,
    edits: Vec<HWND>,
    input_font: HFONT,
    edit_brush: HBRUSH,
    error: String,
    muted: u64,
    startup: bool,
    tray_text: String,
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
            offset: 0,
            history: vec![],
            hover: None,
            hits: vec![],
            edits: vec![],
            input_font: null_mut(),
            edit_brush: unsafe { CreateSolidBrush(bgr(theme.dim)) },
            error: String::new(),
            muted: 0,
            startup: store::startup(),
            tray_text: String::new(),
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
        self.seq += 1;
        let id = self.seq;
        let tx = self.tx.clone();
        let d = self.cfg.devices[i].clone();
        let stop = mqtt::spawn(d, move |v| tx.send(Event::Status(id, v)));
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
                            changed |= !m.online() || m.value != r;
                            let events = m.ingest(r, now());
                            for n in events {
                                self.notify(i, n)
                            }
                        }
                        Err(s) => {
                            let was = m.online();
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
            format!("{}\n{}", m.detail, m.value.context())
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
        let card = drill::Card::from_monitor(&self.slots[i].monitor, Some(i), title, warning);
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
    fn ids(&self) -> Vec<usize> {
        let mut ids: Vec<_> = (0..self.slots.len()).collect();
        if self.page == Home {
            ids.sort_by_key(|&i| std::cmp::Reverse(self.slots[i].monitor.rank()))
        }
        ids.extend((0..self.near.len()).map(|i| i + NEAR));
        ids
    }
    fn go(&mut self, p: Page) {
        self.video.take();
        if let Camera(i) = p {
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
        self.page = p;
        self.offset = 0;
        self.hover = None;
        self.error.clear();
        self.asking = false;
        self.hits.clear();
        if p == History {
            self.history = store::history()
        } else if !matches!(p, Record(_)) {
            self.history.clear()
        }
        if expand {
            self.show(true)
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
    fn act(&mut self, a: Action) {
        match a {
            Go(p) => self.go(p),
            Back => self.go(match self.page {
                Edit(_) => Devices,
                Camera(i) | Metrics(i) | Fields(i) | Health(i) => Detail(i),
                Record(_) => History,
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
            Switch(i) => self.toggle(i),
            Move(n) => {
                let (len, step) = match self.page {
                    History => (self.history.len(), 8),
                    Metrics(i) => (self.metrics(i).len(), 9),
                    Fields(i) => (self.slots[i].monitor.value.live.other.len(), 9),
                    Health(i) => (self.health_pages(i).len(), 1),
                    Record(i) => (self.record_pages(i).len(), 1),
                    _ => (self.ids().len(), STEP),
                };
                self.offset = (self.offset as i32 + n * step as i32).max(0) as usize;
                self.offset = self.offset.min(len.saturating_sub(1) / step * step);
                self.refresh()
            }
            Mute => {
                self.muted = if self.muted > now() { 0 } else { now() + 1800 };
                self.refresh()
            }
            Ack(i) => {
                self.slots[i].monitor.ack();
                self.go(Home)
            }
            Snooze(i) => {
                let m = &mut self.slots[i].monitor;
                m.next = Some(now() + 300);
                m.acknowledged = false;
                self.go(Home)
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
