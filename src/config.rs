use arc_swap::ArcSwap;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

pub type Shared = Arc<ArcSwap<Config>>;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub save_dir: PathBuf,
    /// chrono strftime pattern, `.png` is appended.
    pub filename_format: String,
    /// Region mode: hovering highlights a window and a plain click picks it.
    pub snap_windows: bool,
    /// With `snap_windows`: also pick controls inside a window (buttons, panels, list rows).
    pub detect_controls: bool,
    pub hotkeys: Hotkeys,
    /// Extra hotkeys on top of `[hotkeys]`, each with its own mode and output.
    pub bindings: Vec<Binding>,
    pub annotate: AnnotateCfg,
    pub telemetry: TelemetryCfg,
}

/// `[[bindings]]`: one extra hotkey. Unset output fields fall back to the top-level config.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Binding {
    pub keys: String,
    /// region | fullscreen | window
    pub mode: String,
    /// Overrides top-level `save_dir`.
    pub save_dir: Option<PathBuf>,
    /// Overrides top-level `filename_format`.
    pub filename_format: Option<String>,
    pub clipboard: bool,
    /// false = clipboard only, no PNG.
    pub save: bool,
}

impl Default for Binding {
    fn default() -> Self {
        Self { keys: String::new(), mode: "region".into(), save_dir: None, filename_format: None, clipboard: true, save: true }
    }
}

/// What to do with a finished capture.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub save_dir: Option<PathBuf>,
    pub filename_format: Option<String>,
    pub clipboard: bool,
    pub save: bool,
}

impl Default for Target {
    fn default() -> Self {
        Self { save_dir: None, filename_format: None, clipboard: true, save: true }
    }
}

impl From<&Binding> for Target {
    fn from(b: &Binding) -> Self {
        Self { save_dir: b.save_dir.clone(), filename_format: b.filename_format.clone(), clipboard: b.clipboard, save: b.save }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    pub region: String,
    pub fullscreen: String,
    pub window: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct AnnotateCfg {
    /// One of: select, line, rect, note, blur.
    pub default_tool: String,
    /// `#rrggbb`
    pub default_color: String,
    pub default_size: f32,
    pub palette: Vec<String>,
    pub note_background: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct TelemetryCfg {
    pub enabled: bool,
    pub max_file_mb: u64,
}

impl Default for Config {
    fn default() -> Self {
        let save_dir = directories::UserDirs::new()
            .and_then(|d| d.picture_dir().map(|p| p.join("Screenshots")))
            .unwrap_or_else(|| PathBuf::from("Screenshots"));
        Self {
            save_dir,
            filename_format: "snapr_%Y-%m-%d_%H-%M-%S".into(),
            snap_windows: true,
            detect_controls: true,
            hotkeys: Hotkeys::default(),
            bindings: Vec::new(),
            annotate: AnnotateCfg::default(),
            telemetry: TelemetryCfg::default(),
        }
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            region: "ctrl+shift+1".into(),
            fullscreen: "ctrl+shift+2".into(),
            window: "ctrl+shift+3".into(),
        }
    }
}

impl Default for AnnotateCfg {
    fn default() -> Self {
        Self {
            default_tool: "rect".into(),
            default_color: "#ff3030".into(),
            default_size: 3.0,
            palette: ["#ff3030", "#ffd02e", "#30c050", "#3080ff", "#ffffff", "#000000"]
                .map(String::from)
                .to_vec(),
            note_background: false,
        }
    }
}

impl Default for TelemetryCfg {
    fn default() -> Self {
        Self { enabled: false, max_file_mb: 10 }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
        toml::from_str(text)
    }
}

/// `#rrggbb` -> RGBA. Falls back to opaque red on bad input.
pub fn parse_color(s: &str) -> [u8; 4] {
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6
        && let Ok(v) = u32::from_str_radix(h, 16) {
            return [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255];
        }
    [255, 48, 48, 255]
}

pub fn config_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|d| d.config_dir().join("snapr"))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The app was called "clippy" before it was renamed. If there is no config in `new_dir` yet but
/// one in `old_dir`, copy it over (the old folder is left alone).
pub fn migrate_legacy(new_dir: &Path, old_dir: &Path) {
    let (new, old) = (new_dir.join("config.toml"), old_dir.join("config.toml"));
    if !new.exists() && old.exists() {
        let _ = std::fs::create_dir_all(new_dir);
        if let Err(e) = std::fs::copy(&old, &new) {
            log::warn!("cannot migrate old config: {e}");
        }
    }
}

pub const DEFAULT_FILE: &str = "# snapr config. Saved changes are applied immediately.\n\
# Only set what you want to change; everything else uses defaults.\n\
# save_dir = 'C:\\Users\\you\\Pictures\\Screenshots'   # Linux: '/home/you/Pictures/Screenshots'\n\
# filename_format = \"snapr_%Y-%m-%d_%H-%M-%S\"\n\
\n\
[hotkeys]\n\
region = \"ctrl+shift+1\"\n\
fullscreen = \"ctrl+shift+2\"\n\
window = \"ctrl+shift+3\"\n\
\n\
# Extra hotkeys with their own mode / output folder. Add as many as you like:\n\
# [[bindings]]\n\
# keys = \"ctrl+shift+4\"\n\
# mode = \"region\"          # region | fullscreen | window\n\
# save_dir = \"D:\\\\Shots\"   # optional, default: top-level save_dir\n\
# clipboard = true         # optional, default true\n\
# save = true              # optional, false = clipboard only\n\
\n\
[annotate]\n\
default_tool = \"rect\"   # select | line | rect | note | blur\n\
default_color = \"#ff3030\"\n\
default_size = 3.0\n\
note_background = false\n\
\n\
[telemetry]\n\
enabled = false\n\
max_file_mb = 10\n";

/// Read config at `path`, creating it with defaults if missing. A bad file gives defaults plus
/// the error text, so the caller can surface it.
pub fn load_or_create(path: &Path) -> (Config, Option<String>) {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(path, DEFAULT_FILE) {
            log::warn!("cannot create default config: {e}");
        }
    }
    match std::fs::read_to_string(path).map(|t| Config::parse(&t)) {
        Ok(Ok(c)) => (c, None),
        Ok(Err(e)) => {
            log::error!("config parse error, using defaults: {e}");
            (Config::default(), Some(first_line(&e.to_string())))
        }
        Err(e) => {
            log::error!("config read error, using defaults: {e}");
            (Config::default(), Some(e.to_string()))
        }
    }
}

