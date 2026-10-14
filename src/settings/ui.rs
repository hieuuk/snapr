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
        viewport: egui::ViewportBuilder::default()
            .with_title("clippy settings")
            .with_inner_size([600.0, 720.0])
            .with_min_inner_size([480.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native("clippy settings", options, Box::new(move |_cc| Ok(Box::new(SettingsApp::new(path)))))
}

impl SettingsApp {
    fn new(path: PathBuf) -> Self {
        let (draft, warn) = model::load(&path, autostart::is_enabled());
        let status = warn.map(|w| {
            (
                true,
                format!("The config file could not be read ({w}). Showing defaults; saving replaces it and keeps a copy as config.toml.bad."),
            )
        });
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
        if autostart::is_enabled() != self.draft.autostart
            && let Err(e) = autostart::set(self.draft.autostart)
        {
            self.status = Some((true, format!("Saved, but could not change Start with Windows: {e}")));
            return;
        }
        self.status = Some((false, "Saved. Changes apply now. If a hotkey does nothing, another program may own it (see clippy.log).".into()));
    }

    /// One hotkey row: text box, Capture button, error line.
    fn hotkey_row(&mut self, ui: &mut egui::Ui, label: &str, field: &str, target: Target) {
        ui.horizontal(|ui| {
            ui.label(label);
            let capturing = self.capture.as_ref().is_some_and(|(t, _)| *t == target);
            if capturing {
                let mut prompt = "Press keys…  (Esc cancels)".to_string();
                ui.add_enabled(false, egui::TextEdit::singleline(&mut prompt).desired_width(220.0));
                if ui.button("Cancel").clicked() {
                    self.capture = None;
                }
            } else {
                ui.add(egui::TextEdit::singleline(self.hotkey_text_mut(target)).desired_width(220.0));
                if ui.button("Capture").clicked() {
                    self.capture = Some((target, CaptureGuard::new()));
                }
            }
        });
        self.show_error(ui, field);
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
