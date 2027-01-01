//! The pointer tools without a window: a [`ToolSession`] takes pointer and key events, runs the active tool on the
//! edited glyph and carries out what the tool asks against an engine [`Session`].
//!
//! It does what the canvas does with the toolbox's answer (`docs/spec/03a` § 4, `docs/decisions/0004-commands.md`):
//! a drag is `Begin`, `Preview`s, then `Commit` (one undo step) or `Cancel` (the font and the selection as they
//! were); commands run as themselves with the selection's targets filled in when they were given none; a tool's
//! `tool.select` switches the tool. Overlays and badges come back as data in the [`Report`].
//!
//! The view is the canvas's camera as the caller gives it (`view: {scale, origin, size}`): distances the tools measure
//! on screen (hit tolerance, snap distance, drag threshold) are screen points at that scale. Not part of a headless
//! session: the parallel outlines Suggest Distance draws, and text mode. Smart handles and sizes,
//! the PostScript hint marks and the interpolation knobs are in the scene as the window has them; Lock Outline, Tunni
//! lines, the bounding box, the reference point, the Instructor direction, Show Hints, the interpolation axis and the
//! snapping suggestions are [`Options`](crate::Options). Hint marks stand at the window's default lane and badge sizes, in screen points.
//!
//! After each request the session's event log gets a `tool` event when the chosen tool changed and a `selection`
//! event when the selection did ([`Session::record_host_event`]).
//!
//! The selection and path focus commands ([`commands::IDS`](crate::commands::IDS)) are the window's, not the engine's:
//! the session answers them itself, whether a tool key, a menu shortcut or `edit.command` asks.
//!
//! [`ToolSession::call`] is the JSON face the headless MCP backend and the control channel route: `edit.tool.select`,
//! `edit.tool.list`, `edit.pointer`, `edit.key`, `edit.selection` and `edit.command` (`docs/control-protocol.md`).

use glyphcraft_engine::cmd::transform::tool_origin;
use glyphcraft_engine::events::HostEvent;
use glyphcraft_engine::model::LayerSide;
use glyphcraft_engine::shortcuts::{self, Chord, Custom, Place};
use glyphcraft_engine::view_state::{OriginMode, ViewSwitches};
use glyphcraft_engine::{Session, find_command};
use glyphcraft_geom::Point;
use glyphcraft_tools::handles::Handles;
use glyphcraft_tools::hint_drag::HintLayout;
use glyphcraft_tools::toolbox::Keyboard;
use glyphcraft_tools::{
    Action, Context, Invocation, Key, KeyEvent, Modifiers, Output, Overlay, PointerEvent, PointerKind, Scene, Selection, TOOLS, ToolSettings,
    Toolbox, View, ViewChange,
};
use serde_json::{Value, json};

use crate::commands::{self, Change};
use crate::lock::{LOCKED, without_outline_edits};
use crate::marks::{ImageSizes, compat_ends, hoi_marks, ps_marks, scene_image, tt_badges};
use crate::options::Options;
use crate::selection::{KeptSelection, retain_shown, retain_valid, returned_selection, selection_targets};
use crate::smart::SmartCache;
use crate::suggest::suggest;
use crate::target::{EditTarget, SceneOptions, Target, resolve, scene, shown_scene};

/// Most pointer events one request may carry.
pub const MAX_POINTER_EVENTS: usize = 10_000;
/// Most modifier names one event may list.
const MAX_MODIFIER_NAMES: usize = 8;
/// The id of the command that makes a tool current.
const SELECT_TOOL: &str = "tool.select";
/// The Rotate and Scale tools' click: the window keeps the origin in its Palette state, a headless session in the engine's
/// tool state, whose point [`Options::reference`] follows.
const SET_ORIGIN: &str = "transform.setOrigin";
/// The tool that puts the edit view in text mode.
const TEXT_TOOL: &str = "text";
/// The tools' dialog on a Primitives click; a headless session has no dialog.
const PRIMITIVE_DIALOG: &str = "dialog.primitiveMeasurements";
/// Largest view width or height a request may give, in screen points.
const MAX_VIEW_SIZE: f64 = 1e6;
/// The size the Primitives dialog's fields open with, in font units: the window's value.
const PRIMITIVE_DEFAULT_SIZE: f64 = 100.0;
/// Distances the tools measure on screen, in screen points: the canvas's values.
const HIT_TOLERANCE: f64 = 6.0;
const SNAP_DISTANCE: f64 = 4.0;
const DRAG_THRESHOLD: f64 = 3.0;

/// Commands of the tools that act on a window: [`Report::dialog`] hands them to the caller as `{window: id, params}`.
const WINDOW_COMMANDS: [&str; 7] = [
    "anchor.editName",
    "hint.ps.selectNextHint",
    "hint.ps.selectPreviousHint",
    "component.editBaseGlyph",
    "cornerComponent.editGlyph",
    "segmentComponent.editGlyph",
    "brush.editGlyph",
];

/// What a request did: the tools' state afterwards and the errors of the commands that failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The tool that receives events now.
    pub tool: &'static str,
    /// A gesture is unfinished.
    pub busy: bool,
    /// The label of the engine interaction a drag has open.
    pub interaction: Option<String>,
    /// What is edited: the glyph, layer and side the selection belongs to.
    pub target: Option<Target>,
    pub selection: Selection,
    /// Path focus: the only shapes whose nodes can be hit and selected, when set.
    pub focus: Option<Vec<usize>>,
    /// What the active tool asks to draw, in font units.
    pub overlays: Vec<Overlay>,
    /// The view switches the tools read.
    pub options: Options,
    /// The interpolation knobs the Higher-Order Interpolation tool has picked.
    pub hoi_picks: Vec<glyphcraft_tools::hoi::Knob>,
    /// The edited side's placed image is selected, and nothing else is.
    pub image_selected: bool,
    /// The selected width point of a stroke: the shape, the node that ends its segment and its number there.
    pub width_point: Option<glyphcraft_tools::width_drag::Place>,
    /// The TrueType instructions the Instructor has selected, by index in the edited layer's list.
    pub instructions: Vec<usize>,
    /// The camera the tools measured with, and the canvas size in screen points when the caller gave one.
    pub view: View,
    pub size: Option<(f64, f64)>,
    /// With the Select All Layers tool: the layers its edits reach and the ones left alone
    /// ([`all_layers::reached`](crate::all_layers::reached)).
    pub layers: Option<Value>,
    /// What the window would show in its status bar after the request (Lock Outline refusing an edit, the layers the
    /// Select All Layers tool left alone).
    pub status: Option<String>,
    /// A dialog a tool asked for: `{id, command, params, defaults}`; the caller asks for the values and runs `command`
    /// with `params` and them. Or `{window, params}`: a command of [`WINDOW_COMMANDS`] for the caller to carry out.
    pub dialog: Option<Value>,
    pub errors: Vec<String>,
}

