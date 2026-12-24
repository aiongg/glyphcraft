//! Changes of whole kerning groups that take the pairs along, in every master and direction, as one
//! undo step: `kerning.deleteGroup`, `kerning.joinGroups` and `kerning.newGroup`. The pairs of one
//! master are worked out by `glyphcraft_spacing::kerning::group_edits`.
//!
//! Glyphs come into groups in other ways too: by the group setters, Build Kerning Groups, an import, a paste. Those call
//! [`keep_own_values`] once the groups are set, so that no glyph loses what a pair of its own gave it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_interp::kern_groups::{KernGroups, own_kern_groups};
use glyphcraft_model::{Font, Kerning, MasterKerning, side_group};
use glyphcraft_spacing::kerning::group_edits::{self, Join, Regrouping};
use glyphcraft_spacing::kerning::{
    Direction, GroupSide, MAX_REGROUPED_PAIRS, Position, Side, SideGroups, check_group_name, facing, group_exists, group_list, members,
};
use glyphcraft_spacing::metrics_source;
use serde_json::{Value, json};

use super::autokern::{group_name, group_slot};
use super::kern_carry::side_groups;
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "kerning.deleteGroup",
            "Delete Kerning Group",
            [],
            None,
            "{side: \"left\"|\"right\"|\"top\"|\"bottom\" (the side of the glyphs, as in kerning.listGroups), group: name, keepKerning?: bool (default true), apply?: bool (default true; false changes nothing and gives the same answer)} take every glyph out of the group and delete the group, in every master and direction. With keepKerning each pair of the group becomes pairs of its glyphs, so that every two glyphs keep their kerning; without it the pairs of the group are deleted. Pairs that a glyph has by itself stay in both. A group that only pairs name can be deleted too → {side, group, glyphs: [names that were in it], masters: [{master, direction, pairs: number that named the group, written: number of glyph pairs in their place, exceptions: number of pairs its glyphs have by themselves}] (masters with one of these)}",
            has_doc,
            delete_group
        ),
        cmd!(
            "kerning.joinGroups",
            "Join Kerning Groups",
            [],
            None,
            "{side: \"left\"|\"right\"|\"top\"|\"bottom\" (the side of the glyphs, as in kerning.listGroups), into: name of the group that stays, from: name of the group that goes, values?: \"into\"|\"from\" (default into: whose value counts where the two groups differ), partners?: [{partner: \"A\"|\"@group\", values: \"into\"|\"from\", direction?: \"ltr\"|\"rtl\"|\"vertical\" (default: every direction)}] (the same for single partners, in every master), keepOthers?: bool (default true: the glyphs whose group's value does not count keep it as exceptions; false: they take the value that counts), apply?: bool (default true; false changes nothing and gives the same answer)} put the glyphs of both groups in one, with the pairs of both, in every master and direction. No pair counts as 0. Pairs that a glyph has by itself stay → {side, into, from, glyphs: [names that moved], differences: [{partner: \"A\"|\"@group\", direction, masters: [{master, into: value, from: value, value: the one that counts}]}] (partners whose value differs in some master; a master where neither group has a pair with the partner is left out), exceptions: [{master, direction, count: pairs added for single glyphs}]}",
            has_doc,
            join_groups
        ),
        cmd!(
            "kerning.newGroup",
            "New Kerning Group",
            [],
            None,
            "{side: \"left\"|\"right\"|\"top\"|\"bottom\" (the side of the glyphs, as in kerning.listGroups), glyphs: [names], group?: name (default: the name of the first glyph, with .2, .3… when that is taken; a name that glyphs or pairs use already is refused), pairsOf?: name|null (the group whose pairs the new one gets a copy of; default: the group all the glyphs are in, else none; null: none), pairsOfGlyph?: name (instead: one of the glyphs, in no group on that side, whose own pairs become those of the group; the others lose the pairs of their own that the group gives the same), apply?: bool (default true; false changes nothing and gives the same answer)} move glyphs to a new kerning group, in every master and direction. Glyphs that come from the group whose pairs are copied keep their kerning; others take it on where they have no pair of their own. What a glyph has by itself, 0 too, stays. A group that loses its last glyph goes with its pairs → {side, group: name, glyphs: [names], pairsOf: name|null, emptied: [names of the groups that went], masters: [{master, direction, pairs: number of pairs the group has, exceptions: number of pairs added for single glyphs}] (masters with kerning)}",
            has_doc,
            new_group
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

fn side(p: &Params) -> Result<GroupSide> {
    let name = p.str("side")?;
    GroupSide::from_name(name).ok_or_else(|| p.bad(format!("`side` must be \"left\", \"right\", \"top\" or \"bottom\", got \"{name}\"")))
}

/// The group `key` names, which glyphs or pairs of `font` use.
fn known<'a>(p: &Params<'a>, key: &str, font: &Font, side: GroupSide) -> Result<&'a str> {
    let name = p.str(key)?;
    let name = name.strip_prefix('@').unwrap_or(name);
    if !group_exists(font, side, name) {
        return Err(p.bad(format!("`{key}`: no glyph and no pair uses the {} group `{name}`", side.name())));
    }
    Ok(name)
}

