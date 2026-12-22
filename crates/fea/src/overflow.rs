//! Substitution subtables that outgrow their 16-bit offsets, split so that they fit.
//!
//! `write-fonts` moves lookups to extension subtables and splits ligature, pair and mark-to-base
//! subtables, but writes the single, multiple and alternate substitutions of one lookup as one
//! subtable whatever its size, and then fails. The subtables of such a lookup cover each glyph
//! once, so a subtable can be cut at any glyph without changing what the lookup does. (A
//! cursive subtable cannot: both glyphs of a pair must be in the same one.)

use std::ops::Range;

use write_fonts_052::tables::gsub::{AlternateSubstFormat1, Gsub, MultipleSubstFormat1, SingleSubst, SubstitutionLookup};

/// The largest part a subtable is split into: every offset in it is from its start.
const MAX_SUBTABLE: usize = 65_535;
/// The format, the coverage offset and the count, then an empty coverage table.
const SUBTABLE_HEADER: usize = 6 + 4;
/// A glyph's place in the coverage table.
const COVERAGE_ENTRY: usize = 2;
/// The offset to a glyph's sequence or alternate set, and that table's count.
const SEQUENCE_HEADER: usize = 2 + 2;
const GLYPH: usize = 2;

/// `gsub` as bytes, with its subtables split only when it does not fit without that: identical
/// sequences share their bytes, so a subtable can fit that looks too large.
pub(crate) fn dump_gsub(gsub: &mut Gsub) -> Result<Vec<u8>, write_fonts_052::error::Error> {
    write_fonts_052::dump_table(gsub).or_else(|_| {
        split_gsub(gsub);
        write_fonts_052::dump_table(gsub)
    })
}

fn split_gsub(gsub: &mut Gsub) {
    for lookup in &mut gsub.lookup_list.lookups {
        match &mut **lookup {
            SubstitutionLookup::Single(l) => split_all(&mut l.subtables, split_single),
            SubstitutionLookup::Multiple(l) => split_all(&mut l.subtables, split_multiple),
            SubstitutionLookup::Alternate(l) => split_all(&mut l.subtables, split_alternate),
            _ => {}
        }
    }
}

/// Replaces each subtable that `split` cuts by its parts, in place.
fn split_all<M: From<T> + std::ops::Deref<Target = T>, T>(subtables: &mut Vec<M>, split: impl Fn(&T) -> Option<Vec<T>>) {
    let mut out = Vec::with_capacity(subtables.len());
    for subtable in std::mem::take(subtables) {
        match split(&subtable) {
            Some(parts) => out.extend(parts.into_iter().map(M::from)),
            None => out.push(subtable),
        }
    }
    *subtables = out;
}

fn split_single(table: &SingleSubst) -> Option<Vec<SingleSubst>> {
    let SingleSubst::Format2(table) = table else { return None };
    let glyphs: Vec<_> = table.coverage.iter().collect();
    let parts = parts(table.substitute_glyph_ids.iter().map(|_| GLYPH), glyphs.len())?;
    let part = |r: Range<usize>| {
        let coverage = glyphs.get(r.clone())?.iter().copied().collect();
        Some(SingleSubst::format_2(coverage, table.substitute_glyph_ids.get(r)?.to_vec()))
    };
    parts.into_iter().map(part).collect()
}

fn split_multiple(table: &MultipleSubstFormat1) -> Option<Vec<MultipleSubstFormat1>> {
    let glyphs: Vec<_> = table.coverage.iter().collect();
    let parts = parts(table.sequences.iter().map(|s| sequence_size(s.substitute_glyph_ids.len())), glyphs.len())?;
    let part = |r: Range<usize>| {
        let coverage = glyphs.get(r.clone())?.iter().copied().collect();
        Some(MultipleSubstFormat1::new(coverage, table.sequences.get(r)?.iter().map(|s| (**s).clone()).collect()))
    };
    parts.into_iter().map(part).collect()
}

fn split_alternate(table: &AlternateSubstFormat1) -> Option<Vec<AlternateSubstFormat1>> {
    let glyphs: Vec<_> = table.coverage.iter().collect();
    let parts = parts(table.alternate_sets.iter().map(|s| sequence_size(s.alternate_glyph_ids.len())), glyphs.len())?;
    let part = |r: Range<usize>| {
        let coverage = glyphs.get(r.clone())?.iter().copied().collect();
        Some(AlternateSubstFormat1::new(coverage, table.alternate_sets.get(r)?.iter().map(|s| (**s).clone()).collect()))
    };
    parts.into_iter().map(part).collect()
}

fn sequence_size(glyphs: usize) -> usize {
    glyphs.saturating_mul(GLYPH).saturating_add(COVERAGE_ENTRY + SEQUENCE_HEADER)
}

/// The runs of entries that fit a subtable each, from the bytes each entry takes; `None` when
/// they all fit one, or when there is not one entry for each of the `glyphs` covered.
fn parts(sizes: impl ExactSizeIterator<Item = usize>, glyphs: usize) -> Option<Vec<Range<usize>>> {
    let count = sizes.len();
    if count != glyphs {
        return None;
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut total = SUBTABLE_HEADER;
    for (i, size) in sizes.enumerate() {
        if i > start && total.saturating_add(size) > MAX_SUBTABLE {
            out.push(start..i);
            start = i;
            total = SUBTABLE_HEADER;
        }
        total = total.saturating_add(size);
    }
    if out.is_empty() {
        return None;
    }
    out.push(start..count);
    Some(out)
}
