// Small multi-resolution tray and Explorer icons, linked directly as Win32 resources.
use std::{env, fs, path::PathBuf};
const COPYRIGHT: &str = "版权所有 © 2026 田正果";
fn word(v: &mut Vec<u8>, x: u16) {
    v.extend(x.to_le_bytes())
}
fn dword(v: &mut Vec<u8>, x: u32) {
    v.extend(x.to_le_bytes())
}
fn entry(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    dword(res, data.len() as u32);
    dword(res, 32);
    for x in [0xffff, kind, 0xffff, id, 0, 0, 0, 0, 0, 0, 0, 0] {
        word(res, x)
    }
    res.extend(data);
    while res.len() % 4 != 0 {
        res.push(0)
    }
}
// Store PNG frames verbatim. The ICO directory uses offsets, RT_GROUP_ICON uses IDs.
fn add_icon(res: &mut Vec<u8>, group_id: u16, name: &str, next: &mut u16) {
    let path = format!("artwork/{name}.ico");
    println!("cargo:rerun-if-changed={path}");
    let ico = fs::read(&path).unwrap();
    assert_eq!(&ico[..4], &[0, 0, 1, 0]);
    let count = u16::from_le_bytes(ico[4..6].try_into().unwrap()) as usize;
    let mut group = ico[..6].to_vec();
    for item in ico[6..6 + count * 16].chunks_exact(16) {
        let len = u32::from_le_bytes(item[8..12].try_into().unwrap()) as usize;
        let pos = u32::from_le_bytes(item[12..].try_into().unwrap()) as usize;
        let data = &ico[pos..pos + len];
        assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
        entry(res, 3, *next, data);
        group.extend(&item[..12]);
        word(&mut group, *next);
        *next += 1;
    }
    entry(res, 14, group_id, &group);
}
// Windows Explorer displays the same version used for Cargo and release archives.
fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn block(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![];
    word(&mut v, 0);
    word(
        &mut v,
        (if text { value.len() / 2 } else { value.len() }) as u16,
    );
    word(&mut v, text as u16);
    v.extend(utf16(key));
    v.resize(v.len().next_multiple_of(4), 0);
    v.extend(value);
    for child in children {
        v.resize(v.len().next_multiple_of(4), 0);
        v.extend(child);
    }
    let size = v.len() as u16;
    v[..2].copy_from_slice(&size.to_le_bytes());
    v
}
fn version_info() -> Vec<u8> {
    let version = env!("CARGO_PKG_VERSION");
    let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u32>().unwrap();
    let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u32>().unwrap();
    let patch = env!("CARGO_PKG_VERSION_PATCH").parse::<u32>().unwrap();
    let high = (major << 16) | minor;
    let low = patch << 16;
    let mut fixed = Vec::new();
    for v in [
        0xfeef04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0,
    ] {
        dword(&mut fixed, v)
    }
    let fields: Vec<_> = [
        (
            "FileDescription",
            if env::var_os("CARGO_FEATURE_SCAN_LAN").is_some() {
                "竹哨 · 扫码测试版（虚构设备）"
            } else if env::var_os("CARGO_FEATURE_SCAN").is_some() {
                "竹哨 · 扫码离线演示"
            } else if env::var_os("CARGO_FEATURE_LAB").is_some() {
                "竹哨 · 虚构设备内网联调"
            } else if env::var_os("CARGO_FEATURE_SIMULATION").is_some() {
                "竹哨 · 虚构设备离线演示"
            } else {
                "竹哨 · 多台拓竹打印机局域网监控"
            },
        ),
        ("FileVersion", version),
        ("ProductVersion", version),
        ("ProductName", "竹哨 BambuWatch"),
        ("OriginalFilename", "BambuWatch.exe"),
        ("CompanyName", "BambuWatch contributors"),
        ("LegalCopyright", COPYRIGHT),
    ]
    .iter()
    .map(|(k, v)| block(k, true, &utf16(v), &[]))
    .collect();
    let strings = block(
        "StringFileInfo",
        true,
        &[],
        &[block("080404B0", true, &[], &fields)],
    );
    let vars = block(
        "VarFileInfo",
        true,
        &[],
        &[block("Translation", false, &[4, 8, 176, 4], &[])],
    );
    block("VS_VERSION_INFO", false, &fixed, &[strings, vars])
}
fn main() {
    println!("cargo:rustc-env=BAMBUWATCH_COPYRIGHT={COPYRIGHT}");
    if ![
        "CARGO_FEATURE_SCAN",
        "CARGO_FEATURE_SIMULATION",
        "CARGO_FEATURE_LAB",
    ]
    .iter()
    .any(|v| env::var_os(v).is_some())
    {
        println!("cargo:rustc-link-lib=delayimp");
        println!("cargo:rustc-link-arg=/DELAYLOAD:mfplat.dll");
        println!("cargo:rustc-link-arg=/DELAYLOAD:d3d11.dll");
    }
    let mut res = vec![];
    entry(&mut res, 0, 0, &[]);
    entry(&mut res, 16, 1, &version_info());
    let mut next = 1;
    for (id, name) in [
        (1, "BambuWatch"),
        (10, "Offline"),
        (11, "Idle"),
        (13, "Warning"),
        (14, "Error"),
    ] {
        add_icon(&mut res, id, name, &mut next);
    }
    let f = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("tray.res");
    fs::write(&f, res).unwrap();
    println!("cargo:rustc-link-arg={}", f.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
}
