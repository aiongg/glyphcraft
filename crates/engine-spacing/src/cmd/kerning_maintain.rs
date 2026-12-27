//! Kerning maintenance from the Kerning window's actions menu: Clean Up, Compress, and renaming a
//! kerning group. The logic is `glyphcraft_spacing::kerning::maintain`.

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{
    self, CompressReport, Direction, GroupSide, KeptWhy, MaintainError, NamedPair, Obsolete, Pair, Position, RenameScope, Side, Tidy, Why,
    group_exists,
};
use serde_json::{Map, Value, json};

use super::kerning_group_edits::{Values, join};
use super::shared::{MAX_KERN_VALUE, direction, master};
use super::*;
use crate::EngineError;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "kerning.cleanUp",
            "Clean Up",
            [],
            None,
            "{master?: id (default: the first master), direction?: \"ltr\" | \"rtl\" | \"vertical\" (default ltr), everywhere?: bool (default false: one master and one direction; true: every master with kerning of its own, in every direction), missing?: bool (default true: pairs that name a glyph the font no longer has, or a group no glyph belongs to on the side facing the pair), covered?: bool (default false; true: pairs of a glyph without which the same value applies, because a pair of its group has it; pairs of glyphs that share a value first become one pair of their groups where that changes nothing between any two glyphs, and other values stay as exceptions), upTo?: units (pairs whose value is at most this in size, where nothing larger applies in their place), apply?: bool (default true; false changes nothing and gives the same answer)} delete the pairs that are of no use. A master that shows another master's kerning is refused → {master, direction (without everywhere), removed: [{master, direction, left, right, value, reason: \"missingGlyph\" | \"emptyGroup\" | \"covered\" | \"small\", name? (what is missing), by?: {left, right} (the pair that applies in its place)}], made: [{master, direction, left, right, value}] (pairs of groups in place of pairs of their glyphs), unread: number of pairs that stay because too many glyphs would have to be compared}",
            has_doc,
            clean_up
        ),
        cmd!(
            "kerning.compress",
            "Compress",
            [],
            None,
            "{master?: id (default: the first master), direction?: \"ltr\" | \"rtl\" | \"vertical\" (default ltr), untilStable?: bool (default false: one run)} turn glyph sides of pairs into the glyphs' kerning groups. One run lifts one side per pair, the left side first. A pair whose group pair already exists is removed when the values are equal and kept as an exception when they differ. A later pair with the same sides as an earlier one (another spelling of the group) never applies and is removed with the earlier one when that one is lifted or absorbed. untilStable repeats runs until nothing changes, at most 8, as one undo step. A master that shows another master's kerning is refused → {master, direction, runs, pairsBefore, pairsAfter, lifted: [{run, from: {left, right}, to: {left, right}, value}], absorbed: [{run, left, right, value, into: {left, right}}], shadowed: [{run, left, right, value, by: {left, right, value}}], kept: [{left, right, value, reason: \"differentValue\" | \"memberPairs\", groupPair?: {left, right, value}}]}",
            has_doc,
            compress
        ),
        cmd!(
            "kerning.renameGroup",
            "Rename Kerning Group",
            [],
            None,
            "{side: \"left\" | \"right\" (the column of the pair list) | glyphSide: \"left\" | \"right\" | \"top\" | \"bottom\" (instead, for scope font: the side of the glyphs, as in kerning.listGroups), from: group name, to: group name, scope: \"pair\" | \"font\", pair?: {left, right} (required for scope pair; sides as `A` or `@group`), master?: id (scope pair; default: the first master), direction?: \"ltr\" | \"rtl\" | \"vertical\" (default ltr), merge?: bool (default false; scope font)} rename a kerning group of the glyph side that faces the pair in that column. Scope font renames the group on every glyph and in every pair of every master and direction; feature code written by hand that names the group as `@MMK_L_A` or `@MMK_R_A` follows. A new name that a group of that side has already is refused, or with `merge` makes one group of the two, as kerning.joinGroups does: the values of the group that has the name count, and the other glyphs keep theirs as exceptions. Scope pair points only that pair's side at the new name; the glyphs keep their group. Groups of the other side never change → {side | glyphSide, from, to, scope, glyphs: [names], pairs: [{direction, master, left, right}] (none after a merge), merged?: true, differences?, exceptions? (as kerning.joinGroups gives them), updated?: [{name: \"@MMK_L_A\", place}] (feature code that follows), stillUsed?: [{name, place}] (instance parameters that still have the old name)}",
            has_doc,
            rename_group
        ),
    ]
}

fn maintain_error(p: &Params, e: MaintainError) -> EngineError {
    p.bad(e.to_string())
}

fn sides(first: &Side, second: &Side) -> Value {
    json!({"left": first.command(), "right": second.command()})
}

fn pair_json(pair: &Pair) -> Value {
    json!({"left": pair.first.command(), "right": pair.second.command(), "value": pair.value})
}

