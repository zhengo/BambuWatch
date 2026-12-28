//! Separate from printer events. There is deliberately no free-text logging API.
use crate::store;
use serde::{Deserialize, Serialize};
use std::{fmt::Write, fs, io, sync::Mutex};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{DataExchange::*, Memory::*},
};

const LIMIT: usize = 100;
pub const PER_PAGE: usize = 6;
const ENABLED: bool = !cfg!(any(
    test,
    feature = "simulation",
    feature = "scan",
    feature = "lab"
));

macro_rules! event_codes {
    ($($key:ident => ($id:literal,$label:literal)),* $(,)?)=>{
        #[derive(Debug,Copy,Clone,Serialize,Deserialize,PartialEq,Eq)]
        pub enum Code {$($key),*}
        impl Code {
            pub fn label(self)->(&'static str,&'static str){
                match self {$(Self::$key => ($id,$label)),*}
            }
        }
    }
}
event_codes! {
    Started=>("APP","竹哨已启动"),
    DiscoveryEmpty=>("SCAN-0","局域网发现结束，未找到设备"),
    DiscoveryOk=>("SCAN-1","已发现局域网设备"),
    Connected=>("MON-1","已收到打印机状态"),
    Disconnected=>("MON-2","监控连接中断或无法建立"),
    Permission=>("MON-3","监控连接未获授权"),
    Certificate=>("MON-4","监控证书或加密连接验证失败"),
    NoReport=>("MON-5","未收到状态或心跳超时"),
    VideoStart=>("CAM-1","正在连接实时画面"),
    VideoReady=>("CAM-2","已显示首帧"),
    VideoError=>("CAM-3","视频连接或数据异常"),
    VideoDecode=>("CAM-4","视频解码失败"),
    VideoEmpty=>("CAM-5","未收到可播放的画面"),
    VideoAuth=>("CAM-6","视频连接未获授权"),
    VideoStop=>("CAM-7","已关闭视频会话"),
    NoInterface=>("NET-0","未发现可用内网网卡"),
    Invitation=>("QR","已生成扫码邀请，等待手机直连"),
    PeerRejected=>("NET-1","来访连接与所选网段或回程网卡不符"),
    PeerConnected=>("NET-2","收到同网段连接"),
    Network=>("NET-3","内网网卡、回程路由或监听异常"),
    Secure=>("TLS","已建立加密连接"),
    BadTls=>("TLS-1","加密握手或身份校验失败"),
    Pending=>("WAIT","手机请求已验证，等待电脑允许"),
    Allow=>("ALLOW","用户已允许本次导入"),
    Refused=>("DENY","用户拒绝导入"),
    Sent=>("GRANT","已加密发送，等待手机回执"),
    Receiving=>("RX-1","已生成从手机接收的邀请"),
    WaitingGrant=>("RX-2","接收请求已验证，等待手机确认发送"),
    Imported=>("RX-3","电脑已完成导入，已有设备保持不变"),
    SaveFailed=>("RX-4","电脑加密或保存失败，未导入"),
    Changed=>("RX-5","电脑的设备或设置已变化，请重新发起"),
    IncomingConflict=>("RX-6","重复设备或地址冲突，电脑未导入"),
    ReplyLost=>("RX-7","电脑已完成导入，未能向手机发送结果"),
    Done=>("DONE","手机已确认导入结果"),
    NoReceipt=>("END-1","未收到有效回执，请在手机核实"),
    Expired=>("END-2","本轮扫码邀请已过期"),
    Cancelled=>("END-3","已取消或关闭配对页面"),
    Lost=>("END-4","手机连接已中断"),
    Invalid=>("END-5","配对请求或消息格式无效"),
    Conflict=>("END-6","设备地址冲突，手机未导入"),
    DataError=>("END-7","所选记录变化或本机解密失败"),
    Privacy=>("END-8","配对窗口保护未就绪"),
    Offline=>("PD2-1","已切换到离线导入"),
    OfflineCode=>("PD2-2","已生成本批离线加密码"),
    OfflineEnd=>("PD2-3","已关闭离线加密码"),
    OfflineTimeout=>("PD2-4","本批离线加密码已过期"),
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    stamp: [u16; 6],
    version: [u16; 3],
    pub code: Code,
}
impl Row {
    fn new(code: Code) -> Self {
        let t = store::time();
        Self {
            stamp: [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond],
            version: [
                env!("CARGO_PKG_VERSION_MAJOR"),
                env!("CARGO_PKG_VERSION_MINOR"),
                env!("CARGO_PKG_VERSION_PATCH"),
            ]
            .map(|n| n.parse().unwrap_or_default()),
            code,
        }
    }
    pub fn time(&self) -> String {
        let [y, m, d, h, mm, s] = self.stamp;
        format!("{y:04}-{m:02}-{d:02} {h:02}:{mm:02}:{s:02}")
    }
    fn version(&self) -> String {
        let [a, b, c] = self.version;
        format!("{a}.{b}.{c}")
    }
}
#[derive(Default)]
struct Journal {
    rows: Vec<Row>,
    memory_only: bool,
}
static JOURNAL: Mutex<Option<Journal>> = Mutex::new(None);
fn load() -> Journal {
    let path = store::dir().join("diagnostics.json");
    let mut log = Journal::default();
    if let Ok(meta) = fs::metadata(&path)
        && meta.len() <= 32768
    {
        if let Some(rows) = fs::read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Vec<Row>>(&data).ok())
        {
            log.rows = rows.into_iter().take(LIMIT).collect()
        }
    }
    log
}
fn save(rows: &[Row]) -> io::Result<()> {
    let dir = store::dir();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join("diagnostics.tmp");
    fs::write(&tmp, serde_json::to_vec(rows)?)?;
    fs::rename(tmp, dir.join("diagnostics.json"))
}
pub fn record(code: Code) {
    if !ENABLED {
        return;
    }
    let Ok(mut state) = JOURNAL.lock() else {
        return;
    };
    let book = state.get_or_insert_with(load);
    let new = Row::new(code);
    // Avoid repeated discovery or network chatter obscuring a pairing failure.
    if book.rows.first().is_some_and(|prev| {
        prev.code == code
            && (prev.stamp == new.stamp
                || matches!(
                    code,
                    Code::DiscoveryEmpty
                        | Code::DiscoveryOk
                        | Code::Disconnected
                        | Code::PeerRejected
                        | Code::Permission
                        | Code::NoReport
                        | Code::Certificate
                ))
    }) {
        return;
    }
    book.rows.truncate(LIMIT - 1);
    book.rows.insert(0, new);
    book.memory_only = save(&book.rows).is_err();
}
pub fn snapshot() -> (Vec<Row>, bool) {
    if !ENABLED {
        return (vec![], false);
    }
    let Ok(mut state) = JOURNAL.lock() else {
        return (vec![], true);
    };
    let book = state.get_or_insert_with(load);
    (book.rows.clone(), book.memory_only)
}
pub fn clear() -> bool {
    if !ENABLED {
        return false;
    }
    let Ok(mut state) = JOURNAL.lock() else {
        return false;
    };
    if save(&[]).is_err() {
        return false;
    }
    *state = Some(Journal::default());
    true
}
// Only typed, re-rendered records can reach the clipboard. Printer event history
// and diagnostic files are never copied verbatim.
pub fn copy(hwnd: HWND, rows: &[Row]) -> bool {
    if !ENABLED || rows.is_empty() || hwnd.is_null() {
        return false;
    }
    let mut report = format!(
        "竹哨 Windows {} | 本机诊断 | 本地时间 | 最近 {} 条\r\n",
        env!("CARGO_PKG_VERSION"),
        rows.len()
    );
    for row in rows.iter().rev() {
        let (id, msg) = row.code.label();
        let _ = write!(
            report,
            "{}  v{}  {}  {}\r\n",
            row.time(),
            row.version(),
            id,
            msg
        );
    }
    let data = store::wide(&report);
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
        if h.is_null() {
            return false;
        }
        let dst = GlobalLock(h) as *mut u16;
        if dst.is_null() {
            GlobalFree(h);
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len());
        GlobalUnlock(h);
        if OpenClipboard(hwnd) == 0 {
            GlobalFree(h);
            return false;
        }
        let ok = EmptyClipboard() != 0 && !SetClipboardData(13, h).is_null();
        CloseClipboard();
        if !ok {
            GlobalFree(h);
        }
        ok
    }
}
