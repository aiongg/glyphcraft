//! 19.2.2 Fields of the selection: place and size about one of nine points, angle and slant, flip, align, and what only this
//! kind of thing has. What doesn't apply is gray and keeps its place. With ⌥ a change counts in all masters.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::engine::view_state::TransformSettings;
use glyphcraft_kit::{Cx, Part, Tool, Ui, Value, json, plain};
use glyphcraft_tools::Selection as Chosen;
use glyphcraft_widgets::fields::{Line, Num};
use glyphcraft_widgets::nine::{NINE, nine_points};
use glyphcraft_widgets::{Answer, Asked};

use crate::grid::{self, Column, Fit, Group, line};

#[derive(Clone, Copy)]
enum Field {
    Nine,
    X,
    Y,
    W,
    H,
    Lock,
    Angle,
    Slant,
    FlipH,
    FlipV,
    /// Left, center, right.
    Across,
    /// Top, middle, bottom.
    Upright,
    Subtract,
    Intersect,
    /// The name of a component's glyph or of an anchor.
    Name,
    Nothing,
}
use Field::{Across, Angle, FlipH, FlipV, H, Intersect, Lock, Name, Nine, Nothing, Slant, Subtract, Upright, W, X, Y};

const PLACE: &Group<Field> = &[Column::tall(NINE, Nine), Column::two(79.0, X, Y), Column::two(79.0, W, H), Column::tall(24.0, Lock)];
const TURN: &Group<Field> = &[Column::two(75.0, Angle, Slant)];
const FLIP: &Group<Field> = &[Column::two(24.0, FlipH, FlipV)];
const ALIGN: &Group<Field> = &[Column::two(82.0, Across, Upright)];
const SHAPES: [&Group<Field>; 5] = [PLACE, TURN, FLIP, ALIGN, &[Column::two(24.0, Subtract, Intersect)]];
const NAMED: [&Group<Field>; 5] = [PLACE, TURN, FLIP, ALIGN, &[Column::two(140.0, Name, Nothing)]];

/// Between two buttons of a row.
const NEAR: f32 = 5.0;
type Press = (&'static str, &'static str, &'static str);
const ACROSS: [Press; 3] = [
    ("objalign-left", "Align Left", "transform.alignLeft"),
    ("objalign-hcenter", "Align Center", "transform.alignCenterHorizontal"),
    ("objalign-right", "Align Right", "transform.alignRight"),
];
const UPRIGHT: [Press; 3] = [
    ("objalign-top", "Align Top", "transform.alignTop"),
    ("objalign-vcenter", "Align Middle", "transform.alignCenterVertical"),
    ("objalign-bottom", "Align Bottom", "transform.alignBottom"),
];

#[derive(Default)]
pub struct Selection {
    asked: Asked,
    component: Asked,
    /// Width and height keep their proportions.
    lock: bool,
    more: bool,
    /// The session's values for scaling and turning, as they were after the last frame: the panel Transform shows the same.
    settings: Rc<RefCell<TransformSettings>>,
}

/// The open letter and what is selected in it, as the commands take it. `None` with nothing selected.
fn target(cx: &Cx<'_>) -> Option<Value> {
    let tab = cx.tab().filter(|_| cx.tool() != Tool::Text)?;
    let glyph = cx.letter()?;
    let mut target = json!({ "glyph": glyph, "layer": cx.master()? });
    let lists = json!(tab.selection);
    let map = target.as_object_mut()?;
    for list in LISTS {
        if let Some(items) = lists.get(list) {
            map.insert(list.to_owned(), items.clone());
        }
    }
    (map.len() > 2).then_some(target)
}
const LISTS: [&str; 5] = ["points", "shapes", "anchors", "guides", "annotations"];

fn list<'a>(target: &'a Value, name: &str) -> &'a [Value] {
    target.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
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

/// What is selected, as far as the bar differs.
enum Kind {
    Shapes,
    /// Nothing but components.
    Components(Value),
    Anchor(String),
}

