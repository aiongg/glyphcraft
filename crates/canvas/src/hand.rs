//! The drawing tools: a [`ToolSession`] of `glyphcraft-editing` gets the pointer and the keys in units of the open letter,
//! and changes the font. A drag is one step of Undo. It works after the window is drawn (`Cx::work`), so what it asks to
//! draw is seen in the next frame.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, PointerButton, Pos2, Response, Ui};
use glyphcraft_components::align::{Standing, standing};
use glyphcraft_editing::ToolSession;
use glyphcraft_editing::marks::ps_marks;
use glyphcraft_editing::target::EditTarget;
use glyphcraft_geom::Point;
use glyphcraft_kit::controls::escape;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::engine::model::{Layer, LayerSide, Shape, shown_metrics};
use glyphcraft_kit::message::after;
use glyphcraft_kit::state::Tab;
use glyphcraft_kit::{Desk, Front, NoteKind, Place as At, Stand, Tool, Value, json, plain, sentence, why_not};
use glyphcraft_tools::annotate::{handle, hits};
use glyphcraft_tools::hint_drag::HintLayout;
use glyphcraft_tools::hit::{Hit, hit_test};
use glyphcraft_tools::knife::{line_end, locked_across};
use glyphcraft_tools::width_drag::Place;
use glyphcraft_tools::{Item, Key, KeyEvent, Modifiers, Overlay, PointerEvent, PointerKind, Scene, Selection, View, side_view};

use crate::edit::Letter;
use crate::inside::can_open;
use crate::menu::{Clicked, Touched, seen, touched};
use crate::naming::Naming;
use crate::notes::{Writing, enter};
use crate::{ANCHORS, BACKGROUND, GUIDES, HINTS, IMAGE, NOTES, Page, SELECTION_BOX, matching};
use glyphcraft_widgets::isolate;

/// The tool for notes that adds none: Select has it while the pointer is on a note.
const NOTE_SELECT: &str = "annotationSelect";
const NOTE_TEXT: &str = "annotationText";
/// How near to a note a click still is on it, in points.
pub(crate) const NEAR: f64 = 4.0;

/// The locked shapes the last line of the Knife went across.
pub(crate) struct LockedCut {
    pub glyph: String,
    pub layer: String,
    pub side: LayerSide,
    pub shapes: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct Hand {
    /// The places of the letter the menu is about.
    pub places: glyphcraft_widgets::Asked,
    tools: ToolSession,
    /// The tool the session was last given.
    given: Option<&'static str>,
    /// The font and revision the tool was last asked about.
    seen: Option<(u64, u64)>,
    /// What the tool asks to draw, in units of the open letter.
    pub overlays: Vec<Overlay>,
    /// The only shapes whose nodes show, while *Focus on Selected Paths* is on.
    pub focus: Option<Vec<usize>>,
    /// The focus is that of an isolated path.
    isolating: bool,
    /// The keys held at the last pointer event: letting ⇧ go counts also while the pointer rests.
    mods: Modifiers,
    /// A drag or a contour is unfinished, or a measured line stands: Esc belongs to the tool then.
    pub busy: bool,
    /// The size of a shape that a click asks for: `{command, params}`.
    pub asks: Option<Value>,
    /// The text of a note that is being typed.
    pub writing: Option<Writing>,
    /// The press that ended the typing is still down: the tools hear nothing of it.
    pub deaf: bool,
    /// What was right-clicked last, for its menu.
    pub right: Option<Clicked>,
    /// The name of an anchor that is being typed.
    pub naming: Option<Naming>,
    /// The next paste is *Paste After*.
    after: bool,
    /// What brings the pasted shapes into the letter, when they lie far outside.
    far: Option<Value>,
    /// What didn't come along with the last paste.
    left_out: Option<String>,
    /// What frees the components that were dragged, and the words that say why they stay.
    held: Option<(String, Value)>,
    /// The press of a drag was told about already.
    told: bool,
    /// Where the Knife was pressed.
    knife_from: Option<Point>,
    pub cut_locked: Option<LockedCut>,
    /// The glyph whose picture is selected.
    image: Option<String>,
    /// The selected width point of a stroke, and its glyph.
    width: Option<(String, Place)>,
    /// What Copy and Cut put on the clipboard.
    copied: Option<String>,
    /// The letter that opens if the press that is down ends as a click.
    next: Option<At>,
    /// The letter the last click opened, until the next one: two clicks bring it large into the window.
    pub opened: Option<At>,
}

/// The letters under a press.
#[derive(Clone, Copy, Default)]
struct Under {
    /// The one in whose box and on whose black it is, other than the open one.
    ink: Option<At>,
    /// It is in the box of the open letter.
    own: bool,
    /// The one in whose box it is, other than the open one.
    boxed: Option<At>,
}

impl Under {
    fn of(page: &Page<'_>, at: Pos2) -> Under {
        let (Some(doc), Some(open)) = (page.cx.doc(), page.cx.tab().and_then(Tab::open_place)) else { return Under::default() };
        let (x, y) = page.canvas(at);
        // The other masters stand in the place of the letters beside the open one.
        let hidden = |line: usize| line == open.line && matching::is_on(page);
        let boxes = || page.plan.letters_at(x, y).map(|letter| letter.at);
        // A letter without a width has no box: its black counts there.
        let on = |letter: &&crate::plan::Letter, scale: f64| {
            let boxed = letter.advance <= 0.0 || (letter.left()..letter.left() + letter.advance).contains(&x);
            boxed
                && letter.part_of.is_none()
                && page
                    .cx
                    .letters
                    .outline(doc, &letter.glyph, &letter.master)
                    .is_some_and(|path| kurbo::Shape::contains(&*path, kurbo::Point::from(page.in_glyph((x, y), letter, scale))))
        };
        let rows = page.plan.rows.iter().filter(|row| row.boxes(y) && row.scale > 0.0 && !hidden(row.line));
        let mut inks = rows.flat_map(|row| row.letters.iter().filter(move |letter| on(letter, row.scale)));
        Under {
            ink: inks.find(|letter| letter.at != open).map(|letter| letter.at),
            own: boxes().any(|place| place == open),
            boxed: boxes().find(|place| *place != open && !hidden(place.line)),
        }
    }

