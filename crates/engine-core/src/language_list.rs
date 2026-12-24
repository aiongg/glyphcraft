//! The list of languages every place uses: which letters each language needs, which marks they carry, and what else its
//! texts use (Glyphs, Marks, Release, Proof; Settings › Languages).
//!
//! The built-in languages are those of `glyphcraft_model::glyphdata::sets`. The settings keep only what the person
//! changed (`languages.list`, [`Changes`]): for a built-in language the letters added and taken out, not the whole
//! alphabet, and the languages of the person's own. So what a later version improves about a built-in language shows
//! with the person's correction, and a language that comes with it shows beside theirs.
//!
//! Only the letters ([`Language::characters`]) say whether a font covers a language ([`coverage`]).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Deref;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::glyphdata::sets::{self, Language, capital, is_mark, marks_of};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::settings::{Reserved, UserSettings};

/// Most languages of the person's own.
pub const MAX_OWN_LANGUAGES: usize = 200;
/// Most built-in languages one can correct.
pub const MAX_CORRECTED: usize = 1_000;
/// Most letters, or marks, given for one language.
pub const MAX_LETTERS: usize = 20_000;
/// Longest letter, in characters: a letter with its marks, or several letters that count as one.
pub const MAX_LETTER_CHARS: usize = 16;
/// Longest name, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// Longest script id, in bytes.
pub const MAX_SCRIPT_BYTES: usize = 64;
/// The name of a language added without one.
pub const NEW_LANGUAGE: &str = "New Language";
/// The script of a language whose letters tell none.
pub const NO_SCRIPT: &str = "latin";
/// The circle a mark is shown on.
const DOTTED_CIRCLE: char = '\u{25CC}';

/// A language as the places use it. Its fields are those of [`Language`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub language: Language,
    /// It came with the app; else the person added it.
    pub built_in: bool,
    /// The person corrected this built-in language.
    pub changed: bool,
}

impl Deref for Entry {
    type Target = Language;

    fn deref(&self) -> &Language {
        &self.language
    }
}

/// A language of the person's own, as the settings keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub id: String,
    pub name: String,
    pub own_name: String,
    /// Empty: the script most of the letters belong to.
    pub script: String,
    pub letters: Vec<String>,
    /// Marks besides those the letters carry.
    pub marks: Vec<String>,
}

/// What the person changed of a built-in language.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Correction {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub taken_out: Vec<String>,
    /// Marks besides those the letters carry.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<String>,
}

/// What the person changed, as the settings keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    /// By the id of the built-in language.
    pub corrected: BTreeMap<String, Correction>,
    pub own: Vec<Own>,
}

/// Whether `name` can name a language.
pub fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= MAX_NAME_CHARS && !name.chars().any(char::is_control)
}

/// Whether `script` can be a script id of the glyph data (`latin`, `phaistosDisc`, `old georgian`).
pub fn is_script(script: &str) -> bool {
    !script.is_empty() && script.len() <= MAX_SCRIPT_BYTES && script.chars().all(|c| c.is_ascii_alphanumeric() || [' ', '_', '-'].contains(&c))
}

/// A letter as it is kept: composed, without the circle a mark is shown on. `None` when it is empty, too long, or
/// holds a space or a control character.
pub fn letter(given: &str) -> Option<String> {
    // Bounded before it is composed: a longer text cannot be a letter.
    if given.chars().take(MAX_LETTER_CHARS * 4 + 1).count() > MAX_LETTER_CHARS * 4 {
        return None;
    }
    let letter: String = given.chars().filter(|c| *c != DOTTED_CIRCLE).nfc().collect();
    let fits = !letter.is_empty() && letter.chars().count() <= MAX_LETTER_CHARS;
    (fits && !letter.chars().any(|c| c.is_whitespace() || c.is_control())).then_some(letter)
}

fn kept_letters(letters: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    *letters = letters.iter().take(MAX_LETTERS).filter_map(|l| letter(l)).filter(|l| seen.insert(l.clone())).collect();
}

