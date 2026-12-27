//! What a feature changes: a few letters without it and with it.
//!
//! Each feature is tried on two texts, the words one looks at and the font's own characters, a few features per pass. What
//! comes out first is the example. A feature that changes neither is tried on the letters its rules take
//! ([`Effects::by_rules`]). [`Effects`] keeps the examples until the font or the text changes.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Color32, Painter, pos2};
pub use glyphcraft_engine::features::registry::{default_on, optional};
use glyphcraft_model::feature_text::{noted_names, written_name};
use glyphcraft_model::{DEFAULT_LANGUAGE, Features, Font, Localized, Snippet};
use glyphcraft_textlayout::preview::{self, PreviewText};
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::{Layout, Placed, PreviewShaper, Text, shape_line_with, tag};
use serde_json::{Value, json};

use super::lacking;
use super::set::Setting;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::ink::Ink;
use crate::places::shared::order::{Flow, Kind, Order};
use crate::places::shared::store::{Drawn, View};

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
/// Rules of a feature that are read for their letters, and most of them whose letters are tried.
const RULES: usize = 60;
const TRIED: usize = 12;

/// What the feature is called: its registered name, else the tag.
pub fn name(tag: &str) -> &str {
    glyphcraft_engine::features::registry::lookup(tag).map_or(tag, |t| t.name)
}

/// [`name`] in the language of `t`.
pub fn name_in<'a>(t: &'a Tongue, tag: &'a str) -> Cow<'a, str> {
    let name = name(tag);
    if name == tag { Cow::Borrowed(tag) } else { t.name(name) }
}

/// Of the names of one thing the one to show: for every program, else English, else the first.
fn usual(labels: &[Localized]) -> Option<&str> {
    let held = || labels.iter().filter(|label| !label.value.trim().is_empty());
    let of = |tag: &str| held().find(|label| label.language == tag);
    of(DEFAULT_LANGUAGE).or_else(|| of("ENG")).or_else(|| held().next()).map(|label| label.value.trim())
}

/// The name one entry gives its feature: a label, else for a set or a variant the name its notes or its code give it, as
/// the compiler reads them.
pub fn entry_name(entry: &Snippet) -> Option<Cow<'_, str>> {
    if let Some(label) = usual(&entry.labels) {
        return Some(Cow::Borrowed(label));
    }
    let tag = entry.name.trim();
    if !(tag.starts_with("ss") || tag.starts_with("cv")) {
        return None;
    }
    let noted = || entry.labels.is_empty().then(|| written_name(&noted_names(&entry.notes).0.join("\n"))).flatten();
    noted().or_else(|| written_name(&entry.code)).map(Cow::Owned)
}

/// The name `tag` was given in this font.
pub fn own_name<'a>(doc: &'a Doc, tag: &str) -> Option<Cow<'a, str>> {
    named_in(&doc.font.features.features, tag)
}

/// A label of any entry of `tag` goes before a name in notes or code.
fn named_in<'a>(features: &'a [Snippet], tag: &str) -> Option<Cow<'a, str>> {
    let all = || features.iter().filter(|entry| entry.name.trim() == tag);
    // The compiler leaves turned-off code out. A feature with nothing turned on still has its name in its own panel.
    let on = all().any(|entry| !entry.disabled);
    let entries = || all().filter(move |entry| entry.disabled != on);
    let label = entries().find_map(|entry| usual(&entry.labels)).map(Cow::Borrowed);
    label.or_else(|| entries().find_map(entry_name))
}

/// What a feature is called in this font: the name it was given there, else [`name`].
pub fn title(doc: &Doc, tag: &str) -> String {
    own_name(doc, tag).map_or_else(|| name(tag).to_string(), Cow::into_owned)
}

/// [`title`] in the language of `t`: a name the font gives stays.
pub fn title_in(t: &Tongue, doc: &Doc, tag: &str) -> String {
    let title = title(doc, tag);
    if title == name(tag) { name_in(t, tag).into_owned() } else { title }
}

