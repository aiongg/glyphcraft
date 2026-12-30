//! Ink as textures: white with the ink as its alpha, painted in the colour of ink of the window.

use std::collections::HashMap;
use std::hash::Hash;

use egui::{Color32, ColorImage, TextureHandle, TextureOptions, Ui};
use glyphcraft_scan::Picture;

/// Textures by what they show. The ones not seen for longest go first.
pub struct Kept<K> {
    kept: HashMap<K, (TextureHandle, u64)>,
    most: usize,
}

impl<K: Hash + Eq + Clone> Kept<K> {
    pub fn new(most: usize) -> Kept<K> {
        Kept { kept: HashMap::new(), most }
    }

    pub fn has(&self, key: &K) -> bool {
        self.kept.contains_key(key)
    }

    pub fn get(&mut self, ui: &Ui, key: &K, make: impl FnOnce() -> ColorImage) -> TextureHandle {
        let now = ui.ctx().cumulative_frame_nr();
        if let Some((texture, seen)) = self.kept.get_mut(key) {
            *seen = now;
            return texture.clone();
        }
        if self.kept.len() >= self.most {
            let mut seen: Vec<u64> = self.kept.values().map(|(_, seen)| *seen).collect();
            seen.sort_unstable();
            let limit = seen.get(seen.len() / 4).copied().unwrap_or(0).min(now.saturating_sub(1));
            self.kept.retain(|_, (_, seen)| *seen > limit);
        }
        let texture = ui.ctx().load_texture("scan", make(), TextureOptions::LINEAR);
        self.kept.insert(key.clone(), (texture.clone(), now));
        texture
    }
}

pub fn alpha(ink: u8) -> Color32 {
    Color32::from_rgba_premultiplied(ink, ink, ink, ink)
}

/// A part of a page in pixels: from the left and the top, to the right and the bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Part {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

/// A part of a picture, with `step` × `step` pixels as one.
pub fn part(picture: &Picture, part: Part, step: u32) -> ColorImage {
    let step = step.max(1);
    let (width, height) = (part.right.saturating_sub(part.left), part.bottom.saturating_sub(part.top));
    let (w, h) = (width.div_ceil(step).max(1), height.div_ceil(step).max(1));
    let across = picture.width() as usize;
    let mut pixels = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        for x in 0..w {
            let (left, right) = (part.left + x * step, (part.left + (x + 1) * step).min(part.right));
            let (top, bottom) = (part.top + y * step, (part.top + (y + 1) * step).min(part.bottom));
            let (mut sum, mut count) = (0_u32, 0_u32);
            for row in top..bottom {
                let from = row as usize * across;
                for ink in picture.ink().get(from + left as usize..from + right as usize).unwrap_or_default() {
                    sum += u32::from(*ink);
                    count += 1;
                }
            }
            pixels.push(alpha((sum / count.max(1)).min(255) as u8));
        }
    }
    ColorImage::new([w as usize, h as usize], pixels)
}
