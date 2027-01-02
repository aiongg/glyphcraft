//! 19.2.2 Fields of the selection: place and size about one of nine points, angle and slant, flip, align, and what only this
//! kind of thing has. What doesn't apply is gray and keeps its place. With ⌥ a change counts in all masters, but in a drag on an
//! icon ⌥ makes the steps finer.
//!
//! For the picture behind the letter they are about the frame around what shows of it, in the open drawing alone.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::{choice, choice_if, icon_button, icon_toggle, pick};
use glyphcraft_kit::engine::model::guide_data::keeps_angle;
use glyphcraft_kit::engine::model::guide_follow::{Holder, placed_x};
use glyphcraft_kit::engine::model::{Guide, Layer, LayerSide, Shape};
use glyphcraft_kit::engine::view_state::TransformSettings;
use glyphcraft_kit::scrub;
use glyphcraft_kit::state::PictureAt;
use glyphcraft_kit::{Cx, NoteKind, Now, Part, RowDef, RowState, Tool, Ui, Value, json, plain, size, way};
use glyphcraft_tools::bbox::BoxPoint;
use glyphcraft_tools::image::{Entered, ImageGeom};
use glyphcraft_tools::{Selection as Chosen, annotate, side_view};
use glyphcraft_widgets::adjustments;
use glyphcraft_widgets::fields::{Line, Num, above_zero, not_zero};
use glyphcraft_widgets::handle::Handle;
use glyphcraft_widgets::linked::{Linked, To};
use glyphcraft_widgets::nine::{NINE, nine_points};
use glyphcraft_widgets::{Answer, Asked, NameButton};

use crate::grid::{self, Column, Fit, Group, line};
use crate::hint::{self, Hint};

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
    /// The switch All Masters, beside the place of an anchor.
    Every,
    GuideName,
    /// Which side a guide follows when the width changes.
    Stays,
    LockAngle,
    Distances,
    /// Nodes go with the guide.
    LinkNodes,
    /// The same in every glyph, for a global guide.
    LinkAllNodes,
    UnlinkAllNodes,
    /// What a click with the Note tool adds.
    Note(NoteKind),
    /// The width of a text, or of a circle.
    NoteWidth,
    Nothing,
}
use Field::{
    Across, Angle, Distances, Every, FlipH, FlipV, GuideName, H, Intersect, LinkAllNodes, LinkNodes, Lock, LockAngle, Name, Nine, Note, NoteWidth,
    Nothing, Slant, Stays, Subtract, UnlinkAllNodes, Upright, W, X, Y,
};

const PLACE: &Group<Field> = &[Column::tall(NINE, Nine), Column::two(79.0, X, Y), Column::two(82.0, W, H), Column::tall(24.0, Lock)];
const TURN: &Group<Field> = &[Column::two(75.0, Angle, Slant)];
const FLIP: &Group<Field> = &[Column::two(24.0, FlipH, FlipV)];
const ALIGN: &Group<Field> = &[Column::two(82.0, Across, Upright)];
const SHAPES: [&Group<Field>; 5] = [PLACE, TURN, FLIP, ALIGN, &[Column::two(24.0, Subtract, Intersect)]];
const NAMED: [&Group<Field>; 5] = [PLACE, TURN, FLIP, ALIGN, &[Column::two(140.0, Name, Nothing)]];

/// The same for anchors alone, with the switch All Masters after their place.
const ANCHOR_PLACE: &Group<Field> =
    &[Column::tall(NINE, Nine), Column::two(79.0, X, Y), Column::tall(24.0, Every), Column::two(82.0, W, H), Column::tall(24.0, Lock)];
const ANCHOR: [&Group<Field>; 5] = [ANCHOR_PLACE, TURN, FLIP, ALIGN, &[Column::two(140.0, Name, Nothing)]];
const ANCHORS: [&Group<Field>; 4] = [ANCHOR_PLACE, TURN, FLIP, ALIGN];

