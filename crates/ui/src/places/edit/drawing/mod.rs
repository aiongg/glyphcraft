//! The drawing tools of Edit: the outline of the held letter on today's canvas with its tools, snapping and overlays, in the
//! look of the window (`docs/ui-canvas.md` › Drawing). [`super::outline`] puts it into the text.
//!
//! | Module | Holds |
//! |---|---|
//! | [`peeks`] | what one can have on the paper with the letter, changing every weight together |
//! | [`sight`] | what a click on the paper means |
//! | [`look`] | the canvas in the colours of the window |
//! | [`numbers`] | the sides and the width under the letter |
//! | [`stems`] | how thick the strokes are, at the strokes |
//! | [`build`] | what an empty letter can be built from |
//! | [`rules`] | the rulers, and pulling guides out of them |
//! | [`stays`] | why a part does not move, at the pointer |
//! | [`unlike`] | the path that keeps the masters from matching by its start node or its direction |
//! | [`pane`] | what Properties shows of a glyph |

pub(crate) mod build;
pub(crate) mod crop;
mod look;
mod numbers;
pub mod pane;
mod peeks;
mod rules;
mod sight;
mod stays;
pub(crate) mod stems;
mod unlike;

pub use self::crop::Cropped;
pub use self::look::drawn;
pub use self::peeks::{change_every, is_select, select_tool, selects, several};
pub use self::sight::{on_component, on_image, takes_press, touches};

use std::cell::RefCell;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Event, Id, Key, Layout, Modifiers, Painter, Rect, Ui};
use glyphcraft_textlayout::Text;
use glyphcraft_tools::options::Measures;
use glyphcraft_tools::{KeyEvent, Selection};
use glyphcraft_window::edit::Crop;
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use self::numbers::{Edited, Typing};
pub(super) use self::rules::add_guide;
use super::layers::{self, Layers};
use crate::app::timing::time;
use crate::app::{GlyphCraftApp, Msg};
use crate::canvas;
use crate::canvas::camera::Camera;
use crate::canvas::text;
use crate::canvas::tools::{ToolInput, bridge};
use crate::places::frame::old_window::Shown;
use crate::places::kit::{self, way};
use crate::places::shared::missing;
use crate::places::tokens::Look;
use crate::places::weights::stem::Stems;
use crate::places::{PlaceCx, Press, used};

/// The keys with which one works on the drawing: they move what is selected, go to the next node and change its type.
const WORKS: [Key; 6] = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::Tab, Key::Enter];

