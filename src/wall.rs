//! Full-monitor contact sheet. The ID list is frozen while viewing, even if a
//! printer finishes or changes priority. Each feed owns exactly one session.
use super::*;
use crate::{
    camera::{Session, View},
    decoder::{DisplayMode, Frame},
};
#[cfg(feature = "pairing")]
use windows_sys::Win32::System::RemoteDesktop::*;

const BAR_TIMER: usize = 9;
const BG: u32 = 0xeaf6f2;
const TILE: u32 = 0xffffff;
const MINT: u32 = 0x007c64;
const TOP: i32 = 68;

struct Feed {
    id: usize,
    session: Session,
}
pub struct Grid {
    feeds: Vec<Feed>,
    focus: Option<usize>,
    controls: bool,
    pub pressed: Option<Action>,
}

impl App {
    pub fn open_grid(&mut self) {
        if self.page != Home
            || self.slots.is_empty()
            || self.hwnd.is_null()
            || !self.visible()
            || cfg!(any(
                test,
                feature = "lab",
                feature = "scan",
                feature = "simulation"
            ))
        {
            return;
        }
        let ids = self.sorted_printers();
        let page = self.offset;
        self.go(Wall);
        self.camera_offset = page;
        let feeds = ids
            .into_iter()
            .map(|id| Feed {
                id,
                session: Session::start(self.cfg.devices[id].clone(), self.hwnd),
            })
            .collect();
        self.wall = Some(Grid {
            feeds,
            focus: None,
            controls: true,
            pressed: None,
        });
        #[cfg(feature = "pairing")]
        unsafe {
            WTSRegisterSessionNotification(self.hwnd, NOTIFY_FOR_THIS_SESSION);
        }
        self.size_grid();
    }
    pub fn size_grid(&mut self) {
        unsafe {
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut info) == 0 {
                self.hide();
                return;
            }
            let r = info.rcMonitor;
            let (mut dx, mut dy) = (96, 96);
            GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            self.dpi = (dx as i32).min(w * 96 / 540).min(h * 96 / 360).max(48);
            let square = 1u32;
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&square as *const u32).cast(),
                4,
            );
            self.show_at(r.left, r.top, w, h, true);
        }
    }
    pub fn close_grid(&mut self) {
        if self.wall.take().is_none() {
            return;
        }
        unsafe {
            KillTimer(self.hwnd, BAR_TIMER);
            #[cfg(feature = "pairing")]
            WTSUnRegisterSessionNotification(self.hwnd);
            let rounded = 2u32;
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&rounded as *const u32).cast(),
                4,
            );
        }
    }
    pub fn grid_back(&mut self) {
        if self.wall.as_ref().is_some_and(|g| g.focus.is_some()) {
            self.focus_grid(None)
        } else {
            self.go(Home)
        }
    }
    pub fn focus_grid(&mut self, focus: Option<usize>) {
        let Some(grid) = self.wall.as_mut() else {
            return;
        };
        if focus.is_some_and(|i| i >= grid.feeds.len()) {
            return;
        }
        grid.focus = focus;
        grid.controls = true;
        grid.pressed = None;
        for (index, feed) in grid.feeds.iter().enumerate() {
            feed.session.target(
                match focus {
                    None => DisplayMode::Tile,
                    Some(i) if i == index => DisplayMode::Full,
                    _ => DisplayMode::Hidden,
                },
                None,
            )
        }
        self.hits.clear();
        self.hover = None;
        unsafe {
            KillTimer(self.hwnd, BAR_TIMER);
        }
        self.grid_mouse();
        self.refresh();
    }
    pub fn grid_step(&mut self, delta: isize) {
        if let Some(grid) = self.wall.as_ref()
            && let Some(i) = grid.focus
        {
            let next = (i as isize + delta).rem_euclid(grid.feeds.len() as isize);
            self.focus_grid(Some(next as usize))
        }
    }
    pub fn grid_mouse(&mut self) {
        if let Some(g) = self.wall.as_mut()
            && g.focus.is_some()
        {
            unsafe {
                SetTimer(self.hwnd, BAR_TIMER, 3000, None);
            }
            if !g.controls {
                g.controls = true;
                self.refresh()
            }
        }
    }
    pub fn grid_timeout(&mut self) {
        unsafe {
            KillTimer(self.hwnd, BAR_TIMER);
        }
        if let Some(g) = self.wall.as_mut()
            && g.focus.is_some()
        {
            if g.pressed.is_some() {
                self.grid_mouse();
                return;
            }
            g.controls = false;
            self.hover = None;
            self.hits.clear();
            self.refresh()
        }
    }
    pub fn retry_feed(&mut self, n: usize) {
        let Some(g) = self.wall.as_mut() else { return };
        let Some(feed) = g.feeds.get_mut(n) else {
            return;
        };
        if !matches!(feed.session.view(), View::Error(_)) {
            return;
        }
        feed.session = Session::start(self.cfg.devices[feed.id].clone(), self.hwnd);
        if g.focus == Some(n) {
            feed.session.target(DisplayMode::Full, None);
        }
        self.hits.clear();
        self.refresh()
    }

    // Double-buffer only the invalidated tile, not an entire 4K desktop per arriving frame.
    pub fn paint_grid(&mut self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let target = BeginPaint(self.hwnd, &mut ps);
            let r = ps.rcPaint;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w > 0 && h > 0 {
                let mut bounds = RECT::default();
                GetClientRect(self.hwnd, &mut bounds);
                let dc = CreateCompatibleDC(target);
                let bmp = CreateCompatibleBitmap(target, w, h);
                let buffered = !dc.is_null() && !bmp.is_null();
                let old = if buffered {
                    SetViewportOrgEx(dc, -r.left, -r.top, null_mut());
                    SelectObject(dc, bmp)
                } else {
                    null_mut()
                };
                {
                    let mut c = Canvas::new(
                        if buffered { dc } else { target },
                        self.dpi,
                        Theme::get(false),
                        self.hover,
                    );
                    let units = |value: i32| (value * 96 + self.dpi - 1) / self.dpi;
                    self.draw_grid(&mut c, units(bounds.right), units(bounds.bottom), &r);
                    self.hits = std::mem::take(&mut c.hits);
                }
                if buffered {
                    SetViewportOrgEx(dc, 0, 0, null_mut());
                    BitBlt(target, r.left, r.top, w, h, dc, 0, 0, SRCCOPY);
                    SelectObject(dc, old);
                }
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                if !dc.is_null() {
                    DeleteDC(dc);
                }
            }
            EndPaint(self.hwnd, &ps);
        }
    }
    fn draw_grid(&self, c: &mut Canvas, w: i32, h: i32, dirty: &RECT) {
        c.fill(0, 0, w, h, 0, BG);
        let Some(grid) = &self.wall else { return };
        let count = grid.feeds.len();
        if let Some(n) = grid.focus {
            let feed = &grid.feeds[n];
            let view = feed.session.view();
            c.hit(0, 0, w, h, Back);
            draw_video(c, 0, 0, w, h, &view, n);
            if grid.controls || !matches!(view, View::Live(_)) {
                c.fill(0, 0, w, 58, 0, TILE);
                c.button(14, 11, 105, 36, "返回平铺", false, Back);
                c.text(
                    135,
                    0,
                    w - 360,
                    58,
                    &self.cfg.devices[feed.id].name,
                    17,
                    true,
                    0x163c36,
                );
                c.right(
                    w - 223,
                    0,
                    85,
                    58,
                    &format!("{} / {}", n + 1, count),
                    14,
                    false,
                    c.theme.sub,
                );
                c.icon(w - 131, 13, '\u{e76b}', StepFeed(-1));
                c.icon(w - 91, 13, '\u{e76c}', StepFeed(1));
                c.icon(w - 46, 13, '\u{e8bb}', Go(Home));
            }
            return;
        }
        c.fill(0, 0, w, 57, 0, TILE);
        c.fill(0, 57, w, 1, 0, 0xd2e9e2);
        c.logo(20, 13);
        c.text(64, 0, 100, 58, "全部监控", 19, true, 0x163c36);
        c.text(164, 1, 90, 58, &format!("{count} 台"), 14, false, MINT);
        c.right(
            234,
            0,
            w - 376,
            58,
            if w >= 720 {
                "点击画面全屏   ·   Esc 返回"
            } else {
                "点击画面全屏"
            },
            13,
            false,
            c.theme.sub,
        );
        c.button(w - 121, 11, 103, 36, "返回概览", false, Back);
        let layout = Layout::new(w, h, count as i32);
        for (n, feed) in grid.feeds.iter().enumerate() {
            let (x, y, tw, th) = layout.tile(n as i32);
            let rect = RECT {
                left: c.p(x),
                top: c.p(y),
                right: c.p(x + tw),
                bottom: c.p(y + th),
            };
            feed.session.target(
                if rect.right - rect.left <= 510 {
                    DisplayMode::Compact
                } else {
                    DisplayMode::Tile
                },
                Some(rect),
            );
            let action = FocusFeed(n);
            c.hit(x, y, tw, th, action);
            let view = feed.session.view();
            let footer = layout.footer;
            let pad = layout.pad;
            let vh = (th - footer - pad).max(1);
            let vw = (tw - 2 * pad).max(1);
            if rect.left >= dirty.right
                || rect.top >= dirty.bottom
                || rect.right <= dirty.left
                || rect.bottom <= dirty.top
            {
                // Rebuild hit zones even for tiles outside this paint request.
                if matches!(view, View::Error(_)) {
                    retry_zone(c, x + pad, y + pad, vw, vh, n, false)
                }
                continue;
            }
            let m = &self.slots[feed.id].monitor;
            let tone = c.theme.tone(m.rank());
            let hot = c.hover == Some(action);
            c.fill(x, y, tw, th, 12, if hot { 0x49c6a0 } else { 0xcfe6df });
            c.fill(x + 1, y + 1, (tw - 2).max(1), (th - 2).max(1), 11, TILE);
            draw_video(c, x + pad, y + pad, vw, vh, &view, n);
            if footer > 0 {
                let fy = y + pad + vh;
                let status = if m.online()
                    && m.value.active()
                    && let Some(p) = m.value.percent
                {
                    format!("{}  {p}%", m.label())
                } else {
                    m.label().to_string()
                };
                let right = if tw >= 285 { 146 } else { 34 };
                c.fill(x + 12, fy + footer / 2 - 4, 8, 8, 4, tone);
                c.text(
                    x + 28,
                    fy,
                    (tw - 30 - right).max(1),
                    footer,
                    &self.cfg.devices[feed.id].name,
                    if footer > 30 { 15 } else { 12 },
                    true,
                    0x163c36,
                );
                if tw >= 285 {
                    c.right(x + tw - 146, fy, 104, footer, &status, 13, true, tone)
                }
                c.glyph(
                    x + tw - 36,
                    fy,
                    30,
                    footer,
                    '\u{e740}',
                    14,
                    if hot { MINT } else { 0x4e7470 },
                );
            }
        }
    }
}