fn named_json(pair: &NamedPair) -> Value {
    json!({
        "direction": pair.direction.name(),
        "master": pair.master,
        "left": Side::from_stored(&pair.first).command(),
        "right": Side::from_stored(&pair.second).command(),
    })
}

fn clean_up(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.cleanUp", v)?;
    let direction = direction(&p)?;
    let font = s.font()?;
    let master = master(&p, font)?;
    let everywhere = p.bool_or("everywhere", false)?;
    let up_to = match p.opt_f64("upTo")? {
        Some(value) if !(0.0..=MAX_KERN_VALUE).contains(&value) => {
            return Err(p.bad(format!("`upTo` must be from 0 to {MAX_KERN_VALUE}")));
        }
        value => value,
    };
    let wanted = Tidy { missing: p.bool_or("missing", true)?, covered: p.bool_or("covered", false)?, up_to };
    let (masters, directions) = if everywhere {
        let own = font.masters.iter().filter(|one| kerning::check_editable(font, &one.id).is_ok());
        (own.map(|one| one.id.clone()).collect(), Direction::ALL.to_vec())
    } else {
        (vec![master.clone()], vec![direction])
    };
    let clean = |font: &mut Font| kerning::tidy(font, &masters, &directions, &wanted).map_err(|e| maintain_error(&p, e));
    let done = if p.bool_or("apply", true)? { s.edit("Clean Up Kerning", clean)? } else { clean(&mut s.font()?.clone())? };
    let (mut removed, mut made, mut unread) = (Vec::new(), Vec::new(), 0usize);
    for table in &done {
        let told = |pair: &Pair, more: Value| {
            let mut out = pair_json(pair);
            if let (Some(out), Value::Object(more)) = (out.as_object_mut(), more) {
                out.insert("master".into(), json!(table.master));
                out.insert("direction".into(), json!(table.direction.name()));
                out.extend(more);
            }
            out
        };
        removed.extend(table.gone.iter().map(|(pair, why)| {
            let why = match why {
                Why::Obsolete(Obsolete::MissingGlyph(name)) => json!({"reason": "missingGlyph", "name": name}),
                Why::Obsolete(Obsolete::EmptyGroup(name)) => json!({"reason": "emptyGroup", "name": name}),
                Why::Covered(first, second) => json!({"reason": "covered", "by": sides(first, second)}),
                Why::Small => json!({"reason": "small"}),
            };
            told(pair, why)
        }));
        made.extend(table.made.iter().map(|pair| told(pair, json!({}))));
        unread = unread.saturating_add(table.unread);
    }
    let mut out = json!({"removed": removed, "made": made, "unread": unread});
    if let Some(out) = out.as_object_mut().filter(|_| !everywhere) {
        out.insert("master".into(), json!(master));
        out.insert("direction".into(), json!(direction.name()));
    }
    Ok(out)
}

fn compress_json(master: &str, direction: Direction, r: &CompressReport) -> Value {
    let lifted: Vec<Value> = r
        .lifted
        .iter()
        .map(|l| json!({"run": l.run, "from": sides(&l.from.first, &l.from.second), "to": sides(&l.to.0, &l.to.1), "value": l.from.value}))
        .collect();
    let absorbed: Vec<Value> = r
        .absorbed
        .iter()
        .map(|a| {
            json!({"run": a.run, "left": a.pair.first.command(), "right": a.pair.second.command(), "value": a.pair.value, "into": sides(&a.into.0, &a.into.1)})
        })
        .collect();
    let shadowed: Vec<Value> = r
        .shadowed
        .iter()
        .map(|d| json!({"run": d.run, "left": d.pair.first.command(), "right": d.pair.second.command(), "value": d.pair.value, "by": pair_json(&d.by)}))
        .collect();
    let kept: Vec<Value> = r
        .kept
        .iter()
        .map(|k| {
            let mut out = pair_json(&k.pair);
            if let Some(o) = out.as_object_mut() {
                match &k.why {
                    KeptWhy::DifferentValue(group) => {
                        o.insert("reason".into(), json!("differentValue"));
                        o.insert("groupPair".into(), pair_json(group));
                    }
                    KeptWhy::MemberPairs => {
                        o.insert("reason".into(), json!("memberPairs"));
                    }
                }
            }
            out
        })
        .collect();
    json!({
        "master": master,
        "direction": direction.name(),
        "runs": r.runs,
        "pairsBefore": r.pairs_before,
        "pairsAfter": r.pairs_after,
        "lifted": lifted,
        "absorbed": absorbed,
        "shadowed": shadowed,
        "kept": kept,
    })
}

