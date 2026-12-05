//! The app's state and what it does: when the shelf shows and where, drops, drags out, and the
//! menu the shelf and the menu-bar item share (`SquareController` in the Swift app).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{AppHandle, DisplayTarget, DragItem, DragOperation, DragOutcome, OverlayPlacement, PointerPress, PopupItem, PopupMenu, Tx, WindowHandle};

use crate::intake::{self, Arrival};
use crate::model::{Paths, ScreenEdge, ShelfItem};
use crate::placement::{self, EdgeTrigger, Rect, SIDE, Screen};
use crate::settings::{self, Settings};
use crate::store::Store;
use crate::thumbs::Thumbs;
use crate::tray;

thread_local! {
    /// The shelf's window, once it exists (set from `App::on_ready`, on the UI thread).
    static WINDOW: std::cell::RefCell<Option<WindowHandle>> = const { std::cell::RefCell::new(None) };
}

/// The displays, to dock on. `rune::displays()` comes back empty in this app (its only window is
/// a hidden panel), so this falls back to the display the shelf's window is on.
fn screens() -> Vec<Screen> {
    let screens = placement::screens();
    if !screens.is_empty() {
        return screens;
    }
    WINDOW.with(|w| w.borrow().as_ref().and_then(WindowHandle::display).map(|d| Screen::from_display(&d)).into_iter().collect())
}

/// Remembers the shelf's window, to move it.
pub fn set_window(window: &WindowHandle) {
    WINDOW.with(|w| *w.borrow_mut() = Some(window.clone()));
}

pub struct Shelf {
    pub store: Store,
    pub settings: Settings,
    pub thumbs: Thumbs,
    app: Option<AppHandle<Shelf>>,
    /// A drag is in progress somewhere on screen (from the drag watcher, `drags.rs`).
    pub drag_active: bool,
    /// A drag is over the shelf.
    pub targeted: bool,
    /// Shown for now even though it may be empty: brought out by a drag or the menu-bar item.
    pub peeking: bool,
    /// The shelf's frame while it shows.
    pub shown: Option<Rect>,
    pub launch_at_login: bool,
    /// Items in a drag that started on the shelf.
    dragging_out: Vec<String>,
    #[cfg_attr(not(test), allow(dead_code, reason = "waits on drags.rs"))]
    trigger: EdgeTrigger,
    #[cfg_attr(not(test), allow(dead_code, reason = "waits on drags.rs"))]
    started: Instant,
    /// Drawn on a desk with the window's corners and shadow, for `--snapshot`.
    pub desk: bool,
}

/// One line of the shelf's menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item { id: &'static str, label: &'static str, enabled: bool, checked: bool },
    Separator,
}

impl Shelf {
    /// The shelf as the app opens it.
    pub fn launch(app: Option<AppHandle<Shelf>>) -> Shelf {
        let paths = Paths::from_env();
        let mut s = Shelf::with(intake::open_store(paths.clone()), Settings::open(&paths));
        s.app = app;
        if rune::is_headless() {
            // A render of the real shelf must not rewrite it.
            s.store.persist = false;
        }
        s
    }

    pub fn with(store: Store, settings: Settings) -> Shelf {
        Shelf {
            store,
            settings,
            thumbs: Thumbs::default(),
            app: None,
            drag_active: false,
            targeted: false,
            peeking: false,
            shown: None,
            launch_at_login: false,
            dragging_out: Vec::new(),
            trigger: EdgeTrigger::default(),
            started: Instant::now(),
            desk: false,
        }
    }

    /// After anything on the shelf changed: the menu-bar count and menu, and whether it shows.
    pub fn refresh(&mut self) {
        self.thumbs.retain(&self.store);
        tray::sync(self);
        if self.peeking {
            return;
        }
        if self.store.is_empty() { self.hide() } else { self.show_docked() }
    }

    // Placement

    fn dock_screen(&self, screens: &[Screen]) -> Option<usize> {
        let want = self.settings.dock_display();
        screens.iter().position(|s| want.is_some() && s.id == want).or_else(|| screens.iter().position(|s| s.primary)).or((!screens.is_empty()).then_some(0))
    }

