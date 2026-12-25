//! The view models of the Info box and the Palette sections (Transformations, Fit Curve, Anchor Context).
//!
//! They read the canvas's selection, which is in the state of the window and moves without the engine,
//! so [`project`] runs on every projection and skips the work while the stamp, the selection and the tool stay.

use craft::ui::contract::{PlainData, Tracked};
use glyphcraft_engine::features::marks::contextual::anchor_context;
use glyphcraft_engine::model::{ColorLabel, Font, Shape};
use glyphcraft_tools::Selection;
use serde_json::{Map, Value, json};

use super::cell_marks::label_rgb;
use super::components::{self, CapBox, ComponentBox, CornerBox, SegmentBox, SmartModel};
use super::{ProjectCx, Stamp};
use crate::app::Msg;
use crate::app::targets::{GlyphLayers, batch, chosen_glyphs};
use crate::canvas::tools::{Tools, scene, targets};
use crate::panels::widgets::{KeyState, KeyedNumber};
use crate::shell::palette::{OriginMode, fit_curve_range_of};

/// The target parameters of a command (`glyph`, `layer`, `side`, the selection's lists) as JSON object text: view
/// models hold plain data, and a view adds its own keys with [`Targets::with`].
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct Targets {
    pub json: String,
    /// The other targets, each as `json`, when the command runs once for each: several glyphs or layers are chosen.
    pub more: Vec<String>,
}

impl Targets {
    fn of(map: Map<String, Value>) -> Targets {
        Targets { json: Value::Object(map).to_string(), more: Vec::new() }
    }

    /// One set of targets per run; `None` for none.
    fn of_each(sets: Vec<Map<String, Value>>) -> Option<Targets> {
        let mut sets = sets.into_iter();
        let first = sets.next()?;
        Some(Targets { more: sets.map(|set| Value::Object(set).to_string()).collect(), ..Targets::of(first) })
    }

    /// The targets with the keys of `extra` added.
    pub fn with(&self, extra: Value) -> Value {
        Value::Object(joined(&self.json, &extra))
    }

    /// The message that runs `id` on the targets with the keys of `extra` added, as one undo step.
    pub fn run(&self, id: &str, extra: Value) -> Msg {
        match glyphcraft_engine::find_command(id).filter(|_| !self.more.is_empty()) {
            Some(spec) => Msg::Run(batch(spec, std::iter::once(&self.json).chain(&self.more).map(|set| joined(set, &extra)))),
            None => Msg::run(id, self.with(extra)),
        }
    }
}

/// The JSON object text `set` with the keys of `extra` added.
fn joined(set: &str, extra: &Value) -> Map<String, Value> {
    let mut map = match serde_json::from_str::<Value>(set) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    if let Value::Object(extra) = extra {
        map.extend(extra.clone());
    }
    map
}

/// The edited glyph's part of the Info box: name, Unicode value, metrics and kerning groups.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct GlyphBox {
    pub glyph: String,
    pub unicode: Option<u32>,
    /// The layer the setters edit.
    pub layer: String,
    /// The text runs top to bottom: the box shows T, B, O and H instead of LSB, RSB and width.
    pub vertical: bool,
    pub left: KeyedNumber,
    pub right: KeyedNumber,
    pub width: KeyedNumber,
    pub top: KeyedNumber,
    pub bottom: KeyedNumber,
    /// The vertical origin and the vertical width (height).
    pub vert_origin: KeyedNumber,
    pub vert_width: KeyedNumber,
    /// The name of the master whose metrics the layer's master takes; the fields are then read only.
    pub linked: Option<String>,
    /// The glyph's kerning groups: left, right, top, bottom.
    pub groups: [String; 4],
    /// With several glyphs selected in text mode: every glyph the setters change (`glyph` is the edited one). Empty
    /// for one glyph.
    pub glyphs: Vec<String>,
    /// The metric fields (`left`, `width`, `vertOrigin`, …) whose values differ between the selected glyphs.
    pub mixed: Vec<String>,
    /// The kerning group sides (left, right, top, bottom) whose groups differ between the selected glyphs.
    pub mixed_groups: [bool; 4],
    /// The colour labels of the glyph and of the edited layer.
    pub colors: [Option<[u8; 3]>; 2],
}

impl GlyphBox {
    /// The glyphs a setter changes: the selected glyphs, else the edited one.
    pub fn targets(&self) -> Vec<String> {
        if self.glyphs.is_empty() { vec![self.glyph.clone()] } else { self.glyphs.clone() }
    }