impl Report {
    pub fn to_json(&self) -> Value {
        json!({
            "tool": self.tool,
            "busy": self.busy,
            "interaction": self.interaction,
            "target": self.target.as_ref().map(|t| json!({"glyph": t.glyph, "layer": t.layer, "side": t.side.as_str()})),
            "selection": serde_json::to_value(&self.selection).unwrap_or(Value::Null),
            "focus": self.focus,
            "overlays": serde_json::to_value(&self.overlays).unwrap_or(Value::Null),
            "options": self.options.to_json(),
            "hoiPicks": serde_json::to_value(&self.hoi_picks).unwrap_or(Value::Null),
            "imageSelected": self.image_selected,
            "widthPoint": self.width_point.map(|(shape, node, index)| json!([shape, node, index])),
            "instructions": self.instructions,
            "layers": self.layers,
            "view": {
                "scale": self.view.scale(),
                "origin": [self.view.origin.x, self.view.origin.y],
                "size": self.size.map(|(w, h)| [w, h]),
            },
            "status": self.status,
            "dialog": self.dialog,
            "errors": self.errors,
        })
    }
}

/// The toolbox, the selection and the edit target of a headless editing session.
pub struct ToolSession {
    toolbox: Toolbox,
    edit: EditTarget,
    /// What is edited is what the showing Edit View tab edits: nothing else was asked for.
    follows_tab: bool,
    scene_options: SceneOptions,
    options: Options,
    kept: KeptSelection,
    smart: SmartCache,
    /// The selection when the running interaction began: put back when it is cancelled. `Some` while an interaction
    /// a tool began runs.
    before: Option<Selection>,
    view: View,
    /// The canvas size in screen points, when the caller gave it: Zoom to a rectangle needs it.
    size: Option<(f64, f64)>,
    /// The status message and the dialog of the request in progress; [`ToolSession::report`] takes them.
    status: Option<String>,
    dialog: Option<Value>,
    /// The placed image and the gradient knobs, which take presses before the tool.
    handles: Handles,
    image_sizes: ImageSizes,
    /// A request of [`ToolSession::call`] is running: it records the changes of all its steps at its end.
    in_call: bool,
    /// The time of the pointer event being handled, when its request gave one.
    event_time: Option<f64>,
    /// The event being handled is a drag that another drag follows at once ([`ToolSettings::drag_follows`]).
    drag_follows: bool,
    /// The letter is small on the screen: only the handles of selected nodes are drawn, so no other is hit.
    little_room: bool,
}

/// The tool and the selection before a request ([`ToolSession::record_changes`]).
struct Seen {
    tool: &'static str,
    selection: Selection,
}

impl Default for ToolSession {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolSession {
    /// The Select tool, nothing selected, editing the font's first glyph.
    pub fn new() -> Self {
        let mut toolbox = Toolbox::new();
        // The same chords on every platform: Cmd is Control.
        toolbox.set_keyboard(Keyboard::Other);
        Self {
            toolbox,
            edit: EditTarget::default(),
            follows_tab: true,
            scene_options: SceneOptions::of(&ViewSwitches::default()),
            options: Options::default(),
            kept: KeptSelection::default(),
            smart: SmartCache::default(),
            before: None,
            view: View::default(),
            size: None,
            status: None,
            dialog: None,
            handles: Handles::default(),
            image_sizes: ImageSizes::default(),
            in_call: false,
            event_time: None,
            drag_follows: false,
            little_room: false,
        }
    }

    /// Whether the letter is so small that only the handles of selected nodes are drawn
    /// ([`glyphcraft_tools::apart`]); the tools leave the others alone then.
    pub fn set_little_room(&mut self, little: bool) {
        self.little_room = little;
    }

    /// What is asked to be edited.
    pub fn edit_target(&self) -> &EditTarget {
        &self.edit
    }

    /// Edits `edit` from now on, whatever tab shows; the selection is emptied when it resolves to another glyph, layer
    /// or side.
    pub fn set_edit_target(&mut self, edit: EditTarget) {
        self.edit = edit;
        self.follows_tab = false;
    }

    pub fn selection(&self) -> &Selection {
        &self.kept.selection
    }

    /// The tool that receives events now.
    pub fn tool(&self) -> &'static str {
        self.toolbox.active_id()
    }

    /// The chosen tool is Select All Layers.
    fn all_layers(&self) -> bool {
        self.toolbox.base_id() == glyphcraft_tools::all_layers::ID
    }

    /// Puts the layers an edit in all masters left alone in the status message.
    fn note_skipped(&mut self, reply: &Value) {
        if let Some(message) = crate::all_layers::skipped_message(reply) {
            self.status = Some(message);
        }
    }

    /// Brings the selection and the gesture in line with `session`: a gesture ends when the edit target changes or
    /// the interaction it began ended elsewhere (an undo), and addresses an edit removed leave the selection.
    pub fn sync(&mut self, session: &mut Session) {
        let hints_shown = self.options.show_hints;
        self.options.follow(session.view_switches());
        // The reference point is one value with `transform.setOrigin`'s; one that is given is the origin from then on.
        if std::mem::take(&mut self.options.placed_reference) {
            let point = self.options.reference.map(|p| [p.x, p.y]);
            let now = &session.tool_state().palette.transform;
            if (point != now.point || (point.is_some() && now.mode != OriginMode::Reference))
                && let Err(e) = session.execute(SET_ORIGIN, &json!({"point": point}))
            {
                self.status = Some(e.to_string());
            }
        }
        self.options.follow_tools(session.tool_state());
        if hints_shown && !self.options.show_hints {
            // Hidden hints cannot be acted on.
            self.kept.selection.hints.clear();
        }
        self.scene_options = SceneOptions::of(session.view_switches()).for_tool(self.toolbox.base_id());
        if self.follows_tab
            && let Some(shown) = session.showing_tab().and_then(|tab| session.edited_in(tab))
        {
            self.edit = EditTarget {
                glyph: Some(shown.glyph),
                layer: shown.layer,
                master: Some(shown.master),
                side: shown.side,
                focus: self.edit.focus.take(),
            };
        }
        if let Some(before) = self.kept.sync(session, &mut self.edit, self.scene_options) {
            let document = session.active().map(|d| d.id);
            let elsewhere = before.target.is_some_and(|target| target.document != document);
            // Another font, glyph, layer or side: a gesture in progress ends without touching the new one.
            let mut left = self.toolbox.cancel();
            self.handles.reset();
            if self.before.take().is_some() && session.interaction().is_some() {
                let _ = session.cancel();
            }
            // What leaving finishes, such as a contour drawn so far, goes where it was drawn: its command names the
            // glyph and the layer, but not the document.
            left.actions.retain(|action| matches!(action, Action::Run { .. }));
            if elsewhere && !left.actions.is_empty() {
                self.status = Some(crate::selection::NOT_ADDED.to_string());
            } else if !left.actions.is_empty() {
                // What it adds is not selected where one is now.
                let selection = self.kept.selection.clone();
                if let Some(error) = self.apply(session, left).pop() {
                    self.status = Some(error);
                }
                self.kept.selection = selection;
            }
        }
        if self.before.is_some() && session.interaction().is_none() {
            // [`KeptSelection::sync`] brought back the selection it began with.
            let _ = self.toolbox.cancel();
            self.handles.drop_drag();
            self.before = None;
        }
    }

