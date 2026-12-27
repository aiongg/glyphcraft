//! A text set in the font with its features, as an application sets it.
//!
//! The features work through a preview font of each drawing ([`FontSlot`]), which is built beside the window's work: until
//! the first one is there the letters stand by their own widths and kerning. A weight between drawings is set in each
//! drawing it is made of, on the same lines, and the places of the letters are blended as the letters are.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_textlayout::preview::{self, Drawn, PreviewText, Source};
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::{Direction, Layout, Measure, PreviewShaper, Text, WidthCache, shape_line_with};

use crate::app::models::text_preview::shaping::{FontKey, FontSlot};
use crate::places::PlaceCx;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;

/// Most drawings that have a preview font, and most of them built at the same time.
const MAX_MASTERS: usize = 24;
const AT_ONCE: usize = 2;
/// How soon to look again for a font that waits for its turn, in seconds.
const TURN: f64 = 0.05;
/// The least part of a drawing in a weight that counts.
const LEAST: f64 = 1e-4;
/// A line that does not wrap is this long, in font units.
const ENDLESS: f64 = 1_000_000.0;
/// Most letters one line draws.
const MAX_LINE: usize = 20_000;

/// The preview fonts of one document's drawings.
#[derive(Default)]
pub struct Shapers {
    doc: u64,
    slots: Vec<Kept>,
}

struct Kept {
    master: String,
    /// It is built of the finished font ([`View::finished`]), whose letters and anchors are others than those of the document.
    finished: bool,
    slot: FontSlot,
    /// The last one that could be built: while the code has an error the rules work as they did.
    last: Option<Arc<PreviewShaper>>,
    /// The time of the last pass that set with it.
    used: f64,
}

/// The place of the one used longest ago, of those the pass at `now` has not set with.
fn longest_unused(used: impl Iterator<Item = f64>, now: f64) -> Option<usize> {
    used.enumerate().filter(|(_, at)| *at < now).min_by(|(_, a), (_, b)| a.total_cmp(b)).map(|(i, _)| i)
}

/// What a text at a weight is set with.
#[derive(Clone, Default)]
pub struct Setting {
    /// The weight, of the row or beside it.
    pub weight: Weight,
    /// The drawing the lines are broken in: the one nearest to the weight.
    pub master: String,
    /// The preview fonts of the drawings the weight is made of, with their parts.
    pub by: Vec<(String, f64, Arc<PreviewShaper>)>,
    /// Every drawing of the weight has its preview font.
    pub whole: bool,
    /// Why the features do not work, or work as they last did.
    pub error: Option<String>,
    /// Seconds until something may have changed.
    pub wake: Option<f64>,
}

impl Setting {
    /// Whether a text set with `other` stands as with this one.
    pub fn same(&self, other: &Setting) -> bool {
        let pairs = || self.by.iter().zip(&other.by);
        self.weight == other.weight
            && self.master == other.master
            && self.whole == other.whole
            && self.by.len() == other.by.len()
            && pairs().all(|(a, b)| a.0 == b.0 && a.1 == b.1 && Arc::ptr_eq(&a.2, &b.2))
    }

    /// The preview font of the drawing the lines are broken in.
    pub fn shaper(&self) -> Option<&Arc<PreviewShaper>> {
        self.by.iter().find(|(id, ..)| *id == self.master).map(|(.., shaper)| shaper)
    }
}

impl Shapers {
    /// What the weight at a place of the row is set with now. Asks for the preview fonts it lacks.
    pub fn of(&mut self, cx: &mut PlaceCx<'_>, weight: usize) -> Setting {
        let doc = Rc::clone(&cx.view.doc);
        doc.weights.get(weight).map(|weight| self.at(cx, weight)).unwrap_or_default()
    }

