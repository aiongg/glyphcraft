//! Changes of whole kerning groups that take the pairs along, in every master and direction, as one
//! undo step: `kerning.deleteGroup`, `kerning.joinGroups`, `kerning.newGroup` and `kerning.newGroups`. The pairs of one
//! master are worked out by `glyphcraft_spacing::kerning::group_edits`.
//!
//! Glyphs come into groups in other ways too: by the group setters, Build Kerning Groups, an import, a paste, a glyph or a
//! change taken from another font or file. Those call [`keep_own_values`] or [`keep_all_own_values`] once the groups are set
//! and the pairs written, so that no glyph loses what a pair of its own gave it.

pub mod new_groups;

pub use glyphcraft_engine_base::cmd::kerning_group_edits::*;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_interp::kern_groups::{KernGroups, own_kern_groups};
use glyphcraft_model::{Font, Kerning, MasterKerning};
use glyphcraft_spacing::kerning::context_edits::{self, JoinContexts};
use glyphcraft_spacing::kerning::group_edits::{self, Join, Regrouping};
use glyphcraft_spacing::kerning::{Direction, GroupSide, MAX_REGROUPED_PAIRS, Position, Side, SideGroups, facing, group_exists, members};
use glyphcraft_spacing::metrics_source;
use serde_json::{Map, Value, json};

use super::autokern::group_slot;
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
            "{side: \"left\"|\"right\"|\"top\"|\"bottom\" (the side of the glyphs, as in kerning.listGroups), group: name, keepKerning?: bool (default true), apply?: bool (default true; false changes nothing and gives the same answer)} take every glyph out of the group and delete the group, in every master and direction. With keepKerning each pair of the group becomes pairs of its glyphs, so that every two glyphs keep their kerning; without it the pairs of the group are deleted. The same goes for its contextual kerning. Pairs that a glyph has by itself stay in both. A group that only pairs name can be deleted too → {side, group, glyphs: [names that were in it], masters: [{master, direction, pairs: number that named the group, written: number of glyph pairs in their place, exceptions: number of pairs its glyphs have by themselves}] (masters with one of these), contexts?: {named: number of kerning contexts that named the group, written: number of contexts of single glyphs that are new} (where a context names it), stillUsed?: [{name: \"@MMK_L_A\", place}] (where feature code names the group, which then has no glyphs)}",
            has_doc,
            delete_group
        ),
        cmd!(
            "kerning.joinGroups",
            "Join Kerning Groups",
            [],
            None,
            "{side: \"left\"|\"right\"|\"top\"|\"bottom\" (the side of the glyphs, as in kerning.listGroups), into: name of the group that stays, from: name of the group that goes, values?: \"into\"|\"from\" (default into: whose value counts where the two groups differ), partners?: [{partner: \"A\"|\"@group\", values: \"into\"|\"from\", direction?: \"ltr\"|\"rtl\"|\"vertical\" (default: every direction)}] (the same for single partners, in every master), keepOthers?: bool (default true: the glyphs whose group's value does not count keep it as exceptions; false: they take the value that counts), apply?: bool (default true; false changes nothing and gives the same answer)} put the glyphs of both groups in one, with the pairs of both, in every master and direction. No pair counts as 0. Pairs that a glyph has by itself stay → {side, into, from, glyphs: [names that moved], differences: [{partner: \"A\"|\"@group\", direction, masters: [{master, into: value, from: value, value: the one that counts}]}] (partners whose value differs in some master; a master where neither group has a pair with the partner is left out), exceptions: [{master, direction, count: pairs added for single glyphs}], contexts?: {differences: [{context: as stored for the group that stays, master, into: value|null, from: value|null, value: the one that counts|null}], written: number of contexts of single glyphs that are new} (where a kerning context names one of the groups; `values`, `partners` and `keepOthers` count for contexts too), updated?, stillUsed? (feature code that names the group that goes: it names the other one then, as after kerning.renameGroup)}",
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
            new_groups::new_group
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "kerning.newGroups",
            "New Kerning Groups",
            [],
            None,
            "{side: \"left\"|\"right\"|\"top\"|\"bottom\" (the side of the glyphs, as in kerning.listGroups), sets: [{glyphs: [names], group?: name, pairsOf?: name|null, pairsOfGlyph?: name}], apply?: bool (default true; false changes nothing and gives the same answer)} make a kerning group of each set, one after the other, as kerning.newGroup does with the same parameters. Two things differ: `pairsOfGlyph` can name a glyph that is in a group, whose pairs the new one then copies; and a group without `group` has the name of its first glyph also when the group that had this name loses its last glyph to a later set. A glyph of two sets ends in the group of the later one → {side, groups: [{group: name, glyphs: [names], pairsOf: name|null, emptied: [names of the groups that went], masters: [{master, direction, pairs, exceptions}]}] (in the order of the sets, each as it was made)}",
            has_doc,
            new_groups::new_groups
        ),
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

