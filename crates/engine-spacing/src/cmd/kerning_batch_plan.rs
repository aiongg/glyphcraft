//! What the kerning batch dialogs (Auto Kern, Kern to Distance, Remove Pairs, Vertical Kerning
//! from Horizontal) and the Kerning window's row menu work out before a command runs: the pairs a
//! source names and the command's parameters (`kerning.batchPlan`), the vertical pairs each master
//! stores (`kerning.verticalCounts`), and which row-menu items apply (`kerning.rowActions`). The
//! batch commands' previews (`apply: false`) list their changes as rows through [`preview_rows`].
//! Behaviour notes: `docs/spec/08-spacing-kerning.md` § 3.8.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::{Font, MAX_NAME_LEN};
use glyphcraft_spacing::kerning::pairs::stored_pairs;
use glyphcraft_spacing::kerning::{Direction, Side};
use glyphcraft_spacing::metrics_source;
use serde_json::{Map, Value, json};

use super::pair_list::{BUILTIN_PAIRS, parse_pair_list, row_pairs};
use super::*;
use crate::params::Params;

/// Most pairs a plan hands to a command; the rest are reported as `capped`.
pub const MAX_PLAN_PAIRS: usize = 20_000;
/// Most characters of a typed list of sides.
pub const MAX_TYPED_CHARS: usize = 10_000;
/// Most rows a row-menu query reads.
const MAX_ROWS: usize = 500_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "kerning.batchPlan",
            "Plan Kerning Batch",
            [],
            None,
            "{kind: \"autoKern\"|\"kernToDistance\"|\"removeByRule\"|\"verticalFromHorizontal\", source?: \"pairs\"|\"glyphs\"|\"typed\"|\"list\"|\"all\" (Auto Kern and Kern to Distance; default all), pairs?: [[left, right]] (source pairs: rows picked in the pair list), glyphs?: [names] (source glyphs: each with each; source typed: the glyphs paired with the typed sides; removeByRule with onlySelected: the glyphs whose pairs are removed), typed?: string (source typed: glyph names, @groups or names of filters, separated by spaces or commas; or the name of one filter; at most 10000 characters), order?: \"first\"|\"second\"|\"both\" (source typed: where the glyphs stand; default first), list?: pair-list text (source list; default the built-in pairs list), selected?: [row indices] (source list: the rows used; default every row), master?: id (default: every master), direction?: \"ltr\"|\"rtl\"|\"vertical\" (default ltr; vertical only for removeByRule), settings?: {separation?, minKern?, round?, onlyCloser?, touching?, whole?, keepExisting?, step?, depth?, depthShare? (autoKern); distance (kernToDistance); smallerThan?, exceptionsWithin?, onlySelected? (removeByRule)}} the command a batch dialog runs and its parameters, without apply. The pairs come out deduplicated in source order; source all takes the stored pairs of the masters (Kern to Distance reads them by itself, so its plan names none). At most 20000 pairs: the rest are left out and `capped` is true → {command, params, pairs: [[left, right]], count, capped}",
            has_doc,
            batch_plan
        ),
        cmd!(
            query "kerning.verticalCounts",
            "Count Vertical Kerning",
            [],
            None,
            "{} the vertical pairs each master stores itself, what Vertical Kerning from Horizontal deletes; a master that takes its kerning from another stores none → {masters: [{master, name, count, linked: id|null}], total}",
            has_doc,
            vertical_counts
        ),
        cmd!(
            query "kerning.rowActions",
            "Kerning Row Actions",
            [],
            None,
            "{current?: {left: name|\"@group\", right: name|\"@group\"} (the pressed row), pairs?: [{left, right}] (the selected rows), master?: id (default: the first master), direction?: \"ltr\"|\"rtl\"|\"vertical\" (default ltr)} the Kerning window's row menu: Show All Glyphs and Make Exception act on the pressed row, Rename Left/Right Group on its group sides, Copy and Delete on the selected rows. Each item names the command it runs and its parameters; a rename still needs `to` and `scope` → {items: [{id, label, enabled, command, params: object|null}]}",
            has_doc,
            row_actions
        ),
    ]
}

