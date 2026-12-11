//! Global shortcuts through KDE's kglobalaccel. Under Wayland no client may grab keys itself;
//! kglobalaccel is what every KDE app uses, and it works the same on X11. The shortcuts appear
//! in System Settings > Keyboard > Shortcuts under "Snapr", but `config.toml` stays the source of
//! truth: every apply overwrites what is registered there.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use zbus::blocking::Proxy;

type Res<T> = Result<T, String>;

const COMPONENT: &str = "snapr";
const FRIENDLY: &str = "Snapr";
// KGlobalAccel::SetShortcutFlag
const SET_PRESENT: u32 = 2;
const NO_AUTOLOADING: u32 = 4;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

fn accel() -> Res<Proxy<'static>> {
    Proxy::new(super::bus()?, "org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel").map_err(e)
}

/// Pause (or resume) every global shortcut on the desktop, as KDE's shortcut recorder does.
pub fn block_all(on: bool) -> Res<()> {
    accel()?.call::<_, _, ()>("blockGlobalShortcuts", &(on,)).map_err(e)
}

/// Stable per key combo, so re-registering the same combo reuses the same KDE entry.
pub fn action_name(id: u32) -> String {
    format!("hk-{id:08x}")
}

pub fn id_of_action(name: &str) -> Option<u32> {
    u32::from_str_radix(name.strip_prefix("hk-")?, 16).ok()
}

/// kglobalaccel's QStringList action id (a Vec, so it marshals as `as`, not a struct).
fn action_id(action: &str, label: &str) -> Vec<String> {
    vec![COMPONENT.into(), action.into(), FRIENDLY.into(), label.into()]
}

/// Register `hk` as action `action_name(hk.id())`. Err if KDE refused it (usually because
/// another app or a system shortcut already owns the combo).
pub fn register(label: &str, hk: &HotKey) -> Res<()> {
    let keys = qt_keys(hk).ok_or("key not supported by KDE global shortcuts")?;
    let a = accel()?;
    let id = action_id(&action_name(hk.id()), label);
    a.call::<_, _, ()>("doRegister", &(&id,)).map_err(e)?;
    let got: Vec<i32> = a.call("setShortcut", &(&id, &keys, SET_PRESENT | NO_AUTOLOADING)).map_err(e)?;
    if got.iter().any(|k| *k != 0 && keys.contains(k)) {
        Ok(())
    } else {
        Err("already used by another app or a system shortcut (System Settings > Keyboard > Shortcuts)".into())
    }
}

/// Remove an action of ours from KDE entirely (it no longer exists in the config).
pub fn unregister(action: &str) {
    if let Ok(a) = accel() {
        let _ = a.call::<_, _, bool>("unregister", &(COMPONENT, action));
    }
}

/// Mark an action as not currently served (we are quitting); KDE keeps it for next start.
pub fn deactivate(action: &str) {
    if let Ok(a) = accel() {
        let _ = a.call::<_, _, ()>("setInactive", &(&action_id(action, ""),));
    }
}

/// Every action KDE has on file for us, including ones from earlier runs and older configs.
pub fn registered_actions() -> Vec<String> {
    let Ok(a) = accel() else { return Vec::new() };
    let all: Vec<Vec<String>> = a.call("allActionsForComponent", &(vec![COMPONENT],)).unwrap_or_default();
    all.into_iter().filter_map(|id| id.get(1).cloned()).collect()
}

/// Call `on_press(action)` on a background thread whenever one of our shortcuts fires.
pub fn listen(on_press: impl Fn(&str) + Send + 'static) -> Res<()> {
    let bus = super::bus()?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.kde.kglobalaccel.Component")
        .map_err(e)?
        .member("globalShortcutPressed")
        .map_err(e)?
        .arg(0, COMPONENT)
        .map_err(e)?
        .build();
    let iter = zbus::blocking::MessageIterator::for_match_rule(rule, bus, Some(16)).map_err(e)?;
    std::thread::Builder::new()
        .name("kglobalaccel".into())
        .spawn(move || {
            for msg in iter.flatten() {
                if let Ok((_component, action, _ts)) = msg.body().deserialize::<(String, String, i64)>() {
                    on_press(&action);
                }
            }
            log::warn!("global shortcut listener stopped");
        })
        .map_err(e)?;
    Ok(())
}

// Qt::KeyboardModifier and Qt::Key values, as kglobalaccel stores them.
const QT_SHIFT: i32 = 0x0200_0000;
const QT_CTRL: i32 = 0x0400_0000;
const QT_ALT: i32 = 0x0800_0000;
const QT_META: i32 = 0x1000_0000;
const QT_KEYPAD: i32 = 0x2000_0000;

/// The combo as Qt key codes. With Shift and a digit or symbol key, KDE may see either the
/// digit or the shifted character depending on layout handling, so alternates are included.
pub fn qt_keys(hk: &HotKey) -> Option<Vec<i32>> {
    let mut mods = 0;
    for (m, q) in [(Modifiers::SHIFT, QT_SHIFT), (Modifiers::CONTROL, QT_CTRL), (Modifiers::ALT, QT_ALT), (Modifiers::SUPER, QT_META), (Modifiers::META, QT_META)] {
        if hk.mods.contains(m) {
            mods |= q;
        }
    }
    let key = qt_key(hk.key)?;
    let mut out = vec![mods | key];
    if mods & QT_SHIFT != 0
        && let Some(shifted) = us_shifted(key)
    {
        out.push((mods & !QT_SHIFT) | shifted);
        out.push(mods | shifted);
    }
    Some(out)
}

