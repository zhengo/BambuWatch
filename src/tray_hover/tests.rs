use super::*;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
const INSIDE: POINT = POINT { x: 10, y: 10 };
const ICON: RECT = RECT {
    left: 0,
    top: 0,
    right: 32,
    bottom: 32,
};

fn sample_rows() -> Vec<Row> {
    let mut rows = vec![];
    for (name, state, percent, end) in [
        ("工作室 · 一号机", "RUNNING", Some(72), Some("今天 16:42")),
        (
            "研发组 · 左侧打印机（超长设备名称与省略测试）",
            "RUNNING",
            Some(38),
            Some("明天 01:10"),
        ),
        ("模型间 · 三号机", "PAUSE", Some(46), None),
        ("原型验证 · 四号机", "RUNNING", Some(8), Some("今天 19:36")),
        ("样品室 · 五号机", "IDLE", None, None),
        ("装配间 · 六号机", "OFFLINE", Some(70), Some("昨天 20:00")),
    ] {
        let mut m = Monitor::default();
        m.ingest(
            status::Reading {
                state: state.into(),
                percent,
                minutes: Some(42),
                error: if rows.len() == 1 { 0x07008011 } else { 0 },
                ..Default::default()
            },
            1,
        );
        if state == "OFFLINE" {
            m.disconnect("offline".into(), 2);
        }
        let mut row = Row::new(name, &m);
        if row.end.is_some() {
            row.end = end.map(str::to_owned);
        }
        rows.push(row);
    }
    rows
}

