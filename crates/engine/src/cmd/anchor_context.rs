//! The context of contextual anchors (the `GPOS_Context` user data of `*` anchors) (M8.21).
//!
//! Commands: `anchor.setContext`; the query `anchor.markCloud` (the marks that attach at selected anchors, as the
//! mark cloud shows them).
//!
//! Rows: `anchor.setContext`, `palette.anchorContext` (the Palette field runs this command).
//!
//! The context is stored as the reference's files store it: a string in the anchor's user data
//! under `GPOS_Context`. Only anchors whose name starts with `*` take one, since only those are
//! contextual at export (`glyphcraft_features::marks::contextual`). An empty context removes the
//! key. Setting the context the anchor already has changes nothing and adds no undo step.

use std::collections::HashMap;

use glyphcraft_compile::PassedAnchors;
use glyphcraft_components::marks::{attaching_marks, listed_marks};
use glyphcraft_components::propagate::{AnchorSource, EffectiveAnchor, effective_anchors_with};
use glyphcraft_features::marks::contextual::{CONTEXT_KEY, MAX_CONTEXT_BYTES, anchor_context};
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Str, Value as PlistValue};
use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind, Targets};

const ONE_ANCHOR: &[TargetKind] = &[TargetKind::Layer];
/// Most text items that show a cloud.
const MAX_CLOUD_ITEMS: usize = 500;
/// Most anchors that show one.
const MAX_CLOUD_ANCHORS: usize = 16;
/// Most outline elements the marks of one cloud hold; marks past it are left out.
const MAX_CLOUD_ELEMENTS: usize = 50_000;
/// Most marks one reply places, over all items and anchors.
const MAX_CLOUD_PLACEMENTS: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "anchor.setContext",
            "Set Context",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", anchor: name, context: string} store the context of a contextual anchor (a name starting with `*`): feature code with `*` for the glyph and an optional `&` for the mark, one context per line, an optional `lookupflag …;` before the pattern; tokens are allowed. An empty context removes it. At most 16,384 bytes; control characters other than line breaks and tabs are refused. A locked glyph refuses it → {anchor: name, context: string, changed: bool, selection: {glyph, layer, anchors: [name]}}",
            has_doc,
            set_context
        )
        .targets(ONE_ANCHOR),
        cmd!(
            query "anchor.markCloud",
            "Describe Mark Cloud",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), anchors?: [name] (default: the layer's anchors; names starting with `_` and all past 16 are left out), text?: [{glyph: name, layer?: id (default: the edited layer's master)}] (the other glyphs of the text, at most 500; a glyph or layer that does not exist shows no cloud)} the mark cloud: the marks that attach at each anchor, placed on the edited glyph and on every glyph of `text` that has an anchor of that name (its effective anchors, so a composite shows the anchors it gets from its components); which marks attach comes from the glyph database's mark list, else every exporting mark with the partner anchor; marks without an outline are left out → {parts: [{item: null (the edited glyph) | index in `text`, anchor, at: [x, y] (the anchor, in that glyph's units), marks: [{glyph, dx, dy}] (draw the mark's outline moved by dx, dy from the anchor)}]}",
            has_doc,
            mark_cloud
        )
        .targets(&[TargetKind::Layer]),
    ]
}

/// The marks of a database list that attach at an anchor: names and the offset that puts each one's attaching
/// anchor at (0, 0).
type CloudMarks = Vec<(String, f64, f64)>;

/// The marks of `listed` that attach at `anchor` and have an outline on `master`, within [`MAX_CLOUD_ELEMENTS`].
fn cloud_marks(font: &Font, data: &GlyphData, listed: Option<&[String]>, anchor: &str, master: &str) -> CloudMarks {
    let mut elements = 0usize;
    let mut out = Vec::new();
    for mark in attaching_marks(font, data, listed, anchor, master) {
        let Ok(path) = font.outline(&mark.glyph, master) else { continue };
        let n = path.elements().len();
        if n == 0 || !(mark.x.is_finite() && mark.y.is_finite()) {
            continue;
        }
        elements = elements.saturating_add(n);
        if elements > MAX_CLOUD_ELEMENTS {
            break;
        }
        out.push((mark.glyph, -mark.x, -mark.y));
    }
    out
}