/// What the settings keep, within the limits; nothing while they hold something unreadable.
pub fn changes(settings: &UserSettings) -> Changes {
    let mut changes = settings.reserved::<Changes>(Reserved::Languages).ok().flatten().unwrap_or_default();
    while changes.corrected.len() > MAX_CORRECTED {
        changes.corrected.pop_last();
    }
    for correction in changes.corrected.values_mut() {
        correction.name.take_if(|name| !is_name(name));
        correction.own_name.take_if(|name| !name.is_empty() && !is_name(name));
        correction.script.take_if(|script| !is_script(script));
        [&mut correction.added, &mut correction.taken_out, &mut correction.marks].into_iter().for_each(kept_letters);
    }
    let mut ids = BTreeSet::new();
    changes.own.retain(|own| own.id.starts_with("own-") && own.id.len() <= 16 && is_name(&own.name) && ids.insert(own.id.clone()));
    changes.own.truncate(MAX_OWN_LANGUAGES);
    for own in &mut changes.own {
        if !own.own_name.is_empty() && !is_name(&own.own_name) {
            own.own_name.clear();
        }
        if !is_script(&own.script) {
            own.script.clear();
        }
        kept_letters(&mut own.letters);
        kept_letters(&mut own.marks);
    }
    changes
}

/// `letters` with the capital of each that has one.
pub fn with_capitals(letters: &[String]) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = letters.iter().cloned().collect();
    out.extend(letters.iter().map(|l| l.chars().map(|c| capital(c).unwrap_or(c)).collect::<String>()));
    out
}

/// The letters of a language as one writes them down: each character, and each letter of several.
pub fn letters_of(language: &Language) -> BTreeSet<String> {
    let single = language.characters.iter().filter_map(|c| char::from_u32(*c)).map(String::from);
    single.chain(language.sequences.iter().cloned()).collect()
}

/// The letters in typed text: what stands between spaces, line breaks, commas and semicolons. Up to three characters,
/// each with its marks, are one letter (`dž`, `ng`); a longer word is letters written without spaces, unless `known`
/// holds it.
pub fn read_letters(text: &str, known: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for word in text.split(|c: char| c.is_whitespace() || c.is_control() || c == ',' || c == ';').filter(|w| !w.is_empty()) {
        let mut each: Vec<String> = Vec::new();
        for c in word.chars() {
            match each.last_mut() {
                Some(letter) if is_combining_mark(c) => letter.push(c),
                _ => each.push(c.to_string()),
            }
        }
        match letter(word) {
            Some(whole) if each.len() <= 3 || known.contains(&whole) => out.extend([whole]),
            _ => out.extend(each.iter().filter_map(|l| letter(l))),
        }
    }
    out
}

/// The script most of `characters` belong to: the glyph data's id, or the Unicode script's name in small letters when
/// the data has none.
pub fn script_of(data: &GlyphData, characters: &[u32]) -> Option<String> {
    let mut votes: BTreeMap<String, usize> = BTreeMap::new();
    for &cp in characters {
        let Some(unicode) = data.unicode_script(cp).filter(|s| !matches!(*s, "Common" | "Inherited" | "Unknown")) else { continue };
        let script = data.script_for_code_point(cp).map_or_else(|| unicode.to_lowercase().replace([' ', '-'], "_"), str::to_string);
        *votes.entry(script).or_default() += 1;
    }
    let most = votes.values().copied().max()?;
    votes.into_iter().find(|(_, n)| *n == most).map(|(script, _)| script)
}

/// The marks that stand by themselves in `letters`: they go on any letter.
fn single_marks<'a>(letters: &'a [String], data: &'a GlyphData) -> impl Iterator<Item = u32> + 'a {
    let single = letters.iter().filter_map(|l| {
        let mut chars = l.chars();
        chars.next().filter(|_| chars.next().is_none()).map(u32::from)
    });
    single.filter(move |c| is_mark(data, *c))
}

/// Gives `language` these letters, with the marks they carry and `marks` besides. Leaves its free marks alone.
fn write(language: &mut Language, letters: &BTreeSet<String>, marks: &[String], data: &GlyphData) {
    let characters: BTreeSet<u32> = letters.iter().flat_map(|l| l.chars()).map(u32::from).collect();
    language.characters = characters.iter().copied().collect();
    language.sequences = letters.iter().filter(|l| l.chars().nth(1).is_some()).cloned().collect();
    let mut all: BTreeSet<u32> = marks_of(data, &language.characters).into_iter().collect();
    all.extend(marks.iter().flat_map(|m| m.chars()).map(u32::from));
    language.marks = all.into_iter().collect();
    language.extra.retain(|c| !characters.contains(c));
    language.extra_sequences.retain(|s| !letters.contains(s));
}

