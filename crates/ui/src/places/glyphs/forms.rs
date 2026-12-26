//! Joined forms a font has under names of its own. A ready-made set asks for `beh-ar.init`; the font may call that form
//! `uniFE91`, `B.first` or anything else, and only its rules say what it is. So the letter is typed as it joins, and the
//! glyphs the font's rules give are compared with those of its parts typed alone: where they differ, the font has the form.
//!
//! Asked once for each state of the letters and the features, and only for sets of joined scripts the font is made for, so
//! that no other font is built for it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk};
use glyphcraft_engine::ready_letters;
use glyphcraft_model::glyphdata::{Category, Direction, GlyphData, sets};
use glyphcraft_model::{Features, Font};
use glyphcraft_textlayout::strings::{Shown, StringLine};

use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::{Kind, Order};
use crate::shell::line_work::LinesNow;

/// Makes the letter beside it take the form it has within a word.
const JOINER: char = '\u{200D}';
/// What a shaper puts under a mark that has no letter to go on.
const CIRCLE: char = '\u{25CC}';
/// Most lines of one call: far below what the engine takes.
const BATCH: usize = 1_000;

/// A line to be shaped, and how.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Line {
    text: String,
    urdu: bool,
    to_left: bool,
}

/// How a letter without a character is typed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Typed {
    /// One letter; several for letters that are written as one, or marks that are.
    signs: Vec<char>,
    /// It joins the letter before it, and the one after it.
    before: bool,
    after: bool,
    /// It is the form texts in Urdu have.
    urdu: bool,
    to_left: bool,
}

/// `sign` as it stands between the letters it joins.
fn joined(sign: char, before: bool, after: bool) -> String {
    [before.then_some(JOINER), Some(sign), after.then_some(JOINER)].into_iter().flatten().collect()
}

impl Typed {
    /// `None` for a name that says no form of joined letters, and for a part that is not typed by itself, such as the dots
    /// of a letter.
    fn of(font: &Font, data: &GlyphData, name: &str) -> Option<Typed> {
        let (base, suffix) = data.split_suffix(name);
        let (mut before, mut after, mut urdu) = (false, false, false);
        for form in suffix.into_iter().flat_map(|s| s.split('.')) {
            match form {
                "init" => after = true,
                "medi" => (before, after) = (true, true),
                "fina" => before = true,
                "urdu" => urdu = true,
                _ => return None,
            }
        }
        let sign = |name: &str| {
            let own = font.glyph(name).and_then(|g| g.unicodes.first().copied());
            own.or_else(|| data.lookup(name, &[]).unicode.map(|u| u.value)).and_then(char::from_u32)
        };
        let signs: Vec<char> = match sign(base) {
            Some(sign) => vec![sign],
            None => {
                let parts = data.split_ligature(base).unwrap_or_else(|| ready_letters::parts(font, data, base));
                parts.iter().map(|part| sign(part)).collect::<Option<Vec<char>>>()?
            }
        };
        if signs.is_empty() || (signs.len() == 1 && suffix.is_none()) {
            return None;
        }
        Some(Typed { signs, before, after, urdu, to_left: data.lookup(base, &[]).direction.value == Direction::Rtl })
    }

    fn line(&self) -> Line {
        let ends = (self.before.then_some(JOINER), self.after.then_some(JOINER));
        let text = ends.0.into_iter().chain(self.signs.iter().copied()).chain(ends.1).collect();
        Line { text, urdu: self.urdu, to_left: self.to_left }
    }

    /// Its parts, each typed alone: the one letter without what it joins, or each of several with its own joints.
    fn parts(&self, data: &GlyphData) -> Vec<Line> {
        let line = |text: String| Line { text, urdu: false, to_left: self.to_left };
        if let [sign] = self.signs.as_slice() {
            return vec![line(String::from(*sign))];
        }
        let last = self.signs.len().saturating_sub(1);
        let part = |(i, sign): (usize, &char)| {
            // A mark does not join.
            let mark = sets::is_mark(data, u32::from(*sign));
            line(joined(*sign, !mark && (i > 0 || self.before), !mark && (i < last || self.after)))
        };
        self.signs.iter().enumerate().map(part).collect()
    }
}