craft::ui::words! {
    /// The words of the drawing tools.
    pub struct DrawWords {
        left: "glyphcraftDraw.left" = "Left side";
        right: "glyphcraftDraw.right" = "Right side";
        width: "glyphcraftDraw.width" = "Width";
        first_stem: "glyphcraftDraw.firstStem" = "First stem";
        last_stem: "glyphcraftDraw.lastStem" = "Last stem";
        /// `{width}` is the thickness the other letters have.
        make: template "glyphcraftDraw.make" = "Set to {width}";
        no_stem: "glyphcraftDraw.noStem" = "No stem here";
        no_number: "glyphcraftDraw.noNumber" = "Not a number";
        loops: "glyphcraftDraw.loops" = "Already follows this glyph";
        /// Said of a sum with letters in it that no side can follow.
        kept: template "glyphcraftDraw.kept" = "Not linked, set to {value}";
        /// A letter made of components has the room of its first one, `{base}`.
        aligned: template "glyphcraftDraw.aligned" = "Space comes from {base}";
        space_of: template "glyphcraftDraw.spaceOf" = "Space of {letter}";
        add_guide: "glyphcraftDraw.addGuide" = "Add Guide";
        guide_locked: "glyphcraftDraw.guideLocked" = "Guide locked";
        /// At the pointer, when a drag does not move a component: `{name}` is an anchor.
        held_by: template "glyphcraftDraw.heldBy" = "Placed by anchor {name}";
        placed: "glyphcraftDraw.placed" = "Placed automatically";
        move_freely: "glyphcraftDraw.moveFreely" = "Disable Automatic Alignment";
        beside: template "glyphcraftDraw.beside" = "{name}";
        between: "glyphcraftDraw.between" = "In-between";
        back_to: template "glyphcraftDraw.backTo" = "Back to {weight}";
        part_tip: "glyphcraftDraw.partTip" = "Glyph used inside another glyph; it follows changes of the original";
        anchor: template "glyphcraftDraw.anchor" = "Anchor: {name}";
        anchor_tip: "glyphcraftDraw.anchorTip" = "Point where a mark attaches to a base glyph";
        parts: "glyphcraftDraw.parts" = "Components";
        add_part: "glyphcraftDraw.addPart" = "Add Component\u{2026}";
        build: "glyphcraftDraw.build" = "Create Composite";
        build_from: template "glyphcraftDraw.buildFrom" = "Create from {name}";
        build_missing: template "glyphcraftDraw.buildMissing" = "Add {name} and Create Composite";
        build_one: "glyphcraftDraw.buildOne" = "Add Glyph and Create Composite";
        build_many: count "glyphcraftDraw.buildMany" = "Add {n} Glyph and Create Composite" | "Add {n} Glyphs and Create Composite";
        build_lacks: template "glyphcraftDraw.buildLacks" = "Still to draw: {names}";
        build_unknown: "glyphcraftDraw.buildUnknown" = "No known components";
        now_draw: template "glyphcraftDraw.nowDraw" = "Draw {names} next. Changes show here.";
        open_part: template "glyphcraftDraw.openPart" = "Draw {name}";
        other_part: "glyphcraftDraw.otherPart" = "Replace Base Glyph\u{2026}";
        dissolve: "glyphcraftDraw.dissolve" = "Decompose Component";
        anchors: "glyphcraftDraw.anchors" = "Anchors";
        usual_anchors: "glyphcraftDraw.usualAnchors" = "Set Default Anchors";
        changes_with: "glyphcraftDraw.changesWith" = "Also changes";
        clean_up: "glyphcraftDraw.cleanUp" = "Clean Up";
        doubled: "glyphcraftDraw.doubled" = "Doubled nodes";
        slanted: "glyphcraftDraw.slanted" = "Almost straight lines";
        tidy: "glyphcraftDraw.tidy" = "Tidy Outline";
        extremes: "glyphcraftDraw.extremes" = "Add Extremes";
        merge: "glyphcraftDraw.merge" = "Remove Overlap";
    }
}

/// What the canvas was last told to show: the font, the letter and the master.
type Told = (u64, Arc<str>, Option<String>);

#[derive(Default)]
pub struct Draw {
    told: Option<Told>,
    /// A drawing was asked for since then, and somebody may have pointed the old window at its own letter.
    away: bool,
    /// The canvas has to show the letter anew, also when it is the one it shows.
    fresh: bool,
    /// Space is held: only the letters show.
    clean: bool,
    /// How much of the lower part of the paper a row lies over.
    covered: f32,
    /// The Text tool is on: letters type.
    types: bool,
    /// What has the keyboard while the canvas does.
    canvas: Option<Id>,
    /// The thickness of the strokes shows.
    stems: bool,
    /// A number on the paper is a field; `true` until it has the keyboard.
    entry: Option<(Typing, bool)>,
    /// Tab (`true`) or Shift+Tab ended the typing of this number in this pass.
    tabbed: Option<(Typing, bool)>,
    /// The pointer is on something that stands on the paper.
    over: bool,
    /// The frame of Crop Picture stood here in the last pass.
    cropped: bool,
    /// A drag inside that frame: the frame and the point of the picture, both as they were at the press.
    crop_press: Option<([f64; 4], (f64, f64))>,
    /// A guide is pulled out of a ruler.
    guide: Option<rules::Pull>,
    /// This drag was told that the guide or the part under it stays.
    lock_told: bool,
    /// The part a drag did not move, while the reason shows.
    stays: Option<stays::Stays>,
    /// A drawing of the letter to go to that is not the one of a weight in the row.
    at_layer: Option<(Arc<str>, String)>,
    thick: Stems,
    users: Option<pane::Users>,
    faults: pane::Faults,
    /// What an empty letter can be built from.
    recipe: Option<build::Kept>,
    measured: Option<stems::Measured>,
}

