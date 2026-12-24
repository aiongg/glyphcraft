//! What a feature changes: a few letters without it and with it.
//!
//! Each feature is tried on two texts, the words one looks at and the font's own characters, a few features per pass. What
//! comes out first is the example. [`Effects`] keeps them until the font or the text changes.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use egui::{Color32, Painter, pos2};
use glyphcraft_model::Font;
use glyphcraft_textlayout::preview::{self, PreviewText};
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::{Layout, Placed, PreviewShaper, Text, shape_line_with, tag};

use super::set::Setting;
use crate::places::shared::ink::Ink;
use crate::places::shared::order::Kind;
use crate::places::shared::store::View;

/// Features that are on unless one switches them off.
pub const ON: [&str; 4] = ["calt", "clig", "kern", "liga"];
/// How a script is written, and what applications ask for by themselves: nothing a reader switches.
const NEEDED: &str = "ccmp locl init medi fina med2 fin2 fin3 isol rlig rclt rvrn mset stch nukt akhn rphf rkrf pref blwf abvf half pstf \
    vatu cjct pres abvs blws psts haln ljmo vjmo tjmo mark mkmk abvm blwm dist curs aalt rtlm rtla ltra ltrm vert vrt2 vkrn size";
/// Pairs and groups that fonts join.
const JOINED: &str = " fi fl ff ffi ffl fb fh fj fk ft tt ct st sp Th 1/2 3/4 1st 2a -> 10:20 (H) H-H ";
/// Most characters of each text, and how wide a line of them is, in font units.
const CHARACTERS: usize = 3_000;
const LINE: f64 = 60_000.0;
/// Most letters of an example, on each side.
const SHOWN: usize = 4;
/// Features tried in one pass.
const PER_PASS: usize = 2;
/// Most features tried at all.
const MAX_FEATURES: usize = 200;

/// Whether a reader switches `tag`.
pub fn optional(tag: &str) -> bool {
    !NEEDED.split_whitespace().any(|t| t == tag)
}

/// What the feature is called: its registered name, else the tag.
pub fn name(tag: &str) -> &str {
    glyphcraft_engine::features::registry::lookup(tag).map_or(tag, |t| t.name)
}

/// A few letters without a feature and with it. For kerning the pair it moves most, with nothing after it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub before: Vec<Arc<str>>,
    pub after: Vec<Arc<str>>,
    /// It is from the words one looks at.
    pub here: bool,
}

/// What the features were tried with.
#[derive(Clone)]
struct Key {
    doc: (u64, u64),
    master: String,
    shaper: Arc<PreviewShaper>,
    text: String,
    tags: Vec<String>,
}

struct Tried {
    key: Key,
    /// The words one looks at, and the font's characters.
    texts: Vec<(Text, Layout)>,
    /// An answer for each of the first tags.
    found: Vec<Option<Sample>>,
}

#[derive(Default)]
pub struct Effects {
    tried: Option<Tried>,
}

impl Effects {
    /// Tries the next of `tags` on `text`. `true` while there are more to try.
    pub fn step(&mut self, view: &View, setting: &Setting, text: &str, tags: &[String]) -> bool {
        // Without a preview font the last examples stay.
        let Some(shaper) = setting.shaper() else { return false };
        let doc = (view.doc.id, view.doc.revision);
        let same = self.tried.as_ref().is_some_and(|t| {
            t.key.doc == doc && t.key.master == setting.master && Arc::ptr_eq(&t.key.shaper, shaper) && t.key.text == text && t.key.tags == tags
        });
        if !same {
            let key = Key { doc, master: setting.master.clone(), shaper: Arc::clone(shaper), text: text.to_string(), tags: tags.to_vec() };
            let texts = [words_of(text), characters(view)].iter().filter_map(|t| laid(&view.doc.font, &setting.master, t)).collect();
            self.tried = Some(Tried { key, texts, found: Vec::new() });
        }
        let Some(tried) = &mut self.tried else { return false };
        let end = tried.key.tags.len().min(MAX_FEATURES);
        for _ in 0..PER_PASS {
            let Some(name) = tried.key.tags.get(tried.found.len()).filter(|_| tried.found.len() < end) else { break };
            let mut sample = None;
            for (i, (text, layout)) in tried.texts.iter().enumerate() {
                sample = example(&view.doc.font, &tried.key.master, text, layout, &tried.key.shaper, name);
                if let Some(sample) = &mut sample {
                    // The first text is the page's, unless that one could not be laid out.
                    sample.here = i == 0 && tried.texts.len() > 1;
                    break;
                }
            }
            tried.found.push(sample);
        }
        tried.found.len() < end
    }

    /// The example of `tag`; `None` while there is none.
    pub fn of(&self, tag: &str) -> Option<&Sample> {
        let tried = self.tried.as_ref()?;
        let at = tried.key.tags.iter().position(|t| t == tag)?;
        tried.found.get(at)?.as_ref()
    }
}

