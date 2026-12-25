use super::*;
use crate::{
    Action::{Go, Pair},
    App, Canvas, Page,
};
use windows_sys::Win32::{System::RemoteDesktop::*, UI::WindowsAndMessaging::*};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PairAction {
    Pick(u8),
    All,
    Mode,
    Build,
    Scan,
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
    Verifying,
    Confirm,
    Sending,
    Done,
    Failed,
}
#[derive(Default)]
pub struct Panel {
    step: Step,
    rendered_second: u64,
    selected: [bool; SAMPLES as usize],
    scope: Option<Scope>,
    job: Option<Job>,
    identity: String,
    result: Option<Receipt>,
    message: String,
}
impl Panel {
    fn fail(&mut self, e: Error) {
        self.job = None;
        self.identity.clear();
        self.step = Step::Failed;
        self.message = match e {
            Error::Network => "未找到可用的公司内网，或所选网卡已断开。",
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
    fn switch_mode(&mut self) {
        self.message.clear();
        #[cfg(all(feature = "scan-lan", not(test)))]
        {
            let nets = crate::transfer::scope::list();
            if nets.is_empty() {
                self.scope = None;
                self.message = "未检测到可用网卡，仍为离线演示。".into();
                return;
            }
            let next = if let Some(net) = self.scope {
                nets.iter()
                    .position(|s| *s == net)
                    .map(|n| n + 1)
                    .unwrap_or(nets.len())
            } else {
                0
            };
            self.scope = nets.get(next).copied();
        }
    }
    fn progress(&mut self) {
        let Some(j) = &mut self.job else { return };
        match j.updates.try_recv() {
            Ok(Update::Pending(who)) if matches!(self.step, Step::Invitation | Step::Verifying) => {
                j.qr = None;
                self.identity = who;
                self.step = Step::Confirm
            }
            Ok(Update::Finished(Ok(r))) if self.step == Step::Sending => {
                self.job = None;
                self.step = Step::Done;
                self.identity.clear();
                self.result = Some(r)
            }
            Ok(Update::Finished(Err(e))) => self.fail(e),
            Err(mpsc::TryRecvError::Empty) => {
                if let Err(e) = j.gate.check() {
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
        if self.page != Page::ToPhone || self.hwnd.is_null() {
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
        self.transfer = Panel::default();
        if !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, 8);
                WTSUnRegisterSessionNotification(self.hwnd);
                SetWindowDisplayAffinity(self.hwnd, 0);
            }
        }
    }
    pub(crate) fn pair_tick(&mut self) {
        if self.page != Page::ToPhone {
            return;
        }
        let prev = self.transfer.step;
        let is_busy = matches!(
            prev,
            Step::Sending | Step::Confirm | Step::Verifying | Step::Invitation
        );
        if !is_busy {
            return;
        }
        self.transfer.progress();
        let left = self
            .transfer
            .job
            .as_ref()
            .map(|j| {
                j.gate
                    .end
                    .saturating_duration_since(Instant::now())
                    .as_secs()
            })
            .unwrap_or_default();
        if self.transfer.step == prev && self.transfer.rendered_second == left {
            return;
        }
        self.transfer.rendered_second = left;
        if self.transfer.step != prev {
            self.hits.clear();
            self.hover = None;
        }
        if self.transfer.job.is_none() && !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, 8);
            }
        }
        self.refresh()
    }
    pub(crate) fn pair_action(&mut self, a: PairAction) {
        if self.page != Page::ToPhone {
            return;
        }
        let p = &mut self.transfer;
        match a {
            Restart if p.step == Step::Failed => {
                self.go(Page::ToPhone);
                return;
            }
            Pick(n) if p.step == Step::Select && n < SAMPLES => p.selected[n as usize] ^= true,
            All if p.step == Step::Select => {
                let all = p.selected.iter().all(|b| *b);
                p.selected.fill(!all)
            }
            Mode if p.step == Step::Select => p.switch_mode(),
            Build if p.step == Step::Select && p.selected.contains(&true) => {
                let numbers = (1..=SAMPLES)
                    .filter(|n| p.selected[*n as usize - 1])
                    .collect();
                match Job::start(p.scope.unwrap_or(DEMO), numbers) {
                    Ok(job) => {
                        p.job = Some(job);
                        p.step = Step::Invitation;
                        if !self.hwnd.is_null() && unsafe { SetTimer(self.hwnd, 8, 150, None) } == 0
                        {
                            p.fail(Error::Privacy)
                        }
                    }
                    Err(e) => p.fail(e),
                }
            }
            Scan if p.step == Step::Invitation && p.scope.is_none() => {
                if let Some(j) = &mut p.job {
                    j.qr = None;
                    if j.commands.send(Input::Scan).is_err() {
                        p.fail(Error::Disconnected)
                    } else {
                        p.step = Step::Verifying
                    }
                }
            }
            Allow | Reject if p.step == Step::Confirm => {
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
                        p.step = Step::Sending
                    }
                }
            }
            _ => return,
        }
        self.hits.clear();
        self.hover = None;
        self.refresh()
    }
    pub(crate) fn draw_pair(&self, c: &mut Canvas) {
        let t = c.theme;
        let p = &self.transfer;
        let done = Go(Page::Devices);
        c.fill(250, 19, 92, 27, 7, t.tint);
        c.center(250, 19, 92, 27, "仅虚构设备", 12, true, t.accent);
        if self.page == Page::FromPhone {
            c.center(20, 174, 364, 37, "此处仅演示电脑向手机发送", 17, true, t.fg);
            c.center(
                20,
                222,
                364,
                34,
                "返回后点击左侧二维码图标。",
                14,
                false,
                t.sub,
            );
            c.button(20, 469, 364, 41, "返回设备管理", true, done);
            return;
        }
        let count = p.selected.iter().filter(|b| **b).count();
        let left = p
            .job
            .as_ref()
            .map(|j| {
                j.gate
                    .end
                    .saturating_duration_since(Instant::now())
                    .as_secs()
            })
            .unwrap_or_default();
        let offline = p.scope.is_none();
        match p.step {
            Step::Select => {
                c.text(
                    20,
                    66,
                    255,
                    34,
                    &format!("选择样机  ·  已选 {count} 台"),
                    15,
                    true,
                    t.fg,
                );
                c.button(
                    298,
                    68,
                    86,
                    31,
                    if count == SAMPLES as usize {
                        "清空"
                    } else {
                        "全选"
                    },
                    false,
                    Pair(All),
                );
                for (i, sel) in p.selected.iter().enumerate() {
                    let y = 112 + i as i32 * 58;
                    c.line(y);
                    c.text(
                        22,
                        y + 5,
                        230,
                        26,
                        &format!("{:02} 号机", i + 1),
                        15,
                        true,
                        t.fg,
                    );
                    c.text(
                        22,
                        y + 30,
                        240,
                        20,
                        &format!("H2D Pro     ·     模拟设备 {}", i + 1),
                        12,
                        false,
                        t.sub,
                    );
                    c.button(
                        291,
                        y + 12,
                        93,
                        34,
                        if *sel { "已选择" } else { "选择" },
                        *sel,
                        Pair(Pick(i as u8)),
                    );
                }
                c.line(344);
                if cfg!(feature = "scan-lan") {
                    let mode = match p.scope {
                        None => "离线演示   ·   点击切换为手机扫码".into(),
                        Some(n) => {
                            format!("手机扫码   ·   {}/{}   ·   切换", n.ip, n.mask.count_ones())
                        }
                    };
                    c.button(20, 357, 364, 36, &mode, false, Pair(Mode))
                } else {
                    c.center(
                        20,
                        357,
                        364,
                        36,
                        "离线演示  ·  不访问局域网",
                        14,
                        true,
                        t.accent,
                    )
                }
                let help = if !p.message.is_empty() {
                    p.message.as_str()
                } else if offline {
                    "模拟手机扫码，电脑点一次「允许」即可。"
                } else {
                    "仅在公司内网使用。生成后短时等待手机连接。"
                };
                c.center(10, 408, 384, 35, help, 13, false, t.sub);
                c.button(20, 469, 157, 41, "返回", false, done);
                if count > 0 {
                    c.button(
                        189,
                        469,
                        195,
                        41,
                        if offline {
                            "生成演示邀请"
                        } else {
                            "生成扫码邀请"
                        },
                        true,
                        Pair(Build),
                    )
                }
            }
            Step::Invitation => {
                c.center(
                    18,
                    62,
                    368,
                    36,
                    &format!("{count} 台样机   ·   {left} 秒内有效"),
                    15,
                    true,
                    t.fg,
                );
                if left > 0
                    && let Some(qr) = p.job.as_ref().and_then(|j| j.qr.as_ref())
                {
                    crate::transfer::qr::paint(c, qr)
                }
                if offline {
                    c.fill(109, 243, 186, 40, 9, t.tint);
                    c.center(
                        109,
                        243,
                        186,
                        40,
                        "离线演示  ·  无需真机",
                        14,
                        true,
                        t.accent,
                    );
                }
                c.center(
                    8,
                    421,
                    388,
                    35,
                    if offline {
                        "点击下方按钮，模拟手机扫描这次邀请。"
                    } else {
                        "用手机「PD3 虚构设备联调」扫码。请勿转发。"
                    },
                    13,
                    false,
                    t.sub,
                );
                if offline {
                    c.button(20, 469, 152, 41, "取消", false, done);
                    c.button(184, 469, 200, 41, "模拟手机扫码", true, Pair(Scan))
                } else {
                    c.button(20, 469, 364, 41, "取消邀请", false, done)
                }
            }
            Step::Verifying | Step::Sending => {
                c.center(
                    20,
                    189,
                    364,
                    45,
                    if p.step == Step::Verifying {
                        "正在验证手机…"
                    } else {
                        "正在确认结果…"
                    },
                    18,
                    true,
                    t.fg,
                );
                c.center(20, 242, 364, 31, "不需要输入验证码", 14, false, t.sub);
                c.button(20, 469, 364, 41, "返回设备管理", false, done)
            }
            Step::Confirm => {
                c.center(20, 83, 364, 43, "允许这部手机导入吗？", 19, true, t.fg);
                let selected = p
                    .selected
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| **b)
                    .map(|(i, _)| format!("{:02}", i + 1))
                    .collect::<Vec<_>>()
                    .join("、");
                c.center(
                    20,
                    130,
                    364,
                    31,
                    &format!("{selected} 号机   ·   剩余 {left} 秒"),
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
                    if offline {
                        "模拟手机标识  ·  无需输入"
                    } else {
                        "本次手机标识  ·  无需输入"
                    },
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
                    if offline {
                        "仅模拟导入，退出后清空。"
                    } else {
                        "请核对手机上的标识。若不一致，请点拒绝。"
                    },
                    13,
                    false,
                    t.sub,
                );
                c.center(
                    10,
                    331,
                    384,
                    28,
                    "只需点击允许，手机将自动导入。",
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
                    if offline {
                        "模拟手机已自动导入"
                    } else {
                        "手机已自动导入"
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
                    "本次邀请已失效，未更改正式设备。",
                    14,
                    false,
                    t.sub,
                );
                c.button(20, 469, 364, 41, "完成", true, done)
            }
            Step::Failed => {
                c.center(20, 139, 364, 45, "本次邀请已结束", 19, true, t.fg);
                c.wrap(42, 207, 320, 87, &p.message, 14, t.sub);
                c.button(20, 469, 166, 41, "设备管理", false, done);
                c.button(198, 469, 186, 41, "重新选择", true, Pair(Restart))
            }
        }
    }
}
#[test]
fn native_no_pin_one_click_and_cancel() {
    use crate::preview::{render, render_with_hits};
    let mut a = App::new(std::ptr::null_mut(), super::simulation_config());
    let before = a.cfg.clone();
    for i in 0..a.cfg.devices.len() {
        a.slots.push(crate::Slot {
            id: i as u64,
            monitor: Default::default(),
            stop: Default::default(),
        })
    }
    a.theme = crate::paint::Theme::get(false);
    a.go(Page::Devices);
    render(&a, "pd3_devices");
    for accept in [false, true] {
        a.act(Go(Page::ToPhone));
        assert!(a.transfer.job.is_none() && a.edits.is_empty());
        a.act(Pair(Pick(3)));
        let hits = render_with_hits(&a, "pd3_select");
        assert!(hits.iter().any(|(_, x)| *x == Pair(Build)));
        assert!(a.transfer.job.is_none());
        a.act(Pair(Build));
        let gate = a.transfer.job.as_ref().unwrap().gate.clone();
        assert!(gate.scope == DEMO && a.transfer.step == Step::Invitation);
        a.act(Pair(Allow)); // a stale command cannot pre-authorize a scan
        assert!(a.transfer.step == Step::Invitation);
        a.act(Pair(Scan));
        let wait = |a: &mut App, expected: Step| {
            let t = Instant::now();
            while a.transfer.step != expected {
                a.pair_tick();
                assert!(
                    t.elapsed() < Duration::from_secs(5),
                    "{}",
                    a.transfer.message
                );
                thread::sleep(Duration::from_millis(5))
            }
        };
        wait(&mut a, Step::Confirm);
        let hits = render_with_hits(&a, "pd3_confirm");
        assert!(a.edits.is_empty() && a.transfer.job.as_ref().unwrap().qr.is_none());
        assert!(
            hits.iter()
                .any(|(r, x)| *x == Pair(Allow) && r.bottom < 469)
        );
        assert!(!gate.transferred.load(Ordering::Acquire));
        if accept {
            a.act(Pair(Allow));
            a.act(Pair(Allow));
            wait(&mut a, Step::Done);
            assert!(a.transfer.result.as_ref().unwrap().added == 1);
            assert!(gate.transferred.load(Ordering::Acquire));
            render(&a, "pd3_done");
        } else {
            a.act(Pair(Reject));
            wait(&mut a, Step::Failed);
            assert!(!gate.transferred.load(Ordering::Acquire));
        }
        assert!(a.transfer.job.is_none() && a.cfg == before);
        a.act(Go(Page::Devices));
    }
    a.act(Go(Page::ToPhone));
    a.act(Pair(All));
    a.act(Pair(Build));
    let gate = a.transfer.job.as_ref().unwrap().gate.clone();
    a.act(crate::Action::Back);
    assert!(a.transfer.job.is_none() && gate.check().is_err() && a.cfg == before);
    unsafe {
        windows_sys::Win32::Graphics::Gdi::DeleteObject(a.edit_brush);
    }
}
