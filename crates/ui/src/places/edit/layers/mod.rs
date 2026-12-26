//! The panel Layers of Edit: the drawing of the glyph with its paths, the range and intermediate drawings, the kept
//! versions, the color layers and the background, as one tree with a row of buttons under it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`tree`] | the rows of the tree |
//! | [`act`] | what presses, drags, menus and buttons do |
//! | [`behind`] | glyphs and pictures behind the drawing |
//! | [`peek`] | the keys and commands that show and hide what stands behind |
//! | [`color`] | adding color layers; the colors are in `edit/color` |
//! | [`take`] | taking a version back: the whole glyph, or the chosen nodes |
//! | [`special`] | adding range and intermediate drawings, and where they apply (card L5) |
//! | [`forms`] | the values of the other rows in Properties |
//! | [`trace`] | tracing the picture, with a look at the outline first |
//! | [`fills`] | how the paths of a full-color layer are painted |
//!
//! Nothing here depends on the tool that is on. [`show`] is the panel's content; [`Layers::behind`], [`Layers::glyph_under`]
//! and [`paint`] put what stands behind under the drawing.

mod act;
pub(super) mod behind;
mod color;
mod fills;
mod forms;
mod peek;
mod solo;
mod special;
mod take;
mod trace;
mod tree;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Color32, Shape, Stroke, Ui};
use glyphcraft_engine::cmd::is_drawing_layer;
use glyphcraft_engine::font_changes::{ChangeKind, FontChange};
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_tools::Selection;
use serde_json::{Value, json};

pub(crate) use self::act::{menu_picked, menu_rows};
pub use self::behind::{Thing, paint};
pub use self::peek::{Peek, differs_from_saved};
pub use self::special::{TAG, place_shown, show_own};
use self::tree::Key;
use super::color::Colors;
use super::{Canvas, again};
use crate::control::OWN;
use crate::places::PlaceCx;
use crate::places::kit::panel::Turn;
use crate::places::kit::{Icon, panel};
use crate::places::properties::Thing as Chosen;
use crate::places::tokens::Look;
use crate::shell::masters;

/// The key of the version that is the glyph as the file has it.
pub(super) const SAVED: &str = "saved";

