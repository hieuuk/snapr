//! The settings window. All logic lives in `model`, `keys`, `autostart`; this file is layout.

use super::{autostart, keys, model};
use crate::platform::CaptureGuard;
use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Margin, RichText, Stroke};
use model::{BindingDraft, Draft, FieldError};
use std::path::PathBuf;

const BG: Color32 = Color32::from_rgb(21, 26, 24);
const SIDEBAR: Color32 = Color32::from_rgb(15, 19, 17);
const CARD: Color32 = Color32::from_rgb(27, 33, 31);
const INPUT: Color32 = Color32::from_rgb(35, 42, 40);
const INPUT_HOVER: Color32 = Color32::from_rgb(45, 54, 51);
const LINE: Color32 = Color32::from_rgb(48, 56, 53);
const TEAL: Color32 = Color32::from_rgb(32, 201, 172);
const TEAL_DIM: Color32 = Color32::from_rgb(22, 60, 54);
const TEXT: Color32 = Color32::from_rgb(232, 238, 236);
const MUTED: Color32 = Color32::from_rgb(140, 152, 148);
const ON_TEAL: Color32 = Color32::from_rgb(8, 30, 26);
const RED: Color32 = Color32::from_rgb(235, 90, 90);
const GREEN: Color32 = Color32::from_rgb(70, 200, 110);

/// Sidebar entries: (icon, title). Order matches the cards in the page.
const SECTIONS: [(&str, &str); 5] = [("⚙", "General"), ("⌨", "Hotkeys"), ("⛶", "Capture"), ("✏", "Annotation"), ("🛡", "Privacy")];
const LABEL_W: f32 = 110.0;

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
    /// Highlighted sidebar entry.
    active: usize,
    /// Set by a sidebar click; the page scrolls there on the next paint.
    scroll_to: Option<usize>,
    /// Card tops (screen y) from the previous frame, used to pick `active` while scrolling.
    tops: [f32; 5],
    last_offset: f32,
    /// True after the user scrolls by hand; a sidebar click turns it off until the next scroll.
    follow: bool,
}

pub fn run(path: PathBuf) -> eframe::Result {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Snapr Settings")
            .with_app_id("snapr")
            .with_icon(window_icon())
            .with_inner_size([860.0, 760.0])
            .with_min_inner_size([640.0, 420.0]),
        ..Default::default()
    };
    crate::platform::tune_native_options(&mut options);
    eframe::run_native(
        "Snapr Settings",
        options,
        Box::new(move |cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(SettingsApp::new(path)))
        }),
    )
}

fn window_icon() -> egui::IconData {
    match image::load_from_memory(include_bytes!("../../assets/tray.png")) {
        Ok(img) => {
            let img = img.into_rgba8();
            egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}

fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = INPUT;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = TEAL;
    v.selection.stroke = Stroke::new(1.0, ON_TEAL);
    let r = CornerRadius::same(5);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.bg_fill = INPUT;
    v.widgets.inactive.weak_bg_fill = INPUT;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.hovered.bg_fill = INPUT_HOVER;
    v.widgets.hovered.weak_bg_fill = INPUT_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, TEAL);
    v.widgets.active.bg_fill = TEAL_DIM;
    v.widgets.active.weak_bg_fill = TEAL_DIM;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 9.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
    });
}

fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(ON_TEAL).strong()).fill(TEAL).stroke(Stroke::NONE)
}

/// Pill-shaped on/off switch.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(38.0, 20.0), egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let fill = if *on { TEAL } else { INPUT_HOVER };
    ui.painter().rect_filled(rect, 10.0, fill);
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 7.0, if *on { Color32::WHITE } else { MUTED });
    resp
}

