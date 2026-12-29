//! A bounded per-device live snapshot. No raw packets, credentials or video are retained.
use crate::status::number;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

pub fn stage(n: i32) -> String {
    let s = match n {
        0 => "打印中",
        1 => "自动调平",
        2 => "热床预热",
        3 => "振动补偿",
        4 => "切换耗材",
        5 => "程序暂停（M400）",
        6 => "耗材用尽",
        7 => "喷嘴加热",
        8 => "动态流量校准",
        9 => "扫描热床",
        10 => "首层检查",
        11 => "识别打印板",
        12 | 18 => "微型激光雷达校准",
        13 => "工具头归位",
        14 => "清理喷嘴",
        15 => "检查挤出机温度",
        16 => "用户手动暂停",
        17 => "工具头前盖脱落",
        19 => "校准流量比例",
        20 => "喷嘴温控异常",
        21 => "热床温控异常",
        22 => "退料",
        23 => "电机丢步",
        24 => "进料",
        25 => "电机降噪校准",
        26 => "AMS 离线",
        27 => "热端散热风扇转速过低",
        28 => "腔温控制异常",
        29 => "腔体降温",
        30 => "切片预设暂停",
        31 => "电机降噪演示",
        32 => "喷嘴裹料",
        33 => "切刀异常",
        34 => "首层异常",
        35 => "喷嘴堵塞",
        36 | 38 => "测量运动精度",
        37 => "优化运动精度",
        39 => "校准喷嘴偏移",
        40 => "高温调平",
        41 => "检查快拆手柄",
        42 => "检查门和顶盖",
        43 => "激光校准",
        44 => "检查平台",
        45 => "确认俯视相机位置",
        46 => "校准俯视相机",
        47 => "自动调平 · 第一阶段",
        48 => "自动调平 · 第二阶段",
        49 => "加热腔体",
        50 => "冷却热床",
        51 => "打印校准线",
        52 => "检查材料",
        53 => "校准监控相机",
        54 => "等待热床温度",
        55 => "检查材料位置",
        56 => "校准切割模组偏移",
        57 => "测量表面",
        58 => "温度预调节",
        59 => "刀架归位",
        60 => "校准相机偏移",
        61 => "校准刀架位置",
        62 => "热端取放测试",
        63 => "等待腔温",
        64 => "准备热端",
        65 => "校准喷嘴裹料检测",
        66 => "净化腔内空气",
        74 => "打印准备",
        77 => "准备 AMS",
        -1 | 255 => "未上报阶段",
        _ => return format!("设备阶段 {n}"),
    };
    s.into()
}
pub fn pause_stage(n: i32) -> bool {
    matches!(
        n,
        5 | 6 | 16 | 17 | 20 | 21 | 23 | 26 | 27 | 28 | 30 | 32..=35
    )
}
fn val(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|f| f.is_finite())
}
fn number_text(v: &Value) -> Option<String> {
    if let Some(b) = v.as_bool() {
        return Some(if b { "开" } else { "关" }.into());
    }
    if let Some(n) = v.as_i64() {
        return Some(n.to_string());
    }
    val(v).map(|n| n.to_string())
}
fn digits(v: &Value) -> String {
    number_text(v).unwrap_or_else(|| "—".into())
}
fn text(v: &Value) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect()
}
fn unpack(v: &Value) -> Option<(i32, i32)> {
    let n = number(v)?;
    let (a, b) = ((n & 65535) as i32, (n >> 16) as i32);
    (a <= 550 && b <= 550).then_some((a, b))
}
fn spool(n: u32) -> String {
    match n {
        255 | 65535 => "未选料".into(),
        254 => "外挂料盘".into(),
        0..=15 => format!("AMS {} · {} 号槽", n / 4 + 1, n % 4 + 1),
        _ => format!("料槽编号 {n}"),
    }
}
pub fn degrees(pair: Option<(i32, i32)>) -> String {
    pair.map(|(a, b)| {
        if b == 0 {
            format!("{a}°C · 未加热")
        } else {
            format!("{a} / {b}°C")
        }
    })
    .unwrap_or_else(|| "—".into())
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Live {
    pub stage: Option<i32>,
    pub layer: Option<u32>,
    pub total: Option<u32>,
    pub tips: [Option<(i32, i32)>; 2],
    pub chamber: Option<(i32, i32)>,
    pub bed_target: Option<i32>,
    pub source: Option<u32>,
    pub speed: Option<u32>,
    pub signal: String,
    pub codes: [u32; 6],
    pub fans: [Option<u32>; 4],
    pub ams: Arc<Vec<(String, String)>>,
    pub other: Arc<BTreeMap<String, String>>,
}
impl Live {
    pub fn update(&mut self, p: &Value) {
        if let Some(n) = val(&p["stg_cur"]) {
            self.stage = Some(n as i32)
        }
        for (k, target) in [
            ("layer_num", &mut self.layer),
            ("total_layer_num", &mut self.total),
            ("spd_mag", &mut self.speed),
        ] {
            if let Some(n) = number(&p[k]) {
                *target = Some(n)
            }
        }
        if let Some(n) = val(&p["bed_target_temper"]) {
            self.bed_target = Some(n.round() as i32)
        }
        if p.get("wifi_signal").is_some() {
            self.signal = text(&p["wifi_signal"])
        }
        let d = &p["device"];
        if let Some(items) = d["extruder"]["info"].as_array() {
            for item in items {
                if let Some(id @ 0..=1) = number(&item["id"]) {
                    if item.get("temp").is_some() {
                        self.tips[id as usize] = unpack(&item["temp"])
                    }
                }
            }
        }
        if let Some(pair) = unpack(&d["ctc"]["info"]["temp"]) {
            self.chamber = Some(pair)
        } else if let Some(n) = val(&p["chamber_temper"]) {
            self.chamber = Some((n.round() as i32, 0))
        }
        for (k, name) in [
            "cooling_fan_speed",
            "heatbreak_fan_speed",
            "big_fan1_speed",
            "big_fan2_speed",
        ]
        .iter()
        .enumerate()
        {
            if let Some(n) = number(&p[name]) {
                self.fans[k] = (n <= 15).then_some((n * 100 + 7) / 15)
            }
        }
        for (slot, n) in self.codes.iter_mut().zip([
            &p["err2"]["err_code"],
            &p["mc_print_error_code"],
            &p["fail_reason"],
            &p["ap_err"],
            &p["mc_err"],
            &p["err"],
        ]) {
            if let Some(v) = number(n)
                .or_else(|| u32::from_str_radix(n.as_str()?.trim_start_matches("0x"), 16).ok())
                .filter(|&code| code != u32::MAX)
            {
                *slot = v
            }
        }
        let ams = &p["ams"];
        if let Some(n) = number(&ams["tray_now"]) {
            self.source = Some(n)
        }
        if let Some(units) = ams["ams"].as_array() {
            let mut rows = vec![];
            for unit in units.iter().take(16) {
                let id = number(&unit["id"]).unwrap_or(0);
                let name = if id < 4 {
                    format!("AMS {}", id + 1)
                } else {
                    format!("AMS ID {id}")
                };
                let humid = number(&unit["humidity_raw"])
                    .filter(|n| *n <= 100)
                    .map(|n| format!("{n}%"))
                    .unwrap_or_else(|| format!("等级 {}", digits(&unit["humidity"])));
                rows.push((
                    name.clone(),
                    format!("{}°C    湿度 {humid}", digits(&unit["temp"])),
                ));
                if let Some(n) = number(&unit["dry_time"]).filter(|n| *n > 0) {
                    rows.push((format!("{name} 烘干"), format!("剩余 {n} 分钟")))
                }
                for tray in unit["tray"].as_array().into_iter().flatten().take(4) {
                    let Some(slot) = number(&tray["id"]).filter(|s| *s < 4) else {
                        continue;
                    };
                    let mat = text(&tray["tray_type"]);
                    let color = text(&tray["tray_color"]);
                    let color = color
                        .get(..6)
                        .filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit()))
                        .map(|c| format!(" #{c}"))
                        .unwrap_or_default();
                    let remain = number(&tray["remain"])
                        .filter(|v| *v <= 100)
                        .map(|n| format!("   余 {n}%"))
                        .unwrap_or_default();
                    let label = if mat.is_empty() {
                        "未识别耗材".into()
                    } else {
                        format!("{mat}{color}{remain}")
                    };
                    rows.push((format!("{name} · {} 号槽", slot + 1), label));
                }
            }
            self.ams = Arc::new(rows)
        }
        // Keep unlabelled numerical diagnostics separate from interpreted status.
        // Deliberately exclude URLs, IDs, paths and opaque text.
        let extra = Arc::make_mut(&mut self.other);
        for (prefix, node) in [
            ("", p),
            ("3D.", &p["3D"]),
            ("device.", d),
            ("airduct.", &d["airduct"]),
            ("ams.", ams),
            ("ctc.", &d["ctc"]["info"]),
            ("extruder.", &d["extruder"]),
            ("xcam.", &p["xcam"]),
            ("online.", &p["online"]),
            ("queue.", &p["queue"]),
        ] {
            for (key, value) in node.as_object().into_iter().flatten() {
                if key.len() > 40
                    || key.ends_with("_id")
                    || key.starts_with("tray_is")
                    || matches!(
                        key.as_str(),
                        "sequence_id"
                            | "lan_task_id"
                            | "id"
                            | "msg"
                            | "ip"
                            | "sn"
                            | "mac"
                            | "access_code"
                            | "password"
                            | "token"
                    )
                {
                    continue;
                }
                if let Some(s) = number_text(value) {
                    if extra.len() < 240 || extra.contains_key(&format!("{prefix}{key}")) {
                        extra.insert(format!("{prefix}{key}"), s);
                    }
                }
            }
        }
    }
    pub fn layers(&self) -> String {
        match (self.layer, self.total) {
            (Some(n), Some(t)) if t > 0 => format!("{n} / {t} 层"),
            _ => "—".into(),
        }
    }
    pub fn tray(&self) -> String {
        self.source.map(spool).unwrap_or_else(|| "—".into())
    }
    pub fn left_right(&self) -> String {
        let t = |i: usize| {
            self.tips[i]
                .map(|(a, _)| format!("{a}°"))
                .unwrap_or_else(|| "—".into())
        };
        format!("左 {}   右 {}", t(1), t(0))
    }
    pub fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![
            ("左喷嘴 · 当前 / 目标".into(), degrees(self.tips[1])),
            ("右喷嘴 · 当前 / 目标".into(), degrees(self.tips[0])),
            ("腔温".into(), degrees(self.chamber)),
            ("当前进料".into(), self.tray()),
        ];
        if let Some(n) = self.speed {
            rows.push(("速度倍率".into(), format!("{n}%")))
        }
        if !self.signal.is_empty() {
            rows.push(("无线信号".into(), self.signal.clone()))
        }
        for (l, f) in ["部件冷却风扇", "热端散热风扇", "辅助风扇", "排风风扇"]
            .iter()
            .zip(self.fans)
        {
            if let Some(v) = f {
                rows.push((l.to_string(), format!("{v}%")))
            }
        }
        rows.extend(self.ams.iter().cloned());
        rows
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dual() {
        let mut l = Live::default();
        l.update(&serde_json::json!({"device":{"extruder":{"info":[{"id":0,"temp":37},{"id":1,"temp":14418140}]},"ctc":{"info":{"temp":31}}},"ams":{"tray_now":"3"},"stg_cur":0,"layer_num":324,"total_layer_num":568}));
        assert_eq!(l.tips, [Some((37, 0)), Some((220, 220))]);
        assert_eq!(l.layers(), "324 / 568 层");
        assert_eq!(l.tray(), "AMS 1 · 4 号槽");
        l.update(&serde_json::json!({"stg_cur":6}));
        assert_eq!(l.tips[1], Some((220, 220)));
    }
}
