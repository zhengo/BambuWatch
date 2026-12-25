//! One D3D11 device while any camera is open. Each decoder has its own
//! device manager and one recyclable CPU-readable surface, never a frame queue.
use super::*;
use std::sync::{Arc, Mutex, Weak};
use windows::Win32::{
    Foundation::{E_FAIL, HMODULE},
    Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*, Dxgi::Common::DXGI_FORMAT_NV12},
};

fn shared_device() -> Result<Arc<ID3D11Device>> {
    static DEVICE: Mutex<Weak<ID3D11Device>> = Mutex::new(Weak::new());
    let mut slot = DEVICE.lock().unwrap();
    if let Some(d) = slot.upgrade() {
        return Ok(d);
    }
    unsafe {
        let mut dev = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
        let dev = dev.ok_or(E_FAIL)?;
        let guard = dev.cast::<ID3D11Multithread>()?;
        let _ = guard.SetMultithreadProtected(true);
        if !guard.GetMultithreadProtected().as_bool() {
            return Err(E_FAIL.into());
        }
        let device = Arc::new(dev);
        *slot = Arc::downgrade(&device);
        Ok(device)
    }
}
pub(super) struct Gpu {
    staging: Option<(u32, u32, ID3D11Texture2D)>,
    context: ID3D11DeviceContext,
    _manager: IMFDXGIDeviceManager,
    device: Arc<ID3D11Device>,
}
impl Gpu {
    pub(super) fn attach(mft: &IMFTransform) -> Result<Self> {
        unsafe {
            if mft.GetAttributes()?.GetUINT32(&MF_SA_D3D11_AWARE)? == 0 {
                return Err(E_FAIL.into());
            }
            let device = shared_device()?;
            let context = device.GetImmediateContext()?;
            let (mut token, mut mgr) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr = mgr.ok_or(E_FAIL)?;
            mgr.ResetDevice(device.as_ref(), token)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr.as_raw() as usize)?;
            Ok(Self {
                staging: None,
                context,
                _manager: mgr,
                device,
            })
        }
    }
    pub(super) fn read(
        &mut self,
        s: &IMFSample,
        output: &Output,
        mode: DisplayMode,
        spare: Vec<u32>,
    ) -> Result<Frame> {
        unsafe {
            let surface = s.GetBufferByIndex(0)?.cast::<IMFDXGIBuffer>()?;
            let mut raw = ptr::null_mut();
            surface.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            if raw.is_null() {
                return Err(E_FAIL.into());
            }
            let tex = ID3D11Texture2D::from_raw(raw);
            let sub = surface.GetSubresourceIndex()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut d);
            if d.Format != DXGI_FORMAT_NV12
                || d.MipLevels != 1
                || sub >= d.ArraySize
                || d.SampleDesc.Count != 1
                || d.Width < output.width as u32
                || d.Height < output.visible_height as u32
                || d.Width > 8192
                || d.Height > 4096
                || d.Height % 2 != 0
            {
                return Err(E_FAIL.into());
            }
            if !matches!(self.staging,Some((w,h,_)) if w==d.Width && h==d.Height) {
                let mut staging = None;
                let desc = D3D11_TEXTURE2D_DESC {
                    ArraySize: 1,
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                    ..d
                };
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut staging))?;
                self.staging = Some((d.Width, d.Height, staging.ok_or(E_FAIL)?));
            }
            let dst = &self.staging.as_ref().unwrap().2;
            self.context
                .CopySubresourceRegion(dst, 0, 0, 0, 0, &tex, sub, None);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(dst, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            // NV12 chroma follows the padded texture height, not the visible aperture.
            let pitch = map.RowPitch as usize;
            let height = d.Height as usize;
            let frame = if !map.pData.is_null() && (d.Width as usize..=32768).contains(&pitch) {
                let bytes = std::slice::from_raw_parts(
                    map.pData.cast::<u8>(),
                    pitch * (height + height / 2),
                );
                let mut frame = nv12(
                    bytes,
                    output.width,
                    output.visible_height,
                    pitch,
                    height,
                    mode,
                    spare,
                );
                frame.gpu = true;
                Ok(frame)
            } else {
                Err(E_FAIL.into())
            };
            self.context.Unmap(dst, 0);
            frame
        }
    }
}
