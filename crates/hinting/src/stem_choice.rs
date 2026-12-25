//! The stem a Stem instruction can be set to: Auto, No Stem, or one of the TT stems that suit its direction. The
//! canvas menu's Set Stem Reference and the Info box's stem pop-up list the same choices.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use glyphcraft_model::{Font, Layer};

use crate::settings::{HintSettings, main_master};
use crate::tt::{Direction, StemRef, TtInstruction, TtKind, tt_instructions};

/// A choice in the zone or stem pop-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Auto,
    None,
    Named(String),
}

impl Choice {
    /// The value the commands take: `auto`, `none` or the stem's name.
    pub fn param(&self) -> &str {
        match self {
            Choice::Auto => "auto",
            Choice::None => "none",
            Choice::Named(name) => name,
        }
    }

    /// The label a menu shows.
    pub fn label(&self) -> &str {
        match self {
            Choice::Auto => "Auto",
            Choice::None => "No Stem",
            Choice::Named(name) => name,
        }
    }
}

/// What the commands take for the automatic choice and for none.
fn is_word(name: &str) -> bool {
    matches!(name, "auto" | "none")
}

/// The names commands show and take for the listed entries, in order: an entry's own, except that one named as a word
/// for no entry is numbered past the names listed (`none 2`), or choosing it would choose the word. Lists of several
/// masters are matched by the names as stated, never by these.
fn references<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let names: Vec<&str> = names.collect();
    let stated: HashSet<&str> = names.iter().copied().collect();
    let mut next: BTreeMap<&str, usize> = BTreeMap::new();
    names
        .iter()
        .map(|&name| {
            if !is_word(name) {
                return name.to_string();
            }
            let number = next.entry(name).or_insert(2);
            loop {
                let numbered = format!("{name} {number}");
                *number = number.saturating_add(1);
                if !stated.contains(numbered.as_str()) {
                    return numbered;
                }
            }
        })
        .collect()
}

impl HintSettings {
    /// The names instructions refer to the TT zones by, in the order of [`HintSettings::tt_zones`].
    pub fn zone_references(&self) -> Vec<String> {
        references(self.tt_zones.iter().map(|z| z.name.as_str()))
    }

    /// The names instructions refer to the TT stems by, in the order of [`HintSettings::tt_stems`].
    pub fn stem_references(&self) -> Vec<String> {
        references(self.tt_stems.iter().map(|s| s.name.as_str()))
    }

    /// The name of TT zone `index` among [`HintSettings::zone_references`].
    pub fn zone_reference(&self, index: usize) -> Option<String> {
        let own = &self.tt_zones.get(index)?.name;
        if is_word(own) { self.zone_references().into_iter().nth(index) } else { Some(own.clone()) }
    }

    /// The name of TT stem `index` among [`HintSettings::stem_references`].
    pub fn stem_reference(&self, index: usize) -> Option<String> {
        let own = &self.tt_stems.get(index)?.name;
        if is_word(own) { self.stem_references().into_iter().nth(index) } else { Some(own.clone()) }
    }
}

/// The names of the TT stems that apply to `glyph` and suit Stem instructions of `direction`: a vertical Stem
/// instruction measures a horizontal stem, and the other way round.
pub fn stem_names_for(font: &Font, settings: &HintSettings, glyph: &str, direction: Direction) -> Vec<String> {
    let names = settings.stem_references();
    settings
        .tt_stems_for(font, glyph)
        .into_iter()
        .filter(|&i| settings.tt_stems.get(i).is_some_and(|st| st.horizontal == (direction == Direction::Vertical)))
        .filter_map(|i| names.get(i).cloned())
        .collect()
}

/// The stem choices for the instructions `chosen` (positions in the instruction list of `layer`, a layer of
/// `glyph`): Auto, No Stem, then the TT stems their direction takes (none when the Stem instructions differ in
/// direction), each with whether every chosen Stem instruction has it. Empty when nothing is chosen or a chosen
/// instruction is not a Stem.
pub fn stem_choices(font: &Font, glyph: &str, layer: &Layer, chosen: &BTreeSet<usize>) -> Vec<(Choice, bool)> {
    let list: Vec<TtInstruction> = tt_instructions(layer).map(|v| v.into_iter().map(|(_, t)| t).collect()).unwrap_or_default();
    let selected: Vec<&TtInstruction> = chosen.iter().filter_map(|&i| list.get(i)).collect();
    if selected.is_empty() || !selected.iter().all(|t| matches!(t.kind, TtKind::Stem { .. })) {
        return Vec::new();
    }
    let settings = HintSettings::for_master(font, &main_master(font)).ok();
    let stem_name = |i: usize| settings.as_ref().and_then(|s| s.stem_reference(i));
    let current = shared(selected.iter().filter_map(|t| match &t.kind {
        TtKind::Stem { stem: StemRef::Auto, .. } => Some(Choice::Auto),
        TtKind::Stem { stem: StemRef::NoStem, .. } => Some(Choice::None),
        TtKind::Stem { stem: StemRef::Index(i), .. } => stem_name(*i).map(Choice::Named),
        _ => None,
    }));
    let names = match (&settings, shared(selected.iter().map(|t| t.direction))) {
        (Some(s), Some(d)) => stem_names_for(font, s, glyph, d),
        _ => Vec::new(),
    };
    [Choice::Auto, Choice::None]
        .into_iter()
        .chain(names.into_iter().map(Choice::Named))
        .map(|c| {
            let on = current.as_ref() == Some(&c);
            (c, on)
        })
        .collect()
}

/// The value the items share, if they share one.
fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    let mut rest = values;
    rest.all(|v| v == first).then_some(first)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{Font, Keyed, StemDef};

    use super::*;

    #[test]
    fn no_stem_is_offered_under_a_word_of_the_commands() {
        let mut font = Font::new("T");
        font.stems.edit().extend(["none", "none 2", "auto"].map(|n| StemDef { name: n.into(), horizontal: true, ..StemDef::default() }));
        if let Some(m) = Arc::make_mut(&mut font.masters).first_mut() {
            m.stem_values = Keyed::as_read(vec![20.0, 80.0, 90.0]);
        }
        let settings = HintSettings::for_master(&font, &main_master(&font)).unwrap();
        // Past the names listed, so that no two stems answer to one.
        assert_eq!(stem_names_for(&font, &settings, "a", Direction::Vertical), ["none 3", "none 2", "auto 2"]);
        assert_eq!(settings.stem_reference(0).as_deref(), Some("none 3"));
        // The stems themselves keep their names, which match them across masters.
        assert_eq!(settings.tt_stems.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["none", "none 2", "auto"]);
    }
}
