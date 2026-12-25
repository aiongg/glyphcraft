//! The options bars of the tools that draw: what a tool can be set to. The settings of the tools themselves are
//! [`glyphcraft_tools::ToolOptions`]; what the engine or the view keeps goes there by its own command.
//!
//! | Tool | In the bar |
//! |---|---|
//! | Select, Lasso | the bounding box, flips, making one shape of several |
//! | Convert Node | what a click makes, and whether the handles stay |
//! | the pens | the kind of curves, drawing a stroke, the thickness of the selected stroke or the next |
//! | Pencil | smoothing of the line just drawn, thickness as with the pens |
//! | Stroke Thickness | at the node or the whole stroke, and which edges |
//! | Pixel | the grid of the font |
//! | Rectangle, Ellipse | which of them, and the size a click makes |
//! | Knife, Eraser | what a cut does; size and form |
//! | Rotate, Scale | the angle or the factor, and applying it |
//! | Measure | what is measured, and at which height |
//! | Note | the kind of note, showing them, deleting all |
//! | Hint | the format, the hint, hinting by itself |
//! | Curve Interpolation | the axis, and the point on the way |

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind};
use glyphcraft_geom::grid_step;
use glyphcraft_model::curve_type::quadratic_curves;
use glyphcraft_tools::options::{Convert, Cut, Edges, Hint, Measures};
use glyphcraft_tools::pencil::node_json;
use glyphcraft_tools::rapid::RapidMode;
use glyphcraft_tools::spiro::Spiro;
use glyphcraft_tools::tt_instructor::TtDirection;
use glyphcraft_tools::{Modifiers, ToolOptions};
use serde_json::{Value, json};

use super::is_between;
use super::options::{Hints, NOTES};
use crate::app::Msg;
use crate::app::catalog::SELECT_TOOL;
use crate::app::models::palette::{StrokeModel, TransformModel};
use crate::app::targets::no_drawing;
use crate::app::tongue::Tongue;
use crate::canvas::{hinting, hoi};
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::edit::bar::{self, act, build, builder, grid, icon, icons, label, line, number, option, set, shown};
use crate::places::kit::panel::{Button, Choice, IconButton, List, Number, Segment, Slider, Turn, follow};
use crate::places::kit::{Icon, way};
use crate::places::properties::arrange;
use crate::places::properties::hand::Hand;
use crate::places::shared::axis_names;
use crate::places::shared::turned;
use crate::shell::every_master::{self, EveryMasterWords};

