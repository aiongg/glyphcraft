//! What the kerning review views show, as queries: the Kerning Pairs Preview's rows with the glyphs
//! each pair is drawn by (`kerning.pairsPreview`), the Kerning Groups Editor's groups, members and
//! the combinations a group pair covers (`kerning.groupsEditor`), and the Pairs & Phrases work list
//! with stored values and an auto-kerning proposal (`kerning.reviewRows`), each in any writing
//! direction, and the step to the next member of a group (`kerning.nextGroupMember`). Behaviour notes:
//! `docs/spec/90-secondary-references.md` and the rows of
//! `spec/inventory/90-secondary.toml`.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_model::{Font, MAX_NAME_LEN, metric};
use glyphcraft_spacing::kerning::pairs::{ListedPair, stored_pairs};
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, Side, facing, group_list, members};
use glyphcraft_spacing::metrics_source;
use serde_json::{Map, Value, json};

use super::pair_list::{RowForm, builtin, char_map, line_glyphs, parse_pair_list, read_pair_list_file, row_pair};
use super::shared::direction as direction_param;
use super::*;
use crate::params::Params;
use crate::prelude::*;

/// Most pairs the preview lists.
pub const MAX_PREVIEW_ROWS: usize = 200_000;
/// Rows one preview reply holds when `range` gives no count.
pub const DEFAULT_PREVIEW_COUNT: usize = 1_000;
/// Most glyph combinations one group pair lists.
pub const MAX_COMBINATIONS: usize = 2_500;
/// Most members the stacked view places.
pub const MAX_STACKED: usize = 500;
/// Most pair rows one review proposal covers.
pub const MAX_PROPOSAL_PAIRS: usize = 10_000;

/// The `kerning.autoKern` options a review proposal passes on.
const AUTO_KERN_OPTIONS: &[&str] = &["separation", "minKern", "onlyCloser", "touching", "keepExisting", "round", "step", "depth", "depthShare"];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "kerning.pairsPreview",
            "Kerning Pairs Preview Rows",
            [],
            None,
            "{master?: id (default: the first master), direction?: \"ltr\"|\"rtl\"|\"vertical\" (default ltr), glyph?: name (only the pairs naming this glyph or a group it has on the side facing the pair), order?: \"first\"|\"second\"|\"value\"|\"stored\" (default first: by the first drawn glyph in glyph order, then the second; second: the other way round; value: size of the value, largest first; stored: the order kerning.listPairs lists; ties keep stored order), range?: {start?: number (default 0), count?: number (default 1000)}, select?: {left, right}, jump?: one character, since?: [{left, right, value}] (the values the preview opened with)} the stored pairs of the master in that direction, `left` the first in logical order, as the Kerning Pairs Preview lists them, each with the glyphs it is drawn by: the side's glyph, or its group's first member on the side facing the pair (empty when the group has none). A linked master lists the pairs of the master it follows. With since, a row whose value differs or that is new is marked changed, with the value it had. At most 200000 pairs → {master, source, direction, order, total, start, count, unitsPerEm, selected: row|null, jumpTo: row|null, rows: [{left, right, value, index, first, second, changed?, was?}], widths: {glyph: advance width}, heights?: {glyph: vertical advance} (vertical only)}",
            has_doc,
            pairs_preview
        ),
        cmd!(
            query "kerning.groupsEditor",
            "Kerning Groups Editor Contents",
            [],
            None,
            "{side?: \"left\"|\"right\"|\"top\"|\"bottom\" (default: the side of the direction that has `group`, else left, or top when vertical), direction?: \"ltr\"|\"rtl\"|\"vertical\" (default ltr), group?: name, master?: id (default: the first master), pair?: {left: name|\"@group\", right: name|\"@group\"}} what the Kerning Groups Editor shows: the groups of one side with their member counts, the members of `group` in glyph order (a group no glyph has is new and empty) and where the stacked view places each, from the alignment line (across: 0 for a left group, minus the advance width for a right group; up, for a top or bottom group: what puts the top or the bottom of the vertical advance on the line), and the master's ascender and descender. With pair, every glyph combination the pair covers (a group side expands to its members on the side facing the pair) with the value that applies and the stored pair and lookup step it comes from; more than 2500 combinations are counted, not listed → {side, direction, master, group, isNew, groups: [{name, count}], members, stacked: [{name, offset, width, height? (top and bottom)}], ascender, descender, combinations?: {left, right, count, listed, rows: [{first, second, value, pair: {left, right}|null, step: string|null}]}}",
            has_doc,
            groups_editor
        ),
        cmd!(
            query "kerning.reviewRows",
            "Pairs and Phrases Rows",
            [],
            None,
            "{master?: id (default: the first master), direction?: \"ltr\"|\"rtl\"|\"vertical\" (default ltr), list?: \"pairs\"|\"phrases\" (default pairs), text?: string, path?: path (a work list in the format kerning.loadPairList reads; default the built-in list), propose?: bool|{the options of kerning.autoKern: separation, minKern, onlyCloser, touching, keepExisting, round, step, depth, depthShare}, rows?: [row] (the rows the proposal covers, from 0; default every pair row)} the rows of a Pairs & Phrases work list: each pair row with its sides as commands spell them (a word naming no glyph is read as a Unicode glyph specifier, as kerning.stepList reads it) and the value the pair has in the master and direction, of its own or through its groups; a #KPL:W row's pair is the one at its mark, and the row also has its glyphs and `mark`; a pair row whose words name nothing says why. With propose (not in vertical), kerning.autoKern runs on the pair rows without storing and each covered row gets its proposal → {master, direction, list, source: \"builtin\"|\"text\"|path, count, rows: [{index, line, label, pair, left?, right?, glyphs?, mark?, value: number|null, error?, proposed?: {value, previous, result}}], proposal: {pairs, targets, skipped}|null}",
            has_doc,
            review_rows
        )
        .files(const { &[FileParam::read("path")] }),
        cmd!(
            query "kerning.nextGroupMember",
            "Next Kerning Group Member",
            [],
            None,
            "{left: glyph name, right: glyph name (the pair shown, in logical order), side: \"left\"|\"right\" (the glyph to replace), direction?: \"ltr\"|\"rtl\"|\"vertical\" (default ltr), step?: \"next\"|\"previous\" (default next)} the pair with that glyph replaced by the next or previous member, in glyph order, of its kerning group on the side facing the pair; it wraps round at the ends → {left, right, group, index (of the new member), count, direction}",
            has_doc,
            next_group_member
        ),
    ]
}