impl Draw {
    /// Points the old window at the held letter, in the master of its line.
    fn point(&mut self, cx: &mut PlaceCx<'_>) {
        let master = cx.view.weight().and_then(|w| w.drawn.clone());
        let want = (cx.view.doc.id, Arc::clone(&cx.glyph), master);
        let away = std::mem::take(&mut self.away);
        let arrives = away || self.told.as_ref() != Some(&want) || !shows_held(cx);
        if arrives {
            crate::places::frame::point(cx.old_window(), &want.1, want.2.as_deref());
            self.entry = None;
            self.told = Some(want);
        }
        let held = Arc::clone(&cx.glyph);
        if std::mem::take(&mut self.fresh) || (arrives && cx.old_window().view.tab().text.current_glyph() != Some(&*held)) {
            show_alone(cx, &held);
        }
        if let Some((glyph, layer)) = self.at_layer.take()
            && glyph == held
        {
            cx.run("layers.select", json!({ "glyphs": [&*held], "layer": layer }));
        }
    }
}

impl Draw {
    /// What stands at the letter over the canvas: the numbers and the thickness of the strokes. They can be pressed while a
    /// Select tool is on; the other tools draw there. Returns what they say. A glyph that is open inside the letter has no numbers
    /// under it, where the letter stands, and none at its strokes where its place turns it.
    fn on_top(&mut self, ui: &mut Ui, room: Rect, cx: &mut PlaceCx<'_>) -> Option<Edited> {
        let em = cx.view.em();
        let app = cx.old_window();
        let free = peeks::selects(app.view.tool);
        app.models.canvas.glyph.as_ref()?;
        let camera = canvas::tools::apply::camera(app);
        let edited = Edited::of(app, em)?;
        // Measure Stems is about them, whether they show with other tools or not.
        let measures = app.view.tool == "measurement" && app.tools.options.measure == Measures::Stems;
        if (self.stems || measures) && camera.along().is_some() {
            self.stems(ui, cx, &edited, &camera, free);
        }
        if cx.old_window().view.display.info && camera.by.is_none() {
            // They are typed in whatever tool is on.
            self.numbers(ui, room, cx, &edited, &camera, !edited.beside);
        }
        Some(edited)
    }
}

