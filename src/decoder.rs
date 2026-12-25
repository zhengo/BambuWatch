//! H.264 -> NV12 using Windows' synchronous decoder, on the viewer thread only.
use std::{
    mem::ManuallyDrop,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    Win32::{Media::MediaFoundation::*, System::Com::*},
    core::{Error, Result},
};
use windows_sys::{
    Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::w,
};

pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

// The transform and its samples must be released before MFShutdown and CoUninitialize.
struct Runtime;
impl Runtime {
    fn start() -> Result<Self> {
        unsafe {
            // mfplat.dll is delay-loaded so Windows N can still run the tray monitor.
            let module = LoadLibraryExW(
                w!("mfplat.dll"),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return Err(Error::from_thread());
            }
            let result = CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .and_then(|_| {
                    MFStartup(MF_VERSION, MFSTARTUP_LITE).inspect_err(|_| CoUninitialize())
                });
            FreeLibrary(module);
            result.map(|_| Self)
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

struct Output {
    sample: IMFSample,
    width: usize,
    height: usize,
    stride: usize,
    visible_height: usize,
}
fn sample(size: u32) -> Result<IMFSample> {
    unsafe {
        let s = MFCreateSample()?;
        s.AddBuffer(&MFCreateMemoryBuffer(size)?)?;
        Ok(s)
    }
}
impl Output {
    fn configure(mft: &IMFTransform) -> Result<Self> {
        unsafe {
            for i in 0..32 {
                let mt = mft.GetOutputAvailableType(0, i)?;
                if mt.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                    continue;
                }
                mft.SetOutputType(0, &mt, 0)?;
                let packed = mt.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let width = (packed >> 32) as usize;
                let height = packed as u32 as usize;
                let stride = mt.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width as u32) as usize;
                let size = mft.GetOutputStreamInfo(0)?.cbSize;
                if !(2..=4096).contains(&width)
                    || !(2..=2304).contains(&height)
                    || !(width..=8192).contains(&stride)
                    || size > 32 * 1024 * 1024
                {
                    break;
                }
                // The last H.264 macroblock can contain padding (1088 vs 1080).
                let mut aperture = [0u8; size_of::<MFVideoArea>()];
                let visible_height = if mt
                    .GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut aperture, None)
                    .is_ok()
                {
                    let rect = aperture.as_ptr().cast::<MFVideoArea>().read_unaligned();
                    (rect.Area.cy as usize).clamp(2, height)
                } else {
                    height
                };
                return Ok(Self {
                    sample: sample(size)?,
                    width,
                    height,
                    stride,
                    visible_height,
                });
            }
            Err(MF_E_INVALIDMEDIATYPE.into())
        }
    }
    fn read(&self, s: &IMFSample, mode: DisplayMode) -> Result<Frame> {
        unsafe {
            let buf = s.GetBufferByIndex(0)?;
            let mut data = ptr::null_mut();
            let mut len = 0;
            buf.Lock(&mut data, None, Some(&mut len))?;
            let frame = if !data.is_null()
                && len as usize >= self.stride * (self.height + self.height.div_ceil(2))
            {
                let bytes = std::slice::from_raw_parts(data, len as usize);
                Some(nv12(
                    bytes,
                    self.width,
                    self.visible_height,
                    self.stride,
                    self.height,
                    mode,
                ))
            } else {
                None
            };
            buf.Unlock()?;
            frame.ok_or_else(|| MF_E_INVALIDMEDIATYPE.into())
        }
    }
}
// Keep the decoder in sync when changing layout, only sampling RGB as needed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Panel,
    Tile,
    Compact,
    Full,
    Hidden,
}
impl DisplayMode {
    fn interval(self) -> Duration {
        Duration::from_millis(match self {
            Self::Panel => 80,
            Self::Tile => 125,
            Self::Compact => 180,
            Self::Full => 66,
            Self::Hidden => 1500,
        })
    }
}
fn nv12(
    b: &[u8],
    w: usize,
    h: usize,
    stride: usize,
    coded_height: usize,
    mode: DisplayMode,
) -> Frame {
    let (max_w, max_h) = match mode {
        DisplayMode::Panel => (728, 472),
        DisplayMode::Tile => (960, 540),
        DisplayMode::Compact => (512, 288),
        DisplayMode::Full => (1920, 1080),
        DisplayMode::Hidden => (320, 180),
    };
    let width = w.min(max_w).min((max_h * w / h).max(1));
    let height = (h * width / w).clamp(1, max_h);
    let mut pixels = Vec::with_capacity(width * height);
    let channel = |x: i32| ((x + 128) >> 8).clamp(0, 255) as u32;
    for row in 0..height {
        let y = row * h / height;
        let chroma = (coded_height + y / 2) * stride;
        for col in 0..width {
            let x = col * w / width;
            let uv = chroma + (x.min(w - 2) & !1);
            let l = 298 * (b[y * stride + x] as i32 - 16);
            let u = b[uv] as i32 - 128;
            let v = b[uv + 1] as i32 - 128;
            pixels.push(
                channel(l + 409 * v) << 16
                    | channel(l - 100 * u - 208 * v) << 8
                    | channel(l + 516 * u),
            );
        }
    }
    Frame {
        width,
        height,
        pixels,
    }
}