// ---------- kerning.batchPlan ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    AutoKern,
    Distance,
    Remove,
    Vertical,
}

impl Kind {
    fn from_name(name: &str) -> Option<Kind> {
        match name {
            "autoKern" => Some(Kind::AutoKern),
            "kernToDistance" => Some(Kind::Distance),
            "removeByRule" => Some(Kind::Remove),
            "verticalFromHorizontal" => Some(Kind::Vertical),
            _ => None,
        }
    }

    fn command(self) -> &'static str {
        match self {
            Kind::AutoKern => "kerning.autoKern",
            Kind::Distance => "kerning.kernToDistance",
            Kind::Remove => "kerning.removePairsByRule",
            Kind::Vertical => "kerning.verticalFromHorizontal",
        }
    }

    /// The settings the command takes, and whether each is a number (else a bool).
    fn settings(self) -> &'static [(&'static str, bool)] {
        match self {
            Kind::AutoKern => &[
                ("separation", true),
                ("minKern", true),
                ("round", true),
                ("step", true),
                ("depth", true),
                ("depthShare", true),
                ("onlyCloser", false),
                ("touching", false),
                ("whole", false),
                ("keepExisting", false),
            ],
            Kind::Distance => &[("distance", true)],
            Kind::Remove => &[("smallerThan", true), ("exceptionsWithin", true), ("onlySelected", false)],
            Kind::Vertical => &[],
        }
    }
}

/// Distinct pairs in the order they come, at most [`MAX_PLAN_PAIRS`].
#[derive(Default)]
struct Collected {
    pairs: Vec<(String, String)>,
    seen: HashSet<(String, String)>,
    capped: bool,
}

impl Collected {
    /// Adds a pair; false once the cap is reached and a further distinct pair came.
    fn push(&mut self, left: &str, right: &str) -> bool {
        let pair = (left.to_string(), right.to_string());
        if self.seen.contains(&pair) {
            return true;
        }
        if self.pairs.len() >= MAX_PLAN_PAIRS {
            self.capped = true;
            return false;
        }
        self.seen.insert(pair.clone());
        self.pairs.push(pair);
        true
    }

    fn product(&mut self, firsts: &[String], seconds: &[String]) {
        for l in firsts {
            for r in seconds {
                if !self.push(l, r) {
                    return;
                }
            }
        }
    }
}

fn clip(text: &str) -> String {
    text.chars().take(40).collect()
}

/// `pairs: [[left, right]]`: two sides each, glyph names or `@group`.
fn pair_rows(p: &Params) -> Result<Option<Vec<(String, String)>>> {
    let Some(list) = p.opt_array("pairs")? else { return Ok(None) };
    if list.len() > MAX_ROWS {
        return Err(p.bad(format!("`pairs` holds {} pairs; at most {MAX_ROWS} are allowed", list.len())));
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let side = |at: usize| -> Result<String> {
            let text = item
                .get(at)
                .and_then(Value::as_str)
                .ok_or_else(|| p.bad(format!("`pairs[{i}]` must be [left, right], two glyph names or @groups")))?;
            Side::parse(text).map_err(|e| p.bad(format!("`pairs[{i}]`: {e}")))?;
            Ok(text.to_string())
        };
        if item.as_array().map(Vec::len) != Some(2) {
            return Err(p.bad(format!("`pairs[{i}]` must be [left, right], two glyph names or @groups")));
        }
        out.push((side(0)?, side(1)?));
    }
    Ok(Some(out))
}

