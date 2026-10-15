//! The eframe app: owns hotkeys + tray, and shows the frozen-screen editor on demand.
//! All editor coordinates are physical image pixels; `k` converts egui points -> pixels.

use crate::annotate::{self, Doc, Handle, Pos, ShapeKind, pos, render};
use crate::capture::{self, Mode, Shot};
use crate::config::{self, Config, Shared, Target, parse_color};
use crate::hotkeys::Hotkeys;
use crate::{output, telemetry};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Key, Pos2, Rect, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos, ShowWindow,
};

/// Output threads still running; Quit waits for these so a PNG is never cut short.
static PENDING_OUTPUT: AtomicUsize = AtomicUsize::new(0);

pub enum Cmd {
    Hotkey(u32),
    /// A reload attempt finished: `None` = applied, `Some(msg)` = bad file, old config kept.
    ConfigReloaded(Option<String>),
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Line,
    Rect,
    Note,
    Blur,
    Select,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Line => "line",
            Tool::Rect => "rect",
            Tool::Note => "note",
            Tool::Blur => "blur",
            Tool::Select => "select",
        }
    }
    fn from_name(s: &str) -> Tool {
        match s {
            "line" => Tool::Line,
            "note" => Tool::Note,
            "blur" => Tool::Blur,
            "select" => Tool::Select,
            _ => Tool::Rect,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Pick,
    Edit,
}

#[derive(Clone, Copy)]
enum Drag {
    None,
    Selecting(Pos2),
    /// Handle direction plus the selection rect at drag start.
    ResizeSel(i8, i8, Rect),
    Draw(Pos2),
    Move(u64, Pos2),
    /// Shape id, handle, and the fixed opposite corner for rect-like shapes.
    ResizeShape(u64, Handle, Option<Pos>),
}

struct NoteEdit {
    at: Pos2,
    text: String,
    fresh: bool,
}

#[derive(Default)]
struct Stats {
    drawn: BTreeMap<&'static str, u32>,
    undo: u32,
    redo: u32,
    moved: u32,
    resized: u32,
    deleted: u32,
    tool_switches: u32,
}

enum Outcome {
    Continue,
    Cancel,
    Done(image::RgbaImage, Option<Rect>),
}

struct Session {
    mode: Mode,
    target: Target,
    /// How the selection was made: drag | window_click | control_click | window_mode | fullscreen.
    pick: &'static str,
    shot: Shot,
    tex: TextureHandle,
    blur_tex: Option<TextureHandle>,
    blur_rx: Option<mpsc::Receiver<egui::ColorImage>>,
    phase: Phase,
    sel: Option<Rect>,
    hover_window: Option<Rect>,
    /// Per-window control rects (index = `shot.windows`), filled by a worker thread.
    controls: Vec<Vec<capture::Rect>>,
    controls_rx: Option<mpsc::Receiver<(usize, Vec<capture::Rect>)>>,
    doc: Doc,
    tool: Tool,
    color: [u8; 4],
    size: f32,
    arrow: bool,
    drag: Drag,
    selected: Option<u64>,
    /// Snapshot taken when a move/resize drag starts; committed as one undo step on release.
    edit_before: Option<Vec<annotate::Shape>>,
    /// Toolbar restyle of the selected shape has already pushed its undo step this interaction.
    style_checkpointed: bool,
    note: Option<NoteEdit>,
    stats: Stats,
    opened: Instant,
    edit_started: Option<Instant>,
    pick_ms: u128,
    palette: Vec<[u8; 4]>,
    note_bg: bool,
}

enum State {
    Idle,
    Active(Box<Session>),
}

pub struct App {
    rx: mpsc::Receiver<Cmd>,
    cfg: Shared,
    hotkeys: Hotkeys,
    state: State,
    /// eframe can show the window after its first paint despite `with_visible(false)`.
    hid_frames: u8,
    tray: tray_icon::TrayIcon,
    /// None if the watcher could not start: the app then runs without hot reload.
    _watcher: Option<notify::RecommendedWatcher>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        cfg: Shared,
        cfg_path: std::path::PathBuf,
        cfg_err: Option<String>,
    ) -> Result<Self, String> {
        // Notes with CJK/emoji: let egui fall back to the same system fonts the saved image uses.
        let mut defs = egui::FontDefinitions::default();
        for (name, bytes) in annotate::render::system_fallbacks() {
            defs.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            defs.families.entry(egui::FontFamily::Proportional).or_default().push(name);
        }
        cc.egui_ctx.set_fonts(defs);
        let (tx, rx) = mpsc::channel();
        let mut hotkeys = Hotkeys::new()?;
        hotkeys.apply(&cfg.load());

        let ctx = cc.egui_ctx.clone();
        let t = tx.clone();
        global_hotkey::GlobalHotKeyEvent::set_event_handler(Some(move |e: global_hotkey::GlobalHotKeyEvent| {
            // The settings window is recording a key combo; it may be one that is registered here.
            if e.state == global_hotkey::HotKeyState::Pressed && !crate::platform::hotkey_capture_active() {
                let _ = t.send(Cmd::Hotkey(e.id));
                ctx.request_repaint();
            }
        }));
        let ctx = cc.egui_ctx.clone();
        let t = tx.clone();
        let cfg_for_menu = cfg.clone();
        let config_path = cfg_path.clone();
        tray_icon::menu::MenuEvent::set_event_handler(Some(move |e: tray_icon::menu::MenuEvent| {
            let open = |p: std::path::PathBuf| {
                // explorer opens folders, and files in their default app.
                if let Err(err) = std::process::Command::new("explorer").arg(&p).spawn() {
                    log::error!("cannot open {}: {err}", p.display());
                }
            };
            if e.id.0 == "folder" {
                let dir = cfg_for_menu.load().save_dir.clone();
                let _ = std::fs::create_dir_all(&dir);
                open(dir);
            } else if e.id.0 == "config" {
                open(config_path.clone());
            } else if e.id.0 == "log" {
                open(config_path.with_file_name("snapr.log"));
            } else if e.id.0 == "settings" {
                // Separate process: the settings window cannot disturb capture.
                match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--settings").spawn()) {
                    Ok(_) => {}
                    Err(err) => log::error!("cannot open settings: {err}"),
                }
            } else {
                let _ = t.send(Cmd::Quit);
                ctx.request_repaint();
            }
        }));
        let tray = crate::tray::build()?;

        let ctx = cc.egui_ctx.clone();
        let watcher = config::watch(cfg_path, cfg.clone(), move |err| {
            let _ = tx.send(Cmd::ConfigReloaded(err));
            ctx.request_repaint();
        })
        .map_err(|e| log::error!("config watcher failed, hot reload off: {e}"))
        .ok();

        telemetry::event("app_start", json!({ "version": env!("CARGO_PKG_VERSION") }));
        let app = Self { rx, cfg, hotkeys, state: State::Idle, hid_frames: 0, tray, _watcher: watcher };
        app.set_config_error(cfg_err.as_deref());
        Ok(app)
    }

    fn on_config_reloaded(&mut self, err: Option<String>) {
        self.set_config_error(err.as_deref());
        if err.is_some() {
            return;
        }
        let c = self.cfg.load();
        self.hotkeys.apply(&c);
        telemetry::set_enabled(c.telemetry.enabled, c.telemetry.max_file_mb);
        telemetry::event("config_reload", json!({}));
    }

    /// Tray tooltip doubles as the error display: there is no settings window to show it in.
    fn set_config_error(&self, err: Option<&str>) {
        let tip = match err {
            // Win32 tooltips hold 127 chars.
            Some(e) => format!("snapr - config error: {e}").chars().take(120).collect(),
            None => "snapr".to_string(),
        };
        if let Err(e) = self.tray.set_tooltip(Some(&tip)) {
            log::warn!("tray tooltip not updated: {e}");
        } else {
            log::info!("tray tooltip: {tip}");
        }
    }

    /// Let in-flight saves finish, flush telemetry, then close the (hidden) window.
    fn quit(&mut self, ctx: &egui::Context) {
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        while PENDING_OUTPUT.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        telemetry::event("app_quit", json!({}));
        telemetry::flush();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn start(&mut self, ctx: &egui::Context, frame: &eframe::Frame, mode: Mode, target: Target) {
        let t0 = Instant::now();
        let shot = match capture::grab() {
            Ok(s) => s,
            Err(e) => {
                log::error!("capture failed: {e}");
                telemetry::event("capture_failed", json!({ "mode": mode.name() }));
                return;
            }
        };
        let grab_ms = t0.elapsed().as_millis();
        let (w, h) = shot.image.dimensions();
        let max_side = ctx.input(|i| i.max_texture_side) as u32;
        if w > max_side || h > max_side {
            log::error!("monitor {w}x{h} exceeds GPU texture limit {max_side}; capture skipped");
            telemetry::event("capture_failed", json!({ "mode": mode.name(), "reason": "texture_limit" }));
            return;
        }
        let tex = ctx.load_texture(
            "shot",
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], shot.image.as_raw()),
            TextureOptions::LINEAR,
        );
        place_window(ctx, frame, shot.origin, (w, h));

        let cfg = self.cfg.load();
        let palette: Vec<[u8; 4]> = cfg.annotate.palette.iter().map(|s| parse_color(s)).collect();
        let (phase, sel) = match mode {
            Mode::Fullscreen => (Phase::Edit, Some(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32)))),
            _ => (Phase::Pick, None),
        };
        let now = Instant::now();
        let session = Session {
            mode,
            pick: match mode {
                Mode::Fullscreen => "fullscreen",
                Mode::Window => "window_mode",
                Mode::Region => "",
            },
            target,
            tex,
            blur_tex: None,
            blur_rx: Some(spawn_blur_preview(ctx, &shot.image)),
            phase,
            sel,
            hover_window: None,
            controls: vec![Vec::new(); shot.windows.len()],
            controls_rx: (mode == Mode::Region && cfg.snap_windows && cfg.detect_controls).then(|| spawn_controls(ctx, &shot)),
            doc: Doc::default(),
            tool: Tool::from_name(&cfg.annotate.default_tool),
            color: parse_color(&cfg.annotate.default_color),
            size: cfg.annotate.default_size.clamp(1.0, 40.0),
            arrow: false,
            drag: Drag::None,
            selected: None,
            edit_before: None,
            style_checkpointed: false,
            note: None,
            stats: Stats::default(),
            opened: now,
            edit_started: (phase == Phase::Edit).then_some(now),
            pick_ms: 0,
            palette,
            note_bg: cfg.annotate.note_background,
            shot,
        };
        telemetry::event(
            "overlay_open",
            json!({ "mode": mode.name(), "grab_ms": grab_ms, "latency_ms": t0.elapsed().as_millis(),
                    "monitor_w": w, "monitor_h": h, "scale": session.shot.scale_factor }),
        );
        self.state = State::Active(Box::new(session));
    }

    fn go_idle(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.state = State::Idle;
    }
}

