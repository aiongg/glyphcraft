//! The ways from a part that is selected into Batch Edit: Add to Other Glyphs, for a corner shape, a stroke end or an accent,
//! and Replace, for every kind of part. The menu bar, the right click, Properties, Layers and Search all fire the two commands
//! here, and why a row is grey is decided here. The row of a component in Layers, and the form of components in Properties,
//! are about those components, whatever else is selected.
//!
//! A door changes nothing in the font. Add to Other Glyphs sends `places.go` with the step for the view of Batch Edit; Replace
//! opens the glyph picker, whose All Glyphs… does the same with the glyph that was chosen, and whose This Glyph replaces the
//! part here.

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::components::compose::is_mark;
use glyphcraft_engine::model::attach::{is_cap_name, used_glyph};
use glyphcraft_engine::model::corner::{CornerTarget, corner_hint};
use glyphcraft_engine::model::shown_metrics::SHOULDER_HEIGHT;
use glyphcraft_engine::model::{Font, Glyph, Hint, Layer, LayerSide, Path, Shape, attach, metric};
use glyphcraft_tools::attachment::{self, AttachmentKind};
use glyphcraft_tools::{Selection, side_view};
use serde_json::{Map, Value, json};

use super::commands::edit_side;
use super::kit::panel::MenuRow;
use crate::app::models::components::{caps_on_nodes, corners_on_nodes, segments_on_nodes};
use crate::app::targets::no_drawing;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg, plain_text};
use crate::canvas::text::text_mode;
use crate::canvas::tools::{edited_glyph, side};
use crate::shell::commands::{Module, UiCommand};
use crate::shell::masters::shown_layer;
use crate::shell::params::{quoted, rows, string};

#[cfg(test)]
mod tests;

/// Opens Batch Edit with the step that adds the part to other glyphs.
pub const ADD: &str = "places.addToOthers";
/// Asks for the glyph that comes in place of the part, here or in every glyph.
pub const REPLACE: &str = "places.replacePart";

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: ADD,
        label: "Add to Other Glyphs",
        menu: &["Glyph"],
        shortcut: None,
        params: "{glyph?: name, layer?: id, components?: [index], hints?: [index] (corner shapes and stroke ends, by their place among the hints of the layer)} opens the panel Batch Edit and its view with the step that adds a corner shape, a stroke end or an accent to other glyphs, at the height it has here, a corner shape on the side it has here at the x-height and the ascender and on both sides elsewhere; the font stays as it is. Without components and hints it takes the part that is selected in Edit. Refused for other parts, for several that draw with different glyphs, and while the window with panels shows",
    },
    UiCommand {
        id: REPLACE,
        label: "Replace Part",
        menu: &["Glyph"],
        shortcut: None,
        params: "{glyph?: name, layer?: id, components?: [index], hints?: [index] (corner shapes, stroke ends, segment components and brushes, by their place among the hints of the layer)} opens the glyph picker for a part: This Glyph replaces it in this glyph, All Glyphs opens the panel Batch Edit and its view with the step that replaces it everywhere; the font stays as it is until one is chosen. Without components and hints it takes the part that is selected in Edit. Parts that draw with different glyphs are only replaced in this glyph. Refused in a locked glyph, for parts of different kinds, and while the window with panels shows",
    },
];

pub const SELECT_FIRST: &str = "select nodes or a path in Edit first";
const SELECT: &str = "select a component, a corner shape or a stroke end in Edit first";
const ONE: &str = "select one part, or several that draw with the same glyph";
const KINDS: &str = "select parts of one kind, such as only components or only corner shapes";
const BACKGROUND: &str = "this works on the foreground: leave the background first";
const NO_RULE: &str = "only accents, corner shapes and stroke ends can be added to other glyphs";

craft::ui::words! {
    /// The rows of the menus of panels.
    pub struct DoorWords {
        add: "glyphcraftDoors.add" = "Add to Other Glyphs…";
        component: "glyphcraftDoors.component" = "Replace Component…";
        corner: "glyphcraftDoors.corner" = "Replace Corner Shape…";
        cap: "glyphcraftDoors.cap" = "Replace Stroke End…";
        segment: "glyphcraftDoors.segment" = "Replace Segment Component…";
        brush: "glyphcraftDoors.brush" = "Replace Brush…";
    }
}

/// What a part is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Component,
    Corner,
    Cap,
    Segment,
    Brush,
}

