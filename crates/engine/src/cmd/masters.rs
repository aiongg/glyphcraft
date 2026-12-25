//! Master commands: `font.master.list`, `.get`, `.set`, `.add`, `.duplicate`, `.remove`, `.reorder` and `.setIcon`, addressed through `glyphcraft_fontinfo::target`.
//!
//! A master's data lives in three places: the [`Master`] itself, the layers tied to it in every
//! glyph (its master layer and the special layers whose `master` is its id), and its entries in
//! the kerning tables. Adding, duplicating and removing a master changes all three in one undo
//! step. A locked glyph refuses a change to its layers (`Session::edit`), so a font with a locked
//! glyph refuses adding, duplicating and removing masters until it is unlocked.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use glyphcraft_color::export;
use glyphcraft_fontinfo::{MAX_MASTERS, MAX_METRIC_DEFS, MAX_STEM_DEFS, target, value};
use glyphcraft_interp::places::Places;
use glyphcraft_interp::reach;
use glyphcraft_interp::sources::set_inactive;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{Font, Glyph, Layer, MAX_COORDINATE, MAX_NAME_LEN, Master, MetricDef, MetricValue, metric};
use serde_json::{Map, Value, json};

use super::merged_layers::named_glyphs;
use super::metric_defs::HintLists;
use super::*;
use crate::EngineError;
use crate::params::Params;
use crate::stated_placement::Copies;

/// The 25 built-in master icons: a lowercase n at five weights and five widths. The normal width
/// is spelled by the weight alone, the others `Weight_Width`, as source files store them.
pub const MASTER_ICONS: [&str; 25] = [
    "Light_Condensed",
    "Light_SemiCondensed",
    "Light",
    "Light_SemiExtended",
    "Light_Extended",
    "Regular_Condensed",
    "Regular_SemiCondensed",
    "Regular",
    "Regular_SemiExtended",
    "Regular_Extended",
    "Medium_Condensed",
    "Medium_SemiCondensed",
    "Medium",
    "Medium_SemiExtended",
    "Medium_Extended",
    "SemiBold_Condensed",
    "SemiBold_SemiCondensed",
    "SemiBold",
    "SemiBold_SemiExtended",
    "SemiBold_Extended",
    "Bold_Condensed",
    "Bold_SemiCondensed",
    "Bold",
    "Bold_SemiExtended",
    "Bold_Extended",
];

/// The name a new master gets, and the icon a master without one is drawn with.
const DEFAULT_NAME: &str = "Regular";

/// Overshoot of the default alignment zones at 1000 units per em.
const DEFAULT_ZONE: f64 = 16.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.master.list",
            "List Masters",
            [],
            None,
            "{} the masters in list order, each with the colors it is displayed in (the Master Color, Master Background Color and Master Stroke Color parameters and their Dark forms, as [r, g, b, a] from 0 to 255; null when the parameter is missing, disabled or not a color) → {masters: [{index, id, name, icon, axes: {tag: number}, colors: {color, colorDark, background, backgroundDark, stroke, strokeDark}}]}",
            has_doc,
            list
        ),
        cmd!(
            query "font.master.get",
            "Get Master",
            [],
            None,
            "{master?: id|name|index, masters?: [id|name|index]} every property of one master, or of several at once: with several, a value they do not share is null → {ids, id, index, name, icon, visible, axes: {tag: number}, metrics: {metric: {position, zone}}, stems: {stem: number}, numbers: {name: number}, customParameters: [{name, value, disabled}]}",
            has_doc,
            get
        ),
        cmd!(
            "font.master.set",
            "Edit Master",
            [],
            None,
            "{masters: [id|name|index], name?: string, icon?: string, axes?: {tag: number}, metrics?: {metric: {position?: number, zone?: number}}, stems?: {stem: number}, numbers?: {name: number}} write the given properties on every master named, in one step. A metric is named by its name, else its kind (`ascender`, `x-height`…); `icon` is a built-in icon name or a glyph of the font; the baseline stays at 0, Italic Angle takes a position from -89 to 89 degrees and no zone, a stem is from 0 to 16384 wide. Parameters that name a master (Disable Masters, the origin, linked metrics, the source of hints) follow a new name, and so do stated names an export would build itself (full, PostScript, name table entries…); the warnings say where a name two masters share cannot, and which stated names stay as they are → {masters: [id], warnings: [string]}",
            has_doc,
            set
        ),
        cmd!(
            "font.master.add",
            "Add Master",
            [],
            None,
            "{name?: string = \"Regular\", axes?: {tag: number}} add a master at the end of the list, at the first master's axis coordinates unless `axes` gives others, with the default metric values and an empty layer in every glyph. Where every master has an Axis Location, the new one gets the one of its place → {master: {index, id, name}}",
            has_doc,
            add
        ),
        cmd!(
            "font.master.duplicate",
            "Duplicate Selected",
            [],
            None,
            "{masters: [id|name|index], axes?: {tag: number}} copy each master right after itself, with the same name, its layers in every glyph (backgrounds and special layers included) and its kerning. `axes` places the copies on the axes it names, with the Axis Location of that place where every master has one; without it they stand where their originals do until they are moved. Refused when `axes` places a copy where another master is. An intermediate layer of a master comes along only where the copy of it stands at a place of its own; one that states every coordinate stays with the original alone, with a warning. An intermediate layer the glyph has where a copy is placed is left out of interpolation, as glyph.setSourceActive does it, and the warnings count these → {masters: [{index, id, of}], warnings: [string]}",
            has_doc,
            duplicate
        ),
        cmd!(
            "font.master.remove",
            "Delete Master",
            [],
            None,
            "{masters: [id|name|index]} delete the masters with their layers in every glyph and their kerning; the last master is refused. Parameters that name a deleted master and components pinned to one are kept and listed. An axis the masters left do not reach to the end of ends at the last of them: mapping points beyond it go, and the static instances that lie beyond it now stay in the list but are switched off for export. `axes` has the new ends in user coordinates (one value where a single place is left), `off` the instances switched off, `start` the master the font starts from where that is another one, and `warnings` says it in words → {removed: [id], axes: [{axis: tag, minimum?: number, maximum?: number}], off: [{index, name}], start: id|null, warnings: [string]}",
            has_doc,
            remove
        ),
        cmd!(
            "font.master.reorder",
            "Reorder Masters",
            [],
            None,
            "{masters: [id|name|index] or master: id|name|index, toIndex: integer} move masters to another place in the list as one undo step; they end up next to each other in list order, the first of them at position toIndex, counted among the masters that stay → {master: id, masters: [id], index, indices}",
            has_doc,
            reorder
        ),
        cmd!(
            "font.master.setIcon",
            "Set Master Icon",
            [],
            None,
            "{masters: [id|name|index], icon?: string, glyph?: glyphName} give the masters one of the 25 built-in icons (`Light`, `Bold_Condensed`… : Light, Regular, Medium, SemiBold or Bold, alone or with `_Condensed`, `_SemiCondensed`, `_SemiExtended` or `_Extended`), or a glyph of the font as their icon; give one of the two → {masters: [id], icon}",
            has_doc,
            set_icon
        ),
    ]
}