    /// The camera the tools measure with.
    pub fn view(&self) -> View {
        self.view
    }

    /// Measures with `view` from now on, and `size` (screen points) as the canvas size when given.
    pub fn set_view(&mut self, view: View, size: Option<(f64, f64)>) {
        self.view = view;
        if size.is_some() {
            self.size = size;
        }
    }

    /// Between gestures something of the tool stands on the canvas that Escape ends: a path that was begun, a measured line.
    pub fn open(&self) -> bool {
        self.toolbox.open()
    }

    /// The tools' state now. The status message and the dialog the request asked for go into this report and are
    /// cleared.
    pub fn report(&mut self, session: &mut Session, errors: Vec<String>) -> Report {
        self.sync(session);
        let drawing = self.toolbox.active_id() == "draw" && !self.toolbox.busy();
        if drawing || !(self.toolbox.hoi_picks().is_empty() && self.handles.instructions().is_empty()) {
            // Where no glyph is edited, there is nothing to find them in.
            let _ = self.run_tool(session, |toolbox, handles, cx| {
                toolbox.follow(cx.scene);
                handles.sync(cx);
                Output::default()
            });
        }
        let layers = if self.all_layers() { session.font().ok().and_then(|font| crate::all_layers::reached(font, &self.edit)) } else { None };
        Report {
            tool: self.toolbox.active_id(),
            busy: self.toolbox.busy() || self.handles.busy(),
            interaction: session.interaction().map(str::to_string),
            target: self.kept.target().cloned(),
            selection: self.kept.selection.clone(),
            focus: self.edit.focus.clone(),
            overlays: self.toolbox.overlays(),
            options: self.options.clone(),
            hoi_picks: self.toolbox.hoi_picks().to_vec(),
            image_selected: self.handles.image_selected() && self.kept.selection.is_empty(),
            width_point: self.handles.width_point().filter(|_| self.kept.selection.is_empty()),
            instructions: self.handles.instructions(),
            layers,
            view: self.view,
            size: self.size,
            status: self.status.take(),
            dialog: self.dialog.take(),
            errors,
        }
    }

    /// `tool.list`: `{active, tools: [{id, label, shortcut, group}]}`.
    pub fn list(&self) -> Value {
        self.toolbox.list()
    }

    /// Makes `id` the active tool; a gesture in progress is cancelled. The report names the tool before in
    /// `previous` by [`ToolSession::call`].
    pub fn select_tool(&mut self, session: &mut Session, id: &str) -> Result<Report, String> {
        let before = self.seen();
        self.sync(session);
        // The tool that is left adds what it has drawn to the layer as it is now. Without an edited glyph there is no layer.
        let _ = self.run_tool(session, |toolbox, _, cx| {
            toolbox.follow(cx.scene);
            Output::default()
        });
        let switch = self.toolbox.select(id)?;
        // A drag on the image or a gradient knob ends with the tool.
        let stale = self.handles.cancel();
        let mut errors = self.apply(session, stale);
        errors.extend(self.apply(session, switch.output));
        let report = self.report(session, errors);
        self.record_changes(session, before);
        Ok(report)
    }

    /// Hands pointer events to the active tool, in order. Each sees what the one before it did.
    pub fn pointer(&mut self, session: &mut Session, events: &[PointerEvent]) -> Result<Report, String> {
        self.pointer_at(session, events, &[])
    }

    /// [`ToolSession::pointer`] with the time of each event in milliseconds, where known
    /// (`snapping.suggestActivation` measures with them).
    pub fn pointer_at(&mut self, session: &mut Session, events: &[PointerEvent], times: &[Option<f64>]) -> Result<Report, String> {
        if events.len() > MAX_POINTER_EVENTS {
            return Err(format!("at most {MAX_POINTER_EVENTS} events"));
        }
        let before = self.seen();
        self.sync(session);
        if session.font().ok().and_then(|font| resolve(font, &self.edit)).is_none() {
            return Err("no glyph is being edited (open a font with a glyph first)".into());
        }
        let mut errors = Vec::new();
        for (i, ev) in events.iter().enumerate() {
            self.event_time = times.get(i).copied().flatten();
            let drags = |e: &PointerEvent| e.kind == PointerKind::Drag && e.pos.x.is_finite() && e.pos.y.is_finite();
            self.drag_follows = drags(ev) && events.get(i.saturating_add(1)).is_some_and(drags);
            let open = session.interaction().is_some();
            let out = self.run_tool(session, |toolbox, handles, cx| {
                handles.sync(cx);
                let busy = toolbox.busy() || open;
                match handles.pointer(cx, toolbox.active_id(), ev, busy) {
                    Some(out) if out.handled => out,
                    // A stale handle drag was cancelled; the press goes on to the tool.
                    Some(mut out) => {
                        out.extend(toolbox.pointer(cx, ev));
                        out
                    }
                    None => toolbox.pointer(cx, ev),
                }
            });
            match out {
                Ok(out) => errors.extend(self.apply(session, out)),
                Err(e) => errors.push(e),
            }
        }
        self.event_time = None;
        self.drag_follows = false;
        let report = self.report(session, errors);
        self.record_changes(session, before);
        Ok(report)
    }

