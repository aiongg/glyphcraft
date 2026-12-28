//! Whether a font is monospaced, as its advance widths show it. The checks of the monospace flags and of the spaces, the repair and the
//! export of a font that doesn't state them ask [`monospaced`], and so does the opening of a compiled font, which states only what
//! an export would not find by itself.

use std::collections::{BTreeMap, BTreeSet};

/// How many letters a font has before their widths alone say that it means to have equal ones: a new font gives every
/// letter the same width, and figures or small caps of a few letters often share one.
pub const WIDTHS_FROM: usize = 27;
/// The part of the ASCII characters a font has when they decide, and the part of their glyphs that shares one width.
const MOST: f64 = 0.8;
/// The printable ASCII characters, the space included.
const ASCII: std::ops::Range<u32> = 0x20..0x7F;
/// The PANOSE digits of a monospaced font whose source has none: Latin text, monospaced proportion.
pub const PANOSE: [u8; 10] = [2, 0, 0, 9, 0, 0, 0, 0, 0, 0];
/// Characters that are narrow, and wide, in every font that isn't monospaced.
const NARROW: [char; 4] = ['i', 'I', 'l', '.'];
const WIDE: [char; 3] = ['m', 'M', 'W'];

/// Whether the font is monospaced; `None` when it has too few letters to tell. `advances` has every glyph's advance width,
/// `chars` the font's code points with the numbers of their glyphs, and `is_mark` knows the combining marks.
///
/// A narrow letter and a wide one of different widths settle it: the font is not. In a font with at least 80% of the ASCII
/// characters, 80% of their glyphs share one width (FontBakery's rule), so that a few glyphs may have another one. In any
/// other font the printable characters, marks left out, have at most two widths; a font that has no such character (icons
/// in the private-use area) is judged by all its glyphs. Glyphs without a width never count.
pub fn monospaced(advances: &[u16], chars: impl IntoIterator<Item = (u32, usize)>, is_mark: impl Fn(usize) -> bool) -> Option<bool> {
    let width = |glyph: usize| advances.get(glyph).copied().filter(|w| *w > 0);
    let mut ascii: BTreeMap<u32, usize> = BTreeMap::new();
    let mut widths: BTreeSet<u16> = BTreeSet::new();
    let mut count = 0usize;
    for (c, glyph) in chars {
        if ASCII.contains(&c) {
            ascii.entry(c).or_insert(glyph);
        }
        if printable(c)
            && let Some(w) = width(glyph)
            && !is_mark(glyph)
        {
            note(&mut widths, &mut count, w);
        }
    }
    let first = |letters: &[char]| letters.iter().find_map(|c| width(*ascii.get(&u32::from(*c))?));
    let alike = first(&NARROW).zip(first(&WIDE)).map(|(narrow, wide)| narrow == wide);
    if alike == Some(false) {
        return Some(false);
    }
    if ascii.len() as f64 > MOST * ASCII.len() as f64 {
        let glyphs: BTreeSet<usize> = ascii.into_values().collect();
        let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
        for w in glyphs.into_iter().filter_map(width) {
            *counts.entry(w).or_default() += 1;
        }
        let (all, most) = (counts.values().sum::<usize>(), counts.values().copied().max().unwrap_or(0));
        return Some(most > 0 && most as f64 >= all as f64 * MOST);
    }
    if widths.is_empty() {
        advances.iter().filter(|w| **w > 0).for_each(|w| note(&mut widths, &mut count, *w));
    }
    if widths.len() > 2 {
        return Some(false);
    }
    (alike == Some(true) || count >= WIDTHS_FROM).then_some(true)
}

/// Counts a width. That there are more than two is all anybody asks of `widths`, so it keeps no more than three.
fn note(widths: &mut BTreeSet<u16>, count: &mut usize, w: u16) {
    *count += 1;
    if widths.len() <= 2 {
        widths.insert(w);
    }
}

/// Whether `c` is a character one sees or a space, outside of the private-use areas.
fn printable(c: u32) -> bool {
    let control = c < 0x20 || (0x7F..=0x9F).contains(&c);
    let separator = c == 0x2028 || c == 0x2029;
    let format = matches!(c, 0xAD | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0xFEFF);
    let private = (0xE000..=0xF8FF).contains(&c) || c >= 0xF_0000;
    !(control || separator || format || private)
}
