//! The menu-bar item: the download glyph with the shelf's count beside it, and the shelf's menu
//! on a click (`StatusItemController` in the Swift app).
//!
//! **Seam (drops on the menu-bar item):** the Swift app's item also took drops, shelving them
//! and bringing the shelf out. Rune's `Tray` doesn't take drops yet; when it does, route them
//! to [`Shelf::drop_files`] / [`Shelf::drop_text`] and then [`Shelf::reveal`], in [`install`]'s
//! event handler below.

use std::cell::RefCell;

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::controller::{Entry, Shelf};

thread_local! {
    /// The item, on the main thread that made it. `None` in headless runs.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Puts the item in the menu bar. Call on the main thread, before the app runs.
pub fn install(app: AppHandle<Shelf>) {
    let spec = TraySpec::new("com.eshaan.transfer", "Transfer", icon()).tooltip("Transfer").menu_on_primary_click(true).accept_file_drops(true).menu(items(&[
        Entry::Item { id: "show", label: "Show Shelf", enabled: true, checked: false },
        Entry::Separator,
        Entry::Item { id: "quit", label: "Quit Transfer", enabled: true, checked: false },
    ]));
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Menu(id) => app.update(move |s, tx| s.pick(&id, tx)),
        TrayEvent::Activate { .. } => app.update(|s, _| s.reveal()),
        TrayEvent::DropFiles(paths) => app.update(move |s, _| {
            s.drop_files(&paths);
            s.reveal();
        }),
        _ => {}
    });
    match tray {
        Ok(tray) => {
            tray.set_accessibility_label("Transfer");
            TRAY.with(|t| *t.borrow_mut() = Some(tray));
        }
        Err(e) => eprintln!("Transfer: no menu-bar item: {e}"),
    }
}

/// Brings the count and the menu up to date.
pub fn sync(s: &Shelf) {
    TRAY.with(|t| {
        if let Some(tray) = t.borrow().as_ref() {
            let n = s.store.item_count();
            tray.set_title(if n > 0 { n.to_string() } else { String::new() });
            tray.set_menu(items(&s.menu(true)));
        }
    });
}

fn items(entries: &[Entry]) -> Vec<TrayItem> {
    entries
        .iter()
        .map(|e| match *e {
            Entry::Item { id, label, enabled, checked: true } => TrayItem::check(id, label, true).enabled(enabled),
            Entry::Item { id, label, enabled, .. } if id == "login" => TrayItem::check(id, label, false).enabled(enabled),
            Entry::Item { id, label, enabled, .. } => TrayItem::action(id, label).enabled(enabled),
            Entry::Separator => TrayItem::Separator,
        })
        .collect()
}

/// studio-ui's download icon as a template image, which macOS tints for the menu bar.
fn icon() -> TrayIcon {
    const PT: f32 = 16.0;
    let px = (PT * 2.0) as u32;
    match rune::image::svg_rgba(studio_ui::icons::DOWNLOAD.body.as_bytes(), px) {
        Ok((w, h, rgba)) => TrayIcon::rgba(w, h, rgba).template(true).point_size(PT, PT),
        Err(e) => {
            eprintln!("Transfer: menu-bar icon: {e:?}");
            TrayIcon::rgba(1, 1, vec![0, 0, 0, 0]).template(true)
        }
    }
}
