//! The fonts from before and after one step. A step keeps the font from before it, and the one after it is what stands beside it in
//! the history: the font of the next step, or the open one. A save changes the open font without a step (the format it is read from,
//! what each master states), so the steps beside it keep their own two: what the save did is then not read as part of them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::Font;

use crate::assets::has_image;
use crate::{History, HistoryEntry, unshared_bytes};

/// A font the document had, and where the document was then ([`crate::DocState::image_base`]).
pub type Kept = (Arc<Font>, Option<PathBuf>);

/// The same, borrowed.
type Beside<'a> = (&'a Arc<Font>, Option<&'a Path>);

fn beside<'a>(entry: Option<&'a HistoryEntry>, now: Beside<'a>) -> Beside<'a> {
    entry.map_or(now, |entry| (&entry.font, entry.path.as_deref()))
}

#[derive(Clone, Debug)]
pub struct OwnFonts {
    pub before: Kept,
    pub after: Kept,
    /// The bytes they hold that the font which took the place of one of them does not share.
    pub approx_bytes: usize,
}

impl OwnFonts {
    /// Those of an entry that takes the step back.
    pub fn reversed(&self) -> Self {
        Self { before: self.after.clone(), after: self.before.clone(), approx_bytes: self.approx_bytes }
    }
}

/// Whether the step from `before` to `after` changed a glyph with an image.
fn changes_images(before: &Font, after: &Font) -> bool {
    let has = |glyph: &glyphcraft_model::Glyph| glyph.layers.iter().any(has_image);
    after.glyphs.changed_since(&before.glyphs).any(|(glyph, was)| has(glyph) || was.is_some_and(|was| has(was)))
}

impl HistoryEntry {
    pub fn set_own(&mut self, own: OwnFonts) {
        self.approx_bytes = self.approx_bytes.saturating_add(own.approx_bytes);
        self.own = Some(Arc::new(own));
    }

    fn starts_from(&self) -> Kept {
        self.own.as_ref().map_or_else(|| (Arc::clone(&self.font), self.path.clone()), |own| own.before.clone())
    }
}

/// How a step beside a font that changes without a step goes on.
enum GoesOn {
    WithOwn(OwnFonts),
    /// As [`HistoryEntry::moved_files`].
    WithFiles,
}

impl History {
    /// `next` is about to take the place of `font` without a step, `now` being the open font before that and `path` where the
    /// document is: the steps that begin or end with `font` keep their own fonts. A step keeps the first ones it got. One that
    /// changed a glyph with an image goes without where the files of images go into the font or out of it
    /// ([`HistoryEntry::moved_files`]): its fonts name them as they were.
    pub fn keep_own_fonts(&mut self, (now, path): Beside, font: &Arc<Font>, next: &Font) {
        let moves_files = font.source.format != next.source.format || *font.files != *next.files;
        let approx_bytes = unshared_bytes(font, next);
        let kept = |entry| beside(entry, (now, path));
        let goes_on = |entry: &HistoryEntry, before: Beside, after: Beside| {
            if !Arc::ptr_eq(before.0, font) && !Arc::ptr_eq(after.0, font) {
                return None;
            }
            let (was, is) = entry.own.as_ref().map_or((before.0, after.0), |own| (&own.before.0, &own.after.0));
            if moves_files && changes_images(was, is) {
                return Some(GoesOn::WithFiles);
            }
            let owned = |(font, path): Beside| (Arc::clone(font), path.map(Path::to_path_buf));
            let keeps = entry.own.is_none() && !entry.moved_files;
            keeps.then(|| GoesOn::WithOwn(OwnFonts { before: owned(before), after: owned(after), approx_bytes }))
        };
        let undo: Vec<_> = self.undo.iter().enumerate().map(|(i, entry)| goes_on(entry, kept(Some(entry)), kept(self.undo.get(i + 1)))).collect();
        // An entry of the redo list keeps the font after it.
        let redo: Vec<_> = self.redo.iter().enumerate().map(|(i, entry)| goes_on(entry, kept(self.redo.get(i + 1)), kept(Some(entry)))).collect();
        for (entry, goes_on) in self.undo.iter_mut().zip(undo).chain(self.redo.iter_mut().zip(redo)) {
            match goes_on {
                Some(GoesOn::WithOwn(own)) => entry.set_own(own),
                Some(GoesOn::WithFiles) => {
                    entry.moved_files = true;
                    let own = entry.own.take().map_or(0, |own| own.approx_bytes);
                    entry.approx_bytes = entry.approx_bytes.saturating_sub(own);
                }
                None => {}
            }
        }
    }
}

/// The own fonts of the one step that `steps` become; none where the font was changed between two of them, or where one of them goes
/// with the files a save moved.
pub(crate) fn of_one(steps: &[HistoryEntry]) -> Option<OwnFonts> {
    let (first, last) = (steps.first()?, steps.last()?);
    let joined = !steps.iter().any(|step| step.moved_files)
        && steps.iter().zip(steps.iter().skip(1)).all(|(step, next)| {
            let after = step.own.as_ref().map(|own| &own.after.0);
            after.is_none_or(|after| Arc::ptr_eq(after, &next.starts_from().0))
        });
    let own = last.own.as_ref().filter(|_| joined)?;
    Some(OwnFonts { before: first.starts_from(), after: own.after.clone(), approx_bytes: own.approx_bytes })
}
