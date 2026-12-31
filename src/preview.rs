#[test]
fn pair_form() {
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
        a.near.push(Found {
            sn: "239000000000001".into(),
            ip: "10.0.1.2".parse().unwrap(),
            name: "设备 A".into(),
            model: "H2D Pro".into(),
        });
        a.go(Edit(NEAR));
        assert_eq!(a.edits.len(), 4);
        assert_eq!(read_edit(a.edits[0]), "设备 A");
        assert_eq!(read_edit(a.edits[1]), "10.0.1.2");
        assert_eq!(read_edit(a.edits[2]), "239000000000001");
        assert_eq!(read_edit(a.edits[3]), "");
        a.save_device(NEAR);
        assert!(!a.error.is_empty());
        assert!(a.cfg.devices.is_empty());
        a.act(Back);
        assert!(a.edits.is_empty());
        DeleteObject(a.edit_brush);
        DestroyWindow(h);
    }
}
// Render the actual Win32 panel to an off-screen bitmap using synthetic readings.
use super::*;
#[test]
fn native_panel() {
    unsafe {
        for i in 0..5 {
            assert!(!win::brand_icon(i, 16).is_null(), "missing resource {i}");
        }
        let mut a = App::new(null_mut(), Config::default());
        for i in 1..=3 {
            a.near.push(Found {
                sn: format!("23900000000000{i}"),
                ip: format!("192.168.1.1{i}").parse().unwrap(),
                name: format!("打印室 · 0{i} 号机"),
                model: "H2D Pro".into(),
            })
        }
        render(&a, "pair");
        for (i, d) in a.near.drain(..).enumerate() {
            let mut monitor = Monitor::default();
            let r = status::Reading {
                state: if i == 1 { "PAUSE" } else { "RUNNING" }.into(),
                minutes: Some(32 + i as u32 * 65),
                percent: Some([76, 53, 35][i]),
                subtask_name: ["外壳_上盖.3mf", "齿轮组件.3mf", "安装支架 V3.3mf"][i].into(),
                error: if i == 1 { 0x07008011 } else { 0 },
                nozzle: Some(220),
                bed: Some(55),
                ..Default::default()
            };
            let mut r = r;
            r.update(br#"{"print":{"device":{"extruder":{"info":[{"id":0,"temp":37},{"id":1,"temp":14418140}]},"ctc":{"info":{"temp":31}}},"bed_target_temper":55,"layer_num":156,"total_layer_num":300,"spd_mag":100,"wifi_signal":"-40dBm","ams":{"tray_now":"1","ams":[{"id":"0","humidity_raw":"15","temp":27.6,"tray":[{"id":"1","tray_type":"PLA","remain":25}]}]}}}"#);
            if i != 1 {
                r.hms = vec!["0501040000030002".into(), "0501040000030004".into()]
            }
            monitor.ingest(r, now());
            a.slots.push(Slot {
                id: i as u64,
                monitor,
                stop: Default::default(),
            });
            a.cfg.devices.push(Device {
                name: d.name,
                sn: d.sn,
                ip: d.ip,
                model: d.model,
                protected: vec![],
            });
        }
        a.theme = Theme::get(false);
        render(&a, "overview");
        assert_eq!(a.ids(), [1, 0, 2]);
        assert!(a.video.is_none());
        let rows = a.tray_rows();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows.iter().filter(|r| r.end.is_some()).count(), 2);
        a.page = Detail(1);
        render(&a, "detail");
        a.page = Camera(0);
        render(&a, "camera");
        a.video = Some(camera::Session::color_sample());
        render(&a, "solid-color-test");
        a.video.take();
        a.page = Metrics(1);
        render(&a, "metrics");
        a.page = Health(1);
        render(&a, "health");
        a.page = Mini;
        a.card = drill::Card {
            title: "竹哨 · 模拟提醒（不影响打印）".into(),
            message: "耗材用尽".into(),
            line: "52%  ·  156 / 300 层  ·  AMS 1 · 2 号槽".into(),
            tone: 4,
            ..Default::default()
        };
        render(&a, "mini");
        a.page = Options;
        render(&a, "settings");
        a.dpi = 144;
        a.page = Home;
        a.theme = Theme::get(true);
        render(&a, "dark");
        DeleteObject(a.edit_brush);
    }
}
pub(crate) fn render(a: &App, stem: &str) {
    let _ = render_with_hits(a, stem);
}
pub(crate) fn render_with_hits(a: &App, stem: &str) -> Vec<(RECT, Action)> {
    unsafe {
        let (w, h) = if a.page == Mini {
            (scaled(drill::SMALL_W, a.dpi), scaled(drill::SMALL_H, a.dpi))
        } else {
            (scaled(W, a.dpi), scaled(H, a.dpi))
        };
        let dc = CreateCompatibleDC(null_mut());
        let mut info = BITMAPINFO::default();
        let hdr = &mut info.bmiHeader;
        hdr.biSize = 40;
        hdr.biWidth = w;
        hdr.biHeight = -h;
        hdr.biPlanes = 1;
        hdr.biBitCount = 32;
        let mut ptr = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
        assert!(!bitmap.is_null());
        let old = SelectObject(dc, bitmap);
        let hits = {
            let mut c = Canvas::new(dc, a.dpi, a.theme, a.hover);
            a.draw(&mut c);
            assert!(c.hits.len() >= if a.page == Mini { 2 } else { 3 });
            if stem == "overview" {
                for (row, index) in [1usize, 0, 2].into_iter().enumerate() {
                    let y = 120 + row as i32 * 94;
                    let hit = |x| {
                        c.hits
                            .iter()
                            .rev()
                            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
                            .map(|(_, a)| *a)
                    };
                    assert_eq!(hit(316), Some(Go(Camera(index))));
                    assert_eq!(
                        hit(100),
                        Some(
                            a.current_alarm(index)
                                .map(OpenAlarm)
                                .unwrap_or(Go(Detail(index)))
                        )
                    );
                }
            }
            std::mem::take(&mut c.hits)
        };
        GdiFlush();
        let bytes = std::slice::from_raw_parts(ptr as *const u8, (w * h * 4) as usize);
        assert!(bytes.iter().any(|v| *v > 0));
        if stem == "solid-color-test" {
            let center = ((217 * w + 202) * 4) as usize;
            assert_eq!(&bytes[center..center + 3], &[0x56, 0x34, 0x12]);
        }
        if a.video.is_none() && std::env::var_os("BW_PREVIEW").is_some() {
            let mut buf = b"BM".to_vec();
            for v in [
                (bytes.len() + 54) as i32,
                0,
                54,
                40,
                w,
                -h,
                0x200001,
                0,
                0,
                0,
                0,
                0,
                0,
            ] {
                buf.extend(v.to_le_bytes())
            }
            buf.extend(bytes);
            std::fs::write(format!("target/{stem}.bmp"), buf).unwrap()
        }
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        hits
    }
}

