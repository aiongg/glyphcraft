//! Letters asked for at once: what a ready-made glyph set, a language or a list of names brings. New from Glyph Sets
//! makes a font of them, and the window counts them beforehand by the same rules.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::sets::{self, GlyphSet, Language, Sets};
use glyphcraft_model::glyphdata::{Error, GlyphData, items, regions, signs};

/// The character every language that has figures or punctuation writes between its words.
const SPACE: u32 = 0x20;

/// A letter a set, a language or a text asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letter {
    pub name: String,
    /// Small capitals, joined forms and alternates have none.
    pub code: Option<u32>,
}

/// The glyphs of a set. One with a code point takes the glyph data's name for it, one without the glyph data's nice name;
/// either keeps the set's name where the glyph data does not know it.
pub fn of_set(data: &GlyphData, set: &GlyphSet) -> Vec<Letter> {
    let letter = |name: &str, code: Option<u32>| match code {
        Some(code) => Letter { name: data.by_code_point(code).map_or_else(|| name.to_string(), |r| r.name), code: Some(code) },
        None => Letter { name: data.canonical_name(name).unwrap_or_else(|| name.to_string()), code: None },
    };
    set.glyphs.iter().map(|g| letter(&g.name, g.code_point)).collect()
}

/// The languages a ready-made set has every letter of, the variants of a language as one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Covers {
    pub count: usize,
    /// The names of a few of them that say what the set is for: at most [`NAMED`].
    pub some: Vec<String>,
}

/// How many languages stand for a set, and how many of them are the ones most people use.
const NAMED: usize = 4;
const LARGEST: usize = 2;

/// What each ready-made set covers, by its id.
///
/// The largest languages alone say little: nearly every set of a script has them. So after the first [`LARGEST`] stand those
/// that the fewest sets of the script have, the ones with more speakers first. A set made for a region names the languages
/// of the region only.
pub fn covers() -> &'static HashMap<String, Covers> {
    static COVERS: OnceLock<HashMap<String, Covers>> = OnceLock::new();
    COVERS.get_or_init(|| sets::builtin().map(covers_of).unwrap_or_default())
}

fn covers_of(sets: &Sets) -> HashMap<String, Covers> {
    // Of the variants of a language in a script the plainest stands for it.
    let mut plain: BTreeMap<(&str, &str), &Language> = BTreeMap::new();
    let variant = |l: &Language| (l.id.matches('-').count(), l.id.clone());
    for language in sets.languages.iter().filter(|l| !l.characters.is_empty()) {
        let stands = plain.entry((&language.script, language.id.split('-').next().unwrap_or_default())).or_insert(language);
        if variant(language) < variant(stands) {
            *stands = language;
        }
    }
    let covered = |set: &GlyphSet| -> Vec<&Language> {
        let codes: HashSet<u32> = set.glyphs.iter().filter_map(|g| g.code_point).collect();
        let region = regions::languages_of(&set.id);
        let of_set = plain.values().copied().filter(|l| l.script == set.script && region.is_none_or(|r| r.contains(&l.id.as_str())));
        of_set.filter(|l| l.characters.iter().all(|c| codes.contains(c))).collect()
    };
    let all: Vec<(&GlyphSet, Vec<&Language>)> = sets.glyph_sets.iter().map(|set| (set, covered(set))).collect();
    let mut times: HashMap<(&str, &str), usize> = HashMap::new();
    // Nor do the letters A to Z of one case say which languages a set is for.
    let counts = |set: &GlyphSet| regions::languages_of(&set.id).is_none() && signs::also_called(&set.id).is_empty();
    for language in all.iter().filter(|(set, _)| counts(set)).flat_map(|(_, l)| l) {
        *times.entry((&language.script, &language.id)).or_default() += 1;
    }
    let named = |(set, mut languages): (&GlyphSet, Vec<&Language>)| {
        languages.sort_by_key(|l| (Reverse(l.speakers), l.name.clone()));
        let count = languages.len();
        if regions::languages_of(&set.id).is_none() {
            let rest = languages.get_mut(LARGEST..).unwrap_or_default();
            rest.sort_by_key(|l| times.get(&(l.script.as_str(), l.id.as_str())).copied().unwrap_or_default());
        }
        (set.id.clone(), Covers { count, some: languages.into_iter().take(NAMED).map(|l| l.name.clone()).collect() })
    };
    all.into_iter().map(named).collect()
}

