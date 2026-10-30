# snapr

A small, fast screenshot tool for Windows. Press a hotkey, pick a region, window or the whole screen, mark it up, and it lands on your clipboard and in a folder as a PNG.

No image editor, no OCR, no upload, no account. One exe.

![snapr: hotkey, select, annotate, done](docs/demo.gif)

## Download

1. Grab `snapr-<version>-windows-x64.zip` from the [latest release](https://github.com/hieuuk/snapr/releases/latest).
2. Unzip it anywhere and run `snapr.exe`. It sits in the system tray; there is no installer.
3. Windows SmartScreen may warn that the app is unrecognised because the exe is not code-signed. Click **More info**, then **Run anyway**.

Each release has a `.sha256` file next to the zip if you want to check the download:

```powershell
(Get-FileHash snapr-v0.1.0-windows-x64.zip -Algorithm SHA256).Hash
```

## How it works

**1. Press `Ctrl+Shift+1`.** The screen freezes. Drag a region, or just click: hovering highlights the window, button or panel under the cursor, and a click picks it.

![Hover highlights the control under the cursor](docs/pick.png)

**2. Mark it up.** A toolbar appears under the selection: line or arrow, rectangle, text note, blur, and a select tool to move or resize what you drew.

![Annotating a selection](docs/annotate.png)

**3. Press `Enter`.** The image is on your clipboard and saved as a PNG. `Esc` cancels at any point.

![The saved PNG](docs/result.png)

| Default hotkey | Mode |
|---|---|
| `Ctrl+Shift+1` | Region (drag, or click a window or control) |
| `Ctrl+Shift+2` | Full screen (the monitor under the cursor) |
| `Ctrl+Shift+3` | Window |

You can add as many extra hotkeys as you like. Each one gets its own mode, folder and output: clipboard only, file only, or both.

### Annotation keys

| Key | Action |
|---|---|
| `1` - `5` | Line, Rectangle, Note, Blur, Select |
| `Ctrl+Z` | Undo |
| `Ctrl+Shift+Z` / `Ctrl+Y` | Redo |
| `Delete` | Remove the selected shape |
| `Enter` / `Esc` | Finish / cancel |

The toolbar sets the colour and size, and turns the arrowhead on or off. The on-screen blur is a quick preview; the saved image gets the real full-resolution blur.

## Settings

Right-click the tray icon and choose **Settings...**.

![Settings window](docs/settings.png)

Everything is stored in `%APPDATA%\snapr\config.toml`, which you can also edit by hand. Changes apply immediately, without a restart. Comments and unknown keys in that file are kept when you save from the window.

| Option | Default | What it does |
|---|---|---|
| `save_dir` | `Pictures\Screenshots` | Where PNGs go |
| `filename_format` | `snapr_%Y-%m-%d_%H-%M-%S` | strftime pattern; `.png` is added |
| `snap_windows` | `true` | Region mode: hovering highlights a window, and a click picks it |
| `detect_controls` | `true` | ...and the control under the cursor |
| `[hotkeys]` | see above | `region`, `fullscreen`, `window` |
| `[[bindings]]` | none | Extra hotkeys: `keys`, `mode`, `save_dir`, `filename_format`, `clipboard`, `save` |
| `[annotate]` | rect, red, size 3 | Default tool, colour and size, and whether notes get a background |
| `[telemetry] enabled` | `false` | See [Privacy](#privacy) |

Example extra hotkey:

```toml
[[bindings]]
keys = "shift+printscreen"
mode = "region"
save_dir = 'C:\Users\you\Pictures\Work'
clipboard = true
save = true
```

**Start with Windows** is a checkbox in the settings window. The tray menu also opens the screenshots folder, the config file and the log.

## Privacy

Nothing leaves your PC. snapr makes no network connections.

If you set `[telemetry] enabled = true`, snapr writes a local `usage.jsonl` so you can see how you use it. It records counts, timings and mode names only: never pixels, note text, window titles or file paths. It is off by default.

## Known limits

- Windows 10 and 11 only.
- Some apps block capture and come out black. Signal with *Screen security* turned on is one example; turn that setting off in the app.
- One monitor per capture, and no scrolling capture.
- Notes use system fonts for CJK and symbols. Emoji are drawn in monochrome.

## Build from source

Requires a recent stable Rust toolchain.

```
cargo build --release   # target\release\snapr.exe
cargo test
cargo clippy --all-targets
```

Overlay, hotkeys and tray need a real desktop, so they have no automated tests. Before a release, run through [docs/manual-checklist.md](docs/manual-checklist.md).

## License

[MIT](LICENSE)