pub(crate) fn alarm_app() -> App {
    let mut a = App::new(null_mut(), Config::default());
    for i in 0..2 {
        a.cfg.devices.push(Device {
            name: format!("样机 {i}"),
            sn: format!("23900000000000{i}"),
            ip: "192.0.2.1".parse().unwrap(),
            model: "H2D Pro".into(),
            protected: vec![],
        });
        a.slots.push(Slot {
            id: i as u64 + 1,
            monitor: Monitor::default(),
            stop: Default::default(),
        });
    }
    a.slots[0].monitor.ingest(
        status::Reading {
            state: "RUNNING".into(),
            error: 0x07008011,
            ..Default::default()
        },
        1,
    );
    a.slots[0].monitor.last = Some(now());
    a.page = Mini;
    a.card = drill::Card::from_monitor(
        &a.slots[0].monitor,
        Some((0, 1)),
        "样机 0 · 设备告警".into(),
        true,
    );
    a
}
fn action_at(a: &App, x: i32, y: i32, stem: &str) -> Action {
    render_with_hits(a, stem)
        .into_iter()
        .rev()
        .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .unwrap()
        .1
}
#[test]
fn f001_open_alarm_card_reads_only_this_occurrence() {
    let mut a = alarm_app();
    let open = action_at(&a, 140, 48, "alarm-popup");
    a.act(open);
    assert_eq!(a.page, Detail(0));
    assert_eq!(a.slots[0].monitor.rank(), 4);
    assert_eq!(a.slots[0].monitor.tick(301, true), None);
    unsafe {
        DeleteObject(a.edit_brush);
    }
}

