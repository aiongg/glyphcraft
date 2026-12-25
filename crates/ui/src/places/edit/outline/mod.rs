//! The tools that draw, cut, measure, hint and take notes: the held letter open on today's canvas, inside its text
//! (`docs/ui-canvas.md` › Drawing). The canvas, its tools and the pane are those of [`Draw`]; this lends them the view of
//! the text.

mod bars;
mod options;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, Label};
use craft_ext::ui::runtime::clicks;
use egui::{Align, Key, Layout, Modifiers, Order, Painter, PointerButton, Pos2, Rect, Ui, pos2, vec2};
use glyphcraft_tools::{Held, PointerKind, Selection};
use glyphcraft_window::edit::{Crop, EditAct};
use serde_json::{Value, json};

use self::bars::Pick;
use self::options::{Hints, note_tool};
use super::eye::Eye;
use super::hit::Hit;
use super::texts::Spot;
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords, drop_inside, letter_area};
use crate::app::Msg;
use crate::app::catalog::SELECT_TOOL;
use crate::canvas::hinting::INSTRUCTOR;
use crate::canvas::tools::ToolInput;
use crate::canvas::tools::tokens::ToolTokens;
use crate::places::edit::drawing::{Cropped, Draw, is_select, on_component, on_image, select_tool, selects, takes_press};
use crate::places::kit::{self, Icon};
use crate::places::shared::store::WeightKey;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, Press, inset, properties, used};

/// Letters can be drawn from this many points per em on the screen on: their points can still be told apart. Smaller
/// ones stay filled; a click selects one. A double click, a press of a tool that draws and a part chosen in a panel come near
/// to it.
pub(super) const AIM: f64 = 120.0;
/// How much of its color the field of the selected glyph has.
const FIELD_TINT: f32 = 0.35;
/// How many passes today's canvas may take to show another letter.
const WAIT: u8 = 8;

