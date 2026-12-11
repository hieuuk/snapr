use crate::capture::Mode;
use crate::config::{self, Config, Target};
use global_hotkey::hotkey::HotKey;
use std::str::FromStr;

/// The registered global hotkeys. Windows registers them with the OS via `global-hotkey`;
/// Linux registers them with KDE's kglobalaccel (see `linux::shortcuts`).
pub struct Hotkeys {
    #[cfg(windows)]
    mgr: global_hotkey::GlobalHotKeyManager,
    active: Vec<(HotKey, Mode, Target)>,
}

/// Every configured hotkey: the three built-ins, then `[[bindings]]`.
/// Errors are per-entry so one typo skips only that key.
pub fn parse_all(cfg: &Config) -> Vec<(Mode, Target, Result<HotKey, String>)> {
    let h: &config::Hotkeys = &cfg.hotkeys;
    let builtin = [(Mode::Region, &h.region), (Mode::Fullscreen, &h.fullscreen), (Mode::Window, &h.window)]
        .into_iter()
        .map(|(m, s)| (m, Target::default(), parse_key(s)));
    let extra = cfg.bindings.iter().map(|b| match Mode::from_name(&b.mode) {
        Some(m) => (m, Target::from(b), parse_key(&b.keys)),
        None => (Mode::Region, Target::from(b), Err(format!("{:?}: unknown mode {:?}", b.keys, b.mode))),
    });
    builtin.chain(extra).collect()
}

fn parse_key(s: &str) -> Result<HotKey, String> {
    HotKey::from_str(s).map_err(|e| format!("{s:?}: {e}"))
}

/// Name shown for entry `i` of `parse_all` (KDE lists it in its shortcut settings).
#[cfg_attr(windows, allow(dead_code))]
fn label(i: usize, mode: Mode) -> String {
    match i {
        0..3 => format!("Capture {}", mode.name()),
        n => format!("Capture {} (extra hotkey {})", mode.name(), n - 2),
    }
}

impl Hotkeys {
    /// `on_press(id)` runs on whatever thread delivers the key press; `id` is `HotKey::id()`.
    pub fn new(on_press: impl Fn(u32) + Send + Sync + 'static) -> Result<Self, String> {
        #[cfg(windows)]
        {
            global_hotkey::GlobalHotKeyEvent::set_event_handler(Some(move |e: global_hotkey::GlobalHotKeyEvent| {
                // The settings window is recording a key combo; it may be one that is registered here.
                if e.state == global_hotkey::HotKeyState::Pressed && !crate::platform::hotkey_capture_active() {
                    on_press(e.id);
                }
            }));
            Ok(Self { mgr: global_hotkey::GlobalHotKeyManager::new().map_err(|e| e.to_string())?, active: Vec::new() })
        }
        #[cfg(target_os = "linux")]
        {
            use crate::linux::shortcuts;
            // A settings window that crashed mid-capture would leave every KDE shortcut paused.
            let _ = shortcuts::block_all(false);
            shortcuts::listen(move |action| {
                if let Some(id) = shortcuts::id_of_action(action) {
                    on_press(id);
                }
            })?;
            Ok(Self { active: Vec::new() })
        }
    }

    /// Replace all registered hotkeys with `cfg`'s. Failures are logged and skipped.
    pub fn apply(&mut self, cfg: &Config) {
        #[cfg(windows)]
        for (hk, ..) in self.active.drain(..) {
            let _ = self.mgr.unregister(hk);
        }
        #[cfg(target_os = "linux")]
        self.active.clear();
        for (i, (mode, target, parsed)) in parse_all(cfg).into_iter().enumerate() {
            let result = parsed.and_then(|hk| {
                if self.active.iter().any(|(a, ..)| a.id() == hk.id()) {
                    return Err("used twice in the config".to_string());
                }
                self.register(i, mode, &hk)?;
                Ok(hk)
            });
            match result {
                Ok(hk) => self.active.push((hk, mode, target)),
                Err(e) => {
                    log::error!("hotkey for {} not registered: {e}", mode.name());
                    crate::telemetry::event(
                        "hotkey_failed",
                        serde_json::json!({ "mode": mode.name() }),
                    );
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            // Entries from earlier runs or older configs would otherwise stay reserved in KDE.
            use crate::linux::shortcuts;
            for action in shortcuts::registered_actions() {
                if !self.active.iter().any(|(hk, ..)| shortcuts::action_name(hk.id()) == action) {
                    shortcuts::unregister(&action);
                }
            }
        }
    }

    #[cfg(windows)]
    fn register(&mut self, _i: usize, _mode: Mode, hk: &HotKey) -> Result<(), String> {
        self.mgr.register(*hk).map_err(|e| e.to_string())
    }

    #[cfg(target_os = "linux")]
    fn register(&mut self, i: usize, mode: Mode, hk: &HotKey) -> Result<(), String> {
        crate::linux::shortcuts::register(&label(i, mode), hk)
    }

    pub fn action_for(&self, id: u32) -> Option<(Mode, Target)> {
        self.active.iter().find(|(hk, ..)| hk.id() == id).map(|(_, m, t)| (*m, t.clone()))
    }

    /// We are quitting: tell the desktop nobody serves these keys now.
    pub fn shutdown(&self) {
        #[cfg(target_os = "linux")]
        for (hk, ..) in &self.active {
            crate::linux::shortcuts::deactivate(&crate::linux::shortcuts::action_name(hk.id()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_with(toml: &str) -> Config {
        Config::parse(toml).unwrap()
    }

    #[test]
    fn defaults_parse() {
        for (mode, _, r) in parse_all(&Config::default()) {
            assert!(r.is_ok(), "{} default hotkey must parse: {:?}", mode.name(), r.err());
        }
    }

    #[test]
    fn typo_only_breaks_that_key() {
        let parsed = parse_all(&cfg_with("[hotkeys]\nregion = \"ctrl+shift+nonsense\"\n"));
        assert!(parsed[0].2.is_err());
        assert!(parsed[1].2.is_ok() && parsed[2].2.is_ok());
    }

    #[test]
    fn distinct_defaults_have_distinct_ids() {
        let ids: Vec<u32> = parse_all(&Config::default()).into_iter().map(|(.., r)| r.unwrap().id()).collect();
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
    }

    #[test]
    fn bindings_carry_their_own_output() {
        let c = cfg_with(
            r#"
[[bindings]]
keys = "ctrl+shift+4"
save_dir = 'C:\Users\x\Downloads\_ss'

[[bindings]]
keys = "ctrl+printscreen"
save_dir = 'E:\Screenshots\Work'
"#,
        );
        let p = parse_all(&c);
        assert_eq!(p.len(), 5);
        let (m, t, k) = &p[3];
        assert_eq!(*m, Mode::Region);
        assert_eq!(t.save_dir.as_deref(), Some(std::path::Path::new(r"C:\Users\x\Downloads\_ss")));
        assert!(t.clipboard && t.save);
        assert!(k.is_ok());
        let (_, t, k) = &p[4];
        assert_eq!(t.save_dir.as_deref(), Some(std::path::Path::new(r"E:\Screenshots\Work")));
        assert!(k.is_ok(), "ctrl+printscreen must parse: {:?}", k.as_ref().err());
    }

    #[test]
    fn bad_binding_mode_is_error_not_panic() {
        let p = parse_all(&cfg_with("[[bindings]]\nkeys = \"ctrl+9\"\nmode = \"bogus\"\n"));
        assert!(p[3].2.is_err());
    }
}