    /// Whether the metric field `field` shows *Multiple Values*.
    pub fn is_mixed(&self, field: &str) -> bool {
        self.mixed.iter().any(|f| f == field)
    }
}

/// What kind of selection the Info box shows.
#[derive(PlainData, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionKind {
    /// One node: X and Y.
    Node,
    /// One handle: X, Y, dX, dY and its length, measured from its node.
    Handle,
    /// Anything else: the box's X and Y at the reference point, width and height.
    #[default]
    Box,
}

/// The selection part of the Info box.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct SelectionBox {
    pub kind: SelectionKind,
    /// The reference point X and Y report and edit.
    pub reference: String,
    /// Editing the width or the height scales both.
    pub locked: bool,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// A handle's offset from its node and its length.
    pub dx: Option<f64>,
    pub dy: Option<f64>,
    pub length: Option<f64>,
    /// The distance between two selected nodes.
    pub distance: Option<f64>,
    /// Selected points and points in the layer.
    pub selected: usize,
    pub total: usize,
    /// The targets of `selection.setPosition` and of `transform.scale`.
    pub place: Targets,
    pub scale: Targets,
    /// The anchor selected alone, and the targets of `anchor.rename`.
    pub anchor: Option<String>,
    pub rename: Targets,
}

/// The Info box.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct InfoBoxModel {
    pub glyph: Option<GlyphBox>,
    /// `None` while nothing is selected.
    pub selection: Option<SelectionBox>,
    /// The first selected PostScript hint, in place of the selection part (`panels::info_box_ps_hint`).
    pub ps_hint: Option<super::hint_canvas::PsHintBox>,
    /// The TrueType Instructor's box, in place of the whole box while it is the chosen tool (`panels::info_box_tt`).
    pub tt: Option<super::hint_canvas::TtBox>,
    /// The selected component, and the selected corner, cap, segment component and brush or those on the selected nodes
    /// (`super::components`).
    pub component: Option<ComponentBox>,
    /// The position expressions of the anchor selected alone (`panels::info_box_anchor`).
    pub anchor: Option<super::component_state::AnchorBox>,
    pub corner: Option<CornerBox>,
    pub cap: Option<CapBox>,
    pub segment: Option<SegmentBox>,
    pub brush: Option<SegmentBox>,
    /// The one selected node's interpolation curve and its timing graph (`panels::info_box_hoi`).
    pub hoi: Option<super::hoi::HoiBox>,
    /// The one selected guide (`panels::info_box_guide`).
    pub guide: Option<super::guide_box::GuideBox>,
    /// The edited glyph's kerning towards its neighbours in the edit view's text (`panels::info_box_kerning`).
    pub kerning: Option<super::info_box_kerning::KernBox>,
    /// The selected placed image, in place of the selection part (`panels::info_box_image`).
    pub image: Option<super::image_box::ImageBox>,
}

/// The Transformations section: its settings and what its buttons act on.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct TransformModel {
    /// `box`, `reference`, `metrics` or `layer`.
    pub mode: String,
    pub box_point: String,
    pub metric: String,
    /// The reference point placed with the Rotate or Scale tool.
    pub point: Option<[f64; 2]>,
    pub scale: [f64; 2],
    pub scale_locked: bool,
    pub rotate: f64,
    pub slant: f64,
    /// The `origin` parameter every transform command gets, as JSON text.
    pub origin: String,
    /// The targets of the transform buttons: the selection, or the whole layer when nothing is selected; with Font View
    /// in front or a text selection, the whole layers of the glyphs chosen there. `None` without any.
    pub targets: Option<Targets>,
    /// The align buttons act on objects of the canvas: they are off when several glyphs are chosen.
    pub align: bool,
    /// Font View is in front.
    pub font_view: bool,
    /// The targets of the boolean buttons: the selected paths (a path counts when any of its nodes is selected), else
    /// every path.
    pub boolean: Option<Targets>,
    /// The selected corner components as `corners`, when there are any: the mirror buttons flip them in place
    /// (`corner.mirrorViaPalette`) and take no origin.
    pub corners: Option<Targets>,
    /// The edited glyph is of a CJK script: the layer-centre control stands in for the metric heights, and the engine
    /// puts a metrics origin at the layer's centre (`transform.originCjkLayerCenter`).
    pub cjk: bool,
}