impl Draw {
    /// The canvas of today with its tools, and over it the numbers, the stems and the rulers, inside a text of Edit. The
    /// canvas is opaque: what Edit painted (the other letters, the height lines) comes in [`Layers::below`]. While Space is
    /// held (`clean`) only the letters show. The numbers stay over what is `covered` of the lower part of the paper.
    ///
    /// `crop`: the frame of Crop Picture that stands on the letter. Returns what was done to it.
    pub fn drawing(
        &mut self,
        ui: &mut Ui,
        paper: Id,
        (clean, covered): (bool, f32),
        crop: Option<&Crop>,
        cx: &mut PlaceCx<'_>,
        layers: &mut Layers,
    ) -> Option<Cropped> {
        let look = Look::of(ui);
        self.over = false;
        let room = ui.max_rect();
        let active = cx.active;
        let focused = ui.ctx().memory(|m| m.focused());
        let app = cx.old_window();
        self.types = canvas::text::text_mode(&app.view);
        self.clean = clean && !self.types;
        self.covered = covered;
        // Delete is the canvas's only while it is what was used last, in the slot one works in, and no menu or popover is open
        // over it.
        let covered = used::menu_open(ui.ctx());
        let aside = covered || !active || !used::is_middle(ui.ctx(), cx.slot, cx.place);
        let (held_down, works) = ui.input(|i| {
            let presses = |wants: &dyn Fn(Key, bool) -> bool| {
                i.raw.events.iter().any(|event| matches!(event, Event::Key { key, pressed: true, repeat, .. } if wants(*key, *repeat)))
            };
            (presses(&|key, repeat| repeat && used::is_delete(key)), presses(&|key, _| WORKS.contains(&key)))
        });
        let ink = cx.ink;
        // The Layers panel says what else stands behind, and what of the letter shows.
        let below = RefCell::new(std::mem::take(&mut layers.below));
        let colors = layers.color.held(look, self.clean, cx);
        canvas::images::hide(cx.old_window(), !layers.picture_shows());
        let sketch = layers.sketch_shows();
        let chosen = if self.clean || self.types { Vec::new() } else { layers.behind(cx, look) };
        let behind = layers::draws_behind(cx);
        // The canvas shows something in the background to draw on: the glyph itself stays in sight under it, whatever tool is on.
        let glyph = layers.glyph_under(cx, look);
        let under = |painter: &Painter, camera: &Camera| {
            painter.extend(below.take());
            // These are painted upright: at a glyph that is open inside a letter where it is turned they would lie elsewhere.
            if camera.is_upright() {
                layers::paint(glyph.as_slice(), ink, painter, camera);
                layers::paint(&chosen, ink, painter, camera);
            }
            if let Some(colors) = &colors {
                colors.paint(painter, camera);
            }
        };
        let em = cx.view.em();
        let told = missing::of(ui.ctx(), cx.slot, &cx.glyph);
        let GlyphCraftApp { view, models, sent, active_tool, tools, overlays, .. } = cx.old_window();
        let mut tokens = look::tokens(&models.canvas_tokens, look, view.display.rulers);
        tokens.master_canvas = None;
        if canvas::tools::little_room(view, em) {
            look::small(&mut tokens);
        }
        // The tint of a letter that is open would lie over its color.
        if let Some(hollow) = tokens.hollow.as_mut().filter(|_| colors.as_ref().is_some_and(|c| c.on)) {
            hollow.glyph = egui::Color32::TRANSPARENT;
        }
        if let Some(on) = behind {
            look::in_background(&mut tokens, look, on);
        }
        // The Hint tool must not look like Select.
        let hints_only = view.tool == glyphcraft_tools::hint::ID && !self.clean;
        if hints_only {
            look::under_hints(&mut tokens, look);
        }
        let hint_tokens = look::hint_tokens(&models.hint_tokens, look);
        let hinting = canvas::hinting::HintPaint { model: &models.hint_canvas, view: &view.hinting, tokens: &hint_tokens };
        let mut display = canvas::text::display(view);
        // Edit paints the lines of the heights, and the colors in the palette that is chosen there.
        (display.metrics, display.metrics_names, display.color) = (false, false, false);
        display.fill_preview &= colors.is_none();
        display.background &= sketch;
        // The numbers of the held points stand in the pane: the ruler tells those of its line only.
        display.coordinates = false;
        display.unlike =
            told.filter(|_| !(text::text_mode(view) || view.edits_background())).and_then(|told| unlike::of(&told, models.canvas.glyph.as_ref()?));
        if self.clean {
            display = canvas::Display {
                nodes: false,
                nodes_in_background: false,
                extra_nodes: false,
                path_direction: false,
                unlike: None,
                anchors: false,
                bounding_box: false,
                guides: false,
                annotations: false,
                info: false,
                hints: false,
                master_compatibility: false,
                outline_at_location: false,
                background: false,
                image: false,
                fill_preview: colors.is_none(),
                ..display
            };
        }
        if hints_only {
            display = canvas::Display {
                nodes: false,
                extra_nodes: false,
                path_direction: false,
                unlike: None,
                anchors: false,
                bounding_box: false,
                ..display
            };
        }
        let placed = view.place();
        let edit_background = view.edits_background();
        let mut props = canvas::CanvasProps {
            view: &mut view.canvas,
            placed,
            model: &models.canvas,
            tokens: &tokens,
            display,
            edit_background,
            tools: &tools.view,
            text: &models.text,
            compatibility: &models.compatibility,
            tool: active_tool.as_mut(),
            overlays: &overlays.data,
            note: &mut overlays.note,
            anchor: &mut overlays.anchor,
            hinting,
            in_place: true,
            aside,
            under: &under,
        };
        let layout = Layout::top_down(egui::Align::Min);
        props.tool.set_cropping(crop.is_some());
        let id = way::as_it_is(|| kit::part(ui, room, "canvas", layout, |ui| time("canvas", || canvas::show(ui, &mut props, sent))));
        self.canvas = Some(id);
        used::reads_keys(ui.ctx(), cx.slot, id);
        if !(self.clean || self.types) {
            self.tell_arrows(room, cx);
            if let Some(traced) = layers.traced(cx, look) {
                let app = cx.old_window();
                let camera = app.models.canvas.glyph.is_some().then(|| canvas::tools::apply::camera(app));
                if let Some(camera) = camera.filter(Camera::is_upright) {
                    layers::paint(&[traced], ink, &ui.painter().with_clip_rect(room), &camera);
                }
            }
        }
        if cx.old_window().active_tool.take_escape() {
            self.put_back(cx);
        }
        if cx.old_window().active_tool.take_delete() && !held_down && !covered {
            used::give(ui.ctx(), false);
        }
        if works && active && !covered && (focused == self.canvas || focused == Some(paper)) {
            cx.uses_middle(ui.ctx());
        }
        if focused == Some(paper) {
            // The window gives the keyboard to the paper; here the canvas on it reads the keys.
            let _ = focus::request(ui.ctx(), FocusTarget::Id(id));
        }
        let edited = if self.clean || self.types { None } else { time("numbers", || self.on_top(ui, room, cx)) };
        if !self.clean {
            self.over |= time("rulers", || self.rulers(ui, room, cx, edited.as_ref()));
        }
        if !(self.clean || self.types) {
            self.tell_locked(ui, room, cx);
            self.over |= self.part_stays(ui, room, cx);
        }
        let started = !std::mem::replace(&mut self.cropped, crop.is_some()) && crop.is_some();
        if started {
            // A button that keeps the keyboard would keep Enter.
            let _ = focus::request(ui.ctx(), FocusTarget::Id(id));
        }
        let end = cx.old_window().active_tool.take_crop_end();
        let framed = crop.and_then(|crop| self.cropping(ui, room, crop, cx));
        match end {
            Some(true) => Some(Cropped::Keep),
            Some(false) => Some(Cropped::Leave),
            None => framed,
        }
    }

