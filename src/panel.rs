use super::*;
pub const FIELD_TOP: i32 = 128;
pub const SPACING: i32 = 72;
fn mins(v: Option<u32>) -> String {
    match v {
        Some(0) => "不足 1 分钟".into(),
        Some(n) if n >= 60 => format!("{} 小时 {} 分", n / 60, n % 60),
        Some(n) => format!("{n} 分钟"),
        None => "估算中".into(),
    }
}
fn temp(v: Option<i32>) -> String {
    v.map(|n| format!("{n}°C")).unwrap_or_else(|| "—".into())
}
pub(crate) fn completion_at(current_minute: u32, remaining: u32) -> String {
    let end = u64::from(current_minute) + u64::from(remaining);
    let day = match end / 1440 {
        0 => "今天".to_owned(),
        1 => "明天".to_owned(),
        2 => "后天".to_owned(),
        days => format!("{days} 天后"),
    };
    format!("{day} {:02}:{:02}", end / 60 % 24, end % 60)
}
pub(crate) fn completion(m: &Monitor) -> Option<String> {
    let r = &m.value;
    if !m.online()
        || r.cancelled()
        || !matches!(r.state.as_str(), "RUNNING" | "PREPARE" | "SLICING")
    {
        return None;
    }
    let remaining = r.minutes?;
    let t = store::time();
    Some(completion_at(
        u32::from(t.wHour) * 60 + u32::from(t.wMinute),
        remaining,
    ))
}
fn eta(m: &Monitor) -> String {
    completion(m)
        .map(|s| format!("预计{s} 完成"))
        .unwrap_or_default()
}

#[test]
fn completion_times() {
    assert_eq!(completion_at(9 * 60 + 5, 5), "今天 09:10");
    assert_eq!(completion_at(23 * 60 + 55, 5), "明天 00:00");
    assert_eq!(completion_at(21 * 60, 203), "明天 00:23");
    assert_eq!(completion_at(23 * 60, 412), "明天 05:52");
    assert_eq!(completion_at(10 * 60, 2880), "后天 10:00");
    assert_eq!(completion_at(0, 4320), "3 天后 00:00");
}
#[cfg(feature = "pairing")]
pub(crate) fn pair_hint(a: Option<Action>) -> Option<&'static str> {
    match a {
        Some(Go(ToPhone)) => Some("显示二维码给手机"),
        Some(Go(FromPhone)) => Some(if cfg!(any(feature = "simulation", feature = "lab")) {
            "输入手机验证码"
        } else {
            "从手机接收"
        }),
        _ => None,
    }
}

