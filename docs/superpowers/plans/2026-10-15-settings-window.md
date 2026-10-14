# Settings Window Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A settings window (`clippy.exe --settings`, opened from the tray) that edits every user-facing option in `config.toml`, writes it back without losing comments or unknown keys, and applies instantly through the existing hot reload.

**Architecture:** Separate process, same exe. `settings/model.rs` (pure: `Draft`, validation, comment-preserving save via `toml_edit`), `settings/keys.rs` (Win32 key polling -> hotkey strings), `settings/autostart.rs` (HKCU Run key), `settings/ui.rs` (egui window). The main app only gains a tray item and a "ignore hotkeys while settings is capturing a key" check.

**Tech Stack:** Rust 2024, eframe/egui 0.36, `toml_edit` 0.25, `rfd` 0.17, `windows-sys` 0.61, `global-hotkey` 0.8 (for validation).

**Spec:** `docs/superpowers/specs/2026-10-15-settings-window-design.md`

## Global Constraints

- Windows only. No new settings for things outside `config.toml` except Start with Windows (registry `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value name `clippy`).
- No palette editor; no `max_file_mb` editor; no live annotation preview; no unsaved-changes prompt on close.
- Saving must keep comments and unknown keys; write via temp file + rename in the same directory.
- Telemetry rules unchanged: never record paths, note text, window titles or pixels.
- Commit trailer on every commit: `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`
- Files in this repo may use CRLF line endings; when scripting edits, match them (use the Edit tool, not blind string replace).
- egui/eframe 0.36 API differs from older docs. When a call in this plan does not compile, check the source under `~/.cargo/registry/src/*/egui-0.36*` and adapt; keep behaviour.

## Review Focus

1. **Existing config with comments and unknown keys.** Save must keep both. -> Task 1 test `save_keeps_comments_and_unknown_keys`.
2. **Existing config that is invalid TOML.** Save must not destroy the user's text silently. -> Task 1 test `save_over_invalid_file_keeps_a_bad_copy`.
3. **Capturing a key that the running app has registered.** Pressing Ctrl+Shift+4 to capture it must not fire a screenshot. -> Task 2 (`platform::CaptureGuard`) + Task 4 hotkey handler check; manual live check in Task 5.
4. **A hotkey with no modifier** (plain `A`) would hijack typing system-wide. -> Task 1 test `bare_letter_hotkey_rejected`, F-keys and PrintScreen allowed.
5. **Paths with backslashes, spaces, non-ASCII.** Must round-trip exactly. -> Task 1 test `paths_round_trip`.
6. **Second settings window / settings while capture runs elsewhere.** Second launch exits silently. -> Task 4 `acquire_named`.

---

### Task 1: Dependencies, pattern rendering, and the settings model

**Files:**
- Modify: `Cargo.toml` (deps, windows-sys features)
- Modify: `src/output.rs` (add `render_pattern`, use it in `filename`)
- Create: `src/settings/mod.rs`, `src/settings/model.rs`
- Modify: `src/main.rs` (add `mod settings;`)

**Interfaces:**
- Consumes: `config::{Config, Binding, DEFAULT_FILE, load_or_create}`, `output::filename`.
- Produces:
  - `output::render_pattern(format: &str, now: chrono::DateTime<chrono::Local>) -> Option<String>`
  - `settings::model::{Draft, BindingDraft, FieldError}`
  - `Draft::from_config(c: &Config, autostart: bool) -> Draft`
  - `Draft::apply_to(&self, doc: &mut toml_edit::DocumentMut)`
  - `model::validate(d: &Draft) -> Vec<FieldError>` (`FieldError { field: String, msg: String }`; field ids: `save_dir`, `filename_format`, `hotkey.region`, `hotkey.fullscreen`, `hotkey.window`, `binding.<i>.keys`, `binding.<i>.save_dir`, `binding.<i>.mode`)
  - `model::filename_preview(format: &str) -> String`
  - `model::load(path: &Path, autostart: bool) -> (Draft, Option<String>)` (warning text if the file was invalid)
  - `model::save(path: &Path, d: &Draft) -> Result<(), String>`

- [ ] **Step 1: Add dependencies**

Run: `cargo add toml_edit@0.25 rfd@0.17`
Then in `Cargo.toml` extend the `windows-sys` features with `"Win32_System_Registry"` and `"Win32_UI_Input_KeyboardAndMouse"` (keep the existing ones).

- [ ] **Step 2: Write the failing test for `render_pattern`** (append to `mod tests` in `src/output.rs`)

```rust
    #[test]
    fn render_pattern_reports_bad_patterns() {
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 14, 9, 5, 7).unwrap();
        assert_eq!(render_pattern("%Y-%m-%d", t).as_deref(), Some("2026-10-14"));
        assert_eq!(render_pattern("%Q%!", t), None);
    }
```

- [ ] **Step 3: Run it, expect compile failure**

Run: `cargo test render_pattern`
Expected: FAIL (`cannot find function render_pattern`).

- [ ] **Step 4: Implement `render_pattern` and reuse it in `filename`**

In `src/output.rs`, add above `filename`:

```rust
/// Render a strftime pattern; `None` if the pattern is invalid (chrono's Display would panic).
pub fn render_pattern(format: &str, now: chrono::DateTime<chrono::Local>) -> Option<String> {
    use std::fmt::Write;
    let mut s = String::new();
    write!(s, "{}", now.format(format)).ok()?;
    Some(s)
}
```

and change the top of `filename` to:

```rust
pub fn filename(format: &str, now: chrono::DateTime<chrono::Local>) -> String {
    let mut s = sanitize(&render_pattern(format, now).unwrap_or_default());
    if s.is_empty() {
        s = now.format("clippy_%Y-%m-%d_%H-%M-%S").to_string();
    }
    format!("{s}.png")
}
```

- [ ] **Step 5: Run output tests**

Run: `cargo test output`
Expected: all pass (including the existing filename tests).

- [ ] **Step 6: Write the model tests first**

Create `src/settings/mod.rs`:

```rust
//! Settings window: edits `config.toml`; the running app hot-reloads it.
pub mod model;
```

Add `mod settings;` to `src/main.rs` (after `mod platform;`).

Create `src/settings/model.rs` containing only the test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, DEFAULT_FILE};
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
        let src = r#"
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
"#;
        let cfg = Config::parse(src).unwrap();
        let d = Draft::from_config(&cfg, false);
        let mut out = doc(DEFAULT_FILE);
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
```

- [ ] **Step 7: Run, expect compile failure**

Run: `cargo test settings::model`
Expected: FAIL (`Draft`, `validate`, ... not defined).

- [ ] **Step 8: Implement the model** (put above the test module in `src/settings/model.rs`)

```rust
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
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: DocumentMut = match existing.parse() {
        Ok(doc) => doc,
        Err(_) => {
            let _ = std::fs::write(path.with_extension("toml.bad"), &existing);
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
```

- [ ] **Step 9: Run the model tests**

Run: `cargo test settings::model`
Expected: all pass. If `Modifiers::is_empty` or `HotKey.id()` differ in 0.8, adapt (both exist in the version in `Cargo.lock`; `id` is a public field *and* a method).

- [ ] **Step 10: Whole suite + lint, commit**

Run: `cargo test && cargo clippy --all-targets`
Expected: all tests pass, no warnings (unused-code warnings for `load`/`filename_preview` are fine until Task 4; add `#[allow(dead_code)]` on them temporarily if clippy fails the build, and remove it in Task 4).

```bash
git add -A && git commit -m "feat(settings): config draft model with validation and comment-preserving save

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
```

---

### Task 2: Key capture and the capture guard

**Files:**
- Create: `src/settings/keys.rs`
- Modify: `src/settings/mod.rs` (add `pub mod keys;`)
- Modify: `src/platform.rs` (named mutex helpers, `CaptureGuard`, `hotkey_capture_active`)

**Interfaces:**
- Consumes: `windows-sys` `GetAsyncKeyState`; `global-hotkey` (tests).
- Produces:
  - `keys::key_name(vk: u32) -> Option<String>` (name accepted by `HotKey::from_str`)
  - `keys::format_hotkey(ctrl: bool, shift: bool, alt: bool, win: bool, key: &str) -> String` (modifiers in order `ctrl+shift+alt+win+key`, lower-case modifiers)
  - `keys::Poll { Idle, Cancel, Done(String) }` and `keys::poll() -> Poll`
  - `platform::acquire_named(name: &str) -> bool` (true if first holder; handle leaked for process life)
  - `platform::CaptureGuard::new() -> CaptureGuard` (holds `Local\clippy-capturing-hotkey` until dropped)
  - `platform::hotkey_capture_active() -> bool`

- [ ] **Step 1: Write the failing tests**

Create `src/settings/keys.rs` with only:

```rust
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
```

Add `pub mod keys;` to `src/settings/mod.rs`.

- [ ] **Step 2: Run, expect compile failure**

Run: `cargo test settings::keys`
Expected: FAIL (`key_name` not found).

- [ ] **Step 3: Implement `keys.rs`** (above the test module)

```rust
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
```

- [ ] **Step 4: Run key tests**

Run: `cargo test settings::keys`
Expected: PASS (3 tests). If a name fails to parse, fix that entry in `key_name` (the failing assertion prints the vk and string).

- [ ] **Step 5: Platform helpers**

In `src/platform.rs` replace `first_instance` and add the rest. Final content of the relevant part:

```rust
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW};

const SYNCHRONIZE: u32 = 0x0010_0000;

/// True if this process is the first to take `name` (a `Local\...` mutex). The handle is leaked
/// on purpose so the name stays taken for the life of the process.
pub fn acquire_named(name: &str) -> bool {
    let w = wide(name);
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, w.as_ptr());
        !(h.is_null() || GetLastError() == ERROR_ALREADY_EXISTS)
    }
}

pub fn first_instance() -> bool {
    acquire_named(r"Local\clippy-single-instance")
}

const CAPTURE_MUTEX: &str = r"Local\clippy-capturing-hotkey";

/// Held by the settings window while it is capturing a key; the main app ignores hotkeys then,
/// so capturing a key that is already registered does not fire a screenshot.
pub struct CaptureGuard(HANDLE);

impl CaptureGuard {
    pub fn new() -> CaptureGuard {
        let w = wide(CAPTURE_MUTEX);
        CaptureGuard(unsafe { CreateMutexW(std::ptr::null(), 0, w.as_ptr()) })
    }
}

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

pub fn hotkey_capture_active() -> bool {
    let w = wide(CAPTURE_MUTEX);
    unsafe {
        let h = OpenMutexW(SYNCHRONIZE, 0, w.as_ptr());
        if h.is_null() {
            return false;
        }
        CloseHandle(h);
        true
    }
}
```

(remove the old `first_instance` body and the now-duplicate imports.)

- [ ] **Step 6: Test the guard**

Append to `src/platform.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_guard_is_visible_only_while_held() {
        assert!(!hotkey_capture_active());
        let g = CaptureGuard::new();
        assert!(hotkey_capture_active());
        drop(g);
        assert!(!hotkey_capture_active());
    }

    #[test]
    fn acquire_named_is_true_once_per_name_in_process_family() {
        // Same process: CreateMutex returns ERROR_ALREADY_EXISTS for the second call.
        let name = r"Local\clippy-test-acquire";
        assert!(acquire_named(name));
        assert!(!acquire_named(name));
    }
}
```

Run: `cargo test platform`
Expected: PASS. (The guard test can race only if another test holds the capture mutex; none does.)

- [ ] **Step 7: Suite, lint, commit**

Run: `cargo test && cargo clippy --all-targets`
Expected: green.

```bash
git add -A && git commit -m "feat(settings): key capture polling and hotkey-capture guard

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
```

---

### Task 3: Start with Windows

**Files:**
- Create: `src/settings/autostart.rs`
- Modify: `src/settings/mod.rs` (add `pub mod autostart;`)

**Interfaces:**
- Consumes: `windows-sys` Registry (`RegOpenKeyExW`, `RegSetValueExW`, `RegDeleteValueW`, `RegQueryValueExW`, `RegCloseKey`).
- Produces:
  - `autostart::run_value(exe: &std::path::Path) -> String` (the quoted path stored in the registry)
  - `autostart::is_enabled() -> bool`
  - `autostart::set(enabled: bool) -> Result<(), String>` (uses `std::env::current_exe()`)

- [ ] **Step 1: Write the failing test**

Create `src/settings/autostart.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn run_value_quotes_the_path() {
        assert_eq!(run_value(Path::new(r"C:\Program Files\clippy\clippy.exe")), r#""C:\Program Files\clippy\clippy.exe""#);
    }
}
```

Add `pub mod autostart;` to `src/settings/mod.rs`. Run `cargo test autostart` -> FAIL (not defined).

- [ ] **Step 2: Implement**

```rust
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
```

- [ ] **Step 3: Run the test, then verify the registry round trip by hand**

Run: `cargo test autostart` -> PASS.
Then add a temporary `#[test] #[ignore = "writes the real registry"] fn registry_round_trip()` that calls `set(true)`, asserts `is_enabled()`, `set(false)`, asserts `!is_enabled()`, and run `cargo test autostart -- --ignored`. Expected: PASS. Keep it (it is `#[ignore]`).

- [ ] **Step 4: Suite, lint, commit**

Run: `cargo test && cargo clippy --all-targets` -> green.

```bash
git add -A && git commit -m "feat(settings): start-with-windows registry helper

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
```

---

### Task 4: The window, the `--settings` entry point, tray item

**Files:**
- Create: `src/settings/ui.rs`
- Modify: `src/settings/mod.rs` (add `mod ui; pub use ui::run;`)
- Modify: `src/main.rs` (parse `--settings [--config PATH]` before the single-instance check)
- Modify: `src/tray.rs` (ids + Settings item)
- Modify: `src/overlay.rs` (menu handler by id; ignore hotkeys while capture is active)
- Modify: `src/settings/model.rs` (remove temporary `#[allow(dead_code)]` if added)

**Interfaces:**
- Consumes: everything from Tasks 1-3.
- Produces: `settings::run(path: std::path::PathBuf) -> eframe::Result`.

- [ ] **Step 1: Tray menu ids and Settings item** (`src/tray.rs`)

Replace the menu construction in `build()`:

```rust
    let menu = Menu::new();
    let settings = MenuItem::with_id("settings", "Settings…", true, None);
    let quit = MenuItem::with_id("quit", "Quit", true, None);
    menu.append_items(&[&settings, &quit]).map_err(|e| e.to_string())?;
```

- [ ] **Step 2: Handle menu events by id** (`src/overlay.rs`, the `MenuEvent::set_event_handler` closure)

```rust
        tray_icon::menu::MenuEvent::set_event_handler(Some(move |e: tray_icon::menu::MenuEvent| {
            match e.id.0.as_str() {
                "settings" => {
                    // Separate process: the settings window cannot disturb capture.
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).arg("--settings").spawn();
                    }
                }
                _ => {
                    let _ = t.send(Cmd::Quit);
                    ctx.request_repaint();
                }
            }
        }));
```

- [ ] **Step 3: Ignore hotkeys while the settings window is capturing a key** (`src/overlay.rs`, the `GlobalHotKeyEvent` handler)

At the top of the handler body add:

```rust
            if crate::platform::hotkey_capture_active() {
                return;
            }
```

- [ ] **Step 4: `--settings` entry in `main.rs`**

After the logging/panic-hook setup and *before* `platform::first_instance()`:

```rust
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--settings") {
        if !platform::acquire_named(r"Local\clippy-settings") {
            return Ok(()); // already open
        }
        let path = args
            .iter()
            .position(|a| a == "--config")
            .and_then(|i| args.get(i + 1))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| dir.join("config.toml"));
        return settings::run(path);
    }
```

- [ ] **Step 5: The window** (`src/settings/ui.rs`)

```rust
//! The settings window. All logic lives in `model`, `keys`, `autostart`; this file is layout.

use super::{autostart, keys, model};
use crate::platform::CaptureGuard;
use eframe::egui;
use model::{BindingDraft, Draft, FieldError};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Region,
    Fullscreen,
    Window,
    Binding(usize),
}

pub struct SettingsApp {
    path: PathBuf,
    draft: Draft,
    errors: Vec<FieldError>,
    /// (is_error, message)
    status: Option<(bool, String)>,
    capture: Option<(Target, CaptureGuard)>,
}

pub fn run(path: PathBuf) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("clippy settings").with_inner_size([600.0, 720.0]).with_min_inner_size([480.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native("clippy settings", options, Box::new(move |_cc| Ok(Box::new(SettingsApp::new(path)))))
}

impl SettingsApp {
    fn new(path: PathBuf) -> Self {
        let (draft, warn) = model::load(&path, autostart::is_enabled());
        let status = warn.map(|w| (true, format!("The config file could not be read ({w}). Showing defaults; saving replaces it and keeps a copy as config.toml.bad.")));
        Self { path, draft, errors: Vec::new(), status, capture: None }
    }

    fn error_for(&self, field: &str) -> Option<&str> {
        self.errors.iter().find(|e| e.field == field).map(|e| e.msg.as_str())
    }

    fn show_error(&self, ui: &mut egui::Ui, field: &str) {
        if let Some(m) = self.error_for(field) {
            ui.colored_label(egui::Color32::from_rgb(220, 70, 70), m);
        }
    }

    fn save(&mut self) {
        self.errors = model::validate(&self.draft);
        if !self.errors.is_empty() {
            self.status = Some((true, "Fix the highlighted fields, then save again.".into()));
            return;
        }
        if let Err(e) = model::save(&self.path, &self.draft) {
            self.status = Some((true, e));
            return;
        }
        let mut msg = String::from("Saved. Changes apply now. If a hotkey does nothing, another program may own it (see clippy.log).");
        if autostart::is_enabled() != self.draft.autostart
            && let Err(e) = autostart::set(self.draft.autostart)
        {
            msg = format!("Saved, but could not change Start with Windows: {e}");
            self.status = Some((true, msg));
            return;
        }
        self.status = Some((false, msg));
    }

    /// One hotkey row: text box, Capture button, error line.
    fn hotkey_row(&mut self, ui: &mut egui::Ui, label: &str, field: &str, target: Target) {
        ui.horizontal(|ui| {
            ui.label(label);
            let capturing = self.capture.as_ref().is_some_and(|(t, _)| *t == target);
            let text = if capturing { "Press keys…  (Esc cancels)".to_string() } else { self.hotkey_text(target).clone() };
            let mut shown = text;
            ui.add_enabled(!capturing, egui::TextEdit::singleline(&mut shown).desired_width(220.0));
            if !capturing {
                *self.hotkey_text_mut(target) = shown;
            }
            if capturing {
                if ui.button("Cancel").clicked() {
                    self.capture = None;
                }
            } else if ui.button("Capture").clicked() {
                self.capture = Some((target, CaptureGuard::new()));
            }
        });
        self.show_error(ui, field);
    }

    fn hotkey_text(&self, t: Target) -> &String {
        match t {
            Target::Region => &self.draft.hotkey_region,
            Target::Fullscreen => &self.draft.hotkey_fullscreen,
            Target::Window => &self.draft.hotkey_window,
            Target::Binding(i) => &self.draft.bindings[i].keys,
        }
    }

    fn hotkey_text_mut(&mut self, t: Target) -> &mut String {
        match t {
            Target::Region => &mut self.draft.hotkey_region,
            Target::Fullscreen => &mut self.draft.hotkey_fullscreen,
            Target::Window => &mut self.draft.hotkey_window,
            Target::Binding(i) => &mut self.draft.bindings[i].keys,
        }
    }

    fn poll_capture(&mut self, ctx: &egui::Context) {
        let Some((target, _)) = &self.capture else { return };
        let target = *target;
        ctx.request_repaint();
        match keys::poll() {
            keys::Poll::Idle => {}
            keys::Poll::Cancel => self.capture = None,
            keys::Poll::Done(s) => {
                *self.hotkey_text_mut(target) = s;
                self.capture = None;
            }
        }
    }

    fn folder_row(ui: &mut egui::Ui, text: &mut String) {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(text).desired_width(380.0));
            if ui.button("Browse…").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                *text = p.to_string_lossy().into_owned();
            }
        });
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_capture(&ctx);

        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 70.0).show(ui, |ui| {
            ui.heading("General");
            ui.label("Save folder");
            Self::folder_row(ui, &mut self.draft.save_dir);
            self.show_error(ui, "save_dir");
            ui.label("File name pattern (strftime; .png is added)");
            ui.text_edit_singleline(&mut self.draft.filename_format);
            ui.weak(format!("Example: {}", model::filename_preview(&self.draft.filename_format)));
            self.show_error(ui, "filename_format");
            ui.checkbox(&mut self.draft.autostart, "Start with Windows");

            ui.add_space(10.0);
            ui.heading("Hotkeys");
            self.hotkey_row(ui, "Region    ", "hotkey.region", Target::Region);
            self.hotkey_row(ui, "Fullscreen", "hotkey.fullscreen", Target::Fullscreen);
            self.hotkey_row(ui, "Window    ", "hotkey.window", Target::Window);

            ui.add_space(10.0);
            ui.heading("Extra hotkeys");
            let mut remove = None;
            for i in 0..self.draft.bindings.len() {
                ui.group(|ui| {
                    self.hotkey_row(ui, "Keys", &format!("binding.{i}.keys"), Target::Binding(i));
                    let b = &mut self.draft.bindings[i];
                    ui.horizontal(|ui| {
                        ui.label("Mode");
                        egui::ComboBox::from_id_salt(("mode", i)).selected_text(b.mode.clone()).show_ui(ui, |ui| {
                            for m in ["region", "fullscreen", "window"] {
                                ui.selectable_value(&mut b.mode, m.to_string(), m);
                            }
                        });
                        ui.checkbox(&mut b.clipboard, "Copy to clipboard");
                        ui.checkbox(&mut b.save, "Save PNG");
                    });
                    ui.label("Folder (empty = the save folder above)");
                    Self::folder_row(ui, &mut b.save_dir);
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                self.show_error(ui, &format!("binding.{i}.mode"));
                self.show_error(ui, &format!("binding.{i}.save_dir"));
            }
            if let Some(i) = remove {
                self.draft.bindings.remove(i);
                self.capture = None;
            }
            if ui.button("Add hotkey").clicked() {
                self.draft.bindings.push(BindingDraft::new());
            }

            ui.add_space(10.0);
            ui.heading("Capture");
            ui.checkbox(&mut self.draft.snap_windows, "Click a window to pick it (region mode)");
            ui.add_enabled(self.draft.snap_windows, egui::Checkbox::new(&mut self.draft.detect_controls, "…and the control under the cursor"));

            ui.add_space(10.0);
            ui.heading("Annotation");
            ui.horizontal(|ui| {
                ui.label("Default tool");
                egui::ComboBox::from_id_salt("tool").selected_text(self.draft.default_tool.clone()).show_ui(ui, |ui| {
                    for t in ["select", "line", "rect", "note", "blur"] {
                        ui.selectable_value(&mut self.draft.default_tool, t.to_string(), t);
                    }
                });
                let c = crate::config::parse_color(&self.draft.default_color);
                let mut rgb = [c[0], c[1], c[2]];
                ui.label("Colour");
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.draft.default_color = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
                }
            });
            ui.add(egui::Slider::new(&mut self.draft.default_size, 1.0..=40.0).text("Default size"));
            ui.checkbox(&mut self.draft.note_background, "Notes get a background");

            ui.add_space(10.0);
            ui.heading("Privacy");
            ui.checkbox(&mut self.draft.telemetry, "Record local usage statistics (counts and timings only, never leaves this PC)");
        });

        ui.separator();
        if let Some((is_err, msg)) = &self.status {
            let color = if *is_err { egui::Color32::from_rgb(220, 70, 70) } else { egui::Color32::from_rgb(60, 170, 90) };
            ui.colored_label(color, msg);
        }
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                self.capture = None;
                self.save();
            }
            if ui.button("Close").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}
```

Add to `src/settings/mod.rs`: `mod ui;` and `pub use ui::run;`.

- [ ] **Step 6: Build and fix API drift**

Run: `cargo build` -> fix any egui 0.36 signature differences (check `~/.cargo/registry/src/*/egui-0.36*`; keep the layout and behaviour). Remove any temporary `#[allow(dead_code)]`.
Expected: builds clean.

- [ ] **Step 7: Run it for real, render check**

```
cargo build --release
$env:APPDATA ... (use a temp config)  target\release\clippy.exe --settings --config <scratchpad>\cfg-test\config.toml
```
Take a screenshot of the window (PowerShell `CopyFromScreen` of the whole screen, then Read the PNG) and check every section is visible and labelled. Expected: all six sections render, no overlap, Save/Close buttons at the bottom.

- [ ] **Step 8: Live Save check with simulated input**

With the settings window open on the temp config: use `scratchpad\input.ps1` helpers to click the Save button after changing nothing, then read the temp `config.toml`. Expected: file now contains explicit `save_dir`, `[hotkeys]`, `[annotate]`, `[telemetry]` values and still parses (`cargo test` has the parse proof; here confirm the file text). Also launch `--settings` a second time while open: expected the second process exits immediately (`Get-Process clippy` shows one settings window).

- [ ] **Step 9: Suite, lint, commit**

Run: `cargo test && cargo clippy --all-targets` -> green.

```bash
git add -A && git commit -m "feat(settings): settings window, --settings entry, tray Settings item

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
```

---

### Task 5: Docs, checklist, end-to-end with the running app

**Files:**
- Modify: `CLAUDE.md`, `docs/manual-checklist.md`, `docs/superpowers/specs/2026-10-14-clippy-design.md` (one-line pointer)

**Interfaces:** none.

- [ ] **Step 1: CLAUDE.md**

Replace "Deliberately no image editor, settings UI, OCR or upload." with "Deliberately no image editor, OCR or upload." and add under Architecture:

```
- **Settings window.** `clippy.exe --settings [--config PATH]` (opened from the tray) is a separate eframe process. `settings/model.rs` holds `Draft`, validation and a comment-preserving save (`toml_edit`, temp file + rename); the running app picks the change up through the normal config hot reload. `settings/keys.rs` polls Win32 key state for the capture box (egui cannot see PrintScreen); while capturing, the settings process holds a named mutex (`platform::CaptureGuard`) and the main app ignores hotkeys. Start with Windows is the HKCU Run value `clippy`, not a config key.
```

- [ ] **Step 2: Manual checklist** (append a `## Settings window` section to `docs/manual-checklist.md`)

```
## Settings window
- [ ] Tray > Settings… opens it; clicking again while open does not open a second one.
- [ ] Capture a key combo with Ctrl+Shift+4 while the main app has it registered: no screenshot fires, the box shows the combo.
- [ ] Capture Shift+PrintScreen and an F-key alone: both accepted; capture plain `A`: rejected on Save.
- [ ] Browse… picks a folder; Save; next capture lands there without restarting.
- [ ] Add hotkey, set mode/folder/Save-only, Save: key works; Remove it, Save: key stops.
- [ ] Hand-add a `# comment` and an unknown key to config.toml, Save from the window: both still there.
- [ ] Start with Windows ticked: shows under Task Manager > Startup apps; unticked: gone.
- [ ] Break config.toml, open Settings: warning shown; Save: config.toml.bad holds the broken text.
```

- [ ] **Step 3: Spec pointer** — append one line to the 2026-10-14 spec: `Update 2026-10-15: a settings window was added; see docs/superpowers/specs/2026-10-15-settings-window-design.md.`

- [ ] **Step 4: Final live run with the real app**

Kill any running clippy, build release, start the main app, open Tray > Settings… through the tray (or `clippy.exe --settings`), change the save folder to a scratch folder, Save, trigger a capture with a configured hotkey, and confirm the PNG lands in the scratch folder. Restore the user's original `config.toml` afterwards (copy it aside first). Delete only files you created.

- [ ] **Step 5: Commit and push**

```bash
git add -A && git commit -m "docs: settings window notes and checklist

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>" && git push
```
