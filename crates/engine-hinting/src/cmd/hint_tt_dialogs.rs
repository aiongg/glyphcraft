//! The logic of the hinting dialogs, headless (H11.small.2): the TT zones and stems editor's rows and what each of its
//! controls runs, the Review Hints stepping, the instance a hinting preview builds by default, and the TrueType
//! debugger's restart and breakpoint rules.
//!
//! Commands (all queries): `hint.tt.zonesList`, `hint.tt.zoneEdit`, `hint.ps.reviewState`, `font.defaultPreviewInstance`,
//! `hint.tt.debugPlan`.
//!
//! Ported from the window: `crates/ui/src/dialogs/tt/zones.rs` (`List::read`, `read_family`, `delta_table`,
//! `command`), `tt/deltas.rs` (`Cell::next`), `dialogs/review_hints.rs` with `canvas/hinting/commands.rs`
//! (`hints_of`, `neighbour`), `tt/preview_address.rs` (`sample_text`, `default_instance`) and `tt/debugger.rs`
//! (`command`). The queries change nothing: `hint.tt.zoneEdit` and `hint.tt.debugPlan` return the command to run.

use glyphcraft_hinting::settings::{family_tt_zones, main_master};
use glyphcraft_hinting::{DeltaDir, Deltas, HintSettings, PsHint, TtStem, TtZone, ps_hints};
use glyphcraft_model::{Font, Layer};
use serde_json::{Map, Value, json};

use super::tt_debug::{MAX_BREAKPOINTS, MAX_PPEM, MIN_PPEM};
use super::*;
use crate::params::{Params, TargetKind};

/// The first and last pixel size the Delta table offers.
pub const FIRST_DELTA_PPM: u16 = 8;
pub const LAST_DELTA_PPM: u16 = 80;
/// Most columns a Delta table shows: the model's limit on delta columns.
pub const MAX_DELTA_COLUMNS: usize = 64;
/// The plus button's new zone and new stem, in units per 1000 units per em.
const NEW_ZONE_SIZE: f64 = 16.0;
const NEW_STEM_SIZE: f64 = 80.0;
/// The debugger's pixel size until one is chosen.
pub const DEFAULT_DEBUG_PPEM: u16 = 12;
const INTENTS: [&str; 3] = ["grayscale", "cleartype", "directwrite"];
/// Most characters of a preview's sample text.
const MAX_SAMPLE_CHARS: usize = 2_000;
/// Longest filter or name text a control takes, in bytes.
const MAX_CONTROL_TEXT: usize = 65_536;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "hint.tt.zonesList",
            "List TT Zone Rows",
            [],
            None,
            "{kind?: \"zones\" | \"stems\" (default \"zones\"), master?: id or name (default: the main master) | family: true (the font's family TT zones), deltaTable?: row index} the rows the TT zones or TT stems editor shows → {kind, master: id | null, masterName: text | null, family: null | {masterZones: count (the main master's zones), threshold: bool (the main master has a family zones threshold), matches: bool (the counts agree, without which an export leaves the family zones out)}, main: bool (the main master, the only one with deltas and filters), entries: [{name, position (zones), size, align: name | null (zones), orientation: \"x\" | \"y\" (stems), hasDeltas: bool, filter: text | null}], columns: [{key, label}] (the Delta table's columns: the masters), scale: units per em / 1000, deltaTable: null | {columns: [{key, label}] (the masters, then any column the entry stores that names no master), cells: [{column: index, ppm, value: \"up\" | \"down\"}], firstPpm: 8, lastPpm: 80}}",
            has_doc,
            zones_list
        ),
        cmd!(
            query "hint.tt.zoneEdit",
            "Plan TT Zone Edit",
            [],
            None,
            "{kind?: \"zones\" | \"stems\", master? | family?: as hint.tt.zonesList, control: \"name\" | \"position\" | \"size\" | \"align\" | \"orientation\" | \"add\" | \"remove\" | \"getPs\" | \"delta\" | \"filter\", entry?: row index (every control but add and getPs), value?: the new name, number, alignment (null for none) or filter (null or \"\" clears it); for delta \"up\" | \"down\" | \"none\" (default: the cell's next value: none, up, down, none), column?: Delta table column index (delta), ppm?: pixel size 8 to 80 (delta)} the command a control of the TT zones or stems editor runs, with its parameters: a new zone is 16 units per 1000 per em high at 0, a new stem an X stem 80 per 1000 wide; deltas and filters apply on the main master only, and a name, alignment or filter that stays the same changes nothing → {command: id | null, params: object | null}",
            has_doc,
            zone_edit
        ),
        cmd!(
            query "hint.ps.reviewState",
            "Describe Hint Review",
            [],
            None,
            "{glyph: name, layer?: id (default: the main master's layer), direction?: \"horizontal\" | \"vertical\" (default: the direction of `hint`, else horizontal), hint?: index in the layer's hint list} what the Review Hints dialog shows: the PostScript hints of one direction and the reviewed one (`hint`, else the first) → {glyph, layer, direction, hints: [{index, origin, size: number | null (null for a ghost)}], current: index | null, at: place among the direction's hints from 1 (0 for none), count, total: hints in the layer, origin, size, previous: index | null, next: index | null (no wrapping: none past the first and the last)}",
            has_doc,
            review_state
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            query "font.defaultPreviewInstance",
            "Describe Default Preview Instance",
            [],
            None,
            "{glyphs?: [names] (the edit view's glyphs, for the sample text), text?: string (a sample text of its own)} the instance a hinting preview, a proof or an export builds when none is chosen: the first exported static instance, else the first static instance, else none (the first master); its label as the export names it (`#n` for an unnamed one). With `text` or `glyphs`, the sample text: `text` with control characters as spaces, else each glyph's first character, glyphs without one left out → {instance: label | null, index: number | null, sample: null | {text, leftOut: count}}",
            has_doc,
            default_preview_instance
        ),
        cmd!(
            query "hint.tt.debugPlan",
            "Plan TrueType Debugger Step",
            [],
            None,
            "{state?: {glyph?: name, ppem?: 1 to 400, intent?: \"grayscale\" | \"cleartype\" | \"directwrite\", breakpoints?: [offset], step?: number (the last result's step), running?: bool (a result is held)}, glyph?, ppem?, intent?, toggleBreakpoint?: offset, action?: \"start\" | \"into\" | \"over\" | \"out\" | \"continue\" | \"stop\", current?: name (the glyph to debug when the state names none)} the TrueType debugger's rules: a new glyph, size or intent starts again at the first instruction; a breakpoint toggles, the list stays sorted and holds at most 10,000; stop drops the result → {state: {glyph, ppem, intent, breakpoints}, clear: bool (drop the held result), run: null | the hint.tt.debugStep parameters}",
            always,
            debug_plan
        ),
    ]
}

