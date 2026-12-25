//! One session per requested camera. There is no timer, socket or decoder in idle mode.
use crate::{
    Device, Diag,
    decoder::{Decoder, DisplayMode, Frame},
    record_diag,
    rtsp::{Client, Result},
};
use std::{
    net::{Shutdown, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::InvalidateRect,
};

const CONNECT: &str = "无法连接相机，请确认打印机在线并已开启局域网实况";
const INVALID: &str = "收到异常视频数据，请重试";
const NO_FRAME: &str = "没有收到可播放的画面，请检查相机是否可用";
const DECODE: &str = "无法解码视频，请检查 Windows 媒体功能包";
pub enum View {
    Connecting,
    Live(Arc<Frame>),
    Error(&'static str),
}
struct Shared {
    stop: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
    view: Mutex<View>,
    target: Mutex<(DisplayMode, Option<RECT>)>,
    hwnd: usize,
}
pub struct Session(Arc<Shared>);
impl Drop for Session {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        if let Some(sock) = self.0.socket.lock().unwrap().take() {
            let _ = sock.shutdown(Shutdown::Both);
        }
        record_diag(Diag::VideoStop);
    }
}
impl Session {
    #[cfg(test)]
    pub fn color_sample() -> Self {
        let frame = Frame {
            width: 32,
            height: 20,
            pixels: vec![0x123456; 640],
            gpu: false,
        };
        Self(Arc::new(Shared {
            stop: AtomicBool::new(false),
            target: Mutex::new((DisplayMode::Panel, None)),
            socket: Mutex::new(None),
            view: Mutex::new(View::Live(Arc::new(frame))),
            hwnd: 0,
        }))
    }
    pub fn start(d: Device, hwnd: HWND) -> Self {
        record_diag(Diag::VideoStart);
        let state = Arc::new(Shared {
            stop: AtomicBool::new(false),
            target: Mutex::new((DisplayMode::Panel, None)),
            socket: Mutex::new(None),
            view: Mutex::new(View::Connecting),
            hwnd: hwnd as usize,
        });
        let worker = state.clone();
        if thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                let result = worker.play(&d);
                worker.socket.lock().unwrap().take();
                if let Err(msg) = result {
                    worker.publish(View::Error(msg));
                }
            })
            .is_err()
        {
            state.publish(View::Error("无法启动视频线程"));
        }
        Self(state)
    }
    pub fn target(&self, mode: DisplayMode, region: Option<RECT>) {
        *self.0.target.lock().unwrap() = (mode, region)
    }
    pub fn view(&self) -> View {
        match &*self.0.view.lock().unwrap() {
            View::Live(frame) => View::Live(frame.clone()),
            View::Error(msg) => View::Error(msg),
            View::Connecting => View::Connecting,
        }
    }
}
impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    fn publish(&self, view: View) -> Option<Vec<u32>> {
        if self.stopped() {
            return None;
        }
        if let View::Error(msg) = &view {
            record_diag(match *msg {
                DECODE => Diag::VideoDecode,
                NO_FRAME => Diag::VideoEmpty,
                s if s.contains("拒绝访问") => Diag::VideoAuth,
                _ => Diag::VideoError,
            });
        }
        let previous = std::mem::replace(&mut *self.view.lock().unwrap(), view);
        let (mode, region) = *self.target.lock().unwrap();
        if mode != DisplayMode::Hidden && self.hwnd != 0 && !self.stopped() {
            unsafe {
                InvalidateRect(
                    self.hwnd as HWND,
                    region.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                    0,
                );
            }
        }
        match previous {
            View::Live(f) => Arc::try_unwrap(f).ok().map(|frame| frame.pixels),
            _ => None,
        }
    }
    fn play(&self, d: &Device) -> Result<()> {
        if self.stopped() {
            return Ok(());
        }
        let sock = TcpStream::connect_timeout(&(d.ip, 322).into(), Duration::from_secs(4))
            .map_err(|_| CONNECT)?;
        sock.set_read_timeout(Some(Duration::from_secs(6)))
            .map_err(|_| CONNECT)?;
        sock.set_write_timeout(Some(Duration::from_secs(4)))
            .map_err(|_| CONNECT)?;
        {
            let mut slot = self.socket.lock().unwrap();
            if self.stopped() {
                return Ok(());
            }
            *slot = Some(sock.try_clone().map_err(|_| CONNECT)?);
        }
        let mut client = Client::start(sock, d)?;
        if self.stopped() {
            return Ok(());
        }
        let mut decoder = Decoder::new().map_err(|_| DECODE)?;
        let mut assembler = Assembler::default();
        let mut data = Vec::new();
        let mut last = Instant::now();
        let mut started = false;
        while !self.stopped() {
            if last.elapsed() > Duration::from_secs(if started { 6 } else { 14 }) {
                if decoder.hardware() {
                    decoder = Decoder::software().map_err(|_| DECODE)?;
                    assembler.reset();
                    started = false;
                    last = Instant::now();
                    continue;
                }
                return Err(NO_FRAME);
            }
            if client.read(&mut data)?.is_none() {
                continue;
            }
            if self.stopped() {
                break;
            }
            if assembler.packet(&data, &client.headers)? {
                let mode = self.target.lock().unwrap().0;
                let frame = match decoder.push(&assembler.unit, mode) {
                    Ok(f) => f,
                    // Rejoin at the next IDR on driver failure, keeping the same RTSP session.
                    Err(_) if decoder.hardware() => {
                        decoder = Decoder::software().map_err(|_| DECODE)?;
                        assembler.reset();
                        started = false;
                        last = Instant::now();
                        continue;
                    }
                    Err(_) => return Err(DECODE),
                };
                if let Some(frame) = frame {
                    if !started {
                        record_diag(Diag::VideoReady);
                    }
                    decoder.spare = self
                        .publish(View::Live(Arc::new(frame)))
                        .unwrap_or_default();
                    last = Instant::now();
                    started = true;
                }
                assembler.unit.clear();
            }
        }
        Ok(())
    }
}