/// Tooltips are one short line.
fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").to_string()
}

/// Swap in the new config if `text` parses; otherwise keep the old one.
pub fn apply_reload(text: &str, shared: &Shared) -> Result<(), String> {
    let cfg = Config::parse(text).map_err(|e| e.to_string())?;
    shared.store(Arc::new(cfg));
    Ok(())
}

/// Watch `path` (via its parent dir, so editor temp+rename saves are seen).
/// Events are debounced 200 ms; `on_change` runs after every reload attempt with `None` on
/// success or the error text on failure (the old config stays active).
pub fn watch(
    path: PathBuf,
    shared: Shared,
    on_change: impl Fn(Option<String>) + Send + 'static,
) -> notify::Result<RecommendedWatcher> {
    let (tx, rx) = mpsc::channel::<()>();
    let name = path.file_name().map(|n| n.to_owned());
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        // Linux (inotify) also reports reads; the reload itself reads the file, so reacting to
        // those would reload forever.
        if let Ok(ev) = res
            && !matches!(ev.kind, notify::EventKind::Access(_))
            && ev.paths.iter().any(|p| p.file_name().map(|n| n.to_owned()) == name) {
                let _ = tx.send(());
            }
    })?;
    watcher.watch(path.parent().unwrap_or(Path::new(".")), RecursiveMode::NonRecursive)?;
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            while rx.recv_timeout(Duration::from_millis(200)).is_ok() {}
            match std::fs::read_to_string(&path) {
                Ok(text) => match apply_reload(&text, &shared) {
                    Ok(()) => {
                        log::info!("config reloaded");
                        on_change(None);
                    }
                    Err(e) => {
                        log::error!("config reload failed, keeping old config: {e}");
                        on_change(Some(first_line(&e)));
                    }
                },
                Err(e) => {
                    log::error!("config read failed during reload: {e}");
                    on_change(Some(e.to_string()));
                }
            }
        }
    });
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    #[test]
    fn legacy_config_is_copied_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("clippy"), tmp.path().join("snapr"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("config.toml"), "snap_windows = false
").unwrap();
        migrate_legacy(&new, &old);
        assert_eq!(std::fs::read_to_string(new.join("config.toml")).unwrap(), "snap_windows = false
");
        std::fs::write(new.join("config.toml"), "mine = 1
").unwrap();
        migrate_legacy(&new, &old);
        assert_eq!(std::fs::read_to_string(new.join("config.toml")).unwrap(), "mine = 1
", "must not overwrite");
    }

    use super::*;

    #[test]
    fn empty_is_default() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn partial_overrides_only_given_fields() {
        let c = Config::parse("[hotkeys]\nregion = \"alt+1\"\n[telemetry]\nenabled = true\n").unwrap();
        assert_eq!(c.hotkeys.region, "alt+1");
        assert_eq!(c.hotkeys.window, Hotkeys::default().window);
        assert!(c.telemetry.enabled);
        assert_eq!(c.telemetry.max_file_mb, 10);
    }

    #[test]
    fn invalid_toml_is_err() {
        assert!(Config::parse("this is = = not toml").is_err());
    }

    #[test]
    fn default_file_parses_to_defaults() {
        assert_eq!(Config::parse(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn bad_reload_keeps_old_good_reload_swaps() {
        let shared: Shared = Arc::new(ArcSwap::from_pointee(Config::default()));
        assert!(apply_reload("garbage = = =", &shared).is_err());
        assert_eq!(**shared.load(), Config::default());
        apply_reload("[telemetry]\nenabled = true", &shared).unwrap();
        assert!(shared.load().telemetry.enabled);
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#00ff80"), [0, 255, 128, 255]);
        assert_eq!(parse_color("nonsense"), [255, 48, 48, 255]);
    }

    #[test]
    fn watcher_sees_rename_style_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "").unwrap();
        let shared: Shared = Arc::new(ArcSwap::from_pointee(Config::default()));
        let (tx, rx) = mpsc::channel();
        let _w = watch(path.clone(), shared.clone(), move |err| {
            let _ = tx.send(err);
        })
        .unwrap();
        let tmp = dir.path().join("config.toml.tmp");
        std::fs::write(&tmp, "[telemetry]\nenabled = true\n").unwrap();
        std::fs::rename(&tmp, &path).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect("reload event"), None);
        assert!(shared.load().telemetry.enabled);
    }

    #[test]
    fn reading_the_file_does_not_trigger_a_reload() {
        // inotify reports opens/reads; reacting to them made every reload trigger the next.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "").unwrap();
        let shared: Shared = Arc::new(ArcSwap::from_pointee(Config::default()));
        let (tx, rx) = mpsc::channel();
        let _w = watch(path.clone(), shared, move |err| {
            let _ = tx.send(err);
        })
        .unwrap();
        std::fs::write(&path, "[telemetry]\nenabled = true\n").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect("reload event"), None);
        let _ = std::fs::read_to_string(&path).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(800)).is_err(), "a read caused a reload");
    }

    #[test]
    fn watcher_reports_bad_file_and_keeps_old_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[telemetry]
enabled = true
").unwrap();
        let shared: Shared = Arc::new(ArcSwap::from_pointee(Config::parse("[telemetry]
enabled = true").unwrap()));
        let (tx, rx) = mpsc::channel();
        let _w = watch(path.clone(), shared.clone(), move |err| {
            let _ = tx.send(err);
        })
        .unwrap();
        std::fs::write(&path, "this is = = not toml").unwrap();
        let err = rx.recv_timeout(Duration::from_secs(5)).expect("reload event");
        assert!(err.is_some_and(|e| !e.contains(char::from(10))));
        assert!(shared.load().telemetry.enabled, "old config kept");
    }

    #[test]
    fn load_reports_parse_error_with_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "garbage = = =").unwrap();
        let (c, err) = load_or_create(&path);
        assert_eq!(c, Config::default());
        assert!(err.is_some());
    }
}
