#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use windows_sys::Win32::System::{Registry::*, SystemInformation::GetTickCount64};
pub const WAKE: u32 = WM_APP + 1;
const TRAY: u32 = WM_APP + 2;
const OPEN: u32 = WM_APP + 3;
const DRILL: u32 = WM_APP + 4;
const CLASS: *const u16 = w!("BambuWatch.Local.Tray.1");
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
pub fn icon(rank: u8) -> HICON {
    unsafe {
        LoadIconW(
            GetModuleHandleW(null()),
            (if rank == 2 { 1 } else { rank + 10 }) as usize as *const u16,
        )
    }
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
    // NOTIFYICONDATAW.szTip has space for 127 UTF-16 units and the terminator.
    // Reserve room for status and finish time before shortening device names.
    pub(crate) fn append_tray_rows(&self, text: &mut String) {
        let count = self.slots.len().min(4);
        if count == 0 {
            return;
        }
        let budget = 127usize.saturating_sub(text.encode_utf16().count()) / count;
        for (d, s) in self.cfg.devices.iter().zip(&self.slots).take(count) {
            let m = &s.monitor;
            let mut status = m.label().to_string();
            if m.online()
                && m.value.active()
                && let Some(p) = m.value.percent
            {
                status.push_str(&format!(" {p}%"));
            }
            if let Some(end) = panel::completion(m) {
                if count == 4 {
                    status.push_str(&format!(" {end}"))
                } else {
                    status.push_str(&format!(" 预计{end} 完成"))
                }
            }
            let mut room = budget
                .saturating_sub(status.encode_utf16().count() + 3)
                .min(12);
            text.push('\n');
            for ch in d.name.chars() {
                if room < ch.len_utf16() {
                    break;
                }
                text.push(if ch.is_control() { ' ' } else { ch });
                room -= ch.len_utf16();
            }
            text.push_str("  ");
            text.push_str(&status);
        }
    }
    pub fn tray(&mut self, add: bool) {
        unsafe {
            let mut rank = self
                .slots
                .iter()
                .map(|s| s.monitor.rank())
                .max()
                .unwrap_or(0);
            if rank > 0 && rank < 3 && self.slots.iter().any(|s| s.monitor.down.is_some()) {
                rank = 3
            }
            let mut text = format!(
                "竹哨 · {}/{} 在线",
                self.slots.iter().filter(|s| s.monitor.online()).count(),
                self.slots.len()
            );
            if self.slots.is_empty() {
                text.push_str("\n点击查看和添加局域网打印机")
            }
            self.append_tray_rows(&mut text);
            if !add && self.tray_ready && text == self.tray_text && rank == self.tray_rank {
                return;
            }
            let mut n = self.nid();
            n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            n.uCallbackMessage = TRAY;
            n.hIcon = icon(rank);
            copy(&mut n.szTip, &text);
            self.tray_text = text;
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
    pub fn hide(&mut self) {
        unsafe {
            self.hover = None;
            ShowWindow(self.hwnd, SW_HIDE);
            self.go(Home)
        }
    }
    pub fn show(&mut self, focus: bool) {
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
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                r.right - w - margin,
                r.bottom - h - margin,
                w,
                h,
                SWP_NOACTIVATE | if self.page == Mini { SWP_SHOWWINDOW } else { 0 },
            );
            ShowWindow(self.hwnd, if focus { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if focus {
                SetForegroundWindow(self.hwnd);
            }
            self.refresh()
        }
    }
    pub fn clear_edits(&mut self) {
        unsafe {
            for h in self.edits.drain(..) {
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
            self.input_font = font(p(15), false, false);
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
                    p(31),
                    p(panel::FIELD_TOP + j as i32 * panel::SPACING + 6),
                    p(342),
                    p(24),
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
        if msg == self.taskbar && msg != 0 {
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
            WM_CLOSE => self.hide(),
            WM_TIMER => self.tick(),
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.theme = Theme::get(is_dark());
                DeleteObject(self.edit_brush);
                self.edit_brush = CreateSolidBrush(bgr(self.theme.dim));
                self.refresh()
            }
            WM_POWERBROADCAST if w == 4 && self.video.is_some() => {
                self.hide();
                return Some(1);
            }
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
            WM_ACTIVATE
                if w & 0xffff == 0 && self.visible() && !matches!(self.page, Edit(_) | Mini) =>
            {
                self.ignore_click_until = GetTickCount64() + 180;
                self.hide()
            }
            WM_MOUSEMOVE => {
                let a = self.hit(l);
                if a != self.hover {
                    self.hover = a;
                    self.refresh()
                }
                if a.is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
            }
            WM_MOUSEACTIVATE if self.page == Mini => return Some(MA_NOACTIVATE as isize),
            WM_LBUTTONUP => {
                if let Some(a) = self.hit(l) {
                    self.act(a)
                }
            }
            WM_MOUSEWHEEL
                if matches!(
                    self.page,
                    Home | History | Devices | Metrics(_) | Fields(_) | Health(_) | Record(_)
                ) =>
            {
                self.act(Move(if (w >> 16) as i16 > 0 { -1 } else { 1 }))
            }
            TRAY => match l as u32 {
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
            },
            OPEN => {
                if self.page == Mini {
                    self.go(Home)
                } else {
                    self.show(true)
                }
            }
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
            hIcon: icon(2),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return;
        }
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("竹哨 · BambuWatch"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            W,
            H,
            null_mut(),
            null_mut(),
            wc.hInstance,
            null(),
        );
        if h.is_null() {
            return;
        }
        let pref = 2u32;
        DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&pref as *const u32).cast(),
            4,
        );
        let mut app = App::new(h, cfg);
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
        APP.with(|a| *a.borrow_mut() = Some(app));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN {
                let handled = APP.with(|cell| {
                    let mut data = cell.borrow_mut();
                    let a = data.as_mut().unwrap();
                    match msg.wParam as u16 {
                        VK_ESCAPE => {
                            if matches!(a.page, Home | Mini) {
                                a.hide()
                            } else {
                                a.act(Back)
                            }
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
        a.video.take();
        Shell_NotifyIconW(NIM_DELETE, &a.nid());
        a.clear_edits();
        DeleteObject(a.edit_brush);
        DestroyWindow(h);
    }
}
