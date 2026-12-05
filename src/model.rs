//! What the shelf holds, and where it keeps things on disk.
//!
//! Real files are kept by reference (a path plus a [`FileId`]), so a 50 GB video costs nothing to
//! shelve. `staged` marks files the shelf wrote itself (dropped text, links, images, files other
//! apps hand over from temporary folders); those live under [`Paths::staging`].
//!
//! The JSON written for stacks reads the shelf the Swift app saved (`shelf.json`, Codable's
//! layout): ids are UUID strings, `added` is seconds since 2001, and an item's state is
//! `{"ready":{}}`, `{"pending":{}}` or `{"failed":{"_0":"why"}}`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Where an item is in arriving on the shelf.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StateJson", into = "StateJson")]
pub enum ItemState {
    #[default]
    Ready,
    /// Still being written into staging (a file another app handed over from a temporary folder).
    Pending,
    Failed(String),
}

/// [`ItemState`] as Swift's Codable wrote it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum StateJson {
    Ready {},
    Pending {},
    Failed {
        #[serde(rename = "_0")]
        message: String,
    },
}

impl From<StateJson> for ItemState {
    fn from(s: StateJson) -> Self {
        match s {
            StateJson::Ready {} => ItemState::Ready,
            StateJson::Pending {} => ItemState::Pending,
            StateJson::Failed { message } => ItemState::Failed(message),
        }
    }
}

impl From<ItemState> for StateJson {
    fn from(s: ItemState) -> Self {
        match s {
            ItemState::Ready => StateJson::Ready {},
            ItemState::Pending => StateJson::Pending {},
            ItemState::Failed(message) => StateJson::Failed { message },
        }
    }
}

/// A file's identity on its volume (device and inode), standing in for the Swift app's bookmark:
/// [`FileId::locate`] finds where the file went if it was moved or renamed on the same volume.
/// Transfer isn't sandboxed, so it needs no security-scoped bookmark to reach a path again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileId {
    pub dev: u64,
    pub ino: u64,
}

impl FileId {
    pub fn of(path: &Path) -> Option<FileId> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::symlink_metadata(path).ok()?;
        Some(FileId { dev: m.dev(), ino: m.ino() })
    }

    /// The file's current path, through the volume's file-id namespace (`/.vol/<dev>/<ino>`).
    #[allow(unsafe_code)]
    pub fn locate(self) -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            use std::ffi::{CStr, CString};
            use std::os::unix::ffi::OsStrExt;
            let vol = CString::new(format!("/.vol/{}/{}", self.dev, self.ino)).ok()?;
            // SAFETY: `vol` is a valid C string; O_EVTONLY opens without reading the file's data
            // (so an iCloud placeholder isn't downloaded); the fd is closed before returning.
            let fd = unsafe { libc::open(vol.as_ptr(), libc::O_EVTONLY) };
            if fd < 0 {
                return None;
            }
            let mut buf = [0 as libc::c_char; libc::PATH_MAX as usize];
            // SAFETY: F_GETPATH writes at most MAXPATHLEN bytes, NUL-terminated, into `buf`.
            let ok = unsafe { libc::fcntl(fd, libc::F_GETPATH, buf.as_mut_ptr()) } != -1;
            // SAFETY: `fd` came from `open` above and is closed once.
            unsafe { libc::close(fd) };
            if !ok {
                return None;
            }
            // SAFETY: F_GETPATH NUL-terminated `buf`.
            let path = unsafe { CStr::from_ptr(buf.as_ptr()) };
            Some(PathBuf::from(std::ffi::OsStr::from_bytes(path.to_bytes())))
        }
        #[cfg(not(target_os = "macos"))]
        None
    }
}

/// One file on the shelf.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub id: String,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    pub staged: bool,
    pub name: String,
    #[serde(default)]
    pub state: ItemState,
}

impl ShelfItem {
    /// A file kept where it is.
    pub fn reference(path: &Path) -> ShelfItem {
        ShelfItem { id: new_id(), path: path.to_path_buf(), file_id: FileId::of(path), staged: false, name: file_name(path), state: ItemState::Ready }
    }

    /// A file the shelf wrote into staging itself.
    pub fn staged(path: &Path) -> ShelfItem {
        ShelfItem { staged: true, ..ShelfItem::reference(path) }
    }

    /// A staged file still being written to `path`.
    pub fn arriving(path: &Path) -> ShelfItem {
        ShelfItem { id: new_id(), path: path.to_path_buf(), file_id: None, staged: true, name: file_name(path), state: ItemState::Pending }
    }

    pub fn is_ready(&self) -> bool {
        self.state == ItemState::Ready
    }

    pub fn is_pending(&self) -> bool {
        self.state == ItemState::Pending
    }

    pub fn is_failed(&self) -> bool {
        matches!(self.state, ItemState::Failed(_))
    }
}

/// Whatever arrived in one drop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelfStack {
    pub id: String,
    pub items: Vec<ShelfItem>,
    /// Seconds since 2001-01-01, as Swift's `Date` encodes.
    #[serde(default)]
    pub added: f64,
}

impl ShelfStack {
    pub fn new(items: Vec<ShelfItem>) -> ShelfStack {
        ShelfStack { id: new_id(), items, added: now_reference() }
    }
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}

