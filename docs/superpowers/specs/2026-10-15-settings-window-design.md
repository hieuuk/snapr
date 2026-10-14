# Settings window design

Date: 2026-10-15. Status: awaiting review.

## Intent

Users change settings in a window instead of editing `config.toml`. This reverses the original "no settings screen" rule; that was the author's call. `config.toml` stays the source of truth and stays hand-editable.

Success: every option in `config.toml` that a normal user would change can be changed and saved in the window, a saved change takes effect in the running app without a restart, and hand-written comments and unknown keys in the file survive a save.

## Non-goals

- No live preview of annotations, no theming, no import/export, no per-setting help pages.
- No palette editor (the colour list stays in the file; the window sets only the default colour).
- No editing of `[telemetry] max_file_mb` (file only).

## Architecture

Second run of the same exe: `clippy.exe --settings` opens one eframe window and exits when closed. The tray menu gets a **Settings…** item that spawns `current_exe --settings`.

- The settings process never talks to the main process. It writes `config.toml`; the main process's existing watcher reloads it (200 ms debounce, errors keep the old config and show in the tray tooltip).
- `main.rs` checks `--settings` before the single-instance mutex and before creating the tray/hotkeys. The settings mode has its own mutex (`Local\clippy-settings`): if it is held, the new process exits silently.
- Why not an in-process second viewport: the main viewport is hidden, and a visible child of a hidden root is unverified on Windows; a separate process also cannot destabilise capture.

## Units

| Unit | Responsibility | Depends on |
|---|---|---|
| `settings/model.rs` | `Draft` (editable copy of config + autostart flag), `validate(&Draft) -> Vec<FieldError>`, `Draft::from_config`, `Draft::apply_to(&mut toml_edit::DocumentMut)`. No UI types. | `config` |
| `settings/keys.rs` | VK code -> global-hotkey key name table; `format_hotkey(mods, key) -> String`; polling capture state machine. | `windows-sys`, `global-hotkey` (tests) |
| `settings/autostart.rs` | Read/set/remove `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `clippy`. | `windows-sys` registry |
| `settings/ui.rs` | egui `App`: sections, widgets, Save/Cancel, error display. | the three above, `rfd` |
| `tray.rs` | Adds **Settings…** menu item. | `platform` |

## Behaviour

- **Sections:** General (save folder + Browse…, filename pattern + live preview, Start with Windows), Hotkeys (region/fullscreen/window), Extra hotkeys (list: keys, mode dropdown, optional folder + Browse…, Clipboard, Save, Remove; Add button), Capture (snap_windows, detect_controls; detect_controls disabled while snap_windows is off), Annotation (default tool dropdown, default colour picker, size slider 1–40, note background), Privacy (telemetry).
- **Key capture:** clicking a key box enters capture mode ("Press keys…"). While capturing, key state is polled with `GetAsyncKeyState` (egui cannot see PrintScreen). A capture finishes when a non-modifier key goes down; the result is modifiers + key as e.g. `ctrl+shift+4` or `shift+printscreen`. Esc cancels. A hotkey with no modifier is allowed only for F-keys and PrintScreen; otherwise it is rejected ("add Ctrl, Shift or Alt").
- **Validate on Save (blocks Save, shows message under the field):** every hotkey string parses with `global_hotkey::hotkey::HotKey::from_str`; no two hotkeys (built-in + extra) are identical; save folder non-empty; filename pattern renders to a non-empty legal name; extra-hotkey folder, if set, non-empty.
- **Save:** read the existing file (or defaults text if missing) into `toml_edit::DocumentMut`; set only known keys from the draft; remove an extra-binding table's optional keys when left blank; write to `config.toml.tmp` in the same dir then rename over `config.toml`. Autostart is applied to the registry on Save, not written to the file. After a successful save the window shows "Saved. Changes apply now." plus, if any hotkey was changed, "If a key does nothing, another program may own it (see clippy.log)."
- **Cancel / close:** discards edits. Closing with unsaved edits does not prompt (YAGNI).
- **External edits while open:** the window loads the file once at start; Save overwrites known keys only, so unrelated hand edits survive but edits to the same keys made while the window is open are lost. Documented, not handled.
- **Invalid existing file at open:** show the parse error and open with defaults; Save writes a clean file (the broken one is first copied to `config.toml.bad`).

## Error handling

- Registry write fails: show "Could not change Start with Windows: <os error>"; the rest still saves.
- File write fails (permissions, locked): show the error, keep the draft, stay open.
- Folder dialog unavailable: ignore, text box still works.

## Testing

Unit tests (written first):
- `model`: round-trip `Config` -> `Draft` -> toml -> `Config` equals the original; a document with comments and an unknown key keeps both after `apply_to`; blank optional folder removes the key; each validation rule has a failing and a passing case.
- `keys`: table maps A–Z, 0–9, F1–F24, PrintScreen, arrows, Insert/Delete/Home/End/PageUp/PageDown, Space; `format_hotkey` output parses with `HotKey::from_str` for every table entry (property test over the table).
- `autostart`: pure formatting of the registry value (quoted exe path); registry calls covered by the manual checklist.

Live: run `clippy.exe --settings`, check it renders (screenshot), drive Save with simulated input against a temp config path (`--config <path>` flag used only by tests) and assert the file contents.

Manual checklist additions: key capture of PrintScreen and a modified F-key, Browse… dialog, Start with Windows appears in Task Manager > Startup, hot reload after Save while the main app runs.

## Docs

`CLAUDE.md`: replace "Deliberately no ... settings UI" with the new architecture note (settings is a separate `--settings` run that edits the file). Original design spec gets a one-line pointer to this document.

## New dependencies

`toml_edit` (comment-preserving writes), `rfd` (native folder dialog). `windows-sys` gains `Win32_System_Registry` and `Win32_UI_Input_KeyboardAndMouse`.