const GUIDE: [&Group<Field>; 4] = [
    PLACE,
    TURN,
    FLIP,
    &[
        Column::two(192.0, GuideName, Stays),
        Column::two(118.0, LockAngle, Distances),
        Column::two(110.0, LinkNodes, Nothing),
        Column::two(170.0, LinkAllNodes, UnlinkAllNodes),
    ],
];
const NOTE: [&Group<Field>; 2] = [
    &[
        Column::two(78.0, Note(NoteKind::Text), Note(NoteKind::Arrow)),
        Column::two(78.0, Note(NoteKind::Circle), Nothing),
        Column::two(78.0, Note(NoteKind::Plus), Note(NoteKind::Minus)),
    ],
    &[Column::two(79.0, X, Y), Column::two(79.0, NoteWidth, Nothing)],
];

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
    picture: Asked,
    hint: Hint,
    /// The search for another glyph of a component.
    finder: RefCell<NameButton>,
    /// Width and height keep their proportions.
    lock: bool,
    /// The picture whose width and height were let go of each other: selected, a picture keeps its proportions.
    stretched: Option<String>,
    more: bool,
    /// The session's values for scaling and turning, as they were after the last frame: the panel Transform shows the same.
    settings: Rc<RefCell<TransformSettings>>,
}

/// The open letter and what is selected in it, as the commands take it. `None` with nothing selected.
fn target(cx: &Cx<'_>) -> Option<Value> {
    let tab = cx.tab().filter(|_| cx.tool() != Tool::Text)?;
    let glyph = cx.letter()?;
    let mut target = json!({ "glyph": glyph, "layer": cx.layer()? });
    let lists = json!(tab.selection);
    let map = target.as_object_mut()?;
    for list in LISTS {
        if let Some(items) = lists.get(list) {
            map.insert(list.to_owned(), items.clone());
        }
    }
    let any = map.len() > 2;
    let side = cx.side();
    if !side.is_outline() {
        map.insert("side".to_owned(), json!(side.as_str()));
    }
    any.then_some(target)
}

