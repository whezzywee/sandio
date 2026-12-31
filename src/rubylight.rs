// SPDX-License-Identifier: GPL-3.0-only
//! Adapted from RamazanKara/Rubylight v7.9.7 (see THIRD-PARTY.md).
//! Sandio uses DXGI for the primary display, Windows Graphics Capture for other sources,, GPU encoding or CPU readback and ordinary desktop input.
use anyhow::{Context, Result, bail, ensure};
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::Interface,
};
struct Device {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}
pub struct Duplication {
    gpu: Device,
    duplicate: Option<IDXGIOutputDuplication>,
    capture: Option<crate::sources::Capture>,
    staging: Option<ID3D11Texture2D>,
    frame_owned: bool,
    first: bool,
}
impl Duplication {
    #[cfg(test)]
    pub fn test_device(&self) -> &ID3D11Device {
        &self.gpu.device
    }
    pub fn new() -> Result<Self> {
        // The duplication device must be created on the adapter owning the primary monitor.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for index in 0..16 {
                let Ok(adapter) = factory.EnumAdapters1(index) else {
                    break;
                };
                for i in 0..32 {
                    let Ok(output) = adapter.EnumOutputs(i) else {
                        break;
                    };
                    let desc = output.GetDesc()?;
                    if !desc.AttachedToDesktop.as_bool()
                        || desc.DesktopCoordinates.left != 0
                        || desc.DesktopCoordinates.top != 0
                    {
                        continue;
                    }
                    duplication_upright(desc.Rotation, "Primary display")?;
                    let (mut device, mut context) = (None, None);
                    let adapter: IDXGIAdapter = adapter.cast()?;
                    D3D11CreateDevice(
                        &adapter,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )?;
                    let gpu = Device {
                        device: device.context("D3D11 device missing")?,
                        context: context.context("D3D11 context missing")?,
                    };
                    let duplicate = output
                        .cast::<IDXGIOutput1>()?
                        .DuplicateOutput(&gpu.device)?;
                    return Ok(Self {
                        gpu,
                        duplicate: Some(duplicate),
                        capture: None,
                        staging: None,
                        frame_owned: false,
                        first: true,
                    });
                }
            }
        }
        bail!("No active primary display")
    }
    pub fn open(target: crate::sources::Target) -> Result<Self> {
        Self::start(target, false)
    }
    /// Always use WGC here. The live stream may already own desktop duplication.
    pub fn peek(target: crate::sources::Target) -> Result<Self> {
        Self::start(target, true)
    }
    pub fn outlined(&self) -> bool {
        self.capture.as_ref().is_some_and(|c| c.outlined)
    }
    fn start(target: crate::sources::Target, quiet: bool) -> Result<Self> {
        if !quiet && target == crate::sources::Target::Primary {
            return Self::new();
        }
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let gpu = Device {
            device: device.context("D3D11 device missing")?,
            context: context.context("D3D11 context missing")?,
        };
        let capture = Some(crate::sources::Capture::open(target, &gpu.device, quiet)?);
        Ok(Self {
            gpu,
            duplicate: None,
            capture,
            staging: None,
            frame_owned: false,
            first: true,
        })
    }
    /// Copies the newest desktop image into `buf` (BGRA, tightly packed) and
    /// returns its size, or `None` when nothing changed within the timeout.
    pub fn next_into(&mut self, buf: &mut Vec<u8>, timeout_ms: u32) -> Result<Option<(u32, u32)>> {
        self.read_into(buf, timeout_ms, false)
    }
    pub fn preview(&mut self) -> Result<Option<image::RgbaImage>> {
        let mut pixels = Vec::new();
        let Some((w, h)) = self.read_into(&mut pixels, 120, true)? else {
            return Ok(None);
        };
        Ok(image::RgbaImage::from_raw(w, h, pixels))
    }
    fn read_into(
        &mut self,
        buf: &mut Vec<u8>,
        timeout_ms: u32,
        thumbnail: bool,
    ) -> Result<Option<(u32, u32)>> {
        let Some(texture) = self.surface(timeout_ms)? else {
            return Ok(None);
        };
        let size = read_texture(&self.gpu, &texture, &mut self.staging, buf, thumbnail)?;
        // The staging readback has completed. Return the surface now so
        // DXGI can prepare the next desktop while we encode these pixels.
        self.release_frame()?;
        self.first = false;
        Ok(Some(size))
    }
    pub fn surface(&mut self, timeout: u32) -> Result<Option<ID3D11Texture2D>> {
        if let Some(c) = &mut self.capture {
            return c.surface(timeout);
        }
        // A separate hardware pointer can wake DXGI many times between presents.
        // Drain those notifications within this frame's budget instead of spending
        // one whole video interval on each mouse move.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout.into());
        let mut remaining = timeout;
        loop {
            let Some((info, resource)) = self.acquire_frame(remaining)? else {
                return Ok(None);
            };
            if info.LastPresentTime != 0 || (self.first && info.AccumulatedFrames > 0) {
                self.first = false;
                return Ok(Some(resource.context("missing desktop texture")?.cast()?));
            }
            drop(resource);
            self.release_frame()?;
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            remaining = (left.as_micros().div_ceil(1000) as u32).max(1);
        }
    }
    pub fn release_frame(&mut self) -> Result<()> {
        if let Some(c) = &mut self.capture {
            return c.release();
        }
        if std::mem::replace(&mut self.frame_owned, false) {
            // SAFETY: `frame_owned` was set, so this duplication holds an acquired frame that has
            // not been released.
            unsafe {
                self.duplicate.as_ref().unwrap().ReleaseFrame()?;
            }
        }
        Ok(())
    }
    fn acquire_frame(
        &mut self,
        timeout_ms: u32,
    ) -> Result<Option<(DXGI_OUTDUPL_FRAME_INFO, Option<IDXGIResource>)>> {
        // Also release any skipped frame that did not reach readback.
        self.release_frame()?;
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: `duplicate` is live, the previous frame was released above, and both
        // out-parameters are live locals.
        match unsafe {
            self.duplicate
                .as_ref()
                .unwrap()
                .AcquireNextFrame(timeout_ms, &mut info, &mut resource)
        } {
            Ok(()) => {
                self.frame_owned = true;
                Ok(Some((info, resource)))
            }
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for Duplication {
    fn drop(&mut self) {
        let _ = self.release_frame();
    }
}

/// Desktop Duplication hands a turned display's frames over as the display
/// scans them out, sideways or upside down for the stream, so it refuses one
/// rather than stream it so. Windows Graphics Capture captures it upright.
pub(super) fn duplication_upright(rotation: DXGI_MODE_ROTATION, output: &str) -> Result<()> {
    if matches!(
        rotation,
        DXGI_MODE_ROTATION_UNSPECIFIED | DXGI_MODE_ROTATION_IDENTITY
    ) {
        return Ok(());
    }
    bail!(
        "{output} is turned in Windows, and Desktop Duplication would stream it sideways. Turn the display upright"
    )
}

fn read_texture(
    gpu: &Device,
    texture: &ID3D11Texture2D,
    staging: &mut Option<ID3D11Texture2D>,
    bytes: &mut Vec<u8>,
    thumbnail: bool,
) -> Result<(u32, u32)> {
    // SAFETY: `stage` matches `texture`'s size and format, and each row read stays inside the
    // `RowPitch * Height` mapped bytes until Unmap below.
    unsafe {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        ensure!(
            desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM,
            "Expected BGRA desktop"
        );
        let mut needs = true;
        if let Some(old) = staging {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            old.GetDesc(&mut d);
            needs = d.Width != desc.Width || d.Height != desc.Height || d.Format != desc.Format;
        }
        if needs {
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut created = None;
            gpu.device
                .CreateTexture2D(&desc, None, Some(&mut created))?;
            *staging = created;
        }
        let stage = staging.as_ref().unwrap();
        gpu.context.CopyResource(stage, texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        gpu.context
            .Map(stage, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let stride = (desc.Width as usize) * 4;
        if thumbnail {
            // Sample the mapped surface directly. Only a small BGRA image
            // is allocated on the CPU, even with a 4K source.
            let scale = (desc.Width as f64 / 480.)
                .max(desc.Height as f64 / 270.)
                .max(1.);
            let w = ((desc.Width as f64 / scale).round() as usize).max(1);
            let h = ((desc.Height as f64 / scale).round() as usize).max(1);
            bytes.reserve(w * h * 4);
            for y in 0..h {
                let src_y = (2 * y + 1) * desc.Height as usize / (2 * h);
                let row = std::slice::from_raw_parts(
                    (mapped.pData as *const u8).add(src_y * mapped.RowPitch as usize),
                    stride,
                );
                for x in 0..w {
                    let src_x = (2 * x + 1) * desc.Width as usize / (2 * w) * 4;
                    bytes.extend_from_slice(&[row[src_x], row[src_x + 1], row[src_x + 2], 255]);
                }
            }
            gpu.context.Unmap(stage, 0);
            return Ok((w as u32, h as u32));
        }
        bytes.resize(stride * desc.Height as usize, 0);
        for y in 0..desc.Height as usize {
            std::ptr::copy_nonoverlapping(
                (mapped.pData as *const u8).add(y * mapped.RowPitch as usize),
                bytes.as_mut_ptr().add(y * stride),
                stride,
            );
        }
        gpu.context.Unmap(stage, 0);
        Ok((desc.Width, desc.Height))
    }
}

pub struct Injector {
    held: [bool; 3],
}
impl Injector {
    pub(super) fn key(key: u16, down: bool, unicode: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(if unicode { 0 } else { key }),
                    wScan: if unicode { key } else { 0 },
                    dwFlags: (if down {
                        KEYBD_EVENT_FLAGS(0)
                    } else {
                        KEYEVENTF_KEYUP
                    }) | if unicode {
                        KEYEVENTF_UNICODE
                    } else if legacy_extended_key(key) {
                        KEYEVENTF_EXTENDEDKEY
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    ..Default::default()
                },
            },
        }
    }

    pub(super) fn mouse(dx: i32, dy: i32, data: u32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    }
    pub(super) fn button(button: u8, down: bool) -> INPUT {
        let flag = match (button, down) {
            (1, true) => MOUSEEVENTF_LEFTDOWN,
            (1, false) => MOUSEEVENTF_LEFTUP,
            (2, true) => MOUSEEVENTF_MIDDLEDOWN,
            (2, false) => MOUSEEVENTF_MIDDLEUP,
            (3, true) => MOUSEEVENTF_RIGHTDOWN,
            (3, false) => MOUSEEVENTF_RIGHTUP,
            (_, true) => MOUSEEVENTF_XDOWN,
            (_, false) => MOUSEEVENTF_XUP,
        };
        Self::mouse(
            0,
            0,
            if button >= 4 {
                u32::from(button - 3)
            } else {
                0
            },
            flag,
        )
    }
}
fn legacy_extended_key(key: u16) -> bool {
    // Older/non-Windows clients do not mark these VKs extended. Without E0, media
    // scans become letter keys, browser scans become function keys, and NumLock
    // (0x90, scan 0x45) becomes Pause/Break on `SendInput`.
    matches!(
        key,
        0x21..=0x28 | 0x2c..=0x2e | 0x5b | 0x5c | 0x5d | 0x6f | 0x90 | 0xa3 | 0xa5..=0xb7
    )
}

// Sandio uses taps for text and shortcuts, with no remote system / desktop switching.
// Mouse buttons are tracked so revocation, disconnection and focus loss release a drag.
impl Injector {
    pub fn new() -> Self {
        Self { held: [false; 3] }
    }
    fn send(inputs: &[INPUT]) -> bool {
        // SAFETY: all entries were initialized by the constructors above.
        unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) as usize == inputs.len() }
    }
    pub fn input(&mut self, event: crate::screen::Input) {
        use crate::screen::Input::*;
        match event {
            Move(x, y) => {
                Self::send(&[Self::mouse(
                    x.into(),
                    y.into(),
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
                )]);
            }
            Button(b @ 1..=3, down) => {
                let held = &mut self.held[(b - 1) as usize];
                if *held != down && Self::send(&[Self::button(b, down)]) {
                    *held = down;
                }
            }
            Button(..) => {}
            Wheel(up) => {
                Self::send(&[Self::mouse(
                    0,
                    0,
                    if up { 120 } else { (-120i32) as u32 },
                    MOUSEEVENTF_WHEEL,
                )]);
            }
            Text(c) if !c.is_control() => {
                let mut buf = [0; 2];
                for &v in c.encode_utf16(&mut buf).iter() {
                    Self::send(&[Self::key(v, true, true), Self::key(v, false, true)]);
                }
            }
            Key(v, ctrl, shift) if matches!(v,8|9|13|27|32..=40|45|46|48..=57|65..=90) => {
                let mut steps = Vec::with_capacity(6);
                if ctrl {
                    steps.push(Self::key(17, true, false));
                }
                if shift {
                    steps.push(Self::key(16, true, false));
                }
                steps.extend([Self::key(v, true, false), Self::key(v, false, false)]);
                if shift {
                    steps.push(Self::key(16, false, false));
                }
                if ctrl {
                    steps.push(Self::key(17, false, false));
                }
                if !Self::send(&steps) {
                    Self::send(&steps[steps.len() / 2..]);
                }
            }
            _ => {}
        }
    }
}
impl Drop for Injector {
    fn drop(&mut self) {
        for b in 1..=3 {
            self.input(crate::screen::Input::Button(b, false));
        }
    }
}

