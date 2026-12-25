//! The letters in the order lists show them: by kind, the plain ones first, the accented ones beside their base.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::glyphdata::GlyphData;
pub use glyphcraft_model::glyphdata::is_blank as blank;
use glyphcraft_model::{Font, Glyph, PropsCache, Shape};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_textlayout::bidi::is_strong_rtl;

use super::scripts::is_drawn;

/// The kinds of letters, in the order the list shows them. In a font with more letters without case than capitals or
/// small ones, those stand first: they are what it is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Upper,
    Lower,
    Letter,
    Figure,
    Punctuation,
    Symbol,
    /// Nothing is drawn for it: a space, a joiner, a sign that steers a text. It has a width all the same.
    Blank,
    UpperAccented,
    LowerAccented,
    Alternate,
    Mark,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Upper,
        Kind::Lower,
        Kind::Letter,
        Kind::Figure,
        Kind::Punctuation,
        Kind::Symbol,
        Kind::Blank,
        Kind::UpperAccented,
        Kind::LowerAccented,
        Kind::Alternate,
        Kind::Mark,
        Kind::Other,
    ];

    /// The kind without its accents: what decides which letters stand beside it.
    pub fn plain(self) -> Kind {
        match self {
            Kind::UpperAccented => Kind::Upper,
            Kind::LowerAccented => Kind::Lower,
            other => other,
        }
    }
}

/// The kind of a glyph that the glyph data counts among the separators. With the spaces and joiners stand signs there that
/// are drawn, such as the Arabic number sign.
pub fn separator(code: Option<u32>) -> Kind {
    if code.is_none_or(blank) { Kind::Blank } else { Kind::Symbol }
}

/// Which way a letter is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    /// A sign: it goes with the letters beside it.
    #[default]
    Either,
    /// From left to right: letters of most scripts, and the figures of all.
    ToRight,
    /// From right to left: Hebrew, Arabic and the scripts like them.
    ToLeft,
}

impl Flow {
    fn of(c: char) -> Flow {
        if is_strong_rtl(c) {
            Flow::ToLeft
        } else if c.is_alphanumeric() {
            Flow::ToRight
        } else {
            Flow::Either
        }
    }
}

/// Two letters that stand side by side, in the order they are read, and the direction whose kerning applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reads<'n> {
    pub direction: Direction,
    pub first: &'n str,
    pub second: &'n str,
}

/// What a list needs to know of a glyph.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: Arc<str>,
    pub kind: Kind,
    /// The letter it is made of, for one made of parts; itself otherwise.
    pub base: Arc<str>,
    /// Its first code point.
    pub code: Option<u32>,
    /// The other code points that lead to it.
    pub more: Box<[u32]>,
    pub flow: Flow,
}

impl Entry {
    /// Whether `code` is one of the glyph's code points.
    pub fn has(&self, code: u32) -> bool {
        self.code == Some(code) || self.more.contains(&code)
    }
}

/// The font's letters, sorted.
#[derive(Clone, Debug, Default)]
pub struct Order {
    /// Every glyph a list shows, in list order.
    pub entries: Vec<Entry>,
    /// The place of each name in `entries`.
    pub at: HashMap<Arc<str>, usize>,
    /// The kinds the font has, with their places in `entries`.
    pub sections: Vec<(Kind, std::ops::Range<usize>)>,
    /// The letters made of each base, in list order.
    pub family: HashMap<Arc<str>, Vec<Arc<str>>>,
    /// The letters each one is a part of, alone or beside outlines, by their places in `entries`.
    part_of: HashMap<Arc<str>, Vec<usize>>,
    /// Some letter is read from right to left.
    pub to_left: bool,
    /// What Unicode calls each of `entries`, in small letters with a space before every word (` hebrew letter alef`), a
    /// form by the name of its letter. Empty where it has no name.
    called: Vec<String>,
}

