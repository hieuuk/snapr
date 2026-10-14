# Clippy — Design Spec

Date: 2026-10-14

## Goal

Fast, simple screenshot tool for Windows, written in Rust. ShareX's capture flow without the bloat: capture modes, region selection, and on-screen annotation (line, rectangle, note, blur). No full image editor, no settings screen, no OCR, no upload.

## Scope

**In:**
- Capture modes: region, fullscreen (monitor under cursor), window.
- Annotation on a frozen screen: line (optional arrowhead), rectangle, note (text), blur.
- Select tool: move, resize, delete shapes after drawing.
- Undo and redo.
- Small on-screen toolbar: tool buttons, color swatches, size selector, arrow toggle.
- Output: copy to clipboard and auto-save PNG to a configured folder. No prompts.
- Config file with hot reload.
- Optional local usage telemetry (off by default).
- Windows only. Background app with tray icon and global hotkeys.

**Out (YAGNI):** freehand drawing, multi-monitor spanning selections, upload/sharing, OCR, settings UI, image editor, all-monitors capture.

## Stack

Rust with: `eframe`/`egui` (overlay + toolbar), `xcap` (capture), `global-hotkey`, `tray-icon`, `arboard` (clipboard), `notify` (config watch), `image` (PNG + blur), `serde` + `toml` (config), `arc-swap` (shared config).

The overlay is the riskiest part (borderless fullscreen transparent window on Windows). Because capture, hotkeys, config and annotation do not depend on the UI toolkit, `overlay` can be replaced later (e.g. with direct Win32) without touching the rest.

## Architecture

One background process. Starts hidden, shows a tray icon (Quit only). A global hotkey triggers capture; the overlay window opens, finishes or cancels, then hides. The process stays alive so hotkeys respond instantly. A second hotkey press while the overlay is open is ignored.

Single crate, one module per responsibility:

| Module | Job | Depends on |
|---|---|---|
| `config` | Load `config.toml`, watch it, publish current `Config` via `Arc<ArcSwap<Config>>`. Bad file keeps old config and logs the error. | `notify`, `serde`, `toml` |
| `capture` | `grab(mode) -> Image` for fullscreen, region source, and window list. Returns raw pixels and monitor/window rects. | `xcap` |
| `hotkeys` | Register one global hotkey per mode from config; re-register on config change. Sends `CaptureRequest(mode)` on a channel. | `global-hotkey` |
| `tray` | Tray icon with Quit. | `tray-icon` |
| `overlay` | egui window: shows frozen screenshot, region/window pick, hosts editor and toolbar. Returns `Option<Image>` (`None` = cancelled). | `eframe`, `annotate` |
| `annotate` | Shape model (line, rect, note, blur), hit-testing, move/resize, undo/redo history, rendering onto a pixel buffer. No UI types. | `image` |
| `output` | Copy to clipboard; save PNG to configured folder with formatted name. Clipboard and save are independent. | `arboard`, `image` |
| `telemetry` | `event(name, fields)`; no-op when disabled; writes JSONL from a background thread. | `serde_json` |
| `main` | Wires everything together. | all |

Files: `src/main.rs, config.rs, capture.rs, hotkeys.rs, tray.rs, overlay.rs, annotate.rs, output.rs, telemetry.rs`.

### Data flow

`hotkey → capture.grab → overlay (pick region → annotate → Enter) → annotate.render → output (clipboard + PNG)`

The screen is captured before the overlay appears, so the user annotates a frozen frame. Fullscreen mode skips the pick state.

## Overlay behavior

State machine:

1. **Pick** — frozen screenshot dimmed, crosshair cursor.
   - Region: drag a rectangle; edges resizable afterward.
   - Window: window under cursor highlighted; click to select. Minimized/invisible windows excluded.
   - Fullscreen: skipped.
2. **Edit** — selection bright, rest dimmed, toolbar beside the selection. Annotations clipped to the selection.
3. **Done** — Enter crops, renders, hands to `output`. Esc cancels from any state and discards everything.

### Tools

