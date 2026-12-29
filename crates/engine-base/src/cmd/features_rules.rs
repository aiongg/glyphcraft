//! Part of `cmd::features_rules`: what more than one area uses of it.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};

use glyphcraft_features::EntryRef;
use glyphcraft_features::rules::EntryRules;
use glyphcraft_features::rules::sets::Sets;
use glyphcraft_features::tokens::{self, TokenValue};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font};

use super::features_compile::snippet_of;

/// Most rules one page holds.
pub const MAX_PAGE: usize = 1_000;

/// Most glyphs of one set a rule lists.
pub const MAX_SET_GLYPHS: usize = 5_000;

/// What the rules of a font say about each other: which features run a named lookup.
pub fn lookup_users(read: &[(EntryRef, EntryRules)], features: &Features) -> HashMap<String, BTreeSet<String>> {
    let mut inner: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut work: Vec<(&str, &str)> = Vec::new();
    for (entry, rules) in read {
        if snippet_of(features, *entry).is_none_or(|e| e.disabled) {
            continue;
        }
        for rule in rules.rules.iter().filter(|r| !r.is_off()) {
            let letters = rule.pattern.before.iter().chain(&rule.pattern.input).chain(&rule.pattern.after);
            for name in letters.flat_map(|i| &i.lookups).chain(&rule.runs) {
                match (&rule.place.feature, &rule.place.lookup) {
                    (Some(feature), _) => work.push((feature.as_str(), name.as_str())),
                    (None, Some(lookup)) => inner.entry(lookup.as_str()).or_default().push(name.as_str()),
                    (None, None) => {}
                }
            }
        }
    }
    let mut out: HashMap<String, BTreeSet<String>> = HashMap::new();
    while let Some((feature, name)) = work.pop() {
        if out.entry(name.to_string()).or_default().insert(feature.to_string()) {
            work.extend(inner.get(name).into_iter().flatten().map(|next| (feature, *next)));
        }
    }
    out
}

/// `f` with the glyphs behind the letters of `read`, the rules of `features`: the code of `font`, or code to replace it.
pub fn with_sets<R>(font: &Font, data: &GlyphData, features: &Features, read: &[(EntryRef, EntryRules)], f: impl FnOnce(&mut Sets<'_>) -> R) -> R {
    let names: HashSet<&str> = font.glyphs.as_arcs().iter().map(|g| g.name.as_str()).collect();
    let known = |name: &str| names.contains(name);
    // The values of the first master, read when a `$[…]` token asks for them.
    let values = OnceCell::new();
    let tokens_read: RefCell<HashMap<String, Option<Vec<String>>>> = RefCell::new(HashMap::new());
    let token = |text: &str| -> Option<Vec<String>> {
        if let Some(done) = tokens_read.borrow().get(text) {
            return done.clone();
        }
        let values = values.get_or_init(|| {
            let master = font.default_master().ok()?.id.clone();
            glyphcraft_compile::token_values(font, data, &master).ok()
        });
        let found = values.as_ref().and_then(|v| match tokens::evaluate(text, v) {
            Ok(TokenValue::Glyphs(glyphs)) => Some(glyphs),
            _ => None,
        });
        tokens_read.borrow_mut().insert(text.to_string(), found.clone());
        found
    };
    f(&mut Sets::new(features, read, &known, &token))
}