fn clip(text: &str) -> String {
    text.chars().take(40).collect()
}

fn source_of(font: &Font, master: &str) -> String {
    metrics_source(font, master).map_or_else(|| master.to_string(), |m| m.id.clone())
}

fn width(font: &Font, glyph: &str, master: &str) -> f64 {
    font.glyph(glyph).and_then(|g| g.layer(master)).map(|l| l.width).filter(|w| w.is_finite()).unwrap_or(0.0)
}

/// The top of a glyph's vertical advance and its length, as `master` has them.
fn vertical_box(font: &Font, glyph: &str, master: &str) -> (f64, f64) {
    let upm = f64::from(font.units_per_em);
    let (ascender, descender) = ascender_descender(font, master);
    let layer = font.glyph(glyph).and_then(|g| g.layer(master));
    let origin = layer.and_then(|l| l.info.vert_origin).filter(|v| v.is_finite()).unwrap_or(0.0);
    let height = layer.and_then(|l| l.info.vert_width).filter(|v| v.is_finite()).unwrap_or(ascender - descender);
    let top = ascender - origin;
    (if top.is_finite() { top } else { upm * 0.8 }, if height.is_finite() { height } else { upm })
}

fn ascender_descender(font: &Font, master: &str) -> (f64, f64) {
    let upm = f64::from(font.units_per_em);
    match font.master(master) {
        Ok(m) => (font.metric_pos(m, metric::ASCENDER, upm * 0.8), font.metric_pos(m, metric::DESCENDER, -upm * 0.2)),
        Err(_) => (upm * 0.8, -upm * 0.2),
    }
}