// ── TT zones and stems ──────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Zones,
    Stems,
}

impl Kind {
    fn entry_key(self) -> &'static str {
        match self {
            Kind::Zones => "zone",
            Kind::Stems => "stem",
        }
    }
    fn add(self) -> &'static str {
        match self {
            Kind::Zones => "hint.tt.addZone",
            Kind::Stems => "hint.tt.addStemDefinition",
        }
    }
    fn remove(self) -> &'static str {
        match self {
            Kind::Zones => "hint.tt.removeZone",
            Kind::Stems => "hint.tt.removeStemDefinition",
        }
    }
    fn set(self) -> &'static str {
        match self {
            Kind::Zones => "hint.tt.setZone",
            Kind::Stems => "hint.tt.setStemDefinition",
        }
    }
    fn get_ps(self) -> &'static str {
        match self {
            Kind::Zones => "hint.tt.getPsZones",
            Kind::Stems => "hint.tt.getPsStems",
        }
    }
}

/// One TT zone or TT stem as the editor shows it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Entry {
    name: String,
    position: f64,
    size: f64,
    align: Option<String>,
    /// Stems: measured vertically, a Y stem.
    horizontal: bool,
    deltas: Deltas,
    filter: Option<String>,
}

impl Entry {
    fn zone(z: &TtZone) -> Self {
        Self {
            name: z.name.clone(),
            position: z.position,
            size: z.size,
            align: z.align.clone(),
            deltas: z.deltas.clone(),
            filter: z.filter.clone(),
            ..Self::default()
        }
    }
    fn stem(s: &TtStem) -> Self {
        Self { name: s.name.clone(), size: s.size, horizontal: s.horizontal, deltas: s.deltas.clone(), filter: s.filter.clone(), ..Self::default() }
    }
}

/// The family zones beside the main master's.
struct FamilyCheck {
    master_zones: usize,
    threshold: bool,
}