/// The glyph a font has for a letter without a character.
#[derive(Clone, Debug, PartialEq)]
struct Form {
    glyph: Arc<str>,
    /// It is all there is to the letter: nothing stands beside it, as the dots of a letter may.
    whole: bool,
}

/// What a letter asks: its line and those of its parts.
struct Asked {
    name: String,
    line: Line,
    parts: Vec<Line>,
}

/// The forms found so far.
#[derive(Default)]
pub struct Forms {
    /// The letters, the features and the files these include.
    of: Option<(Rc<Order>, Arc<Features>, u64)>,
    /// What waits for the font to be built.
    asked: Vec<Asked>,
    found: HashMap<String, Form>,
    /// The letters of the sets that are only parts of others and that the font does without.
    parts: HashSet<String>,
}

/// The glyphs of a shaped line without the circle the shaper put there; `None` when the font lacks something of it.
fn glyphs_of(line: &StringLine, circle: Option<&Arc<str>>) -> Option<Vec<Arc<str>>> {
    if line.error.is_some() {
        return None;
    }
    let glyph = |shown: &Shown| match shown {
        Shown::Glyph(name) => Some(Arc::clone(name)),
        Shown::Missing(_) => None,
    };
    let all: Option<Vec<Arc<str>>> = line.glyphs.iter().map(|g| glyph(&g.shown)).collect();
    all.map(|all| all.into_iter().filter(|name| circle != Some(name)).collect())
}

impl Forms {
    /// Whether the letters and the features are those of the last [`Forms::begin`].
    pub fn is_of(&self, doc: &Doc) -> bool {
        self.of.as_ref().is_some_and(|(order, features, includes)| {
            Rc::ptr_eq(order, &doc.order) && Arc::ptr_eq(features, &doc.font.features) && *includes == doc.includes
        })
    }

    /// Makes the next pass begin anew.
    pub fn forget(&mut self) {
        self.of = None;
    }

    /// Whether an answer of the font's rules is still awaited.
    pub fn is_asking(&self) -> bool {
        !self.asked.is_empty()
    }

    /// Notes what to ask for `lacks`, the letters without a character that the font does not have by name. What was found
    /// before stays until the answer is there.
    pub fn begin(&mut self, doc: &Doc, data: &GlyphData, lacks: &[&str]) {
        self.of = Some((Rc::clone(&doc.order), Arc::clone(&doc.font.features), doc.includes));
        self.asked.clear();
        self.parts.clear();
        for name in lacks {
            let Some(typed) = Typed::of(&doc.font, data, name) else {
                let letter = data.lookup(name, &[]).category.is_some_and(|c| c.value == Category::Letter);
                if !letter && data.split_suffix(name).1.is_none() {
                    self.parts.insert((*name).to_string());
                }
                continue;
            };
            if typed.signs.iter().all(|c| doc.letter(*c).is_some()) {
                self.asked.push(Asked { name: (*name).to_string(), line: typed.line(), parts: typed.parts(data) });
            }
        }
        if self.asked.is_empty() {
            self.found.clear();
        }
    }

