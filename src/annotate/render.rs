use super::model::{Doc, Pos, Shape, ShapeKind, note_px};
use ab_glyph::{FontArc, PxScale};
use image::{Rgba, RgbaImage, imageops};
use std::sync::OnceLock;

const BLUR_SIGMA: f32 = 8.0;

/// Windows fonts used for characters the bundled font lacks (accents beyond Latin, CJK, emoji).
#[cfg(windows)]
const FALLBACK_FILES: [&str; 4] = ["segoeui.ttf", "msyh.ttc", "malgun.ttf", "seguisym.ttf"];

/// Raw bytes of the installed fallback fonts, for both the saved image and the on-screen preview.
#[cfg(windows)]
pub fn system_fallbacks() -> Vec<(String, Vec<u8>)> {
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join("Fonts");
    FALLBACK_FILES.iter().filter_map(|f| Some((format!("sys-{f}"), std::fs::read(dir.join(f)).ok()?))).collect()
}

/// Linux: ask fontconfig for a general sans font, then CJK, Korean and symbol coverage.
/// Duplicates (one font covering several) are loaded once.
#[cfg(not(windows))]
pub fn system_fallbacks() -> Vec<(String, Vec<u8>)> {
    const PATTERNS: [&str; 4] = ["sans-serif", "sans-serif:lang=zh-cn", "sans-serif:lang=ko", "Noto Sans Symbols2"];
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for pat in PATTERNS {
        let out = std::process::Command::new("fc-match").args(["--format=%{file}", pat]).output();
        if let Ok(o) = out
            && o.status.success()
        {
            let p = std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            if p.is_file() && !files.contains(&p) {
                files.push(p);
            }
        }
    }
    files
        .iter()
        .filter_map(|p| Some((format!("sys-{}", p.file_name()?.to_string_lossy()), std::fs::read(p).ok()?)))
        .collect()
}

/// Index 0 is the bundled font; the rest are whichever system fallbacks could be loaded.
fn fonts() -> &'static [FontArc] {
    static FONTS: OnceLock<Vec<FontArc>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let defs = egui::FontDefinitions::default();
        // Any bundled egui font will do; prefer the proportional one.
        let data = defs
            .font_data
            .get("Ubuntu-Light")
            .or_else(|| defs.font_data.values().next())
            .expect("egui ships default fonts");
        let mut v = vec![FontArc::try_from_vec(data.font.to_vec()).expect("valid font")];
        v.extend(system_fallbacks().into_iter().filter_map(|(_, bytes)| FontArc::try_from_vec(bytes).ok()));
        v
    })
}

/// First font that has a glyph for `c` (0 if none does: the bundled font draws its "missing" box).
fn font_index(c: char) -> usize {
    use ab_glyph::Font;
    fonts().iter().position(|f| f.glyph_id(c).0 != 0).unwrap_or(0)
}

/// Draw `text` left to right, switching font per run of characters.
fn draw_text(img: &mut RgbaImage, color: Rgba<u8>, x: i32, y: i32, scale: PxScale, text: &str) {
    let mut x = x;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let idx = font_index(first);
        let end = rest.char_indices().find(|(_, c)| font_index(*c) != idx).map_or(rest.len(), |(i, _)| i);
        let (run, tail) = rest.split_at(end);
        let font = &fonts()[idx];
        imageproc::drawing::draw_text_mut(img, color, x, y, scale, font, run);
        x += imageproc::drawing::text_size(scale, font, run).0 as i32;
        rest = tail;
    }
}

/// Rasterise `doc` over `original`. Blur always samples `original`, never the annotated buffer.
pub fn render(original: &RgbaImage, doc: &Doc, note_background: bool) -> RgbaImage {
    let mut out = original.clone();
    for s in &doc.shapes {
        match &s.kind {
            ShapeKind::Line { a, b, arrow } => {
                thick_line(&mut out, *a, *b, s.size, s.color);
                if *arrow {
                    arrow_head(&mut out, *a, *b, s.size, s.color);
                }
            }
            ShapeKind::Rect { .. } => {
                let (lo, hi) = s.bounds();
                let corners = [lo, Pos { x: hi.x, y: lo.y }, hi, Pos { x: lo.x, y: hi.y }];
                for i in 0..4 {
                    thick_line(&mut out, corners[i], corners[(i + 1) % 4], s.size, s.color);
                }
            }
            ShapeKind::Blur { .. } => blur_region(original, &mut out, s),
            ShapeKind::Note { pos, text } => note(&mut out, s, *pos, text, note_background),
        }
    }
    out
}