impl Kind {
    fn of(target: &Value, layer: Option<&Layer>) -> Kind {
        let things: usize = LISTS.iter().map(|name| list(target, name).len()).sum();
        let shapes = list(target, "shapes");
        let component = |at: &Value| {
            let at = at.as_u64().and_then(|at| usize::try_from(at).ok())?;
            matches!(layer?.shapes.get(at)?, Shape::Component(_)).then_some(())
        };
        if things > 0 && shapes.len() == things && shapes.iter().all(|at| component(at).is_some()) {
            return Kind::Components(Value::from(shapes));
        }
        match list(target, "anchors") {
            [Value::String(name)] if things == 1 => Kind::Anchor(name.clone()),
            _ => Kind::Shapes,
        }
    }
}

impl Part for Selection {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        line(ui);
        let settings = self.settings.borrow().clone();
        let point = settings.origin_param().get("boxPoint").and_then(Value::as_str).map(str::to_owned);
        // The numbers are about the lower left while turning is about something that is no point of the box.
        let about = point.as_deref().unwrap_or("bottomLeft");
        let answer = target(cx).and_then(|mut target| {
            target.as_object_mut()?.insert("referencePoint".to_owned(), Value::from(about));
            self.asked.get(ui, cx, "selection.describe", &target)
        });
        let asked = answer.as_ref().map_or(&Value::Null, |answer| &*answer.asked);
        let glyph = asked.get("glyph").and_then(Value::as_str).and_then(|name| cx.font()?.glyph(name));
        let layer = glyph.zip(asked.get("layer").and_then(Value::as_str)).and_then(|(glyph, id)| glyph.layers.iter().find(|layer| layer.id == id));
        let kind = Kind::of(asked, layer);
        let component = match &kind {
            Kind::Components(shapes) => {
                let question = json!({ "glyph": asked.get("glyph"), "layer": asked.get("layer"), "shapes": shapes });
                self.component.get(ui, cx, "component.describe", &question).filter(|answer| *answer.asked == question)
            }
            _ => None,
        };
        let shown = Shown {
            cx,
            asked,
            shown: answer.as_ref().and_then(|answer| answer.get("selection")).unwrap_or(&Value::Null),
            component: component.as_ref().and_then(|answer: &Answer| answer.get("component")).unwrap_or(&Value::Null),
            of: asked.to_string(),
            origin: settings.origin_param(),
            point,
            kind,
            layer,
            open: glyph.is_some_and(|glyph| !glyph.info.locked),
            all: ui.input(|input| input.modifiers.alt),
        };
        let groups = if matches!(shown.kind, Kind::Shapes) { SHAPES } else { NAMED };
        let lock = &mut self.lock;
        grid::show(ui, &groups, Fit::default(), &mut self.more, |ui, field| shown.field(ui, field, lock));

        // Read after what was asked above, so a point chosen now is seen in the next frame.
        let (seen, ctx) = (Rc::clone(&self.settings), ui.ctx().clone());
        cx.work(move |session, _, _| {
            let now = &session.tool_state().palette.transform;
            if *seen.borrow() != *now {
                seen.borrow_mut().clone_from(now);
                ctx.request_repaint();
            }
            None
        });
    }
}

struct Shown<'a> {
    cx: &'a Cx<'a>,
    /// What the numbers are about: every change is about the same.
    asked: &'a Value,
    shown: &'a Value,
    component: &'a Value,
    of: String,
    /// What turning is about, and the point of the box if it is one.
    origin: Value,
    point: Option<String>,
    kind: Kind,
    layer: Option<&'a Layer>,
    /// The letter isn't locked.
    open: bool,
    all: bool,
}