/// What [`Order::find`] finds, by the places in [`Order::entries`]. No letter is in two of the lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Those the text means, best first.
    pub letters: Vec<usize>,
    /// The one of `letters` that the other two lists are about.
    pub of: Option<usize>,
    /// What has `of` or a form of it as a part, or as a part of a part, in list order.
    pub built: Vec<usize>,
    /// Among letters without case, those on the same part as `of`, in list order: teh and the dotless beh for beh.
    pub beside: Vec<usize>,
}

/// The words in the names of so many characters that they find nothing.
const COMMON: [&str; 4] = ["letter", "small", "capital", "with"];

/// Up to this rank a search means the letter itself: by its character, name, code point or usual name. After it come
/// names that only hold the text.
const SURE: u8 = 2;

/// The name of the character `code` as [`Order::called`] keeps it. The characters that are one form of an Arabic letter
/// go by that letter.
fn called(data: Option<&GlyphData>, code: u32) -> Option<String> {
    let data = data?;
    let letter = || {
        let form = data.by_legacy_code_point(code)?;
        let (letter, _) = form.name.split_once('.')?;
        data.unicode_name(data.record(letter)?.unicode?)
    };
    let name = data.unicode_name(code).or_else(letter)?;
    Some(format!(" {}", name.to_lowercase()))
}

/// Which way `glyph` is read: by its character, by what the font says, or by the letter it is a form or a part of
/// (`reh-ar.fina`, `lam_alef-ar`).
fn flow_of(font: &Font, glyph: &Glyph, base: Option<&str>) -> Flow {
    fn own(glyph: &Glyph) -> Option<Flow> {
        let private = |c: &char| matches!(u32::from(*c), 0xE000..=0xF8FF | 0xF_0000..=0x10_FFFF);
        glyph.unicodes.iter().filter_map(|u| char::from_u32(*u)).find(|c| !c.is_control() && !private(c)).map(Flow::of)
    }
    if let Some(flow) = own(glyph) {
        return flow;
    }
    match glyph.info.direction.as_deref() {
        Some("LTR") => return Flow::ToRight,
        Some("RTL") => return Flow::ToLeft,
        _ => {}
    }
    let named = |name: &str| font.glyph(name).and_then(|g| own(g));
    let plain = glyph.name.split_once('.').map_or(glyph.name.as_str(), |(plain, _)| plain);
    let first = || {
        let (stem, script) = plain.rsplit_once('-')?;
        named(&format!("{}-{script}", stem.split_once('_')?.0))
    };
    named(plain).or_else(first).or_else(|| base.and_then(named)).unwrap_or_default()
}

/// The parts of `glyph` when it is nothing but parts, else none.
fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    let shapes = glyph.layers.first().map(|layer| layer.shapes.as_slice()).unwrap_or_default();
    let whole = shapes.iter().all(|s| matches!(s, Shape::Component(_)));
    shapes.iter().filter(move |_| whole).filter_map(|s| match s {
        Shape::Component(c) => Some(c.glyph.as_str()),
        _ => None,
    })
}

/// Every part of `glyph`, those beside outlines among them.
fn components(glyph: &Glyph) -> impl Iterator<Item = &str> {
    let shapes = glyph.layers.first().map(|layer| layer.shapes.as_slice()).unwrap_or_default();
    shapes.iter().filter_map(|s| match s {
        Shape::Component(c) => Some(c.glyph.as_str()),
        _ => None,
    })
}

