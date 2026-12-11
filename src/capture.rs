//! Freeze the monitor under the cursor and list its visible windows.
//! Windows: xcap. Linux (KDE Plasma): KWin over D-Bus, see `linux::kwin`.

use image::RgbaImage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Region,
    Fullscreen,
    Window,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Region => "region",
            Mode::Fullscreen => "fullscreen",
            Mode::Window => "window",
        }
    }

    pub fn from_name(s: &str) -> Option<Mode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "region" => Some(Mode::Region),
            "fullscreen" => Some(Mode::Fullscreen),
            "window" => Some(Mode::Window),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x as f32 && y >= self.y as f32 && x < (self.x + self.w as i32) as f32 && y < (self.y + self.h as i32) as f32
    }

    /// Intersection with `0,0,w,h`; None if empty.
    pub fn clip(&self, w: u32, h: u32) -> Option<Rect> {
        let x0 = self.x.max(0);
        let y0 = self.y.max(0);
        let x1 = (self.x + self.w as i32).min(w as i32);
        let y1 = (self.y + self.h as i32).min(h as i32);
        (x1 > x0 && y1 > y0).then(|| Rect { x: x0, y: y0, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
    }
}

pub struct Shot {
    pub image: RgbaImage,
    /// Top-left of the monitor in the coordinates the overlay window is placed in
    /// (Windows: virtual-desktop physical pixels; Linux: X11 root coordinates).
    pub origin: (i32, i32),
    pub scale_factor: f32,
    /// Visible top-level windows, topmost first, in image-local pixels, clipped to the image.
    pub windows: Vec<Rect>,
    /// HWND of each entry in `windows` (Windows only; 0 elsewhere).
    pub window_ids: Vec<isize>,
}

#[cfg(windows)]
fn cursor() -> (i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

#[cfg(target_os = "linux")]
pub use crate::linux::kwin::grab;

/// Freeze the monitor under the cursor.
#[cfg(windows)]
pub fn grab() -> Result<Shot, String> {
    let (cx, cy) = cursor();
    let mon = xcap::Monitor::from_point(cx, cy)
        .or_else(|_| xcap::Monitor::all().map_err(|e| e.to_string()).and_then(|m| m.into_iter().next().ok_or("no monitors".to_string())))
        .map_err(|e| e.to_string())?;
    let image = mon.capture_image().map_err(|e| e.to_string())?;
    let origin = (mon.x().map_err(|e| e.to_string())?, mon.y().map_err(|e| e.to_string())?);
    let scale_factor = mon.scale_factor().unwrap_or(1.0);

    let mut windows = Vec::new();
    let mut window_ids = Vec::new();
    if let Ok(all) = xcap::Window::all() {
        for w in all {
            if w.is_minimized().unwrap_or(true) {
                continue;
            }
            let (Ok(x), Ok(y), Ok(ww), Ok(wh)) = (w.x(), w.y(), w.width(), w.height()) else { continue };
            let local = Rect { x: x - origin.0, y: y - origin.1, w: ww, h: wh };
            if let Some(r) = local.clip(image.width(), image.height()) {
                windows.push(r);
                window_ids.push(w.id().unwrap_or(0) as isize);
            }
        }
    }
    Ok(Shot { image, origin, scale_factor, windows, window_ids })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_cuts_to_image() {
        let r = Rect { x: -8, y: -8, w: 108, h: 58 };
        assert_eq!(r.clip(100, 50), Some(Rect { x: 0, y: 0, w: 100, h: 50 }));
        assert_eq!(Rect { x: 200, y: 0, w: 10, h: 10 }.clip(100, 50), None);
    }

    #[test]
    fn contains_half_open() {
        let r = Rect { x: 10, y: 10, w: 10, h: 10 };
        assert!(r.contains(10.0, 10.0));
        assert!(!r.contains(20.0, 15.0));
    }

    #[test]
    #[ignore = "needs a real desktop"]
    fn grab_smoke() {
        crate::platform::init();
        let s = grab().unwrap();
        assert!(s.image.width() > 0 && s.image.height() > 0);
        println!("{}x{} windows={}", s.image.width(), s.image.height(), s.windows.len());
    }
}