/// A few letters without a feature and with it, in the order they are read. For kerning the pair it moves most, with nothing after it.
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
    /// The rules of the tags before this one were looked at too, where the texts gave no example.
    ruled: usize,
}

#[derive(Default)]
pub struct Effects {
    tried: Option<Tried>,
    /// The letters the rules of a feature take, as words, for the code they were read from and the order, which says what
    /// character each glyph is.
    #[allow(clippy::type_complexity)]
    letters: Option<(Arc<Features>, Rc<Order>, HashMap<String, String>)>,
}

impl Sample {
    /// Whether its letters are read from right to left.
    fn to_left(&self, order: &Order) -> bool {
        self.before.iter().chain(&self.after).any(|name| order.flow(name) == Flow::ToLeft)
    }

    /// The letters of both sides, each as they stand from left to right.
    pub fn standing(&self, order: &Order) -> [Vec<Arc<str>>; 2] {
        let to_left = self.to_left(order);
        [&self.before, &self.after].map(|names| standing(names, to_left, |name| order.flow(name)))
    }
}

/// `names`, given in the order they are read, as they stand from left to right: the other way round in a text from right to
/// left, in which figures and letters read from left to right keep their order.
fn standing(names: &[Arc<str>], to_left: bool, flow: impl Fn(&str) -> Flow) -> Vec<Arc<str>> {
    let mut out = names.to_vec();
    if to_left {
        out.reverse();
        let onward = |name: &Arc<str>| flow(name) == Flow::ToRight;
        for run in out.chunk_by_mut(|a, b| onward(a) && onward(b)) {
            run.reverse();
        }
    }
    out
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
            self.tried = Some(Tried { key, texts, found: Vec::new(), ruled: 0 });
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

    /// Tries the next feature that [`Effects::step`] found no example for on the letters its rules take. `true` while there
    /// may be more of them; `false` until every feature was tried on the texts.
    pub fn by_rules(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let Some(tried) = &self.tried else { return false };
        let end = tried.key.tags.len().min(MAX_FEATURES);
        if tried.found.len() < end {
            return false;
        }
        let next = (tried.ruled..end).find(|at| matches!(tried.found.get(*at), Some(None)));
        let Some((at, name)) = next.and_then(|at| Some((at, tried.key.tags.get(at)?.clone()))) else { return false };
        let view = cx.view.clone();
        let code = &view.doc.font.features;
        if self.letters.as_ref().is_none_or(|(of, order, _)| !Arc::ptr_eq(of, code) || !Rc::ptr_eq(order, &view.doc.order)) {
            self.letters = Some((Arc::clone(code), Rc::clone(&view.doc.order), HashMap::new()));
        }
        let known = self.letters.as_ref().and_then(|(.., letters)| letters.get(&name)).cloned();
        let text = known.unwrap_or_else(|| {
            let ask = json!({ "feature": name, "limit": RULES, "glyphs": 1 });
            letters_of(&view.doc, &cx.query("font.features.rules", &ask).unwrap_or_default())
        });
        if let Some(tried) = &mut self.tried {
            tried.ruled = at + 1;
            let font = &view.doc.font;
            if let Some((laid, layout)) = laid(font, &tried.key.master, &text)
                && let Some(found) = tried.found.get_mut(at)
            {
                *found = example(font, &tried.key.master, &laid, &layout, &tried.key.shaper, &name);
            }
        }
        if let Some((.., letters)) = &mut self.letters {
            letters.insert(name, text);
        }
        true
    }

    /// Whether everything was tried for `tag` and nothing shows what it does.
    pub fn none(&self, tag: &str) -> bool {
        let Some(tried) = &self.tried else { return false };
        let at = tried.key.tags.iter().position(|t| t == tag);
        at.is_some_and(|at| at < tried.ruled && matches!(tried.found.get(at), Some(None)))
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
    let codes = view.doc.order.letters().filter(|e| e.kind != Kind::Mark).filter_map(|e| e.code).filter_map(char::from_u32);
    JOINED.chars().chain(codes.filter(|c| !c.is_control())).take(CHARACTERS).collect()
}

/// The character of a letter, or of the letter it is a form of.
pub fn character(doc: &Doc, name: &str) -> Option<char> {
    let of = |name: &str| doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32).filter(|c| !c.is_control());
    of(name).or_else(|| of(name.split_once('.')?.0))
}

