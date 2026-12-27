//! The advance a UFO states for a non-spacing mark.
//!
//! glyphsLib writes the mark's GLIF with the advance 0 and keeps the drawn width in the lib key
//! [`ORIGINAL_WIDTH`]. The model holds the drawn width; the UFO writer and the compiler ask here which
//! layers have the advance 0, so a font exports the same before it is saved and after it is opened.

use glyphcraft_glyphdata::GlyphData;

use crate::plist::Value;
use crate::{Family, Font, Glyph, GlyphInfo, Layer};

/// The key of a GLIF's lib with the drawn width of a mark whose advance is written as 0.
pub const ORIGINAL_WIDTH: &str = "com.schriftgestaltung.Glyphs.originalWidth";

const MARK: &str = "Mark";
const NONSPACING: &str = "Nonspacing";

/// Whether the classification a glyph states, where it states one, is a non-spacing mark's.
pub fn may_be_nonspacing(i: &GlyphInfo) -> bool {
    i.category.as_deref().is_none_or(|c| c == MARK) && i.sub_category.as_deref().is_none_or(|c| c == NONSPACING)
}

fn has_key(l: &Layer) -> bool {
    l.extra.get(Family::Ufo, "lib").and_then(Value::as_dict).is_some_and(|d| d.get(ORIGINAL_WIDTH).is_some())
}

/// Whether the width could be a drawn width beside the advance 0. A key that is user data was not read as one.
fn may_be_drawn(l: &Layer) -> bool {
    l.width > 0.0 && l.info.user_data.get(ORIGINAL_WIDTH).is_none()
}

/// Whether the GLIF `l` was read from states the advance 0 and the drawn width beside it, and `g` may
/// still be a non-spacing mark.
pub fn is_recorded(g: &Glyph, l: &Layer) -> bool {
    may_be_drawn(l) && has_key(l) && may_be_nonspacing(&g.info)
}

/// The key of a layer's [`crate::Extra`] (UFO family) that says its GLIF stated the width of a mark as the advance, in a
/// font whose other marks have [`ORIGINAL_WIDTH`].
const STATED: &str = "statedWidth";

/// How the GLIF files of a font state the advance of non-spacing marks.
#[derive(Debug)]
pub struct MarkWidths {
    /// The advance of a non-spacing mark is 0 where its file did not state another.
    zero: bool,
    /// Without the glyph data only the marks that state their classification are known.
    data: Option<GlyphData>,
}

impl MarkWidths {
    /// The marks follow the UFOs the font was read from: the advance is 0 where one of them has
    /// [`ORIGINAL_WIDTH`]. A font not read from a UFO gets the advance 0 for every non-spacing mark, as
    /// glyphsLib writes it.
    pub fn of(font: &Font) -> Self {
        let from_ufo = font.masters.iter().any(|m| m.extra.get(Family::Ufo, "metainfo.plist").is_some());
        let zero = !from_ufo || font.glyphs.iter().flat_map(|g| &g.layers).any(has_key);
        Self { zero, data: zero.then(GlyphData::new).and_then(Result::ok) }
    }

    /// Whether the UFO written from the font as it is now states the advance 0 for `l`, a layer of `g`.
    pub fn is_zero(&self, g: &Glyph, l: &Layer) -> bool {
        is_recorded(g, l) || self.zero && may_be_drawn(l) && l.extra.get(Family::Ufo, STATED).is_none() && self.is_nonspacing(g)
    }

    /// Notes in `font`, just read from UFOs, the marks that have an advance beside others written as 0. A layer without the
    /// note is a new one, or was empty when it was read.
    pub fn keep_stated(font: &mut Font) {
        let marks = Self::of(font);
        if !marks.zero {
            return;
        }
        for i in 0..font.glyphs.len() {
            let Some(g) = font.glyphs.as_arcs().get(i) else { continue };
            if !g.layers.iter().any(|l| marks.is_zero(g, l) && !is_recorded(g, l)) {
                continue;
            }
            let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
            for l in g.layers.iter_mut().filter(|l| may_be_drawn(l) && !has_key(l)) {
                l.extra.insert(Family::Ufo, STATED, Value::Bool(true));
            }
        }
    }

    /// By the classification the glyph states, and by the built-in glyph data where it states none.
    fn is_nonspacing(&self, g: &Glyph) -> bool {
        if !may_be_nonspacing(&g.info) {
            return false;
        }
        if g.info.category.is_some() && g.info.sub_category.is_some() {
            return true;
        }
        let Some(known) = self.data.as_ref().map(|d| d.lookup(&g.name, &g.unicodes)) else { return false };
        let is = |stated: &Option<String>, given: Option<&str>, wanted: &str| stated.as_deref().or(given) == Some(wanted);
        is(&g.info.category, known.category.as_ref().map(|c| c.value.as_str()), MARK)
            && is(&g.info.sub_category, known.sub_category.as_ref().map(|c| c.value.as_str()), NONSPACING)
    }
}
