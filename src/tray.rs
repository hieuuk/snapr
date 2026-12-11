//! Tray icon with Settings, open-folder/config/log and Quit. Windows uses `tray-icon`; Linux
//! publishes a StatusNotifierItem over D-Bus (`ksni`), which Plasma's system tray shows natively.

/// Menu item ids passed to the `on_menu` callback.
pub const MENU: [(&str, &str); 5] = [
    ("settings", "Settings…"),
    ("folder", "Open screenshots folder"),
    ("config", "Open config file"),
    ("log", "Open log"),
    ("quit", "Quit"),
];

/// The app icon (`assets/tray.png`, 64x64 RGBA); the desktop scales it to the tray size.
fn rgba() -> Result<image::RgbaImage, String> {
    Ok(image::load_from_memory(include_bytes!("../assets/tray.png")).map_err(|e| e.to_string())?.into_rgba8())
}

#[cfg(windows)]
pub struct Tray(tray_icon::TrayIcon);

#[cfg(windows)]
pub fn build(on_menu: impl Fn(&str) + Send + Sync + 'static) -> Result<Tray, String> {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIconBuilder};
    tray_icon::menu::MenuEvent::set_event_handler(Some(move |e: tray_icon::menu::MenuEvent| on_menu(&e.id.0)));
    let menu = Menu::new();
    let items: Vec<MenuItem> = MENU.iter().map(|(id, label)| MenuItem::with_id(*id, *label, true, None)).collect();
    let sep = PredefinedMenuItem::separator();
    let quit = items.len() - 1;
    let mut refs: Vec<&dyn tray_icon::menu::IsMenuItem> = items[..quit].iter().map(|i| i as &dyn tray_icon::menu::IsMenuItem).collect();
    refs.push(&sep);
    refs.push(&items[quit]);
    menu.append_items(&refs).map_err(|e| e.to_string())?;
    let img = rgba()?;
    let (w, h) = img.dimensions();
    let icon = Icon::from_rgba(img.into_raw(), w, h).map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("snapr")
        .with_icon(icon)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Tray(tray))
}

#[cfg(windows)]
impl Tray {
    pub fn set_tooltip(&self, tip: &str) -> Result<(), String> {
        self.0.set_tooltip(Some(tip)).map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "linux")]
pub struct Tray(ksni::blocking::Handle<Sni>);

#[cfg(target_os = "linux")]
pub struct Sni {
    tooltip: String,
    icon: ksni::Icon,
    on_menu: std::sync::Arc<dyn Fn(&str) + Send + Sync>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Sni {
    fn id(&self) -> String {
        "snapr".into()
    }
    fn title(&self) -> String {
        "Snapr".into()
    }
    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let (title, description) = match self.tooltip.split_once(" - ") {
            Some((t, d)) => (t.to_string(), d.to_string()),
            None => (self.tooltip.clone(), String::new()),
        };
        ksni::ToolTip { title, description, ..Default::default() }
    }
    /// Left click opens the settings, like a launcher would.
    fn activate(&mut self, _x: i32, _y: i32) {
        (self.on_menu)("settings");
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let mut out = Vec::new();
        for (i, (id, label)) in MENU.iter().enumerate() {
            if i == MENU.len() - 1 {
                out.push(ksni::MenuItem::Separator);
            }
            let id = *id;
            out.push(
                StandardItem { label: label.to_string(), activate: Box::new(move |t: &mut Self| (t.on_menu)(id)), ..Default::default() }.into(),
            );
        }
        out
    }
}

#[cfg(target_os = "linux")]
pub fn build(on_menu: impl Fn(&str) + Send + Sync + 'static) -> Result<Tray, String> {
    use ksni::blocking::TrayMethods;
    let img = rgba()?;
    let (w, h) = img.dimensions();
    // StatusNotifierItem wants ARGB32 in network byte order.
    let data = img.pixels().flat_map(|p| [p.0[3], p.0[0], p.0[1], p.0[2]]).collect();
    let icon = ksni::Icon { width: w as i32, height: h as i32, data };
    let sni = Sni { tooltip: "snapr".into(), icon, on_menu: std::sync::Arc::new(on_menu) };
    Ok(Tray(sni.spawn().map_err(|e| format!("tray icon: {e}"))?))
}

#[cfg(target_os = "linux")]
impl Tray {
    pub fn set_tooltip(&self, tip: &str) -> Result<(), String> {
        self.0.update(|t| t.tooltip = tip.to_string()).ok_or_else(|| "tray service stopped".to_string())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_tray_icon_decodes_and_is_not_blank() {
        assert!(super::rgba().is_ok());
        let img = image::load_from_memory(include_bytes!("../assets/tray.png")).unwrap().into_rgba8();
        assert_eq!(img.dimensions(), (64, 64));
        let opaque = img.pixels().filter(|p| p.0[3] > 200).count();
        assert!(opaque > 500, "icon should have visible pixels, got {opaque}");
    }
}
