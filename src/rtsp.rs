//! Single-track RTSPS, over the same verified Schannel transport as telemetry.
//! Never follow redirects, include credentials in URLs or expose raw responses.
use crate::{
    store::{self, Device},
    tls,
};
use schannel::tls_stream::TlsStream;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::Security::Cryptography::*;

pub type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "相机返回的数据格式不受支持";
const DISCONNECTED: &str = "未收到视频，请确认局域网实况已开启，或稍后重试";
const AUTH: &str = "相机拒绝访问，请核对设备访问码和局域网实况权限";
type Stream = BufReader<TlsStream<tls::Transport>>;

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}
impl Response {
    fn get(&self, k: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(k))
            .map(|(_, s)| s.as_str())
    }
}
fn response(stream: &mut impl BufRead) -> Result<Response> {
    let mut lines = Vec::new();
    let mut remaining = 16384;
    loop {
        let mut line = String::new();
        let n = stream
            .by_ref()
            .take(remaining)
            .read_line(&mut line)
            .map_err(|_| DISCONNECTED)?;
        if n == 0 {
            return Err(DISCONNECTED);
        }
        remaining -= n as u64;
        if !line.ends_with('\n') {
            return Err(INVALID);
        }
        if line.trim().is_empty() {
            break;
        }
        lines.push(line);
    }
    let status = lines
        .first()
        .and_then(|s| s.strip_prefix("RTSP/1.0 "))
        .and_then(|s| s.split_whitespace().next()?.parse().ok())
        .ok_or(INVALID)?;
    let headers = lines
        .iter()
        .skip(1)
        .filter_map(|s| s.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let mut r = Response {
        status,
        headers,
        body: String::new(),
    };
    let len = r
        .get("content-length")
        .unwrap_or("0")
        .parse::<usize>()
        .map_err(|_| INVALID)?;
    if len > 65536 {
        return Err(INVALID);
    }
    let mut body = vec![0; len];
    stream.read_exact(&mut body).map_err(|_| DISCONNECTED)?;
    r.body = String::from_utf8_lossy(&body).into_owned();
    Ok(r)
}
fn unbase64(data: &str) -> Option<Vec<u8>> {
    if data.is_empty() {
        return None;
    }
    let mut size = data.len() as u32;
    let mut out = vec![0; data.len()];
    unsafe {
        if CryptStringToBinaryA(
            data.as_ptr(),
            size,
            CRYPT_STRING_BASE64,
            out.as_mut_ptr(),
            &mut size,
            null_mut(),
            null_mut(),
        ) == 0
        {
            return None;
        }
    }
    out.truncate(size as usize);
    Some(out)
}
fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", md5::compute(data))
}
fn field<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let value = s.split_once(&format!("{key}="))?.1;
    if let Some(quoted) = value.strip_prefix('"') {
        Some(quoted.split_once('"')?.0)
    } else {
        value.split([',', ' ']).next()
    }
}

