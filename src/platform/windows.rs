//! Win32 helpers: single-instance guard, message boxes for errors the user must see (the release
//! build has no console), opening files, and placing the overlay window.

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW};
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetForegroundWindow, SetWindowPos, ShowWindow,
};

const SYNCHRONIZE: u32 = 0x0010_0000;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// True if this process is the first to take `name` (a `Local\...` mutex). The handle is leaked
/// on purpose so the name stays taken for the life of the process.
pub fn acquire_named(name: &str) -> bool {
    let w = wide(name);
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, w.as_ptr());
        !(h.is_null() || GetLastError() == ERROR_ALREADY_EXISTS)
    }
}

pub fn first_instance() -> bool {
    acquire_named(r"Local\snapr-single-instance")
}

const CAPTURE_MUTEX: &str = r"Local\snapr-capturing-hotkey";

/// Held by the settings window while it is capturing a key; the main app ignores hotkeys then,
/// so capturing a key that is already registered does not fire a screenshot.
pub struct CaptureGuard(HANDLE);

impl CaptureGuard {
    pub fn new() -> CaptureGuard {
        let w = wide(CAPTURE_MUTEX);
        CaptureGuard(unsafe { CreateMutexW(std::ptr::null(), 0, w.as_ptr()) })
    }
}

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

pub fn hotkey_capture_active() -> bool {
    let w = wide(CAPTURE_MUTEX);
    unsafe {
        let h = OpenMutexW(SYNCHRONIZE, 0, w.as_ptr());
        if h.is_null() {
            return false;
        }
        CloseHandle(h);
        true
    }
}

fn show(title: &str, text: &str, icon: u32) {
    let (t, x) = (wide(title), wide(text));
    unsafe {
        MessageBoxW(std::ptr::null_mut(), x.as_ptr(), t.as_ptr(), MB_OK | icon);
    }
}

pub fn error_box(text: &str) {
    show("snapr", text, MB_ICONERROR);
}

pub fn info_box(text: &str) {
    show("snapr", text, MB_ICONINFORMATION);
}

/// Call once at startup so every coordinate we see is a physical pixel.
pub fn init() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Nothing to adjust on Windows.
pub fn tune_native_options(_options: &mut eframe::NativeOptions) {}

/// explorer opens folders, and files in their default app.
pub fn open_path(p: &std::path::Path) {
    if let Err(err) = std::process::Command::new("explorer").arg(p).spawn() {
        log::error!("cannot open {}: {err}", p.display());
    }
}

fn hwnd_of(frame: &eframe::Frame) -> Option<*mut std::ffi::c_void> {
    frame.window_handle().ok().and_then(|h| match h.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    })
}

/// Hide the window right now (eframe may show it after its first paint).
pub fn hide_now(_ctx: &egui::Context, frame: &eframe::Frame) {
    if let Some(hwnd) = hwnd_of(frame) {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

/// Cover exactly the monitor (physical pixels), topmost, and take focus.
pub fn show_overlay(ctx: &egui::Context, frame: &eframe::Frame, origin: (i32, i32), size: (u32, u32)) {
    if let Some(hwnd) = hwnd_of(frame) {
        unsafe {
            // Twice: moving onto a monitor with a different scale makes winit rescale the window
            // (WM_DPICHANGED); the second call runs after that and pins the exact physical rect.
            for _ in 0..2 {
                SetWindowPos(hwnd, HWND_TOPMOST, origin.0, origin.1, size.0 as i32, size.1 as i32, SWP_SHOWWINDOW | SWP_NOACTIVATE);
            }
            SetForegroundWindow(hwnd);
        }
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

pub fn hide_overlay(ctx: &egui::Context, _frame: &eframe::Frame) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_guard_is_visible_only_while_held() {
        assert!(!hotkey_capture_active());
        let g = CaptureGuard::new();
        assert!(hotkey_capture_active());
        drop(g);
        assert!(!hotkey_capture_active());
    }

    #[test]
    fn acquire_named_is_true_once_per_name() {
        // Same process: CreateMutex returns ERROR_ALREADY_EXISTS for the second call.
        let name = r"Local\snapr-test-acquire";
        assert!(acquire_named(name));
        assert!(!acquire_named(name));
    }
}