impl App {
    pub fn draw(&self, c: &mut Canvas) {
        if self.page == Mini {
            self.draw_card(c);
            return;
        }
        let t = c.theme;
        c.fill(0, 0, W, H, 0, t.bg);
        if self.page == Home {
            c.logo(20, 17);
            c.text(62, 12, 52, 40, "竹哨", 21, true, t.fg);
            if self.slots.is_empty() {
                c.text(111, 16, 87, 36, "BambuWatch", 12, false, t.sub);
            } else {
                let hot = c.hover == Some(AllCameras);
                c.fill(110, 17, 84, 32, 8, if hot { 0x00855c } else { t.tint });
                let ink = if hot { 0xffffff } else { t.accent };
                for x in [118, 125] {
                    for y in [27, 34] {
                        c.fill(x, y, 5, 5, 1, ink);
                    }
                }
                c.text(136, 17, 56, 32, "全部监控", 12, true, ink);
                c.hit(110, 15, 84, 36, AllCameras);
            }
            c.fill(201, 17, 108, 32, 9, t.dim);
            for (x, by_name, label) in [(203, false, "按状态"), (255, true, "按名称")] {
                let action = SortByName(by_name);
                let active = self.cfg.sort_by_name == by_name;
                if active {
                    c.fill(x, 19, 52, 28, 7, 0x00855c)
                } else if c.hover == Some(action) {
                    c.fill(x, 19, 52, 28, 7, t.tint)
                }
                c.center(
                    x,
                    19,
                    52,
                    28,
                    label,
                    12,
                    active,
                    if active { 0xffffff } else { t.fg },
                );
                c.hit(x, 15, 52, 36, action);
            }
            c.icon(
                316,
                17,
                if self.muted > now() {
                    '\u{e7ed}'
                } else {
                    '\u{ea8f}'
                },
                Mute,
            );
        } else {
            if self.page == Devices
                && cfg!(any(
                    feature = "simulation",
                    feature = "lab",
                    feature = "scan"
                ))
            {
                c.logo(15, 17)
            } else {
                c.icon(12, 17, '\u{e72b}', Back);
            }
            let title = match self.page {
                History => "事件记录",
                Options => "偏好设置",
                Diagnostics => "诊断日志",
                #[cfg(feature = "scan")]
                Devices => {
                    if cfg!(feature = "scan-lan") {
                        "设备管理 · 扫码测试"
                    } else {
                        "设备管理 · 扫码演示"
                    }
                }
                #[cfg(feature = "simulation")]
                Devices => "设备管理 · 离线模拟",
                #[cfg(all(feature = "lab", not(feature = "simulation")))]
                Devices => "设备管理 · 联调",
                #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
                Devices => "设备管理",
                #[cfg(feature = "pairing")]
                FromPhone => {
                    if cfg!(any(
                        feature = "simulation",
                        feature = "lab",
                        feature = "scan"
                    )) {
                        "输入手机验证码"
                    } else {
                        "从手机接收"
                    }
                }
                #[cfg(feature = "pairing")]
                ToPhone => "显示二维码给手机",
                Edit(i) if i < NEAR => "编辑打印机",
                Edit(_) => "连接打印机",
                Detail(_) => "设备详情",
                Camera(_) => "实时画面",
                Metrics(_) => "实时参数",
                Fields(_) => "设备上报数值",
                Health(_) => "告警与保养",
                Record(_) => "事件详情",
                _ => "",
            };
            c.text(54, 12, 240, 41, title, 19, true, t.fg);
        }
        c.icon(354, 17, '\u{e8bb}', Hide);
        match self.page {
            #[cfg(feature = "pairing")]
            FromPhone | ToPhone => self.draw_pair(c),
            Home | Devices => self.dashboard(c),
            Options => self.options(c),
            History => self.events(c),
            Diagnostics => self.diagnostics_page(c),
            Detail(i) => self.detail(c, i),
            Camera(i) => self.camera_page(c, i),
            Metrics(i) | Fields(i) => self.metrics_page(c, i),
            Health(i) | Record(i) => self.message_page(c, i),
            Mini | Wall => unreachable!(),
            Edit(i) => self.edit_form(c, i),
        }
    }
    fn dashboard(&self, c: &mut Canvas) {
        let t = c.theme;
        let ids = self.ids();
        let total = self.slots.len();
        let online = self.slots.iter().filter(|s| s.monitor.online()).count();
        let alerts = self
            .slots
            .iter()
            .filter(|s| s.monitor.severity >= 3)
            .count();
        let busy = self
            .slots
            .iter()
            .filter(|s| s.monitor.online() && s.monitor.value.active())
            .count();
        let title = if self.page == Home && !self.error.is_empty() {
            self.error.clone()
        } else if total == 0 {
            if ids.is_empty() {
                if self.scanning {
                    "正在搜寻局域网设备".into()
                } else {
                    "尚未连接打印机".into()
                }
            } else {
                format!("发现 {} 台打印机   ·   待配对", ids.len())
            }
        } else if alerts > 0 {
            format!("{online}/{total} 在线    ·    {alerts} 台需要处理")
        } else if !self.near.is_empty() {
            format!("{online}/{total} 在线    ·    {} 台待配对", self.near.len())
        } else {
            format!("{online}/{total} 在线    ·    {busy} 台任务进行中")
        };
        if cfg!(feature = "pairing") && self.page == Devices {
            #[cfg(feature = "pairing")]
            {
                let hint = pair_hint(c.hover);
                let preview = cfg!(any(
                    feature = "lab",
                    feature = "simulation",
                    feature = "scan"
                ));
                let status = if preview {
                    format!("{total} 台样机")
                } else {
                    title
                };
                let color = if hint.is_some() {
                    t.accent
                } else if alerts > 0 && !preview {
                    t.red
                } else {
                    t.fg
                };
                c.text(20, 62, 264, 38, hint.unwrap_or(&status), 14, true, color);
                c.pair_icons();
                #[cfg(not(any(feature = "simulation", feature = "lab", feature = "scan")))]
                c.icon(316, 17, '\u{e72c}', Scan);
            }
        } else {
            c.text(
                20,
                66,
                268,
                32,
                &title,
                14,
                true,
                if alerts > 0 || !self.error.is_empty() {
                    t.red
                } else {
                    t.fg
                },
            );
            if self.scanning {
                c.right(275, 65, 108, 34, "正在发现…", 13, false, t.accent);
            } else {
                c.glyph(285, 66, 26, 32, '\u{e72c}', 13, t.accent);
                c.text(314, 66, 74, 32, "发现设备", 13, true, t.accent);
                c.hit(278, 63, 106, 38, Scan)
            }
        }
        if ids.is_empty() {
            c.fill(165, 164, 74, 74, 22, t.tint);
            c.glyph(165, 164, 74, 74, '\u{e749}', 31, t.accent);
            c.center(
                13,
                255,
                378,
                34,
                if self.scanning {
                    "正在查找拓竹打印机"
                } else {
                    "还没有发现设备"
                },
                18,
                true,
                t.fg,
            );
            let msg = if self.scanning {
                "正在接收局域网内的设备广播，约需 15 秒"
            } else if self.scan_count < 2 {
                "发现端口可能被占用，可手动添加设备"
            } else {
                "请确认设备在线且电脑与打印机处于同一网段"
            };
            c.center(12, 296, 380, 26, msg, 13, false, t.sub);
            c.button(123, 345, 158, 38, "手动添加设备", true, Go(Edit(ADD)));
        } else {
            for (n, &i) in ids.iter().skip(self.offset).take(STEP).enumerate() {
                let y = 110 + n as i32 * 111;
                if i >= NEAR {
                    self.near_row(c, y, i)
                } else {
                    self.device_row(c, y, i)
                }
            }
        }
        if ids.len() > STEP {
            self.pager(c, ids.len(), STEP)
        } else if !ids.is_empty() {
            let msg = if !self.near.is_empty() {
                "在打印机的网络设置中查看 8 位访问码"
            } else if self.muted > now() {
                "提示音已暂时关闭，点击右上角恢复"
            } else {
                if cfg!(feature = "scan") {
                    "仅虚构设备  ·  扫码后在电脑点一次允许"
                } else if cfg!(feature = "simulation") {
                    "虚构设备  ·  不接入网络，不保存配对"
                } else if cfg!(feature = "lab") {
                    "仅接收虚构设备  ·  退出后清空"
                } else {
                    "局域网只读监控   ·   关闭面板后继续运行"
                }
            };
            c.center(14, 444, 376, 27, msg, 12, false, t.sub)
        }
        c.fill(0, 479, W, 1, 0, t.line);
        if cfg!(any(
            feature = "simulation",
            feature = "lab",
            feature = "scan"
        )) && self.page == Devices
        {
            c.text(20, 485, 272, 39, "不连接打印机或摄像头", 13, true, t.fg);
            c.button(290, 487, 94, 35, "退出", false, Exit);
            return;
        }
        let links = if self.page == Home {
            [
                ('\u{e81c}', "事件记录", Go(History)),
                ('\u{e749}', "设备管理", Go(Devices)),
                ('\u{e713}', "设置", Go(Options)),
            ]
        } else {
            [
                ('\u{e80f}', "概览", Go(Home)),
                ('\u{e710}', "手动添加", Go(Edit(ADD))),
                ('\u{e713}', "设置", Go(Options)),
            ]
        };
        for (n, (code, label, a)) in links.into_iter().enumerate() {
            let x = n as i32 * 134 + 4;
            if c.hover == Some(a) {
                c.fill(x, 487, 128, 37, 8, t.dim)
            }
            let left = x + if label.chars().count() > 2 { 19 } else { 32 };
            c.glyph(left, 487, 24, 36, code, 15, t.sub);
            c.text(left + 29, 486, 72, 37, label, 13, false, t.fg);
            c.hit(x, 482, 128, 46, a)
        }
    }
    fn pager(&self, c: &mut Canvas, len: usize, step: usize) {
        c.center(
            110,
            440,
            184,
            32,
            &format!("{}  /  {}", self.offset / step + 1, len.div_ceil(step)),
            13,
            false,
            c.theme.sub,
        );
        if self.offset > 0 {
            c.icon(118, 440, '\u{e76b}', Move(-1))
        }
        if self.offset + step < len {
            c.icon(254, 440, '\u{e76c}', Move(1))
        }
    }
    fn near_row(&self, c: &mut Canvas, y: i32, i: usize) {
        let t = c.theme;
        let d = &self.near[i - NEAR];
        let a = Go(Edit(i));
        c.line(y);
        if c.hover == Some(a) {
            c.fill(10, y + 4, 384, 103, 9, t.dim)
        }
        c.fill(20, y + 24, 54, 60, 10, t.tint);
        c.glyph(20, y + 24, 54, 60, '\u{e749}', 25, t.accent);
        c.text(90, y + 15, 205, 26, &d.name, 16, true, t.fg);
        c.text(
            90,
            y + 43,
            215,
            23,
            &format!("{}   ·   {}", d.model, d.ip),
            13,
            false,
            t.sub,
        );
        c.text(
            90,
            y + 67,
            208,
            21,
            &format!("SN  ···· {}", &d.sn[d.sn.len() - 6..]),
            12,
            false,
            t.sub,
        );
        c.button(310, y + 36, 72, 34, "配对", true, a);
        c.hit(10, y + 3, 384, 104, a)
    }
    fn device_row(&self, c: &mut Canvas, y: i32, i: usize) {
        let d = &self.cfg.devices[i];
        let m = &self.slots[i].monitor;
        let r = &m.value;
        let t = c.theme;
        let preview = self.page == Devices
            && cfg!(any(
                feature = "simulation",
                feature = "lab",
                feature = "scan"
            ));
        let tone = if preview { t.accent } else { t.tone(m.rank()) };
        let a = Go(if self.page == Devices {
            Edit(i)
        } else {
            Detail(i)
        });
        c.line(y);
        if c.hover == Some(a) {
            c.fill(9, y + 4, 386, 103, 8, t.dim)
        }
        c.fill(21, y + 24, 9, 9, 5, tone);
        let service = m.online() && !r.maintenance().is_empty() && self.page == Home;
        c.text(
            40,
            y + 12,
            if service { 158 } else { 218 },
            31,
            &d.name,
            16,
            true,
            t.fg,
        );
        if service {
            c.fill(201, y + 17, 58, 22, 6, t.dim);
            c.center(
                201,
                y + 17,
                58,
                22,
                &format!("保养 {}", r.maintenance().len()),
                12,
                true,
                t.warn,
            );
        }
        if preview {
            c.fill(308, y + 13, 76, 27, 7, t.tint);
            c.center(308, y + 13, 76, 27, "模拟设备", 12, true, t.accent)
        } else {
            c.right(261, y + 12, 80, 31, m.label(), 13, true, tone)
        }
        if self.page == Devices && !preview {
            c.glyph(352, y + 12, 32, 32, '\u{e70f}', 13, t.sub);
        }
        if self.page == Devices || !m.online() || !r.active() && m.severity == 0 {
            c.text(
                21,
                y + 43,
                355,
                24,
                &format!("{}    ·    {}", d.model, d.ip),
                13,
                false,
                t.sub,
            );
            let msg = if self.page == Devices {
                format!("SN   {}", d.sn)
            } else if !m.online() {
                if m.reason.is_empty() {
                    "正在接收打印状态…".into()
                } else {
                    m.reason.clone()
                }
            } else {
                if service {
                    format!("待保养 · {}", r.service_brief())
                } else {
                    format!("{}      热床 {}", r.live.left_right(), temp(r.bed))
                }
            };
            c.text(
                21,
                y + 70,
                362,
                23,
                &msg,
                13,
                false,
                if !m.reason.is_empty() { t.warn } else { t.sub },
            )
        } else {
            c.text(
                21,
                y + 40,
                288,
                23,
                &format!(
                    "{}  ·  {}",
                    r.phase(),
                    if r.file.is_empty() { &d.model } else { &r.file }
                ),
                13,
                false,
                t.sub,
            );
            c.right(
                308,
                y + 40,
                75,
                23,
                &r.percent.map(|n| format!("{n}%")).unwrap_or_default(),
                14,
                true,
                tone,
            );
            c.fill(21, y + 67, 362, 5, 3, t.line);
            if let Some(n) = r.percent.filter(|n| *n > 0) {
                c.fill(21, y + 67, (362 * n as i32 / 100).max(4), 5, 3, tone)
            }
            if m.severity > 0 {
                c.text(21, y + 77, 362, 25, &drill::compact(m), 13, false, tone)
            } else {
                c.text(
                    21,
                    y + 77,
                    206,
                    25,
                    &format!("剩余 {}", mins(r.minutes)),
                    13,
                    false,
                    t.fg,
                );
                c.right(218, y + 77, 165, 25, &eta(m), 13, false, t.sub)
            }
        }
        if !preview {
            c.hit(10, y + 3, 384, 104, a);
        }
        if self.page == Home {
            let cam = Go(Camera(i));
            c.fill(
                352,
                y + 12,
                32,
                31,
                8,
                if c.hover == Some(cam) {
                    t.accent
                } else {
                    t.tint
                },
            );
            c.glyph(
                352,
                y + 12,
                32,
                31,
                '\u{e714}',
                16,
                if c.hover == Some(cam) {
                    0xffffff
                } else {
                    t.accent
                },
            );
            c.hit(350, y + 9, 36, 37, cam);
        }
    }

