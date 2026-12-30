//! What can be added to the Languages section: every language, country, script and character set, with how much of it the
//! font has.

use std::collections::{HashMap, HashSet};

use glyphcraft_glyphdata::countries::{Country, countries, country};
use glyphcraft_glyphdata::sets::{GlyphSet, builtin};

use super::{COUNTRIES, Catalog, DEFAULT_VISIBLE_SCRIPTS, Expected, LanguageSet};
use crate::{QueryError, fail, short};

/// What an entry stands for.
#[derive(Clone, Debug)]
pub enum OfferedKind<'a> {
    Language(&'a LanguageSet),
    Country(&'static Country),
    /// The id of the script, and how many languages are written in it.
    Script(String, usize),
    Set(&'static GlyphSet),
}

/// An entry that is or can be in the Languages section.
#[derive(Clone, Debug)]
pub struct Offered<'a> {
    pub kind: OfferedKind<'a>,
    /// It is listed: a script by choice or because the font has glyphs of it, another entry when it was chosen itself. A
    /// language that only shows as one of all languages of its script is not.
    pub listed: bool,
    /// How many glyphs it needs, and how many of them the font has.
    pub needs: usize,
    pub has: usize,
}

impl Offered<'_> {
    /// The id the entry is chosen by ([`Catalog::with_visible_scripts`]).
    pub fn id(&self) -> String {
        match &self.kind {
            OfferedKind::Language(language) => format!("{}/{}", language.script, language.id),
            OfferedKind::Country(country) => format!("{COUNTRIES}/{}", country.code),
            OfferedKind::Script(script, _) => script.clone(),
            OfferedKind::Set(set) => format!("{}/{}", set.script, set.id),
        }
    }
}

impl<'a> Catalog<'a> {
    /// Every language, in the order given; the countries by continent; the scripts that have languages, are listed at the
    /// start or are listed now, by id; the character sets in their order. A script needs what all its languages need.
    pub fn offered(&self) -> Vec<Offered<'a>> {
        let named = self.named();
        let chosen: HashSet<(&str, &str)> = self.chosen.iter().map(|(script, id)| (script.as_str(), id.as_str())).collect();
        let entry = |kind, listed, ids: &[usize]| {
            let has = ids.iter().filter(|&&id| self.hit(id).is_some_and(|hit| hit.drawn)).count();
            Offered { kind, listed, needs: ids.len(), has }
        };
        let mut out = Vec::new();
        let mut scripts: HashMap<&str, usize> = DEFAULT_VISIBLE_SCRIPTS.iter().map(|script| (*script, 0)).collect();
        for (language, ids) in self.languages.iter().zip(&named.sets) {
            *scripts.entry(&language.script).or_default() += 1;
            out.push(entry(OfferedKind::Language(language), chosen.contains(&(language.script.as_str(), language.id.as_str())), ids));
        }
        let places = self.language_places();
        for country in countries() {
            out.push(entry(OfferedKind::Country(country), chosen.contains(&(COUNTRIES, country.code)), &self.country_ids(country, &places)));
        }
        let shown = self.shown_scripts();
        for script in &shown {
            scripts.entry(script).or_default();
        }
        let mut scripts: Vec<(&str, usize)> = scripts.into_iter().collect();
        scripts.sort_unstable();
        for (script, languages) in scripts {
            let ids = named.scripts.get(script).map_or(&[][..], Vec::as_slice);
            out.push(entry(OfferedKind::Script(script.to_string(), languages), shown.iter().any(|own| own == script), ids));
        }
        for set in builtin().map(|data| data.glyph_sets.as_slice()).unwrap_or_default() {
            let expected = self.set_expected(set);
            out.push(Offered {
                kind: OfferedKind::Set(set),
                listed: chosen.contains(&(set.script.as_str(), set.id.as_str())),
                needs: expected.len(),
                has: expected.iter().filter(|expected| self.has_drawn(expected)).count(),
            });
        }
        out
    }

    /// What the entries `ids` need together, each glyph once, with whether the font has it. The counts are those of
    /// [`Catalog::offered`]. A script id stands for all languages of the script.
    pub fn needed(&self, ids: &[&str]) -> Result<Vec<(Expected, bool)>, QueryError> {
        let named = self.named();
        let places = self.language_places();
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        for id in ids {
            let expected: Vec<Expected> = match id.split_once('/') {
                None => super::check_script_id(id, self.env.data)
                    .map(|script| named.scripts.get(&script).map_or(&[][..], Vec::as_slice))?
                    .iter()
                    .map(|&id| named.expected(id, self.env.data))
                    .collect(),
                Some((COUNTRIES, code)) => {
                    let Some(country) = country(code) else { return fail(format!("there is no country `{}`", short(code))) };
                    self.country_ids(country, &places).into_iter().map(|id| named.expected(id, self.env.data)).collect()
                }
                Some((script, own)) => {
                    let language = places.get(own).copied().filter(|&at| self.languages.get(at).is_some_and(|l| l.script == script));
                    match (language.and_then(|at| named.sets.get(at)), super::character_set(script, own)) {
                        (Some(ids), _) => ids.iter().map(|&id| named.expected(id, self.env.data)).collect(),
                        (None, Some(set)) => self.set_expected(set),
                        (None, None) => return fail(format!("there is no language or character set `{}`", short(id))),
                    }
                }
            };
            for expected in expected {
                if seen.insert(expected.name.clone()) {
                    let there = self.present(&expected);
                    out.push((expected, there));
                }
            }
        }
        Ok(out)
    }
}
