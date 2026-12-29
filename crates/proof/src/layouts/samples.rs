//! One row for each feature: its name and tag, then a few of the glyphs it changes, before and
//! after. A feature that changes nothing that shows on its own has no row.

use std::collections::HashSet;

use super::features::{Rule, rules_by_tag};
use super::spot::Glyphs;
use crate::font::{El, Face};
use crate::page::{self, Anchor, Document, GlyphStyle, Ink, Item};
use crate::shape::Shaper;
use crate::{ProofError, ProofOptions};

/// Glyph size when none is given, in points.
const SIZE: f64 = 24.0;
/// Most examples of one feature in its row.
const EXAMPLES: usize = 6;
/// Most rules of one feature looked at for examples.
const TRIED: usize = 200;
/// Most glyphs on one side of an example.
const LONG: usize = 8;
/// The room of the names, of the arrow and of the count, in points.
const NAMES: f64 = 112.0;
const ARROW: f64 = 28.0;
const MORE: f64 = 36.0;

/// One glyph of an example: its index in the document and its place in font units from the start
/// of the example, y up.
type Piece = (usize, f64, f64);

#[derive(Default)]
struct Side {
    pieces: Vec<Piece>,
    /// Font units across.
    wide: f64,
}

impl Side {
    /// Adds a glyph moved by `shift`, and `extra` to the advance after it.
    fn push(&mut self, doc: &Document, index: usize, shift: [f64; 2], extra: f64) {
        self.pieces.push((index, self.wide + shift[0], shift[1]));
        self.wide += doc.glyphs.get(index).map_or(0.0, |g| g.outline.advance) + extra;
    }

    /// Whether the two draw the same.
    fn same(&self, other: &Side, doc: &Document) -> bool {
        let drawn = |side: &Side| -> Vec<(Vec<El>, f64, f64)> {
            side.pieces.iter().filter_map(|(i, x, y)| doc.glyphs.get(*i).map(|g| (g.outline.els.clone(), *x, *y))).collect()
        };
        (self.wide - other.wide).abs() < 0.5 && drawn(self) == drawn(other)
    }
}

struct Maker<'a, 'f> {
    face: &'a Face<'f>,
    shaper: Shaper,
    glyphs: Glyphs,
}

impl Maker<'_, '_> {
    fn side(&mut self, doc: &mut Document, gids: &[u32]) -> Result<Side, ProofError> {
        let mut side = Side::default();
        for &gid in gids.iter().take(LONG) {
            let index = self.glyphs.get(self.face, doc, gid)?;
            side.push(doc, index, [0.0, 0.0], 0.0);
        }
        Ok(side)
    }

    /// The glyphs of a text shaped with the feature off or on.
    fn shaped(&mut self, doc: &mut Document, text: &str, tag: [u8; 4], on: u32) -> Result<Option<Side>, ProofError> {
        let Some(placed) = self.shaper.line_with(text, &[(tag, on)], None) else { return Ok(None) };
        let mut side = Side::default();
        for g in placed.into_iter().take(LONG) {
            let index = self.glyphs.get(self.face, doc, g.gid)?;
            let own = doc.glyphs.get(index).map_or(0.0, |s| s.outline.advance);
            side.push(doc, index, [g.dx, g.dy], g.advance - own);
        }
        Ok(Some(side))
    }

    /// What `rule` of feature `tag` changes, before and after; `None` when it can't be shown.
    fn example(&mut self, doc: &mut Document, tag: [u8; 4], rule: &Rule) -> Result<Option<(Side, Side)>, ProofError> {
        let [sx, sy] = self.face.scale;
        let pair = match rule {
            Rule::Sub { input, output } => {
                if output.is_empty() {
                    return Ok(None);
                }
                (self.side(doc, input)?, self.side(doc, output)?)
            }
            Rule::Single { glyph, value } => {
                let index = self.glyphs.get(self.face, doc, *glyph)?;
                let mut after = Side::default();
                after.push(doc, index, [value[0] * sx, value[1] * sy], value[2] * sx);
                (self.side(doc, &[*glyph])?, after)
            }
            Rule::Pair { first, second, value } => {
                let before = self.side(doc, &[*first, *second])?;
                let (a, b) = (self.glyphs.get(self.face, doc, *first)?, self.glyphs.get(self.face, doc, *second)?);
                let mut after = Side::default();
                after.push(doc, a, [0.0, 0.0], value * sx);
                after.push(doc, b, [0.0, 0.0], 0.0);
                (before, after)
            }
            Rule::Attach { base, mark, base_anchor, mark_anchor, .. } => {
                let before = self.side(doc, &[*base, *mark])?;
                let (b, m) = (self.glyphs.get(self.face, doc, *base)?, self.glyphs.get(self.face, doc, *mark)?);
                let mut after = Side::default();
                after.push(doc, b, [0.0, 0.0], 0.0);
                let shift = [(base_anchor[0] - mark_anchor[0]) * sx - after.wide, (base_anchor[1] - mark_anchor[1]) * sy];
                let advance = doc.glyphs.get(m).map_or(0.0, |g| g.outline.advance);
                after.push(doc, m, shift, -advance);
                (before, after)
            }
            Rule::Context { backtrack, input, lookahead, .. } => {
                let text: Option<String> = backtrack
                    .iter()
                    .chain(input)
                    .chain(lookahead)
                    .map(|g| self.face.unicode(*g).and_then(char::from_u32).filter(|c| !c.is_control()))
                    .collect();
                let Some(text) = text else { return Ok(None) };
                let (Some(before), Some(after)) = (self.shaped(doc, &text, tag, 0)?, self.shaped(doc, &text, tag, 1)?) else {
                    return Ok(None);
                };
                (before, after)
            }
            Rule::Cursive { .. } => return Ok(None),
        };
        Ok((!pair.0.same(&pair.1, doc)).then_some(pair))
    }
}