craft::ui::words! {
    /// The words of the Layers panel of Edit.
    pub struct PaneWords {
        version: template "glyphcraftCanvasLayers.version" = "Version {when}";
        layer: template "glyphcraftCanvasLayers.layer" = "Layer {number}";
        path: template "glyphcraftCanvasLayers.path" = "Path {number}";
        image: "glyphcraftCanvasLayers.image" = "Image";
        background: "glyphcraftCanvasLayers.sketch" = "Background";
        outline: "glyphcraftCanvasLayers.outline" = "Outline";
        picture: "glyphcraftCanvasLayers.picture" = "Picture";
        color: "glyphcraftCanvasLayers.color" = "Color";
        /// What a special drawing is when it is neither of the two below: an end of a property of a smart glyph, or one with
        /// attributes the app does not know.
        smart: "glyphcraftCanvasLayers.smart" = "Smart";
        other: "glyphcraftCanvasLayers.other" = "Other";
        end_min: template "glyphcraftCanvasLayers.endMin" = "{property} min";
        end_max: template "glyphcraftCanvasLayers.endMax" = "{property} max";
        /// The two kinds of special drawings.
        intermediate: "glyphcraftCanvasLayers.intermediate" = "Intermediate";
        range: "glyphcraftCanvasLayers.range" = "Range";
        /// What stands behind the range of a drawing that is of both kinds. `{where}` is its place on the axes.
        between: template "glyphcraftCanvasLayers.between" = "Intermediate: {where}";
        add_between: "glyphcraftCanvasLayers.addBetween" = "Add Intermediate Layer";
        add_alternate: "glyphcraftCanvasLayers.addAlternate" = "Add Range Layer\u{2026}";
        from: "glyphcraftCanvasLayers.from" = "From";
        to: "glyphcraftCanvasLayers.to" = "To";
        from_on: template "glyphcraftCanvasLayers.fromOn" = "From: {axis}";
        to_on: template "glyphcraftCanvasLayers.toOn" = "To: {axis}";
        place_on: template "glyphcraftCanvasLayers.placeOn" = "Position: {axis}";
        /// The row with a check that leaves a drawing of the glyph out of what is calculated between the masters, why it is off
        /// for the default master, and what the pointer is told about a drawing that is left out.
        use_between: "glyphcraftCanvasLayers.useBetween" = "Use Between Masters";
        always_between: "glyphcraftCanvasLayers.alwaysBetween" = "The default master is always used";
        not_between: "glyphcraftCanvasLayers.notBetween" = "Not used between masters";
        to_version: "glyphcraftCanvasLayers.toVersion" = "Turn into Version";
        use_letter: "glyphcraftCanvasLayers.useLetter" = "Move to Top";
        use_points: count "glyphcraftCanvasLayers.usePoints" = "Use {n} Node" | "Use {n} Nodes";
        saved: "glyphcraftCanvasLayers.saved" = "Last Saved";
        as_opened: "glyphcraftCanvasLayers.asOpened" = "As Opened";
        other_fonts: "glyphcraftCanvasLayers.otherFonts" = "Other fonts";
        font_file: "glyphcraftCanvasLayers.fontFile" = "Font File\u{2026}";
        fonts: "glyphcraftCanvasLayers.fonts" = "Fonts";
        no_window: "glyphcraftCanvasLayers.noWindow" = "No file window here";
        full: "glyphcraftCanvasLayers.full" = "Background is full";
        unreadable: template "glyphcraftCanvasLayers.unreadable" = "{file} cannot be read";
        same_as_saved: "glyphcraftCanvasLayers.sameAsSaved" = "Same as saved";
        no_related: "glyphcraftCanvasLayers.noRelated" = "No related glyph";
        no_styles: "glyphcraftCanvasLayers.noStyles" = "No other instance";
        no_style_behind: "glyphcraftCanvasLayers.noStyleBehind" = "No instance in Background";
        /// Copy to Other Masters while the canvas shows a version, a range or a layer to draw on.
        only_drawing: "glyphcraftCanvasLayers.onlyDrawing" = "Select the glyph in Layers: only its drawing is copied to other masters";
        copy_to_background: "glyphcraftCanvasLayers.copyToBackground" = "Copy to Background";
        swap: "glyphcraftCanvasLayers.swap" = "Swap with Background";
        clear: "glyphcraftCanvasLayers.clear" = "Clear Background";
        new_version: "glyphcraftCanvasLayers.newVersion" = "New Version";
        duplicate_version: "glyphcraftCanvasLayers.duplicateVersion" = "Duplicate Version";
        compare_versions: "glyphcraftCanvasLayers.compareVersions" = "Compare Versions\u{2026}";
        to_masters: "glyphcraftCanvasLayers.toMasters" = "Copy to Other Masters";
        edit_base: "glyphcraftCanvasLayers.editBase" = "Edit Base Glyph";
        show_users: template "glyphcraftCanvasLayers.showUsers" = "Show Glyphs Using {glyph}";
        /// Over the glyphs that use a component.
        users_of: template "glyphcraftCanvasLayers.usersOf" = "Glyphs using {glyph}";
        decompose: "glyphcraftCanvasLayers.decompose" = "Decompose Component";
        to_glyph: "glyphcraftCanvasLayers.toGlyph" = "Move to Glyph";
        trace: "glyphcraftCanvasLayers.trace" = "Trace Picture\u{2026}";
        crop: "glyphcraftCanvasLayers.crop" = "Crop Picture";
        replace: "glyphcraftCanvasLayers.replace" = "Replace Picture\u{2026}";
        edit_glyph: "glyphcraftCanvasLayers.editGlyph" = "Edit Glyph";
        group_layers: "glyphcraftCanvasLayers.groupLayers" = "Group Layers";
        ungroup_layers: "glyphcraftCanvasLayers.ungroupLayers" = "Ungroup Layers";
        rename: "glyphcraftCanvasLayers.rename" = "Rename";
        hide_layer: "glyphcraftCanvasLayers.hideLayer" = "Hide Layer";
        show_layer: "glyphcraftCanvasLayers.showLayer" = "Show Layer";
        lock_layer: "glyphcraftCanvasLayers.lockLayer" = "Lock Layer";
        unlock_layer: "glyphcraftCanvasLayers.unlockLayer" = "Unlock Layer";
        delete_layer: "glyphcraftCanvasLayers.deleteLayer" = "Delete Layer";
        new_layer: "glyphcraftCanvasLayers.newLayer" = "New Layer";
        new_group: "glyphcraftCanvasLayers.newGroup" = "New Group";
        /// The sign of the drawing that goes into the font file.
        exported: "glyphcraftCanvasLayers.exported" = "Exported";
        /// Beside the drawing of a color glyph, and what the pointer is told about it.
        fallback: "glyphcraftCanvasLayers.fallback" = "Fallback";
        fallback_told: "glyphcraftCanvasLayers.fallbackTold" = "Shown in apps without color fonts";
        add_glyph: "glyphcraftCanvasLayers.addGlyph" = "Add Glyph to Background";
        add_style: "glyphcraftCanvasLayers.addStyle" = "Add Instance to Background";
        add_picture: "glyphcraftCanvasLayers.addPicture" = "Add Picture to Background";
        add_color: "glyphcraftCanvasLayers.addColor" = "Add Color Layer";
        add_full_color: "glyphcraftCanvasLayers.addFullColor" = "Add Full-Color Layer";
        add_svg: "glyphcraftCanvasLayers.addSvg" = "Add SVG Layer\u{2026}";
        add_bitmap: "glyphcraftCanvasLayers.addBitmap" = "Add Bitmap Layer\u{2026}";
        /// Color layers another master has.
        add_missing: "glyphcraftCanvasLayers.addMissing" = "Add Missing Color Layers";
        find_glyph: "glyphcraftCanvasLayers.findGlyph" = "Find glyph";
        same_left: "glyphcraftCanvasLayers.sameLeft" = "Same left side";
        same_right: "glyphcraftCanvasLayers.sameRight" = "Same right side";
        same_width: "glyphcraftCanvasLayers.sameWidth" = "Same width";
        /// `{typed}` is what was typed for a glyph.
        not_in_font: template "glyphcraftCanvasLayers.notInFont" = "Not in font: {typed}";
    }
}