    /// Hands a key to the active tool, then the Edit View keys. `handled` is false for a key no tool takes.
    pub fn key(&mut self, session: &mut Session, ev: KeyEvent) -> Result<(Report, bool), String> {
        let before = self.seen();
        self.sync(session);
        if session.font().ok().and_then(|font| resolve(font, &self.edit)).is_none() {
            return Err("no glyph is being edited (open a font with a glyph first)".into());
        }
        let out = self.run_tool(session, |toolbox, handles, cx| {
            handles.sync(cx);
            if handles.busy() && ev.pressed && ev.key == Key::Escape {
                return handles.cancel();
            }
            handles.key(cx, toolbox.active_id(), &ev, toolbox.busy()).unwrap_or_else(|| toolbox.key(cx, &ev))
        })?;
        let handled = out.handled;
        let errors = self.apply(session, out);
        let report = self.report(session, errors);
        self.record_changes(session, before);
        Ok((report, handled))
    }

    /// Whether the picture behind the letter is what is selected.
    pub fn image_selected(&self) -> bool {
        self.handles.image_selected() && self.kept.selection.is_empty()
    }

    /// Selects a width point, with nothing else selected.
    pub fn select_width(&mut self, session: &mut Session, place: glyphcraft_tools::width_drag::Place) {
        self.set_selection(session, Selection::new());
        self.handles.select_width(place);
    }

    /// Selects the image of the edited layer and nothing else. One that is locked or hidden stays out.
    pub fn select_image(&mut self, session: &mut Session) {
        self.set_selection(session, Selection::new());
        self.handles.select_image();
        // Drops it again where the layer shows none.
        let _ = self.run_tool(session, |_, handles, cx| {
            handles.sync(cx);
            Output::handled()
        });
    }

    /// Nothing is selected then, nor the picture, a width point or an instruction.
    pub fn deselect_all(&mut self, session: &mut Session) {
        self.handles.reset();
        self.set_selection(session, Selection::new());
    }

    /// Replaces the selection by `selection`, keeping only the addresses the edited layer has and shows.
    pub fn set_selection(&mut self, session: &mut Session, mut selection: Selection) -> Report {
        let before = self.seen();
        self.sync(session);
        if let Some(mut scene) = shown_scene(session, &self.edit, self.scene_options) {
            let mut focus = None;
            retain_valid(&scene, &mut selection, &mut focus);
            retain_shown(&mut scene, &mut selection, self.edit.focus.as_ref());
        } else {
            selection = Selection::new();
        }
        self.kept.selection = selection;
        let report = self.report(session, Vec::new());
        self.record_changes(session, before);
        report
    }

    /// The tool and the selection now, to compare after a request ([`ToolSession::record_changes`]).
    fn seen(&self) -> Seen {
        Seen { tool: self.toolbox.base_id(), selection: self.kept.selection.clone() }
    }

    /// Records a `tool` event when the chosen tool differs from `before`'s, and a `selection` event when the selection
    /// does, in the session's event log. The chosen tool is the base tool: a tool held for the length of a key (the
    /// hand on Space) is not a change.
    fn record_changes(&self, session: &mut Session, before: Seen) {
        if self.in_call {
            return;
        }
        let tool = self.toolbox.base_id();
        if tool != before.tool {
            session.record_host_event(HostEvent::Tool, json!({"tool": tool, "previous": before.tool}));
        }
        if self.kept.selection != before.selection {
            let data = self.selection_event(session);
            session.record_host_event(HostEvent::Selection, data);
        }
    }

    /// The `selection` event's data: what is edited and how many items of each kind are selected.
    fn selection_event(&self, session: &Session) -> Value {
        let sel = &self.kept.selection;
        let mut paths = sel.shapes.len();
        let mut master = None;
        if let Ok(font) = session.font() {
            master = crate::target::active_master(font, &self.edit).map(|m| m.id.clone());
            if let Some(scene) = scene(font, session.glyph_data().ok().as_deref(), &self.edit, self.scene_options) {
                paths = sel.shapes.iter().filter(|&&shape| scene.path(shape).is_some()).count();
            }
        }
        let components = sel.shapes.len().saturating_sub(paths);
        let total = sel.points.len()
            + sel.shapes.len()
            + sel.anchors.len()
            + sel.guides.len()
            + sel.annotations.len()
            + sel.hints.len()
            + sel.intersections.len();
        let target = self.kept.target();
        json!({
            "glyph": target.map(|t| t.glyph.as_str()),
            "layer": target.map(|t| t.layer.as_str()),
            "master": master,
            "nodes": sel.points.len(),
            "paths": paths,
            "anchors": sel.anchors.len(),
            "components": components,
            "guides": sel.guides.len(),
            "hints": sel.hints.len(),
            "total": total,
        })
    }

    /// The settings the tools work with on `scene`: the screen distances of the canvas, arrow steps and curve tension from
    /// the font, drag aids from the user settings, and the session's origin of the transformations.
    fn settings(&self, session: &Session, font: &glyphcraft_engine::model::Font, scene: &Scene<'_>) -> ToolSettings {
        let curve_tension = crate::target::active_master(font, &self.edit)
            .map_or(glyphcraft_tools::rapid::DEFAULT_TENSION, |m| glyphcraft_engine::cmd::tension::master_tension(font, &m.id));
        let mut settings = ToolSettings {
            hit_tolerance: HIT_TOLERANCE,
            snap_distance: SNAP_DISTANCE,
            drag_threshold: DRAG_THRESHOLD,
            curve_tension,
            ..ToolSettings::default()
        }
        .with_font(font)
        .with_drag_aids(|id| session.settings().get(id).ok());
        self.options.apply_to(&mut settings);
        if self.toolbox.goes_about_origin() {
            let data = session.glyph_data().ok();
            let origin = session.tool_state().palette.transform.origin_param();
            settings.origin = tool_origin(&origin, font, data.as_deref(), scene, &self.kept.selection);
        }
        settings.event_time = self.event_time;
        settings.drag_follows = self.drag_follows;
        settings
    }

