#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use windows_sys::Win32::System::{Registry::*, SystemInformation::GetTickCount64};
#[cfg(feature = "pairing")]
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
#[cfg(all(
    test,
    feature = "pairing",
    not(any(feature = "lab", feature = "simulation", feature = "scan"))
))]
#[path = "win_dismiss_tests.rs"]
mod dismiss_tests;
pub const WAKE: u32 = WM_APP + 1;
const TRAY: u32 = WM_APP + 2;
const OPEN: u32 = WM_APP + 3;
const DRILL: u32 = WM_APP + 4;
#[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
const DISMISS: u32 = WM_APP + 5;
#[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
const CLASS: *const u16 = w!("BambuWatch.Local.Tray.1");
#[cfg(any(feature = "simulation", feature = "lab", feature = "scan"))]
const CLASS: *const u16 = if cfg!(feature = "scan-lan") {
    w!("BambuWatch.MockScan.LAN.1")
} else if cfg!(feature = "scan") {
    w!("BambuWatch.MockScan.Demo.1")
} else if cfg!(feature = "lab") {
    w!("BambuWatch.Pairing.Lab.1")
} else {
    w!("BambuWatch.Pairing.Simulation.1")
};
thread_local! {static APP: RefCell<Option<App>>=const{RefCell::new(None)};}
pub fn is_dark() -> bool {
    unsafe {
        let mut v = 1u32;
        let mut size = 4;
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut v as *mut u32).cast(),
            &mut size,
        ) == 0
            && v == 0
    }
}
pub fn read_edit(h: HWND) -> String {
    unsafe {
        let mut buf = [0; 128];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), 128);
        String::from_utf16_lossy(&buf[..n as usize])
            .trim()
            .to_owned()
    }
}
fn copy(buf: &mut [u16], s: &str) {
    let n = buf.len() - 1;
    for (d, v) in buf[..n].iter_mut().zip(s.encode_utf16()) {
        *d = v
    }
    if (0xd800..=0xdbff).contains(&buf[n - 1]) {
        buf[n - 1] = 0
    }
}
// LR_SHARED may return a previously loaded icon at a different DPI.
// Keep one owned handle per resource and actual pixel size on the tray thread.
struct OwnedIcon(HICON);
impl Drop for OwnedIcon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}
pub fn brand_icon(rank: u8, pixels: i32) -> HICON {
    thread_local! {
        static ICONS: RefCell<std::collections::HashMap<(u8,i32),OwnedIcon>>=RefCell::new(Default::default());
    }
    ICONS.with(|cache| {
        let id = if rank == 2 { 1 } else { rank + 10 };
        let mut cache = cache.borrow_mut();
        cache
            .entry((id, pixels))
            .or_insert_with(|| unsafe {
                OwnedIcon(LoadImageW(
                    GetModuleHandleW(null()),
                    id as usize as *const u16,
                    IMAGE_ICON,
                    pixels,
                    pixels,
                    0,
                ))
            })
            .0
    })
}
fn tray_rank(slots: &[Slot]) -> u8 {
    let rank = slots.iter().map(|s| s.monitor.rank()).max().unwrap_or(0);
    if (1..3).contains(&rank) && slots.iter().any(|s| s.monitor.down.is_some()) {
        3
    } else {
        rank
    }
}

