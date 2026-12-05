//! Where the shelf goes: docked at a screen edge, inside the area the menu bar and Dock leave,
//! and which edge a drag is touching. All in global points with a top-left origin, the space
//! `WindowHandle::set_logical_position` and Rune's display-local placement use.

// The edge trigger is built and tested, and waits on Rune's global drag watching (drags.rs).
#![cfg_attr(not(test), allow(dead_code))]

use crate::model::ScreenEdge;

/// The shelf's side, in points.
pub const SIDE: f64 = 116.0;
/// How far the shelf sits in from the edge of the usable area.
const INSET: f64 = 10.0;
/// How close to a display's edge the pointer must be to touch it.
const TOUCH: f64 = 3.0;
/// How long a drag rests on an edge before the shelf comes out, so passing drags don't pull it.
pub const DWELL: f64 = 0.15;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn max_x(&self) -> f64 {
        self.x + self.w
    }
    pub fn max_y(&self) -> f64 {
        self.y + self.h
    }
    pub fn mid_x(&self) -> f64 {
        self.x + self.w / 2.0
    }
    pub fn mid_y(&self) -> f64 {
        self.y + self.h / 2.0
    }
    pub fn inset(&self, d: f64) -> Rect {
        Rect::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn contains(&self, (px, py): (f64, f64)) -> bool {
        px >= self.x && px <= self.max_x() && py >= self.y && py <= self.max_y()
    }
}

/// A display: its whole frame and the part the menu bar and Dock leave.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// `CGDirectDisplayID`; none for a headless run's virtual display.
    pub id: Option<u32>,
    pub frame: Rect,
    pub visible: Rect,
    pub primary: bool,
}

impl Screen {
    pub fn from_display(d: &rune::Display) -> Screen {
        let scale = if d.scale.is_finite() && d.scale > 0.0 { d.scale } else { 1.0 };
        let id = match d.native_id() {
            Some(rune::NativeDisplayId::MacOS(id)) => Some(id),
            _ => None,
        };
        // macOS: CGDisplayBounds, already points. Elsewhere desktop pixels.
        let frame = if id.is_some() {
            let [x, y, w, h] = d.native_bounds();
            Rect::new(x, y, w, h)
        } else {
            Rect::new(f64::from(d.position.0) / scale, f64::from(d.position.1) / scale, f64::from(d.size.0) / scale, f64::from(d.size.1) / scale)
        };
        // The work area is the visible frame scaled by this display's backing scale.
        let ((x, y), (w, h)) = d.work_area();
        let visible = Rect::new(f64::from(x) / scale, f64::from(y) / scale, f64::from(w) / scale, f64::from(h) / scale);
        Screen { id, frame, visible, primary: d.primary }
    }
}

pub fn screens() -> Vec<Screen> {
    rune::displays().iter().map(Screen::from_display).collect()
}

/// The shelf's frame docked at `edge` of `visible`, centred on `along` where it fits.
pub fn frame(edge: ScreenEdge, visible: Rect, along: f64) -> Rect {
    let clamp = |v: f64, lo: f64, hi: f64| v.min(hi).max(lo);
    let y = clamp(along - SIDE / 2.0, visible.y + INSET, visible.max_y() - SIDE - INSET);
    let x = clamp(along - SIDE / 2.0, visible.x + INSET, visible.max_x() - SIDE - INSET);
    let (fx, fy) = match edge {
        ScreenEdge::Right => (visible.max_x() - SIDE - INSET, y),
        ScreenEdge::Left => (visible.x + INSET, y),
        ScreenEdge::Top => (x, visible.y + INSET),
        ScreenEdge::Bottom => (x, visible.max_y() - SIDE - INSET),
    };
    Rect::new(fx, fy, SIDE, SIDE)
}

/// Where along `edge` the middle of `visible` is: the shelf's place before it was ever moved.
pub fn middle(edge: ScreenEdge, visible: Rect) -> f64 {
    if edge.is_vertical() { visible.mid_y() } else { visible.mid_x() }
}

/// The screen and edge the pointer at `p` is touching, unless another display continues past it.
pub fn edge_at(p: (f64, f64), screens: &[Screen], enabled: &[ScreenEdge]) -> Option<(usize, ScreenEdge)> {
    let (i, screen) = screens.iter().enumerate().find(|(_, s)| s.frame.inset(-1.0).contains(p))?;
    let f = screen.frame;
    let hit = if p.0 <= f.x + TOUCH {
        ScreenEdge::Left
    } else if p.0 >= f.max_x() - TOUCH {
        ScreenEdge::Right
    } else if p.1 <= f.y + TOUCH {
        ScreenEdge::Top
    } else if p.1 >= f.max_y() - TOUCH {
        ScreenEdge::Bottom
    } else {
        return None;
    };
    if !enabled.contains(&hit) {
        return None;
    }
    let beyond = match hit {
        ScreenEdge::Left => (p.0 - 8.0, p.1),
        ScreenEdge::Right => (p.0 + 8.0, p.1),
        ScreenEdge::Top => (p.0, p.1 - 8.0),
        ScreenEdge::Bottom => (p.0, p.1 + 8.0),
    };
    if screens.iter().enumerate().any(|(j, s)| j != i && s.frame.contains(beyond)) {
        return None;
    }
    Some((i, hit))
}