fn mark_cloud(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("anchor.markCloud", v)?;
    let mut t = Targets::parse(&p)?;
    let wanted: Option<Vec<String>> = p.opt_strings("anchors")?.map(|l| l.into_iter().map(str::to_string).collect());
    t.anchors.clear();
    if t.has_lists() {
        return Err(p.bad("takes no target lists: `anchors` names the anchors"));
    }
    let data = s.glyph_data().map_err(|e| p.bad(format!("the glyph data could not be read: {e}")))?;
    let font = s.font()?;
    let r = t.resolve(font)?;
    let master = r.master.id.clone();
    let names: Vec<String> = match wanted {
        Some(list) => list,
        None => r.parts.anchors.iter().map(|a| a.name.clone()).collect(),
    };
    let names: Vec<String> = names.into_iter().filter(|n| !n.starts_with('_')).take(MAX_CLOUD_ANCHORS).collect();
    let mut items: Vec<(Option<usize>, String, String)> = vec![(None, r.glyph.name.clone(), r.layer.id.clone())];
    if let Some(list) = p.opt_array("text")? {
        if list.len() > MAX_CLOUD_ITEMS {
            return Err(p.bad(format!("`text` holds {} glyphs; at most {MAX_CLOUD_ITEMS}", list.len())));
        }
        for (i, entry) in list.iter().enumerate() {
            let glyph = entry.get("glyph").and_then(Value::as_str).ok_or_else(|| p.bad(format!("`text[{i}]` needs a `glyph` name")))?;
            let wanted = match entry.get("layer") {
                None | Some(Value::Null) => master.as_str(),
                Some(Value::String(l)) => l.as_str(),
                Some(_) => return Err(p.bad(format!("`text[{i}].layer` must be a layer id"))),
            };
            // A layer id, or a master id for that master's layer; a glyph without it shows no cloud.
            let Some(g) = font.glyph(glyph) else { continue };
            let Some(layer) = g.layers.iter().find(|l| l.id == wanted).or_else(|| g.layer(wanted)) else { continue };
            items.push((Some(i), glyph.to_string(), layer.id.clone()));
        }
    }
    let mut shapes: HashMap<(Option<Vec<String>>, String), CloudMarks> = HashMap::new();
    let mut parts = Vec::new();
    let mut room = MAX_CLOUD_PLACEMENTS;
    let mut truncated = false;
    let passed = PassedAnchors::of(font, &master);
    'items: for (item, glyph, layer) in &items {
        let Ok(anchors) = effective_anchors_with(font, Some(&*data), glyph, layer) else { continue };
        let all = passed.reach(glyph);
        let mut listed: Option<Option<Vec<String>>> = None;
        for name in &names {
            let here = |a: &&EffectiveAnchor| a.name == *name && (all || a.source == AnchorSource::Own);
            let Some(a) = anchors.iter().find(here).filter(|a| a.x.is_finite() && a.y.is_finite()) else { continue };
            let list = listed.get_or_insert_with(|| listed_marks(&data, glyph)).clone();
            let marks =
                shapes.entry((list, name.clone())).or_insert_with_key(|(list, name)| cloud_marks(font, &data, list.as_deref(), name, &master));
            if marks.is_empty() {
                continue;
            }
            if marks.len() > room {
                truncated = true;
                break 'items;
            }
            room -= marks.len();
            parts.push(json!({
                "item": item,
                "anchor": name,
                "at": [a.x, a.y],
                "marks": marks.iter().map(|(g, dx, dy)| json!({"glyph": g, "dx": dx, "dy": dy})).collect::<Vec<_>>(),
            }));
        }
    }
    Ok(json!({"parts": parts, "truncated": truncated}))
}

fn set_context(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("anchor.setContext", v)?;
    let mut t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists: it sets the context of the anchor named by `anchor`"));
    }
    let name = p.str("anchor")?.to_string();
    let context = p.str("context")?;
    if context.len() > MAX_CONTEXT_BYTES {
        return Err(p.bad(format!("`context` is {} bytes long; at most {MAX_CONTEXT_BYTES} are allowed", context.len())));
    }
    if context.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(p.bad("`context` must not hold control characters other than line breaks and tabs"));
    }
    if !name.starts_with('*') {
        return Err(p.bad(format!("anchor `{name}` is not contextual: only an anchor whose name starts with `*` takes a context")));
    }
    // A context of blanks is no context.
    let context = if context.trim().is_empty() { String::new() } else { context.to_string() };
    let font = s.font()?;
    let r = t.resolve(font)?;
    let (_, anchor) = r.parts.anchor(&name).ok_or_else(|| p.bad(format!("the layer has no anchor `{name}`")))?;
    let changed = anchor_context(anchor).unwrap_or_default() != context || (context.is_empty() && anchor.info.user_data.get(CONTEXT_KEY).is_some());
    t.layer = Some(r.layer.id.clone());
    if changed {
        s.edit("Set Anchor Context", |font| {
            t.edit_layer(font, |l| {
                let a = l
                    .parts_mut(t.side)
                    .anchors
                    .iter_mut()
                    .rfind(|a| a.name == name)
                    .ok_or_else(|| p.bad(format!("the layer has no anchor `{name}`")))?;
                let data = &mut a.info.user_data.0;
                if context.is_empty() {
                    if let Some(i) = data.entries.iter().position(|(k, _)| k.as_str() == CONTEXT_KEY) {
                        data.remove_at(i);
                    }
                } else {
                    data.insert(CONTEXT_KEY, PlistValue::String(Str::new(context.clone())));
                }
                a.info.tidy();
                Ok(())
            })
        })?;
    }
    t.anchors = vec![name.clone()];
    Ok(json!({"anchor": name, "context": context, "changed": changed, "selection": t.to_json()}))
}