fn blend(img: &mut RgbaImage, x: i32, y: i32, c: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    let a = c[3] as u32;
    for i in 0..3 {
        p[i] = ((c[i] as u32 * a + p[i] as u32 * (255 - a)) / 255) as u8;
    }
    p[3] = 255;
}

fn stamp(img: &mut RgbaImage, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
    let (x0, x1) = ((cx - r).floor() as i32, (cx + r).ceil() as i32);
    let (y0, y1) = ((cy - r).floor() as i32, (cy + r).ceil() as i32);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            if dx * dx + dy * dy <= r * r {
                blend(img, x, y, c);
            }
        }
    }
}

fn thick_line(img: &mut RgbaImage, a: Pos, b: Pos, size: f32, c: [u8; 4]) {
    let r = (size / 2.0).max(0.5);
    let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let steps = (len / (r * 0.5).max(0.5)).ceil().max(1.0) as i32;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        stamp(img, a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, r, c);
    }
}

fn arrow_head(img: &mut RgbaImage, a: Pos, b: Pos, size: f32, c: [u8; 4]) {
    let ang = (a.y - b.y).atan2(a.x - b.x);
    let len = (size * 5.0).max(14.0);
    for off in [0.45_f32, -0.45] {
        let t = Pos { x: b.x + len * (ang + off).cos(), y: b.y + len * (ang + off).sin() };
        thick_line(img, b, t, size, c);
    }
}

fn blur_region(original: &RgbaImage, out: &mut RgbaImage, s: &Shape) {
    let (lo, hi) = s.bounds();
    let x0 = (lo.x.max(0.0) as u32).min(original.width());
    let y0 = (lo.y.max(0.0) as u32).min(original.height());
    let x1 = (hi.x.max(0.0).ceil() as u32).min(original.width());
    let y1 = (hi.y.max(0.0).ceil() as u32).min(original.height());
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let sub = imageops::crop_imm(original, x0, y0, x1 - x0, y1 - y0).to_image();
    let blurred = imageops::blur(&sub, BLUR_SIGMA);
    imageops::replace(out, &blurred, x0 as i64, y0 as i64);
}

