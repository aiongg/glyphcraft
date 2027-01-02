//! A save is no part of a step. It fits the open font to its file (the format it is read from, what each master states, where the
//! files beside it are), and the steps of the history hold whole fonts: if only the open font had that, the newest step would seem
//! to have made it. So each step gets it too, in every part and glyph that is there as it was in the font before the save.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph};

use crate::History;
use crate::assets::{has_image, rebased};

fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

/// Where a document is: the file its relative image paths start from ([`crate::DocState::image_base`]), and whether that is one of
/// the UFO family.
#[derive(Clone, PartialEq)]
pub struct Home {
    pub path: Option<PathBuf>,
    pub ufo: bool,
}

/// What a save made of the font of a document.
pub struct MadeBySave {
    before: Arc<Font>,
    after: Arc<Font>,
    from: Home,
    to: Home,
    /// `after`, which shares with `before` what is the same in both.
    made: Font,
    /// The glyphs it changed: the place, the glyph before and after.
    glyphs: Vec<(usize, Arc<Glyph>, Arc<Glyph>)>,
}

/// Runs `$plain` and `$shared` with the parts of a font besides its glyphs and the pages of its scans: those held once, and those
/// shared between fonts.
macro_rules! parts {
    ($plain:ident, $shared:ident) => {
        $plain!(source, family_name, units_per_em, version_major, version_minor, axes, metrics, stems, numbers, note);
        $shared!(masters, instances, info, kerning, features, groups, display_strings, files, bitmap_strikes, extra);
    };
}

impl MadeBySave {
    pub fn new(before: Arc<Font>, after: Arc<Font>, from: Home, to: Home) -> Self {
        let mut made = Font::clone(&after);
        macro_rules! nothing {
            ($($part:ident),*) => {};
        }
        macro_rules! share {
            ($($part:ident),*) => {$(
                if made.$part == before.$part {
                    made.$part = Arc::clone(&before.$part);
                }
            )*};
        }
        parts!(nothing, share);
        share!(scans);
        let glyphs = after.glyphs.as_arcs().iter().enumerate().filter_map(|(at, now)| {
            let in_place = before.glyphs.as_arcs().get(at).filter(|was| Arc::ptr_eq(was, now) || was.name == now.name);
            let was = in_place.or_else(|| before.glyphs.get(&now.name))?;
            (!same(was, now)).then(|| (at, Arc::clone(was), Arc::clone(now)))
        });
        let glyphs = glyphs.collect();
        Self { made, glyphs, before, after, from, to }
    }

    /// `font`, one the document had while its image paths started from `path`, with what the save made, and with its paths from the
    /// new file on. `None` where it has images in letters that were changed since, and the save took the files of images into the
    /// font or out of it: then it needs its own.
    pub fn on(&self, font: &Arc<Font>, path: Option<&Path>) -> Option<Arc<Font>> {
        if Arc::ptr_eq(font, &self.before) {
            return Some(Arc::clone(&self.after));
        }
        let then = rebased(Arc::clone(font), path, self.from.path.as_deref(), self.from.ufo);
        let other_files = self.before.source.format != self.after.source.format || !Arc::ptr_eq(&self.before.files, &self.made.files);
        let own_images = (other_files || self.from != self.to) && self.has_own_images(&then);
        if own_images && other_files {
            return None;
        }
        let moved =
            if own_images { rebased(Arc::clone(&then), self.from.path.as_deref(), self.to.path.as_deref(), self.to.ufo) } else { Arc::clone(&then) };
        let (mut next, mut changed) = (Font::clone(&moved), false);
        macro_rules! plain {
            ($($part:ident),*) => {$(
                if self.made.$part != self.before.$part && then.$part == self.before.$part {
                    next.$part = self.made.$part.clone();
                    changed = true;
                }
            )*};
        }
        macro_rules! shared {
            ($($part:ident),*) => {$(
                if !Arc::ptr_eq(&self.made.$part, &self.before.$part) && same(&then.$part, &self.before.$part) {
                    next.$part = Arc::clone(&self.made.$part);
                    changed = true;
                }
            )*};
        }
        parts!(plain, shared);
        shared!(scans);
        let glyphs = then.glyphs.as_arcs();
        for (at, was, now) in &self.glyphs {
            let in_place = glyphs.get(*at).is_some_and(|glyph| Arc::ptr_eq(glyph, was) || glyph.name == was.name);
            let found = if in_place { Some(*at) } else { then.glyphs.position(&was.name) };
            let Some(at) = found else { continue };
            if glyphs.get(at).is_some_and(|glyph| same(glyph, was)) {
                next.glyphs.share_at(at, Arc::clone(now));
                changed = true;
            }
        }
        Some(if changed { Arc::new(next) } else { moved })
    }

    /// Whether `font` has images or pages of scans that are not those of the font before the save.
    fn has_own_images(&self, font: &Font) -> bool {
        let own = |(glyph, was): (&Arc<Glyph>, Option<&Arc<Glyph>>)| glyph.layers.iter().any(has_image) && was.is_none_or(|was| was != glyph);
        !same(&font.scans, &self.before.scans) || font.glyphs.changed_since(&self.before.glyphs).any(own)
    }
}

impl History {
    /// Puts what a save made of the document's font into the steps: into all of them, or into none when one can't have it.
    pub fn take_save(&mut self, save: &MadeBySave) -> bool {
        let fonts: Option<Vec<Arc<Font>>> = self.undo.iter().chain(self.redo.iter()).map(|step| save.on(&step.font, step.path.as_deref())).collect();
        let Some(fonts) = fonts else { return false };
        for (step, font) in self.undo.iter_mut().chain(self.redo.iter_mut()).zip(fonts) {
            step.font = font;
            step.path.clone_from(&save.to.path);
        }
        true
    }
}