    fn camera_page(&self, c: &mut Canvas, i: usize) {
        let t = c.theme;
        let d = &self.cfg.devices[i];
        let m = &self.slots[i].monitor;
        let r = &m.value;
        let tone = t.tone(m.rank());
        c.text(20, 59, 258, 36, &d.name, 18, true, t.fg);
        let view = self
            .video
            .as_ref()
            .map(camera::Session::view)
            .unwrap_or(camera::View::Connecting);
        use camera::View::*;
        let (tag, color) = match &view {
            Connecting => ("正在连接", t.sub),
            Live(_) => ("实况中", t.accent),
            Error(_) => ("已断开", t.warn),
        };
        c.fill(304, 73, 8, 8, 4, color);
        c.text(320, 59, 65, 36, tag, 14, true, color);
        c.fill(20, 99, 364, 236, 8, 0x12171b);
        let mut retry = false;
        match view {
            Live(f) => wall::draw_frame(c, 20, 99, 364, 236, &f),
            Connecting => {
                c.glyph(20, 165, 364, 45, '\u{e714}', 28, 0xb6c7ce);
                c.center(20, 215, 364, 28, "正在连接打印机相机…", 14, false, 0xe1e9ed);
            }
            Error(msg) => {
                retry = true;
                c.center(20, 157, 364, 32, "暂时无法查看画面", 16, true, 0xffffff);
                c.wrap(55, 199, 294, 70, msg, 14, 0xc4cfd6);
            }
        }
        c.text(20, 345, 96, 27, m.label(), 15, true, tone);
        c.right(
            118,
            345,
            265,
            27,
            &if m.online() && r.active() {
                format!(
                    "{}    {}",
                    r.percent.map(|n| format!("{n}%")).unwrap_or_default(),
                    eta(m)
                )
            } else {
                d.model.clone()
            },
            14,
            true,
            t.fg,
        );
        c.text(
            20,
            375,
            364,
            25,
            if m.severity > 0 {
                &m.detail
            } else if r.file.is_empty() || !m.online() {
                &d.model
            } else {
                &r.file
            },
            13,
            false,
            if m.severity > 0 { tone } else { t.sub },
        );
        c.line(412);
        c.center(
            14,
            425,
            376,
            27,
            "仅在本页连接相机，离开后自动断开",
            13,
            false,
            t.sub,
        );
        let back = if self.camera_origin == Detail(i) {
            "返回设备详情"
        } else {
            "返回概览"
        };
        if retry {
            c.button(20, 473, 177, 39, back, false, Back);
            c.button(207, 473, 177, 39, "重新连接", true, Go(Camera(i)))
        } else {
            c.button(20, 473, 364, 39, back, true, Back)
        }
    }

