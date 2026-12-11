#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotate;
mod capture;
mod config;
mod controls;
mod hotkeys;
#[cfg(target_os = "linux")]
mod linux;
mod output;
mod overlay;
mod platform;
mod settings;
mod telemetry;
mod tray;

use arc_swap::ArcSwap;
use std::sync::Arc;

fn main() -> eframe::Result {
    crate::platform::init();

    let dir = config::config_dir();
    if let Some(parent) = dir.parent() {
        config::migrate_legacy(&dir, &parent.join("clippy"));
    }
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("snapr.log")) {
        let cfg = simplelog::ConfigBuilder::new().add_filter_allow_str("snapr").build();
        let _ = simplelog::WriteLogger::init(log::LevelFilter::Info, cfg, f);
    }
    std::panic::set_hook(Box::new(|info| log::error!("panic: {info}")));

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--settings") {
        if !platform::acquire_named(r"Local\snapr-settings") {
            return Ok(()); // already open
        }
        let path = args
            .iter()
            .position(|a| a == "--config")
            .and_then(|i| args.get(i + 1))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| dir.join("config.toml"));
        let result = settings::run(path);
        if let Err(e) = &result {
            log::error!("settings window failed: {e}");
            platform::error_box(&format!("snapr settings could not open:

{e}"));
        }
        return result;
    }

    if !platform::first_instance() {
        log::info!("second instance refused");
        platform::info_box(&format!("snapr is already running. Look for its icon in the {}.", platform::TRAY_NAME));
        return Ok(());
    }

    let path = dir.join("config.toml");
    let (cfg, cfg_err) = config::load_or_create(&path);
    telemetry::init(dir, cfg.telemetry.enabled, cfg.telemetry.max_file_mb);
    let shared = Arc::new(ArcSwap::from_pointee(cfg));

    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("snapr")
            .with_app_id("snapr")
            .with_visible(false)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top(),
        ..Default::default()
    };
    platform::tune_native_options(&mut options);
    let result = eframe::run_native(
        "snapr",
        options,
        Box::new(move |cc| overlay::App::new(cc, shared, path, cfg_err).map(|a| Box::new(a) as Box<dyn eframe::App>).map_err(Into::into)),
    );
    if let Err(e) = &result {
        // Release builds have no console, so without this a failed start looks like nothing happened.
        log::error!("startup failed: {e}");
        platform::error_box(&format!("snapr could not start:\n\n{e}\n\nDetails are in snapr.log next to config.toml."));
    }
    result
}