    /// Forgets what the canvas was last told to show: somebody else may have told it something since.
    pub fn arrive(&mut self) {
        self.told = None;
        self.entry = None;
        self.guide = None;
        self.fresh = true;
    }

    /// Points the canvas at the held letter. `false` while there is no drawing of it to show in this pass: a weight between two
    /// drawings has none of its own.
    ///
    /// Where both sides of the window show Edit there is still one canvas. It goes with the side that was used last, which alone
    /// goes along with what a menu or a shortcut shows in it. The other side has it too while its own letter is the same drawing.
    pub fn point_at_held(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if cx.view.weight().is_none_or(|weight| weight.drawn.is_none()) || cx.view.doc.font.glyph(&cx.glyph).is_none() {
            return false;
        }
        if !cx.active && cx.other == Some(cx.place) {
            // Once this side is used again it points the canvas anew.
            self.told = None;
            return shows_held(cx);
        }
        self.point(cx);
        true
    }

    /// Whether a click at `at` is for the drawing on the canvas: on the letter, a point or anchor of it, or a thing that
    /// stands on the paper.
    pub fn takes_click(&self, app: &GlyphCraftApp, at: egui::Pos2) -> bool {
        self.over || app.models.canvas.glyph.as_ref().is_some_and(|glyph| sight::touches(glyph, app, at))
    }

    /// Whether the pointer is on something that stands on the paper, and a click is for that.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Gives the tool a key the canvas did not hear, as if it had come there: an arrow or Delete from the window of a panel, and
    /// Delete while a control beside the canvas has the keyboard. An arrow may be the own one of a control that has the
    /// keyboard, in the window of a panel too.
    fn unheard(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let deletes = used::is_delete(press.key);
        if !((press.handed && !press.control) || deletes) || (deletes && press.mods.command) || self.types {
            return false;
        }
        // One who went to that control with keys means it, not the drawing.
        if !press.handed && used::walked(ui.ctx()) {
            return false;
        }
        let Some((key, mods)) = bridge::tool_key(press.key, press.mods) else { return false };
        let app = cx.old_window();
        if (deletes && app.active_tool.heard_delete()) || ui.input(|i| i.pointer.any_down()) {
            return true;
        }
        app.sent.push(Msg::Tool(ToolInput::Key(KeyEvent { key, mods, pressed: true })));
        let room = app.view.canvas.rect;
        self.tell_arrows(room, cx);
        ui.ctx().request_repaint();
        true
    }