/// The glyphs a rule reads, which tell two rules apart.
fn read_by(rule: &Rule) -> Vec<u32> {
    match rule {
        Rule::Sub { input, .. } => input.clone(),
        Rule::Single { glyph, .. } | Rule::Cursive { glyph, .. } => vec![*glyph],
        Rule::Pair { first, second, .. } => vec![*first, *second],
        Rule::Context { backtrack, input, lookahead, .. } => backtrack.iter().chain(input).chain(lookahead).copied().collect(),
        Rule::Attach { base, mark, .. } => vec![*base, *mark],
    }
}

pub(crate) fn sheet(face: &Face<'_>, doc: &mut Document, options: &ProofOptions, names: &[([u8; 4], String)], size: f64) -> Result<(), ProofError> {
    let size = if size > 0.0 { size } else { SIZE };
    let [x0, y0, w, h] = page::content(options.page_size);
    let scale = size / face.upem;
    let side_room = ((w - NAMES - ARROW) / 2.0).max(size);
    let row = size * 1.8;
    let gap = size * 0.45;
    let mut maker = Maker { face, shaper: Shaper::new(face, options, false), glyphs: Glyphs::new(doc) };
    let mut items: Vec<Item> = Vec::new();
    let mut top = y0;
    let mut rows = 0usize;
    for (tag, mut rules) in rules_by_tag(face) {
        let mut seen = HashSet::new();
        rules.retain(|r| seen.insert(read_by(r)));
        // Letters one can type come first, and the strongest adjustments.
        rules.sort_by_cached_key(|r| {
            let gids = read_by(r);
            let typed = gids.iter().all(|g| face.unicode(*g).is_some());
            let strength = if let Rule::Pair { value, .. } = r { -(value.abs() as i64) } else { 0 };
            (!typed, strength, gids)
        });
        let total = rules.len();
        let mut shown: Vec<(Side, Side)> = Vec::new();
        let (mut before_used, mut after_used) = (0.0, 0.0);
        for rule in rules.iter().take(TRIED) {
            let Some((before, after)) = maker.example(doc, tag, rule)? else { continue };
            let (b, a) = (before.wide * scale, after.wide * scale);
            let space = if shown.is_empty() { 0.0 } else { gap };
            let fits = before_used + space + b <= side_room && after_used + space + a <= side_room - MORE;
            if !fits && !shown.is_empty() {
                continue;
            }
            before_used += space + b;
            after_used += space + a;
            shown.push((before, after));
            if shown.len() >= EXAMPLES {
                break;
            }
        }
        if shown.is_empty() {
            continue;
        }
        if top + row > y0 + h && top > y0 {
            page::new_page(doc, options.page_size)?.items = std::mem::take(&mut items);
            top = y0;
        }
        rows += 1;
        let baseline = top + row * 0.64;
        let word = String::from_utf8_lossy(&tag).trim_end().to_string();
        let name = names.iter().find(|(t, _)| *t == tag).map_or(word.clone(), |(_, n)| n.clone());
        items.push(Item::Label { x: x0, y: top + row * 0.45, size: 9.0, text: page::fit_text(&name, 24), anchor: Anchor::Start, ink: Ink::Text });
        items.push(Item::Label { x: x0, y: top + row * 0.45 + 11.0, size: 8.0, text: word, anchor: Anchor::Start, ink: Ink::Faint });
        let draw = |side: &Side, x: f64, items: &mut Vec<Item>| {
            for &(glyph, at_x, at_y) in &side.pieces {
                let (x, y) = (x + at_x * scale, baseline - at_y * scale);
                items.push(Item::Glyph { glyph, x, y, scale, style: GlyphStyle::Filled, primary: true });
            }
        };
        let mut x = x0 + NAMES;
        for (before, _) in &shown {
            draw(before, x, &mut items);
            x += before.wide * scale + gap;
        }
        let tip = [x0 + NAMES + side_room + ARROW * 0.7, baseline - size * 0.25];
        for from in [[tip[0] - ARROW * 0.45, tip[1]], [tip[0] - 4.0, tip[1] - 3.0], [tip[0] - 4.0, tip[1] + 3.0]] {
            items.push(Item::Line { from, to: tip, ink: Ink::Faint });
        }
        let mut x = x0 + NAMES + side_room + ARROW;
        for (_, after) in &shown {
            draw(after, x, &mut items);
            x += after.wide * scale + gap;
        }
        if total > shown.len() {
            let text = format!("+{}", total - shown.len());
            items.push(Item::Label { x: x0 + w, y: baseline, size: 9.0, text, anchor: Anchor::End, ink: Ink::Faint });
        }
        top += row;
        items.push(Item::Line { from: [x0, top], to: [x0 + w, top], ink: Ink::Guide });
    }
    if rows == 0 {
        return Err(ProofError::BadOptions("no feature changes what is shown".into()));
    }
    page::new_page(doc, options.page_size)?.items = items;
    Ok(())
}
