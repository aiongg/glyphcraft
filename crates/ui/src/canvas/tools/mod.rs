//! The pointer tools on the canvas: `glyphcraft_tools::Toolbox` behind the canvas's active-tool slot.
//!
//! [`bridge::ToolBridge`] sits in the slot. Craft's `ToolHost` hands it the canvas's press, drags, hover and keys, and
//! it posts each one in the edited glyph's font units as `Msg::Tool`. `drain` passes them to [`apply::input`], which
//! runs the toolbox on the edited glyph's scene and the selection and carries out its answer in order: interaction
//! steps as `Msg::Preview`, commands as `Msg::Run` (or shell and tool messages), selection and view changes directly.
//! Each event sees what the one before it did. [`overlays`] paints the selection and the tool's overlays as layers.
//!
//! The selection belongs to the edited glyph's layer on the edited side (decision 0004: the engine never stores it).
//! A command that returns a `selection` of that layer replaces it; after any other it names the same things as before,
//! and an undo or redo that changes the glyph brings back what was selected in it then (`glyphcraft_editing::past`).

pub mod apply;
pub mod bridge;
pub mod options;
pub mod overlays;
pub mod targets;
pub mod tokens;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft::behavior::CursorIcon;
use glyphcraft_editing::past::{Live, Parked, Past};
use glyphcraft_editing::{EditTarget, SceneOptions};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Font, Glyph, Layer, LayerSide, Master};
use glyphcraft_tools::options::Measures;
use glyphcraft_tools::toolbox::Keyboard;
use glyphcraft_tools::{Held, KeyEvent, Modifiers, Output, Overlay, OverlayKind, PointerEvent, PointerKind, Scene, Selection, ToolOptions, Toolbox};

use crate::app::carry::Names;
use crate::app::{GlyphCraftApp, ViewState};
use crate::shell::masters;

/// Input for the active tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolInput {
    /// A pointer event in the edited glyph's font units.
    Pointer(PointerEvent),
    /// The modifier keys changed while the pointer stood still.
    Modifiers(Modifiers),
    /// A key going down or coming up.
    Key(KeyEvent),
}

impl ToolInput {
    /// Whether it only passes by: the pointer over the canvas with no button down, or a modifier key, which may be held for a
    /// field that has the keyboard. What a tool does on it goes through `GlyphCraftApp::apply_msg` as messages of their own.
    pub fn passes_by(&self) -> bool {
        match self {
            ToolInput::Pointer(event) => event.kind == PointerKind::Move,
            ToolInput::Modifiers(_) => true,
            ToolInput::Key(_) => false,
        }
    }
}

/// What the selection belongs to: the document, the edited glyph, its active layer and the edited side.
pub use glyphcraft_editing::Target;

/// What the canvas's tool layers paint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolView {
    pub selection: Selection,
    /// The paths whose nodes alone show and take the selection (`path.focusOnSelectedPath`).
    pub focus: Option<Vec<usize>>,
    /// What the active tool asks the canvas to draw, in font units.
    pub overlays: Vec<Overlay>,
    /// The edited glyph's placed images and the selected one (`canvas::images::refresh` keeps it).
    pub images: crate::canvas::images::ImagePaint,
    /// The selection's box, the transformation origin and the smart handles (`canvas::bounding_box::refresh` keeps them).
    pub marks: crate::canvas::bounding_box::Marks,
    /// The marks that attach at the selected anchors (`canvas::mark_cloud::refresh` keeps it).
    pub cloud: crate::canvas::mark_cloud::Cloud,
    /// The active tool is one under which Fill Preview fills the edited glyph: Text, Hand or Zoom.
    pub fills: bool,
    /// Select is on and at rest: a handle with a locked angle has its lock beside it.
    pub locks: bool,
    /// The pointer's shape over the canvas: what the active tool does there.
    pub cursor: CursorIcon,
}

/// What a Select tool has under the pointer, as far as the pointer's shape tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Over {
    #[default]
    Nothing,
    /// A point, a handle, an anchor or a component. A drag moves it unless it is locked, which a component is too that
    /// automatic alignment places.
    Thing { locked: bool },
    /// A PostScript hint, under the Hint tool.
    Hint,
    /// A guide at an angle in degrees.
    Guide { angle: f64, locked: bool },
    /// The handle in the middle of a side of the box around the selection; `level`: of the top or the bottom.
    Side { level: bool },
}

/// The arrows across a guide at `angle` degrees.
pub fn across_guide(angle: f64) -> CursorIcon {
    match (angle / 45.0).round().rem_euclid(4.0) as u8 {
        1 => CursorIcon::ResizeNwSe,
        2 => CursorIcon::ResizeHorizontal,
        3 => CursorIcon::ResizeNeSw,
        _ => CursorIcon::ResizeVertical,
    }
}

