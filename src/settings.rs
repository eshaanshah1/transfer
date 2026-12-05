//! Where the shelf sits, and launch at login. Kept in `settings.json` beside the shelf (so
//! `TRANSFER_HOME` keeps a test run's apart), where the Swift app used `UserDefaults`.

use rune::prefs::Prefs;

use crate::model::{Paths, ScreenEdge};

pub struct Settings {
    prefs: Prefs,
}

impl Settings {
    pub fn open(paths: &Paths) -> Settings {
        Settings { prefs: Prefs::at(paths.settings_file()) }
    }

    /// Screen edges that bring up the shelf while dragging.
    #[cfg_attr(not(test), allow(dead_code, reason = "used by the edge trigger, which waits on drags.rs"))]
    pub fn edges(&self) -> &'static [ScreenEdge] {
        &[ScreenEdge::Left, ScreenEdge::Right]
    }

    pub fn dock_edge(&self) -> ScreenEdge {
        self.prefs.get("dockEdge").unwrap_or(ScreenEdge::Right)
    }

    /// Where along its edge the shelf's centre sits, in global points (top-left origin).
    pub fn dock_along(&self) -> Option<f64> {
        self.prefs.get("dockAlong")
    }

    /// The display it docks on (`CGDirectDisplayID`).
    pub fn dock_display(&self) -> Option<u32> {
        self.prefs.get("dockDisplay")
    }

    #[cfg_attr(not(test), allow(dead_code, reason = "used by the edge trigger, which waits on drags.rs"))]
    pub fn set_dock(&mut self, edge: ScreenEdge, display: Option<u32>, along: f64) {
        let _ = self.prefs.set("dockEdge", &edge);
        let _ = match display {
            Some(d) => self.prefs.set("dockDisplay", &d),
            None => self.prefs.remove("dockDisplay"),
        };
        let _ = self.prefs.set("dockAlong", &along);
    }
}

/// Whether Transfer opens at login. Only a bundled `.app` can register (`scripts/bundle.sh`);
/// a bare binary reads as off. Blocking: call it off the UI thread.
pub fn launch_at_login() -> bool {
    rune::login_item_status().is_enabled()
}

/// Turns launch at login on or off; returns whether it's on now. Blocking, like
/// [`launch_at_login`].
pub fn set_launch_at_login(on: bool) -> bool {
    match rune::set_login_item(on) {
        Ok(status) => status.is_enabled(),
        Err(e) => {
            eprintln!("Transfer: launch at login: {e}");
            launch_at_login()
        }
    }
}