    /// The letter a click here opens. What the open letter has under the pointer goes first, except its picture, which lies
    /// behind the black of the others.
    fn opens(self, touched: Touched) -> Option<At> {
        match touched {
            Touched::Thing => None,
            Touched::Picture => self.ink,
            Touched::Nothing if self.own => self.ink,
            Touched::Nothing => self.ink.or(self.boxed),
        }
    }
}

pub(crate) type Held = Rc<RefCell<Hand>>;

/// One thing the person did.
pub(crate) enum Did {
    Pointer(PointerEvent),
    Key(Key, Modifiers),
    /// Space went down or up while the button is down.
    Space(bool, Modifiers),
    /// A row of the menu Edit.
    Row(&'static str),
    /// The steps of a row of a right-click menu.
    Steps(Vec<Value>),
    Paste(String),
}

/// The tool of the session behind a button; `None` for those that don't draw in the open letter.
pub(crate) fn id_of(tool: Tool, note: NoteKind) -> Option<&'static str> {
    Some(match tool {
        Tool::Select => "select",
        Tool::Lasso => "lasso",
        Tool::Pen => "draw",
        Tool::Pencil => "pencil",
        Tool::Rectangle => "rectangle",
        Tool::Ellipse => "ellipse",
        Tool::Knife => "knife",
        Tool::Rotate => "rotate",
        Tool::Scale => "scale",
        Tool::Measure => "measurement",
        Tool::Note => match note {
            NoteKind::Text => NOTE_TEXT,
            NoteKind::Arrow => "annotationArrow",
            NoteKind::Circle => "annotationCircle",
            NoteKind::Plus => "annotationPlus",
            NoteKind::Minus => "annotationMinus",
        },
        Tool::Text | Tool::Hand | Tool::Zoom => return None,
    })
}

/// Hands what was done on the canvas to the tool. `doubles` is `false` for a double click that
/// opens a letter; the tool still hears that the button is up. `typing`: the keys go to the text of a note. `pans`: the press
/// moves the page, and the tool hears nothing of it.
pub(crate) fn take(ui: &Ui, response: &Response, page: &Page<'_>, held: &Held, doubles: bool, typing: bool, pans: bool) {
    let cx = page.cx;
    // A press on the canvas during typing enters the text of the note, and does nothing else.
    if response.is_pointer_button_down_on() || response.clicked() || response.double_clicked() {
        let written = held.borrow_mut().writing.take();
        if let Some(writing) = written {
            held.borrow_mut().deaf = ui.input(|input| input.pointer.any_down());
            enter(cx, writing);
            return;
        }
    }
    if held.borrow().deaf {
        held.borrow_mut().deaf = ui.input(|input| input.pointer.any_down());
        return;
    }
    let wish = cx.stand.wish.filter(|wish| wish.starts_with("edit."));
    if typing && wish.is_some() {
        // ⌘A and the like mean the text in the field.
        cx.desk(|_, stand| stand.wish = None);
        return;
    }
    // A row of the context menu works with the Hand and Zoom tools too.
    let wished = wish.is_some() || !cx.stand.steps.is_empty();
    let wished = (wished && cx.tool() != Tool::Text).then_some("select");
    let (Some(tool), Some(worked)) = (id_of(cx.tool(), cx.stand.note).or(wished), page.worked()) else { return };
    let (row, letter) = (worked.row, worked.letter);
    let origin = page.origin(&worked);
    let view = View::new(row.scale * page.camera.scale, Point::new(f64::from(origin.x), f64::from(origin.y)));
    let mut did = Vec::new();
    let before = held.borrow().mods;
    // Asked at the press, before the tool deselects.
    let pressed = ui.input(|input| input.pointer.button_pressed(PointerButton::Primary).then(|| input.pointer.press_origin()).flatten());
    let under = pressed.filter(|_| matches!(tool, "select" | "lasso") && !pans).map_or_else(Under::default, |at| Under::of(page, at));
    let clicked = response.clicked();
    if !pans {
        held.borrow_mut().mods = pointer(ui, response, view, doubles, before, &mut did);
    }
    if !typing && !ui.ctx().egui_wants_keyboard_input() {
        glyphcraft_kit::field::page_reads_keys(ui.ctx());
        keys(ui, held.borrow().busy, &mut did);
    }
    if let Some(row) = wish {
        cx.desk(|_, stand| stand.wish = None);
        match row {
            "edit.paste-after" => {
                held.borrow_mut().after = true;
                glyphcraft_kit::controls::ask_paste(ui.ctx());
            }
            "edit.paste" => glyphcraft_kit::controls::ask_paste(ui.ctx()),
            // The tools know what the key takes out: a node, the last one drawn, a note.
            "edit.delete" => did.push(Did::Key(Key::Backspace, Modifiers::NONE)),
            row => did.push(Did::Row(row)),
        }
    }
    if !cx.stand.steps.is_empty() {
        cx.desk(|_, stand| stand.steps.clear());
        did.push(Did::Steps(cx.stand.steps.clone()));
    }
    let (far, left_out) = {
        let mut hand = held.borrow_mut();
        (hand.far.take(), hand.left_out.take())
    };
    match (far, left_out) {
        (Some(params), left_out) => {
            let mut words = "What you pasted lies far outside the letter".to_owned();
            if let Some(left_out) = left_out {
                words = format!("{words}. {left_out}");
            }
            cx.say_with(words, "Move It Here", move |cx| cx.run("selection.move", params));
        }
        (None, Some(left_out)) => cx.say(left_out),
        (None, None) => {}
    }
    let stays = held.borrow_mut().held.take();
    if let Some((words, params)) = stays {
        cx.say_with(words, "Turn Off Alignment", move |cx| cx.run("component.disableAutomaticAlignment", params));
    }
    let fresh = held.borrow().given.is_none_or(|given| given != tool && given != NOTE_SELECT);
    // An undo changes the font while the pointer rests.
    let font = cx.doc().map(|doc| (doc.id, doc.revision));
    let changed = held.borrow().seen != font;
    if did.is_empty() && !fresh && !changed {
        return;
    }
    let (drawing, side) = page.drawing(letter);
    let focus = cx.tab().and_then(|tab| tab.alone()).and_then(|alone| {
        let glyph = cx.font()?.glyph(&worked.glyph)?;
        let layer = glyph.layers.iter().find(|layer| layer.id == drawing)?;
        Some(isolate::own(alone, &side_view(layer, side).shapes))
    });
    let target = EditTarget { glyph: Some(worked.glyph), layer: Some(drawing), master: Some(letter.master.clone()), side, focus };
    let size = (f64::from(page.room.width()), f64::from(page.room.height()));
    let small = page.little_room(row, letter);
    let (held, ctx) = (Rc::clone(held), ui.ctx().clone());
    ui.ctx().request_repaint();
    cx.hand(move |session, desk, stand| {
        let mut hand = held.borrow_mut();
        hand.seen = font;
        let said = hand.work(session, desk, stand, tool, target, (view, size, small), (under, clicked), did);
        if let Some(text) = hand.copied.take() {
            ctx.copy_text(text);
        }
        said
    });
}

/// The notes under a place, the uppermost last, also where the grip of a selected one is.
pub(crate) fn note_at(layer: &Layer, view: &View, at: Point, selection: &Selection) -> Option<usize> {
    let near = view.units(NEAR);
    let on = |(index, note): &(usize, &glyphcraft_kit::engine::model::Annotation)| {
        let grip = handle(note, view).filter(|_| selection.annotations.contains(index));
        hits(note, view, at, near) || grip.is_some_and(|grip| (grip - at).hypot() <= near)
    };
    layer.info.annotations.iter().enumerate().rev().find(on).map(|(index, _)| index)
}

/// A double click beside everything leads out of what is open alone. `false` when it lies on something, or nothing is open.
/// A path is opened alone from its row in *Layers*; a double click on its outline selects it, which the tool does.
fn leads_out(
    session: &Session,
    tab: &mut Tab,
    (glyph, layer, side): (&str, &str, LayerSide),
    focus: Option<&[usize]>,
    view: &View,
    at: Point,
) -> bool {
    let (Ok(font), data) = (session.font(), session.glyph_data().ok()) else { return false };
    let Some(mut scene) = Scene::from_font_side(font, data.as_deref(), glyph, Some(layer), side) else { return false };
    scene.hide_shapes(&session.hidden_shapes);
    scene.focus = focus.filter(|_| tab.alone().is_some()).map(<[usize]>::to_vec);
    hit_test(&scene, view, at, NEAR).is_none() && tab.go_out()
}

/// Opens the component at `at` in its letter; `false` when there is none.
fn enter_component(
    session: &Session,
    tab: &mut Tab,
    (glyph, layer, side): (&str, &str, LayerSide),
    view: &View,
    at: Point,
    said: &mut Option<String>,
) -> bool {
    let (Ok(font), data) = (session.font(), session.glyph_data().ok()) else { return false };
    let Some(scene) = Scene::from_font_side(font, data.as_deref(), glyph, Some(layer), side) else { return false };
    let Some(Hit::Component { shape }) = hit_test(&scene, view, at, NEAR).map(|found| found.hit) else { return false };
    let Some(Shape::Component(part)) = scene.layer.shapes.get(shape) else { return false };
    if font.glyph(&part.glyph).is_none() {
        *said = Some(format!("The font has no glyph {}", part.glyph));
    } else if !can_open(part.affine()) {
        *said = Some(format!("{} is squeezed flat here. Open it in a tab of its own", part.glyph));
    } else {
        tab.go_inside(shape, part.glyph.clone());
    }
    true
}

/// Why a drag of several selected components moves nothing: anchors hold them all. The second value turns their alignment
/// off. For a single one a note stands beside it (`standing.rs`).
fn held(session: &Session, (glyph, layer): (&str, &str), selection: &Selection) -> Option<(String, Value)> {
    let only = Selection::from_items(selection.shapes.iter().map(|shape| Item::Shape(*shape)));
    if selection.shapes.len() < 2 || only != *selection {
        return None;
    }
    let (font, data) = (session.font().ok()?, session.glyph_data().ok()?);
    let of = font.glyph(glyph)?;
    let places = standing(font, &data, of, of.layers.iter().find(|own| own.id == layer)?).ok()?;
    let stays = |shape: &usize| places.iter().any(|(own, why)| own == shape && matches!(why, Standing::Held(_) | Standing::Carries(_)));
    if !selection.shapes.iter().all(stays) {
        return None;
    }
    let words = "Anchors hold these components in their places".to_owned();
    Some((words, json!({ "glyph": glyph, "layer": layer, "components": selection.shapes })))
}

/// The locked shapes of the open drawing that the Knife's line went across.
fn cut_across(session: &Session, (glyph, layer, side): (&str, &str, LayerSide), from: Point, event: &PointerEvent) -> Option<LockedCut> {
    let font = session.font().ok()?;
    let drawn = font.glyph(glyph)?;
    let own = drawn.layers.iter().find(|own| own.id == layer)?;
    let slant = font.master(&own.master).map_or(0.0, |master| shown_metrics::glyph_slant(font, master, Some(drawn), crate::behind::data()));
    let to = line_end(from, event.pos, event.mods.shift, slant);
    let shapes = locked_across(&side_view(own, side).shapes, from, to);
    (!shapes.is_empty()).then(|| LockedCut { glyph: glyph.to_owned(), layer: layer.to_owned(), side, shapes })
}

/// What a tool says, as a person reads it: without the name of the command that refused.
pub(crate) fn in_words(said: &str) -> String {
    let mut own = said;
    while let Some((_, rest)) = own.split_once(": ").filter(|(command, _)| command.contains('.') && !command.contains(' ')) {
        own = rest;
    }
    sentence(why_not(own))
}

impl Hand {
    fn give(&mut self, session: &mut Session, tool: &'static str, said: &mut Option<String>) {
        if self.given != Some(tool) {
            match self.tools.select_tool(session, tool) {
                Ok(_) => self.given = Some(tool),
                Err(e) => *said = Some(e),
            }
        }
    }