// ── Addressing ──────────────────────────────────────────────────────────────────────────────────

/// The masters `masters` (a list or a single target) or `master` names, each once.
pub(super) fn targets(p: &Params, font: &Font, single_key: Option<&str>) -> Result<Vec<usize>> {
    let raw = match (single_key.and_then(|k| p.get(k)), p.get("masters")) {
        (Some(_), Some(_)) => return Err(p.bad("give `master` or `masters`, not both")),
        (Some(v), None) | (None, Some(v)) => v,
        (None, None) => return Err(p.bad("`masters` is required")),
    };
    if let Value::Array(a) = raw {
        if a.is_empty() {
            return Err(p.bad("`masters` is empty"));
        }
        if a.len() > MAX_MASTERS {
            return Err(p.bad(format!("`masters` holds {} targets; a font has at most {MAX_MASTERS} masters", a.len())));
        }
    }
    let refs = target::parse_list(raw).map_err(|e| p.bad(e.to_string()))?;
    target::masters(font, &refs).map_err(|e| p.bad(e.to_string()))
}

fn master_at<'f>(p: &Params, font: &'f Font, i: usize) -> Result<&'f Master> {
    font.masters.get(i).ok_or_else(|| p.bad(format!("there is no master #{i}")))
}

// ── Reading ─────────────────────────────────────────────────────────────────────────────────────

/// How a metric definition is named in `metrics` objects: its name, else its kind, with the
/// glyph filter in brackets when it has one.
fn metric_key(def: &MetricDef) -> String {
    let base = def.name.as_deref().unwrap_or(&def.kind);
    match &def.filter {
        Some(f) => format!("{base} [{f}]"),
        None => base.to_string(),
    }
}

/// How a stem definition is named: its name, else `#index` (format version 2 stems have none).
fn stem_key(name: &str, i: usize) -> String {
    if name.is_empty() { format!("#{i}") } else { name.to_string() }
}

fn axes_json(font: &Font, m: &Master) -> Value {
    let mut out = Map::new();
    for a in font.axes.iter() {
        out.insert(a.tag.clone(), json!(m.location.on(a.id).copied().unwrap_or(0.0)));
    }
    Value::Object(out)
}

fn summary_json(font: &Font, i: usize, m: &Master) -> Value {
    json!({"index": i, "id": m.id, "name": m.name, "icon": m.icon, "axes": axes_json(font, m)})
}

/// The colour parameter `name` of `m` gives, as `[r, g, b, a]`.
fn display_color(m: &Master, name: &str) -> Option<[u8; 4]> {
    m.params.get(name).and_then(export::master_color).map(|c| [c.r, c.g, c.b, c.a])
}

/// The colours the outlines of `m` are drawn in with the Select All Layers tool: light, dark.
pub(super) fn stroke_colors(m: &Master) -> (Option<[u8; 4]>, Option<[u8; 4]>) {
    (display_color(m, "Master Stroke Color"), display_color(m, "Master Stroke Color Dark"))
}

