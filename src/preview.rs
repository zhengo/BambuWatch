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
            assert!(!win::icon(i).is_null(), "missing resource {i}");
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
                file: ["外壳_上盖.3mf", "齿轮组件.3mf", "安装支架 V3.3mf"][i].into(),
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
        let mut tip = "竹哨 · 3/3 在线".to_string();
        a.append_tray_rows(&mut tip);
        assert_eq!(tip.matches("预计").count(), 2);
        assert!(tip.lines().last().unwrap().ends_with("完成"));
        assert!(!tip.contains("余"));
        assert!(tip.encode_utf16().count() <= 127);
        let names = a
            .cfg
            .devices
            .iter()
            .map(|d| d.name.clone())
            .collect::<Vec<_>>();
        for d in &mut a.cfg.devices {
            d.name = "多设备测试打印工作室 · 远端打印机".into()
        }
        let mut long_tip = "竹哨 · 3/3 在线".to_string();
        a.append_tray_rows(&mut long_tip);
        assert!(long_tip.encode_utf16().count() <= 127 && long_tip.ends_with("完成"));
        for (d, name) in a.cfg.devices.iter_mut().zip(names) {
            d.name = name
        }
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
                    let y = 137 + row as i32 * 111;
                    let hit = |x| {
                        c.hits
                            .iter()
                            .rev()
                            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
                            .map(|(_, a)| *a)
                    };
                    assert_eq!(hit(368), Some(Go(Camera(index))));
                    assert_eq!(hit(100), Some(Go(Detail(index))));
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
