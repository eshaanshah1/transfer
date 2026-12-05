//! Thumbnails for shelf items, decoded off the UI thread by Rune's image cache.
//!
//! Pictures Rune decodes (PNG, JPEG, GIF, WebP, BMP, ICO, SVG) show the picture; everything else
//! shows Quick Look's preview (PDF pages, movie frames, HEIC photos, documents), else its
//! Finder icon.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use rune::{Image, ImageCache, Waker};

use crate::model::{ShelfItem, is_cloud_placeholder, is_decodable_image};
use crate::store::Store;

/// The size thumbnails are drawn at, in points: the largest box the pile fits one in.
pub const SIZE: f32 = 64.0;

#[derive(Default)]
pub struct Thumbs {
    cache: Option<ImageCache>,
    /// Handles kept alive while their items are on the shelf, by path and scale.
    images: RefCell<HashMap<(PathBuf, u32), Image>>,
}

/// What a thumbnail is: a picture (drawn as a photo with a white edge) or an icon (drawn as is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Icon,
}

pub fn kind(item: &ShelfItem) -> Kind {
    // Don't make the system pull a placeholder down from iCloud just for a preview.
    if is_decodable_image(&item.path) && item.is_ready() && !is_cloud_placeholder(&item.path) { Kind::Picture } else { Kind::Icon }
}

impl Thumbs {
    /// Starts decoding with the waker `AppSpec::setup` hands over (once; later calls keep the
    /// cache a scene already made).
    pub fn attach(&mut self, waker: Waker) {
        if self.cache.is_none() {
            self.cache = Some(ImageCache::new(waker));
        }
    }

    /// The thumbnail for `item` at `scale`, decoding in the background on first ask.
    pub fn image(&self, item: &ShelfItem, scale: f32) -> Option<Image> {
        let cache = self.cache.as_ref()?;
        let path = Store::locate(item);
        let key = (path.clone(), scale.to_bits());
        let mut images = self.images.borrow_mut();
        let image = images.entry(key).or_insert_with(|| match kind(item) {
            Kind::Picture => cache.file_scaled(&path, SIZE, scale),
            // Quick Look's preview (a PDF's page, a movie's frame), or the Finder icon.
            Kind::Icon if item.is_ready() && !is_cloud_placeholder(&item.path) => cache.thumbnail(&path, SIZE, scale),
            // A missing or still-arriving file still gets its type's generic icon.
            Kind::Icon => cache.app_icon_scaled(&path, SIZE, scale),
        });
        Some(image.clone())
    }

    /// Lets go of thumbnails for items no longer on the shelf.
    pub fn retain(&self, store: &Store) {
        let live: Vec<PathBuf> = store.items().map(Store::locate).collect();
        self.images.borrow_mut().retain(|(path, _), _| live.contains(path));
    }

    /// Decodes the newest items' thumbnails now, for headless renders (`--snapshot`).
    pub fn preload(&mut self, store: &Store, scale: f32) {
        self.attach(std::sync::Arc::new(|| {}));
        for item in store.items().take(3) {
            if let Some(image) = self.image(item, scale) {
                let _ = image.wait();
            }
        }
    }
}