    /// Runs `f` with the toolbox and the context of the edited glyph.
    fn run_tool(&mut self, session: &mut Session, f: impl FnOnce(&mut Toolbox, &mut Handles, &Context<'_>) -> Output) -> Result<Output, String> {
        let marks = ps_marks(session, &self.edit, self.options.show_hints, HintLayout::default());
        let badges = if self.toolbox.base_id() == "trueTypeInstructor" { tt_badges(session, &self.edit) } else { Vec::new() };
        let font = session.font().map_err(|e| e.to_string())?;
        let data = session.glyph_data().ok();
        let mut scene = scene(font, data.as_deref(), &self.edit, self.scene_options).ok_or("no glyph is being edited")?;
        scene.hide_shapes(&session.hidden_shapes);
        self.smart.update(session, &self.edit, &self.kept.selection);
        self.smart.fill(&mut scene);
        if self.little_room {
            scene.hidden_handles = glyphcraft_tools::apart::hidden_handles(&scene.layer, &self.kept.selection);
        }
        // An italic letter in the Slanted Box has no upright sides to snap to.
        scene.upright_sides = session.settings().get("appearance.slantedBox").ok().is_none_or(|value| value != true);
        scene.ps_hints = marks;
        scene.suggest = suggest(session, font, &self.edit, self.options.suggest);
        if self.toolbox.base_id() == glyphcraft_tools::hoi::ID {
            scene.hoi = hoi_marks(font, &self.edit, self.options.hoi_axis.as_deref());
        }
        scene.image = scene_image(session, &self.edit, !self.options.hide_image, &mut self.image_sizes);
        if self.options.master_compatibility {
            scene.compat_ends = compat_ends(font, &self.edit);
        }
        scene.tt_badges = badges;
        let settings = self.settings(session, font, &scene);
        let cx = Context { scene: &scene, view: self.view, selection: &self.kept.selection, settings };
        Ok(f(&mut self.toolbox, &mut self.handles, &cx))
    }

    /// Carries out a tool's actions in order. Returns the errors.
    fn apply(&mut self, session: &mut Session, out: Output) -> Vec<String> {
        let mut errors = Vec::new();
        let out = if self.options.lock_outline {
            let (out, dropped) = without_outline_edits(out);
            if dropped {
                errors.push(LOCKED.to_string());
                self.status = Some(LOCKED.to_string());
            }
            out
        } else {
            out
        };
        for action in out.actions {
            match action {
                Action::Begin { label } => {
                    if let Err(e) = self.begin(session, &label) {
                        errors.push(e);
                        // The tool cannot drag without an interaction: end its gesture and skip the previews after.
                        let _ = self.toolbox.cancel();
                        self.handles.drop_drag();
                        // Nor may one the tools began earlier stay open without a gesture to end it.
                        if let Some(before) = self.before.take() {
                            if session.interaction().is_some()
                                && let Err(e) = session.cancel()
                            {
                                errors.push(e.to_string());
                            }
                            self.kept.after_command(session, &mut self.edit, Some(before));
                        }
                        break;
                    }
                }
                Action::Preview { invocation } => {
                    if let Err(e) = self.preview(session, &invocation) {
                        errors.push(e);
                    }
                }
                Action::Commit => {
                    self.before = None;
                    if let Err(e) = session.commit() {
                        errors.push(e.to_string());
                    }
                    self.kept.follow(session, &mut self.edit);
                }
                Action::Cancel => {
                    let before = self.before.take();
                    if session.interaction().is_some()
                        && let Err(e) = session.cancel()
                    {
                        errors.push(e.to_string());
                    }
                    if let Some(before) = before {
                        self.kept.after_command(session, &mut self.edit, Some(before));
                    }
                }
                Action::Run { invocation } => {
                    if let Err(e) = self.run(session, invocation) {
                        errors.push(e);
                    }
                }
                Action::Select { selection } => self.kept.selection = selection,
                Action::View { change } => self.view_change(change),
            }
        }
        errors
    }

    fn begin(&mut self, session: &mut Session, label: &str) -> Result<(), String> {
        if session.font().ok().and_then(|font| resolve(font, &self.edit)).is_none() {
            return Err("no glyph is being edited".into());
        }
        self.kept.follow(session, &mut self.edit);
        session.begin(label).map_err(|e| e.to_string())?;
        self.before = Some(self.kept.selection.clone());
        Ok(())
    }

    fn preview(&mut self, session: &mut Session, invocation: &Invocation) -> Result<(), String> {
        let params = if invocation.params.is_null() { json!({}) } else { invocation.params.clone() };
        let value = session.preview(&invocation.id, &params).map_err(|e| format!("{}: {e}", invocation.id))?;
        self.note_skipped(&value);
        self.adopt(session, &value);
        Ok(())
    }

    /// Runs command `id` of [`commands::IDS`](crate::commands::IDS) on the selection or the path focus. Nothing
    /// changes when it fails. The caller has called [`ToolSession::sync`].
    fn selection_command(&mut self, session: &mut Session, id: &str, params: &Value) -> Result<(), String> {
        if id == "path.clearFocusOnPaths" {
            self.edit.focus = None;
            return Ok(());
        }
        let no_glyph = "no glyph is being edited (open a glyph first)";
        let font = session.font().map_err(|e| e.to_string())?;
        let data = session.glyph_data().ok();
        let mut scene = scene(font, data.as_deref(), &self.edit, self.scene_options).ok_or(no_glyph)?;
        scene.hide_shapes(&session.hidden_shapes);
        if id == "edit.recallSelection" {
            let query = commands::recall_query(params, &scene)?;
            drop(scene);
            let found = session.query("edit.getStoredSelections", &query).map_err(|e| e.to_string())?;
            self.kept.selection = commands::recalled(params, &found)?;
            self.kept.recheck();
            return Ok(());
        }
        match commands::change(id, params, &scene, &self.kept.selection)? {
            Change::Select(selection) => self.kept.selection = selection,
            Change::Focus(shapes) => {
                self.kept.selection.points.retain(|(shape, _)| shapes.contains(shape));
                self.edit.focus = Some(shapes);
            }
        }
        Ok(())
    }

    /// A command a tool runs on its own: `tool.select` switches the tool, others run with the selection's targets
    /// when they were given no parameters.
    fn run(&mut self, session: &mut Session, invocation: Invocation) -> Result<(), String> {
        if invocation.id == PRIMITIVE_DIALOG {
            self.dialog = Some(primitive_dialog(invocation.params)?);
            return Ok(());
        }
        if invocation.id == SET_ORIGIN {
            session.execute(SET_ORIGIN, &invocation.params).map_err(|e| e.to_string())?;
            // The session has the point, whatever the options were given before.
            self.options.placed_reference = false;
            self.options.follow_tools(session.tool_state());
            return Ok(());
        }
        if invocation.id == SELECT_TOOL {
            let id = invocation.params.get("tool").and_then(Value::as_str).ok_or("tool.select: `tool` is required")?;
            let switch = self.toolbox.select(id)?;
            return match self.apply(session, switch.output).pop() {
                Some(e) => Err(e),
                None => Ok(()),
            };
        }
        // What only a window can do goes back to the caller.
        if WINDOW_COMMANDS.contains(&invocation.id.as_str()) {
            self.dialog = Some(json!({ "window": invocation.id, "params": invocation.params }));
            return Ok(());
        }
        if commands::IDS.contains(&invocation.id.as_str()) {
            return self.selection_command(session, &invocation.id, &invocation.params).map_err(|e| format!("{}: {e}", invocation.id));
        }
        let params = self.with_targets(session, &invocation.id, invocation.params);
        self.kept.follow(session, &mut self.edit);
        let reply = session.execute(&invocation.id, &params).map_err(|e| format!("{}: {e}", invocation.id))?;
        self.note_skipped(&reply);
        self.adopt(session, &reply);
        Ok(())
    }

    /// `params` of command `id`, or the selection's targets when it was given none and takes some.
    fn with_targets(&mut self, session: &Session, id: &str, params: Value) -> Value {
        let empty = params.is_null() || params.as_object().is_some_and(serde_json::Map::is_empty);
        let Some(spec) = find_command(id).filter(|spec| empty && !spec.targets.is_empty()) else {
            return if params.is_null() { json!({}) } else { params };
        };
        let Some(scene) = shown_scene(session, &self.edit, self.scene_options) else { return json!({}) };
        Value::Object(selection_targets(&scene, &self.kept.selection, spec))
    }

    /// Takes the `selection` a command returned, when it belongs to the edited layer and side; without one the selection
    /// follows what the command did.
    fn adopt(&mut self, session: &Session, value: &Value) {
        let selection = self.returned(session, value);
        self.kept.after_command(session, &mut self.edit, selection);
    }

    fn returned(&self, session: &Session, value: &Value) -> Option<Selection> {
        let font = session.font().ok()?;
        returned_selection(font, value, &resolve(font, &self.edit)?)
    }

    /// Moves the tools' view as a tool asked: pans, zooms about a point, or fits a rectangle to the canvas size.
    pub fn change_view(&mut self, change: ViewChange) {
        self.view_change(change);
    }

    fn view_change(&mut self, change: ViewChange) {
        match change {
            ViewChange::Pan { dx, dy } => {
                if dx.is_finite() && dy.is_finite() {
                    self.view.origin = Point::new(self.view.origin.x + dx, self.view.origin.y + dy);
                }
            }
            ViewChange::Zoom { factor, at } => {
                let scale = self.view.scale() * factor;
                if !scale.is_finite() || scale <= 0.0 {
                    return;
                }
                let scale = scale.clamp(*View::SCALE_RANGE.start(), *View::SCALE_RANGE.end());
                // Keep `at` where it is on screen.
                let old = self.view.scale();
                let (sx, sy) = (self.view.origin.x + at.x * old, self.view.origin.y - at.y * old);
                self.view.scale = scale;
                self.view.origin = Point::new(sx - at.x * scale, sy + at.y * scale);
            }
            // The rectangle fills the canvas and sits in its middle; without a canvas size nothing changes.
            ViewChange::ZoomToRect { x, y, width, height } => {
                let Some((w, h)) = self.size else { return };
                if !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite() && x.is_finite() && y.is_finite()) {
                    return;
                }
                let scale = (w / width).min(h / height);
                if !scale.is_finite() || scale <= 0.0 {
                    return;
                }
                let scale = scale.clamp(*View::SCALE_RANGE.start(), *View::SCALE_RANGE.end());
                let (cx, cy) = (x + width / 2.0, y + height / 2.0);
                self.view.scale = scale;
                self.view.origin = Point::new(w / 2.0 - cx * scale, h / 2.0 + cy * scale);
            }
        }
    }
}