enum Auth {
    Digest {
        realm: String,
        nonce: String,
        ha1: String,
        qop: bool,
    },
    Basic(String),
}
impl Drop for Auth {
    fn drop(&mut self) {
        let secret = match self {
            Self::Basic(b) => b,
            Self::Digest { ha1, .. } => ha1,
        };
        unsafe { store::wipe(secret.as_bytes_mut()) }
    }
}
impl Auth {
    fn new(challenge: &str, d: &Device) -> Result<Self> {
        let mut pass = store::crypt(&d.protected, false).map_err(|_| AUTH)?;
        let result = Self::prepare(challenge, &pass);
        store::wipe(&mut pass);
        result
    }
    fn prepare(challenge: &str, pass: &[u8]) -> Result<Self> {
        if challenge.starts_with("Basic ") {
            let mut data = b"bblp:".to_vec();
            data.extend(pass);
            let mut size = 128;
            let mut out = vec![0; size as usize];
            let ok = unsafe {
                CryptBinaryToStringA(
                    data.as_ptr(),
                    data.len() as u32,
                    CRYPT_STRING_BASE64 | CRYPT_STRING_NOCRLF,
                    out.as_mut_ptr(),
                    &mut size,
                )
            };
            store::wipe(&mut data);
            if ok == 0 {
                return Err(AUTH);
            }
            out.truncate(size as usize);
            return Ok(Self::Basic(String::from_utf8(out).map_err(|_| AUTH)?));
        }
        if !challenge.starts_with("Digest ")
            || !field(challenge, "algorithm")
                .unwrap_or("MD5")
                .eq_ignore_ascii_case("MD5")
        {
            return Err(AUTH);
        }
        let realm = field(challenge, "realm").ok_or(AUTH)?.to_owned();
        let nonce = field(challenge, "nonce").ok_or(AUTH)?.to_owned();
        let qop = field(challenge, "qop").is_some_and(|q| q.split(',').any(|s| s.trim() == "auth"));
        let mut secret = format!("bblp:{realm}:").into_bytes();
        secret.extend(pass);
        let ha1 = digest(&secret);
        store::wipe(&mut secret);
        Ok(Self::Digest {
            realm,
            nonce,
            ha1,
            qop,
        })
    }
    fn header(&self, method: &str, url: &str, count: u32) -> String {
        match self {
            Self::Basic(s) => format!("Basic {s}"),
            Self::Digest {
                realm,
                nonce,
                ha1,
                qop,
            } => {
                let ha2 = digest(format!("{method}:{url}"));
                let (extra, middle) = if *qop {
                    let cn = digest(format!("{:?}-{count}", std::time::SystemTime::now()));
                    (
                        format!(", qop=auth, nc={count:08x}, cnonce=\"{cn}\""),
                        format!("{count:08x}:{cn}:auth:"),
                    )
                } else {
                    (String::new(), String::new())
                };
                let response = digest(format!("{ha1}:{nonce}:{middle}{ha2}"));
                format!(
                    "Digest username=\"bblp\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{url}\", response=\"{response}\"{extra}"
                )
            }
        }
    }
}

