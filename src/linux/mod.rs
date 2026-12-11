//! KDE Plasma backends (Wayland or X11): KWin for capture, kglobalaccel for hotkeys, X11 for
//! window placement. The tray lives in `tray.rs` next to the Windows one.

pub mod kwin;
pub mod shortcuts;
pub mod x11;

use std::sync::OnceLock;

/// The session bus, opened once and shared (zbus runs its own executor thread).
pub fn bus() -> Result<&'static zbus::blocking::Connection, String> {
    static BUS: OnceLock<Result<zbus::blocking::Connection, String>> = OnceLock::new();
    BUS.get_or_init(|| zbus::blocking::Connection::session().map_err(|e| format!("session D-Bus: {e}"))).as_ref().map_err(Clone::clone)
}