    /// Begins to rename the anchor at `at`; `false` when there is none.
    fn name_anchor(&mut self, session: &Session, glyph: &str, (layer, side): (&str, LayerSide), view: &View, at: Point) -> bool {
        let scene = session.font().ok().and_then(|font| Scene::from_font_side(font, None, glyph, Some(layer), side));
        let Some(found) = scene.and_then(|scene| hit_test(&scene, view, at, NEAR)) else { return false };
        let Hit::Anchor { name } = found.hit else { return false };
        self.naming = Some(Naming::rename(glyph, (layer, side), found.at, name));
        true
    }

    /// Selects what was right-clicked. What can't be selected, as it is locked, is left out.
    pub fn take_selection(&mut self, session: &mut Session, target: EditTarget, view: View, selection: Selection) -> Selection {
        self.edit(target);
        self.tools.set_view(view, None);
        self.tools.set_selection(session, selection).selection
    }

    /// Ends the tool: it is chosen anew with the next press, and hears nothing of the one that is down.
    pub fn let_go(&mut self) {
        (self.given, self.deaf, self.busy) = (None, true, false);
    }

    /// Selects the width point a command made or moved.
    pub fn take_width_point(&mut self, session: &mut Session, glyph: &str, place: Place) {
        self.tools.select_width(session, place);
        self.width = Some((glyph.to_owned(), place));
    }