craft::ui::words! {
    pub struct ToolBarWords {
        bbox: "glyphcraftToolBar.boundingBox" = "Show Bounding Box";
        flip_across: "glyphcraftToolBar.flipHorizontal" = "Flip Horizontal";
        flip_down: "glyphcraftToolBar.flipVertical" = "Flip Vertical";
        union: "glyphcraftToolBar.union" = "Unite";
        subtract: "glyphcraftToolBar.subtract" = "Subtract";
        intersect: "glyphcraftToolBar.intersect" = "Intersect";
        exclude: "glyphcraftToolBar.exclude" = "Exclude";
        smooth_node: "glyphcraftToolBar.smoothNode" = "Smooth node";
        corner_node: "glyphcraftToolBar.cornerNode" = "Corner node";
        /// Rapid Pen and Spiro Pen: a node between a line and a curve, and a smooth node that lets the curve bend faster.
        line_curve: "glyphcraftToolBar.lineThenCurve" = "Line then curve";
        curve_line: "glyphcraftToolBar.curveThenLine" = "Curve then line";
        loose: "glyphcraftToolBar.looseCurve" = "Loose curve";
        curve: "glyphcraftToolBar.curveNode" = "Curve";
        corner: "glyphcraftToolBar.corner" = "Corner";
        keep_shape: "glyphcraftToolBar.keepShape" = "Keep Curve Shape";
        cubic: "glyphcraftToolBar.cubic" = "Cubic curves";
        quadratic: "glyphcraftToolBar.quadratic" = "Quadratic curves";
        as_stroke: "glyphcraftToolBar.asStroke" = "Draw as Stroke";
        thickness: "glyphcraftToolBar.thickness" = "Stroke thickness";
        smoothing: "glyphcraftToolBar.smoothing" = "Smoothing";
        at_node: "glyphcraftToolBar.atNode" = "At Node";
        whole: "glyphcraftToolBar.wholeStroke" = "Whole Stroke";
        left_side: "glyphcraftToolBar.leftSide" = "Left side";
        both_sides: "glyphcraftToolBar.bothSides" = "Both sides";
        right_side: "glyphcraftToolBar.rightSide" = "Right side";
        pixel: "glyphcraftToolBar.pixelSize" = "Pixel size";
        square_pixel: "glyphcraftToolBar.squarePixel" = "Square pixel";
        round_pixel: "glyphcraftToolBar.roundPixel" = "Round pixel";
        rectangle: "glyphcraftToolBar.rectangle" = "Rectangle";
        ellipse: "glyphcraftToolBar.ellipse" = "Ellipse";
        width: "glyphcraftToolBar.width" = "Width";
        height: "glyphcraftToolBar.height" = "Height";
        radius: "glyphcraftToolBar.radius" = "Corner radius";
        cut_shape: "glyphcraftToolBar.cutShape" = "Cut Shape";
        open_path: "glyphcraftToolBar.openPath" = "Open Path";
        add_nodes: "glyphcraftToolBar.addNodes" = "Add Nodes";
        eraser: "glyphcraftToolBar.eraserSize" = "Eraser size";
        round_eraser: "glyphcraftToolBar.roundEraser" = "Round eraser";
        square_eraser: "glyphcraftToolBar.squareEraser" = "Square eraser";
        angle: "glyphcraftToolBar.angle" = "Angle";
        turn_left: "glyphcraftToolBar.rotateCounterclockwise" = "Rotate Counterclockwise";
        turn_right: "glyphcraftToolBar.rotateClockwise" = "Rotate Clockwise";
        scale: "glyphcraftToolBar.scale" = "Scale";
        smaller: "glyphcraftToolBar.scaleDown" = "Scale Down";
        larger: "glyphcraftToolBar.scaleUp" = "Scale Up";
        copy: "glyphcraftToolBar.transformCopy" = "Transform Copy";
        along: "glyphcraftToolBar.measureLine" = "Measure Along Line";
        stems: "glyphcraftToolBar.measureStems" = "Measure Stems";
        sides: "glyphcraftToolBar.measureSides" = "Measure Sidebearings";
        show_notes: "glyphcraftToolBar.showNotes" = "Show notes";
        delete_notes: "glyphcraftToolBar.deleteNotes" = "Delete All Notes";
        /// Names of formats.
        postscript: "glyphcraftToolBar.postscript" = "PostScript";
        truetype: "glyphcraftToolBar.truetype" = "TrueType";
        lying: "glyphcraftToolBar.horizontalStem" = "Horizontal stem";
        standing: "glyphcraftToolBar.verticalStem" = "Vertical stem";
        ghost: "glyphcraftToolBar.ghostHint" = "Ghost hint";
        /// The direction in which TrueType instructions move points.
        across: "glyphcraftToolBar.horizontal" = "Horizontal";
        down: "glyphcraftToolBar.vertical" = "Vertical";
        snap: "glyphcraftToolBar.snap" = "Snap";
        stem: "glyphcraftToolBar.stem" = "Stem";
        shift: "glyphcraftToolBar.shift" = "Shift";
        between: "glyphcraftToolBar.interpolate" = "Interpolate";
        delta: "glyphcraftToolBar.delta" = "Delta";
        hint_all: "glyphcraftToolBar.hintAutomatically" = "Hint Automatically";
        axis: "glyphcraftToolBar.axis" = "Axis";
        add_point: "glyphcraftToolBar.addCurvePoint" = "Add Curve Point";
        delete_point: "glyphcraftToolBar.deleteCurvePoint" = "Delete Curve Point";
    }
}

/// The widths of the fields.
const FIELD: f32 = 76.0;
const COMMON: f32 = 90.0;
const LONG: f32 = 120.0;
/// The largest grid a font takes, and the largest angle and factor.
const MAX_GRID: f64 = 10_000.0;
const MAX_ANGLE: f64 = 3600.0;
const MAX_SCALE: f64 = 10_000.0;

/// What a bar asks its tool for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// The tool behind another button of the rail.
    Button(&'static str),
    Hints(Hints),
}

/// The bar of the tool behind `button`, which works on `canvas`; `hints` is the format one hints in.
pub fn show(ui: &mut Ui, button: &str, hints: Hints, canvas: &Canvas, cx: &mut PlaceCx<'_>) -> Option<Pick> {
    let all = Env::of(ui).words::<ToolBarWords>();
    let words = &*all;
    match button {
        "select" | "lasso" => select(ui, cx, words),
        "convert" => convert(ui, cx, words),
        "pen" => pens(ui, canvas, cx, words),
        "rapid" => {
            rapid(ui, cx, words);
            pens(ui, canvas, cx, words);
        }
        "spiro" => {
            spiro(ui, cx, words);
            pens(ui, canvas, cx, words);
        }
        "pencil" => pencil(ui, canvas, cx, words),
        "thickness" => thickness(ui, cx, words),
        "pixel" => pixel(ui, cx, words),
        "shapes" | "oval" => return shapes(ui, button, cx, words),
        "knife" => knife(ui, cx, words),
        "eraser" => eraser(ui, cx, words),
        "rotate" => rotate(ui, cx, words),
        "scale" => scale(ui, cx, words),
        "measure" => measure(ui, cx, words),
        "note" => notes(ui, cx, words),
        "hint" => return hint(ui, hints, cx, words),
        "interpolate" => interpolate(ui, cx, words),
        _ => {}
    }
    None
}

