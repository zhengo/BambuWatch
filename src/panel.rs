use super::*;
pub const FIELD_TOP: i32 = 107;
pub const SPACING: i32 = 59;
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

        c.fill(0, 0, W, H, 0, t.backdrop);
        if self.page == Home {
            c.brand(18, 15, 28);
            c.text(55, 8, 90, 41, "竹哨", 17, true, t.fg);
            if !self.slots.is_empty() {
                let hot = c.hover == Some(AllCameras);
                let (bg, ink) = if hot {
                    (t.accent, t.bg)
                } else {
                    (t.tint, t.accent)
                };
                c.fill(178, 14, 90, 30, 9, bg);
                for x in [190, 197] {
                    for y in [23, 30] {
                        c.fill(x, y, 6, 6, 2, ink);
                        c.fill(x + 1, y + 1, 4, 4, 1, bg);
                    }
                }
                c.text(208, 14, 56, 30, "全部监控", 12, true, ink);
                c.hit(178, 12, 90, 34, AllCameras);
            }
            c.icon(
                276,
                13,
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
                c.brand(16, 13, 28)
            } else {
                c.icon(10, 11, '\u{e72b}', Back);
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

            c.text(50, 7, 206, 40, title, 17, true, t.fg);
        }
        c.icon(
            313,
            if self.page == Home { 13 } else { 11 },
            '\u{e8bb}',
            Hide,
        );
        match self.page {
            #[cfg(feature = "pairing")]
            FromPhone | ToPhone => {
                c.card(14, 49, 332, 378, 15);
                c.pairing_layout = true;
                self.draw_pair(c);
                c.pairing_layout = false;
            }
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
            format!("{online}/{total} 在线  ·  {alerts} 台需要处理")
        } else if !self.near.is_empty() {
            format!("{online}/{total} 在线  ·  {} 台待配对", self.near.len())
        } else {
            format!("{online}/{total} 在线  ·  {busy} 台打印中")
        };

        let home = self.page == Home;
        let preview = cfg!(any(
            feature = "lab",
            feature = "simulation",
            feature = "scan"
        ));
        let color = if alerts > 0 || !self.error.is_empty() {
            t.red
        } else {
            t.sub
        };
        if home {
            let dot = if alerts > 0 {
                t.red
            } else if online > 0 {
                t.accent
            } else {
                t.sub
            };
            c.fill(17, 67, 12, 12, 6, if online > 0 { t.tint } else { t.line });
            c.fill(20, 70, 6, 6, 3, dot);
            if c.hover == Some(Mute) {
                c.text(
                    34,
                    57,
                    211,
                    32,
                    if self.muted > now() {
                        "恢复提示音"
                    } else {
                        "静音 30 分钟"
                    },
                    12,
                    false,
                    t.accent,
                );
            } else {
                c.text(34, 57, 211, 32, &title, 12, false, color);
            }
            if total > 0 {
                if c.hover == Some(SortMenu) || self.sort_open {
                    c.fill(263, 58, 84, 30, 9, t.bg)
                }
                c.glyph(266, 57, 18, 32, '\u{e8cb}', 12, t.sub);
                c.text(
                    288,
                    57,
                    41,
                    32,
                    if self.cfg.sort_by_name {
                        "按名称"
                    } else {
                        "按状态"
                    },
                    12,
                    false,
                    t.sub,
                );
                c.glyph(
                    328,
                    57,
                    13,
                    32,
                    if self.sort_open {
                        '\u{e70e}'
                    } else {
                        '\u{e70d}'
                    },
                    10,
                    t.sub,
                );
                c.hit(261, 56, 86, 34, SortMenu);
            } else if !self.scanning {
                c.button(260, 58, 86, 30, "发现设备", false, Scan);
            }
        } else {
            let title = if c.hover == Some(Scan) {
                "发现局域网设备".into()
            } else if preview {
                format!("{total} 台样机")
            } else if self.scanning {
                "正在发现设备…".into()
            } else {
                title
            };
            #[cfg(feature = "pairing")]
            {
                let hint = pair_hint(c.hover);
                c.text(
                    19,
                    54,
                    242,
                    32,
                    hint.unwrap_or(&title),
                    12,
                    hint.is_some(),
                    if hint.is_some() { t.accent } else { color },
                );
                c.pair_icons();
            }
            #[cfg(not(feature = "pairing"))]
            c.text(19, 54, 305, 32, &title, 12, false, color);
            if !preview && !self.scanning {
                c.icon(276, 11, '\u{e72c}', Scan);
            }
        }
        let paging = ids.len() > STEP;
        let height = if paging { 83 } else { 94 };
        let rows = ids.len().saturating_sub(self.offset).clamp(1, STEP) as i32;
        c.card(
            14,
            95,
            332,
            if ids.is_empty() { 282 } else { height * rows },
            15,
        );
        if ids.is_empty() {
            c.fill(151, 132, 58, 58, 17, t.tint);
            c.glyph(151, 132, 58, 58, '\u{e749}', 26, t.accent);
            c.center(
                22,
                204,
                316,
                30,
                if self.scanning {
                    "正在查找拓竹打印机"
                } else {
                    "还没有发现设备"
                },
                15,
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
            c.center(20, 240, 320, 25, msg, 12, false, t.sub);
            c.button(111, 289, 138, 34, "手动添加设备", true, Go(Edit(ADD)));
        }
        for (n, &i) in ids.iter().skip(self.offset).take(STEP).enumerate() {
            let y = 95 + n as i32 * height;
            if n > 0 {
                c.line(y)
            }
            let a = if home && i < NEAR {
                self.current_alarm(i)
                    .map(OpenAlarm)
                    .unwrap_or(Go(Detail(i)))
            } else {
                Go(Edit(i))
            };
            if c.hover == Some(a) {
                c.fill(18, y + 4, 324, height - 8, 11, t.dim)
            }
            c.hit(15, y + 1, 330, height - 2, a);
            if i >= NEAR {
                let d = &self.near[i - NEAR];
                c.text(28, y + 8, 226, 26, &d.name, 15, true, t.fg);
                c.text(
                    28,
                    y + 34,
                    228,
                    21,
                    &format!("{}  ·  {}", d.model, d.ip),
                    12,
                    false,
                    t.sub,
                );
                c.text(
                    28,
                    y + 55,
                    221,
                    20,
                    &format!("SN  ···· {}", &d.sn[d.sn.len() - 6..]),
                    11,
                    false,
                    t.sub,
                );
                c.button(267, y + (height - 30) / 2, 63, 30, "配对", true, a);
            } else if home {
                self.home_row(c, i, y, height);
            } else {
                let d = &self.cfg.devices[i];
                let m = &self.slots[i].monitor;
                c.text(28, y + 8, 186, 26, &d.name, 15, true, t.fg);
                c.right(
                    216,
                    y + 8,
                    79,
                    26,
                    if preview { "模拟设备" } else { m.label() },
                    12,
                    true,
                    if preview { t.accent } else { t.tone(m.rank()) },
                );
                c.glyph(302, y + 8, 30, 26, '\u{e70f}', 14, t.accent);
                c.text(
                    28,
                    y + 34,
                    304,
                    21,
                    &format!("{}   ·   {}", d.model, d.ip),
                    12,
                    false,
                    t.sub,
                );
                c.text(
                    28,
                    y + 56,
                    304,
                    20,
                    &format!("SN   {}", d.sn),
                    11,
                    false,
                    t.sub,
                );
            }
        }
        if paging {
            self.pager(c, ids.len(), STEP);
        }
        if preview && !home {
            c.text(20, 385, 212, 38, "不连接打印机或摄像头", 12, true, t.fg);
            c.button(250, 387, 94, 33, "退出", false, Exit);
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
            let x = [13, 143, 274][n];
            let w = [104, 100, 74][n];
            let left = x + if n == 0 && home { 9 } else { 11 };
            if c.hover == Some(a) {
                c.fill(x, 387, w, 34, 9, t.bg)
            }
            c.glyph(left, 386, 19, 36, code, 14, t.sub);
            c.text(left + 24, 386, w - 30, 36, label, 12, false, t.sub);
            c.hit(x, 382, w, 44, a);
        }
        if home && self.sort_open {
            // Swallow the first outside click, so it cannot also open a feed.
            c.hits.clear();
            c.hit(0, 0, W, H, SortMenu);
            c.hit(313, 13, 32, 32, Hide);
            c.card(229, 91, 117, 75, 12);
            for (n, name) in ["按状态", "按名称"].iter().enumerate() {
                let action = SortByName(n == 1);
                let selected = self.cfg.sort_by_name == (n == 1);
                let y = 96 + 33 * n as i32;
                if c.hover == Some(action) {
                    c.fill(234, y, 107, 32, 8, t.tint)
                }
                if selected {
                    c.glyph(239, y, 21, 32, '\u{e73e}', 12, t.accent)
                }
                c.text(
                    266,
                    y,
                    67,
                    32,
                    name,
                    12,
                    selected,
                    if selected { t.accent } else { t.fg },
                );
                c.hit(234, y, 107, 32, action);
            }
        }
    }
    fn pager(&self, c: &mut Canvas, len: usize, step: usize) {
        let y = if matches!(self.page, Home | Devices) {
            346
        } else {
            350
        };
        c.center(
            104,
            y,
            152,
            32,
            &format!(
                "{}  /  {}",
                self.offset.min(len.saturating_sub(1)) / step + 1,
                len.div_ceil(step)
            ),
            12,
            false,
            c.theme.sub,
        );
        if self.offset > 0 {
            c.icon(100, y, '\u{e76b}', Move(-1))
        }
        if self.offset + step < len {
            c.icon(228, y, '\u{e76c}', Move(1))
        }
    }
    fn home_row(&self, c: &mut Canvas, i: usize, y: i32, h: i32) {
        let t = c.theme;
        let m = &self.slots[i].monitor;
        let r = &m.value;
        let tone = t.tone(m.rank());
        let name = self.cfg.devices[i].name.trim();
        let short = h < 90;
        let top = y + if short { 7 } else { 11 };
        let split = name
            .strip_suffix('）')
            .and_then(|s| s.rsplit_once('（'))
            .or_else(|| name.strip_suffix(')').and_then(|s| s.rsplit_once('(')))
            .filter(|(main, note)| !main.trim().is_empty() && !note.trim().is_empty());
        if let Some((main, note)) = split
            && let width = c.label_width(main.trim(), 15)
            && width < 127
        {
            c.text(28, top, width + 3, 28, main.trim(), 15, true, t.fg);
            c.text(
                37 + width,
                top,
                171 - width,
                28,
                note.trim(),
                12,
                false,
                t.sub,
            );
        } else {
            c.text(28, top, 183, 28, name, 15, true, t.fg)
        }
        c.right(215, top, 75, 28, m.label(), 12, true, tone);
        let cam = Go(Camera(i));
        let hot = c.hover == Some(cam);
        c.fill(301, top, 31, 28, 8, if hot { t.tint } else { t.dim });
        c.glyph(301, top, 31, 28, '\u{e714}', 15, t.accent);
        c.hit(296, top - 4, 41, 36, cam);
        let active = m.online() && r.active();
        let alert = m.severity > 0;
        let mut width = 304;
        let line = top + if short { 30 } else { 34 };
        if active {
            if let Some(n) = r.percent {
                c.right(277, line, 55, 22, &format!("{n}%"), 12, true, t.fg);
                width -= 59;
                let bar = y + h - if short { 17 } else { 21 };
                c.fill(28, bar, 304, 4, 2, t.line);
                if n > 0 {
                    c.progress(
                        28,
                        bar,
                        (304 * n.min(100) as i32 / 100).max(4),
                        alert.then_some(tone),
                    )
                }
            }
        } else if m.online() && !alert {
            let count = r.maintenance().len();
            if count > 0 {
                c.glyph(244, line, 17, 22, '\u{e90f}', 13, t.warn);
                c.right(
                    262,
                    line,
                    70,
                    22,
                    &format!("{count} 项待保养"),
                    12,
                    false,
                    t.warn,
                );
                width -= 94;
                c.hit(240, line - 3, 96, 28, Go(Health(i)));
            }
        }
        let (icon, desc) = if !m.online() {
            (
                '\u{e946}',
                if m.reason.is_empty() {
                    "正在接收打印状态…".into()
                } else {
                    m.reason.clone()
                },
            )
        } else if alert {
            ('\u{e7ba}', drill::compact(m))
        } else if m.quiet() {
            ('\u{e823}', "已处理，待设备确认".into())
        } else if active {
            let end = eta(m);
            ('\u{e823}', if end.is_empty() { r.phase() } else { end })
        } else if !r.file().is_empty() && r.state != "IDLE" {
            ('\u{e8a5}', r.file().to_owned())
        } else {
            ('\u{e749}', self.cfg.devices[i].model.clone())
        };
        let ink = if alert { tone } else { t.sub };
        c.glyph(27, line, 16, 22, icon, 12, ink);
        c.text(48, line, width - 20, 22, &desc, 12, false, ink);
    }
    fn camera_page(&self, c: &mut Canvas, i: usize) {
        let t = c.theme;
        let d = &self.cfg.devices[i];
        let m = &self.slots[i].monitor;
        let r = &m.value;
        let tone = t.tone(m.rank());

        c.card(14, 54, 332, 293, 15);
        c.text(28, 58, 220, 32, &d.name, 15, true, t.fg);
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

        c.fill(262, 71, 7, 7, 4, color);
        c.right(272, 58, 60, 32, tag, 12, true, color);
        let retry = matches!(&view, Error(_));
        match view {
            Live(f) => wall::draw_frame(c, 20, 93, 320, 194, &f),
            Connecting | Error(_) => {
                c.fill(20, 93, 320, 194, 10, t.tint);
                c.brand(159, 128, 42);
                if let Error(msg) = view {
                    c.center(24, 174, 312, 30, "暂时无法查看画面", 14, true, t.fg);
                    c.wrap(43, 208, 274, 72, msg, 12, t.sub)
                } else {
                    c.center(24, 180, 312, 32, "正在连接打印机相机…", 13, false, t.accent)
                }
            }
        }
        c.text(28, 291, 74, 25, m.label(), 13, true, tone);
        let info = if m.online() && r.active() {
            format!(
                "{}    {}",
                r.percent.map(|n| format!("{n}%")).unwrap_or_default(),
                eta(m)
            )
        } else {
            d.model.clone()
        };
        c.right(104, 291, 228, 25, &info, 12, true, t.fg);
        c.text(
            28,
            316,
            304,
            23,
            if m.severity > 0 {
                &m.detail
            } else if r.file().is_empty() || !m.online() {
                &d.model
            } else {
                r.file()
            },
            12,
            false,
            if m.severity > 0 { tone } else { t.sub },
        );
        c.center(
            14,
            350,
            332,
            30,
            "仅在本页连接相机，离开后自动断开",
            12,
            false,
            t.sub,
        );
        let back = if self.camera_origin == Detail(i) {
            "返回设备详情"
        } else {
            "返回概览"
        };

        if retry {
            c.button(14, 385, 161, 33, back, false, Back);
            c.button(185, 385, 161, 33, "重新连接", true, Go(Camera(i)))
        } else {
            c.button(14, 385, 332, 33, back, true, Back)
        }
    }
    fn detail(&self, c: &mut Canvas, i: usize) {
        let t = c.theme;
        let d = &self.cfg.devices[i];
        let m = &self.slots[i].monitor;
        let r = &m.value;
        let tone = t.tone(m.rank());
        let l = &r.live;

        c.card(14, 53, 332, 201, 15);
        c.text(28, 59, 217, 28, &d.name, 15, true, t.fg);
        c.right(247, 59, 85, 28, m.label(), 13, true, tone);
        let update = if m.online() && r.awaiting_hms {
            "等待设备更新告警".into()
        } else {
            m.last
                .map(|at| format!("{} 秒前更新", now().saturating_sub(at)))
                .unwrap_or_else(|| "尚未收到上报".into())
        };

        c.text(
            28,
            86,
            304,
            20,
            &format!("{}  ·  {}  ·  {update}", d.model, d.ip),
            11,
            false,
            t.sub,
        );
        c.line(111);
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
                if r.file().is_empty() || r.state == "IDLE" {
                    "—".into()
                } else {
                    r.file().to_owned()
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
            let y = 115 + j as i32 * 22;
            c.text(28, y, 68, 22, k, 12, false, t.sub);
            c.right(98, y, 234, 22, v, 12, j == 5 && r.active(), t.fg);
        }
        c.card(14, 261, 332, 52, 12);
        let note = if !m.online() {
            if m.reason.is_empty() {
                "正在接收打印状态…".into()
            } else {
                m.reason.clone()
            }
        } else if m.severity > 0 {
            let status = if m.current().is_some_and(status::Alarm::read) {
                "已读"
            } else {
                "未读"
            };
            let count = m.alarms.iter().filter(|a| !a.handled).count();
            let hint = if count > 1 {
                format!("{status} · 还有 {} 条，请逐条查看", count - 1)
            } else {
                format!("{status} · 确认排除故障后再点「已处理」")
            };
            format!("{hint}\n{}", m.detail)
        } else if m.quiet() {
            format!("已处理，待设备确认\n{}", drill::compact(m))
        } else if !r.maintenance().is_empty() {
            format!("待保养 · {}\n保养提醒不影响当前任务状态", r.service_brief())
        } else if !r.hms.is_empty() {
            status::explain(&r.hms.join(" "))
        } else {
            "设备未上报故障".into()
        };

        c.wrap(
            28,
            269,
            278,
            38,
            &note,
            12,
            if m.severity > 0 { tone } else { t.sub },
        );
        c.glyph(311, 270, 20, 34, '\u{e76c}', 12, t.sub);
        let inspect = self.current_alarm(i).map(Inspect).unwrap_or(Go(Health(i)));
        c.hit(14, 261, 332, 52, inspect);
        c.button(14, 321, 161, 29, "实时参数", false, Go(Metrics(i)));
        c.button(
            185,
            321,
            161,
            29,
            &format!(
                "告警与保养  {}",
                r.messages().len() + usize::from(!m.online())
            ),
            m.severity > 0,
            inspect,
        );
        if let Some(a) = self.current_alarm(i) {
            let (title, action) = if !m.current().is_some_and(status::Alarm::read) {
                ("确认已读", ReadAlarm(a))
            } else if !m.online() {
                ("查看断连", Inspect(a))
            } else if m.alarms.len() > 1 {
                ("逐条处理", Inspect(a))
            } else {
                ("已处理", Handle(a))
            };
            c.button(
                14,
                357,
                if self.cfg.repeat { 100 } else { 161 },
                29,
                title,
                true,
                action,
            );
            if self.cfg.repeat {
                c.button(120, 357, 108, 29, "5 分钟后提醒", false, Snooze(a));
            }
            let x = if self.cfg.repeat { 234 } else { 185 };
            c.button(
                x,
                357,
                346 - x,
                29,
                if m.online() {
                    "重连核对告警"
                } else {
                    "重新连接"
                },
                false,
                Retry(i),
            );
        } else if !m.online() {
            c.button(14, 357, 332, 29, "重新连接", true, Retry(i))
        } else if m.quiet() {
            c.button(14, 357, 161, 29, "重连核对告警", true, Retry(i));
            c.button(185, 357, 161, 29, "查看设备上报数值", false, Go(Fields(i)))
        } else {
            c.button(14, 357, 332, 29, "查看设备上报数值", false, Go(Fields(i)))
        }
        c.button(14, 393, 161, 29, "查看实时画面", true, Go(Camera(i)));
        c.button(185, 393, 161, 29, "编辑设备与访问码", false, Go(Edit(i)))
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

        c.card(14, 53, 332, 295, 15);
        c.text(
            28,
            59,
            304,
            24,
            &format!(
                "{}  ·  {}",
                self.cfg.devices[i].name,
                if m.online() {
                    "实时上报"
                } else {
                    "离线 · 上次数据"
                }
            ),
            13,
            true,
            t.fg,
        );
        c.text(
            28,
            82,
            304,
            20,
            if raw {
                "原始参数的数值单位和编码由固件定义"
            } else {
                "滚轮或箭头翻页，查看 AMS 温湿度和料槽"
            },
            11,
            false,
            t.sub,
        );
        for (n, (k, v)) in rows.iter().enumerate() {
            let y = 107 + n as i32 * 26;
            c.line(y);
            let split = if raw { 225 } else { 143 };
            c.text(28, y, split - 33, 26, k, 12, false, t.sub);
            c.right(split, y, 332 - split, 26, v, 12, true, t.fg);
        }
        if count > 9 {
            self.pager(c, count, 9)
        }
        c.button(
            14,
            385,
            332,
            33,
            if raw {
                "查看实时参数"
            } else {
                "查看设备上报数值"
            },
            false,
            Go(if raw { Metrics(i) } else { Fields(i) }),
        )
    }
    pub fn health_pages(&self, i: usize) -> Vec<(String, String, Option<AlarmRef>)> {
        let slot = &self.slots[i];
        let m = &slot.monitor;
        let mut items = vec![];
        if !m.online() {
            let note = if m.reason.is_empty() {
                "等待设备首次上报".into()
            } else {
                m.reason.clone()
            };
            items.push(("通信状态".into(), note, self.current_alarm(i)));
        }
        for (head, mut text, code) in m.value.messages() {
            // Never bind a button to a translated title or a changing row index.
            let fault = code.and_then(|code| m.alarms.iter().find(|a| a.code == code));
            let mut target = None;
            if let Some(a) = fault {
                let prefix = if !m.online() {
                    "离线 · 上次上报。"
                } else if a.handled {
                    "本机已处理，待设备确认。"
                } else {
                    target = Some(AlarmRef {
                        index: i,
                        slot: slot.id,
                        occurrence: a.id,
                    });
                    if a.read() {
                        "已读 · 确认排除故障后再点「已处理」。"
                    } else {
                        "未读 · 翻页不会确认，查看后点「确认已读」。"
                    }
                };
                text.insert_str(0, prefix);
            }
            items.push((head, text, target));
        }
        if items.is_empty() {
            items.push(("设备消息".into(), "当前没有告警或保养提醒。".into(), None));
        }
        pages(items)
    }
    pub fn record_pages(&self, i: usize) -> Vec<(String, String, Option<AlarmRef>)> {
        let s = self
            .history
            .get(i)
            .map(String::as_str)
            .unwrap_or("记录已更新");
        let (time, msg) = s.split_once("  ").unwrap_or(("", s));
        pages(vec![(time.into(), msg.into(), None)])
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
        let (head, txt, alarm) = &rows[n];
        let title = if log {
            "本机事件记录".to_owned()
        } else {
            format!(
                "{}  ·  {}",
                self.cfg.devices[i].name,
                self.slots[i].monitor.label()
            )
        };

        c.card(14, 53, 332, 266, 15);
        c.text(28, 61, 304, 29, &title, 15, true, t.fg);
        c.text(28, 92, 304, 23, head, 12, true, t.accent);
        c.line(121);
        c.wrap(28, 133, 304, 175, txt, 13, t.fg);
        if !log {
            c.text(
                20,
                322,
                320,
                25,
                &self.slots[i].monitor.value.context(),
                12,
                false,
                t.sub,
            )
        }
        if rows.len() > 1 {
            self.pager(c, rows.len(), 1)
        }
        if let Some(r) = *alarm {
            let m = &self.slots[i].monitor;
            let read = m.alarms.iter().any(|a| a.id == r.occurrence && a.read());
            let (title, action) = if !read {
                ("确认已读", ReadAlarm(r))
            } else if m.online() {
                ("已处理", Handle(r))
            } else {
                ("重新连接", Retry(i))
            };
            c.button(
                14,
                385,
                if self.cfg.repeat { 100 } else { 161 },
                33,
                title,
                true,
                action,
            );
            if self.cfg.repeat {
                c.button(120, 385, 108, 33, "5 分钟后提醒", false, Snooze(r));
            }
            let x = if self.cfg.repeat { 234 } else { 185 };
            c.button(x, 385, 346 - x, 33, "返回设备详情", false, Back);
        } else {
            c.button(
                14,
                385,
                332,
                33,
                if log {
                    "返回事件记录"
                } else {
                    "返回设备详情"
                },
                false,
                Back,
            )
        }
    }
    fn edit_form(&self, c: &mut Canvas, i: usize) {
        let t = c.theme;

        c.card(14, 53, 332, 270, 15);
        c.text(
            28,
            58,
            304,
            22,
            "只读取打印状态，不更改打印机网络模式",
            11,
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

            c.text(28, y - 25, 304, 22, title, 12, true, t.fg);
            c.fill(27, y - 1, 306, 31, 8, t.dim);
        }
        c.center(
            14,
            326,
            332,
            24,
            if self.error.is_empty() {
                "访问码仅在此 Windows 账户下加密保存"
            } else {
                &self.error
            },
            12,
            false,
            if self.error.is_empty() { t.sub } else { t.red },
        );
        c.button(14, 355, 332, 33, "保存并连接", true, Save);
        if i < NEAR {
            c.center(
                14,
                391,
                332,
                34,
                if self.asking {
                    "确认从本机移除此设备？再次点击确认"
                } else {
                    "从本机移除"
                },
                12,
                false,
                t.red,
            );
            c.hit(14, 391, 332, 34, Remove);
        }
    }
    fn options(&self, c: &mut Canvas) {
        let t = c.theme;
        c.card(14, 54, 332, 270, 15);
        for (i, (title, hint)) in [
            ("开机自动启动", "登录 Windows 后静默驻留托盘"),
            ("通知提示音", "使用 Windows 系统通知声音"),
            ("打印完成提醒", "仅在监控到任务正常结束时通知"),
            ("重复提醒", "每 5 分钟轮流提醒未读告警"),
            ("轻量提醒", "显示 8 秒小窗，关闭此项后改用系统通知"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 54 + i as i32 * 54;
            let on = self.option(i);
            if i > 0 {
                c.line(y)
            }
            if c.hover == Some(Switch(i)) {
                c.fill(19, y + 3, 322, 48, 9, t.dim)
            }
            c.text(28, y + 6, 248, 23, title, 13, true, t.fg);
            c.text(28, y + 28, 257, 19, hint, 11, false, t.sub);
            c.fill(
                294,
                y + 17,
                38,
                21,
                11,
                if on { 0x0aab84 } else { 0x909da5 },
            );
            c.fill(if on { 313 } else { 296 }, y + 19, 17, 17, 9, 0xffffff);
            c.hit(15, y, 330, 54, Switch(i));
        }
        c.center(14, 325, 332, 19, &self.error, 11, false, t.red);
        c.button(14, 345, 99, 32, "测试通知", true, Test);
        c.button(
            121,
            345,
            118,
            32,
            if self.muted > now() {
                "恢复提示音"
            } else {
                "静音 30 分钟"
            },
            false,
            Mute,
        );
        c.button(247, 345, 99, 32, "诊断日志", false, Go(Diagnostics));
        c.center(
            14,
            384,
            332,
            19,
            concat!(
                "竹哨 ",
                env!("CARGO_PKG_VERSION"),
                "   ·   Windows 11 x64   ·   MIT 许可"
            ),
            11,
            false,
            t.sub,
        );
        c.center(
            14,
            402,
            332,
            19,
            env!("BAMBUWATCH_COPYRIGHT"),
            11,
            false,
            t.sub,
        );
    }
    fn diagnostics_page(&self, c: &mut Canvas) {
        let t = c.theme;
        let count = self.report.len();

        c.button(246, 13, 58, 28, "刷新", false, Go(Diagnostics));
        c.card(14, 53, 332, 268, 15);
        c.text(
            28,
            59,
            304,
            21,
            concat!(
                "Windows ",
                env!("CARGO_PKG_VERSION"),
                "   ·   本机保留最近 100 条"
            ),
            12,
            true,
            t.accent,
        );
        c.text(
            28,
            79,
            304,
            18,
            if self.memory_only {
                "写入失败，当前记录仅在内存中"
            } else {
                "只记时间、版本和事件类别，不自动发送。"
            },
            11,
            false,
            t.sub,
        );
        if count == 0 {
            c.center(28, 166, 304, 32, "暂无诊断记录", 14, true, t.sub)
        }
        for (i, row) in self
            .report
            .iter()
            .skip(self.offset)
            .take(diagnostics::PER_PAGE)
            .enumerate()
        {
            let y = 101 + i as i32 * 36;
            let (id, description) = row.code.label();
            c.line(y);
            c.text(28, y + 1, 173, 17, &row.time(), 11, false, t.sub);
            c.right(202, y + 1, 130, 17, id, 11, true, t.accent);
            c.text(28, y + 17, 304, 18, description, 12, false, t.fg);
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
            14,
            324,
            332,
            24,
            note,
            11,
            false,
            if self.asking { t.warn } else { t.sub },
        );
        if self.asking {
            c.button(14, 385, 161, 33, "取消", false, Go(Diagnostics));
            c.button(185, 385, 161, 33, "确认清空", true, ClearDiagnostics);
        } else if count == 0 {
            c.button(14, 385, 332, 33, "返回", false, Back)
        } else {
            c.button(14, 385, 110, 33, "清空日志", false, ClearDiagnostics);
            c.button(134, 385, 212, 33, "复制诊断日志", true, CopyDiagnostics);
        }
    }
    fn events(&self, c: &mut Canvas) {
        let t = c.theme;
        c.button(220, 13, 85, 28, "诊断日志", false, Go(Diagnostics));
        c.card(14, 53, 332, 296, 15);
        if self.history.is_empty() {
            c.glyph(28, 151, 304, 44, '\u{e81c}', 27, t.accent);
            c.center(
                28,
                200,
                304,
                26,
                "接入打印机后，关键事件会显示在这里",
                12,
                false,
                t.sub,
            );
        }
        for (n, s) in self.history.iter().skip(self.offset).take(8).enumerate() {
            let y = 57 + n as i32 * 36;
            let action = Go(Record(n + self.offset));
            if n > 0 {
                c.line(y)
            }
            if c.hover == Some(action) {
                c.fill(19, y + 1, 322, 34, 8, t.dim)
            }
            let (time, msg) = s.split_once("  ").unwrap_or(("", s));
            c.text(28, y + 1, 274, 16, time, 11, false, t.sub);
            c.text(28, y + 16, 274, 19, msg, 12, false, t.fg);
            c.glyph(312, y, 20, 36, '\u{e76c}', 11, t.sub);
            c.hit(16, y, 328, 36, action)
        }
        if self.history.len() > 8 {
            self.pager(c, self.history.len(), 8)
        }
        c.button(14, 385, 332, 33, "返回概览", false, Go(Home))
    }
}
fn pages(
    items: Vec<(String, String, Option<AlarmRef>)>,
) -> Vec<(String, String, Option<AlarmRef>)> {
    let mut out = Vec::new();
    for (head, desc, alarm) in items {
        let mut buf = String::new();
        let mut n = 0;
        for ch in desc.chars() {
            if n >= 140 {
                out.push((head.clone(), std::mem::take(&mut buf), alarm));
                n = 0
            }
            buf.push(if ch.is_control() { ' ' } else { ch });
            n += 1;
        }
        out.push((head, buf, alarm));
    }
    out
}