    fn show_docked(&mut self) {
        let screens = screens();
        let edge = self.settings.dock_edge();
        match self.dock_screen(&screens) {
            Some(i) => {
                let along = self.settings.dock_along().unwrap_or_else(|| placement::middle(edge, screens[i].visible));
                let frame = placement::frame(edge, screens[i].visible, along);
                self.show_at(frame);
            }
            // No display known yet (before the window first opens): the right edge of the main one.
            None => {
                if let Some(app) = &self.app {
                    let edge = match edge {
                        ScreenEdge::Left => rune::ScreenEdge::Left,
                        ScreenEdge::Right => rune::ScreenEdge::Right,
                        ScreenEdge::Top => rune::ScreenEdge::Top,
                        ScreenEdge::Bottom => rune::ScreenEdge::Bottom,
                    };
                    app.place(DisplayTarget::Primary, OverlayPlacement::Edge { edge, margin: 10.0, align: rune::Align::Center, inset: 0.0 });
                    app.show();
                }
                self.shown = Some(Rect::new(0.0, 0.0, SIDE, SIDE));
            }
        }
    }

    fn show_at(&mut self, frame: Rect) {
        if self.shown == Some(frame) {
            return;
        }
        let placed = WINDOW.with(|w| {
            w.borrow().as_ref().map(|w| {
                // A position set while the panel is hidden doesn't hold once it shows (Rune's panel
                // bridge places it afresh), so set it again after showing.
                w.set_logical_position((frame.x, frame.y));
                w.show();
                w.set_logical_position((frame.x, frame.y));
            })
        });
        if placed.is_none()
            && let Some(app) = &self.app
        {
            app.show();
        }
        self.shown = Some(frame);
    }

    fn hide(&mut self) {
        if self.shown.take().is_some()
            && let Some(app) = &self.app
        {
            app.hide();
        }
    }

    /// Show the shelf where it last sat, even if empty.
    pub fn reveal(&mut self) {
        self.peeking = true;
        self.show_docked();
        tray::sync(self);
    }

}

/// Drags elsewhere on screen, as the drag watcher reports them (`drags.rs`).
#[cfg_attr(not(test), allow(dead_code, reason = "waits on Rune's global drag watching"))]
impl Shelf {
    pub fn drag_started(&mut self) {
        self.drag_active = true;
        self.trigger.reset();
    }

    /// The drag is at `p`, in global points (top-left origin).
    pub fn drag_moved(&mut self, p: (f64, f64)) {
        let now = self.started.elapsed().as_secs_f64();
        let screens = screens();
        let Some(dock) = self.trigger.moved(p, now, &screens, self.settings.edges(), self.shown) else { return };
        let screen = &screens[dock.screen];
        self.settings.set_dock(dock.edge, screen.id, dock.along);
        self.peeking = true;
        self.show_at(placement::frame(dock.edge, screen.visible, dock.along));
    }

    pub fn drag_ended(&mut self) {
        self.drag_active = false;
        self.trigger.reset();
        if !self.peeking {
            return;
        }
        // Give a drop on the shelf a moment to land before it tucks away.
        match self.app.clone() {
            Some(app) => {
                let _ = rune::task::spawn_after("transfer-tuck", Duration::from_millis(350), move || {
                    app.update(|s, _| {
                        if !s.drag_active {
                            s.peeking = false;
                            s.refresh();
                        }
                    });
                });
            }
            None => {
                self.peeking = false;
                self.refresh();
            }
        }
    }

}

impl Shelf {
    // Drops onto the shelf

    pub fn drop_files(&mut self, files: &[PathBuf]) {
        self.targeted = false;
        if let Some((_, arrivals)) = intake::ingest_files(&mut self.store, files) {
            self.bring_in(arrivals);
        }
        self.dropped();
    }

    pub fn drop_text(&mut self, text: &str) {
        self.targeted = false;
        intake::ingest_text(&mut self.store, text);
        self.dropped();
    }

    /// A drop ends the drag that brought the shelf out.
    fn dropped(&mut self) {
        if !self.drag_active {
            self.peeking = false;
        }
        self.refresh();
    }

    /// Copies arriving files into staging off the UI thread; each lands back here when done.
    fn bring_in(&mut self, arrivals: Vec<Arrival>) {
        let Some(app) = self.app.clone() else {
            intake::bring_in_now(&mut self.store, &arrivals);
            return;
        };
        for a in arrivals {
            let app = app.clone();
            let _ = rune::task::spawn("transfer-arrival", move || {
                let result = intake::bring_in(&a);
                app.update(move |s, _| {
                    match result {
                        Ok(path) => s.store.arrived(&a.placeholder, &a.stack, &path),
                        Err(e) => s.store.arrival_failed(&a.placeholder, &a.stack, &e),
                    }
                    s.refresh();
                });
            });
        }
    }

