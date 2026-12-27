//! Part of `cmd::autospace`: what more than one area uses of it.

use std::collections::HashSet;

use glyphcraft_components::ComponentIndex;
use glyphcraft_model::Font;

use super::*;

/// `names` with every composite after the glyphs of `names` it is built from. Moving a base glyph's outline moves it in
/// its composites too, so a composite placed by hand is measured once its bases stand where they will stay.
pub fn bases_first(font: &Font, names: Vec<String>) -> Vec<String> {
    let mut last = ComponentIndex::new(font).dependents(names.iter().map(String::as_str));
    {
        let given: HashSet<&str> = names.iter().map(String::as_str).collect();
        last.retain(|n| given.contains(n.as_str()));
    }
    if last.is_empty() {
        return names;
    }
    let late: HashSet<&str> = last.iter().map(String::as_str).collect();
    names.iter().filter(|n| !late.contains(n.as_str())).cloned().chain(last.iter().cloned()).collect()
}