/// The Fit Curve section.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct FitCurveModel {
    pub min: f64,
    pub max: f64,
    /// The selected curve segments; with Font View in front, the nodes last selected in the edit view in each glyph
    /// selected. `None` without any.
    pub targets: Option<Targets>,
    /// Font View is in front.
    pub font_view: bool,
    /// How many of the glyphs selected in Font View have no such nodes.
    pub skipped: usize,
    /// The mean handle length of the selected segments, in percent.
    pub percent: Option<f64>,
}

/// The Anchor Context section: the one selected anchor whose name starts with `*`.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct AnchorContextModel {
    pub anchor: Option<String>,
    pub context: String,
    pub targets: Option<Targets>,
}

/// The Stroke section: what the selected paths' strokes have in common. A value is `None` when the paths differ or
/// one has no stroke.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct StrokeModel {
    /// The targets of `path.setStroke` with the selected paths as `shapes`; `None` while no path is selected.
    pub targets: Option<Targets>,
    /// Some selected path has a stroke.
    pub stroked: bool,
    pub any_open: bool,
    pub any_closed: bool,
    pub width: Option<f64>,
    /// As stored: `None` follows the width.
    pub height: Option<f64>,
    /// Percent, −100 to 100.
    pub position: Option<f64>,
    pub join: Option<String>,
    pub cap_start: Option<String>,
    pub cap_end: Option<String>,
    pub cap_axis: Option<String>,
    pub fill: Option<bool>,
}

/// The Stroke model of the selected paths, from the `stroke` part of `selection.describe`.
fn stroke_model(described: &Value, targets: Option<Map<String, Value>>) -> StrokeModel {
    let stroke = described.get("stroke").unwrap_or(&Value::Null);
    let paths: Vec<Value> = stroke.get("paths").and_then(Value::as_array).cloned().unwrap_or_default();
    let Some(mut targets) = targets.filter(|_| !paths.is_empty()) else { return StrokeModel::default() };
    targets.remove("points");
    targets.insert("shapes".into(), Value::Array(paths));
    let flag = |key: &str| stroke.get(key).and_then(Value::as_bool).unwrap_or(false);
    let text = |key: &str| stroke.get(key).and_then(Value::as_str).map(str::to_string);
    let number = |key: &str| stroke.get(key).and_then(Value::as_f64);
    StrokeModel {
        targets: Some(Targets::of(targets)),
        stroked: flag("stroked"),
        any_open: flag("anyOpen"),
        any_closed: flag("anyClosed"),
        width: number("width"),
        height: number("height"),
        position: number("position"),
        join: text("join"),
        cap_start: text("capStart"),
        cap_end: text("capEnd"),
        cap_axis: text("capAxis"),
        fill: stroke.get("fill").and_then(Value::as_bool),
    }
}

/// What the models are projected from.
type Seen = (Stamp, Selection, Option<Vec<usize>>, bool, Vec<glyphcraft_tools::hoi::Knob>);

/// The models of the Info box and the Palette sections.
#[derive(Default)]
pub struct PaletteModels {
    /// What the models were last projected from.
    seen: Option<Seen>,
    pub info_box: Tracked<InfoBoxModel>,
    pub transform: Tracked<TransformModel>,
    pub fit_curve: Tracked<FitCurveModel>,
    pub anchor_context: Tracked<AnchorContextModel>,
    pub stroke: Tracked<StrokeModel>,
    pub smart: Tracked<SmartModel>,
}

