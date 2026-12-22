//! What the kerning review views show, as queries: the Kerning Pairs Preview's rows with the glyphs
//! each pair is drawn by (`kerning.pairsPreview`), the Kerning Groups Editor's groups, members and
//! the combinations a group pair covers (`kerning.groupsEditor`), and the Pairs & Phrases work list
//! with stored values and an auto-kerning proposal (`kerning.reviewRows`). Behaviour notes:
//! `docs/spec/90-secondary-references.md` and the rows of
//! `spec/inventory/90-secondary.toml`.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_model::{Font, MAX_NAME_LEN, metric};
use glyphcraft_spacing::kerning::pairs::{ListedPair, stored_pairs};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing, group_list, members};
use glyphcraft_spacing::metrics_source;
use serde_json::{Map, Value, json};

use super::pair_list::{PairListRow, builtin, char_map, parse_pair_list, read_pair_list_file};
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
            "{master?: id (default: the first master), glyph?: name (only the pairs naming this glyph or a group it has on the side facing the pair), order?: \"first\"|\"second\"|\"value\"|\"stored\" (default first: by the first drawn glyph in glyph order, then the second; second: the other way round; value: size of the value, largest first; stored: the order kerning.listPairs lists; ties keep stored order), range?: {start?: number (default 0), count?: number (default 1000)}, select?: {left, right}, jump?: one character, since?: [{left, right, value}] (the values the preview opened with)} the stored left-to-right pairs of the master as the Kerning Pairs Preview lists them, each with the glyphs it is drawn by: the side's glyph, or its group's first member on the side facing the pair (empty when the group has none). A linked master lists the pairs of the master it follows. With since, a row whose value differs or that is new is marked changed, with the value it had. At most 200000 pairs → {master, source, order, total, start, count, unitsPerEm, selected: row|null, jumpTo: row|null, rows: [{left, right, value, index, first, second, changed?, was?}], widths: {glyph: advance width}}",
            has_doc,
            pairs_preview
        ),
        cmd!(
            query "kerning.groupsEditor",
            "Kerning Groups Editor Contents",
            [],
            None,
            "{side?: \"left\"|\"right\" (default: the side that has `group`, else left), group?: name, master?: id (default: the first master), pair?: {left: name|\"@group\", right: name|\"@group\"}} what the Kerning Groups Editor shows: the groups of one side with their member counts, the members of `group` in glyph order (a group no glyph has is new and empty) and where the stacked view places each, from the alignment line (0 for a left group, minus the advance width for a right group), and the master's ascender and descender. With pair, every glyph combination the pair covers (a group side expands to its members on the side facing the pair) with the value that applies and the stored pair and lookup step it comes from; more than 2500 combinations are counted, not listed → {side, master, group, isNew, groups: [{name, count}], members, stacked: [{name, offset, width}], ascender, descender, combinations?: {left, right, count, listed, rows: [{first, second, value, pair: {left, right}|null, step: string|null}]}}",
            has_doc,
            groups_editor
        ),
        cmd!(
            query "kerning.reviewRows",
            "Pairs and Phrases Rows",
            [],
            None,
            "{master?: id (default: the first master), list?: \"pairs\"|\"phrases\" (default pairs), text?: string, path?: path (a work list in the format kerning.loadPairList reads; default the built-in list), propose?: bool|{the options of kerning.autoKern: separation, minKern, onlyCloser, touching, keepExisting, round, step, depth, depthShare}, rows?: [row] (the rows the proposal covers, from 0; default every pair row)} the rows of a Pairs & Phrases work list: each pair row with its sides as commands spell them (a word naming no glyph but one character is the glyph that encodes it) and the value stored for exactly that pair in the master; a pair row whose words name nothing says why. With propose, kerning.autoKern runs on the pair rows without storing and each covered row gets its proposal → {master, list, source: \"builtin\"|\"text\"|path, count, rows: [{index, line, label, pair, left?, right?, value: number|null, error?, proposed?: {value, previous, result}}], proposal: {pairs, targets, skipped}|null}",
            has_doc,
            review_rows
        )
        .files(const { &[FileParam::read("path")] }),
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
fn first_members(font: &Font, position: Position) -> HashMap<&str, &str> {
    let side = facing(Direction::Ltr, position);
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
fn names_glyph(font: &Font, side: &Side, position: Position, glyph: &str) -> bool {
    match side {
        Side::Glyph(name) => name == glyph,
        Side::Group(group) => font.glyph(glyph).is_some_and(|g| facing(Direction::Ltr, position).of(&g.kern_groups) == Some(group.as_str())),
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

fn preview_rows(font: &Font, source: &str, glyph: Option<&str>, order: Order) -> Vec<PreviewRow> {
    let at: HashMap<&str, usize> = font.glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let at = |name: &str| at.get(name).copied().unwrap_or(usize::MAX);
    let keep = |p: &ListedPair<'_>| {
        glyph.is_none_or(|g| names_glyph(font, &p.left(), Position::First, g) || names_glyph(font, &p.right(), Position::Second, g))
    };
    let (lefts, rights) = (first_members(font, Position::First), first_members(font, Position::Second));
    let mut rows: Vec<PreviewRow> = stored_pairs(font, Direction::Ltr, source)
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
    let rows = preview_rows(font, &source, glyph.as_deref(), order);
    let selected = select.as_ref().and_then(|(l, r)| rows.iter().position(|row| row.left == *l && row.right == *r));
    let jump_to = jump.and_then(|c| jump_target(font, &rows, order, c));
    let mut widths = BTreeMap::new();
    let listed: Vec<Value> = rows
        .iter()
        .skip(start)
        .take(count)
        .map(|r| {
            for name in [&r.first, &r.second] {
                if !name.is_empty() && !widths.contains_key(name.as_str()) {
                    widths.insert(name.as_str(), width(font, name, &master));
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
    Ok(json!({
        "master": master, "source": source, "order": match order { Order::First => "first", Order::Second => "second", Order::Value => "value", Order::Stored => "stored" },
        "total": rows.len(), "start": start, "count": listed.len(), "unitsPerEm": font.units_per_em,
        "selected": selected, "jumpTo": jump_to, "rows": listed, "widths": widths,
    }))
}

// ---------- kerning.groupsEditor ----------

/// The glyphs a side covers at `position`: itself, or its group's members on the side facing the pair.
fn side_glyphs(p: &Params, font: &Font, side: &Side, position: Position) -> Result<Vec<String>> {
    match side {
        Side::Glyph(name) => font.glyph(name).map(|g| vec![g.name.clone()]).ok_or_else(|| p.bad(format!("the font has no glyph `{}`", clip(name)))),
        Side::Group(group) => Ok(members(font, facing(Direction::Ltr, position), group).into_iter().map(str::to_string).collect()),
    }
}

fn combinations(s: &mut Session, p: &Params, master: &str, left: &Side, right: &Side) -> Result<Value> {
    let index = s.kern_index()?;
    let font = s.font()?;
    let lefts = side_glyphs(p, font, left, Position::First)?;
    let rights = side_glyphs(p, font, right, Position::Second)?;
    let count = lefts.len().saturating_mul(rights.len());
    let listed = count <= MAX_COMBINATIONS;
    let mut rows = Vec::new();
    if listed {
        for first in &lefts {
            for second in &rights {
                let applied = index.lookup(Direction::Ltr, master, first, second).ok().flatten();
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
        Some(o) => return Err(p.bad(format!("`side` must be left or right, got `{}`", clip(o)))),
        None => match group {
            Some(g) if members(font, GroupSide::Left, g).is_empty() && !members(font, GroupSide::Right, g).is_empty() => GroupSide::Right,
            _ => GroupSide::Left,
        },
    };
    let groups: Vec<Value> = group_list(font, side).iter().map(|(name, glyphs)| json!({ "name": name, "count": glyphs.len() })).collect();
    let listed: Vec<String> = group.map(|g| members(font, side, g).into_iter().map(str::to_string).collect()).unwrap_or_default();
    let stacked: Vec<Value> = listed
        .iter()
        .take(MAX_STACKED)
        .map(|name| {
            let w = width(font, name, &master);
            json!({ "name": name, "offset": if side == GroupSide::Right { -w } else { 0.0 }, "width": w })
        })
        .collect();
    let upm = f64::from(font.units_per_em);
    let (ascender, descender) = match font.master(&master) {
        Ok(m) => (font.metric_pos(m, metric::ASCENDER, upm * 0.8), font.metric_pos(m, metric::DESCENDER, -upm * 0.2)),
        Err(_) => (upm * 0.8, -upm * 0.2),
    };
    let mut out = json!({
        "side": side.name(), "master": master, "group": group, "isNew": group.is_some() && listed.is_empty(),
        "groups": groups, "members": listed, "stacked": stacked, "ascender": ascender, "descender": descender,
    });
    if let Some((left, right)) = pair {
        let found = combinations(s, &p, &master, &left, &right)?;
        if let Some(map) = out.as_object_mut() {
            map.insert("combinations".into(), found);
        }
    }
    Ok(out)
}

// ---------- kerning.reviewRows ----------

/// A pair row's word as a command side: `@group` as written, a glyph name the font has, or a single character a glyph
/// encodes (`chars`, from [`char_map`]).
fn side_text(font: &Font, chars: &HashMap<u32, &str>, word: &str) -> std::result::Result<String, String> {
    if word.starts_with('@') {
        return Side::parse(word).map(|s| s.command()).map_err(|e| format!("`{}`: {e}", clip(word)));
    }
    if font.glyph(word).is_some() {
        return Ok(word.to_string());
    }
    let mut letters = word.chars();
    if let (Some(c), None) = (letters.next(), letters.next())
        && let Some(name) = chars.get(&u32::from(c))
    {
        return Ok(name.to_string());
    }
    Err(format!("the font has no glyph `{}`", clip(word)))
}

/// The sides of a pair row, or why its words name nothing.
fn row_sides(font: &Font, chars: &HashMap<u32, &str>, row: &PairListRow) -> Option<std::result::Result<(String, String), String>> {
    let [left, right] = row.lines.first().map(Vec::as_slice).filter(|_| row.is_pair())? else { return None };
    Some(side_text(font, chars, left).and_then(|l| side_text(font, chars, right).map(|r| (l, r))))
}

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
    let font = s.font()?;
    let master = super::shared::master(&p, font)?;
    let source_master = source_of(font, &master);
    // Of two spellings of one pair the first stored applies, as in lookup.
    let mut stored: HashMap<(String, String), f64> = HashMap::new();
    for pair in stored_pairs(font, Direction::Ltr, &source_master) {
        stored.entry((pair.left().command(), pair.right().command())).or_insert(pair.value);
    }
    let chars = char_map(font);
    let sides: Vec<Option<std::result::Result<(String, String), String>>> = rows.iter().map(|r| row_sides(font, &chars, r)).collect();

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
        params.insert("apply".into(), json!(false));
        let reply = super::autokern::auto_kern(s, &Value::Object(params))?;
        for v in reply.get("pairs").and_then(Value::as_array).into_iter().flatten() {
            let side = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
            if let (Some(l), Some(r)) = (side("left"), side("right")) {
                proposed.insert((l, r), json!({ "value": v.get("value"), "previous": v.get("previous"), "result": v.get("result") }));
            }
        }
        proposal = json!({ "pairs": reply.get("pairs"), "targets": reply.get("targets"), "skipped": reply.get("skipped") });
    }

    let listed: Vec<Value> = rows
        .iter()
        .zip(&sides)
        .enumerate()
        .map(|(i, (row, sides))| {
            let mut out = json!({ "index": i, "line": row.line, "label": row.label(), "pair": row.is_pair(), "value": Value::Null });
            if let Some(map) = out.as_object_mut() {
                match sides {
                    Some(Ok((l, r))) => {
                        let key = (l.clone(), r.clone());
                        map.insert("left".into(), json!(l));
                        map.insert("right".into(), json!(r));
                        map.insert("value".into(), json!(stored.get(&key)));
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
    Ok(
        json!({ "master": master, "list": if pairs { "pairs" } else { "phrases" }, "source": source, "count": listed.len(), "rows": listed, "proposal": proposal }),
    )
}
