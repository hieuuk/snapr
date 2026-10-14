//! Hotkey capture for the settings window. egui cannot see PrintScreen, so key state is polled
//! from Win32 while a capture box is active.

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// Name accepted by `global_hotkey::hotkey::HotKey::from_str` for a Windows virtual-key code.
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
        parts.push("win");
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

fn down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

/// Call every frame while capturing. Esc cancels; the first non-modifier key down finishes.
pub fn poll() -> Poll {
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
        assert_eq!(format_hotkey(true, true, true, true, "4"), "ctrl+shift+alt+win+4");
        assert_eq!(format_hotkey(false, true, false, false, "PrintScreen"), "shift+PrintScreen");
        assert_eq!(format_hotkey(false, false, false, false, "F9"), "F9");
    }
}
