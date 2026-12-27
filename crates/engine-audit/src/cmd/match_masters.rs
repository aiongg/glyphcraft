//! Part of `cmd::match_masters`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::match_masters::*;

use glyphcraft_geom::Shape as _;
use glyphcraft_model::{Font, Glyph, Layer, Path, Shape};
use serde_json::Value;

use super::common::{Outcome, scope};
use super::*;
use crate::EngineError;
use crate::params::{MAX_TARGETS, Params, TargetKind as K};

/// Most master ids one `masters` list may hold.
const MAX_MASTER_IDS: usize = 1_024;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.matchMasters",
            "Match Masters",
            ["Glyph"],
            None,
            "{glyphs: [names] | glyph: name, reference?: id (a master or layer id; default the first master), masters?: [id] (default every master), layers?: [layer id] (default every layer), strong?: bool = false}. Makes every master, intermediate and alternate layer of the glyphs (of the given masters, among the given layers) follow the reference layer: pairs paths of the same structure by centroid and area, turns each to the reference path's direction, moves its start node to line up with the reference's nodes, pairs components by base glyph and puts the shapes in the reference's order. Nodes are never added or removed; a layer it cannot match is named in `skipped` and left as it was. Without strong a layer already compatible with the reference is left alone. A locked glyph is skipped (an error with one `glyph`) → {glyphs: [changed names], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            match_masters
        )
        .targets(&[K::Glyphs]),
        cmd!(
            "glyph.relocateStartPoints",
            "Relocate Start Points",
            ["Glyph"],
            None,
            "{glyphs: [names] | glyph: name, masters?: [id] (default every master)}. On every master, intermediate and alternate layer of the glyphs, moves each closed path's start to its on-curve node nearest the bottom-left corner of the layer's paths (ties: the lower, then the leftmost node). Open paths keep their start. A locked glyph is skipped (an error with one `glyph`) → {glyphs: [changed names], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            relocate_start_points
        )
        .targets(&[K::Glyphs]),
    ]
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// The glyphs to work on, and whether one `glyph` was given. `refused`: the keys of a layer the command does not take.
fn glyph_scope(p: &Params, font: &Font, refused: &[&str]) -> Result<(Vec<String>, bool)> {
    if let Some(key) = refused.iter().find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("takes no `{key}`: it acts on every master, intermediate and alternate layer (narrow it with `masters`)")));
    }
    let scope = scope(p, font)?;
    Ok((scope.glyphs, scope.single))
}

/// The `masters` list, checked against the font; `None` for every master.
fn master_filter(p: &Params, font: &Font) -> Result<Option<Vec<String>>> {
    if let Some(Value::Array(a)) = p.get("masters")
        && a.len() > MAX_MASTER_IDS
    {
        return Err(p.bad(format!("`masters` holds {} ids; at most {MAX_MASTER_IDS} are allowed", a.len())));
    }
    let Some(ids) = p.opt_strings("masters")? else { return Ok(None) };
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !font.masters.iter().any(|m| m.id == id) {
            return Err(p.bad(format!("there is no master `{id}`")));
        }
        if !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    }
    if out.is_empty() {
        return Err(p.bad("`masters` is empty"));
    }
    Ok(Some(out))
}

/// The `layers` list; `None` for every layer.
fn layer_filter(p: &Params) -> Result<Option<Vec<String>>> {
    let Some(ids) = p.opt_strings("layers")? else { return Ok(None) };
    if ids.is_empty() || ids.len() > MAX_TARGETS {
        return Err(p.bad(format!("`layers` holds {} ids; it takes 1 to {MAX_TARGETS}", ids.len())));
    }
    Ok(Some(ids.into_iter().map(str::to_string).collect()))
}

/// A master layer, or an intermediate or alternate layer, of one of `masters` (any master
/// when `None`).
fn takes_part(l: &Layer, masters: Option<&[String]>) -> bool {
    let kind = l.is_master_layer() || !l.info.attrs.coordinates.is_empty() || !l.info.attrs.axis_rules.is_empty();
    kind && masters.is_none_or(|m| m.contains(&l.master))
}

/// Runs `f` on the glyphs' layers: `f` gets the glyph and returns the new shapes of each layer
/// it changes, adding skips. Changes are applied only after `f` has read the glyph. A locked
/// glyph is an error when `single`, else skipped.
fn each_glyph(font: &mut Font, glyphs: &[String], single: bool, mut f: impl FnMut(&str, &Glyph, &mut Outcome) -> Result<Changes>) -> Result<Outcome> {
    let mut out = Outcome::default();
    for name in glyphs {
        crate::work::check()?;
        let Some(g) = font.glyph(name) else { continue };
        let g: &Glyph = g;
        if g.info.locked {
            if single {
                return Err(EngineError::Locked(name.clone()));
            }
            out.skip(name, None, "the glyph is locked");
            continue;
        }
        let changes = f(name, g, &mut out)?;
        if changes.is_empty() {
            continue;
        }
        let mut glyph = font.glyph_mut(name)?;
        put(&mut glyph, changes);
        out.glyphs.push(name.clone());
    }
    Ok(out)
}

