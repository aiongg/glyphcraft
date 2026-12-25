//! `hint.describeSelection`: what the Info box shows for the selected hints or instructions, as a query.
//!
//! Rows: `infoBox.psHint`, `infoBox.ttInstructor`, `dialog.ttDeltas`.
//!
//! - `kind: "ps"`: the first of the selected PostScript hints in list order (type, origin, size, warnings) and
//!   how many are selected.
//! - `kind: "tt"`: for the selected TrueType instructions, their positions by the command that takes them (Snap,
//!   Stem, rounding, Delta), the zone, stem and rounding they share (null where they differ), the zone and stem
//!   names the pop-ups offer, the Set Stem Reference choices and, for Delta instructions, the Delta table: a column
//!   per static instance (per master when there is none), a row per pixel size, the cells that are not empty.

use std::collections::BTreeSet;

use glyphcraft_hinting::choices::{Choice, ROUNDINGS, main_settings, shared, stem_choice, stem_choices, stem_names_for, zone_choice, zone_names_for};
use glyphcraft_hinting::tt::delta_column_key;
use glyphcraft_hinting::{DeltaDir, Direction, MAX_DELTA_COLUMNS, MAX_INSTRUCTOR_PPM, MAX_LAYER_HINTS, MIN_INSTRUCTOR_PPM, TtInstruction, TtKind};
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind};

/// The first and last pixel size of the Delta table (guess on `dialog.ttDeltas`: the range of the hinting waterfall).
pub const FIRST_PPEM: u16 = 8;
pub const LAST_PPEM: u16 = 80;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "hint.describeSelection",
            "Describe Selected Hints",
            [],
            None,
            "{glyph: name, layer?: id (default: the main master's layer), kind: \"ps\" | \"tt\", indices?: [number] (positions in the layer's PostScript hint list from `hint.ps.listHints`, or in its instruction list from `hint.tt.listInstructions`; required for ps), direction?: \"vertical\" | \"horizontal\" (tt: the Instructor's direction, default vertical), ppem?: number (tt: the Instructor's pixel size 4 to 400, echoed), intent?: 'grayscale'|'cleartype'|'directwrite' (tt, echoed)} the Info box values of a selection. ps → {glyph, layer, kind, index, hintKind: \"horizontal\" | \"vertical\" | \"ghostTop\" | \"ghostBottom\", origin, size (null for a ghost), count, warnings} for the first selected hint. tt → {glyph, layer, kind, vertical, ppem?, intent?, snaps, stems, rounded, deltas (positions by kind), zone, stem ({kind: \"auto\" | \"none\" | \"named\", name?} the selection shares, else null), rounding (the shared mode as `hint.tt.setRounding` names it, else null), zones, stemNames, stemChoices: [{kind, name?, param, checked}] (Set Stem Reference's choices, empty unless every selected instruction is a Stem), deltaTable?: {columns: [{key, label, source: \"instance\" | \"master\" | \"stored\"}], rows: [ppem], cells: [{column, ppem, value: \"up\" | \"down\" | \"mixed\"}]} (with Delta instructions selected; `key` is what `hint.tt.setDeltas` takes in `cells`)}",
            has_doc,
            describe
        )
        .targets(&[TargetKind::Layer]),
    ]
}

fn describe(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.describeSelection", v)?;
    match p.str("kind")? {
        "ps" => {
            for key in ["direction", "ppem", "intent"] {
                if p.get(key).is_some() {
                    return Err(p.bad(format!("`{key}` applies to kind \"tt\" only")));
                }
            }
            ps_box(s, &p)
        }
        "tt" => tt_box(s, &p),
        other => Err(p.bad(format!("`kind` must be \"ps\" or \"tt\", got \"{other}\""))),
    }
}

/// The selected positions, without repeats, in list order; each must be below `len`.
fn selected(p: &Params, len: usize, what: &str) -> Result<BTreeSet<usize>> {
    let Some(values) = p.opt_array("indices")? else { return Ok(BTreeSet::new()) };
    if values.len() > MAX_LAYER_HINTS {
        return Err(p.bad(format!("`indices` lists more than {MAX_LAYER_HINTS} entries")));
    }
    let mut out = BTreeSet::new();
    for v in values {
        let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad(format!("`indices` must hold whole numbers, found {v}")))?;
        if i >= len {
            return Err(p.bad(format!("`indices`: {i} does not resolve: the layer has {len} {what}")));
        }
        out.insert(i);
    }
    Ok(out)
}