/// The names of the methods [`ToolSession::call`] answers.
pub const METHODS: &[&str] = &["edit.tool.select", "edit.tool.list", "edit.pointer", "edit.key", "edit.selection", "edit.command"];

impl ToolSession {
    /// Answers one of [`METHODS`] with JSON params and a JSON reply; `None` when `method` is not one of them.
    pub fn call(&mut self, session: &mut Session, method: &str, params: &Value) -> Option<Result<Value, String>> {
        if !METHODS.contains(&method) {
            return None;
        }
        // One request records its changes once, at its end, however many steps it takes.
        let before = self.seen();
        self.in_call = true;
        let reply = self.answer(session, method, params);
        self.in_call = false;
        self.record_changes(session, before);
        reply
    }

    fn answer(&mut self, session: &mut Session, method: &str, params: &Value) -> Option<Result<Value, String>> {
        Some(match method {
            "edit.tool.select" => self.call_select(session, params),
            "edit.tool.list" => Ok(self.list()),
            "edit.pointer" => self.call_pointer(session, params),
            "edit.key" => self.call_key(session, params),
            "edit.selection" => self.call_selection(session, params),
            "edit.command" => self.call_command(session, params),
            _ => return None,
        })
    }

    /// `{tool}` → the report and `previous`.
    fn call_select(&mut self, session: &mut Session, params: &Value) -> Result<Value, String> {
        let id = params.get("tool").and_then(Value::as_str).ok_or("edit.tool.select: `tool` (a tool id, see edit.tool.list) is required")?;
        let known = TOOLS.iter().find(|t| t.id == id).ok_or_else(|| {
            let ids: Vec<&str> = TOOLS.iter().map(|t| t.id).collect();
            format!("edit.tool.select: unknown tool `{id}`; the tools are {}", ids.join(", "))
        })?;
        let previous = self.toolbox.base_id();
        let report = self.select_tool(session, known.id).map_err(|e| format!("edit.tool.select: {e}"))?;
        let mut reply = report.to_json();
        if let Some(object) = reply.as_object_mut() {
            object.insert("previous".into(), json!(previous));
        }
        Ok(reply)
    }

    /// `{id, params?}`: runs a selection or path focus command ([`commands::IDS`](crate::commands::IDS)) → the report.
    fn call_command(&mut self, session: &mut Session, params: &Value) -> Result<Value, String> {
        const M: &str = "edit.command";
        let id = params.get("id").and_then(Value::as_str).ok_or_else(|| format!("{M}: `id` (a command id) is required"))?;
        if !commands::IDS.contains(&id) {
            return Err(format!("{M}: `{id}` is not one of its commands: {}", commands::IDS.join(", ")));
        }
        let inner = match params.get("params") {
            None | Some(Value::Null) => json!({}),
            Some(value @ Value::Object(_)) => value.clone(),
            Some(_) => return Err(format!("{M}: `params` must be an object")),
        };
        self.sync(session);
        let before = self.seen();
        self.selection_command(session, id, &inner).map_err(|e| format!("{M}: {id}: {e}"))?;
        let report = self.report(session, Vec::new());
        self.record_changes(session, before);
        Ok(report.to_json())
    }