/// The sides a typed list names: the glyphs of a filter the whole text names, else each word as a
/// glyph, an `@group` or a filter's glyphs. Repeats are dropped.
fn typed_sides(s: &mut Session, p: &Params, text: &str) -> Result<Vec<String>> {
    let text = text.trim();
    if text.is_empty() {
        return Err(p.bad("`typed` is empty; type glyph names, @groups or the name of a filter"));
    }
    if text.chars().nth(MAX_TYPED_CHARS).is_some() {
        return Err(p.bad(format!("`typed` holds at most {MAX_TYPED_CHARS} characters")));
    }
    let is_side = |s: &Session, word: &str| word.starts_with('@') || s.font().is_ok_and(|f| f.glyph(word).is_some());
    // A repeated word adds nothing.
    let mut repeats = HashSet::new();
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty() && repeats.insert(*w)).collect();
    // The names that can only be filters, the whole text first; one reading of the filters answers them all.
    let mut names: Vec<&str> = Vec::new();
    if !is_side(&*s, text) {
        names.push(text);
    }
    names.extend(words.iter().copied().filter(|w| *w != text && w.len() <= MAX_NAME_LEN + 1 && !is_side(&*s, w)));
    let mut filters: HashMap<&str, Vec<String>> = HashMap::new();
    if !names.is_empty() {
        let found = super::font_view::filters_glyphs(s, &names)?;
        filters = names.iter().copied().zip(found).filter_map(|(name, glyphs)| Some((name, glyphs?))).collect();
    }
    let mut out: Vec<String> = Vec::new();
    if let Some(glyphs) = filters.remove(text) {
        out = glyphs;
    } else {
        for word in words {
            if word.len() > MAX_NAME_LEN + 1 {
                return Err(p.bad(format!("`typed`: `{}…` is longer than a glyph name", clip(word))));
            }
            if is_side(&*s, word) {
                if word.starts_with('@') {
                    Side::parse(word).map_err(|e| p.bad(format!("`typed`: {e}")))?;
                }
                out.push(word.to_string());
            } else {
                let glyphs = filters.remove(word).ok_or_else(|| p.bad(format!("`typed`: no glyph, group or filter is named `{}`", clip(word))))?;
                out.extend(glyphs);
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|side| seen.insert(side.clone()));
    if out.is_empty() {
        return Err(p.bad("`typed`: the filter holds no glyph"));
    }
    Ok(out)
}

/// The master ids a plan covers: the one given, else every master.
fn plan_masters(p: &Params, font: &Font) -> Result<Vec<String>> {
    match p.opt_str("master")? {
        Some(id) => font.master(id).map(|m| vec![m.id.clone()]).map_err(|_| p.bad(format!("the font has no master `{}`", clip(id)))),
        None => Ok(font.masters.iter().map(|m| m.id.clone()).collect()),
    }
}

fn settings_into(p: &Params, kind: Kind, out: &mut Map<String, Value>) -> Result<bool> {
    let mut only_selected = false;
    let Some(given) = p.opt_object("settings")? else { return Ok(false) };
    let allowed = kind.settings();
    for (key, value) in given {
        if value.is_null() {
            continue;
        }
        let Some((_, number)) = allowed.iter().find(|(k, _)| *k == key.as_str()) else {
            let names: Vec<&str> = allowed.iter().map(|(k, _)| *k).collect();
            let list = if names.is_empty() { "nothing".to_string() } else { names.join(", ") };
            return Err(p.bad(format!("`settings` of {} takes {list}, not `{}`", kind.command(), clip(key))));
        };
        if *number {
            let v = value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| p.bad(format!("`settings.{key}` must be a finite number")))?;
            out.insert(key.clone(), json!(v));
        } else {
            let b = value.as_bool().ok_or_else(|| p.bad(format!("`settings.{key}` must be true or false")))?;
            if key == "onlySelected" {
                only_selected = b;
            } else {
                out.insert(key.clone(), json!(b));
            }
        }
    }
    Ok(only_selected)
}