    /// The same for a weight that need not stand in the row.
    pub fn at(&mut self, cx: &mut PlaceCx<'_>, at: &Weight) -> Setting {
        let doc = Rc::clone(&cx.view.doc);
        let mut out = Setting { weight: at.clone(), ..Setting::default() };
        let Some(nearest) = at.nearest() else { return out };
        out.master = nearest.to_string();
        if self.doc != doc.id {
            *self = Shapers { doc: doc.id, slots: Vec::new() };
        }
        let mut masters: Vec<(String, f64)> = at.blend.iter().filter(|(_, part)| part.abs() > LEAST).cloned().collect();
        masters.sort_by_key(|(id, _)| *id != out.master);
        let now = cx.now();
        let own = cx.drawing.as_ref().filter(|drawing| !Arc::ptr_eq(&drawing.doc.font, &doc.font)).map(|_| &doc.font);
        let finished = own.is_some();
        let app = cx.old_window();
        out.whole = true;
        for (id, part) in masters {
            let is_it = |k: &Kept| k.master == id && k.finished == finished;
            if !self.slots.iter().any(is_it) {
                // A master that is gone or has not been set for a while makes room.
                if self.slots.len() >= MAX_MASTERS
                    && let Some(oldest) = longest_unused(self.slots.iter().map(|k| k.used), now)
                {
                    self.slots.remove(oldest);
                }
                let building: usize = self.slots.iter_mut().map(|k| usize::from(k.slot.still_building())).sum();
                if building >= AT_ONCE {
                    out.wake = sooner(out.wake, Some(TURN));
                }
                if building >= AT_ONCE || self.slots.len() >= MAX_MASTERS {
                    out.whole = false;
                    continue;
                }
                self.slots.push(Kept { master: id.clone(), finished, slot: FontSlot::default(), last: None, used: now });
            }
            let Some(kept) = self.slots.iter_mut().find(|k| is_it(k)) else { continue };
            kept.used = now;
            let key: FontKey = (doc.id, doc.revision, id.clone(), doc.includes);
            let (shaper, wake) = kept.slot.step(&key, now, &app.session, &app.host, own);
            out.wake = sooner(out.wake, wake);
            if let Some(shaper) = shaper {
                kept.last = Some(shaper);
            } else if out.error.is_none() {
                out.error = kept.slot.error(&key).map(str::to_string);
            }
            match &kept.last {
                Some(shaper) => out.by.push((id, part, Arc::clone(shaper))),
                None => out.whole = false,
            }
        }
        out
    }
}

/// The earlier of two times, of those there are.
pub fn sooner(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// A letter of a set line.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    /// The glyph, or the character the font lacks.
    pub source: Source,
    /// The character of the text it began with.
    pub item: usize,
    /// Its origin from the left end of the room and from the baseline, in font units with y up.
    pub x: f64,
    pub y: f64,
    pub advance: f64,
}

#[derive(Clone, Debug, Default)]
pub struct SetLine {
    pub letters: Vec<Letter>,
    /// The characters of the line.
    pub text: String,
}

impl SetLine {
    /// Where its letters begin and end.
    pub fn span(&self) -> (f64, f64) {
        let start = self.letters.iter().map(|l| l.x).fold(f64::INFINITY, f64::min);
        let end = self.letters.iter().map(|l| l.x + l.advance).fold(f64::NEG_INFINITY, f64::max);
        if start < end { (start, end) } else { (0.0, 0.0) }
    }
}

/// The room a text stands in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Font units across.
    pub width: f64,
    /// Whether lines break at its end.
    pub wraps: bool,
}