/// The groups on `side` that lost their last glyph since `before`, in the order of the font; their pairs go in every
/// direction and in every master that has no glyph in them either.
pub(super) fn drop_emptied(command: &'static str, font: &mut Font, before: &Font, side: GroupSide) -> Result<Vec<String>> {
    let emptied: Vec<String> = {
        let mut seen: HashSet<&str> = font.glyphs.iter().filter_map(|g| side.of(&g.kern_groups)).collect();
        before.glyphs.iter().filter_map(|g| side.of(&g.kern_groups)).filter(|group| seen.insert(*group)).map(str::to_string).collect()
    };
    each_table(command, font, before, side, None, |_, entry, regrouping, _| Ok(group_edits::without_emptied(entry, regrouping)))?;
    Ok(emptied)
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
        each_table(p.command(), font, &before, side, None, |direction, entry, regrouping, shown| {
            let d = group_edits::deleted(entry, regrouping, group, keep).map_err(too_many(p.command()))?;
            if shown && (d.pairs > 0 || d.exceptions > 0) {
                masters.push(json!({
                    "master": entry.master, "direction": direction.name(), "pairs": d.pairs, "written": d.written, "exceptions": d.exceptions,
                }));
            }
            Ok(d.kerning)
        })?;
        let contexts = context_edits::deleted(font, &before, side, group, keep).map_err(|e| bad(p.command(), e.to_string()))?;
        let uses = rename_code::kerning_groups(p.command(), font, &before, side, None)?;
        let mut out = Map::new();
        out.insert("side".into(), json!(side.name()));
        out.insert("group".into(), json!(group));
        out.insert("glyphs".into(), json!(glyphs));
        out.insert("masters".into(), json!(masters));
        if contexts.named > 0 {
            out.insert("contexts".into(), json!({"named": contexts.named, "written": contexts.written}));
        }
        rename_code::tell(&mut out, &uses);
        Ok(Value::Object(out))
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
        join(&p, font, side, into, from, &Values { from_by_default, choices, keep_others })
    })
}

/// Whose value counts where two groups that are joined differ.
#[derive(Default)]
pub(super) struct Values {
    /// That of the group that goes, unless `choices` says otherwise.
    from_by_default: bool,
    choices: HashMap<(Direction, Side), bool>,
    /// The glyphs whose group's value does not count keep it as exceptions.
    keep_others: bool,
}

impl Values {
    /// Those of the group that stays count, and the other glyphs keep theirs.
    pub(super) fn of_the_one_that_stays() -> Values {
        Values { keep_others: true, ..Values::default() }
    }
}

/// Puts the glyphs of the group `from` in the group `into`, with the pairs of both.
pub(super) fn join(p: &Params, font: &mut Font, side: GroupSide, into: &str, from: &str, values: &Values) -> Result<Value> {
    let Values { from_by_default, choices, keep_others } = values;
    let (from_by_default, keep_others) = (*from_by_default, *keep_others);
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
    let touched = Touched { named: &|group, _| group == into, settled: &|_, _, _| false };
    let between = each_table(p.command(), font, &before, side, Some(touched), |direction, entry, regrouping, shown| {
        let takes_from = |partner: &Side| choices.get(&(direction, partner.clone())).copied().unwrap_or(from_by_default);
        let join = Join { into, from, takes_from: &takes_from, keep_others };
        let joined = group_edits::joined(entry, regrouping, &join).map_err(too_many(p.command()))?;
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
    let takes_from = |partner: &Side| choices.get(&(Direction::Ltr, partner.clone())).copied().unwrap_or(from_by_default);
    let join = JoinContexts { into, from, takes_from: &takes_from, keep_others };
    let contexts = context_edits::joined(font, &before, side, &join).map_err(|e| bad(p.command(), e.to_string()))?;
    let paired: HashSet<&Side> = rows.iter().map(|r| &r.partner).chain(&contexts.partners).collect();
    if let Some((_, partner)) = choices.keys().find(|(_, partner)| !paired.contains(partner)) {
        return Err(p.bad(format!("`partners`: the two groups have no pair with `{}`", partner.command())));
    }
    let differences: Vec<Value> = rows
        .iter()
        .filter(|r| r.differs)
        .map(|r| json!({"partner": r.partner.command(), "direction": r.direction.name(), "masters": r.masters}))
        .collect();
    let uses = rename_code::kerning_groups(p.command(), font, &before, side, Some((from, into)))?;
    let mut out = Map::new();
    out.insert("side".into(), json!(side.name()));
    out.insert("into".into(), json!(into));
    out.insert("from".into(), json!(from));
    out.insert("glyphs".into(), json!(glyphs));
    out.insert("differences".into(), json!(differences));
    out.insert("exceptions".into(), json!(exceptions));
    if !contexts.partners.is_empty() {
        let shown = |master: &str| metrics_source(font, master).is_some_and(|m| m.id == master);
        let differences: Vec<Value> = contexts
            .differences
            .iter()
            .filter(|d| shown(&d.master))
            .map(|d| json!({"context": d.context, "master": d.master, "into": d.into, "from": d.from, "value": d.value}))
            .collect();
        out.insert("contexts".into(), json!({"differences": differences, "written": contexts.written}));
    }
    rename_code::tell(&mut out, &uses);
    Ok(Value::Object(out))
}
