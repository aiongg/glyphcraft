//! Select, Pen, Pencil, shapes and Measure: the held letter open on today's canvas, inside its text (`docs/ui-canvas.md` ›
//! Drawing). The canvas, its tools and the pane are those of [`Draw`]; this lends them the view of the text.

mod more;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Key, Order, Ui};
use serde_json::{Value, json};

use super::color::gaps;
use super::hit::Hit;
use super::texts::Spot;
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::app::catalog::SELECT_TOOL;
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
        Button { id: "select", icon: Icon::Select, key: Key::V, name: |ui| Env::of(ui).words::<EditWords>().select.as_str().to_string() },
        Button { id: "pen", icon: Icon::Pen, key: Key::P, name: |ui| Env::of(ui).words::<EditWords>().pen.as_str().to_string() },
        Button { id: "pencil", icon: Icon::Pencil, key: Key::N, name: |ui| Env::of(ui).words::<EditWords>().pencil.as_str().to_string() },
        Button { id: "shapes", icon: Icon::Shapes, key: Key::O, name: |ui| Env::of(ui).words::<EditWords>().shapes.as_str().to_string() },
        Button { id: "measure", icon: Icon::Ruler, key: Key::R, name: |ui| Env::of(ui).words::<EditWords>().measure.as_str().to_string() },
    ],
    make: || Box::new(Outline { draw: Draw::lent(), button: None, seen: None, ready: false, waits: 0 }),
};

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
}

/// The button that stands for a tool of today's canvas.
fn button_of(tool: &str) -> Option<&'static str> {
    match tool {
        _ if selects(tool) => Some("select"),
        "draw" => Some("pen"),
        "pencil" => Some("pencil"),
        "rectangle" | "ellipse" => Some("shapes"),
        "measurement" => Some("measure"),
        _ => None,
    }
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

    /// Holds the letter a press was on, its black before its room.
    fn hold(&self, hit: &Hit, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if let Some(spot) = spot_at(hit, canvas) {
            canvas.hold(spot, cx);
        }
    }
}

fn spot_at(hit: &Hit, canvas: &Canvas) -> Option<Spot> {
    let line = canvas.laid.lines.get(hit.line)?;
    line.spot(line.ink_at(hit.x, hit.y).or(hit.letter)?)
}

impl Tool for Outline {
    fn take(&mut self, button: &'static str, _: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let view = &cx.old_window().view;
        let (now, every) = (view.tool, view.display.match_when_editing);
        let tool = match button {
            "pen" => "draw",
            "pencil" => "pencil",
            // A second press gives the oval.
            "shapes" if self.button == Some("shapes") && now == "rectangle" => "ellipse",
            "shapes" => "rectangle",
            "measure" => "measurement",
            _ => select_tool(every),
        };
        if self.button.is_none() {
            self.draw.arrive();
        }
        (self.button, self.seen) = (Some(button), Some(now));
        cx.run(SELECT_TOOL, json!({ "tool": tool }));
    }

    fn leave(&mut self, _: &mut Canvas, _: &mut PlaceCx<'_>) {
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
            self.button = Some(button);
        }
        self.ready = self.point(ui, canvas, cx);
    }

    /// Only while the canvas does not draw: a press holds the letter, and comes near to one that is too small to draw.
    fn pointer(&mut self, _: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if matches!(pointer.phase, Phase::Click | Phase::Double)
            && let Some(hit) = &pointer.hit
        {
            self.hold(hit, canvas, cx);
            if spot_at(hit, canvas).is_some() && canvas.held().is_some_and(|(line, _)| canvas.points(line) < AIM) {
                canvas.approach();
            }
        }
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
        let Some((line, letter)) = laid.find(held).and_then(|(l, i)| {
            let line = laid.lines.get(l)?;
            Some((line, line.letters.get(i)?))
        }) else {
            return;
        };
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
        // Another letter of any text opens with a click beside this one, while one selects.
        let app = cx.old_window();
        if !selects(app.view.tool) {
            return;
        }
        let paper = canvas.eye.paper;
        let at = ui.input(|i| (i.pointer.primary_clicked() && i.modifiers.is_none()).then(|| i.pointer.interact_pos()).flatten());
        let at = at.filter(|at| paper.contains(*at) && ui.ctx().layer_id_at(*at).is_none_or(|l| l.order == Order::Background));
        if let Some(at) = at.filter(|at| !self.draw.takes_click(app, *at))
            && let Some(hit) = Hit::of(&laid, &canvas.eye, at)
            && spot_at(&hit, canvas).is_some_and(|spot| spot != held)
        {
            self.hold(&hit, canvas, cx);
        }
    }

    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if self.ready {
            canvas.layers.color.drawn_on(ui, "options", cx);
            self.draw.peeks(ui, cx);
        }
    }

    fn right(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if canvas.held().is_some() {
            if canvas.layers.color.here(cx, Look::of(ui)).is_some_and(|here| !here.layers().is_empty()) {
                inset(ui, gap::L, |ui| {
                    ui.add_space(gap::S);
                    ui.horizontal(|ui| canvas.layers.color.drawn_on(ui, "pane", cx));
                });
            }
            canvas.layers.color.fill(ui, cx);
            Place::right(&mut self.draw, ui, cx);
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
        Place::save(&self.draw)
    }

    fn restore(&mut self, state: &Value) {
        Place::restore(&mut self.draw, state);
        // The canvas of a text shows the held letter alone, whatever Draw last kept.
        self.draw.stand_alone();
    }
}
