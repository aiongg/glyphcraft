//! The tools that draw, cut, measure, hint and take notes: the held letter open on today's canvas, inside its text
//! (`docs/ui-canvas.md` › Drawing). The canvas, its tools and the pane are those of [`Draw`]; this lends them the view of
//! the text.

mod more;
mod options;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, Label};
use egui::{Key, Order, PointerButton, Ui};
use serde_json::{Value, json};

use self::options::{Hints, note_tool};
use super::color::gaps;
use super::hit::Hit;
use super::texts::Spot;
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::app::catalog::SELECT_TOOL;
use crate::canvas::hinting::INSTRUCTOR;
use crate::places::draw::{Draw, select_tool, selects};
use crate::places::kit::{Hint, Icon};
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, gap};
use crate::places::{Place, PlaceCx, Press, inset};

/// Letters can be drawn from this many points per em on the screen on: their points can still be told apart. Smaller
/// ones stay filled, and a press comes near to them.
const AIM: f64 = 40.0;
/// How many passes today's canvas may take to show another letter.
const WAIT: u8 = 8;

pub const DEF: ToolDef = ToolDef {
    id: "outline",
    buttons: &[
        Button::new("select", Icon::Select, Key::V, |ui| word(ui, |w| &w.select)),
        Button::new("lasso", Icon::Lasso, Key::L, |ui| word(ui, |w| &w.lasso)).late(),
        Button::new("scale", Icon::Scale, Key::S, |ui| word(ui, |w| &w.scale)).shifted(),
        Button::new("rotate", Icon::Rotate, Key::R, |ui| word(ui, |w| &w.rotate)).shifted(),
        Button::new("pen", Icon::Pen, Key::P, |ui| word(ui, |w| &w.pen)),
        Button::new("rapid", Icon::Rapid, Key::P, |ui| word(ui, |w| &w.rapid)).shifted(),
        Button::new("spiro", Icon::Spiro, Key::C, |ui| word(ui, |w| &w.spiro)).shifted(),
        Button::new("pencil", Icon::Pencil, Key::N, |ui| word(ui, |w| &w.pencil)),
        Button::new("thickness", Icon::Stems, Key::T, |ui| word(ui, |w| &w.thickness)).shifted(),
        Button::new("pixel", Icon::Pixel, Key::X, |ui| word(ui, |w| &w.pixel)).late(),
        Button::new("shapes", Icon::Rectangle, Key::O, |ui| word(ui, |w| &w.rectangle)),
        Button::new("oval", Icon::Oval, Key::O, |ui| word(ui, |w| &w.oval)).shifted(),
        Button::new("knife", Icon::Knife, Key::E, |ui| word(ui, |w| &w.knife)).late(),
        Button::new("eraser", Icon::Eraser, Key::E, |ui| word(ui, |w| &w.eraser)).shifted(),
        Button::new("measure", Icon::Ruler, Key::R, |ui| word(ui, |w| &w.measure)),
        Button::new("note", Icon::Note, Key::N, |ui| word(ui, |w| &w.note)).shifted(),
        Button::new("hint", Icon::Hint, Key::H, |ui| word(ui, |w| &w.hint)).shifted(),
        Button::new("interpolate", Icon::Curves, Key::I, |ui| word(ui, |w| &w.interpolate)).shifted(),
    ],
    make: || {
        Box::new(Outline {
            draw: Draw::lent(),
            button: None,
            seen: None,
            ready: false,
            waits: 0,
            hints: Hints::default(),
            lit: false,
            note: "annotationText",
        })
    },
};

fn word(ui: &Ui, pick: fn(&EditWords) -> &Label) -> String {
    pick(&Env::of(ui).words::<EditWords>()).as_str().to_string()
}

/// The tools of today's canvas behind the buttons that always have the same one ([`Outline::behind`]).
const BEHIND: &[(&str, &str)] = &[
    ("lasso", "lasso"),
    ("scale", "scale"),
    ("rotate", "rotate"),
    ("pen", "draw"),
    ("rapid", "rapid"),
    ("spiro", "spiro"),
    ("pencil", "pencil"),
    ("thickness", "thickness"),
    ("pixel", "pixel"),
    ("shapes", "rectangle"),
    ("oval", "ellipse"),
    ("knife", "knife"),
    ("eraser", "erase"),
    ("measure", "measurement"),
    ("interpolate", "higherOrderInterpolation"),
];

