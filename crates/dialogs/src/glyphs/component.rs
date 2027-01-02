//! 23.2.15 Add Component: glyphs of the font as parts of the open letter, or of every glyph selected in the Glyphs view.

use glyphcraft_kit::controls::check;
use glyphcraft_kit::{Cx, Front, Label, Part, Room, RowDef, RowState, Ui, Value, json, plain};
use glyphcraft_widgets::acting::{self, targets};
use glyphcraft_widgets::{NameField, Named};

const ID: &str = "23.2.15";
const COMMAND: &str = "glyph.addComponent";

pub const ROWS: [RowDef; 1] = [RowDef::new("glyph.add-component", |cx| cx.open(ID))
    .when(|cx| if !acting::any(cx) { RowState::OFF } else { RowState::ON })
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
        let targets = targets(cx);
        self.field.leave_out(targets.first().filter(|_| targets.len() == 1).cloned());
        if self.field.show(ui, cx) && self.press("Add", cx) {
            cx.close(ID);
        }
    }

    fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.font().is_some_and(|font| font.masters.len() > 1)
            && let Some(on) = check(ui, "All masters", self.all_masters)
        {
            self.all_masters = on;
        }
    }

    /// The button says into how many glyphs, when that is more than one.
    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        let several = targets(cx).len();
        (button == "Add" && several > 1).then(|| glyphcraft_kit::fill!("Add to {several}", several))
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
        let side = cx.side();
        cx.work(move |session, desk, stand| {
            let step = |glyph: &str, part: &Named| {
                let mut step = json!({ "glyph": glyph, "layer": layer, "component": part.name, "allMasters": all });
                if let Some(step) = step.as_object_mut().filter(|_| !side.is_outline()) {
                    step.insert("side".to_owned(), json!(side.as_str()));
                }
                step
            };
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