fn too_many(p: &Params) -> EngineError {
    p.bad(format!("the change goes through more than {MAX_REGROUPED_PAIRS} pairs of one master"))
}

/// Makes the change as one undo step, or on a copy of the font when it is only asked for.
fn change(s: &mut Session, p: &Params, label: &str, f: impl FnOnce(&mut Font) -> Result<Value>) -> Result<Value> {
    if p.bool_or("apply", true)? {
        return s.edit(label, f);
    }
    let mut copy = s.font()?.clone();
    f(&mut copy)
}

fn put(font: &mut Font, side: GroupSide, glyphs: &[String], group: Option<&str>) -> Result<()> {
    for name in glyphs {
        let mut g = font.glyph_mut(name)?;
        *group_slot(&mut g.kern_groups, side) = group.map(str::to_string);
    }
    Ok(())
}

/// Gives every master's pairs in every direction that `side` faces to `edit`, with the groups that
/// master read them with in `before` and reads them with now, and stores what it returns. The last
/// argument tells whether the master shows these pairs: one that is linked to another does not.
///
/// Then the glyphs `touched` get the pairs that keep their kerning in the instances between the masters too
/// ([`group_edits::between_masters`]). A pair of theirs whose masters did not agree on it before gets the value between
/// them as well. Gives how many, in each master that shows them. Kerning that stays the same is not stored again.
fn each_table(
    p: &Params,
    font: &mut Font,
    before: &Font,
    side: GroupSide,
    touched: Option<&dyn Fn(&str, Option<&str>) -> bool>,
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
        let Some(touched) = touched else { continue };
        crate::work::check()?;
        let own: Vec<Option<KernGroups>> = table.0.iter().map(|m| own_kern_groups(&after, &m.master)).collect();
        let own: Vec<Option<SideGroups<'_>>> = own.iter().map(|o| o.as_ref().map(|o| side_groups(&after, Some(o), direction))).collect();
        let shared = side_groups(&after, None, direction);
        let counts = group_edits::between_masters(table, &own, &shared, position, touched).ok_or_else(|| too_many(p))?;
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

/// Adds the pairs by which the glyphs that came into a group on `side` since `before` keep what pairs of their own gave
/// them, in every master and direction. They take the value of the group where they had no such pair.
pub(super) fn keep_own_values(p: &Params, font: &mut Font, before: &Font, side: GroupSide) -> Result<()> {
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
    let touched = |group: &str, glyph: Option<&str>| glyph.map_or_else(|| groups.contains(group), |glyph| entered.contains(glyph));
    each_table(p, font, before, side, Some(&touched), |_, entry, regrouping, _| {
        group_edits::entered(entry, regrouping, &entered).ok_or_else(|| too_many(p))
    })?;
    Ok(())
}

fn delete_group(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.deleteGroup", v)?;
    let side = side(&p)?;
    let keep = p.bool_or("keepKerning", true)?;
    change(s, &p, "Delete Kerning Group", |font| {
        let group = known(&p, "group", font, side)?;
        let before = font.clone();
        let glyphs: Vec<String> = members(font, side, group).into_iter().map(str::to_string).collect();
        put(font, side, &glyphs, None)?;
        let mut masters = Vec::new();
        // Pairs of single glyphs on this side are found first in an instance as well, so none is missing between masters.
        each_table(&p, font, &before, side, None, |direction, entry, regrouping, shown| {
            let d = group_edits::deleted(entry, regrouping, group, keep).ok_or_else(|| too_many(&p))?;
            if shown && (d.pairs > 0 || d.exceptions > 0) {
                masters.push(json!({
                    "master": entry.master, "direction": direction.name(), "pairs": d.pairs, "written": d.written, "exceptions": d.exceptions,
                }));
            }
            Ok(d.kerning)
        })?;
        Ok(json!({"side": side.name(), "group": group, "glyphs": glyphs, "masters": masters}))
    })
}

/// Whether `key` of `p` says the values of the group that goes; `None` without it.
fn from_counts(p: &Params, key: &str, value: Option<&Value>) -> Result<Option<bool>> {
    match value.map(Value::as_str) {
        None => Ok(None),
        Some(Some("into")) => Ok(Some(false)),
        Some(Some("from")) => Ok(Some(true)),
        Some(_) => Err(p.bad(format!("`{key}` must be \"into\" or \"from\""))),
    }
}

/// `partners`: for a partner in a direction, whether the value of the group that goes counts.
fn choices(p: &Params) -> Result<HashMap<(Direction, Side), bool>> {
    let mut out = HashMap::new();
    let list = p.opt_array("partners")?.map(Vec::as_slice).unwrap_or_default();
    if list.len() > MAX_REGROUPED_PAIRS {
        return Err(p.bad(format!("`partners` holds {} entries; at most {MAX_REGROUPED_PAIRS} are allowed", list.len())));
    }
    for (i, entry) in list.iter().enumerate() {
        let key = |name: &str| format!("partners[{i}].{name}");
        let name = entry.get("partner").and_then(Value::as_str).ok_or_else(|| p.bad(format!("`{}` must be a string", key("partner"))))?;
        // A file can hold a group no command would name.
        let partner = match name.strip_prefix('@') {
            Some(group) => Side::Group(group.to_string()),
            None => Side::Glyph(name.to_string()),
        };
        let from = from_counts(p, &key("values"), entry.get("values"))?.ok_or_else(|| p.bad(format!("`{}` is required", key("values"))))?;
        let directions = match entry.get("direction").filter(|d| !d.is_null()) {
            None => Direction::ALL.to_vec(),
            Some(d) => vec![
                d.as_str()
                    .and_then(Direction::from_name)
                    .ok_or_else(|| p.bad(format!("`{}` must be \"ltr\", \"rtl\" or \"vertical\"", key("direction"))))?,
            ],
        };
        for direction in directions {
            out.insert((direction, partner.clone()), from);
        }
    }
    Ok(out)
}

/// What the two groups had with one partner in the masters.
struct PartnerRow {
    direction: Direction,
    partner: Side,
    differs: bool,
    masters: Vec<Value>,
}

fn join_groups(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.joinGroups", v)?;
    let side = side(&p)?;
    let from_by_default = from_counts(&p, "values", p.get("values"))?.unwrap_or(false);
    let choices = choices(&p)?;
    let keep_others = p.bool_or("keepOthers", true)?;
    change(s, &p, "Join Kerning Groups", |font| {
        let (into, from) = (known(&p, "into", font, side)?, known(&p, "from", font, side)?);
        if into == from {
            return Err(p.bad("`into` and `from` are the same group"));
        }
        let before = font.clone();
        let glyphs: Vec<String> = members(font, side, from).into_iter().map(str::to_string).collect();
        // A UFO's masters keep their own lists of the groups, which may hold other glyphs.
        match side {
            GroupSide::Right => glyphcraft_io_ufo::ufo::rename_kept_group(font, true, from, into),
            GroupSide::Left => glyphcraft_io_ufo::ufo::rename_kept_group(font, false, from, into),
            GroupSide::Top | GroupSide::Bottom => {}
        }
        put(font, side, &glyphs, Some(into))?;
        let mut rows: Vec<PartnerRow> = Vec::new();
        let mut at: HashMap<(Direction, Side), usize> = HashMap::new();
        let mut exceptions: Vec<(Direction, String, usize)> = Vec::new();
        let touched = |group: &str, _: Option<&str>| group == into;
        let between = each_table(&p, font, &before, side, Some(&touched), |direction, entry, regrouping, shown| {
            let takes_from = |partner: &Side| choices.get(&(direction, partner.clone())).copied().unwrap_or(from_by_default);
            let join = Join { into, from, takes_from: &takes_from, keep_others };
            let joined = group_edits::joined(entry, regrouping, &join).ok_or_else(|| too_many(&p))?;
            if shown {
                for value in joined.values {
                    let i = *at.entry((direction, value.partner.clone())).or_insert_with(|| {
                        rows.push(PartnerRow { direction, partner: value.partner.clone(), differs: false, masters: Vec::new() });
                        rows.len() - 1
                    });
                    if let Some(row) = rows.get_mut(i) {
                        row.differs |= value.into != value.from;
                        row.masters.push(json!({"master": entry.master, "into": value.into, "from": value.from, "value": value.value}));
                    }
                }
                exceptions.push((direction, entry.master.clone(), joined.exceptions));
            }
            Ok(joined.kerning)
        })?;
        let exceptions: Vec<Value> = exceptions
            .into_iter()
            .map(|(direction, master, count)| {
                let count = count + between.get(&(direction, master.clone())).copied().unwrap_or(0);
                (direction, master, count)
            })
            .filter(|(.., count)| *count > 0)
            .map(|(direction, master, count)| json!({"master": master, "direction": direction.name(), "count": count}))
            .collect();
        let paired: HashSet<&Side> = rows.iter().map(|r| &r.partner).collect();
        if let Some((_, partner)) = choices.keys().find(|(_, partner)| !paired.contains(partner)) {
            return Err(p.bad(format!("`partners`: the two groups have no pair with `{}`", partner.command())));
        }
        let differences: Vec<Value> = rows
            .iter()
            .filter(|r| r.differs)
            .map(|r| json!({"partner": r.partner.command(), "direction": r.direction.name(), "masters": r.masters}))
            .collect();
        Ok(json!({
            "side": side.name(), "into": into, "from": from, "glyphs": glyphs, "differences": differences, "exceptions": exceptions,
        }))
    })
}

/// A name for a group that begins with `glyph`: the glyph's, or the first of `.2`, `.3`… that is free.
fn free_name(p: &Params, font: &Font, side: GroupSide, glyph: &str) -> Result<String> {
    let base = group_name(glyph);
    let used: HashSet<&str> = group_list(font, side).into_iter().map(|(name, _)| name).collect();
    std::iter::once(base.clone())
        .chain((2..=font.glyphs.len().saturating_add(2)).map(|n| format!("{base}.{n}")))
        .find(|name| !used.contains(name.as_str()) && !group_exists(font, side, name))
        .filter(|name| check_group_name(name).is_ok())
        .ok_or_else(|| p.bad(format!("no usable group name could be made from `{glyph}`; give `group`")))
}

fn new_group(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.newGroup", v)?;
    let side = side(&p)?;
    change(s, &p, "New Kerning Group", |font| {
        let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
        let Some(first) = glyphs.first() else { return Err(p.bad("`glyphs` is empty")) };
        let group = match p.opt_str("group")? {
            None => free_name(&p, font, side, first)?,
            Some(name) => {
                let name = name.strip_prefix('@').unwrap_or(name);
                check_group_name(name).map_err(|e| p.bad(format!("`group`: {e}")))?;
                if group_exists(font, side, name) {
                    return Err(p.bad(format!("`group`: the {} group `{name}` exists already", side.name())));
                }
                name.to_string()
            }
        };
        let before = font.clone();
        let of = |glyph: &str| before.glyph(glyph).and_then(|g| side.of(&g.kern_groups));
        let pairs_of = match v.get("pairsOf") {
            None => of(first).filter(|group| glyphs.iter().all(|g| of(g) == Some(*group))),
            Some(Value::Null) => None,
            Some(_) => Some(known(&p, "pairsOf", font, side)?),
        };
        let head = p.opt_str("pairsOfGlyph")?;
        if let Some(head) = head {
            if v.get("pairsOf").is_some_and(|given| !given.is_null()) {
                return Err(p.bad("give `pairsOf` or `pairsOfGlyph`, not both"));
            }
            if !glyphs.iter().any(|g| g == head) {
                return Err(p.bad(format!("`pairsOfGlyph`: `{head}` is not one of `glyphs`")));
            }
            if let Some(in_group) = of(head) {
                return Err(p.bad(format!("`pairsOfGlyph`: `{head}` is in the {} group `{in_group}`; give that as `pairsOf`", side.name())));
            }
        }
        let source = head.map(|g| Side::Glyph(g.to_string())).or_else(|| pairs_of.map(|g| Side::Group(g.to_string())));
        let stay: HashSet<&str> = glyphs.iter().map(String::as_str).filter(|g| head == Some(*g) || pairs_of.is_some() && of(g) == pairs_of).collect();
        put(font, side, &glyphs, Some(group.as_str()))?;
        let left: HashSet<&str> = group_list(font, side).into_iter().map(|(name, _)| name).collect();
        let emptied: Vec<String> =
            group_list(&before, side).into_iter().map(|(name, _)| name).filter(|name| !left.contains(name)).map(str::to_string).collect();
        drop(left);
        let mut masters: Vec<(Direction, String, usize, usize)> = Vec::new();
        let touched = |name: &str, _: Option<&str>| name == group;
        // Many groups can be made one after the other: one without kerning costs a look through the pairs.
        let moved: HashSet<&str> = glyphs.iter().map(String::as_str).collect();
        let concerns = |is_group: bool, name: &str| if is_group { emptied.iter().any(|gone| gone == name) } else { moved.contains(name) };
        let between = if pairs_of.is_some() || pairs_name(font, side, concerns) {
            each_table(&p, font, &before, side, Some(&touched), |direction, entry, regrouping, shown| {
                let c = group_edits::copied(entry, regrouping, &group, source.as_ref(), &stay).ok_or_else(|| too_many(&p))?;
                if shown {
                    masters.push((direction, entry.master.clone(), c.pairs, c.exceptions));
                }
                Ok(c.kerning)
            })?
        } else {
            for direction in Direction::ALL.into_iter().filter(|d| [Position::First, Position::Second].iter().any(|at| facing(*d, *at) == side)) {
                let shown = |master: &str| metrics_source(font, master).is_some_and(|m| m.id == master);
                let tables = direction.table(&font.kerning).0.iter().filter(|m| shown(&m.master));
                masters.extend(tables.map(|m| (direction, m.master.clone(), 0, 0)));
            }
            HashMap::new()
        };
        let masters: Vec<Value> = masters
            .into_iter()
            .map(|(direction, master, pairs, exceptions)| {
                let exceptions = exceptions + between.get(&(direction, master.clone())).copied().unwrap_or(0);
                json!({"master": master, "direction": direction.name(), "pairs": pairs, "exceptions": exceptions})
            })
            .collect();
        Ok(json!({
            "side": side.name(), "group": group, "glyphs": glyphs, "pairsOf": pairs_of, "emptied": emptied, "masters": masters,
        }))
    })
}