craft::ui::words! {
    /// The names of the steps that no button here is called by, in English in the history like all of them.
    pub struct StepWords {
        rename_version: "glyphcraftLayerSteps.renameVersion" = "Rename Version";
        rename_layer: "glyphcraftLayerSteps.renameLayer" = "Rename Layer";
        copy_layer: "glyphcraftLayerSteps.copyLayer" = "Copy Layer";
        move_path: "glyphcraftLayerSteps.movePath" = "Move Path";
        copy_path: "glyphcraftLayerSteps.copyPath" = "Copy Path";
        change_range: "glyphcraftLayerSteps.changeRange" = "Change Range";
        change_place: "glyphcraftLayerSteps.changePlace" = "Change Position";
        move_picture: "glyphcraftLayerSteps.movePicture" = "Move Picture";
        rotate_picture: "glyphcraftLayerSteps.rotatePicture" = "Rotate Picture";
        scale_picture: "glyphcraftLayerSteps.scalePicture" = "Scale Picture";
        change_opacity: "glyphcraftLayerSteps.changeOpacity" = "Change Opacity";
        change_fill: "glyphcraftLayerSteps.changeFill" = "Change Fill";
        change_color: "glyphcraftLayerSteps.changeColor" = "Change Color";
        add_color: "glyphcraftLayerSteps.addColor" = "Add Color";
        turn_gradient: "glyphcraftLayerSteps.turnGradient" = "Turn Gradient";
        change_stroke: "glyphcraftLayerSteps.changeStroke" = "Change Stroke";
    }
}

/// Most rows that are lit from outside the panel.
const MAX_LIT: usize = 4_096;

/// Paths and components of a glyph whose rows are to be lit, by their places in the list of shapes of a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Lead {
    glyph: Arc<str>,
    layer: String,
    shapes: Vec<usize>,
}

impl Lead {
    /// From `rows` of what the place was opened at: `{layer, shapes}`, for `glyph`.
    pub fn read(at: &Value, glyph: &Arc<str>) -> Option<Lead> {
        let rows = at.get("rows")?;
        let shapes = rows.get("shapes")?.as_array()?.iter().take(MAX_LIT).filter_map(Value::as_u64);
        let shapes: Vec<usize> = shapes.filter_map(|at| usize::try_from(at).ok()).collect();
        let layer = rows.get("layer")?.as_str()?.to_string();
        (!shapes.is_empty()).then(|| Lead { glyph: Arc::clone(glyph), layer, shapes })
    }
}