/// The code points a new font needs for texts in a language: its letters, the marks they carry, its figures and its
/// punctuation, and the space. Joined forms and conjuncts have no code points, so they are not among them.
pub fn codes_of_language(language: &Language) -> BTreeSet<u32> {
    let all = [&language.characters, &language.marks, &language.figures, &language.punctuation];
    let writes = |c: &u32| char::from_u32(*c).is_some_and(|c| !c.is_whitespace() && !c.is_control());
    let mut codes: BTreeSet<u32> = all.into_iter().flatten().copied().filter(writes).collect();
    if !codes.is_empty() {
        codes.insert(SPACE);
    }
    codes
}

/// [`codes_of_language`] with the glyph data's names.
pub fn of_language(data: &GlyphData, language: &Language) -> Vec<Letter> {
    codes_of_language(language).into_iter().map(|code| Letter { name: data.nice_name(code), code: Some(code) }).collect()
}

/// The glyphs of a text as Add Glyphs reads it: names, characters, `uniXXXX` and ranges. Recipes are left out.
pub fn of_text(data: &GlyphData, text: &str) -> Result<Vec<Letter>, Error> {
    let wanted = items::resolve(data, &items::parse(text)?, false)?.glyphs;
    Ok(wanted.into_iter().map(|w| Letter { code: w.code_points.first().copied(), name: w.name }).collect())
}

/// `letters`, each once: a name or a code point that was there before is left out.
pub fn once(letters: impl IntoIterator<Item = Letter>) -> Vec<Letter> {
    let (mut names, mut codes) = (HashSet::new(), HashSet::new());
    let mut out = Vec::new();
    for letter in letters {
        if names.contains(&letter.name) || letter.code.is_some_and(|c| codes.contains(&c)) {
            continue;
        }
        names.insert(letter.name.clone());
        codes.extend(letter.code);
        out.push(letter);
    }
    out
}

/// The parts the glyph data builds `name` from, whether or not `font` has them; empty for a letter drawn as one.
pub fn parts(font: &Font, data: &GlyphData, name: &str) -> Vec<String> {
    glyphcraft_components::compose::composition_of(font, data, name).ok().flatten().unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_set_names_its_largest_languages_and_those_few_other_sets_have() {
        let language = |id: &str, speakers: u32, letters: &str| Language {
            id: id.into(),
            name: id.to_uppercase(),
            script: "latin".into(),
            speakers,
            characters: letters.chars().map(u32::from).collect(),
            ..Language::default()
        };
        let set = |id: &str, letters: &str| {
            let glyphs = letters.chars().map(|c| sets::SetGlyph { name: c.into(), code_point: Some(u32::from(c)) }).collect();
            GlyphSet { id: id.into(), name: id.into(), script: "latin".into(), default: false, glyphs }
        };
        let languages = vec![
            language("a", 90, "a"),
            language("b", 80, "ab"),
            language("c", 70, "a"),
            language("c-XX", 70, "a"),
            language("d", 60, "ab"),
            language("e", 5, "abc"),
            language("f", 50, "x"),
        ];
        let covers = covers_of(&Sets { languages, glyph_sets: vec![set("small", "ab"), set("large", "abc"), set("signs", "?")], ..Sets::default() });
        assert_eq!(covers["small"], Covers { count: 4, some: ["A", "B", "C", "D"].map(String::from).to_vec() });
        assert_eq!(covers["large"], Covers { count: 5, some: ["A", "B", "E", "C"].map(String::from).to_vec() });
        assert_eq!(covers["signs"], Covers::default());
    }

    #[test]
    fn the_set_for_western_europe_names_languages_of_western_europe() {
        let region = &covers()["latin-western-europe"];
        assert_eq!(region.count, regions::languages_of("latin-western-europe").unwrap().len());
        assert_eq!(region.some, ["English", "Spanish", "French", "Portuguese"]);
    }
}
