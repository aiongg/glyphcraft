//! The search field of Font View (`docs/spec/05-font-view.md` § 6.1).
//!
//! A term matches a glyph by name, by code point written in hexadecimal, by the character itself,
//! or by its note. Plain terms match names and notes by substring, ignoring letter case unless
//! Match Case is on; //! a hexadecimal term of four to six digits (`00FE`, `U+00FE`, `uni00FE`, `u1F600`) equals a code
//! point, whatever the glyph is called; a whole production name finds its glyph; a one-character term equals a character and also finds that glyph's alternates, the
//! glyphs named like it with a suffix (`a` finds `a.ss01`). A plain term holds several parts
//! split at spaces, and a glyph must match every part. With Regex on, the whole term is one
//! regular expression that must match a whole field: the name, the note, a code point's
//! hexadecimal form or a character.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::predicate::Pattern;
use crate::{MAX_SEARCH_BYTES, QueryError, fail};
use glyphcraft_model::{Font, Glyph};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Search {
    pub query: String,
    /// The fields to match; empty means all of them.
    #[serde(default)]
    pub fields: Vec<SearchField>,
    #[serde(default)]
    pub match_case: bool,
    #[serde(default)]
    pub regex: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchField {
    Name,
    /// The hexadecimal code point and the character.
    Unicode,
    Note,
}

/// A search term ready to test glyphs with.
pub struct Matcher {
    how: How,
    name: bool,
    unicode: bool,
    note: bool,
    match_case: bool,
    /// Glyphs that match whatever their fields say.
    also: HashSet<String>,
    /// The production name of the glyphs that are built under another name.
    produced: HashMap<String, String>,
}

enum How {
    Everything,
    /// Every part must match.
    Text(Vec<Part>),
    Regex(Pattern),
}

/// One space-separated part of a plain term.
struct Part {
    needle: String,
    code_point: Option<u32>,
    character: Option<u32>,
    /// The names of the glyphs encoded with `character`, found in the font on first use.
    bases: OnceLock<HashSet<String>>,
}

/// Every name `name` adds a suffix to: `one` and `one.tf` of `one.tf.sc`; none for a name
/// without a suffix.
fn bases_of(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('.').filter_map(move |(dot, _)| name.get(..dot)).filter(|b| !b.is_empty())
}

/// Whether `field` in small letters contains `needle`, which is in small letters. The name of nearly every glyph is ASCII and
/// needs no copy.
fn contains_lower(field: &str, needle: &str) -> bool {
    if !field.is_ascii() || needle.is_empty() {
        return field.to_lowercase().contains(needle);
    }
    field.as_bytes().windows(needle.len()).any(|part| part.eq_ignore_ascii_case(needle.as_bytes()))
}

/// `00FE`, `U+00FE`, `0x00fe`, `uni00FE`, `u1F600`: four to six hexadecimal digits.
pub fn hex_code_point(term: &str) -> Option<u32> {
    let digits = ["U+", "u+", "0x", "0X", "uni", "u"].iter().find_map(|p| term.strip_prefix(p)).unwrap_or(term);
    if !(4..=6).contains(&digits.len()) || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok().filter(|&cp| cp <= 0x10FFFF)
}

/// How near `name` is to what was typed, less being nearer: the name itself, the name in other letter case, a name that
/// begins with it, any other. Lists one chooses from sort by it, so that the exact name comes first.
pub fn closeness(name: &str, typed: &str) -> u8 {
    let typed = typed.trim();
    if name == typed {
        return 0;
    }
    let (name, typed) = (name.to_lowercase(), typed.to_lowercase());
    match () {
        () if name == typed => 1,
        () if name.starts_with(&typed) => 2,
        () => 3,
    }
}

/// The glyph among `names` that is exactly the one asked for: by its name, by its name in other letter case, or by its
/// character or code point.
pub fn exact_glyph<'a>(font: &Font, names: &'a [String], typed: &str) -> Option<&'a str> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let by_name = names.iter().map(|name| (closeness(name, typed), name)).filter(|(near, _)| *near < 2).min_by_key(|(near, _)| *near);
    if let Some((_, name)) = by_name {
        return Some(name);
    }
    let mut letters = typed.chars();
    let character = letters.next().filter(|_| letters.next().is_none()).map(u32::from);
    let code = character.or_else(|| hex_code_point(typed))?;
    names.iter().find(|name| font.glyph(name).is_some_and(|glyph| glyph.unicodes.contains(&code))).map(String::as_str)
}