/// The tools' side of the app: the toolbox, the selection and the running interaction.
pub struct Tools {
    pub toolbox: Toolbox,
    /// What the options bar sets for the tools.
    pub options: ToolOptions,
    pub selection: Selection,
    pub focus: Option<Vec<usize>>,
    /// The document, glyph, layer and side the selection belongs to.
    target: Option<Target>,
    /// The selection when the running interaction began: put back when it is cancelled. `Some` while an interaction
    /// a tool began runs.
    before: Option<Selection>,
    /// Which weights do not get the change that is shown before it is kept, for the status line.
    left_out: Option<String>,
    /// A tool works with the pointer now: what it draws, erases, cuts or moves is for the master in use
    /// (`shell::every_master`). A key, such as Delete, is no work of the pointer, but for Backspace, which takes back the
    /// last node of a path that is being drawn.
    pub by_tool: bool,
    /// That Backspace works now.
    pub by_key: bool,
    /// The document the tools were last brought in line with, which what they have open belongs to.
    document: Option<u64>,
    /// The glyph, layer and side they were brought in line with then.
    drawn_at: Option<Target>,
    /// What a gesture that ended with its tab ([`Tools::park`]) finished, such as a contour drawn so far: [`apply::take_up`] adds it.
    ended: Output,
    /// The document revision the selection was last checked against.
    checked: Option<(u64, u64)>,
    /// The selection as the last check left it: another one is looked through for what is locked.
    vetted: Selection,
    /// What the canvas showed at that check.
    shown: Option<SceneOptions>,
    /// The modifiers the toolbox last saw.
    mods: Modifiers,
    /// The edited side's placed image is selected (`canvas::images`); it belongs to the same target as the selection.
    pub image: bool,
    /// What the pointer is over.
    pub over: Over,
    /// The selected smart components' handles and sizes.
    pub smart: glyphcraft_editing::SmartCache,
    /// What [`ToolView::cloud`] was worked out from.
    pub cloud: crate::canvas::mark_cloud::CloudCache,
    /// What [`ToolView::marks`] was worked out from.
    pub marks_key: Option<crate::canvas::bounding_box::MarksKey>,
    /// The nodes last selected on the foreground of each glyph that has some, by document and glyph
    /// ([`Tools::remembered`]).
    nodes: BTreeMap<(u64, String), Nodes>,
    /// What was selected around the undo steps, in every tab.
    past: Past,
    /// What the tool layers paint; [`Tools::refresh`] copies it from the state above.
    pub view: ToolView,
}

/// The nodes last selected in a glyph.
#[derive(Debug)]
struct Nodes {
    held: Held,
    /// The layer they are on.
    layer: String,
}

impl Nodes {
    fn of(glyph: &Glyph, layer: &str, points: &BTreeSet<(usize, usize)>) -> Option<Nodes> {
        let selection = Selection { points: points.clone(), ..Selection::default() };
        let held = Held::of(&selection, glyph.layers.iter().find(|one| one.id == layer)?, LayerSide::Foreground, &[]);
        Some(Nodes { held, layer: layer.to_string() })
    }

    /// Their numbers in `glyph`; `None` unless all are there.
    fn on(&self, glyph: &Glyph) -> Option<BTreeSet<(usize, usize)>> {
        let layer = glyph.layers.iter().find(|one| one.id == self.layer)?;
        Some(self.held.on(layer, LayerSide::Foreground, &[]).points).filter(|points| points.len() == self.held.count_of_nodes())
    }
}

/// Most glyphs whose last node selection is remembered.
const MAX_REMEMBERED: usize = 4096;

impl Default for Tools {
    fn default() -> Self {
        let mut toolbox = Toolbox::new();
        toolbox.set_keyboard(keyboard());
        Tools {
            toolbox,
            options: ToolOptions::default(),
            selection: Selection::new(),
            focus: None,
            target: None,
            before: None,
            left_out: None,
            by_tool: false,
            by_key: false,
            document: None,
            drawn_at: None,
            ended: Output::default(),
            checked: None,
            vetted: Selection::new(),
            shown: None,
            mods: Modifiers::NONE,
            image: false,
            over: Over::Nothing,
            smart: glyphcraft_editing::SmartCache::default(),
            cloud: crate::canvas::mark_cloud::CloudCache::default(),
            marks_key: None,
            nodes: BTreeMap::new(),
            past: Past::default(),
            view: ToolView::default(),
        }
    }
}