/// A Delta table: its columns as (key, label), and its filled cells as (column, ppm, direction).
type DeltaTable = (Vec<(String, String)>, Vec<(usize, u16, DeltaDir)>);

/// The list an editor shows.
struct List {
    kind: Kind,
    /// Empty for the family zones.
    master: String,
    master_name: String,
    family: Option<FamilyCheck>,
    main: bool,
    entries: Vec<Entry>,
    /// The masters, as (key, label).
    masters: Vec<(String, String)>,
    scale: f64,
}

impl List {
    fn read(font: &Font, kind: Kind, master: &str) -> std::result::Result<List, String> {
        let m = font.master(master).map_err(|e| e.to_string())?;
        let settings = HintSettings::for_master(font, &m.id).map_err(|e| e.to_string())?;
        let entries = match kind {
            Kind::Zones => settings.tt_zones.iter().map(Entry::zone).collect(),
            Kind::Stems => settings.tt_stems.iter().map(Entry::stem).collect(),
        };
        Ok(List {
            kind,
            master: m.id.clone(),
            master_name: m.name.clone(),
            family: None,
            main: main_master(font) == m.id,
            entries,
            masters: font.masters.iter().take(MAX_DELTA_COLUMNS).map(|m| (m.id.clone(), m.name.clone())).collect(),
            scale: f64::from(font.units_per_em) / 1000.0,
        })
    }

    fn read_family(font: &Font) -> std::result::Result<List, String> {
        let main = HintSettings::for_master(font, &main_master(font)).map_err(|e| e.to_string())?;
        let zones = family_tt_zones(font).map_err(|e| e.to_string())?;
        Ok(List {
            kind: Kind::Zones,
            master: String::new(),
            master_name: String::new(),
            family: Some(FamilyCheck { master_zones: main.tt_zones.len(), threshold: main.tt_family_zones_threshold.is_some() }),
            main: false,
            entries: zones.iter().map(Entry::zone).collect(),
            masters: Vec::new(),
            scale: f64::from(font.units_per_em) / 1000.0,
        })
    }

    /// The Delta table of the entry at `at`: its columns and the cells that are not empty, by (column, ppm).
    fn delta_table(&self, at: usize) -> Option<DeltaTable> {
        let entry = self.entries.get(at)?;
        let mut columns = self.masters.clone();
        for key in entry.deltas.keys() {
            if columns.len() < MAX_DELTA_COLUMNS && !columns.iter().any(|(k, _)| k == key) {
                columns.push((key.clone(), key.clone()));
            }
        }
        let mut cells = Vec::new();
        for (index, (key, _)) in columns.iter().enumerate() {
            let Some(sizes) = entry.deltas.get(key) else { continue };
            for (ppm, dir) in sizes.range(FIRST_DELTA_PPM..=LAST_DELTA_PPM) {
                cells.push((index, *ppm, *dir));
            }
        }
        Some((columns, cells))
    }
}

fn kind_of(p: &Params) -> Result<Kind> {
    match p.opt_str("kind")? {
        None | Some("zones") => Ok(Kind::Zones),
        Some("stems") => Ok(Kind::Stems),
        Some(other) => Err(p.bad(format!("`kind` must be \"zones\" or \"stems\", got \"{other}\""))),
    }
}

fn read_list(p: &Params, font: &Font) -> Result<List> {
    let kind = kind_of(p)?;
    let family = p.bool_or("family", false)?;
    let list = if family {
        if kind == Kind::Stems {
            return Err(p.bad("the family list holds TT zones only: `family` takes `kind: \"zones\"`"));
        }
        if p.get("master").is_some() {
            return Err(p.bad("give `master` or `family`, not both"));
        }
        List::read_family(font)
    } else {
        let master = match p.opt_str("master")? {
            Some(m) => m.to_string(),
            None => main_master(font),
        };
        List::read(font, kind, &master)
    };
    list.map_err(|e| p.bad(e))
}

fn dir_name(d: DeltaDir) -> &'static str {
    match d {
        DeltaDir::Up => "up",
        DeltaDir::Down => "down",
    }
}