#[test]
fn tray_alarm_tracks_each_printer_until_last_clear() {
    fn slot(id: u64) -> Slot {
        Slot {
            id,
            monitor: Monitor::default(),
            stop: Default::default(),
        }
    }
    let mut slots = [slot(1), slot(2)];
    let mut first = status::Reading::default();
    let mut second = status::Reading::default();
    first
        .update(br#"{"print":{"gcode_state":"RUNNING","hms":[{"attr":117448704,"code":131109}]}}"#);
    second.update(br#"{"print":{"gcode_state":"RUNNING","print_error":117473297}}"#);
    slots[0].monitor.ingest(first.clone(), 1);
    slots[1].monitor.ingest(second.clone(), 1);
    slots[0].monitor.ack();
    assert_eq!(tray_rank(&slots), 4);
    assert!(slots[0].monitor.handle_current());
    assert_eq!(slots[0].monitor.rank(), 2);
    assert_eq!(tray_rank(&slots), 4);
    slots[0].monitor.ingest(first.clone(), 2);
    assert_eq!(slots[0].monitor.rank(), 2);
    first.update(br#"{"print":{"hms":[]}}"#);
    slots[0].monitor.ingest(first, 2);
    assert_eq!(slots[0].monitor.rank(), 2);
    assert_eq!(tray_rank(&slots), 4);
    second.update(br#"{"print":{"print_error":0}}"#);
    slots[1].monitor.ingest(second.clone(), 3);
    assert_eq!(tray_rank(&slots), 2);
    slots[1].monitor.disconnect("offline".into(), 4);
    assert_eq!(tray_rank(&slots), 3);
    slots[1].monitor.ingest(second, 5);
    assert_eq!(tray_rank(&slots), 2);
}

impl App {
    fn nid(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }
    pub fn tray(&mut self, add: bool) {
        unsafe {
            if add {
                self.tray_hover.reset(self.hwnd);
            }
            self.tray_hover.invalidate();
            let rank = tray_rank(&self.slots);
            if !add && self.tray_ready && rank == self.tray_rank {
                return;
            }
            let mut n = self.nid();
            // Keep the legacy mouse callbacks. No system text tip or shell hover delay.
            n.uFlags = NIF_ICON | NIF_MESSAGE;
            n.uCallbackMessage = TRAY;
            n.hIcon = brand_icon(rank, GetSystemMetrics(SM_CXSMICON));
            self.tray_rank = rank;
            self.tray_ready = Shell_NotifyIconW(
                if add || !self.tray_ready {
                    NIM_ADD
                } else {
                    NIM_MODIFY
                },
                &n,
            ) != 0;
            if !self.tray_ready && add {
                self.tray_ready = Shell_NotifyIconW(NIM_MODIFY, &n) != 0
            }
        }
    }
    pub fn balloon(&self, title: &str, msg: &str, warn: bool) -> bool {
        unsafe {
            let mut n = self.nid();
            n.uFlags = NIF_INFO;
            copy(&mut n.szInfoTitle, title);
            copy(&mut n.szInfo, msg);
            n.dwInfoFlags = if warn { NIIF_WARNING } else { NIIF_INFO };
            if !self.cfg.sound || self.muted > now() {
                n.dwInfoFlags |= NIIF_NOSOUND
            }
            Shell_NotifyIconW(NIM_MODIFY, &n) != 0
        }
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }
    pub fn refresh(&self) {
        if self.visible() {
            unsafe {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }
    #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
    fn dismiss_if_inactive(&mut self) {
        // A delayed notification must not close a freshly reactivated panel or a
        // non-activating alert. Focus changes between children stay in this HWND.
        if self.page != Mini && self.visible() && unsafe { GetForegroundWindow() } != self.hwnd {
            self.ignore_click_until = unsafe { GetTickCount64() } + 180;
            self.hide();
        }
    }
    pub fn hide(&mut self) {
        if cfg!(any(
            feature = "simulation",
            feature = "lab",
            feature = "scan"
        )) {
            unsafe { PostQuitMessage(0) };
            return;
        }
        unsafe {
            self.sort_open = false;
            self.hover = None;
            // Remove the entire topmost surface in one operation. A mere SW_HIDE can
            // leave a rounded frame at the old size during a compositor transition.
            if SetWindowPos(
                self.hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOCOPYBITS,
            ) == 0
                || self.visible()
            {
                ShowWindow(self.hwnd, SW_HIDE);
            }
            self.go(Home)
        }
    }
    pub fn show(&mut self, focus: bool) {
        self.tray_hover.reset(self.hwnd);
        if self.page == Wall {
            self.size_grid();
            return;
        }
        unsafe {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(mon, &mut mi);
            let mut dx = 96;
            let mut dy = 96;
            GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let r = mi.rcWork;
            let (cw, ch) = if self.page == Mini {
                (drill::SMALL_W, drill::SMALL_H)
            } else {
                (W, H)
            };
            self.dpi = (dx as i32)
                .min((r.bottom - r.top - 16) * 96 / ch)
                .min((r.right - r.left - 16) * 96 / cw)
                .max(60);
            let w = scaled(cw, self.dpi);
            let h = scaled(ch, self.dpi);
            let margin = scaled(10, self.dpi);
            self.show_at(r.right - w - margin, r.bottom - h - margin, w, h, focus);
        }
    }
    pub(crate) fn show_at(&self, x: i32, y: i32, w: i32, h: i32, focus: bool) {
        unsafe {
            // Restore size, position and z-order before the next frame is displayed.
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                w,
                h,
                SWP_SHOWWINDOW | SWP_NOCOPYBITS | if focus { 0 } else { SWP_NOACTIVATE },
            );
            if focus {
                SetForegroundWindow(self.hwnd);
            }
            self.refresh()
        }
    }
    pub fn clear_edits(&mut self) {
        unsafe {
            for h in self.edits.drain(..) {
                #[cfg(feature = "pairing")]
                if self.page == FromPhone {
                    SetWindowTextW(h, w!(""));
                    SendMessageW(h, 0xcd, 0, 0);
                }
                DestroyWindow(h);
            }
            if !self.input_font.is_null() {
                DeleteObject(self.input_font);
                self.input_font = null_mut()
            }
        }
    }
    pub fn create_edits(&mut self, i: usize) {
        unsafe {
            let (name, ip, sn) = if i == ADD {
                (
                    format!("{} 号机", self.slots.len() + 1),
                    String::new(),
                    String::new(),
                )
            } else if i >= NEAR {
                let d = &self.near[i - NEAR];
                (d.name.clone(), d.ip.to_string(), d.sn.clone())
            } else {
                let d = &self.cfg.devices[i];
                (d.name.clone(), d.ip.to_string(), d.sn.clone())
            };
            let p = |n| scaled(n, self.dpi);
            self.input_font = font(p(13), false, false);
            for (j, v) in [name, ip, sn, String::new()].iter().enumerate() {
                let style = WS_VISIBLE
                    | WS_CHILD
                    | WS_TABSTOP
                    | ES_AUTOHSCROLL as u32
                    | if j == 3 { ES_PASSWORD as u32 } else { 0 };
                let h = CreateWindowExW(
                    0,
                    w!("EDIT"),
                    wide(v).as_ptr(),
                    style,
                    p(37),
                    p(panel::FIELD_TOP + j as i32 * panel::SPACING + 6),
                    p(286),
                    p(21),
                    self.hwnd,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                SendMessageW(h, WM_SETFONT, self.input_font as usize, 1);
                SendMessageW(h, 0x00c5, [32, 15, 24, 16][j], 0);
                if i < NEAR && j == 2 {
                    SendMessageW(h, 0x00cf, 1, 0);
                }
                self.edits.push(h)
            }
            SetFocus(self.edits[if i == ADD { 0 } else { 3 }]);
        }
    }
    fn context(&mut self) {
        unsafe {
            if self.visible() {
                self.hide()
            }
            let menu = CreatePopupMenu();
            let entries = [
                ("查看打印机", Go(Home), false),
                ("设备管理", Go(Devices), false),
                ("事件记录", Go(History), false),
                ("开机自动启动", Switch(0), self.startup),
                ("通知提示音", Switch(1), self.cfg.sound),
                ("完成提醒", Switch(2), self.cfg.completion),
                (
                    if self.muted > now() {
                        "恢复提示音"
                    } else {
                        "静音 30 分钟"
                    },
                    Mute,
                    false,
                ),
                ("设置", Go(Options), false),
                ("退出竹哨", Exit, false),
            ];
            for (n, (name, _, on)) in entries.iter().enumerate() {
                if matches!(n, 3 | 7 | 8) {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                AppendMenuW(
                    menu,
                    MF_STRING | if *on { MF_CHECKED } else { 0 },
                    n + 1,
                    wide(name).as_ptr(),
                );
            }
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_RIGHTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null(),
            ) as usize;
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            if id > 0 && id <= entries.len() {
                let a = entries[id - 1].1;
                self.act(a);
                if matches!(a, Go(_)) {
                    self.show(true)
                }
            }
            self.receive()
        }
    }
    fn paint(&mut self) {
        if self.page == Wall {
            self.paint_grid();
            return;
        }
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let target = BeginPaint(self.hwnd, &mut ps);
            let dc = CreateCompatibleDC(target);
            let (cw, ch) = if self.page == Mini {
                (drill::SMALL_W, drill::SMALL_H)
            } else {
                (W, H)
            };
            let (width, height) = (scaled(cw, self.dpi), scaled(ch, self.dpi));
            let bmp = CreateCompatibleBitmap(target, width, height);
            let old = SelectObject(dc, bmp);
            {
                let mut c = Canvas::new(dc, self.dpi, self.theme, self.hover);
                self.draw(&mut c);
                self.hits = std::mem::take(&mut c.hits);
            }
            BitBlt(target, 0, 0, width, height, dc, 0, 0, SRCCOPY);
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            EndPaint(self.hwnd, &ps);
        }
    }
    #[cfg(all(
        test,
        feature = "pairing",
        not(any(feature = "simulation", feature = "lab", feature = "scan"))
    ))]
    pub(crate) fn test_mouse(&mut self, msg: u32, l: isize) {
        assert!(matches!(msg, WM_LBUTTONUP | WM_LBUTTONDOWN));
        assert_eq!(self.hit(l), Some(Pair(transfer::PairAction::Allow)));
        unsafe {
            self.message(msg, 0, l);
        }
    }
    fn hit(&self, pos: isize) -> Option<Action> {
        let x = pos as i16 as i32;
        let y = (pos >> 16) as i16 as i32;
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(_, a)| *a)
    }
    unsafe fn message(&mut self, msg: u32, w: usize, l: isize) -> Option<isize> {
        // Read-only, numeric, local diagnostics for the first ten minutes of --measure.
        if msg == WM_APP + 0x159 && crate::tls::measuring() {
            return Some(match w {
                0..=3 => crate::tls::bytes(w) as isize,
                _ => self.wall.as_ref().map_or(0, |g| g.metric(w)),
            });
        }
        if !cfg!(any(
            feature = "simulation",
            feature = "lab",
            feature = "scan"
        )) && msg == self.taskbar
            && msg != 0
        {
            self.tray(true);
            return Some(0);
        }
        match msg {
            WM_PAINT => {
                self.paint();
                if self.page == Mini && self.card.test && !self.card.painted && self.visible() {
                    self.card.painted = true;
                    let mut r = RECT::default();
                    GetWindowRect(self.hwnd, &mut r);
                    let _ = store::log(&format!(
                        "本机演练 · 小窗已绘制  {}×{} 像素 · {} ms · 前台焦点{}",
                        r.right - r.left,
                        r.bottom - r.top,
                        GetTickCount64().saturating_sub(self.card.started),
                        if self.card.before == GetForegroundWindow() as usize {
                            "未变"
                        } else {
                            "发生变化"
                        }
                    ));
                }
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED if self.page == Wall => self.size_grid(),
            WM_DISPLAYCHANGE | WM_DPICHANGED => self.tray_hover.reset(self.hwnd),
            WM_TIMER if w == tray_hover::TIMER => self.tray_hover_tick(),
            WM_TIMER if w == 9 && self.page == Wall => self.grid_timeout(),
            WM_TIMER if w == 2 => {
                if self.page == Mini {
                    let elapsed = GetTickCount64().saturating_sub(self.card.started);
                    if elapsed >= 7980 {
                        let test = self.card.test;
                        self.hide();
                        if test {
                            let _ = store::log(&format!(
                                "本机演练 · {} ms 后小窗已收起 · 可见={}",
                                elapsed,
                                self.visible()
                            ));
                        }
                    }
                } else {
                    KillTimer(self.hwnd, 2);
                }
            }
            #[cfg(feature = "pairing")]
            WM_TIMER if w == 8 => self.pair_tick(),
            #[cfg(feature = "pairing")]
            WM_WTSSESSION_CHANGE if w == 7 && matches!(self.page, FromPhone | ToPhone | Wall) => {
                self.hide()
            }
            #[cfg(feature = "pairing")]
            WM_POWERBROADCAST if w == 4 && matches!(self.page, FromPhone | ToPhone) => self.hide(),
            #[cfg(any(feature = "simulation", feature = "lab", feature = "scan"))]
            WM_POWERBROADCAST | DRILL => return Some(1),
            WM_CLOSE => self.hide(),
            WM_TIMER
                if !cfg!(any(
                    feature = "simulation",
                    feature = "lab",
                    feature = "scan"
                )) =>
            {
                // The shell can decline SetForegroundWindow, in which case there
                // is no later WA_INACTIVE. Reuse the existing monitor tick as backup.
                #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
                if w == 1 {
                    self.dismiss_if_inactive();
                }
                self.tick()
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.theme = Theme::get(is_dark());
                self.tray_hover.invalidate();
                DeleteObject(self.edit_brush);
                self.edit_brush = CreateSolidBrush(bgr(self.theme.dim));
                self.refresh()
            }
            #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
            WM_POWERBROADCAST if w == 4 && (self.video.is_some() || self.page == Wall) => {
                self.hide();
                return Some(1);
            }
            #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
            WM_POWERBROADCAST if w == 18 => {
                for i in 0..self.slots.len() {
                    self.slots[i].monitor.down = None;
                    self.start(i)
                }
                if !matches!(self.page, Edit(_)) {
                    self.scan()
                }
                self.tray(false);
                self.refresh();
                return Some(1);
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                SetBkColor(w as HDC, bgr(self.theme.dim));
                SetTextColor(w as HDC, bgr(self.theme.fg));
                return Some(self.edit_brush as isize);
            }
            #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
            DISMISS => self.dismiss_if_inactive(),
            WM_MOUSEMOVE => {
                if self.page == Wall {
                    self.grid_mouse();
                }
                let a = self.hit(l);
                if a != self.hover {
                    if self.hover.is_none() && a.is_some() {
                        TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            dwHoverTime: 0,
                        });
                    }
                    self.hover = a;
                    self.refresh()
                }
                if a.is_some() && !cfg!(test) {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
            }
            WM_MOUSELEAVE => {
                if self.hover.take().is_some() {
                    self.refresh()
                }
            }
            WM_MOUSEACTIVATE if self.page == Mini => return Some(MA_NOACTIVATE as isize),
            #[cfg(all(
                feature = "pairing",
                not(any(feature = "simulation", feature = "lab", feature = "scan"))
            ))]
            WM_LBUTTONDOWN if matches!(self.page, ToPhone | FromPhone) => {
                self.transfer.pressed = match self.hit(l) {
                    Some(Pair(action)) => Some(action),
                    _ => None,
                };
            }
            WM_LBUTTONDOWN if self.page == Wall => {
                let action = self.hit(l);
                if let Some(grid) = self.wall.as_mut() {
                    grid.pressed = action;
                }
            }
            WM_LBUTTONUP if self.page == Wall => {
                let armed = self.wall.as_mut().and_then(|g| g.pressed.take());
                if let Some(action) = self.hit(l)
                    && Some(action) == armed
                {
                    self.act(action)
                }
            }
            WM_LBUTTONDOWN => self.alarm_press = self.hit(l),
            WM_LBUTTONUP => {
                let pressed = self.alarm_press.take();
                #[cfg(all(
                    feature = "pairing",
                    not(any(feature = "simulation", feature = "lab", feature = "scan"))
                ))]
                let armed = self.transfer.pressed.take();
                if let Some(a) = self.hit(l) {
                    // A refresh between down and up can move the alarm, even
                    // when the two buttons have the exact same screen bounds.
                    if (matches!(
                        a,
                        OpenAlarm(_) | Inspect(_) | Handle(_) | ReadAlarm(_) | Snooze(_)
                    ) || matches!(
                        pressed,
                        Some(OpenAlarm(_) | Inspect(_) | Handle(_) | ReadAlarm(_) | Snooze(_))
                    )) && pressed != Some(a)
                    {
                        return Some(0);
                    }
                    #[cfg(all(
                        feature = "pairing",
                        not(any(feature = "simulation", feature = "lab", feature = "scan"))
                    ))]
                    if let Pair(action) = a
                        && armed != Some(action)
                    {
                        return Some(0);
                    }
                    self.act(a)
                }
            }
            WM_MOUSEWHEEL if self.sort_open => return Some(0),
            WM_MOUSEWHEEL
                if matches!(
                    self.page,
                    Home | History
                        | Diagnostics
                        | Devices
                        | Metrics(_)
                        | Fields(_)
                        | Health(_)
                        | Record(_)
                ) =>
            {
                self.act(Move(if (w >> 16) as i16 > 0 { -1 } else { 1 }))
            }
            TRAY if !cfg!(any(
                feature = "simulation",
                feature = "lab",
                feature = "scan"
            )) =>
            {
                self.tray_mouse_event(l as u32);
                match l as u32 {
                    WM_LBUTTONUP => {
                        if self.page == Mini {
                            self.go(Home)
                        } else if self.visible() {
                            self.hide()
                        } else if GetTickCount64() > self.ignore_click_until {
                            self.go(Home);
                            self.show(true)
                        }
                    }
                    WM_RBUTTONUP => self.context(),
                    NIN_BALLOONUSERCLICK => {
                        self.go(Home);
                        self.show(true)
                    }
                    _ => {}
                }
            }
            OPEN => {
                if self.page == Mini {
                    self.go(Home)
                } else {
                    self.show(true)
                }
            }
            #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
            DRILL => {
                self.test_alert();
                self.audit_until = now() + 60;
            }
            WAKE => self.receive(),
            _ => return None,
        }
        Some(0)
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    // Windows may synchronously deactivate us inside a different window handler.
    // Queue outside the RefCell borrow and let the focus change finish before hiding.
    #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
    if ((msg == WM_ACTIVATE && wp & 0xffff == WA_INACTIVE as usize)
        || (msg == WM_ACTIVATEAPP && wp == 0))
        && IsWindowVisible(h) != 0
    {
        PostMessageW(h, DISMISS, 0, 0);
        return DefWindowProcW(h, msg, wp, lp);
    }
    let r = APP.with(|a| a.try_borrow_mut().ok()?.as_mut()?.message(msg, wp, lp));
    r.unwrap_or_else(|| DefWindowProcW(h, msg, wp, lp))
}
pub fn run() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let other = FindWindowW(CLASS, null());
        let startup = std::env::args().any(|a| a == "--startup");
        if !other.is_null() {
            if std::env::args().any(|s| s == "--test-alert") {
                PostMessageW(other, DRILL, 0, 0);
            } else if !startup {
                PostMessageW(other, OPEN, 0, 0);
            }
            return;
        }
        if std::env::args().any(|a| a == "--measure") {
            crate::tls::begin_measurement();
        }
        #[cfg(any(feature = "simulation", feature = "lab", feature = "scan"))]
        let cfg = transfer::simulation_config();
        #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
        let cfg = match store::load() {
            Ok(v) => v,
            Err(_) => {
                MessageBoxW(
                    null_mut(),
                    w!(
                        "无法读取本机配置。已保留原文件，请检查 %LOCALAPPDATA%\\BambuWatch\\settings.json。"
                    ),
                    w!("竹哨"),
                    MB_ICONERROR,
                );
                return;
            }
        };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: brand_icon(2, GetSystemMetrics(SM_CXICON)),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return;
        }
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            if cfg!(feature = "scan-lan") {
                w!("竹哨 · 扫码测试版（仅虚构设备）")
            } else if cfg!(feature = "scan") {
                w!("竹哨 · 扫码离线演示")
            } else if cfg!(feature = "simulation") {
                w!("竹哨 · 离线模拟")
            } else if cfg!(feature = "lab") {
                w!("竹哨 · 虚构设备联调")
            } else {
                w!("竹哨 · BambuWatch")
            },
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            wc.hInstance,
            null(),
        );
        if h.is_null() {
            return;
        }
        // Tray popups should disappear immediately, without a fading outline.
        let instant = 1i32;
        DwmSetWindowAttribute(
            h,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            (&instant as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let pref = 2u32;
        DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&pref as *const u32).cast(),
            4,
        );
        let mut app = App::new(h, cfg);
        record_diag(Diag::Started);
        #[cfg(any(feature = "simulation", feature = "lab", feature = "scan"))]
        {
            for i in 0..app.cfg.devices.len() {
                app.slots.push(Slot {
                    id: i as u64,
                    monitor: Monitor::default(),
                    stop: Default::default(),
                })
            }
            app.go(Devices);
            app.show(true);
        }
        #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
        {
            if std::env::args().any(|s| s == "--test-alert") {
                PostMessageW(h, DRILL, 0, 0);
            }
            for i in 0..app.cfg.devices.len() {
                app.start(i)
            }
            app.tray(true);
            app.scan();
            SetTimer(h, 1, 3000, None);
            if !startup && app.slots.is_empty() || !app.tray_ready {
                app.show(true)
            }
        }
        APP.with(|a| *a.borrow_mut() = Some(app));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN {
                let handled = APP.with(|cell| {
                    let mut data = cell.borrow_mut();
                    let a = data.as_mut().unwrap();
                    match msg.wParam as u16 {
                        VK_LEFT | VK_RIGHT if a.page == Wall => {
                            a.grid_step(if msg.wParam as u16 == VK_LEFT { -1 } else { 1 });
                            true
                        }
                        VK_ESCAPE if msg.lParam & (1 << 30) != 0 => true,
                        VK_ESCAPE if a.sort_open => {
                            a.act(SortMenu);
                            true
                        }
                        VK_ESCAPE => {
                            if matches!(a.page, Home | Mini) {
                                a.hide()
                            } else {
                                a.act(Back)
                            }
                            true
                        }
                        #[cfg(any(feature = "simulation", feature = "lab"))]
                        VK_RETURN if a.page == FromPhone && !a.edits.is_empty() => {
                            a.act(Pair(transfer::PairAction::Connect));
                            true
                        }
                        VK_RETURN if !a.edits.is_empty() => {
                            a.act(Save);
                            true
                        }
                        VK_TAB if !a.edits.is_empty() => {
                            let pos = a.edits.iter().position(|&v| v == GetFocus()).unwrap_or(0);
                            SetFocus(
                                a.edits[(pos
                                    + if GetKeyState(VK_SHIFT as i32) < 0 {
                                        3
                                    } else {
                                        1
                                    })
                                    % 4],
                            );
                            true
                        }
                        _ => false,
                    }
                });
                if handled {
                    continue;
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let mut a = APP.with(|a| a.borrow_mut().take().unwrap());
        a.tray_hover.reset(h);
        #[cfg(feature = "pairing")]
        a.end_pair();
        a.close_grid();
        a.video.take();
        #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
        Shell_NotifyIconW(NIM_DELETE, &a.nid());
        a.clear_edits();
        DeleteObject(a.edit_brush);
        DestroyWindow(h);
    }
}
#[cfg(all(test, any(feature = "lab", feature = "simulation")))]
#[test]
fn pair_icons_native_hit_hover_and_navigation() {
    use crate::preview::{render, render_with_hits};
    unsafe {
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("BW UI test"),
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
        let mut app = App::new(h, transfer::simulation_config());
        for i in 0..app.cfg.devices.len() {
            app.slots.push(Slot {
                id: i as u64,
                monitor: Monitor::default(),
                stop: Default::default(),
            });
        }
        app.go(Devices);
        for (dpi, dark) in [(96, false), (120, false), (144, true), (192, true)] {
            app.dpi = dpi;
            app.theme = Theme::get(dark);
            let pos = |x, y| (scaled(x, dpi) as isize) | ((scaled(y, dpi) as isize) << 16);
            app.hits = render_with_hits(&app, &format!("pair_toolbar_{dpi}"));
            assert_eq!(app.hit(pos(305, 70)), None);
            assert_eq!(app.hit(pos(80, 70)), None);
            for (x, page, hint, file) in [
                (266, ToPhone, "显示二维码给手机", "qr"),
                (309, FromPhone, "输入手机验证码", "keypad"),
            ] {
                let center = pos(x + 18, 70);
                for (dx, y) in [(0, 54), (35, 85), (18, 70)] {
                    assert_eq!(app.hit(pos(x + dx, y)), Some(Go(page)));
                }
                for (dx, y) in [(-1, 70), (36, 70), (18, 53), (18, 86)] {
                    assert_eq!(app.hit(pos(x + dx, y)), None);
                }
                app.message(WM_MOUSEMOVE, 0, center);
                assert_eq!(app.hover, Some(Go(page)));
                assert_eq!(panel::pair_hint(app.hover), Some(hint));
                if dpi == 96 || dpi == 144 {
                    render(&app, &format!("pair_devices_{file}_{dpi}"));
                }
                app.message(WM_MOUSEMOVE, 0, pos(50, 80));
                assert_eq!(panel::pair_hint(app.hover), None);
                app.message(WM_MOUSEMOVE, 0, center);
                app.message(WM_MOUSELEAVE, 0, 0);
                assert!(app.hover.is_none());
                app.message(WM_LBUTTONUP, 0, center);
                assert_eq!(app.page, page);
                assert_eq!(app.edits.len(), usize::from(page == FromPhone));
                assert!(app.video.is_none());
                app.act(Back);
                assert_eq!(app.page, Devices);
                assert!(app.edits.is_empty());
                app.hits = render_with_hits(&app, &format!("pair_toolbar_{dpi}"));
            }
        }
        DeleteObject(app.edit_brush);
        DestroyWindow(h);
    }
}
#[cfg(all(
    test,
    feature = "pairing",
    not(any(feature = "lab", feature = "simulation", feature = "scan"))
))]
#[test]
fn standard_device_toolbar_keeps_monitor_controls_and_idle_receive_action() {
    use crate::preview::{render, render_with_hits};
    unsafe {
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("BW test"),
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
        let mut a = App::new(h, Config::default());
        for n in 1..=3u8 {
            let mut monitor = Monitor::default();
            monitor.ingest(
                status::Reading {
                    state: if n == 2 { "IDLE" } else { "RUNNING" }.into(),
                    percent: Some(n * 24),
                    ..Default::default()
                },
                now(),
            );
            a.slots.push(Slot {
                id: n as u64,
                monitor,
                stop: Default::default(),
            });
            a.cfg.devices.push(Device {
                name: format!("打印室 · {n:02} 号机"),
                sn: format!("SIMULATED000{n}"),
                model: "H2D Pro".into(),
                ip: [10, 77, 0, 50 + n].into(),
                protected: vec![],
            });
        }
        let initial = a.cfg.clone();
        a.go(Devices);
        for (dpi, dark, stem) in [
            (96, false, "standard_devices"),
            (144, true, "standard_devices_dark"),
        ] {
            a.dpi = dpi;
            a.theme = Theme::get(dark);
            let pt = |x, y| (scaled(x, dpi) as isize) | ((scaled(y, dpi) as isize) << 16);
            a.hits = render_with_hits(&a, stem);
            for (x, y, action) in [
                (292, 28, Scan),
                (284, 70, Go(ToPhone)),
                (327, 70, Go(FromPhone)),
                (140, 152, Go(Edit(0))),
                (180, 405, Go(Edit(ADD))),
                (60, 405, Go(Home)),
                (310, 405, Go(Options)),
            ] {
                assert_eq!(a.hit(pt(x, y)), Some(action))
            }
            assert_eq!(a.hit(pt(305, 70)), None);
            for (x, page) in [(284, ToPhone), (327, FromPhone)] {
                let pos = pt(x, 70);
                a.message(WM_MOUSEMOVE, 0, pos);
                assert_eq!(a.hover, Some(Go(page)));
                if dpi == 96 {
                    render(
                        &a,
                        if page == ToPhone {
                            "standard_qr_hover"
                        } else {
                            "standard_keypad_hover"
                        },
                    );
                }
                a.message(WM_MOUSELEAVE, 0, 0);
                assert!(a.hover.is_none());
                a.message(WM_LBUTTONUP, 0, pos);
                assert_eq!(a.page, page);
                assert!(!a.scanning && a.edits.is_empty() && a.video.is_none());
                let detail = if page == ToPhone {
                    "standard_selection"
                } else {
                    "standard_info"
                };
                let hits = render_with_hits(&a, &format!("{detail}_{dpi}"));
                if page == FromPhone {
                    assert!(
                        hits.iter()
                            .any(|(_, action)| *action == Pair(transfer::PairAction::Build))
                    );
                } else {
                    assert!(
                        hits.iter()
                            .any(|(_, action)| *action == Pair(transfer::PairAction::Select(0)))
                    );
                    assert!(
                        !hits
                            .iter()
                            .any(|(_, action)| *action == Pair(transfer::PairAction::Build))
                    );
                }
                a.act(Back);
                assert_eq!(a.page, Devices);
                assert!(a.cfg == initial);
                a.hits = render_with_hits(&a, stem);
            }
        }
        DeleteObject(a.edit_brush);
        DestroyWindow(h);
    }
}

