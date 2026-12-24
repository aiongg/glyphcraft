//! Short lines shaped by themselves (row `textPreview.layout`, its `lines`): one line per string, without breaks,
//! each output glyph with the item it came from, its place and its advance, and for a mark the glyph that holds it.
//!
//! [`shape_string`] orders the line's runs by UAX #9, splits them by script and shapes them through a preview font.
//! x runs from the line's left end in either direction. A character the font lacks stands as itself with an advance
//! of half an em; a joiner or another default-ignorable character the font lacks still reaches the shaper, which
//! joins the letters beside it and draws nothing.
//!
//! [`hold`] tells which glyph holds a mark from the result: the nearest glyph with an anchor of the mark's name that
//! stands where the mark's own anchor does. That is right for the generated mark attachment and for attachment written
//! in the feature code at the same anchors.

use std::ops::Range;
use std::sync::Arc;

use glyphcraft_shaping::{Direction, FeatureSetting, ShapeRequest, bidi, script};

use crate::bidi::is_strong_rtl;
use crate::shape::PreviewShaper;

/// Characters of one line.
pub const MAX_STRING_ITEMS: usize = 1_000;
/// How far from a mark, in glyphs, the glyph that holds it is looked for.
const MAX_HOLD_DISTANCE: usize = 32;
/// How far apart, in font units, two anchors stand that are one place: both were rounded.
const HOLD_TOLERANCE: f64 = 1.01;
/// The advance of a character the font lacks, in ems.
const MISSING_ADVANCE: f64 = 0.5;

/// One item of a line as the shaper reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The character that reaches the item's glyph: its own, or the private-use one of an unencoded glyph
    /// ([`PreviewShaper::char_of`]).
    Glyph(char),
    /// A character the font lacks.
    Missing(char),
}

/// What a line is shaped with.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub shaper: &'a PreviewShaper,
    /// A language tag, or [`crate::opentype_language`]'s.
    pub language: Option<&'a str>,
    /// Features beyond the shaper's defaults, or turning defaults off.
    pub features: &'a [FeatureSetting],
    /// A glyph's advance now; `None` keeps the font's.
    pub advance: &'a dyn Fn(u16) -> Option<i32>,
    pub units_per_em: f64,
}

/// What stands at a place of the line.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Glyph(Arc<str>),
    /// A character the font lacks.
    Missing(char),
}

/// An anchor by name with its place on its glyph.
pub type AnchorAt = (String, f64, f64);

/// The glyph a mark stands on.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// The holding glyph's index in the line's glyphs.
    pub glyph: usize,
    /// The holder's anchor (`top`, `top_2`) and its place on the holder.
    pub anchor: String,
    pub anchor_at: (f64, f64),
    /// The mark's own anchor (`_top`) and its place on the mark.
    pub mark: String,
    pub mark_at: (f64, f64),
    /// From the holder's origin to the mark's.
    pub offset: (f64, f64),
}

/// One glyph of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct StringGlyph {
    pub shown: Shown,
    /// The first item it came from.
    pub item: usize,
    pub x: f64,
    pub y: f64,
    pub advance: f64,
    pub on: Option<Held>,
}

/// A line's glyphs from left to right.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StringLine {
    pub glyphs: Vec<StringGlyph>,
    pub length: f64,
    pub rtl: bool,
    /// Why some of the line is not shaped.
    pub error: Option<String>,
}

/// Whether a shaper hides the character and lets the letters beside it join across it.
pub fn is_ignorable(c: char) -> bool {
    matches!(u32::from(c), 0xAD | 0x34F | 0x61C | 0x180B..=0x180F | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF | 0xE0100..=0xE01EF)
}