/// A rounded card with a title and a one-line subtitle. Returns the card's rect.
fn card(ui: &mut egui::Ui, title: &str, sub: &str, body: impl FnOnce(&mut egui::Ui)) -> egui::Rect {
    Frame::new()
        .fill(CARD)
        .corner_radius(10)
        .stroke(Stroke::new(1.0, LINE))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(20.0).strong());
            ui.label(RichText::new(sub).color(MUTED));
            ui.add_space(4.0);
            body(ui);
        })
        .response
        .rect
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
        Self { path, draft, errors: Vec::new(), status, capture: None, active: 0, scroll_to: None, tops: [0.0; 5], last_offset: 0.0, follow: false }
    }

    fn error_for(&self, field: &str) -> Option<&str> {
        self.errors.iter().find(|e| e.field == field).map(|e| e.msg.as_str())
    }

    fn show_error(&self, ui: &mut egui::Ui, field: &str) {
        if let Some(m) = self.error_for(field) {
            ui.colored_label(RED, m);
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
            self.status = Some((true, format!("Saved, but could not change {}: {e}", autostart::LABEL)));
            return;
        }
        self.status = Some((false, "Saved. Changes apply now. If a hotkey does nothing, another program may own it (see snapr.log).".into()));
    }

    fn is_capturing(&self, target: Target) -> bool {
        self.capture.as_ref().is_some_and(|(t, _)| *t == target)
    }

    /// Hotkey field, shown as a pill with a pencil that starts key capture.
    fn hotkey_row(&mut self, ui: &mut egui::Ui, label: &str, field: &str, target: Target) {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(LABEL_W, 30.0), egui::Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(LABEL_W);
                ui.label(label)
            });
            let w = (ui.available_width() - 128.0).max(120.0);
            if self.is_capturing(target) {
                let mut prompt = "Press keys…  (Esc cancels)".to_string();
                ui.add_enabled(false, egui::TextEdit::singleline(&mut prompt).desired_width(w).margin(Margin::symmetric(10, 6)));
                if ui.button("Cancel").clicked() {
                    self.capture = None;
                }
            } else {
                ui.add(egui::TextEdit::singleline(self.hotkey_text_mut(target)).desired_width(w).margin(Margin::symmetric(10, 6)));
                if ui.add(primary("Capture")).on_hover_text("Press the new key combination").clicked() {
                    self.capture = Some((target, CaptureGuard::new()));
                }
            }
        });
        self.show_error(ui, field);
    }

    /// Extra-hotkey header row: keys box, Capture button, trash on the right.
    fn binding_keys_row(&mut self, ui: &mut egui::Ui, i: usize, remove: &mut Option<usize>) {
        let target = Target::Binding(i);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 200.0).max(120.0);
            if self.is_capturing(target) {
                let mut prompt = "Press keys…  (Esc cancels)".to_string();
                ui.add_enabled(false, egui::TextEdit::singleline(&mut prompt).desired_width(w).margin(Margin::symmetric(10, 6)));
                if ui.button("Cancel").clicked() {
                    self.capture = None;
                }
            } else {
                ui.add(egui::TextEdit::singleline(self.hotkey_text_mut(target)).desired_width(w).margin(Margin::symmetric(10, 6)));
                if ui.add(primary("Capture")).clicked() {
                    self.capture = Some((target, CaptureGuard::new()));
                }
            }
            if ui.button("🗑").on_hover_text("Remove this hotkey").clicked() {
                *remove = Some(i);
            }
        });
        self.show_error(ui, &format!("binding.{i}.keys"));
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
        match keys::poll(ctx) {
            keys::Poll::Idle => {}
            keys::Poll::Cancel => self.capture = None,
            keys::Poll::Done(s) => {
                *self.hotkey_text_mut(target) = s;
                self.capture = None;
            }
        }
    }

    fn folder_row(ui: &mut egui::Ui, text: &mut String, width: f32) {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(text).desired_width(width).margin(Margin::symmetric(10, 6)));
            if ui.button("Browse…").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                *text = p.to_string_lossy().into_owned();
            }
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 6.0, TEAL);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "S", egui::FontId::proportional(15.0), ON_TEAL);
            ui.label(RichText::new("Snapr").size(18.0).strong());
        });
        ui.add_space(12.0);
        for (i, (icon, name)) in SECTIONS.iter().enumerate() {
            let selected = self.active == i;
            let text = RichText::new(format!("{icon}   {name}")).size(15.0).color(if selected { TEXT } else { MUTED });
            let btn = egui::Button::new(text)
                .fill(if selected { TEAL_DIM } else { Color32::TRANSPARENT })
                .stroke(if selected { Stroke::new(1.0, TEAL) } else { Stroke::NONE })
                .min_size(egui::vec2(ui.available_width(), 40.0));
            if ui.add(btn).clicked() {
                self.active = i;
                self.scroll_to = Some(i);
                self.follow = false;
            }
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.add(primary("Save").min_size(egui::vec2(90.0, 34.0))).clicked() {
                    self.capture = None;
                    self.save();
                }
                if ui.add(egui::Button::new("Close").min_size(egui::vec2(90.0, 34.0))).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if let Some((is_err, msg)) = &self.status {
                    let (icon, color) = if *is_err { ("⚠", RED) } else { ("✔", GREEN) };
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(format!("{icon}  {msg}")).color(color)).truncate());
                    });
                }
            });
        });
    }

    fn page(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_width();
        let field_w = (full - 190.0).max(160.0);
        let mut tops = [0.0f32; 5];
        let mut rects = [egui::Rect::NOTHING; 5];

        rects[0] = card(ui, "General", "Where files are saved and basic behaviour.", |ui| {
            ui.label("Save folder");
            Self::folder_row(ui, &mut self.draft.save_dir, field_w);
            self.show_error(ui, "save_dir");
            ui.label("File name pattern (strftime; .png is added)");
            ui.add(egui::TextEdit::singleline(&mut self.draft.filename_format).desired_width(field_w).margin(Margin::symmetric(10, 6)))
                .on_hover_text("strftime codes, e.g. %Y-%m-%d_%H-%M-%S");
            ui.label(RichText::new(format!("Example: {}", model::filename_preview(&self.draft.filename_format))).color(MUTED));
            self.show_error(ui, "filename_format");
            ui.horizontal(|ui| {
                toggle(ui, &mut self.draft.autostart);
                ui.label(autostart::LABEL);
                ui.label(RichText::new(autostart::HINT).color(MUTED));
            });
        });
        ui.add_space(6.0);

        rects[1] = card(ui, "Hotkeys", "Global shortcuts to capture your screen.", |ui| {
            self.hotkey_row(ui, "Region", "hotkey.region", Target::Region);
            self.hotkey_row(ui, "Fullscreen", "hotkey.fullscreen", Target::Fullscreen);
            self.hotkey_row(ui, "Window", "hotkey.window", Target::Window);
            ui.add_space(8.0);
            ui.label(RichText::new("Extra hotkeys").size(17.0).strong());
            ui.label(RichText::new("Additional functions and custom actions.").color(MUTED));
            let mut remove = None;
            for i in 0..self.draft.bindings.len() {
                Frame::new().fill(BG).corner_radius(8).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.binding_keys_row(ui, i, &mut remove);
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
                    ui.label(RichText::new("Save to folder (leave empty to use default)").color(MUTED));
                    Self::folder_row(ui, &mut b.save_dir, (ui.available_width() - 100.0).max(120.0));
                });
                self.show_error(ui, &format!("binding.{i}.mode"));
                self.show_error(ui, &format!("binding.{i}.save_dir"));
            }
            if let Some(i) = remove {
                self.draft.bindings.remove(i);
                self.capture = None;
            }
            if ui.button("+  Add hotkey").clicked() {
                self.draft.bindings.push(BindingDraft::new());
            }
        });
        ui.add_space(6.0);

        rects[2] = card(ui, "Capture", "How Snapr behaves when you take a screenshot.", |ui| {
            ui.checkbox(&mut self.draft.snap_windows, "Click a window to pick it (region mode)");
            // Control detection uses Windows UI Automation; there is no Linux equivalent wired up.
            if cfg!(windows) {
                ui.add_enabled(self.draft.snap_windows, egui::Checkbox::new(&mut self.draft.detect_controls, "Show a control under the cursor while selecting"));
            }
        });
        ui.add_space(6.0);

        rects[3] = card(ui, "Annotation", "Default tool and style for quick editing.", |ui| {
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
            ui.horizontal(|ui| {
                ui.label("Default size");
                ui.add(egui::Slider::new(&mut self.draft.default_size, 1.0..=40.0));
                ui.checkbox(&mut self.draft.note_background, "Notes get a background");
            });
        });
        ui.add_space(6.0);

        rects[4] = card(ui, "Privacy", "Keep your screenshots private.", |ui| {
            ui.checkbox(&mut self.draft.telemetry, "Record local usage statistics (counts and timings only, never leaves this PC)");
        });
        ui.add_space(4.0);

        for (t, r) in tops.iter_mut().zip(rects) {
            *t = r.top();
        }
        if let Some(i) = self.scroll_to.take() {
            ui.scroll_to_rect(rects[i], Some(Align::TOP));
        }
        self.tops = tops;
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_capture(&ctx);

        egui::Panel::left("nav")
            .exact_size(180.0)
            .resizable(false)
            .frame(Frame::new().fill(SIDEBAR).inner_margin(Margin::same(10)))
            .show(ui, |ui| self.sidebar(ui));

        egui::Panel::bottom("footer")
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(14, 10)))
            .show(ui, |ui| self.footer(ui, &ctx));

        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(14, 8))).show(ui, |ui| {
            let out = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.page(ui));
            // Follow the scroll position unless a sidebar click is mid-animation.
            let off = out.state.offset.y;
            // Only a wheel or scrollbar drag re-picks the entry, so a sidebar click keeps its choice.
            let user_scroll = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. })) || (i.pointer.primary_down() && i.pointer.hover_pos().is_some_and(|p| p.x > out.inner_rect.right() - 16.0)));
            if user_scroll {
                self.follow = true;
            }
            if (off - self.last_offset).abs() > 0.5 {
                self.last_offset = off;
                if !self.follow {
                    return;
                }
                let view_top = out.inner_rect.top();
                let at_bottom = off + out.inner_rect.height() >= out.content_size.y - 1.0;
                self.active = if at_bottom {
                    SECTIONS.len() - 1
                } else {
                    self.tops.iter().rposition(|t| *t <= view_top + 24.0).unwrap_or(0)
                };
            }
        });
    }
}