    /// Asks the font's rules, until they have answered. Returns whether what was found changed.
    pub fn ask(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc) -> bool {
        if self.asked.is_empty() {
            return false;
        }
        let Some(master) = doc.weights.get(doc.start).and_then(|w| w.nearest()) else { return false };
        let place = Place::Master(master.to_string());
        let circle = doc.letter(CIRCLE);
        let mut shaped: HashMap<Line, Vec<Arc<str>>> = HashMap::new();
        for (urdu, to_left) in [(false, true), (false, false), (true, true), (true, false)] {
            let mut seen = HashSet::new();
            let all = self.asked.iter().flat_map(|a| std::iter::once(&a.line).chain(&a.parts));
            let lines: Vec<&Line> = all.filter(|l| (l.urdu, l.to_left) == (urdu, to_left) && seen.insert(*l)).collect();
            for some in lines.chunks(BATCH) {
                let texts = some.iter().map(|l| LineText::Text(l.text.clone())).collect();
                let ask = LinesAsk { locale: urdu.then(|| "ur".to_string()), rtl: Some(to_left), ..LinesAsk::new(texts, place.clone()) };
                match cx.lines(&ask) {
                    Ok(LinesNow::Building) => return false,
                    Ok(LinesNow::Ready(reply)) if reply.passing => return false,
                    Ok(LinesNow::Ready(reply)) if reply.shaped => {
                        let known = some.iter().zip(&reply.lines).filter_map(|(line, got)| Some(((*line).clone(), glyphs_of(got, circle)?)));
                        shaped.extend(known);
                    }
                    // A font whose features cannot be read has the forms it calls by their names.
                    Ok(LinesNow::Ready(_)) | Err(_) => {}
                }
            }
        }
        let mut found = HashMap::new();
        for asked in std::mem::take(&mut self.asked) {
            let parts: Option<Vec<Vec<Arc<str>>>> = asked.parts.iter().map(|p| shaped.get(p).cloned()).collect();
            let (Some(glyphs), Some(parts)) = (shaped.get(&asked.line), parts) else { continue };
            let (mut one, mut other) = (glyphs.clone(), parts.concat());
            one.sort();
            other.sort();
            let mark = |name: &Arc<str>| doc.order.entry(name).is_some_and(|e| e.kind == Kind::Mark);
            // Of a letter and its dots the letter stands for both.
            let Some(glyph) = glyphs.iter().find(|g| !mark(g)).or(glyphs.first()).filter(|_| one != other) else { continue };
            found.insert(asked.name, Form { glyph: Arc::clone(glyph), whole: glyphs.len() == 1 });
        }
        let changed = self.found != found;
        self.found = found;
        changed
    }

    /// The glyph of `font` for the letter `name`.
    pub fn get(&self, font: &Font, name: &str) -> Option<Arc<str>> {
        self.found.get(name).map(|form| &form.glyph).filter(|glyph| font.glyph(glyph).is_some()).cloned()
    }

    /// The letters a single glyph of `font` stands for, with that glyph.
    pub fn whole<'a>(&'a self, font: &'a Font) -> impl Iterator<Item = (&'a String, &'a Arc<str>)> {
        let whole = self.found.iter().filter(move |(_, form)| form.whole && font.glyph(&form.glyph).is_some());
        whole.map(|(name, form)| (name, &form.glyph))
    }

    /// Whether `name` is only a part of other letters, which the font does without.
    pub fn is_spare(&self, name: &str) -> bool {
        self.parts.contains(name)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_form_is_typed_as_it_joins_and_a_part_is_not_typed() {
        let (font, data) = (Font::new("Test"), GlyphData::new().unwrap());
        let typed = |name: &str| {
            let typed = Typed::of(&font, &data, name)?;
            Some((typed.line().text, typed.parts(&data).into_iter().map(|p| p.text).collect::<Vec<String>>()))
        };
        let of = |line: &str, parts: &[&str]| Some((line.to_string(), parts.iter().map(|p| (*p).to_string()).collect::<Vec<String>>()));
        assert_eq!(typed("beh-ar.init"), of("ب\u{200D}", &["ب"]));
        assert_eq!(typed("beh-ar.medi"), of("\u{200D}ب\u{200D}", &["ب"]));
        assert_eq!(typed("alef-ar.fina"), of("\u{200D}ا", &["ا"]));
        assert_eq!(typed("lam_alef-ar"), of("لا", &["ل\u{200D}", "\u{200D}ا"]));
        assert_eq!(typed("dotabove-ar"), None);
        assert_eq!(typed("zero.tf"), None);
        assert!(Typed::of(&font, &data, "beh-ar.init").unwrap().to_left);
        let four = Typed::of(&font, &data, "fourFarsi-ar.urdu").unwrap();
        assert!(four.line().urdu && four.parts(&data).iter().all(|p| !p.urdu), "the Urdu form is compared with the common one");
    }
}
