//! Turns whatever is dropped into shelf items. Real files are kept by reference; files other
//! apps hand over from temporary folders (and Rune's `rune-drops`, where file promises and image
//! data land) are brought into staging, off the UI thread, showing as arriving until they're in;
//! text becomes a `.txt` and a lone web link a `.webloc`.

use std::path::{Path, PathBuf};

use crate::model::{Paths, ShelfItem, file_name, is_rune_drop, is_temporary, safe_name, unique_path};
use crate::store::{Store, remove_path};

/// A file to bring into staging: copied, or moved when nobody else owns it.
#[derive(Clone, Debug)]
pub struct Arrival {
    pub placeholder: String,
    pub stack: String,
    pub from: PathBuf,
    pub to: PathBuf,
    pub take: bool,
}

/// Adds dropped files as a new stack. Returns its id and the files still to bring in (run them
/// with [`bring_in`], then report to [`Store::arrived`] or [`Store::arrival_failed`]).
pub fn ingest_files(store: &mut Store, files: &[PathBuf]) -> Option<(String, Vec<Arrival>)> {
    if files.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    let mut pending = Vec::new();
    for path in files {
        // Browsers and chat clients drag out of temp folders they delete right after; bring those
        // in (a free clone on APFS) so the shelf doesn't hold a dangling path.
        if is_temporary(path) && !store.paths.is_staged(path) {
            let to = unique_path(&store.paths.new_staging_folder(), &file_name(path));
            let item = ShelfItem::arriving(&to);
            pending.push((item.id.clone(), path.clone(), to, is_rune_drop(path)));
            items.push(item);
        } else {
            items.push(ShelfItem::reference(path));
        }
    }
    let stack = store.add(items);
    let arrivals = pending.into_iter().map(|(placeholder, from, to, take)| Arrival { placeholder, stack: stack.clone(), from, to, take }).collect();
    Some((stack, arrivals))
}

/// Copies or moves one arrival into place. Blocking: run it off the UI thread.
pub fn bring_in(a: &Arrival) -> Result<PathBuf, String> {
    if let Some(dir) = a.to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if a.take && std::fs::rename(&a.from, &a.to).is_ok() {
        return Ok(a.to.clone());
    }
    copy(&a.from, &a.to)?;
    if a.take {
        remove_path(&a.from);
    }
    Ok(a.to.clone())
}

/// Finder-style copy: a clone on APFS for files; `cp -Rp` keeps a folder's or package's extended
/// attributes and resource forks.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(from).map_err(|e| format!("{}: {e}", file_name(from)))?;
    if meta.is_dir() {
        let status = std::process::Command::new("/bin/cp").arg("-Rp").arg(from).arg(to).status().map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err(format!("couldn't copy {}", file_name(from))) }
    } else if meta.file_type().is_symlink() {
        let target = std::fs::read_link(from).map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(target, to).map_err(|e| e.to_string())
    } else {
        std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", file_name(from)))
    }
}

/// What dropped text is.
#[derive(Clone, Debug, PartialEq)]
pub enum Snippet {
    Link(String),
    Text(String),
}

/// A lone http(s) URL is a link; anything else that isn't blank is text.
pub fn classify(text: &str) -> Option<Snippet> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let web = (lower.starts_with("http://") || lower.starts_with("https://")) && host(t).is_some_and(|h| !h.is_empty());
    if web && !t.contains(char::is_whitespace) { Some(Snippet::Link(t.to_owned())) } else { Some(Snippet::Text(text.to_owned())) }
}

/// Adds dropped text as a new stack: a `.webloc` for a link, a `.txt` otherwise.
pub fn ingest_text(store: &mut Store, text: &str) -> Option<String> {
    let snippet = classify(text)?;
    let folder = store.paths.new_staging_folder();
    match write_snippet(&folder, &snippet) {
        Some(path) => Some(store.add_staged(&[path])),
        None => {
            remove_path(&folder);
            None
        }
    }
}

pub fn write_snippet(folder: &Path, snippet: &Snippet) -> Option<PathBuf> {
    let (path, body) = match snippet {
        Snippet::Link(url) => (unique_path(folder, &format!("{}.webloc", safe_name(&link_name(url), "Link"))), webloc(url)),
        Snippet::Text(text) => (unique_path(folder, &format!("{}.txt", safe_name(text, "Text"))), text.clone()),
    };
    std::fs::write(&path, body).ok().map(|_| path)
}

/// A link's file name: its host and last path component ("github.com pilotmoon").
pub fn link_name(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.find('/').map_or("", |i| &rest[i..]);
    let path = path.split(['?', '#']).next().unwrap_or("");
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    [host(url).unwrap_or(""), last].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

fn host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    Some(host.split(':').next().unwrap_or(host))
}

/// A `.webloc`: Finder's internet location file, an XML property list holding the URL.
pub fn webloc(url: &str) -> String {
    let escaped = url.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>URL</key>\n\t<string>{escaped}</string>\n</dict>\n</plist>\n"
    )
}

/// Runs every arrival right away on this thread, for tests and the self-test.
pub fn bring_in_now(store: &mut Store, arrivals: &[Arrival]) {
    for a in arrivals {
        match bring_in(a) {
            Ok(path) => store.arrived(&a.placeholder, &a.stack, &path),
            Err(e) => store.arrival_failed(&a.placeholder, &a.stack, &e),
        }
    }
}

/// A fresh store over `paths`, as the app opens it: the saved shelf, staging tidied.
pub fn open_store(paths: Paths) -> Store {
    let mut store = Store::new(paths);
    store.load();
    store.clean_staging();
    store
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_text() {
        assert_eq!(classify("https://github.com/pilotmoon"), Some(Snippet::Link("https://github.com/pilotmoon".into())));
        assert_eq!(classify("  https://a.com/x \n"), Some(Snippet::Link("https://a.com/x".into())));
        assert_eq!(classify("see https://a.com"), Some(Snippet::Text("see https://a.com".into())));
        assert_eq!(classify("ftp://a.com"), Some(Snippet::Text("ftp://a.com".into())));
        assert_eq!(classify("   "), None);
        assert_eq!(link_name("https://github.com/pilotmoon"), "github.com pilotmoon");
        assert_eq!(link_name("https://user@example.com:8080/a/b/?q=1"), "example.com b");
        assert_eq!(link_name("https://example.com/"), "example.com");
        assert!(webloc("https://a.com/?a=1&b=2").contains("<string>https://a.com/?a=1&amp;b=2</string>"));
    }
}
