//! Text Preview's layout of a plain text, shared by the window and the `textPreview.layout` query
//! (rows `textPreview.shaping`, `textPreview.unicodeBidi`, `textPreview.lineBreaking`).
//!
//! [`lay_out`] makes one item per character (characters the font lacks stay as
//! [`Item::Missing`]; the carriage return of a `\r\n` stays one too and takes no room, so the two
//! characters break one line), orders mixed directions by UAX #9, and breaks lines at UAX #14
//! opportunities on the widths [`crate::measure`] shapes when a preview font is given. The lines
//! are then shaped one at a time ([`crate::shape_line_with`]); [`drawn`] lists what a range of
//! lines draws, from the shaped line where there is one: glyphs of the font, and characters the
//! interface font draws in place of the ones the font lacks.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{Direction, KernIndex};

use crate::MAX_PREVIEW_ITEMS;
use crate::bidi::{Embedding, is_strong_rtl};
use crate::layout::{KerningMode, LENGTH_RANGE, Layout, Options, Placed, layout};
use crate::line_shape::ShapedLine;
use crate::linebreak::{Break, opportunities};
use crate::measure::Measure;
use crate::text::{Charmap, Item, Text};

/// How far above the baseline, in ems, the centre of a character the interface font draws sits.
pub const FALLBACK_RAISE: f64 = 0.35;

/// What to lay out and how.
#[derive(Clone, Copy)]
pub struct PreviewText<'a> {
    pub text: &'a str,
    /// Columns top to bottom, in place of horizontal lines.
    pub vertical: bool,
    /// The paragraph direction of horizontal text; `None`: that of the first letter.
    pub rtl: Option<bool>,
    /// Ranges of characters with their own direction.
    pub runs: &'a [Embedding],
    /// Where lines wrap, in font units; kept within [`LENGTH_RANGE`].
    pub line_width: f64,
    /// The kerning index of the font, for the items no preview font measures.
    pub index: Option<&'a KernIndex>,
    /// The preview font lines break on; `None`: the model's widths and kerning.
    pub measure: Option<Measure<'a>>,
}

/// Whether horizontal text runs right to left: `rtl` when given, else whether the first letter
/// of `text` is a strong right-to-left character.
pub fn base_is_rtl(text: &str, rtl: Option<bool>) -> bool {
    rtl.unwrap_or_else(|| text.chars().find(|c| c.is_alphabetic()).is_some_and(is_strong_rtl))
}

/// Lays `what.text` out in `master`: one item per character, kerning on, lines wrapping at
/// `what.line_width` at UAX #14 opportunities, mixed directions ordered by UAX #9 within each line.
pub fn lay_out(font: &Font, master: &str, what: &PreviewText<'_>) -> Result<(Text, Layout), String> {
    let map = Charmap::new(font);
    let mut chars = what.text.chars().peekable();
    let mut items: Vec<Item> = Vec::new();
    while let Some(c) = chars.next() {
        items.push(if c == '\r' && chars.peek() == Some(&'\n') { Item::Missing(c) } else { map.item(c) });
    }
    let mut text = Text::with_limit(MAX_PREVIEW_ITEMS).map_err(|e| e.to_string())?;
    text.insert(0, items).map_err(|e| e.to_string())?;
    let direction = match (what.vertical, base_is_rtl(what.text, what.rtl)) {
        (true, _) => Direction::Vertical,
        (false, true) => Direction::Rtl,
        (false, false) => Direction::Ltr,
    };
    let options = Options {
        direction,
        kerning: KerningMode::Kerning,
        line_width: what.line_width.clamp(*LENGTH_RANGE.start(), *LENGTH_RANGE.end()),
        index: what.index,
        bidi: true,
        embeddings: what.runs,
        break_opportunities: true,
        measure: what.measure,
        ..Options::default()
    };
    let laid = layout(font, master, &text, &options).map_err(|e| e.to_string())?;
    Ok((text, laid))
}

/// Item `i` as drawn: from its shaped line when `shaped` holds that line, else as laid out.
pub fn placed_of<'l>(layout: &'l Layout, shaped: &'l HashMap<usize, Arc<ShapedLine>>, i: usize) -> Option<&'l Placed> {
    let p = layout.placed.get(i)?;
    match (shaped.get(&p.line), layout.lines.get(p.line)) {
        (Some(s), Some(line)) => s.placed.get(i.checked_sub(line.items.start)?),
        _ => Some(p),
    }
}

/// The items of `lines`, from the first item of the first line to the end of the last.
pub fn items_of(layout: &Layout, lines: Range<usize>) -> Range<usize> {
    match (layout.lines.get(lines.start), lines.end.checked_sub(1).and_then(|l| layout.lines.get(l))) {
        (Some(a), Some(b)) if lines.start < lines.end => a.items.start..b.items.end,
        _ => 0..0,
    }
}

