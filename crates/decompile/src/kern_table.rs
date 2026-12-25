//! Pair kerning recovered from a compiled font's legacy `kern` table (`open.kerningMostlyPreserved`),
//! for a font that has no GPOS `kern` feature.
//!
//! An export of the opened font writes the pairs to `GPOS` and, for TrueType, to a `kern` table again.
//!
//! Both table layouts are read: Microsoft's (version 0) and Apple's (version 1). Of the subtables
//! only horizontal format 0 ones that add to the advance are: a cross-stream, minimum, variation or
//! vertical subtable, and the class and state-machine formats, are counted in a warning. The values
//! of a pair that several subtables list add up; a Microsoft subtable with the override bit
//! replaces the sum so far instead. The table has no classes, so the document gets glyph pairs.
//!
//! Input is untrusted: at most [`MAX_KERN_PAIRS`] pairs are kept and a damaged subtable is a
//! warning, never a failure.

use std::collections::BTreeMap;

use glyphcraft_model::{KernFirst, Kerning, MasterKerning};
use skrifa::raw::tables::kern::{Subtable, SubtableKind};
use skrifa::raw::types::Tag;
use skrifa::raw::{FontRef, TableProvider};

use crate::gpos_kern::MAX_KERN_PAIRS;

/// Adds the `kern` table's pairs to the left-to-right kerning of `master` (`names` are the glyph
/// names by glyph id). True when at least one subtable was read, so the table counts as read.
pub(crate) fn read(font: &FontRef, names: &[String], master: &str, kerning: &mut Kerning, warnings: &mut Vec<String>) -> bool {
    let Ok(kern) = font.kern() else {
        if font.data_for_tag(Tag::new(b"kern")).is_some() {
            warnings.push("the kern table could not be read".into());
        }
        return false;
    };
    let mut sums: BTreeMap<(u16, u16), i32> = BTreeMap::new();
    let (mut read, mut skipped, mut damaged) = (0usize, 0usize, 0usize);
    let mut capped = false;
    for subtable in kern.subtables() {
        let Ok(subtable) = subtable else {
            damaged += 1;
            continue;
        };
        let (wanted, replace) = match &subtable {
            // Bits: 0 horizontal, 1 minimum, 2 cross-stream, 3 override.
            Subtable::Ot(t) => {
                let c = t.coverage();
                (c & 0b1 != 0 && c & 0b110 == 0, c & 0b1000 != 0)
            }
            Subtable::Aat(_) => (subtable.is_horizontal() && !subtable.is_cross_stream() && !subtable.is_variable(), false),
        };
        if !wanted {
            skipped += 1;
            continue;
        }
        match subtable.kind() {
            Ok(SubtableKind::Format0(t)) => {
                // A cut-off pair array reads as empty, so the count shows the damage.
                if usize::from(t.n_pairs()) != t.pairs().len() {
                    damaged += 1;
                    continue;
                }
                for pair in t.pairs() {
                    let key = (pair.left().to_u16(), pair.right().to_u16());
                    if usize::from(key.0) >= names.len() || usize::from(key.1) >= names.len() {
                        continue;
                    }
                    if !sums.contains_key(&key) && sums.len() >= MAX_KERN_PAIRS {
                        capped = true;
                        continue;
                    }
                    let value = i32::from(pair.value());
                    let slot = sums.entry(key).or_insert(0);
                    *slot = if replace { value } else { slot.saturating_add(value) };
                }
                read += 1;
            }
            Ok(_) => skipped += 1,
            Err(_) => damaged += 1,
        }
    }

    let mut firsts: Vec<KernFirst> = Vec::new();
    let mut current: Option<u16> = None;
    for ((left, right), sum) in sums {
        if sum == 0 {
            continue;
        }
        let (Some(first), Some(second)) = (names.get(usize::from(left)), names.get(usize::from(right))) else { continue };
        if current != Some(left) {
            firsts.push(KernFirst { first: first.clone(), seconds: Vec::new() });
            current = Some(left);
        }
        if let Some(f) = firsts.last_mut() {
            f.seconds.push((second.clone(), f64::from(sum)));
        }
    }
    if !firsts.is_empty() {
        kerning.ltr.0.push(MasterKerning { master: master.to_string(), firsts });
    }
    if skipped > 0 {
        warnings.push(format!(
            "{skipped} kern table {subtables} not read (only horizontal format 0 subtables that add to the advance are)",
            subtables = glyphcraft_model::noun(skipped, "subtable was", "subtables were")
        ));
    }
    if damaged > 0 {
        warnings.push(format!(
            "{damaged} damaged kern table {subtables} skipped",
            subtables = glyphcraft_model::noun(damaged, "subtable was", "subtables were")
        ));
    }
    if capped {
        warnings.push(format!("kern table pairs were read only in part: the table lists more than {MAX_KERN_PAIRS} pairs"));
    }
    read > 0
}

#[cfg(test)]
#[path = "kern_table_tests.rs"]
pub(crate) mod tests;