/// A built-in language with a correction.
pub fn corrected(built_in: &Language, correction: &Correction, data: &GlyphData) -> Language {
    let mut language = built_in.clone();
    if let Some(name) = &correction.name {
        language.name.clone_from(name);
    }
    if let Some(own_name) = &correction.own_name {
        language.own_name.clone_from(own_name);
    }
    if let Some(script) = &correction.script {
        language.script.clone_from(script);
    }
    if !correction.added.is_empty() || !correction.taken_out.is_empty() || !correction.marks.is_empty() {
        let mut letters = letters_of(built_in);
        for letter in &correction.taken_out {
            letters.remove(letter);
        }
        letters.extend(correction.added.iter().cloned());
        // The marks the source names beside the letters stay.
        let of_letters = marks_of(data, &built_in.characters);
        let named = built_in.marks.iter().filter(|m| !of_letters.contains(m)).filter_map(|m| char::from_u32(*m)).map(String::from);
        let marks: Vec<String> = named.chain(correction.marks.iter().cloned()).collect();
        write(&mut language, &letters, &marks, data);
        let mut free: BTreeSet<u32> = built_in.free_marks.iter().copied().collect();
        for mark in single_marks(&correction.taken_out, data) {
            free.remove(&mark);
        }
        free.extend(single_marks(&correction.added, data));
        free.extend(single_marks(&correction.marks, data));
        language.free_marks = free.into_iter().collect();
    }
    language
}

/// A language of the person's own.
pub fn own(own: &Own, data: &GlyphData) -> Language {
    let mut language = Language { id: own.id.clone(), name: own.name.clone(), own_name: own.own_name.clone(), ..Language::default() };
    write(&mut language, &own.letters.iter().cloned().collect(), &own.marks, data);
    let free: BTreeSet<u32> = single_marks(&own.letters, data).chain(single_marks(&own.marks, data)).collect();
    language.free_marks = free.into_iter().collect();
    language.script = match own.script.as_str() {
        "" => script_of(data, &language.characters).unwrap_or_else(|| NO_SCRIPT.to_string()),
        script => script.to_string(),
    };
    language
}

/// The built-in languages.
pub fn built_in() -> &'static [Language] {
    sets::builtin().map(|sets| sets.languages.as_slice()).unwrap_or_default()
}

/// Every language with the person's `changes`, by script, then name, then id.
pub fn all(changes: &Changes, data: &GlyphData) -> Vec<Entry> {
    let mut out: Vec<Entry> = built_in()
        .iter()
        .map(|language| match changes.corrected.get(&language.id) {
            Some(correction) => {
                let corrected = corrected(language, correction, data);
                Entry { changed: corrected != *language, language: corrected, built_in: true }
            }
            None => Entry { language: language.clone(), built_in: true, changed: false },
        })
        .collect();
    out.extend(changes.own.iter().map(|o| Entry { language: own(o, data), built_in: false, changed: false }));
    out.sort_by(|a, b| (&a.script, &a.name, &a.id).cmp(&(&b.script, &b.name, &b.id)));
    out
}

/// `text` as it is compared in a search: small letters without the accents over and under them.
pub fn folded(text: &str) -> String {
    text.nfd().filter(|c| !('\u{300}'..='\u{36F}').contains(c)).flat_map(char::to_lowercase).collect()
}

/// Whether a search for `query` finds the language: a part of its name or of its own name, or the start of its code.
/// `query` is [`folded`].
pub fn finds(language: &Language, query: &str) -> bool {
    let query = query.trim();
    folded(&language.name).contains(query) || folded(&language.own_name).contains(query) || folded(&language.id).starts_with(query)
}

/// What a font has of a language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// The place of the language in the list the coverage was made from.
    pub at: usize,
    /// How many characters the language needs.
    pub needs: usize,
    /// Those of them the font lacks, ascending.
    pub missing: Vec<u32>,
}

impl Coverage {
    /// The font has every letter. A language without letters is never covered.
    pub fn covered(&self) -> bool {
        self.needs > 0 && self.missing.is_empty()
    }

    fn has(&self) -> usize {
        self.needs.saturating_sub(self.missing.len())
    }
}

/// What a font with these characters has of each language: the language it has the largest share of first, then by name.
pub fn coverage(languages: &[Entry], has: &HashSet<u32>) -> Vec<Coverage> {
    let mut out: Vec<Coverage> = languages
        .iter()
        .enumerate()
        .map(|(at, language)| Coverage {
            at,
            needs: language.characters.len(),
            missing: language.characters.iter().copied().filter(|c| !has.contains(c)).collect(),
        })
        .collect();
    let name = |c: &Coverage| languages.get(c.at).map(|l| (l.name.as_str(), l.id.as_str()));
    out.sort_by(|a, b| {
        // The shares as fractions, without dividing.
        let share = |x: &Coverage, y: &Coverage| (x.has() as u64).saturating_mul(y.needs.max(1) as u64);
        share(b, a).cmp(&share(a, b)).then_with(|| name(a).cmp(&name(b)))
    });
    out
}