/// Why nothing can be changed here: the weight one holds has no drawing of its own.
fn why_off(ui: &Ui, cx: &PlaceCx<'_>) -> Option<String> {
    let weight = cx.view.weight().filter(|_| is_between(cx))?;
    Some(Tongue::of(ui).message(&no_drawing(&weight.name)).into_owned())
}

/// Transforms what is selected, or the whole layer, by the command `id`.
fn transform(cx: &mut PlaceCx<'_>, id: &str, extra: Value) {
    let message = transformation(cx, id, extra);
    act(cx, message);
}

/// The message that does so.
fn transformation(cx: &mut PlaceCx<'_>, id: &str, mut extra: Value) -> Option<Msg> {
    let model: &TransformModel = &cx.old_window().models.palette.transform;
    let origin: Value = serde_json::from_str(&model.origin).unwrap_or(Value::Null);
    if let Some(extra) = extra.as_object_mut() {
        extra.insert("origin".into(), origin);
    }
    model.targets.as_ref().map(|targets| targets.run(id, extra))
}

/// `buttons`, which name sides of the drawing, in the order the bar takes them so that they stand from the left in every
/// language.
fn from_the_left<T>(mut buttons: [T; 2]) -> [T; 2] {
    if way::from_right() {
        buttons.reverse();
    }
    buttons
}

fn select(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let on = shown(cx, "view.showBoundingBox");
    if icon(ui, IconButton::new(Icon::Bbox, words.bbox.as_str()).key("Ctrl Alt Shift B").on(on)) {
        cx.run("view.showBoundingBox", json!({ "on": !on }));
    }
    line(ui);
    let why = why_off(ui, cx);
    let model = &cx.old_window().models.palette.transform;
    let (none, one) = (model.targets.is_none(), model.boolean.is_none());
    let only = every_master::at_hand(cx.old_window())
        .map(|(_, name)| craft::i18n::fmt(Env::of(ui).words::<EveryMasterWords>().only_in.as_str(), &[("master", name.as_str())]));
    for (sign, name, id) in from_the_left([
        (Icon::MirrorAcross, words.flip_across.as_str(), "transform.mirrorHorizontal"),
        (Icon::MirrorDown, words.flip_down.as_str(), "transform.mirrorVertical"),
    ]) {
        if let Some(reach) = builder(ui, IconButton::new(sign, name).off(none).off_for(why.as_deref()), only.as_deref()) {
            // Selected corner components flip where they are.
            let corners = cx.old_window().models.palette.transform.corners.as_ref().map(|corners| Msg::run(id, corners.with(json!({}))));
            let message = corners.or_else(|| transformation(cx, id, json!({})));
            build(cx, message, reach);
        }
    }
    line(ui);
    for (sign, name, id) in [
        (Icon::Unite, words.union.as_str(), "transform.booleanUnion"),
        (Icon::Subtract, words.subtract.as_str(), "transform.booleanSubtract"),
        (Icon::Intersect, words.intersect.as_str(), "transform.booleanIntersect"),
        (Icon::Exclude, words.exclude.as_str(), "transform.booleanExclude"),
    ] {
        if let Some(reach) = builder(ui, IconButton::new(sign, name).off(one).off_for(why.as_deref()), only.as_deref()) {
            let message = cx.old_window().models.palette.transform.boolean.as_ref().map(|targets| targets.run(id, json!({})));
            build(cx, message, reach);
        }
    }
}

fn convert(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = bar::options(cx);
    let kinds = [
        Segment::icon(Convert::Smooth, Icon::NodeSmooth, words.smooth_node.as_str()),
        Segment::icon(Convert::Corner, Icon::NodeCorner, words.corner_node.as_str()),
    ];
    if let Some(to) = icons(ui, Some(now.convert), &kinds) {
        set(cx, "convert", json!(to));
    }
    if icon(ui, IconButton::new(Icon::Curvature, words.keep_shape.as_str()).on(now.keep_shape)) {
        set(cx, "keepShape", json!(!now.keep_shape));
    }
}

/// Whether what one draws now gets quadratic curves: as chosen, else as the layer has them, else as the font does.
fn draws_quadratic(cx: &mut PlaceCx<'_>, options: &ToolOptions) -> bool {
    let of_layer = |cx: &mut PlaceCx<'_>| quadratic_curves(&cx.old_window().models.canvas.glyph.as_ref()?.layer.shapes);
    options.quadratic.or_else(|| of_layer(cx)).unwrap_or_else(|| cx.view.doc.font.draws_quadratic())
}