/// What the panel keeps: what stands behind, what is shown and selected, and what it read of the font.
pub struct Layers {
    behind: behind::Behind,
    /// The background shows, and in it the outline and the picture.
    background: bool,
    sketch: bool,
    picture: bool,
    /// The layers to draw on that are hidden, by id.
    hidden: HashSet<String>,
    /// The glyph of the last pass.
    held: Arc<str>,
    /// A drawing that was just made and is to be shown.
    new: Option<special::New>,
    /// The rows that are selected, the one pressed first at the start. Empty: the drawing on the canvas is.
    rows: Vec<Key>,
    /// The rows of paths and components pressed last, the one a range starts from first. The canvas selects them, and they are
    /// lit by that, so they are not among the rows. It selects no locked one: such a row is alone here.
    shapes: Vec<Key>,
    /// A path pressed in a drawing the canvas did not show: the glyph, the layer and the shape to select once it does.
    pick: Option<(Arc<str>, String, usize)>,
    /// The rows that a message shows, lit once their drawing is on the canvas.
    lead: Option<Lead>,
    /// While the rows of a message are lit, their layer and whether it has been on the canvas since.
    led: Option<(String, bool)>,
    /// The rows that are folded otherwise than they begin.
    turned: HashSet<Key>,
    renaming: Option<Key>,
    dragged: Option<Key>,
    /// The closed row something is dragged over, and since when.
    spring: Option<(Key, f64)>,
    /// What was on before one eye alone was.
    solo: Option<solo::Solo>,
    /// The glyph whose users are listed under the tree.
    users: Option<Arc<str>>,
    /// The glyph can have a range or an intermediate drawing: the masters of the font blend.
    blends: bool,
    /// The name of the intermediate drawing that stands where a new one would go: it is shown, and none is added.
    stands: Option<String>,
    /// What the menu of the panel was asked for, done when the panel shows.
    asked: Option<&'static str>,
    /// What is to be shown or hidden behind the glyph in the next pass.
    wanted: Vec<Peek>,
    /// The font file one chose for the background, put there in the next pass.
    chosen: Option<Arc<str>>,
    /// For the menu of the panel ([`Layers::peeks`]).
    peeks: [(bool, bool); 3],
    /// The list of the styles one can put behind opens when the panel shows.
    lists_styles: bool,
    /// What is typed into the field that finds a glyph for the background.
    find: String,
    pictures: tree::Pictures,
    trace: trace::Trace,
    /// The row whose values Properties shows, when it has a form. `None` for what Properties reads from the canvas.
    pub selected: Option<Chosen>,
    /// The layer of [`Layers::selected`] once the canvas showed it: the canvas goes there only after the pass of the press.
    been: Option<String>,
    /// The glyph as it was when the drag of a number in Properties began.
    before: Option<Arc<Glyph>>,
    /// The glyph as it was before a color layer was made paler ([`fills::Fills::fade`]).
    strong: Option<Arc<Glyph>>,
    /// What is kept about colors.
    pub color: Colors,
    /// What Edit painted in this pass that stands under the drawing.
    pub below: Vec<Shape>,
}

impl Default for Layers {
    fn default() -> Self {
        Layers {
            behind: behind::Behind::default(),
            background: true,
            sketch: true,
            picture: true,
            hidden: HashSet::new(),
            held: Arc::default(),
            new: None,
            rows: Vec::new(),
            shapes: Vec::new(),
            pick: None,
            lead: None,
            led: None,
            turned: HashSet::new(),
            renaming: None,
            dragged: None,
            spring: None,
            solo: None,
            users: None,
            blends: false,
            stands: None,
            asked: None,
            wanted: Vec::new(),
            chosen: None,
            peeks: [(false, false); 3],
            lists_styles: false,
            find: String::new(),
            pictures: tree::Pictures::default(),
            trace: trace::Trace::default(),
            selected: None,
            been: None,
            before: None,
            strong: None,
            color: Colors::default(),
            below: Vec::new(),
        }
    }
}

