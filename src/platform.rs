//! Small Win32 helpers: single-instance guard and a message box for errors the user must see
//! (the release build has no console).

use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW};

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// True if this is the first instance. The mutex lives for the whole process (handle is leaked on
/// purpose), so a later launch sees `ERROR_ALREADY_EXISTS`.
pub fn first_instance() -> bool {
    let name = wide(r"Local\clippy-single-instance");
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        !(h.is_null() || GetLastError() == ERROR_ALREADY_EXISTS)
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
