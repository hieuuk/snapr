//! "Start with Windows" = a value under HKCU\...\Run. Real registry state is the source of truth.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "clippy";
const ERROR_FILE_NOT_FOUND: u32 = 2;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// The command Windows runs at login: the exe path in quotes (handles spaces).
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

fn open(access: u32) -> Result<HKEY, String> {
    let mut key: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), 0, access, &mut key) };
    if rc == 0 { Ok(key) } else { Err(format!("registry open failed ({rc})")) }
}

pub fn is_enabled() -> bool {
    let Ok(key) = open(KEY_QUERY_VALUE) else { return false };
    let rc = unsafe {
        RegQueryValueExW(key, wide(VALUE_NAME).as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
    };
    unsafe { RegCloseKey(key) };
    rc == 0
}

pub fn set(enabled: bool) -> Result<(), String> {
    let key = open(KEY_SET_VALUE)?;
    let name = wide(VALUE_NAME);
    let rc = if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let data = wide(&run_value(&exe));
        unsafe { RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) }
    } else {
        match unsafe { RegDeleteValueW(key, name.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => 0, // already off
            rc => rc,
        }
    };
    unsafe { RegCloseKey(key) };
    if rc == 0 { Ok(()) } else { Err(format!("registry write failed ({rc})")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn run_value_quotes_the_path() {
        assert_eq!(run_value(Path::new(r"C:\Program Files\clippy\clippy.exe")), r#""C:\Program Files\clippy\clippy.exe""#);
    }

    #[test]
    #[ignore = "writes the real registry"]
    fn registry_round_trip() {
        let was = is_enabled();
        set(true).unwrap();
        assert!(is_enabled());
        set(false).unwrap();
        assert!(!is_enabled());
        set(was).unwrap();
    }
}