/// The keys that are down, as the tools read them.
fn held(ui: &Ui) -> Modifiers {
    let now = ui.input(|i| i.modifiers);
    Modifiers { shift: now.shift, alt: now.alt, cmd: now.command, ctrl: false }
}

/// The node a click adds. While a key is held the bar shows the kind it gives.
fn rapid(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let kinds = [
        Segment::icon(RapidMode::Curve, Icon::NodeSmooth, words.curve.as_str()),
        Segment::icon(RapidMode::Corner, Icon::NodeCorner, words.corner.as_str()).key("Alt"),
        Segment::icon(RapidMode::Tangent, Icon::NodeLineCurve, words.line_curve.as_str()).key("Ctrl Alt"),
    ];
    let now = bar::options(cx).rapid.held(held(ui));
    if let Some(to) = icons(ui, Some(now), &kinds) {
        set(cx, "rapid", json!(to));
    }
    line(ui);
}

/// As for [`rapid`].
fn spiro(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let kinds = [
        Segment::icon(Spiro::Smooth, Icon::NodeSmooth, words.curve.as_str()),
        Segment::icon(Spiro::Loose, Icon::NodeLoose, words.loose.as_str()).key("Shift"),
        Segment::icon(Spiro::Corner, Icon::NodeCorner, words.corner.as_str()).key("Alt"),
        Segment::icon(Spiro::CurveLine, Icon::NodeCurveLine, words.curve_line.as_str()).key("Ctrl"),
        Segment::icon(Spiro::LineCurve, Icon::NodeLineCurve, words.line_curve.as_str()).key("Ctrl Shift"),
    ];
    let now = bar::options(cx).spiro.held(held(ui));
    if let Some(to) = icons(ui, Some(now), &kinds) {
        set(cx, "spiro", json!(to));
    }
    line(ui);
}

fn pens(ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = bar::options(cx);
    let quadratic = draws_quadratic(cx, &now);
    let kinds = [Segment::icon(false, Icon::Cubic, words.cubic.as_str()), Segment::icon(true, Icon::Quadratic, words.quadratic.as_str())];
    if let Some(to) = icons(ui, Some(quadratic), &kinds) {
        set(cx, "quadratic", json!(to));
    }
    line(ui);
    if icon(ui, IconButton::new(Icon::AsStroke, words.as_stroke.as_str()).on(now.as_stroke)) {
        set(cx, "asStroke", json!(!now.as_stroke));
    }
    let selected = Line::of(canvas, cx);
    stroke_width(ui, cx, words, selected.as_ref(), *ToolOptions::STROKE.start(), !now.as_stroke, |options| &mut options.stroke);
}

/// A path by its font, glyph, drawing and place among the shapes.
type Which = (u64, String, String, usize);

/// The one path that is selected.
struct Line {
    hand: Hand,
    shape: usize,
}

impl Line {
    fn of(canvas: &Canvas, cx: &mut PlaceCx<'_>) -> Option<Line> {
        let hand = Hand::of(Some(canvas), cx)?;
        match arrange::paths(&hand)?.as_slice() {
            [shape] if hand.path(*shape).is_some_and(|path| !path.info.locked) => Some(Line { shape: *shape, hand }),
            _ => None,
        }
    }

    /// The smoothing it was drawn with, while nobody has touched its nodes.
    fn smoothing(&self, cx: &mut PlaceCx<'_>) -> Option<f64> {
        let settings = &self.hand.font().info.settings;
        let step = grid_step(settings.grid_length.unwrap_or(1.0), settings.grid_sub_division.unwrap_or(1.0));
        cx.old_window().tools.toolbox.drawn()?.smoothing_of(self.hand.path(self.shape)?, step)
    }

    /// `id` with `extra` for this path.
    fn command(&self, id: &str, mut extra: Value) -> CommandRef {
        if let Some(extra) = extra.as_object_mut() {
            extra.insert("shapes".into(), json!([self.shape]));
        }
        CommandRef::with_params(id, self.hand.own(&extra))
    }

    /// Which path it is: a value that is dragged stays with the one it began on.
    fn which(&self, cx: &PlaceCx<'_>) -> Which {
        (cx.view.doc.id, self.hand.glyph.clone(), self.hand.layer_id.clone(), self.shape)
    }

    /// Its nodes with `smoothing`, from the positions of the hand.
    fn drawn_again(&self, cx: &mut PlaceCx<'_>, smoothing: f64) -> Option<CommandRef> {
        let app = cx.old_window();
        let quadratic = app.tools.options.quadratic;
        let nodes: Vec<Value> = app.tools.toolbox.drawn()?.draw(smoothing)?.iter().map(node_json).collect();
        let mut extra = json!({ "nodes": nodes });
        if let (Some(quadratic), Some(extra)) = (quadratic, extra.as_object_mut()) {
            extra.insert("curve".into(), json!(if quadratic { "quadratic" } else { "cubic" }));
        }
        Some(self.command("path.setNodes", extra))
    }
}