    /// `{events: [{kind: down | drag | up | move | doubleclick, x, y, mods?, time?}]}`: positions are font units of the
    /// edited glyph, `time` milliseconds from any fixed start.
    fn call_pointer(&mut self, session: &mut Session, params: &Value) -> Result<Value, String> {
        const M: &str = "edit.pointer";
        let events = params.get("events").and_then(Value::as_array).ok_or_else(|| format!("{M}: `events` (a list of pointer events) is required"))?;
        if events.len() > MAX_POINTER_EVENTS {
            return Err(format!("{M}: at most {MAX_POINTER_EVENTS} events"));
        }
        let mut parsed = Vec::with_capacity(events.len());
        let mut times = Vec::with_capacity(events.len());
        for (i, e) in events.iter().enumerate() {
            let kind: PointerKind = e
                .get("kind")
                .and_then(|k| serde_json::from_value(k.clone()).ok())
                .ok_or_else(|| format!("{M}: event {i}: `kind` must be down, drag, up, move or doubleclick"))?;
            let coord = |key: &str| {
                e.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or_else(|| format!("{M}: event {i}: `{key}` must be a number"))
            };
            parsed.push(PointerEvent { kind, pos: Point::new(coord("x")?, coord("y")?), mods: modifiers(M, e.get("mods"))? });
            times.push(match e.get("time") {
                None | Some(Value::Null) => None,
                Some(_) => Some(coord("time")?),
            });
        }
        self.take_view(M, params.get("view"))?;
        self.pointer_at(session, &parsed, &times).map(|r| r.to_json()).map_err(|e| format!("{M}: {e}"))
    }

    /// `{key, shift?, alt?, cmd?, ctrl?, mods?, action?: tap | press | release, menuShortcuts?: bool}` → the report,
    /// `handled` and `command` (the command a menu shortcut ran, else null). With `menuShortcuts`, a pressed key the
    /// tool does not take runs the command whose shortcut it is in the edit view, with the selection's targets.
    fn call_key(&mut self, session: &mut Session, params: &Value) -> Result<Value, String> {
        const M: &str = "edit.key";
        let name = params
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{M}: `key` (a key name such as `v`, `ArrowLeft`, `Escape`) is required"))?;
        let key = Key::parse(name).ok_or_else(|| format!("{M}: `{name}` is not a key the tools know"))?;
        let mut mods = modifiers(M, params.get("mods"))?;
        for (flag, slot) in [("shift", &mut mods.shift), ("alt", &mut mods.alt), ("cmd", &mut mods.cmd), ("ctrl", &mut mods.ctrl)] {
            match params.get(flag) {
                None | Some(Value::Null) => {}
                Some(Value::Bool(b)) => *slot |= *b,
                Some(_) => return Err(format!("{M}: `{flag}` must be true or false")),
            }
        }
        let (press, release) = match params.get("action").and_then(Value::as_str) {
            None | Some("tap") => (true, true),
            Some("press") => (true, false),
            Some("release") => (false, true),
            Some(_) => return Err(format!("{M}: `action` must be tap, press or release")),
        };
        let menu_shortcuts = match params.get("menuShortcuts") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(format!("{M}: `menuShortcuts` must be true or false")),
        };
        self.take_view(M, params.get("view"))?;
        let mut handled = false;
        let mut errors = Vec::new();
        let mut ran = None;
        let (mut status, mut dialog) = (None, None);
        for (on, pressed, event) in [(press, true, KeyEvent::press(key, mods)), (release, false, KeyEvent::release(key, mods))] {
            if on {
                let (report, taken) = self.key(session, event).map_err(|e| format!("{M}: {e}"))?;
                handled |= taken;
                errors.extend(report.errors);
                status = status.or(report.status);
                dialog = dialog.or(report.dialog);
                if pressed && !taken && menu_shortcuts {
                    let before = self.seen();
                    match self.menu_shortcut(session, name, mods) {
                        Ok(id) => ran = id,
                        Err(e) => errors.push(e),
                    }
                    self.sync(session);
                    self.record_changes(session, before);
                }
            }
        }
        let mut report = self.report(session, errors);
        report.status = report.status.or(status);
        report.dialog = report.dialog.or(dialog);
        let mut reply = report.to_json();
        if let Some(object) = reply.as_object_mut() {
            object.insert("handled".into(), json!(handled));
            object.insert("command".into(), json!(ran));
        }
        Ok(reply)
    }

    /// Runs the command whose shortcut (the user's own, else the built-in one) is `key` with `mods` in the edit view
    /// with the current tool: an engine command, with the selection's targets when it takes some, or a selection
    /// command ([`commands::IDS`](crate::commands::IDS)). A user's own shortcut wins over a built-in one. Returns its
    /// id; `None` when no command has that shortcut.
    fn menu_shortcut(&mut self, session: &mut Session, key: &str, mods: Modifiers) -> Result<Option<String>, String> {
        let mut text = String::new();
        for (held, name) in [(mods.cmd, "Cmd+"), (mods.ctrl, "Ctrl+"), (mods.alt, "Alt+"), (mods.shift, "Shift+")] {
            if held {
                text.push_str(name);
            }
        }
        text.push_str(key);
        // A key the shortcuts cannot name runs nothing.
        let Ok(chord) = Chord::parse(&text) else { return Ok(None) };
        let custom = Custom::of(session.settings());
        let tool = self.toolbox.base_id();
        let text_mode = tool == TEXT_TOOL;
        let place = if text_mode { Place::TextMode } else { Place::EditView };
        let engine = shortcuts::resolve(&chord, &custom, place, tool);
        let editing = if text_mode { None } else { commands::shortcut(&chord, &custom) };
        let (id, params) = match (engine, editing) {
            (Some(found), Some((id, true))) if !found.custom => (id, None),
            (Some(found), _) => (found.command, found.params),
            (None, Some((id, _))) => (id, None),
            (None, None) => return Ok(None),
        };
        self.run(session, Invocation::new(id, params.unwrap_or(Value::Null)))?;
        Ok(Some(id.to_string()))
    }

    /// `{glyph?, layer?, master?, side?, selection?, clear?, options?}`: names what is edited and what is selected, and
    /// the view switches ([`Options`]) → the report. Without parameters it reads the state.
    fn call_selection(&mut self, session: &mut Session, params: &Value) -> Result<Value, String> {
        const M: &str = "edit.selection";
        let text = |key: &str| match params.get(key) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(s)) => Ok(Some(Some(s.clone()))),
            Some(_) => Err(format!("{M}: `{key}` must be a text or null")),
        };
        // Naming any part of the target leaves the showing tab's; `glyph: null` with nothing named goes back to it.
        let parts = ["glyph", "layer", "master", "side"];
        let named = parts.iter().any(|key| params.get(key).is_some_and(|v| !v.is_null()));
        let cleared = !named && params.get("glyph").is_some_and(Value::is_null);
        let follows_tab = cleared || (self.follows_tab && !named);
        let mut edit = self.edit.clone();
        if self.follows_tab && params.get("glyph").is_some_and(|v| !v.is_null()) {
            // The tab's layer belongs to its glyph: another glyph shows its layer of the tab's master.
            edit.layer = None;
        }
        if let Some(glyph) = text("glyph")? {
            edit.glyph = glyph;
        }
        if let Some(layer) = text("layer")? {
            edit.layer = layer;
        }
        if let Some(master) = text("master")? {
            edit.master = master;
        }
        match params.get("side").filter(|v| !v.is_null()).and_then(Value::as_str) {
            None => {}
            Some(side) => {
                edit.side = LayerSide::parse(side).ok_or_else(|| format!("{M}: `side` must be foreground, background, mask or backgroundMask"))?
            }
        }
        let selection = match params.get("selection") {
            None | Some(Value::Null) => None,
            Some(value) => Some(Selection::from_reply(value).map_err(|e| format!("{M}: {e}"))?),
        };
        let mut options = self.options.clone();
        if let Some(value) = params.get("options") {
            options.set_from(value).map_err(|e| format!("{M}: {e}"))?;
        }
        let view = parse_view(M, params.get("view"), &mut options, self.view)?;
        self.sync(session);
        edit.focus.clone_from(&self.edit.focus);
        self.options = options;
        self.follows_tab = follows_tab;
        if let Some((view, size)) = view {
            self.set_view(view, size);
        }
        if edit != self.edit {
            self.edit = edit;
            self.sync(session);
        }
        let clear = params.get("clear").and_then(Value::as_bool).unwrap_or(false);
        if let Some(selection) = selection {
            self.set_selection(session, selection);
        } else if clear {
            self.set_selection(session, Selection::new());
        }
        Ok(self.report(session, Vec::new()).to_json())
    }
}

