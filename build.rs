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
fn main() {
    let mut res = vec![];
    entry(&mut res, 0, 0, &[]);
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
}
