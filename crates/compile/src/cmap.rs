//! The `cmap` table of a compiled font.
//!
//! `write-fonts` builds it for most fonts, but not when its format 4 builder may fail. A format 4 subtable has a
//! 16-bit length, which a font outgrows that maps tens of thousands of ideographs whose glyph ids do not rise with the
//! code points; the builder panics then, and also at a glyph id more than 32,767 above its code point. It can leave
//! U+FFFF to its closing segment, which maps to glyph 0. Such fonts get the subtable with the fewest bytes
//! ([`shortest_segments`]), and only format 12 subtables when that is too long.

use write_fonts::tables::cmap::{Cmap, CmapSubtable, EncodingRecord, PlatformId, SequentialMapGroup};
use write_fonts::types::GlyphId;

use crate::CompileError;

/// Most bytes [`simple_size`] may count for the builder of `write-fonts` to be used. It cuts runs into more segments
/// than that counts, which takes up to half as many bytes again: two thirds of the 65,535 a subtable holds.
const PLAIN: usize = 0xAA00;
/// The most a glyph id may be above its code point for the builder of `write-fonts`.
const MOST_AHEAD: u32 = 0x7FFF;

/// The table for `mappings`, no code point twice.
pub fn table(mut mappings: Vec<(char, GlyphId)>, warnings: &mut Vec<String>) -> Result<Cmap, CompileError> {
    mappings.sort_unstable();
    let bmp: Vec<(u32, u16)> = mappings
        .iter()
        .filter(|(ch, _)| u32::from(*ch) < 0xFFFF)
        .filter_map(|(ch, gid)| Some((u32::from(*ch), u16::try_from(gid.to_u32()).ok()?)))
        .collect();
    // The segment that closes every format 4 subtable is this code point's.
    let closing = mappings.iter().find(|(ch, _)| *ch == '\u{FFFF}').and_then(|(_, gid)| u16::try_from(gid.to_u32()).ok());
    let ahead = bmp.iter().any(|(ch, gid)| u32::from(*gid).saturating_sub(*ch) > MOST_AHEAD);
    if simple_size(&bmp) <= PLAIN && !ahead && closing.is_none() {
        return Cmap::from_mappings(mappings).map_err(|e| CompileError::Table { table: "cmap", message: e.to_string() });
    }
    let four = format_4(&shortest_segments(&bmp), closing.unwrap_or(0));
    if four.is_none() {
        warnings.push(
            "the font maps more characters than a format 4 cmap subtable holds, so it has only format 12 subtables, which some old programs do not read"
                .into(),
        );
    }
    let twelve = (four.is_none() || mappings.iter().any(|(ch, _)| u32::from(*ch) > 0xFFFF)).then(|| format_12(&mappings));
    let mut records = Vec::with_capacity(4);
    for (platform, bmp, full) in [(PlatformId::Unicode, 3, 4), (PlatformId::Windows, 1, 10)] {
        records.extend(four.clone().map(|t| EncodingRecord::new(platform, bmp, t)));
        records.extend(twelve.clone().map(|t| EncodingRecord::new(platform, full, t)));
    }
    Ok(Cmap::new(records))
}

/// The bytes of a format 4 subtable with one segment and one list of glyph ids per run of code points.
fn simple_size(map: &[(u32, u16)]) -> usize {
    let runs = map.chunk_by(|a, b| a.0.checked_add(1) == Some(b.0)).count();
    24 + 8 * runs + 2 * map.len()
}