#[test]
fn f001_stale_card_and_new_fault_in_an_open_detail_stay_unread() {
    for case in 0..3 {
        let mut a = alarm_app();
        let open = a.card.open_action();
        let m = &mut a.slots[0].monitor;
        let trouble = m.value.clone();
        match case {
            0 => {
                m.ingest(status::Reading::default(), 2);
                m.ingest(trouble, 3);
            }
            1 => {
                a.slots[0].id += 1;
            }
            _ => {
                m.ingest(
                    status::Reading {
                        error: 19,
                        ..trouble
                    },
                    2,
                );
            }
        }
        a.act(open);
        assert_eq!(a.page, Home);
        assert!(!a.slots[0].monitor.acknowledged());
        unsafe {
            DeleteObject(a.edit_brush);
        }
    }
    let mut a = alarm_app();
    a.act(a.card.open_action());
    let handle = action_at(&a, 55, 370, "alarm-read");
    assert!(matches!(handle, Handle(_)));
    let m = &mut a.slots[0].monitor;
    let mut r = m.value.clone();
    r.update(br#"{"print":{"print_error":18}}"#);
    m.ingest(r, 4);
    a.act(handle);
    assert!(!a.slots[0].monitor.acknowledged());
    assert!(matches!(action_at(&a, 55, 370, "alarm-new"), ReadAlarm(_)));
    assert_eq!(a.slots[0].monitor.tick(304, true), Some(Notice::Problem));
    unsafe {
        DeleteObject(a.edit_brush);
    }
}
#[test]
fn f001_aggregate_opens_home_then_only_selected_device_is_read() {
    let mut a = alarm_app();
    let r = a.slots[0].monitor.value.clone();
    a.slots[1].monitor.ingest(r, 1);
    a.card.aggregate(2);
    let open = action_at(&a, 140, 48, "alarm-many");
    assert_eq!(open, Go(Home));
    a.act(open);
    assert!(a.slots.iter().all(|s| !s.monitor.acknowledged()));
    let action = action_at(&a, 60, 130, "alarm-home");
    let OpenAlarm(r) = action else {
        panic!("expected one printer")
    };
    a.act(action);
    assert_eq!(a.page, Detail(r.index));
    assert!(a.slots[r.index].monitor.acknowledged());
    let handle = action_at(&a, 55, 370, "alarm-selected");
    a.act(handle);
    assert!(a.slots[r.index].monitor.quiet());
    assert_eq!(
        a.slots[1 - r.index].monitor.tick(301, true),
        Some(Notice::Problem)
    );
    assert_eq!(a.slots[1 - r.index].monitor.rank(), 4);
    unsafe {
        DeleteObject(a.edit_brush);
    }
}
#[test]
fn f001_single_handled_keeps_raw_record_and_snooze_rearms() {
    let mut a = alarm_app();
    a.act(a.card.open_action());
    let snooze = action_at(&a, 165, 370, "alarm-snooze");
    assert!(matches!(snooze, Snooze(_)));
    a.act(snooze);
    assert_eq!(a.page, Home);
    assert_eq!(
        a.slots[0].monitor.tick(now() + 300, true),
        Some(Notice::Problem)
    );
    a.act(OpenAlarm(a.current_alarm(0).unwrap()));
    let handle = action_at(&a, 55, 370, "alarm-ready");
    a.act(handle);
    assert!(a.slots[0].monitor.quiet());
    assert_eq!(a.slots[0].monitor.value.error, 0x07008011);
    assert!(a.health_pages(0)[0].1.contains("待设备确认"));
    assert!(a.health_pages(0)[0].2.is_none());
    render(&a, "alarm-handled");
    unsafe {
        DeleteObject(a.edit_brush);
    }
}
#[test]
fn f001_multi_fault_pages_are_independent_and_service_is_read_only() {
    let mut a = alarm_app();
    let mut r = a.slots[0].monitor.value.clone();
    r.update(br#"{"print":{"hms":[{"attr":1,"code":131073},{"attr":"0x05010400","code":"0x00030002"}]}}"#);
    a.slots[0].monitor.ingest(r, 2);
    a.slots[0].monitor.last = Some(now());
    a.go(Home);
    a.act(OpenAlarm(a.current_alarm(0).unwrap()));
    assert!(!a.slots[0].monitor.alarms[0].read());
    let inspect = action_at(&a, 55, 370, "alarm-more");
    assert!(matches!(inspect, Inspect(_)));
    a.act(inspect);
    assert_eq!((a.page, a.offset), (Health(0), 1));
    let handle = action_at(&a, 55, 400, "alarm-fault-2");
    a.act(handle);
    assert!(a.slots[0].monitor.alarms[1].handled);
    assert_eq!(a.slots[0].monitor.rank(), 4);
    a.act(Move(1));
    assert_eq!(a.offset, 2);
    assert_eq!(action_at(&a, 55, 400, "alarm-service"), Back);
    assert!(!a.slots[0].monitor.alarms[0].read());
    a.act(Move(-1));
    a.act(Move(-1));
    assert!(!a.slots[0].monitor.alarms[0].read());
    let confirm = action_at(&a, 55, 400, "alarm-confirm-1");
    assert!(matches!(confirm, ReadAlarm(_)));
    a.act(confirm);
    assert!(a.slots[0].monitor.alarms[0].read());
    let first = action_at(&a, 55, 400, "alarm-fault-1");
    a.act(handle);
    assert_eq!(a.slots[0].monitor.rank(), 4);
    a.act(first);
    assert!(a.slots[0].monitor.quiet());
    assert_eq!(a.health_pages(0).len(), 3);
    unsafe {
        DeleteObject(a.edit_brush);
    }
}
#[test]
fn f001_test_and_ordinary_cards_never_confirm_a_fault() {
    let mut a = alarm_app();
    let test = drill::Card::from_monitor(&a.slots[0].monitor, None, "测试".into(), true);
    assert_eq!(test.open_action(), Go(History));
    let info =
        drill::Card::from_monitor(&a.slots[0].monitor, Some((0, 1)), "普通消息".into(), false);
    a.card = info;
    a.act(a.card.open_action());
    assert_eq!(a.page, Detail(0));
    assert!(!a.slots[0].monitor.acknowledged());
    assert_eq!(a.slots[0].monitor.tick(301, true), Some(Notice::Problem));
    unsafe {
        DeleteObject(a.edit_brush);
    }
}

#[test]
fn b003_fast_scroll_cannot_read_an_unpainted_alarm() {
    let mut a = alarm_app();
    let m = &mut a.slots[0].monitor;
    let mut r = m.value.clone();
    r.update(br#"{"print":{"hms":[{"attr":1,"code":196613},{"attr":2,"code":196613}]}}"#);
    m.ingest(r, 2);
    let first = m.alarms[0].id;
    m.read(first);
    a.go(Health(0));
    render(&a, "b003-first");
    a.act(Move(1));
    a.act(Move(1));
    assert_eq!(a.offset, 2);
    assert!(
        !a.slots[0].monitor.alarms[1].read(),
        "the unpainted row was acknowledged"
    );
    let confirm = action_at(&a, 55, 402, "b003-third");
    assert!(matches!(confirm, ReadAlarm(_)));
    assert!(!a.slots[0].monitor.alarms[2].read());
    a.act(confirm);
    let m = &mut a.slots[0].monitor;
    assert!(m.alarms[2].read());
    assert_eq!(m.tick(302, true), Some(Notice::Problem));
    assert_eq!(m.current().unwrap().id, m.alarms[1].id);
    unsafe {
        DeleteObject(a.edit_brush);
    }
}

#[test]
fn f001_review_stale_click_during_rotation_never_reads_the_next_alarm() {
    let mut a = alarm_app();
    let m = &mut a.slots[0].monitor;
    let mut r = m.value.clone();
    r.update(br#"{"print":{"hms":[{"attr":1,"code":196613},{"attr":"0x05010400","code":"0x00030002"}]}}"#);
    m.ingest(r, 1);
    a.card = drill::Card::from_monitor(m, Some((0, 1)), "样机 0 · 设备告警".into(), true);
    assert!(a.card.line.contains("还有 1 条异常"));
    let old = action_at(&a, 140, 48, "alarm-rotation");
    let m = &mut a.slots[0].monitor;
    assert_eq!(m.tick(301, true), Some(Notice::Problem));
    a.card = drill::Card::from_monitor(m, Some((0, 1)), "样机 0 · 设备告警".into(), true);
    let new = a.card.open_action();
    assert_ne!(new, old);
    a.act(old);
    assert_eq!(a.page, Home);
    assert!(a.slots[0].monitor.alarms.iter().all(|alarm| !alarm.read()));
    a.page = Mini;
    a.act(new);
    assert_eq!(a.page, Detail(0));
    assert!(a.slots[0].monitor.current().unwrap().read());
    assert_eq!(
        a.slots[0]
            .monitor
            .alarms
            .iter()
            .filter(|a| a.read())
            .count(),
        1
    );
    unsafe {
        DeleteObject(a.edit_brush);
    }
}
