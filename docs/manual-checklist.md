# Manual checklist

`capture`, `hotkeys`, `tray` and `overlay` need a real desktop, so unit tests don't cover them. Run through this before a release. Use `cargo run --release`.

Defaults: `Ctrl+Shift+1` region, `Ctrl+Shift+2` fullscreen, `Ctrl+Shift+3` window. Config: `%APPDATA%\snapr\config.toml`.

## Capture modes
- [ ] Region: drag selects; selection handles (corners and edge midpoints) resize it; Enter saves a PNG of exactly the selection size.
- [ ] Region: hovering highlights the window under the cursor; a plain click (no drag) picks it; a real drag still draws a free region; `snap_windows = false` turns the hover/click off. With `detect_controls = true` (default) hovering inside a window narrows to the control under the cursor (button, panel, list row) once its UI Automation walk finishes; `false` falls back to whole windows.
- [ ] Fullscreen: overlay opens straight in edit; Enter saves a full-monitor PNG.
- [ ] Window: hover highlights the window under the cursor; click selects it; Enter saves.
- [ ] Esc cancels from every state; nothing is saved or copied.
- [ ] Pressing a capture hotkey while the overlay is open does nothing.
- [ ] Output is on the clipboard (paste into an image editor) and in `save_dir`.
- [ ] Repeat region on a high-DPI (scaled > 100%) monitor and on a secondary monitor with the cursor on it: saved size equals physical pixels, annotations line up with what was on screen.

## Annotation
- [ ] Keys 1-5 switch Line / Rect / Note / Blur / Select; toolbar buttons match.
- [ ] Line (with and without Arrow), Rect, Blur: drawn on screen as in the saved PNG. Blur preview is approximate; the saved blur is the real one.
- [ ] Note: click, type, Enter places it; Esc discards; clicking elsewhere places it.
- [ ] Blur hides a line drawn underneath it.
- [ ] Select: click a shape, drag to move, drag handles to resize, Delete removes.
- [ ] Ctrl+Z undo, Ctrl+Shift+Z / Ctrl+Y redo, including after move/resize/delete.
- [ ] Changing colour or size with a shape selected restyles it (undoable).
- [ ] Shapes dragged partly outside the selection are clipped in the saved PNG.

## Config hot reload (app stays running)
- [ ] Change `save_dir`: next capture lands in the new folder.
- [ ] Change a hotkey: old key stops working, new key works.
- [ ] Set a hotkey another app owns: app keeps running, `snapr.log` has an error line, other hotkeys still work.
- [ ] Save an invalid TOML file: `snapr.log` has an error, old config still active.
- [ ] Toggle `[telemetry] enabled`: `usage.jsonl` starts/stops growing. Note text never appears in it.
- [ ] Point `save_dir` at an unwritable place: clipboard still receives the image.

- [ ] Add a `[[bindings]]` entry with its own `save_dir`: that key saves there, `clipboard = false` skips the clipboard.

## Reliability
- [ ] Launch a second copy: message box says it is already running; first copy unaffected.
- [ ] Break the config (invalid TOML): tray tooltip becomes `snapr - config error: ...`, old settings still work; fixing the file restores the tooltip.
- [ ] Tray > Quit while a save is running: the PNG is complete and the process exits.
- [ ] `filename_format = "%H:%M"` still saves (colons become `_`).
- [ ] Alt-tab away mid-drag (selection and annotation): the drag ends, no stuck rectangle.
- [ ] Ctrl+Z / Ctrl+Y / Delete during a live drag do nothing until you release.

## Tray
- [ ] Tray icon shows; Quit exits the process.

## Settings window
- [ ] Tray > Settings... opens it; clicking again while open does not open a second one.
- [ ] Capture a key combo with Ctrl+Shift+4 while the main app has it registered: no screenshot fires, the box shows the combo.
- [ ] Capture Shift+PrintScreen and an F-key alone: both accepted; capture plain `A`: rejected on Save.
- [ ] Browse... picks a folder; Save; next capture lands there without restarting.
- [ ] Add hotkey, set mode/folder/Save-only, Save: key works; Remove it, Save: key stops.
- [ ] Hand-add a `# comment` and an unknown key to config.toml, Save from the window: both still there.
- [ ] Start with Windows ticked: shows under Task Manager > Startup apps; unticked: gone.
- [ ] Break config.toml, open Settings: warning shown; Save: config.toml.bad holds the broken text.

## Linux (KDE Plasma)
Install with `packaging/linux/install.sh` (needed for KWin's screenshot permission). Config: `~/.config/snapr/config.toml`. Run once on Wayland and, if possible, on Plasma X11.
- [ ] Ctrl+Shift+1/2/3 open the overlay on the monitor under the cursor, above the panel, with keyboard focus (Esc closes it).
- [ ] `snapr.log` has no "falling back to the desktop portal" line (the KWin permission works).
- [ ] The shortcuts are listed under System Settings > Keyboard > Shortcuts > Snapr. Changing a hotkey in Snapr's settings updates that list and removes the old entry.
- [ ] Settings > Capture records Ctrl+Shift+3 and PrintScreen without firing a screenshot or Spectacle; after Esc or a recorded key, the global shortcuts work again.
- [ ] Paste works in a Wayland app (e.g. Dolphin or Kate) and in an X11 app, also a minute after the capture.
- [ ] Tray icon shows in the Plasma system tray; left-click opens Settings; menu items open the folder, config and log (xdg-open); Quit exits within 3 s.
- [ ] Start at login toggle creates or removes `~/.config/autostart/snapr.desktop`; after logging out and in, snapr is running.
- [ ] Starting snapr a second time shows "already running" and exits.
