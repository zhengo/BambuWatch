//! PD3 supports both directions by explicit invitation. PD2 is export only. BWPair/1 stays isolated.
#[cfg(any(feature = "simulation", feature = "lab"))]
mod channel;
#[cfg(any(feature = "lab", all(test, feature = "simulation")))]
mod lab;
#[cfg(any(feature = "simulation", feature = "lab"))]
mod model;
#[cfg(any(feature = "simulation", feature = "lab"))]
mod wire;
#[cfg(all(feature = "simulation", feature = "lab"))]
compile_error!("Select either simulation or lab, not both");
#[cfg(any(feature = "simulation", all(test, feature = "lab")))]
mod mock;
#[cfg(any(feature = "simulation", feature = "lab"))]
mod network;
#[cfg(all(feature = "scan", any(feature = "simulation", feature = "lab")))]
compile_error!("Build the isolated scan preview separately.");
#[cfg(not(feature = "scan"))]
mod pd2;
mod qr;
mod scope;
#[cfg(all(test, any(feature = "lab", feature = "simulation")))]
mod tests;
#[cfg(any(feature = "lab", feature = "simulation"))]
mod ui;
#[cfg(not(any(feature = "lab", feature = "simulation")))]
#[path = "scan/mod.rs"]
mod ui;
#[cfg(feature = "scan")]
pub use ui::simulation_config;
pub use ui::{Action as PairAction, Panel};
#[cfg(feature = "simulation")]
pub fn simulation_config() -> Config {
    mock::original()
}
#[cfg(feature = "lab")]
pub fn simulation_config() -> Config {
    lab::original()
}
#[cfg(any(feature = "simulation", feature = "lab"))]
use crate::{Config, Event, SenderUI};
#[cfg(any(feature = "simulation", feature = "lab"))]
use model::{Plan, Prepared, Scope};
#[cfg(any(feature = "simulation", feature = "lab"))]
use std::{
    io::{Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(any(feature = "simulation", feature = "lab"))]
use wire::*;
#[cfg(not(feature = "scan"))]
type Result<T> = std::result::Result<T, Fault>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(feature = "simulation", feature = "lab")), allow(dead_code))]
pub enum Fault {
    Privacy,
    Code,
    Empty,
    Cancelled,
    Expired,
    Invalid,
    Conflict,
    Save,
    Auth,
    Tls,
    Connection,
    NoPeer,
    #[cfg_attr(all(feature = "simulation", not(test)), allow(dead_code))]
    Ambiguous,
    Network,
}
use std::io;
impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Self {
        Self::Connection
    }
}
#[cfg(any(feature = "lab", feature = "simulation"))]
impl Fault {
    fn message(self) -> &'static str {
        match self {
            Self::Privacy => "无法启用配对页面保护，请在本机桌面重试",
            Self::Code => "请填写手机上完整的 12 位配对码",
            Self::Empty => "请至少选择一台设备",
            Self::Cancelled => "本次配对已取消",
            Self::Expired => "配对已超时，请在手机重新生成配对码",
            Self::Invalid => "收到的资料不符合约定，未导入",
            Self::Conflict => "设备配置或地址有冲突，请重新核对",
            Self::Save => "无法安全保存到当前 Windows 账户",
            Self::Auth => "配对码或身份核验失败，请重新配对",
            Self::Tls => "未能建立受保护的连接",
            Self::Connection => "连接已中断，请在手机重新发起",
            Self::NoPeer => "未找到手机，请检查同一网络及本地网络权限",
            Self::Ambiguous => "发现多部匹配的手机，请刷新配对码",
            Self::Network => "网络不可用或已改变，请确认公司内网",
        }
    }
}
#[cfg(any(feature = "simulation", feature = "lab"))]
pub enum Progress {
    Preview(Box<Plan>, String),
    Phone,
    Save(Box<Prepared>),
    End(Result<()>),
}
#[cfg(any(feature = "simulation", feature = "lab"))]
enum Command {
    Accept(Box<Plan>),
    Saved(Result<()>),
}
#[cfg(any(feature = "simulation", feature = "lab"))]
struct Gate {
    closed: AtomicBool,
    auth: AtomicBool,
    #[cfg(any(feature = "simulation", test))]
    phone: AtomicBool,
    #[cfg(any(feature = "simulation", test))]
    mock_display: std::sync::Mutex<String>,
    start: Instant,
    until: Instant,
    scope: Scope,
}
#[cfg(any(feature = "simulation", feature = "lab"))]
impl Gate {
    fn new(scope: Scope) -> Self {
        let start = Instant::now();
        Self {
            closed: AtomicBool::new(false),
            auth: AtomicBool::new(false),
            #[cfg(any(feature = "simulation", test))]
            phone: AtomicBool::new(false),
            #[cfg(any(feature = "simulation", test))]
            mock_display: Default::default(),
            start,
            until: start + Duration::from_secs(120),
            scope,
        }
    }
    fn check(&self) -> Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(Fault::Cancelled);
        }
        if Instant::now() >= self.until
            || (!self.auth.load(Ordering::Acquire)
                && self.start.elapsed() >= Duration::from_secs(10))
        {
            return Err(Fault::Expired);
        }
        Ok(())
    }
    fn current(&self) -> Result<()> {
        self.check()?;
        if !network::available(self.scope) {
            return Err(Fault::Network);
        }
        Ok(())
    }
    fn wait(&self, rx: &Receiver<Command>) -> Result<Command> {
        loop {
            self.check()?;
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(msg) => {
                    self.current()?;
                    return Ok(msg);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Fault::Cancelled),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}
#[cfg(any(feature = "simulation", feature = "lab"))]
struct Job {
    gate: Arc<Gate>,
    tx: Sender<Command>,
}
#[cfg(any(feature = "simulation", feature = "lab"))]
impl Drop for Job {
    fn drop(&mut self) {
        self.gate.closed.store(true, Ordering::Release);
    }
}
#[cfg(any(feature = "simulation", feature = "lab"))]
impl Job {
    fn begin(
        scope: Scope,
        hint: [u8; 4],
        pin: Pin,
        original: Config,
        ui: SenderUI,
        id: u64,
    ) -> Self {
        let gate = Arc::new(Gate::new(scope));
        let g = gate.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let progress = |v| ui.send(Event::Transfer(id, v));
            let result = (|| {
                g.current()?;
                #[cfg(any(feature = "simulation", test))]
                let (socket, sid) = mock::simulated(g.clone(), hint)?;
                #[cfg(not(any(feature = "simulation", test)))]
                let (socket, sid) = network::connect(g.clone(), hint)?;
                receive(
                    socket,
                    Auth { sid, hint, pin },
                    original,
                    &g,
                    &rx,
                    &progress,
                )
            })();
            progress(Progress::End(if let Err(f) = g.check() {
                Err(f)
            } else {
                result
            }));
        });
        Self { gate, tx }
    }
}
#[cfg(any(feature = "simulation", feature = "lab"))]
fn receive(
    socket: impl Read + Write,
    auth: Auth,
    original: Config,
    g: &Gate,
    rx: &Receiver<Command>,
    notify: impl Fn(Progress),
) -> Result<()> {
    let sid = hex(&auth.sid);
    let (mut stream, display) = channel::connect(socket, auth)?;
    g.current()?;
    g.auth.store(true, Ordering::Release);
    let offer: Offer = read(&mut stream, &sid, 4, "offer")?;
    g.current()?;
    #[cfg(feature = "lab")]
    let plan = if cfg!(test) && g.scope.index == 0 {
        Plan::new(offer, original, g.scope)?
    } else {
        lab::review(offer, original)?
    };
    #[cfg(not(feature = "lab"))]
    let plan = Plan::new(offer, original, g.scope)?;
    notify(Progress::Preview(Box::new(plan), display));
    let Command::Accept(chosen) = g.wait(rx)? else {
        return Err(Fault::Cancelled);
    };
    let selected = chosen.selected()?;
    send(&mut stream, &sid, 5, "accept", &selected)?;
    notify(Progress::Phone);
    let grant: Grant = read(&mut stream, &sid, 6, "grant")?;
    g.current()?;
    #[cfg(feature = "lab")]
    if !cfg!(test) || g.scope.index != 0 {
        lab::validate(&grant)?;
    }
    let batch = chosen.prepare(grant)?;
    let counts = batch.result.clone();
    notify(Progress::Save(Box::new(batch)));
    let Command::Saved(status) = g.wait(rx)? else {
        return Err(Fault::Cancelled);
    };
    if let Err(f) = status {
        let _ = send(
            &mut stream,
            &sid,
            7,
            "error",
            &Reject {
                reason: if f == Fault::Save {
                    "saveFailed"
                } else {
                    "conflict"
                }
                .into(),
            },
        );
        return Err(f);
    }
    send(&mut stream, &sid, 7, "result", &counts)?;
    stream.conn.send_close_notify();
    let _ = stream.flush();
    Ok(())
}
