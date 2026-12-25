//! What the forms of a selection on the canvas share: the drawing one holds, what is selected in it, and the addresses its
//! commands go to.

use std::rc::Rc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{Font, Glyph, Layer, LayerSide, Path};
use glyphcraft_tools::Selection;
use serde_json::{Map, Value, json};

use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::edit::outline::is_between;
use crate::places::shared::doc::Doc;
use crate::shell::{every_weight, masters};

/// The held drawing and its selection. It owns what it needs, so that a form can run commands while it reads.
pub struct Hand {
    pub doc: Rc<Doc>,
    pub glyph: String,
    pub layer_id: String,
    pub side: LayerSide,
    pub selection: Selection,
    /// The switch Edit All Masters.
    pub all_masters: bool,
}

impl Hand {
    /// `None` at a weight between two drawings: no drawing is open there, and a change would go to one that doesn't show.
    pub fn of(canvas: Option<&Canvas>, cx: &mut PlaceCx<'_>) -> Option<Hand> {
        let (_, letter) = canvas?.held()?;
        if is_between(cx) {
            return None;
        }
        let name = letter.name.to_string();
        let doc = Rc::clone(&cx.view.doc);
        let app = cx.old_window();
        let side = if app.view.edit_background { LayerSide::Background } else { LayerSide::Foreground };
        let selection = app.tools.selection.clone();
        let all_masters = every_weight::on(app);
        let layer_id = masters::shown_layer(&doc.font, &app.view.layers, doc.font.glyph(&name)?)?.id.clone();
        Some(Hand { doc, glyph: name, layer_id, side, selection, all_masters })
    }

    pub fn font(&self) -> &Font {
        &self.doc.font
    }

    pub fn glyph(&self) -> Option<&Glyph> {
        self.font().glyph(&self.glyph).map(|glyph| &**glyph)
    }

    /// The drawing one holds: a master's, a color layer or another drawing of a master.
    pub fn layer(&self) -> Option<&Layer> {
        self.glyph()?.layers.iter().find(|layer| layer.id == self.layer_id)
    }

    pub fn path(&self, shape: usize) -> Option<&Path> {
        self.layer()?.parts(self.side).path(shape)
    }

    /// `extra` with the address of the layer `layer`.
    pub fn on(&self, layer: &str, extra: &Value) -> Value {
        let mut params = Map::new();
        params.insert("glyph".into(), json!(self.glyph));
        params.insert("layer".into(), json!(layer));
        if self.side == LayerSide::Background {
            params.insert("side".into(), json!("background"));
        }
        if let Value::Object(extra) = extra {
            params.extend(extra.clone());
        }
        Value::Object(params)
    }

    /// `extra` with the address of the drawing that shows.
    pub fn own(&self, extra: &Value) -> Value {
        self.on(&self.layer_id, extra)
    }

    /// The drawing that shows; with Edit All Masters on a master's foreground, also the other masters that `fits` takes.
    pub fn drawings(&self, fits: impl Fn(&Layer) -> bool) -> Vec<&Layer> {
        let (Some(glyph), Some(layer)) = (self.glyph(), self.layer()) else { return Vec::new() };
        let mut out = vec![layer];
        if self.all_masters && layer.is_master_layer() && self.side == LayerSide::Foreground {
            let others = self.font().masters.iter().filter_map(|m| glyph.layer(&m.id)).filter(|l| l.id != layer.id);
            out.extend(others.filter(|l| fits(l)));
        }
        out
    }

    /// `id` with `extra` on each of `layers`, as one undo step called `label`.
    pub fn each(&self, label: &str, layers: &[&Layer], id: &str, extra: &Value) -> CommandRef {
        batch(label, layers.iter().map(|layer| step(id, self.on(&layer.id, extra))).collect())
    }
}

pub fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

pub fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}
