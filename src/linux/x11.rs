//! Direct X11 calls the overlay and the settings window need beyond what winit offers:
//! placing the overlay on one monitor, activating it, monitor origins, and raw key state.

use std::sync::OnceLock;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, GrabMode, GrabStatus, MapState, PropMode,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

/// A connection of our own, separate from winit's (same server, so window ids are shared).
fn conn() -> Res<&'static (RustConnection, usize)> {
    static C: OnceLock<Result<(RustConnection, usize), String>> = OnceLock::new();
    C.get_or_init(|| RustConnection::connect(None).map_err(e)).as_ref().map_err(Clone::clone)
}

fn atom(name: &str) -> Res<u32> {
    let (c, _) = conn()?;
    Ok(c.intern_atom(false, name.as_bytes()).map_err(e)?.reply().map_err(e)?.atom)
}

/// Before the window is mapped: request fullscreen + above (read by the window manager at map
/// time), keep it out of the taskbar and pager, and put it on the right monitor.
pub fn prepare_overlay(win: u32, origin: (i32, i32), size: (u32, u32)) -> Res<()> {
    let (c, _) = conn()?;
    let state = [
        atom("_NET_WM_STATE_FULLSCREEN")?,
        atom("_NET_WM_STATE_ABOVE")?,
        atom("_NET_WM_STATE_SKIP_TASKBAR")?,
        atom("_NET_WM_STATE_SKIP_PAGER")?,
    ];
    c.change_property32(PropMode::REPLACE, win, atom("_NET_WM_STATE")?, AtomEnum::ATOM, &state).map_err(e)?;
    // KWin: no close animation; a frozen screenshot that fades out looks like lag.
    c.change_property32(PropMode::REPLACE, win, atom("_KDE_NET_WM_SKIP_CLOSE_ANIMATION")?, AtomEnum::CARDINAL, &[1]).map_err(e)?;
    c.configure_window(win, &ConfigureWindowAux::new().x(origin.0).y(origin.1).width(size.0).height(size.1)).map_err(e)?;
    c.flush().map_err(e)?;
    Ok(())
}

/// Wait (briefly) until `win` is mapped, then ask the window manager to make it fullscreen and
/// active. Source indication 2 ("pager") is what KWin trusts over focus-stealing prevention;
/// the user did just ask for this window with a global shortcut.
pub fn activate_when_mapped(win: u32) -> Res<()> {
    let (c, screen) = conn()?;
    let root = c.setup().roots[*screen].root;
    let deadline = Instant::now() + Duration::from_secs(1);
    while c.get_window_attributes(win).map_err(e)?.reply().map_err(e)?.map_state != MapState::VIEWABLE {
        if Instant::now() > deadline {
            return Err("window not mapped within 1 s".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    let (wm_state, full, above) = (atom("_NET_WM_STATE")?, atom("_NET_WM_STATE_FULLSCREEN")?, atom("_NET_WM_STATE_ABOVE")?);
    // _NET_WM_STATE_ADD = 1; in case winit rewrote the state while mapping.
    let ev = ClientMessageEvent::new(32, win, wm_state, [1, full, above, 2, 0]);
    c.send_event(false, root, mask, ev).map_err(e)?;
    let ev = ClientMessageEvent::new(32, win, atom("_NET_ACTIVE_WINDOW")?, [2, 0, 0, 0, 0]);
    c.send_event(false, root, mask, ev).map_err(e)?;
    c.flush().map_err(e)?;
    Ok(())
}

/// Grab the keyboard for the focused window (the settings window while it records a shortcut).
/// Under Wayland, XWayland turns the grab into a shortcut inhibitor, so KWin delivers combos
/// that are global shortcuts (ours, Spectacle's Print) to us instead of running them.
pub fn grab_keyboard() -> Res<()> {
    let (c, _) = conn()?;
    let focus = c.get_input_focus().map_err(e)?.reply().map_err(e)?.focus;
    let r = c.grab_keyboard(true, focus, x11rb::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC).map_err(e)?.reply().map_err(e)?;
    if r.status == GrabStatus::SUCCESS { Ok(()) } else { Err(format!("keyboard grab refused: {:?}", r.status)) }
}

pub fn ungrab_keyboard() {
    if let Ok((c, _)) = conn() {
        let _ = c.ungrab_keyboard(x11rb::CURRENT_TIME);
        let _ = c.flush();
    }
}

/// Top-left of the X11 monitor called `name` (RandR output names match KWin's, e.g. "DP-1").
pub fn monitor_origin(name: &str) -> Res<Option<(i32, i32)>> {
    let (c, screen) = conn()?;
    let root = c.setup().roots[*screen].root;
    let mons = c.randr_get_monitors(root, true).map_err(e)?.reply().map_err(e)?;
    for m in mons.monitors {
        let n = c.get_atom_name(m.name).map_err(e)?.reply().map_err(e)?.name;
        if n == name.as_bytes() {
            return Ok(Some((m.x as i32, m.y as i32)));
        }
    }
    Ok(None)
}

/// Keysyms (unshifted level) of every key currently held down. The X server reports key state
/// to the focused client, which is the settings window while it captures a shortcut.
pub fn pressed_keysyms() -> Res<Vec<u32>> {
    /// (first keycode, keysyms per keycode, keysym table)
    type KeyMap = (u8, u8, Vec<u32>);
    static MAP: OnceLock<Result<KeyMap, String>> = OnceLock::new();
    let (c, _) = conn()?;
    let (min, per, syms) = MAP
        .get_or_init(|| {
            let setup = c.setup();
            let (min, max) = (setup.min_keycode, setup.max_keycode);
            let r = c.get_keyboard_mapping(min, max - min + 1).map_err(e)?.reply().map_err(e)?;
            Ok((min, r.keysyms_per_keycode, r.keysyms))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let keys = c.query_keymap().map_err(e)?.reply().map_err(e)?.keys;
    let mut out = Vec::new();
    for (byte, bits) in keys.iter().enumerate() {
        for bit in 0..8 {
            if bits & (1 << bit) == 0 {
                continue;
            }
            let code = byte * 8 + bit;
            if code < *min as usize {
                continue;
            }
            if let Some(&sym) = syms.get((code - *min as usize) * *per as usize)
                && sym != 0
            {
                out.push(sym);
            }
        }
    }
    Ok(out)
}