/// The drawing tools.
struct Outline {
    draw: Draw,
    /// The button that is on.
    button: Option<&'static str>,
    /// The tool of today's canvas in the last pass, to notice when a menu or Escape changes it.
    seen: Option<&'static str>,
    /// The canvas shows the held letter in this pass.
    ready: bool,
    /// The passes that went by since today's canvas was asked for the held letter.
    waits: u8,
    /// The kind of hints the Hint tool sets.
    hints: Hints,
    /// The Hint tool made the hints visible, and hides them again.
    lit: bool,
    /// The tool for notes that was on last.
    note: &'static str,
}

/// The button that stands for a tool of today's canvas.
fn button_of(tool: &str) -> Option<&'static str> {
    if note_tool(tool).is_some() {
        return Some("note");
    }
    if tool == INSTRUCTOR {
        return Some("hint");
    }
    let named = BEHIND.iter().find(|(_, behind)| *behind == tool).map(|(button, _)| *button);
    named.or_else(|| selects(tool).then_some("select"))
}

/// Whether the held letter has a drawing at the weight one holds. A font may leave a letter out of a weight it draws; then
/// the nearest weight that has it is held, one pass later.
fn is_drawn(ui: &Ui, cx: &mut PlaceCx<'_>) -> bool {
    let doc = Rc::clone(&cx.view.doc);
    let Some(glyph) = doc.font.glyph(&cx.focus.glyph) else { return false };
    let Some(held) = doc.weights.get(cx.focus.weight) else { return false };
    let has = |weight: &Weight| weight.drawn.as_deref().is_some_and(|id| glyph.layer(id).is_some());
    if has(held) {
        return true;
    }
    let far = |weight: &Weight| (weight.along - held.along).abs();
    let near = doc.weights.iter().enumerate().filter(|(_, weight)| has(weight)).min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
    if let Some((weight, _)) = near {
        cx.hold_weight(weight);
        ui.ctx().request_repaint();
    }
    false
}

impl Outline {
    /// The tool of today's canvas behind `button`. Select goes by the weights a change is for, also under PostScript
    /// hints, which it moves.
    fn behind(&self, button: &str, every: bool) -> &'static str {
        match button {
            "note" => self.note,
            "hint" if self.hints == Hints::TrueType => INSTRUCTOR,
            _ => BEHIND.iter().find(|(id, _)| *id == button).map_or_else(|| select_tool(every), |(_, tool)| *tool),
        }
    }

    /// `button` is on: hints show while one sets them, notes from the first one on.
    fn show_for(&mut self, button: &str, cx: &mut PlaceCx<'_>) {
        let display = &cx.old_window().view.display;
        let (hints, notes) = (display.hints, display.annotations);
        if button == "hint" && !hints && !self.lit {
            self.lit = true;
            cx.run("view.showHints", json!({ "on": true }));
        } else if button != "hint" && std::mem::take(&mut self.lit) {
            cx.run("view.showHints", json!({ "on": false }));
        }
        if button == "note" && !notes {
            cx.run("view.showAnnotations", json!({ "on": true }));
        }
    }

    /// Points today's canvas at the held letter. `true` when it can be drawn where it stands in this pass. What says no for
    /// longer than a pass: a character the font lacks, a letter no weight has a drawing of, and one too small to aim at.
    fn point(&mut self, ui: &Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let Some((line, letter)) = canvas.held() else { return false };
        if letter.missing.is_some() || *cx.focus.glyph != *letter.name || line.view.weight != cx.focus.weight {
            return false;
        }
        let weight = cx.focus.weight;
        if !self.draw.point_at_held(ui, cx) {
            if cx.focus.weight != weight {
                ui.ctx().request_repaint();
            }
            return false;
        }
        if !is_drawn(ui, cx) || canvas.points(line) < AIM {
            return false;
        }
        let shows = cx.old_window().models.canvas.glyph.as_ref().is_some_and(|g| g.name == *letter.name);
        self.waits = if shows { 0 } else { self.waits.saturating_add(1) };
        if !shows && self.waits <= WAIT {
            ui.ctx().request_repaint();
        }
        shows
    }
}

/// The letter whose black a press was on; with `room` set also the one whose room it was in.
fn spot_at(hit: &Hit, canvas: &Canvas, room: bool) -> Option<Spot> {
    let line = canvas.laid.lines.get(hit.line)?;
    line.spot(line.ink_at(hit.x, hit.y).or(hit.letter.filter(|_| room))?)
}

