//! Shaped widths for line breaking (rows `textPreview.lineBreaking`, `textPreview.shaping`):
//! before Text Preview breaks its lines, every item is measured through the full preview font,
//! so kerning, mark positioning and substitutions decide where a line ends.
//!
//! The text is shaped in segments: a run of items of one bidirectional level is cut after each
//! break opportunity ([`crate::linebreak`]) and after [`MAX_SEGMENT_CHARS`] characters (between
//! clusters where it can). Each segment is shaped in its level's direction with the script's
//! default features, and its widths are kept in a [`WidthCache`] by its text, so a word that
//! comes back is shaped once. A cluster's advance goes to its first item; the other items of the
//! cluster are marked as joined to it, and a line never breaks before them.
//!
//! Vertical text is measured top to bottom with the features [`crate::shape_line`] shapes its
//! columns with, on the vertical advances and with the compiled vertical kerning.
//!
//! Context across a break opportunity is not seen: a kerning pair or a contextual substitution
//! between a space and the next word does not change the widths lines break on. The line itself
//! is then shaped whole ([`crate::shape_line`]).
//!
//! Items the preview font cannot reach (a line break, a missing character, a glyph added since
//! the font was built) end a segment and keep the layout's own advance. A shaping error leaves
//! its segment with the layout's advances, and the first message is kept.

use std::collections::HashMap;
use std::sync::Mutex;

use glyphcraft_model::Font;
use glyphcraft_shaping::{Direction as ShapeDirection, FeatureSetting, ShapeRequest, VerticalMetrics};
use glyphcraft_spacing::kerning::Direction;

use crate::line_shape::vertical_features;
use crate::linebreak::Break;
use crate::live::Live;
use crate::shape::PreviewShaper;
use crate::text::Item;

/// Characters in one shaped segment. A longer run without a break opportunity is cut there, at
/// a cluster boundary when one comes within as many characters again.
pub const MAX_SEGMENT_CHARS: usize = 128;
/// Segments a [`WidthCache`] keeps; when it is full it starts over.
pub const MAX_CACHED_SEGMENTS: usize = 65_536;

/// What Text Preview measures its items with before it breaks lines.
#[derive(Clone, Copy, Debug)]
pub struct Measure<'a> {
    pub shaper: &'a PreviewShaper,
    /// Holds widths shaped with `features` and `language` only: others need a cache of their own.
    pub cache: &'a WidthCache,
    /// Features switched on or off beyond the script's defaults, as [`crate::shape_line_with`] takes them.
    pub features: &'a [FeatureSetting],
    /// The language of the text: a BCP 47 tag, or [`crate::opentype_language`]'s.
    pub language: Option<&'a str>,
}

/// One character of a shaped segment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Width {
    advance: f32,
    /// The character belongs to the cluster of the character before it.
    joined: bool,
}

/// Widths by text: left to right, right to left, top to bottom.
type WidthMaps = [HashMap<Box<str>, Box<[Width]>>; 3];

/// Shaped segment widths by direction and text. It holds for one preview font and one state of
/// the model's advances: the caller starts a new one when either changes.
#[derive(Debug, Default)]
pub struct WidthCache {
    /// Left to right, right to left, top to bottom.
    maps: Mutex<WidthMaps>,
}

impl WidthCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The segments it holds.
    pub fn len(&self) -> usize {
        self.maps.lock().map_or(0, |maps| maps.iter().map(HashMap::len).sum())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The measures of a text's items.
pub(crate) struct Measured {
    /// The shaped advance of each item; `None` where the layout keeps its own.
    pub advances: Vec<Option<f32>>,
    /// The item belongs to the cluster of the item before it.
    pub joined: Vec<bool>,
    pub error: Option<String>,
}

/// The segment being collected: consecutive items from `first`, one character each.
struct Segment {
    text: String,
    first: usize,
    count: usize,
    direction: ShapeDirection,
    /// It holds a letter the font lacks.
    lacking: bool,
}

/// What every segment is shaped with.
struct With<'a> {
    shaper: &'a PreviewShaper,
    live: &'a Live<'a>,
    /// The features beyond the shaper's defaults.
    features: &'a [FeatureSetting],
    language: Option<&'a str>,
}

