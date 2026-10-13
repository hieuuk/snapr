use crate::capture::Mode;
use crate::config;
use global_hotkey::{GlobalHotKeyManager, hotkey::HotKey};
use std::str::FromStr;

pub struct Hotkeys {
    mgr: GlobalHotKeyManager,
    active: Vec<(HotKey, Mode)>,
}

/// Parse the three configured hotkey strings. Errors are per-mode so one typo skips only that key.
pub fn parse_all(cfg: &config::Hotkeys) -> Vec<(Mode, Result<HotKey, String>)> {
    [(Mode::Region, &cfg.region), (Mode::Fullscreen, &cfg.fullscreen), (Mode::Window, &cfg.window)]
        .into_iter()
        .map(|(m, s)| (m, HotKey::from_str(s).map_err(|e| format!("{s:?}: {e}"))))
        .collect()
}

impl Hotkeys {
    pub fn new() -> Result<Self, String> {
        Ok(Self { mgr: GlobalHotKeyManager::new().map_err(|e| e.to_string())?, active: Vec::new() })
    }

    /// Replace all registered hotkeys with `cfg`'s. Failures are logged and skipped.
    pub fn apply(&mut self, cfg: &config::Hotkeys) {
        for (hk, _) in self.active.drain(..) {
            let _ = self.mgr.unregister(hk);
        }
        for (mode, parsed) in parse_all(cfg) {
            let result = parsed.and_then(|hk| {
                self.mgr.register(hk).map_err(|e| e.to_string())?;
                Ok(hk)
            });
            match result {
                Ok(hk) => self.active.push((hk, mode)),
                Err(e) => {
                    log::error!("hotkey for {} not registered: {e}", mode.name());
                    crate::telemetry::event(
                        "hotkey_failed",
                        serde_json::json!({ "mode": mode.name() }),
                    );
                }
            }
        }
    }

    pub fn mode_for(&self, id: u32) -> Option<Mode> {
        self.active.iter().find(|(hk, _)| hk.id() == id).map(|(_, m)| *m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse() {
        for (mode, r) in parse_all(&config::Hotkeys::default()) {
            assert!(r.is_ok(), "{} default hotkey must parse: {:?}", mode.name(), r.err());
        }
    }

    #[test]
    fn typo_only_breaks_that_key() {
        let cfg = config::Hotkeys { region: "ctrl+shift+nonsense".into(), ..Default::default() };
        let parsed = parse_all(&cfg);
        assert!(parsed[0].1.is_err());
        assert!(parsed[1].1.is_ok() && parsed[2].1.is_ok());
    }

    #[test]
    fn distinct_defaults_have_distinct_ids() {
        let ids: Vec<u32> = parse_all(&config::Hotkeys::default()).into_iter().map(|(_, r)| r.unwrap().id()).collect();
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
    }
}