/// A `{left, right}` object read as two sides.
fn pair_param(p: &Params, key: &str) -> Result<Option<(Side, Side)>> {
    let Some(obj) = p.opt_object(key)? else { return Ok(None) };
    let side = |name: &str| -> Result<Side> {
        let text = obj.get(name).and_then(Value::as_str).ok_or_else(|| p.bad(format!("`{key}.{name}` must be a glyph name or @group")))?;
        Side::parse(text).map_err(|e| p.bad(format!("`{key}.{name}`: {e}")))
    };
    Ok(Some((side("left")?, side("right")?)))
}

// ---------- kerning.pairsPreview ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    First,
    Second,
    Value,
    Stored,
}

/// The first member of each group on the side facing a pair at `position`.
fn first_members(font: &Font, direction: Direction, position: Position) -> HashMap<&str, &str> {
    let side = facing(direction, position);
    let mut out = HashMap::new();
    for g in font.glyphs.iter() {
        if let Some(group) = side.of(&g.kern_groups) {
            out.entry(group).or_insert(g.name.as_str());
        }
    }
    out
}

/// The glyph a side is drawn by: itself, or its group's first member among `firsts` ([`first_members`]).
fn drawn(firsts: &HashMap<&str, &str>, side: &Side) -> String {
    match side {
        Side::Glyph(name) => name.clone(),
        Side::Group(group) => firsts.get(group.as_str()).map_or(String::new(), |s| s.to_string()),
    }
}

/// Whether a side names `glyph`, or the group `glyph` has on the side facing the pair.
fn names_glyph(font: &Font, direction: Direction, side: &Side, position: Position, glyph: &str) -> bool {
    match side {
        Side::Glyph(name) => name == glyph,
        Side::Group(group) => font.glyph(glyph).is_some_and(|g| facing(direction, position).of(&g.kern_groups) == Some(group.as_str())),
    }
}

struct PreviewRow {
    index: usize,
    left: String,
    right: String,
    value: f64,
    first: String,
    second: String,
}

fn preview_rows(font: &Font, direction: Direction, source: &str, glyph: Option<&str>, order: Order) -> Vec<PreviewRow> {
    let at: HashMap<&str, usize> = font.glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let at = |name: &str| at.get(name).copied().unwrap_or(usize::MAX);
    let keep = |p: &ListedPair<'_>| {
        glyph.is_none_or(|g| {
            names_glyph(font, direction, &p.left(), Position::First, g) || names_glyph(font, direction, &p.right(), Position::Second, g)
        })
    };
    let (lefts, rights) = (first_members(font, direction, Position::First), first_members(font, direction, Position::Second));
    let mut rows: Vec<PreviewRow> = stored_pairs(font, direction, source)
        .into_iter()
        .filter(keep)
        .take(MAX_PREVIEW_ROWS)
        .map(|p| {
            let (left, right) = (p.left(), p.right());
            PreviewRow {
                index: p.index,
                first: drawn(&lefts, &left),
                second: drawn(&rights, &right),
                left: left.command(),
                right: right.command(),
                value: p.value,
            }
        })
        .collect();
    match order {
        Order::First => rows.sort_by_key(|r| (at(&r.first), at(&r.second), r.index)),
        Order::Second => rows.sort_by_key(|r| (at(&r.second), at(&r.first), r.index)),
        Order::Value => rows.sort_by(|a, b| b.value.abs().total_cmp(&a.value.abs()).then(a.index.cmp(&b.index))),
        Order::Stored => {}
    }
    rows
}

/// The first row whose sorted-by glyph encodes `c`, else whose name starts with it.
fn jump_target(font: &Font, rows: &[PreviewRow], order: Order, c: char) -> Option<usize> {
    fn key(r: &PreviewRow, order: Order) -> &str {
        if order == Order::Second { r.second.as_str() } else { r.first.as_str() }
    }
    let encoded = |name: &str| font.glyph(name).is_some_and(|g| g.unicodes.contains(&u32::from(c)));
    rows.iter().position(|r| encoded(key(r, order))).or_else(|| rows.iter().position(|r| key(r, order).starts_with(c)))
}

