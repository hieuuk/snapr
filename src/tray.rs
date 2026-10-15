use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// Tray icon with Settings and Quit items. Menu clicks arrive via `tray_icon::menu::MenuEvent`, by id.
pub fn build() -> Result<TrayIcon, String> {
    let menu = Menu::new();
    let settings = MenuItem::with_id("settings", "Settings…", true, None);
    let folder = MenuItem::with_id("folder", "Open screenshots folder", true, None);
    let config = MenuItem::with_id("config", "Open config file", true, None);
    let log = MenuItem::with_id("log", "Open log", true, None);
    let quit = MenuItem::with_id("quit", "Quit", true, None);
    menu.append_items(&[&settings, &folder, &config, &log, &PredefinedMenuItem::separator(), &quit]).map_err(|e| e.to_string())?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("snapr")
        .with_icon(icon()?)
        .build()
        .map_err(|e| e.to_string())
}

/// The app icon (`assets/tray.png`, 64x64 RGBA); Windows scales it to the tray size.
fn icon() -> Result<Icon, String> {
    let img = image::load_from_memory(include_bytes!("../assets/tray.png")).map_err(|e| e.to_string())?.into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_tray_icon_decodes_and_is_not_blank() {
        let icon = super::icon();
        assert!(icon.is_ok(), "{:?}", icon.err());
        let img = image::load_from_memory(include_bytes!("../assets/tray.png")).unwrap().into_rgba8();
        assert_eq!(img.dimensions(), (64, 64));
        let opaque = img.pixels().filter(|p| p.0[3] > 200).count();
        assert!(opaque > 500, "icon should have visible pixels, got {opaque}");
    }
}
