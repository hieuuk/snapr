#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotate;
mod capture;
mod config;
mod controls;
mod hotkeys;
mod output;
mod overlay;
mod platform;
mod settings;
mod telemetry;
mod tray;

use arc_swap::ArcSwap;
use std::sync::Arc;

fn main() -> eframe::Result {
    capture::set_dpi_aware();

    let dir = config::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("clippy.log")) {
        let cfg = simplelog::ConfigBuilder::new().add_filter_allow_str("clippy").build();
        let _ = simplelog::WriteLogger::init(log::LevelFilter::Info, cfg, f);
    }
    std::panic::set_hook(Box::new(|info| log::error!("panic: {info}")));

    if !platform::first_instance() {
        log::info!("second instance refused");
        platform::info_box("clippy is already running. Look for its icon in the system tray.");
        return Ok(());
    }

    let path = dir.join("config.toml");
    let (cfg, cfg_err) = config::load_or_create(&path);
    telemetry::init(dir, cfg.telemetry.enabled, cfg.telemetry.max_file_mb);
    let shared = Arc::new(ArcSwap::from_pointee(cfg));

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("clippy")
            .with_visible(false)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top(),
        ..Default::default()
    };
    let result = eframe::run_native(
        "clippy",
        options,
        Box::new(move |cc| overlay::App::new(cc, shared, path, cfg_err).map(|a| Box::new(a) as Box<dyn eframe::App>).map_err(Into::into)),
    );
    if let Err(e) = &result {
        // Release builds have no console, so without this a failed start looks like nothing happened.
        log::error!("startup failed: {e}");
        platform::error_box(&format!("clippy could not start:\n\n{e}\n\nDetails are in clippy.log next to config.toml."));
    }
    result
}
