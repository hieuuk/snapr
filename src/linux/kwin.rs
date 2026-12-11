//! Screen capture on KDE Plasma.
//!
//! * Monitors, the cursor and the window stack come from a tiny KWin script: Wayland gives
//!   clients no way to list other windows, but KWin scripts can, and report back over D-Bus.
//! * Pixels come from KWin's `org.kde.KWin.ScreenShot2`, which is silent and fast but only
//!   answers programs whose `.desktop` file lists it under `X-KDE-DBUS-Restricted-Interfaces`
//!   (the Linux installer writes one). Otherwise the XDG desktop portal is used, which may ask
//!   the user for permission.

use crate::capture::{Rect, Shot};
use image::RgbaImage;
use serde::Deserialize;
use std::collections::HashMap;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, mpsc};
use std::time::Duration;
use zbus::blocking::Proxy;
use zbus::zvariant::{Fd, OwnedValue, Value};

type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Screen {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default = "one")]
    pub scale: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Debug, Deserialize, Default)]
struct Point {
    x: f64,
    y: f64,
}

/// What the KWin script reports. All coordinates are KWin's logical pixels.
#[derive(Debug, Deserialize)]
struct Layout {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    cursor: Point,
    #[serde(default)]
    screens: Vec<Screen>,
    /// Topmost first.
    #[serde(default)]
    windows: Vec<Area>,
}

const OBJECT_PATH: &str = "/io/github/hieuuk/snapr/KWinScript";
const INTERFACE: &str = "io.github.hieuuk.snapr.KWinScript";

/// Plasma 6 scripting API. `@...@` placeholders are filled in per run.
const SCRIPT: &str = r#"(function () {
    let out;
    try {
        out = { cursor: { x: workspace.cursorPos.x, y: workspace.cursorPos.y }, screens: [], windows: [] };
        for (const s of workspace.screens) {
            const g = s.geometry;
            out.screens.push({ name: s.name, x: g.x, y: g.y, w: g.width, h: g.height, scale: s.devicePixelRatio });
        }
        const desk = workspace.currentDesktop;
        const activity = workspace.currentActivity;
        const list = workspace.stackingOrder;
        for (let i = list.length - 1; i >= 0; i--) {
            const w = list[i];
            if (!w || w.deleted || w.minimized || w.hidden || w.desktopWindow) continue;
            if (!(w.normalWindow || w.dialog || w.utility || w.dock || w.splash)) continue;
            if (!w.onAllDesktops && !(w.desktops || []).some(d => d.id === desk.id)) continue;
            if (w.activities && w.activities.length && !w.activities.includes(activity)) continue;
            const g = w.frameGeometry;
            out.windows.push({ x: g.x, y: g.y, w: g.width, h: g.height });
        }
    } catch (err) {
        out = { error: String(err) };
    }
    callDBus("@SERVICE@", "@PATH@", "@IFACE@", "Report", "@TOKEN@", JSON.stringify(out));
})();
"#;

/// The script's answer for the run with this token.
static PENDING: Mutex<Option<(String, mpsc::Sender<String>)>> = Mutex::new(None);
static RUNS: AtomicU64 = AtomicU64::new(0);

struct Reporter;

#[zbus::interface(name = "io.github.hieuuk.snapr.KWinScript")]
impl Reporter {
    fn report(&self, token: String, json: String) {
        if let Ok(p) = PENDING.lock()
            && let Some((t, tx)) = p.as_ref()
            && *t == token
        {
            let _ = tx.send(json);
        }
    }
}

fn serve(bus: &zbus::blocking::Connection) -> Res<()> {
    static ONCE: Once = Once::new();
    let mut result = Ok(());
    ONCE.call_once(|| {
        result = bus.object_server().at(OBJECT_PATH, Reporter).map(|_| ()).map_err(e);
    });
    result
}