impl Kind {
    fn of(hint: &Hint) -> Option<Kind> {
        Some(match attachment::kind(hint)? {
            AttachmentKind::Corner => Kind::Corner,
            AttachmentKind::Cap => Kind::Cap,
            AttachmentKind::Segment => Kind::Segment,
            AttachmentKind::Brush => Kind::Brush,
        })
    }

    /// The row that replaces it, in English.
    pub fn replaces(self) -> &'static str {
        match self {
            Kind::Component => "Replace Component…",
            Kind::Corner => "Replace Corner Shape…",
            Kind::Cap => "Replace Stroke End…",
            Kind::Segment => "Replace Segment Component…",
            Kind::Brush => "Replace Brush…",
        }
    }

    /// The purpose of the glyph picker, and the parameter that lists its targets.
    fn picker(self) -> (&'static str, &'static str) {
        match self {
            Kind::Component => ("baseGlyph", "components"),
            Kind::Corner => ("cornerGlyph", "corners"),
            Kind::Cap => ("capGlyph", "caps"),
            Kind::Segment => ("segmentGlyph", "segmentComponents"),
            Kind::Brush => ("brushGlyph", "brushes"),
        }
    }
}

/// One use of a glyph as a part: what it is, the glyph, and its place among the shapes or the hints of the layer.
type Use = (Kind, String, usize);

/// One part of a drawing, or several of a kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: Kind,
    /// The glyph and the layer it stands in.
    glyph: String,
    layer: String,
    /// The glyph it draws with; `None` when they draw with different ones.
    name: Option<String>,
    /// The places among the shapes of the layer, for a component, else among its hints.
    at: Vec<usize>,
}

impl Part {
    /// The part at `components` and `hints` in the foreground of the layer `layer` of `glyph`.
    pub fn at(font: &Font, glyph: &str, layer: &str, components: &[usize], hints: &[usize]) -> Result<Part, String> {
        let there = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == layer)).ok_or(SELECT)?;
        let uses = uses_at(&there.shapes, &there.info.hints, components, hints);
        if uses.len() < components.len().saturating_add(hints.len()) {
            return Err(SELECT.into());
        }
        Part::one(glyph, layer, uses)
    }

    /// The glyph it draws with; `None` when they draw with different ones.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn one(glyph: &str, layer: &str, uses: Vec<Use>) -> Result<Part, String> {
        let (kind, name, _) = uses.first().cloned().ok_or(SELECT)?;
        if uses.iter().any(|(k, ..)| *k != kind) {
            return Err(KINDS.into());
        }
        let name = uses.iter().all(|(_, n, _)| *n == name).then_some(name);
        Ok(Part { kind, glyph: glyph.to_string(), layer: layer.to_string(), name, at: uses.into_iter().map(|(.., i)| i).collect() })
    }
}

/// The parts at the places `components` of `shapes` and `on` of `hints`; what is no part there is left out.
fn uses_at(shapes: &[Shape], hints: &[Hint], components: &[usize], on: &[usize]) -> Vec<Use> {
    let component = |i: &usize| match shapes.get(*i) {
        Some(Shape::Component(c)) => Some((Kind::Component, c.glyph.to_string(), *i)),
        _ => None,
    };
    let hung = |i: &usize| {
        let hint = hints.get(*i)?;
        Some((Kind::of(hint)?, used_glyph(hint)?.1.to_string(), *i))
    };
    components.iter().filter_map(component).chain(on.iter().filter_map(hung)).collect()
}

/// The parts among what is selected in `layer`, which is the drawing as [`side_view`] gives it for `side`: the components, and
/// what hangs on the outline, else what hangs on the selected nodes. Only the foreground has things that hang.
fn uses(layer: &Layer, side: LayerSide, selection: &Selection) -> Vec<Use> {
    let components: Vec<usize> = selection.shapes.iter().copied().collect();
    let on = if side == LayerSide::Foreground { hung(layer, selection) } else { Vec::new() };
    uses_at(&layer.shapes, &layer.info.hints, &components, &on)
}