/// The colours `m` is displayed in, by the parameters that give them.
fn display_colors(m: &Master) -> Value {
    let color = |name: &str| display_color(m, name);
    let (stroke, stroke_dark) = stroke_colors(m);
    json!({
        "color": color("Master Color"),
        "colorDark": color("Master Color Dark"),
        "background": color("Master Background Color"),
        "backgroundDark": color("Master Background Color Dark"),
        "stroke": stroke,
        "strokeDark": stroke_dark,
    })
}

fn master_json(font: &Font, i: usize, m: &Master) -> Value {
    let mut metrics = Map::new();
    for def in font.metrics.iter() {
        let v = m.metric_values.on(def.id).copied().unwrap_or_default();
        metrics.entry(metric_key(def)).or_insert_with(|| json!({"position": v.pos, "zone": v.over}));
    }
    let mut stems = Map::new();
    for (k, def) in font.stems.iter().enumerate() {
        stems.entry(stem_key(&def.name, k)).or_insert_with(|| json!(m.stem_values.on(def.id).copied().unwrap_or(0.0)));
    }
    let mut numbers = Map::new();
    for def in font.numbers.iter() {
        numbers.entry(def.name.clone()).or_insert_with(|| json!(m.number_values.on(def.id).copied().unwrap_or(0.0)));
    }
    let params: Vec<Value> =
        m.params.0.iter().map(|prm| json!({"name": prm.name, "value": value::to_json(&prm.value), "disabled": prm.disabled})).collect();
    json!({
        "id": m.id,
        "index": i,
        "name": m.name,
        "icon": m.icon,
        "visible": m.visible,
        "axes": axes_json(font, m),
        "metrics": metrics,
        "stems": stems,
        "numbers": numbers,
        "customParameters": params,
    })
}

/// The value two masters share: equal values stay, objects are merged key by key, anything that
/// differs (or is missing on one side) becomes null.
fn shared(a: &Value, b: &Value) -> Value {
    if a == b {
        return a.clone();
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            let mut out = Map::new();
            for k in keys {
                let v = match (x.get(k), y.get(k)) {
                    (Some(x), Some(y)) => shared(x, y),
                    _ => Value::Null,
                };
                out.insert(k.clone(), v);
            }
            Value::Object(out)
        }
        _ => Value::Null,
    }
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    Params::new("font.master.list", p)?;
    let font = s.font()?;
    let masters: Vec<Value> = font
        .masters
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut v = summary_json(font, i, m);
            if let Some(o) = v.as_object_mut() {
                o.insert("colors".into(), display_colors(m));
            }
            v
        })
        .collect();
    Ok(json!({"masters": masters}))
}

fn get(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.master.get", p)?;
    let font = s.font()?;
    let indices = targets(&p, font, Some("master"))?;
    let mut ids = Vec::with_capacity(indices.len());
    let mut merged: Option<Value> = None;
    for &i in &indices {
        let m = master_at(&p, font, i)?;
        ids.push(m.id.clone());
        let v = master_json(font, i, m);
        merged = Some(match merged {
            None => v,
            Some(prev) => shared(&prev, &v),
        });
    }
    let mut out = merged.ok_or_else(|| p.bad("`masters` is empty"))?;
    if let Some(o) = out.as_object_mut() {
        o.insert("ids".into(), json!(ids));
    }
    Ok(out)
}

// ── Checks on new values ────────────────────────────────────────────────────────────────────────

fn check_name(p: &Params, name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(p.bad("a master name cannot be empty"));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("a master name is at most {MAX_NAME_LEN} bytes long")));
    }
    if name.chars().any(char::is_control) {
        return Err(p.bad("a master name cannot hold control characters"));
    }
    Ok(())
}

/// A built-in icon name or the name of a glyph of the font.
fn check_icon(p: &Params, font: &Font, icon: &str) -> Result<()> {
    if MASTER_ICONS.contains(&icon) || font.glyph(icon).is_some() {
        Ok(())
    } else {
        Err(p.bad(format!("`{icon}` is neither a built-in master icon nor a glyph of the font")))
    }
}

fn finite_coordinate(p: &Params, what: &str, v: &Value) -> Result<f64> {
    match v.as_f64() {
        Some(n) if n.is_finite() && n.abs() <= MAX_COORDINATE => Ok(n),
        _ => Err(p.bad(format!("{what} must be a finite number within ±{MAX_COORDINATE}"))),
    }
}

/// `{tag: number}` read against the font's axes: (axis index, value).
fn read_axes(p: &Params, font: &Font) -> Result<Option<Vec<(usize, f64)>>> {
    let Some(obj) = p.opt_object("axes")? else { return Ok(None) };
    if obj.len() > font.axes.len() {
        return Err(p.bad(format!(
            "`axes` names {} {axes}; the font has {}",
            obj.len(),
            font.axes.len(),
            axes = glyphcraft_model::noun(obj.len(), "axis", "axes")
        )));
    }
    let mut out = Vec::with_capacity(obj.len());
    for (tag, v) in obj {
        let i = font.axes.iter().position(|a| a.tag == *tag).ok_or_else(|| p.bad(format!("the font has no axis `{tag}`")))?;
        out.push((i, finite_coordinate(p, &format!("axis `{tag}`"), v)?));
    }
    Ok(Some(out))
}

