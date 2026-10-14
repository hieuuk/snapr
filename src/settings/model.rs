//! Editable copy of the config plus validation and a comment-preserving save. No UI types.

use crate::config::{Config, DEFAULT_FILE};
use global_hotkey::hotkey::HotKey;
use std::path::Path;
use std::str::FromStr;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

#[derive(Clone, Debug, PartialEq)]
pub struct BindingDraft {
    pub keys: String,
    pub mode: String,
    /// Blank = use the top-level folder.
    pub save_dir: String,
    /// Not shown in the window; carried so a save does not drop it.
    pub filename_format: String,
    pub clipboard: bool,
    pub save: bool,
}

impl BindingDraft {
    pub fn new() -> Self {
        Self { keys: String::new(), mode: "region".into(), save_dir: String::new(), filename_format: String::new(), clipboard: true, save: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub save_dir: String,
    pub filename_format: String,
    pub snap_windows: bool,
    pub detect_controls: bool,
    pub hotkey_region: String,
    pub hotkey_fullscreen: String,
    pub hotkey_window: String,
    pub bindings: Vec<BindingDraft>,
    pub default_tool: String,
    /// `#rrggbb`
    pub default_color: String,
    pub default_size: f32,
    pub note_background: bool,
    pub telemetry: bool,
    /// Registry state, not stored in the file.
    pub autostart: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldError {
    pub field: String,
    pub msg: String,
}

fn err(field: impl Into<String>, msg: impl Into<String>) -> FieldError {
    FieldError { field: field.into(), msg: msg.into() }
}

impl Draft {
    pub fn from_config(c: &Config, autostart: bool) -> Draft {
        Draft {
            save_dir: c.save_dir.to_string_lossy().into_owned(),
            filename_format: c.filename_format.clone(),
            snap_windows: c.snap_windows,
            detect_controls: c.detect_controls,
            hotkey_region: c.hotkeys.region.clone(),
            hotkey_fullscreen: c.hotkeys.fullscreen.clone(),
            hotkey_window: c.hotkeys.window.clone(),
            bindings: c
                .bindings
                .iter()
                .map(|b| BindingDraft {
                    keys: b.keys.clone(),
                    mode: b.mode.clone(),
                    save_dir: b.save_dir.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
                    filename_format: b.filename_format.clone().unwrap_or_default(),
                    clipboard: b.clipboard,
                    save: b.save,
                })
                .collect(),
            default_tool: c.annotate.default_tool.clone(),
            default_color: c.annotate.default_color.clone(),
            default_size: c.annotate.default_size,
            note_background: c.annotate.note_background,
            telemetry: c.telemetry.enabled,
            autostart,
        }
    }

    /// Write every known key into `doc`, leaving comments and unknown keys alone.
    pub fn apply_to(&self, doc: &mut DocumentMut) {
        doc["save_dir"] = value(self.save_dir.as_str());
        doc["filename_format"] = value(self.filename_format.as_str());
        doc["snap_windows"] = value(self.snap_windows);
        doc["detect_controls"] = value(self.detect_controls);
        let h = table_mut(doc, "hotkeys");
        h["region"] = value(self.hotkey_region.as_str());
        h["fullscreen"] = value(self.hotkey_fullscreen.as_str());
        h["window"] = value(self.hotkey_window.as_str());
        let a = table_mut(doc, "annotate");
        a["default_tool"] = value(self.default_tool.as_str());
        a["default_color"] = value(self.default_color.as_str());
        a["default_size"] = value((self.default_size as f64 * 100.0).round() / 100.0);
        a["note_background"] = value(self.note_background);
        table_mut(doc, "telemetry")["enabled"] = value(self.telemetry);
        self.apply_bindings(doc);
    }

    fn apply_bindings(&self, doc: &mut DocumentMut) {
        if self.bindings.is_empty() {
            doc.remove("bindings");
            return;
        }
        if !matches!(doc.get("bindings"), Some(Item::ArrayOfTables(_))) {
            doc["bindings"] = Item::ArrayOfTables(ArrayOfTables::new());
        }
        let aot = doc["bindings"].as_array_of_tables_mut().expect("just ensured");
        while aot.len() > self.bindings.len() {
            aot.remove(aot.len() - 1);
        }
        while aot.len() < self.bindings.len() {
            aot.push(Table::new());
        }
        for (t, b) in aot.iter_mut().zip(&self.bindings) {
            t["keys"] = value(b.keys.as_str());
            t["mode"] = value(b.mode.as_str());
            set_or_remove(t, "save_dir", &b.save_dir);
            set_or_remove(t, "filename_format", &b.filename_format);
            t["clipboard"] = value(b.clipboard);
            t["save"] = value(b.save);
        }
    }
}

fn set_or_remove(t: &mut Table, key: &str, text: &str) {
    if text.trim().is_empty() {
        t.remove(key);
    } else {
        t[key] = value(text);
    }
}

fn table_mut<'a>(doc: &'a mut DocumentMut, key: &str) -> &'a mut Table {
    let item = doc.entry(key).or_insert(Item::Table(Table::new()));
    if !item.is_table() {
        *item = Item::Table(Table::new());
    }
    item.as_table_mut().expect("just ensured")
}

/// F-keys and PrintScreen may be used without a modifier; everything else needs one, or the
/// hotkey would swallow normal typing system-wide.
fn check_hotkey(s: &str) -> Result<HotKey, String> {
    let hk = HotKey::from_str(s).map_err(|e| e.to_string())?;
    let key = format!("{:?}", hk.key);
    let is_f = key.strip_prefix('F').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if hk.mods.is_empty() && !is_f && key != "PrintScreen" {
        return Err("add Ctrl, Shift or Alt (a bare key would break typing)".into());
    }
    Ok(hk)
}

pub fn validate(d: &Draft) -> Vec<FieldError> {
    let mut out = Vec::new();
    if d.save_dir.trim().is_empty() {
        out.push(err("save_dir", "choose a folder"));
    }
    if crate::output::render_pattern(&d.filename_format, chrono::Local::now()).is_none_or(|s| s.trim().is_empty()) {
        out.push(err("filename_format", "invalid pattern (use strftime codes such as %Y-%m-%d_%H-%M-%S)"));
    }
    let mut seen: Vec<u32> = Vec::new();
    let mut check = |out: &mut Vec<FieldError>, field: String, s: &str| match check_hotkey(s) {
        Err(m) => out.push(err(field, m)),
        Ok(hk) if seen.contains(&hk.id()) => out.push(err(field, "already used by another hotkey")),
        Ok(hk) => seen.push(hk.id()),
    };
    check(&mut out, "hotkey.region".into(), &d.hotkey_region);
    check(&mut out, "hotkey.fullscreen".into(), &d.hotkey_fullscreen);
    check(&mut out, "hotkey.window".into(), &d.hotkey_window);
    for (i, b) in d.bindings.iter().enumerate() {
        check(&mut out, format!("binding.{i}.keys"), &b.keys);
        if crate::capture::Mode::from_name(&b.mode).is_none() {
            out.push(err(format!("binding.{i}.mode"), "pick region, fullscreen or window"));
        }
        if !b.save_dir.is_empty() && b.save_dir.trim().is_empty() {
            out.push(err(format!("binding.{i}.save_dir"), "blank folder (clear it to use the default)"));
        }
    }
    out
}

pub fn filename_preview(format: &str) -> String {
    crate::output::filename(format, chrono::Local::now())
}

/// Read the file (creating it with defaults if missing). An invalid file gives defaults plus a
/// warning to show; nothing on disk is changed until `save`.
pub fn load(path: &Path, autostart: bool) -> (Draft, Option<String>) {
    let (cfg, warn) = crate::config::load_or_create(path);
    (Draft::from_config(&cfg, autostart), warn)
}

/// Apply `d` to the existing file (keeping comments/unknown keys) and replace it atomically.
/// An unparseable existing file is first copied to `config.toml.bad` and replaced by defaults + `d`.
pub fn save(path: &Path, d: &Draft) -> Result<(), String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        // Unreadable (locked, not UTF-8): never replace what we could not read.
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    // Must be valid TOML *and* a valid config; otherwise the running app could not load the result.
    let parsed = existing.parse::<DocumentMut>().ok().filter(|_| Config::parse(&existing).is_ok());
    let mut doc: DocumentMut = match parsed {
        Some(doc) => doc,
        None => {
            let bad = path.with_extension("toml.bad");
            std::fs::write(&bad, &existing).map_err(|e| format!("cannot keep a copy at {}: {e}", bad.display()))?;
            DEFAULT_FILE.parse().expect("default config is valid")
        }
    };
    d.apply_to(&mut doc);
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.to_string()).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot replace {}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use toml_edit::DocumentMut;

    fn draft() -> Draft {
        Draft::from_config(&Config::default(), false)
    }

    fn doc(text: &str) -> DocumentMut {
        text.parse().unwrap()
    }

    fn errs(d: &Draft) -> Vec<String> {
        validate(d).into_iter().map(|e| e.field).collect()
    }

    #[test]
    fn config_round_trips_through_draft_and_toml() {
        let src = r##"
save_dir = 'D:\Shots'
filename_format = "shot_%H-%M"
snap_windows = false
detect_controls = false
[hotkeys]
region = "ctrl+alt+1"
[annotate]
default_tool = "blur"
default_color = "#112233"
default_size = 3.5
note_background = true
[telemetry]
enabled = true
max_file_mb = 20
[[bindings]]
keys = "ctrl+shift+4"
mode = "window"
save_dir = 'E:\Work'
clipboard = false
save = true
filename_format = "w_%S"
[[bindings]]
keys = "shift+printscreen"
"##;
        let cfg = Config::parse(src).unwrap();
        let d = Draft::from_config(&cfg, false);
        let mut out = doc(src); // max_file_mb is not editable, so it must survive from the file
        d.apply_to(&mut out);
        let back = Config::parse(&out.to_string()).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn paths_round_trip() {
        let mut d = draft();
        d.save_dir = r"C:\Users\Zoë Ng\Pictures\My Shots ünï".into();
        let mut out = doc("");
        d.apply_to(&mut out);
        let back = Config::parse(&out.to_string()).unwrap();
        assert_eq!(back.save_dir, std::path::PathBuf::from(&d.save_dir));
    }

    #[test]
    fn blank_optional_binding_folder_removes_key() {
        let mut d = draft();
        d.bindings = vec![BindingDraft { keys: "ctrl+9".into(), ..BindingDraft::new() }];
        let mut out = doc("[[bindings]]\nkeys = \"ctrl+9\"\nsave_dir = 'X:\\old'\n");
        d.apply_to(&mut out);
        assert!(!out.to_string().contains("X:"), "{}", out);
    }

    #[test]
    fn removing_all_bindings_removes_the_table() {
        let mut d = draft();
        d.bindings.clear();
        let mut out = doc("[[bindings]]\nkeys = \"ctrl+9\"\n");
        d.apply_to(&mut out);
        assert!(!out.to_string().contains("bindings"));
    }

    #[test]
    fn valid_default_draft_has_no_errors() {
        assert!(errs(&draft()).is_empty(), "{:?}", validate(&draft()));
    }

    #[test]
    fn empty_folder_and_bad_pattern_are_errors() {
        let mut d = draft();
        d.save_dir = "  ".into();
        d.filename_format = "%Q%!".into();
        let e = errs(&d);
        assert!(e.contains(&"save_dir".to_string()) && e.contains(&"filename_format".to_string()));
    }

    #[test]
    fn bad_hotkey_string_is_error_on_its_own_field() {
        let mut d = draft();
        d.hotkey_window = "ctrl+shift+nonsense".into();
        assert_eq!(errs(&d), vec!["hotkey.window".to_string()]);
    }

    #[test]
    fn bare_letter_hotkey_rejected() {
        let mut d = draft();
        d.hotkey_region = "a".into();
        assert_eq!(errs(&d), vec!["hotkey.region".to_string()]);
        d.hotkey_region = "printscreen".into();
        assert!(errs(&d).is_empty(), "PrintScreen alone is allowed");
        d.hotkey_region = "f9".into();
        assert!(errs(&d).is_empty(), "F-keys alone are allowed");
    }

    #[test]
    fn duplicate_hotkeys_flag_the_later_one() {
        let mut d = draft();
        d.hotkey_fullscreen = d.hotkey_region.clone();
        d.bindings = vec![BindingDraft { keys: "CTRL+SHIFT+3".into(), ..BindingDraft::new() }]; // = window default
        assert_eq!(errs(&d), vec!["hotkey.fullscreen".to_string(), "binding.0.keys".to_string()]);
    }

    #[test]
    fn binding_needs_valid_mode_and_nonblank_folder_if_given() {
        let mut d = draft();
        d.bindings = vec![BindingDraft { keys: "ctrl+9".into(), mode: "bogus".into(), ..BindingDraft::new() }];
        assert_eq!(errs(&d), vec!["binding.0.mode".to_string()]);
        d.bindings[0].mode = "region".into();
        d.bindings[0].save_dir = "   ".into();
        assert_eq!(errs(&d), vec!["binding.0.save_dir".to_string()]);
    }

    #[test]
    fn save_keeps_comments_and_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "# my note\nfuture_option = 7\n[hotkeys]\n# keep me\nregion = \"ctrl+1\"\n").unwrap();
        let mut d = draft();
        d.hotkey_region = "ctrl+alt+9".into();
        save(&path, &d).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# my note") && text.contains("# keep me") && text.contains("future_option = 7"), "{text}");
        assert_eq!(Config::parse(&text).unwrap().hotkeys.region, "ctrl+alt+9");
        assert!(!dir.path().join("config.toml.tmp").exists());
    }

    #[test]
    fn save_over_invalid_file_keeps_a_bad_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "this is = = not toml").unwrap();
        save(&path, &draft()).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("config.toml.bad")).unwrap(), "this is = = not toml");
        assert!(Config::parse(&std::fs::read_to_string(&path).unwrap()).is_ok());
    }

    #[test]
    fn save_over_wrong_typed_file_keeps_a_bad_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[telemetry]
max_file_mb = \"x\"
").unwrap();
        save(&path, &draft()).unwrap();
        assert!(dir.path().join("config.toml.bad").exists());
        assert!(Config::parse(&std::fs::read_to_string(&path).unwrap()).is_ok());
    }

    #[test]
    fn save_refuses_to_overwrite_unreadable_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, [0xff, 0xfe, 0x00, 0x80]).unwrap(); // not UTF-8
        assert!(save(&path, &draft()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), vec![0xff, 0xfe, 0x00, 0x80]);
    }

    #[test]
    fn load_reports_invalid_file_and_uses_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "garbage = = =").unwrap();
        let (d, warn) = load(&path, true);
        assert!(warn.is_some());
        assert!(d.autostart);
        assert_eq!(d.hotkey_region, Config::default().hotkeys.region);
    }

    #[test]
    fn preview_uses_pattern() {
        assert!(filename_preview("x_%Y").starts_with("x_20") && filename_preview("x_%Y").ends_with(".png"));
    }
}