/// What a glyph position draws.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A glyph of the font.
    Glyph(Arc<str>),
    /// A character the font lacks, drawn in the interface font.
    Fallback(char),
}

/// One thing drawn: its item, line, origin (layout coordinates, font units, y up) and advance.
/// The glyphs a shaped item becomes after its first one have no advance of their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub item: usize,
    pub line: usize,
    pub source: Source,
    pub x: f64,
    pub y: f64,
    pub advance: f64,
}

impl Drawn {
    /// Where the interface font centres a fallback character: the middle of its advance, raised by
    /// [`FALLBACK_RAISE`] ems in horizontal text.
    pub fn centre(&self, direction: Direction, units_per_em: f64) -> (f64, f64) {
        match direction {
            Direction::Vertical => (self.x + self.advance / 2.0, self.y - self.advance / 2.0),
            Direction::Ltr | Direction::Rtl => (self.x + self.advance / 2.0, self.y + units_per_em * FALLBACK_RAISE),
        }
    }
}

/// What the items of `lines` draw, in text order, stopping after `limit` entries: each glyph
/// (with the extra glyphs a shaped item becomes), and each character the font lacks that is
/// neither a blank nor a control character. Returns the item whose entries would have passed
/// `limit`, where the list stops; `None` when everything is listed.
pub fn drawn(
    text: &Text,
    layout: &Layout,
    shaped: &HashMap<usize, Arc<ShapedLine>>,
    lines: Range<usize>,
    limit: usize,
    out: &mut Vec<Drawn>,
) -> Option<usize> {
    for i in items_of(layout, lines) {
        let Some(p) = placed_of(layout, shaped, i) else { break };
        let more = match (p.glyph.as_ref(), text.items().get(i)) {
            (Some(_), _) => 1 + p.extra.len(),
            (None, Some(Item::Missing(c))) if !c.is_whitespace() && !c.is_control() && !crate::strings::is_ignorable(*c) => 1,
            _ => 0,
        };
        if more == 0 {
            continue;
        }
        if out.len().saturating_add(more) > limit {
            return Some(i);
        }
        match (p.glyph.as_ref(), text.items().get(i)) {
            (Some(name), _) => {
                let line = p.line;
                out.push(Drawn { item: i, line, source: Source::Glyph(name.clone()), x: p.x, y: p.y, advance: p.advance });
                out.extend(p.extra.iter().map(|(name, x, y)| Drawn {
                    item: i,
                    line,
                    source: Source::Glyph(name.clone()),
                    x: *x,
                    y: *y,
                    advance: 0.0,
                }));
            }
            (None, Some(Item::Missing(c))) => {
                out.push(Drawn { item: i, line: p.line, source: Source::Fallback(*c), x: p.x, y: p.y, advance: p.advance })
            }
            _ => {}
        }
    }
    None
}

/// The bidirectional runs of line `line` in text order: each range of items of one level, and
/// the level (odd: right to left).
pub fn runs(layout: &Layout, line: usize) -> Vec<(Range<usize>, u8)> {
    let Some(info) = layout.lines.get(line) else { return Vec::new() };
    let paragraph = u8::from(layout.direction == Direction::Rtl);
    let level = |i: usize| layout.levels.as_ref().and_then(|l| l.get(i).copied()).unwrap_or(paragraph);
    let mut out: Vec<(Range<usize>, u8)> = Vec::new();
    for i in info.items.clone() {
        let l = level(i);
        match out.last_mut() {
            Some((range, at)) if *at == l => range.end = i + 1,
            _ => out.push((i..i + 1, l)),
        }
    }
    out
}

/// Why a line ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnd {
    /// After a hard line break.
    Mandatory,
    /// At a UAX #14 break opportunity.
    Allowed,
    /// Inside a word wider than the line, between two clusters.
    Forced,
    /// The end of the text.
    End,
}

impl LineEnd {
    pub fn name(self) -> &'static str {
        match self {
            LineEnd::Mandatory => "mandatory",
            LineEnd::Allowed => "allowed",
            LineEnd::Forced => "forced",
            LineEnd::End => "end",
        }
    }
}

/// Why each line of `layout` ends, from the break opportunities of `chars` (one per item).
pub fn line_ends(chars: &str, layout: &Layout) -> Vec<LineEnd> {
    let breaks = opportunities(chars.chars());
    let last = layout.lines.len().saturating_sub(1);
    layout
        .lines
        .iter()
        .enumerate()
        .map(|(k, line)| {
            if k == last {
                return LineEnd::End;
            }
            match line.items.end.checked_sub(1).and_then(|i| breaks.get(i)) {
                Some(Break::Mandatory) => LineEnd::Mandatory,
                Some(Break::Allowed) => LineEnd::Allowed,
                Some(Break::Never | Break::Prohibited) | None => LineEnd::Forced,
            }
        })
        .collect()
}
