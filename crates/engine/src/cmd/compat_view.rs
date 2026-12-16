//! `interpolation.compatibilityView`: the Master Compatibility view of one glyph as data (H3.q.2). The layout, the
//! segment states and the joining lines are `glyphcraft_interp::compat_view`'s.
//!
//! Rows: `interpolation.compatibilityView`, `editView.masterCompatibility`, `masterCompatibility.*`.

use std::collections::BTreeSet;

use glyphcraft_fontinfo::target;
use glyphcraft_geom::Point;
use glyphcraft_interp::compat_view::{self, CompatView, Link};
use glyphcraft_model::LayerSide;
use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind, Targets};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "interpolation.compatibilityView",
            "Describe Master Compatibility View",
            [],
            None,
            "{glyph: name, master?: id|name|index, layer?: id, points?: [[shape, node]]} the glyph's source layers as the Master Compatibility view places them, with `master`'s layer (or `layer`, or the first master's) as the edited one at (0, 0). Group 0 holds the master layers in master order, then the intermediate layers; each alternate set is a group of its own. Each layer starts a quarter em after the one before it and sits a little higher. Shapes are paths and components (images left out), matched by index within a group; outlines are SVG path data in font units with the layer's offset applied. A segment is `incompatible` when another layer of its group lacks the path or its nodes differ from that point on, `turns` when its chord turns by more than 20° against one. Lines join start nodes, component centres and anchors across a group; a layer without the element gives its (0, 0). `points` (shape index in the edited layer's shapes, node index) adds the lines of those nodes. At most 64 layers, 1,024 shapes per layer and 4,000 line pieces; `complete` is false when a limit cut something → {glyph, current, complete, layers: [{layer, title, role: \"master\"|\"intermediate\"|\"alternate\"|\"other\", group, offset: [x, y], width, current, shapes: [{index, slot, component: base|null, outline, label: [x, y]|null}], segments: [{shape, start, end, state: \"compatible\"|\"turns\"|\"incompatible\", note, path}]}], links: [{kind: \"start\"|\"centre\"|\"anchor\", group, name, ends: [{at: [x, y], layer: index into layers, shape: slot|null}], note, mismatches: [{at: [x, y], name}]}], probe: [link]}",
            has_doc,
            compatibility_view
        )
        .targets(&[TargetKind::Layer, TargetKind::Points]),
    ]
}

fn compatibility_view(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("interpolation.compatibilityView", v)?;
    let mut t = Targets::parse(&p)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("the view shows the foreground: `side` must be \"foreground\""));
    }
    if !(t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes no target list but `points`"));
    }
    let font = s.font()?;
    if let Some(raw) = p.get("master") {
        if t.layer.is_some() {
            return Err(p.bad("give `master` or `layer`, not both"));
        }
        let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
        let i = target::master(font, &r).map_err(|e| p.bad(e.to_string()))?;
        t.layer = font.masters.get(i).map(|m| m.id.clone());
    }
    let r = t.resolve(font)?;
    let points: BTreeSet<(usize, usize)> = t.points.iter().copied().collect();
    let view = compat_view::view(font, r.glyph, r.layer, &points);
    Ok(view_json(&r.glyph.name, &r.layer.id, &view))
}

fn pt(q: Point) -> Value {
    json!([q.x, q.y])
}

fn link_json(link: &Link) -> Value {
    json!({
        "kind": link.kind.as_str(),
        "group": link.group,
        "name": link.name,
        "ends": link.ends.iter().map(|e| json!({"at": pt(e.at), "layer": e.placed, "shape": e.shape})).collect::<Vec<_>>(),
        "note": link.note,
        "mismatches": link.mismatches.iter().map(|(at, name)| json!({"at": pt(*at), "name": name})).collect::<Vec<_>>(),
    })
}

fn view_json(glyph: &str, current: &str, view: &CompatView) -> Value {
    let layers: Vec<Value> = view
        .layers
        .iter()
        .map(|l| {
            json!({
                "layer": l.layer,
                "title": l.title,
                "role": l.role.as_str(),
                "group": l.group,
                "offset": [l.offset.0, l.offset.1],
                "width": l.width,
                "current": l.current,
                "shapes": l.shapes.iter().map(|s| json!({
                    "index": s.index,
                    "slot": s.slot,
                    "component": s.component,
                    "outline": s.outline.to_svg(),
                    "label": s.label.map(pt),
                })).collect::<Vec<_>>(),
                "segments": l.segments.iter().map(|g| json!({
                    "shape": g.shape,
                    "start": g.start,
                    "end": g.end,
                    "state": g.state.as_str(),
                    "note": g.note,
                    "path": g.path.to_svg(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "glyph": glyph,
        "current": current,
        "complete": view.complete,
        "layers": layers,
        "links": view.links.iter().map(link_json).collect::<Vec<_>>(),
        "probe": view.probe.iter().map(link_json).collect::<Vec<_>>(),
    })
}