/// One metric's new position and zone, by definition index.
struct MetricEdit {
    index: usize,
    position: Option<f64>,
    zone: Option<f64>,
}

fn read_metrics(p: &Params, font: &Font) -> Result<Option<Vec<MetricEdit>>> {
    let Some(obj) = p.opt_object("metrics")? else { return Ok(None) };
    if obj.len() > MAX_METRIC_DEFS {
        return Err(p.bad(format!("`metrics` names {} metrics; a font has at most {MAX_METRIC_DEFS}", obj.len())));
    }
    let mut out = Vec::with_capacity(obj.len());
    for (key, v) in obj {
        let index = font.metrics.iter().position(|d| metric_key(d) == *key).ok_or_else(|| p.bad(format!("the font has no metric `{key}`")))?;
        let Value::Object(fields) = v else {
            return Err(p.bad(format!("metric `{key}` takes {{position?, zone?}}")));
        };
        if let Some(other) = fields.keys().find(|k| *k != "position" && *k != "zone") {
            return Err(p.bad(format!("metric `{key}` has no field `{other}`; it takes position and zone")));
        }
        let position = fields.get("position").map(|v| finite_coordinate(p, &format!("the position of `{key}`"), v)).transpose()?;
        let zone = fields.get("zone").map(|v| finite_coordinate(p, &format!("the zone of `{key}`"), v)).transpose()?;
        if position.is_none() && zone.is_none() {
            return Err(p.bad(format!("metric `{key}` needs a position or a zone")));
        }
        // `font.master.get` gives every metric a zone, so the italic angle's 0 is taken back.
        let kind = font.metrics.get(index).map_or("", |d| d.kind.as_str());
        if let Some(problem) = super::metric_defs::misfit(kind, position.unwrap_or(0.0), zone.filter(|z| *z != 0.0)) {
            return Err(p.bad(format!("metric `{key}`: {problem}")));
        }
        out.push(MetricEdit { index, position, zone });
    }
    Ok(Some(out))
}

/// `{name: number}` matched against definition names: (definition index, value).
fn read_named(p: &Params, key: &str, names: &[String], limit: usize, what: &str) -> Result<Option<Vec<(usize, f64)>>> {
    let Some(obj) = p.opt_object(key)? else { return Ok(None) };
    if obj.len() > limit {
        return Err(p.bad(format!("`{key}` names {} {what}s; a font has at most {limit}", obj.len())));
    }
    let mut out = Vec::with_capacity(obj.len());
    for (name, v) in obj {
        let i = names.iter().position(|n| n == name).ok_or_else(|| p.bad(format!("the font has no {what} `{name}`")))?;
        out.push((i, finite_coordinate(p, &format!("{what} `{name}`"), v)?));
    }
    Ok(Some(out))
}

/// Sets `values[i]`, growing the list with zeros to reach it.
fn put(values: &mut Vec<f64>, i: usize, v: f64) {
    if values.len() <= i {
        values.resize(i + 1, 0.0);
    }
    if let Some(slot) = values.get_mut(i) {
        *slot = v;
    }
}

// ── Editing ─────────────────────────────────────────────────────────────────────────────────────

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.master.set", p)?;
    let font = s.font()?;
    let indices = targets(&p, font, None)?;
    let name = p.opt_str("name")?.map(str::trim);
    if let Some(n) = name {
        check_name(&p, n)?;
    }
    let icon = p.opt_str("icon")?;
    if let Some(i) = icon {
        check_icon(&p, font, i)?;
    }
    let axes = read_axes(&p, font)?;
    let metrics = read_metrics(&p, font)?;
    let stem_names: Vec<String> = font.stems.iter().enumerate().map(|(i, d)| stem_key(&d.name, i)).collect();
    let stems = read_named(&p, "stems", &stem_names, MAX_STEM_DEFS, "stem")?;
    for (_, width) in stems.iter().flatten() {
        super::metric_defs::stem_width(&p, *width)?;
    }
    let number_names: Vec<String> = font.numbers.iter().map(|d| d.name.clone()).collect();
    let numbers = read_named(&p, "numbers", &number_names, MAX_METRIC_DEFS, "number")?;
    if name.is_none() && icon.is_none() && axes.is_none() && metrics.is_none() && stems.is_none() && numbers.is_none() {
        return Err(p.bad("give at least one of name, icon, axes, metrics, stems, numbers"));
    }
    let axis_count = font.axes.len();
    let ids: Vec<String> = indices.iter().filter_map(|i| font.masters.get(*i).map(|m| m.id.clone())).collect();
    let warnings = s.edit("Edit Master", |font| {
        let hints = HintLists::of(font);
        let mut warnings = Vec::new();
        if let Some(n) = name {
            let before = font.clone();
            for &i in &indices {
                warnings.extend(super::master_refs::rename(font, i, n));
            }
            warnings.extend(super::made_names::follow(&before, font));
        }
        let masters = Arc::make_mut(&mut font.masters);
        for &i in &indices {
            let Some(m) = masters.get_mut(i) else { continue };
            if let Some(ic) = icon {
                m.icon = Some(ic.to_string());
            }
            if let Some(axes) = &axes {
                let mut place = m.location.in_order(&font.axes).into_owned();
                place.resize(place.len().max(axis_count), 0.0);
                for &(a, v) in axes {
                    put(&mut place, a, v);
                }
                m.location = font.axes.at(place);
            }
            if let Some(metrics) = &metrics {
                for e in metrics {
                    let Some(def) = font.metrics.get(e.index) else { continue };
                    if let Some(slot) = m.metric_values.entry(&font.metrics, def.id) {
                        if let Some(pos) = e.position {
                            slot.pos = pos;
                        }
                        if let Some(zone) = e.zone {
                            slot.over = zone;
                        }
                    }
                }
            }
            for &(k, v) in stems.iter().flatten() {
                if let Some(def) = font.stems.get(k) {
                    m.stem_values.put(&font.stems, def.id, v);
                }
            }
            for &(k, v) in numbers.iter().flatten() {
                if let Some(def) = font.numbers.get(k) {
                    m.number_values.put(&font.numbers, def.id, v);
                }
            }
        }
        hints.follow(&p, font)?;
        Ok(warnings)
    })?;
    Ok(json!({"masters": ids, "warnings": warnings}))
}

