//! The drawing tools of Edit: the outline of the held letter on today's canvas with its tools, snapping and overlays, in the
//! look of the window (`docs/ui-canvas.md` › Drawing). [`super::outline`] puts it into the text.
//!
//! | Module | Holds |
//! |---|---|
//! | [`peeks`] | what one can have on the paper with the letter, changing every weight together, and the keys of both |
//! | [`sight`] | what a click on the paper means |
//! | [`look`] | the canvas in the colours of the window |
//! | [`numbers`] | the sides and the width under the letter |
//! | [`stems`] | how thick the strokes are, at the strokes |
//! | [`build`] | what an empty letter can be built from |
//! | [`behind`] | what stands behind the letter: a related one, other weights, the letter as it was |
//! | [`rules`] | the rulers, and pulling guides out of them |
//! | [`stays`] | why a part does not move, at the pointer |
//! | [`pane`] | the right pane |

mod behind;
mod build;
mod look;
mod numbers;
pub mod pane;
mod peeks;
mod rules;
mod sight;
mod stays;
pub(crate) mod stems;

pub use self::peeks::{select_tool, selects};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Id, Key, Layout, Modifiers, Painter, Rect, Ui};
use glyphcraft_textlayout::Text;
use glyphcraft_tools::{Selection, ToolSettings};
use serde_json::{Value, json};

use self::behind::Behind;
use self::numbers::{Edited, Typing};
use super::held::Held;
use super::layers::{self, Layers};
use crate::app::timing::time;
use crate::app::{GlyphCraftApp, Msg, ViewMsg};
use crate::canvas;
use crate::canvas::camera::Camera;
use crate::canvas::text;
use crate::places::kit::{self, Hint};
use crate::places::shared::pan;
use crate::places::shared::store::View;
use crate::places::tokens::Look;
use crate::places::weights::stem::Stems;
use crate::places::{PlaceCx, Press};
use crate::shell::masters;

