//! A local, read-only view of the same monitors as the main tray panel.
use super::*;
use std::time::{Duration, Instant};

mod surface;
#[cfg(test)]
mod tests;

pub const TIMER: usize = 11;
const DELAY: Duration = Duration::from_millis(150);
const SAMPLE_MS: u32 = 15;
const GAP: i32 = 8;
const WIDTH: i32 = 332;
const HEADER: i32 = 46;
const FOOTER: i32 = 32;
const PAD: i32 = 10; // transparent margin for the shadow

#[derive(Clone, Copy)]
enum Phase {
    Waiting(Instant),
    Visible(Instant),
    Dismissed,
}

struct Visit {
    area: RECT,
    phase: Phase,
    prepared: bool,
}

fn contains(r: RECT, p: POINT) -> bool {
    (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
}

fn tray_rect(owner: HWND) -> Option<RECT> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: owner,
        uID: 1,
        ..Default::default()
    };
    let mut rect = RECT::default();
    (unsafe { Shell_NotifyIconGetRect(&id, &mut rect) } == 0
        && rect.left < rect.right
        && rect.top < rect.bottom)
        .then_some(rect)
}

#[derive(Default)]
pub struct Hover {
    visit: Option<Visit>,
    popup: surface::Popup,
    dirty: bool,
}

impl Hover {
    fn enter(&mut self, owner: HWND, area: RECT, now: Instant) {
        if self.visit.is_none() && unsafe { SetTimer(owner, TIMER, SAMPLE_MS, None) } != 0 {
            self.visit = Some(Visit {
                area,
                phase: Phase::Waiting(now),
                prepared: false,
            });
            self.dirty = false;
        }
    }

    pub fn invalidate(&mut self) {
        self.dirty = true;
        if let Some(visit) = &mut self.visit {
            visit.prepared = false;
        }
    }

    pub fn reset(&mut self, owner: HWND) {
        if self.visit.take().is_some() {
            unsafe {
                KillTimer(owner, TIMER);
            }
        }
        self.popup.hide();
    }

    fn dismiss(&mut self) {
        if let Some(visit) = self.visit.as_mut() {
            visit.phase = Phase::Dismissed;
        }
        self.popup.hide();
    }

    fn needs_preview(&self, now: Instant) -> bool {
        self.visit.as_ref().is_some_and(|v| {
            !v.prepared
                && matches!(v.phase, Phase::Waiting(start)
                if now.duration_since(start) >= Duration::from_millis(30))
        })
    }

    fn matches_preview(&self, icon: RECT) -> bool {
        self.visit.as_ref().is_some_and(|v| {
            let a = v.area;
            v.prepared
                && (a.left, a.top, a.right, a.bottom)
                    == (icon.left, icon.top, icon.right, icon.bottom)
        })
    }

    fn due(&mut self, owner: HWND, pt: POINT, now: Instant) -> bool {
        let Some(visit) = &mut self.visit else {
            return false;
        };
        if !contains(visit.area, pt) {
            self.reset(owner);
            return false;
        }
        let redraw = match visit.phase {
            Phase::Waiting(since) => now.duration_since(since) >= DELAY,
            Phase::Visible(last) => {
                self.dirty || now.duration_since(last) >= Duration::from_secs(1)
            }
            Phase::Dismissed => false,
        };
        if redraw {
            if matches!(visit.phase, Phase::Visible(_)) {
                visit.prepared = false;
            }
            visit.phase = Phase::Visible(now);
            self.dirty = false;
        }
        redraw
    }
}