    /// Selects the picture at `at`, as a click with the Select tool does.
    pub fn take_picture(&mut self, session: &mut Session, glyph: &str, at: Point) {
        self.give(session, "select", &mut None);
        let click = [PointerKind::Down, PointerKind::Up].map(|kind| PointerEvent { kind, pos: at, mods: Modifiers::NONE });
        let selected = self.tools.pointer(session, &click).is_ok_and(|report| report.image_selected);
        self.image = selected.then(|| glyph.to_owned());
    }

    /// Works on `target`. The paths in focus stay so in the same drawing; a `target` with a focus is that of an isolated path.
    fn edit(&mut self, mut target: EditTarget) {
        let now = self.tools.edit_target();
        let alone = target.focus.is_some();
        let was = std::mem::replace(&mut self.isolating, alone);
        if !alone {
            let mut same = target.clone();
            same.focus.clone_from(&now.focus);
            target.focus = if was || *now != same { None } else { now.focus.clone() };
        }
        if *now != target {
            self.tools.set_edit_target(target);
        }
    }

    /// Carries out a row of the context menu: commands of the engine, and those about the selection and the focus.
    fn steps(&mut self, session: &mut Session, steps: &[Value]) -> Option<String> {
        let mut said = None;
        for step in steps {
            let (Some(id), params) = (step.get("command").and_then(Value::as_str), step.get("params").cloned().unwrap_or_default()) else { continue };
            if step.get("shell").is_some() || id.starts_with("path.clearFocus") {
                let asked = json!({ "id": id, "params": params });
                if let Some(Err(e)) = self.tools.call(session, "edit.command", &asked) {
                    said = Some(e);
                }
                continue;
            }
            match session.execute(id, &params) {
                Ok(reply) => {
                    said = after(&reply, session.font().ok()).or(said);
                    if let Some(selection) = reply.get("selection").and_then(|selection| Selection::from_reply(selection).ok()) {
                        self.tools.set_selection(session, selection);
                    }
                    if let Some(place) = width_point_of(&reply) {
                        self.tools.select_width(session, place);
                    }
                }
                Err(e) => {
                    said = Some(plain(&e));
                    break;
                }
            }
        }
        said
    }