/// `since: [{left, right, value}]` keyed by the sides as commands spell them.
fn since_param(p: &Params) -> Result<Option<HashMap<(String, String), f64>>> {
    let Some(list) = p.opt_array("since")? else { return Ok(None) };
    if list.len() > MAX_PREVIEW_ROWS {
        return Err(p.bad(format!("`since` holds {} pairs; at most {MAX_PREVIEW_ROWS} are read", list.len())));
    }
    let mut out = HashMap::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let side = |k: &str| -> Result<String> {
            let text = item.get(k).and_then(Value::as_str).ok_or_else(|| p.bad(format!("`since[{i}].{k}` must be a glyph name or @group")))?;
            Ok(Side::parse(text).map_err(|e| p.bad(format!("`since[{i}].{k}`: {e}")))?.command())
        };
        let value = item.get("value").and_then(Value::as_f64).filter(|v| v.is_finite());
        let value = value.ok_or_else(|| p.bad(format!("`since[{i}].value` must be a number")))?;
        out.insert((side("left")?, side("right")?), value);
    }
    Ok(Some(out))
}

fn pairs_preview(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("kerning.pairsPreview", p)?;
    let direction = direction_param(&p)?;
    let font = s.font()?;
    let master = super::shared::master(&p, font)?;
    let glyph = match p.opt_str("glyph")? {
        None => None,
        Some(g) => Some(font.glyph(g).map(|g| g.name.clone()).ok_or_else(|| p.bad(format!("the font has no glyph `{}`", clip(g))))?),
    };
    let order = match p.opt_str("order")? {
        None | Some("first") => Order::First,
        Some("second") => Order::Second,
        Some("value") => Order::Value,
        Some("stored") => Order::Stored,
        Some(o) => return Err(p.bad(format!("`order` must be first, second, value or stored, got `{}`", clip(o)))),
    };
    let (start, count) = match p.get("range").filter(|v| !v.is_null()) {
        None => (0, DEFAULT_PREVIEW_COUNT),
        Some(range) => {
            let r = Params::new("kerning.pairsPreview", range)?;
            let limit = i64::try_from(MAX_PREVIEW_ROWS).unwrap_or(i64::MAX);
            let start = r.opt_int("start", 0, limit)?.unwrap_or(0);
            let count = r.opt_int("count", 0, limit)?;
            (usize::try_from(start).unwrap_or(0), count.map_or(DEFAULT_PREVIEW_COUNT, |c| usize::try_from(c).unwrap_or(0)))
        }
    };
    let select = pair_param(&p, "select")?.map(|(l, r)| (l.command(), r.command()));
    let jump = match p.opt_str("jump")? {
        None => None,
        Some(text) => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Some(c),
                _ => return Err(p.bad("`jump` must be one character")),
            }
        }
    };
    let since = since_param(&p)?;
    let source = source_of(font, &master);
    let rows = preview_rows(font, direction, &source, glyph.as_deref(), order);
    let selected = select.as_ref().and_then(|(l, r)| rows.iter().position(|row| row.left == *l && row.right == *r));
    let jump_to = jump.and_then(|c| jump_target(font, &rows, order, c));
    let mut widths = BTreeMap::new();
    let mut heights = BTreeMap::new();
    let listed: Vec<Value> = rows
        .iter()
        .skip(start)
        .take(count)
        .map(|r| {
            for name in [&r.first, &r.second] {
                if !name.is_empty() && !widths.contains_key(name.as_str()) {
                    widths.insert(name.as_str(), width(font, name, &master));
                    if direction == Direction::Vertical {
                        heights.insert(name.as_str(), vertical_box(font, name, &master).1);
                    }
                }
            }
            let mut row = json!({ "left": r.left, "right": r.right, "value": r.value, "index": r.index, "first": r.first, "second": r.second });
            if let (Some(since), Some(map)) = (&since, row.as_object_mut()) {
                let was = since.get(&(r.left.clone(), r.right.clone())).copied();
                let changed = was != Some(r.value);
                map.insert("changed".into(), json!(changed));
                map.insert("was".into(), if changed { json!(was) } else { Value::Null });
            }
            row
        })
        .collect();
    let mut out = json!({
        "master": master, "source": source, "direction": direction.name(), "order": match order { Order::First => "first", Order::Second => "second", Order::Value => "value", Order::Stored => "stored" },
        "total": rows.len(), "start": start, "count": listed.len(), "unitsPerEm": font.units_per_em,
        "selected": selected, "jumpTo": jump_to, "rows": listed, "widths": widths,
    });
    if direction == Direction::Vertical
        && let Some(map) = out.as_object_mut()
    {
        map.insert("heights".into(), json!(heights));
    }
    Ok(out)
}

