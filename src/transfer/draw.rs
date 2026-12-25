use super::pd2;
#[cfg(any(feature = "simulation", feature = "lab"))]
use super::wire::Op;
use super::{Action::*, Stage, seconds};
use crate::{
    Action::{Go, Pair},
    App, Canvas, Page,
};
use std::time::Instant;

use zeroize::Zeroizing;
impl App {
    pub(crate) fn draw_pair(&self, c: &mut Canvas) {
        let p = &self.transfer;
        let t = c.theme;
        let sending = self.page == Page::ToPhone;
        let mock = cfg!(feature = "simulation");
        if mock {
            c.fill(265, 19, 79, 27, 7, t.tint);
            c.center(265, 19, 79, 27, "离线模拟", 12, true, t.accent);
        } else if cfg!(feature = "lab") {
            c.center(247, 19, 102, 27, "仅虚构联调", 12, true, t.accent);
        }
        let done = Go(Page::Devices);
        #[cfg(not(any(feature = "simulation", feature = "lab")))]
        if !sending {
            c.fill(163, 109, 78, 31, 9, t.tint);
            c.center(163, 109, 78, 31, "测试中", 13, true, t.accent);
            c.center(20, 161, 364, 44, "从手机接收设备", 20, true, t.fg);
            c.center(
                14,
                215,
                376,
                28,
                "标准版暂未开放手机验证码导入。",
                14,
                false,
                t.sub,
            );
            c.center(
                14,
                244,
                376,
                28,
                "此页面不会连接手机或更改设备列表。",
                14,
                false,
                t.sub,
            );
            c.fill(20, 306, 364, 83, 11, t.dim);
            c.text(
                36,
                316,
                330,
                26,
                "想把电脑上的设备添加到手机？",
                14,
                true,
                t.fg,
            );
            c.text(
                36,
                347,
                330,
                25,
                "返回设备管理，点击左侧的二维码图标。",
                13,
                false,
                t.sub,
            );
            c.button(20, 469, 364, 41, "返回设备管理", true, done);
            return;
        }
        if p.stage == Stage::Failed {
            c.center(20, 145, 364, 50, "本次配对已结束", 19, true, t.fg);
            let msg = if sending && p.message == super::Fault::Expired.message() {
                "二维码已过期，请重新选择设备并生成。"
            } else {
                &p.message
            };
            c.wrap(42, 216, 320, 72, msg, 14, t.warn);
            c.button(20, 469, 175, 42, "设备管理", false, done);
            c.button(207, 469, 177, 42, "重新开始", true, Pair(Restart));
            return;
        }
        if let Some(card) = &p.card {
            let total = p
                .selected
                .iter()
                .filter(|v| **v)
                .count()
                .div_ceil(pd2::BATCH);
            let left = seconds(card.until);
            c.center(
                14,
                64,
                376,
                32,
                &format!(
                    "第 {} / {} 批    ·    {} 分 {:02} 秒后失效",
                    p.batch + 1,
                    total,
                    left / 60,
                    left % 60
                ),
                14,
                true,
                t.fg,
            );
            if card.until <= Instant::now() {
                return;
            }
            if card.reveal {
                c.center(
                    16,
                    167,
                    372,
                    36,
                    "扫码后，在手机上输入临时口令",
                    15,
                    true,
                    t.fg,
                );
                let mut buf = Zeroizing::new(String::with_capacity(16));
                for chunk in card.phrase.as_bytes().chunks(4) {
                    buf.push_str(std::str::from_utf8(chunk).unwrap());
                    buf.push(' ')
                }
                c.fill(20, 219, 364, 76, 12, t.tint);
                c.center(20, 219, 364, 76, buf.trim_end(), 26, true, t.accent);
                c.center(20, 320, 364, 34, "请勿拍照或转发口令。", 14, false, t.sub);
            } else {
                crate::transfer::qr::paint(c, &card.qr)
            }
            c.center(
                14,
                422,
                376,
                31,
                if mock || cfg!(feature = "lab") {
                    "仅含虚构样机，请勿导入生产设备列表"
                } else {
                    "在 iPhone 竹哨中扫码，随后查看口令"
                },
                13,
                false,
                t.sub,
            );
            c.button(
                20,
                468,
                175,
                41,
                if card.reveal {
                    "返回二维码"
                } else {
                    "显示临时口令"
                },
                true,
                Pair(Reveal),
            );
            if p.batch + 1 < total {
                c.button(207, 468, 177, 41, "下一批", false, Pair(Next))
            } else {
                c.button(207, 468, 177, 41, "完成", false, done)
            }
            return;
        }
        if sending {
            let count = p.selected.iter().filter(|v| **v).count();
            c.text(
                20,
                68,
                245,
                32,
                &format!("选择已配对设备  ·  已选 {count} 台"),
                14,
                true,
                t.fg,
            );
            if !p.selected.is_empty() {
                c.button(
                    295,
                    69,
                    89,
                    30,
                    if count == p.selected.len() {
                        "清空"
                    } else {
                        "全选"
                    },
                    false,
                    Pair(All),
                )
            }
            c.text(
                20,
                102,
                365,
                27,
                "每批最多 3 台，只发送通用机号，不发送本机备注。",
                13,
                false,
                t.sub,
            );
            for (row, (idx, d)) in self
                .cfg
                .devices
                .iter()
                .enumerate()
                .skip(self.offset)
                .take(3)
                .enumerate()
            {
                let y = 144 + row as i32 * 79;
                c.line(y);
                c.text(
                    23,
                    y + 8,
                    248,
                    29,
                    &format!("{:02}   {}", idx + 1, d.name),
                    15,
                    true,
                    t.fg,
                );
                c.text(
                    23,
                    y + 37,
                    248,
                    26,
                    &format!("{}    ·    SN …{}", d.model, &d.sn[d.sn.len() - 4..]),
                    13,
                    false,
                    t.sub,
                );
                c.button(
                    289,
                    y + 18,
                    95,
                    36,
                    if p.selected[idx] {
                        "已选择"
                    } else {
                        "选择"
                    },
                    p.selected[idx],
                    Pair(Select(idx)),
                )
            }
            if p.selected.is_empty() {
                c.center(20, 205, 364, 50, "暂无已配对设备", 16, true, t.sub)
            }
            self.pair_pager(c, p.selected.len());
            c.center(
                14,
                427,
                376,
                29,
                if p.message.is_empty() {
                    "二维码和口令分开显示，5 分钟内有效"
                } else {
                    &p.message
                },
                13,
                false,
                t.sub,
            );
            c.button(20, 470, 175, 40, "返回", false, done);
            if count > 0 {
                c.button(207, 470, 177, 40, "生成加密二维码", true, Pair(Build))
            }
            return;
        }
        #[cfg(any(feature = "simulation", feature = "lab"))]
        {
            let left = p.job.as_ref().map(|j| seconds(j.gate.until)).unwrap_or(0);
            match p.stage {
                Stage::Input => {
                    c.fill(20, 69, 364, 86, 11, t.tint);
                    if mock {
                        c.text(
                            36,
                            77,
                            332,
                            28,
                            "模拟 iPhone  ·  请在下方输入测试码",
                            13,
                            true,
                            t.accent,
                        );
                        #[cfg(feature = "simulation")]
                        c.text(36, 106, 332, 38, super::super::mock::SAMPLE, 23, true, t.fg);
                    } else {
                        c.text(
                            36,
                            79,
                            332,
                            30,
                            "iPhone「发送到电脑」→「模拟联调」",
                            14,
                            true,
                            t.fg,
                        );
                        c.text(
                            36,
                            110,
                            332,
                            29,
                            "点「开始模拟配对」，在下方输入 12 位配对码。",
                            13,
                            false,
                            t.sub,
                        );
                    }
                    c.text(20, 161, 364, 28, "一次性配对码", 13, true, t.fg);
                    c.fill(20, 193, 364, 48, 9, t.dim);
                    c.text(
                        20,
                        250,
                        364,
                        27,
                        "无需填写设备 IP、序列号或打印机访问码。",
                        13,
                        false,
                        t.sub,
                    );
                    c.line(293);
                    c.text(
                        20,
                        305,
                        364,
                        28,
                        if mock {
                            "测试环境"
                        } else {
                            "确认连接到获准使用的公司内网"
                        },
                        14,
                        true,
                        t.fg,
                    );
                    if mock {
                        c.text(
                            20,
                            341,
                            364,
                            27,
                            "仅使用本机模拟设备，关闭后不保留。",
                            13,
                            false,
                            t.sub,
                        )
                    } else if let Some(net) = p.networks.get(p.index) {
                        c.button(
                            20,
                            339,
                            364,
                            38,
                            &format!(
                                "接口 {}    ·    {}/{}    ·    点击切换",
                                net.index,
                                net.ip,
                                net.mask.count_ones()
                            ),
                            false,
                            Pair(Network),
                        )
                    } else {
                        c.text(
                            20,
                            339,
                            364,
                            38,
                            "未找到可用的本地 Wi-Fi 或以太网",
                            13,
                            false,
                            t.warn,
                        )
                    }
                    c.wrap(
                        21,
                        398,
                        361,
                        53,
                        if p.message.is_empty() {
                            "仅在本页连接。双方确认前不会传输访问码。"
                        } else {
                            &p.message
                        },
                        13,
                        if p.message.is_empty() { t.sub } else { t.red },
                    );
                    c.button(20, 467, 175, 43, "取消", false, done);
                    if p.networks.is_empty() {
                        c.button(207, 467, 177, 43, "重新检测", true, Pair(Restart))
                    } else {
                        c.button(
                            207,
                            467,
                            177,
                            43,
                            if mock {
                                "连接并核对"
                            } else {
                                "确认内网并连接"
                            },
                            true,
                            Pair(Connect),
                        )
                    }
                }
                Stage::Working | Stage::Committing => {
                    c.center(
                        20,
                        193,
                        364,
                        48,
                        if p.stage == Stage::Working {
                            "正在验证加密连接…"
                        } else {
                            "正在发送导入回执…"
                        },
                        17,
                        true,
                        t.fg,
                    );
                    if p.stage == Stage::Working {
                        c.button(20, 469, 364, 41, "取消配对", false, done)
                    }
                }
                Stage::Complete => {
                    let r = p.summary.as_ref().unwrap();
                    c.center(
                        20,
                        133,
                        364,
                        45,
                        if mock || cfg!(feature = "lab") {
                            "模拟导入成功"
                        } else {
                            "已导入电脑"
                        },
                        21,
                        true,
                        t.fg,
                    );
                    c.fill(20, 202, 364, 70, 12, t.tint);
                    c.center(
                        20,
                        202,
                        364,
                        70,
                        &format!(
                            "新增 {}    ·    更新 {}    ·    跳过 {}",
                            r.added, r.updated, r.skipped
                        ),
                        16,
                        true,
                        t.accent,
                    );
                    c.center(
                        20,
                        297,
                        364,
                        38,
                        &format!("当前共有 {} 台设备", self.cfg.devices.len()),
                        15,
                        false,
                        t.fg,
                    );
                    c.wrap(
                        30,
                        343,
                        344,
                        76,
                        if !p.message.is_empty() {
                            &p.message
                        } else if mock || cfg!(feature = "lab") {
                            "本次演示不会更改实际设备，也不会保存到磁盘。"
                        } else {
                            "访问码已由当前 Windows 账户加密保存。"
                        },
                        14,
                        t.sub,
                    );
                    c.button(20, 469, 364, 41, "返回设备管理", true, done)
                }
                Stage::Review | Stage::ConfirmReplacement | Stage::Waiting => {
                    let q = p.plan.as_ref().unwrap();
                    let total = q.choices.iter().flatten().count();
                    c.fill(20, 63, 364, 59, 9, t.tint);
                    c.text(
                        33,
                        71,
                        290,
                        26,
                        &format!("核对字符    {}  {}", &p.display[..4], &p.display[4..]),
                        17,
                        true,
                        t.accent,
                    );
                    #[cfg(feature = "simulation")]
                    if let Some(j) = &p.job {
                        let phone = j.gate.mock_display.lock().unwrap();
                        c.text(
                            33,
                            95,
                            335,
                            22,
                            &format!("模拟手机显示  {}    ·    不一致请取消", &*phone),
                            12,
                            false,
                            t.sub,
                        );
                    }
                    #[cfg(not(feature = "simulation"))]
                    c.text(
                        33,
                        95,
                        315,
                        22,
                        "请与手机逐字比对，不一致请取消。",
                        12,
                        false,
                        t.sub,
                    );
                    c.right(303, 69, 70, 32, &format!("{left} 秒"), 12, true, t.accent);
                    if p.stage == Stage::Review {
                        c.text(
                            20,
                            127,
                            246,
                            29,
                            &format!("已选 {total} 台  ·  点右侧切换操作"),
                            13,
                            true,
                            t.fg,
                        );
                        if (0..q.choices.len()).any(|i| q.existing(i).is_none()) {
                            c.button(
                                280,
                                128,
                                104,
                                27,
                                if q.choices.contains(&Some(Op::Add)) {
                                    "取消新增"
                                } else {
                                    "全选新增"
                                },
                                false,
                                Pair(All),
                            );
                        }
                        for (row, (i, item)) in q
                            .offer
                            .items
                            .iter()
                            .enumerate()
                            .skip(self.offset)
                            .take(3)
                            .enumerate()
                        {
                            let y = 164 + row as i32 * 72;
                            c.line(y);
                            c.text(20, y + 7, 246, 26, &item.name, 15, true, t.fg);
                            c.text(
                                20,
                                y + 34,
                                250,
                                24,
                                &format!(
                                    "{}   ·   SN …{}   ·   {}",
                                    if q.existing(i).is_some() {
                                        "已有"
                                    } else {
                                        "新设备"
                                    },
                                    &item.sn[item.sn.len() - 4..],
                                    item.ip
                                ),
                                12,
                                false,
                                t.sub,
                            );
                            let label = match q.choices[i] {
                                None => "跳过",
                                Some(Op::Add) => "新增",
                                Some(Op::Update) => "仅更新资料",
                                Some(Op::ReplaceAccess) => "替换访问码",
                            };
                            c.button(
                                270,
                                y + 15,
                                114,
                                37,
                                label,
                                q.choices[i].is_some(),
                                Pair(Select(i)),
                            )
                        }
                        self.pair_pager(c, q.offer.items.len());
                        c.center(
                            10,
                            426,
                            384,
                            30,
                            if !p.message.is_empty() {
                                &p.message
                            } else if mock || cfg!(feature = "lab") {
                                "已有设备默认跳过  ·  仅使用模拟资料"
                            } else {
                                "仅更新资料会保留原名称和访问码"
                            },
                            13,
                            false,
                            t.sub,
                        );
                        c.button(20, 469, 142, 41, "取消", false, done);
                        if total > 0 {
                            c.button(171, 469, 213, 41, "字符一致，确认接收", true, Pair(Approve))
                        }
                    } else if p.stage == Stage::ConfirmReplacement {
                        let n = q
                            .choices
                            .iter()
                            .filter(|v| **v == Some(Op::ReplaceAccess))
                            .count();
                        c.center(
                            14,
                            196,
                            376,
                            42,
                            &format!("确认替换 {n} 台设备的访问码？"),
                            17,
                            true,
                            t.warn,
                        );
                        c.wrap(
                        36,
                        260,
                        332,
                        83,
                        "手机确认发送后，所选设备将改用新访问码。你可以返回清单，改为仅更新资料。",
                        14,
                        t.sub,
                    );
                        c.button(20, 469, 175, 41, "返回核对", false, Pair(Replace(false)));
                        c.button(207, 469, 177, 41, "同意替换", true, Pair(Replace(true)))
                    } else {
                        c.center(20, 154, 364, 36, "等待手机确认发送", 18, true, t.fg);
                        c.center(
                            20,
                            194,
                            364,
                            27,
                            &format!("已选 {total} 台，此时尚未收到访问码"),
                            13,
                            false,
                            t.sub,
                        );
                        #[cfg(feature = "simulation")]
                        if let Some(job) = &p.job {
                            let code = job.gate.mock_display.lock().unwrap().clone();
                            c.fill(20, 249, 364, 127, 12, t.dim);
                            c.center(
                                20,
                                259,
                                364,
                                31,
                                "模拟 iPhone  ·  核对字符",
                                13,
                                true,
                                t.sub,
                            );
                            c.center(20, 293, 364, 45, &code, 24, true, t.fg);
                            c.center(
                                20,
                                337,
                                364,
                                24,
                                "仅在此模拟器中代替手机确认",
                                12,
                                false,
                                t.sub,
                            );
                            if code == p.display {
                                c.button(20, 388, 364, 42, "模拟手机确认发送", true, Pair(Phone))
                            }
                        }
                        c.button(20, 469, 364, 41, "取消配对", false, done);
                    }
                }
                Stage::Failed => {}
            }
        }
    }
    fn pair_pager(&self, c: &mut Canvas, n: usize) {
        if n <= 3 {
            return;
        }
        if self.offset > 0 {
            c.icon(95, 387, '\u{e76b}', Pair(Move(-3)))
        }
        if self.offset + 3 < n {
            c.icon(275, 387, '\u{e76c}', Pair(Move(3)))
        }
        c.center(
            141,
            387,
            122,
            32,
            &format!("{}  /  {}", self.offset / 3 + 1, n.div_ceil(3)),
            13,
            true,
            c.theme.sub,
        )
    }
}
