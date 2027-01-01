//! Local picker identities. Titles and device handles never travel over LAN.
use anyhow::{Result, ensure};
use windows::{
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::{
            Direct3D11::{ID3D11Device, ID3D11Texture2D},
            Dwm::*,
            Gdi::*,
        },
        System::WinRT::{Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop},
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, Interface, factory},
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Target {
    #[default]
    Primary,
    Monitor(isize),
    Window {
        handle: isize,
        pid: u32,
    },
}
impl Target {
    pub fn process(self) -> Option<u32> {
        if let Self::Window { pid, .. } = self {
            Some(pid)
        } else {
            None
        }
    }
    pub fn available(self) -> bool {
        match self {
            Self::Primary => true,
            Self::Monitor(m) => monitor_info(HMONITOR(m as _)).is_some(),
            Self::Window { handle, pid } => pid != 0 && owner(HWND(handle as _)) == pid,
        }
    }
    pub fn minimized(self) -> bool {
        matches!(self, Self::Window{handle,..} if unsafe{IsIconic(HWND(handle as _)).as_bool()})
    }
}
#[derive(Clone, Debug)]
pub struct Source {
    pub target: Target,
    pub title: String,
    pub size: (i32, i32),
}
impl Default for Source {
    fn default() -> Self {
        Self {
            target: Target::Primary,
            title: "Main display".into(),
            size: crate::rubylight::primary_size(),
        }
    }
}

fn owner(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}
fn monitor_info(m: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(m, &mut info).as_bool().then_some(info) }
}
pub fn list() -> Vec<Source> {
    unsafe extern "system" fn monitor(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        if let Some(info) = monitor_info(m) {
            let out = unsafe { &mut *(data.0 as *mut Vec<Source>) };
            let r = info.rcMonitor;
            if info.dwFlags & MONITORINFOF_PRIMARY == 0 {
                out.push(Source {
                    target: Target::Monitor(m.0 as isize),
                    title: format!("Display {}", out.len() + 1),
                    size: (r.right - r.left, r.bottom - r.top),
                });
            }
        }
        true.into()
    }
    unsafe extern "system" fn window(hwnd: HWND, data: LPARAM) -> BOOL {
        let pid = owner(hwnd);
        let mut r = RECT::default();
        let mut title = [0u16; 256];
        let mut cloaked = 0u32;
        unsafe {
            if pid == 0
                || pid == std::process::id()
                || !IsWindowVisible(hwnd).as_bool()
                || hwnd == GetShellWindow()
                || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
                || GetWindowRect(hwnd, &mut r).is_err()
                || r.right <= r.left
                || r.bottom <= r.top
            {
                return true.into();
            }
            let _ =
                DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            let n = GetWindowTextW(hwnd, &mut title);
            if cloaked == 0 && n > 0 {
                let out = &mut *(data.0 as *mut Vec<Source>);
                out.push(Source {
                    target: Target::Window {
                        handle: hwnd.0 as isize,
                        pid,
                    },
                    title: String::from_utf16_lossy(&title[..n as usize]),
                    size: (r.right - r.left, r.bottom - r.top),
                });
            }
        }
        true.into()
    }
    let mut out = vec![Source::default()];
    // Both enumerations are synchronous. The callbacks only append to this vector.
    let data = LPARAM((&mut out as *mut Vec<Source>) as isize);
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(monitor), data);
        let _ = EnumWindows(Some(window), data);
    }
    out
}

