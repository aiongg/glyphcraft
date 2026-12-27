//! 23.2.15 Add Component: glyphs of the font as parts of the open letter, or of every glyph selected in the Glyphs view.

use glyphcraft_kit::controls::check;
use glyphcraft_kit::{Cx, Front, Look, Part, Room, RowDef, RowState, Ui, Value, gap, json, plain, size};
use glyphcraft_widgets::acting::{self, targets};
use glyphcraft_widgets::{NameField, Named};

const ID: &str = "23.2.15";
const COMMAND: &str = "glyph.addComponent";

pub const ROWS: [RowDef; 1] = [RowDef::new("glyph.add-component", |cx| cx.open(ID))
    .when(|cx| if !acting::any(cx) || cx.in_background() { RowState::OFF } else { RowState::ON })
    .needs("Open a letter or select glyphs first")];

pub struct Component {
    field: NameField,
    all_masters: bool,
}

impl Default for Component {
    fn default() -> Component {
        Component { field: NameField::in_font(), all_masters: false }
    }
}

impl Part for Component {
    fn room(&self) -> Room {
        Room::Size([460.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.font().is_some_and(|font| font.masters.len() > 1) {
            if let Some(on) = check(ui, "In All Masters", self.all_masters) {
                self.all_masters = on;
            }
            ui.add_space(gap::S);
        }
        let several = targets(cx).len();
        if several > 1 {
            ui.label(egui::RichText::new(format!("Into {several} glyphs")).size(size::SMALL).color(Look::of(ui).quiet));
            ui.add_space(gap::S);
        }
        if self.field.show(ui, cx) && self.press("Add", cx) {
            cx.close(ID);
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add" || !self.field.named().is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Add" {
            return true;
        }
        let parts = self.field.named();
        let (glyphs, layer) = (targets(cx), cx.layer().map(str::to_owned));
        if parts.is_empty() || glyphs.is_empty() {
            return false;
        }
        let all = self.all_masters;
        cx.work(move |session, desk, stand| {
            let step = |glyph: &str, part: &Named| json!({ "glyph": glyph, "layer": layer, "component": part.name, "allMasters": all });
            let steps: Vec<Value> = glyphs.iter().flat_map(|glyph| parts.iter().map(|part| step(glyph, part)).collect::<Vec<_>>()).collect();
            // One alone is run by itself: what it refuses then doesn't speak of steps.
            let answer = if let [one] = steps.as_slice() {
                session.execute(COMMAND, one)
            } else {
                let steps: Vec<Value> = steps.into_iter().map(|params| json!({ "command": COMMAND, "params": params })).collect();
                let all = session.execute("command.batch", &json!({ "label": "Add Component", "steps": steps }));
                all.map(|answer| answer.get("results").and_then(Value::as_array).and_then(|results| results.last()).cloned().unwrap_or_default())
            };
            let added = match answer {
                Ok(answer) => answer.get("shape").and_then(Value::as_u64),
                Err(e) => return Some(plain(&e)),
            };
            // The new part is selected, so that it can be moved at once.
            if let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
                && let Some(shape) = added.and_then(|shape| usize::try_from(shape).ok())
            {
                tab.selection.clear();
                tab.selection.shapes.insert(shape);
            }
            None
        });
        true
    }
}
