//! Settings window: edits `config.toml`; the running app hot-reloads it.
pub mod model;
pub mod keys;
pub mod autostart;
mod ui;
pub use ui::run;