// ---------- kerning.groupsEditor ----------

/// The glyphs a side covers at `position`: itself, or its group's members on the side facing the pair.
fn side_glyphs(p: &Params, font: &Font, direction: Direction, side: &Side, position: Position) -> Result<Vec<String>> {
    match side {
        Side::Glyph(name) => font.glyph(name).map(|g| vec![g.name.clone()]).ok_or_else(|| p.bad(format!("the font has no glyph `{}`", clip(name)))),
        Side::Group(group) => Ok(members(font, facing(direction, position), group).into_iter().map(str::to_string).collect()),
    }
}

fn combinations(s: &mut Session, p: &Params, direction: Direction, master: &str, left: &Side, right: &Side) -> Result<Value> {
    let index = s.kern_index()?;
    let font = s.font()?;
    let lefts = side_glyphs(p, font, direction, left, Position::First)?;
    let rights = side_glyphs(p, font, direction, right, Position::Second)?;
    let count = lefts.len().saturating_mul(rights.len());
    let listed = count <= MAX_COMBINATIONS;
    let mut rows = Vec::new();
    if listed {
        for first in &lefts {
            for second in &rights {
                let applied = index.lookup(direction, master, first, second).ok().flatten();
                rows.push(json!({
                    "first": first, "second": second,
                    "value": applied.map_or(0.0, |a| a.value),
                    "pair": applied.map(|a| json!({ "left": Side::from_stored(a.first).command(), "right": Side::from_stored(a.second).command() })),
                    "step": applied.map(|a| a.step.name()),
                }));
            }
        }
    }
    Ok(json!({ "left": left.command(), "right": right.command(), "count": count, "listed": listed, "rows": rows }))
}

fn groups_editor(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("kerning.groupsEditor", p)?;
    let pair = pair_param(&p, "pair")?;
    let direction = direction_param(&p)?;
    let font = s.font()?;
    let master = super::shared::master(&p, font)?;
    let group = p.opt_str("group")?;
    if let Some(g) = group
        && (g.is_empty() || g.len() > MAX_NAME_LEN)
    {
        return Err(p.bad(format!("`group` must be a name of 1 to {MAX_NAME_LEN} bytes")));
    }
    let side = match p.opt_str("side")? {
        Some("left") => GroupSide::Left,
        Some("right") => GroupSide::Right,
        Some("top") => GroupSide::Top,
        Some("bottom") => GroupSide::Bottom,
        Some(o) => return Err(p.bad(format!("`side` must be left, right, top or bottom, got `{}`", clip(o)))),
        None => {
            let (usual, other) = match direction {
                Direction::Vertical => (GroupSide::Top, GroupSide::Bottom),
                _ => (GroupSide::Left, GroupSide::Right),
            };
            match group {
                Some(g) if members(font, usual, g).is_empty() && !members(font, other, g).is_empty() => other,
                _ => usual,
            }
        }
    };
    let groups: Vec<Value> = group_list(font, side).iter().map(|(name, glyphs)| json!({ "name": name, "count": glyphs.len() })).collect();
    let listed: Vec<String> = group.map(|g| members(font, side, g).into_iter().map(str::to_string).collect()).unwrap_or_default();
    let stacked: Vec<Value> = listed
        .iter()
        .take(MAX_STACKED)
        .map(|name| {
            let w = width(font, name, &master);
            let (top, height) = vertical_box(font, name, &master);
            match side {
                GroupSide::Left => json!({ "name": name, "offset": 0.0, "width": w }),
                GroupSide::Right => json!({ "name": name, "offset": -w, "width": w }),
                GroupSide::Top => json!({ "name": name, "offset": -top, "width": w, "height": height }),
                GroupSide::Bottom => json!({ "name": name, "offset": height - top, "width": w, "height": height }),
            }
        })
        .collect();
    let (ascender, descender) = ascender_descender(font, &master);
    let mut out = json!({
        "side": side.name(), "direction": direction.name(), "master": master, "group": group, "isNew": group.is_some() && listed.is_empty(),
        "groups": groups, "members": listed, "stacked": stacked, "ascender": ascender, "descender": descender,
    });
    if let Some((left, right)) = pair {
        let found = combinations(s, &p, direction, &master, &left, &right)?;
        if let Some(map) = out.as_object_mut() {
            map.insert("combinations".into(), found);
        }
    }
    Ok(out)
}