/// The side a question of [`target`] is about.
fn side_of(asked: &Value) -> LayerSide {
    asked.get("side").and_then(Value::as_str).and_then(LayerSide::parse).unwrap_or_default()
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

/// The buttons that combine paths, as rows of the menu Path. *Unite* is *Remove Overlap* there.
pub(crate) const ROWS: [RowDef; 3] = [
    RowDef::new("path.subtract", |cx| combine_selected(cx, "transform.booleanSubtract")).when(can_combine).needs(TWO_PATHS),
    RowDef::new("path.intersect", |cx| combine_selected(cx, "transform.booleanIntersect")).when(can_combine).needs(TWO_PATHS),
    RowDef::new("path.exclude", |cx| combine_selected(cx, "transform.booleanExclude")).when(can_combine).needs(TWO_PATHS),
];
const TWO_PATHS: &str = "Select a closed path that lies on another one first";

/// The drawing that is worked on and the paths selected in it that can be combined with others, for a row of the menu.
fn combined(cx: &Cx<'_>) -> Option<(Value, Vec<usize>)> {
    let target = target(cx)?;
    let glyph = cx.font()?.glyph(cx.letter()?).filter(|glyph| !glyph.info.locked)?;
    let layer = glyph.layers.iter().find(|layer| Some(layer.id.as_str()) == cx.layer())?;
    let layer = side_view(layer, cx.side());
    let paths = combinable(&layer, &cx.tab()?.selection);
    (!paths.is_empty()).then(|| (drawing(&target), paths))
}

/// The closed paths selected whole, where there is another one to combine them with.
fn combinable(layer: &Layer, chosen: &Chosen) -> Vec<usize> {
    let closed = layer.shapes.iter().filter(|shape| matches!(shape, Shape::Path(path) if path.closed)).count();
    if closed > 1 { whole(layer, chosen) } else { Vec::new() }
}

fn can_combine(cx: &Cx<'_>) -> RowState {
    if combined(cx).is_some() { RowState::ON } else { RowState::OFF }
}

fn combine_selected(cx: &Cx<'_>, command: &'static str) {
    if let Some((of, paths)) = combined(cx) {
        run(cx, command, of, json!({ "shapes": paths }));
    }
}

/// The drawing alone of what a command is about.
fn drawing(asked: &Value) -> Value {
    let mut of = json!({ "glyph": asked.get("glyph"), "layer": asked.get("layer") });
    if let (Some(side), Some(of)) = (asked.get("side"), of.as_object_mut()) {
        of.insert("side".to_owned(), side.clone());
    }
    of
}

/// What is selected, as far as the bar differs.
enum Kind {
    Shapes,
    /// Nothing but components.
    Components(Value),
    Anchor(String),
    /// One corner component, cap component, segment or brush: its number, its kind and the glyph it is made of.
    Attached(usize, &'static str, String),
    /// One guide, as the commands name it.
    Guide(Value),
}

/// What the bar calls a part of this kind; the command that gives it another glyph, with its parameters for the part and the glyph.
fn attached(kind: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match kind {
        "corner" => ("Corner Component", "cornerComponent.setGlyph", "corners", "corner"),
        "cap" => ("Cap Component", "capComponent.setGlyph", "caps", "cap"),
        "segment" => ("Segment", "segmentComponent.setGlyph", "segmentComponents", "segmentGlyph"),
        _ => ("Brush", "brush.setGlyph", "brushes", "brush"),
    }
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
        if let ([guide], 1) = (list(target, "guides"), things) {
            return Kind::Guide(guide.clone());
        }
        match list(target, "anchors") {
            [Value::String(name)] if things == 1 => Kind::Anchor(name.clone()),
            _ => Kind::Shapes,
        }
    }
}

/// The selected picture behind the letter.
struct Picture {
    at: PictureAt,
    geom: ImageGeom,
    /// The point of its frame that X and Y are the place of.
    about: BoxPoint,
    /// Neither it nor its letter is locked.
    open: bool,
}

impl Picture {
    /// The one that is selected, once it is known how large its file is.
    fn of(ui: &Ui, cx: &Cx<'_>, file: &Asked, about: &str) -> Option<Picture> {
        let alone = cx.stand.picture && cx.tab()?.selection.is_empty() && !cx.in_mask();
        if !alone || matches!(cx.tool(), Tool::Text | Tool::Note) {
            return None;
        }
        let at = PictureAt { glyph: cx.letter()?.to_owned(), layer: cx.layer()?.to_owned(), background: cx.in_background() };
        let (_, image) = adjustments::picture(cx, &at)?;
        let question = adjustments::of(&at, json!({}));
        let answer = file.get(ui, cx, "image.getInfo", &question).filter(|answer| *answer.asked == question)?;
        let told = &answer.value["image"];
        // An SVG has no pixels, and a sheared picture is told without its size in the letter.
        let side = |shown: &str, scale: usize, pixels: &str| {
            let own = told[shown].as_f64().zip(told["scale"][scale].as_f64()).map(|(shown, scale)| shown / scale.abs());
            own.or_else(|| told[pixels].as_f64())
        };
        let geom = ImageGeom::new(image, side("width", 0, "pixelWidth").zip(side("height", 1, "pixelHeight")));
        let open = !image.locked && cx.font()?.glyph(&at.glyph).is_some_and(|glyph| !glyph.info.locked);
        Some(Picture { at, geom, about: BoxPoint::parse(about)?, open })
    }

    fn set(&self, cx: &Cx<'_>, entered: Entered) {
        let target = adjustments::of(&self.at, json!({}));
        if let Some(change) = target.as_object().and_then(|target| self.geom.entered(entered, self.about, target)) {
            run(cx, "image.setTransform", change.params, json!({}));
        }
    }
}

impl Part for Selection {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.hint.show(ui, cx) {
            return;
        }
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
        let side = side_of(asked);
        let layer = layer.map(|layer| side_view(layer, side));
        let layer = layer.as_deref();
        let attached = hint::attached(cx).map(|(index, kind, name)| Kind::Attached(index, kind, name.to_owned()));
        let kind = attached.unwrap_or_else(|| Kind::of(asked, layer));
        let component = match &kind {
            Kind::Components(shapes) => {
                let mut question = json!({ "glyph": asked.get("glyph"), "layer": asked.get("layer"), "shapes": shapes });
                if let Some(question) = question.as_object_mut().filter(|_| !side.is_outline()) {
                    question.insert("side".to_owned(), json!(side.as_str()));
                }
                self.component.get(ui, cx, "component.describe", &question).filter(|answer| *answer.asked == question)
            }
            _ => None,
        };
        let picture = Picture::of(ui, cx, &self.picture, about);
        let shown = Shown {
            cx,
            asked,
            shown: answer.as_ref().and_then(|answer| answer.get("selection")).unwrap_or(&Value::Null),
            component: component.as_ref().and_then(|answer: &Answer| answer.get("component")).unwrap_or(&Value::Null),
            of: picture.as_ref().map_or_else(|| asked.to_string(), |picture| adjustments::of(&picture.at, json!({})).to_string()),
            origin: settings.origin_param(),
            finder: &self.finder,
            point,
            kind,
            layer,
            picture,
            open: glyph.is_some_and(|glyph| !glyph.info.locked),
            all: ui.input(|input| input.modifiers.alt),
        };
        let anchors = shown.anchors();
        // Their other places are seen for as long as a number here changes them.
        if !anchors.is_empty() && glyphcraft_kit::all_masters(ui.ctx()) && cx.tool() != Tool::Note {
            glyphcraft_kit::show_every_master(ui.ctx());
        }
        let groups: &[&Group<Field>] = match shown.kind {
            _ if cx.tool() == Tool::Note => &NOTE,
            Kind::Anchor(_) if !anchors.is_empty() => &ANCHOR,
            Kind::Shapes if !anchors.is_empty() => &ANCHORS,
            Kind::Shapes => &SHAPES,
            Kind::Guide(_) => &GUIDE,
            _ => &NAMED,
        };
        if !cx.stand.picture {
            self.stretched = None;
        }
        let own = shown.picture.is_some().then(|| shown.of.clone());
        let mut closed = if own.is_some() { self.stretched != own } else { self.lock };
        grid::show(ui, groups, Fit::default(), &mut self.more, |ui, field| shown.field(ui, field, &mut closed));
        match own {
            Some(own) => self.stretched = (!closed).then_some(own),
            None => self.lock = closed,
        }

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
    finder: &'a RefCell<NameButton>,
    point: Option<String>,
    kind: Kind,
    layer: Option<&'a Layer>,
    picture: Option<Picture>,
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

    /// A field for one of its numbers.
    fn number(&self, ui: &mut Ui, field: Num<'_>, unit: &str, enabled: bool) -> Option<f64> {
        let width = ui.available_width();
        let field = field.rest(1).enabled(enabled).of(&self.of);
        if unit.is_empty() { field.show(ui, width) } else { field.unit(unit).show(ui, width) }
    }

    fn field(&self, ui: &mut Ui, field: Field, lock: &mut bool) {
        match field {
            Nine => {
                if let Some(point) = nine_points(ui, self.point.as_deref(), self.boxed() || self.picture.is_some()) {
                    self.cx.run("transform.setOrigin", json!({ "mode": "box", "boxPoint": point }));
                }
            }
            X => self.place(ui, "X", "x"),
            Y => self.place(ui, "Y", "y"),
            W => self.size(ui, "W", "Width of the Selection", "width", "scaleX", *lock),
            H => self.size(ui, "H", "Height of the Selection", "height", "scaleY", *lock),
            Lock => {
                if icon_button(
                    ui,
                    if *lock { "link" } else { "link-broken" },
                    "Keep Proportions",
                    self.boxed() || self.picture.as_ref().is_some_and(|picture| picture.open),
                ) {
                    *lock = !*lock;
                }
            }
            Angle => self.turn(ui, "angle", "Angle", "rotation", "transform.rotateCounterclockwise"),
            Slant => self.turn(ui, "skew", "Slant", "slant", "transform.slantRight"),
            FlipH => self.flip(ui, ("flip-horizontal", "Flip Horizontally", "transform.mirrorHorizontal")),
            FlipV => self.flip(ui, ("flip-vertical", "Flip Vertically", "transform.mirrorVertical")),
            Across => self.align(ui, ACROSS),
            Upright => self.align(ui, UPRIGHT),
            Subtract => self.combine(ui, "pf-subtract", "Subtract", "transform.booleanSubtract"),
            Intersect => self.combine(ui, "pf-intersect", "Intersect", "transform.booleanIntersect"),
            Name => self.name(ui),
            Every => {
                let on = glyphcraft_kit::all_masters(ui.ctx());
                if icon_toggle(ui, "weights", "All Masters", on) {
                    glyphcraft_kit::set_all_masters(ui.ctx(), !on);
                    ui.ctx().request_repaint();
                }
            }
            GuideName => self.guide_name(ui),
            Stays => self.stays(ui),
            LockAngle => self.guide_choice(ui, "lock", "Lock Angle", "angleLocked", |guide| guide.angle_locked),
            Distances => self.guide_choice(ui, "tool-measure", "Show Distances", "measurement", |guide| guide.show_measurement),
            LinkNodes => self.link_nodes(ui),
            LinkAllNodes => self.link_all_nodes(ui),
            UnlinkAllNodes => self.unlink_all_nodes(ui),
            Note(kind) => self.note_kind(ui, kind),
            NoteWidth => self.note_width(ui),
            Nothing => {}
        }
    }

    /// The names of the selected anchors, where nothing else is selected.
    fn anchors(&self) -> Vec<&str> {
        let target = self.asked;
        if LISTS.iter().any(|one| *one != "anchors" && !list(target, one).is_empty()) {
            return Vec::new();
        }
        list(target, "anchors").iter().filter_map(Value::as_str).collect()
    }

    /// Takes a number typed for X or Y to the anchor of each selected name in every master. Several go as far as their
    /// box does.
    fn place_everywhere(&self, key: &str, new: f64) {
        let anchors = self.anchors();
        let shift = self.read(key).map(|now| new - now);
        let step = |name: &&str| {
            let at = self.layer?.anchors.iter().rfind(|anchor| anchor.name == *name)?;
            let to = match anchors.len() {
                1 => new,
                _ => shift? + if key == "x" { at.x } else { at.y },
            };
            let mut params = drawing(self.asked);
            let map = params.as_object_mut()?;
            map.insert("anchor".to_owned(), json!(name));
            map.insert(key.to_owned(), json!(to));
            map.insert("allMasters".to_owned(), json!(true));
            Some(json!({ "command": "anchor.setPosition", "params": params }))
        };
        let steps: Vec<Value> = anchors.iter().filter_map(step).collect();
        run(self.cx, "command.batch", json!({ "label": "Move Anchor" }), json!({ "steps": steps }));
    }

    fn place(&self, ui: &mut Ui, name: &'static str, key: &str) {
        if let Some((guide, x)) = self.guide() {
            let now = if key == "x" { x } else { guide.y };
            if let Some(new) = self.number(ui, Num::new(name, now).sign(name).keeps_fraction(), "", !guide.locked) {
                self.set_guide(key, Value::from(new));
            }
            return;
        }
        if let Some(picture) = &self.picture {
            let now = picture.geom.place(picture.about);
            let (now, entered): (f64, fn(f64) -> Entered) = if key == "x" { (now.x, Entered::X) } else { (now.y, Entered::Y) };
            if let Some(new) = self.number(ui, Num::new(name, now).sign(name).keeps_fraction(), "", picture.open) {
                picture.set(self.cx, entered(new));
            }
            return;
        }
        let now = self.read(key);
        if let Some(new) = self.number(ui, Num::maybe(name, now).sign(name).keeps_fraction(), "", self.open && now.is_some()) {
            if !self.anchors().is_empty() && glyphcraft_kit::all_masters(ui.ctx()) {
                self.place_everywhere(key, new);
            } else {
                self.change("selection.setPosition", json!({ key: new }));
            }
        }
    }

    /// Moves the one selected handle to `to`.
    fn move_handle(&self, to: [f64; 2]) {
        self.change("selection.setPosition", json!({ "x": to[0], "y": to[1] }));
    }

    /// The handle's distance from its node, sideways or up, where other things have a width and a height.
    fn handle_part(&self, ui: &mut Ui, handle: Handle, key: &str) {
        let (short, name, now) = match key {
            "width" => ("ΔX", "Sideways from the Node", handle.dx),
            _ => ("ΔY", "Up from the Node", handle.dy),
        };
        if let Some(new) = self.number(ui, Num::new(name, now).sign(short).keeps_fraction(), "", self.open) {
            self.move_handle(if key == "width" { handle.moved(new, handle.dy) } else { handle.moved(handle.dx, new) });
        }
    }

    /// The angle of the handle, or its length where other things have their slant.
    fn handle_turn(&self, ui: &mut Ui, handle: Handle, key: &str) {
        if key == "rotation" {
            let now = handle.angle();
            let field = Num::maybe("Angle of the Handle", now).icon("angle").decimals(1);
            if let Some(new) = self.number(ui, field, "°", self.open && now.is_some()) {
                self.move_handle(handle.with_angle(new));
            }
            return;
        }
        let field = Num::new("Length of the Handle", handle.length()).icon("tool-measure").decimals(1);
        let entered = self.number(ui, field, "", self.open && handle.length() > 0.0);
        if let Some(to) = above_zero(self.cx, "Length", entered).and_then(|new| handle.with_length(new)) {
            self.move_handle(to);
        }
    }

    /// The size, that of a component in percent of its glyph.
    fn size(&self, ui: &mut Ui, short: &str, name: &'static str, key: &str, scale: &str, lock: bool) {
        if let Some(handle) = Handle::of(self.shown) {
            self.handle_part(ui, handle, key);
            return;
        }
        if let Some(picture) = &self.picture {
            let size = picture.geom.shown_size();
            let now = size.map(|(width, height)| if key == "width" { width } else { height });
            let field = Num::maybe(name, now).sign(short).between(1.0, f64::MAX);
            let entered = self.number(ui, field, "", picture.open && now.is_some());
            if let (Some(new), Some((width, height))) = (above_zero(self.cx, name, entered), size) {
                let other = |own: f64, other: f64| lock.then_some(other * new / own);
                let (width, height) = if key == "width" { (Some(new), other(width, height)) } else { (other(height, width), Some(new)) };
                picture.set(self.cx, Entered::Size { width, height });
            }
            return;
        }
        if let Kind::Components(shapes) = &self.kind {
            let now = self.component.get(scale).and_then(Value::as_f64);
            let shown = Now::told(now, &self.component["ranges"][scale]);
            let entered = self.number(ui, Num::now(name, shown).sign(short), "%", self.editable());
            if let Some(new) = not_zero(self.cx, name, entered) {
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
        let entered = self.number(ui, Num::maybe(name, now).sign(short).between(1.0, f64::MAX), "", now.is_some_and(|now| now > 0.0));
        if let Some(new) = above_zero(self.cx, name, entered) {
            self.change("selection.setBoxSize", json!({ key: new, "lock": lock }));
        }
    }

    fn editable(&self) -> bool {
        self.open && self.component.get("editable").and_then(Value::as_bool) == Some(true)
    }

    /// Turns or slants the selection by what is typed. A component keeps its angle, so it shows that.
    fn turn(&self, ui: &mut Ui, icon: &str, name: &'static str, key: &str, command: &'static str) {
        if let Some(handle) = Handle::of(self.shown) {
            self.handle_turn(ui, handle, key);
            return;
        }
        if let Some(picture) = &self.picture {
            let turns = key == "rotation";
            // It has a slant only from a file, and keeps it.
            let now = if turns { picture.geom.angle() } else { picture.geom.parts.map(|parts| parts.slant.0) };
            if let Some(new) = self.number(ui, Num::maybe(name, now).icon(icon), "°", turns && picture.open && now.is_some()) {
                picture.set(self.cx, Entered::Angle(new));
            }
            return;
        }
        if let Kind::Components(shapes) = &self.kind {
            let now = Now::told(self.component.get(key).and_then(Value::as_f64), &self.component["ranges"][key]);
            if let Some(new) = self.number(ui, Num::now(name, now).icon(icon), "°", self.editable()) {
                self.own("component.setTransform", json!({ "components": shapes, key: new }));
            }
            return;
        }
        if let Some((guide, _)) = self.guide() {
            let now = (key == "rotation").then_some(guide.angle);
            if let Some(new) = self.number(ui, Num::maybe(name, now).icon(icon), "°", now.is_some() && !guide.locked && !keeps_angle(guide)) {
                self.set_guide("angle", Value::from(new));
            }
            return;
        }
        let boxed = self.boxed();
        if let Some(angle) = self.number(ui, Num::maybe(name, boxed.then_some(0.0)).relative().icon(icon), "°", boxed).filter(|angle| *angle != 0.0)
        {
            self.change(command, json!({ "angle": angle, "origin": self.origin }));
        }
    }

    fn flip(&self, ui: &mut Ui, button: Press) {
        if let Some(picture) = &self.picture {
            let (icon, tip, command) = button;
            if icon_button(ui, icon, tip, picture.open) {
                let more = json!({ "image": true, "origin": self.origin });
                run(self.cx, command, adjustments::of(&picture.at, json!({})), more);
            }
            return;
        }
        // An aligned component stays on its anchor.
        self.press(ui, button, json!({ "origin": self.origin, "keepAlignment": matches!(self.kind, Kind::Components(_)) }));
    }

    fn press(&self, ui: &mut Ui, (icon, tip, command): Press, more: Value) {
        if icon_button(ui, icon, tip, self.boxed()) {
            self.change(command, more);
        }
    }

    fn align(&self, ui: &mut Ui, mut buttons: [Press; 3]) {
        // They name sides of the letter: the left one stays at the left.
        if way::from_right() {
            buttons.reverse();
        }
        ui.spacing_mut().item_spacing.x = NEAR;
        let things: usize = LISTS.iter().map(|name| list(self.asked, name).len()).sum();
        for button in buttons {
            // One shape alone goes to the side of the letter.
            self.press(ui, button, json!({ "to": if things > 1 { "selection" } else { "glyph" } }));
        }
    }

    /// Combines the selected paths with the others, in every master with ⌥.
    fn combine(&self, ui: &mut Ui, icon: &str, tip: &'static str, command: &'static str) {
        let chosen = self.cx.tab().map(|tab| &tab.selection);
        let paths = self.layer.zip(chosen).map(|(layer, chosen)| combinable(layer, chosen)).unwrap_or_default();
        if icon_button(ui, icon, tip, self.boxed() && !paths.is_empty()) {
            if self.all {
                let params = json!({ "glyph": self.asked.get("glyph"), "layer": self.asked.get("layer"), "shapes": paths });
                let steps = json!([{ "command": command, "params": params }]);
                run(self.cx, "command.batch", json!({ "label": tip, "everyMaster": true }), json!({ "steps": steps }));
            } else {
                self.own(command, json!({ "shapes": paths }));
            }
        }
    }

    fn note_kind(&self, ui: &mut Ui, kind: NoteKind) {
        let (icon, name) = match kind {
            NoteKind::Text => ("tool-type", "Text"),
            NoteKind::Arrow => ("note-arrow", "Arrow"),
            NoteKind::Circle => ("note-circle", "Circle"),
            NoteKind::Plus => ("plus", "Plus"),
            NoteKind::Minus => ("minus", "Minus"),
        };
        if choice(ui, icon, name, self.cx.stand.note == kind) {
            self.cx.desk(move |_, stand| stand.note = kind);
        }
    }

    fn note_width(&self, ui: &mut Ui) {
        let one = match list(self.asked, "annotations") {
            [index] => index.as_u64().and_then(|index| usize::try_from(index).ok()),
            _ => None,
        };
        let note = one.zip(self.layer).and_then(|(index, layer)| Some((index, layer.info.annotations.get(index)?)));
        let (key, now) = match note.map(|(_, note)| (annotate::Kind::of(note), note)) {
            Some((annotate::Kind::Text, note)) => ("width", Some(note.width)),
            Some((annotate::Kind::Circle, note)) => ("diameter", Some(annotate::diameter(note))),
            _ => ("width", None),
        };
        let entered = self.number(ui, Num::maybe("Width", now).sign("W").between(1.0, f64::MAX), "", self.open && now.is_some());
        if let Some(new) = above_zero(self.cx, "Width", entered)
            && let Some((index, _)) = note
        {
            self.own("annotation.update", json!({ "annotation": index, key: new }));
        }
    }

    fn name(&self, ui: &mut Ui) {
        let (icon, name, now, enabled) = match &self.kind {
            Kind::Components(_) => ("part", "Component", self.component.get("base").and_then(Value::as_str), !self.component.is_null()),
            Kind::Anchor(anchor) => ("anchor", "Anchor", Some(anchor.as_str()), true),
            Kind::Attached(_, kind, glyph) => ("corner", attached(kind).0, Some(glyph.as_str()), true),
            Kind::Shapes | Kind::Guide(_) => return,
        };
        let enabled = enabled && (self.open || matches!(self.kind, Kind::Attached(..)));
        let search = matches!(self.kind, Kind::Components(_));
        let width = ui.available_width() - if search { size::control() + NEAR } else { 0.0 };
        let line = Line::new(name, now).icon(icon).enabled(enabled).of(&self.of).tip(name);
        let mut new = line.show(ui, width).map(|new| new.trim().to_owned());
        if search && let Some(found) = self.finder.borrow_mut().show(ui, self.cx, enabled) {
            new = Some(found);
        }
        let Some(new) = new.filter(|new| !new.is_empty() && now != Some(new.as_str())) else {
            return;
        };
        match &self.kind {
            // With ⌥, as in the fields of numbers: in every master.
            Kind::Components(shapes) if self.all => {
                let params = json!({ "glyph": self.asked.get("glyph"), "layer": self.asked.get("layer"), "components": shapes, "base": new });
                let steps = json!([{ "command": "component.setBaseGlyph", "params": params }]);
                run(self.cx, "command.batch", json!({ "label": "Change Component Glyph", "everyMaster": true }), json!({ "steps": steps }));
            }
            Kind::Components(shapes) => self.own("component.setBaseGlyph", json!({ "components": shapes, "base": new })),
            Kind::Anchor(anchor) => self.own("anchor.rename", json!({ "anchor": anchor, "name": new })),
            Kind::Attached(index, kind, _) => {
                let (_, command, list, key) = attached(kind);
                // It was added to every master, and is swapped in every one.
                self.cx.run(command, json!({ "glyph": self.cx.letter(), "layer": self.cx.layer(), list: [index], key: new, "matchLayers": true }));
            }
            Kind::Shapes | Kind::Guide(_) => {}
        }
    }

    /// The selected guide, and its place in this letter.
    fn guide(&self) -> Option<(&Guide, f64)> {
        let (Kind::Guide(named), Some(layer)) = (&self.kind, self.layer) else { return None };
        let index = named.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok())?;
        let (guide, holder) = if named.get("scope").and_then(Value::as_str) == Some("global") {
            (self.cx.font()?.master(&layer.master).ok()?.guides.get(index)?, Holder::Master)
        } else {
            (layer.info.guides.get(index)?, Holder::Layer)
        };
        Some((guide, placed_x(guide, holder, layer.width)))
    }

    fn set_guide(&self, key: &str, value: Value) {
        if let Kind::Guide(guide) = &self.kind {
            self.own("guide.setProperties", json!({ "guide": guide, key: value }));
        }
    }

    fn guide_name(&self, ui: &mut Ui) {
        let Some((guide, _)) = self.guide() else { return };
        let width = ui.available_width();
        let now = guide.name.as_deref().unwrap_or_default();
        let line = Line::new("Name of the Guide", Some(now)).icon("guide").gray("Name").enabled(!guide.locked).of(&self.of).tip("Name of the Guide");
        if let Some(new) = line.show(ui, width).map(|new| new.trim().to_owned()).filter(|new| now != new.as_str()) {
            self.set_guide("name", Value::from(new));
        }
    }

    fn stays(&self, ui: &mut Ui) {
        const SIDES: [(&str, &str, &str); 3] =
            [("Stays with Left", "left", "left"), ("Stays with Right", "right", "right"), ("Stays with Middle", "both", "center")];
        let Some((guide, _)) = self.guide() else { return };
        let now = SIDES.iter().position(|side| guide.orientation.as_deref() == Some(side.2)).unwrap_or(0);
        let width = ui.available_width();
        if let Some(side) = pick(ui, "Stays with", now, &SIDES.map(|side| side.0), width).filter(|new| *new != now).and_then(|new| SIDES.get(new)) {
            self.set_guide("relativeTo", Value::from(side.1));
        }
    }

    fn guide_choice(&self, ui: &mut Ui, icon: &str, name: &'static str, key: &str, on: fn(&Guide) -> bool) {
        let Some((guide, _)) = self.guide() else { return };
        let now = on(guide);
        if choice(ui, icon, name, now) {
            self.set_guide(key, Value::from(!now));
        }
    }

    fn link_nodes(&self, ui: &mut Ui) {
        let Some((linked, glyph, layer, side)) = self.linked() else { return };
        if choice_if(ui, "link", "Link Nodes", linked.is_linked(), linked.why) {
            let (command, params) = linked.turn(&glyph, &layer, side);
            self.cx.run(command, params);
        }
    }

    fn link_all_nodes(&self, ui: &mut Ui) {
        let Some((linked, glyph, layer, _)) = self.linked() else { return };
        if let Some(why) = linked.all_glyphs()
            && choice_if(ui, "link", "Link in All Glyphs", false, why)
        {
            let (command, params) = linked.link_all(&glyph, &layer);
            self.cx.run(command, params);
        }
    }

    fn unlink_all_nodes(&self, ui: &mut Ui) {
        let Some((linked, glyph, layer, _)) = self.linked() else { return };
        if let Some(why) = linked.unlinking_all()
            && choice_if(ui, "link", "Unlink in All Glyphs", false, why)
        {
            let (command, params) = linked.unlink_all(&glyph, &layer);
            self.cx.run(command, params);
        }
    }

    /// How the open letter stands to the selected guide, with the names of the letter and its drawing.
    fn linked(&self) -> Option<(Linked, String, String, LayerSide)> {
        let (Kind::Guide(named), Some(layer), Some(font)) = (&self.kind, self.layer, self.cx.font()) else { return None };
        let guide = Chosen::from_value(&json!({ "guides": [named] })).ok()?.guides.first().copied()?;
        let glyph = font.glyph(self.asked.get("glyph").and_then(Value::as_str)?)?;
        let side = side_of(self.asked);
        let linked = Linked::of(font, glyph, layer, side, To::Guide(guide))?;
        Some((linked, glyph.name.to_string(), layer.id.clone(), side))
    }

    /// Changes everything that is selected, in all masters with ⌥.
    fn change(&self, command: &'static str, more: Value) {
        let mut params = self.asked.clone();
        if let (Some(params), true) = (params.as_object_mut(), self.all && scrub::now().is_none()) {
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
        run(self.cx, command, drawing(self.asked), more);
    }
}

/// Runs a command. What it names as the selection is selected afterwards.
fn run(cx: &Cx<'_>, command: &'static str, mut params: Value, more: Value) {
    if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
        params.extend(more);
    }
    // What is selected stays while a number is dragged.
    if scrub::now().is_some() {
        cx.run(command, params);
        return;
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