/// The places among the hints of `layer` of what hangs on the outline and is selected, else of what hangs on the selected
/// nodes.
fn hung(layer: &Layer, selection: &Selection) -> Vec<usize> {
    let hangs = |i: &usize| layer.info.hints.get(*i).and_then(Kind::of).is_some();
    let mut on: Vec<usize> = selection.hints.iter().copied().filter(hangs).collect();
    if on.is_empty() {
        let points: Vec<(usize, usize)> = selection.points.iter().copied().collect();
        on.extend(corners_on_nodes(layer, &points));
        on.extend(caps_on_nodes(layer, &points).into_iter().map(|(i, _)| i));
        for brush in [false, true] {
            on.extend(segments_on_nodes(layer, &points, brush).into_iter().map(|(i, _)| i));
        }
    }
    on
}

/// The parts that are selected in the foreground of `layer`, as the parameters of a door name them.
pub fn held(layer: &Layer, selection: &Selection) -> Value {
    let (components, hints): (Vec<Use>, Vec<Use>) =
        uses(layer, LayerSide::Foreground, selection).into_iter().partition(|(kind, ..)| *kind == Kind::Component);
    let at = |uses: Vec<Use>| uses.into_iter().map(|(.., i)| i).collect::<Vec<usize>>();
    json!({ "components": at(components), "hints": at(hints) })
}

/// What the first part among what is selected in `layer`, the drawing as `side` shows it, is; `None` when there is none.
pub fn kind(layer: &Layer, side: LayerSide, selection: &Selection) -> Option<Kind> {
    uses(layer, side, selection).first().map(|(kind, ..)| *kind)
}

/// The part that is selected on the canvas, or why there is none a door can take.
fn selected(app: &GlyphCraftApp) -> Result<Part, String> {
    let font = app.session.font().map_err(|_| "open a font first")?;
    if app.font_view_shows() || text_mode(&app.view) {
        return Err(SELECT.into());
    }
    if let Some(weight) = app.between() {
        return Err(no_drawing(&weight));
    }
    let glyph = edited_glyph(font, &app.view).and_then(|name| font.glyph(name)).ok_or(SELECT)?;
    let layer = shown_layer(font, app.view.tab(), glyph).ok_or(SELECT)?;
    let side = side(&app.view);
    let uses = uses(&side_view(layer, side), side, &app.view.selected().selection);
    if side == LayerSide::Background && !uses.is_empty() {
        return Err(BACKGROUND.into());
    }
    Part::one(&glyph.name, &layer.id, uses)
}

/// Whether parts of different kinds are selected, which no door takes together.
pub fn mixed(app: &GlyphCraftApp) -> bool {
    selected(app).is_err_and(|why| why == KINDS)
}