impl Tool for Outline {
    fn take(&mut self, button: &'static str, _: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let view = &cx.old_window().view;
        let (now, every) = (view.tool, view.display.match_when_editing);
        let tool = self.behind(button, every);
        self.show_for(button, cx);
        if self.button.is_none() {
            self.draw.arrive();
        }
        (self.button, self.seen) = (Some(button), Some(now));
        cx.run(SELECT_TOOL, json!({ "tool": tool }));
    }

    fn leave(&mut self, _: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.show_for("", cx);
        Place::settle(&mut self.draw);
        (self.button, self.seen, self.ready, self.waits) = (None, None, false, 0);
    }

    fn button(&self) -> Option<&'static str> {
        self.button
    }

    fn pass(&mut self, ui: &Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let tool = cx.old_window().view.tool;
        if self.seen.replace(tool) != Some(tool)
            && let Some(button) = button_of(tool)
        {
            self.note = note_tool(tool).unwrap_or(self.note);
            if button == "hint" {
                self.hints = Hints::TrueType;
            }
            // Select works under PostScript hints.
            let hints = button == "select" && self.button == Some("hint") && self.hints == Hints::PostScript;
            if !hints && self.button.replace(button) != Some(button) {
                self.show_for(button, cx);
            }
        }
        self.ready = self.point(ui, canvas, cx);
    }

    /// Only while the canvas does not draw: a press holds the letter, and comes near to one that is too small to draw. A
    /// letter that is small or has nothing drawn is pressed anywhere in its room, others beside their black by a double
    /// click.
    fn pointer(&mut self, _: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if matches!(pointer.phase, Phase::Click | Phase::Double)
            && let Some(hit) = &pointer.hit
        {
            let line = canvas.laid.lines.get(hit.line);
            let empty = line.zip(hit.letter).and_then(|(line, at)| line.letters.get(at)).is_some_and(|letter| letter.drawn.bounds.is_none());
            let small = line.is_some_and(|line| canvas.points(line) < AIM);
            let Some(spot) = spot_at(hit, canvas, pointer.phase == Phase::Double || empty || small) else { return };
            canvas.hold(spot, cx);
            if canvas.held().is_some_and(|(line, _)| canvas.points(line) < AIM) {
                canvas.approach();
            }
        }
    }

    /// A letter one picks is large enough to draw on.
    fn pick(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.bring(name, canvas, cx);
        canvas.approach();
    }

    fn draws(&self) -> bool {
        self.ready
    }

    fn over(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if !self.ready {
            return;
        }
        let laid = Rc::clone(&canvas.laid);
        let Some(held) = canvas.held_spot() else { return };
        let Some((line, at, letter)) = laid.find(held).and_then(|(l, i)| {
            let line = laid.lines.get(l)?;
            Some((line, i, line.letters.get(i)?))
        }) else {
            return;
        };
        // A chosen place of a mark shows the one that stands there.
        let marks = line.letters.iter().filter(|mark| mark.on == Some(at) && !mark.name.is_empty());
        let marks: Vec<String> = marks.map(|mark| mark.name.to_string()).collect();
        let cloud = &mut cx.old_window().tools.cloud;
        if cloud.beside != marks {
            cloud.beside = marks;
            ui.ctx().request_repaint();
        }
        let Some(paper_id) = canvas.paper else { return };
        let Some(top) = cx.old_window().models.canvas.glyph.as_ref().map(|g| g.ascender) else { return };
        let lent = canvas.eye.lend(line, letter, top);
        cx.old_window().view.canvas = lent;
        canvas.layers.color.black = canvas.text().is_some_and(|text| text.black);
        canvas.layers.below = canvas.lift(ui.ctx());
        self.draw.drawing(ui, paper_id, cx, Some(&mut canvas.layers));
        let after = cx.old_window().view.canvas;
        if after.zoom != lent.zoom || after.center != lent.center {
            canvas.eye.take_back(&after, line, letter, top);
            ui.ctx().request_repaint();
        }
        // Another letter of any text opens with a click on it or a double click in its room, while one selects.
        let app = cx.old_window();
        if !selects(app.view.tool) {
            return;
        }
        let paper = canvas.eye.paper;
        let (at, twice) = ui.input(|i| {
            let clicked = i.pointer.primary_clicked() && i.modifiers.is_none();
            (i.pointer.interact_pos().filter(|_| clicked), i.pointer.button_double_clicked(PointerButton::Primary))
        });
        let at = at.filter(|at| paper.contains(*at) && ui.ctx().layer_id_at(*at).is_none_or(|l| l.order == Order::Background));
        if let Some(at) = at.filter(|at| !self.draw.takes_click(app, *at))
            && let Some(hit) = Hit::of(&laid, &canvas.eye, at)
            && let Some(spot) = spot_at(&hit, canvas, twice).filter(|spot| *spot != held)
        {
            canvas.hold(spot, cx);
        }
    }

    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        match self.button {
            Some("note") => options::notes(ui, cx),
            Some("pixel") => options::grid(ui, cx),
            Some("interpolate") => options::axis(ui, cx),
            Some("hint") => {
                if let Some(kind) = options::hints(ui, self.hints, cx) {
                    self.hints = kind;
                    self.take("hint", canvas, cx);
                }
                return;
            }
            _ => {}
        }
        if self.ready {
            canvas.layers.color.drawn_on(ui, "options", cx);
            self.draw.peeks(ui, cx);
        }
    }

    fn right(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if matches!(self.button, Some("hint" | "interpolate")) {
            options::values(ui, cx);
        }
        if canvas.held().is_some() {
            if canvas.layers.color.here(cx, Look::of(ui)).is_some_and(|here| !here.layers().is_empty()) {
                inset(ui, gap::L, |ui| {
                    ui.add_space(gap::S);
                    ui.horizontal(|ui| canvas.layers.color.drawn_on(ui, "pane", cx));
                });
            }
            canvas.layers.color.place(ui, cx);
            canvas.layers.color.fill(ui, cx);
            // In a font without color the way to it stands under what one needs all day.
            let any = canvas.layers.color.any(ui, cx);
            if any {
                canvas.layers.color.black_fill(ui, cx);
            }
            Place::right(&mut self.draw, ui, cx);
            if !any {
                canvas.layers.color.black_fill(ui, cx);
            }
            more::show(ui, cx);
        }
    }

    fn keys(&self, ui: &Ui, _: &Canvas, cx: &PlaceCx<'_>) -> Vec<Hint> {
        if self.ready { Place::keys(&self.draw, ui, cx) } else { Vec::new() }
    }

    fn key(&mut self, ui: &Ui, press: Press, _: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        self.ready && !matches!(press.key, Key::Slash | Key::Escape) && Place::key(&mut self.draw, ui, press, cx)
    }

    fn weight_note(&self, view: &View, canvas: &Canvas) -> String {
        let held: Option<Arc<str>> = canvas.held().map(|(_, letter)| Arc::clone(&letter.name));
        held.map(|name| self.draw.thickness(view, &name)).unwrap_or_default()
    }

    /// The weight lacks color layers another one has.
    fn weight_off(&self, view: &View, canvas: &Canvas) -> bool {
        let font = &view.doc.font;
        let glyph = canvas.held().and_then(|(_, letter)| font.glyph(&letter.name));
        let master = view.weight().and_then(|w| w.drawn.as_ref());
        glyph.zip(master).is_some_and(|(glyph, master)| gaps(font, glyph).iter().any(|gap| gap.master == *master))
    }

    fn settle(&mut self) {
        Place::settle(&mut self.draw);
    }

    fn save(&self) -> Value {
        let mut state = Place::save(&self.draw);
        if let Some(state) = state.as_object_mut() {
            state.insert("hints".into(), json!(self.hints.id()));
            state.insert("note".into(), json!(self.note));
        }
        state
    }

    /// A drawing of the letter other than that of the held weight: Draw selects it once the canvas shows the letter.
    fn open(&mut self, at: &Value, _: &mut Canvas, cx: &mut PlaceCx<'_>) {
        Place::open(&mut self.draw, at, cx);
    }

    fn restore(&mut self, state: &Value) {
        Place::restore(&mut self.draw, state);
        let id = |key: &str| state.get(key).and_then(Value::as_str);
        self.hints = id("hints").and_then(Hints::find).unwrap_or(self.hints);
        self.note = id("note").and_then(note_tool).unwrap_or(self.note);
        // The canvas of a text shows the held letter alone, whatever Draw last kept.
        self.draw.stand_alone();
    }
}