    /// The canvas takes its keys first: arrows, Tab, Space, Enter, Escape and the deletes. The letters come here, and what
    /// the canvas did not hear.
    pub fn key(&mut self, ui: &Ui, press: Press, layers: &mut Layers, cx: &mut PlaceCx<'_>) -> bool {
        if self.guide.is_none() && self.unheard(ui, press, cx) {
            return true;
        }
        if press.mods != Modifiers::NONE {
            return self.every_key(press, cx);
        }
        match press.key {
            // Nothing else goes on while a guide is pulled.
            _ if self.guide.is_some() => {}
            Key::Home => cx.run("editView.previousGlyph", json!({})),
            Key::End => cx.run("editView.nextGlyph", json!({})),
            key => return !press.repeat && self.bar_key(ui, key, layers),
        }
        true
    }

    /// Weights opens a drawing of the letter here: the one of a weight in the row, or one between the weights.
    pub fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.entry = None;
        self.away = true;
        let Some(layer) = at.get("layer").and_then(Value::as_str) else { return };
        // Edit holds the letter where the master of the drawing is. One of its own there is shown in the next pass.
        let held = Arc::clone(&cx.glyph);
        let font = &cx.view.doc.font;
        let own = font.master(layer).is_err() && font.glyph(&held).is_some_and(|glyph| glyph.layers.iter().any(|own| own.id == layer));
        self.at_layer = own.then(|| (held, layer.to_string()));
    }

    /// What has the keyboard while one draws.
    pub fn board(&self) -> Option<Id> {
        self.canvas
    }

    /// Whether the thickness of the strokes shows.
    pub fn stems_shown(&mut self) -> &mut bool {
        &mut self.stems
    }

    pub fn settle(&mut self) {
        self.guide = None;
        self.stays = None;
    }

    pub fn save(&self) -> Value {
        json!({ "stems": self.stems })
    }

    pub fn restore(&mut self, state: &Value) {
        if let Some(on) = state.get("stems").and_then(Value::as_bool) {
            self.stems = on;
        }
    }
}

/// Whether the canvas shows the held letter in the master of its line.
fn shows_held(cx: &mut PlaceCx<'_>) -> bool {
    let (glyph, master) = (Arc::clone(&cx.glyph), cx.view.weight().and_then(|weight| weight.drawn.clone()));
    Shown::of(cx.old_window()).is(&glyph, master.as_deref())
}

/// Puts the letter `held` alone on the canvas, without the text the old window had.
pub(super) fn show_alone(cx: &mut PlaceCx<'_>, held: &str) {
    let item = text::commands::glyph_item(&cx.view.doc.font, held);
    let app = cx.old_window();
    let mut alone = Text::new();
    if alone.replace(0..0, vec![item]).is_err() {
        return;
    }
    alone.set_cursor(0);
    app.tab(TabAct::Text { text: alone, goes: true });
}

/// Escape on the canvas that no tool took: it closes the panel in front, puts the tool down, lets go of what is selected,
/// and then goes back to the place that led here, else to all letters. Edit without such a place stays, and lets go of the
/// letter.
pub fn escape(app: &mut GlyphCraftApp) -> Result<(), String> {
    let mut second = false;
    if let Some(mut places) = app.places.take() {
        let press = Press { key: Key::Escape, mods: Modifiers::NONE, repeat: false, text: None, handed: false, control: false };
        let closed = crate::places::frame::panels::key(&mut places, app, press);
        second = places.on_second && places.second.is_some();
        app.places = Some(places);
        if closed {
            return Ok(());
        }
    }
    let mut to = crate::places::glyphs::DEF.id;
    if let Some(mut places) = app.places.take() {
        let done = places.with(app, second, |made, cx| made.let_go(cx)).unwrap_or(false);
        to = places.back().map_or(to, |place| place.id);
        app.places = Some(places);
        if done {
            return Ok(());
        }
    }
    if !app.view.selected().selection.is_empty() {
        app.select(Selection::new());
        return Ok(());
    }
    app.apply_msg(Msg::Shell(CommandRef::with_params("places.go", json!({ "place": to, "second": second }))))
}

#[cfg(test)]
mod tests;