fn layout() -> Res<Layout> {
    let bus = super::bus()?;
    serve(bus)?;
    let token = format!("{}-{}", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed));
    let (tx, rx) = mpsc::channel();
    *PENDING.lock().map_err(e)? = Some((token.clone(), tx));
    let me = bus.unique_name().ok_or("no D-Bus name")?.to_string();
    let script = SCRIPT.replace("@SERVICE@", &me).replace("@PATH@", OBJECT_PATH).replace("@IFACE@", INTERFACE).replace("@TOKEN@", &token);
    let path = crate::platform::runtime_dir().join(format!("snapr-kwin-{token}.js"));
    std::fs::write(&path, script).map_err(e)?;
    let plugin = format!("snapr-{token}");
    let result = (|| {
        let scripting = Proxy::new(bus, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting").map_err(e)?;
        let id: i32 = scripting.call("loadScript", &(path.to_string_lossy().as_ref(), plugin.as_str())).map_err(|err| format!("KWin scripting unavailable (is this KDE Plasma?): {err}"))?;
        if id < 0 {
            return Err("KWin refused the script".to_string());
        }
        let run = (|| {
            let script = Proxy::new(bus, "org.kde.KWin", format!("/Scripting/Script{id}"), "org.kde.kwin.Script").map_err(e)?;
            script.call::<_, _, ()>("run", &()).map_err(e)?;
            rx.recv_timeout(Duration::from_secs(2)).map_err(|_| "KWin script did not answer".to_string())
        })();
        let _ = scripting.call::<_, _, bool>("unloadScript", &(plugin.as_str(),));
        run
    })();
    let _ = std::fs::remove_file(&path);
    *PENDING.lock().map_err(e)? = None;
    let lay: Layout = serde_json::from_str(&result?).map_err(e)?;
    match lay.error {
        Some(err) => Err(format!("KWin script: {err}")),
        None => Ok(lay),
    }
}

fn pick_screen(lay: &Layout) -> Res<&Screen> {
    let Point { x, y } = lay.cursor;
    lay.screens
        .iter()
        .find(|s| x >= s.x && y >= s.y && x < s.x + s.w && y < s.y + s.h)
        .or(lay.screens.first())
        .ok_or_else(|| "no screens".to_string())
}

/// One monitor at native resolution through `org.kde.KWin.ScreenShot2`.
fn screenshot(name: &str) -> Res<RgbaImage> {
    let bus = super::bus()?;
    let proxy = Proxy::new(bus, "org.kde.KWin", "/org/kde/KWin/ScreenShot2", "org.kde.KWin.ScreenShot2").map_err(e)?;
    // A deleted temp file, not a pipe: KWin writes to the fd non-blocking and Qt buffers the
    // last chunk, so on a pipe that is full at that moment the tail is silently dropped
    // (most captures came back 8 KiB short). A regular file never refuses a write.
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join(format!("snapr-shot-{}-{}", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed)));
    let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).map_err(e)?;
    let _ = std::fs::remove_file(&path);
    let mut opts: HashMap<&str, Value> = HashMap::new();
    opts.insert("native-resolution", true.into());
    opts.insert("include-cursor", false.into());
    let meta: HashMap<String, OwnedValue> = proxy.call("CaptureScreen", &(name, opts, Fd::from(file.as_fd()))).map_err(e)?;
    let get = |k: &str| meta.get(k).and_then(|v| u32::try_from(v).ok()).ok_or_else(|| format!("screenshot reply lacks {k}"));
    // KWin writes the pixels after replying; wait until the whole image is there.
    let need = u64::from(get("stride")?) * u64::from(get("height")?);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while file.metadata().map_err(e)?.len() < need && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    // Positional read: the file offset is shared with KWin's copy of the fd.
    let mut data = vec![0; file.metadata().map_err(e)?.len() as usize];
    std::os::unix::fs::FileExt::read_exact_at(&file, &mut data, 0).map_err(e)?;
    raw_to_rgba(&data, get("width")?, get("height")?, get("stride")?, get("format")?)
}

/// KWin sends a raw QImage buffer. Screens are opaque, so alpha is forced to 255.
fn raw_to_rgba(data: &[u8], w: u32, h: u32, stride: u32, format: u32) -> Res<RgbaImage> {
    // QImage::Format: (bytes per pixel, byte index of R, G, B), little-endian layout.
    let (bpp, r, g, b) = match format {
        4..=6 => (4, 2, 1, 0),   // RGB32 / ARGB32 / ARGB32_Premultiplied: 0xAARRGGBB words
        16..=18 => (4, 0, 1, 2), // RGBX8888 / RGBA8888 / RGBA8888_Premultiplied
        13 => (3, 0, 1, 2),      // RGB888
        29 => (3, 2, 1, 0),      // BGR888
        f => return Err(format!("unsupported screenshot pixel format {f}")),
    };
    let (wu, hu, su) = (w as usize, h as usize, stride as usize);
    if su < wu * bpp || data.len() < su * hu.saturating_sub(1) + wu * bpp {
        return Err(format!("screenshot buffer too short: {} bytes for {w}x{h} stride {stride}", data.len()));
    }
    let mut out = Vec::with_capacity(wu * hu * 4);
    for row in data.chunks(su).take(hu) {
        for px in row[..wu * bpp].chunks_exact(bpp) {
            out.extend_from_slice(&[px[r], px[g], px[b], 255]);
        }
    }
    RgbaImage::from_raw(w, h, out).ok_or_else(|| "bad image size".to_string())
}

