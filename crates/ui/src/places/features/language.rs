//! The languages the feature code of a font names, for rules that hold in one of them only.

use std::borrow::Cow;
use std::sync::Arc;

use glyphcraft_engine::features::glyph_refs::{Kind, text, tokenize};
use glyphcraft_model::{Features, Font, Snippet};

use super::fill;
use super::words::RuleWords;
use crate::app::tongue::Tongue;
use crate::places::shared::scripts;

/// Most languages listed, and the longest code read for them.
const MOST: usize = 500;
const LONGEST: usize = 4 << 20;

/// A script and a language of it by their tags; an empty language is every one of the script.
pub type Language = (String, String);

/// The languages of a font.
#[derive(Default)]
pub struct Languages {
    features: Option<Arc<Features>>,
    pub list: Vec<Language>,
}

impl Languages {
    pub fn sync(&mut self, features: &Arc<Features>) {
        if self.features.as_ref().is_some_and(|f| Arc::ptr_eq(f, features)) {
            return;
        }
        self.features = Some(Arc::clone(features));
        self.list = named(features);
    }
}

/// Every language the code names: where the font says which ones it has, and where it has rules for one.
fn named(features: &Features) -> Vec<Language> {
    let mut out: Vec<Language> = Vec::new();
    for entry in features.prefixes.iter().chain(&features.features) {
        of_entry(entry, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

fn of_entry(entry: &Snippet, out: &mut Vec<Language>) {
    let code = entry.code.as_str();
    if code.len() > LONGEST {
        return;
    }
    let toks = tokenize(code);
    let mut script = String::new();
    for statement in toks.split(|t| matches!(t.kind, Kind::Punct(b';' | b'{' | b'}'))) {
        let mut words = statement.iter().map(|t| text(code, t));
        let found = match (words.next(), words.next(), words.next()) {
            (Some("languagesystem"), Some(script), Some(language)) => (script.to_string(), language),
            (Some("script"), Some(tag), None) => {
                script = tag.to_string();
                (script.clone(), "dflt")
            }
            (Some("language"), Some(language), _) if !script.is_empty() => (script.clone(), language),
            _ => continue,
        };
        let (script, language) = found;
        // `DFLT dflt` is where every language begins.
        if script != "DFLT" && out.len() < MOST {
            let one = (script, if language == "dflt" { String::new() } else { language.to_string() });
            if !out.contains(&one) {
                out.push(one);
            }
        }
    }
}

/// The language one calls `text`, by its name or its tag: one of `list`, else one of the registry in the script of the
/// font.
pub fn find(words: &RuleWords, text: &str, list: &[Language], font: &Font) -> Option<Language> {
    find_in(&Tongue::default(), words, text, list, font)
}

/// [`find`] for a name in the language of `t` or in English.
pub fn find_in(t: &Tongue, words: &RuleWords, text: &str, list: &[Language], font: &Font) -> Option<Language> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let same = |other: &str| other.eq_ignore_ascii_case(text);
    if let Some(one) =
        list.iter().find(|l| same(&name_in(t, words, l, list)) || same(&name(words, l, list)) || same(if l.1.is_empty() { &l.0 } else { &l.1 }))
    {
        return Some(one.clone());
    }
    let english = if t.is_english() { Vec::new() } else { t.english_of(text) };
    let called = || std::iter::once(text).chain(english.iter().map(String::as_str));
    if let Some(script) = called().find_map(glyphcraft_engine::script_tag) {
        return Some((script, String::new()));
    }
    let tag = called().find_map(glyphcraft_engine::language_tag).or_else(|| glyphcraft_engine::language_name(text).map(|_| text.to_string()))?;
    let named = list.first().map(|(script, _)| script.clone());
    let script = named.or_else(|| scripts::main_of(font).and_then(glyphcraft_engine::script_tag));
    Some((script.unwrap_or_else(|| "latn".to_string()), tag))
}

/// What a language is called: with its script when `others` holds the same one in another script.
pub fn name(words: &RuleWords, language: &Language, others: &[Language]) -> String {
    name_in(&Tongue::default(), words, language, others)
}

/// [`name`] in the language of `t`. A tag without a name stays.
pub fn name_in(t: &Tongue, words: &RuleWords, (script, language): &Language, others: &[Language]) -> String {
    let script_name = glyphcraft_engine::script_name(script).map_or(Cow::Borrowed(script.as_str()), |name| t.name(name));
    if language.is_empty() {
        return fill(words.all_of.as_str(), "script", &script_name);
    }
    let own = glyphcraft_engine::language_name(language).map_or(Cow::Borrowed(language.as_str()), |name| t.name(name));
    let twice = others.iter().any(|(s, l)| l == language && s != script);
    if twice { fill(&fill(words.in_script.as_str(), "language", &own), "script", &script_name) } else { own.into_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_come_from_the_code_of_the_font() {
        let entry = |code: &str| Snippet { code: code.into(), ..Snippet::default() };
        let features = Features {
            prefixes: vec![entry("languagesystem DFLT dflt;\nlanguagesystem arab URD ; # languagesystem latn XXX;\n")],
            features: vec![entry("script latn;\nlanguage ROM exclude_dflt;\nsub a by b;")],
            ..Features::default()
        };
        let of = |s: &str, l: &str| (s.to_string(), l.to_string());
        assert_eq!(named(&features), [of("arab", "URD"), of("latn", ""), of("latn", "ROM")]);
        assert_eq!(name(&RuleWords::default(), &of("latn", "ROM"), &[]), "Romanian");
        let find = |text: &str| find(&RuleWords::default(), text, &named(&features), &Font::new("Test"));
        assert_eq!(find("urdu"), Some(of("arab", "URD")));
        assert_eq!(find("Turkish"), Some(of("arab", "TRK")), "in the first script the font names");
        assert_eq!(find("nothing"), None);
    }
}