/// Where the modifier keys come from: a Mac keeps Command and Control apart.
fn keyboard() -> Keyboard {
    if cfg!(target_os = "macos") { Keyboard::Mac } else { Keyboard::Other }
}

/// The selection of an Edit View tab that is not showing (`shell::tabs`), with the path focus and what they belong to.
#[derive(Clone, Debug, Default)]
pub struct ParkedSelection {
    selection: Selection,
    focus: Option<Vec<usize>>,
    target: Option<Target>,
    past: Parked,
}

impl ParkedSelection {
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// Keeps the selection on its glyph under the name it has now.
    pub(crate) fn rename_glyph(&mut self, names: &Names<'_>) {
        rename_target(&mut self.target, names);
        self.past.rename_glyph(|name| names.new_name(name).map(str::to_string));
    }
}

fn rename_target(target: &mut Option<Target>, names: &Names<'_>) {
    if let Some(target) = target {
        names.glyph(&mut target.glyph);
    }
}

impl Tools {
    /// Whether a path is being drawn: begun with the Draw tool, and neither closed nor left yet.
    pub fn drawing(&self) -> bool {
        self.toolbox.active_id() == "draw" && self.toolbox.open()
    }

    /// The nodes last selected in the edit view in `glyph` of document `document`, by shape and node, as `glyph` is now;
    /// `None` when none were, when the selection was last cleared there, or when one of them can't be found any more.
    pub fn remembered(&self, document: u64, glyph: &Arc<Glyph>) -> Option<BTreeSet<(usize, usize)>> {
        let of = |t: &&Target| t.document == Some(document) && t.glyph == glyph.name && t.side == LayerSide::Foreground;
        let shown = self.target.as_ref().filter(of);
        let found = match shown {
            Some(target) => {
                let was = self.past.glyph()?;
                if Arc::ptr_eq(was, glyph) {
                    Some(self.selection.points.clone())
                } else {
                    Nodes::of(was, &target.layer, &self.selection.points)?.on(glyph)
                }
            }
            None => self.nodes.get(&(document, glyph.name.clone()))?.on(glyph),
        };
        found.filter(|points| !points.is_empty())
    }

    /// Remembers the nodes selected in the glyph the selection belongs to, before it leaves that glyph.
    fn remember(&mut self) {
        let Some(target) = &self.target else { return };
        let Some(document) = target.document else { return };
        if target.side != LayerSide::Foreground {
            return;
        }
        let key = (document, target.glyph.clone());
        let Some(glyph) = self.past.glyph().filter(|_| !self.selection.points.is_empty()) else {
            self.nodes.remove(&key);
            return;
        };
        if (self.nodes.len() < MAX_REMEMBERED || self.nodes.contains_key(&key))
            && let Some(nodes) = Nodes::of(glyph, &target.layer, &self.selection.points)
        {
            self.nodes.insert(key, nodes);
        }
    }

    /// [`Past::follow`] for the target the selection belongs to, in the tab `tab`, which shows.
    fn follow(&mut self, session: &Session, tab: Option<u64>) {
        let live = Live { selection: &mut self.selection, focus: &mut self.focus, image: &mut self.image };
        if self.past.follow(session, tab, self.target.as_ref(), live) {
            self.recheck();
        }
    }

    /// [`Past::go_to_changed`].
    pub fn go_to_changed(&mut self) {
        self.past.go_to_changed();
    }

    /// [`Past::checked`]: what [`apply::sync`] left of the selection is what is selected.
    fn left(&mut self) {
        self.past.checked(&Live { selection: &mut self.selection, focus: &mut self.focus, image: &mut self.image });
    }

    /// Lets go of the placed image, which can't be selected any more.
    pub fn drop_image(&mut self) {
        self.image = false;
        self.past.image_gone();
    }

    /// Selects `selection`, whose numbers are of the drawing the command makes that runs next. Undo brings back what is
    /// selected now. A view posts [`ViewMsg::SelectForNext`](crate::app::ViewMsg::SelectForNext) right before the command.
    pub fn select_for_next(&mut self, session: &Session, tab: Option<u64>, selection: Selection) {
        self.follow(session, tab);
        self.expect_next(selection);
    }

    fn expect_next(&mut self, selection: Selection) {
        self.past.expect_next(selection.clone());
        self.selection = selection;
    }

    /// The command [`Tools::select_for_next`] selected for has run or failed. When it changed nothing, what was selected
    /// before is selected again.
    pub fn settle(&mut self) {
        self.past.settle(&mut self.selection);
    }

    /// Has the next [`apply::sync`] check the selection: it was replaced by one nothing has checked.
    pub fn recheck(&mut self) {
        self.shown = None;
    }