    /// Keeps what goes to the clipboard.
    fn keep(&mut self, text: Option<String>) -> Option<Selection> {
        self.copied = text;
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn work(
        &mut self,
        session: &mut Session,
        desk: &mut Desk,
        stand: &mut Stand,
        tool: &'static str,
        target: EditTarget,
        (view, size, small): (View, (f64, f64), bool),
        (under, clicked): (Under, bool),
        did: Vec<Did>,
    ) -> Option<String> {
        let Front::Tab(id) = stand.front else { return None };
        let master = target.master.clone()?;
        let (target_glyph, target_layer, side) = (target.glyph.clone()?, target.layer.clone()?, target.side);
        let tab = desk.tab_mut(id)?;
        let mut said = None;
        // What isn't seen can't be touched.
        let notes = stand.on.contains(NOTES);
        for (key, on) in [
            ("annotations", notes),
            ("guides", stand.on.contains(GUIDES)),
            ("background", stand.on.contains(BACKGROUND)),
            ("anchors", stand.on.contains(ANCHORS) && tab.alone().is_none()),
            ("boundingBox", stand.on.contains(SELECTION_BOX)),
            ("hints", stand.on.contains(HINTS)),
            ("showImage", stand.on.contains(IMAGE)),
        ] {
            session.set_view_switch(key, on);
        }
        self.tools.set_view(view, Some(size));
        self.tools.set_little_room(small);
        self.edit(target);
        let (glyph, layer) = (target_glyph, target_layer);
        let alone = self.tools.edit_target().focus.clone().filter(|_| self.isolating);
        let letter = Letter { glyph: &glyph, master: &master, layer: &layer, side, alone: alone.as_deref() };
        // A note that is being dragged keeps its tool from one frame to the next.
        if !(tool == "select" && self.given == Some(NOTE_SELECT)) {
            self.give(session, tool, &mut said);
        }
        if *self.tools.selection() != tab.selection {
            self.tools.set_selection(session, tab.selection.clone());
        }
        let mut opens = None;
        // A glyph that a tool asked to have opened in a tab of its own.
        let mut part = None;
        for did in did {
            match &did {
                Did::Pointer(event) if event.kind == PointerKind::Down => {
                    self.next = None;
                    if (under.ink.is_some() || under.boxed.is_some()) && !event.mods.shift {
                        let edited = (self.tools.edit_target(), self.focus.as_deref());
                        self.next = under.opens(touched(session, stand, edited, self.tools.selection(), &view, event.pos));
                    }
                }
                Did::Pointer(event) if event.kind == PointerKind::Up => {
                    opens = self.next.take().filter(|_| clicked);
                    self.opened = None;
                }
                _ => {}
            }
            let pointed = match &did {
                Did::Pointer(event) if notes && matches!(event.kind, PointerKind::Down | PointerKind::DoubleClick) => {
                    let open = session.font().ok().and_then(|font| font.glyph(&glyph));
                    let open = open.and_then(|glyph| glyph.layers.iter().find(|own| own.id == layer));
                    open.and_then(|open| note_at(&side_view(open, side), &view, event.pos, self.tools.selection()))
                }
                _ => None,
            };
            // With Select a note is taken like everything else: what lies on the outline comes first.
            if tool == "select" {
                let on_note = match &did {
                    Did::Pointer(event) if event.kind == PointerKind::Down => {
                        pointed.is_some() && {
                            let data = session.glyph_data().ok();
                            let mut scene = session.font().ok().and_then(|font| seen(font, data.as_deref(), self.tools.edit_target(), stand));
                            if let Some(scene) = &mut scene {
                                scene.hide_shapes(&session.hidden_shapes);
                            }
                            scene.is_some_and(|scene| hit_test(&scene, &view, event.pos, NEAR).is_none())
                        }
                    }
                    Did::Key(..) => !self.tools.selection().annotations.is_empty(),
                    Did::Pointer(event) if event.kind == PointerKind::Move => false,
                    _ => self.given == Some(NOTE_SELECT),
                };
                self.give(session, if on_note { NOTE_SELECT } else { tool }, &mut said);
            }
            let report = match did {
                Did::Pointer(PointerEvent { kind: PointerKind::DoubleClick, .. }) if pointed.is_some() => {
                    self.writing = pointed.and_then(|index| Writing::of(session, &glyph, (&layer, side), index, false));
                    continue;
                }
                Did::Pointer(PointerEvent { kind: PointerKind::DoubleClick, pos, .. })
                    if tool == "select" && stand.on.contains(ANCHORS) && self.name_anchor(session, &glyph, (&layer, side), &view, pos) =>
                {
                    continue;
                }
                Did::Pointer(PointerEvent { kind: PointerKind::DoubleClick, pos, .. })
                    if tool == "select" && tab.alone().is_none() && enter_component(session, tab, (&glyph, &layer, side), &view, pos, &mut said) =>
                {
                    // The next frame has the component in hand; the rest of what was done here meant the letter around it.
                    (self.overlays, self.busy, self.image, self.width) = (Vec::new(), false, None, None);
                    return said;
                }
                // A double click beside what is open alone leads back.
                Did::Pointer(PointerEvent { kind: PointerKind::DoubleClick, pos, .. })
                    if tool == "select" && leads_out(session, tab, (&glyph, &layer, side), self.tools.edit_target().focus.as_deref(), &view, pos) =>
                {
                    self.tools.set_selection(session, tab.selection.clone());
                    continue;
                }
                Did::Pointer(event) => {
                    let count = |session: &Session| {
                        let layers = &session.font().ok()?.glyph(&glyph)?.layers;
                        layers.iter().find(|own| own.id == layer).map(|own| side_view(own, side).info.annotations.len())
                    };
                    let before = count(session);
                    let report = self.tools.pointer(session, &[event]);
                    if tool == "knife" {
                        match event.kind {
                            PointerKind::Down => (self.knife_from, self.cut_locked) = (Some(event.pos), None),
                            PointerKind::Up => {
                                self.cut_locked = self.knife_from.take().and_then(|from| cut_across(session, (&glyph, &layer, side), from, &event));
                            }
                            _ => {}
                        }
                    }
                    match event.kind {
                        PointerKind::Down => self.told = false,
                        PointerKind::Drag if tool == "select" && !self.told && !event.mods.alt => {
                            self.told = true;
                            if side == LayerSide::Foreground {
                                self.held = held(session, (&glyph, &layer), self.tools.selection());
                            }
                        }
                        _ => {}
                    }
                    if let (NOTE_TEXT, PointerKind::Up, Some(before), Some(now)) = (tool, event.kind, before, count(session))
                        && now == before + 1
                    {
                        self.writing = Writing::of(session, &glyph, (&layer, side), before, true);
                    }
                    report
                }
                Did::Steps(steps) => {
                    said = self.steps(session, &steps).or(said);
                    continue;
                }
                Did::Row("edit.select-all") if tool.starts_with("annotation") => {
                    self.tools.key(session, KeyEvent::press(Key::Char('a'), Modifiers::CMD)).map(|(report, _)| report)
                }
                Did::Row(row) => {
                    let now = self.tools.selection().clone();
                    let done = match row {
                        "edit.select-all" => Ok(letter.all(session, &now)),
                        "edit.deselect-all" => {
                            self.tools.deselect_all(session);
                            continue;
                        }
                        // The row of the picture in Layers.
                        "edit.select-picture" => {
                            self.tools.select_image(session);
                            continue;
                        }
                        "edit.duplicate" => letter.duplicate(session, &now),
                        // The picture is selected in the tools, not in the selection.
                        "edit.copy" | "edit.copy-picture" => {
                            let picture = row == "edit.copy-picture" || self.tools.image_selected();
                            // With nothing selected the whole letter goes, so say which one.
                            let whole = !picture && now == Selection::new();
                            letter.copy(session, &now, picture).map(|text| {
                                if whole && text.is_some() {
                                    let note = format!("Copied {}", letter.glyph);
                                    said = Some(note);
                                }
                                self.keep(text)
                            })
                        }
                        "edit.cut" | "edit.cut-picture" => {
                            let picture = row == "edit.cut-picture" || self.tools.image_selected();
                            letter.cut(session, &now, picture).map(|text| self.keep(text))
                        }
                        _ => Ok(None),
                    };
                    match done {
                        Ok(selection) => Ok(self.tools.set_selection(session, selection.unwrap_or(now))),
                        Err(e) => Err(e),
                    }
                }
                Did::Paste(text) => {
                    let now = self.tools.selection().clone();
                    let after = std::mem::take(&mut self.after);
                    letter.paste(session, &now, &text, after).map(|pasted| {
                        self.far = pasted.back;
                        // With the button of what lies far outside there is one message for both.
                        self.left_out = pasted.left_out;
                        self.tools.set_selection(session, pasted.selection.unwrap_or(now))
                    })
                }
                Did::Space(on, mods) => {
                    let event = if on { KeyEvent::press(Key::Space, mods) } else { KeyEvent::release(Key::Space, mods) };
                    self.tools.key(session, event).map(|(report, _)| report)
                }
                Did::Key(key, mods) => self.tools.key(session, KeyEvent::press(key, mods)).map(|(report, _)| {
                    let _ = self.tools.key(session, KeyEvent::release(key, mods));
                    report
                }),
            };
            match report {
                Ok(report) => {
                    if let Some((command, params)) =
                        report.dialog.as_ref().and_then(|asked| Some((asked.get("window")?.as_str()?, asked.get("params")?)))
                    {
                        part = self.windowed(session, (&glyph, &master, &layer, side), command, params, &mut said).or(part);
                    }
                    self.asks = report.dialog.filter(|dialog| dialog.get("command").is_some()).or(self.asks.take());
                    said = report.status.or_else(|| report.errors.into_iter().next()).or(said);
                }
                Err(e) => said = Some(e),
            }
        }
        let report = self.tools.report(session, Vec::new());
        (self.overlays, self.focus, self.busy) = (report.overlays, report.focus, report.busy || self.tools.open());
        tab.selection = report.selection;
        self.width = report.width_point.map(|place| (glyph.clone(), place));
        self.image = report.image_selected.then_some(glyph);
        if let Some(place) = opens {
            tab.open_at(place);
            self.opened = Some(place);
            (self.overlays, self.busy, self.image, self.width) = (Vec::new(), false, None, None);
        }
        if let Some(name) = part
            && let Some(id) = desk.open(std::slice::from_ref(&name))
        {
            stand.front = Front::Tab(id);
        }
        said.map(|said| in_words(&said))
    }

    /// Carries out a command of a tool that acts on the window; a glyph to open is returned.
    fn windowed(
        &mut self,
        session: &mut Session,
        (glyph, master, layer, side): (&str, &str, &str, LayerSide),
        command: &str,
        params: &Value,
        said: &mut Option<String>,
    ) -> Option<String> {
        let font = session.font().ok()?;
        let drawing = side_view(font.glyph(glyph)?.layers.iter().find(|own| own.id == layer)?, side);
        let at = |key: &str| params.get(key).and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
        let part = match command {
            "anchor.editName" => {
                let name = params.get("anchor").and_then(Value::as_str)?;
                self.naming = Naming::of(font, glyph, (layer, side), name);
                return None;
            }
            "hint.ps.selectNextHint" | "hint.ps.selectPreviousHint" => {
                let edited =
                    EditTarget { glyph: Some(glyph.to_owned()), layer: Some(layer.to_owned()), master: Some(master.to_owned()), side, focus: None };
                let marks = ps_marks(session, &edited, true, HintLayout::default());
                let selected = marks.selected(self.tools.selection());
                let forward = command == "hint.ps.selectNextHint";
                let from = *if forward { selected.last() } else { selected.first() }?;
                let count = marks.hints.len();
                let next = if forward { from.saturating_add(1) } else { from.checked_add(count.saturating_sub(1))? }.checked_rem(count)?;
                self.tools.set_selection(session, Selection::from_items([Item::Hint(next)]));
                return None;
            }
            "component.editBaseGlyph" => match drawing.shapes.get(at("component")?) {
                Some(Shape::Component(component)) => component.glyph.to_string(),
                _ => return None,
            },
            _ => {
                let hint = at("corner").or_else(|| at("segmentComponent")).or_else(|| at("brush"))?;
                used_glyph(drawing.info.hints.get(hint)?)?.1.to_owned()
            }
        };
        if font.glyph(&part).is_none() {
            *said = Some(format!("The font has no glyph {part}"));
            return None;
        }
        Some(part)
    }

    /// The selected width point of the open letter.
    pub fn width_point(&self, tab: &Tab) -> Option<Place> {
        let (glyph, place) = self.width.as_ref()?;
        (tab.open_letter() == Some(glyph.as_str()) && tab.selection.is_empty()).then_some(*place)
    }

    /// Whether the picture behind the open letter is selected.
    pub fn image_selected(&self, tab: &Tab) -> bool {
        self.image.is_some() && self.image.as_deref() == tab.open_letter() && tab.selection.is_empty()
    }
}

/// What the pointer did in this frame, in units of the letter. `before` are the keys held in the last frame; the ones held
/// now are returned.
pub(crate) fn pointer(ui: &Ui, response: &Response, view: View, doubles: bool, before: Modifiers, did: &mut Vec<Did>) -> Modifiers {
    let place = |at: Pos2| view.to_font(Point::new(f64::from(at.x), f64::from(at.y)));
    let (mods, pressed, released, down, latest, moved) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            mods(input.modifiers),
            pointer.button_pressed(PointerButton::Primary).then(|| pointer.press_origin()).flatten(),
            pointer.button_released(PointerButton::Primary),
            pointer.button_down(PointerButton::Primary),
            pointer.latest_pos(),
            pointer.delta() != egui::Vec2::ZERO || mods(input.modifiers) != before,
        )
    });
    let mut say = |kind, at: Pos2| did.push(Did::Pointer(PointerEvent { kind, pos: place(at), mods }));
    // The press belongs to the canvas when nothing over it took it.
    let own = response.is_pointer_button_down_on() || response.drag_stopped() || response.clicked();
    if let Some(at) = pressed.filter(|_| own) {
        say(PointerKind::Down, at);
    }
    let Some(at) = latest else { return mods };
    // Space held during a drag moves what is drawn.
    let space = ui.input(|input| {
        input.events.iter().rev().find_map(|event| match event {
            Event::Key { key: egui::Key::Space, pressed, repeat: false, .. } => Some(*pressed),
            _ => None,
        })
    });
    if let Some(on) = space.filter(|_| own && down) {
        did.push(Did::Space(on, mods));
    }
    let mut say = |kind, at: Pos2| did.push(Did::Pointer(PointerEvent { kind, pos: place(at), mods }));
    if own && moved && (down || released) {
        say(PointerKind::Drag, at);
    }
    if own && released {
        say(PointerKind::Up, at);
        if doubles && response.double_clicked() {
            say(PointerKind::DoubleClick, at);
        }
    }
    if !own && moved && response.hovered() {
        say(PointerKind::Move, at);
    }
    mods
}