fn ps_box(s: &mut Session, p: &Params) -> Result<Value> {
    let mut args = Map::new();
    args.insert("glyph".into(), json!(p.str("glyph")?));
    if let Some(l) = p.opt_str("layer")? {
        args.insert("layer".into(), json!(l));
    }
    let listed = super::hint_ps::list(s, &Value::Object(args)).map_err(|e| match e {
        EngineError::BadParams { message, .. } => EngineError::BadParams { command: "hint.describeSelection".into(), message },
        other => other,
    })?;
    let hints = listed.get("hints").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let chosen = selected(p, hints.len(), "PostScript hints")?;
    let Some(first) = chosen.first().and_then(|&i| hints.get(i)) else {
        return Err(p.bad("`indices` lists no hint"));
    };
    let direction = first.get("direction").and_then(Value::as_str);
    let hint_kind = match (first.get("kind").and_then(Value::as_str), direction) {
        (Some("ghostTop"), _) => "ghostTop",
        (Some("ghostBottom"), _) => "ghostBottom",
        (_, Some("horizontal")) => "horizontal",
        _ => "vertical",
    };
    let ghost = hint_kind.starts_with("ghost");
    Ok(json!({
        "glyph": listed.get("glyph"),
        "layer": listed.get("layer"),
        "kind": "ps",
        "index": chosen.first(),
        "hintKind": hint_kind,
        "origin": first.get("origin").and_then(Value::as_f64).filter(|n| n.is_finite()),
        "size": if ghost { None } else { first.get("size").and_then(Value::as_f64).filter(|n| n.is_finite()) },
        "count": chosen.len(),
        "warnings": first.get("warnings").cloned().unwrap_or_else(|| json!([])),
    }))
}

fn choice_json(c: &Option<Choice>) -> Value {
    match c {
        None => Value::Null,
        Some(Choice::Auto) => json!({"kind": "auto"}),
        Some(Choice::None) => json!({"kind": "none"}),
        Some(Choice::Named(name)) => json!({"kind": "named", "name": name}),
    }
}

fn tt_box(s: &mut Session, p: &Params) -> Result<Value> {
    let ppem = p.opt_int("ppem", i64::from(MIN_INSTRUCTOR_PPM), i64::from(MAX_INSTRUCTOR_PPM))?;
    let intent = match p.get("intent") {
        Some(_) => Some(super::hint_preview::intent_name(super::hint_preview::intent(p)?)),
        None => None,
    };
    let vertical = super::hint_tt::direction(p, s.tool_state().instructor.direction)? == Direction::Vertical;
    let font = s.font()?;
    let r = super::hint_tt::read(p, font)?;
    let res = r.target.resolve(font)?;
    let (glyph, layer_id) = (res.glyph.name.clone(), res.layer.id.clone());
    let chosen = selected(p, r.list.len(), "instructions")?;
    let picked: Vec<(usize, &TtInstruction)> = chosen.iter().filter_map(|&i| r.list.get(i).map(|t| (i, t))).collect();
    let of = |pick: fn(&TtKind) -> bool| picked.iter().filter(|(_, t)| pick(&t.kind)).map(|(i, _)| *i).collect::<Vec<_>>();
    let snaps = of(|k| matches!(k, TtKind::Snap { .. }));
    let stems = of(|k| matches!(k, TtKind::Stem { .. }));
    let deltas = of(|k| matches!(k, TtKind::Delta { .. }));
    let rounded = of(|k| !matches!(k, TtKind::Delta { .. }));
    let settings = main_settings(font);
    let zone = shared(picked.iter().filter_map(|(_, t)| match &t.kind {
        TtKind::Snap { zone } => Some(zone_choice(settings.as_ref(), zone)),
        _ => None,
    }));
    let stem = shared(picked.iter().filter_map(|(_, t)| match &t.kind {
        TtKind::Stem { stem, .. } => Some(stem_choice(settings.as_ref(), stem)),
        _ => None,
    }));
    let rounding = shared(picked.iter().filter(|(_, t)| !matches!(t.kind, TtKind::Delta { .. })).map(|(_, t)| t.rounding))
        .and_then(|r| ROUNDINGS.iter().find(|(m, _)| *m == r).map(|(_, name)| *name));
    let direction_of = |pick: fn(&TtKind) -> bool| shared(picked.iter().filter(|(_, t)| pick(&t.kind)).map(|(_, t)| t.direction));
    let zones = match (&settings, direction_of(|k| matches!(k, TtKind::Snap { .. }))) {
        (Some(st), Some(Direction::Vertical)) => zone_names_for(font, st, &glyph),
        _ => Vec::new(),
    };
    let stem_names = match (&settings, direction_of(|k| matches!(k, TtKind::Stem { .. }))) {
        (Some(st), Some(d)) => stem_names_for(font, st, &glyph, d),
        _ => Vec::new(),
    };
    let stem_menu: Vec<Value> = stem_choices(font, &glyph, res.layer, &chosen)
        .into_iter()
        .map(|(c, checked)| {
            let mut m = choice_json(&Some(c.clone()));
            if let Some(o) = m.as_object_mut() {
                o.insert("param".into(), json!(c.param()));
                o.insert("checked".into(), json!(checked));
            }
            m
        })
        .collect();
    let mut out = json!({
        "glyph": glyph,
        "layer": layer_id,
        "kind": "tt",
        "vertical": vertical,
        "snaps": snaps,
        "stems": stems,
        "rounded": rounded,
        "deltas": deltas,
        "zone": choice_json(&zone),
        "stem": choice_json(&stem),
        "rounding": rounding,
        "zones": zones,
        "stemNames": stem_names,
        "stemChoices": stem_menu,
    });
    if let Some(o) = out.as_object_mut() {
        if let Some(n) = ppem {
            o.insert("ppem".into(), json!(n));
        }
        if let Some(name) = intent {
            o.insert("intent".into(), json!(name));
        }
        if !deltas.is_empty() {
            o.insert("deltaTable".into(), delta_table(font, &picked));
        }
    }
    Ok(out)
}