/// The format 4 subtable of `segments` and of U+FFFF, which maps to the glyph `closing`; `None` when it is too long.
fn format_4(segments: &[Vec<(u32, u16)>], closing: u16) -> Option<CmapSubtable> {
    let count = segments.len() + 1;
    let (mut ends, mut starts, mut deltas, mut offsets, mut ids) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::<u16>::new());
    for (i, segment) in segments.iter().enumerate() {
        let (&(first, gid), &(last, _)) = (segment.first()?, segment.last()?);
        let first = u16::try_from(first).ok()?;
        starts.push(first);
        ends.push(u16::try_from(last).ok()?);
        if segment.iter().zip(gid..=u16::MAX).filter(|((_, g), rising)| g == rising).count() == segment.len() {
            deltas.push(gid.wrapping_sub(first).cast_signed());
            offsets.push(0);
        } else {
            deltas.push(0);
            // Bytes from this offset to the segment's first glyph id.
            offsets.push(u16::try_from(2 * (count - i + ids.len())).ok()?);
            ids.extend(segment.iter().map(|(_, g)| *g));
        }
    }
    starts.push(0xFFFF);
    ends.push(0xFFFF);
    deltas.push(closing.wrapping_add(1).cast_signed());
    offsets.push(0);
    u16::try_from(16 + 8 * count + 2 * ids.len()).ok()?;
    Some(CmapSubtable::format_4(0, ends, starts, deltas, offsets, ids))
}

fn format_12(mappings: &[(char, GlyphId)]) -> CmapSubtable {
    let codes: Vec<(u32, u32)> = mappings.iter().map(|(ch, gid)| (u32::from(*ch), gid.to_u32())).collect();
    let runs = codes.chunk_by(|a, b| a.0.checked_add(1) == Some(b.0) && a.1.checked_add(1) == Some(b.1));
    let groups = runs.filter_map(|run| Some(SequentialMapGroup::new(run.first()?.0, run.last()?.0, run.first()?.1)));
    CmapSubtable::format_12(0, groups.collect())
}

/// `map` cut into the segments whose format 4 subtable is the smallest. A segment takes 8 bytes,
/// and 2 more a code point unless its glyph ids rise with its code points. So a run of code points
/// is cut where a stretch of rising glyph ids is long enough, and segments are joined over small
/// gaps, whose code points map to glyph 0 as those outside every segment do.
pub fn shortest_segments(map: &[(u32, u16)]) -> Vec<Vec<(u32, u16)>> {
    // Stretches whose glyph ids rise with the code points: (first index, length).
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    for (i, &(cp, gid)) in map.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|k| map.get(k));
        let goes_on = before.is_some_and(|&(c, g)| c.checked_add(1) == Some(cp) && g.checked_add(1) == Some(gid));
        match stretches.last_mut() {
            Some((_, len)) if goes_on => *len += 1,
            _ => stretches.push((i, 1)),
        }
    }
    // Per stretch: whether the best way to end in a glyph id array joins the array before it,
    // and whether the best way to end at all is in an array.
    let mut choices: Vec<(bool, bool)> = Vec::with_capacity(stretches.len());
    let (mut in_array, mut best) = (usize::MAX, 0usize);
    for &(first, len) in &stretches {
        let gap = match (first.checked_sub(1).and_then(|k| map.get(k)), map.get(first)) {
            (Some((last, _)), Some((cp, _))) => cp.checked_sub(*last).and_then(|d| usize::try_from(d).ok()).and_then(|d| d.checked_sub(1)),
            _ => None,
        };
        let joined = gap.map_or(usize::MAX, |g| in_array.saturating_add(2 * g).saturating_add(2 * len));
        let opened = best.saturating_add(8).saturating_add(2 * len);
        let rising = best.saturating_add(8);
        in_array = joined.min(opened);
        best = in_array.min(rising);
        choices.push((joined < opened, in_array < rising));
    }
    let mut segments: Vec<Vec<(u32, u16)>> = Vec::new();
    let mut end = stretches.len();
    while let Some(last) = end.checked_sub(1) {
        // Back to the stretch this segment starts with.
        let mut start = last;
        if choices.get(last).is_some_and(|c| c.1) {
            while choices.get(start).is_some_and(|c| c.0) && start > 0 {
                start -= 1;
            }
        }
        let from = stretches.get(start).map_or(0, |s| s.0);
        let to = stretches.get(last).map_or(0, |s| s.0 + s.1);
        let mut segment: Vec<(u32, u16)> = Vec::new();
        for &(cp, gid) in map.get(from..to).unwrap_or_default() {
            if let Some(&(before, _)) = segment.last() {
                segment.extend((before + 1..cp).map(|gap| (gap, 0)));
            }
            segment.push((cp, gid));
        }
        segments.push(segment);
        end = start;
    }
    segments.reverse();
    segments
}