impl App {
    pub fn tray_mouse_event(&mut self, event: u32) {
        match event {
            WM_MOUSEMOVE if self.tray_hover.visit.is_none() && !self.visible() => {
                let now = Instant::now();
                if let Some(area) = tray_rect(self.hwnd) {
                    self.tray_hover.enter(self.hwnd, area, now);
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
            | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONUP | NIN_BALLOONSHOW
            | NIN_BALLOONUSERCLICK => self.tray_hover.dismiss(),
            _ => {}
        }
    }

    pub fn tray_hover_tick(&mut self) {
        if self.tray_hover.visit.is_none() {
            return;
        }
        let mut pt = POINT::default();
        if self.visible() || unsafe { GetCursorPos(&mut pt) } == 0 {
            self.tray_hover.reset(self.hwnd);
            return;
        }
        let now = Instant::now();
        let reveal = self.tray_hover.due(self.hwnd, pt, now);
        if !reveal && !self.tray_hover.needs_preview(now) {
            return;
        }
        // Revalidate against Explorer before drawing, including after a tray reflow.
        let Some(icon) = tray_rect(self.hwnd).filter(|r| contains(*r, pt)) else {
            self.tray_hover.reset(self.hwnd);
            return;
        };
        // Prepare the first pixels while hidden so font initialization does
        // not add a second delay. New status, theme or position invalidates it.
        if !self.tray_hover.matches_preview(icon) {
            let rows = self.tray_rows();
            let Some(layout) = Layout::at_icon(icon, &rows) else {
                self.tray_hover.reset(self.hwnd);
                return;
            };
            if !self.tray_hover.popup.paint(&layout, &rows, self.theme) {
                self.tray_hover.reset(self.hwnd);
                return;
            }
            if let Some(visit) = &mut self.tray_hover.visit {
                visit.area = icon;
                visit.prepared = true;
            }
        }
        if reveal
            && (unsafe { GetCursorPos(&mut pt) } == 0
                || !contains(icon, pt)
                || !self.tray_hover.popup.reveal())
        {
            self.tray_hover.reset(self.hwnd);
        }
    }

    pub fn tray_rows(&self) -> Vec<Row> {
        self.sorted_printers()
            .into_iter()
            .map(|i| Row::new(&self.cfg.devices[i].name, &self.slots[i].monitor))
            .collect()
    }
}

pub struct Row {
    name: String,
    online: bool,
    label: String,
    rank: u8,
    active: bool,
    percent: Option<u8>,
    pub end: Option<String>,
}

impl Row {
    fn new(name: &str, m: &Monitor) -> Self {
        let online = m.online();
        let active = online && m.value.active() && !m.value.cancelled();
        Self {
            name: name
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect(),
            online,
            label: if m.ams_handled {
                "待设备确认"
            } else {
                m.label()
            }
            .into(),
            rank: m.rank(),
            active,
            percent: active.then_some(m.value.percent).flatten(),
            end: panel::completion(m),
        }
    }

    fn height(&self) -> i32 {
        if self.active { 56 } else { 38 }
    }
}

struct Layout {
    pos: POINT,
    size: SIZE,
    dpi: i32,
    count: usize,
    height: i32,
}

impl Layout {
    fn at_icon(icon: RECT, rows: &[Row]) -> Option<Self> {
        unsafe {
            let monitor = MonitorFromRect(&icon, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let (mut dx, mut dy) = (96, 96);
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            Self::fit(icon, info.rcWork, dx as i32, rows)
        }
    }

    // Work area and icon are in physical virtual-desktop pixels, including negative origins.
    fn fit(icon: RECT, work: RECT, dpi: i32, rows: &[Row]) -> Option<Self> {
        let width = work.right - work.left;
        let height = work.bottom - work.top;
        if width < 1 || height < 1 {
            return None;
        }
        let dpi = dpi.clamp(72, 480).min(width * 96 / (WIDTH + 2 * PAD));
        if dpi < 48 {
            return None;
        }
        let cx = scaled(WIDTH + 2 * PAD, dpi);
        let gap = scaled(GAP, dpi);
        let above = work.bottom.min(icon.top - gap) - work.top;
        let below = work.bottom - work.top.max(icon.bottom + gap);
        let side = icon.right + gap + cx <= work.right || icon.left - gap - cx >= work.left;
        let vertical = above.max(below);
        let side = side
            && (icon.right <= work.left
                || icon.left >= work.right
                || vertical < scaled(HEADER + 2 * PAD + 56 + FOOTER, dpi));
        let available = if side { height } else { vertical };
        let limit = available * 96 / dpi - 2 * PAD;
        let mut used = HEADER;
        let mut count = 0;
        for row in rows {
            if used + row.height() > limit {
                break;
            }
            used += row.height();
            count += 1;
        }
        if rows.is_empty() {
            used += 48;
        } else if count < rows.len() {
            while count > 0 && used + FOOTER > limit {
                count -= 1;
                used -= rows[count].height();
            }
            used += FOOTER;
        }
        if used > limit {
            return None;
        }
        let cy = scaled(used + 2 * PAD, dpi);
        let (x, y) = if side {
            let x = if icon.right + gap + cx <= work.right {
                icon.right + gap
            } else {
                icon.left - gap - cx
            };
            (x, (icon.top + icon.bottom - cy) / 2)
        } else {
            let y = if above >= below {
                icon.top - gap - cy
            } else {
                icon.bottom + gap
            };
            ((icon.left + icon.right - cx) / 2, y)
        };
        Some(Self {
            pos: POINT {
                x: x.clamp(work.left, work.right - cx),
                y: y.clamp(work.top, work.bottom - cy),
            },
            size: SIZE { cx, cy },
            dpi,
            count,
            height: used,
        })
    }
}
