//! Small Win32 helpers: single-instance guard and a message box for errors the user must see
//! (the release build has no console).

use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW};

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
    acquire_named(r"Local\clippy-single-instance")
}

const CAPTURE_MUTEX: &str = r"Local\clippy-capturing-hotkey";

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
    show("clippy", text, MB_ICONERROR);
}

pub fn info_box(text: &str) {
    show("clippy", text, MB_ICONINFORMATION);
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
        let name = r"Local\clippy-test-acquire";
        assert!(acquire_named(name));
        assert!(!acquire_named(name));
    }
}