/// Measures `items` in `master`, laid out in `direction`. `levels` holds the bidirectional level
/// of every item of horizontal text (`None`: all at the paragraph's); `breaks` the opportunity
/// after every item.
pub(crate) fn measure(
    font: &Font,
    master: &str,
    items: &[Item],
    levels: Option<&[u8]>,
    direction: Direction,
    breaks: &[Break],
    m: &Measure<'_>,
) -> Measured {
    let n = items.len();
    let mut out = Measured { advances: vec![None; n], joined: vec![false; n], error: None };
    let live = Live::new(font, master, m.shaper);
    let mut features = if direction == Direction::Vertical { vertical_features(m.shaper) } else { Vec::new() };
    features.extend_from_slice(m.features);
    let with = With { shaper: m.shaper, live: &live, features: &features, language: m.language };
    let paragraph = u8::from(direction == Direction::Rtl);
    let direction_of = |i: usize| match direction {
        Direction::Vertical => ShapeDirection::TopToBottom,
        _ if levels.and_then(|l| l.get(i)).map_or(paragraph, |l| *l) % 2 == 1 => ShapeDirection::RightToLeft,
        _ => ShapeDirection::LeftToRight,
    };
    // A poisoned lock only costs the cache.
    let mut guard = m.cache.maps.lock().ok();
    let mut maps = guard.as_deref_mut();
    let mut seg = Segment { text: String::new(), first: 0, count: 0, direction: direction_of(0), lacking: false };
    for i in 0..n {
        let c = match items.get(i) {
            Some(Item::Glyph { name, typed }) => m.shaper.char_of(font, name, *typed),
            // Letters join to one the font lacks.
            Some(Item::Missing(c)) => Some(*c),
            _ => None,
        };
        let Some(c) = c else {
            flush(&mut seg, &with, maps.as_deref_mut(), &mut out);
            continue;
        };
        let here = direction_of(i);
        let inside_cluster = i.checked_sub(1).and_then(|p| breaks.get(p)) == Some(&Break::Never);
        let full = seg.count >= MAX_SEGMENT_CHARS && (!inside_cluster || seg.count >= 2 * MAX_SEGMENT_CHARS);
        if seg.count > 0 && (here != seg.direction || full) {
            flush(&mut seg, &with, maps.as_deref_mut(), &mut out);
        }
        if seg.count == 0 {
            seg.first = i;
            seg.direction = here;
        }
        seg.text.push(c);
        seg.count += 1;
        seg.lacking |= is_lacking(items.get(i));
        if matches!(breaks.get(i), Some(Break::Allowed | Break::Mandatory)) {
            flush(&mut seg, &with, maps.as_deref_mut(), &mut out);
        }
    }
    flush(&mut seg, &with, maps, &mut out);
    // A letter the font lacks keeps the room the layout gives it.
    for (item, (advance, joined)) in items.iter().zip(out.advances.iter_mut().zip(&mut out.joined)) {
        if is_lacking(Some(item)) {
            (*advance, *joined) = (None, false);
        }
    }
    out
}

fn is_lacking(item: Option<&Item>) -> bool {
    matches!(item, Some(Item::Missing(c)) if !crate::strings::is_ignorable(*c))
}

/// The cache map of a direction.
fn slot(direction: ShapeDirection) -> usize {
    match direction {
        ShapeDirection::LeftToRight => 0,
        ShapeDirection::RightToLeft => 1,
        ShapeDirection::TopToBottom | ShapeDirection::BottomToTop => 2,
    }
}

/// Measures the segment, from the cache when it holds it, into `out`, and empties it.
fn flush(seg: &mut Segment, with: &With<'_>, maps: Option<&mut WidthMaps>, out: &mut Measured) {
    if seg.count == 0 {
        return;
    }
    let map = maps.and_then(|maps| maps.get_mut(slot(seg.direction)));
    let shaped;
    let widths: &[Width] = match map {
        Some(map) => {
            if !map.contains_key(seg.text.as_str()) {
                match shape_segment(with, seg) {
                    Ok(w) => {
                        if map.len() >= MAX_CACHED_SEGMENTS {
                            map.clear();
                        }
                        map.insert(Box::from(seg.text.as_str()), w);
                    }
                    Err(e) => {
                        out.error.get_or_insert(e);
                    }
                }
            }
            map.get(seg.text.as_str()).map_or(&[], |w| &**w)
        }
        None => match shape_segment(with, seg) {
            Ok(w) => {
                shaped = w;
                &shaped
            }
            Err(e) => {
                out.error.get_or_insert(e);
                &[]
            }
        },
    };
    for (k, w) in widths.iter().enumerate().take(seg.count) {
        if let (Some(a), Some(j)) = (out.advances.get_mut(seg.first + k), out.joined.get_mut(seg.first + k)) {
            *a = Some(w.advance);
            *j = w.joined;
        }
    }
    seg.text.clear();
    seg.count = 0;
    seg.lacking = false;
}

/// The width of every character of the segment shaped in one direction: each cluster's advance on its
/// first character (its vertical advance, in vertical text).
fn shape_segment(with: &With<'_>, seg: &Segment) -> Result<Box<[Width]>, String> {
    let (text, direction) = (seg.text.as_str(), seg.direction);
    let starts: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let mut widths = vec![Width { advance: 0.0, joined: true }; starts.len()];
    let vertical = !direction.is_horizontal();
    let live_advance = |gid: u16| with.live.advance(gid);
    let live_vertical = |gid: u16| with.live.vertical(gid);
    for script in glyphcraft_shaping::script::itemize(text) {
        let Some(slice) = text.get(script.range.clone()) else { continue };
        let request = ShapeRequest {
            text: slice,
            direction,
            script: Some(script.script),
            language: with.language,
            features: with.features,
            advances: Some(&live_advance),
            vertical: vertical.then_some(&live_vertical as &dyn Fn(u16) -> Option<VerticalMetrics>),
            drop_ignorable: false,
            by_character: false,
        };
        let glyphs = glyphcraft_shaping::shape(with.shaper.shaping_font(), &request).map_err(|e| e.to_string())?;
        // The width of the font's own sign for a missing letter does not count.
        for g in glyphs.into_iter().filter(|g| g.glyph != 0 || !seg.lacking) {
            let at = script.range.start + g.cluster as usize;
            let k = starts.partition_point(|b| *b <= at).saturating_sub(1);
            if let Some(w) = widths.get_mut(k) {
                // A vertical run's advances point down.
                w.advance += if vertical { -(g.y_advance as f32) } else { g.x_advance as f32 };
                w.joined = false;
            }
        }
    }
    if let Some(w) = widths.first_mut() {
        w.joined = false;
    }
    Ok(widths.into_boxed_slice())
}