/// Smoothing changes the line that was just drawn, from the positions of the hand, and holds for the next line too.
fn pencil(ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let selected = Line::of(canvas, cx);
    // While a value is dragged, the font shows what the last one gave.
    let held = cx.slot.with("pencil smooths");
    let began: Option<Which> = ui.data(|d| d.get_temp(held)).filter(|_| cx.changing());
    let going = began.is_some();
    let smoothed = selected.as_ref().and_then(|line| line.smoothing(cx));
    if let Some(smoothing) = smoothed {
        cx.old_window().tools.options.smoothing = smoothing;
    }
    let now = bar::options(cx).smoothing;
    label(ui, words.smoothing.as_str());
    let field = Number::new(words.smoothing.as_str(), Some(now)).unit("%").decimals(0).range(0.0..=100.0);
    let track = bar::room(ui, LONG);
    let slid = Slider::new(field.clone()).track(ui, track);
    let turn = number(ui, field, FIELD).or(slid);
    if let Some(turn) = turn {
        let value = turned::value(ui, cx.slot.with(("tool option", "smoothing")), now, turn);
        if let Some(value) = value {
            cx.old_window().tools.options.smoothing = value;
        }
        let on = |line: &&Line| began.as_ref().map_or_else(|| smoothed.is_some(), |began| *began == line.which(cx));
        if let Some(line) = selected.as_ref().filter(on) {
            keep_dragged(ui, held, line.which(cx), matches!(turn, Turn::Begin | Turn::To(_)));
            match value.and_then(|value| line.drawn_again(cx, value)) {
                Some(command) => follow(cx, ToolBarWords::english().smoothing.as_str(), turn, |_| command.clone()),
                None if matches!(turn, Turn::Begin) => cx.begin(ToolBarWords::english().smoothing.as_str()),
                None if matches!(turn, Turn::Done(_)) => cx.commit(),
                None => {}
            }
        } else if going {
            end_dragged(cx, &turn);
        }
    }
    line(ui);
    stroke_width(ui, cx, words, selected.as_ref(), 0.0, false, |options| &mut options.pencil_stroke);
}

/// Ends a drag whose path is selected no longer: what was dragged stays as it is, or is given up.
fn end_dragged<T>(cx: &mut PlaceCx<'_>, turn: &Turn<T>) {
    match turn {
        Turn::Done(_) => cx.commit(),
        Turn::Back => cx.cancel(),
        _ => {}
    }
}

/// Remembers the path a value is dragged on, and forgets it with the drag.
fn keep_dragged(ui: &Ui, held: egui::Id, which: Which, dragged: bool) {
    ui.data_mut(|d| match dragged {
        true => {
            d.insert_temp(held, which);
        }
        false => d.remove::<Which>(held),
    });
}

/// The field for the thickness of a stroke, from `least` on: that of the selected path when it has one, and always `next`, the
/// one for the next line. Without a stroke there it is `off` when the tool draws none.
fn stroke_width(
    ui: &mut Ui,
    cx: &mut PlaceCx<'_>,
    words: &ToolBarWords,
    selected: Option<&Line>,
    least: f64,
    off: bool,
    next: fn(&mut ToolOptions) -> &mut f64,
) {
    let name = words.thickness.as_str();
    let stroke = StrokeModel::clone(&cx.old_window().models.palette.stroke);
    // In a full-color layer the thickness stands with the color of the stroke.
    let selected = selected.filter(|line| line.hand.layer().and_then(kinds::kind) != Some(ColorLayerKind::FullColor));
    let thick = stroke.width.filter(|_| stroke.stroked && selected.is_some());
    // A value dragged to 0 takes the stroke away until it is dragged on.
    let held = cx.slot.with("stroke of the selected path");
    let began: Option<Which> = ui.data(|d| d.get_temp(held)).filter(|_| cx.changing());
    let going = began.is_some();
    let now = match thick {
        Some(width) => {
            *next(&mut cx.old_window().tools.options) = width;
            width
        }
        None => *next(&mut cx.old_window().tools.options),
    };
    let on = thick.is_some() || going;
    let field = Number::new(name, Some(now)).icon(Icon::StrokeWidth).range(least..=*ToolOptions::STROKE.end()).off(off && !on);
    let Some(turn) = number(ui, field, FIELD) else { return };
    if let Some(value) = turned::value(ui, cx.slot.with(("tool option", "thickness")), now, turn) {
        *next(&mut cx.old_window().tools.options) = value;
    }
    let dragged = |line: &&Line| on && began.as_ref().is_none_or(|began| *began == line.which(cx));
    if let Some(line) = selected.filter(dragged) {
        keep_dragged(ui, held, line.which(cx), matches!(turn, Turn::Begin | Turn::To(_)));
        let width = |to: f64| if to > 0.0 { json!(to) } else { Value::Null };
        follow(cx, ToolBarWords::english().thickness.as_str(), turn, |to| line.command("path.setStroke", json!({ "width": width(to) })));
    } else if going {
        end_dragged(cx, &turn);
    }
}

