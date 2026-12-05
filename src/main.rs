//! Transfer: a Dropshelf-style file shelf for macOS. A 116-point square floats at a screen edge;
//! drop files, text, links or images on it to hold them, and drag from it to take them all.
//! An accessory app: no Dock icon and no main window, just the shelf and a menu-bar item.
//!
//! `Transfer --snapshot <dir>` renders the shelf's states to PNGs; `Transfer --selftest` checks
//! intake, removing, dragging out and persistence headlessly (with `TRANSFER_HOME` set).

#![deny(unsafe_code)]

mod controller;
mod drags;
mod intake;
mod model;
mod placement;
mod selftest;
mod settings;
mod shelf;
mod snapshot;
mod store;
mod thumbs;
mod tray;

use rune::{App, AppSpec, MacWindowOptions, WindowOptions};

use controller::Shelf;
use placement::SIDE;

/// AppKit's `NSWindow.CollectionBehavior`: on every Space, beside full-screen apps, out of
/// Cmd-` and Mission Control.
const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
const STATIONARY: usize = 1 << 4;
const IGNORES_CYCLE: usize = 1 << 6;
const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
/// `NSWindow.Level.statusBar`.
const STATUS_LEVEL: isize = 25;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--snapshot") {
        std::process::exit(snapshot::run(args.get(i + 1).map(String::as_str)));
    }
    if args.iter().any(|a| a == "--selftest") {
        std::process::exit(selftest::run());
    }

    let side = SIDE as f32;
    let spec = AppSpec::<Shelf> {
        min_size: Some((side, side)),
        setup: Some(|s, waker| s.thumbs.attach(waker)),
        scenes: snapshot::SCENES,
        fonts: studio_ui::text::FONTS,
        families: studio_ui::text::FAMILIES,
        ..AppSpec::new("Transfer", (side, side), || unreachable!("App::init makes the shelf"), shelf::view)
    };
    // The shelf is a borderless, non-activating panel: it takes drops and drags without taking
    // focus from the app being dragged from. Hidden until it holds something or is called up.
    let window = WindowOptions { transparent: true, borderless: true, visible: false, resizable: false, min_size: Some((0.0, 0.0)), ..Default::default() }.macos(
        MacWindowOptions::default()
            .nonactivating_panel(true)
            .level(STATUS_LEVEL)
            .collection_behavior(CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY)
            .corner_radius(studio_ui::radius::XL)
            .shadow(true),
    );
    let app = App::new(spec).accessory().keep_running().configured_options(window).on_system_drag(|s, event, _| {
        drags::deliver(
            s,
            match event {
                // A drag out of the shelf itself doesn't bring the shelf out.
                rune::SystemDragEvent::Started { from_app: true } => return false,
                rune::SystemDragEvent::Started { .. } => drags::SystemDrag::Started,
                rune::SystemDragEvent::Moved(p) => drags::SystemDrag::Moved(p.at.0, p.at.1),
                rune::SystemDragEvent::Ended => drags::SystemDrag::Ended,
                _ => return false,
            },
        );
        true
    });
    let handle = app.handle();
    let launch = handle.clone();
    let ready = handle.clone();
    let app = app
        .init(move || Shelf::launch(Some(launch)))
        // Displays are known once the (hidden) window exists: place the shelf then.
        .on_ready(move |window| {
            controller::set_window(window);
            ready.update(|s, _| {
                s.refresh();
                s.read_launch_at_login();
            })
        })
        .on_quit(|s, _| if s.store.persist { s.store.save() });
    if !rune::is_headless() {
        tray::install(handle.clone());
    }
    app.run();
}