impl Shown<'_> {
    fn read(&self, key: &str) -> Option<f64> {
        self.shown.get(key).and_then(Value::as_f64)
    }

    /// Whether it is more than one node: something with a width or a height.
    fn boxed(&self) -> bool {
        self.open && self.shown.get("kind").and_then(Value::as_str) == Some("box")
    }

    fn number(&self, ui: &mut Ui, name: &str, value: Option<f64>, unit: &str, enabled: bool) -> Option<f64> {
        let width = ui.available_width();
        let field = Num::maybe(name, value).rest(1).enabled(enabled).of(&self.of);
        if unit.is_empty() { field.show(ui, width) } else { field.unit(unit).show(ui, width) }
    }

    fn field(&self, ui: &mut Ui, field: Field, lock: &mut bool) {
        match field {
            Nine => {
                if let Some(point) = nine_points(ui, self.point.as_deref(), self.boxed()) {
                    self.cx.run("transform.setOrigin", json!({ "mode": "box", "boxPoint": point }));
                }
            }
            X => self.place(ui, "X", "x"),
            Y => self.place(ui, "Y", "y"),
            W => self.size(ui, "W", "Width of the Selection", "width", "scaleX", *lock),
            H => self.size(ui, "H", "Height of the Selection", "height", "scaleY", *lock),
            Lock => {
                if icon_button(ui, if *lock { "lock" } else { "lock-open" }, "Keep Proportions", self.boxed()) {
                    *lock = !*lock;
                }
            }
            Angle => self.turn(ui, "angle", "Angle", "rotation", "transform.rotateCounterclockwise"),
            Slant => self.turn(ui, "skew", "Slant", "slant", "transform.slantRight"),
            FlipH => self.press(ui, ("flip-horizontal", "Flip Horizontally", "transform.mirrorHorizontal"), json!({ "origin": self.origin })),
            FlipV => self.press(ui, ("flip-vertical", "Flip Vertically", "transform.mirrorVertical"), json!({ "origin": self.origin })),
            Across => self.align(ui, ACROSS),
            Upright => self.align(ui, UPRIGHT),
            Subtract => self.combine(ui, "pf-subtract", "Subtract", "transform.booleanSubtract"),
            Intersect => self.combine(ui, "pf-intersect", "Intersect", "transform.booleanIntersect"),
            Name => self.name(ui),
            Nothing => {}
        }
    }

    fn place(&self, ui: &mut Ui, name: &str, key: &str) {
        grid::letter(ui, name, name);
        let now = self.read(key);
        if let Some(new) = self.number(ui, name, now, "", self.open && now.is_some()) {
            self.change("selection.setPosition", json!({ key: new }));
        }
    }

    /// The size, that of a component in percent of its glyph.
    fn size(&self, ui: &mut Ui, short: &str, name: &str, key: &str, scale: &str, lock: bool) {
        grid::letter(ui, short, name);
        if let Kind::Components(shapes) = &self.kind {
            let now = self.component.get(scale).and_then(Value::as_f64);
            if let Some(new) = self.number(ui, name, now, "%", self.editable()).filter(|new| *new != 0.0) {
                let mut more = json!({ "components": shapes, scale: new });
                let other = if scale == "scaleX" { "scaleY" } else { "scaleX" };
                if let (true, Some(now), Some(also)) = (lock, now.filter(|now| *now != 0.0), self.component.get(other).and_then(Value::as_f64))
                    && let Some(more) = more.as_object_mut()
                {
                    more.insert(other.to_owned(), Value::from(also * new / now));
                }
                self.own("component.setTransform", more);
            }
            return;
        }
        let now = self.read(key).filter(|_| self.boxed());
        // What is flat can't be scaled in that direction.
        if let Some(new) = self.number(ui, name, now, "", now.is_some_and(|now| now > 0.0)) {
            self.change("selection.setBoxSize", json!({ key: new, "lock": lock }));
        }
    }

    fn editable(&self) -> bool {
        self.open && self.component.get("editable").and_then(Value::as_bool) == Some(true)
    }

    /// Turns or slants the selection by what is typed. A component keeps its angle, so it shows that.
    fn turn(&self, ui: &mut Ui, icon: &str, name: &str, key: &str, command: &'static str) {
        grid::sign(ui, icon, name);
        if let Kind::Components(shapes) = &self.kind {
            let now = self.component.get(key).and_then(Value::as_f64);
            if let Some(new) = self.number(ui, name, now, "°", self.editable()) {
                self.own("component.setTransform", json!({ "components": shapes, key: new }));
            }
            return;
        }
        let boxed = self.boxed();
        if let Some(angle) = self.number(ui, name, boxed.then_some(0.0), "°", boxed).filter(|angle| *angle != 0.0) {
            self.change(command, json!({ "angle": angle, "origin": self.origin }));
        }
    }

    fn press(&self, ui: &mut Ui, (icon, tip, command): Press, more: Value) {
        if icon_button(ui, icon, tip, self.boxed()) {
            self.change(command, more);
        }
    }

    fn align(&self, ui: &mut Ui, buttons: [Press; 3]) {
        ui.spacing_mut().item_spacing.x = NEAR;
        let things: usize = LISTS.iter().map(|name| list(self.asked, name).len()).sum();
        for button in buttons {
            // One shape alone goes to the side of the letter.
            self.press(ui, button, json!({ "to": if things > 1 { "selection" } else { "glyph" } }));
        }
    }

    fn combine(&self, ui: &mut Ui, icon: &str, tip: &str, command: &'static str) {
        let chosen = self.cx.tab().map(|tab| &tab.selection);
        let paths = self.layer.zip(chosen).map(|(layer, chosen)| whole(layer, chosen)).unwrap_or_default();
        let closed = self.layer.map_or(0, |layer| layer.shapes.iter().filter(|shape| matches!(shape, Shape::Path(path) if path.closed)).count());
        if icon_button(ui, icon, tip, self.boxed() && !paths.is_empty() && closed > 1) {
            self.own(command, json!({ "shapes": paths }));
        }
    }

    fn name(&self, ui: &mut Ui) {
        let (icon, name, now, enabled) = match &self.kind {
            Kind::Components(_) => ("part", "Component", self.component.get("base").and_then(Value::as_str), !self.component.is_null()),
            Kind::Anchor(anchor) => ("anchor", "Anchor", Some(anchor.as_str()), true),
            Kind::Shapes => return,
        };
        grid::sign(ui, icon, name);
        let width = ui.available_width();
        let line = Line::new(name, now).enabled(self.open && enabled).of(&self.of).tip(name);
        let Some(new) = line.show(ui, width).map(|new| new.trim().to_owned()).filter(|new| !new.is_empty() && now != Some(new.as_str())) else {
            return;
        };
        match &self.kind {
            Kind::Components(shapes) => self.own("component.setBaseGlyph", json!({ "components": shapes, "base": new })),
            Kind::Anchor(anchor) => self.own("anchor.rename", json!({ "anchor": anchor, "name": new })),
            Kind::Shapes => {}
        }
    }

    /// Changes everything that is selected, in all masters with ⌥.
    fn change(&self, command: &'static str, more: Value) {
        let mut params = self.asked.clone();
        if let (Some(params), true) = (params.as_object_mut(), self.all) {
            params.insert("matchLayers".to_owned(), Value::Bool(true));
        }
        if command != "selection.setPosition"
            && command != "selection.setBoxSize"
            && let Some(params) = params.as_object_mut()
        {
            params.remove("referencePoint");
        }
        run(self.cx, command, params, more);
    }

    /// Changes only what `more` names.
    fn own(&self, command: &'static str, more: Value) {
        run(self.cx, command, json!({ "glyph": self.asked.get("glyph"), "layer": self.asked.get("layer") }), more);
    }
}

/// Runs a command. What it names as the selection is selected afterwards.
fn run(cx: &Cx<'_>, command: &'static str, mut params: Value, more: Value) {
    if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
        params.extend(more);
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