// ── Match Masters ───────────────────────────────────────────────────────────────────────────────

fn match_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.matchMasters", v)?;
    let font = s.font()?;
    let (glyphs, single) = glyph_scope(&p, font, &["layer", "side"])?;
    let masters = master_filter(&p, font)?;
    let layers = layer_filter(&p)?;
    let named = |l: &&Layer| layers.as_ref().is_none_or(|ids| ids.contains(&l.id));
    let reference = match p.opt_str("reference")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let strong = p.bool_or("strong", false)?;
    // What a master's sub-space is read from, while the edit holds the font.
    let font_places: Vec<(String, Vec<f64>)> = font.masters.iter().map(|m| (m.id.clone(), m.location.in_order(&font.axes).into_owned())).collect();
    let axes_of = Font::clone(font);
    let out = s.edit("Match Masters", |font| {
        each_glyph(font, &glyphs, single, |name, g, out| {
            let Some(base) = g.layers.iter().find(|l| l.id == reference) else {
                let why = format!("has no layer `{reference}` to match against");
                if single {
                    return Err(p.bad(format!("glyph `{name}` {why}")));
                }
                out.skip(name, None, why);
                return Ok(Vec::new());
            };
            let mut changes = Vec::new();
            // A discrete axis's other values have outlines of their own.
            let there = |id: &str| font_places.iter().find(|(m, _)| m == id).map_or(&[][..], |(_, l)| l.as_slice());
            let matched = |l: &&Layer| glyphcraft_interp::regions::same_sub_space(&axes_of, there(&base.master), there(&l.master));
            for layer in g.layers.iter().filter(|l| l.id != base.id && takes_part(l, masters.as_deref())).filter(named).filter(matched) {
                if !strong && compatible(base, layer) {
                    continue;
                }
                match match_layer(base, layer) {
                    Ok(Some(shapes)) => changes.push((layer.id.clone(), shapes)),
                    Ok(None) => {}
                    Err(why) => out.skip(name, Some(layer.id.as_str()), why),
                }
            }
            Ok(changes)
        })
    })?;
    Ok(out.to_json())
}

// ── Relocate Start Points ───────────────────────────────────────────────────────────────────────

fn relocate_start_points(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.relocateStartPoints", v)?;
    let font = s.font()?;
    let (glyphs, single) = glyph_scope(&p, font, &["layer", "layers", "side"])?;
    let masters = master_filter(&p, font)?;
    let out = s.edit("Relocate Start Points", |font| {
        each_glyph(font, &glyphs, single, |name, g, out| {
            let mut changes = Vec::new();
            for layer in g.layers.iter().filter(|l| takes_part(l, masters.as_deref())) {
                match relocate_in(layer) {
                    Ok(Some(shapes)) => changes.push((layer.id.clone(), shapes)),
                    Ok(None) => {}
                    Err(why) => out.skip(name, Some(layer.id.as_str()), why),
                }
            }
            Ok(changes)
        })
    })?;
    Ok(out.to_json())
}

/// The layer's shapes with each closed path started at its on-curve node nearest the
/// bottom-left corner of the layer's paths; `None` when every path already starts there.
fn relocate_in(layer: &Layer) -> Op<Option<Vec<Shape>>> {
    let mut corner: Option<(f64, f64)> = None;
    for shape in &layer.shapes {
        let Shape::Path(path) = shape else { continue };
        let bez = path.to_bez()?;
        if bez.elements().is_empty() {
            continue;
        }
        let r = bez.bounding_box();
        corner = Some(corner.map_or((r.x0, r.y0), |(x, y)| (x.min(r.x0), y.min(r.y0))));
    }
    let Some((cx, cy)) = corner else { return Ok(None) };
    let mut shapes = layer.shapes.clone();
    let mut changed = false;
    for shape in shapes.iter_mut() {
        let Shape::Path(path) = shape else { continue };
        if !path.closed {
            continue;
        }
        let d = |x: f64, y: f64| (x - cx) * (x - cx) + (y - cy) * (y - cy);
        let start = path
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.on_curve())
            .min_by(|(i, a), (j, b)| d(a.x, a.y).total_cmp(&d(b.x, b.y)).then(a.y.total_cmp(&b.y)).then(a.x.total_cmp(&b.x)).then(i.cmp(j)))
            .map(|(i, _)| i);
        if let Some(k) = start.filter(|&k| k > 0) {
            path.nodes.rotate_left(k);
            changed = true;
        }
    }
    Ok(changed.then_some(shapes))
}