fn batch_plan(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.batchPlan", v)?;
    let kind_name = p.str("kind")?;
    let kind = Kind::from_name(kind_name).ok_or_else(|| {
        p.bad(format!("`kind` must be autoKern, kernToDistance, removeByRule or verticalFromHorizontal, got `{}`", clip(kind_name)))
    })?;
    let direction = match p.opt_str("direction")? {
        None => Direction::Ltr,
        Some(name) => Direction::from_name(name).ok_or_else(|| p.bad(format!("`direction` must be ltr, rtl or vertical, got `{}`", clip(name))))?,
    };
    if direction == Direction::Vertical && matches!(kind, Kind::AutoKern | Kind::Distance) {
        return Err(p.bad(format!("{} works on left-to-right and right-to-left kerning only", kind.command())));
    }
    // A typed list may name filters, which are read through a query of their own, before the font
    // is borrowed for the rest.
    let source = p.opt_str("source")?.unwrap_or("all");
    let typed = if matches!(kind, Kind::AutoKern | Kind::Distance) && source == "typed" {
        let text = p.opt_str("typed")?.ok_or_else(|| p.bad("source typed needs `typed`"))?;
        Some(typed_sides(s, &p, text)?)
    } else {
        None
    };
    let font = s.font()?;
    let masters = plan_masters(&p, font)?;
    let mut params = Map::new();
    if p.opt_str("master")?.is_some() {
        params.insert("masters".into(), json!(masters));
    }
    let mut collected = Collected::default();
    if kind != Kind::Vertical {
        params.insert("direction".into(), json!(direction.name()));
    }
    let only_selected = settings_into(&p, kind, &mut params)?;
    match kind {
        Kind::AutoKern | Kind::Distance => {
            let mut names_pairs = true;
            match source {
                "pairs" => {
                    let rows = pair_rows(&p)?.ok_or_else(|| p.bad("source pairs needs `pairs`"))?;
                    for (l, r) in &rows {
                        if !collected.push(l, r) {
                            break;
                        }
                    }
                    if collected.pairs.is_empty() {
                        return Err(p.bad("`pairs` is empty; pick rows first"));
                    }
                }
                "glyphs" => {
                    let glyphs = p.opt_glyphs("glyphs", font)?.filter(|g| !g.is_empty()).ok_or_else(|| p.bad("source glyphs needs `glyphs`"))?;
                    collected.product(&glyphs, &glyphs);
                }
                "typed" => {
                    let glyphs = p.opt_glyphs("glyphs", font)?.filter(|g| !g.is_empty()).ok_or_else(|| p.bad("source typed needs `glyphs`"))?;
                    let typed = typed.unwrap_or_default();
                    let order = p.opt_str("order")?.unwrap_or("first");
                    if !matches!(order, "first" | "second" | "both") {
                        return Err(p.bad(format!("`order` must be first, second or both, got `{}`", clip(order))));
                    }
                    if order != "second" {
                        collected.product(&glyphs, &typed);
                    }
                    if order != "first" && !collected.capped {
                        collected.product(&typed, &glyphs);
                    }
                }
                "list" => {
                    let text = p.opt_str("list")?.unwrap_or(BUILTIN_PAIRS);
                    let rows = parse_pair_list(text.as_bytes()).map_err(|e| p.bad(format!("`list`: {e}")))?;
                    let selected: Vec<usize> = match p.opt_array("selected")? {
                        None => Vec::new(),
                        Some(list) => list
                            .iter()
                            .map(|i| {
                                i.as_u64()
                                    .and_then(|i| usize::try_from(i).ok())
                                    .filter(|i| *i < rows.len())
                                    .ok_or_else(|| p.bad(format!("`selected` holds row indices from 0 to {}", rows.len().saturating_sub(1))))
                            })
                            .collect::<Result<_>>()?,
                    };
                    for (l, r) in row_pairs(font, &rows, &selected).map_err(|e| p.bad(format!("`list`: {e}")))? {
                        if !collected.push(&l, &r) {
                            break;
                        }
                    }
                }
                "all" if kind == Kind::Distance => names_pairs = false,
                "all" => {
                    'masters: for m in &masters {
                        let shown = metrics_source(font, m).map_or_else(|| m.clone(), |src| src.id.clone());
                        for row in stored_pairs(font, direction, &shown) {
                            if !collected.push(&row.left().command(), &row.right().command()) {
                                break 'masters;
                            }
                        }
                    }
                    if collected.pairs.is_empty() {
                        return Err(p.bad("the masters store no pair in this direction"));
                    }
                }
                other => return Err(p.bad(format!("`source` must be pairs, glyphs, typed, list or all, got `{}`", clip(other)))),
            }
            if names_pairs {
                params.insert("pairs".into(), json!(collected.pairs.iter().map(|(l, r)| json!([l, r])).collect::<Vec<_>>()));
            }
            if kind == Kind::Distance && !params.contains_key("distance") {
                return Err(p.bad("Kern to Distance needs `settings.distance`"));
            }
        }
        Kind::Remove => {
            if !params.contains_key("smallerThan") && !params.contains_key("exceptionsWithin") {
                return Err(p.bad("Remove Pairs needs `settings.smallerThan`, `settings.exceptionsWithin` or both"));
            }
            if only_selected {
                let glyphs = p.opt_glyphs("glyphs", font)?.filter(|g| !g.is_empty()).ok_or_else(|| p.bad("onlySelected needs `glyphs`"))?;
                params.insert("glyphs".into(), json!(glyphs));
            }
        }
        Kind::Vertical => {}
    }
    let pairs: Vec<Value> = collected.pairs.iter().map(|(l, r)| json!([l, r])).collect();
    Ok(json!({
        "command": kind.command(),
        "params": Value::Object(params),
        "count": pairs.len(),
        "pairs": pairs,
        "capped": collected.capped,
    }))
}

