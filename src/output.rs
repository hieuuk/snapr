use crate::config::Config;
use image::RgbaImage;
use std::path::{Path, PathBuf};

pub fn filename(format: &str, now: chrono::DateTime<chrono::Local>) -> String {
    // A bad strftime pattern makes `format` panic via Display, so render through write!.
    use std::fmt::Write;
    let mut s = String::new();
    if write!(s, "{}", now.format(format)).is_err() || s.is_empty() {
        s = now.format("clippy_%Y-%m-%d_%H-%M-%S").to_string();
    }
    format!("{s}.png")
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
    let mut cb = arboard::Clipboard::new()?;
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

pub fn emit(img: &RgbaImage, cfg: &Config) -> Emitted {
    // Clipboard first: it needs only raw pixels, so a slow or hung save target (dead network
    // share, PNG encode of a big shot) never delays the paste.
    let clipboard_ok = match copy_clipboard(img) {
        Ok(()) => true,
        Err(e) => {
            log::error!("clipboard failed: {e}");
            false
        }
    };
    let t = std::time::Instant::now();
    let saved = match save_png(img, &cfg.save_dir, &cfg.filename_format) {
        Ok(p) => std::fs::metadata(&p).ok().map(|m| m.len()),
        Err(e) => {
            log::error!("save failed: {e}");
            None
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
    fn bad_format_falls_back() {
        let t = chrono::Local.with_ymd_and_hms(2026, 10, 14, 9, 5, 7).unwrap();
        assert_eq!(filename("%Q%!", t), "clippy_2026-10-14_09-05-07.png");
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
}