impl Layers {
    /// What is kept about a layer of the held glyph is not about one an edit adds, though that can have the id of one that Undo
    /// took back: a new id is made of the glyph and of how many layers it has. Undo and Redo bring back the layer it was.
    pub(super) fn carry(&mut self, change: &FontChange) {
        if !matches!(change.kind, ChangeKind::Edit | ChangeKind::Commit) {
            return;
        }
        let name = change.renames.iter().find(|r| *r.from == *self.held).map_or(&*self.held, |r| &*r.to);
        let Some((old, new)) = change.before.glyph(&self.held).zip(change.after.glyph(name)) else { return };
        if Arc::ptr_eq(old, new) {
            return;
        }
        let had: HashSet<&str> = old.layers.iter().map(|layer| layer.id.as_str()).collect();
        let new: HashSet<&str> = new.layers.iter().map(|layer| layer.id.as_str()).filter(|id| !had.contains(id)).collect();
        self.behind.forget(&new);
        self.color.forget(&new);
        self.hidden.retain(|layer| !new.contains(layer.as_str()));
        if let Some(solo) = &mut self.solo {
            solo.forget(&new);
        }
    }

    /// What belongs to the glyph or the font one left goes.
    fn follow(&mut self, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        let fonts = cx.old_window().session.documents();
        let file = fonts.iter().find(|font| font.id == id).and_then(|font| font.path.as_deref()).map(Path::to_string_lossy);
        let other = self.behind.show_font(id, file.as_deref(), || fonts.iter().map(|font| font.id).collect());
        if self.held == cx.glyph && !other {
            return;
        }
        let first = self.held.is_empty();
        self.held = Arc::clone(&cx.glyph);
        self.behind.leave();
        self.rows.clear();
        self.led = None;
        self.shapes.clear();
        self.pick = None;
        self.turned.clear();
        (self.new, self.selected, self.renaming, self.dragged, self.users) = (None, None, None, None, None);
        self.spring = None;
        if let Some(solo) = &mut self.solo {
            solo.keep_window_wide();
        }
        if !first && cx.old_window().view.edits_background() {
            cx.fire(CommandRef::with_params("path.editBackground", json!({ "on": false })));
        }
    }

