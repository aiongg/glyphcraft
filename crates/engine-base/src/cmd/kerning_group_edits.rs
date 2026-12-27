//! Part of `cmd::kerning_group_edits`: what more than one area uses of it.

pub mod version;

pub use version::Version;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_interp::kern_groups::{KernGroups, own_kern_groups};
use glyphcraft_model::{Font, Kerning, MasterKerning, side_group};
use glyphcraft_spacing::kerning::group_edits::{self, Regrouping, TooMany};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, SideGroups, facing};
use glyphcraft_spacing::metrics_source;

use super::kern_carry::side_groups;
use super::*;
use crate::EngineError;
use version::Beside;

pub fn bad(command: &'static str, message: String) -> EngineError {
    EngineError::BadParams { command: command.into(), message }
}

pub fn too_many(command: &'static str) -> impl Fn(TooMany) -> EngineError {
    move |why| bad(command, why.to_string())
}

/// The glyphs whose kerning has to be right between the masters too.
pub struct Touched<'a> {
    /// Asked as [`group_edits::between_masters`] asks for them.
    pub named: &'a dyn Fn(&str, Option<&str>) -> bool,
    /// The two glyphs, the first and the second, that need nothing for it.
    pub settled: &'a dyn Fn(Direction, &str, &str) -> bool,
}

