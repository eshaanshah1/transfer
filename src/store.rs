//! The shelf's stacks: adding, taking off, following moved files, and keeping them across
//! launches (`shelf.json` in the support folder, rewritten after every change).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::model::{FileId, ItemState, Paths, ShelfItem, ShelfStack, file_name, resolve};

pub struct Store {
    pub paths: Paths,
    /// Newest first.
    pub stacks: Vec<ShelfStack>,
    /// Whether changes are written to `shelf.json` (off for headless renders).
    pub persist: bool,
}

impl Store {
    pub fn new(paths: Paths) -> Store {
        Store { paths, stacks: Vec::new(), persist: true }
    }

    pub fn items(&self) -> impl Iterator<Item = &ShelfItem> {
        self.stacks.iter().flat_map(|s| s.items.iter())
    }

    pub fn item_count(&self) -> usize {
        self.stacks.iter().map(|s| s.items.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.stacks.is_empty()
    }

    pub fn item(&self, id: &str) -> Option<&ShelfItem> {
        self.items().find(|i| i.id == id)
    }

    pub fn items_in_stack(&self, id: &str) -> Vec<ShelfItem> {
        self.stacks.iter().find(|s| s.id == id).map(|s| s.items.clone()).unwrap_or_default()
    }

    /// Where an item is now: its path, or wherever its file went since.
    pub fn locate(item: &ShelfItem) -> PathBuf {
        if std::fs::symlink_metadata(&item.path).is_ok() {
            return item.path.clone();
        }
        item.file_id.and_then(FileId::locate).unwrap_or_else(|| item.path.clone())
    }

    /// Updates the paths of items whose files moved (`Store.url(for:)` in the Swift app).
    pub fn follow_moves(&mut self) {
        let mut moved = Vec::new();
        for item in self.items().filter(|i| i.is_ready()) {
            let now = Store::locate(item);
            if now != item.path {
                moved.push((item.id.clone(), now));
            }
        }
        if moved.is_empty() {
            return;
        }
        for (id, path) in moved {
            self.mutate_item(&id, |i| {
                i.name = file_name(&path);
                i.path = path;
            });
        }
    }

    // Mutations

    /// Adds one drop's items as a new stack on top. Returns its id.
    pub fn add(&mut self, items: Vec<ShelfItem>) -> String {
        let stack = ShelfStack::new(items);
        let id = stack.id.clone();
        self.stacks.insert(0, stack);
        self.changed();
        id
    }

    pub fn add_staged(&mut self, paths: &[PathBuf]) -> String {
        self.add(paths.iter().map(|p| ShelfItem::staged(p)).collect())
    }

    pub fn mutate_item(&mut self, id: &str, f: impl FnOnce(&mut ShelfItem)) {
        if let Some(item) = self.stacks.iter_mut().flat_map(|s| s.items.iter_mut()).find(|i| i.id == id) {
            f(item);
            self.changed();
        }
    }

    pub fn append(&mut self, item: ShelfItem, stack: &str) {
        if let Some(s) = self.stacks.iter_mut().find(|s| s.id == stack) {
            s.items.push(item);
            self.changed();
        }
    }

    /// Takes items off the shelf and deletes any copies the shelf itself was holding.
    pub fn remove(&mut self, ids: &HashSet<String>) {
        if ids.is_empty() {
            return;
        }
        let gone: Vec<ShelfItem> = self.items().filter(|i| ids.contains(&i.id)).cloned().collect();
        for s in &mut self.stacks {
            s.items.retain(|i| !ids.contains(&i.id));
        }
        self.stacks.retain(|s| !s.items.is_empty());
        for item in gone.iter().filter(|i| i.staged && self.paths.is_staged(&i.path)) {
            remove_path(&item.path);
        }
        self.clean_staging();
        self.changed();
    }

    pub fn clear(&mut self) {
        let all = self.items().map(|i| i.id.clone()).collect();
        self.remove(&all);
    }

    /// Removes staging folders nothing on the shelf points into: empty ones, and any older than
    /// ten minutes (a copy that was arriving when the app quit, say).
    pub fn clean_staging(&self) {
        let live: HashSet<PathBuf> = self.items().filter(|i| i.staged).filter_map(|i| i.path.parent().map(resolve)).collect();
        let Ok(dirs) = std::fs::read_dir(&self.paths.staging) else { return };
        let old = SystemTime::now() - Duration::from_secs(600);
        for dir in dirs.flatten().map(|e| e.path()) {
            if live.contains(&resolve(&dir)) {
                continue;
            }
            let meta = std::fs::symlink_metadata(&dir).ok();
            let created = meta.as_ref().and_then(|m| m.created().ok()).unwrap_or(SystemTime::UNIX_EPOCH);
            let empty = std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none());
            if created < old || empty {
                remove_path(&dir);
            }
        }
    }