fn zones_list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.zonesList", v)?;
    let font = s.font()?;
    let list = read_list(&p, font)?;
    let table = match p.opt_int("deltaTable", 0, i64::from(u16::MAX))? {
        Some(at) => {
            let at = usize::try_from(at).map_err(|_| p.bad("`deltaTable` must be a row index"))?;
            let (columns, cells) = list.delta_table(at).ok_or_else(|| p.bad(format!("the list has no row {at}")))?;
            json!({
                "columns": columns.iter().map(|(key, label)| json!({"key": key, "label": label})).collect::<Vec<_>>(),
                "cells": cells.iter().map(|(column, ppm, dir)| json!({"column": column, "ppm": ppm, "value": dir_name(*dir)})).collect::<Vec<_>>(),
                "firstPpm": FIRST_DELTA_PPM,
                "lastPpm": LAST_DELTA_PPM,
            })
        }
        None => Value::Null,
    };
    let stems = list.kind == Kind::Stems;
    let entries: Vec<Value> = list
        .entries
        .iter()
        .map(|e| {
            let mut o = Map::new();
            o.insert("name".into(), json!(e.name));
            if stems {
                o.insert("orientation".into(), json!(if e.horizontal { "y" } else { "x" }));
            } else {
                o.insert("position".into(), json!(e.position));
                o.insert("align".into(), json!(e.align));
            }
            o.insert("size".into(), json!(e.size));
            o.insert("hasDeltas".into(), json!(e.deltas.values().any(|sizes| !sizes.is_empty())));
            o.insert("filter".into(), json!(e.filter));
            Value::Object(o)
        })
        .collect();
    let family = list
        .family
        .as_ref()
        .map(|f| json!({"masterZones": f.master_zones, "threshold": f.threshold, "matches": f.master_zones == list.entries.len()}));
    let is_family = list.family.is_some();
    Ok(json!({
        "kind": if stems { "stems" } else { "zones" },
        "master": if is_family { Value::Null } else { json!(list.master) },
        "masterName": if is_family { Value::Null } else { json!(list.master_name) },
        "family": family,
        "main": list.main,
        "entries": entries,
        "columns": list.masters.iter().map(|(key, label)| json!({"key": key, "label": label})).collect::<Vec<_>>(),
        "scale": list.scale,
        "deltaTable": table,
    }))
}

/// A text value of a control: at most [`MAX_CONTROL_TEXT`] bytes.
fn control_text<'a>(p: &Params<'a>, key: &str) -> Result<Option<&'a str>> {
    let text = p.opt_str(key)?;
    if text.is_some_and(|t| t.len() > MAX_CONTROL_TEXT) {
        return Err(p.bad(format!("`{key}` is longer than {MAX_CONTROL_TEXT} bytes")));
    }
    Ok(text)
}