/// RFC 6184 packetization modes 0 and 1. After packet loss, wait for a new IDR.
#[derive(Default)]
struct Assembler {
    unit: Vec<u8>,
    fragment: bool,
    seq: Option<u16>,
    stamp: Option<u32>,
    ready: bool,
    key: bool,
}
impl Assembler {
    fn reset(&mut self) {
        self.unit.clear();
        self.fragment = false;
        self.ready = false;
        self.key = false;
    }
    fn nal(&mut self, nal: &[u8]) -> Result<()> {
        if nal.is_empty() {
            return Err(INVALID);
        }
        self.key |= nal[0] & 31 == 5;
        self.unit.extend([0, 0, 0, 1]);
        self.unit.extend(nal);
        Ok(())
    }
    fn packet(&mut self, b: &[u8], headers: &[u8]) -> Result<bool> {
        if b.len() < 12 || b[0] >> 6 != 2 {
            return Err(INVALID);
        }
        let seq = u16::from_be_bytes([b[2], b[3]]);
        let stamp = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
        if self.seq.is_some_and(|s| s.wrapping_add(1) != seq)
            || self.stamp.is_some_and(|s| s != stamp) && !self.unit.is_empty()
        {
            self.reset()
        }
        self.seq = Some(seq);
        self.stamp = Some(stamp);
        let mut off = 12 + usize::from(b[0] & 15) * 4;
        if b[0] & 16 != 0 {
            let ext = b.get(off..off + 4).ok_or(INVALID)?;
            off += 4 + usize::from(u16::from_be_bytes([ext[2], ext[3]])) * 4;
        }
        let end = if b[0] & 32 != 0 {
            b.len()
                .checked_sub(*b.last().unwrap() as usize)
                .ok_or(INVALID)?
        } else {
            b.len()
        };
        let p = b.get(off..end).filter(|v| !v.is_empty()).ok_or(INVALID)?;
        match p[0] & 31 {
            1..=23 => self.nal(p)?,
            24 => {
                let mut rest = &p[1..];
                while rest.len() >= 2 {
                    let n = usize::from(u16::from_be_bytes([rest[0], rest[1]]));
                    self.nal(rest.get(2..2 + n).ok_or(INVALID)?)?;
                    rest = &rest[2 + n..];
                }
                if !rest.is_empty() {
                    return Err(INVALID);
                }
            }
            28 if p.len() > 2 => {
                if p[1] & 128 != 0 {
                    self.nal(&[(p[0] & 0xe0) | (p[1] & 31)])?;
                    self.fragment = true
                }
                if !self.fragment {
                    return Ok(false);
                }
                self.unit.extend(&p[2..]);
                self.fragment = p[1] & 64 == 0;
            }
            _ => return Err(INVALID),
        }
        if self.unit.len() > 4 * 1024 * 1024 {
            return Err(INVALID);
        }
        if b[1] & 128 == 0 {
            return Ok(false);
        }
        if self.fragment {
            self.reset();
            return Ok(false);
        }
        if self.key {
            if !self.ready && !headers.is_empty() {
                self.unit.splice(..0, headers.iter().copied());
            }
            self.ready = true;
            self.key = false;
        }
        if !self.ready {
            self.unit.clear()
        }
        Ok(self.ready && !self.unit.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, App, Page, store};
    fn packet(seq: u8, end: bool, data: &[u8]) -> Vec<u8> {
        let mut buf = vec![
            128,
            if end { 224 } else { 96 },
            0,
            seq,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        buf.extend(data);
        buf
    }
    #[test]
    fn fragments_and_loss() {
        let mut a = Assembler::default();
        assert!(!a.packet(&packet(1, false, &[124, 133, 1]), &[]).unwrap());
        assert!(a.packet(&packet(2, true, &[124, 69, 2]), &[]).unwrap());
        assert_eq!(a.unit, [0, 0, 0, 1, 101, 1, 2]);
        a.unit.clear();
        assert!(!a.packet(&packet(4, true, &[65, 9]), &[]).unwrap());
        assert!(
            a.packet(&packet(5, true, &[24, 0, 2, 101, 1, 0, 1, 65]), &[])
                .unwrap()
        );
        assert!(a.packet(&packet(6, true, &[24, 0, 10, 1]), &[]).is_err());
        assert!(a.packet(&[0; 10], &[]).is_err());
    }
    #[test]
    #[ignore = "explicit opt-in, local paired cameras only"]
    fn live_view() {
        assert_eq!(std::env::var("BW_LIVE").as_deref(), Ok("1"));
        let mut app = App::new(std::ptr::null_mut(), store::load().unwrap());
        assert!(!app.cfg.devices.is_empty());
        let mut failures = 0;
        for i in 0..app.cfg.devices.len() {
            assert!(app.video.is_none());
            let t = Instant::now();
            app.act(Action::Go(Page::Camera(i)));
            let session = app.video.as_ref().unwrap();
            let weak = Arc::downgrade(&session.0);
            let mut prev = None;
            let mut frames = 0;
            let mut elapsed = None;
            loop {
                if t.elapsed().as_secs() > 45 {
                    eprintln!("Timeout");
                    failures += 1;
                    break;
                }
                match session.view() {
                    View::Live(frame) => {
                        if prev.as_ref().is_none_or(|f| !Arc::ptr_eq(f, &frame)) {
                            frames += 1;
                            if frames == 1 {
                                eprintln!(
                                    "device {} first frame {}x{} at {:?}, {} pixels",
                                    i + 1,
                                    frame.width,
                                    frame.height,
                                    t.elapsed(),
                                    frame.pixels.len()
                                );
                                elapsed = Some(Instant::now());
                            }
                            prev = Some(frame);
                        }
                        if frames >= 3
                            && elapsed.unwrap().elapsed().as_secs() >= if i == 0 { 22 } else { 2 }
                        {
                            break;
                        }
                    }
                    View::Error(msg) => {
                        eprintln!("device {} {msg}", i + 1);
                        failures += 1;
                        break;
                    }
                    _ => {}
                }
                thread::sleep(Duration::from_millis(20));
            }
            let end = Instant::now();
            match i {
                0 => app.act(Action::Back),
                1 => app.act(Action::Hide),
                _ => app.act(Action::Go(Page::Home)),
            }
            assert!(app.video.is_none());
            while weak.strong_count() > 0 && end.elapsed().as_secs() < 3 {
                thread::sleep(Duration::from_millis(5))
            }
            eprintln!(
                "device {}: {frames} frames, released in {:?}",
                i + 1,
                end.elapsed()
            );
            assert_eq!(weak.strong_count(), 0);
        }
        unsafe {
            windows_sys::Win32::Graphics::Gdi::DeleteObject(app.edit_brush);
        }
        assert_eq!(failures, 0);
    }
}
