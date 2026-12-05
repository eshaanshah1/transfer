//! Drags anywhere on screen: what brings the shelf out at a screen edge (`DragWatcher` in the
//! Swift app, which watched global mouse-downs and the drag pasteboard's change count).
//!
//! Rune watches them (`App::on_system_drag` in `main.rs`) and hands each to [`deliver`].

use crate::controller::Shelf;

/// A drag somewhere on screen, in global points (top-left origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SystemDrag {
    Started,
    Moved(f64, f64),
    Ended,
}

pub fn deliver(s: &mut Shelf, event: SystemDrag) {
    match event {
        SystemDrag::Started => s.drag_started(),
        SystemDrag::Moved(x, y) => s.drag_moved((x, y)),
        SystemDrag::Ended => s.drag_ended(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Paths;
    use crate::settings::Settings;
    use crate::store::Store;

    #[test]
    fn a_drag_brings_the_shelf_out_and_its_end_tucks_it_away() {
        let home = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".selftest").join(crate::model::new_id());
        let paths = Paths::at(&home);
        let mut s = Shelf::with(Store::new(paths.clone()), Settings::open(&paths));
        deliver(&mut s, SystemDrag::Started);
        assert!(s.drag_active);
        // Off the UI thread Rune knows no displays, so no edge is touched.
        deliver(&mut s, SystemDrag::Moved(0.0, 300.0));
        assert!(!s.peeking);
        s.peeking = true;
        deliver(&mut s, SystemDrag::Ended);
        assert!(!s.drag_active && !s.peeking, "an empty shelf goes once the drag ends");
        let _ = std::fs::remove_dir_all(&home);
    }
}
