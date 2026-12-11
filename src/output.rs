use crate::config::{Config, Target};
use image::RgbaImage;
use std::path::{Path, PathBuf};

/// Render a strftime pattern; `None` if the pattern is invalid (chrono's Display would panic).
pub fn render_pattern(format: &str, now: chrono::DateTime<chrono::Local>) -> Option<String> {
    use std::fmt::Write;
    let mut s = String::new();
    write!(s, "{}", now.format(format)).ok()?;
    Some(s)
}

pub fn filename(format: &str, now: chrono::DateTime<chrono::Local>) -> String {
    let mut s = sanitize(&render_pattern(format, now).unwrap_or_default());
    if s.is_empty() {
        s = now.format("snapr_%Y-%m-%d_%H-%M-%S").to_string();
    }
    format!("{s}.png")
}

/// Make `name` a legal Windows file name stem: illegal characters become `_`, trailing dots and
/// spaces (which Windows silently drops) are trimmed, device names like `CON` get a `_` prefix.
fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == ' ' || c == '.');
    if trimmed.is_empty() {
        return String::new();
    }
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n != "0" && n.chars().all(|d| d.is_ascii_digit())));
    if reserved { format!("_{trimmed}") } else { trimmed.to_string() }
}

pub fn save_png(img: &RgbaImage, dir: &Path, format: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let mut path = dir.join(filename(format, chrono::Local::now()));
    // Two shots in the same second must not overwrite each other.
    let mut n = 1;
    while path.exists() {
        let stem = filename(format, chrono::Local::now());
        let stem = stem.trim_end_matches(".png");
        path = dir.join(format!("{stem}_{n}.png"));
        n += 1;
    }
    img.save_with_format(&path, image::ImageFormat::Png).map_err(std::io::Error::other)?;
    Ok(path)
}

pub fn copy_clipboard(img: &RgbaImage) -> Result<(), arboard::Error> {
    #[cfg(windows)]
    let mut cb = arboard::Clipboard::new()?;
    // X11 (and XWayland): the owning process serves the data on paste, so keep one clipboard
    // alive for the life of the app instead of dropping it right after the copy.
    #[cfg(not(windows))]
    let mut cb = {
        static CB: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let mut guard = CB.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_none() {
            *guard = Some(arboard::Clipboard::new()?);
        }
        guard
    };
    #[cfg(not(windows))]
    let cb = cb.as_mut().expect("set above");
    cb.set_image(arboard::ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: std::borrow::Cow::Borrowed(img.as_raw()),
    })
}

/// Result of an emit, for telemetry. The two sides are independent.
pub struct Emitted {
    pub saved_bytes: Option<u64>,
    pub save_ms: u128,
    pub clipboard_ok: bool,
}

pub fn emit(img: &RgbaImage, cfg: &Config, target: &Target) -> Emitted {
    // Clipboard first: it needs only raw pixels, so a slow or hung save target (dead network
    // share, PNG encode of a big shot) never delays the paste.
    let clipboard_ok = target.clipboard
        && match copy_clipboard(img) {
            Ok(()) => true,
            Err(e) => {
                log::error!("clipboard failed: {e}");
                false
            }
        };
    let t = std::time::Instant::now();
    let dir = target.save_dir.as_deref().unwrap_or(&cfg.save_dir);
    let format = target.filename_format.as_deref().unwrap_or(&cfg.filename_format);
    let saved = if !target.save {
        None
    } else {
        match save_png(img, dir, format) {
            Ok(p) => std::fs::metadata(&p).ok().map(|m| m.len()),
            Err(e) => {
                log::error!("save failed: {e}");
                None
            }
        }
    };
    let save_ms = t.elapsed().as_millis();
    Emitted { saved_bytes: saved, save_ms, clipboard_ok }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn filename_uses_format() {
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 14, 9, 5, 7).unwrap();
        assert_eq!(filename("shot_%Y%m%d_%H%M%S", t), "shot_20261014_090507.png");
    }

    #[test]
    fn windows_invalid_chars_are_replaced() {
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 14, 9, 5, 7).unwrap();
        // `%H:%M` is the classic: ':' is illegal in a Windows filename.
        assert_eq!(filename("shot_%H:%M:%S", t), "shot_09_05_07.png");
        assert_eq!(filename("a/b\\c*d?e\"f<g>h|i", t), "a_b_c_d_e_f_g_h_i.png");
    }

    #[test]
    fn reserved_and_trailing_names_are_made_safe() {
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 14, 9, 5, 7).unwrap();
        assert_eq!(filename("CON", t), "_CON.png");
        assert_eq!(filename("nul", t), "_nul.png");
        assert_eq!(filename("shot. ", t), "shot.png");
        assert_eq!(filename(" . ", t), "snapr_2026-10-14_09-05-07.png");
    }

    #[test]
    fn render_pattern_reports_bad_patterns() {
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 14, 9, 5, 7).unwrap();
        assert_eq!(render_pattern("%Y-%m-%d", t).as_deref(), Some("2026-10-14"));
        assert_eq!(render_pattern("%Q%!", t), None);
    }

    #[test]
    fn bad_format_falls_back() {
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 14, 9, 5, 7).unwrap();
        assert_eq!(filename("%Q%!", t), "snapr_2026-10-14_09-05-07.png");
    }

    #[test]
    fn save_creates_dir_and_roundtrips() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("nested").join("shots");
        let img = RgbaImage::from_pixel(7, 5, image::Rgba([1, 2, 3, 255]));
        let p = save_png(&img, &dir, "a").unwrap();
        let back = image::open(&p).unwrap().to_rgba8();
        assert_eq!(back.dimensions(), (7, 5));
        assert_eq!(back.get_pixel(0, 0).0, [1, 2, 3, 255]);
    }

    #[test]
    fn same_name_not_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let img = RgbaImage::new(2, 2);
        let a = save_png(&img, tmp.path(), "fixed").unwrap();
        let b = save_png(&img, tmp.path(), "fixed").unwrap();
        assert_ne!(a, b);
        assert!(a.exists() && b.exists());
    }

    #[test]
    fn unwritable_dir_is_error_not_panic() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("iam_a_file");
        std::fs::write(&file, "x").unwrap();
        let img = RgbaImage::new(2, 2);
        assert!(save_png(&img, &file.join("sub"), "a").is_err());
    }

    #[test]
    fn target_overrides_dir_and_can_skip_save() {
        let tmp = tempfile::tempdir().unwrap();
        let (default_dir, other) = (tmp.path().join("default"), tmp.path().join("other"));
        let cfg = Config { save_dir: default_dir.clone(), ..Config::default() };
        let img = RgbaImage::new(2, 2);
        let t = Target { save_dir: Some(other.clone()), clipboard: false, ..Target::default() };
        let e = emit(&img, &cfg, &t);
        assert!(e.saved_bytes.is_some() && !e.clipboard_ok);
        assert_eq!(std::fs::read_dir(&other).unwrap().count(), 1);
        assert!(!default_dir.exists());
        let t = Target { clipboard: false, save: false, ..Target::default() };
        assert!(emit(&img, &cfg, &t).saved_bytes.is_none());
        assert!(!default_dir.exists());
    }
}
