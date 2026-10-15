# snapr

A small, fast screenshot tool for Windows. Press a hotkey, pick a region, window or the whole screen, mark it up, and it lands on your clipboard and in a folder as a PNG.

No image editor, no OCR, no upload, no account. One exe.

![Settings window](docs/settings.png)

## Use

1. Run `snapr.exe`. It sits in the system tray.
2. Press a hotkey (defaults below). The screen freezes.
3. Drag a region, or click a window (hover highlights windows and the controls inside them).
4. Annotate if you want, then press **Enter**. The result is copied to the clipboard and saved as a PNG. **Esc** cancels.

| Default hotkey | Mode |
|---|---|
| `Ctrl+Shift+1` | Region (drag, or click a window) |
| `Ctrl+Shift+2` | Full screen (monitor under the cursor) |
| `Ctrl+Shift+3` | Window |

Add as many extra hotkeys as you like, each with its own mode, folder and output (clipboard only, file only, or both).

### Annotation

Keys `1`-`5` pick the tool: **Line** (optional arrowhead), **Rectangle**, **Note** (text), **Blur**, **Select**. A select tool moves and resizes anything you drew. `Ctrl+Z` undo, `Ctrl+Shift+Z` / `Ctrl+Y` redo, `Delete` removes the selected shape. The toolbar sets colour and size.

## Settings

Right-click the tray icon and choose **Settings...**. Everything is stored in `%APPDATA%\snapr\config.toml`, which you can also edit by hand; changes apply immediately without a restart. Comments and unknown keys in that file are kept when you save from the window.

| Option | Default | What it does |
|---|---|---|
| `save_dir` | `Pictures\Screenshots` | Where PNGs go |
| `filename_format` | `snapr_%Y-%m-%d_%H-%M-%S` | strftime pattern, `.png` is added |
| `snap_windows` | `true` | Region mode: hover highlights a window, a click picks it |
| `detect_controls` | `true` | ...and the control under the cursor |
| `[hotkeys]` | see above | `region`, `fullscreen`, `window` |
| `[[bindings]]` | none | Extra hotkeys: `keys`, `mode`, `save_dir`, `filename_format`, `clipboard`, `save` |
| `[annotate]` | rect, red, size 3 | Default tool, colour, size, note background |
| `[telemetry] enabled` | `false` | See below |

Start with Windows is a checkbox in the settings window.

## Privacy

Nothing leaves your PC. With `[telemetry] enabled = true`, snapr writes a local `usage.jsonl` of counts, timings and mode names (never pixels, note text, window titles or file paths) so you can see how you use it. It is off by default.

## Known limits

- Windows only.
- Some apps (for example Signal with *Screen security* on) block capture and come out black; turn that setting off in the app.
- One monitor per capture; no scrolling capture.
- Notes use a Latin font; emoji and CJK text will not render in the saved image.

## Build

```
cargo build --release   # target\release\snapr.exe
cargo test
```

Upgrading from the old name `clippy`: your config in `%APPDATA%\clippy` is copied to `%APPDATA%\snapr` on first run.

## License

MIT
