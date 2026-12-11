//! OS glue behind one API: single instance, message boxes, opening files, and showing/hiding the
//! overlay window. `windows.rs` uses Win32; `linux.rs` targets KDE Plasma on Wayland or X11.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

/// Word for the place the tray icon lives, for user-facing text.
pub const TRAY_NAME: &str = if cfg!(windows) { "system tray" } else { "system tray (panel)" };