#[test]
fn f001_native_click_close_timeout_and_mid_click_replacement() {
    use crate::preview::{alarm_app, render_with_hits};
    unsafe {
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("BW test"),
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
        for case in 0..4 {
            let mut a = alarm_app();
            a.hwnd = h;
            a.hits = render_with_hits(&a, "alarm-win");
            let point = if case == 0 {
                (18 << 16) | 290
            } else {
                (48 << 16) | 128
            };
            if case == 1 {
                a.card.started = GetTickCount64().saturating_sub(8100);
                a.message(WM_TIMER, 2, 0);
            } else {
                a.message(WM_LBUTTONDOWN, 0, point);
                if case == 2 {
                    let m = &mut a.slots[0].monitor;
                    m.ingest(
                        status::Reading {
                            error: 17,
                            state: "RUNNING".into(),
                            ..Default::default()
                        },
                        2,
                    );
                    a.card = drill::Card::from_monitor(m, Some((0, 1)), "新告警".into(), true);
                    a.hits = render_with_hits(&a, "alarm-replaced");
                }
                a.message(WM_LBUTTONUP, 0, point);
            }
            assert_eq!(
                a.page,
                match case {
                    0 | 1 => Home,
                    2 => Mini,
                    _ => Detail(0),
                }
            );
            assert_eq!(a.slots[0].monitor.acknowledged(), case == 3);
            assert!(!a.visible());
            DeleteObject(a.edit_brush);
        }
        DestroyWindow(h);
    }
}