fn set_icon(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.master.setIcon", p)?;
    let font = s.font()?;
    let indices = targets(&p, font, None)?;
    let icon = match (p.opt_str("icon")?, p.opt_str("glyph")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `icon` or `glyph`, not both")),
        (None, None) => return Err(p.bad("give `icon` (a built-in icon) or `glyph` (a glyph of the font)")),
        (Some(icon), None) => {
            if !MASTER_ICONS.contains(&icon) {
                return Err(p.bad(format!("`{icon}` is not a built-in master icon; the icons are {}", MASTER_ICONS.join(", "))));
            }
            icon
        }
        (None, Some(glyph)) => {
            if font.glyph(glyph).is_none() {
                return Err(p.bad(format!("there is no glyph `{glyph}`")));
            }
            glyph
        }
    };
    let ids: Vec<String> = indices.iter().filter_map(|i| font.masters.get(*i).map(|m| m.id.clone())).collect();
    s.edit("Set Master Icon", |font| {
        let masters = Arc::make_mut(&mut font.masters);
        for &i in &indices {
            if let Some(m) = masters.get_mut(i) {
                m.icon = Some(icon.to_string());
            }
        }
        Ok(())
    })?;
    Ok(json!({"masters": ids, "icon": icon}))
}

/// Every id a new master or layer must avoid: the masters' ids and every layer id of every glyph.
fn taken_ids(font: &Font) -> HashSet<String> {
    let mut out: HashSet<String> = font.masters.iter().map(|m| m.id.clone()).collect();
    for g in font.glyphs.iter() {
        out.extend(g.layers.iter().map(|l| l.id.clone()));
    }
    out
}

/// The first free id of the form `m01`, `m02`…, the form a new font's master id takes.
fn new_master_id(p: &Params, taken: &HashSet<String>) -> Result<String> {
    (1..=10_000u32).map(|n| format!("m{n:02}")).find(|id| !taken.contains(id)).ok_or_else(|| p.bad("could not find a free master id"))
}

/// A layer id in the 8-4-4-4-12 hex form layer ids usually take, new in `glyph`. It depends only
/// on `seed`, so replaying a journal gives the same id.
fn new_layer_id(glyph: &Glyph, seed: &str) -> Option<String> {
    fn fnv(basis: u64, text: &str) -> u64 {
        text.bytes().fold(basis, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3))
    }
    (0u32..10_000).find_map(|n| {
        let text = format!("{seed}#{n}");
        let (a, b) = (fnv(0xCBF2_9CE4_8422_2325, &text), fnv(0x6C62_272E_07BB_0142, &text));
        let id = format!("{:08X}-{:04X}-{:04X}-{:04X}-{:012X}", a >> 32, (a >> 16) & 0xFFFF, a & 0xFFFF, b >> 48, b & 0xFFFF_FFFF_FFFF);
        (!glyph.layers.iter().any(|l| l.id == id)).then_some(id)
    })
}

/// A new master's value for a metric kind: the default metrics at 1000 units per em (ascender
/// 800, cap height 700, x-height 500, descender −200, zones 16 and −16), scaled to the font's
/// units per em and rounded.
fn default_metric(font: &Font, def: &MetricDef) -> MetricValue {
    let scale = f64::from(font.units_per_em) / 1000.0;
    let (pos, over) = match def.kind.as_str() {
        metric::ASCENDER => (800.0, DEFAULT_ZONE),
        metric::CAP_HEIGHT => (700.0, DEFAULT_ZONE),
        metric::X_HEIGHT => (500.0, DEFAULT_ZONE),
        metric::BASELINE => (0.0, -DEFAULT_ZONE),
        metric::DESCENDER => (-200.0, -DEFAULT_ZONE),
        _ => (0.0, 0.0),
    };
    MetricValue { pos: (pos * scale).round(), over: (over * scale).round() }
}

