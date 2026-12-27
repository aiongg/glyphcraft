//! 19.2.2 Fields of the selection: place, size and angle, then align, flip and combine. What doesn't apply is gray. With ⌥ a
//! change counts in all masters.

use glyphcraft_kit::controls::{caption, icon_button};
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::{Cx, Part, Tool, Ui, Value, gap, json, plain};
use glyphcraft_tools::Selection as Chosen;
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::Num;

/// A number, in a narrow window and in a wide one.
const NUMBER: (f32, f32) = (50.0, 60.0);
/// From this room on the fields are the wider ones.
const ROOMY: f32 = 640.0;
const ALIGN: [(&str, &str, &str); 6] = [
    ("objalign-left", "Align Left", "transform.alignLeft"),
    ("objalign-hcenter", "Align Center", "transform.alignCenterHorizontal"),
    ("objalign-right", "Align Right", "transform.alignRight"),
    ("objalign-top", "Align Top", "transform.alignTop"),
    ("objalign-vcenter", "Align Middle", "transform.alignCenterVertical"),
    ("objalign-bottom", "Align Bottom", "transform.alignBottom"),
];
const FLIP: [(&str, &str, &str); 2] =
    [("flip-horizontal", "Flip Horizontally", "transform.mirrorHorizontal"), ("flip-vertical", "Flip Vertically", "transform.mirrorVertical")];
const COMBINE: [(&str, &str, &str); 2] =
    [("pf-subtract", "Subtract", "transform.booleanSubtract"), ("pf-intersect", "Intersect", "transform.booleanIntersect")];

#[derive(Default)]
pub struct Selection {
    asked: Asked,
    /// Width and height keep their proportions.
    lock: bool,
}

/// The open letter and what is selected in it, as the commands take it. `None` with nothing selected.
fn target(cx: &Cx<'_>) -> Option<Value> {
    let tab = cx.tab().filter(|_| cx.tool() != Tool::Text)?;
    let glyph = cx.letter()?;
    let mut target = json!({ "glyph": glyph, "layer": cx.master()? });
    let lists = json!(tab.selection);
    let map = target.as_object_mut()?;
    for list in ["points", "shapes", "anchors", "guides", "annotations"] {
        if let Some(items) = lists.get(list) {
            map.insert(list.to_owned(), items.clone());
        }
    }
    (map.len() > 2).then_some(target)
}

fn count(target: &Value, list: &str) -> usize {
    target.get(list).and_then(Value::as_array).map_or(0, Vec::len)
}

/// The paths that are selected whole: as a shape, or with all their nodes.
fn whole(layer: &Layer, chosen: &Chosen) -> Vec<usize> {
    let whole = |number: usize, shape: &Shape| match shape {
        Shape::Path(path) => {
            path.closed && (chosen.shapes.contains(&number) || (0..path.nodes.len()).all(|node| chosen.points.contains(&(number, node))))
        }
        _ => false,
    };
    layer.shapes.iter().enumerate().filter(|(number, shape)| whole(*number, shape)).map(|(number, _)| number).collect()
}

impl Part for Selection {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let answer = target(cx).and_then(|target| self.asked.get(ui, cx, "selection.describe", &target));
        let asked = answer.as_ref().map_or(&Value::Null, |answer| &*answer.asked);
        let shown = answer.as_ref().and_then(|answer| answer.get("selection")).unwrap_or(&Value::Null);
        let of = asked.to_string();
        let read = |key: &str| shown.get(key).and_then(Value::as_f64);
        let glyph = asked.get("glyph").and_then(Value::as_str).and_then(|name| cx.font()?.glyph(name));
        let open = glyph.is_some_and(|glyph| !glyph.info.locked);
        let all = ui.input(|input| input.modifiers.alt);
        let run = |command: &'static str, more: Value| change(cx, command, asked, all, more);
        let width = if ui.available_width() < ROOMY { NUMBER.0 } else { NUMBER.1 };
        let number =
            |ui: &mut Ui, name: &str, value: Option<f64>, enabled: bool| Num::maybe(name, value).decimals(2).enabled(enabled).of(&of).show(ui, width);
        let boxed = open && shown.get("kind").and_then(Value::as_str) == Some("box");

        for (label, name, key) in [("X", "X", "x"), ("Y", "Y", "y")] {
            caption(ui, label);
            if let Some(new) = number(ui, name, read(key), open && read(key).is_some()) {
                run("selection.setPosition", json!({ key: new }));
            }
        }
        for (label, key) in [("W", "width"), ("H", "height")] {
            let now = read(key).filter(|_| boxed);
            caption(ui, label);
            // What is flat can't be scaled in that direction.
            if let Some(new) =
                number(ui, if key == "width" { "Width of the Selection" } else { "Height of the Selection" }, now, now.is_some_and(|now| now > 0.0))
            {
                run("selection.setBoxSize", json!({ key: new, "lock": self.lock }));
            }
            if key == "width" && icon_button(ui, if self.lock { "lock" } else { "lock-open" }, "Keep Proportions", boxed) {
                self.lock = !self.lock;
            }
        }
        caption(ui, "∠");
        if let Some(angle) = number(ui, "Angle", boxed.then_some(0.0), boxed).filter(|angle| *angle != 0.0) {
            run("transform.rotateCounterclockwise", json!({ "angle": angle }));
        }

        let things: usize = ["points", "shapes", "anchors", "guides", "annotations"].iter().map(|list| count(asked, list)).sum();
        ui.add_space(gap::S);
        for (icon, tip, command) in ALIGN {
            if icon_button(ui, icon, tip, boxed) {
                // One shape alone goes to the side of the letter.
                run(command, json!({ "to": if things > 1 { "selection" } else { "glyph" } }));
            }
        }
        ui.add_space(gap::S);
        for (icon, tip, command) in FLIP {
            if icon_button(ui, icon, tip, boxed) {
                run(command, json!({}));
            }
        }
        let layer = glyph.zip(asked.get("layer").and_then(Value::as_str)).and_then(|(glyph, id)| glyph.layers.iter().find(|layer| layer.id == id));
        let chosen = cx.tab().map(|tab| &tab.selection);
        let paths = layer.zip(chosen).map(|(layer, chosen)| whole(layer, chosen)).unwrap_or_default();
        let closed = layer.map_or(0, |layer| layer.shapes.iter().filter(|shape| matches!(shape, Shape::Path(path) if path.closed)).count());
        ui.add_space(gap::S);
        for (icon, tip, command) in COMBINE {
            if icon_button(ui, icon, tip, boxed && !paths.is_empty() && closed > 1) {
                let target = json!({ "glyph": asked.get("glyph"), "layer": asked.get("layer") });
                change(cx, command, &target, false, json!({ "shapes": paths }));
            }
        }
    }
}

/// Runs a command on `target`, in all masters with `all`. What it names as the selection is selected afterwards.
fn change(cx: &Cx<'_>, command: &'static str, target: &Value, all: bool, more: Value) {
    let mut params = target.clone();
    if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
        params.extend(more);
        if all {
            params.insert("matchLayers".to_owned(), Value::Bool(true));
        }
    }
    cx.work(move |session, desk, stand| {
        let reply = match session.execute(command, &params) {
            Ok(reply) => reply,
            Err(e) => return Some(plain(&e)),
        };
        if let glyphcraft_kit::Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
            && let Some(chosen) = reply.get("selection").and_then(|selection| Chosen::from_value(selection).ok())
        {
            tab.selection = chosen;
        }
        reply.get("message").and_then(Value::as_str).map(str::to_owned)
    });
}
