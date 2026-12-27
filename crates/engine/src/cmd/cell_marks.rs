//! `glyphs.cellMarks`: what a Font View cell shows of its glyph besides the drawing, as data (H3.q.3): the colour
//! labels, the badges, the Unicode mark of the name line, the start of the note, and the incompatibility corner with
//! its reason.
//!
//! Rows: `glyphs.cellMarks`, `fontView.cell.*`, `compatibility.editViewRedBar`.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_fontinfo::target;
use glyphcraft_model::{ColorLabel, Glyph, glyph_order, glyph_props, keeps_alternates};
use serde_json::{Value, json};

use super::*;
use crate::interp_cache::{KnownCompat, SessionInterpExt as _};
use crate::params::Params;
use crate::spacing_state::SessionSpacingExt as _;

/// Most characters of a glyph note the answer holds (a tooltip's start).
pub const MAX_NOTE_CHARS: usize = 400;
/// Most cells one answer holds.
pub const MAX_CELLS: usize = 4_096;
/// How much incompatibility checking one call does by default, in compared nodes: about two milliseconds.
pub const WORK_PER_PASS: usize = 20_000;
/// Most work one call may be given.
pub const MAX_WORK: usize = 10_000_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "glyphs.cellMarks",
        "Describe Font View Cell Marks",
        [],
        None,
        "{glyphs?: [names], range?: [first, count], master?: id|name|index, work?: n} the marks of the glyphs' cells in `master` (default: the first master). `glyphs` lists names; `range` takes `count` glyphs (at most 4,096) from position `first` in glyph order; with neither, the first 4,096 glyphs. `work` caps the incompatibility checking one call does, in compared nodes (default 20,000, at most 10,000,000): glyphs not checked when it is spent are named in `pending` and show `compat: \"pending\"`; asking again checks more, and an edit to a glyph only makes that glyph pending again. → {master, indicators: bool (false while the font has no designspace or turns the check off), total: glyphs in the font, complete: bool (false when the range was cut at 4,096), pending: [names], cells: [{glyph, color: {index: n}|{rgba: [r, g, b, a]}|null, layerColor: same for the master's layer, review: \"toReview\"|\"reviewed\"|null, badges: [\"outOfSyncMetrics\"|\"customInfo\"|\"annotation\"|\"notExported\"|\"incompatible\"|\"missingInMaster\"|\"unsaved\"], compat: \"fine\"|\"differs\"|\"pending\", reason: text|null, unicode: {kind: \"none\"|\"marker\"|\"char\"|\"value\", text?}, note: first 400 characters}]}. `unsaved` is a glyph changed, added or renamed since the font was last saved (for a font never saved: since it was made or read); `annotation` is an annotation on the master's layer; `outOfSyncMetrics` a metrics key of any layer that no longer matches; `customInfo` stored properties that differ from the glyph database's; `missingInMaster` no layer for the master; `unicode` follows `appearance.displayUnicodeValue`: the code point in hex, else the character for CJK, else a marker",
        has_doc,
        cell_marks
    )]
}