craft::ui::words! {
    /// The words of the drawing tools.
    pub struct DrawWords {
        transform: "glyphcraftDraw.transform" = "Transform";
        hand: "glyphcraftDraw.hand" = "Move the view";
        every: "glyphcraftDraw.every" = "Change every weight";
        key_nudge: "glyphcraftDraw.keyNudge" = "nudge";
        key_next: "glyphcraftDraw.keyNext" = "next node";
        key_more_keys: "glyphcraftDraw.keyMoreKeys" = "Right-click";
        key_more: "glyphcraftDraw.keyMore" = "more";
        key_clean: "glyphcraftDraw.keyClean" = "only glyphs";
        key_space: "glyphcraftDraw.keySpace" = "space";
        key_kern: "glyphcraftDraw.keyKern" = "kern";
        key_type: "glyphcraftDraw.keyType" = "Type";
        key_type_does: "glyphcraftDraw.keyTypeDoes" = "glyphs around it";
        key_draw: "glyphcraftDraw.keyDraw" = "draw this glyph";
        key_behind: "glyphcraftDraw.keyBehind" = "show behind it";
        stems: "glyphcraftDraw.stems" = "Stem thickness";
        behind: "glyphcraftDraw.behind" = "Related glyph behind";
        weights: "glyphcraftDraw.weights" = "Other weights behind";
        was_saved: "glyphcraftDraw.wasSaved" = "Saved glyph behind";
        same_as_saved: "glyphcraftDraw.sameAsSaved" = "Same as saved";
        no_related: "glyphcraftDraw.noRelated" = "No related glyph";
        under: "glyphcraftDraw.under" = "Picture under the glyph";
        left: "glyphcraftDraw.left" = "Left side";
        right: "glyphcraftDraw.right" = "Right side";
        width: "glyphcraftDraw.width" = "Width";
        first_stem: "glyphcraftDraw.firstStem" = "First stem";
        last_stem: "glyphcraftDraw.lastStem" = "Last stem";
        /// `{width}` is the thickness the other letters have.
        make: "glyphcraftDraw.make" = "make {width}";
        no_stem: "glyphcraftDraw.noStem" = "No nodes on both sides";
        no_number: "glyphcraftDraw.noNumber" = "Not a number";
        no_size: "glyphcraftDraw.noSize" = "A size is more than 0. Only nodes take 0: it brings them to one line.";
        loops: "glyphcraftDraw.loops" = "It follows this one already";
        /// Said of a sum with letters in it that no side can follow.
        kept: "glyphcraftDraw.kept" = "Kept as a number: {value}";
        /// A letter made of components has the room of its first one, `{base}`.
        aligned: "glyphcraftDraw.aligned" = "Space comes from {base}";
        space_of: "glyphcraftDraw.spaceOf" = "Space of {letter}";
        add_guide: "glyphcraftDraw.addGuide" = "Add a guide";
        guide: "glyphcraftDraw.guide" = "Guide";
        guide_angle: "glyphcraftDraw.guideAngle" = "Angle";
        guide_name: "glyphcraftDraw.guideName" = "Name";
        guide_measures: "glyphcraftDraw.guideMeasures" = "Measure along it";
        guide_here: "glyphcraftDraw.guideHere" = "This glyph";
        guide_every: "glyphcraftDraw.guideEvery" = "Every glyph";
        guide_every_tip: "glyphcraftDraw.guideEveryTip" = "Guide in every glyph";
        guide_locked: "glyphcraftDraw.guideLocked" = "This guide is locked";
        /// At the pointer, when a drag does not move a component: `{name}` is an anchor.
        held_by: "glyphcraftDraw.heldBy" = "Held by {name}.";
        placed: "glyphcraftDraw.placed" = "Placed for you.";
        move_freely: "glyphcraftDraw.moveFreely" = "Move it freely";
        beside: "glyphcraftDraw.beside" = "{name}";
        between: "glyphcraftDraw.between" = "In-between";
        back_to: "glyphcraftDraw.backTo" = "Back to {weight}";
        whole: "glyphcraftDraw.whole" = "Whole glyph";
        one_point: "glyphcraftDraw.onePoint" = "One node";
        points: "glyphcraftDraw.points" = "{count} nodes";
        part: "glyphcraftDraw.part" = "Component {name}";
        part_tip: "glyphcraftDraw.partTip" = "Glyph used inside another glyph; it follows changes of the original";
        anchor: "glyphcraftDraw.anchor" = "Anchor: {name}";
        anchor_tip: "glyphcraftDraw.anchorTip" = "Point where a mark attaches to a base glyph";
        selected: "glyphcraftDraw.selected" = "Selected";
        mirror_across: "glyphcraftDraw.mirrorAcross" = "Mirror across";
        mirror_down: "glyphcraftDraw.mirrorDown" = "Mirror down";
        turn: "glyphcraftDraw.turn" = "Turn by half";
        lines: "glyphcraftDraw.lines" = "Line or outline";
        thickness: "glyphcraftDraw.thickness" = "Thickness";
        as_line: "glyphcraftDraw.asLine" = "Add thickness";
        no_line: "glyphcraftDraw.noLine" = "Remove thickness";
        to_outline: "glyphcraftDraw.toOutline" = "Turn into outline";
        end_flat: "glyphcraftDraw.endFlat" = "Flat";
        end_round: "glyphcraftDraw.endRound" = "Round";
        end_square: "glyphcraftDraw.endSquare" = "Square";
        cut_out: "glyphcraftDraw.cutOut" = "Cut out";
        cut_out_tip: "glyphcraftDraw.cutOutTip" = "A hole in the shapes behind it: keeps both shapes. Subtract makes one shape.";
        make_part: "glyphcraftDraw.makePart" = "Make a component";
        parts: "glyphcraftDraw.parts" = "Components";
        add_part: "glyphcraftDraw.addPart" = "Add Component\u{2026}";
        build: "glyphcraftDraw.build" = "Build from components";
        build_from: "glyphcraftDraw.buildFrom" = "Build from {name}";
        build_missing: "glyphcraftDraw.buildMissing" = "Add {name} and build";
        build_one: "glyphcraftDraw.buildOne" = "Add the component and build";
        build_many: "glyphcraftDraw.buildMany" = "Add {count} components and build";
        build_lacks: "glyphcraftDraw.buildLacks" = "Still to draw: {names}";
        build_unknown: "glyphcraftDraw.buildUnknown" = "Nothing is known to build it from. Add its components yourself.";
        now_draw: "glyphcraftDraw.nowDraw" = "Now draw {names}: it shows here at once";
        open_part: "glyphcraftDraw.openPart" = "Draw {name}";
        other_part: "glyphcraftDraw.otherPart" = "Change base glyph\u{2026}";
        dissolve: "glyphcraftDraw.dissolve" = "Turn into nodes";
        anchors: "glyphcraftDraw.anchors" = "Anchors";
        usual_anchors: "glyphcraftDraw.usualAnchors" = "Add usual anchors";
        changes_with: "glyphcraftDraw.changesWith" = "Changes with it";
        clean_up: "glyphcraftDraw.cleanUp" = "Clean up";
        doubled: "glyphcraftDraw.doubled" = "Doubled nodes";
        slanted: "glyphcraftDraw.slanted" = "Almost straight lines";
        tidy: "glyphcraftDraw.tidy" = "Tidy outline";
        extremes: "glyphcraftDraw.extremes" = "Add Extremes";
        merge: "glyphcraftDraw.merge" = "Remove Overlap";
        combine: "glyphcraftDraw.combine" = "Combine shapes";
    }
}