// ---------- previews ----------

/// The changes a batch command's reply lists, one row each: `{left, right, master, gap, now,
/// new, classValue}` (`new` null: the pair is removed; `gap` and `classValue` null where the
/// command reports none). Rows that change nothing are left out.
pub(super) fn preview_rows(command: &str, reply: &Value) -> Vec<Value> {
    let key = if command == "kerning.removePairsByRule" { "removed" } else { "pairs" };
    let listed = reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    listed
        .iter()
        .filter_map(|row| {
            let number = |k: &str| row.get(k).and_then(Value::as_f64).filter(|v| v.is_finite());
            let (value, previous) = (number("value"), number("previous"));
            let (now, new) = match command {
                "kerning.removePairsByRule" => (value, None),
                "kerning.autoKern" => match row.get("result").and_then(Value::as_str) {
                    Some("set") => (previous, value),
                    Some("removed") => (previous, None),
                    _ => return None,
                },
                _ if row.get("changed").and_then(Value::as_bool) != Some(true) => return None,
                _ if row.get("removed").and_then(Value::as_bool) == Some(true) => (previous, None),
                _ => (previous, value),
            };
            if now.is_some() && now == new {
                return None;
            }
            Some(json!({
                "left": row.get("left").cloned().unwrap_or(Value::Null),
                "right": row.get("right").cloned().unwrap_or(Value::Null),
                "master": row.get("master").cloned().unwrap_or(Value::Null),
                "gap": number("gap"),
                "now": now,
                "new": new,
                "classValue": number("classValue"),
            }))
        })
        .collect()
}

// ---------- kerning.verticalCounts ----------

fn vertical_counts(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("kerning.verticalCounts", v)?;
    let font = s.font()?;
    let mut total = 0usize;
    let masters: Vec<Value> = font
        .masters
        .iter()
        .map(|m| {
            let linked = metrics_source(font, &m.id).filter(|src| src.id != m.id).map(|src| src.id.clone());
            let count: usize = if linked.is_some() {
                0
            } else {
                font.kerning.vertical.0.iter().filter(|t| t.master == m.id).flat_map(|t| t.firsts.iter()).map(|f| f.seconds.len()).sum()
            };
            total = total.saturating_add(count);
            json!({"master": m.id, "name": m.name, "count": count, "linked": linked})
        })
        .collect();
    Ok(json!({"masters": masters, "total": total}))
}

