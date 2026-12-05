//! `Transfer --selftest`: exercises intake, references, removing, dragging out and persistence
//! headlessly. Set `TRANSFER_HOME` to a scratch folder so the real shelf isn't touched. The same
//! checks run under `cargo test`.

use std::path::{Path, PathBuf};

use crate::intake::{self, bring_in_now};
use crate::model::{Paths, ShelfItem, new_id, resolve, unique_path};
use crate::store::Store;

#[derive(Default)]
pub struct Report {
    pub passes: usize,
    pub failures: Vec<String>,
}

impl Report {
    fn check(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passes += 1;
            println!("  ok  {name}");
        } else {
            println!("FAIL  {name} {detail}");
            self.failures.push(name.to_owned());
        }
    }
}

pub fn run() -> i32 {
    if std::env::var_os("TRANSFER_HOME").is_none() {
        println!("Set TRANSFER_HOME to a scratch folder first");
        return 2;
    }
    let report = checks(&Paths::from_env());
    println!("\n{} passed, {} failed", report.passes, report.failures.len());
    i32::from(!report.failures.is_empty())
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

pub fn checks(paths: &Paths) -> Report {
    let mut r = Report::default();
    let work = paths.support.join("work");
    let _ = std::fs::remove_dir_all(&work);
    let _ = std::fs::create_dir_all(&work);
    let mut store = Store::new(paths.clone());

    println!("Intake");
    match intake::ingest_text(&mut store, "Meeting notes\nsecond line").map(|id| store.items_in_stack(&id)) {
        Some(items) if !items.is_empty() => {
            let item = &items[0];
            r.check("text becomes a .txt", item.name == "Meeting notes.txt" && read(&item.path) == "Meeting notes\nsecond line", &item.name);
            r.check("text is staged", item.staged && paths.is_staged(&item.path), item.path.display());
        }
        _ => r.check("text ingested", false, ""),
    }

    match intake::ingest_text(&mut store, "https://github.com/pilotmoon").map(|id| store.items_in_stack(&id)) {
        Some(items) if !items.is_empty() => {
            let item = &items[0];
            r.check("link becomes a .webloc", item.name.ends_with(".webloc") && read(&item.path).contains("<string>https://github.com/pilotmoon</string>"), &item.name);
        }
        _ => r.check("link ingested", false, ""),
    }

    // Image data and file promises reach the app as files Rune wrote into `rune-drops`.
    let drops = std::env::temp_dir().join("rune-drops").join(format!("selftest-{}", new_id()));
    let _ = std::fs::create_dir_all(&drops);
    let png = drops.join("Image.png");
    let bytes = b"\x89PNG\r\n\x1a\nselftest".to_vec();
    let _ = std::fs::write(&png, &bytes);
    match intake::ingest_files(&mut store, std::slice::from_ref(&png)) {
        Some((id, arrivals)) => {
            let arriving = store.items_in_stack(&id).iter().all(ShelfItem::is_pending);
            r.check("dropped image data arrives in the background", arriving && arrivals.len() == 1, "");
            bring_in_now(&mut store, &arrivals);
            let item = store.items_in_stack(&id).into_iter().next();
            let ok = item.as_ref().is_some_and(|i| i.is_ready() && i.staged && i.name == "Image.png" && std::fs::read(&i.path).ok() == Some(bytes.clone()));
            r.check("…and is moved into staging", ok && !exists(&png), format!("{item:?}"));
        }
        None => r.check("image ingested", false, ""),
    }
    let _ = std::fs::remove_dir_all(&drops);

    let real = work.join("Report.pdf");
    let _ = std::fs::write(&real, "pdf");
    let other = work.join("Clip.mov");
    let _ = std::fs::write(&other, "mov");
    match intake::ingest_files(&mut store, &[real.clone(), other.clone()]) {
        Some((id, arrivals)) => {
            let items = store.items_in_stack(&id);
            r.check("files dropped together form one stack", items.len() == 2 && store.stacks.iter().filter(|s| s.id == id).count() == 1, items.len());
            r.check("real files are referenced, not copied", arrivals.is_empty() && items.iter().all(|i| !i.staged && i.path.starts_with(&work)), "");
        }
        None => r.check("files ingested", false, ""),
    }

    let temp = std::env::temp_dir().join(format!("transfer-selftest-{}.txt", new_id()));
    let _ = std::fs::write(&temp, "temp");
    match intake::ingest_files(&mut store, std::slice::from_ref(&temp)) {
        Some((id, arrivals)) => {
            bring_in_now(&mut store, &arrivals);
            let item = store.items_in_stack(&id).into_iter().next();
            let ok = item.as_ref().is_some_and(|i| i.staged && paths.is_staged(&i.path) && read(&i.path) == "temp");
            r.check("files from temp folders are cloned into staging", ok && exists(&temp), format!("{item:?}"));
        }
        None => r.check("temp file ingested", false, ""),
    }
    let _ = std::fs::remove_file(&temp);

    println!("References");
    let report = store.items().find(|i| i.name == "Report.pdf").cloned();
    if let Some(report) = report {
        let moved = work.join("Renamed.pdf");
        let _ = std::fs::rename(&real, &moved);
        let found = Store::locate(&report);
        r.check("references follow a file that was moved", resolve(&found) == resolve(&moved), found.display());
        store.follow_moves();
        r.check("…and the shelf takes its new name", store.item(&report.id).is_some_and(|i| i.name == "Renamed.pdf"), "");
    }

    println!("Names");
    let _ = std::fs::write(work.join("photo.jpg"), "x");
    let unique = unique_path(&work, "photo.jpg");
    r.check("name clashes get a number", unique.file_name().is_some_and(|n| n == "photo 2.jpg"), unique.display());

    println!("Removing");
    let staged: Vec<PathBuf> = store.items().filter(|i| i.staged).map(|i| i.path.clone()).collect();
    store.clear();
    r.check("clear empties the shelf", store.stacks.is_empty(), store.stacks.len());
    r.check("clearing deletes the shelf's own copies", !staged.is_empty() && staged.iter().all(|p| !exists(p)), format!("{staged:?}"));
    r.check("…but never the originals", exists(&work.join("Renamed.pdf")), "");
    let orphan = paths.new_staging_folder();
    store.clean_staging();
    r.check("empty staging folders are tidied away", !exists(&orphan), orphan.display());

    println!("Dragging out");
    if let Some((id, _)) = intake::ingest_files(&mut store, &[work.join("Renamed.pdf")]) {
        let ids: Vec<String> = store.items_in_stack(&id).into_iter().map(|i| i.id).collect();
        store.drag_ended(&ids, false);
        r.check("a cancelled drag keeps items", store.item_count() == 1, store.item_count());
        store.drag_ended(&ids, true);
        r.check("a completed drag takes them off the shelf", store.item_count() == 0, store.item_count());
    }
    let pending = ShelfItem::arriving(&work.join("later.pdf"));
    store.add(vec![pending.clone()]);
    store.drag_ended(std::slice::from_ref(&pending.id), true);
    r.check("items still arriving stay", store.item(&pending.id).is_some(), "");
    store.clear();

    println!("Persistence");
    intake::ingest_text(&mut store, "persist me");
    store.save();
    let reloaded = intake::open_store(paths.clone());
    let name = reloaded.stacks.first().and_then(|s| s.items.first()).map(|i| i.name.clone());
    r.check("the shelf survives a relaunch", name.as_deref() == Some("persist me.txt"), format!("{name:?}"));
    store.clear();
    let _ = std::fs::remove_dir_all(&work);
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn selftest_passes() {
        // Not under the system temp folder: files there count as temporary and get copied.
        let home = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".selftest").join(crate::model::new_id());
        let report = super::checks(&crate::model::Paths::at(&home));
        let _ = std::fs::remove_dir_all(&home);
        assert!(report.failures.is_empty(), "failed: {:?}", report.failures);
        assert!(report.passes >= 18, "{} checks ran", report.passes);
    }
}