// Compute the best fit for the actual display, rather than a fixed camera count.
// The final row is centred. Keep the same footer size in layout and rendering.
struct Layout {
    screen: i32,
    count: i32,
    cols: i32,
    top: i32,
    width: i32,
    height: i32,
    footer: i32,
    gap: i32,
    pad: i32,
}
impl Layout {
    fn new(w: i32, h: i32, count: i32) -> Self {
        let gap = if count > 16 {
            5
        } else if count > 6 {
            9
        } else {
            14
        };
        let pad = if count > 12 { 3 } else { 6 };
        let mut best = Self {
            screen: w,
            count,
            cols: 1,
            top: TOP,
            width: 1,
            height: 1,
            footer: 0,
            gap,
            pad,
        };
        let mut score = 0;
        for cols in 1..=count {
            let rows = (count + cols - 1) / cols;
            let cw = (w - 32 - (cols - 1) * gap) / cols;
            let ch = (h - TOP - 16 - (rows - 1) * gap) / rows;
            let footer = if ch >= 210 && cw >= 280 {
                44
            } else if ch >= 110 {
                32
            } else if ch >= 55 {
                22
            } else {
                0
            };
            let width = (cw - 2 * pad).min((ch - footer - pad) * 16 / 9);
            if width <= score {
                continue;
            }
            score = width;
            let height = (width * 9 / 16).max(1) + footer + pad;
            let top = TOP + (h - TOP - 16 - rows * height - (rows - 1) * gap) / 2;
            best = Self {
                screen: w,
                count,
                cols,
                top,
                width: width + 2 * pad,
                height,
                footer,
                gap,
                pad,
            }
        }
        best
    }
    fn tile(&self, n: i32) -> (i32, i32, i32, i32) {
        let row = n / self.cols;
        let col = n % self.cols;
        let items = self.cols.min(self.count - row * self.cols);
        let start = (self.screen - items * self.width - (items - 1) * self.gap) / 2;
        (
            start + col * (self.width + self.gap),
            self.top + row * (self.height + self.gap),
            self.width,
            self.height,
        )
    }
}
fn retry_zone(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, n: usize, paint: bool) {
    if w < 100 || h < 90 {
        return;
    }
    let offset = if h >= 210 {
        55
    } else if h >= 154 {
        38
    } else if h >= 120 {
        23
    } else {
        9
    };
    let top = y + h / 2 + offset;
    let left = x + (w - 86) / 2;
    if paint {
        c.button(left, top, 86, 30, "重试", true, RetryFeed(n))
    } else {
        c.hit(left, top, 86, 30, RetryFeed(n))
    }
}
fn mark(c: &Canvas, center: i32, cy: i32, size: i32) {
    let side = c.p(size);
    if size >= 32 {
        let r = size / 2;
        c.fill(
            center - r - 9,
            cy - r - 9,
            size + 18,
            size + 18,
            r + 9,
            0xd0f4e6,
        );
        for (dx, dy, d, col) in [
            (-r - 19, 6, 7, 0x77d9bc),
            (r + 13, -11, 6, 0xf8bf65),
            (r + 20, 8, 4, 0x47bdab),
        ] {
            c.fill(center + dx, cy + dy, d, d, d / 2, col)
        }
    }
    unsafe {
        DrawIconEx(
            c.dc,
            c.p(center) - side / 2,
            c.p(cy) - side / 2,
            brand_icon(2, side),
            side,
            side,
            0,
            null_mut(),
            DI_NORMAL,
        );
    }
}
fn draw_video(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, view: &View, n: usize) {
    if let View::Live(f) = view {
        c.fill(x, y, w, h, 0, 0xdff1ed);
        draw_frame(c, x, y, w, h, f);
        return;
    }
    c.fill(x, y, w, h, 10, 0xe5f8f1);
    let cx = x + w / 2;
    let mid = y + h / 2;
    let failed = matches!(view, View::Error(_));
    let title = if failed {
        "暂时无法显示画面"
    } else {
        "正在连接相机…"
    };
    if h >= 154 && w >= 148 {
        let large = h >= 210;
        let size = if large { 56 } else { 36 };
        let cy = mid
            - if !failed {
                20
            } else if large {
                52
            } else {
                41
            };
        mark(c, cx, cy, size);
        let yy = cy + size / 2 + 13;
        c.center(
            x + 4,
            yy,
            w - 8,
            24,
            title,
            if large { 16 } else { 14 },
            true,
            0x145d50,
        );
        if let View::Error(msg) = view {
            c.center(
                x + 6,
                yy + 23,
                w - 12,
                22,
                if w >= 330 {
                    msg
                } else {
                    "点击画面查看原因"
                },
                12,
                false,
                0x426962,
            );
        }
    } else if h >= 90 && w >= 110 {
        let cy = mid - if failed { 29 } else { 14 };
        mark(c, cx, cy, if h >= 120 { 32 } else { 22 });
        c.center(
            x,
            cy + if h >= 120 { 22 } else { 14 },
            w,
            20,
            if failed {
                "画面不可用"
            } else {
                "连接中…"
            },
            12,
            true,
            0x145d50,
        );
    } else if w >= 92 && h >= 26 {
        mark(c, cx - 32, mid, 18);
        c.center(
            x + 22,
            y,
            w - 22,
            h,
            if failed { "无画面" } else { "连接中" },
            11,
            true,
            0x145d50,
        );
    } else if w >= 18 && h >= 18 {
        mark(c, cx, mid, 16)
    }
    if failed {
        retry_zone(c, x, y, w, h, n, true)
    }
}
pub fn draw_frame(c: &Canvas, x: i32, y: i32, w: i32, h: i32, f: &Frame) {
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = f.width as i32;
    info.bmiHeader.biHeight = -(f.height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let (cw, ch) = (c.p(x + w) - c.p(x), c.p(y + h) - c.p(y));
    let dw = ((ch as usize * f.width / f.height) as i32).min(cw).max(1);
    let dh = ((cw as usize * f.height / f.width) as i32).min(ch).max(1);
    unsafe {
        StretchDIBits(
            c.dc,
            c.p(x) + (cw - dw) / 2,
            c.p(y) + (ch - dh) / 2,
            dw,
            dh,
            0,
            0,
            f.width as i32,
            f.height as i32,
            f.pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}