    // Dragging out

    /// What a drag out of the shelf carries: every file that's there. Like a drag out of Finder,
    /// the target moves files on the same disk and copies them across disks (⌥ copies).
    ///
    /// Items still arriving go as file promises, written once they land.
    pub fn drag_item(&self) -> Option<DragItem> {
        let files: Vec<PathBuf> = self.takeable().map(Store::locate).collect();
        let pending: Vec<(String, String)> = self.store.items().filter(|i| i.is_pending()).map(|i| (i.id.clone(), i.name.clone())).collect();
        if files.is_empty() && pending.is_empty() {
            return None;
        }
        let mut item = files.into_iter().fold(DragItem::new(), DragItem::file);
        for (id, name) in pending {
            item = item.promise(rune::FilePromise::new(name, move |dest| {
                let from = crate::store::wait_for_arrival(&id).map_err(std::io::Error::other)?;
                std::fs::copy(from, dest).map(|_| ())
            }));
        }
        Some(item.allow_move().allow(DragOperation::Link))
    }

    fn takeable(&self) -> impl Iterator<Item = &ShelfItem> {
        self.store.items().filter(|i| i.is_ready())
    }

    pub fn drag_out_started(&mut self) {
        self.store.follow_moves();
        self.dragging_out = self.takeable().map(|i| i.id.clone()).collect();
    }

    pub fn drag_out_ended(&mut self, outcome: DragOutcome) {
        let accepted = matches!(outcome, DragOutcome::Copied | DragOutcome::Moved | DragOutcome::Linked);
        let ids = std::mem::take(&mut self.dragging_out);
        self.store.drag_ended(&ids, accepted);
        if accepted {
            self.peeking = false;
        }
        self.refresh();
    }

    // The menu

    /// The menu on the shelf and the menu-bar item. `tray` adds Show Shelf, the way to bring an
    /// empty shelf out until Rune can watch drags (`drags.rs`).
    pub fn menu(&self, tray: bool) -> Vec<Entry> {
        let mut m = Vec::new();
        if tray {
            m.push(Entry::Item { id: "show", label: "Show Shelf", enabled: self.shown.is_none(), checked: false });
            m.push(Entry::Separator);
        }
        m.push(Entry::Item { id: "clear", label: "Clear", enabled: !self.store.is_empty(), checked: false });
        m.push(Entry::Separator);
        m.push(Entry::Item { id: "login", label: "Launch at Login", enabled: true, checked: self.launch_at_login });
        m.push(Entry::Item { id: "quit", label: "Quit Transfer", enabled: true, checked: false });
        m
    }

    pub fn pick(&mut self, id: &str, tx: &mut Tx) {
        match id {
            "show" => self.reveal(),
            "clear" => {
                self.store.clear();
                self.peeking = false;
                self.refresh();
            }
            "login" => self.set_launch_at_login(!self.launch_at_login),
            "quit" => tx.quit(),
            _ => {}
        }
    }

    pub fn context_menu(&mut self, at: PointerPress, tx: &mut Tx) {
        let menu = self.menu(false).into_iter().fold(PopupMenu::new(), |m, e| match e {
            Entry::Item { id, label, enabled, checked } => m.item(PopupItem::new(id, label).enabled(enabled).checked(checked)),
            Entry::Separator => m.separator(),
        });
        tx.popup_menu(menu, at, |s: &mut Shelf, picked, tx| {
            if let Some(id) = picked {
                s.pick(id, tx);
            }
        });
    }

    /// Reads launch at login off the UI thread (it asks the system).
    pub fn read_launch_at_login(&self) {
        if let Some(app) = self.app.clone() {
            let _ = rune::task::spawn("transfer-login", move || {
                let on = settings::launch_at_login();
                app.update(move |s, _| {
                    s.launch_at_login = on;
                    tray::sync(s);
                });
            });
        }
    }

    fn set_launch_at_login(&mut self, on: bool) {
        self.launch_at_login = on;
        tray::sync(self);
        if let Some(app) = self.app.clone() {
            let _ = rune::task::spawn("transfer-login", move || {
                let now = settings::set_launch_at_login(on);
                app.update(move |s, _| {
                    s.launch_at_login = now;
                    tray::sync(s);
                });
            });
        }
    }
}