/// Every word of `text` once.
fn words_of(text: &str) -> String {
    let mut seen = HashSet::new();
    let mut out = String::new();
    let mut count = 0usize;
    for word in text.split_whitespace() {
        count += word.chars().count() + 1;
        if count > CHARACTERS {
            break;
        }
        if seen.insert(word) {
            out.push_str(word);
            out.push(' ');
        }
    }
    out
}

/// What fonts join, then the font's own characters.
fn characters(view: &View) -> String {
    let codes = view.doc.order.entries.iter().filter(|e| e.kind != Kind::Mark).filter_map(|e| e.code).filter_map(char::from_u32);
    JOINED.chars().chain(codes.filter(|c| !c.is_control())).take(CHARACTERS).collect()
}

fn laid(font: &Font, master: &str, text: &str) -> Option<(Text, Layout)> {
    if text.trim().is_empty() {
        return None;
    }
    let what = PreviewText { text, vertical: false, rtl: None, runs: &[], line_width: LINE, index: None, measure: None };
    preview::lay_out(font, master, &what).ok()
}

/// The first letters of `text` that `name` changes.
fn example(font: &Font, master: &str, text: &Text, layout: &Layout, shaper: &PreviewShaper, name: &str) -> Option<Sample> {
    let tag = tag(name)?;
    let kern = name == "kern";
    // The pair kerning moves most.
    let mut most: Option<(f64, Sample)> = None;
    for l in 0..layout.lines.len() {
        let with = |on: bool| shape_line_with(font, master, text, layout, l, shaper, &[FeatureSetting::global(tag, on)]);
        let (Some(off), Some(on)) = (with(false), with(true)) else { continue };
        if !kern {
            if let Some(at) = changed(&off.placed, &on.placed) {
                let sample = Sample { before: names(&off.placed, at.clone()), after: names(&on.placed, at), here: false };
                if !sample.before.is_empty() && !sample.after.is_empty() {
                    return Some(sample);
                }
            }
            continue;
        }
        for (i, (a, b)) in off.placed.iter().zip(&on.placed).enumerate() {
            let moved = (a.advance - b.advance).abs();
            if moved > most.as_ref().map_or(0.5, |(m, _)| *m) {
                let before = names(&off.placed, i..i.saturating_add(2));
                if before.len() == 2 {
                    most = Some((moved, Sample { before, after: Vec::new(), here: false }));
                }
            }
        }
    }
    most.map(|(_, sample)| sample)
}

/// The first run of items whose glyphs differ.
fn changed(off: &[Placed], on: &[Placed]) -> Option<Range<usize>> {
    let differs = |i: usize| match (off.get(i), on.get(i)) {
        (Some(a), Some(b)) => a.glyph != b.glyph || a.extra.len() != b.extra.len() || a.extra.iter().zip(&b.extra).any(|(x, y)| x.0 != y.0),
        _ => false,
    };
    let start = (0..off.len()).find(|i| differs(*i))?;
    let end = (start..off.len()).take_while(|i| differs(*i)).take(SHOWN).last()? + 1;
    Some(start..end)
}

/// The glyphs of the items at `at`.
fn names(placed: &[Placed], at: Range<usize>) -> Vec<Arc<str>> {
    let items = placed.iter().skip(at.start).take(at.len());
    items.flat_map(|p| p.glyph.iter().chain(p.extra.iter().map(|(name, ..)| name))).take(SHOWN).cloned().collect()
}

/// How wide `names` stand beside each other, in points.
pub fn width(view: &View, names: &[Arc<str>], scale: f32) -> f32 {
    names.iter().map(|n| view.get(n).width as f32 * scale).sum()
}

/// Draws `names` beside each other from `x` on; returns where they end.
pub fn draw(painter: &Painter, view: &View, ink: &Ink, names: &[Arc<str>], (mut x, y): (f32, f32), scale: f32, colour: Color32) -> f32 {
    for name in names {
        let letter = view.get(name);
        ink.letter(painter, &letter, pos2(x, y), scale, colour);
        x += letter.width as f32 * scale;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(glyph: Option<&str>) -> Placed {
        let glyph = glyph.map(Arc::from);
        Placed { glyph, x: 0.0, y: 0.0, advance: 0.0, offset: 0.0, kern: 0.0, line: 0, extra: Vec::new(), cursive: false }
    }

    /// A ligature stands at its first letter and leaves the others empty.
    #[test]
    fn a_ligature_is_shown_with_all_the_letters_it_joins() {
        let off = ["o", "f", "f", "i", "c"].map(|n| placed(Some(n)));
        let on = [Some("o"), Some("f_f_i"), None, None, Some("c")].map(placed);
        let at = changed(&off, &on).unwrap();
        assert_eq!(names(&off, at.clone()).join(" "), "f f i");
        assert_eq!(names(&on, at).join(" "), "f_f_i");
        assert_eq!(changed(&off, &off), None);
    }
}