/// The Delta table of the selected Delta instructions: a column per static instance (per master without one,
/// instances or masters at one location sharing a column), then any column a selected Delta stores that matches
/// neither; a cell is `mixed` where the selected instructions differ.
fn delta_table(font: &Font, picked: &[(usize, &TtInstruction)]) -> Value {
    struct Column {
        key: String,
        label: String,
        source: &'static str,
    }
    fn add(key: String, name: &str, source: &'static str, columns: &mut Vec<Column>) {
        if let Some(c) = columns.iter_mut().find(|c| c.key == key) {
            c.label = format!("{}, {name}", c.label);
        } else if columns.len() < MAX_DELTA_COLUMNS {
            columns.push(Column { key, label: name.to_string(), source });
        }
    }
    let mut columns: Vec<Column> = Vec::new();
    let statics: Vec<_> = font.instances.iter().filter(|i| i.kind.as_deref() != Some("variable")).collect();
    if statics.is_empty() {
        for m in font.masters.iter() {
            add(delta_column_key(&m.location.in_order(&font.axes)), &m.name, "master", &mut columns);
        }
    } else {
        for i in statics {
            add(delta_column_key(&i.location.in_order(&font.axes)), &i.name, "instance", &mut columns);
        }
    }
    let cells_of: Vec<_> = picked
        .iter()
        .filter_map(|(_, t)| match &t.kind {
            TtKind::Delta { cells } => Some(cells),
            _ => None,
        })
        .collect();
    for cells in &cells_of {
        for key in cells.keys() {
            if !columns.iter().any(|c| &c.key == key) && columns.len() < MAX_DELTA_COLUMNS {
                columns.push(Column { key: key.clone(), label: key.clone(), source: "stored" });
            }
        }
    }
    let mut cells = Vec::new();
    for (index, column) in columns.iter().enumerate() {
        for ppem in FIRST_PPEM..=LAST_PPEM {
            let values = cells_of.iter().map(|c| c.get(&column.key).and_then(|sizes| sizes.get(&ppem)).copied());
            let value = match shared(values) {
                Some(None) => continue,
                Some(Some(DeltaDir::Up)) => "up",
                Some(Some(DeltaDir::Down)) => "down",
                None => "mixed",
            };
            cells.push(json!({"column": index, "ppem": ppem, "value": value}));
        }
    }
    json!({
        "columns": columns.iter().map(|c| json!({"key": c.key, "label": c.label, "source": c.source})).collect::<Vec<_>>(),
        "rows": (FIRST_PPEM..=LAST_PPEM).collect::<Vec<u16>>(),
        "cells": cells,
    })
}