| Tool | Behavior |
|---|---|
| Line | Drag start→end. Arrowhead toggle on toolbar. |
| Rectangle | Drag corner-to-corner outline, no fill. |
| Note | Click to place, type text in current color/size. Background box optional via config. |
| Blur | Drag a rectangle; region blurred at render time. |
| Select | Click a shape to select; drag body to move; drag handles to resize (line: endpoints; rect/blur/note: corners); `Delete` removes. |

Keys: `1`–`5` pick tools (5 = select), `Ctrl+Z` undo, `Ctrl+Shift+Z` / `Ctrl+Y` redo, `Delete` remove selected, `Enter` finish, `Esc` cancel.

### History

Undo/redo store whole-list snapshots of `Vec<Shape>`. A new action clears the redo stack.

### Rendering

The overlay draws shapes live. On finish, `annotate` re-renders onto the cropped pixels so the saved image matches what was seen. Blur always reads the **original** pixels, never the annotated buffer, so shapes under a blur do not show through and moved blurs stay correct. Hit-testing (`hit(point) -> Option<ShapeId>`, `handle_at(point)`) lives in `annotate`.

The overlay works in physical pixels so output matches real screen resolution on scaled displays.

## Config

`%APPDATA%\clippy\config.toml`, created with defaults on first run.

```toml
save_dir = "<Pictures>\\Screenshots"
filename_format = "..."        # timestamp pattern

[hotkeys]
region = "..."
fullscreen = "..."
window = "..."

[annotate]
default_tool = "..."
default_color = "..."
default_size = ...
palette = [...]
note_background = false

[telemetry]
enabled = false
max_file_mb = 10
```

Exact default values are chosen during implementation and documented in the generated default file.

### Hot reload

`notify` watches the file. Events are debounced (~200 ms) and the file is re-read afterward, since editors often save via temp-file rename. On successful parse the new `Config` is swapped in and hotkeys are re-registered. On parse error the old config stays active and the error is logged. The telemetry toggle reloads the same way.

## Errors and edge cases

- Hotkey already taken: log, keep running, skip that hotkey.
- Save folder missing: create it. If creating or saving fails, clipboard copy still happens (and vice versa).
- Capture failure (e.g. protected window): abort that capture, keep running.
- Overlay already open: ignore further hotkey presses.
- No popups for errors; feedback is the log.

## Logging and telemetry

Two files in `%APPDATA%\clippy\`:

- `clippy.log` — plain diagnostic log (errors, warnings, startup). Always on.
- `usage.jsonl` — telemetry, one JSON object per line, appended. Written only when `[telemetry] enabled = true`. Off by default. Local only, never transmitted. Rotates to `usage.1.jsonl` past `max_file_mb`.

Every line has timestamp, event name, session id.

**Recorded:**
- Capture: mode, hotkey-to-overlay latency (ms), capture time, monitor and DPI, finished vs cancelled.
- Session: time in pick and edit states, selection size.
- Annotation: tools used and count per tool, undo/redo/move/resize/delete counts, color and size chosen, tool switches.
- Output: PNG size (bytes), save duration, clipboard result, failure reasons.
- App: config reloads (success/failure), hotkey registration failures, app version.

**Never recorded:** screenshot pixels, note text (character count only), window titles, file paths.

Writes happen on a background thread so they never slow capture.

## Testing

Unit tests for modules with no UI/OS dependency:

- `annotate`: hit-testing, handle detection, move/resize math, undo/redo, blur from original pixels, render of a known shape set against an expected image.
- `config`: parsing, defaults for missing fields, bad file keeps old config.
- `telemetry`: disabled writes nothing; enabled writes valid JSONL; rotation at size limit; note text never appears in output.
- `output`: filename formatting; save to a temp folder.

`capture`, `hotkeys`, `tray`, and the egui `overlay` need a real desktop: covered by a manual checklist kept in the repo (region, fullscreen, window on a high-DPI display; hotkey conflict).

Update 2026-10-15: a settings window was added; see docs/superpowers/specs/2026-10-15-settings-window-design.md.