/// The XDG desktop portal's screenshot (whole desktop as a PNG file), cropped to `screen`.
fn portal(screen: &Screen, all: &[Screen]) -> Res<RgbaImage> {
    let bus = super::bus()?;
    let token = format!("snapr{}", RUNS.fetch_add(1, Ordering::Relaxed));
    let sender = bus.unique_name().ok_or("no D-Bus name")?.trim_start_matches(':').replace('.', "_");
    let request = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .map_err(e)?
        .member("Response")
        .map_err(e)?
        .path(request.as_str())
        .map_err(e)?
        .build();
    let mut responses = zbus::blocking::MessageIterator::for_match_rule(rule, bus, Some(4)).map_err(e)?;
    let proxy = Proxy::new(bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Screenshot").map_err(e)?;
    let mut opts: HashMap<&str, Value> = HashMap::new();
    opts.insert("handle_token", token.as_str().into());
    opts.insert("interactive", false.into());
    let _: zbus::zvariant::OwnedObjectPath = proxy.call("Screenshot", &("", opts)).map_err(e)?;
    // The portal may show a permission dialog first, so wait generously.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(responses.next());
    });
    let msg = rx.recv_timeout(Duration::from_secs(60)).map_err(|_| "portal did not answer".to_string())?.ok_or("portal closed")?.map_err(e)?;
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().map_err(e)?;
    if code != 0 {
        return Err("screenshot permission denied in the desktop portal".into());
    }
    let uri: String = results.get("uri").and_then(|v| String::try_from(v.clone()).ok()).ok_or("portal gave no file")?;
    let path = file_uri_path(&uri).ok_or_else(|| format!("unexpected portal uri {uri}"))?;
    let full = image::open(&path).map_err(e)?.into_rgba8();
    // The portal writes a file just for this request (KDE puts it in ~/Pictures); it is not a
    // screenshot the user asked to keep, so do not leave it behind.
    let _ = std::fs::remove_file(&path);
    let crop = portal_crop(screen, all, full.dimensions());
    Ok(image::imageops::crop_imm(&full, crop.x as u32, crop.y as u32, crop.w, crop.h).to_image())
}

/// Where `screen` lies in a portal image of the whole desktop (bounding box of all screens).
fn portal_crop(screen: &Screen, all: &[Screen], (iw, ih): (u32, u32)) -> Rect {
    let x0 = all.iter().map(|s| s.x).fold(f64::INFINITY, f64::min).min(screen.x);
    let y0 = all.iter().map(|s| s.y).fold(f64::INFINITY, f64::min).min(screen.y);
    let x1 = all.iter().map(|s| s.x + s.w).fold(f64::NEG_INFINITY, f64::max).max(screen.x + screen.w);
    let y1 = all.iter().map(|s| s.y + s.h).fold(f64::NEG_INFINITY, f64::max).max(screen.y + screen.h);
    let (kx, ky) = (iw as f64 / (x1 - x0), ih as f64 / (y1 - y0));
    let r = Rect {
        x: ((screen.x - x0) * kx).round() as i32,
        y: ((screen.y - y0) * ky).round() as i32,
        w: (screen.w * kx).round() as u32,
        h: (screen.h * ky).round() as u32,
    };
    r.clip(iw, ih).unwrap_or(Rect { x: 0, y: 0, w: iw, h: ih })
}

fn file_uri_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    use std::os::unix::ffi::OsStringExt;
    Some(std::ffi::OsString::from_vec(out).into())
}

/// Window frames (logical pixels) as image-local pixels of `screen`, clipped to the image.
fn to_image_rects(windows: &[Area], screen: &Screen, (iw, ih): (u32, u32)) -> Vec<Rect> {
    let (kx, ky) = (iw as f64 / screen.w, ih as f64 / screen.h);
    windows
        .iter()
        .filter_map(|a| {
            let x0 = ((a.x - screen.x) * kx).round() as i32;
            let y0 = ((a.y - screen.y) * ky).round() as i32;
            let x1 = ((a.x + a.w - screen.x) * kx).round() as i32;
            let y1 = ((a.y + a.h - screen.y) * ky).round() as i32;
            (x1 > x0 && y1 > y0).then(|| Rect { x: x0, y: y0, w: (x1 - x0) as u32, h: (y1 - y0) as u32 }).and_then(|r| r.clip(iw, ih))
        })
        .collect()
}