/// Shapes one line; `rtl` is the paragraph's direction, by default that of the first letter. Items past
/// [`MAX_STRING_ITEMS`] are left out.
pub fn shape_string(items: &[Reach], rtl: Option<bool>, look: &Look<'_>) -> StringLine {
    let items = items.get(..items.len().min(MAX_STRING_ITEMS)).unwrap_or(items);
    let mut text = String::new();
    let mut starts: Vec<usize> = Vec::with_capacity(items.len());
    for item in items {
        starts.push(text.len());
        text.push(match item {
            Reach::Glyph(c) | Reach::Missing(c) => *c,
        });
    }
    let private = |c: char| matches!(u32::from(c), 0xF_0000..=0x10_FFFF);
    let rtl = rtl.unwrap_or_else(|| text.chars().find(|c| c.is_alphabetic() && !private(*c)).is_some_and(is_strong_rtl));
    let base = if rtl { Direction::RightToLeft } else { Direction::LeftToRight };
    // A private-use character has no direction of its own: a line with glyphs given by name runs one way.
    let runs: Vec<(Range<usize>, Direction)> = if text.chars().any(private) {
        vec![(0..text.len(), base)]
    } else {
        bidi::paragraph_runs(&text, Some(base)).into_iter().map(|r| (r.range, r.direction)).collect()
    };
    let mut line = StringLine { rtl, ..StringLine::default() };
    for (range, direction) in runs {
        // The parts of the run in the order they read, then as they stand from left to right.
        let mut parts = parts(&text, items, &starts, range);
        if direction == Direction::RightToLeft {
            parts.reverse();
        }
        for part in parts {
            match part {
                Part::Missing(item, c) => {
                    let advance = look.units_per_em * MISSING_ADVANCE;
                    if !c.is_control() {
                        line.glyphs.push(StringGlyph { shown: Shown::Missing(c), item, x: line.length, y: 0.0, advance, on: None });
                        line.length += advance;
                    }
                }
                Part::Text(range, script) => {
                    let Some(slice) = text.get(range.clone()) else { continue };
                    let request = ShapeRequest {
                        text: slice,
                        direction,
                        script: Some(script),
                        language: look.language,
                        features: look.features,
                        advances: Some(look.advance),
                        vertical: None,
                        drop_ignorable: true,
                    };
                    match glyphcraft_shaping::shape(look.shaper.shaping_font(), &request) {
                        Ok(glyphs) => {
                            for g in glyphs {
                                let at = range.start.saturating_add(g.cluster as usize);
                                let item = starts.partition_point(|b| *b <= at).saturating_sub(1);
                                let Some(name) = look.shaper.glyph_name(g.glyph) else { continue };
                                line.glyphs.push(StringGlyph {
                                    shown: Shown::Glyph(Arc::clone(name)),
                                    item,
                                    x: line.length + f64::from(g.x_offset),
                                    y: f64::from(g.y_offset),
                                    advance: f64::from(g.x_advance),
                                    on: None,
                                });
                                line.length += f64::from(g.x_advance);
                            }
                        }
                        Err(e) => {
                            line.error.get_or_insert_with(|| e.to_string());
                        }
                    }
                }
            }
        }
    }
    line
}

enum Part {
    Text(Range<usize>, glyphcraft_shaping::Tag),
    Missing(usize, char),
}

/// The run `range` of `text` in reading order: stretches of one script, and the characters the font lacks.
fn parts(text: &str, items: &[Reach], starts: &[usize], range: Range<usize>) -> Vec<Part> {
    let mut out = Vec::new();
    let mut from = range.start;
    let stretch = |from: usize, to: usize, out: &mut Vec<Part>| {
        let Some(slice) = text.get(from..to) else { return };
        out.extend(script::itemize(slice).into_iter().map(|s| Part::Text(from + s.range.start..from + s.range.end, s.script)));
    };
    for (i, (item, start)) in items.iter().zip(starts).enumerate() {
        if *start < range.start || *start >= range.end {
            continue;
        }
        if let Reach::Missing(c) = item
            && !is_ignorable(*c)
        {
            stretch(from, *start, &mut out);
            out.push(Part::Missing(i, *c));
            from = start.saturating_add(c.len_utf8());
        }
    }
    stretch(from, range.end, &mut out);
    out
}

/// Finds the glyph that holds each mark of `line`, from the anchors of the glyphs.
pub fn hold<'a>(line: &mut StringLine, anchors: &dyn Fn(&str) -> &'a [AnchorAt]) {
    let own: Vec<&[AnchorAt]> = line
        .glyphs
        .iter()
        .map(|g| match &g.shown {
            Shown::Glyph(name) => anchors(name),
            Shown::Missing(_) => &[],
        })
        .collect();
    let found: Vec<Option<Held>> = (0..line.glyphs.len()).map(|i| holder(&line.glyphs, &own, i)).collect();
    for (g, on) in line.glyphs.iter_mut().zip(found) {
        g.on = on;
    }
}