fn kind_of(glyph: &Glyph, props: &PropsCache, accented: bool) -> Kind {
    if glyph.name.starts_with('.') && glyph.unicodes.is_empty() {
        return Kind::Other;
    }
    let Some(p) = props.get(glyph) else { return Kind::Other };
    let is = |prop: &glyphcraft_model::Prop, value: &str| prop.value.as_deref() == Some(value);
    let code = glyph.unicodes.first().copied().and_then(char::from_u32);
    if is(&p.category, "Separator") || is(&p.category, "Space") {
        return separator(glyph.unicodes.first().copied());
    }
    if is(&p.category, "Mark") {
        return Kind::Mark;
    }
    if glyph.name.contains('.') {
        return Kind::Alternate;
    }
    // The glyph data and the font say most of it; a letter newer than the data goes by its character. Phonetic letters
    // that have no other case are neither large nor small.
    let alone = p.case.value.is_none() && glyph.info.case.is_none();
    let by_code = |test: fn(char) -> bool| alone && code.is_some_and(test);
    let upper = is(&p.case, "upper") || by_code(|c| c.is_uppercase() && !c.to_lowercase().eq([c]));
    let lower = is(&p.case, "lower") || by_code(|c| c.is_lowercase() && !c.to_uppercase().eq([c]));
    let letter = p.category.value.is_none() && code.is_some_and(char::is_alphabetic);
    match p.category.value.as_deref().or(letter.then_some("Letter")) {
        Some("Letter") if upper => {
            if accented {
                Kind::UpperAccented
            } else {
                Kind::Upper
            }
        }
        Some("Letter") if lower => {
            if accented {
                Kind::LowerAccented
            } else {
                Kind::Lower
            }
        }
        Some("Letter") => Kind::Letter,
        Some("Number") => Kind::Figure,
        Some("Punctuation") => Kind::Punctuation,
        Some("Symbol") => Kind::Symbol,
        _ => Kind::Other,
    }
}

impl Order {
    /// Every kind in the order this font's letters stand in, those it has no letter of among them.
    pub fn kinds(&self) -> [Kind; 12] {
        let mut kinds = Kind::ALL;
        let first = self.sections.first().map(|(kind, _)| *kind);
        kinds.sort_by_key(|kind| (first != Some(Kind::Letter) || *kind != Kind::Letter, *kind));
        kinds
    }

