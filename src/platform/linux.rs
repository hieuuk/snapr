//! Linux (KDE Plasma) helpers with the same API as `windows.rs`.
//!
//! The windows run on X11 (XWayland under a Wayland session): Wayland does not let a client hide
//! itself, choose its position or stay on top, and the overlay needs all three.

use crate::linux::{shortcuts, x11};
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::fs::File;
use std::path::{Path, PathBuf};

/// Nothing to set up process-wide: X11 coordinates are already physical pixels.
pub fn init() {}

/// Run eframe on X11 even in a Wayland session (see the module docs).
pub fn tune_native_options(options: &mut eframe::NativeOptions) {
    options.event_loop_builder = Some(Box::new(|builder| {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11();
    }));
}

/// `$XDG_RUNTIME_DIR` (per-user, tmpfs, cleared at logout), or the temp dir as a fallback.
pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// True if this process is the first to take `name`. An exclusive `flock` on a file in the
/// runtime dir; the kernel drops it when the process exits, so a crash never leaves it stuck.
/// The file is leaked on purpose so the lock is held for the life of the process.
pub fn acquire_named(name: &str) -> bool {
    use std::os::fd::AsRawFd;
    let stem: String = name.rsplit('\\').next().unwrap_or(name).chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let path = runtime_dir().join(format!("{stem}.lock"));
    let Ok(file) = File::options().create(true).truncate(false).write(true).open(&path) else {
        // Cannot tell: better to run twice than not at all.
        return true;
    };
    let ok = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) } == 0;
    if ok {
        std::mem::forget(file);
    }
    ok
}

const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;
unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}

pub fn first_instance() -> bool {
    acquire_named("snapr-single-instance")
}

/// Held by the settings window while it is capturing a key, so the combo reaches the settings
/// window instead of firing a screenshot or another app's global shortcut. Two mechanisms:
/// a keyboard grab (Wayland: XWayland makes it a KWin shortcut inhibitor; X11: the grab itself)
/// and kglobalaccel's block switch (what KDE's recorder uses on X11).
pub struct CaptureGuard {
    grabbed: bool,
    blocked: bool,
}

impl CaptureGuard {
    pub fn new() -> CaptureGuard {
        let grabbed = x11::grab_keyboard().map_err(|e| log::warn!("cannot grab the keyboard: {e}")).is_ok();
        let blocked = shortcuts::block_all(true).map_err(|e| log::warn!("cannot pause global shortcuts: {e}")).is_ok();
        CaptureGuard { grabbed, blocked }
    }
}

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        if self.grabbed {
            x11::ungrab_keyboard();
        }
        if self.blocked {
            let _ = shortcuts::block_all(false);
        }
    }
}

/// A modal message. Release builds may have no terminal, so use a desktop dialog.
fn show(text: &str, error: bool) {
    let tries: [(&str, Vec<&str>); 2] = [
        ("kdialog", vec!["--title", "Snapr", if error { "--error" } else { "--msgbox" }, text]),
        ("zenity", vec![if error { "--error" } else { "--info" }, "--title=Snapr", "--no-markup", "--text", text]),
    ];
    for (cmd, args) in tries {
        if std::process::Command::new(cmd).args(&args).status().is_ok() {
            return;
        }
    }
    eprintln!("snapr: {text}");
}

pub fn error_box(text: &str) {
    show(text, true);
}

pub fn info_box(text: &str) {
    show(text, false);
}

/// Folders open in the file manager, files in their default app.
pub fn open_path(p: &Path) {
    match std::process::Command::new("xdg-open").arg(p).spawn() {
        // Reap it so it does not linger as a zombie.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(err) => log::error!("cannot open {}: {err}", p.display()),
    }
}

fn x11_window(frame: &eframe::Frame) -> Option<u32> {
    frame.window_handle().ok().and_then(|h| match h.as_raw() {
        RawWindowHandle::Xlib(w) => Some(w.window as u32),
        RawWindowHandle::Xcb(w) => Some(w.window.get()),
        _ => None,
    })
}

pub fn hide_now(ctx: &egui::Context, _frame: &eframe::Frame) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}

/// Cover exactly the monitor at `origin` (X11 root coordinates), on top, and take focus.
pub fn show_overlay(ctx: &egui::Context, frame: &eframe::Frame, origin: (i32, i32), size: (u32, u32)) {
    let win = x11_window(frame);
    if let Some(w) = win
        && let Err(e) = x11::prepare_overlay(w, origin, size)
    {
        log::warn!("overlay placement: {e}");
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    if let Some(w) = win {
        // The window manager only honours activation once the window is mapped, which winit
        // does on its next event-loop turn.
        std::thread::spawn(move || {
            if let Err(e) = x11::activate_when_mapped(w) {
                log::warn!("overlay activation: {e}");
            }
        });
    }
}

pub fn hide_overlay(ctx: &egui::Context, _frame: &eframe::Frame) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquire_named_is_true_once_per_name() {
        let name = format!(r"Local\snapr-test-acquire-{}", std::process::id());
        assert!(acquire_named(&name));
        assert!(!acquire_named(&name), "second open of the same lock file must fail to lock");
    }
}