pub struct Client {
    stream: Stream,
    auth: Option<Auth>,
    sequence: u32,
    count: u32,
    session: String,
    url: String,
    ping: Instant,
    interval: Duration,
    pub headers: Vec<u8>,
}
fn video(sdp: &str) -> Result<(&str, Vec<u8>)> {
    let mut track = None;
    let mut headers = Vec::new();
    let mut is_video = false;
    let mut h264 = false;
    for line in sdp.lines() {
        if line.starts_with("m=") {
            if is_video {
                break;
            }
            is_video = line.starts_with("m=video ");
        }
        if !is_video {
            continue;
        }
        if line.starts_with("a=rtpmap:") && line.to_ascii_uppercase().contains("H264/") {
            h264 = true
        }
        if let Some(s) = line.strip_prefix("a=control:") {
            track = Some(s.trim())
        }
        if let Some((_, s)) = line.split_once("sprop-parameter-sets=") {
            for data in s.split(';').next().unwrap_or_default().split(',') {
                if let Some(nal) = unbase64(data.trim()) {
                    headers.extend([0, 0, 0, 1]);
                    headers.extend(nal)
                }
            }
        }
    }
    if !h264 {
        return Err("相机没有提供 H.264 视频流");
    }
    Ok((track.ok_or(INVALID)?, headers))
}
impl Client {
    pub fn start(sock: TcpStream, d: &Device) -> Result<Self> {
        let tls = tls::secure(sock, &d.sn, true)
            .map_err(|_| "无法验证相机证书，请核对设备地址、序列号和系统时间")?;
        let url = format!("rtsps://{}:322/streaming/live/1", d.ip);
        let mut c = Self {
            stream: BufReader::new(tls),
            auth: None,
            sequence: 0,
            count: 0,
            session: String::new(),
            url: url.clone(),
            ping: Instant::now(),
            interval: Duration::from_secs(20),
            headers: Vec::new(),
        };
        let r = c.request("DESCRIBE", &url, "Accept: application/sdp\r\n", d)?;
        let (track, headers) = video(&r.body)?;
        c.headers = headers;
        let base = r.get("content-base").unwrap_or(&url).trim_end_matches('/');
        let target = if track.starts_with("rtsp://") || track.starts_with("rtsps://") {
            track.to_owned()
        } else {
            format!("{base}/{track}")
        };
        let r = c.request(
            "SETUP",
            &target,
            "Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\n",
            d,
        )?;
        let session = r.get("session").ok_or(INVALID)?;
        c.session = session.split(';').next().ok_or(INVALID)?.trim().to_owned();
        if let Some(n) = field(session, "timeout").and_then(|v| v.parse::<u64>().ok()) {
            c.interval = Duration::from_secs((n / 2).clamp(3, 20));
        }
        // Some H2D Pro firmware sends an interleaved RTP packet before the
        // PLAY response. Read both through the same demultiplexer.
        c.send("PLAY", &url, "Range: npt=0.000-\r\n")?;
        c.ping = Instant::now();
        Ok(c)
    }
    fn send(&mut self, method: &str, url: &str, extra: &str) -> Result<()> {
        if url.contains(['\r', '\n', '"']) || self.session.contains(['\r', '\n']) {
            return Err(INVALID);
        }
        self.sequence += 1;
        let mut msg = format!(
            "{method} {url} RTSP/1.0\r\nCSeq: {}\r\nUser-Agent: BambuWatch\r\n{extra}",
            self.sequence
        );
        if !self.session.is_empty() {
            msg.push_str(&format!("Session: {}\r\n", self.session));
        }
        if let Some(auth) = &self.auth {
            self.count += 1;
            let mut header = auth.header(method, url, self.count);
            msg.push_str("Authorization: ");
            msg.push_str(&header);
            msg.push_str("\r\n");
            unsafe { store::wipe(header.as_bytes_mut()) }
        }
        msg.push_str("\r\n");
        let result = self.stream.get_mut().write_all(msg.as_bytes());
        unsafe { store::wipe(msg.as_bytes_mut()) }
        result.map_err(|_| DISCONNECTED)
    }
    fn request(&mut self, method: &str, url: &str, extra: &str, d: &Device) -> Result<Response> {
        for attempt in 0..2 {
            self.send(method, url, extra)?;
            let r = response(&mut self.stream)?;
            #[cfg(test)]
            eprintln!("{method} status {}", r.status);
            match r.status {
                200 => return Ok(r),
                401 if attempt == 0 => {
                    self.auth = Some(Auth::new(r.get("www-authenticate").ok_or(AUTH)?, d)?);
                    self.count = 0;
                }
                401 | 403 => return Err(AUTH),
                453 | 503 => return Err("相机繁忙，请关闭其他预览后重试"),
                _ => return Err("相机未能开始直播，请确认局域网实况已开启"),
            }
        }
        Err(AUTH)
    }
    pub fn read(&mut self, data: &mut Vec<u8>) -> Result<Option<()>> {
        if self.ping.elapsed() > self.interval {
            self.send("OPTIONS", &self.url.clone(), "")?;
            self.ping = Instant::now()
        }
        if self.stream.fill_buf().map_err(|_| DISCONNECTED)?.first() != Some(&b'$') {
            if response(&mut self.stream)?.status != 200 {
                return Err(DISCONNECTED);
            }
            return Ok(None);
        }
        let mut head = [0; 4];
        self.stream
            .read_exact(&mut head)
            .map_err(|_| DISCONNECTED)?;
        data.resize(u16::from_be_bytes([head[2], head[3]]) as usize, 0);
        self.stream.read_exact(data).map_err(|_| DISCONNECTED)?;
        Ok((head[1] == 0).then_some(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_response() {
        let mut b =
            &b"RTSP/1.0 200 OK\r\nSESSION: 123;timeout=60\r\nContent-Length: 3\r\n\r\nsdp$"[..];
        let r = response(&mut b).unwrap();
        assert_eq!(r.get("Session"), Some("123;timeout=60"));
        assert_eq!(r.body, "sdp");
        assert_eq!(b, b"$");
        assert!(response(&mut &b"RTSP/1.0 200 OK\r\nContent-Length: 999999\r\n\r\n"[..]).is_err());
    }
    #[test]
    fn video_only() {
        let (track,h)=video("m=audio 1\na=control:a\nm=video 2\na=rtpmap:96 H264/90000\na=control:v\na=fmtp:96 sprop-parameter-sets=Zw==,aA==;\nm=audio 3").unwrap();
        assert_eq!(track, "v");
        assert_eq!(h, [0, 0, 0, 1, 103, 0, 0, 0, 1, 104]);
    }
    #[test]
    fn auth_encoding() {
        assert_eq!(
            Auth::prepare("Basic realm=\"test\"", b"demo")
                .unwrap()
                .header("PLAY", "test", 1),
            "Basic YmJscDpkZW1v"
        );
    }
}