    /// The entries for which something is drawn.
    pub fn letters(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.kind != Kind::Blank)
    }

    /// Whether `glyph` would stand where `old` does: nothing the order or the map of characters reads differs.
    pub fn same(old: &Glyph, glyph: &Glyph) -> bool {
        old.name == glyph.name
            && old.unicodes == glyph.unicodes
            && old.export == glyph.export
            && old.info.category == glyph.info.category
            && old.info.sub_category == glyph.info.sub_category
            && old.info.case == glyph.info.case
            && old.info.script == glyph.info.script
            && old.info.direction == glyph.info.direction
            && parts(old).eq(parts(glyph))
            && components(old).eq(components(glyph))
            // What is read by the letters' order asks which are drawn: the main script, the words shown, the samples.
            && is_drawn(old) == is_drawn(glyph)
    }

    /// The letters of `font`. `data` gives the names of characters.
    pub fn of(font: &Font, props: &PropsCache, data: Option<&GlyphData>) -> Order {
        let mut entries = Vec::with_capacity(font.glyphs.len());
        for (i, glyph) in font.glyphs.iter().enumerate() {
            let is_mark = |n: &str| font.glyph(n).and_then(|g| props.get(g)).is_some_and(|p| p.category.value.as_deref() == Some("Mark"));
            let base = parts(glyph).next().filter(|b| *b != glyph.name && !is_mark(b));
            let code = glyph.unicodes.first().copied();
            // A letter made of another one is accented when it has a mark: u turned from n is a letter of its own.
            let composed = || code.and_then(|c| data?.canonical_decomposition(c)).is_some_and(|to| to.len() > 1);
            let accented = base.is_some() && (parts(glyph).skip(1).any(is_mark) || composed());
            let kind = kind_of(glyph, props, accented);
            let plain = code.is_some_and(|c| c < 128);
            // The codes of some joiners lie among the letters of a script.
            let flow = if kind == Kind::Blank { Flow::Either } else { flow_of(font, glyph, base) };
            entries.push((
                kind,
                !plain,
                i,
                Entry {
                    name: glyph.name.as_str().into(),
                    kind,
                    base: base.unwrap_or(&glyph.name).into(),
                    code,
                    more: glyph.unicodes.iter().skip(1).copied().collect(),
                    flow,
                },
            ));
        }
        let many = |kind: Kind| entries.iter().filter(|(k, ..)| *k == kind).count();
        let letters_first = many(Kind::Letter) > many(Kind::Upper).max(many(Kind::Lower));
        let place: HashMap<Arc<str>, usize> = entries.iter().map(|(.., i, e)| (Arc::clone(&e.name), *i)).collect();
        let code_of = |e: &Entry| match e.kind {
            Kind::UpperAccented | Kind::LowerAccented => place.get(&e.base).copied().unwrap_or(usize::MAX),
            _ => 0,
        };
        let mut keyed: Vec<_> = entries
            .into_iter()
            .map(|(kind, late, i, e)| ((!(letters_first && kind == Kind::Letter), kind, code_of(&e), late, alphabet(&e, late), i), e))
            .collect();
        keyed.sort_by_key(|(key, _)| *key);
        let entries: Vec<Entry> = keyed.into_iter().map(|(_, e)| e).collect();
        let mut order = Order { at: entries.iter().enumerate().map(|(i, e)| (Arc::clone(&e.name), i)).collect(), ..Order::default() };
        for (i, e) in entries.iter().enumerate() {
            match order.sections.last_mut() {
                Some((kind, range)) if *kind == e.kind => range.end = i + 1,
                _ => order.sections.push((e.kind, i..i + 1)),
            }
            if e.base != e.name {
                order.family.entry(Arc::clone(&e.base)).or_default().push(Arc::clone(&e.name));
            }
        }
        for (i, e) in entries.iter().enumerate() {
            let mut seen = HashSet::new();
            for part in font.glyph(&e.name).into_iter().flat_map(|g| components(g)).filter(|part| seen.insert(*part)) {
                match order.part_of.get_mut(part) {
                    Some(users) => users.push(i),
                    None => {
                        order.part_of.insert(part.into(), vec![i]);
                    }
                }
            }
        }
        order.to_left = entries.iter().any(|e| e.flow == Flow::ToLeft);
        order.entries = entries;
        let names = |e: &Entry| e.code.or_else(|| order.root(e).code).and_then(|code| called(data, code)).unwrap_or_default();
        order.called = order.entries.iter().map(names).collect();
        order
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.at.get(name).and_then(|i| self.entries.get(*i))
    }

    /// The letter `e` is a form of by its name (`beh-ar` for `beh-ar.init`); itself otherwise.
    fn root<'e>(&'e self, e: &'e Entry) -> &'e Entry {
        e.name.split_once('.').and_then(|(plain, _)| self.entry(plain)).unwrap_or(e)
    }

    /// Whether the letter at `at` is a form of the one at `it`, by its name or by what Unicode calls it.
    fn is_form(&self, at: usize, it: usize) -> bool {
        let (Some(e), Some(of)) = (self.entries.get(at), self.entries.get(it)) else { return false };
        let named = |at: usize| self.called.get(at).filter(|name| !name.is_empty());
        self.root(e).name == of.name || named(at).is_some_and(|name| named(it) == Some(name))
    }

    /// Everything that has one of `seeds` as a part, or as a part of a part, in list order and without the seeds.
    fn built_with(&self, seeds: &[usize]) -> Vec<usize> {
        let mut seen: HashSet<usize> = seeds.iter().copied().collect();
        let mut open = seeds.to_vec();
        let mut built = Vec::new();
        while let Some(at) = open.pop() {
            let users = self.entries.get(at).and_then(|e| self.part_of.get(&e.name));
            for user in users.into_iter().flatten().copied().filter(|user| seen.insert(*user)) {
                built.push(user);
                open.push(user);
            }
        }
        built.sort_unstable();
        built
    }

    pub fn flow(&self, name: &str) -> Flow {
        self.entry(name).map_or(Flow::Either, |e| e.flow)
    }

    /// How two letters that stand side by side are read, `left` being the left one: from right to left when one of them
    /// is. `None` for a letter read from right to left beside a figure or a letter read the other way: text turns
    /// around between them, and no font kerns them.
    pub fn reads<'n>(&self, left: &'n str, right: &'n str) -> Option<Reads<'n>> {
        let onward = Reads { direction: Direction::Ltr, first: left, second: right };
        if !self.to_left {
            return Some(onward);
        }
        match (self.flow(left), self.flow(right)) {
            (Flow::ToLeft, Flow::ToRight) | (Flow::ToRight, Flow::ToLeft) => None,
            (Flow::ToLeft, _) | (_, Flow::ToLeft) => Some(Reads { direction: Direction::Rtl, first: right, second: left }),
            _ => Some(onward),
        }
    }

    /// The letters `text` means, best first: the letter itself, its code point, its name, the end of what Unicode calls
    /// it (`alef`, `ka`), then names that hold the text. One character means its letter and the forms of it.
    pub fn search(&self, text: &str, limit: usize) -> Vec<usize> {
        self.ranked(text).into_iter().take(limit).map(|(_, at)| at).collect()
    }

    /// [`Order::search`], and what belongs to the best letter without being meant: what is built with it and, for one
    /// character, what stands on the same part. At most `limit` letters in all.
    pub fn find(&self, text: &str, limit: usize) -> Found {
        let ranked = self.ranked(text);
        let of = ranked.first().filter(|(rank, _)| *rank <= SURE).map(|(_, at)| *at);
        let letters: Vec<usize> = ranked.into_iter().take(limit).map(|(_, at)| at).collect();
        let Some(of) = of else { return Found { letters, ..Found::default() } };
        let forms: Vec<usize> = (0..self.entries.len()).filter(|at| *at == of || self.is_form(*at, of)).collect();
        let mut seen: HashSet<usize> = letters.iter().copied().collect();
        let mut room = limit.saturating_sub(letters.len());
        let mut fresh = |list: Vec<usize>| -> Vec<usize> {
            let list: Vec<usize> = list.into_iter().filter(|at| seen.insert(*at)).take(room).collect();
            room = room.saturating_sub(list.len());
            list
        };
        let built = fresh(self.built_with(&forms));
        let one = text.trim().chars().nth(1).is_none();
        let base = self.entries.get(of).filter(|e| one && e.kind == Kind::Letter).map(|e| &e.base);
        let on_it = |e: &Entry| base.is_some_and(|base| self.root(e).base == *base);
        let beside = fresh(self.entries.iter().enumerate().filter(|(_, e)| on_it(e)).map(|(at, _)| at).collect());
        Found { letters, of: Some(of), built, beside }
    }

    /// The letters whose note in `font` has every word of `text`, in list order. One character finds none: it means its
    /// letter.
    pub fn noted(&self, font: &Font, text: &str) -> Vec<usize> {
        let text = text.trim().to_lowercase();
        if text.chars().nth(1).is_none() {
            return Vec::new();
        }
        let has = |e: &Entry| {
            let note = font.glyph(&e.name).map_or("", |g| g.info.note.as_str());
            if note.is_empty() {
                return false;
            }
            let note = note.to_lowercase();
            text.split_whitespace().all(|word| note.contains(word))
        };
        self.entries.iter().enumerate().filter(|(_, e)| has(e)).map(|(at, _)| at).collect()
    }

    /// The letters `text` means with how well each fits, best first.
    fn ranked(&self, text: &str) -> Vec<(u8, usize)> {
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let mut chars = text.chars();
        let one = chars.next().filter(|_| chars.next().is_none()).map(u32::from);
        let code = text.strip_prefix("U+").or(text.strip_prefix("u+")).unwrap_or(text);
        let code = (code.len() >= 4).then(|| u32::from_str_radix(code, 16).ok()).flatten();
        let lower = text.to_lowercase();
        let word = format!(" {lower}");
        let telling = !COMMON.iter().any(|common| common.starts_with(&lower));
        let it = one.and_then(|_| self.entries.iter().position(|e| one.is_some_and(|c| e.has(c))));
        let rank = |at: usize, e: &Entry| -> Option<u8> {
            if one.is_some_and(|c| e.has(c)) {
                return Some(0);
            }
            if &*e.name == text || code.is_some_and(|c| e.has(c)) {
                return Some(1);
            }
            if one.is_some() {
                return self.is_form(at, it?).then_some(SURE);
            }
            let name = e.name.to_lowercase();
            let called = self.called.get(at).filter(|_| telling).map_or("", String::as_str);
            if called.ends_with(&word) {
                Some(SURE)
            } else if name.starts_with(&lower) {
                Some(3)
            } else if called.contains(&word) {
                Some(4)
            } else if name.contains(&lower) {
                Some(5)
            } else {
                None
            }
        };
        let mut found: Vec<(u8, usize)> = self.entries.iter().enumerate().filter_map(|(i, e)| rank(i, e).map(|r| (r, i))).collect();
        found.sort_unstable();
        found
    }
}

