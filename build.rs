// Small multi-resolution tray and Explorer icons, linked directly as Win32 resources.
use std::{env, fs, path::PathBuf};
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
fn icon(size: u32, color: u32, severity: usize) -> Vec<u8> {
    let mut v = vec![];
    for x in [40, size, size * 2, 0x200001, 0, 0, 0, 0, 0, 0] {
        dword(&mut v, x)
    }
    for y in (0..size).rev() {
        for x in 0..size {
            let (mut a, mut w) = (0u32, 0u32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let xx = (x * 4 + sx) as f32 * 8. / size as f32;
                    let yy = (y * 4 + sy) as f32 * 8. / size as f32;
                    let dx = ((xx - 16.).abs() - 8.).max(0.);
                    let dy = ((yy - 16.).abs() - 8.).max(0.);
                    if dx * dx + dy * dy > 54. {
                        continue;
                    }
                    a += 1;
                    let between = |v: f32, l: f32, r: f32| v >= l && v <= r;
                    let printer = between(xx, 6., 26.)
                        && between(yy, 6., 26.)
                        && (!between(xx, 9., 23.)
                            || !between(yy, 9., 23.)
                            || (between(xx, 13., 19.) && yy < 14.)
                            || ((xx - 16.).abs() + yy < 18. && yy < 17.)
                            || (between(xx, 12., 20.) && yy > 19.));
                    let warn =
                        between(xx, 14., 18.) && (between(yy, 6., 18.) || between(yy, 21., 25.));
                    if if severity >= 3 { warn } else { printer } {
                        w += 1
                    }
                }
            }
            let channel = |shift: u32| (((color >> shift) & 255) * (a - w) + 255 * w) / 16;
            dword(
                &mut v,
                (a * 255 / 16) << 24 | channel(16) << 16 | channel(8) << 8 | channel(0),
            )
        }
    }
    v.resize(v.len() + (size * size.div_ceil(32) * 4) as usize, 0);
    v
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
        ("FileDescription", "竹哨 · 多台拓竹打印机局域网监控"),
        ("FileVersion", version),
        ("ProductVersion", version),
        ("ProductName", "竹哨 BambuWatch"),
        ("OriginalFilename", "BambuWatch.exe"),
        ("CompanyName", "BambuWatch contributors"),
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
    println!("cargo:rustc-link-lib=delayimp");
    println!("cargo:rustc-link-arg=/DELAYLOAD:mfplat.dll");
    let mut res = vec![];
    entry(&mut res, 0, 0, &[]);
    entry(&mut res, 16, 1, &version_info());
    for (i, color) in [0x79848f, 0x307eda, 0x049c6a, 0xd68608, 0xd54442]
        .into_iter()
        .enumerate()
    {
        let mut group = vec![];
        for x in [0, 1, 5] {
            word(&mut group, x)
        }
        for (j, n) in [16, 24, 32, 48, 64].into_iter().enumerate() {
            let data = icon(n, color, i);
            let id = (i * 5 + j + 1) as u16;
            entry(&mut res, 3, id, &data);
            group.extend([n as u8, n as u8, 0, 0]);
            word(&mut group, 1);
            word(&mut group, 32);
            dword(&mut group, data.len() as u32);
            word(&mut group, id)
        }
        entry(&mut res, 14, if i == 2 { 1 } else { 10 + i as u16 }, &group);
    }
    let f = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("tray.res");
    fs::write(&f, res).unwrap();
    println!("cargo:rustc-link-arg={}", f.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
}