/// The part `p` names; `None` when it names none.
fn named(app: &GlyphCraftApp, p: &Value) -> Result<Option<Part>, String> {
    let given = |key: &str| p.get(key).is_some_and(|v| !v.is_null());
    if !given("components") && !given("hints") {
        if given("glyph") || given("layer") {
            return Err("`glyph` and `layer` need `components` or `hints` with them".into());
        }
        return Ok(None);
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    let name = match string(p, "glyph")? {
        Some(name) => name,
        None => edited_glyph(font, &app.view).ok_or("no glyph is being edited: give `glyph`")?,
    };
    let glyph = font.glyph(name).ok_or_else(|| format!("no glyph is named `{}`", quoted(name)))?;
    let layer = match string(p, "layer")? {
        Some(id) => glyph.layers.iter().find(|l| l.id == id).ok_or_else(|| format!("the glyph has no layer `{}`", quoted(id)))?,
        None => shown_layer(font, app.view.tab(), glyph).ok_or("the glyph has no master layer")?,
    };
    let components = rows(p, "components", layer.shapes.len())?.unwrap_or_default();
    let hints = rows(p, "hints", layer.info.hints.len())?.unwrap_or_default();
    Part::at(font, name, &layer.id, &components, &hints).map(Some)
}

/// Why the door `id` can't be used on `part`.
fn lacks_for(app: &GlyphCraftApp, id: &str, part: &Part) -> Option<String> {
    let font = app.session.font().ok()?;
    if id == ADD {
        let Some(name) = part.name() else { return Some(ONE.to_string()) };
        if font.glyph(name).is_none() {
            return Some(format!("the font has no glyph {}", quoted(name)));
        }
        let added = match part.kind {
            Kind::Component => app.session.glyph_data().is_ok_and(|data| is_mark(font, &data, name)),
            // A hint can name any glyph; places are looked for by the prefix.
            Kind::Corner => name.strip_prefix("_corner.").is_some_and(|rest| !rest.is_empty()),
            Kind::Cap => is_cap_name(name),
            Kind::Segment | Kind::Brush => false,
        };
        return (!added).then(|| NO_RULE.to_string());
    }
    let glyph = font.glyph(&part.glyph)?;
    if glyph.info.locked {
        return Some("the glyph is locked: unlock it first".into());
    }
    (part.kind == Kind::Component && unlocked(glyph, part).is_empty()).then(|| "the component is locked: unlock it first".into())
}

/// The places of the components of `part` that are not locked.
fn unlocked(glyph: &Glyph, part: &Part) -> Vec<usize> {
    let shapes = glyph.layers.iter().find(|l| l.id == part.layer).map(|l| l.shapes.as_slice()).unwrap_or_default();
    part.at.iter().copied().filter(|i| matches!(shapes.get(*i), Some(Shape::Component(c)) if !c.info.locked)).collect()
}

/// Why the door `id` can't be chosen now for what is selected: the tooltip of its grey row.
pub fn lacks(app: &GlyphCraftApp, id: &str) -> Option<String> {
    let Some(places) = &app.places else { return Some("only the new window design has this".into()) };
    if app.session.font().is_err() {
        return Some("open a font first".into());
    }
    if edit_side(places).is_none() {
        return Some(SELECT.into());
    }
    match selected(app) {
        Ok(part) => lacks_for(app, id, &part),
        Err(why) => Some(why),
    }
}

/// The two rows of a part in the menu of a panel, as they stood when the panel was drawn.
#[derive(Clone, Default)]
pub struct Rows {
    kind: Kind,
    /// Why each is grey.
    add: Option<String>,
    replace: Option<String>,
}

impl Rows {
    /// The rows of `part`, or of something of `kind` that is no one part.
    pub fn of(app: &GlyphCraftApp, kind: Kind, part: &Result<Part, String>) -> Rows {
        match part {
            Ok(part) => Rows { kind: part.kind, add: lacks_for(app, ADD, part), replace: lacks_for(app, REPLACE, part) },
            Err(why) => Rows { kind, add: Some(why.clone()), replace: Some(why.clone()) },
        }
    }

    /// The rows of what is selected on `side` of a drawing: a part of the background has none that work.
    pub fn on(app: &GlyphCraftApp, side: LayerSide, kind: Kind, part: Result<Part, String>) -> Rows {
        Rows::of(app, kind, &if side == LayerSide::Background { Err(BACKGROUND.into()) } else { part })
    }

    /// The rows of the parts that are selected in the foreground of `layer`; `None` when none is.
    pub fn held(app: &GlyphCraftApp, glyph: &str, layer: &Layer, selection: &Selection) -> Option<Rows> {
        let uses = uses(layer, LayerSide::Foreground, selection);
        let kind = uses.first().map(|(kind, ..)| *kind)?;
        Some(Rows::of(app, kind, &Part::one(glyph, &layer.id, uses)))
    }

    /// Their ids are those of the commands.
    pub fn show(&self, t: &Tongue) -> [MenuRow; 2] {
        let words = t.words::<DoorWords>();
        let replace = match self.kind {
            Kind::Component => &words.component,
            Kind::Corner => &words.corner,
            Kind::Cap => &words.cap,
            Kind::Segment => &words.segment,
            Kind::Brush => &words.brush,
        };
        let why = |why: &Option<String>| why.as_deref().map(|why| plain_text::refusal(t, why, None));
        [MenuRow::new(ADD, words.add.as_str()).off_for(why(&self.add)), MenuRow::new(REPLACE, replace.as_str()).off_for(why(&self.replace))]
    }
}

/// The command that opens Batch Edit and its view with `step`.
pub fn batch_edit(step: &Value) -> CommandRef {
    CommandRef::with_params("places.go", json!({ "place": "change", "step": step }))
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let id = command.id.as_str();
    let part = match named(app, &command.params)? {
        Some(part) if app.places.is_some() => part,
        Some(_) => return Err("only the new window design has this".into()),
        None => match lacks(app, id) {
            Some(why) => return Err(why),
            None => selected(app)?,
        },
    };
    if let Some(why) = lacks_for(app, id, &part) {
        return Err(why);
    }
    let next = match id {
        ADD => batch_edit(&added(app, &part)),
        REPLACE => picker(app, &part),
        other => return Err(format!("unknown command {other}")),
    };
    app.sent.push(Msg::Shell(next));
    Ok(())
}

/// The glyph picker for `part`.
fn picker(app: &GlyphCraftApp, part: &Part) -> CommandRef {
    let (purpose, list) = part.kind.picker();
    let glyph = app.session.font().ok().and_then(|font| font.glyph(&part.glyph));
    let at = match glyph.filter(|_| part.kind == Kind::Component) {
        Some(glyph) => unlocked(glyph, part),
        None => part.at.clone(),
    };
    let mut params = Map::new();
    params.insert("purpose".into(), json!(purpose));
    params.insert("title".into(), json!(part.kind.replaces().trim_end_matches('…')));
    params.insert("glyph".into(), json!(part.glyph));
    params.insert("layer".into(), json!(part.layer));
    params.insert(list.into(), json!(at));
    CommandRef::with_params(crate::dialogs::glyph_picker::COMMAND, Value::Object(params))
}

/// The step that adds `part` to other glyphs.
fn added(app: &mut GlyphCraftApp, part: &Part) -> Value {
    if part.kind == Kind::Component {
        return json!({ "kind": "accent", "part": part.name });
    }
    let (height, side) = stands(app, part);
    let mut step = json!({ "kind": "shape", "part": part.name, "height": height, "source": part.glyph });
    if part.kind == Kind::Corner {
        super::put(&mut step, "side", side);
    }
    step
}

/// Where corner shapes or stroke ends hang.
struct Hangs {
    /// The nodes they hang on, by path and node, and the side of the stem each is on as far as the drawing tells. Only
    /// those at the height of the first count.
    nodes: Vec<((usize, usize), Option<&'static str>)>,
    /// The heights of `glyph.shapePlaces`, the one whose line is nearest first.
    heights: Vec<&'static str>,
    /// The master whose own drawing they hang in; another drawing of it has other nodes than the query looks at.
    master: Option<String>,
}

impl Hangs {
    fn of(font: &Font, part: &Part) -> Option<Hangs> {
        let glyph = font.glyph(&part.glyph)?;
        let layer = glyph.layers.iter().find(|l| l.id == part.layer)?;
        let hung: Vec<Hung> = part.at.iter().filter_map(|i| node_of(layer, layer.info.hints.get(*i)?)).collect();
        let master = font.master(&layer.master).ok()?;
        let line = |kind: &str| font.metric(master, kind).map(|v| v.pos);
        // Of lines that are equally near the first counts. A line without a value stands at 0, after the baseline.
        let mut lines = vec![
            ("baseline", Some(line(metric::BASELINE).unwrap_or(0.0))),
            ("xHeight", line(metric::X_HEIGHT)),
            ("xHeight", line(SHOULDER_HEIGHT)),
            ("capHeight", line(metric::CAP_HEIGHT)),
            ("ascender", line(metric::ASCENDER)),
            ("descender", line(metric::DESCENDER)),
        ];
        if !is_capital(glyph) {
            lines.swap(3, 4);
        }
        let nearest = |y: f64| {
            let mut near: Vec<(&'static str, f64)> = lines.iter().filter_map(|&(height, at)| Some((height, (y - at?).abs()))).collect();
            near.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut heights: Vec<&'static str> = Vec::new();
            for (height, _) in near {
                if !heights.contains(&height) {
                    heights.push(height);
                }
            }
            heights
        };
        let heights = nearest(hung.first()?.y);
        let level = hung.into_iter().filter(|one| nearest(one.y).first() == heights.first());
        let nodes = level.map(|one| (one.node, one.side)).collect();
        Some(Hangs { nodes, heights, master: layer.is_master_layer().then(|| master.id.clone()) })
    }

    /// The side of each node by `found`, an answer of `glyph.shapePlaces`, else by the drawing; `None` when no place in it
    /// stands on one of them.
    fn sides(&self, found: &Value) -> Option<Vec<&'static str>> {
        let glyphs = found.get("glyphs").and_then(Value::as_array).into_iter().flatten();
        let places: Vec<&Value> = glyphs.filter_map(|g| g.get("places").and_then(Value::as_array)).flatten().collect();
        let place = |(path, nth): (usize, usize)| {
            let node = json!([path, nth]);
            places.iter().find(|place| place.get("nodes").and_then(Value::as_array).is_some_and(|nodes| nodes.contains(&node)))
        };
        let there: Vec<_> = self.nodes.iter().map(|(node, _)| place(*node)).collect();
        if there.iter().all(Option::is_none) {
            return None;
        }
        let side = |place: &Value| match place.get("side").and_then(Value::as_str) {
            Some("left") => "left",
            Some("right") => "right",
            _ => "both",
        };
        Some(there.into_iter().zip(&self.nodes).map(|(place, (_, drawn))| place.map_or(drawn.unwrap_or("both"), |p| side(p))).collect())
    }

    /// The side of each node by the drawing.
    fn drawn(&self) -> Vec<&'static str> {
        self.nodes.iter().map(|(_, side)| side.unwrap_or("both")).collect()
    }
}

fn is_capital(glyph: &Glyph) -> bool {
    let sign = glyph.unicodes.first().and_then(|code| char::from_u32(*code));
    sign.or_else(|| glyph.name.chars().next()).is_some_and(char::is_uppercase)
}

/// The node a corner shape or a stroke end hangs on.
struct Hung {
    /// Path and node.
    node: (usize, usize),
    y: f64,
    /// `None` where the drawing doesn't tell, and for a crossing of two paths, which is no end of a stem.
    side: Option<&'static str>,
}

fn node_of(layer: &Layer, hint: &Hint) -> Option<Hung> {
    let (shape, node, crossing) = match corner_hint(hint).ok().flatten() {
        Some(corner) => match corner.target {
            CornerTarget::Node { shape, node } => (shape, node, false),
            CornerTarget::Intersection { shape, node, .. } => (shape, node, true),
        },
        None => attach::cap_hint(hint).ok().flatten().map(|cap| (cap.shape, cap.node, false))?,
    };
    let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return None };
    // A hint counts the nodes of a closed path with the start node last.
    let nth = if path.closed { node.checked_add(1)?.checked_rem(path.nodes.len())? } else { node };
    let side = if crossing { None } else { side_of(path, nth) };
    Some(Hung { node: (shape, nth), y: path.nodes.get(nth)?.y, side })
}