/// Gives every master's pairs in every direction that `side` faces to `edit`, with the groups that
/// master read them with in `before` and reads them with now, and stores what it returns. The last
/// argument tells whether the master shows these pairs: one that is linked to another does not.
///
/// Then the glyphs `touched` get the pairs that keep their kerning in the instances between the masters too
/// ([`group_edits::between_masters`]). A pair of theirs whose masters did not agree on it before gets the value between
/// them as well. Gives how many, in each master that shows them. Kerning that stays the same is not stored again.
pub fn each_table(
    command: &'static str,
    font: &mut Font,
    before: &Font,
    side: GroupSide,
    touched: Option<Touched<'_>>,
    mut edit: impl FnMut(Direction, &MasterKerning, Regrouping<'_>, bool) -> Result<MasterKerning>,
) -> Result<HashMap<(Direction, String), usize>> {
    let after = font.clone();
    let shows = |master: &str| metrics_source(&after, master).is_some_and(|m| m.id == master);
    let mut added = HashMap::new();
    let mut changes = false;
    let glyphs: Vec<&str> = after.glyphs.iter().map(|g| g.name.as_str()).collect();
    let mut kerning = Kerning::clone(&after.kerning);
    for direction in Direction::ALL {
        let Some(position) = [Position::First, Position::Second].into_iter().find(|p| facing(direction, *p) == side) else { continue };
        let table = direction.table_mut(&mut kerning);
        for entry in &mut table.0 {
            crate::work::check()?;
            let (was, now) = (own_kern_groups(before, &entry.master), own_kern_groups(&after, &entry.master));
            let (from, to) = (side_groups(before, was.as_ref(), direction), side_groups(&after, now.as_ref(), direction));
            let regrouping = Regrouping { direction, position, before: &from, after: &to, glyphs: &glyphs };
            let edited = edit(direction, entry, regrouping, shows(&entry.master))?;
            changes |= *entry != edited;
            *entry = edited;
        }
        let tables = table.0.len();
        table.0.retain(|m| !m.firsts.is_empty());
        changes |= table.0.len() != tables;
        let Some(Touched { named, settled }) = &touched else { continue };
        crate::work::check()?;
        let own: Vec<Option<KernGroups>> = table.0.iter().map(|m| own_kern_groups(&after, &m.master)).collect();
        let own: Vec<Option<SideGroups<'_>>> = own.iter().map(|o| o.as_ref().map(|o| side_groups(&after, Some(o), direction))).collect();
        let shared = side_groups(&after, None, direction);
        let counts = group_edits::between_masters(table, &own, &shared, position, *named, &|first, second| settled(direction, first, second))
            .map_err(too_many(command))?;
        changes |= counts.iter().any(|count| *count > 0);
        let counted = table.0.iter().zip(counts).filter(|(m, count)| *count > 0 && shows(&m.master));
        added.extend(counted.map(|(m, count)| ((direction, m.master.clone()), count)));
    }
    if changes {
        font.kerning = Arc::new(kerning);
    }
    Ok(added)
}

/// Whether a pair of `font` has on the side `side` a glyph or a group that `named` picks; it is asked with whether it is
/// a group and its name.
fn pairs_name(font: &Font, side: GroupSide, named: impl Fn(bool, &str) -> bool) -> bool {
    let picks = |stored: &str| side_group(stored).map_or_else(|| named(false, stored), |group| named(true, group));
    Direction::ALL.into_iter().any(|direction| {
        let mut firsts = direction.table(&font.kerning).0.iter().flat_map(|m| &m.firsts);
        if facing(direction, Position::First) == side {
            firsts.any(|f| picks(&f.first))
        } else if facing(direction, Position::Second) == side {
            firsts.any(|f| f.seconds.iter().any(|(second, _)| picks(second)))
        } else {
            false
        }
    })
}

/// What came along with the groups in the same step.
pub enum Along<'a> {
    Nothing,
    /// Whole tables, by direction and master, whose pairs were made for the groups.
    Tables(&'a dyn Fn(Direction, &str) -> bool),
    /// Glyphs, groups and pairs of another version of the font.
    Version(&'a Version<'a>),
}

/// Adds the pairs by which the glyphs that came into a group on `side` since `before` keep what pairs of their own gave
/// them, in every master and direction. They take the value of the group where they had no such pair. A glyph that `before`
/// lacks was not kerned, so it has what its group and the pairs under its name give.
///
/// Called with the pairs of the same step written: a pair that is new or has another value came along with the groups and
/// is not kept as an exception. Where another version decides a value as the font now does, the value is that version's.
pub fn keep_own_values(command: &'static str, font: &mut Font, before: &Font, side: GroupSide, along: &Along<'_>) -> Result<()> {
    let after = font.clone();
    let mut entered: HashSet<&str> = HashSet::new();
    let mut groups: HashSet<&str> = HashSet::new();
    for glyph in after.glyphs.iter() {
        let Some(group) = side.of(&glyph.kern_groups) else { continue };
        if before.glyph(&glyph.name).is_some_and(|was| side.of(&was.kern_groups) != Some(group)) {
            entered.insert(&glyph.name);
            groups.insert(group);
        }
    }
    if entered.is_empty() || !pairs_name(&after, side, |is_group, name| !is_group && entered.contains(name)) {
        return Ok(());
    }
    let beside = if let Along::Version(version) = along { Some(Beside::read(&after, version, side)) } else { None };
    let settled = |direction: Direction, master: Option<&str>, first: &str, second: &str| {
        beside.as_ref().is_some_and(|beside| beside.alike(direction, master, first, second))
    };
    let touched = Touched {
        named: &|group, glyph| glyph.map_or_else(|| groups.contains(group), |glyph| entered.contains(glyph)),
        settled: &|direction, first, second| settled(direction, None, first, second),
    };
    each_table(command, font, before, side, Some(touched), |direction, entry, regrouping, _| {
        if let Along::Tables(whole) = along
            && whole(direction, &entry.master)
        {
            return Ok(entry.clone());
        }
        let none = MasterKerning { master: entry.master.clone(), firsts: Vec::new() };
        let was = direction.table(&before.kerning).0.iter().find(|m| m.master == entry.master).unwrap_or(&none);
        let settled = |first: &str, second: &str| settled(direction, Some(entry.master.as_str()), first, second);
        group_edits::entered(was, entry, regrouping, &entered, &settled).map_err(too_many(command))
    })?;
    Ok(())
}

/// [`keep_own_values`] on every side.
pub fn keep_all_own_values(command: &'static str, font: &mut Font, before: &Font, along: &Along<'_>) -> Result<()> {
    GroupSide::ALL.into_iter().try_for_each(|side| keep_own_values(command, font, before, side, along))
}