fn add(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.master.add", p)?;
    let font = s.font()?;
    if font.masters.len() >= MAX_MASTERS {
        return Err(p.bad(format!("a font has at most {MAX_MASTERS} masters")));
    }
    let name = p.opt_str("name")?.unwrap_or(DEFAULT_NAME);
    check_name(&p, name)?;
    let axes = read_axes(&p, font)?;
    let id = new_master_id(&p, &taken_ids(font))?;
    let first = font.default_master()?;
    let mut location: Vec<f64> = (0..font.axes.len()).map(|i| first.location.in_order(&font.axes).get(i).copied().unwrap_or(0.0)).collect();
    for &(a, v) in axes.iter().flatten() {
        put(&mut location, a, v);
    }
    let mut master = Master {
        id: id.clone(),
        name: name.to_string(),
        location: font.axes.at(location),
        metric_values: font.metrics.at(font.metrics.iter().map(|d| default_metric(font, d))),
        stem_values: font.stems.at(vec![0.0; font.stems.len()]),
        number_values: font.numbers.at(vec![0.0; font.numbers.len()]),
        ..Default::default()
    };
    super::variation_tools::state_place(font, &mut master, &[]).map_err(|e| p.bad(e.to_string()))?;
    let first_id = first.id.clone();
    let index = font.masters.len();
    s.edit("Add Master", |font| {
        Arc::make_mut(&mut font.masters).push(master);
        for gi in 0..font.glyphs.len() {
            let Some(mut g) = font.glyphs.get_mut_at(gi) else { continue };
            let width = g.layers.iter().find(|l| l.id == first_id).map_or(0.0, |l| l.width);
            g.layers.push(Layer::new(id.as_str(), width));
        }
        Ok(())
    })?;
    Ok(json!({"master": {"index": index, "id": id, "name": name}}))
}

fn duplicate(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.master.duplicate", p)?;
    let font = s.font()?;
    let indices = targets(&p, font, None)?;
    if font.masters.len() + indices.len() > MAX_MASTERS {
        return Err(p.bad(format!("a font has at most {MAX_MASTERS} masters")));
    }
    let axes = read_axes(&p, font)?;
    let axis_count = font.axes.len();
    let mut taken = taken_ids(font);
    // (original id, copy id), in the order given.
    let mut pairs = Vec::with_capacity(indices.len());
    for &i in &indices {
        let original = master_at(&p, font, i)?.id.clone();
        let copy = new_master_id(&p, &taken)?;
        taken.insert(copy.clone());
        pairs.push((original, copy));
    }
    let data = s.glyph_data()?;
    let (made, warnings) = s.edit("Duplicate Masters", |font| {
        let mut made = Vec::with_capacity(pairs.len());
        let mut warnings = Vec::new();
        for (original, copy) in &pairs {
            let Some(at) = font.masters.iter().position(|m| m.id == *original) else { continue };
            let Some(source) = font.masters.get(at) else { continue };
            let mut m = source.clone();
            m.id = copy.clone();
            // The copy is the document's own master: with the mark kept, saving would drop it.
            crate::linked::unmark(&mut m.user_data);
            if let Some(axes) = &axes {
                let mut place: Vec<f64> = (0..axis_count).map(|i| m.location.design(&font.axes, i)).collect();
                for &(a, v) in axes {
                    put(&mut place, a, v);
                }
                m.location = font.axes.at(place);
                super::variation_tools::state_place(font, &mut m, &[]).map_err(|e| p.bad(e.to_string()))?;
            }
            Arc::make_mut(&mut font.masters).insert(at + 1, m);
            if axes.as_ref().is_some_and(|a| !a.is_empty())
                && let Some(there) = beside(font, copy)
            {
                return Err(p.bad(format!("`axes` places the copy of `{}` where master `{there}` is: give another place", label(font, original))));
            }
            made.push(json!({"index": at + 1, "id": copy, "of": original}));
            warnings.extend(copy_layers(font, &data, original, copy)?);
            warnings.extend(make_room(font, copy));
            copy_kerning(font, original, copy);
        }
        // Later copies can shift earlier ones down the list: report where each one ended up.
        for v in &mut made {
            let at = v.get("id").and_then(Value::as_str).and_then(|id| font.masters.iter().position(|m| m.id == id));
            if let (Some(i), Some(o)) = (at, v.as_object_mut()) {
                o.insert("index".into(), json!(i));
            }
        }
        Ok((made, warnings))
    })?;
    Ok(json!({"masters": made, "warnings": warnings}))
}

/// The label of a master that stands where `master` does.
pub(super) fn beside(font: &Font, master: &str) -> Option<String> {
    let places = Places::of(font);
    font.masters.iter().find(|m| m.id != master && places.together(&m.id, master)).map(|m| label(font, &m.id))
}

