/// Coordinates are selection-local physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pos {
    pub x: f32,
    pub y: f32,
}

pub fn pos(x: f32, y: f32) -> Pos {
    Pos { x, y }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShapeKind {
    Line { a: Pos, b: Pos, arrow: bool },
    Rect { a: Pos, b: Pos },
    Blur { a: Pos, b: Pos },
    Note { pos: Pos, text: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub id: u64,
    pub kind: ShapeKind,
    pub color: [u8; 4],
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Start,
    End,
    TL,
    TR,
    BL,
    BR,
}

/// Click tolerance around thin shapes, px.
pub const TOL: f32 = 6.0;
/// Radius of a resize handle, px.
pub const HANDLE_R: f32 = 8.0;

/// Note font height in px for a given shape size.
pub fn note_px(size: f32) -> f32 {
    size * NOTE_SCALE
}

const NOTE_SCALE: f32 = 8.0;

pub fn normalize(a: Pos, b: Pos) -> (Pos, Pos) {
    (pos(a.x.min(b.x), a.y.min(b.y)), pos(a.x.max(b.x), a.y.max(b.y)))
}

impl Shape {
    /// Axis-aligned bounds.
    pub fn bounds(&self) -> (Pos, Pos) {
        match &self.kind {
            ShapeKind::Line { a, b, .. } | ShapeKind::Rect { a, b } | ShapeKind::Blur { a, b } => {
                normalize(*a, *b)
            }
            ShapeKind::Note { pos: p, text } => {
                let px = note_px(self.size);
                let w = text.chars().count().max(1) as f32 * px * 0.55;
                (*p, pos(p.x + w, p.y + px * 1.2))
            }
        }
    }

    fn has_extent(&self) -> bool {
        match &self.kind {
            ShapeKind::Note { text, .. } => !text.is_empty(),
            ShapeKind::Line { a, b, .. } => (a.x - b.x).abs() + (a.y - b.y).abs() >= 1.0,
            _ => {
                let (lo, hi) = self.bounds();
                hi.x - lo.x >= 1.0 && hi.y - lo.y >= 1.0
            }
        }
    }

    pub fn hit(&self, p: Pos) -> bool {
        let (lo, hi) = self.bounds();
        match &self.kind {
            ShapeKind::Line { a, b, .. } => dist_to_segment(p, *a, *b) <= self.size / 2.0 + TOL,
            ShapeKind::Rect { .. } => {
                let t = self.size / 2.0 + TOL;
                let outer = p.x >= lo.x - t && p.x <= hi.x + t && p.y >= lo.y - t && p.y <= hi.y + t;
                let inner = p.x > lo.x + t && p.x < hi.x - t && p.y > lo.y + t && p.y < hi.y - t;
                outer && !inner
            }
            ShapeKind::Blur { .. } | ShapeKind::Note { .. } => {
                p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y
            }
        }
    }

    /// Handle positions for this shape.
    pub fn handles(&self) -> Vec<(Handle, Pos)> {
        match &self.kind {
            ShapeKind::Line { a, b, .. } => vec![(Handle::Start, *a), (Handle::End, *b)],
            ShapeKind::Note { .. } => {
                let (_, hi) = self.bounds();
                vec![(Handle::BR, hi)]
            }
            _ => {
                let (lo, hi) = self.bounds();
                vec![
                    (Handle::TL, lo),
                    (Handle::TR, pos(hi.x, lo.y)),
                    (Handle::BL, pos(lo.x, hi.y)),
                    (Handle::BR, hi),
                ]
            }
        }
    }

    pub fn handle_at(&self, p: Pos) -> Option<Handle> {
        self.handles().into_iter().find_map(|(h, hp)| {
            ((hp.x - p.x).powi(2) + (hp.y - p.y).powi(2) <= HANDLE_R * HANDLE_R).then_some(h)
        })
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        let mv = |p: &mut Pos| {
            p.x += dx;
            p.y += dy;
        };
        match &mut self.kind {
            ShapeKind::Line { a, b, .. } | ShapeKind::Rect { a, b } | ShapeKind::Blur { a, b } => {
                mv(a);
                mv(b);
            }
            ShapeKind::Note { pos: p, .. } => mv(p),
        }
    }

    /// For rect-like shapes: the corner opposite `h`, which stays fixed while `h` is dragged.
    pub fn corner_anchor(&self, h: Handle) -> Option<Pos> {
        if !matches!(self.kind, ShapeKind::Rect { .. } | ShapeKind::Blur { .. }) {
            return None;
        }
        let (lo, hi) = self.bounds();
        match h {
            Handle::TL => Some(hi),
            Handle::TR => Some(pos(lo.x, hi.y)),
            Handle::BL => Some(pos(hi.x, lo.y)),
            Handle::BR => Some(lo),
            _ => None,
        }
    }

    /// Rect-like shapes: span `anchor` to `to`, so dragging past the anchor flips cleanly.
    pub fn resize_anchored(&mut self, anchor: Pos, to: Pos) {
        if let ShapeKind::Rect { a, b } | ShapeKind::Blur { a, b } = &mut self.kind {
            *a = anchor;
            *b = to;
        }
    }

    /// Drag `h` to `to`. Rect-like shapes should use `resize_anchored` during a live drag.
    pub fn resize(&mut self, h: Handle, to: Pos) {
        let (lo, hi) = self.bounds();
        match (&mut self.kind, h) {
            (ShapeKind::Line { a, .. }, Handle::Start) => *a = to,
            (ShapeKind::Line { b, .. }, Handle::End) => *b = to,
            (ShapeKind::Note { pos: p, .. }, Handle::BR) => {
                // Resizing a note scales its font so the bottom edge follows the pointer.
                let height = (to.y - p.y).max(5.0);
                self.size = (height / 1.2) / NOTE_SCALE;
            }
            (ShapeKind::Rect { a, b } | ShapeKind::Blur { a, b }, h) => {
                let (mut l, mut r) = (lo, hi);
                match h {
                    Handle::TL => l = to,
                    Handle::TR => (r.x, l.y) = (to.x, to.y),
                    Handle::BL => (l.x, r.y) = (to.x, to.y),
                    Handle::BR => r = to,
                    _ => {}
                }
                let (n_lo, n_hi) = normalize(l, r);
                *a = n_lo;
                *b = n_hi;
            }
            _ => {}
        }
    }
}

fn dist_to_segment(p: Pos, a: Pos, b: Pos) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) };
    let (cx, cy) = (a.x + t * dx, a.y + t * dy);
    ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
}