impl Matcher {
    pub fn new(search: &Search) -> Result<Matcher, QueryError> {
        if search.query.len() > MAX_SEARCH_BYTES {
            return fail(format!("the search term is {} bytes long; at most {MAX_SEARCH_BYTES} are allowed", search.query.len()));
        }
        let all = search.fields.is_empty();
        let has = |f: SearchField| all || search.fields.contains(&f);
        let how = if search.query.is_empty() {
            How::Everything
        } else if search.regex {
            How::Regex(Pattern::new(&search.query, !search.match_case)?)
        } else {
            let parts = search
                .query
                .split_whitespace()
                .map(|text| {
                    let mut chars = text.chars();
                    let character = match (chars.next(), chars.next()) {
                        (Some(c), None) => Some(c as u32),
                        _ => None,
                    };
                    let needle = if search.match_case { text.to_string() } else { text.to_lowercase() };
                    Part { needle, code_point: hex_code_point(text), character, bases: OnceLock::new() }
                })
                .collect();
            How::Text(parts)
        };
        Ok(Matcher {
            how,
            name: has(SearchField::Name),
            unicode: has(SearchField::Unicode),
            note: has(SearchField::Note),
            match_case: search.match_case,
            also: HashSet::new(),
            produced: HashMap::new(),
        })
    }

    /// Lets the glyphs with these names through too, such as those a description in plain words fits.
    pub fn or(self, also: HashSet<String>) -> Matcher {
        Matcher { also, ..self }
    }

    /// Also finds a glyph by the whole of its production name, given by glyph name, where the name is searched.
    pub fn produced(self, produced: HashMap<String, String>) -> Matcher {
        Matcher { produced, ..self }
    }

    /// Whether the matcher lets every glyph through.
    pub fn is_everything(&self) -> bool {
        matches!(self.how, How::Everything)
    }

    /// Whether `glyph` matches. A character term finds the glyph encoded with it only; see
    /// [`Matcher::matches_in`].
    pub fn matches(&self, glyph: &Glyph) -> bool {
        self.test(glyph, None)
    }

    /// Whether `glyph` of `font` matches. A character term also finds the alternates of the
    /// glyph encoded with it: glyphs whose name is that glyph's name plus a suffix.
    pub fn matches_in(&self, glyph: &Glyph, font: &Font) -> bool {
        self.test(glyph, Some(font))
    }

    fn test(&self, glyph: &Glyph, font: Option<&Font>) -> bool {
        if self.also.contains(glyph.name.as_str()) {
            return true;
        }
        let note = glyph.info.note.as_str();
        match &self.how {
            How::Everything => true,
            How::Text(parts) => parts.iter().all(|part| self.part_matches(part, glyph, note, font)),
            How::Regex(p) => {
                (self.name && (p.is_match(&glyph.name) || self.produced.get(glyph.name.as_str()).is_some_and(|made| p.is_match(made))))
                    || (self.note && !note.is_empty() && p.is_match(note))
                    || (self.unicode
                        && glyph.unicodes.iter().any(|&cp| {
                            p.is_match(&format!("{cp:04X}")) || char::from_u32(cp).is_some_and(|c| p.is_match(c.encode_utf8(&mut [0; 4])))
                        }))
            }
        }
    }

    fn part_matches(&self, part: &Part, glyph: &Glyph, note: &str, font: Option<&Font>) -> bool {
        let contains = |field: &str| if self.match_case { field.contains(part.needle.as_str()) } else { contains_lower(field, &part.needle) };
        let made = || {
            let made = self.produced.get(glyph.name.as_str());
            made.is_some_and(|made| if self.match_case { *made == part.needle } else { made.to_lowercase() == part.needle })
        };
        (self.name && (contains(&glyph.name) || made()))
            || (self.note && !note.is_empty() && contains(note))
            || (self.unicode
                && (glyph.unicodes.iter().any(|cp| Some(*cp) == part.code_point || Some(*cp) == part.character)
                    || self.is_alternate(part, glyph, font)))
    }

    fn is_alternate(&self, part: &Part, glyph: &Glyph, font: Option<&Font>) -> bool {
        let (Some(font), Some(cp)) = (font, part.character) else { return false };
        let encoded = part.bases.get_or_init(|| font.glyphs.iter().filter(|g| g.unicodes.contains(&cp)).map(|g| g.name.clone()).collect());
        bases_of(&glyph.name).any(|base| encoded.contains(base))
    }
}