    /// Once at the beginning of a pass of Edit, whether the panel is open or not.
    pub fn pass(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.follow(cx);
        self.follow_pick(ui, cx);
        self.trace.pass();
        self.show_wanted(ui, cx);
        self.behind.look(OWN.run(|| cx.app.session.files_seen()));
        self.put_chosen(ui, cx);
        if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            self.behind.reread();
        }
        // What is selected on the canvas shows in Properties instead of a row.
        if !cx.old_window().view.selected().selection.is_empty() {
            self.selected = None;
        }
        if self.selected.as_ref().is_some_and(|row| !self.stands(cx, row)) {
            self.selected = None;
            self.rows.clear();
        }
        let font = Arc::clone(&cx.view.doc.font);
        self.leave_with_canvas(&font, cx);
        // Nor does a layer that is gone, or one of another weight, stay among the rows.
        let drawn = cx.view.weight().and_then(|w| w.drawn.clone());
        if let Some((glyph, master)) = font.glyph(&cx.glyph).zip(drawn.as_deref()) {
            let there = |id: &str| id == master || glyph.layers.iter().any(|l| l.id == id && l.master == master);
            self.rows.retain(|row| act::layer_of(row, master).is_none_or(there));
            // Once the canvas selects something no other row stays lit, since the trash can takes what is lit. The row of what
            // is selected in stays where it has no rows of its own for paths.
            if !cx.old_window().view.selected().selection.is_empty() {
                let on = shown(&font, cx, glyph);
                let sketch = cx.old_window().view.edits_background();
                self.rows.retain(|row| match row {
                    Key::Free(id) | Key::Special(id) | Key::Color(id) => on.as_ref() == Some(id),
                    Key::Outline => sketch,
                    _ => false,
                });
            }
            // A locked shape, which only its row shows as selected, gives way to what is selected on the canvas.
            let locked = |row: &Key| matches!(row, Key::Shape(..)) && act::is_locked(glyph, master, "", row);
            if self.shapes.iter().any(locked) && !cx.old_window().view.selected().selection.is_empty() {
                self.shapes.retain(|key| !locked(key));
            }
            // Nor do the rows a message lit stay once the canvas selects something or shows another layer: what one presses then,
            // such as the trash can, is for that.
            if let Some((layer, been)) = &mut self.led {
                let on = shown(&font, cx, glyph).as_deref() == Some(layer.as_str());
                if !cx.old_window().view.selected().selection.is_empty() || !there(layer) || (*been && !on) {
                    self.rows.retain(|row| !matches!(row, Key::Shape(..)));
                    self.led = None;
                } else {
                    *been |= on;
                }
            }
            if self.lead.as_ref().is_some_and(|lead| there(&lead.layer) || lead.glyph != cx.glyph) {
                self.follow_lead(cx);
            } else if ui.input(|i| i.pointer.any_pressed()) {
                // One goes on with something else before its drawing shows.
                self.lead = None;
            }
        } else if self.led.take().is_some() {
            // Nothing is drawn in the weight that shows.
            self.rows.retain(|row| !matches!(row, Key::Shape(..)));
        }
        if self.new.is_some()
            && let Some(glyph) = cx.view.doc.font.glyph(&cx.glyph).cloned()
        {
            self.show_new(ui, cx, &glyph);
        }
    }

    /// Lights the rows `lead` in the next pass that shows its drawing.
    pub fn lead_to(&mut self, lead: Lead) {
        self.lead = Some(lead);
    }

    /// Lights the rows of [`Layers::lead_to`], unless one has gone to another glyph. What is locked is lit in its row alone, so
    /// nothing is selected on the canvas.
    fn follow_lead(&mut self, cx: &mut PlaceCx<'_>) {
        if let Some(lead) = self.lead.take().filter(|lead| lead.glyph == cx.glyph) {
            act::select(cx, Selection::new());
            self.selected = None;
            self.shapes.clear();
            self.led = Some((lead.layer.clone(), false));
            self.rows = lead.shapes.iter().map(|at| Key::Shape(lead.layer.clone(), *at)).collect();
        }
    }

    /// A row whose layer the canvas showed is left once the canvas shows another one, as after a press in the strip on the weight
    /// that layer belongs to.
    fn leave_with_canvas(&mut self, font: &Font, cx: &mut PlaceCx<'_>) {
        let Some(Chosen::Range(id) | Chosen::Color(id)) = &self.selected else {
            self.been = None;
            return;
        };
        let on = font.glyph(&cx.glyph).and_then(|glyph| shown(font, cx, glyph));
        if on.as_ref() == Some(id) {
            self.been = on;
        } else if self.been.as_ref() == Some(id) {
            (self.selected, self.been) = (None, None);
            self.rows.clear();
        }
    }

    /// Whether the row Properties shows is still there: an undo or another weight takes it away.
    fn stands(&self, cx: &mut PlaceCx<'_>, row: &Chosen) -> bool {
        let font = Arc::clone(&cx.view.doc.font);
        let Some(glyph) = font.glyph(&cx.glyph) else { return false };
        if *row == Chosen::Picture {
            let on = shown(&font, cx, glyph);
            return glyph.layers.iter().any(|l| Some(&l.id) == on.as_ref() && l.info.image.is_some());
        }
        let master = cx.view.weight().and_then(|w| w.drawn.as_deref());
        let layer = |id: &str| glyph.layers.iter().find(|l| l.id == id && Some(l.master.as_str()) == master);
        match row {
            Chosen::Range(id) => layer(id).is_some_and(has_place),
            Chosen::Color(id) => layer(id).is_some(),
            Chosen::Behind(at) => at.parse::<usize>().is_ok_and(|at| at < self.behind.entries.len()),
            _ => true,
        }
    }

    /// The glyph the change `turn` starts from: every step of a drag counts from the glyph as it was at the press.
    fn counted(&mut self, turn: &Turn<f64>, glyph: &Arc<Glyph>) -> Arc<Glyph> {
        match turn {
            Turn::To(_) | Turn::Done(_) => self.before.as_ref().filter(|b| b.name == glyph.name).unwrap_or(glyph).clone(),
            _ => {
                self.before = matches!(turn, Turn::Begin).then(|| Arc::clone(glyph));
                Arc::clone(glyph)
            }
        }
    }

    /// The outlines behind the held glyph, for [`paint`].
    pub fn behind(&mut self, cx: &mut PlaceCx<'_>, look: &Look) -> Vec<Thing> {
        self.follow(cx);
        let mut things = if self.background { self.behind.things(cx, look) } else { self.behind.compared_things(cx, look) };
        let font = Arc::clone(&cx.view.doc.font);
        let held = Arc::clone(&cx.glyph);
        let Some(glyph) = font.glyph(&held) else { return things };
        let Some(master) = cx.view.weight().and_then(|w| w.drawn.clone()) else { return things };
        let shown = shown(&font, cx, glyph).unwrap_or_default();
        let layers = glyph.layers.iter().filter(|l| l.master == master && is_drawing_layer(l));
        for layer in layers.filter(|l| self.background && l.id != shown && !self.hidden.contains(&l.id)) {
            if let Some(drawn) = self.behind.outline(&font, &held, &layer.id) {
                things.push(Thing::line(drawn, Stroke::new(1.25, own_color(look))));
            }
        }
        things
    }

    /// The drawing of the held glyph, pale, while one draws on something in its background, for [`paint`] under everything
    /// else.
    pub fn glyph_under(&mut self, cx: &mut PlaceCx<'_>, look: &Look) -> Option<Thing> {
        let font = Arc::clone(&cx.view.doc.font);
        let held = Arc::clone(&cx.glyph);
        let glyph = font.glyph(&held)?;
        let on = draws_behind(cx)?;
        let shown = shown(&font, cx, glyph)?;
        let layer = glyph.layers.iter().find(|l| l.id == shown)?;
        let drawn = self.behind.outline(&font, &held, if on == DrawsOn::Layer { &layer.master } else { &layer.id })?;
        Some(Thing::filled(drawn, look.pale))
    }

    /// The outline a trace of the glyph's picture would add, while its settings are open, for [`paint`] over the picture.
    pub fn traced(&self, cx: &PlaceCx<'_>, look: &Look) -> Option<Thing> {
        self.trace.outline(&cx.glyph, look)
    }

    /// Whether the glyph's picture is to be painted.
    pub fn picture_shows(&self) -> bool {
        self.background && self.picture
    }

    /// Whether the outline in the background is to be painted.
    pub fn sketch_shows(&self) -> bool {
        self.background && self.sketch
    }

    pub fn save(&self) -> Value {
        json!({ "behind": self.behind.save() })
    }

    pub fn restore(&mut self, state: &Value) {
        if let Some(behind) = state.get("behind") {
            self.behind.restore(behind);
        }
    }

    /// Whether one wants the glyph back that was selected last.
    fn ui(&mut self, ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) -> bool {
        self.follow(cx);
        let words = Env::of(ui).words::<PaneWords>();
        let font = Arc::clone(&cx.view.doc.font);
        let glyph = font.glyph(&cx.glyph).filter(|_| canvas.held().is_some_and(|(_, l)| !l.name.is_empty())).cloned();
        let master = cx.view.weight().and_then(|w| w.drawn.clone());
        // Between two drawings the panel offers one for the place one holds.
        let reaches = special::reaches(&font);
        self.blends = glyph.is_some() && !reaches.is_empty();
        let between = self.blends && master.is_none();
        let standing = glyph.as_deref().and_then(|glyph| special::standing(&font, glyph, cx, &reaches));
        self.stands = standing.map(|layer| {
            let (kind, applies) = special::name(&font, &reaches, layer, &words);
            format!("{kind}: {applies}")
        });
        let here = glyph.zip(master).filter(|(g, m)| g.layer(m).is_some());
        match (self.asked.take(), &here) {
            (Some(asked), Some((glyph, master))) => self.act_menu(ui, cx, asked, glyph, master, &words),
            (Some(asked), None) if between => self.add_special(ui, cx, asked, &words),
            _ => {}
        }
        self.peeks = self.peeks(cx);
        let last = canvas.last_glyph(cx);
        let back = Cell::new(false);
        // The tree and the row under it take turns with the panel.
        let both = RefCell::new((self, cx));
        panel::body_and_foot(
            ui,
            "layers",
            |ui| {
                let (layers, cx) = &mut *both.borrow_mut();
                let stands = layers.stands.clone();
                let (icon, name) = stands.as_deref().map_or((Icon::Plus, words.add_between.as_str()), |name| (Icon::Axis, name));
                if between && panel::Section::bare(ui, "layers.between", |ui| wide(ui, icon, name)) {
                    layers.add_special(ui, cx, "between", &words);
                }
                if let Some(last) = &last {
                    back.set(again::panel(ui, last, cx));
                }
                let Some((glyph, master)) = &here else { return };
                layers.tree(ui, cx, &font, glyph, master, &reaches, &words);
                layers.under(ui, cx, &font, &words);
            },
            |ui| {
                let (layers, cx) = &mut *both.borrow_mut();
                layers.foot(ui, cx, here.as_ref().map(|(g, m)| (&**g, m.as_str())), &words);
            },
        );
        back.get()
    }
}