/// Freeze the monitor under the cursor.
pub fn grab() -> Res<Shot> {
    let lay = layout()?;
    let screen = pick_screen(&lay)?.clone();
    let image = match screenshot(&screen.name) {
        Ok(img) => img,
        Err(err) => {
            log::warn!("KWin screenshot unavailable ({err}); falling back to the desktop portal");
            portal(&screen, &lay.screens)?
        }
    };
    let origin = match super::x11::monitor_origin(&screen.name) {
        Ok(Some(o)) => o,
        other => {
            log::warn!("no X11 monitor named {} ({other:?}); using KWin's position", screen.name);
            (screen.x.round() as i32, screen.y.round() as i32)
        }
    };
    let windows = to_image_rects(&lay.windows, &screen, image.dimensions());
    let window_ids = vec![0; windows.len()];
    Ok(Shot { image, origin, scale_factor: screen.scale as f32, windows, window_ids })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: f64, y: f64, w: f64, h: f64) -> Screen {
        Screen { name: "S".into(), x, y, w, h, scale: 1.0 }
    }

    #[test]
    fn argb32_little_endian_becomes_rgba() {
        // One row, two pixels, stride padded to 12 bytes: B G R A words.
        let data = [10, 20, 30, 0, 1, 2, 3, 4, 9, 9, 9, 9];
        let img = raw_to_rgba(&data, 2, 1, 12, 5).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [30, 20, 10, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [3, 2, 1, 255]);
    }

    #[test]
    fn rgba8888_and_short_buffers() {
        let img = raw_to_rgba(&[1, 2, 3, 0], 1, 1, 4, 17).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [1, 2, 3, 255]);
        assert!(raw_to_rgba(&[1, 2, 3], 1, 1, 4, 17).is_err());
        assert!(raw_to_rgba(&[0; 16], 1, 1, 4, 99).is_err());
    }

    #[test]
    fn windows_scale_into_image_pixels() {
        // Second monitor at logical x=1920, scale 1.5 => image is 1.5x the logical size.
        let s = screen(1920.0, 0.0, 1280.0, 720.0);
        let r = to_image_rects(&[Area { x: 2020.0, y: 100.0, w: 200.0, h: 100.0 }, Area { x: 0.0, y: 0.0, w: 50.0, h: 50.0 }], &s, (1920, 1080));
        assert_eq!(r, vec![Rect { x: 150, y: 150, w: 300, h: 150 }]);
    }

    #[test]
    fn cursor_picks_its_screen() {
        let lay = Layout { error: None, cursor: Point { x: 2000.0, y: 10.0 }, screens: vec![screen(0.0, 0.0, 1920.0, 1080.0), Screen { name: "B".into(), ..screen(1920.0, 0.0, 1920.0, 1080.0) }], windows: vec![] };
        assert_eq!(pick_screen(&lay).unwrap().name, "B");
    }

    #[test]
    fn portal_crop_finds_the_screen() {
        let all = [screen(0.0, 0.0, 1920.0, 1080.0), screen(1920.0, 0.0, 1920.0, 1080.0)];
        assert_eq!(portal_crop(&all[1], &all, (3840, 1080)), Rect { x: 1920, y: 0, w: 1920, h: 1080 });
    }

    #[test]
    fn file_uris_decode() {
        assert_eq!(file_uri_path("file:///tmp/a%20b.png").unwrap(), std::path::PathBuf::from("/tmp/a b.png"));
        assert!(file_uri_path("https://x").is_none());
    }

    #[test]
    #[ignore = "needs a KDE Plasma session"]
    fn grab_smoke() {
        let t = std::time::Instant::now();
        let lay = layout().unwrap();
        println!("layout {:?} in {:?}", lay.screens, t.elapsed());
        let t = std::time::Instant::now();
        println!("kwin screenshot: {:?} in {:?}", screenshot(&lay.screens[0].name).map(|i| i.dimensions()), t.elapsed());
        let s = grab().unwrap();
        println!("{}x{} origin={:?} windows={} in {:?}", s.image.width(), s.image.height(), s.origin, s.windows.len(), t.elapsed());
    }
}
