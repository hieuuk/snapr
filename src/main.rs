#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotate;
mod capture;
mod config;
mod controls;
mod hotkeys;
mod output;
mod overlay;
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

    let path = dir.join("config.toml");
    let cfg = config::load_or_create(&path);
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
    eframe::run_native(
        "clippy",
        options,
        Box::new(move |cc| overlay::App::new(cc, shared, path).map(|a| Box::new(a) as Box<dyn eframe::App>).map_err(Into::into)),
    )
}