/// What the canvas was last told to show: the font, the letter and the master.
type Told = (u64, Arc<str>, Option<String>);

pub struct Draw {
    told: Option<Told>,
    /// A drawing was asked for since then, and somebody may have pointed the old window at its own letter.
    away: bool,
    /// The canvas has to show the letter anew, also when it is the one it shows.
    fresh: bool,
    /// Space is held: only the letters show.
    clean: bool,
    /// The Text tool is on: letters type.
    types: bool,
    /// What has the keyboard while the canvas does.
    canvas: Option<Id>,
    /// The thickness of the strokes shows.
    stems: bool,
    behind: Behind,
    /// What the sections of what is held keep.
    held: Held,
    /// A number on the paper is a field; `true` until it has the keyboard.
    entry: Option<(Typing, bool)>,
    /// Tab (`true`) or Shift+Tab ended the typing of this number in this pass.
    tabbed: Option<(Typing, bool)>,
    /// The pointer is on something that stands on the paper.
    over: bool,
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

impl Default for Draw {
    fn default() -> Self {
        Draw {
            told: None,
            away: false,
            fresh: false,
            clean: false,
            types: false,
            canvas: None,
            stems: true,
            behind: Behind::default(),
            held: Held::default(),
            entry: None,
            tabbed: None,
            over: false,
            guide: None,
            lock_told: false,
            stays: None,
            at_layer: None,
            thick: Stems::default(),
            users: None,
            faults: pane::Faults::default(),
            recipe: None,
            measured: None,
        }
    }
}

impl Draw {
    /// Brings the old window's glyph and master in line with the place's, or takes over the glyph the canvas went to.
    fn follow(&mut self, cx: &mut PlaceCx<'_>) {
        let row = Rc::clone(&cx.view.doc.weights);
        let drawn = |id: Option<&str>| row.iter().position(|w| w.drawn.is_some() && w.drawn.as_deref() == id);
        let master = cx.view.weight().and_then(|w| w.drawn.clone());
        let want = (cx.view.doc.id, Arc::clone(&cx.focus.glyph), master);
        let away = std::mem::take(&mut self.away);
        let stands = self.told.as_ref() == Some(&want) && !away;
        let app = cx.old_window();
        let on = app.view.layers.master.clone();
        // Font View in front is Glyphs beside this place, which took the old window for a command at its own weight.
        if !app.view.tabs.font_view_shows()
            && stands
            && on != want.2
            && let Some(on) = on.filter(|id| want.2.is_some() || drawn(Some(id.as_str())).is_some())
        {
            // Another master came from a menu or a shortcut: the row follows, to another width too.
            self.told = None;
            cx.hold_drawing(&on);
            return;
        }
        let app = cx.old_window();
        let shows = app.session.font().ok().and_then(|f| masters::shown_glyph(f, &app.view)).map(|g| g.name.clone());
        let moved = !app.view.tabs.font_view_shows() && stands && shows.as_deref().is_some_and(|s| *s != *want.1);
        if moved && let Some(name) = shows {
            // The person went to another letter on the canvas.
            cx.hold(&name);
            self.told = None;
            return;
        }
        let arrives = app.view.tabs.font_view_shows() || !stands;
        if arrives {
            crate::places::frame::point(app, &want.1, want.2.as_deref());
            if self.told.as_ref().is_none_or(|told| told.1 != want.1) {
                self.behind.leave();
            }
            self.entry = None;
            self.told = Some(want);
        }
        let held = Arc::clone(&cx.focus.glyph);
        if std::mem::take(&mut self.fresh) || (arrives && cx.old_window().view.text.current() != Some(&*held)) {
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
    /// Select tool is on; the other tools draw there. Returns what they say.
    fn on_top(&mut self, ui: &mut Ui, room: Rect, cx: &mut PlaceCx<'_>) -> Option<Edited> {
        let em = cx.view.em();
        let app = cx.old_window();
        let free = peeks::selects(app.view.tool);
        let top = app.models.canvas.glyph.as_ref().map(|g| g.ascender)?;
        let camera = Camera::new(app.view.canvas, top);
        let edited = Edited::of(app, em)?;
        if self.stems {
            self.stems(ui, cx, &edited, &camera, free);
        }
        if cx.old_window().view.display.info {
            // They are typed in whatever tool is on.
            self.numbers(ui, room, cx, &edited, &camera, !edited.beside);
        }
        Some(edited)
    }
}

impl Draw {
    /// The canvas of today with its tools, and over it the numbers, the stems and the rulers, inside a text of Edit. The
    /// canvas is opaque: what Edit painted (the other letters, the height lines) comes in [`Layers::below`].
    pub fn drawing(&mut self, ui: &mut Ui, paper: Id, cx: &mut PlaceCx<'_>, layers: &mut Layers) {
        let look = Look::of(ui);
        self.over = false;
        let room = ui.max_rect();
        let active = cx.active;
        let focused = ui.ctx().memory(|m| m.focused());
        let here = focused.is_none() || focused == self.canvas || focused == Some(paper);
        let app = cx.old_window();
        self.types = canvas::text::text_mode(&app.view);
        self.clean = here && active && !self.types && ui.input(|i| i.key_down(Key::Space));
        let ink = cx.ink;
        let things = if self.clean || self.types { Vec::new() } else { self.behind.things(cx, look) };
        // The Layers panel says what else stands behind, and what of the letter shows.
        let below = RefCell::new(std::mem::take(&mut layers.below));
        let colors = layers.color.held(look, self.clean, cx);
        let shows = (layers.picture_shows(), layers.sketch_shows());
        let chosen = if self.clean || self.types { Vec::new() } else { layers.behind(cx, look) };
        let under = |painter: &Painter, camera: &Camera| {
            painter.extend(below.take());
            behind::paint(&things, ink, painter, camera);
            layers::paint(&chosen, ink, painter, camera);
            if let Some(colors) = &colors {
                colors.paint(painter, camera);
            }
        };
        let GlyphCraftApp { view, models, sent, active_tool, tools, overlays, .. } = cx.old_window();
        let mut tokens = look::tokens(&models.canvas_tokens, look);
        tokens.master_canvas = None;
        // The tint of a letter that is open would lie over its color.
        if let Some(hollow) = tokens.hollow.as_mut().filter(|_| colors.as_ref().is_some_and(|c| c.on)) {
            hollow.glyph = egui::Color32::TRANSPARENT;
        }
        let hinting = canvas::hinting::HintPaint { model: &models.hint_canvas, view: &view.hinting, tokens: &models.hint_tokens };
        let mut display = canvas::text::display(view);
        // Edit paints the lines of the heights, and the colors in the palette that is chosen there.
        (display.metrics, display.metrics_names, display.color) = (false, false, false);
        display.fill_preview &= colors.is_none();
        display.image &= self.behind.picture && shows.0;
        display.background &= shows.1;
        // The numbers of the held points stand in the pane: the ruler tells those of its line only.
        display.coordinates = false;
        if self.clean {
            display = canvas::Display { nodes: false, anchors: false, guides: false, info: false, ..display };
        }
        let mut props = canvas::CanvasProps {
            view: &mut view.canvas,
            model: &models.canvas,
            tokens: &tokens,
            display,
            edit_background: view.edit_background,
            tools: &tools.view,
            text: &models.text,
            compatibility: &models.compatibility,
            tool: active_tool.as_mut(),
            overlays: &overlays.data,
            note: &mut overlays.note,
            anchor: &mut overlays.anchor,
            hinting,
            in_place: true,
            under: &under,
        };
        let id = kit::part(ui, room, "canvas", Layout::top_down(egui::Align::Min), |ui| time("canvas", || canvas::show(ui, &mut props, sent)));
        self.canvas = Some(id);
        if !(self.clean || self.types) {
            self.tell_arrows(room, cx);
        }
        if cx.old_window().active_tool.take_escape() {
            self.put_back(cx);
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
    pub fn point_at_held(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if cx.view.weight().is_none_or(|weight| weight.drawn.is_none()) || cx.view.doc.font.glyph(&cx.focus.glyph).is_none() {
            return false;
        }
        self.follow(cx);
        true
    }

    /// Whether a click at `at` is for the drawing on the canvas: on the letter, a point or anchor of it, or a thing that
    /// stands on the paper.
    pub fn takes_click(&self, app: &GlyphCraftApp, at: egui::Pos2) -> bool {
        self.over || app.models.canvas.glyph.as_ref().is_some_and(|glyph| sight::touches(glyph, app, at))
    }

    /// How thick the strokes of a letter are, for the row of weights.
    pub fn thickness(&self, view: &View, letter: &str) -> String {
        self.thick.of(&view.get(letter), view.em()).map(|t| kit::number(t.round())).unwrap_or_default()
    }

    /// The keys for the line at the bottom: `held` are those of the tool that is on, `None` for Select.
    pub fn keys(&self, ui: &Ui, held: Option<Vec<Hint>>, cx: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<DrawWords>();
        if self.types {
            return vec![Hint::new(words.key_type.as_str(), words.key_type_does.as_str()), Hint::new("Esc", words.key_draw.as_str())];
        }
        let mut keys = held.unwrap_or_else(|| {
            let [_, shift, command] = ToolSettings::default().with_font(&cx.view.doc.font).increments;
            vec![
                Hint::new("\u{2190} \u{2192} \u{2191} \u{2193}", words.key_nudge.as_str()),
                Hint::new("Shift", kit::number(shift)),
                Hint::new(kit::controls::shortcut(ui.ctx(), "Ctrl"), kit::number(command)),
                Hint::new("Tab", words.key_next.as_str()),
            ]
        });
        keys.extend([
            Hint::new("M B W U", words.key_behind.as_str()),
            Hint::new(words.key_more_keys.as_str(), words.key_more.as_str()),
            Hint::new("Space", words.key_clean.as_str()),
            Hint::new(Env::of(ui).words::<pan::PanWords>().drag.as_str(), words.hand.as_str()),
            Hint::new("S", words.key_space.as_str()),
            Hint::new("K", words.key_kern.as_str()),
        ]);
        keys
    }

    /// The canvas takes its keys first: arrows, Tab, Space, Enter, Escape and the deletes. The letters come here.
    pub fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods != Modifiers::NONE {
            return false;
        }
        match press.key {
            // Nothing else goes on while a guide is pulled.
            _ if self.guide.is_some() => {}
            Key::Home => cx.run("editView.previousGlyph", json!({})),
            Key::End => cx.run("editView.nextGlyph", json!({})),
            key => return !press.repeat && self.bar_key(ui, key, cx),
        }
        true
    }

    /// Weights opens a drawing of the letter here: the one of a weight in the row, or one between the weights.
    pub fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.entry = None;
        self.away = true;
        let Some(layer) = at.get("layer").and_then(Value::as_str) else { return };
        if cx.view.doc.font.master(layer).is_ok() {
            self.at_layer = None;
            cx.hold_drawing(layer);
            return;
        }
        let held = Arc::clone(&cx.focus.glyph);
        let master = cx.view.doc.font.glyph(&held).and_then(|g| g.layers.iter().find(|l| l.id == layer)).map(|l| l.master.clone());
        let Some(master) = master else { return };
        // The canvas stays at the weight the drawing belongs to.
        cx.hold_drawing(&master);
        self.at_layer = Some((held, layer.to_string()));
    }

    pub fn settle(&mut self) {
        self.guide = None;
        self.stays = None;
        self.held.settle();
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

/// Puts the letter `held` alone on the canvas, without the text the old window had.
fn show_alone(cx: &mut PlaceCx<'_>, held: &str) {
    let item = text::commands::glyph_item(&cx.view.doc.font, held);
    let app = cx.old_window();
    let mut alone = Text::new();
    if alone.replace(0..0, vec![item]).is_err() {
        return;
    }
    alone.set_cursor(0);
    app.view.text.text = alone;
    text::follow(app);
}

/// Escape on the canvas that no tool took: it closes the panel in front, puts the tool down, lets go of what is selected,
/// and then goes back to the place that led here, else to all letters. Edit without such a place stays, and lets go of the
/// letter.
pub fn escape(app: &mut GlyphCraftApp) -> Result<(), String> {
    let (mut second, mut hints) = (false, false);
    if let Some(mut places) = app.places.take() {
        let press = Press { key: Key::Escape, mods: Modifiers::NONE, repeat: false, text: None };
        let closed = crate::places::frame::panels::key(&mut places, app, press);
        second = places.on_second && places.second.is_some();
        let slot = places.active();
        hints = slot.place == super::DEF.id && slot.made.get(slot.place).is_some_and(|made| made.held_tool() == "hint");
        app.places = Some(places);
        if closed {
            return Ok(());
        }
    }
    if !peeks::selects(app.view.tool) {
        let tool = peeks::select_tool(app.view.display.match_when_editing);
        return app.apply_msg(Msg::View(ViewMsg::SelectTool(tool)));
    }
    // Under the PostScript hints of Edit the canvas selects: that tool is put down like the others.
    if hints {
        let go = json!({ "place": super::DEF.id, "second": second, "tool": "select" });
        return app.apply_msg(Msg::Shell(CommandRef::with_params("places.go", go)));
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
    if !app.tools.selection.is_empty() {
        app.tools.selection = Selection::new();
        return Ok(());
    }
    app.apply_msg(Msg::Shell(CommandRef::with_params("places.go", json!({ "place": to, "second": second }))))
}

#[cfg(test)]
mod tests;