/// The side of its stem that the node `nth` of `path` is on. The level edge at the end of a stem leads across it, so it leads
/// to the right from the left side. `None` where no edge at the node is nearer to level than to upright.
fn side_of(path: &Path, nth: usize) -> Option<&'static str> {
    let node = path.nodes.get(nth)?;
    let last = path.nodes.len().checked_sub(1)?;
    let before = if nth > 0 { nth.checked_sub(1) } else { path.closed.then_some(last) };
    let after = if nth < last { nth.checked_add(1) } else { path.closed.then_some(0) };
    let ways = [before, after].into_iter().flatten().filter_map(|i| path.nodes.get(i)).map(|to| (to.x - node.x, to.y - node.y));
    let steep = |way: &(f64, f64)| (way.1 / way.0).abs();
    let level = ways.filter(|(x, y)| x.abs() > y.abs()).min_by(|a, b| steep(a).total_cmp(&steep(b)))?;
    Some(if level.0 > 0.0 { "left" } else { "right" })
}

/// The side of the step at `height` for shapes on `sides`: feet and capitals have a shape on both, and so has what hangs on
/// both here.
fn side_at(height: &str, sides: &[&'static str]) -> &'static str {
    match sides {
        [first, rest @ ..] if matches!(height, "xHeight" | "ascender") && rest.iter().all(|side| side == first) => *first,
        _ => "both",
    }
}

/// The height and the side `part` hangs at. The query that finds the places in other glyphs says so where it knows the place.
/// It knows none in a locked glyph, on an open path or in a drawing that is no master's: there the line nearest to the node
/// counts, and the way the outline goes from it.
fn stands(app: &mut GlyphCraftApp, part: &Part) -> (&'static str, &'static str) {
    let Some(hangs) = app.session.font().ok().and_then(|font| Hangs::of(font, part)) else { return ("baseline", "both") };
    for &height in hangs.heights.iter().filter(|_| hangs.master.is_some()) {
        let asked = json!({ "shape": part.name, "height": height, "glyphs": [part.glyph], "layer": hangs.master });
        let Ok(found) = app.session.query("glyph.shapePlaces", &asked) else { continue };
        if let Some(sides) = hangs.sides(&found) {
            return (height, side_at(height, &sides));
        }
    }
    let height = hangs.heights.first().copied().unwrap_or("baseline");
    (height, side_at(height, &hangs.drawn()))
}