/// Sets `text` at the weight of `setting`. `cache` belongs to this setting and these features; use a new one after a
/// change. A text from right to left stands at the right end of the room.
pub fn set(view: &View, setting: &Setting, cache: &WidthCache, text: &str, room: Room, features: &[FeatureSetting]) -> Vec<SetLine> {
    let font: &Font = &view.doc.font;
    if setting.master.is_empty() || text.is_empty() || !room.width.is_finite() {
        return Vec::new();
    }
    let shaper = setting.shaper();
    let what = PreviewText {
        text,
        vertical: false,
        rtl: None,
        runs: &[],
        line_width: if room.wraps { room.width } else { ENDLESS },
        index: view.doc.kerning.as_deref(),
        measure: shaper.map(|shaper| Measure { shaper: shaper.as_ref(), cache, features, language: None }),
    };
    let Ok((laid, layout)) = preview::lay_out(font, &setting.master, &what) else { return Vec::new() };
    let chars: Vec<char> = text.chars().collect();
    let shift = if layout.direction == Direction::Rtl { room.width } else { 0.0 };
    let mut lines = Vec::with_capacity(layout.lines.len());
    for (l, line) in layout.lines.iter().enumerate() {
        let by = |master: &str, shaper: Option<&PreviewShaper>| placed(font, master, &laid, &layout, l, shaper, features);
        let mut letters = by(&setting.master, shaper.map(|s| s.as_ref()));
        if setting.whole && setting.by.len() > 1 {
            let each: Vec<(f64, Vec<Drawn>)> = setting.by.iter().map(|(id, part, s)| (*part, by(id, Some(s.as_ref())))).collect();
            blend(&mut letters, &each);
        }
        let letters = letters
            .into_iter()
            .map(|d| Letter { source: d.source, item: d.item, x: d.x + shift, y: d.y - line.baseline, advance: d.advance })
            .collect();
        let text = chars.iter().skip(line.items.start).take(line.items.len()).filter(|c| !c.is_control()).collect();
        lines.push(SetLine { letters, text });
    }
    lines
}

/// What line `l` draws in one drawing.
fn placed(
    font: &Font,
    master: &str,
    text: &Text,
    layout: &Layout,
    l: usize,
    shaper: Option<&PreviewShaper>,
    features: &[FeatureSetting],
) -> Vec<Drawn> {
    let mut shaped = HashMap::new();
    if let Some(line) = shaper.and_then(|s| shape_line_with(font, master, text, layout, l, s, features)) {
        shaped.insert(l, Arc::new(line));
    }
    let mut out = Vec::new();
    let _ = preview::drawn(text, layout, &shaped, l..l + 1, MAX_LINE, &mut out);
    out
}

/// Puts `letters` where the drawings of `each` put them, by their parts. Where the drawings do not have the same glyphs the
/// letters stay as they are.
fn blend(letters: &mut [Drawn], each: &[(f64, Vec<Drawn>)]) {
    let alike = |other: &Vec<Drawn>| other.len() == letters.len() && other.iter().zip(letters.iter()).all(|(a, b)| a.source == b.source);
    if !each.iter().all(|(_, other)| alike(other)) {
        return;
    }
    for (i, letter) in letters.iter_mut().enumerate() {
        let sum = |of: fn(&Drawn) -> f64| each.iter().filter_map(|(part, other)| other.get(i).map(|d| of(d) * part)).sum::<f64>();
        letter.x = sum(|d| d.x);
        letter.y = sum(|d| d.y);
        letter.advance = sum(|d| d.advance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_master_makes_room_that_this_pass_does_not_set_with() {
        for (used, out) in [(&[3.0, 1.0, 2.0][..], Some(1)), (&[5.0, 4.0, 5.0], Some(1)), (&[5.0, 5.0], None)] {
            assert_eq!(longest_unused(used.iter().copied(), 5.0), out, "{used:?}");
        }
    }

    fn drawn(name: &str, x: f64) -> Drawn {
        Drawn { item: 0, line: 0, source: Source::Glyph(name.into()), x, y: 0.0, advance: 10.0 * x }
    }

    #[test]
    fn letters_stand_between_the_drawings_unless_those_have_other_glyphs() {
        let mut letters = vec![drawn("a", 0.0), drawn("b", 100.0)];
        let each = [(0.25, letters.clone()), (0.75, vec![drawn("a", 0.0), drawn("b", 200.0)])];
        blend(&mut letters, &each);
        assert_eq!((letters[1].x, letters[1].advance), (175.0, 1750.0));
        let before = letters.clone();
        blend(&mut letters, &[(0.5, vec![drawn("a_b", 0.0)]), (0.5, before.clone())]);
        assert_eq!(letters, before);
    }
}