/// The content of the panel.
pub fn show(ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let mut layers = std::mem::take(&mut canvas.layers);
    let back = layers.ui(ui, canvas, cx);
    canvas.layers = layers;
    if back {
        canvas.select_again(cx);
    }
}

/// A kept copy of a drawing.
pub(super) fn is_version(layer: &Layer) -> bool {
    !layer.is_master_layer() && layer.info.attrs.is_empty() && !is_drawing_layer(layer)
}

/// A special drawing. Every layer of a master has a row: the drawing, a version, a layer to draw on, a color layer, or
/// else here, whatever its attributes. A color layer that is in between or ranged is here as well, for its numbers. Color
/// rows end at 1,024 of a weight, the limit of the color drawing.
pub(super) fn is_special(layer: &Layer) -> bool {
    !layer.is_master_layer() && !layer.info.attrs.is_empty() && (has_place(layer) || !act::is_color(layer))
}

/// Whether `layer` stands in between or over a range: what Properties has numbers for.
pub(super) fn has_place(layer: &Layer) -> bool {
    !layer.info.attrs.coordinates.is_empty() || !layer.info.attrs.axis_rules.is_empty()
}

/// The color of the layers to draw on, on the canvas and in the tree.
pub(super) fn own_color(look: &Look) -> Color32 {
    let [_, _, color] = look.marks;
    color
}