fn zone_edit(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.zoneEdit", v)?;
    let font = s.font()?;
    let list = read_list(&p, font)?;
    let kind = list.kind;
    let control = p.str("control")?;
    let entry_index = match p.opt_int("entry", 0, i64::from(u16::MAX))? {
        Some(i) => Some(usize::try_from(i).map_err(|_| p.bad("`entry` must be a row index"))?),
        None => None,
    };
    let needs_entry = !matches!(control, "add" | "getPs");
    let entry = match (needs_entry, entry_index) {
        (false, _) => None,
        (true, Some(at)) => Some((at, list.entries.get(at).ok_or_else(|| p.bad(format!("the list has no row {at}")))?)),
        (true, None) => return Err(p.bad(format!("`entry` is required for the {control} control"))),
    };
    let mut out = Map::new();
    let (key, place) = if list.family.is_some() { ("family", json!(true)) } else { ("master", json!(list.master)) };
    out.insert(key.into(), place);
    let none = || Ok(json!({"command": null, "params": null}));
    let mut set = |key: &str, value: Value| -> &'static str {
        if let Some((_, e)) = entry {
            out.insert(kind.entry_key().into(), json!(e.name));
        }
        out.insert(key.into(), value);
        kind.set()
    };
    let id = match (control, entry) {
        ("name", Some((_, e))) => {
            let text = control_text(&p, "value")?.unwrap_or_default().trim();
            if text.is_empty() || text == e.name {
                return none();
            }
            set("name", json!(text))
        }
        ("position", Some(_)) if kind == Kind::Zones => set("position", json!(p.f64("value")?)),
        ("size", Some(_)) => set("size", json!(p.f64("value")?)),
        ("align", Some((_, e))) if kind == Kind::Zones => {
            let to = control_text(&p, "value")?.map(str::to_string);
            if e.align == to {
                return none();
            }
            set("align", json!(to))
        }
        ("orientation", Some((_, e))) if kind == Kind::Stems => set("orientation", json!(if e.horizontal { "x" } else { "y" })),
        ("delta", Some((at, _))) if list.main => {
            let column = p.opt_int("column", 0, i64::from(u16::MAX))?.ok_or_else(|| p.bad("`column` is required for the delta control"))?;
            let ppm = p
                .opt_int("ppm", i64::from(FIRST_DELTA_PPM), i64::from(LAST_DELTA_PPM))?
                .ok_or_else(|| p.bad("`ppm` is required for the delta control"))?;
            let column = usize::try_from(column).map_err(|_| p.bad("`column` must be a column index"))?;
            let ppm = u16::try_from(ppm).map_err(|_| p.bad("`ppm` must be a pixel size"))?;
            let (columns, cells) = list.delta_table(at).ok_or_else(|| p.bad(format!("the list has no row {at}")))?;
            let (column_key, _) = columns.get(column).ok_or_else(|| p.bad(format!("the Delta table has no column {column}")))?;
            let now = cells.iter().find(|(c, sz, _)| *c == column && *sz == ppm).map(|(_, _, d)| *d);
            let value = match control_text(&p, "value")? {
                Some(v @ ("up" | "down" | "none")) => v,
                Some(other) => return Err(p.bad(format!("`value` must be \"up\", \"down\" or \"none\", got \"{other}\""))),
                // A click gives the cell its next value: none, up, down, none again.
                None => match now {
                    None => "up",
                    Some(DeltaDir::Up) => "down",
                    Some(DeltaDir::Down) => "none",
                },
            };
            let mut sizes = Map::new();
            sizes.insert(ppm.to_string(), json!(value));
            let mut cells_param = Map::new();
            cells_param.insert(column_key.clone(), Value::Object(sizes));
            set("deltas", Value::Object(cells_param))
        }
        ("filter", Some((_, e))) if list.main => {
            let filter = control_text(&p, "value")?.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
            if e.filter == filter {
                return none();
            }
            set("filter", json!(filter))
        }
        ("remove", Some((_, e))) => {
            out.insert(kind.entry_key().into(), json!(e.name));
            kind.remove()
        }
        ("add", _) => {
            match kind {
                Kind::Zones => {
                    out.insert("position".into(), json!(0.0));
                    out.insert("size".into(), json!((NEW_ZONE_SIZE * list.scale).round()));
                }
                Kind::Stems => {
                    out.insert("orientation".into(), json!("x"));
                    out.insert("size".into(), json!((NEW_STEM_SIZE * list.scale).round()));
                }
            }
            kind.add()
        }
        ("getPs", _) => kind.get_ps(),
        ("name" | "position" | "size" | "align" | "orientation" | "delta" | "filter" | "remove", _) => return none(),
        (other, _) => return Err(p.bad(format!("`control` \"{other}\" is not a control of the editor"))),
    };
    Ok(json!({"command": id, "params": Value::Object(out)}))
}

// ── Review Hints ────────────────────────────────────────────────────────────────────────────────

fn hints_of(layer: &Layer, horizontal: bool) -> std::result::Result<Vec<(usize, PsHint)>, String> {
    Ok(ps_hints(layer).map_err(|e| e.to_string())?.into_iter().filter(|(_, h)| h.horizontal == horizontal).collect())
}

/// The hint after (`forward`) or before `from` among `list`, by list position; none past the ends.
fn neighbour(list: &[(usize, PsHint)], from: Option<usize>, forward: bool) -> Option<usize> {
    let from = from?;
    if forward { list.iter().map(|(i, _)| *i).find(|i| *i > from) } else { list.iter().rev().map(|(i, _)| *i).find(|i| *i < from) }
}

/// A hint's origin edge and its signed size (`None` for a ghost).
fn edges(layer: &Layer, h: &PsHint) -> (Option<f64>, Option<f64>) {
    let layer = &*layer.resolved();
    let origin = h.origin.position(layer, h.horizontal).ok();
    let size = match (&h.other, origin) {
        (Some(other), Some(o)) => other.position(layer, h.horizontal).ok().map(|v| v - o),
        _ => None,
    };
    (origin, size)
}