    /// Takes the selection out, leaving none: its tab `tab` goes behind another, or its font does. A gesture in progress, a
    /// path being drawn and what a tool has picked end here: the tab that comes may edit a target of its own that
    /// [`apply::sync`] finds unchanged. A running interaction is not cancelled: the tab keeps what was selected before the
    /// previews.
    pub fn park(&mut self, session: &Session, tab: Option<u64>) -> ParkedSelection {
        self.remember();
        let ended = self.toolbox.cancel();
        self.ended.extend(ended);
        self.checked = None;
        self.before = None;
        let live = Live { selection: &mut self.selection, focus: &mut self.focus, image: &mut self.image };
        let past = self.past.park(session, tab, live);
        // A tab's image selection is not kept: the image is selected again with a click.
        self.image = false;
        ParkedSelection {
            selection: std::mem::replace(&mut self.selection, Selection::new()),
            focus: self.focus.take(),
            target: self.target.take(),
            past,
        }
    }

    /// Keeps the selection of the tab that shows on its glyph under the name it has now.
    pub(crate) fn rename_glyph(&mut self, names: &Names<'_>) {
        rename_target(&mut self.target, names);
        rename_target(&mut self.drawn_at, names);
        self.past.rename_glyph(|name| names.new_name(name).map(str::to_string));
    }

    /// Keeps the nodes remembered for the glyphs of `document` with them.
    pub(crate) fn rename_remembered(&mut self, document: u64, names: &Names<'_>) {
        let renamed: Vec<_> = self.nodes.keys().filter(|(of, name)| *of == document && names.new_name(name).is_some()).cloned().collect();
        // All are taken out first: two glyphs can have exchanged their names.
        let taken: Vec<_> = renamed.into_iter().filter_map(|key| Some((names.new_name(&key.1)?.to_string(), self.nodes.remove(&key)?))).collect();
        self.nodes.extend(taken.into_iter().map(|(name, nodes)| ((document, name), nodes)));
    }

    /// Puts a tab's selection back: the tab shows again.
    pub fn restore(&mut self, parked: ParkedSelection) {
        self.checked = None;
        self.before = None;
        self.selection = parked.selection;
        self.focus = parked.focus;
        self.target = parked.target;
        self.past.restore(parked.past);
    }
}

impl Tools {
    /// Copies the selection, the focus and the active tool's overlays into [`Tools::view`], when they changed.
    pub fn refresh(&mut self) {
        let mut overlays = self.toolbox.overlays();
        if self.options.measure == Measures::Sides {
            // The height may come from the options bar while the pointer stands elsewhere.
            for overlay in &mut overlays {
                if let Overlay::Line { kind: OverlayKind::Ruler, from, to } = overlay {
                    (from.y, to.y) = (self.options.measure_height, self.options.measure_height);
                }
            }
        }
        let view = ToolView {
            selection: self.selection.clone(),
            focus: self.focus.clone(),
            overlays,
            images: self.view.images.clone(),
            marks: self.view.marks.clone(),
            cloud: self.view.cloud.clone(),
            fills: matches!(self.toolbox.active_id(), "text" | "hand" | "zoom"),
            locks: self.toolbox.active_id() == "select" && !self.toolbox.busy(),
            cursor: self.cursor(),
        };
        if view != self.view {
            self.view = view;
        }
    }

    fn cursor(&self) -> CursorIcon {
        match self.toolbox.active_id() {
            "text" => CursorIcon::Text,
            "hand" if self.toolbox.busy() => CursorIcon::Grabbing,
            "hand" => CursorIcon::Grab,
            "zoom" if self.mods.alt => CursorIcon::ZoomOut,
            "zoom" => CursorIcon::ZoomIn,
            "draw" | "pencil" | "pixel" | "rectangle" | "ellipse" | "measurement" | "knife" | "lasso" => CursorIcon::Crosshair,
            // The eraser itself stands there in its size (`overlays`).
            "erase" => CursorIcon::None,
            _ => match self.over {
                Over::Guide { angle, locked: false } => across_guide(angle),
                Over::Thing { locked: false } => CursorIcon::Move,
                Over::Hint => CursorIcon::PointingHand,
                // With Cmd the drag moves the side along itself.
                Over::Side { level } if self.mods.cmd => {
                    if level {
                        CursorIcon::ResizeHorizontal
                    } else {
                        CursorIcon::ResizeVertical
                    }
                }
                Over::Thing { .. } | Over::Guide { .. } | Over::Side { .. } | Over::Nothing => CursorIcon::Default,
            },
        }
    }

