//! Makes the whole interface larger or smaller. Windows already tells a window when it
//! moves to a denser screen; the same message with our own number does the rest.
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::*,
        System::Threading::GetCurrentThreadId,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::w,
};

pub const CHOICES: [u16; 5] = [100, 110, 125, 150, 175];

/// Our main window, by the thread that owns it. Another Sandio may be open next to it.
pub fn find() -> Option<isize> {
    let mut last = None;
    // SAFETY: only searches top-level windows.
    unsafe {
        loop {
            let hwnd = FindWindowExW(None, last, None, w!("Sandio")).ok()?;
            if GetWindowThreadProcessId(hwnd, None) == GetCurrentThreadId() {
                return Some(hwnd.0 as isize);
            }
            last = Some(hwnd);
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Screen {
    dpi: u32,
    /// The free area in Windows' own units.
    size: (f32, f32),
}
fn area(hwnd: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has its size and lives through the call.
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info.rcWork
}
pub fn screen(hwnd: isize) -> Screen {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: a stale handle returns zero.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let r = area(hwnd);
    let n = dpi as f32 / 96.;
    Screen {
        dpi,
        size: ((r.right - r.left) as f32 / n, (r.bottom - r.top) as f32 / n),
    }
}
impl Screen {
    /// Text that is comfortable on a normal screen is tiny on a 1440p one at 100%.
    pub fn automatic(&self) -> u16 {
        let best = match self.size.1 {
            h if h >= 1900. => 150,
            h if h >= 1300. => 125,
            _ => 100,
        };
        if self.fits(best) { best } else { 100 }
    }
    /// The smallest window still has to fit on the screen.
    pub fn fits(&self, percent: u16) -> bool {
        let n = f32::from(percent) / 100.;
        percent <= 100 || (940. * n <= self.size.0 && 630. * n <= self.size.1)
    }
    pub fn dpi(&self, percent: u16) -> u16 {
        let percent = match percent {
            0 => self.automatic(),
            n if self.fits(n) => n.clamp(100, 175),
            _ => 100,
        };
        (self.dpi as f32 * f32::from(percent) / 100.).round() as u16
    }
}
/// Never call this while the window is drawing: it answers before this returns.
pub fn apply(hwnd: isize, dpi: u16, from: f32) {
    let hwnd = HWND(hwnd as *mut _);
    let mut r = RECT::default();
    // SAFETY: the rectangle outlives the synchronous message.
    unsafe {
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let grow = f32::from(dpi) / 96. / from.max(0.5);
        let a = area(hwnd);
        let fit = |low: i32, high: i32, min: i32, max: i32| {
            let n = (((high - low) as f32 * grow).round() as i32).min(max - min);
            let at = ((low + high - n) / 2).clamp(min, max - n);
            (at, at + n)
        };
        (r.left, r.right) = fit(r.left, r.right, a.left, a.right);
        (r.top, r.bottom) = fit(r.top, r.bottom, a.top, a.bottom);
        let both = usize::from(dpi) | usize::from(dpi) << 16;
        SendMessageW(
            hwnd,
            WM_DPICHANGED,
            Some(WPARAM(both)),
            Some(LPARAM(&raw const r as isize)),
        );
    }
}

#[cfg(test)]
#[test]
fn picks_a_size_that_fits() {
    let at = |dpi, w, h| Screen { dpi, size: (w, h) };
    // 1080p, 1440p and 4K at Windows' 100%, and 4K at 150%.
    assert_eq!(at(96, 1920., 1040.).dpi(0), 96);
    assert_eq!(at(96, 2560., 1400.).dpi(0), 120);
    assert_eq!(at(96, 3840., 2120.).dpi(0), 144);
    assert_eq!(at(144, 2560., 1392.).dpi(0), 180);
    assert_eq!(at(96, 2560., 1400.).dpi(110), 106);
    // A laptop screen can't hold the smallest window at 175%.
    assert_eq!(at(120, 1536., 824.).dpi(175), 120);
}
