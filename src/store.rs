use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Write},
    net::Ipv4Addr,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::Cryptography::*,
    Storage::FileSystem::*,
    System::{Registry::*, SystemInformation::*},
};
use windows_sys::core::w;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn now() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}
pub fn time() -> SYSTEMTIME {
    unsafe {
        let mut t = SYSTEMTIME::default();
        GetLocalTime(&mut t);
        t
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub sn: String,
    pub ip: Ipv4Addr,
    pub model: String,
    pub protected: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    pub devices: Vec<Device>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub team_id: String,
    pub sound: bool,
    pub completion: bool,
    pub repeat: bool,
    pub popup: bool,
    pub sort_by_name: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            devices: vec![],
            team_id: String::new(),
            sound: true,
            completion: true,
            repeat: true,
            popup: true,
            sort_by_name: false,
        }
    }
}
pub(crate) fn dir() -> PathBuf {
    PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("BambuWatch")
}
#[cfg_attr(
    any(feature = "simulation", feature = "lab", feature = "scan"),
    allow(dead_code)
)]
pub fn load() -> io::Result<Config> {
    if cfg!(any(
        feature = "simulation",
        feature = "lab",
        feature = "scan"
    )) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let data = match fs::read(dir().join("settings.json")) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e),
    };
    let cfg: Config = serde_json::from_slice(&data)?;
    if cfg
        .devices
        .iter()
        .any(|d| !crate::discovery::serial(&d.sn) || !crate::discovery::local(d.ip))
    {
        return Err(io::Error::other("设备配置无效"));
    }
    Ok(cfg)
}
pub fn save(cfg: &Config) -> io::Result<()> {
    save_checked(cfg, || Ok(()))
}
pub(crate) fn save_checked(
    cfg: &Config,
    before_replace: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    if cfg!(any(
        feature = "simulation",
        feature = "lab",
        feature = "scan"
    )) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    fs::create_dir_all(dir())?;
    let path = dir().join("settings.json");
    let tmp = dir().join("settings.tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(cfg)?)?;
    f.sync_all()?;
    drop(f);
    if let Err(err) = before_replace() {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    let widepath = |p: PathBuf| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    if unsafe {
        MoveFileExW(
            widepath(tmp).as_ptr(),
            widepath(path).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub fn crypt(bytes: &[u8], encrypt: bool) -> io::Result<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let buf = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let v = buf.to_vec();
        wipe(buf);
        LocalFree(output.pbData.cast());
        Ok(v)
    }
}
pub fn wipe(v: &mut [u8]) {
    for b in v {
        unsafe { std::ptr::write_volatile(b, 0) }
    }
}
const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("BambuWatch");
pub fn startup() -> bool {
    unsafe {
        let mut size = 0;
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) == 0
    }
}
pub fn set_startup(enable: bool) -> io::Result<()> {
    if cfg!(any(
        feature = "simulation",
        feature = "lab",
        feature = "scan"
    )) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    unsafe {
        let code = if enable {
            let path = wide(&format!("\"{}\" --startup", env::current_exe()?.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ,
                path.as_ptr().cast(),
                (path.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
        };
        if code == 0 || (!enable && code == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }
}
pub fn log(message: &str) -> io::Result<()> {
    if cfg!(any(
        feature = "simulation",
        feature = "lab",
        feature = "scan"
    )) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    fs::create_dir_all(dir())?;
    let p = dir().join("events.log");
    if fs::metadata(&p).is_ok_and(|m| m.len() >= 2_400_000) {
        fs::rename(&p, dir().join("events.old.log"))?
    }
    let mut file = fs::OpenOptions::new().create(true).append(true).open(p)?;
    let t = time();
    writeln!(
        file,
        "{:02}-{:02} {:02}:{:02}:{:02}  {}",
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        message.replace(['\r', '\n'], " ")
    )
}
pub fn history() -> Vec<String> {
    if cfg!(any(
        feature = "simulation",
        feature = "lab",
        feature = "scan"
    )) {
        return vec![];
    }
    ["events.log", "events.old.log"]
        .into_iter()
        .filter_map(|name| fs::read_to_string(dir().join(name)).ok())
        .flat_map(|s| {
            s.lines()
                .rev()
                .take(120)
                .map(crate::status::translate_history)
                .collect::<Vec<_>>()
        })
        .take(120)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let e = crypt(b"TEST1234", true).unwrap();
        assert_ne!(e, b"TEST1234");
        assert_eq!(crypt(&e, false).unwrap(), b"TEST1234");
    }
}