/// The marks of `line` that nothing holds although a glyph near them has an anchor for them: that glyph and the mark.
/// [`hold`] ran before.
pub fn unheld<'a>(line: &'a StringLine, anchors: &dyn Fn(&str) -> &'a [AnchorAt]) -> Vec<(&'a Arc<str>, &'a Arc<str>)> {
    let own: Vec<Option<(&StringGlyph, &Arc<str>, &[AnchorAt])>> = line
        .glyphs
        .iter()
        .map(|g| match &g.shown {
            Shown::Glyph(name) => Some((g, name, anchors(name))),
            Shown::Missing(_) => None,
        })
        .collect();
    let loose = |i: usize| {
        let (mark, name, theirs) = own.get(i).copied().flatten()?;
        let classes: Vec<&str> = theirs.iter().filter_map(|(n, ..)| n.strip_prefix('_')).filter(|c| !c.is_empty()).collect();
        if mark.on.is_some() || classes.is_empty() {
            return None;
        }
        let near = (1..=MAX_HOLD_DISTANCE).flat_map(|d| [i.checked_sub(d), i.checked_add(d)]).flatten();
        let mut bases = near.filter_map(|j| own.get(j).copied().flatten()).filter(|(g, ..)| g.item <= mark.item);
        let (_, base, _) = bases.find(|(_, _, list)| list.iter().any(|(n, ..)| classes.iter().any(|c| offers(n, c))))?;
        Some((base, name))
    };
    (0..own.len()).filter_map(loose).collect()
}

fn holder(glyphs: &[StringGlyph], anchors: &[&[AnchorAt]], i: usize) -> Option<Held> {
    let mark = glyphs.get(i)?;
    let own = anchors.get(i)?;
    if !own.iter().any(|(name, ..)| name.len() > 1 && name.starts_with('_')) {
        return None;
    }
    for distance in 1..=MAX_HOLD_DISTANCE {
        for j in [i.checked_sub(distance), i.checked_add(distance)].into_iter().flatten() {
            let (Some(base), Some(theirs)) = (glyphs.get(j), anchors.get(j)) else { continue };
            // A mark never stands on a glyph that was typed after it.
            if base.item > mark.item {
                continue;
            }
            for (name, mx, my) in own.iter() {
                let Some(class) = name.strip_prefix('_').filter(|c| !c.is_empty()) else { continue };
                let place = |(_, x, y): &&AnchorAt| {
                    let apart = ((base.x + x) - (mark.x + mx)).abs().max(((base.y + y) - (mark.y + my)).abs());
                    apart <= HOLD_TOLERANCE
                };
                let Some((anchor, x, y)) = theirs.iter().filter(|(n, ..)| offers(n, class)).find(place) else { continue };
                return Some(Held {
                    glyph: j,
                    anchor: anchor.clone(),
                    anchor_at: (*x, *y),
                    mark: name.clone(),
                    mark_at: (*mx, *my),
                    offset: (mark.x - base.x, mark.y - base.y),
                });
            }
        }
    }
    None
}

/// Whether the anchor `name` holds marks of `class`: the class itself, or a ligature part's (`top_2`).
fn offers(name: &str, class: &str) -> bool {
    match name.strip_prefix(class) {
        Some("") => true,
        Some(rest) => rest.strip_prefix('_').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    // Tests may index and panic, unlike shipped code (AGENTS.md › Never crash).
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    fn glyph(name: &str, item: usize, x: f64, y: f64) -> StringGlyph {
        StringGlyph { shown: Shown::Glyph(Arc::from(name)), item, x, y, advance: 0.0, on: None }
    }

    /// A right-to-left word stands with its marks before their letter; a second mark stands on the first, and a mark
    /// nothing holds says so.
    #[test]
    fn each_mark_names_the_glyph_and_the_anchors_that_hold_it() {
        let top = |n: &str, x: f64, y: f64| (n.to_string(), x, y);
        let base = vec![top("top_1", 100.0, 500.0), top("top_2", 300.0, 500.0)];
        let mark = vec![top("_top", 50.0, 500.0), top("top", 50.0, 700.0)];
        let mut line = StringLine {
            glyphs: vec![
                glyph("hamza", 2, 250.0, 200.4),
                glyph("fatha", 1, 250.0, 0.0),
                glyph("lam_alef", 0, 0.0, 0.0),
                glyph("fatha", 3, 900.0, 0.0),
            ],
            ..StringLine::default()
        };
        hold(&mut line, &|name| if name == "lam_alef" { &base } else { &mark });
        let on = |i: usize| line.glyphs[i].on.as_ref().map(|h| (h.glyph, h.anchor.as_str(), h.mark.as_str()));
        assert_eq!(on(0), Some((1, "top", "_top")), "the mark on the mark");
        assert_eq!(on(1), Some((2, "top_2", "_top")), "the second part of the ligature");
        assert_eq!(line.glyphs[1].on.as_ref().unwrap().offset, (250.0, 0.0));
        assert_eq!((on(2), on(3)), (None, None));
    }
}
