//! The countries, each with its official and widely used languages (`data/countries.txt`, made from the Unicode CLDR by
//! `examples/countries.rs`, which states what counts as widely used). The file names the languages as CLDR does; here
//! they become the languages of [`crate::sets`].

use std::collections::HashSet;
use std::sync::OnceLock;

use crate::sets::builtin;

const COUNTRIES: &str = include_str!("../data/countries.txt");

/// Languages CLDR counts apart and gives no letters of their own: their letters are those of the second.
const SAME_LETTERS: &[(&str, &str)] = &[("nb", "no"), ("nn", "no")];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Country {
    /// The two letters of ISO 3166 (`TW`).
    pub code: &'static str,
    /// The English name.
    pub name: &'static str,
    /// Other English names (`Turkey`, `UK`).
    pub other_names: Vec<&'static str>,
    /// Its names in its languages, that of the most used one first. Empty where they are the English one.
    pub own_names: Vec<&'static str>,
    pub continent: &'static str,
    /// The ids of its languages in [`crate::sets::Sets::languages`], the most used first; one written in several scripts
    /// can be there with each.
    pub languages: Vec<String>,
}

/// The countries, by continent, then name. A country none of whose languages we have letters for is left out.
pub fn countries() -> &'static [Country] {
    static ALL: OnceLock<Vec<Country>> = OnceLock::new();
    ALL.get_or_init(read)
}

/// The country with this code.
pub fn country(code: &str) -> Option<&'static Country> {
    countries().iter().find(|country| country.code == code)
}

fn listed(text: &'static str) -> Vec<&'static str> {
    text.split('|').filter(|name| !name.is_empty()).collect()
}

/// Our languages for CLDR's `id` in a country: the form for this country, else the language itself, else what there is of
/// the language in other scripts.
fn known(ids: &HashSet<&str>, id: &str, country: &str) -> Vec<String> {
    let id = id.replace('_', "-");
    let id = SAME_LETTERS.iter().find(|(own, _)| *own == id).map_or(id.as_str(), |(_, same)| same);
    let here = format!("{id}-{country}");
    if let Some(found) = [here.as_str(), id].into_iter().find(|id| ids.contains(id)) {
        return vec![found.to_string()];
    }
    let language = |id: &str| id.split('-').next().map(str::to_string);
    let mut others: Vec<String> = ids.iter().filter(|own| language(own) == language(id)).map(|own| (*own).to_string()).collect();
    others.sort_unstable();
    others
}

fn read() -> Vec<Country> {
    let Ok(sets) = builtin() else { return Vec::new() };
    let ids: HashSet<&str> = sets.languages.iter().map(|language| language.id.as_str()).collect();
    let lines = || COUNTRIES.lines().filter(|line| !line.starts_with('#'));
    let continents: Vec<(&str, &str)> = lines().filter_map(|line| line.strip_prefix('@')?.split_once('\t')).collect();
    let mut out: Vec<(usize, Country)> = Vec::new();
    for line in lines().filter(|line| !line.starts_with('@')) {
        let mut fields = line.split('\t');
        let mut next = || fields.next().unwrap_or_default();
        let (code, place, name, other_names, own_names, used) = (next(), next(), next(), listed(next()), listed(next()), next());
        let Some((at, (_, continent))) = continents.iter().enumerate().find(|(_, (own, _))| *own == place) else { continue };
        let mut languages: Vec<String> = Vec::new();
        for id in used.split_whitespace().flat_map(|id| known(&ids, id, code)) {
            if !languages.contains(&id) {
                languages.push(id);
            }
        }
        if !languages.is_empty() {
            out.push((at, Country { code, name, other_names, own_names, continent, languages }));
        }
    }
    // Åland Islands stand among the A.
    let key = |name: &str| name.replace('Å', "A").to_lowercase();
    out.sort_by_key(|(at, country)| (*at, key(country.name)));
    out.into_iter().map(|(_, country)| country).collect()
}