/// The label of the master that would stand where a copy of `original` does with the design value `value` on the axis
/// `axis`.
pub(super) fn beside_copy(font: &Font, original: &str, axis: usize, value: f64) -> Option<String> {
    let mut moved = font.clone();
    let axis_count = font.axes.len();
    let master = Arc::make_mut(&mut moved.masters).iter_mut().find(|m| m.id == original)?;
    let mut place: Vec<f64> = (0..axis_count).map(|i| master.location.design(&font.axes, i)).collect();
    put(&mut place, axis, value);
    master.location = font.axes.at(place);
    beside(&moved, original)
}

/// What the user calls the master `id`.
fn label(font: &Font, id: &str) -> String {
    font.masters.iter().find(|m| m.id == id).map_or(id, |m| font.master_label(m)).to_string()
}

/// Copies the layers tied to `original` in every glyph and ties the copies to the master `copy`,
/// which the font has: the master layer becomes the copy's master layer, the special layers get new
/// ids. An intermediate layer is not copied where the glyph has a source at the place of the copy
/// ([`Places::crowded`]); returns what to tell the user about those. Components stay where the
/// original has them.
fn copy_layers(font: &mut Font, data: &GlyphData, original: &str, copy: &str) -> Result<Option<String>> {
    let places = Places::of(font);
    let mut left: Vec<String> = Vec::new();
    let mut copies = Copies::new(font, font, data);
    for gi in 0..font.glyphs.len() {
        let has = font.glyphs.as_arcs().get(gi).is_some_and(|g| g.layers.iter().any(|l| l.master == original));
        if !has {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(gi) else { continue };
        let tied: Vec<Layer> = g.layers.iter().filter(|l| l.master == original).cloned().collect();
        for of in &tied {
            let mut l = of.clone();
            copies.place(&g.name, [of], &mut l);
            if l.is_master_layer() {
                l.id = copy.to_string();
            } else {
                let seed = format!("{}|{}|{copy}", g.name, l.id);
                l.id = new_layer_id(&g, &seed).ok_or_else(|| EngineError::BadParams {
                    command: "font.master.duplicate".into(),
                    message: format!("could not find a free layer id in glyph `{}`", g.name),
                })?;
            }
            l.master = copy.to_string();
            g.layers.push(l);
        }
        let crowded = places.crowded(&g.layers, |l| l.master == copy);
        remove_layers(&mut g.layers, &crowded);
        if !crowded.is_empty() {
            left.push(g.name.clone());
        }
    }
    let Some(named) = named_glyphs(&left) else { return Ok(None) };
    Ok(Some(format!(
        "intermediate layers of {named} stay with master `{}` alone: a copy would be where a source of the glyph is already",
        label(font, original)
    )))
}

/// Takes the layers at `indices`, in ascending order, out of `layers`.
pub(crate) fn remove_layers(layers: &mut Vec<Layer>, indices: &[usize]) {
    for &i in indices.iter().rev() {
        if i < layers.len() {
            layers.remove(i);
        }
    }
}

/// Leaves the intermediate layers that stand where the new master `master` does out of
/// interpolation, which takes one source at a place; what to tell the user about them.
pub(super) fn make_room(font: &mut Font, master: &str) -> Option<String> {
    let places = Places::of(font);
    let mut glyphs: Vec<String> = Vec::new();
    for gi in 0..font.glyphs.len() {
        let there = font.glyphs.as_arcs().get(gi).map(|g| places.under_master(&g.layers, master)).unwrap_or_default();
        if there.is_empty() {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(gi) else { continue };
        for i in there {
            if let Some(layer) = g.layers.get_mut(i) {
                set_inactive(layer, true);
            }
        }
        glyphs.push(g.name.clone());
    }
    let named = named_glyphs(&glyphs)?;
    let label = label(font, master);
    Some(format!("intermediate layers of {named} are where master `{label}` is now: they are left out of interpolation"))
}

/// Copies `original`'s kerning, in every direction and every context, to `copy`.
fn copy_kerning(font: &mut Font, original: &str, copy: &str) {
    let k = &font.kerning;
    let has = [&k.ltr, &k.rtl, &k.vertical].iter().any(|t| t.0.iter().any(|m| m.master == original))
        || k.context.iter().any(|c| c.values.iter().any(|(m, _)| m == original));
    if !has {
        return;
    }
    let k = Arc::make_mut(&mut font.kerning);
    for table in [&mut k.ltr, &mut k.rtl, &mut k.vertical] {
        if let Some(entry) = table.0.iter().find(|m| m.master == original) {
            let mut e = entry.clone();
            e.master = copy.to_string();
            table.0.push(e);
        }
    }
    for c in &mut k.context {
        if let Some(v) = c.values.iter().find(|(m, _)| m == original).map(|(_, v)| *v) {
            c.values.push((copy.to_string(), v));
        }
    }
}

fn remove(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.master.remove", p)?;
    let font = s.font()?;
    let indices = targets(&p, font, None)?;
    if indices.len() >= font.masters.len() {
        return Err(p.bad("a font needs at least one master: the last master cannot be deleted"));
    }
    let gone: Vec<&Master> = indices.iter().filter_map(|i| font.masters.get(*i)).collect();
    let ids: BTreeSet<String> = gone.iter().map(|m| m.id.clone()).collect();
    let mut warnings = super::master_refs::naming_removed(font, &gone);
    let ordered: Vec<String> = gone.iter().map(|m| m.id.clone()).collect();
    let reach = s.edit("Delete Master", |font| {
        let before = font.clone();
        let hints = HintLists::of(font);
        glyphcraft_io_ufo::designspace::release_masters(font, &ids);
        Arc::make_mut(&mut font.masters).retain(|m| !ids.contains(&m.id));
        for gi in 0..font.glyphs.len() {
            let has = font.glyphs.as_arcs().get(gi).is_some_and(|g| g.layers.iter().any(|l| ids.contains(&l.master)));
            if !has {
                continue;
            }
            if let Some(mut g) = font.glyphs.get_mut_at(gi) {
                g.layers.retain(|l| !ids.contains(&l.master));
            }
        }
        let k = &font.kerning;
        let kerned = [&k.ltr, &k.rtl, &k.vertical].iter().any(|t| t.0.iter().any(|m| ids.contains(&m.master)))
            || k.context.iter().any(|c| c.values.iter().any(|(m, _)| ids.contains(m)));
        if kerned {
            let k = Arc::make_mut(&mut font.kerning);
            for table in [&mut k.ltr, &mut k.rtl, &mut k.vertical] {
                table.0.retain(|m| !ids.contains(&m.master));
            }
            for c in &mut k.context {
                c.values.retain(|(m, _)| !ids.contains(m));
            }
            k.context.retain(|c| !c.values.is_empty());
        }
        if font.instances.iter().any(|i| i.interpolation.iter().any(|(m, _)| ids.contains(m))) {
            for inst in Arc::make_mut(&mut font.instances).iter_mut() {
                inst.interpolation.retain(|(m, _)| !ids.contains(m));
            }
        }
        // A new master may get a removed one's id, and must not find its results ignored.
        super::axis_refs::edit_ignored(font, |entry| !entry.get("master").and_then(Plist::as_str).is_some_and(|m| ids.contains(m)));
        hints.follow_main(&p, font)?;
        Ok(reach::end_at_masters(font, &before))
    })?;
    let font = s.font()?;
    warnings.extend(super::axis_ends::sentences(font, &reach));
    let mut out = super::axis_ends::reach_json(font, &reach);
    if let Some(out) = out.as_object_mut() {
        out.insert("removed".into(), json!(ordered));
        out.insert("warnings".into(), json!(warnings));
    }
    Ok(out)
}

fn reorder(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.master.reorder", p)?;
    let font = s.font()?;
    let moved = targets(&p, font, Some("master"))?;
    let order = moved_order(&p, font.masters.len(), moved)?;
    let ids: Vec<String> = order.moved.iter().filter_map(|i| font.masters.get(*i)).map(|m| m.id.clone()).collect();
    if order.changes() {
        s.edit("Reorder Masters", |font| {
            let hints = HintLists::of(font);
            font.masters = Arc::new(order.order.iter().filter_map(|i| font.masters.get(*i).cloned()).collect());
            hints.follow_main(&p, font)
        })?;
    }
    Ok(json!({"master": ids.first(), "masters": ids, "index": order.to, "indices": order.indices()}))
}

/// A list of `len` entries with the entries `moved` taken out and put back, next to each other, at `to`.
pub(super) struct MovedOrder {
    /// The moved entries, in list order.
    pub moved: Vec<usize>,
    /// Where the first of them lands.
    pub to: usize,
    /// The old index of each entry, in the new order.
    pub order: Vec<usize>,
}

impl MovedOrder {
    pub fn changes(&self) -> bool {
        self.order.iter().enumerate().any(|(at, old)| at != *old)
    }

    /// The new indices of the moved entries.
    pub fn indices(&self) -> Vec<usize> {
        (self.to..self.to.saturating_add(self.moved.len())).collect()
    }
}

/// The order the `toIndex` of `p` asks for: the position of the first moved entry, counted among the entries that stay.
pub(super) fn moved_order(p: &Params, len: usize, mut moved: Vec<usize>) -> Result<MovedOrder> {
    moved.sort_unstable();
    moved.dedup();
    let mut order: Vec<usize> = (0..len).filter(|i| moved.binary_search(i).is_err()).collect();
    let last = i64::try_from(order.len()).unwrap_or(i64::MAX);
    let to = p.opt_int("toIndex", 0, last)?.ok_or_else(|| p.bad("`toIndex` is required"))?;
    let to = usize::try_from(to).map_err(|_| p.bad("`toIndex` must not be negative"))?.min(order.len());
    let tail = order.split_off(to);
    order.extend(moved.iter().copied());
    order.extend(tail);
    Ok(MovedOrder { moved, to, order })
}
