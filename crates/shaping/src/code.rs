//! The distances a font keeps in its feature code, apart from those the compiler generated from the kerning table and the
//! anchors: the same font without the generated lookups in its features for distances.

use std::collections::HashSet;
use std::sync::Arc;

use read_fonts::TableProvider as _;
use read_fonts::collections::IntSet;
use read_fonts::tables::gpos::{PositionLookupList, PositionSubtables};
use read_fonts::types::GlyphId;

use crate::{ShapingFont, Tag};

const KERN: Tag = Tag::new(b"kern");
const DIST: Tag = Tag::new(b"dist");
const CURS: Tag = Tag::new(b"curs");
/// The features the generated kerning and cursive attachment stand in.
const DISTANCES: [Tag; 4] = [KERN, DIST, CURS, Tag::new(b"vkrn")];

/// A font whose features for distances hold only what its code says. No letter is attached to another by `curs`.
#[derive(Debug)]
pub struct CodeDistances {
    pub font: ShapingFont,
    /// Whether these features still hold anything.
    pub kern: bool,
    pub dist: bool,
    pub curs: bool,
    /// The kerning of the code comes after cursive attachment and moves attached letters; before it, it would be lost.
    pub after_joining: bool,
}

/// What [`without`] found: the bytes and the fields of [`CodeDistances`].
struct Found {
    bytes: Vec<u8>,
    kern: bool,
    dist: bool,
    curs: bool,
    after_joining: bool,
}

impl ShapingFont {
    /// The font with the distances of its code only. `generated`: the `GPOS` lookups that do not come from the code. `None`
    /// when the code has no distances and leaving out the others changes nothing for a text shaped without `kern` and `curs`.
    pub fn code_distances(&self, generated: &[u16]) -> Option<CodeDistances> {
        let Found { bytes, kern, dist, curs, after_joining } = without(self.bytes(), generated)?;
        let font = self.with_bytes(Arc::from(bytes)).ok()?;
        Some(CodeDistances { font, kern, dist, curs, after_joining })
    }
}

fn attaches(lookups: &PositionLookupList<'_>, index: u16) -> bool {
    let lookup = lookups.lookups().get(usize::from(index));
    lookup.and_then(|lookup| lookup.subtables()).is_ok_and(|tables| matches!(tables, PositionSubtables::Cursive(_)))
}

/// Whether one of `from`, or a lookup their rules call, attaches letters. `glyphs`: those of the font; the time grows with the
/// size of this set.
fn reaches_attachment(lookups: &PositionLookupList<'_>, glyphs: &IntSet<GlyphId>, from: impl IntoIterator<Item = u16>) -> bool {
    let mut reached: IntSet<u16> = from.into_iter().collect();
    // A damaged lookup counts as one that does.
    lookups.closure_lookups(glyphs, &mut reached).is_err() || reached.iter().any(|index| attaches(lookups, index))
}

fn without(bytes: &[u8], generated: &[u16]) -> Option<Found> {
    let font = read_fonts::FontRef::new(bytes).ok()?;
    let gpos = font.gpos().ok()?;
    let (features, lookups) = (gpos.feature_list().ok()?, gpos.lookup_list().ok()?);
    let start = font.table_directory().table_records().iter().find(|r| r.tag() == Tag::new(b"GPOS"))?.offset();
    let list = usize::try_from(start).ok()?.checked_add(usize::try_from(gpos.feature_list_offset().to_u32()).ok()?)?;
    let generated: HashSet<u16> = generated.iter().copied().collect();

    // Each feature for distances: its tag, where its table is, and its lookups.
    let mut found: Vec<(Tag, usize, Vec<u16>)> = Vec::new();
    for record in features.feature_records().iter().filter(|r| DISTANCES.contains(&r.feature_tag())) {
        let at = list.checked_add(usize::try_from(record.feature_offset().to_u32()).ok()?)?;
        let feature = record.feature(features.offset_data()).ok()?;
        found.push((record.feature_tag(), at, feature.lookup_list_indices().iter().map(|index| index.get()).collect()));
    }
    let all: HashSet<u16> = found.iter().flat_map(|(.., indices)| indices.iter().copied()).collect();
    let mut own: HashSet<u16> = all.iter().copied().filter(|index| !generated.contains(index) && !attaches(&lookups, *index)).collect();
    let mut glyphs = IntSet::empty();
    glyphs.insert_range(GlyphId::new(0)..=GlyphId::new(u32::from(font.maxp().ok()?.num_glyphs())));
    if reaches_attachment(&lookups, &glyphs, own.iter().copied()) {
        own.retain(|index| !reaches_attachment(&lookups, &glyphs, [*index]));
    }

    let mut out = bytes.to_vec();
    let mut changed = false;
    for (tag, at, indices) in &found {
        let kept: Vec<u16> = indices.iter().copied().filter(|index| own.contains(index)).collect();
        // Without `kern` and `curs` a shaper reads `dist` alone.
        changed |= *tag == DIST && kept.len() != indices.len();
        let words = std::iter::once(u16::try_from(kept.len()).ok()?).chain(kept.iter().copied());
        let table = out.get_mut(at.checked_add(2)?..)?;
        for (place, word) in table.chunks_exact_mut(2).zip(words) {
            place.copy_from_slice(&word.to_be_bytes());
        }
    }
    let of = |tag: Tag| found.iter().filter(move |(t, ..)| *t == tag).flat_map(|(.., indices)| indices.iter().copied());
    let has = |tag: Tag| of(tag).any(|index| own.contains(&index));
    let (kern, dist, curs) = (has(KERN), has(DIST), has(CURS));
    if !(kern || dist || curs || changed) {
        return None;
    }
    let joining = of(CURS).filter(|index| attaches(&lookups, *index)).max();
    let first = of(KERN).filter(|index| own.contains(index)).min();
    Some(Found { bytes: out, kern, dist, curs, after_joining: joining.is_none_or(|joining| first.is_some_and(|first| first > joining)) })
}