// ---------- kerning.reviewRows ----------

fn review_rows(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("kerning.reviewRows", p)?;
    let pairs = match p.opt_str("list")? {
        None | Some("pairs") => true,
        Some("phrases") => false,
        Some(o) => return Err(p.bad(format!("`list` must be pairs or phrases, got `{}`", clip(o)))),
    };
    let (rows, source) = match (p.opt_str("text")?, p.opt_str("path")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `text` or `path`, not both")),
        (Some(text), None) => (parse_pair_list(text.as_bytes()).map_err(|e| p.bad(e))?, "text".to_string()),
        (None, Some(path)) => (read_pair_list_file(path).and_then(|b| parse_pair_list(&b)).map_err(|e| p.bad(e))?, path.to_string()),
        (None, None) => (builtin(pairs), "builtin".to_string()),
    };
    let direction = direction_param(&p)?;
    let font = s.font()?;
    let master = super::shared::master(&p, font)?;
    let map = char_map(font);
    let sides: Vec<Option<std::result::Result<(String, String), String>>> = rows.iter().map(|r| row_pair(font, &map, r)).collect();
    // The text of each `#KPL:W` row's marked line: what a window draws around the pair.
    let marked: Vec<Option<(Vec<String>, usize)>> = rows
        .iter()
        .map(|r| {
            let line = r.lines.iter().position(|l| r.form == RowForm::Words && l.len() > 1)?;
            let (glyphs, mark) = line_glyphs(font, &map, r, line).ok()?;
            Some((glyphs, mark?))
        })
        .collect();

    // The value the pair has on the canvas: its own, else its groups'.
    let index = KernIndex::new(font);
    let table = index.table(direction, &master).map_err(|e| p.bad(e.to_string()))?;
    let stored = |left: &str, right: &str| table.value(&Side::parse(left).ok()?, &Side::parse(right).ok()?);
    let values: Vec<Option<f64>> = sides.iter().map(|found| found.as_ref()?.as_ref().ok().and_then(|(l, r)| stored(l, r))).collect();

    let propose = match p.get("propose") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(Map::new()),
        Some(Value::Object(given)) => {
            if let Some(k) = given.keys().find(|k| !AUTO_KERN_OPTIONS.contains(&k.as_str())) {
                return Err(p.bad(format!("`propose` takes {}, not `{}`", AUTO_KERN_OPTIONS.join(", "), clip(k))));
            }
            Some(given.clone())
        }
        Some(_) => return Err(p.bad("`propose` must be true, false or an object of kerning.autoKern options")),
    };
    if propose.is_some() && direction == Direction::Vertical {
        return Err(p.bad("`propose` works in \"ltr\" and \"rtl\": outlines are measured side by side"));
    }
    let covered: HashSet<usize> = match p.opt_array("rows")? {
        None => (0..rows.len()).collect(),
        Some(list) => list
            .iter()
            .map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n < rows.len()))
            .collect::<Option<HashSet<usize>>>()
            .ok_or_else(|| p.bad(format!("`rows` must list rows from 0 to {}", rows.len().saturating_sub(1))))?,
    };

    let mut proposed: HashMap<(String, String), Value> = HashMap::new();
    let mut proposal = Value::Null;
    if let Some(mut params) = propose {
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        for (i, found) in sides.iter().enumerate() {
            if let (true, Some(Ok((l, r)))) = (covered.contains(&i), found)
                && seen.insert((l, r))
            {
                list.push(json!([l, r]));
            }
        }
        if list.is_empty() {
            return Err(p.bad("none of the covered rows is a pair of glyphs or groups the font has"));
        }
        if list.len() > MAX_PROPOSAL_PAIRS {
            return Err(p.bad(format!("the proposal covers {} pairs; at most {MAX_PROPOSAL_PAIRS}", list.len())));
        }
        params.insert("pairs".into(), Value::Array(list));
        params.insert("masters".into(), json!([master]));
        params.insert("direction".into(), json!(direction.name()));
        params.insert("apply".into(), json!(false));
        let reply = super::autokern::auto_kern(s, &Value::Object(params))?;
        for v in reply.get("pairs").and_then(Value::as_array).into_iter().flatten() {
            let found = json!({ "value": v.get("value"), "previous": v.get("previous"), "result": v.get("result") });
            for asked in v.get("for").and_then(Value::as_array).into_iter().flatten() {
                let side = |at: usize| asked.get(at).and_then(Value::as_str).map(str::to_string);
                if let (Some(l), Some(r)) = (side(0), side(1)) {
                    proposed.insert((l, r), found.clone());
                }
            }
        }
        proposal = json!({ "pairs": reply.get("pairs"), "targets": reply.get("targets"), "skipped": reply.get("skipped") });
    }

    let listed: Vec<Value> = rows
        .iter()
        .zip(&sides)
        .enumerate()
        .map(|(i, (row, sides))| {
            let mut out =
                json!({ "index": i, "line": row.line, "label": row.label(), "pair": row.is_pair() || sides.is_some(), "value": Value::Null });
            if let Some(map) = out.as_object_mut() {
                if let Some(Some((glyphs, mark))) = marked.get(i) {
                    map.insert("glyphs".into(), json!(glyphs));
                    map.insert("mark".into(), json!(mark));
                }
                match sides {
                    Some(Ok((l, r))) => {
                        let key = (l.clone(), r.clone());
                        map.insert("left".into(), json!(l));
                        map.insert("right".into(), json!(r));
                        map.insert("value".into(), json!(values.get(i).copied().flatten()));
                        if let Some(found) = proposed.get(&key).filter(|_| covered.contains(&i)) {
                            map.insert("proposed".into(), found.clone());
                        }
                    }
                    Some(Err(e)) => {
                        map.insert("error".into(), json!(e));
                    }
                    None => {}
                }
            }
            out
        })
        .collect();
    Ok(json!({
        "master": master, "direction": direction.name(), "list": if pairs { "pairs" } else { "phrases" }, "source": source,
        "count": listed.len(), "rows": listed, "proposal": proposal,
    }))
}

