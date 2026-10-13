use tray_icon::menu::{Menu, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// Tray icon with a single Quit item. Menu clicks arrive via `tray_icon::menu::MenuEvent`.
pub fn build() -> Result<TrayIcon, String> {
    let menu = Menu::new();
    menu.append(&MenuItem::new("Quit", true, None)).map_err(|e| e.to_string())?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("clippy")
        .with_icon(icon()?)
        .build()
        .map_err(|e| e.to_string())
}

/// 32x32 viewfinder: dark rounded square with a red-bordered light window in the middle.
fn icon() -> Result<Icon, String> {
    const N: u32 = 32;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let edge = x.min(y).min(N - 1 - x).min(N - 1 - y);
            let px = match edge {
                0..=1 => [0, 0, 0, 0],
                2..=4 => [255, 60, 60, 255],
                5..=6 => [30, 30, 30, 255],
                _ => [235, 235, 235, 255],
            };
            rgba.extend_from_slice(&px);
        }
    }
    Icon::from_rgba(rgba, N, N).map_err(|e| e.to_string())
}