// The hotkey only exists for the duration of an approved screen session.
pub struct StopKey;
impl StopKey {
    pub fn register() -> Result<Self> {
        unsafe {
            RegisterHotKey(None, 1, MOD_NOREPEAT, VK_F8.0.into())?;
        }
        Ok(Self)
    }
    pub fn pressed(&self) -> bool {
        let mut message = MSG::default();
        unsafe { PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() }
    }
}
impl Drop for StopKey {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(None, 1);
        }
    }
}
/// Primary display size in physical pixels (the app is per-monitor DPI aware).
pub fn primary_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}
pub fn cursor() -> Option<(i32, i32)> {
    let mut info = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetCursorInfo(&mut info).ok()?;
    }
    (info.flags == CURSOR_SHOWING).then_some((info.ptScreenPos.x, info.ptScreenPos.y))
}

/// Check only our thread's own desktop. Never open or switch to another desktop.
/// An inactive or inaccessible desktop must not capture or receive remote input.
pub fn desktop_active() -> bool {
    use windows::Win32::{
        Foundation::HANDLE,
        System::{StationsAndDesktops::*, Threading::GetCurrentThreadId},
    };
    let mut active = 0i32;
    // SAFETY: GetThreadDesktop returns a borrowed handle. UOI_IO writes one BOOL.
    unsafe {
        let Ok(desktop) = GetThreadDesktop(GetCurrentThreadId()) else {
            return false;
        };
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_IO,
            Some((&raw mut active).cast()),
            4,
            None,
        )
        .is_ok()
            && active != 0
    }
}