// ---------- kerning.nextGroupMember ----------

fn next_group_member(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("kerning.nextGroupMember", p)?;
    let direction = direction_param(&p)?;
    let position = match p.str("side")? {
        "left" => Position::First,
        "right" => Position::Second,
        o => return Err(p.bad(format!("`side` must be left or right, got `{}`", clip(o)))),
    };
    let forward = match p.opt_str("step")? {
        None | Some("next") => true,
        Some("previous") => false,
        Some(o) => return Err(p.bad(format!("`step` must be next or previous, got `{}`", clip(o)))),
    };
    let (left, right) = (p.str("left")?, p.str("right")?);
    let font = s.font()?;
    for name in [left, right] {
        if font.glyph(name).is_none() {
            return Err(p.bad(format!("the font has no glyph `{}`", clip(name))));
        }
    }
    let glyph = if position == Position::First { left } else { right };
    let side = facing(direction, position);
    let group = font
        .glyph(glyph)
        .and_then(|g| side.of(&g.kern_groups))
        .ok_or_else(|| p.bad(format!("`{}` has no {} kerning group", clip(glyph), side.name())))?;
    let list = members(font, side, group);
    let count = list.len();
    let at = list.iter().position(|m| *m == glyph);
    let next = at.and_then(|at| if forward { (at + 1).checked_rem(count) } else { at.checked_add(count.saturating_sub(1))?.checked_rem(count) });
    let (index, member) =
        next.and_then(|i| Some((i, *list.get(i)?))).ok_or_else(|| p.bad(format!("the group `{}` has no member to step to", clip(group))))?;
    let (left, right) = if position == Position::First { (member, right) } else { (left, member) };
    Ok(json!({ "left": left, "right": right, "group": group, "index": index, "count": count, "direction": direction.name() }))
}