    /// Whether a tool is changing something with the button down.
    pub fn changes(&self) -> bool {
        self.before.is_some()
    }

    /// The document, glyph, layer and side the selection belongs to.
    pub fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }
}

/// What the canvas asks to edit: the shown glyph, the layer the Layers panel or the edited text item picked for it, the
/// current master, the edited side and the path focus.
pub fn edit_target(font: &Font, view: &ViewState, focus: Option<&Vec<usize>>) -> EditTarget {
    let mut edit = EditTarget { glyph: view.glyph.clone(), layer: None, master: view.layers.master.clone(), side: side(view), focus: focus.cloned() };
    let glyph = glyphcraft_editing::target::edited_glyph(font, &edit).and_then(|name| font.glyph(name));
    edit.layer = glyph.and_then(|g| masters::shown_layer(font, &view.layers, g)).map(|l| l.id.clone());
    edit
}

/// What the canvas shows, for the tool in use.
pub fn scene_options(view: &ViewState) -> SceneOptions {
    let on = &view.display;
    let options = SceneOptions {
        background: on.background,
        guides: on.guides,
        extra_nodes: on.extra_nodes,
        nodes: on.nodes,
        anchors: on.anchors,
        annotations: on.annotations,
    };
    options.for_tool(view.tool)
}

/// The glyph the canvas edits: the shown one, else the font's first.
pub fn edited_glyph<'a>(font: &'a Font, view: &ViewState) -> Option<&'a str> {
    glyphcraft_editing::target::edited_glyph(font, &EditTarget { glyph: view.glyph.clone(), ..EditTarget::default() })
}

/// The edited side of the layer.
pub fn side(view: &ViewState) -> LayerSide {
    if view.edit_background { LayerSide::Background } else { LayerSide::Foreground }
}

/// The active layer: the edited glyph's layer the Layers panel picked (`layers.select`), else its layer of the
/// current master (`view.selectMaster`). The canvas draws it and the tools edit it.
pub fn active_layer<'a>(font: &'a Font, view: &ViewState) -> Option<&'a Layer> {
    glyphcraft_editing::target::active_layer(font, &edit_target(font, view, None))
}

/// The active layer's master, else the current master: its metric lines, zones and curve tension apply.
pub fn active_master<'a>(font: &'a Font, view: &ViewState) -> Option<&'a Master> {
    glyphcraft_editing::target::active_master(font, &edit_target(font, view, None))
}

/// `selection`, which is of what the canvas edits now, by ids; an empty one where no layer is edited.
pub fn held(app: &GlyphCraftApp, selection: &Selection) -> Held {
    let Some((font, layer)) = app.session.font().ok().and_then(|font| Some((font, active_layer(font, &app.view)?))) else { return Held::default() };
    let global = active_master(font, &app.view).map(|master| master.guides.as_slice()).unwrap_or_default();
    Held::of(selection, layer, side(&app.view), global)
}

/// What the canvas edits now: the edited glyph's active layer, on the edited side.
pub fn target(session: &Session, view: &ViewState) -> Option<Target> {
    glyphcraft_editing::target::resolve_active(session, &edit_target(session.font().ok()?, view, None))
}

/// From this height of the em on the screen on, in points, every handle of a glyph and the names of its anchors show.
const ROOM: f64 = 240.0;

/// Whether the edited glyph is so small on the canvas of a place that only the handles of selected nodes show.
pub fn little_room(view: &ViewState, em: f64) -> bool {
    view.scale() * em < ROOM
}

/// The handles of `scene` that are not drawn, for the tools to leave alone.
pub fn hide_handles(scene: &mut Scene<'_>, app: &GlyphCraftApp) {
    let small = |font: &Font| little_room(&app.view, f64::from(font.units_per_em));
    if app.places.is_some() && app.session.font().is_ok_and(small) {
        scene.hidden_handles = glyphcraft_tools::apart::hidden_handles(&scene.layer, &app.tools.selection);
    }
}

/// The scene the tools work on: the edited side of the edited glyph's active layer, as the canvas shows it.
/// `data` is the session's glyph data, so the snapped metric lines are the drawn ones. A glyph that is open inside a letter
/// is seen from there ([`Scene::placed_by`]).
pub fn scene<'a>(font: &'a Font, data: Option<&GlyphData>, view: &ViewState, focus: Option<&Vec<usize>>) -> Option<Scene<'a>> {
    let scene = glyphcraft_editing::target::scene(font, data, &edit_target(font, view, focus), scene_options(view))?;
    Some(match view.stands() {
        Some(placed) => scene.placed_by(placed.by, &placed.hangs),
        None => scene,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod attach_tests;