// ---------- kerning.rowActions ----------

/// `{left, right}` as two sides, refused when either is not a glyph name or `@group`.
fn row_of(p: &Params, at: &str, value: &Value) -> Result<(String, String)> {
    let side = |key: &str| -> Result<String> {
        let text = value.get(key).and_then(Value::as_str).ok_or_else(|| p.bad(format!("`{at}.{key}` must be a glyph name or @group")))?;
        Side::parse(text).map_err(|e| p.bad(format!("`{at}.{key}`: {e}")))?;
        Ok(text.to_string())
    };
    Ok((side("left")?, side("right")?))
}

fn row_actions(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.rowActions", v)?;
    let font = s.font()?;
    let master = super::shared::master(&p, font)?;
    let direction = super::shared::direction(&p)?.name();
    let current = match p.get("current").filter(|c| !c.is_null()) {
        Some(c) => Some(row_of(&p, "current", c)?),
        None => None,
    };
    let selected: Vec<(String, String)> = match p.opt_array("pairs")? {
        None => Vec::new(),
        Some(list) if list.len() > MAX_ROWS => return Err(p.bad(format!("`pairs` holds {} rows; at most {MAX_ROWS} are allowed", list.len()))),
        Some(list) => list.iter().enumerate().map(|(i, row)| row_of(&p, &format!("pairs[{i}]"), row)).collect::<Result<_>>()?,
    };
    let left_group = current.as_ref().and_then(|(l, _)| l.strip_prefix('@'));
    let right_group = current.as_ref().and_then(|(_, r)| r.strip_prefix('@'));
    let pair = current.as_ref().map(|(l, r)| json!({"left": l, "right": r}));
    let rows: Vec<Value> = selected.iter().map(|(l, r)| json!({"left": l, "right": r})).collect();
    let on_pair = |with_master: bool| -> Option<Value> {
        let (l, r) = current.as_ref()?;
        Some(if with_master {
            json!({"left": l, "right": r, "master": master, "direction": direction})
        } else {
            json!({"left": l, "right": r, "direction": direction})
        })
    };
    let rename = |side: &str, group: Option<&str>| -> Option<Value> {
        Some(json!({"side": side, "from": group?, "pair": pair.clone()?, "master": master, "direction": direction}))
    };
    let on_rows = |all: bool| -> Option<Value> {
        if rows.is_empty() {
            return None;
        }
        Some(if all {
            json!({"pairs": rows, "master": master, "direction": direction, "allMasters": true})
        } else {
            json!({"pairs": rows, "master": master, "direction": direction})
        })
    };
    let items: [(&str, &str, &str, Option<Value>); 7] = [
        ("showAll", "Show All Glyphs", "kerning.expandPair", on_pair(false)),
        ("renameLeft", "Rename Left Group…", "kerning.renameGroup", rename("left", left_group)),
        ("renameRight", "Rename Right Group…", "kerning.renameGroup", rename("right", right_group)),
        ("exception", "Make Exception", "kerning.makeGroupException", on_pair(true).filter(|_| left_group.is_some() || right_group.is_some())),
        ("copy", "Copy", "kerning.copyPairs", on_rows(false)),
        ("delete", "Delete", "kerning.deletePairs", on_rows(false)),
        ("deleteAll", "Delete from All Masters", "kerning.deletePairs", on_rows(true)),
    ];
    let items: Vec<Value> = items
        .into_iter()
        .map(|(id, label, command, params)| json!({"id": id, "label": label, "enabled": params.is_some(), "command": command, "params": params}))
        .collect();
    Ok(json!({"items": items}))
}