// Capture one compositor surface. Never fall back to cropping desktop pixels.
pub(super) struct Capture {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    _device: IDirect3DDevice,
    _item: GraphicsCaptureItem,
    size: SizeInt32,
    ready: crossbeam_channel::Receiver<()>,
    token: i64,
    frame: Option<Direct3D11CaptureFrame>,
    /// Windows marks the captured window with a coloured outline.
    pub outlined: bool,
}
impl Capture {
    pub fn open(target: Target, gpu: &ID3D11Device, quiet: bool) -> Result<Self> {
        ensure!(target.available(), "Source closed");
        let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
        let item: GraphicsCaptureItem = unsafe {
            match target {
                Target::Window { handle, .. } => interop.CreateForWindow(HWND(handle as _))?,
                Target::Monitor(handle) => interop.CreateForMonitor(HMONITOR(handle as _))?,
                Target::Primary => interop.CreateForMonitor(MonitorFromPoint(
                    POINT::default(),
                    MONITOR_DEFAULTTOPRIMARY,
                ))?,
            }
        };
        let size = item.Size()?;
        ensure!(size.Width > 0 && size.Height > 0, "Empty capture area");
        let device: IDirect3DDevice = unsafe {
            CreateDirect3D11DeviceFromDXGIDevice(
                &gpu.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice>()?,
            )?
        }
        .cast()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?;
        let (tx, ready) = crossbeam_channel::bounded(1);
        let token =
            pool.FrameArrived(&windows::Foundation::TypedEventHandler::new(move |_, _| {
                let _ = tx.try_send(());
                Ok(())
            }))?;
        let session = pool.CreateCaptureSession(&item)?;
        // Previews go without the outline. A window that is really shared keeps it, as a sign.
        let outlined = !quiet || session.SetIsBorderRequired(false).is_err();
        session.StartCapture()?;
        Ok(Self {
            session,
            pool,
            _device: device,
            _item: item,
            size,
            ready,
            token,
            frame: None,
            outlined,
        })
    }
    pub fn release(&mut self) -> Result<()> {
        if let Some(f) = self.frame.take() {
            f.Close()?;
        }
        Ok(())
    }
    pub fn surface(&mut self, ms: u32) -> Result<Option<ID3D11Texture2D>> {
        self.release()?;
        if self
            .ready
            .recv_timeout(std::time::Duration::from_millis(ms.into()))
            .is_err()
        {
            return Ok(None);
        }
        // Drain stale frames when the app is drawing faster than the encoder.
        let mut latest = None;
        for _ in 0..2 {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => latest = Some(frame),
                Err(e)
                    if e.code().is_ok()
                        || e.code() == windows::core::HRESULT(0x80004003u32 as i32) =>
                {
                    break;
                }
                Err(e) => return Err(e.into()),
            }
        }
        let Some(frame) = latest else { return Ok(None) };
        // Reopen both capture and encoder after a resize. Don't send any uninitialized padding.
        ensure!(frame.ContentSize()? == self.size, "Window resized");
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let texture = unsafe { access.GetInterface::<ID3D11Texture2D>()? };
        self.frame = Some(frame);
        Ok(Some(texture))
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.release();
        let _ = self.pool.RemoveFrameArrived(self.token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

pub struct Runtime;
impl Runtime {
    pub fn start() -> Option<Self> {
        use windows::Win32::System::WinRT::*;
        unsafe { RoInitialize(RO_INIT_MULTITHREADED).ok().map(|_| Self) }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::WinRT::RoUninitialize() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        lan::Outbox,
        screen::{self, Canvas, Host, Preset, Viewer},
    };
    use std::{
        sync::{Arc, atomic::Ordering},
        time::{Duration, Instant},
    };
    #[test]
    fn window_identity_and_control() {
        let target = Target::Window {
            handle: 0,
            pid: 999,
        };
        assert!(!target.available());
        assert_eq!(target.process(), Some(999));
        assert_eq!(Target::Primary.process(), None);
        let host = Host::new(Preset::P720.into());
        let (hi, audio) = crossbeam_channel::bounded(1);
        let (video, _) = crossbeam_channel::bounded(1);
        host.add_viewer(Viewer {
            id: 8,
            audio: true,
            h264: false,
            synced: Arc::default(),
            slot: Arc::default(),
            out: Outbox::new(hi, video),
        });
        assert!(host.grant(Some(8)).is_some());
        host.select(target);
        assert_eq!(host.controller(), None);
        assert!(host.grant(Some(8)).is_none());
        host.audio.store(true, Ordering::Release);
        host.send_target_audio(Target::Primary, b"stale");
        assert!(audio.is_empty());
        host.select(Target::Monitor(1));
        assert!(host.grant(Some(8)).is_none());
        assert_eq!(host.viewers(), vec![8]);
    }

    #[test]
    #[ignore = "Briefly displays two synthetic test rectangles. Only captures those windows in memory."]
    fn window_capture_switch() {
        for hardware in [false, true] {
            capture_rectangles(hardware);
        }
    }
    fn capture_rectangles(hardware: bool) {
        let make = |width, style| {
            // Two overlapping rectangles with different content and dimensions.
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    windows::core::w!("STATIC"),
                    windows::core::w!("Sandio capture test"),
                    WS_POPUP | WS_VISIBLE | WINDOW_STYLE(style),
                    60,
                    60,
                    width,
                    180,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            // Force the test window to paint before opening the preview.
            unsafe {
                let _ = UpdateWindow(hwnd);
            }
            Target::Window {
                handle: hwnd.0 as isize,
                pid: std::process::id(),
            }
        };
        let close = |target| {
            if let Target::Window { handle, .. } = target {
                unsafe {
                    DestroyWindow(HWND(handle as _)).unwrap();
                }
            }
        };
        let black = make(321, 4);
        let white = make(360, 6);
        unsafe {
            let _ = DwmFlush();
        }
        // Exercise the small readback used by the picker with a covered
        // window. The white rectangle on top must never enter this preview.
        {
            let _runtime = Runtime::start();
            let mut preview = crate::rubylight::Duplication::open(black).unwrap();
            let mut image = None;
            let start = Instant::now();
            while image.is_none() && start.elapsed() < Duration::from_secs(3) {
                unsafe {
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                }
                image = preview.preview().unwrap();
            }
            let image = image.expect("Missing preview");
            let expected = unsafe { (GetSysColor(COLOR_3DDKSHADOW) >> 16) as u8 };
            assert_eq!(image.dimensions(), (321, 180));
            println!("preview center {:?}, expected {expected}", image[(160, 90)]);
            assert!(image[(160, 90)][0].abs_diff(expected) < 4);
            assert_eq!(image[(160, 90)][3], 255);
        }
        let host = Host::new(Preset::P720.into());
        host.select(black);
        let mut decoder = None;
        let mut gpu = false;
        let (hi, _) = crossbeam_channel::bounded(1);
        let (video, rx) = crossbeam_channel::bounded(1);
        host.add_viewer(Viewer {
            id: 8,
            audio: false,
            h264: hardware,
            synced: Arc::default(),
            slot: Arc::default(),
            out: Outbox::new(hi, video),
        });
        let sender = host.clone();
        let task = std::thread::spawn(move || screen::capture(&sender, |_| {}));
        let mut colors = Vec::new();
        for (source, width) in [(black, 321), (white, 360)] {
            host.select(source);
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(4) && !task.is_finished() {
                unsafe {
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                }
                if let Ok(job) = rx.recv_timeout(Duration::from_millis(10)) {
                    job.slot.busy.store(false, Ordering::Release);
                    let mut picture = Canvas::default();
                    if job.data[0] == 2 {
                        gpu = true;
                        if !crate::media::Decoder::read(&mut decoder, &job.data).unwrap() {
                            continue;
                        }
                        decoder.as_ref().unwrap().copy_to(&mut picture).unwrap();
                    } else {
                        screen::apply(&mut picture, std::slice::from_ref(job.data.as_ref()))
                            .unwrap();
                    }
                    if picture.w == if job.data[0] == 2 { width & !1 } else { width } {
                        colors.push(picture.px[(picture.h / 2 * picture.w + width / 2) * 4]);
                        break;
                    }
                }
            }
        }
        close(white);
        close(black);
        let start = Instant::now();
        while !task.is_finished() && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        host.stop.store(true, Ordering::Release);
        let result = task.join().unwrap();
        // Win32 SS_BLACKRECT uses the dark shadow system color, not literal black.
        let expected = [COLOR_3DDKSHADOW, COLOR_3DHIGHLIGHT]
            .map(|color| unsafe { (GetSysColor(color) >> 16) as u8 });
        println!(
            "Requested GPU={hardware}, actual GPU={gpu}, centers {colors:?}, system {expected:?}, closed source: {result:?}"
        );
        assert_eq!(colors.len(), 2);
        assert!(colors.iter().zip(expected).all(|(a, b)| a.abs_diff(b) < 8));
        assert!(result.unwrap_err().to_string().contains("closed"));
    }
}