/// The letters the rules in a reply of `font.features.rules` take, with those they stand beside: a word for each rule that
/// can be typed.
fn letters_of(doc: &Doc, reply: &Value) -> String {
    let first = |set: &Value| character(doc, set.get("glyphs")?.as_array()?.first()?.as_str()?);
    let word = |rule: &Value| -> Option<String> {
        let sets = |part: &str| rule.get(part).and_then(Value::as_array).into_iter().flatten();
        sets("input").next()?;
        sets("before").chain(sets("input")).chain(sets("after")).map(first).collect()
    };
    let rules = reply.get("rules").and_then(Value::as_array).into_iter().flatten();
    rules.filter_map(word).take(TRIED).collect::<Vec<_>>().join(" ")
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

/// The room of a letter, in points; one without a picture has that of its sign.
fn room(view: &View, letter: &Drawn, scale: f32) -> f32 {
    let wide = letter.width as f32 * scale;
    if letter.lacks.is_some() { lacking::width(wide, view.em() as f32 * scale) } else { wide }
}

/// How wide `names` stand beside each other, in points.
pub fn width(view: &View, names: &[Arc<str>], scale: f32) -> f32 {
    names.iter().map(|n| room(view, &view.get(n), scale)).sum()
}

/// Draws `names` beside each other from left to right, from `x` on; returns where they end.
pub fn draw(painter: &Painter, view: &View, ink: &Ink, names: &[Arc<str>], (mut x, y): (f32, f32), scale: f32, colour: Color32) -> f32 {
    for name in names {
        let letter = view.get(name);
        if letter.lacks.is_some() {
            lacking::sign(painter, (x, y), letter.width as f32 * scale, view.em() as f32 * scale, colour);
        } else {
            ink.letter(painter, &letter, pos2(x, y), scale, colour);
        }
        x += room(view, &letter, scale);
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(glyph: Option<&str>) -> Placed {
        let glyph = glyph.map(Arc::from);
        Placed { glyph, x: 0.0, y: 0.0, advance: 0.0, offset: 0.0, kern: 0.0, contextual: false, line: 0, extra: Vec::new(), cursive: false }
    }

    #[test]
    fn a_turned_off_entry_names_a_feature_only_when_none_is_on() {
        let entry = |name: &str, disabled| {
            let code = format!("featureNames {{ name \"{name}\"; }};");
            Snippet { name: "ss01".into(), code, disabled, ..Snippet::default() }
        };
        let plain = Snippet { name: "ss01".into(), code: "sub a by a.ss01;".into(), ..Snippet::default() };
        assert_eq!(named_in(&[entry("Off", true), entry("On", false)], "ss01").as_deref(), Some("On"));
        assert_eq!(named_in(&[entry("Off", true), plain], "ss01"), None);
        assert_eq!(named_in(&[entry("Off", true)], "ss01").as_deref(), Some("Off"));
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

    /// Capitals are read from right to left here, small letters and figures from left to right.
    #[test]
    fn letters_read_from_right_to_left_stand_that_way() {
        let flow = |name: &str| match name.chars().next() {
            Some(c) if c.is_uppercase() => Flow::ToLeft,
            Some(c) if c.is_alphanumeric() => Flow::ToRight,
            _ => Flow::Either,
        };
        for (read, stands) in [
            ("", ""),
            ("f f i", "f f i"),
            ("1 2", "1 2"),
            ("A", "A"),
            ("L A", "A L"),
            ("S L A M", "M A L S"),
            ("L - A", "A - L"),
            ("L 1 2", "1 2 L"),
            ("1 2 L", "L 1 2"),
        ] {
            let names: Vec<Arc<str>> = read.split_whitespace().map(Arc::from).collect();
            let to_left = names.iter().any(|name| flow(name) == Flow::ToLeft);
            assert_eq!(standing(&names, to_left, flow).join(" "), stands, "{read}");
        }
    }
}