pub const DEF: ToolDef = ToolDef {
    id: "outline",
    buttons: &[
        Button::new("select", Icon::Select, Key::V, |ui| word(ui, |w| &w.select)),
        Button::new("lasso", Icon::Lasso, Key::L, |ui| word(ui, |w| &w.lasso)).late(),
        Button::new("convert", Icon::Convert, Key::C, |ui| word(ui, |w| &w.convert)).shifted(),
        Button::new("pen", Icon::Pen, Key::P, |ui| word(ui, |w| &w.pen)),
        Button::new("rapid", Icon::Rapid, Key::P, |ui| word(ui, |w| &w.rapid)).shifted(),
        Button::keyless("spiro", Icon::Spiro, |ui| word(ui, |w| &w.spiro)),
        Button::new("pencil", Icon::Pencil, Key::N, |ui| word(ui, |w| &w.pencil)),
        Button::new("thickness", Icon::StrokeWidth, Key::N, |ui| word(ui, |w| &w.thickness)).shifted(),
        Button::keyless("pixel", Icon::Pixel, |ui| word(ui, |w| &w.pixel)),
        Button::new("shapes", Icon::Rectangle, Key::O, |ui| word(ui, |w| &w.rectangle)),
        Button::new("oval", Icon::Oval, Key::O, |ui| word(ui, |w| &w.oval)).shifted(),
        Button::new("knife", Icon::Knife, Key::E, |ui| word(ui, |w| &w.knife)).late(),
        Button::new("eraser", Icon::Eraser, Key::E, |ui| word(ui, |w| &w.eraser)).shifted(),
        Button::new("rotate", Icon::Rotate, Key::R, |ui| word(ui, |w| &w.rotate)).shifted(),
        Button::new("scale", Icon::Scale, Key::S, |ui| word(ui, |w| &w.scale)).shifted(),
        Button::new("measure", Icon::Ruler, Key::R, |ui| word(ui, |w| &w.measure)),
        Button::new("note", Icon::Note, Key::A, |ui| word(ui, |w| &w.note)).late(),
        Button::new("hint", Icon::Hint, Key::I, |ui| word(ui, |w| &w.hint)).late(),
        Button::new("interpolate", Icon::Curves, Key::I, |ui| word(ui, |w| &w.interpolate)).shifted(),
    ],
    make: || {
        Box::new(Outline {
            draw: Draw::default(),
            button: None,
            seen: None,
            ready: false,
            waits: 0,
            hints: Hints::default(),
            lit: false,
            note: "annotationText",
            tried: None,
            parts: None,
            pressed: None,
            came: None,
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
    ("convert", "convert"),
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
    ("hint", glyphcraft_tools::hint::ID),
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
    /// The letter and the weight between two drawings one tried to draw at.
    tried: Option<(Arc<str>, WeightKey)>,
    /// The held letter in the last pass and its weight, and what was selected in it, by numbers and by ids.
    parts: Option<((Spot, WeightKey), Selection, Held)>,
    /// Where the button went down last on the paper.
    pressed: Option<Pos2>,
    /// The letter the last click selected; `None` where it did something else. A second click there shows the letter alone.
    came: Option<Spot>,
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

/// Whether the weight one holds lies between two drawings and has none of its own.
pub fn is_between(cx: &PlaceCx<'_>) -> bool {
    cx.view.weight().is_some_and(|weight| weight.drawn.is_none())
}

/// Whether the glyph that is edited has a drawing at the weight one holds, and so has `letter`, the one in the line. A font may
/// leave a letter out of a weight it draws; then the nearest weight that has both is held, one pass later.
fn is_drawn(ui: &Ui, letter: &str, cx: &mut PlaceCx<'_>) -> bool {
    let doc = Rc::clone(&cx.view.doc);
    let (Some(glyph), Some(letter)) = (doc.font.glyph(&cx.glyph), doc.font.glyph(letter)) else { return false };
    let Some(held) = doc.weights.get(cx.view.weight) else { return false };
    let has = |weight: &Weight| weight.drawn.as_deref().is_some_and(|id| glyph.layer(id).is_some() && letter.layer(id).is_some());
    if has(held) {
        return true;
    }
    let far = |weight: &Weight| (weight.along - held.along).abs();
    let near = doc.weights.iter().enumerate().filter(|(_, weight)| has(weight)).min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
    if let Some((_, weight)) = near {
        cx.move_to(weight.stand());
        ui.ctx().request_repaint();
    }
    false
}

impl Outline {
    /// The tool of today's canvas behind `button`. Select goes by the weights a change is for.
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

    /// Points today's canvas at the held letter, or at what is open inside it. `true` when it can be drawn where it stands in this
    /// pass. What says no for longer than a pass: a character the font lacks, a letter no weight has a drawing of, one too small to
    /// aim at, and a weight between two drawings.
    fn point(&mut self, ui: &Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let Some((line, letter)) = canvas.held() else { return false };
        let open = canvas.open_name().unwrap_or(&letter.name);
        if letter.missing.is_some() || cx.glyph != *open || line.view.key() != cx.view.key() {
            return false;
        }
        if is_between(cx) {
            return false;
        }
        if !self.draw.point_at_held(cx) {
            return false;
        }
        if !is_drawn(ui, &letter.name, cx) || canvas.points(line) < AIM {
            return false;
        }
        if canvas.has_part() && !canvas.has_place(cx) {
            return false;
        }
        let shows = cx.old_window().models.canvas.glyph.as_ref().is_some_and(|g| g.name == **open);
        self.waits = if shows { 0 } else { self.waits.saturating_add(1) };
        if !shows && self.waits <= WAIT {
            ui.ctx().request_repaint();
        }
        shows
    }

    /// Whether the held letter is one of the font and too small to aim at.
    fn is_small(canvas: &Canvas) -> bool {
        canvas.held().is_some_and(|(line, letter)| letter.missing.is_none() && canvas.points(line) < AIM)
    }

    /// Comes near to a small letter when a part of it was chosen in a panel: only a letter that is open shows which part it
    /// is, and moves it with the arrows.
    fn follow_parts(&mut self, ui: &Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        // Another weight is another drawing, with ids of its own.
        let Some(held) = canvas.held_spot().map(|spot| (spot, cx.view.key())) else {
            self.parts = None;
            return;
        };
        let now = &cx.old_window().view.selected().selection;
        let known = self.parts.as_ref().filter(|(spot, ..)| *spot == held);
        if known.is_some_and(|(_, before, _)| before == now) {
            return;
        }
        let now = now.clone();
        let ids = crate::canvas::tools::held(cx.old_window(), &now);
        // An edit gives what is selected other numbers, and nothing was chosen then.
        let chosen = known.is_some_and(|(.., before)| !before.is_same_choice(&ids)) && !now.is_empty();
        self.parts = Some((held, now, ids));
        if chosen && !used::is_middle(ui.ctx(), cx.slot, cx.place) && !is_between(cx) && Self::is_small(canvas) {
            canvas.approach();
        }
    }

    /// A press holds the letter; twice shows it alone, and with a tool that draws it comes near to one that is too small for it. No letter is open here
    /// and there are no points to let go of, so one is pressed anywhere in its room.
    fn press(&mut self, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if matches!(pointer.phase, Phase::Click | Phase::Double)
            && let Some(hit) = &pointer.hit
        {
            let selects = self.button == Some("select");
            let held = canvas.held_spot();
            let spot = if canvas.has_part() { ink_spot(hit, canvas).filter(|spot| held != Some(*spot)) } else { spot_at(hit, canvas, true) };
            let Some(spot) = spot else {
                // Beside what is open inside the letter, or on the letter around it.
                if canvas.has_part() && !selects && Self::is_small(canvas) {
                    canvas.approach();
                } else if matches!(pointer.phase, Phase::Double) {
                    canvas.close_part(cx);
                }
                return;
            };
            self.came = Some(spot).filter(|spot| canvas.held_spot() != Some(*spot));
            canvas.hold_pressed(spot, cx);
            if selects && matches!(pointer.phase, Phase::Double) {
                self.came = None;
                canvas.go_alone(cx);
            } else if !selects && Self::is_small(canvas) {
                canvas.approach();
            }
        }
    }

    /// The second click of two ends while the letter that the first one selected is on its way. Its press may have been the drawing's,
    /// of the letter before, and then the canvas does not hear of this end ([`Outline::press`]).
    fn open_on_its_way(&mut self, ui: &Ui, up: Pos2, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let twice = clicks::second(ui.ctx()) && ui.input(|i| i.modifiers.is_none());
        let selects = is_select(cx.old_window().view.tool);
        if !twice || !selects || canvas.is_alone() || canvas.has_part() || canvas.is_covered(up) || !canvas.eye.paper.contains(up) {
            return;
        }
        let Some(held) = canvas.held_spot().filter(|held| self.came == Some(*held)) else { return };
        let on_paper = ui.ctx().layer_id_at(up).is_none_or(|layer| layer.order == Order::Background);
        if on_paper && canvas.hit(up).is_some_and(|hit| spot_at(&hit, canvas, true) == Some(held)) {
            self.came = None;
            drop_inside(cx);
            canvas.go_alone(cx);
            ui.ctx().request_repaint();
        }
    }

    /// Offers a drawing at a weight between two drawings, under the letter one tried to draw there.
    fn offer_drawing(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let here = self.tried.as_ref().is_some_and(|(glyph, weight)| *glyph == cx.glyph && *weight == cx.view.key());
        let Some(weight) = cx.view.weight().filter(|weight| here && weight.drawn.is_none()).map(|weight| weight.name.clone()) else { return };
        let Some((line, letter)) = canvas.held() else { return };
        let area = letter_area(line, letter);
        let foot = canvas.eye.to_screen(((area.x0 + area.x1) / 2.0, area.y1).into());
        let words = Env::of(ui).words::<EditWords>().draw_here.fill(&[("weight", weight.as_str())]);
        let wide = kit::lay(ui.painter(), &words, font(size::TEXT), Look::of(ui).text).size().x + 2.0 * gap::M;
        let room = vec2(wide, size::control() + 2.0);
        let desk = canvas.desk().shrink(gap::M);
        let x = (foot.x - room.x / 2.0).min(desk.right() - room.x).max(desk.left());
        let y = (foot.y + gap::S).min(desk.bottom() - room.y).max(desk.top());
        let at = clear_of(Rect::from_min_size(pos2(x, y), room), &canvas.labelled, desk);
        let pressed = kit::part(ui, at, "draw here", Layout::left_to_right(Align::Center), |ui| kit::button(ui, &words, true, true).clicked());
        if pressed {
            self.tried = None;
            canvas.layers.draw_between(ui, cx);
        }
    }
}

/// `rect` moved off `taken`, what stands over the canvas already: to the right of it, such as of Add Line under the last
/// line, else, where `desk` has no room there, over it, such as over the label of the next line. In a paper too small for
/// both it stays on it.
pub(in crate::places::edit) fn clear_of(rect: Rect, taken: &[Rect], desk: Rect) -> Rect {
    let mut at = rect;
    // Each turn leaves one of them behind.
    for _ in taken {
        let Some(other) = taken.iter().find(|other| other.intersects(at)) else { break };
        let right = other.right() + gap::S;
        at = if right + at.width() <= desk.right() {
            Rect::from_min_size(pos2(right, at.top()), at.size())
        } else {
            Rect::from_min_size(pos2(at.left(), (other.top() - gap::S - at.height()).max(desk.top())), at.size())
        };
    }
    at
}

/// The letter whose black a press was on. The one whose room it was in counts too with `room` set, when it has nothing drawn,
/// and in another text than that of the held letter.
pub(super) fn spot_at(hit: &Hit, canvas: &Canvas, room: bool) -> Option<Spot> {
    let line = canvas.laid.lines.get(hit.line)?;
    let empty = hit.letter.and_then(|at| line.letters.get(at)).is_some_and(|letter| letter.drawn.bounds.is_none());
    let room = room || empty || canvas.held_spot().is_some_and(|held| held.text != line.text);
    line.spot(line.ink_at(hit.x, hit.y).or(hit.letter.filter(|_| room))?)
}

/// The letter whose black a press was on.
fn ink_spot(hit: &Hit, canvas: &Canvas) -> Option<Spot> {
    let line = canvas.laid.lines.get(hit.line)?;
    line.spot(line.ink_at(hit.x, hit.y)?)
}

/// The letter a click of Select opens while one is open: the one whose black it was on, else the one in whose room it was.
/// In the room of the held letter, also where that of another one lies over it, it lets go of the points and no more. `room`:
/// nothing of the held letter lies there that a click in the room of another one would take.
fn next_spot(hit: &Hit, canvas: &Canvas, room: bool) -> Option<Spot> {
    let line = canvas.laid.lines.get(hit.line)?;
    let held = canvas.held_spot().and_then(|spot| canvas.laid.find(spot)).filter(|(l, _)| *l == hit.line);
    let own = held.and_then(|(_, i)| line.letters.get(i)).is_some_and(|held| hit.x >= held.x && hit.x < held.x + held.drawn.width);
    if own { ink_spot(hit, canvas) } else { spot_at(hit, canvas, room) }
}

impl Tool for Outline {
    fn take(&mut self, button: &'static str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if button == "hint" {
            // Hints are set in the letter that stands in the line.
            canvas.leave_part(cx);
        }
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
        self.draw.settle();
        (self.button, self.seen, self.ready, self.waits) = (None, None, false, 0);
        (self.tried, self.parts, self.pressed) = (None, None, None);
        // The marks on the letter this tool holds: another tool can hold another one.
        cx.old_window().tools.cloud.beside.clear();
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
                canvas.leave_part(cx);
                self.hints = if tool == INSTRUCTOR { Hints::TrueType } else { Hints::PostScript };
            }
            if self.button.replace(button) != Some(button) {
                self.show_for(button, cx);
            }
        }
        self.follow_parts(ui, canvas, cx);
        self.ready = self.point(ui, canvas, cx);
    }

    /// Only while the canvas does not draw. A press or a drag that stays with the held letter is a try to draw it.
    fn pointer(&mut self, _: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let held = canvas.held_spot();
        self.press(pointer, canvas, cx);
        let ends = matches!(pointer.phase, Phase::Click | Phase::Double | Phase::Drop);
        if ends && held.is_some() && canvas.held_spot() == held && is_between(cx) {
            self.tried = Some((Arc::clone(&cx.glyph), cx.view.key()));
        }
    }

    fn draws(&self) -> bool {
        self.ready
    }

    fn board(&self) -> Option<egui::Id> {
        self.draw.board()
    }

    /// The field of the selected glyph: its width, as high as its line. A shape that shows alone has no letter under it.
    fn under(&self, painter: &Painter, look: &Look, canvas: &Canvas) {
        if canvas.shows_shape_alone() {
            return;
        }
        let Some((line, letter)) = canvas.held() else { return };
        let area = letter_area(line, letter);
        let corner = |x, y| canvas.eye.to_screen((x, y).into());
        let field = Rect::from_two_pos(corner(area.x0, area.y0), corner(area.x1, area.y1));
        painter.rect_filled(field, 0.0, look.soft.gamma_multiply(FIELD_TINT));
    }

    fn over(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        // Also while the letter is still on its way: the click that ends this press may come once it is there.
        // One slow pass can hold several moves and presses: `from` and `up` are where the press that came up last began and ended.
        let (mut from, mut up) = (self.pressed, None);
        ui.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => self.pressed = Some(*pos),
                    egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => (from, up) = (self.pressed, Some(*pos)),
                    _ => {}
                }
            }
        });
        if !self.ready {
            if let Some(up) = up {
                self.open_on_its_way(ui, up, canvas, cx);
            }
            self.offer_drawing(ui, canvas, cx);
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
        let marks = line.letters.iter().filter(|mark| mark.on == Some(at) && !mark.name.is_empty() && !canvas.has_part());
        let marks: Vec<String> = marks.map(|mark| mark.name.to_string()).collect();
        let cloud = &mut cx.old_window().tools.cloud;
        if cloud.beside != marks {
            cloud.beside = marks;
            ui.ctx().request_repaint();
        }
        let Some(paper_id) = canvas.paper else { return };
        let Some(top) = cx.old_window().models.canvas.glyph.as_ref().map(|g| g.ascender) else { return };
        let mut lent = canvas.eye.lend(line, letter, top);
        let off = Eye::to_pixels(&mut lent, top, ui.pixels_per_point());
        cx.old_window().view.canvas = lent;
        canvas.place_view(cx);
        canvas.layers.color.black = canvas.text().is_some_and(|text| text.black);
        canvas.layers.below = canvas.lift(ui.ctx());
        let (clean, covered) = (canvas.clean, canvas.covered);
        let crop = canvas.crop().cloned();
        canvas.crop_drawn = crop.is_some();
        match self.draw.drawing(ui, paper_id, (clean, covered), crop.as_ref(), cx, &mut canvas.layers) {
            Some(Cropped::Frame(rect)) => {
                let frame = crop.map(|crop| Crop { rect, ..crop });
                canvas.act(cx, EditAct::Crop(frame));
                ui.ctx().request_repaint();
            }
            Some(Cropped::Keep) => canvas.end_crop(true, cx),
            Some(Cropped::Leave) => canvas.end_crop(false, cx),
            None => {}
        }
        let after = cx.old_window().view.canvas;
        if after.zoom != lent.zoom || after.center != lent.center {
            let before = canvas.eye;
            let mut exact = after;
            exact.center.y += off;
            canvas.eye.take_back(&exact, line, letter, top);
            canvas.looks_elsewhere();
            if after.zoom == lent.zoom {
                canvas.stop_at_the_end(&before);
            }
            ui.ctx().request_repaint();
        }
        let held_down = ui.input(|i| i.pointer.any_down());
        if !held_down && !crate::canvas::text::text_mode(&cx.old_window().view) && canvas.walk(cx) {
            ui.ctx().request_repaint();
            return;
        }
        // Another letter of any text opens with a click ([`next_spot`], [`spot_at`]), while one selects or hints.
        let app = cx.old_window();
        if !(selects(app.view.tool) || app.view.tool == glyphcraft_tools::hint::ID) {
            return;
        }
        let paper = canvas.eye.paper;
        let twice = clicks::second(ui.ctx());
        let at = ui.input(|i| {
            let clicked = i.pointer.primary_clicked() && i.modifiers.is_none();
            up.or(i.pointer.interact_pos()).filter(|_| clicked)
        });
        let at = at.filter(|at| paper.contains(*at) && ui.ctx().layer_id_at(*at).is_none_or(|l| l.order == Order::Background));
        // The tool begins its selection box sooner than the window calls a press a drag.
        let dragged = |at: Pos2| from.filter(|from| from.distance(at) >= ToolTokens::standard().drag_threshold);
        let Some(at) = at else { return };
        let came = self.came.take() == Some(held);
        if twice && canvas.has_part() && !canvas.is_covered(at) && !self.draw.takes_click(app, at) && !takes_press(app, at) && !on_component(app, at)
        {
            // Beside what is open inside the letter. The tool would take the click for one on the glyph that comes back, whose units are
            // others.
            app.sent.retain(|msg| !matches!(msg, Msg::Tool(ToolInput::Pointer(_))));
            canvas.close_part(cx);
            ui.ctx().request_repaint();
            return;
        }
        if twice && is_select(app.view.tool) && !canvas.is_alone() && !canvas.has_part() && !canvas.is_covered(at) && !self.draw.is_over() {
            let inside = canvas.field().is_some_and(|field| field.contains(at));
            if came && canvas.hit(at).is_some_and(|hit| spot_at(&hit, canvas, true) == Some(held)) {
                // The click that selected the letter came first: this one is not for the node or the component that lies there. In a
                // slow pass its press is still waiting with it.
                let of_click = |kind| matches!(kind, PointerKind::Down | PointerKind::Up | PointerKind::DoubleClick);
                app.sent.retain(|msg| !matches!(msg, Msg::Tool(ToolInput::Pointer(event)) if of_click(event.kind)));
                drop_inside(cx);
                canvas.go_alone(cx);
                ui.ctx().request_repaint();
                return;
            }
            if inside && !takes_press(app, at) && !on_component(app, at) {
                canvas.go_alone(cx);
                ui.ctx().request_repaint();
                return;
            }
        }
        if canvas.is_covered(at) || self.draw.takes_click(app, at) {
            return;
        }
        if canvas.shows_shape_alone() {
            return;
        }
        if canvas.is_alone() {
            // What reaches out of the field of the glyph, such as a guide, keeps its clicks, and a small box what it took.
            if canvas.is_beside(at) && !takes_press(app, at) && dragged(at).is_none() {
                canvas.click_beside(at, twice, cx);
                ui.ctx().request_repaint();
            }
        } else if canvas.is_beside(at) {
            canvas.click_beside(at, twice, cx);
        } else if let Some(hit) = Hit::of(&laid, &canvas.eye, at) {
            let spot = if canvas.has_part() {
                // The white of another letter, and all of a space, is beside what is open inside this one: the first of the two
                // clicks that lead back opens nothing there.
                let hit = dragged(at).map_or(Some(hit), |from| Hit::of(&laid, &canvas.eye, from));
                hit.and_then(|hit| ink_spot(&hit, canvas)).filter(|_| !takes_press(app, at))
            } else if is_select(app.view.tool) && takes_press(app, at) {
                // Both clicks of a double one are for what lies there of the held letter, as one alone is.
                None
            } else if twice || !is_select(app.view.tool) {
                spot_at(&hit, canvas, twice)
            } else if let Some(from) = dragged(at) {
                // A small box in the white opens nothing; a letter whose black was pressed opens all the same.
                Hit::of(&laid, &canvas.eye, from).and_then(|hit| ink_spot(&hit, canvas))
            } else {
                next_spot(&hit, canvas, !on_image(app, at))
            };
            if let Some(spot) = spot.filter(|spot| *spot != held) {
                self.came = Some(spot);
                canvas.hold_pressed(spot, cx);
                // Both clicks of a slow pass: the first selects the letter, the second opens it.
                if twice && is_select(cx.old_window().view.tool) {
                    self.came = None;
                    drop_inside(cx);
                    canvas.go_alone(cx);
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let Some(button) = self.button else { return };
        match bars::show(ui, button, self.hints, canvas, cx) {
            Some(Pick::Button(other)) => self.take(other, canvas, cx),
            Some(Pick::Hints(hints)) => {
                self.hints = hints;
                self.take("hint", canvas, cx);
            }
            None => {}
        }
        if self.ready {
            canvas.layers.color.drawn_on(ui, "options", cx);
        }
    }

    fn stems(&mut self) -> Option<&mut bool> {
        Some(self.draw.stems_shown())
    }

    fn right(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if canvas.held().is_some_and(|(_, letter)| letter.missing.is_none()) {
            if canvas.layers.color.here(cx, Look::of(ui)).is_some_and(|here| !here.layers().is_empty()) {
                inset(ui, gap::L, |ui| {
                    ui.add_space(gap::S);
                    ui.horizontal(|ui| canvas.layers.color.drawn_on(ui, "pane", cx));
                });
            }
            kit::panel::flow(ui, "outline", |ui| properties::between::show(ui, cx));
            properties::color::show(ui, canvas, cx);
            self.draw.pane(ui, cx);
        }
    }

    fn key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        // They change the held glyph for its neighbor in the font, which nobody would see happen in the line.
        if canvas.is_alone() && press.mods == Modifiers::NONE && matches!(press.key, Key::Home | Key::End) {
            return true;
        }
        self.ready && !matches!(press.key, Key::Slash | Key::Escape) && self.draw.key(ui, press, &mut canvas.layers, cx)
    }

    fn settle(&mut self) {
        self.draw.settle();
    }

    fn save(&self) -> Value {
        let mut state = self.draw.save();
        if let Some(state) = state.as_object_mut() {
            state.insert("hints".into(), json!(self.hints.id()));
            state.insert("note".into(), json!(self.note));
        }
        state
    }

    /// A drawing of the letter other than that of the held weight: it is selected once the canvas shows the letter.
    fn open(&mut self, at: &Value, _: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.draw.open(at, cx);
    }

    fn restore(&mut self, state: &Value) {
        self.draw.restore(state);
        let id = |key: &str| state.get(key).and_then(Value::as_str);
        self.hints = id("hints").and_then(Hints::find).unwrap_or(self.hints);
        self.note = id("note").and_then(note_tool).unwrap_or(self.note);
    }
}
