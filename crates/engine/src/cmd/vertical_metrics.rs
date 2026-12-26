//! The vertical origin (O) and vertical width (H) of a glyph layer, set to a number or a metrics
//! key the way the five metric setters of `cmd/spacing.rs` set theirs, which they share, or put back to
//! the default. Behaviour notes: `docs/spec/08-spacing-kerning.md` § 1 and § 2.

use glyphcraft_model::Layer;
use glyphcraft_spacing::{self as spacing, Field};
use serde_json::{Map, Value, json};

use super::spacing::{find_layer, glyph_names, layer_id, set_metric, slot, take_locked};
use super::*;
use crate::params::{Params, TargetKind};

pub fn specs() -> Vec<CommandSpec> {
    let g: &'static [TargetKind] = &[TargetKind::Glyphs];
    vec![
        cmd!(
            "spacing.setVerticalOrigin",
            "Set Vertical Origin",
            [],
            None,
            "{glyphs: [names], layer?: layer id (default: the first master), value?: number or metrics key, reset?: true instead of `value`} set the vertical origin of each glyph's layer: how far below the ascender the top of its vertical advance lies (a layer without one has 0). The vertical width stays, so the top and bottom sidebearings change by the same amount in opposite directions. A number removes the key the field holds; a key (`n`, `=n`, `=n+20`, `=-40`, `==u` for this layer only; no `|` or `@`) is stored and applied at once. `reset` takes the number of the layer away, and the key of the layer and of the glyph, so that the default counts again. Empty layers are set too; locked glyphs are skipped → {glyphs: [names changed], layer, values: {glyph: vertical origin}, key?: text as shown, skipped: [names]}",
            has_doc,
            set_vertical_origin
        )
        .targets(g),
        cmd!(
            "spacing.setVerticalWidth",
            "Set Vertical Width",
            [],
            None,
            "{glyphs: [names], layer?: layer id (default: the first master), value?: number or metrics key, reset?: true instead of `value`} set the vertical width (the vertical advance) of each glyph's layer, from 0 to 65535 (a layer without one has the master's ascender to descender). The vertical origin stays, so the bottom sidebearing takes the change. A number removes the key the field holds; a key (`n`, `=n`, `=n*2`, `=1000`, `==u` for this layer only; no `|` or `@`) is stored and applied at once. `reset` takes the number of the layer away, and the key of the layer and of the glyph, so that the default counts again. Empty layers are set too; locked glyphs are skipped → {glyphs: [names changed], layer, values: {glyph: vertical width}, key?: text as shown, skipped: [names]}",
            has_doc,
            set_vertical_width
        )
        .targets(g),
    ]
}

fn set_vertical_origin(s: &mut Session, v: &Value) -> Result<Value> {
    set(s, v, "spacing.setVerticalOrigin", "Set Vertical Origin", Field::VertOrigin)
}

fn set_vertical_width(s: &mut Session, v: &Value) -> Result<Value> {
    set(s, v, "spacing.setVerticalWidth", "Set Vertical Width", Field::VertWidth)
}

/// Sets `field`, or with `reset` gives it its default again.
fn set(s: &mut Session, v: &Value, id: &'static str, label: &str, field: Field) -> Result<Value> {
    let p = Params::new(id, v)?;
    if !p.bool_or("reset", false)? {
        return set_metric(s, v, id, label, field);
    }
    if p.get("value").is_some() {
        return Err(p.bad("`value` and `reset` cannot be given together"));
    }
    let font = s.font()?;
    let mut names = glyph_names(&p, font)?;
    let layer = layer_id(&p, font)?;
    let skipped = take_locked(font, &mut names);
    let values = s.edit(label, |font| {
        let mut values = Map::new();
        for name in &names {
            let (glyph, l) = find_layer(&p, font, name, &layer)?;
            let number = |l: &Layer| if field == Field::VertWidth { l.info.vert_width } else { l.info.vert_origin };
            let keyed = field.key_in(&glyph.info.metrics_keys).is_some() || field.key_in(&l.info.metrics_keys).is_some();
            if keyed || number(l).is_some() {
                let mut glyph = font.glyph_mut(name)?;
                *slot(&mut glyph.info.metrics_keys, field) = None;
                if let Some(l) = glyph.layers.iter_mut().find(|l| l.id == layer) {
                    *slot(&mut l.info.metrics_keys, field) = None;
                    if field == Field::VertWidth {
                        l.info.vert_width = None;
                    } else {
                        l.info.vert_origin = None;
                    }
                }
            }
            let (glyph, l) = find_layer(&p, font, name, &layer)?;
            let now = spacing::glyph_metric(font, glyph, l, field).map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            values.insert(name.clone(), json!(now));
        }
        Ok(values)
    })?;
    Ok(json!({ "glyphs": names, "layer": layer, "values": values, "skipped": skipped }))
}