pub struct Decoder {
    mft: IMFTransform,
    output: Output,
    clock: i64,
    last: Option<Instant>,
    _runtime: Runtime,
}
impl Decoder {
    pub fn new() -> Result<Self> {
        let runtime = Runtime::start()?;
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&CMSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            let mt = MFCreateMediaType()?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            // Provisional dimensions. The decoder reports the true size from the first SPS.
            mt.SetUINT64(&MF_MT_FRAME_SIZE, (1280u64 << 32) | 720)?;
            mt.SetUINT64(&MF_MT_FRAME_RATE, (30u64 << 32) | 1)?;
            mft.SetInputType(0, &mt, 0)?;
            let output = Output::configure(&mft)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                mft,
                output,
                clock: 0,
                last: None,
                _runtime: runtime,
            })
        }
    }
    pub fn push(&mut self, unit: &[u8], mode: DisplayMode) -> Result<Option<Frame>> {
        unsafe {
            let s = sample(unit.len() as u32)?;
            let buf = s.GetBufferByIndex(0)?;
            let mut data = ptr::null_mut();
            buf.Lock(&mut data, None, None)?;
            ptr::copy_nonoverlapping(unit.as_ptr(), data, unit.len());
            buf.Unlock()?;
            buf.SetCurrentLength(unit.len() as u32)?;
            s.SetSampleTime(self.clock)?;
            s.SetSampleDuration(333333)?;
            self.clock += 333333;
            self.mft.ProcessInput(0, &s, 0)?;
            let mut frame = None;
            loop {
                // ProcessOutput appends to the current buffer. Reset it on every reuse.
                self.output
                    .sample
                    .GetBufferByIndex(0)?
                    .SetCurrentLength(0)?;
                let mut out = MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(Some(self.output.sample.clone())),
                    ..Default::default()
                };
                let res = self
                    .mft
                    .ProcessOutput(0, std::slice::from_mut(&mut out), &mut 0);
                let received = ManuallyDrop::take(&mut out.pSample);
                drop(ManuallyDrop::take(&mut out.pEvents));
                match res {
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(frame),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.output = Output::configure(&self.mft)?
                    }
                    Err(e) => return Err(e),
                    Ok(()) => {
                        if let Some(sample) = received
                            && self.last.is_none_or(|t| t.elapsed() >= mode.interval())
                        {
                            frame = Some(self.output.read(&sample, mode)?);
                            self.last = Some(Instant::now());
                        }
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grayscale_and_stride() {
        assert_eq!(
            nv12(
                &[16, 235, 0, 0, 235, 16, 0, 0, 128, 128, 0, 0],
                2,
                2,
                4,
                2,
                DisplayMode::Panel
            )
            .pixels,
            [0, 0xffffff, 0xffffff, 0]
        )
    }
    #[test]
    #[ignore = "requires Windows Media Foundation"]
    fn create_decoder() {
        Decoder::new().unwrap();
    }
}