    fn detail(&self, c: &mut Canvas, i: usize) {
        let t = c.theme;
        let d = &self.cfg.devices[i];
        let m = &self.slots[i].monitor;
        let r = &m.value;
        let tone = t.tone(m.rank());
        let l = &r.live;
        c.text(20, 59, 245, 34, &d.name, 18, true, t.fg);
        c.right(265, 59, 119, 34, m.label(), 15, true, tone);
        let update = m
            .last
            .map(|at| format!("{} 秒前更新", now().saturating_sub(at)))
            .unwrap_or_else(|| "尚未收到上报".into());
        c.text(
            20,
            94,
            365,
            24,
            &format!("{}   ·   {}   ·   {update}", d.model, d.ip),
            12,
            false,
            t.sub,
        );
        c.line(124);
        let progress = if r.active() || r.state == "FINISH" || r.state == "FAILED" {
            format!(
                "{}   ·   {}",
                r.percent.map(|n| format!("{n}%")).unwrap_or("—".into()),
                l.layers()
            )
        } else {
            "—".into()
        };
        let heat = if l.tips.iter().any(Option::is_some) {
            l.left_right()
        } else {
            format!("喷嘴 {}", temp(r.nozzle))
        };
        let phase = if !m.online() {
            format!("上次 · {}", r.phase())
        } else {
            r.phase()
        };
        let mut vals = vec![
            (
                "任务",
                if r.file.is_empty() || r.state == "IDLE" {
                    "—".into()
                } else {
                    r.file.clone()
                },
            ),
            ("阶段", phase),
            ("进度", progress),
            ("喷嘴温度", heat),
            (
                "热床 / 腔体",
                format!("{}   /   {}", temp(r.bed), temp(l.chamber.map(|v| v.0))),
            ),
        ];
        if r.active() && m.online() {
            if let Some(end) = completion(m) {
                vals.push(("预计完成", format!("{end}  ·  剩余 {}", mins(r.minutes))))
            } else {
                vals.push(("预计剩余", mins(r.minutes)))
            }
        } else {
            vals.push(("收到上报", format!("{} 条", m.reports)))
        }
        for (j, (k, v)) in vals.iter().enumerate() {
            let y = 130 + j as i32 * 27;
            c.text(20, y, 80, 26, k, 13, false, t.sub);
            c.right(102, y, 282, 26, v, 13, false, t.fg)
        }
        c.fill(20, 303, 364, 75, 9, t.dim);
        let note = if !m.online() {
            if m.reason.is_empty() {
                "正在接收打印状态…".into()
            } else {
                m.reason.clone()
            }
        } else if m.severity > 0 {
            m.detail.clone()
        } else if !r.maintenance().is_empty() {
            format!("待保养 · {}\n保养提醒不影响当前任务状态", r.service_brief())
        } else if !r.hms.is_empty() {
            status::explain(&r.hms.join(" "))
        } else {
            "设备未上报故障".into()
        };
        c.wrap(
            32,
            315,
            338,
            54,
            &note,
            13,
            if m.severity > 0 { tone } else { t.fg },
        );
        c.hit(20, 303, 364, 75, Go(Health(i)));
        c.button(20, 389, 176, 34, "实时参数", false, Go(Metrics(i)));
        c.button(
            208,
            389,
            176,
            34,
            &format!("告警与保养  {}", r.messages().len()),
            m.severity > 0,
            Go(Health(i)),
        );
        if m.severity > 0 && !m.acknowledged {
            c.button(20, 435, 176, 35, "知道了", true, Ack(i));
            if self.cfg.repeat {
                c.button(208, 435, 176, 35, "5 分钟后提醒", false, Snooze(i))
            }
        } else if !m.online() {
            c.button(20, 435, 364, 35, "重新连接", true, Retry(i))
        } else {
            c.button(20, 435, 364, 35, "查看设备上报数值", false, Go(Fields(i)))
        }
        c.button(20, 481, 177, 35, "查看实时画面", true, Go(Camera(i)));
        c.button(207, 481, 177, 35, "编辑设备与访问码", false, Go(Edit(i)))
    }
    pub fn metrics(&self, i: usize) -> Vec<(String, String)> {
        let m = &self.slots[i].monitor;
        let r = &m.value;
        let mut rows = r.live.rows();
        rows.insert(
            2,
            (
                "热床 · 当前 / 目标".into(),
                match (r.bed, r.live.bed_target) {
                    (Some(a), Some(b)) => telemetry::degrees(Some((a, b))),
                    _ => temp(r.bed),
                },
            ),
        );
        rows.insert(0, ("运行阶段".into(), r.phase()));
        rows.insert(1, ("进度".into(), r.live.layers()));
        rows.push(("累计状态上报".into(), format!("{} 条", m.reports)));
        rows
    }
    fn metrics_page(&self, c: &mut Canvas, i: usize) {
        let raw = self.page == Fields(i);
        let t = c.theme;
        let m = &self.slots[i].monitor;
        let l = &m.value.live;
        let count = if raw {
            l.other.len()
        } else {
            self.metrics(i).len()
        };
        let start = self.offset.min(count.saturating_sub(1) / 9 * 9);
        let rows = if raw {
            l.other
                .iter()
                .skip(start)
                .take(9)
                .map(|(a, b)| (a.clone(), b.clone()))
                .collect::<Vec<_>>()
        } else {
            self.metrics(i).into_iter().skip(start).take(9).collect()
        };
        c.text(
            20,
            62,
            364,
            27,
            &format!(
                "{}    ·    {}",
                self.cfg.devices[i].name,
                if m.online() {
                    "实时上报"
                } else {
                    "离线 · 上次数据"
                }
            ),
            14,
            true,
            t.fg,
        );
        c.text(
            20,
            91,
            364,
            20,
            if raw {
                "设备原始参数，数值单位与编码由固件定义"
            } else {
                "滚轮或箭头翻页，可查看每个 AMS 的温湿度和料槽"
            },
            12,
            false,
            t.sub,
        );
        for (n, (k, v)) in rows.iter().enumerate() {
            let y = 117 + n as i32 * 35;
            c.line(y);
            let split = if raw { 260 } else { 158 };
            c.text(20, y, split - 18, 34, k, 13, false, t.sub);
            c.right(split, y, 384 - split, 34, v, 13, true, t.fg)
        }
        if count > 9 {
            self.pager(c, count, 9)
        }
        c.button(
            20,
            478,
            364,
            36,
            if raw {
                "查看实时参数"
            } else {
                "查看设备上报数值"
            },
            false,
            Go(if raw { Metrics(i) } else { Fields(i) }),
        )
    }
    pub fn health_pages(&self, i: usize) -> Vec<(String, String)> {
        let m = &self.slots[i].monitor;
        let mut items = m.value.messages();
        if !m.online() {
            items.insert(
                0,
                (
                    "通信状态".into(),
                    if m.reason.is_empty() {
                        "等待设备首次上报".into()
                    } else {
                        m.reason.clone()
                    },
                ),
            )
        }
        if items.is_empty() {
            items.push(("设备消息".into(), "当前没有告警或保养提醒。".into()))
        }
        pages(items)
    }
    pub fn record_pages(&self, i: usize) -> Vec<(String, String)> {
        let s = self
            .history
            .get(i)
            .map(String::as_str)
            .unwrap_or("记录已更新");
        let (time, msg) = s.split_once("  ").unwrap_or(("", s));
        pages(vec![(time.into(), msg.into())])
    }
    fn message_page(&self, c: &mut Canvas, i: usize) {
        let t = c.theme;
        let log = self.page == Record(i);
        let rows = if log {
            self.record_pages(i)
        } else {
            self.health_pages(i)
        };
        let n = self.offset.min(rows.len().saturating_sub(1));
        let (head, txt) = &rows[n];
        let title = if log {
            "本机事件记录".to_owned()
        } else {
            format!(
                "{}  ·  {}",
                self.cfg.devices[i].name,
                self.slots[i].monitor.label()
            )
        };
        c.text(20, 70, 364, 32, &title, 16, true, t.fg);
        c.text(20, 109, 364, 28, head, 14, true, t.accent);
        c.fill(20, 150, 364, 224, 9, t.dim);
        c.wrap(34, 166, 336, 191, txt, 15, t.fg);
        if !log {
            c.text(
                20,
                384,
                364,
                25,
                &self.slots[i].monitor.value.context(),
                13,
                false,
                t.sub,
            )
        }
        if rows.len() > 1 {
            c.center(20, 411, 364, 23, "滚轮或箭头查看其他消息", 12, false, t.sub);
            self.pager(c, rows.len(), 1)
        }
        c.button(
            20,
            478,
            364,
            36,
            if log {
                "返回事件记录"
            } else {
                "返回设备详情"
            },
            false,
            Back,
        )
    }
    fn edit_form(&self, c: &mut Canvas, i: usize) {
        let t = c.theme;
        c.text(
            21,
            63,
            364,
            28,
            "只读取打印状态，不更改打印机网络模式",
            13,
            false,
            t.sub,
        );
        for (n, title) in [
            "设备名称",
            "局域网 IP 地址",
            "设备序列号  SN",
            if i < NEAR {
                "访问码（留空沿用已保存的访问码）"
            } else {
                "访问码（打印机「设置 › 网络」中查看）"
            },
        ]
        .iter()
        .enumerate()
        {
            let y = panel::FIELD_TOP + panel::SPACING * n as i32;
            c.text(21, y - 30, 364, 26, title, 13, true, t.fg);
            c.fill(20, y - 3, 364, 39, 7, t.dim);
        }
        c.text(
            21,
            386,
            362,
            30,
            if self.error.is_empty() {
                "访问码仅在此 Windows 账户下加密保存"
            } else {
                &self.error
            },
            13,
            false,
            if self.error.is_empty() { t.sub } else { t.red },
        );
        c.button(20, 428, 364, 41, "保存并连接", true, Save);
        if i < NEAR {
            c.center(
                20,
                475,
                364,
                40,
                if self.asking {
                    "确认从本机移除此设备？再次点击确认"
                } else {
                    "从本机移除"
                },
                13,
                false,
                t.red,
            );
            c.hit(20, 475, 364, 40, Remove)
        }
    }
    fn options(&self, c: &mut Canvas) {
        let t = c.theme;
        for (i, (title, hint)) in [
            ("开机自动启动", "登录 Windows 后静默驻留托盘"),
            ("通知提示音", "使用 Windows 系统通知声音"),
            ("打印完成提醒", "仅在监控到任务正常结束时通知"),
            ("重复提醒", "问题持续 5 分钟后再次提示，直到确认"),
            ("轻量提醒", "托盘收起时显示 8 秒小窗，关闭后使用系统通知"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 69 + i as i32 * 66;
            let on = self.option(i);
            c.line(y);
            c.text(20, y + 6, 289, 28, title, 14, true, t.fg);
            c.text(20, y + 33, 304, 24, hint, 12, false, t.sub);
            c.fill(
                337,
                y + 21,
                44,
                24,
                12,
                if on { 0x00855c } else { 0x919ca3 },
            );
            c.fill(if on { 360 } else { 340 }, y + 24, 18, 18, 9, 0xffffff);
            c.hit(16, y, 372, 64, Switch(i))
        }
        c.text(20, 398, 365, 31, &self.error, 12, false, t.sub);
        c.button(20, 433, 105, 39, "测试通知", true, Test);
        c.button(270, 433, 114, 39, "诊断日志", false, Go(Diagnostics));
        c.button(
            134,
            433,
            127,
            39,
            if self.muted > now() {
                "恢复提示音"
            } else {
                "静音 30 分钟"
            },
            false,
            Mute,
        );
        c.center(
            20,
            478,
            364,
            21,
            concat!(
                "竹哨 ",
                env!("CARGO_PKG_VERSION"),
                "   ·   Windows 11 x64   ·   MIT 许可"
            ),
            12,
            false,
            t.sub,
        );
        c.center(
            20,
            500,
            364,
            21,
            env!("BAMBUWATCH_COPYRIGHT"),
            12,
            false,
            t.sub,
        );
    }
    fn diagnostics_page(&self, c: &mut Canvas) {
        let t = c.theme;
        let count = self.report.len();
        c.button(282, 16, 60, 31, "刷新", false, Go(Diagnostics));
        c.fill(20, 62, 364, 55, 8, t.tint);
        c.text(
            31,
            66,
            345,
            24,
            &format!(
                "Windows {}   ·   本机保留最近 100 条",
                env!("CARGO_PKG_VERSION")
            ),
            13,
            true,
            t.accent,
        );
        c.text(
            31,
            90,
            345,
            22,
            if self.memory_only {
                "写入失败，当前记录仅在内存中"
            } else {
                "只记时间、版本和事件类别，不自动发送。"
            },
            12,
            false,
            t.sub,
        );
        if count == 0 {
            c.center(20, 224, 364, 44, "暂无诊断记录", 16, true, t.fg);
        }
        for (index, row) in self
            .report
            .iter()
            .skip(self.offset)
            .take(diagnostics::PER_PAGE)
            .enumerate()
        {
            let y = 124 + index as i32 * 47;
            let (id, description) = row.code.label();
            c.text(21, y, 212, 20, &row.time(), 12, false, t.sub);
            c.right(240, y, 143, 20, id, 12, true, t.accent);
            c.text(21, y + 20, 363, 23, description, 13, true, t.fg);
            c.line(y + 45);
        }
        if count > diagnostics::PER_PAGE {
            self.pager(c, count, diagnostics::PER_PAGE)
        }
        let note = if self.asking {
            "确定清空这台电脑上的全部诊断记录？"
        } else if self.error.is_empty() {
            "复制内容不含打印事件、设备信息或访问码"
        } else {
            &self.error
        };
        c.center(
            10,
            410,
            384,
            28,
            note,
            12,
            false,
            if self.asking { t.warn } else { t.sub },
        );
        if self.asking {
            c.button(20, 478, 173, 36, "取消", false, Go(Diagnostics));
            c.button(205, 478, 179, 36, "确认清空", true, ClearDiagnostics);
        } else if count == 0 {
            c.button(20, 478, 364, 36, "返回", false, Back)
        } else {
            c.button(20, 478, 119, 36, "清空日志", false, ClearDiagnostics);
            c.button(151, 478, 233, 36, "复制诊断日志", true, CopyDiagnostics);
        }
    }
    fn events(&self, c: &mut Canvas) {
        let t = c.theme;
        c.button(236, 16, 106, 31, "诊断日志", false, Go(Diagnostics));
        if self.history.is_empty() {
            c.center(
                20,
                228,
                364,
                46,
                "接入打印机后，关键事件会显示在这里",
                14,
                false,
                t.sub,
            )
        }
        for (n, s) in self.history.iter().skip(self.offset).take(8).enumerate() {
            let y = 68 + n as i32 * 46;
            c.line(y);
            let (time, msg) = s.split_once("  ").unwrap_or(("", s));
            c.text(20, y + 3, 364, 18, time, 11, false, t.sub);
            c.text(20, y + 20, 340, 24, msg, 13, false, t.fg);
            c.glyph(360, y + 10, 18, 30, '\u{e76c}', 12, t.sub);
            c.hit(18, y, 366, 45, Go(Record(n + self.offset)))
        }
        if self.history.len() > 8 {
            self.pager(c, self.history.len(), 8)
        }
        c.button(20, 478, 364, 36, "返回概览", false, Go(Home))
    }
}
fn pages(items: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (head, desc) in items {
        let mut buf = String::new();
        let mut n = 0;
        for ch in desc.chars() {
            if n >= 140 {
                out.push((head.clone(), std::mem::take(&mut buf)));
                n = 0
            }
            buf.push(if ch.is_control() { ' ' } else { ch });
            n += 1;
        }
        out.push((head, buf));
    }
    out
}
