//! Edit › Show All Masters as a query (H8.q.1): command `editView.allMastersItems` lists the items the window's
//! Show All Masters inserts into an Edit View tab, so a UI can insert them without reading the layers itself.

use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::Layer;
use serde_json::{Value, json};

use super::layers::{kind, palette_order};
use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "editView.allMastersItems",
        "List All Masters Items",
        [],
        None,
        "{glyph: name} the items Edit › Show All Masters inserts for the glyph: its master layers in master order, then its intermediate and alternate layers in the Layers panel's order; backup, color and other layers are left out. label is the master's name, followed by the layer's brace or bracket label for an intermediate or alternate layer → {glyph, items: [{glyph, layer, kind: \"master\" | \"intermediate\" | \"alternate\", master, label}]}",
        has_doc,
        all_masters_items
    )]
}

fn all_masters_items(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.allMastersItems", v)?;
    let name = p.str("glyph")?;
    let font = s.font()?;
    let g = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let layers = palette_order(font, g);
    let item = |l: &&Layer| json!({"glyph": g.name, "layer": l.id, "kind": kind(l), "master": l.master, "label": layer_title(font, l)});
    let masters = layers.iter().filter(|l| kind(l) == "master").map(item);
    let special = layers.iter().filter(|l| matches!(kind(l), "intermediate" | "alternate")).map(item);
    let items: Vec<Value> = masters.chain(special).collect();
    Ok(json!({"glyph": g.name, "items": items}))
}
