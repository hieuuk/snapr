# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Snapr is a small screenshot tool in Rust for Windows and KDE Plasma (Linux): global hotkey -> frozen-screen overlay (region / fullscreen / window) -> annotate (line, rect, note, blur) -> clipboard + auto-saved PNG. Deliberately no image editor, OCR or upload.

## Commands

- Build / run: `cargo run --release` (release is a GUI-subsystem exe with no console; debug keeps the console)
- All tests: `cargo test`; one test: `cargo test annotate::model::tests::undo_redo_round_trip`
- Desktop smoke test for capture (ignored by default): `cargo test capture -- --include-ignored --nocapture`
- Lint: `cargo clippy --all-targets`
- Linux KWin capture smoke test (ignored by default): `cargo test kwin -- --include-ignored --nocapture`
- Linux install for the current user: `packaging/linux/install.sh` (the KWin screenshot permission depends on its .desktop file; see below)
- Overlay, hotkeys and tray have no automated tests; use `docs/manual-checklist.md`.

## Architecture

One long-lived process. `main.rs` sets DPI awareness, loads config, starts telemetry and runs a single eframe app (`overlay::App`) whose window stays hidden until a hotkey fires.

- **Event flow.** Hotkey/tray/config-watcher handlers run on other threads or the OS callback; they push a `Cmd` onto an mpsc channel and call `ctx.request_repaint()`. `App::logic` (which eframe still calls while the window is hidden) drains the channel. `global-hotkey` and `tray-icon` objects must stay on the main thread, which is why config changes are forwarded as `Cmd::ConfigChanged` instead of re-registering hotkeys from the watcher thread.
- **Capture.** `capture::grab` freezes the monitor under the cursor (xcap) and lists visible windows (topmost first). The overlay then covers exactly that monitor using `SetWindowPos` in physical pixels.
- **Coordinates.** Everything in the overlay/annotation code is physical image pixels. `k = image_width / screen_width_in_points` converts egui points to pixels each frame instead of trusting `pixels_per_point`.
- **annotate/** has no UI types. `model.rs`: shapes, hit-testing, move/resize, undo/redo (whole-list snapshots; call `Doc::checkpoint()` before a live drag edit). `render.rs`: rasterises onto the cropped image; blur always samples the original pixels so shapes beneath a blur don't show through. Shapes are kept in full-screen coordinates while editing and translated to selection-local at finish.
- **Blur preview** on screen is a quarter-res texture built on a worker thread at capture time; the saved blur is the real full-res one, so they differ slightly.
- **Output** (`output::emit`) runs on a background thread after the overlay hides; clipboard and PNG save are independent (one failing doesn't stop the other).
- **Click-to-pick (region mode).** `snap_windows` highlights the window under the cursor; a click without a real drag picks it. `detect_controls` adds `controls.rs`: a worker thread walks the top 12 windows' UI Automation trees (capped: 1500 elements, depth 12, 500 ms) and hover picks the smallest control rect. Needed because the overlay is topmost, so live `ElementFromPoint` would only hit snapr.
- **Bindings.** `[[bindings]]` in config add hotkeys with their own `mode`, `save_dir`, `filename_format`, `clipboard`, `save`. `hotkeys::parse_all` turns config into `(Mode, Target, HotKey)`; `Target` rides the `Session` to `output::emit`.
- **Settings window.** `snapr.exe --settings [--config PATH]` (opened from the tray) is a separate eframe process. `settings/model.rs` holds `Draft`, validation and a comment-preserving save (`toml_edit`, temp file + rename); the running app picks the change up through the normal config hot reload. `settings/keys.rs` polls Win32 key state for the capture box (egui cannot see PrintScreen); while capturing, the settings process holds a named mutex (`platform::CaptureGuard`) and the main app ignores hotkeys. Start with Windows is the HKCU Run value `snapr`, not a config key.
- **Config** (`%APPDATA%\snapr\config.toml`) is hot-reloaded: `notify` watches the parent dir (editors save via rename), debounced 200 ms, parsed into `Arc<ArcSwap<Config>>`. A bad file keeps the previous config. Defaults for every field.
- **Rename.** The app was `clippy` before `snapr`; `config::migrate_legacy` copies `%APPDATA%\clippy\config.toml` to the new folder once. Tray menu: Settings, Open screenshots folder / config / log (via `explorer`), Quit. CI is `.github/workflows/ci.yml`; pushing a `v*` tag builds the zip + sha256 release.
- **Telemetry** (`usage.jsonl`, off by default, local only) records counts/timings/enums only. Never log pixels, note text (length only), window titles or paths. Diagnostics go to `snapr.log` (only `snapr::` targets, to hide wgpu noise).

## Linux (KDE Plasma)

OS-specific code sits behind `cfg`: `platform/{windows,linux}.rs` share one API (single instance, message boxes, `open_path`, show/hide overlay); `src/linux/` holds the KDE backends. Windows-only dependencies (`windows-sys`, `xcap`, `tray-icon`, `uiautomation`) are target-gated in Cargo.toml.

- **Window system.** eframe is forced onto X11 (XWayland under Wayland) via `platform::tune_native_options`, because Wayland clients cannot hide, position or keep themselves on top. `linux/x11.rs` (x11rb) sets fullscreen/above before map, activates with source indication 2 after map, finds monitor origins via RandR (output names match KWin's) and reads key state for the settings capture box.
- **Capture** (`linux/kwin.rs`). A KWin script (loaded over D-Bus, ~4 ms) reports cursor, screens and the window stack back to a zbus object. Pixels come from `org.kde.KWin.ScreenShot2.CaptureScreen`, which KWin only allows when a .desktop file whose `Exec` is the binary's canonical path lists `X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2` (written by `install.sh`). Otherwise it falls back to the XDG screenshot portal and deletes the file it writes.
- **Hotkeys** (`linux/shortcuts.rs`). kglobalaccel over D-Bus: action `hk-<HotKey::id hex>`, `setShortcut` with NoAutoloading so the config wins, stale actions unregistered on apply. Shift+digit also registers the US-shifted symbol (`Ctrl+!`). On Plasma 6 Wayland `blockGlobalShortcuts` does nothing; the settings capture box grabs the X11 keyboard instead (XWayland turns that into a shortcut inhibitor).
- **Tray** is a StatusNotifierItem (`ksni`). **Autostart** is `~/.config/autostart/snapr.desktop`. **Clipboard**: one `arboard::Clipboard` is kept alive (an X11 owner serves pastes).
- Testing without a keyboard: python-evdev with `/dev/uinput` (user is in group `input`) can send real key and pointer events that KWin treats as hardware.

## Gotchas

- `notify` on Linux reports file *reads* (inotify access events); the config watcher ignores `EventKind::Access`, or every reload would trigger the next.
- Default hotkeys are Ctrl+Shift+1/2/3; another app may already own a key. Registration failures are logged and skipped, not fatal.
- `platform/`: single-instance lock and message boxes (release builds have no console, so startup failures must be shown there). Quit waits up to 3 s for in-flight saves (`PENDING_OUTPUT`), then closes the viewport; do not use `process::exit`.
- Config errors show in the tray tooltip (`App::set_config_error`); the tray accessibility name does not mirror it, so verify via `snapr.log`.
- Dependencies are recent (eframe 0.36: `App::ui`/`logic`, not `update`); check the source in `~/.cargo/registry` rather than older docs.