/// Projects the Info box and Palette models when the stamp, the selection or the focus moved.
pub fn project(models: &mut PaletteModels, cx: &mut ProjectCx<'_>, tools: &Tools, stamp: Stamp) {
    // Apart from `cx`, which the projections below borrow mutably.
    let view = cx.view;
    let selected = view.selected();
    let key = (stamp, selected.selection.clone(), selected.focus.clone(), selected.image, tools.toolbox.hoi_picks().to_vec());
    if models.seen.as_ref() == Some(&key) {
        return;
    }
    models.seen = Some(key);
    let edit = Edit::read(cx);
    let described = describe(cx, edit.as_ref());
    let mut info = info_box(cx, edit.as_ref(), described.as_ref(), tools.toolbox.hoi_picks());
    if !cx.view.tabs().font_view_shows() {
        info.ps_hint = super::hint_canvas::ps_hint_box(cx, &selected.selection);
        info.tt = super::hint_canvas::tt_box(cx);
    }
    info.kerning = info.glyph.as_ref().and_then(|_| super::info_box_kerning::kern_box(cx));
    info.guide = super::guide_box::guide_box(cx);
    info.image = edit.as_ref().filter(|_| selected.image).and_then(|e| {
        let mut targets = serde_json::Map::new();
        targets.insert("glyph".into(), Value::from(e.glyph.clone()));
        targets.insert("layer".into(), Value::from(e.layer.clone()));
        if cx.view.edits_background() {
            targets.insert("side".into(), Value::from("background"));
        }
        super::image_box::image_box(cx.session, &targets, cx.view.palette.image_size_locked)
    });
    super::set(&mut models.info_box, info);
    let transform = transform(cx, edit.as_ref());
    super::set(&mut models.transform, transform);
    let fit_curve = fit_curve(cx, edit.as_ref(), tools);
    super::set(&mut models.fit_curve, fit_curve);
    super::set(&mut models.anchor_context, anchor(edit.as_ref()));
    let stroke = match (edit.as_ref(), described.as_ref()) {
        (Some(e), Some(d)) => stroke_model(d, e.targets("path.setStroke")),
        _ => StrokeModel::default(),
    };
    super::set(&mut models.stroke, stroke);
    let editing = || SmartModel { editing: edit.as_ref().map(|e| e.glyph.clone()), ..Default::default() };
    super::set(&mut models.smart, smart(cx).unwrap_or_else(editing));
}