fn review_state(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.ps.reviewState", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?;
    let layer_id = match p.opt_str("layer")? {
        Some(l) => l.to_string(),
        None => main_master(font),
    };
    let g = font.glyph(glyph).ok_or_else(|| p.bad(format!("no glyph `{glyph}`")))?;
    let layer = g
        .layers
        .iter()
        .find(|l| l.id == layer_id)
        .or_else(|| g.layer(&layer_id))
        .ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{layer_id}`")))?;
    let all = ps_hints(layer).map_err(|e| p.bad(e.to_string()))?;
    let given = match p.opt_int("hint", 0, i64::from(u32::MAX))? {
        Some(i) => {
            let i = usize::try_from(i).map_err(|_| p.bad("`hint` must be a position in the hint list"))?;
            Some(all.iter().find(|(n, _)| *n == i).ok_or_else(|| p.bad(format!("the layer has no PostScript hint {i}")))?)
        }
        None => None,
    };
    let horizontal = match p.opt_str("direction")? {
        Some("horizontal") => true,
        Some("vertical") => false,
        Some(other) => return Err(p.bad(format!("`direction` must be \"horizontal\" or \"vertical\", got \"{other}\""))),
        None => given.is_none_or(|(_, h)| h.horizontal),
    };
    if let Some((i, h)) = given
        && h.horizontal != horizontal
    {
        return Err(p.bad(format!("hint {i} is not a {} hint", if horizontal { "horizontal" } else { "vertical" })));
    }
    let list = hints_of(layer, horizontal).map_err(|e| p.bad(e))?;
    let current = match given {
        Some((i, _)) => Some(*i),
        None => list.first().map(|(i, _)| *i),
    };
    let at = current.and_then(|c| list.iter().position(|(i, _)| *i == c));
    let (origin, size) = at.and_then(|a| list.get(a)).map_or((None, None), |(_, h)| edges(layer, h));
    Ok(json!({
        "glyph": glyph,
        "layer": layer.id,
        "direction": if horizontal { "horizontal" } else { "vertical" },
        "hints": list.iter().map(|(i, h)| {
            let (origin, size) = edges(layer, h);
            json!({"index": i, "origin": origin, "size": size})
        }).collect::<Vec<_>>(),
        "current": current,
        "at": at.map_or(0, |a| a.saturating_add(1)),
        "count": list.len(),
        "total": all.len(),
        "origin": origin,
        "size": size,
        "previous": neighbour(&list, current, false),
        "next": neighbour(&list, current, true),
    }))
}

// ── the default preview instance ────────────────────────────────────────────────────────────────

/// The first exported static instance, else the first static instance, as (index, label); `None` when the font has
/// none, so an export builds its first master. Labels as the export names them.
pub fn default_instance(font: &Font) -> Option<(usize, String)> {
    let statics: Vec<(usize, &glyphcraft_model::Instance)> = font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).collect();
    let (i, inst) = statics.iter().find(|(_, inst)| inst.exports).or_else(|| statics.first())?;
    Some((*i, if inst.name.is_empty() { format!("#{i}") } else { inst.name.clone() }))
}

fn default_preview_instance(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.defaultPreviewInstance", v)?;
    let font = s.font()?;
    let sample = if let Some(t) = p.opt_str("text")? {
        if t.chars().count() > MAX_SAMPLE_CHARS {
            return Err(p.bad(format!("`text` may hold at most {MAX_SAMPLE_CHARS} characters")));
        }
        let text: String = t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        Some((text, 0usize))
    } else if let Some(list) = p.opt_strings("glyphs")? {
        if list.len() > MAX_SAMPLE_CHARS {
            return Err(p.bad(format!("`glyphs` may hold at most {MAX_SAMPLE_CHARS} names")));
        }
        let mut text = String::new();
        let mut left_out = 0usize;
        for name in list {
            match font.glyph(name).and_then(|g| g.unicodes.first().copied()).and_then(char::from_u32).filter(|c| !c.is_control()) {
                Some(c) => text.push(c),
                None => left_out = left_out.saturating_add(1),
            }
        }
        Some((text, left_out))
    } else {
        None
    };
    let instance = default_instance(font);
    Ok(json!({
        "instance": instance.as_ref().map(|(_, label)| label),
        "index": instance.as_ref().map(|(i, _)| i),
        "sample": sample.map(|(text, left_out)| json!({"text": text, "leftOut": left_out})),
    }))
}

// ── the TrueType debugger ───────────────────────────────────────────────────────────────────────

fn ppem_of(p: &Params, v: &Value, key: &str) -> Result<u16> {
    let n = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| p.bad(format!("`{key}` must be a whole pixel size from {MIN_PPEM} to {MAX_PPEM}")))?;
    if n.fract() != 0.0 || n < f64::from(MIN_PPEM) || n > f64::from(MAX_PPEM) {
        return Err(p.bad(format!("`{key}` must be a whole pixel size from {MIN_PPEM} to {MAX_PPEM}, got {n}")));
    }
    Ok(n as u16)
}

fn intent_of<'a>(p: &Params, v: &'a Value, key: &str) -> Result<&'a str> {
    match v.as_str() {
        Some(i) if INTENTS.contains(&i) => Ok(i),
        _ => Err(p.bad(format!("`{key}` must be \"grayscale\", \"cleartype\" or \"directwrite\""))),
    }
}

fn debug_plan(_s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.debugPlan", v)?;
    let empty = Map::new();
    let state = p.opt_object("state")?.unwrap_or(&empty);
    let mut glyph = match state.get("glyph") {
        None | Some(Value::Null) => None,
        Some(Value::String(g)) => Some(g.clone()),
        Some(_) => return Err(p.bad("`state.glyph` must be a glyph name")),
    };
    let mut ppem = match state.get("ppem") {
        None | Some(Value::Null) => DEFAULT_DEBUG_PPEM,
        Some(v) => ppem_of(&p, v, "state.ppem")?,
    };
    let mut intent = match state.get("intent") {
        None | Some(Value::Null) => "grayscale".to_string(),
        Some(v) => intent_of(&p, v, "state.intent")?.to_string(),
    };
    let mut breakpoints: Vec<u64> = match state.get("breakpoints") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) if list.len() <= MAX_BREAKPOINTS => {
            list.iter().map(|b| b.as_u64().ok_or_else(|| p.bad("`state.breakpoints` holds byte offsets"))).collect::<Result<_>>()?
        }
        Some(_) => return Err(p.bad(format!("`state.breakpoints` is a list of at most {MAX_BREAKPOINTS} byte offsets"))),
    };
    breakpoints.sort_unstable();
    breakpoints.dedup();
    let step = state.get("step").and_then(Value::as_u64).unwrap_or(0);
    let running = state.get("running").and_then(Value::as_bool).unwrap_or(false);

    let mut restart = !running;
    if let Some(g) = p.opt_str("glyph")? {
        restart |= glyph.as_deref() != Some(g);
        glyph = Some(g.to_string());
    } else if glyph.is_none() {
        glyph = p.opt_str("current")?.map(str::to_string);
    }
    if let Some(v) = p.get("ppem") {
        let n = ppem_of(&p, v, "ppem")?;
        restart |= n != ppem;
        ppem = n;
    }
    if let Some(v) = p.get("intent") {
        let i = intent_of(&p, v, "intent")?;
        restart |= i != intent;
        intent = i.to_string();
    }
    if let Some(v) = p.get("toggleBreakpoint") {
        let pc = v.as_u64().ok_or_else(|| p.bad("`toggleBreakpoint` must be a byte offset"))?;
        if let Some(at) = breakpoints.iter().position(|b| *b == pc) {
            breakpoints.remove(at);
        } else if breakpoints.len() < MAX_BREAKPOINTS {
            breakpoints.push(pc);
            breakpoints.sort_unstable();
        }
    }
    let state_out = json!({"glyph": glyph, "ppem": ppem, "intent": intent, "breakpoints": breakpoints});
    let action = match p.opt_str("action")? {
        Some("stop") => return Ok(json!({"state": state_out, "clear": true, "run": null})),
        Some(a @ ("start" | "into" | "over" | "out" | "continue")) => Some(a),
        Some(other) => return Err(p.bad(format!("`action` must be start, into, over, out, continue or stop, got \"{other}\""))),
        None if restart => Some("start"),
        None => None,
    };
    let (Some(action), Some(glyph)) = (action, glyph) else { return Ok(json!({"state": state_out, "clear": false, "run": null})) };
    let action = if restart { "start" } else { action };
    let step = if action == "start" { 0 } else { step };
    let run = json!({"glyph": glyph, "ppem": ppem, "intent": intent, "action": action, "step": step, "breakpoints": breakpoints});
    Ok(json!({"state": state_out, "clear": false, "run": run}))
}
