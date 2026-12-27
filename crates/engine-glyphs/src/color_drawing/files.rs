//! Part of `color_drawing::files`: what only this area uses of it.

pub use glyphcraft_engine_base::color_drawing::files::*;

use std::collections::HashSet;
use std::hash::Hash;
use std::sync::Arc;

use glyphcraft_imagery::Rgba8;
use glyphcraft_render::color::artwork::{Item, Pattern};

use super::Content;

/// Most bytes of decoded pixels the colour drawings of one line or page hold together ([`Held`]).
pub const MAX_HELD_BYTES: usize = 256 << 20;

/// Counts the pixels that the drawings kept for one line or page hold, each image once.
#[derive(Debug)]
pub struct Held {
    images: HashSet<usize>,
    left: usize,
}

impl Default for Held {
    fn default() -> Self {
        Held::up_to(MAX_HELD_BYTES)
    }
}

impl Held {
    /// Room for `bytes` of decoded pixels.
    pub fn up_to(bytes: usize) -> Held {
        Held { images: HashSet::new(), left: bytes }
    }

    /// Whether `content` fits beside what was taken before; it is counted when it does. The caller keeps what it takes.
    pub fn take(&mut self, content: &Content) -> bool {
        let mut found: Vec<&Arc<Rgba8>> = match content {
            Content::Bitmap { bitmap, .. } => vec![&bitmap.image],
            Content::Items(items) => {
                items.iter().filter_map(|i| if let Item::Pattern { pattern, .. } = i { Some(&pattern.image) } else { None }).collect()
            }
        };
        found.sort_by_key(|image| kept_at(image));
        found.dedup_by_key(|image| kept_at(image));
        found.retain(|image| !self.images.contains(&kept_at(image)));
        let size = found.iter().fold(0usize, |sum, image| sum.saturating_add(image.pixels.len()));
        let Some(left) = self.left.checked_sub(size) else { return false };
        self.left = left;
        self.images.extend(found.into_iter().map(kept_at));
        true
    }
}

/// Tells one image from another while both are kept.
fn kept_at(image: &Arc<Rgba8>) -> usize {
    Arc::as_ptr(image) as usize
}