/// What the selection gives, read once per projection.
struct Edit {
    glyph: String,
    layer: String,
    selection: Selection,
    /// Target parameters by command id.
    targets: Vec<(&'static str, Map<String, Value>)>,
    /// The selected paths: those with a selected node, or selected whole.
    paths: Vec<usize>,
    /// The selected anchor whose name starts with `*`, alone, and its context.
    contextual: Option<(String, String)>,
}

/// The commands whose targets the models need.
const TARGETED: &[&str] = &[
    "selection.describe",
    "selection.setPosition",
    "transform.scale",
    "transform.mirrorHorizontal",
    "fitCurve.applyStep",
    "anchor.setContext",
    "anchor.rename",
    "path.setStroke",
];

impl Edit {
    /// `None` without a glyph being edited: with Font View in front, the glyph behind it is not.
    fn read(cx: &ProjectCx<'_>) -> Option<Edit> {
        if cx.view.tabs().font_view_shows() {
            return None;
        }
        let font = cx.session.font().ok()?;
        let scene = scene(font, cx.session.glyph_data().ok().as_deref(), cx.view, cx.view.selected().focus.as_ref())?;
        let selection = cx.view.selected().selection.clone();
        let targets: Vec<(&'static str, Map<String, Value>)> = TARGETED
            .iter()
            .filter_map(|id| glyphcraft_engine::find_command(id).map(|spec| (*id, targets::selection_targets(&scene, &selection, spec))))
            .collect();
        let mut paths: Vec<usize> = selection.points.iter().map(|&(s, _)| s).chain(selection.shapes.iter().copied()).collect();
        paths.sort_unstable();
        paths.dedup();
        paths.retain(|&s| scene.path(s).is_some());
        let mut anchors = selection.anchors.iter();
        let contextual = match (anchors.next(), anchors.next()) {
            (Some(name), None) if name.starts_with('*') => {
                scene.layer.anchors.iter().rfind(|a| a.name == *name).map(|a| (name.clone(), anchor_context(a).unwrap_or_default().to_string()))
            }
            _ => None,
        };
        Some(Edit { glyph: scene.glyph.clone(), layer: scene.layer_id.clone(), selection, targets, paths, contextual })
    }

    fn targets(&self, id: &str) -> Option<Map<String, Value>> {
        self.targets.iter().find(|(i, _)| *i == id).map(|(_, t)| t.clone())
    }
}

/// What `selection.describe` says about the edited glyph and the selection: the glyphs of a text selection in text mode
/// make the glyph box show their shared values.
fn describe(cx: &mut ProjectCx<'_>, edit: Option<&Edit>) -> Option<Value> {
    let edit = edit?;
    let mut query = edit.targets("selection.describe")?;
    let selected = text_selection_glyphs(cx);
    if selected.len() > 1 {
        query.insert("glyphs".into(), json!(selected));
    }
    query.insert("referencePoint".into(), json!(cx.view.palette.reference_point));
    cx.session.query("selection.describe", &Value::Object(query)).ok()
}

fn info_box(cx: &mut ProjectCx<'_>, edit: Option<&Edit>, described: Option<&Value>, knobs: &[glyphcraft_tools::hoi::Knob]) -> InfoBoxModel {
    let Some(edit) = edit else { return InfoBoxModel::default() };
    let glyph = described.and_then(|d| glyph_box(d.get("glyphBox")?));
    let selection = described.and_then(|d| selection_box(cx, edit, d.get("selection")?));
    let mut b = InfoBoxModel { glyph, selection, ..Default::default() };
    // Component setters act on the foreground only.
    if let Ok(font) = cx.session.font()
        && let Some(layer) = font.glyph(&edit.glyph).and_then(|g| g.layers.iter().find(|l| l.id == edit.layer))
        && !cx.view.edits_background()
    {
        let data = cx.session.glyph_data().ok();
        b.component = components::component_box(font, data.as_deref(), &edit.glyph, layer, &edit.selection);
        b.anchor = super::component_state::anchor_box(&edit.glyph, layer, &edit.selection);
        b.corner = components::corner_box(font, &edit.glyph, layer, &edit.selection);
        b.cap = components::cap_box(font, &edit.glyph, layer, &edit.selection);
        b.segment = components::segment_box(font, &edit.glyph, layer, &edit.selection, false);
        b.brush = components::segment_box(font, &edit.glyph, layer, &edit.selection, true);
    }
    if !cx.view.edits_background() {
        b.hoi = cx.session.font().ok().and_then(|font| {
            if knobs.is_empty() {
                super::hoi::hoi_of(font, &edit.glyph, &edit.layer, &edit.selection.points)
            } else {
                super::hoi::knob_box(font, cx.view, &edit.glyph, &edit.layer, knobs)
            }
        });
    }
    b
}

/// The Smart Component controls for the selected smart components of the edited side.
fn smart(cx: &ProjectCx<'_>) -> Option<SmartModel> {
    if cx.view.tabs().font_view_shows() {
        return None;
    }
    let font = cx.session.font().ok()?;
    let scene = scene(font, cx.session.glyph_data().ok().as_deref(), cx.view, cx.view.selected().focus.as_ref())?;
    let glyph = font.glyph(&scene.glyph)?;
    let layer = glyph.layers.iter().find(|l| l.id == scene.layer_id)?;
    let shapes: Vec<usize> = cx.view.selected().selection.shapes.iter().copied().collect();
    components::smart_model(font, &scene.glyph, layer, scene.side, &shapes)
}

/// The metric field `name` of `selection.describe`'s glyph box.
fn keyed(glyph_box: &Value, name: &str) -> KeyedNumber {
    let Some(entry) = glyph_box.get("fields").and_then(|f| f.get(name)) else { return KeyedNumber::default() };
    let state = match entry.get("state").and_then(Value::as_str) {
        Some("inSync") => KeyState::InSync,
        Some("outOfSync") => KeyState::OutOfSync,
        Some("unlinked") => KeyState::Unlinked,
        Some("error") => KeyState::Error,
        Some("auto") => KeyState::Auto,
        _ => KeyState::Number,
    };
    KeyedNumber {
        value: entry.get("value").and_then(Value::as_f64).filter(|v| v.is_finite()),
        key: entry.get("key").and_then(Value::as_str).map(str::to_string),
        state,
        message: entry.get("message").and_then(Value::as_str).map(str::to_string),
    }
}

/// The glyph part of the Info box from the `glyphBox` of `selection.describe`; `None` when the engine read none.
fn glyph_box(b: &Value) -> Option<GlyphBox> {
    if b.is_null() {
        return None;
    }
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    let list = |key: &str| -> Vec<String> {
        b.get(key).and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    };
    let group = |side: &str| text(b.get("groups").and_then(|g| g.get(side))).unwrap_or_default();
    let color = |key: &str| {
        let label = b.get("colors").and_then(|c| c.get(key)).filter(|c| !c.is_null())?;
        serde_json::from_value::<ColorLabel>(label.clone()).ok().map(label_rgb)
    };
    let mixed_groups = list("mixedGroups");
    Some(GlyphBox {
        glyph: text(b.get("glyph"))?,
        unicode: b.get("unicode").and_then(Value::as_u64).and_then(|u| u32::try_from(u).ok()),
        layer: text(b.get("layer"))?,
        // The canvas lays out one glyph left to right; a vertical text layout sets this.
        vertical: false,
        left: keyed(b, "left"),
        right: keyed(b, "right"),
        width: keyed(b, "width"),
        top: keyed(b, "top"),
        bottom: keyed(b, "bottom"),
        vert_origin: keyed(b, "vertOrigin"),
        vert_width: keyed(b, "vertWidth"),
        linked: text(b.get("linked")),
        groups: ["left", "right", "top", "bottom"].map(group),
        glyphs: list("glyphs"),
        mixed: list("mixed"),
        mixed_groups: ["left", "right", "top", "bottom"].map(|side| mixed_groups.iter().any(|m| m == side)),
        colors: [color("glyph"), color("layer")],
    })
}

/// Most text items the Info box reads for the glyphs of a text selection.
const MAX_SELECTED_ITEMS: usize = 10_000;

/// The distinct glyphs of the text selection in text mode, in text order. Empty outside text mode.
fn text_selection_glyphs(cx: &ProjectCx<'_>) -> Vec<String> {
    if !crate::canvas::text::text_mode(cx.view) {
        return Vec::new();
    }
    let text = &cx.view.tab().text;
    let mut names: Vec<String> = Vec::new();
    for index in text.selection().take(MAX_SELECTED_ITEMS) {
        if let Some(name) = text.item_glyph(index)
            && !names.iter().any(|n| n == name)
        {
            names.push(name.to_string());
        }
    }
    names
}

/// The selection part of the Info box from the `selection` of `selection.describe`.
fn selection_box(cx: &ProjectCx<'_>, edit: &Edit, info: &Value) -> Option<SelectionBox> {
    let num = |key: &str| info.get(key).and_then(Value::as_f64).filter(|n| n.is_finite());
    Some(SelectionBox {
        kind: match info.get("kind").and_then(Value::as_str)? {
            "node" => SelectionKind::Node,
            "handle" => SelectionKind::Handle,
            _ => SelectionKind::Box,
        },
        reference: cx.view.palette.reference_point.clone(),
        locked: cx.view.palette.size_locked,
        x: num("x"),
        y: num("y"),
        width: num("width"),
        height: num("height"),
        dx: num("dx"),
        dy: num("dy"),
        length: num("length"),
        distance: num("distance"),
        selected: info.get("selected").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0),
        total: info.get("total").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0),
        place: Targets::of(edit.targets("selection.setPosition").unwrap_or_default()),
        scale: Targets::of(edit.targets("transform.scale").unwrap_or_default()),
        anchor: edit.selection.anchors.first().filter(|_| edit.selection.len() == 1).cloned(),
        rename: Targets::of(edit.targets("anchor.rename").unwrap_or_default()),
    })
}

