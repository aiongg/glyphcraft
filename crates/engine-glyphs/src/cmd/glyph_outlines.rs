//! `font.glyphOutlines`: the filled outlines of many glyphs in one call, as a glyph grid or a text
//! view draws them, paged, at a master or at an interpolated location, and optionally only those
//! changed since an earlier revision.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_geom::Shape as _;
use glyphcraft_model::{Font, Glyph, MAX_COMPONENT_DEPTH, MAX_GLYPHS, Shape};
use serde_json::{Map, Value, json};

use super::layer_display::canvas_outline;
use super::stroke::format_version;
use super::*;
use crate::DocState;
use crate::interp_cache::SessionInterpExt as _;
use crate::params::Params;

/// Most glyphs one call describes; also the page size when `count` is not given.
pub const MAX_OUTLINES: usize = 2000;
/// Most axis values in `location`.
const MAX_LOCATION: usize = 64;
/// Most glyphs the `since` comparison visits through components for one glyph.
const MAX_SINCE_VISITS: usize = 4096;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.glyphOutlines",
        "Describe Glyph Outlines",
        [],
        None,
        "{glyphs?: [names] (default every glyph, in font order), from?: index into that list (default 0), count?: 1-2000 (default 2000), master?: id (default the first master), location?: {axis tag: internal coordinate} (axes left out take the master's coordinate), since?: revision} the outlines a glyph grid or text view fills, in font units, as SVG path data: strokes expanded, masks applied, components resolved; with `location`, each glyph interpolated there; with `since` (the current revision or one in the undo or redo history), a glyph that has not changed since then, nor any glyph its components use, nor, with `location`, a finished drawing it follows there, is listed as {name, unchanged: true} only; it compares two revisions of the font, so ask without it for a master or location you have not asked for before → {revision, master, glyphs: [{name, width (null when missing), outline, box: [xMin, yMin, xMax, yMax] | null, empty, missing (no layer on the master, or not interpolable at `location`)}], next: index of the next page | null}",
        has_doc,
        glyph_outlines
    )]
}

fn glyph_outlines(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.glyphOutlines", v)?;
    let since = p.opt_int("since", 0, i64::MAX)?.and_then(|r| u64::try_from(r).ok());
    let (font, revision, then) = {
        let doc = s.doc()?;
        let then = match since {
            Some(r) => Some(font_at(doc, r).ok_or_else(|| p.bad(format!("`since`: revision {r} is not in the document's undo history")))?),
            None => None,
        };
        (Arc::clone(&doc.font), doc.revision, then)
    };
    let names: Vec<String> = match p.opt_glyphs("glyphs", &font)? {
        Some(list) => list,
        None => font.glyphs.iter().map(|g| g.name.clone()).collect(),
    };
    let from = p.opt_int("from", 0, MAX_GLYPHS as i64)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let count = p.opt_int("count", 1, MAX_OUTLINES as i64)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(MAX_OUTLINES);
    let page: Vec<String> = names.iter().skip(from).take(count).cloned().collect();
    let end = from.saturating_add(page.len());
    let next = (end < names.len()).then_some(end);

    let master = match p.opt_str("master")? {
        Some(id) => font.masters.iter().find(|m| m.id == id).ok_or_else(|| p.bad(format!("there is no master `{id}`")))?,
        None => font.masters.first().ok_or_else(|| p.bad("the font has no masters"))?,
    };
    let master_id = master.id.clone();
    let view = match p.opt_object("location")? {
        Some(map) => {
            let loc = location_of(&p, &font, &master.location.in_order(&font.axes), map)?;
            let view = s.location_view(&loc, &page).map_err(|e| e.refusing(|why| p.bad(format!("`location`: {why}"))))?;
            let id = view.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("`location` gave no layer"))?;
            Some((view, id))
        }
        None => None,
    };
    let (src, src_master): (&Font, &str) = match &view {
        Some((v, id)) => (v.as_ref(), id.as_str()),
        None => (&font, master_id.as_str()),
    };

    let between = match &then {
        Some(then) if view.is_some() => followed_since(s, &p, &font, then)?,
        _ => None,
    };
    let frame_same = then.as_ref().is_some_and(|t| same_frame(&font, t));
    let mut glyphs = Vec::with_capacity(page.len());
    for name in &page {
        if let Some(then) = &then
            && frame_same
            && unchanged(&font, then, name)
            && between.as_ref().is_none_or(|(now, then)| unchanged(now, then, name))
        {
            glyphs.push(json!({"name": name, "unchanged": true}));
            continue;
        }
        let Some(layer) = src.glyph(name).and_then(|g| g.layer(src_master)) else {
            glyphs.push(json!({"name": name, "width": null, "outline": "", "box": null, "empty": true, "missing": true}));
            continue;
        };
        let outline = canvas_outline(src, layer);
        let empty = outline.elements().is_empty();
        let bounds = if empty {
            Value::Null
        } else {
            let r = outline.bounding_box();
            json!([r.x0, r.y0, r.x1, r.y1])
        };
        glyphs.push(json!({
            "name": name,
            "width": layer.width,
            "outline": outline.to_svg(),
            "box": bounds,
            "empty": empty,
            "missing": false,
        }));
    }
    Ok(json!({"revision": revision, "master": master_id, "glyphs": glyphs, "next": next}))
}