fn thickness(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = bar::options(cx);
    // Shift takes the whole path for one drag.
    let reach = [(false, words.at_node.as_str(), ""), (true, words.whole.as_str(), "Shift")];
    if let Some(to) = bar::words(ui, Some(now.whole_stroke), &reach) {
        set(cx, "wholeStroke", json!(to));
    }
    line(ui);
    let edges = [
        Segment::icon(Edges::Left, Icon::StrokeLeft, words.left_side.as_str()),
        Segment::icon(Edges::Both, Icon::StrokeCenter, words.both_sides.as_str()),
        Segment::icon(Edges::Right, Icon::StrokeRight, words.right_side.as_str()),
    ];
    // The left side is the left segment in every language.
    if let Some(to) = way::as_it_is(|| icons(ui, Some(now.edges), &edges)) {
        set(cx, "edges", json!(to));
    }
}

/// A pixel is as large as a step of the font's grid.
fn pixel(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let name = words.pixel.as_str();
    let field = Number::new(name, Some(grid(cx)).filter(|size| *size > 0.0)).icon(Icon::Pixel).range(1.0..=MAX_GRID);
    if let Some(turn) = number(ui, field.common(&[20.0, 25.0, 50.0, 100.0]), COMMON) {
        follow(cx, ToolBarWords::english().pixel.as_str(), turn, |to| CommandRef::with_params("font.settings.set", json!({ "gridSpacing": to })));
    }
    let forms = [Segment::icon(false, Icon::TipSquare, words.square_pixel.as_str()), Segment::icon(true, Icon::TipRound, words.round_pixel.as_str())];
    if let Some(to) = icons(ui, Some(bar::options(cx).pixel_round), &forms) {
        set(cx, "pixelRound", json!(to));
    }
}

fn shapes(ui: &mut Ui, button: &str, cx: &mut PlaceCx<'_>, words: &ToolBarWords) -> Option<Pick> {
    let forms = [Segment::icon("shapes", Icon::Rectangle, words.rectangle.as_str()), Segment::icon("oval", Icon::Oval, words.ellipse.as_str())];
    let now = if button == "oval" { "oval" } else { "shapes" };
    let other = icons(ui, Some(now), &forms);
    line(ui);
    let set = bar::options(cx);
    let wide = Number::new(words.width.as_str(), Some(set.shape_width)).letter("W").range(ToolOptions::SHAPE);
    option(ui, cx, "shapeWidth", wide, set.shape_width, FIELD);
    let high = Number::new(words.height.as_str(), Some(set.shape_height)).letter("H").range(ToolOptions::SHAPE);
    option(ui, cx, "shapeHeight", high, set.shape_height, FIELD);
    let round = Number::new(words.radius.as_str(), Some(set.shape_radius)).icon(Icon::Round).range(ToolOptions::RADIUS);
    option(ui, cx, "shapeRadius", round.off(now == "oval"), set.shape_radius, FIELD);
    other.map(Pick::Button)
}

fn knife(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = bar::options(cx).cut;
    let cuts = [
        Segment::icon(Cut::Shape, Icon::CutShape, words.cut_shape.as_str()),
        Segment::icon(Cut::Open, Icon::OpenPath, words.open_path.as_str()),
        Segment::icon(Cut::Nodes, Icon::NodeAdd, words.add_nodes.as_str()),
    ];
    if let Some(to) = icons(ui, Some(now), &cuts) {
        set(cx, "cut", json!(to));
    }
}

fn eraser(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = bar::options(cx);
    let field = Number::new(words.eraser.as_str(), Some(now.eraser)).icon(Icon::Diameter).range(ToolOptions::ERASER);
    option(ui, cx, "eraser", field.common(&[10.0, 20.0, 40.0, 80.0, 160.0]), now.eraser, COMMON);
    let forms =
        [Segment::icon(false, Icon::TipRound, words.round_eraser.as_str()), Segment::icon(true, Icon::TipSquare, words.square_eraser.as_str())];
    if let Some(to) = icons(ui, Some(now.eraser_square), &forms) {
        set(cx, "eraserSquare", json!(to));
    }
}