#[cfg(test)]
mod tests {
    use read_fonts::tables::cmap::Cmap as Read;
    use read_fonts::{FontData, FontRead};

    use super::*;

    /// `count` ideographs whose glyph ids rise in stretches of `stretch`.
    fn ideographs(count: u32, stretch: u32) -> Vec<(char, GlyphId)> {
        let place = |i: u32| 1 + (i / stretch) * (stretch + 1) + i % stretch;
        (0..count).filter_map(|i| Some((char::from_u32(0x3400 + i)?, GlyphId::new(place(i))))).collect()
    }

    fn formats_and_lookups(map: &[(char, GlyphId)]) -> (Vec<u16>, Vec<String>) {
        let mut warnings = Vec::new();
        let bytes = write_fonts::dump_table(&table(map.to_vec(), &mut warnings).unwrap()).unwrap();
        let read = Read::read(FontData::new(&bytes)).unwrap();
        assert_eq!(read.map_codepoint(0x20u32), None);
        for record in read.encoding_records() {
            let sub = record.subtable(read.offset_data()).unwrap();
            for (ch, gid) in map {
                let found = match &sub {
                    read_fonts::tables::cmap::CmapSubtable::Format4(t) => t.map_codepoint(*ch),
                    read_fonts::tables::cmap::CmapSubtable::Format12(t) => t.map_codepoint(*ch),
                    _ => None,
                };
                assert_eq!(found, Some(*gid), "{ch:?}");
            }
        }
        (read.encoding_records().iter().map(|r| r.subtable(read.offset_data()).unwrap().format()).collect(), warnings)
    }

    #[test]
    fn a_map_too_large_for_one_segment_a_run_still_fits_format_4() {
        assert_eq!(formats_and_lookups(&ideographs(40_000, 9)), (vec![4, 4], vec![]));
    }

    /// Each once made the builder of `write-fonts` panic: a glyph id far above its code point, alone and beside others, and
    /// runs of 2, 3 and 3 rising glyph ids, which it cuts into a segment each.
    #[test]
    fn maps_the_library_cannot_write_are_written_here() {
        let one = |ch: char, gid: u32| (ch, GlyphId::new(gid));
        assert_eq!(formats_and_lookups(&[one('A', 40_000)]), (vec![4, 4], vec![]));
        let mixed = [one('A', 32_832), one('B', 32_834), one('C', 7), one('\u{4E00}', 65_534), one('\u{FFFE}', 1)];
        assert_eq!(formats_and_lookups(&mixed), (vec![4, 4], vec![]));
        let (mut runs, mut gid, mut code) = (Vec::new(), 1, 0x3400);
        while runs.len() < 21_840 {
            for length in [2, 3, 3] {
                for _ in 0..length {
                    runs.push((char::from_u32(code).unwrap(), GlyphId::new(gid)));
                    (code, gid) = (code + 1, gid + 1);
                }
                gid += 1;
            }
        }
        assert_eq!(formats_and_lookups(&runs), (vec![4, 4], vec![]));
    }

    #[test]
    fn the_last_code_of_the_plane_is_kept() {
        for mut map in [ideographs(40_000, 9), vec![('\u{FFFE}', GlyphId::new(1))], vec![]] {
            map.push(('\u{FFFF}', GlyphId::new(2)));
            assert_eq!(formats_and_lookups(&map), (vec![4, 4], vec![]));
        }
    }

    #[test]
    fn a_map_no_format_4_subtable_holds_gets_format_12_only() {
        // No two glyph ids rise with their code points.
        let falling: Vec<(char, GlyphId)> = (0..40_000).filter_map(|i| Some((char::from_u32(0x3400 + i)?, GlyphId::new(40_000 - i)))).collect();
        let (formats, warnings) = formats_and_lookups(&falling);
        assert_eq!((formats, warnings.len()), (vec![12, 12], 1));
    }
}