struct Owner(HWND);
impl Owner {
    fn new() -> Self {
        let h = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        assert!(!h.is_null());
        Owner(h)
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

#[test]
fn hover_delay_leave_reenter_click_and_refresh() {
    let owner = Owner::new();
    let h = owner.0;
    let mut hover = Hover::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    hover.enter(h, ICON, start);
    assert!(!hover.due(h, INSIDE, at(149)));
    hover.enter(h, ICON, at(149)); // Movement on the icon must not restart the wait.
    assert!(hover.due(h, POINT { x: 31, y: 31 }, at(150)));
    assert!(!hover.due(h, INSIDE, at(160)));
    hover.invalidate();
    assert!(hover.due(h, INSIDE, at(170)));
    assert!(!hover.due(h, POINT { x: 32, y: 10 }, at(185)));
    assert!(hover.visit.is_none());
    hover.enter(h, ICON, at(200));
    assert!(!hover.due(h, POINT { x: -1, y: 0 }, at(349)));
    assert!(!hover.due(h, INSIDE, at(350)));
    hover.enter(h, ICON, at(360));
    assert!(!hover.due(h, INSIDE, at(509)));
    hover.dismiss();
    hover.enter(h, ICON, at(511));
    assert!(!hover.due(h, INSIDE, at(900)));
    assert!(!hover.due(h, POINT { x: 12, y: 32 }, at(901)));
    hover.enter(h, ICON, at(902));
    assert!(hover.due(h, INSIDE, at(1052)));
    hover.reset(h);
    println!(
        "149ms=hidden 150ms=show; in-icon move, dirty refresh, leave, click suppression, re-entry OK"
    );
}

#[test]
fn preserves_unknown_offline_and_alarm_status() {
    let rows = sample_rows();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows.iter().filter(|row| row.online).count(), 5);
    assert_eq!(rows[1].rank, 4);
    assert_eq!(rows[2].rank, 3);
    assert!(rows[2].end.is_none());
    assert!(!rows[4].active && rows[4].percent.is_none());
    assert!(!rows[5].online && rows[5].percent.is_none() && rows[5].end.is_none());
    let mut m = Monitor::default();
    m.ingest(
        status::Reading {
            state: "RUNNING".into(),
            ..Default::default()
        },
        1,
    );
    let row = Row::new("测试\n设备", &m);
    assert!(row.active && row.end.is_none() && row.percent.is_none());
    assert_eq!(row.name, "测试 设备");
    m.value.percent = Some(0);
    assert_eq!(Row::new("a", &m).percent, Some(0));
}

#[test]
fn layout_stays_on_icon_monitor_and_clear_of_pointer() {
    let mut rows = sample_rows();
    let work = rect(-1920, -400, 0, 640);
    let areas = [
        rect(-50, 640, -18, 680),
        rect(-1920, -440, -1888, -400),
        rect(-1952, 150, -1920, 184),
        rect(0, -200, 32, -160),
        rect(-320, 390, -288, 422),
    ];
    for n in [0, 1, 6, 48] {
        while rows.len() < n {
            rows.extend(sample_rows());
        }
        for dpi in [96, 120, 144, 192, 240] {
            for icon in areas {
                let l = Layout::fit(icon, work, dpi, &rows[..n]).unwrap();
                assert!(l.pos.x >= work.left && l.pos.y >= work.top);
                assert!(l.pos.x + l.size.cx <= work.right && l.pos.y + l.size.cy <= work.bottom);
                assert!(
                    l.pos.x >= icon.right
                        || l.pos.y >= icon.bottom
                        || l.pos.x + l.size.cx <= icon.left
                        || l.pos.y + l.size.cy <= icon.top
                );
                if n == 48 {
                    assert!(l.count < n && l.count > 0);
                }
                if n == 6 && dpi <= 144 {
                    assert_eq!(l.count, 6);
                }
            }
        }
    }
    assert!(Layout::fit(ICON, rect(0, 0, 120, 50), 192, &rows).is_none());
    println!(
        "100 placement cases: 0/1/6/48 devices, negative desktop, 4 edges + overflow, 100-250% DPI OK"
    );
}

#[test]
fn synthetic_frames() {
    let mut rows = sample_rows();
    let Some(dir) = std::env::var_os("BW_SYNTHETIC_OUTPUT") else {
        return;
    };
    for (stem, dpi, dark, count, height) in [
        ("light", 144, false, 6, 1080),
        ("dark", 144, true, 6, 1080),
        ("single", 96, false, 1, 1080),
        ("empty", 96, false, 0, 1080),
        ("limited", 192, true, 18, 720),
    ] {
        while rows.len() < count {
            rows.extend(sample_rows());
        }
        let area = rect(0, 0, 1600, height);
        let l = Layout::fit(
            rect(1500, height, 1532, height + 32),
            area,
            dpi,
            &rows[..count],
        )
        .unwrap();
        let frame = surface::Frame::draw(&l, &rows[..count], Theme::get(dark)).unwrap();
        frame.save_sample(&l, &std::path::Path::new(&dir).join(format!("{stem}.bmp")));
        println!(
            "{stem} synthetic DIB {}x{} visible={}/{}",
            l.size.cx, l.size.cy, l.count, count
        );
    }
}

#[test]
fn native_timer_and_offscreen_layered_popup() {
    let owner = Owner::new();
    let h = owner.0;
    let mut hover = Hover::default();
    let mut rows = sample_rows();
    let mut layout = Layout::fit(ICON, rect(0, 32, 1280, 960), 96, &rows).unwrap();
    // Show only synthetic pixels outside the virtual desktop. No real tray,
    // screenshots, mouse movement, printer traffic or production settings.
    layout.pos.x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - layout.size.cx - 100;
    let before = unsafe { GetForegroundWindow() };
    let start = Instant::now();
    hover.enter(h, ICON, start);
    assert!(hover.visit.is_some());
    loop {
        let mut msg = MSG::default();
        assert!(unsafe { GetMessageW(&mut msg, h, WM_TIMER, WM_TIMER) } > 0);
        assert_eq!(msg.wParam, TIMER);
        let now = Instant::now();
        assert!(now.duration_since(start) < Duration::from_secs(3));
        hover.enter(h, ICON, now);
        if hover.due(h, INSIDE, now) {
            break;
        }
        if hover.needs_preview(now) {
            assert!(hover.popup.paint(&layout, &rows, Theme::get(false)));
            assert_eq!(unsafe { IsWindowVisible(hover.popup.handle()) }, 0);
            hover.visit.as_mut().unwrap().prepared = true;
        }
    }
    let due = start.elapsed();
    assert!(due >= DELAY);
    assert!(hover.matches_preview(ICON));
    assert!(hover.popup.reveal());
    let shown = start.elapsed();
    let popup = hover.popup.handle();
    let ex = unsafe { GetWindowLongW(popup, GWL_EXSTYLE) } as u32;
    let flags = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT;
    assert_eq!(ex & flags, flags);
    assert_ne!(unsafe { IsWindowVisible(popup) }, 0);
    assert_ne!(unsafe { GetForegroundWindow() }, popup);
    assert_eq!(unsafe { GetForegroundWindow() }, before);
    rows[0].percent = Some(84);
    assert!(hover.popup.paint(&layout, &rows, Theme::get(true)));
    assert_eq!(popup, hover.popup.handle());
    let leave = Instant::now();
    assert!(!hover.due(h, POINT { x: 32, y: 0 }, leave));
    assert_eq!(unsafe { IsWindowVisible(popup) }, 0);
    println!(
        "Native Win32 WM_TIMER due={due:?} visible={shown:?}; focus unchanged, click-through styles, live redraw, hide call={:?}",
        leave.elapsed()
    );
}

#[test]
fn f001_tray_retains_pending_status_after_local_handling() {
    let mut m = Monitor::default();
    m.ingest(
        status::Reading {
            state: "RUNNING".into(),
            error: 17,
            ..Default::default()
        },
        1,
    );
    m.ack();
    assert!(m.handle_current());
    assert_eq!(Row::new("样机", &m).label, "待设备确认");
}