/// Follows a drag across the screen and says when it has rested on an edge long enough to bring
/// the shelf out there (`SquareController.dragMoved` in the Swift app).
#[derive(Clone, Debug, Default)]
pub struct EdgeTrigger {
    hit: Option<ScreenEdge>,
    since: Option<f64>,
}

/// Bring the shelf out on this screen's edge, centred on `along`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dock {
    pub screen: usize,
    pub edge: ScreenEdge,
    pub along: f64,
}

impl EdgeTrigger {
    pub fn reset(&mut self) {
        *self = EdgeTrigger::default();
    }

    /// The drag is at `p` at time `now` (seconds). `shelf` is the shelf's frame while it shows: a
    /// drag over it is heading for it, not the edge.
    pub fn moved(&mut self, p: (f64, f64), now: f64, screens: &[Screen], enabled: &[ScreenEdge], shelf: Option<Rect>) -> Option<Dock> {
        if shelf.is_some_and(|f| f.inset(-6.0).contains(p)) {
            return None;
        }
        let Some((screen, edge)) = edge_at(p, screens, enabled) else {
            self.hit = None;
            return None;
        };
        if self.hit != Some(edge) {
            self.hit = Some(edge);
            self.since = Some(now);
            return None;
        }
        if self.since.is_none_or(|t| now - t < DWELL) {
            return None;
        }
        self.hit = None;
        Some(Dock { screen, edge, along: if edge.is_vertical() { p.1 } else { p.0 } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_screens() -> Vec<Screen> {
        vec![
            Screen { id: Some(1), frame: Rect::new(0.0, 0.0, 1440.0, 900.0), visible: Rect::new(0.0, 25.0, 1440.0, 800.0), primary: true },
            Screen { id: Some(2), frame: Rect::new(1440.0, 0.0, 1920.0, 1080.0), visible: Rect::new(1440.0, 25.0, 1920.0, 1055.0), primary: false },
        ]
    }

    #[test]
    fn docks_inside_the_usable_area() {
        let s = &two_screens()[0];
        assert_eq!(frame(ScreenEdge::Right, s.visible, 400.0), Rect::new(1440.0 - 116.0 - 10.0, 342.0, SIDE, SIDE));
        assert_eq!(frame(ScreenEdge::Left, s.visible, 0.0).y, 35.0, "kept under the menu bar");
        assert_eq!(frame(ScreenEdge::Left, s.visible, 5000.0).y, 825.0 - 116.0 - 10.0, "kept above the Dock");
        assert_eq!(middle(ScreenEdge::Right, s.visible), 425.0);
    }

    #[test]
    fn an_edge_another_display_continues_is_no_edge() {
        let screens = two_screens();
        let enabled = [ScreenEdge::Left, ScreenEdge::Right];
        assert_eq!(edge_at((0.5, 300.0), &screens, &enabled), Some((0, ScreenEdge::Left)));
        assert_eq!(edge_at((1439.5, 300.0), &screens, &enabled), None, "the second display continues past it");
        assert_eq!(edge_at((3359.0, 300.0), &screens, &enabled), Some((1, ScreenEdge::Right)));
        assert_eq!(edge_at((700.0, 1.0), &screens, &enabled), None, "top isn't enabled");
        assert_eq!(edge_at((700.0, 400.0), &screens, &enabled), None);
    }

    #[test]
    fn a_drag_has_to_rest_on_the_edge() {
        let screens = two_screens();
        let enabled = [ScreenEdge::Left, ScreenEdge::Right];
        let mut t = EdgeTrigger::default();
        assert_eq!(t.moved((0.0, 300.0), 0.0, &screens, &enabled, None), None);
        assert_eq!(t.moved((0.0, 310.0), 0.1, &screens, &enabled, None), None);
        let dock = t.moved((0.0, 320.0), 0.2, &screens, &enabled, None);
        assert_eq!(dock, Some(Dock { screen: 0, edge: ScreenEdge::Left, along: 320.0 }));
        // Leaving the edge starts the wait over.
        assert_eq!(t.moved((300.0, 320.0), 0.3, &screens, &enabled, None), None);
        assert_eq!(t.moved((0.0, 320.0), 0.31, &screens, &enabled, None), None);
        // A drag over the shelf itself is heading for it.
        let shelf = Some(Rect::new(0.0, 280.0, SIDE, SIDE));
        assert_eq!(t.moved((0.0, 300.0), 0.6, &screens, &enabled, shelf), None);
    }
}