#[derive(Default, Clone)]
pub struct Doc {
    pub shapes: Vec<Shape>,
    undo: Vec<Vec<Shape>>,
    redo: Vec<Vec<Shape>>,
    next_id: u64,
}

impl Doc {
    /// Snapshot current state for undo and clear redo. Call before a drag that mutates live.
    pub fn checkpoint(&mut self) {
        self.undo.push(self.shapes.clone());
        self.redo.clear();
    }

    /// Start a live edit (move/resize drag). Pair with `commit_edit`.
    pub fn begin_edit(&self) -> Vec<Shape> {
        self.shapes.clone()
    }

    /// End a live edit: one undo step if anything changed, nothing at all if not.
    pub fn commit_edit(&mut self, before: Vec<Shape>) {
        if before != self.shapes {
            self.undo.push(before);
            self.redo.clear();
        }
    }

    /// Add a shape. Returns None (and changes nothing) if it has no extent.
    pub fn add(&mut self, kind: ShapeKind, color: [u8; 4], size: f32) -> Option<u64> {
        self.next_id += 1;
        let shape = Shape { id: self.next_id, kind, color, size };
        if !shape.has_extent() {
            return None;
        }
        self.checkpoint();
        self.shapes.push(shape);
        Some(self.next_id)
    }

    pub fn remove(&mut self, id: u64) {
        if self.shapes.iter().any(|s| s.id == id) {
            self.checkpoint();
            self.shapes.retain(|s| s.id != id);
        }
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Shape> {
        self.shapes.iter_mut().find(|s| s.id == id)
    }

    /// Topmost shape under `p`.
    pub fn hit(&self, p: Pos) -> Option<u64> {
        self.shapes.iter().rev().find(|s| s.hit(p)).map(|s| s.id)
    }

    /// Drop shapes that ended up with no extent after a live edit (e.g. resized to a point).
    pub fn prune_empty(&mut self) {
        self.shapes.retain(|s| s.has_extent());
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(&mut self.shapes, prev));
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(&mut self.shapes, next));
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];

    fn rect(doc: &mut Doc, a: (f32, f32), b: (f32, f32)) -> u64 {
        doc.add(ShapeKind::Rect { a: pos(a.0, a.1), b: pos(b.0, b.1) }, RED, 3.0).unwrap()
    }

    #[test]
    fn undo_redo_round_trip() {
        let mut d = Doc::default();
        rect(&mut d, (0.0, 0.0), (10.0, 10.0));
        rect(&mut d, (20.0, 20.0), (30.0, 30.0));
        assert_eq!(d.shapes.len(), 2);
        assert!(d.undo());
        assert_eq!(d.shapes.len(), 1);
        assert!(d.undo());
        assert!(!d.undo());
        assert!(d.redo());
        assert!(d.redo());
        assert_eq!(d.shapes.len(), 2);
        assert!(!d.redo());
    }

    #[test]
    fn new_action_clears_redo() {
        let mut d = Doc::default();
        rect(&mut d, (0.0, 0.0), (10.0, 10.0));
        d.undo();
        rect(&mut d, (5.0, 5.0), (15.0, 15.0));
        assert!(!d.redo());
    }

    #[test]
    fn hit_prefers_topmost() {
        let mut d = Doc::default();
        let _bottom = d.add(ShapeKind::Blur { a: pos(0.0, 0.0), b: pos(100.0, 100.0) }, RED, 3.0).unwrap();
        let top = d.add(ShapeKind::Blur { a: pos(50.0, 50.0), b: pos(150.0, 150.0) }, RED, 3.0).unwrap();
        assert_eq!(d.hit(pos(75.0, 75.0)), Some(top));
        assert_eq!(d.hit(pos(500.0, 500.0)), None);
    }

    #[test]
    fn rect_hits_outline_not_interior() {
        let mut d = Doc::default();
        let id = rect(&mut d, (0.0, 0.0), (100.0, 100.0));
        assert_eq!(d.hit(pos(0.0, 50.0)), Some(id));
        assert_eq!(d.hit(pos(50.0, 50.0)), None);
    }

    #[test]
    fn line_endpoint_handle_and_resize() {
        let mut d = Doc::default();
        let id = d.add(ShapeKind::Line { a: pos(0.0, 0.0), b: pos(50.0, 0.0), arrow: false }, RED, 3.0).unwrap();
        let s = d.get_mut(id).unwrap();
        assert_eq!(s.handle_at(pos(51.0, 1.0)), Some(Handle::End));
        s.resize(Handle::End, pos(80.0, 20.0));
        assert_eq!(s.kind, ShapeKind::Line { a: pos(0.0, 0.0), b: pos(80.0, 20.0), arrow: false });
    }

    #[test]
    fn rect_corner_resize_and_flip() {
        let mut d = Doc::default();
        let id = rect(&mut d, (10.0, 10.0), (50.0, 50.0));
        let s = d.get_mut(id).unwrap();
        s.resize(Handle::BR, pos(80.0, 90.0));
        assert_eq!(s.bounds(), (pos(10.0, 10.0), pos(80.0, 90.0)));
        // drag past the opposite corner: stays normalised
        s.resize(Handle::BR, pos(0.0, 0.0));
        assert_eq!(s.bounds(), (pos(0.0, 0.0), pos(10.0, 10.0)));
    }

    #[test]
    fn move_translates() {
        let mut d = Doc::default();
        let id = rect(&mut d, (10.0, 10.0), (20.0, 20.0));
        d.get_mut(id).unwrap().translate(5.0, -5.0);
        assert_eq!(d.shapes[0].bounds(), (pos(15.0, 5.0), pos(25.0, 15.0)));
    }

    #[test]
    fn inverted_drag_normalises() {
        let mut d = Doc::default();
        let id = rect(&mut d, (50.0, 50.0), (10.0, 10.0));
        assert_eq!(d.get_mut(id).unwrap().bounds(), (pos(10.0, 10.0), pos(50.0, 50.0)));
    }

    #[test]
    fn zero_size_rejected_without_history() {
        let mut d = Doc::default();
        assert!(d.add(ShapeKind::Rect { a: pos(5.0, 5.0), b: pos(5.0, 20.0) }, RED, 3.0).is_none());
        assert!(d.add(ShapeKind::Line { a: pos(5.0, 5.0), b: pos(5.0, 5.0), arrow: true }, RED, 3.0).is_none());
        assert!(d.add(ShapeKind::Note { pos: pos(0.0, 0.0), text: String::new() }, RED, 3.0).is_none());
        assert!(d.shapes.is_empty());
        assert!(!d.undo());
    }

    #[test]
    fn live_edit_is_undoable_via_checkpoint() {
        let mut d = Doc::default();
        let id = rect(&mut d, (0.0, 0.0), (10.0, 10.0));
        d.checkpoint();
        d.get_mut(id).unwrap().translate(100.0, 0.0);
        d.undo();
        assert_eq!(d.shapes[0].bounds().0, pos(0.0, 0.0));
    }

    #[test]
    fn remove_then_undo_restores() {
        let mut d = Doc::default();
        let id = rect(&mut d, (0.0, 0.0), (10.0, 10.0));
        d.remove(id);
        assert!(d.shapes.is_empty());
        d.undo();
        assert_eq!(d.shapes.len(), 1);
    }

    #[test]
    fn noop_edit_keeps_redo_and_adds_no_undo() {
        let mut d = Doc::default();
        rect(&mut d, (0.0, 0.0), (10.0, 10.0));
        rect(&mut d, (20.0, 20.0), (30.0, 30.0));
        d.undo();
        let before = d.begin_edit();
        d.commit_edit(before); // clicked a shape, moved nothing
        assert!(d.redo(), "redo must survive a no-op edit");
        assert_eq!(d.shapes.len(), 2);
    }

    #[test]
    fn real_edit_is_one_undo_step() {
        let mut d = Doc::default();
        let id = rect(&mut d, (0.0, 0.0), (10.0, 10.0));
        let before = d.begin_edit();
        for _ in 0..5 {
            d.get_mut(id).unwrap().translate(10.0, 0.0);
        }
        d.commit_edit(before);
        assert!(d.undo());
        assert_eq!(d.shapes[0].bounds().0, pos(0.0, 0.0));
    }

    #[test]
    fn resize_through_opposite_corner_keeps_anchor() {
        let mut d = Doc::default();
        let id = rect(&mut d, (10.0, 10.0), (50.0, 50.0));
        let s = d.get_mut(id).unwrap();
        let anchor = s.corner_anchor(Handle::BR).unwrap();
        assert_eq!(anchor, pos(10.0, 10.0));
        s.resize_anchored(anchor, pos(0.0, 0.0));
        assert_eq!(s.bounds(), (pos(0.0, 0.0), pos(10.0, 10.0)));
        s.resize_anchored(anchor, pos(-5.0, -5.0));
        assert_eq!(s.bounds(), (pos(-5.0, -5.0), pos(10.0, 10.0)));
    }

    #[test]
    fn note_resize_scales_font() {
        let mut d = Doc::default();
        let id = d.add(ShapeKind::Note { pos: pos(0.0, 0.0), text: "hi".into() }, RED, 3.0).unwrap();
        let s = d.get_mut(id).unwrap();
        s.resize(Handle::BR, pos(40.0, 57.6)); // height 57.6 -> size 6
        assert!((s.size - 6.0).abs() < 1e-3);
    }
}
