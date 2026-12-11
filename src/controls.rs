//! Child-control rectangles of a window via UI Automation, for click-to-pick in region mode.
//! Walked on a worker thread: big trees (browsers, Electron) are slow, so the walk is capped.
//! Windows only; elsewhere `collect` finds nothing and the overlay never asks.

use crate::capture::Rect;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
const MAX_ELEMENTS: usize = 1500;
#[cfg(windows)]
const MAX_DEPTH: usize = 12;
#[cfg(windows)]
const BUDGET: Duration = Duration::from_millis(500);
/// Smaller than this is noise (separators, hairlines).
#[cfg(windows)]
const MIN_SIDE: u32 = 8;

/// Smallest rect containing `(x, y)`; ties go to the later (deeper) entry.
pub fn smallest_containing(rects: &[Rect], x: f32, y: f32) -> Option<Rect> {
    rects
        .iter()
        .filter(|r| r.contains(x, y))
        .min_by_key(|r| (r.w as u64) * (r.h as u64))
        .copied()
}

#[cfg(not(windows))]
pub fn collect(_hwnd: isize, _origin: (i32, i32), _image: (u32, u32), _window: Rect) -> Vec<Rect> {
    Vec::new()
}

/// Visible descendants of `hwnd`, in image-local pixels (`origin` = monitor top-left),
/// clipped to the image and to the window itself. Empty on any UIA failure.
#[cfg(windows)]
pub fn collect(hwnd: isize, origin: (i32, i32), image: (u32, u32), window: Rect) -> Vec<Rect> {
    collect_inner(hwnd, origin, image, window).unwrap_or_default()
}

#[cfg(windows)]
fn collect_inner(hwnd: isize, origin: (i32, i32), image: (u32, u32), window: Rect) -> uiautomation::Result<Vec<Rect>> {
    use uiautomation::UIAutomation;
    let ui = UIAutomation::new()?;
    let walker = ui.get_control_view_walker()?;
    let root = ui.element_from_handle(hwnd.into())?;
    let started = Instant::now();
    let mut out = Vec::new();
    let mut seen = 0usize;
    // (element, depth); iterative so a deep tree can't overflow the worker's stack.
    let mut stack = vec![(root, 0usize)];
    while let Some((el, depth)) = stack.pop() {
        if depth > 0 {
            seen += 1;
            if let Ok(b) = el.get_bounding_rectangle() {
                let r = Rect {
                    x: b.get_left() - origin.0,
                    y: b.get_top() - origin.1,
                    w: b.get_width().max(0) as u32,
                    h: b.get_height().max(0) as u32,
                };
                if let Some(c) = r.clip(image.0, image.1).and_then(|c| clip_to(c, window))
                    && c.w >= MIN_SIDE && c.h >= MIN_SIDE {
                        out.push(c);
                    }
            }
        }
        if seen >= MAX_ELEMENTS || started.elapsed() > BUDGET {
            break;
        }
        if depth < MAX_DEPTH
            && let Some(kids) = walker.get_children(&el) {
                // Reversed so the first child is popped (and so listed) first.
                stack.extend(kids.into_iter().rev().map(|k| (k, depth + 1)));
            }
    }
    Ok(out)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn clip_to(r: Rect, w: Rect) -> Option<Rect> {
    let x0 = r.x.max(w.x);
    let y0 = r.y.max(w.y);
    let x1 = (r.x + r.w as i32).min(w.x + w.w as i32);
    let y1 = (r.y + r.h as i32).min(w.y + w.h as i32);
    (x1 > x0 && y1 > y0).then(|| Rect { x: x0, y: y0, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn picks_smallest_containing() {
        let rs = [r(0, 0, 100, 100), r(10, 10, 20, 20), r(50, 50, 10, 10)];
        assert_eq!(smallest_containing(&rs, 15.0, 15.0), Some(r(10, 10, 20, 20)));
        assert_eq!(smallest_containing(&rs, 80.0, 80.0), Some(r(0, 0, 100, 100)));
        assert_eq!(smallest_containing(&rs, 200.0, 5.0), None);
    }

    #[test]
    fn clips_to_window() {
        assert_eq!(clip_to(r(-5, -5, 20, 20), r(0, 0, 100, 100)), Some(r(0, 0, 15, 15)));
        assert_eq!(clip_to(r(200, 0, 10, 10), r(0, 0, 100, 100)), None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs a real desktop"]
    fn collect_desktop_window_smoke() {
        crate::platform::init();
        let s = crate::capture::grab().unwrap();
        let n: usize = s.windows.iter().zip(&s.window_ids).take(3).map(|(w, id)| collect(*id, s.origin, s.image.dimensions(), *w).len()).sum();
        println!("controls in top 3 windows: {n}");
    }
}