/// Plain letters go by their code point; the rest keeps the font's order.
fn alphabet(e: &Entry, late: bool) -> u32 {
    if late { 0 } else { e.code.unwrap_or(0) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::{Component, Font, Shape};

    use super::Kind;
    use crate::places::shared::doc::Doc;
    use crate::places::testing::font_of;

    /// Makes the glyph `name` of `parts` alone.
    fn made_of(font: &mut Font, name: &str, parts: &[&str]) {
        font.glyph_mut(name).unwrap().layers[0].shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
    }

    /// The names of the letters at `list`, sorted.
    fn names(doc: &Doc, list: &[usize]) -> Vec<String> {
        let mut names: Vec<String> = list.iter().map(|at| doc.order.entries[*at].name.to_string()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_letter_brings_its_forms_and_the_usual_names_find_letters() {
        // alef, shin, ka, dotless beh, beh, teh and the character of beh at the start of a word
        let mut s = font_of(&[0x5D0, 0x5E9, 0x915, 0x66E, 0x628, 0x62A, 0xFE91], &[]);
        s.edit("forms", |font| {
            font.add_glyph("uni0628.init", Vec::new(), 500.0).unwrap();
            made_of(font, "uni0628", &["uni066E"]);
            made_of(font, "uni062A", &["uni066E"]);
            Ok(())
        })
        .unwrap();
        let doc = Doc::read(&mut s, None).unwrap();
        let found = |text: &str| -> Vec<String> { doc.order.search(text, 100).iter().map(|at| doc.order.entries[*at].name.to_string()).collect() };
        let beh = doc.order.find("\u{628}", 100);
        assert_eq!(&*doc.order.entries[beh.letters[0]].name, "uni0628");
        assert_eq!(names(&doc, &beh.letters), ["uni0628", "uni0628.init", "uniFE91"]);
        assert_eq!(names(&doc, &beh.beside), ["uni062A", "uni066E"]);
        assert!(beh.built.is_empty());
        let named = found("beh");
        assert!(["uni0628", "uni0628.init", "uniFE91"].iter().all(|name| named.iter().any(|n| n == name)), "{named:?}");
        assert!(!named.iter().any(|n| n == "uni062A"), "{named:?}");
        for (text, name) in [("alef", "uni05D0"), ("Shin", "uni05E9"), ("ka", "uni0915")] {
            assert_eq!(found(text), [name], "{text}");
        }
        assert!(found("letter").is_empty());
    }

    /// Every glyph of the font is in the lists. The code of the last one here lies among the Arabic letters.
    #[test]
    fn spaces_and_joiners_are_listed_and_found_by_name_and_by_code() {
        let codes = [0x61, 0xA0, 0x20, 0x2009, 0x200D, 0xFEFF];
        let doc = Doc::read(&mut font_of(&codes, &[]), None).unwrap();
        let order = &doc.order;
        let blanks: Vec<&str> = order.entries.iter().filter(|e| e.kind == Kind::Blank).map(|e| &*e.name).collect();
        assert_eq!(blanks, ["uni0020", "uni00A0", "uni2009", "uni200D", "uniFEFF"]);
        assert_eq!((order.entries.len(), order.letters().count(), order.to_left), (codes.len(), 1, false));
        for text in ["space", "0020", "U+0020", "uni0020"] {
            assert_eq!(order.search(text, 1).first().map(|at| &*order.entries[*at].name), Some("uni0020"), "{text}");
        }
        assert_eq!(doc.show("uni200D"), "uni200D", "a sign that shows nothing goes by its name");
    }

    #[test]
    fn every_code_of_a_glyph_finds_it() {
        let mut s = font_of(&[0x2FD3], &[]);
        s.execute("glyph.setUnicodes", &serde_json::json!({"glyphs": ["uni2FD3"], "unicodes": [0x2FD3, 0x9F8D]})).unwrap();
        let doc = Doc::read(&mut s, None).unwrap();
        for text in ["\u{2FD3}", "\u{9F8D}", "9F8D", "U+9F8D"] {
            assert_eq!(names(&doc, &doc.order.search(text, 2)), ["uni2FD3"], "{text}");
        }
    }

    /// Whichever part comes first, and also through a part of a part and beside an outline.
    #[test]
    fn what_is_built_with_a_letter_stands_in_a_list_of_its_own() {
        // b, d, k, l, o and d with a dot below
        let mut s = font_of(&[0x62, 0x64, 0x6B, 0x6C, 0x6F, 0x1E0D], &[]);
        s.edit("parts", |font| {
            made_of(font, "uni0062", &["uni006C", "uni006F"]);
            made_of(font, "uni0064", &["uni006F", "uni006C"]);
            made_of(font, "uni1E0D", &["uni0064"]);
            font.glyph_mut("uni006B").unwrap().layers[0].shapes.push(Shape::Component(Component::new("uni006C", 0.0, 0.0)));
            Ok(())
        })
        .unwrap();
        let doc = Doc::read(&mut s, None).unwrap();
        for text in ["l", "uni006C"] {
            let found = doc.order.find(text, 100);
            assert_eq!((names(&doc, &found.letters), found.of), (vec!["uni006C".to_string()], found.letters.first().copied()), "{text}");
            assert_eq!(names(&doc, &found.built), ["uni0062", "uni0064", "uni006B", "uni1E0D"], "{text}");
        }
        assert_eq!(names(&doc, &doc.order.search("l", 100)), ["uni006C"]);
        assert_eq!(doc.order.find("l", 2).built.len(), 1);
    }

    #[test]
    fn only_a_letter_with_a_mark_is_accented() {
        // n, u, ú and the acute that goes over a letter
        let mut s = font_of(&[0x6E, 0x75, 0xFA, 0x301], &[]);
        s.edit("parts", |font| {
            made_of(font, "uni0075", &["uni006E"]);
            made_of(font, "uni00FA", &["uni0075", "uni0301"]);
            Ok(())
        })
        .unwrap();
        let doc = Doc::read(&mut s, None).unwrap();
        let kind = |name: &str| doc.order.entry(name).unwrap().kind;
        assert_eq!((kind("uni0075"), kind("uni00FA")), (Kind::Lower, Kind::LowerAccented));
        assert_eq!(&*doc.order.entry("uni0075").unwrap().base, "uni006E");
    }

    #[test]
    fn letters_of_every_script_with_case_are_capitals_or_lowercase() {
        for (text, kind) in [
            ("AΩЖԱᲐႠᎠⰀⲀ\u{10400}\u{104B0}\u{1E900}\u{10570}", Kind::Upper),
            ("aωжաაⴀꭰⰰⲁ\u{10428}\u{104D8}\u{1E922}\u{10597}", Kind::Lower),
            ("กאاकあ中가ªʰ", Kind::Letter),
        ] {
            let codes: Vec<u32> = text.chars().map(u32::from).collect();
            let doc = Doc::read(&mut font_of(&codes, &[]), None).unwrap();
            for entry in &doc.order.entries {
                assert_eq!(entry.kind, kind, "{}", entry.name);
            }
            assert_eq!(doc.order.entries.len(), codes.len());
        }
    }

    #[test]
    fn the_letters_without_case_stand_first_where_the_font_has_most_of_them() {
        for (text, kinds) in [
            ("ABab1กขค", [Kind::Letter, Kind::Upper, Kind::Lower, Kind::Figure]),
            ("ABCabc1กªº", [Kind::Upper, Kind::Lower, Kind::Letter, Kind::Figure]),
        ] {
            let codes: Vec<u32> = text.chars().map(u32::from).collect();
            let doc = Doc::read(&mut font_of(&codes, &[]), None).unwrap();
            assert_eq!(doc.order.sections.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), kinds, "{text}");
        }
    }
}