/// The character Shift gives on a US layout, for digit and symbol keys.
fn us_shifted(key: i32) -> Option<i32> {
    let c = u8::try_from(key).ok()? as char;
    let s = match c {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        _ => return None,
    };
    Some(s as i32)
}

fn qt_key(code: Code) -> Option<i32> {
    use Code::*;
    let k = match code {
        Digit0 | Digit1 | Digit2 | Digit3 | Digit4 | Digit5 | Digit6 | Digit7 | Digit8 | Digit9 => {
            let n = [Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9].iter().position(|d| *d == code)?;
            0x30 + n as i32
        }
        Numpad0 | Numpad1 | Numpad2 | Numpad3 | Numpad4 | Numpad5 | Numpad6 | Numpad7 | Numpad8 | Numpad9 => {
            let n = [Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9].iter().position(|d| *d == code)?;
            QT_KEYPAD | (0x30 + n as i32)
        }
        KeyA => 0x41,
        KeyB => 0x42,
        KeyC => 0x43,
        KeyD => 0x44,
        KeyE => 0x45,
        KeyF => 0x46,
        KeyG => 0x47,
        KeyH => 0x48,
        KeyI => 0x49,
        KeyJ => 0x4a,
        KeyK => 0x4b,
        KeyL => 0x4c,
        KeyM => 0x4d,
        KeyN => 0x4e,
        KeyO => 0x4f,
        KeyP => 0x50,
        KeyQ => 0x51,
        KeyR => 0x52,
        KeyS => 0x53,
        KeyT => 0x54,
        KeyU => 0x55,
        KeyV => 0x56,
        KeyW => 0x57,
        KeyX => 0x58,
        KeyY => 0x59,
        KeyZ => 0x5a,
        F1 => 0x0100_0030,
        F2 => 0x0100_0031,
        F3 => 0x0100_0032,
        F4 => 0x0100_0033,
        F5 => 0x0100_0034,
        F6 => 0x0100_0035,
        F7 => 0x0100_0036,
        F8 => 0x0100_0037,
        F9 => 0x0100_0038,
        F10 => 0x0100_0039,
        F11 => 0x0100_003a,
        F12 => 0x0100_003b,
        F13 => 0x0100_003c,
        F14 => 0x0100_003d,
        F15 => 0x0100_003e,
        F16 => 0x0100_003f,
        F17 => 0x0100_0040,
        F18 => 0x0100_0041,
        F19 => 0x0100_0042,
        F20 => 0x0100_0043,
        F21 => 0x0100_0044,
        F22 => 0x0100_0045,
        F23 => 0x0100_0046,
        F24 => 0x0100_0047,
        Escape => 0x0100_0000,
        Tab => 0x0100_0001,
        Backspace => 0x0100_0003,
        Enter => 0x0100_0004,
        NumpadEnter => QT_KEYPAD | 0x0100_0005,
        Insert => 0x0100_0006,
        Delete => 0x0100_0007,
        Pause => 0x0100_0008,
        PrintScreen => 0x0100_0009,
        Home => 0x0100_0010,
        End => 0x0100_0011,
        ArrowLeft => 0x0100_0012,
        ArrowUp => 0x0100_0013,
        ArrowRight => 0x0100_0014,
        ArrowDown => 0x0100_0015,
        PageUp => 0x0100_0016,
        PageDown => 0x0100_0017,
        ScrollLock => 0x0100_0026,
        Space => 0x20,
        Quote => 0x27,
        Comma => 0x2c,
        Minus => 0x2d,
        Period => 0x2e,
        Slash => 0x2f,
        Semicolon => 0x3b,
        Equal => 0x3d,
        BracketLeft => 0x5b,
        Backslash => 0x5c,
        BracketRight => 0x5d,
        Backquote => 0x60,
        _ => return None,
    };
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn default_combos_convert_with_shift_alternates() {
        let hk = HotKey::from_str("ctrl+shift+1").unwrap();
        assert_eq!(qt_keys(&hk).unwrap(), vec![QT_CTRL | QT_SHIFT | 0x31, QT_CTRL | 0x21, QT_CTRL | QT_SHIFT | 0x21]);
    }

    #[test]
    fn plain_keys_convert() {
        assert_eq!(qt_keys(&HotKey::from_str("printscreen").unwrap()).unwrap(), vec![0x0100_0009]);
        assert_eq!(qt_keys(&HotKey::from_str("super+alt+s").unwrap()).unwrap(), vec![QT_META | QT_ALT | 0x53]);
        assert_eq!(qt_keys(&HotKey::from_str("ctrl+f12").unwrap()).unwrap(), vec![QT_CTRL | 0x0100_003b]);
        assert_eq!(qt_keys(&HotKey::from_str("shift+printscreen").unwrap()).unwrap(), vec![QT_SHIFT | 0x0100_0009]);
    }

    #[test]
    fn action_names_round_trip() {
        assert_eq!(id_of_action(&action_name(0xdead_beef)), Some(0xdead_beef));
        assert_eq!(id_of_action("other"), None);
    }
}