fn transform(cx: &ProjectCx<'_>, edit: Option<&Edit>) -> TransformModel {
    let s = &cx.view.palette.transform;
    let mode = match s.mode {
        OriginMode::Box => "box",
        OriginMode::Reference => "reference",
        OriginMode::Metrics => "metrics",
        OriginMode::Layer => "layer",
    };
    let groups = cx.session.font().map(|font| chosen_glyphs(font, cx.view)).unwrap_or_default();
    let several = !groups.is_empty();
    // Chosen glyphs that are all locked leave nothing to change: the edited glyph does not take their place.
    let chosen = several.then(|| cx.session.font().map(|font| whole_layers(font, &groups)).unwrap_or_default());
    let first = chosen.as_ref().and_then(|sets| sets.first()?.get("glyphs")?.get(0)?.as_str().map(str::to_string));
    let cjk_glyph = first.or_else(|| edit.map(|e| e.glyph.clone()));
    let (targets, boolean) = match chosen {
        Some(sets) => (Targets::of_each(sets.clone()), Targets::of_each(sets)),
        None => {
            let targets = edit.and_then(|e| e.targets("transform.scale"));
            let boolean = edit.zip(targets.clone()).map(|(e, mut t)| {
                // What is no path takes no part, and never stops the others.
                for key in ["points", "segments", "shapes", "anchors", "guides", "annotations", "corners"] {
                    t.remove(key);
                }
                if !e.paths.is_empty() {
                    t.insert("shapes".into(), json!(e.paths));
                }
                Targets::of(t)
            });
            (targets.map(Targets::of), boolean)
        }
    };
    TransformModel {
        mode: mode.into(),
        box_point: s.box_point.clone(),
        metric: s.metric.clone(),
        point: s.point,
        scale: s.scale,
        scale_locked: s.scale_locked,
        rotate: s.rotate_angle,
        slant: s.slant_angle,
        origin: s.origin_param().to_string(),
        targets,
        align: edit.is_some() && !several,
        font_view: cx.view.tabs().font_view_shows(),
        boolean,
        corners: edit
            .filter(|_| !several)
            .and_then(|e| e.targets("transform.mirrorHorizontal"))
            .filter(|t| t.contains_key("corners"))
            .map(Targets::of),
        cjk: cjk_glyph.is_some_and(|glyph| glyphcraft_engine::cmd::transform::layer_center_origin(&*cx.session, &glyph)),
    }
}