fn cell_marks(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyphs.cellMarks", v)?;
    let font = s.font()?.clone();
    let saved = Arc::clone(&s.doc()?.saved);
    let master = match p.get("master") {
        None => font.masters.first().map(|m| m.id.clone()).unwrap_or_default(),
        Some(raw) => {
            let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
            let i = target::master(&font, &r).map_err(|e| p.bad(e.to_string()))?;
            font.masters.get(i).map(|m| m.id.clone()).unwrap_or_default()
        }
    };
    let work = p.opt_int("work", 1, MAX_WORK as i64)?.map_or(WORK_PER_PASS, |n| n as usize);
    let total = font.glyphs.len();
    let (names, complete): (Vec<String>, bool) = match (p.opt_glyphs("glyphs", &font)?, p.get("range")) {
        (Some(_), Some(_)) => return Err(p.bad("give `glyphs` or `range`, not both")),
        (Some(names), None) => {
            let complete = names.len() <= MAX_CELLS;
            (names.into_iter().take(MAX_CELLS).collect(), complete)
        }
        (None, range) => {
            let (first, count) = match range {
                None => (0, usize::MAX),
                Some(Value::Array(a)) => match a.as_slice() {
                    [Value::Number(f), Value::Number(c)] => match (f.as_u64(), c.as_u64()) {
                        (Some(f), Some(c)) => (usize::try_from(f).unwrap_or(usize::MAX), usize::try_from(c).unwrap_or(usize::MAX)),
                        _ => return Err(p.bad("`range` is [first, count], two non-negative integers")),
                    },
                    _ => return Err(p.bad("`range` is [first, count], two non-negative integers")),
                },
                Some(_) => return Err(p.bad("`range` is [first, count], two non-negative integers")),
            };
            let order = glyph_order(&font);
            let arcs = font.glyphs.as_arcs();
            let all: Vec<String> = order.iter().skip(first).filter_map(|&i| arcs.get(i)).map(|g| g.name.clone()).collect();
            let complete = count <= MAX_CELLS || all.len() <= MAX_CELLS;
            (all.into_iter().take(count.min(MAX_CELLS)).collect(), complete)
        }
    };

    let display_value = s.settings().get_bool("appearance.displayUnicodeValue").unwrap_or(false);
    let stale = |f: &glyphcraft_spacing::Finding| matches!(f.problem, glyphcraft_spacing::Problem::OutOfSync { .. });
    let out_of_sync: HashSet<&str> = match s.metrics_sync() {
        Ok(sync) => names.iter().map(String::as_str).filter(|name| sync.glyph(name).iter().any(stale)).collect(),
        Err(_) => HashSet::new(),
    };
    let keep_alternates = keeps_alternates(&font);
    let data = s.glyph_data().ok();
    let props = s.effective_props().ok().filter(|c| data.as_deref().is_some_and(|d| c.is_for(d, keep_alternates)));

    let indicators = s.compat_indicators();
    let states = if indicators {
        s.check_some_compat(&names, false, work);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        s.known_compat_states(&refs)
    } else {
        vec![KnownCompat::Compatible; names.len()]
    };

    let mut pending = Vec::new();
    let mut cells = Vec::with_capacity(names.len());
    for (name, state) in names.iter().zip(states) {
        let Some(glyph) = font.glyph(name) else { continue };
        let layer = glyph.layer(&master);
        // The session's cache, else the properties worked out from the glyph data, as Font View reads them.
        let custom = match props.as_ref().and_then(|c| c.get(glyph)) {
            Some(p) => p.has_custom_info,
            None => data.as_deref().is_some_and(|d| glyph_props(glyph, d, keep_alternates).has_custom_info),
        };
        let mut badges = Vec::new();
        if out_of_sync.contains(name.as_str()) {
            badges.push("outOfSyncMetrics");
        }
        if custom {
            badges.push("customInfo");
        }
        if layer.is_some_and(|l| !l.info.annotations.is_empty()) {
            badges.push("annotation");
        }
        if !glyph.export {
            badges.push("notExported");
        }
        let (compat, reason) = match state {
            KnownCompat::Compatible => ("fine", None),
            KnownCompat::Unchecked => {
                pending.push(name.clone());
                ("pending", None)
            }
            KnownCompat::Differs(reason) => {
                badges.push("incompatible");
                ("differs", Some(reason.to_string()))
            }
        };
        if layer.is_none() {
            badges.push("missingInMaster");
        }
        // A glyph no edit touched is the very one the saved font has.
        if saved.glyph(name).is_none_or(|was| !Arc::ptr_eq(was, glyph) && was != glyph) {
            badges.push("unsaved");
        }
        cells.push(json!({
            "glyph": name,
            "color": glyph.info.color.map(label_json),
            "layerColor": layer.and_then(|l| l.info.color).map(label_json),
            "review": glyph.info.review().map(glyphcraft_model::Review::as_str),
            "badges": badges,
            "compat": compat,
            "reason": reason,
            "unicode": unicode_mark(glyph, display_value),
            "note": glyph.info.note.trim().chars().take(MAX_NOTE_CHARS).collect::<String>(),
        }));
    }
    Ok(json!({
        "master": master,
        "indicators": indicators,
        "total": total,
        "complete": complete,
        "pending": pending,
        "cells": cells,
    }))
}

fn label_json(label: ColorLabel) -> Value {
    match label {
        ColorLabel::Index(i) => json!({"index": i}),
        ColorLabel::Rgba(c) => json!({"rgba": c.map(|v| if v.is_finite() { v } else { 0.0 })}),
    }
}

/// What stands for the glyph's first code point at the end of the name line.
fn unicode_mark(glyph: &Glyph, display_value: bool) -> Value {
    let Some(&cp) = glyph.unicodes.first() else { return json!({"kind": "none"}) };
    if display_value {
        return json!({"kind": "value", "text": format!("{cp:04X}")});
    }
    match char::from_u32(cp) {
        Some(c) if is_cjk(cp) => json!({"kind": "char", "text": c.to_string()}),
        _ => json!({"kind": "marker"}),
    }
}

/// The scripts whose cells show the character itself: Hangul Jamo, CJK radicals and ideographs, kana, Bopomofo, Hangul.
fn is_cjk(cp: u32) -> bool {
    matches!(cp,
        0x1100..=0x11FF | 0x2E80..=0x2FDF | 0x3040..=0x30FF | 0x3100..=0x318F | 0x31A0..=0x31BF | 0x31F0..=0x31FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}
