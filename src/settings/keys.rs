//! Hotkey capture for the settings window. egui cannot see PrintScreen, so key state is polled
//! from the OS while a capture box is active: Win32 key state on Windows, the X server's keymap
//! on Linux (the settings window runs on X11/XWayland, see `platform::tune_native_options`).

use eframe::egui;

/// Name accepted by `global_hotkey::hotkey::HotKey::from_str` for a Windows virtual-key code.
#[cfg(windows)]
pub fn key_name(vk: u32) -> Option<String> {
    let fixed = match vk {
        0x2C => "PrintScreen",
        0x25 => "ArrowLeft",
        0x26 => "ArrowUp",
        0x27 => "ArrowRight",
        0x28 => "ArrowDown",
        0x2D => "Insert",
        0x2E => "Delete",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x20 => "Space",
        0x09 => "Tab",
        0x0D => "Enter",
        0x08 => "Backspace",
        0x13 => "Pause",
        0x91 => "ScrollLock",
        _ => "",
    };
    if !fixed.is_empty() {
        return Some(fixed.to_string());
    }
    match vk {
        0x30..=0x39 => Some(((b'0' + (vk - 0x30) as u8) as char).to_string()),
        0x41..=0x5A => Some(((b'A' + (vk - 0x41) as u8) as char).to_string()),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        _ => None,
    }
}

/// Name accepted by `HotKey::from_str` for an X11 keysym (unshifted level).
#[cfg(any(target_os = "linux", test))]
pub fn keysym_name(sym: u32) -> Option<String> {
    let fixed = match sym {
        0xff61 => "PrintScreen",
        0xff51 => "ArrowLeft",
        0xff52 => "ArrowUp",
        0xff53 => "ArrowRight",
        0xff54 => "ArrowDown",
        0xff63 => "Insert",
        0xffff => "Delete",
        0xff50 => "Home",
        0xff57 => "End",
        0xff55 => "PageUp",
        0xff56 => "PageDown",
        0x20 => "Space",
        0xff09 => "Tab",
        0xff0d => "Enter",
        0xff08 => "Backspace",
        0xff13 => "Pause",
        0xff14 => "ScrollLock",
        _ => "",
    };
    if !fixed.is_empty() {
        return Some(fixed.to_string());
    }
    match sym {
        0x30..=0x39 => Some(((b'0' + (sym - 0x30) as u8) as char).to_string()),
        0x61..=0x7a => Some(((b'A' + (sym - 0x61) as u8) as char).to_string()),
        0xffbe..=0xffd5 => Some(format!("F{}", sym - 0xffbd)),
        _ => None,
    }
}

/// The word for the Windows/Super key in hotkey strings (`global-hotkey` does not accept "win").
const SUPER: &str = "super";

pub fn format_hotkey(ctrl: bool, shift: bool, alt: bool, win: bool, key: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if ctrl {
        parts.push("ctrl");
    }
    if shift {
        parts.push("shift");
    }
    if alt {
        parts.push("alt");
    }
    if win {
        parts.push(SUPER);
    }
    parts.push(key);
    parts.join("+")
}

#[derive(Debug, PartialEq)]
pub enum Poll {
    Idle,
    Cancel,
    Done(String),
}

#[cfg(windows)]
fn down(vk: i32) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

/// Call every frame while capturing. Esc cancels; the first non-modifier key down finishes.
#[cfg(target_os = "linux")]
pub fn poll(ctx: &egui::Context) -> Poll {
    // Key state is only reported to the focused window.
    if !ctx.input(|i| i.focused) {
        return Poll::Idle;
    }
    let syms = match crate::linux::x11::pressed_keysyms() {
        Ok(s) => s,
        Err(e) => {
            log::warn!("cannot read key state: {e}");
            return Poll::Cancel;
        }
    };
    let has = |a: u32, b: u32| syms.iter().any(|s| *s == a || *s == b);
    if has(0xff1b, 0xff1b) {
        return Poll::Cancel;
    }
    match syms.iter().find_map(|s| keysym_name(*s)) {
        Some(name) => Poll::Done(format_hotkey(has(0xffe3, 0xffe4), has(0xffe1, 0xffe2), has(0xffe9, 0xffea), has(0xffeb, 0xffec), &name)),
        None => Poll::Idle,
    }
}

/// Call every frame while capturing. Esc cancels; the first non-modifier key down finishes.
#[cfg(windows)]
pub fn poll(_ctx: &egui::Context) -> Poll {
    if down(0x1B) {
        return Poll::Cancel;
    }
    for vk in 0u32..=0xFF {
        if let Some(name) = key_name(vk)
            && down(vk as i32)
        {
            let (ctrl, shift, alt) = (down(0x11), down(0x10), down(0x12));
            let win = down(0x5B) || down(0x5C);
            return Poll::Done(format_hotkey(ctrl, shift, alt, win, &name));
        }
    }
    Poll::Idle
}

#[cfg(test)]
mod tests {
    use super::*;
    use global_hotkey::hotkey::HotKey;
    use std::str::FromStr;

    #[test]
    fn every_known_keysym_name_parses_in_global_hotkey() {
        let syms = (0x20..=0x7au32).chain(0xff00..=0xffff);
        let mut n = 0;
        for sym in syms {
            if let Some(name) = keysym_name(sym) {
                let s = format_hotkey(true, true, true, true, &name);
                assert!(HotKey::from_str(&s).is_ok(), "keysym {sym:#x} -> {s:?} does not parse");
                n += 1;
            }
        }
        assert!(n >= 70, "table too small: {n}");
        assert_eq!(keysym_name(0xff61).as_deref(), Some("PrintScreen"));
        assert_eq!(keysym_name(0x61).as_deref(), Some("A"));
        assert_eq!(keysym_name(0xffbe).as_deref(), Some("F1"));
        assert_eq!(keysym_name(0xffe1), None, "Shift is a modifier, not a key");
    }

    #[cfg(windows)]
    #[test]
    fn every_known_key_name_parses_in_global_hotkey() {
        let mut n = 0;
        for vk in 0u32..=0xFF {
            if let Some(name) = key_name(vk) {
                let s = format_hotkey(true, false, false, false, &name);
                assert!(HotKey::from_str(&s).is_ok(), "vk {vk:#x} -> {s:?} does not parse");
                n += 1;
            }
        }
        assert!(n >= 70, "table too small: {n}");
    }

    #[cfg(windows)]
    #[test]
    fn expected_names() {
        assert_eq!(key_name(0x34).as_deref(), Some("4"));
        assert_eq!(key_name(0x41).as_deref(), Some("A"));
        assert_eq!(key_name(0x70).as_deref(), Some("F1"));
        assert_eq!(key_name(0x87).as_deref(), Some("F24"));
        assert_eq!(key_name(0x2C).as_deref(), Some("PrintScreen"));
        assert_eq!(key_name(0x26).as_deref(), Some("ArrowUp"));
        assert_eq!(key_name(0x10), None, "modifiers are not main keys");
        assert_eq!(key_name(0x1B), None, "Esc cancels, it is not a hotkey key");
    }

    #[test]
    fn format_orders_modifiers() {
        assert_eq!(format_hotkey(true, true, true, true, "4"), "ctrl+shift+alt+super+4");
        assert_eq!(format_hotkey(false, true, false, false, "PrintScreen"), "shift+PrintScreen");
        assert_eq!(format_hotkey(false, false, false, false, "F9"), "F9");
    }
}