fn compress(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.compress", v)?;
    let direction = direction(&p)?;
    let master = master(&p, s.font()?)?;
    let runs = if p.bool_or("untilStable", false)? { kerning::MAX_COMPRESS_RUNS } else { 1 };
    crate::work::plan(runs);
    let report = s.edit("Compress Kerning", |font| {
        let mut go_on = |_run: usize| {
            let alive = !crate::work::cancelled();
            if alive {
                crate::work::advance(1, "compress runs");
            }
            alive
        };
        kerning::compress_while(font, direction, &master, runs, &mut go_on).map_err(|e| match e {
            MaintainError::Stopped => EngineError::Cancelled,
            e => maintain_error(&p, e),
        })
    })?;
    Ok(compress_json(&master, direction, &report))
}

fn rename_group(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.renameGroup", v)?;
    let (direction, position) = match (p.opt_str("glyphSide")?, p.opt_str("side")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `side` or `glyphSide`, not both")),
        (Some(name), None) => match GroupSide::from_name(name) {
            Some(GroupSide::Left) => (Direction::Ltr, Position::Second),
            Some(GroupSide::Right) => (Direction::Ltr, Position::First),
            Some(GroupSide::Top) => (Direction::Vertical, Position::Second),
            Some(GroupSide::Bottom) => (Direction::Vertical, Position::First),
            None => return Err(p.bad(format!("`glyphSide` must be \"left\", \"right\", \"top\" or \"bottom\", got \"{name}\""))),
        },
        (None, side) => match side.ok_or_else(|| p.bad("`side` or `glyphSide` is required"))? {
            "left" => (direction(&p)?, Position::First),
            "right" => (direction(&p)?, Position::Second),
            other => return Err(p.bad(format!("`side` must be \"left\" or \"right\", got \"{other}\""))),
        },
    };
    let from = p.str("from")?;
    let to = p.str("to")?;
    let scope_name = p.str("scope")?;
    let scope = match scope_name {
        "font" => RenameScope::Font,
        "pair" => {
            let pair = p.opt_object("pair")?.ok_or_else(|| p.bad("`pair` is required when `scope` is \"pair\""))?;
            let side = |key: &str| -> Result<Side> {
                let text = pair.get(key).and_then(Value::as_str).ok_or_else(|| p.bad(format!("`pair.{key}` must be a string")))?;
                Side::parse(text).map_err(|e| p.bad(format!("`pair.{key}`: {e}")))
            };
            RenameScope::Pair { master: master(&p, s.font()?)?, first: side("left")?, second: side("right")? }
        }
        other => return Err(p.bad(format!("`scope` must be \"pair\" or \"font\", got \"{other}\""))),
    };
    if scope_name != "font" && p.get("glyphSide").is_some() {
        return Err(p.bad("`glyphSide` is for scope \"font\""));
    }
    let merge = p.bool_or("merge", false)?;
    if merge && scope_name != "font" {
        return Err(p.bad("`merge` is for scope \"font\""));
    }
    let (from, to) = (from.strip_prefix('@').unwrap_or(from), to.strip_prefix('@').unwrap_or(to));
    let side = kerning::facing(direction, position);
    let mut out = Map::new();
    match p.opt_str("glyphSide")? {
        Some(name) => out.insert("glyphSide".into(), json!(name)),
        None => out.insert("side".into(), json!(if position == Position::First { "left" } else { "right" })),
    };
    out.insert("from".into(), json!(from));
    out.insert("to".into(), json!(to));
    out.insert("scope".into(), json!(scope_name));
    if merge && from != to && group_exists(s.font()?, side, from) && group_exists(s.font()?, side, to) {
        let joined = s.edit("Rename Kerning Group", |font| join(&p, font, side, to, from, &Values::of_the_one_that_stays()))?;
        out.insert("pairs".into(), json!([]));
        out.insert("merged".into(), json!(true));
        for key in ["glyphs", "differences", "exceptions", "updated", "stillUsed"] {
            if let Some(value) = joined.get(key) {
                out.insert(key.into(), value.clone());
            }
        }
        return Ok(Value::Object(out));
    }
    let (report, uses) = s.edit("Rename Kerning Group", |font| {
        let before = font.clone();
        if matches!(scope, RenameScope::Font) {
            match side {
                GroupSide::Right => glyphcraft_io_ufo::ufo::rename_kept_group(font, true, from, to),
                GroupSide::Left => glyphcraft_io_ufo::ufo::rename_kept_group(font, false, from, to),
                GroupSide::Top | GroupSide::Bottom => {}
            }
        }
        let report = kerning::rename_group(font, direction, position, from, to, &scope).map_err(|e| maintain_error(&p, e))?;
        let uses = match scope {
            RenameScope::Font => rename_code::kerning_groups(p.command(), font, &before, side, Some((from, to)))?,
            RenameScope::Pair { .. } => Default::default(),
        };
        Ok((report, uses))
    })?;
    out.insert("glyphs".into(), json!(report.glyphs));
    out.insert("pairs".into(), report.pairs.iter().map(named_json).collect());
    rename_code::tell(&mut out, &uses);
    Ok(Value::Object(out))
}