    /// A drag out of the shelf ended: if something took it (copied, moved or linked it, like
    /// Finder), those items are done. Items still arriving stay.
    pub fn drag_ended(&mut self, ids: &[String], accepted: bool) {
        if !accepted {
            return;
        }
        let done = ids.iter().filter(|id| self.item(id).is_some_and(|i| !i.is_pending())).cloned().collect();
        self.remove(&done);
    }

    // Arrivals: files copied into staging off the UI thread.

    /// A file finished arriving at `path`.
    pub fn arrived(&mut self, placeholder: &str, stack: &str, path: &Path) {
        settle(placeholder, Ok(path.to_path_buf()));
        if self.item(placeholder).is_some_and(ShelfItem::is_pending) {
            self.mutate_item(placeholder, |i| {
                let id = std::mem::take(&mut i.id);
                *i = ShelfItem { id, ..ShelfItem::staged(path) };
            });
        } else if self.stacks.iter().any(|s| s.id == stack) {
            self.append(ShelfItem::staged(path), stack);
        } else {
            // Taken off the shelf while it was still arriving.
            remove_path(path);
        }
    }

    /// A file couldn't be brought in. Once nothing in its stack arrived, the stack goes.
    pub fn arrival_failed(&mut self, placeholder: &str, stack: &str, error: &str) {
        settle(placeholder, Err(error.to_owned()));
        self.mutate_item(placeholder, |i| i.state = ItemState::Failed(error.to_owned()));
        let items = self.items_in_stack(stack);
        if !items.is_empty() && items.iter().all(ShelfItem::is_failed) {
            self.remove(&items.into_iter().map(|i| i.id).collect());
        }
    }

    // Persistence

    fn changed(&self) {
        if self.persist {
            self.save();
        }
    }

    pub fn load(&mut self) {
        let Ok(data) = std::fs::read(self.paths.state_file()) else { return };
        let Ok(saved) = serde_json::from_slice::<Vec<ShelfStack>>(&data) else { return };
        // A copy interrupted by quitting either finished on disk or didn't.
        self.stacks = saved
            .into_iter()
            .filter_map(|mut s| {
                s.items.retain_mut(|i| {
                    if i.is_pending() {
                        i.state = ItemState::Ready;
                    }
                    std::fs::symlink_metadata(&i.path).is_ok() || i.file_id.is_some()
                });
                (!s.items.is_empty()).then_some(s)
            })
            .collect();
    }

    pub fn save(&self) {
        let Ok(data) = serde_json::to_vec(&self.stacks) else { return };
        let file = self.paths.state_file();
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, data).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
}

pub fn remove_path(path: &Path) {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => {
            let _ = std::fs::remove_dir_all(path);
        }
        Ok(_) => {
            let _ = std::fs::remove_file(path);
        }
        Err(_) => {}
    }
}

/// How arrivals ended, by placeholder id, for promises handed out while they were still arriving
/// (written to from the UI thread, read from the promise writer's queue).
static SETTLED: std::sync::Mutex<Option<std::collections::HashMap<String, Result<std::path::PathBuf, String>>>> = std::sync::Mutex::new(None);

fn settle(placeholder: &str, result: Result<std::path::PathBuf, String>) {
    let mut settled = SETTLED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    settled.get_or_insert_with(Default::default).insert(placeholder.to_owned(), result);
}

/// Waits (on a promise writer's queue) until the arrival `placeholder` settles, up to an hour:
/// where it landed, or why it didn't.
pub fn wait_for_arrival(placeholder: &str) -> Result<std::path::PathBuf, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3600);
    while std::time::Instant::now() < deadline {
        if let Some(result) = SETTLED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().and_then(|m| m.get(placeholder).cloned()) {
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err("it didn't finish arriving".into())
}
