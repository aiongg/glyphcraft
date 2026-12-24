//! The letters in the order lists show them: by kind, the plain ones first, the accented ones beside their base.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, PropsCache, Shape};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_textlayout::bidi::is_strong_rtl;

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
    UpperAccented,
    LowerAccented,
    Alternate,
    Mark,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Upper,
        Kind::Lower,
        Kind::Letter,
        Kind::Figure,
        Kind::Punctuation,
        Kind::Symbol,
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
    pub flow: Flow,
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
    /// Some letter is read from right to left.
    pub to_left: bool,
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

/// The glyph `glyph` is made of when it is nothing but parts: the first of them that stands on its own.
fn first_part(glyph: &Glyph) -> Option<&str> {
    let layer = glyph.layers.first()?;
    let mut parts = layer.shapes.iter().map(|s| match s {
        Shape::Component(c) => Some(c.glyph.as_str()),
        _ => None,
    });
    let first = parts.next()??;
    parts.all(|p| p.is_some()).then_some(first)
}

fn kind_of(glyph: &Glyph, props: &PropsCache, accented: bool) -> Option<Kind> {
    if glyph.name.starts_with('.') && glyph.unicodes.is_empty() {
        return Some(Kind::Other);
    }
    let Some(p) = props.get(glyph) else { return Some(Kind::Other) };
    let is = |prop: &glyphcraft_model::Prop, value: &str| prop.value.as_deref() == Some(value);
    let code = glyph.unicodes.first().copied().and_then(char::from_u32);
    if is(&p.category, "Separator") {
        return None;
    }
    if is(&p.category, "Mark") {
        return Some(Kind::Mark);
    }
    if glyph.name.contains('.') {
        return Some(Kind::Alternate);
    }
    // The glyph data and the font say most of it; a letter newer than the data goes by its character. Phonetic letters
    // that have no other case are neither large nor small.
    let alone = p.case.value.is_none() && glyph.info.case.is_none();
    let by_code = |test: fn(char) -> bool| alone && code.is_some_and(test);
    let upper = is(&p.case, "upper") || by_code(|c| c.is_uppercase() && !c.to_lowercase().eq([c]));
    let lower = is(&p.case, "lower") || by_code(|c| c.is_lowercase() && !c.to_uppercase().eq([c]));
    let letter = p.category.value.is_none() && code.is_some_and(char::is_alphabetic);
    Some(match p.category.value.as_deref().or(letter.then_some("Letter")) {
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
    })
}

impl Order {
    /// Every kind in the order this font's letters stand in, those it has no letter of among them.
    pub fn kinds(&self) -> [Kind; 11] {
        let mut kinds = Kind::ALL;
        let first = self.sections.first().map(|(kind, _)| *kind);
        kinds.sort_by_key(|kind| (first != Some(Kind::Letter) || *kind != Kind::Letter, *kind));
        kinds
    }

    /// Whether `glyph` would stand where `old` does: nothing the order reads differs.
    pub fn same(old: &Glyph, glyph: &Glyph) -> bool {
        old.name == glyph.name
            && old.unicodes == glyph.unicodes
            && old.info.category == glyph.info.category
            && old.info.sub_category == glyph.info.sub_category
            && old.info.case == glyph.info.case
            && old.info.script == glyph.info.script
            && old.info.direction == glyph.info.direction
            && first_part(old) == first_part(glyph)
    }

    pub fn of(font: &Font, props: &PropsCache) -> Order {
        let mut entries = Vec::with_capacity(font.glyphs.len());
        for (i, glyph) in font.glyphs.iter().enumerate() {
            let is_mark = |n: &str| font.glyph(n).and_then(|g| props.get(g)).is_some_and(|p| p.category.value.as_deref() == Some("Mark"));
            let base = first_part(glyph).filter(|b| *b != glyph.name && !is_mark(b));
            let Some(kind) = kind_of(glyph, props, base.is_some()) else { continue };
            let code = glyph.unicodes.first().copied();
            let plain = code.is_some_and(|c| c < 128);
            let flow = flow_of(font, glyph, base);
            entries.push((kind, !plain, i, Entry { name: glyph.name.as_str().into(), kind, base: base.unwrap_or(&glyph.name).into(), code, flow }));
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
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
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
        order.to_left = entries.iter().any(|e| e.flow == Flow::ToLeft);
        order.entries = entries;
        order
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.at.get(name).and_then(|i| self.entries.get(*i))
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

    /// The letters `text` finds, best first: the letter itself, its code point, its name, names that hold the text.
    pub fn search(&self, text: &str, limit: usize) -> Vec<usize> {
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let mut chars = text.chars();
        let one = chars.next().filter(|_| chars.next().is_none()).map(u32::from);
        let code = text.strip_prefix("U+").or(text.strip_prefix("u+")).unwrap_or(text);
        let code = (code.len() >= 4).then(|| u32::from_str_radix(code, 16).ok()).flatten();
        let lower = text.to_lowercase();
        let rank = |e: &Entry| -> Option<u8> {
            if one.is_some() && e.code == one {
                return Some(0);
            }
            if &*e.name == text || (code.is_some() && e.code == code) {
                return Some(1);
            }
            // One letter also finds what is made of it.
            if one.is_some() {
                return self.entry(&e.base).filter(|b| b.name != e.name && b.code == one).map(|_| 2);
            }
            let name = e.name.to_lowercase();
            if name.starts_with(&lower) {
                Some(3)
            } else if name.contains(&lower) {
                Some(4)
            } else {
                None
            }
        };
        let mut found: Vec<(u8, usize)> = self.entries.iter().enumerate().filter_map(|(i, e)| rank(e).map(|r| (r, i))).collect();
        found.sort_unstable();
        found.into_iter().take(limit).map(|(_, i)| i).collect()
    }
}

/// Plain letters go by their code point; the rest keeps the font's order.
fn alphabet(e: &Entry, late: bool) -> u32 {
    if late { 0 } else { e.code.unwrap_or(0) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::Kind;
    use crate::places::shared::doc::Doc;
    use crate::places::testing::font_of;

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