pub(super) fn name_of(layer: &Layer) -> &str {
    layer.info.name.as_deref().unwrap_or_default()
}

/// The id of the drawing the canvas shows for `glyph`.
pub(super) fn shown(font: &Font, cx: &mut PlaceCx<'_>, glyph: &Glyph) -> Option<String> {
    masters::shown_layer(font, cx.old_window().view.tab(), glyph).map(|l| l.id.clone())
}

/// What one draws on in place of the glyph, when that is something in its background.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DrawsOn {
    /// The outline Copy to Background makes.
    Outline,
    /// A layer to draw on.
    Layer,
}

pub fn draws_behind(cx: &mut PlaceCx<'_>) -> Option<DrawsOn> {
    if cx.old_window().view.edits_background() {
        return Some(DrawsOn::Outline);
    }
    let font = Arc::clone(&cx.view.doc.font);
    let glyph = font.glyph(&cx.glyph)?;
    let shown = masters::shown_layer(&font, cx.old_window().view.tab(), glyph)?;
    is_drawing_layer(shown).then_some(DrawsOn::Layer)
}

pub(super) fn edit_sketch(cx: &mut PlaceCx<'_>, on: bool) {
    if cx.old_window().view.edits_background() != on {
        cx.fire(CommandRef::with_params("path.editBackground", json!({ "on": on })));
    }
}

/// A button on the full width: an icon and a few words.
pub(super) fn wide(ui: &mut Ui, icon: Icon, words: &str) -> bool {
    let rect = panel::one(ui);
    panel::Button::new(words).icon(icon).show(ui, rect).clicked()
}

/// A line of quiet words.
pub(super) fn note(ui: &mut Ui, words: &str) {
    panel::empty(ui, words);
}

pub(super) fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

/// Several commands as one undo step.
pub(super) fn batch(cx: &mut PlaceCx<'_>, label: &str, steps: Vec<Value>) {
    if let Some(command) = joined(label, steps) {
        cx.edit(command);
    }
}

/// The command that runs `steps` as one undo step: the only one itself, or a batch.
pub(super) fn joined(label: &str, steps: Vec<Value>) -> Option<CommandRef> {
    match steps.as_slice() {
        [] => None,
        [one] => {
            let command = one.get("command").and_then(Value::as_str)?;
            Some(CommandRef::with_params(command, one.get("params").cloned().unwrap_or_default()))
        }
        _ => Some(CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))),
    }
}

#[cfg(test)]
mod tests;