/// A field for a value of the section Transformations, which the engine keeps.
fn setting(ui: &mut Ui, cx: &mut PlaceCx<'_>, field: Number<'_>, now: f64, params: impl Fn(f64) -> Value) {
    let turn = number(ui, field, COMMON);
    if let Some(to) = turn.and_then(|turn| turned::value(ui, cx.slot.with("transform setting"), now, turn)) {
        cx.run("transform.setSettings", params(to));
    }
}

/// Whether the buttons here and a drag with the tool transform a copy.
fn copy_switch(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    line(ui);
    let on = bar::options(cx).transform_copy;
    if icon(ui, IconButton::new(Icon::Copy, words.copy.as_str()).on(on)) {
        set(cx, "transformCopy", json!(!on));
    }
}

fn rotate(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let why = why_off(ui, cx);
    let model = &cx.old_window().models.palette.transform;
    let (angle, none) = (model.rotate, model.targets.is_none());
    let copy = bar::options(cx).transform_copy;
    let field = Number::new(words.angle.as_str(), Some(angle)).icon(Icon::Angle).unit("°").range(-MAX_ANGLE..=MAX_ANGLE);
    setting(ui, cx, field.common(&[15.0, 30.0, 45.0, 90.0]), angle, |to| json!({ "rotate": to }));
    for (sign, name, id) in from_the_left([
        (Icon::RotateCcw, words.turn_left.as_str(), "transform.rotateCounterclockwise"),
        (Icon::RotateCw, words.turn_right.as_str(), "transform.rotateClockwise"),
    ]) {
        if icon(ui, IconButton::new(sign, name).off(none).off_for(why.as_deref())) {
            transform(cx, id, json!({ "angle": angle, "copy": copy }));
        }
    }
    copy_switch(ui, cx, words);
}

fn scale(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let why = why_off(ui, cx);
    let model = &cx.old_window().models.palette.transform;
    let ([by, _], none) = (model.scale, model.targets.is_none());
    let copy = bar::options(cx).transform_copy;
    let field = Number::new(words.scale.as_str(), Some(by)).icon(Icon::Scale).unit("%").range(1.0..=MAX_SCALE);
    setting(ui, cx, field.common(&[50.0, 75.0, 90.0, 110.0, 150.0]), by, |to| json!({ "scaleX": to, "scaleY": to }));
    // Below 100 % the factor itself makes things smaller, and its reverse larger.
    let (smaller, larger) = if by < 100.0 { ("transform.scale", "transform.reverseScale") } else { ("transform.reverseScale", "transform.scale") };
    for (sign, name, id) in [(Icon::ScaleDown, words.smaller.as_str(), smaller), (Icon::ScaleUp, words.larger.as_str(), larger)] {
        if icon(ui, IconButton::new(sign, name).off(none).off_for(why.as_deref())) {
            transform(cx, id, json!({ "x": by, "y": by, "copy": copy }));
        }
    }
    copy_switch(ui, cx, words);
}

fn measure(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = bar::options(cx);
    let ways = [
        Segment::icon(Measures::Line, Icon::Ruler, words.along.as_str()),
        Segment::icon(Measures::Stems, Icon::Stems, words.stems.as_str()),
        Segment::icon(Measures::Sides, Icon::Sides, words.sides.as_str()),
    ];
    if let Some(to) = icons(ui, Some(now.measure), &ways) {
        set(cx, "measure", json!(to));
    }
    line(ui);
    let field = Number::new(words.height.as_str(), Some(now.measure_height)).icon(Icon::UpDown).range(ToolOptions::HEIGHT);
    option(ui, cx, "measureHeight", field.off(now.measure != Measures::Sides), now.measure_height, FIELD);
}

fn notes(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = cx.old_window().view.tool;
    let choices = Env::of(ui).words::<super::options::ChoiceWords>();
    let kinds = NOTES.map(|(tool, sign, name)| Segment::icon(tool, sign, name(&choices)));
    if let Some(tool) = icons(ui, Some(now), &kinds) {
        cx.run(SELECT_TOOL, json!({ "tool": tool }));
    }
    line(ui);
    let on = shown(cx, "view.showAnnotations");
    if icon(ui, IconButton::new(Icon::Seen, words.show_notes.as_str()).on(on)) {
        cx.run("view.showAnnotations", json!({ "on": !on }));
    }
    let app = cx.old_window();
    let side = if app.view.edits_background() { "background" } else { "foreground" };
    let all = app.models.canvas.glyph.as_ref().filter(|glyph| !glyph.layer.info.annotations.is_empty()).map(|glyph| {
        let every: Vec<usize> = (0..glyph.layer.info.annotations.len()).collect();
        json!({ "glyph": glyph.name, "layer": glyph.layer.id, "side": side, "annotations": every })
    });
    if icon(ui, IconButton::new(Icon::Trash, words.delete_notes.as_str()).off(all.is_none()))
        && let Some(all) = all
    {
        cx.edit(CommandRef::with_params("annotation.delete", all));
    }
}