/// The `glyphs` and `layer` of a transformation of whole layers, one set per layer; locked glyphs and glyphs without the
/// layer are left out.
fn whole_layers(font: &Font, groups: &[GlyphLayers]) -> Vec<Map<String, Value>> {
    let mut sets = Vec::new();
    for group in groups {
        let has = |name: &&String| font.glyph(name).is_some_and(|g| !g.info.locked && g.layers.iter().any(|l| l.id == group.layer));
        let glyphs: Vec<&String> = group.glyphs.iter().filter(has).collect();
        if !glyphs.is_empty() {
            let mut set = Map::new();
            set.insert("glyphs".into(), json!(glyphs));
            set.insert("layer".into(), json!(group.layer));
            sets.push(set);
        }
    }
    sets
}

/// The Fit Curve section with Font View in front: each selected glyph's remembered nodes ([`Tools::remembered`]) in its
/// layer of the current master. A glyph that is locked, or whose layer lacks one of the nodes, is skipped.
fn font_view_fit_curve(cx: &ProjectCx<'_>, tools: &Tools) -> (Option<Targets>, usize) {
    let Ok(font) = cx.session.font() else { return (None, 0) };
    let document = cx.session.active().map(|d| d.id);
    let (mut sets, mut skipped) = (Vec::new(), 0usize);
    for group in chosen_glyphs(font, cx.view) {
        for name in &group.glyphs {
            let points = font.glyph(name).filter(|g| !g.info.locked).and_then(|glyph| {
                let layer = glyph.layers.iter().find(|l| l.id == group.layer)?;
                let points = tools.remembered(document?, glyph, cx.view.selected())?;
                let there = |&(shape, node): &(usize, usize)| matches!(layer.shapes.get(shape), Some(Shape::Path(p)) if p.nodes.len() > node);
                points.iter().all(there).then_some(points)
            });
            match points {
                Some(points) => {
                    let mut set = Map::new();
                    set.insert("glyph".into(), json!(name));
                    set.insert("layer".into(), json!(group.layer));
                    set.insert("points".into(), Value::Array(points.iter().map(|&(s, n)| json!([s, n])).collect()));
                    sets.push(set);
                }
                None => skipped = skipped.saturating_add(1),
            }
        }
    }
    (Targets::of_each(sets), skipped)
}

fn fit_curve(cx: &mut ProjectCx<'_>, edit: Option<&Edit>, tools: &Tools) -> FitCurveModel {
    let [min, max] = fit_curve_range_of(cx.session, cx.view);
    if cx.view.tabs().font_view_shows() {
        let (targets, skipped) = font_view_fit_curve(cx, tools);
        return FitCurveModel { min, max, targets, font_view: true, skipped, percent: None };
    }
    let targets = edit.and_then(|e| e.targets("fitCurve.applyStep")).filter(|t| t.contains_key("points"));
    let percent = targets
        .clone()
        .and_then(|t| cx.session.query("fitCurve.getHandleLength", &Value::Object(t)).ok())
        .and_then(|r| r.get("percent").and_then(Value::as_f64))
        .filter(|p| p.is_finite());
    FitCurveModel { min, max, targets: targets.map(Targets::of), percent, ..Default::default() }
}

fn anchor(edit: Option<&Edit>) -> AnchorContextModel {
    let Some(edit) = edit else { return AnchorContextModel::default() };
    let Some((name, context)) = edit.contextual.clone() else { return AnchorContextModel::default() };
    let targets = edit.targets("anchor.setContext").map(|mut t| {
        t.remove("anchors");
        Targets::of(t)
    });
    AnchorContextModel { anchor: Some(name), context, targets }
}