impl ToolSession {
    /// Takes a request's `view` ([`parse_view`]); nothing changes when a part is invalid.
    fn take_view(&mut self, method: &str, value: Option<&Value>) -> Result<(), String> {
        let mut options = self.options.clone();
        let view = parse_view(method, value, &mut options, self.view)?;
        self.options = options;
        if let Some((view, size)) = view {
            self.set_view(view, size);
        }
        Ok(())
    }
}

/// The camera and, when given, the canvas size of a request's `view`.
type GivenView = (View, Option<(f64, f64)>);

/// A request's `view: {scale?, origin?: [x, y], size?: [width, height], display?: {…options}}`: the canvas camera
/// (screen points per font unit, where the font origin sits on screen; the parts not given stay as `current`), the
/// canvas size, and the display switches, which are the same as `edit.selection`'s `options` and go into `options`.
/// `None` when no view was given; `options` changes only when everything is valid.
fn parse_view(method: &str, value: Option<&Value>, options: &mut Options, current: View) -> Result<Option<GivenView>, String> {
    let object = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(object)) => object,
        Some(_) => return Err(format!("{method}: `view` must be an object {{scale, origin, size, display}}")),
    };
    const KNOWN: [&str; 4] = ["scale", "origin", "size", "display"];
    if let Some(key) = object.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(format!("{method}: `view.{key}` is not a view field; they are {}", KNOWN.join(", ")));
    }
    let mut view = current;
    match object.get("scale") {
        None | Some(Value::Null) => {}
        Some(v) => {
            let scale = v.as_f64().filter(|s| s.is_finite() && View::SCALE_RANGE.contains(s)).ok_or_else(|| {
                format!("{method}: `view.scale` must be a number from {} to {}", View::SCALE_RANGE.start(), View::SCALE_RANGE.end())
            })?;
            view.scale = scale;
        }
    }
    if let Some([x, y]) = pair(method, "view.origin", object.get("origin"), |v| v.is_finite())? {
        view.origin = Point::new(x, y);
    }
    let size = pair(method, "view.size", object.get("size"), |v| v.is_finite() && v > 0.0 && v <= MAX_VIEW_SIZE)?.map(|[w, h]| (w, h));
    if let Some(display) = object.get("display").filter(|d| !d.is_null()) {
        options.set_from(display).map_err(|e| format!("{method}: view.display: {e}"))?;
    }
    Ok(Some((view, size)))
}

/// `[a, b]` at `key`, each number passing `ok`; `None` when absent or null.
fn pair(method: &str, key: &str, value: Option<&Value>, ok: impl Fn(f64) -> bool) -> Result<Option<[f64; 2]>, String> {
    let bad = || format!("{method}: `{key}` must be two numbers [a, b] in range");
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(list)) => {
            let [a, b] = list.as_slice() else { return Err(bad()) };
            let a = a.as_f64().filter(|v| ok(*v)).ok_or_else(bad)?;
            let b = b.as_f64().filter(|v| ok(*v)).ok_or_else(bad)?;
            Ok(Some([a, b]))
        }
        Some(_) => Err(bad()),
    }
}

/// What a Primitives click asks for headless: the dialog the window opens for the click's shape. `params` are the
/// click's `{glyph, layer?, side?, x, y, shape}`; the command takes them without `shape`, plus `width` and `height`.
fn primitive_dialog(params: Value) -> Result<Value, String> {
    let Value::Object(mut given) = params else { return Err(format!("{PRIMITIVE_DIALOG}: the click names no glyph")) };
    let command = match given.remove("shape").as_ref().and_then(Value::as_str) {
        Some("ellipse") => "path.addEllipse",
        _ => "path.addRectangle",
    };
    Ok(json!({
        "id": PRIMITIVE_DIALOG,
        "command": command,
        "params": given,
        "defaults": {"width": PRIMITIVE_DEFAULT_SIZE, "height": PRIMITIVE_DEFAULT_SIZE},
    }))
}

/// Modifiers given as a list of names (`["shift", "alt"]`) or as `{shift, alt, cmd, ctrl}`.
fn modifiers(method: &str, value: Option<&Value>) -> Result<Modifiers, String> {
    let bad = || format!("{method}: `mods` must be a list of modifier names (shift, alt, cmd, ctrl)");
    match value {
        None | Some(Value::Null) => Ok(Modifiers::NONE),
        Some(Value::Array(list)) => {
            if list.len() > MAX_MODIFIER_NAMES {
                return Err(bad());
            }
            let names: Vec<&str> = list.iter().map(|v| v.as_str().ok_or_else(bad)).collect::<Result<_, _>>()?;
            Modifiers::from_names(names).map_err(|e| format!("{method}: {e}"))
        }
        Some(v @ Value::Object(_)) => serde_json::from_value(v.clone()).map_err(|_| bad()),
        Some(_) => Err(bad()),
    }
}