fn hint(ui: &mut Ui, format: Hints, cx: &mut PlaceCx<'_>, words: &ToolBarWords) -> Option<Pick> {
    let formats = [(Hints::PostScript, words.postscript.as_str(), ""), (Hints::TrueType, words.truetype.as_str(), "")];
    let other = bar::words(ui, Some(format), &formats).map(Pick::Hints);
    line(ui);
    if format == Hints::PostScript {
        let now = bar::options(cx).hint;
        let kinds = [
            Segment::icon(Hint::Horizontal, Icon::HintV, words.lying.as_str()),
            Segment::icon(Hint::Vertical, Icon::HintH, words.standing.as_str()),
            Segment::icon(Hint::Ghost, Icon::HintGhost, words.ghost.as_str()),
        ];
        if let Some(to) = icons(ui, Some(now), &kinds) {
            set(cx, "hint", json!(to));
        }
    } else {
        instructions(ui, cx, words);
    }
    line(ui);
    if bar::button(ui, Button::new(words.hint_all.as_str())) {
        cx.fire(CommandRef::new(if format == Hints::PostScript { "hint.ps.autohintGlyph" } else { "hint.tt.autohintGlyph" }));
    }
    if format == Hints::TrueType {
        let now = f64::from(cx.old_window().view.hinting.instructor.ppm);
        let sizes = f64::from(hinting::MIN_PPM)..=f64::from(hinting::MAX_PPM);
        let field = Number::new(words.pixel.as_str(), Some(now)).unit("ppem").decimals(0).range(sizes);
        let turn = number(ui, field.common(&[11.0, 12.0, 13.0, 16.0, 24.0]), COMMON);
        if let Some(to) = turn.and_then(|turn| turned::value(ui, cx.slot.with("ppem"), now, turn)) {
            cx.run("hint.tt.setPixelSize", json!({ "ppm": to }));
        }
    }
    other
}

/// The direction of the TrueType instructions, and what the selected nodes get.
fn instructions(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    let now = cx.old_window().view.hinting.instructor.direction;
    let ways = [
        Segment::icon(TtDirection::Horizontal, Icon::Across, words.across.as_str()).key("X"),
        Segment::icon(TtDirection::Vertical, Icon::UpDown, words.down.as_str()).key("X"),
    ];
    if icons(ui, Some(now), &ways).is_some() {
        cx.fire(CommandRef::new("hint.tt.toggleDirection"));
    }
    let none = is_between(cx) || cx.old_window().view.selected().selection.is_empty();
    for (name, key, id) in [
        (words.snap.as_str(), "A", "hint.tt.snapPoint"),
        (words.stem.as_str(), "S", "hint.tt.addStemHint"),
        (words.shift.as_str(), "F", "hint.tt.shiftPoints"),
        (words.between.as_str(), "G", "hint.tt.interpolate"),
        (words.delta.as_str(), "E", "hint.tt.addDelta"),
    ] {
        if bar::button(ui, Button::new(name).key(key).off(none)) {
            cx.fire(CommandRef::new(id));
        }
    }
}

fn interpolate(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ToolBarWords) {
    label(ui, words.axis.as_str());
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let now = hoi::axis(&doc.font, &cx.old_window().view).map(str::to_string);
    let axes: Vec<Choice<String>> =
        doc.font.axes.iter().map(|axis| Choice::new(axis.tag.clone(), axis_names::called(ui, &axis.tag, &axis.name))).collect();
    let rect = bar::room(ui, LONG);
    if let Some(tag) = List::new(words.axis.as_str(), now.as_ref(), &axes).off(axes.is_empty()).show(ui, rect) {
        cx.run("hoi.selectAxis", json!({ "axis": tag }));
    }
    line(ui);
    let open = !is_between(cx);
    let point = cx.old_window().models.palette.info_box.hoi.as_ref().filter(|_| open).map(|curve| {
        let node = json!({ "glyph": curve.glyph, "layer": curve.layer, "points": [[curve.shape, curve.node]], "axis": curve.axis });
        (node, curve.kind == "linear")
    });
    let straight = point.as_ref().map(|(_, straight)| *straight);
    let add = icon(ui, IconButton::new(Icon::Plus, words.add_point.as_str()).off(straight != Some(true)));
    let delete = icon(ui, IconButton::new(Icon::Trash, words.delete_point.as_str()).off(straight != Some(false)));
    if let Some((mut node, _)) = point.filter(|_| add || delete) {
        if let Some(node) = node.as_object_mut().filter(|_| add) {
            node.insert("type".into(), json!("intermediatePoint"));
        }
        cx.edit(CommandRef::with_params(if add { "hoi.setInterpolationType" } else { "hoi.removeCurve" }, node));
    }
}