fn note(img: &mut RgbaImage, s: &Shape, p: Pos, text: &str, background: bool) {
    if background {
        let (lo, hi) = s.bounds();
        let lum = s.color[0] as u32 * 3 + s.color[1] as u32 * 6 + s.color[2] as u32;
        let bg = if lum > 1275 { [0, 0, 0, 170] } else { [255, 255, 255, 200] };
        for y in lo.y as i32..hi.y.ceil() as i32 {
            for x in lo.x as i32..hi.x.ceil() as i32 {
                blend(img, x, y, bg);
            }
        }
    }
    draw_text(img, Rgba(s.color), p.x as i32, p.y as i32, PxScale::from(note_px(s.size)), text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::model::pos;

    const RED: [u8; 4] = [255, 0, 0, 255];

    fn white(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]))
    }

    fn striped(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, _| if x % 2 == 0 { Rgba([0, 0, 0, 255]) } else { Rgba([255, 255, 255, 255]) })
    }

    #[test]
    fn note_uses_fallback_font_for_cjk_and_emoji() {
        if !fonts()[1..].iter().any(|f| f.glyph_id('\u{4e2d}').0 != 0) {
            return; // no CJK fallback font on this machine (e.g. a bare CI runner)
        }
        assert_eq!(font_index('a'), 0);
        assert!(font_index('\u{4e2d}') > 0, "CJK should come from a fallback font");
        let img = white(200, 80);
        let mut d = Doc::default();
        d.add(ShapeKind::Note { pos: pos(5.0, 5.0), text: "\u{4e2d}\u{6587}ab".into() }, [0, 0, 0, 255], 4.0);
        let out = render(&img, &d, false);
        let dark = out.pixels().filter(|p| p.0[0] < 100).count();
        assert!(dark > 100, "CJK glyphs should be drawn, got {dark} dark pixels");
    }

    #[test]
    fn note_draws_emoji_from_symbol_font() {
        if fonts().len() < 2 {
            return;
        }
        let img = white(120, 80);
        let mut d = Doc::default();
        d.add(ShapeKind::Note { pos: pos(5.0, 5.0), text: "\u{1F600}".into() }, [0, 0, 0, 255], 4.0);
        let dark = render(&img, &d, false).pixels().filter(|p| p.0[0] < 100).count();
        assert!(dark > 50, "emoji should have visible pixels, got {dark}");
    }

    #[test]
    fn line_colors_pixels() {
        let img = white(50, 50);
        let mut d = Doc::default();
        d.add(ShapeKind::Line { a: pos(5.0, 25.0), b: pos(45.0, 25.0), arrow: false }, RED, 4.0);
        let out = render(&img, &d, false);
        assert_eq!(out.get_pixel(25, 25).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(25, 40).0, [255, 255, 255, 255]);
    }

    #[test]
    fn arrow_head_draws_off_axis() {
        let img = white(80, 80);
        let mut d = Doc::default();
        d.add(ShapeKind::Line { a: pos(10.0, 40.0), b: pos(70.0, 40.0), arrow: true }, RED, 3.0);
        let out = render(&img, &d, false);
        // a head barb sits above/below the shaft just before the tip
        assert!((20..40).any(|y| out.get_pixel(62, y).0 == RED) || (41..60).any(|y| out.get_pixel(62, y).0 == RED));
    }

    #[test]
    fn rect_outline_only() {
        let img = white(60, 60);
        let mut d = Doc::default();
        d.add(ShapeKind::Rect { a: pos(10.0, 10.0), b: pos(50.0, 50.0) }, RED, 3.0);
        let out = render(&img, &d, false);
        assert_eq!(out.get_pixel(30, 10).0, RED);
        assert_eq!(out.get_pixel(30, 30).0, [255, 255, 255, 255]);
    }

    #[test]
    fn blur_changes_region_and_hides_shapes_beneath() {
        let img = striped(60, 60);
        let mut d = Doc::default();
        d.add(ShapeKind::Line { a: pos(0.0, 30.0), b: pos(60.0, 30.0), arrow: false }, RED, 6.0);
        d.add(ShapeKind::Blur { a: pos(10.0, 10.0), b: pos(50.0, 50.0) }, RED, 3.0);
        let out = render(&img, &d, false);
        // inside blur: not red, and softened versus the hard stripes
        let p = out.get_pixel(30, 30).0;
        assert_ne!(p, RED);
        assert!(p[0] > 10 && p[0] < 245, "expected blurred grey, got {p:?}");
        // outside blur the line still shows
        assert_eq!(out.get_pixel(3, 30).0, RED);
    }

    #[test]
    fn shapes_outside_bounds_do_not_panic() {
        let img = white(20, 20);
        let mut d = Doc::default();
        d.add(ShapeKind::Rect { a: pos(-50.0, -50.0), b: pos(500.0, 500.0) }, RED, 3.0);
        d.add(ShapeKind::Blur { a: pos(100.0, 100.0), b: pos(200.0, 200.0) }, RED, 3.0);
        d.add(ShapeKind::Blur { a: pos(-30.0, -30.0), b: pos(10.0, 10.0) }, RED, 3.0);
        d.add(ShapeKind::Line { a: pos(-10.0, -10.0), b: pos(1000.0, 1000.0), arrow: true }, RED, 3.0);
        d.add(ShapeKind::Note { pos: pos(900.0, 900.0), text: "x".into() }, RED, 3.0);
        let out = render(&img, &d, true);
        assert_eq!(out.dimensions(), (20, 20));
    }

    #[test]
    fn note_draws_text_pixels() {
        let img = white(120, 60);
        let mut d = Doc::default();
        d.add(ShapeKind::Note { pos: pos(5.0, 5.0), text: "Hi".into() }, [0, 0, 0, 255], 4.0);
        let out = render(&img, &d, false);
        assert!(out.pixels().any(|p| p.0[0] < 128), "text should darken some pixels");
    }
}