/// Seconds since 2001-01-01 UTC (Foundation's reference date).
pub fn now_reference() -> f64 {
    const REFERENCE: f64 = 978_307_200.0;
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) - REFERENCE
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Screen edges the shelf docks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl ScreenEdge {
    pub fn is_vertical(self) -> bool {
        matches!(self, ScreenEdge::Left | ScreenEdge::Right)
    }
}

/// The shelf's folders: `~/Library/Application Support/Transfer`, or `$TRANSFER_HOME`.
#[derive(Clone, Debug)]
pub struct Paths {
    pub support: PathBuf,
    pub staging: PathBuf,
}

impl Paths {
    pub fn from_env() -> Paths {
        let support = match std::env::var_os("TRANSFER_HOME") {
            Some(home) if !home.is_empty() => PathBuf::from(home),
            _ => {
                let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
                home.join("Library/Application Support/Transfer")
            }
        };
        Paths::at(support)
    }

    pub fn at(support: impl Into<PathBuf>) -> Paths {
        let support = support.into();
        // Absolute, so paths handed to the system (icons, drags) resolve wherever it looks.
        let support = std::path::absolute(&support).unwrap_or(support);
        let staging = support.join("Staging");
        let _ = std::fs::create_dir_all(&staging);
        Paths { support, staging }
    }

    pub fn state_file(&self) -> PathBuf {
        self.support.join("shelf.json")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.support.join("settings.json")
    }

    /// A fresh folder in staging for one drop's files.
    pub fn new_staging_folder(&self) -> PathBuf {
        let dir = self.staging.join(new_id());
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    pub fn is_staged(&self, path: &Path) -> bool {
        let staging = resolve(&self.staging);
        resolve(path).strip_prefix(&staging).is_ok_and(|rest| !rest.as_os_str().is_empty())
    }
}

/// `path` with symlinks resolved, as far as it exists (`/var` → `/private/var`).
pub fn resolve(path: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(path) {
        return p;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => resolve(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// Scratch space other apps hand files over from and clean up after the drag (browsers, chat
/// clients, and Rune's own `rune-drops`, where file promises and image data land).
pub fn is_temporary(path: &Path) -> bool {
    let p = resolve(path);
    let tmp = resolve(&std::env::temp_dir());
    let s = p.to_string_lossy();
    s.starts_with("/private/var/folders/") || s.starts_with("/private/tmp/") || p.starts_with(&tmp) || s.contains("/Library/Caches/")
}

/// Where Rune writes promised files and dropped image data; the shelf moves rather than copies
/// these, since nobody else owns them.
pub fn is_rune_drop(path: &Path) -> bool {
    resolve(path).starts_with(resolve(&std::env::temp_dir().join("rune-drops")))
}

/// `name` in `dir`, numbered ("photo 2.jpg") when taken.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if std::fs::symlink_metadata(&candidate).is_err() {
        return candidate;
    }
    let (base, ext) = split_ext(name);
    (2..)
        .map(|n| dir.join(if ext.is_empty() { format!("{base} {n}") } else { format!("{base} {n}.{ext}") }))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .unwrap_or(candidate)
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

/// A file name from the first line of `s`: no slashes or colons, at most 60 characters.
pub fn safe_name(s: &str, fallback: &str) -> String {
    let first = s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let cleaned = first.replace(['/', ':'], "-");
    let short: String = cleaned.trim().chars().take(60).collect();
    let short = short.trim().to_owned();
    if short.is_empty() || short.starts_with('.') { fallback.to_owned() } else { short }
}

/// Image files Rune decodes itself, so their thumbnail is the picture rather than an icon.
pub fn is_decodable_image(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "svgz")
}

/// An iCloud (or other File Provider) placeholder whose data isn't on this Mac.
pub fn is_cloud_placeholder(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000;
        std::fs::symlink_metadata(path).is_ok_and(|m| m.st_flags() & SF_DATALESS != 0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_swift_apps_shelf() {
        let json = r#"[{"id":"A","items":[{"id":"B","path":"/x/a.txt","bookmark":"AAAA","staged":true,"name":"a.txt","state":{"failed":{"_0":"gone"}}}],"added":786000000.5}]"#;
        let stacks: Vec<ShelfStack> = serde_json::from_str(json).unwrap();
        assert_eq!(stacks[0].items[0].state, ItemState::Failed("gone".into()));
        assert_eq!(stacks[0].added, 786000000.5);
        let back = serde_json::to_string(&stacks).unwrap();
        assert!(back.contains(r#""state":{"failed":{"_0":"gone"}}"#), "{back}");
        let ready: ItemState = serde_json::from_str(r#"{"ready":{}}"#).unwrap();
        assert_eq!(ready, ItemState::Ready);
    }

    #[test]
    fn names() {
        assert_eq!(safe_name("Meeting notes\nsecond line", "Text"), "Meeting notes");
        assert_eq!(safe_name("  a/b:c  ", "Text"), "a-b-c");
        assert_eq!(safe_name(".hidden", "Text"), "Text");
        assert_eq!(safe_name("\n\n", "Text"), "Text");
        assert_eq!(split_ext("archive.tar.gz"), ("archive.tar", "gz"));
        assert_eq!(split_ext(".profile"), (".profile", ""));
    }
}