/// The internal coordinates of `map` ({axis tag: value}) in axis order; axes it leaves out take `base`'s value.
pub(super) fn location_of(p: &Params, font: &Font, base: &[f64], map: &Map<String, Value>) -> Result<Vec<f64>> {
    if map.len() > MAX_LOCATION {
        return Err(p.bad(format!("`location` holds {} axes; at most {MAX_LOCATION}", map.len())));
    }
    let mut loc: Vec<f64> = (0..font.axes.len()).map(|i| base.get(i).copied().unwrap_or(0.0)).collect();
    for (tag, value) in map {
        let i = font.axes.iter().position(|a| a.tag == *tag).ok_or_else(|| p.bad(format!("`location`: the font has no axis `{tag}`")))?;
        let x = value.as_f64().filter(|x| x.is_finite()).ok_or_else(|| p.bad(format!("`location`: `{tag}` must be a number, found {value}")))?;
        if let Some(slot) = loc.get_mut(i) {
            *slot = x;
        }
    }
    Ok(loc)
}

/// The document's font at `revision`: the current one, or one kept in its undo or redo history.
pub(super) fn font_at(doc: &DocState, revision: u64) -> Option<Arc<Font>> {
    if doc.revision == revision {
        return Some(Arc::clone(&doc.font));
    }
    doc.history.undo.iter().chain(doc.history.redo.iter()).find(|e| e.revision == revision).map(|e| Arc::clone(&e.font))
}

/// Whether what every outline depends on beyond the glyphs themselves is the same in both fonts.
pub(super) fn same_frame(now: &Font, then: &Font) -> bool {
    (Arc::ptr_eq(&now.masters, &then.masters) || now.masters == then.masters)
        && (now.axes.shares(&then.axes) || now.axes == then.axes)
        && format_version(now) == format_version(then)
}

/// `now`, the active document's font, and `then`, as a location is interpolated from them: there, a glyph can change with one
/// that is not among its components, such as the one a metrics key names. `None` when both are the same font.
pub(super) fn followed_since(s: &mut Session, p: &Params, now: &Arc<Font>, then: &Arc<Font>) -> Result<Option<(Arc<Font>, Arc<Font>)>> {
    if Arc::ptr_eq(now, then) {
        return Ok(None);
    }
    let data = s.glyph_data()?;
    let now = s.font_between().map_err(|e| e.refusing(|why| p.bad(format!("`location`: {why}"))))?;
    let then = glyphcraft_compile::followers::of(then, Some(&data)).map_or_else(|| Arc::clone(then), Arc::new);
    crate::work::check()?;
    Ok(Some((now, then)))
}

fn same_glyph(a: &Arc<Glyph>, b: &Arc<Glyph>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

/// Whether glyph `name` and every glyph its components reach are the same in both fonts. Past the
/// depth or visit limits the glyph counts as changed.
pub(super) fn unchanged(now: &Font, then: &Font, name: &str) -> bool {
    let mut stack = vec![(name.to_string(), 0usize)];
    let mut seen = HashSet::new();
    while let Some((n, depth)) = stack.pop() {
        if depth > MAX_COMPONENT_DEPTH || seen.len() >= MAX_SINCE_VISITS {
            return false;
        }
        if !seen.insert(n.clone()) {
            continue;
        }
        match (now.glyph(&n), then.glyph(&n)) {
            (None, None) => {}
            (Some(a), Some(b)) if same_glyph(a, b) => {
                for layer in &a.layers {
                    for shape in &layer.shapes {
                        if let Shape::Component(c) = shape {
                            stack.push((c.glyph.clone(), depth.saturating_add(1)));
                        }
                    }
                }
            }
            _ => return false,
        }
    }
    true
}
