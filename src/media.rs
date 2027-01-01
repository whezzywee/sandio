//! Each native object lives on the capture/decoder thread that created it.
use crate::screen::{self, Canvas, Quality};
use anyhow::{Result, ensure};
use std::{ffi::c_void, ptr};
use windows::{Win32::Graphics::Direct3D11::*, core::Interface};

type Obj = *mut c_void;
unsafe extern "C" {
    fn gpu_open(out: *mut Obj, texture: Obj, w: u32, h: u32, fps: u32, bps: u32) -> i32;
    fn gpu_encode(
        enc: Obj,
        texture: Obj,
        key: i32,
        data: *mut u8,
        capacity: u32,
        len: *mut u32,
    ) -> i32;
    fn gpu_close(enc: Obj);
    fn gpu_rate(enc: Obj, bps: u32) -> i32;
    fn video_open(out: *mut Obj, w: u32, h: u32, gpu: i32) -> i32;
    fn video_read(dec: Obj, data: *const u8, len: u32, nv12: *mut u8) -> i32;
    fn video_close(dec: Obj);
    pub fn clip_read(
        path: *const u16,
        user: Obj,
        callback: extern "C" fn(Obj, *const u8, u32, u32, i64) -> i32,
    ) -> i32;
}
pub struct Encoder {
    encoder: Obj,
    pub level: usize,
    pub bitrate: u32,

    pub size: (usize, usize),
    buf: Vec<u8>,
}
impl Encoder {
    pub fn new(tex: &ID3D11Texture2D, quality: Quality, bps: u32, level: usize) -> Result<Self> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: duplication retains the acquired surface throughout this call.
        unsafe { tex.GetDesc(&mut desc) };
        let source = (desc.Width as usize, desc.Height as usize);
        let (w, h) = screen::fit_level(source.0, source.1, quality.preset, level);
        // App windows often have odd client sizes. Scale to the closest
        // smaller even dimensions needed by NV12 instead of dropping to CPU.
        let (w, h) = (w & !1, h & !1);
        ensure!(w >= 2 && h >= 2);
        let mut encoder = ptr::null_mut();
        let rc = unsafe {
            gpu_open(
                &mut encoder,
                tex.as_raw(),
                w as u32,
                h as u32,
                quality.fps,
                bps,
            )
        };
        ensure!(rc == 0, "NVENC startup {rc:x}");
        Ok(Self {
            encoder,
            level,
            bitrate: bps,
            size: (w, h),
            buf: vec![0; 4 << 20],
        })
    }
    pub fn set_rate(&mut self, bps: u32) -> bool {
        // SAFETY: the session is owned by this thread and has no outstanding encode.
        if unsafe { gpu_rate(self.encoder, bps) } != 0 {
            return false;
        }
        self.bitrate = bps;
        true
    }
    pub fn frame(&mut self, tex: Option<&ID3D11Texture2D>, key: bool) -> Result<Vec<u8>> {
        let mut len = 0;
        // SAFETY: the output is bounded by capacity and the surface stays borrowed.
        let rc = unsafe {
            gpu_encode(
                self.encoder,
                tex.map_or(ptr::null_mut(), Interface::as_raw),
                key as i32,
                self.buf.as_mut_ptr(),
                self.buf.len() as u32,
                &mut len,
            )
        };
        ensure!(rc == 0, "NVENC encode {rc:x}");
        let mut data = Vec::with_capacity(len as usize + 6);
        data.extend([2, key as u8]);
        data.extend((self.size.0 as u16).to_le_bytes());
        data.extend((self.size.1 as u16).to_le_bytes());
        data.extend(&self.buf[..len as usize]);
        Ok(data)
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { gpu_close(self.encoder) }
    }
}

pub struct Decoder {
    decoder: Obj,
    pub accelerated: bool,
    requested_gpu: bool,
    nv12: Vec<u8>,
    size: (usize, usize),
}
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { video_close(self.decoder) }
    }
}
impl Decoder {
    pub fn read(state: &mut Option<Self>, packet: &[u8]) -> Result<bool> {
        ensure!(
            packet.len() > 6 && packet.len() <= (4 << 20) + 6 && packet[0] == 2 && packet[1] <= 1
        );
        let w = u16::from_le_bytes([packet[2], packet[3]]) as usize;
        let h = u16::from_le_bytes([packet[4], packet[5]]) as usize;
        ensure!(
            (2..=3840).contains(&w)
                && (2..=2160).contains(&h)
                && w.is_multiple_of(2)
                && h.is_multiple_of(2)
        );
        if state.as_ref().is_none_or(|s| s.size != (w, h)) {
            if packet[1] == 0 {
                return Ok(false);
            }
            let mut decoder = ptr::null_mut();
            let mut requested_gpu = true;
            let mut rc = unsafe { video_open(&mut decoder, w as u32, h as u32, 1) };
            if rc != 0 {
                requested_gpu = false;
                rc = unsafe { video_open(&mut decoder, w as u32, h as u32, 0) };
            }
            ensure!(rc == 0, "Windows decoder {rc:x}");
            *state = Some(Self {
                decoder,
                accelerated: false,
                requested_gpu,
                nv12: vec![0; w * h * 3 / 2],
                size: (w, h),
            });
        }
        let s = state.as_mut().unwrap();
        // SAFETY: native decoder validates the output format against this allocation.
        let rc = unsafe {
            video_read(
                s.decoder,
                packet[6..].as_ptr(),
                (packet.len() - 6) as u32,
                s.nv12.as_mut_ptr(),
            )
        };
        if rc == 1 {
            return Ok(false);
        }
        if rc < 0 && s.requested_gpu && packet[1] == 1 {
            // The driver can reject a format only after seeing its first SPS.
            let mut software = ptr::null_mut();
            ensure!(unsafe { video_open(&mut software, w as u32, h as u32, 0) } == 0);
            unsafe { video_close(s.decoder) };
            s.decoder = software;
            s.requested_gpu = false;
            return Self::read(state, packet);
        }
        ensure!(rc == 0 || rc == 2, "H264 decode {rc:x}");
        s.accelerated = rc == 2;
        Ok(true)
    }
    pub fn copy_to(&self, canvas: &mut Canvas) -> Result<()> {
        use yuv::*;
        let (w, h) = self.size;
        let (y, uv) = self.nv12.split_at(w * h);
        let image = YuvBiPlanarImage {
            y_plane: y,
            uv_plane: uv,
            y_stride: w as u32,
            uv_stride: w as u32,
            width: w as u32,
            height: h as u32,
        };
        canvas.w = w;
        canvas.h = h;
        canvas.px.resize(w * h * 4, 0);
        yuv_nv12_to_bgra(
            &image,
            &mut canvas.px,
            (w * 4) as u32,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )?;
        Ok(())
    }
}
