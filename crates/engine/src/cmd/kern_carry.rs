//! The kerning of a master that comes from a font whose glyphs are in other kerning groups.

use std::collections::HashMap;

use glyphcraft_interp::kern_groups::{KernGroups, own_kern_groups};
use glyphcraft_model::{Font, GlyphTable, Kerning};
use glyphcraft_spacing::kerning::{Direction, SideGroups, regrouped};

/// The groups that a master's pairs of `direction` name: `own`, which a UFO's master can have
/// ([`own_kern_groups`]), else those of the glyphs of `font`.
pub(super) fn side_groups<'a>(font: &'a Font, own: Option<&'a KernGroups>, direction: Direction) -> SideGroups<'a> {
    fn names(groups: &HashMap<String, String>) -> HashMap<&str, &str> {
        groups.iter().map(|(glyph, group)| (glyph.as_str(), group.as_str())).collect()
    }
    match (own, direction) {
        (Some(own), Direction::Ltr) => SideGroups { first: names(&own.first), second: names(&own.second) },
        (Some(own), Direction::Rtl) => SideGroups { first: names(&own.second), second: names(&own.first) },
        _ => SideGroups::of(font.glyphs.as_arcs(), direction),
    }
}

/// The kerning of master `master` of `other`, still under its id and with every context of `other`,
/// for a font with the glyphs `into`: each two glyphs both fonts have keep their value there. The
/// second is whether pairs of groups became pairs of glyphs. `None` when that makes too many
/// ([`glyphcraft_spacing::kerning::MAX_REGROUPED_PAIRS`]).
pub(super) fn kerning_for(other: &Font, master: &str, into: &GlyphTable) -> Option<(Kerning, bool)> {
    let shared: Vec<&str> = other.glyphs.iter().filter(|g| into.get(&g.name).is_some()).map(|g| g.name.as_str()).collect();
    // A UFO's master can group the glyphs its own way.
    let own = own_kern_groups(other, master);
    let mut out = Kerning { context: other.kerning.context.clone(), ..Kerning::default() };
    let mut flattened = false;
    for direction in Direction::ALL {
        let Some(entry) = direction.table(&other.kerning).0.iter().find(|m| m.master == master) else { continue };
        let from = side_groups(other, own.as_ref(), direction);
        let made = regrouped(entry, &from, &SideGroups::of(into.as_arcs(), direction), &shared)?;
        flattened |= made.flattened;
        if !made.kerning.firsts.is_empty() {
            direction.table_mut(&mut out).0.push(made.kerning);
        }
    }
    Some((out, flattened))
}