/// The keys held with another one. Off a Mac ⌘ is Control: with Alt it is ⌃, alone it is ⌘.
fn held_keys(m: egui::Modifiers) -> Modifiers {
    if cfg!(target_os = "macos") {
        return mods(m);
    }
    Modifiers { shift: m.shift, alt: m.alt, cmd: m.ctrl && !m.alt, ctrl: m.ctrl && m.alt }
}

fn mods(m: egui::Modifiers) -> Modifiers {
    Modifiers { shift: m.shift, alt: m.alt, cmd: m.command, ctrl: m.ctrl }
}

/// The keys of the tools: arrows move, Delete takes out, Tab goes to the next node. Esc is the tool's while it draws.
pub(crate) fn keys(ui: &Ui, busy: bool, did: &mut Vec<Did>) {
    if busy && escape(ui) {
        did.push(Did::Key(Key::Escape, Modifiers::NONE));
    }
    did.extend(glyphcraft_kit::field::page_tabs(ui.ctx()).into_iter().map(|held| Did::Key(Key::Tab, held_keys(held))));
    ui.input(|input| {
        for event in &input.events {
            if let Event::Paste(text) = event {
                did.push(Did::Paste(text.clone()));
            }
            let Event::Key { key, pressed: true, modifiers, .. } = event else { continue };
            let key = match key {
                egui::Key::ArrowLeft => Key::Left,
                egui::Key::ArrowRight => Key::Right,
                egui::Key::ArrowUp => Key::Up,
                egui::Key::ArrowDown => Key::Down,
                egui::Key::Delete => Key::Delete,
                egui::Key::Backspace => Key::Backspace,
                egui::Key::Tab => Key::Tab,
                egui::Key::Enter => Key::Return,
                _ => continue,
            };
            did.push(Did::Key(key, held_keys(*modifiers)));
        }
    });
}

/// `widthPoint` of a command's reply: the shape, the node that ends the segment, the point's number there.
fn width_point_of(reply: &Value) -> Option<Place> {
    let at = |k: usize| reply.get("widthPoint")?.get(k)?.as_u64().and_then(|n| usize::try_from(n).ok());
    Some((at(0)?, at(1)?, at(2)?))
}