fn hwnd_of(frame: &eframe::Frame) -> Option<*mut std::ffi::c_void> {
    frame.window_handle().ok().and_then(|h| match h.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    })
}

fn hide_native(frame: &eframe::Frame) {
    if let Some(hwnd) = hwnd_of(frame) {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

/// Walk the topmost windows' UI Automation trees off-thread; repaint as each one lands.
fn spawn_controls(ctx: &egui::Context, shot: &Shot) -> mpsc::Receiver<(usize, Vec<capture::Rect>)> {
    const TOP_WINDOWS: usize = 12;
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    let jobs: Vec<(usize, isize, capture::Rect)> =
        shot.windows.iter().zip(&shot.window_ids).enumerate().take(TOP_WINDOWS).map(|(i, (w, id))| (i, *id, *w)).collect();
    let (origin, size) = (shot.origin, shot.image.dimensions());
    std::thread::spawn(move || {
        for (i, id, w) in jobs {
            let rects = crate::controls::collect(id, origin, size, w);
            if tx.send((i, rects)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    rx
}

/// Cover exactly the monitor (physical pixels), topmost, and take focus.
fn place_window(ctx: &egui::Context, frame: &eframe::Frame, origin: (i32, i32), size: (u32, u32)) {
    if let Some(hwnd) = hwnd_of(frame) {
        unsafe {
            // Twice: moving onto a monitor with a different scale makes winit rescale the window
            // (WM_DPICHANGED); the second call runs after that and pins the exact physical rect.
            for _ in 0..2 {
                SetWindowPos(hwnd, HWND_TOPMOST, origin.0, origin.1, size.0 as i32, size.1 as i32, SWP_SHOWWINDOW | SWP_NOACTIVATE);
            }
            SetForegroundWindow(hwnd);
        }
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.hid_frames < 5 && matches!(self.state, State::Idle) {
            hide_native(frame);
            self.hid_frames += 1;
            ctx.request_repaint();
        }
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                Cmd::Quit => self.quit(ctx),
                Cmd::ConfigReloaded(err) => self.on_config_reloaded(err),
                Cmd::Hotkey(id) => {
                    // A second press while the overlay is open is ignored.
                    if matches!(self.state, State::Idle)
                        && let Some((mode, target)) = self.hotkeys.action_for(id) {
                            self.start(ctx, frame, mode, target);
                        }
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let State::Active(mut s) = std::mem::replace(&mut self.state, State::Idle) else { return };
        let cfg = self.cfg.load_full();
        match s.frame(&ctx, ui, &cfg) {
            Outcome::Continue => self.state = State::Active(s),
            Outcome::Cancel => {
                self.go_idle(&ctx);
                telemetry::event("capture", s.report("cancelled"));
            }
            Outcome::Done(img, sel) => {
                self.go_idle(&ctx);
                let mut report = s.report("finished");
                let target = s.target.clone();
                // Encode + write + clipboard off the UI thread so the next hotkey is never blocked.
                PENDING_OUTPUT.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let e = output::emit(&img, &cfg, &target);
                    if let Some(obj) = report.as_object_mut() {
                        obj.extend(
                            json!({
                                "sel_w": sel.map(|r| r.width()), "sel_h": sel.map(|r| r.height()),
                                "png_bytes": e.saved_bytes, "save_ms": e.save_ms, "clipboard_ok": e.clipboard_ok,
                            })
                            .as_object()
                            .cloned()
                            .unwrap_or_default(),
                        );
                    }
                    telemetry::event("capture", report);
                    PENDING_OUTPUT.fetch_sub(1, Ordering::SeqCst);
                });
            }
        }
    }

    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }
}

fn to_pos(p: Pos2) -> Pos {
    pos(p.x, p.y)
}
fn to_pos2(p: Pos) -> Pos2 {
    pos2(p.x, p.y)
}

const SEL_HANDLES: [(i8, i8); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];

fn sel_handle_pos(r: Rect, h: (i8, i8)) -> Pos2 {
    pos2(r.min.x + (h.0 + 1) as f32 * 0.5 * r.width(), r.min.y + (h.1 + 1) as f32 * 0.5 * r.height())
}

impl Session {
    fn report(&self, outcome: &str) -> serde_json::Value {
        json!({
            "mode": self.mode.name(),
            "outcome": outcome,
            "pick": self.pick,
            "controls_known": self.controls.iter().map(Vec::len).sum::<usize>(),
            "target_dir_override": self.target.save_dir.is_some(),
            "target_clipboard": self.target.clipboard, "target_save": self.target.save,
            "pick_ms": self.pick_ms,
            "edit_ms": self.edit_started.map(|t| t.elapsed().as_millis()).unwrap_or(0),
            "total_ms": self.opened.elapsed().as_millis(),
            "shapes_drawn": self.stats.drawn,
            "undo": self.stats.undo, "redo": self.stats.redo,
            "moved": self.stats.moved, "resized": self.stats.resized, "deleted": self.stats.deleted,
            "tool_switches": self.stats.tool_switches,
            "tool": self.tool.name(), "size": self.size,
            "color": format!("#{:02x}{:02x}{:02x}", self.color[0], self.color[1], self.color[2]),
        })
    }

    fn set_tool(&mut self, t: Tool) {
        if self.tool != t {
            self.tool = t;
            self.stats.tool_switches += 1;
            self.selected = None;
        }
    }

    fn enter_edit(&mut self) {
        self.phase = Phase::Edit;
        self.pick_ms = self.opened.elapsed().as_millis();
        self.edit_started = Some(Instant::now());
    }

    fn commit_note(&mut self) {
        if let Some(n) = self.note.take()
            && self.doc.add(ShapeKind::Note { pos: to_pos(n.at), text: n.text.clone() }, self.color, self.size).is_some() {
                *self.stats.drawn.entry("note").or_default() += 1;
                telemetry::event("note", telemetry::note_fields(&n.text));
            }
    }

    fn finish(&mut self, cfg: &Config) -> Outcome {
        let (w, h) = self.shot.image.dimensions();
        let Some(sel) = self.sel else { return Outcome::Cancel };
        let full = Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32));
        let r = sel.intersect(full);
        let (x, y) = (r.min.x.round() as u32, r.min.y.round() as u32);
        let (cw, ch) = ((r.width().round() as u32).min(w - x), (r.height().round() as u32).min(h - y));
        if cw == 0 || ch == 0 {
            return Outcome::Cancel;
        }
        let crop = image::imageops::crop_imm(&self.shot.image, x, y, cw, ch).to_image();
        let mut doc = self.doc.clone();
        for s in &mut doc.shapes {
            s.translate(-(x as f32), -(y as f32));
        }
        Outcome::Done(render::render(&crop, &doc, cfg.annotate.note_background), Some(r))
    }

    /// Topmost captured window under `p` (image pixels).
    fn window_at(&self, p: Pos2) -> Option<Rect> {
        self.window_index_at(p).map(|i| self.window_rect(i))
    }

    fn window_index_at(&self, p: Pos2) -> Option<usize> {
        self.shot.windows.iter().position(|w| w.contains(p.x, p.y))
    }

    fn window_rect(&self, i: usize) -> Rect {
        let w = &self.shot.windows[i];
        Rect::from_min_size(pos2(w.x as f32, w.y as f32), vec2(w.w as f32, w.h as f32))
    }

    /// Smallest known control under `p`, else its window.
    fn control_or_window_at(&self, p: Pos2) -> Option<Rect> {
        let i = self.window_index_at(p)?;
        match crate::controls::smallest_containing(&self.controls[i], p.x, p.y) {
            Some(c) => Some(Rect::from_min_size(pos2(c.x as f32, c.y as f32), vec2(c.w as f32, c.h as f32))),
            None => Some(self.window_rect(i)),
        }
    }

    fn frame(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, cfg: &Config) -> Outcome {
        let screen = ctx.content_rect();
        let (iw, ih) = self.shot.image.dimensions();
        let k = (iw as f32 / screen.width() + ih as f32 / screen.height()) * 0.5; // px per point
        let to_pt = |p: Pos2| pos2(screen.min.x + p.x / k, screen.min.y + p.y / k);
        let to_px = |p: Pos2| pos2((p.x - screen.min.x) * k, (p.y - screen.min.y) * k);
        let rect_pt = |r: Rect| Rect::from_min_max(to_pt(r.min), to_pt(r.max));
        let img_rect = Rect::from_min_size(Pos2::ZERO, vec2(iw as f32, ih as f32));

        // ---- keyboard
        let note_open = self.note.is_some();
        if !note_open {
            let (esc, enter, del, undo, redo, keys) = ctx.input(|i| {
                let cmd = i.modifiers.command;
                (
                    i.key_pressed(Key::Escape),
                    i.key_pressed(Key::Enter),
                    i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
                    cmd && !i.modifiers.shift && i.key_pressed(Key::Z),
                    cmd && ((i.modifiers.shift && i.key_pressed(Key::Z)) || i.key_pressed(Key::Y)),
                    [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5].map(|k| i.key_pressed(k)),
                )
            });
            if esc {
                return Outcome::Cancel;
            }
            if self.phase == Phase::Edit {
                if enter {
                    return self.finish(cfg);
                }
                for (i, t) in [Tool::Line, Tool::Rect, Tool::Note, Tool::Blur, Tool::Select].into_iter().enumerate() {
                    if keys[i] {
                        self.set_tool(t);
                    }
                }
                // History edits mid-drag would desync the live drag from the document.
                let idle = matches!(self.drag, Drag::None);
                if undo && idle && self.doc.undo() {
                    self.stats.undo += 1;
                    self.selected = None;
                }
                if redo && idle && self.doc.redo() {
                    self.stats.redo += 1;
                    self.selected = None;
                }
                if del
                    && idle
                    && let Some(id) = self.selected.take() {
                        self.doc.remove(id);
                        self.stats.deleted += 1;
                    }
            }
        }

        if let Some(rx) = &self.controls_rx {
            while let Ok((i, rects)) = rx.try_recv() {
                self.controls[i] = rects;
            }
        }

        // ---- pointer
        let (pressed, down, released, latest) = ctx.input(|i| {
            (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(), i.pointer.latest_pos())
        });
        let p = latest.map(to_px).map(|p| pos2(p.x.clamp(0.0, iw as f32), p.y.clamp(0.0, ih as f32)));
        let over_ui = ctx.is_pointer_over_egui() || ctx.egui_wants_pointer_input();

        if self.phase == Phase::Pick {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
            if self.mode == Mode::Window {
                self.hover_window = p.and_then(|p| self.window_at(p));
                if pressed
                    && let Some(w) = self.hover_window {
                        self.sel = Some(w);
                        self.enter_edit();
                    }
            } else if let Some(p) = p {
                // Region click-to-pick: hover shows the window under the cursor. Frozen while a
                // drag is live so a click (press+release, no real drag) still has its target.
                if matches!(self.drag, Drag::None) {
                    self.hover_window = cfg.snap_windows.then(|| self.control_or_window_at(p)).flatten();
                }
                if pressed {
                    self.drag = Drag::Selecting(p);
                } else if !down && !released && matches!(self.drag, Drag::Selecting(_)) {
                    // Lost mouse-up while picking: abandon the half-made selection.
                    self.drag = Drag::None;
                    self.sel = None;
                }
                if let Drag::Selecting(start) = self.drag {
                    self.sel = Some(Rect::from_two_pos(start, p));
                    if released {
                        self.drag = Drag::None;
                        if self.sel.is_some_and(|r| r.width() >= 4.0 && r.height() >= 4.0) {
                            self.pick = "drag";
                            self.enter_edit();
                        } else if let Some(w) = self.hover_window.take() {
                            self.pick = if self.window_at(p) == Some(w) { "window_click" } else { "control_click" };
                            self.sel = Some(w);
                            self.enter_edit();
                        } else {
                            self.sel = None;
                        }
                    }
                }
            }
        } else if let (Some(p), Some(sel)) = (p, self.sel) {
            if pressed && !over_ui {
                if self.note.is_some() {
                    self.commit_note();
                } else {
                    self.drag = self.begin_drag(p, sel);
                }
            }
            if down {
                self.update_drag(p, img_rect);
            }
            if released || (!down && !matches!(self.drag, Drag::None)) {
                // Second case: the mouse-up was lost (focus stolen mid-drag); end the drag anyway.
                self.end_drag(p);
            }
            if self.tool != Tool::Select && sel.contains(p) {
                ctx.set_cursor_icon(CursorIcon::Crosshair);
            }
        }

        // ---- paint
        let painter = ui.painter().clone();
        painter.image(self.tex.id(), screen, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let bright = self.sel.or(self.hover_window);
        let dim = Color32::from_black_alpha(150);
        match bright {
            Some(b) => {
                let b = rect_pt(b);
                painter.rect_filled(Rect::from_min_max(screen.min, pos2(screen.max.x, b.min.y)), 0.0, dim);
                painter.rect_filled(Rect::from_min_max(pos2(screen.min.x, b.max.y), screen.max), 0.0, dim);
                painter.rect_filled(Rect::from_min_max(pos2(screen.min.x, b.min.y), pos2(b.min.x, b.max.y)), 0.0, dim);
                painter.rect_filled(Rect::from_min_max(pos2(b.max.x, b.min.y), pos2(screen.max.x, b.max.y)), 0.0, dim);
                painter.rect_stroke(b, 0.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Outside);
                let label = format!("{} x {}", bright.unwrap().width().round(), bright.unwrap().height().round());
                painter.text(
                    pos2(b.min.x, (b.min.y - 4.0).max(screen.min.y + 14.0)),
                    Align2::LEFT_BOTTOM,
                    label,
                    FontId::proportional(12.0),
                    Color32::WHITE,
                );
            }
            None => {
                painter.rect_filled(screen, 0.0, dim);
            }
        }
        if self.phase == Phase::Pick {
            let hint = if self.mode == Mode::Window { "Click a window  -  Esc to cancel" } else { if cfg.snap_windows { "Drag to select, or click a window  -  Esc to cancel" } else { "Drag to select a region  -  Esc to cancel" } };
            painter.text(pos2(screen.center().x, screen.min.y + 24.0), Align2::CENTER_TOP, hint, FontId::proportional(16.0), Color32::WHITE);
            return Outcome::Continue;
        }
        let Some(sel) = self.sel else { return Outcome::Continue };
        let sel_pt = rect_pt(sel);

        // blur preview texture: built on a worker thread at capture time, picked up when ready
        if self.blur_tex.is_none()
            && let Some(img) = self.blur_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
                self.blur_tex = Some(ctx.load_texture("blur", img, TextureOptions::LINEAR));
                self.blur_rx = None;
            }

        let clip = painter.with_clip_rect(sel_pt);
        let col = |c: [u8; 4]| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        let uv = |r: Rect| Rect::from_min_max(pos2(r.min.x / iw as f32, r.min.y / ih as f32), pos2(r.max.x / iw as f32, r.max.y / ih as f32));
        for s in &self.doc.shapes {
            self.paint_shape(&clip, s.id, &s.kind, s.color, s.size, k, &to_pt, &uv, &col);
        }
        // draft
        if let (Drag::Draw(start), Some(p)) = (self.drag, p) {
            let (a, b) = (to_pos(start), to_pos(p));
            let kind = match self.tool {
                Tool::Line => Some(ShapeKind::Line { a, b, arrow: self.arrow }),
                Tool::Rect => Some(ShapeKind::Rect { a, b }),
                Tool::Blur => Some(ShapeKind::Blur { a, b }),
                _ => None,
            };
            if let Some(kind) = kind {
                self.paint_shape(&clip, 0, &kind, self.color, self.size, k, &to_pt, &uv, &col);
            }
        }
        // selected shape handles
        if let Some(sh) = self.selected.and_then(|id| self.doc.shapes.iter().find(|s| s.id == id)) {
            let (lo, hi) = sh.bounds();
            painter.rect_stroke(
                Rect::from_min_max(to_pt(to_pos2(lo)), to_pt(to_pos2(hi))).expand(3.0),
                0.0,
                Stroke::new(1.0, Color32::from_rgb(80, 160, 255)),
                StrokeKind::Outside,
            );
            for (_, hp) in sh.handles() {
                let c = to_pt(to_pos2(hp));
                painter.rect_filled(Rect::from_center_size(c, Vec2::splat(8.0)), 1.0, Color32::WHITE);
                painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(8.0)), 1.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
            }
        }
        // selection handles
        for h in SEL_HANDLES {
            let c = to_pt(sel_handle_pos(sel, h));
            painter.circle_filled(c, 4.0, Color32::WHITE);
            painter.circle_stroke(c, 4.0, Stroke::new(1.0, Color32::BLACK));
        }

        // ---- note editor + toolbar
        self.note_ui(ctx, k, &to_pt);
        let done = self.toolbar(ctx, sel_pt, screen);
        if done == Some(true) {
            return self.finish(cfg);
        }
        if done == Some(false) {
            return Outcome::Cancel;
        }
        Outcome::Continue
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_shape(
        &self,
        p: &egui::Painter,
        _id: u64,
        kind: &ShapeKind,
        color: [u8; 4],
        size: f32,
        k: f32,
        to_pt: &dyn Fn(Pos2) -> Pos2,
        uv: &dyn Fn(Rect) -> Rect,
        col: &dyn Fn([u8; 4]) -> Color32,
    ) {
        let stroke = Stroke::new((size / k).max(1.0), col(color));
        match kind {
            ShapeKind::Line { a, b, arrow } => {
                let (a, b) = (to_pt(to_pos2(*a)), to_pt(to_pos2(*b)));
                p.line_segment([a, b], stroke);
                if *arrow {
                    let ang = (a.y - b.y).atan2(a.x - b.x);
                    let len = (size * 5.0).max(14.0) / k;
                    for off in [0.45_f32, -0.45] {
                        let t = pos2(b.x + len * (ang + off).cos(), b.y + len * (ang + off).sin());
                        p.line_segment([b, t], stroke);
                    }
                }
            }
            ShapeKind::Rect { a, b } => {
                let r = Rect::from_two_pos(to_pt(to_pos2(*a)), to_pt(to_pos2(*b)));
                p.rect_stroke(r, 0.0, stroke, StrokeKind::Middle);
            }
            ShapeKind::Blur { a, b } => {
                let px = Rect::from_two_pos(to_pos2(*a), to_pos2(*b));
                let r = Rect::from_min_max(to_pt(px.min), to_pt(px.max));
                match &self.blur_tex {
                    Some(t) => p.image(t.id(), r, uv(px), Color32::WHITE),
                    None => p.rect_filled(r, 0.0, Color32::from_gray(128)),
                };
            }
            ShapeKind::Note { pos: at, text } => {
                let px = annotate::note_px(size);
                let at = to_pt(to_pos2(*at));
                let font = FontId::proportional(px / k);
                if self.note_bg {
                    let w = text.chars().count().max(1) as f32 * px * 0.55 / k;
                    let bg = Rect::from_min_size(at, vec2(w, px * 1.2 / k));
                    let lum = color[0] as u32 * 3 + color[1] as u32 * 6 + color[2] as u32;
                    p.rect_filled(bg, 0.0, if lum > 1275 { Color32::from_black_alpha(170) } else { Color32::from_white_alpha(200) });
                }
                p.text(at, Align2::LEFT_TOP, text, font, col(color));
            }
        }
    }

    fn begin_drag(&mut self, p: Pos2, sel: Rect) -> Drag {
        // 1. selected shape's own handles (select tool)
        if self.tool == Tool::Select
            && let Some(sh) = self.selected.and_then(|id| self.doc.shapes.iter().find(|s| s.id == id))
                && let Some(h) = sh.handle_at(to_pos(p)) {
                    let (id, anchor) = (sh.id, sh.corner_anchor(h));
                    self.edit_before = Some(self.doc.begin_edit());
                    return Drag::ResizeShape(id, h, anchor);
                }
        // 2. selection handles
        for h in SEL_HANDLES {
            if sel_handle_pos(sel, h).distance(p) <= annotate::HANDLE_R {
                return Drag::ResizeSel(h.0, h.1, sel);
            }
        }
        // 3. tools
        match self.tool {
            Tool::Select => {
                self.selected = self.doc.hit(to_pos(p));
                match self.selected {
                    Some(id) => {
                        self.edit_before = Some(self.doc.begin_edit());
                        Drag::Move(id, p)
                    }
                    None => Drag::None,
                }
            }
            Tool::Note => {
                if sel.contains(p) {
                    self.note = Some(NoteEdit { at: p, text: String::new(), fresh: true });
                }
                Drag::None
            }
            Tool::Line | Tool::Rect | Tool::Blur => {
                if sel.contains(p) {
                    Drag::Draw(p)
                } else {
                    Drag::None
                }
            }
        }
    }

    fn update_drag(&mut self, p: Pos2, bounds: Rect) {
        match self.drag {
            Drag::ResizeSel(hx, hy, orig) => {
                // Always rebuilt from the rect at drag start, so dragging past the opposite
                // edge flips around it instead of collapsing.
                let (mut x0, mut y0, mut x1, mut y1) = (orig.min.x, orig.min.y, orig.max.x, orig.max.y);
                match hx {
                    -1 => x0 = p.x,
                    1 => x1 = p.x,
                    _ => {}
                }
                match hy {
                    -1 => y0 = p.y,
                    1 => y1 = p.y,
                    _ => {}
                }
                let r = Rect::from_two_pos(pos2(x0, y0), pos2(x1, y1)).intersect(bounds);
                if r.width() >= 4.0 && r.height() >= 4.0 {
                    self.sel = Some(r);
                }
            }
            Drag::Move(id, last) => {
                if let Some(s) = self.doc.get_mut(id) {
                    s.translate(p.x - last.x, p.y - last.y);
                }
                self.drag = Drag::Move(id, p);
            }
            Drag::ResizeShape(id, h, anchor) => {
                if let Some(s) = self.doc.get_mut(id) {
                    match anchor {
                        Some(a) => s.resize_anchored(a, to_pos(p)),
                        None => s.resize(h, to_pos(p)),
                    }
                }
            }
            _ => {}
        }
    }

    fn end_drag(&mut self, p: Pos2) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Draw(start) => {
                let (a, b) = (to_pos(start), to_pos(p));
                let (kind, name) = match self.tool {
                    Tool::Line => (ShapeKind::Line { a, b, arrow: self.arrow }, "line"),
                    Tool::Rect => (ShapeKind::Rect { a, b }, "rect"),
                    Tool::Blur => (ShapeKind::Blur { a, b }, "blur"),
                    _ => return,
                };
                if self.doc.add(kind, self.color, self.size).is_some() {
                    *self.stats.drawn.entry(name).or_default() += 1;
                }
            }
            d @ (Drag::Move(..) | Drag::ResizeShape(..)) => {
                self.doc.prune_empty();
                if let Some(before) = self.edit_before.take() {
                    let changed = before != self.doc.shapes;
                    self.doc.commit_edit(before);
                    if changed {
                        if matches!(d, Drag::Move(..)) {
                            self.stats.moved += 1;
                        } else {
                            self.stats.resized += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn note_ui(&mut self, ctx: &egui::Context, k: f32, to_pt: &dyn Fn(Pos2) -> Pos2) {
        let Some(n) = self.note.as_mut() else { return };
        let at = to_pt(n.at);
        let font = FontId::proportional(annotate::note_px(self.size) / k);
        let color = Color32::from_rgba_unmultiplied(self.color[0], self.color[1], self.color[2], 255);
        let mut commit = false;
        let mut cancel = false;
        egui::Area::new(egui::Id::new("note_edit")).fixed_pos(at).order(egui::Order::Foreground).show(ctx, |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut n.text)
                    .font(font)
                    .text_color(color)
                    .desired_width(240.0)
                    .hint_text("type, Enter to place"),
            );
            if n.fresh {
                r.request_focus();
                n.fresh = false;
            }
            if r.lost_focus() {
                if ctx.input(|i| i.key_pressed(Key::Escape)) {
                    cancel = true;
                } else {
                    commit = true;
                }
            }
        });
        if cancel {
            self.note = None;
        } else if commit {
            self.commit_note();
        }
    }

    /// Returns Some(true) for Done, Some(false) for Cancel.
    fn toolbar(&mut self, ctx: &egui::Context, sel_pt: Rect, screen: Rect) -> Option<bool> {
        let mut result = None;
        let below = sel_pt.max.y + 8.0 + 40.0 <= screen.max.y;
        let y = if below { sel_pt.max.y + 8.0 } else { (sel_pt.min.y - 48.0).max(screen.min.y + 4.0) };
        let x = sel_pt.min.x.clamp(screen.min.x + 4.0, (screen.max.x - 560.0).max(screen.min.x + 4.0));
        egui::Area::new(egui::Id::new("toolbar")).fixed_pos(pos2(x, y)).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut tool = self.tool;
                    for (t, label) in [
                        (Tool::Line, "Line"),
                        (Tool::Rect, "Rect"),
                        (Tool::Note, "Note"),
                        (Tool::Blur, "Blur"),
                        (Tool::Select, "Select"),
                    ] {
                        ui.selectable_value(&mut tool, t, label);
                    }
                    self.set_tool(tool);
                    ui.separator();
                    for c in self.palette.clone() {
                        let fill = Color32::from_rgb(c[0], c[1], c[2]);
                        let active = self.color[..3] == c[..3];
                        let b = egui::Button::new("")
                            .fill(fill)
                            .min_size(vec2(18.0, 18.0))
                            .stroke(Stroke::new(if active { 2.0 } else { 1.0 }, if active { Color32::WHITE } else { Color32::DARK_GRAY }));
                        if ui.add(b).clicked() {
                            self.color = c;
                            self.restyle_selected(true, false);
                            self.style_checkpointed = false; // a click is one discrete step
                        }
                    }
                    ui.separator();
                    let r = ui.add(egui::DragValue::new(&mut self.size).range(1.0..=40.0).speed(0.2).prefix("size "));
                    if r.changed() {
                        self.restyle_selected(false, true);
                    }
                    if r.drag_stopped() || r.lost_focus() {
                        self.style_checkpointed = false;
                    }
                    ui.checkbox(&mut self.arrow, "Arrow");
                    ui.separator();
                    if ui.button("Cancel").clicked() {
                        result = Some(false);
                    }
                    if ui.button("Done").clicked() {
                        result = Some(true);
                    }
                });
            });
        });
        result
    }

    /// Apply the changed toolbar attribute(s) to the selected shape: one undo step per
    /// interaction (a size drag is many `changed()` frames), and only what changed.
    fn restyle_selected(&mut self, color: bool, size: bool) {
        let Some(id) = self.selected else { return };
        if !self.style_checkpointed {
            self.doc.checkpoint();
            self.style_checkpointed = true;
        }
        if let Some(s) = self.doc.get_mut(id) {
            if color {
                s.color = self.color;
            }
            if size {
                s.size = self.size;
            }
        }
    }
}

/// Quarter-resolution blurred copy of the screen, used only for the on-screen blur preview.
/// Computed on a worker thread; the result arrives on the returned channel.
fn spawn_blur_preview(ctx: &egui::Context, img: &image::RgbaImage) -> mpsc::Receiver<egui::ColorImage> {
    let (tx, rx) = mpsc::channel();
    let (img, ctx) = (img.clone(), ctx.clone());
    std::thread::spawn(move || {
        let (w, h) = img.dimensions();
        let small = image::imageops::resize(&img, (w / 4).max(1), (h / 4).max(1), image::imageops::FilterType::Triangle);
        let blurred = image::imageops::blur(&small, 2.0);
        let ci = egui::ColorImage::from_rgba_unmultiplied([blurred.width() as usize, blurred.height() as usize], blurred.as_raw());
        let _ = tx.send(ci);
        ctx.request_repaint();
    });
    rx
}
