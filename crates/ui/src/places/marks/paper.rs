//! The middle of Places: a letter as large as one likes, its places as diamonds, behind it every mark that sits at the
//! held one, and below the letter with each of these marks.
//!
//! A mark is looked at the same way: its own place stands on a letter, and below are the letters it sits on.

use std::sync::Arc;

use egui::{Align2, CursorIcon, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_model::metric as kinds;
use serde_json::json;

use super::known::{Known, Put, Spot};
use super::{Axis, How, Marks, MarksWords, fill};
use crate::places::PlaceCx;
use crate::places::kit::{self, lay, number, press, press_on, say};
use crate::places::shared::line::Stage;
use crate::places::shared::order::Kind;
use crate::places::shared::pan::{Scene, key};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};

/// How near a place the pointer takes it, in points.
const REACH: f32 = 14.0;
/// Half the size of a place, and of the held one.
const DIAMOND: f32 = 5.0;
const HELD: f32 = 7.0;
/// The row of combinations below: its height, a cell, the size of its letters.
const ROW: f32 = 100.0;
const CELL: f32 = 60.0;
const LETTER: f32 = 44.0;
/// Most letters looked through for the ones a mark sits on.
const CARRIERS: usize = 200;

/// Draws glyphs that stand together, `scale` points per unit, their origin at `at`.
pub fn draw(ui: &Ui, cx: &PlaceCx<'_>, puts: &[Put], at: Pos2, scale: f32, colour: egui::Color32) {
    let stage = Stage { origin: at, scale };
    for put in puts {
        cx.ink.letter(ui.painter(), &cx.view.get(&put.name), stage.point(put.dx, put.dy), scale, colour);
    }
}

fn diamond(at: Pos2, half: f32, fill: egui::Color32, edge: egui::Color32) -> Shape {
    let points = vec![at + vec2(0.0, -half), at + vec2(half, 0.0), at + vec2(0.0, half), at + vec2(-half, 0.0)];
    Shape::convex_polygon(points, fill, Stroke::new(1.5, edge))
}

impl Marks {
    pub(super) fn paper(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(weight) = cx.view.weight().cloned() else { return };
        let Some(known) = self.known(cx) else { return };
        let held = Arc::clone(&cx.focus.glyph);
        let spots = Self::spots(cx, &known, &weight);
        self.sync(&spots);
        let paper = ui.max_rect();
        // The clean letter stands where it stood, so that a drag with Space begins at the point under the pointer.
        let row = if paper.height() > 3.0 * ROW { ROW } else { 0.0 };
        let room = Rect::from_min_max(paper.min, pos2(paper.right(), paper.bottom() - row));

        let master = weight.nearest().and_then(|id| cx.view.doc.font.master(id).ok());
        let metric = |kind: &str, or: f64| master.map_or(or, |m| cx.view.doc.font.metric_pos(m, kind, or));
        let em = cx.view.em();
        let high = metric(kinds::ASCENDER, em * 0.74);
        let low = metric(kinds::DESCENDER, em * -0.26);
        let x_height = metric(kinds::X_HEIGHT, em * 0.5);
        let letter = cx.view.get(&held);
        let scale = self.size / em as f32;
        // Above the letter there is room for what stands on it.
        let middle = (high * 1.25 + low) / 2.0;
        let start = room.center().x - letter.width as f32 * scale / 2.0;
        let usual = Stage { origin: pos2(start, (room.center().y + middle as f32 * scale).round()), scale };
        let scene = Scene {
            stage: usual,
            size: self.size,
            mark: 0.0,
            text: key(&held),
            held: key(&held),
            all: (0.0, letter.width),
            letter: (0.0, letter.width),
            high,
            low,
        };
        let stage = self.pan.place(room, &scene);

        if self.drag.is_some() || !self.pan.busy() {
            self.grab(ui, canvas, cx, &spots, &stage, words);
        }
        let now = self.spot.as_ref().and_then(|n| spots.iter().find(|s| s.name == *n)).cloned();
        let sight = if self.clean { paper } else { room };
        let clip = ui.painter().with_clip_rect(sight.intersect(ui.clip_rect()));
        if !self.clean {
            for y in [0.0, x_height] {
                clip.hline(room.x_range(), stage.point(0.0, y).y.round() + 0.5, Stroke::new(1.0, look.hair));
            }
        }
        // Behind the letter: the marks at the held place, or the letter a mark sits on.
        let sitting = now.as_ref().map(|s| known.sitting(&weight, &held, &s.name)).unwrap_or_default();
        if self.only.as_ref().is_some_and(|m| !sitting.iter().any(|p| p.name == *m)) {
            self.only = None;
        }
        if let Some(at) = &now {
            // Many marks on one spot are told apart by their outlines.
            for put in sitting.iter().filter(|_| self.only.is_none()) {
                let (mark, point) = (cx.view.get(&put.name), stage.point(at.x + put.dx, at.y + put.dy));
                if sitting.len() == 1 {
                    cx.ink.letter(&clip, &mark, point, scale, look.pale);
                } else {
                    cx.ink.outline(&clip, &mark, point, scale, Stroke::new(1.0, look.pale));
                }
            }
            if let Some(on) = at.name.strip_prefix('_')
                && let Some(carrier) = known.carrier(&held, on)
                && let Some(there) = known.spots(&weight, &carrier).iter().find(|s| *s.name == *on)
            {
                cx.ink.letter(&clip, &cx.view.get(&carrier), stage.point(at.x - there.x, at.y - there.y), scale, look.pale);
            }
        }
        cx.ink.letter(&clip, &letter, stage.point(0.0, 0.0), scale, look.ink);
        if let (Some(at), Some(only)) = (&now, &self.only)
            && let Some(put) = sitting.iter().find(|p| p.name == *only)
        {
            cx.ink.letter(&clip, &cx.view.get(only), stage.point(at.x + put.dx, at.y + put.dy), scale, look.ink);
        }
        if self.clean {
            return;
        }
        for spot in spots.iter().filter(|s| now.as_ref().is_none_or(|n| n.name != s.name)) {
            clip.add(diamond(stage.point(spot.x, spot.y), DIAMOND, look.paper, look.hold));
        }
        if let Some(at) = &now {
            let point = stage.point(at.x, at.y);
            clip.add(diamond(point, HELD, look.hold, look.paper));
            // A place out of sight takes its number along.
            let whole = ui.clip_rect();
            ui.set_clip_rect(whole.intersect(room));
            self.number(ui, room, cx, &spots, at, point, stage.x(letter.width), words);
            ui.set_clip_rect(whole);
        } else {
            say(ui, pos2(room.center().x, room.bottom() - gap::XL), Align2::CENTER_CENTER, words.no_places.as_str(), font(size::TEXT), look.quiet);
        }
        if row > 0.0
            && let Some(at) = &now
        {
            let strip = Rect::from_min_max(pos2(paper.left(), room.bottom()), paper.max);
            self.combinations(ui, strip, cx, &known, &weight, at, &sitting, words);
        }
    }

    /// The name of the held place and its height, beside the letter at that height. A press on the number opens a field.
    #[allow(clippy::too_many_arguments)]
    fn number(&mut self, ui: &mut Ui, room: Rect, cx: &mut PlaceCx<'_>, spots: &[Spot], at: &Spot, point: Pos2, right: f32, words: &MarksWords) {
        let look = Look::of(ui);
        let from = (right.max(point.x + HELD) + gap::L).min(room.right() - 170.0);
        let line = pos2(point.x + HELD + 2.0, point.y);
        if from > line.x {
            ui.painter().line_segment([line, pos2(from, point.y)], Stroke::new(1.0, look.pale));
        }
        let name = say(ui, pos2(from + 6.0, point.y), Align2::LEFT_CENTER, &words.place(&at.name), font(size::TEXT), look.hold);
        let text = number(at.y);
        let galley = lay(ui.painter(), &text, bold(size::ON_PAPER), look.ink);
        let rect = Rect::from_min_size(pos2(name.right() + 6.0, point.y - 12.5), vec2(galley.size().x + 14.0, 25.0));
        if at.from.is_some() {
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.ink);
            return;
        }
        if let Some(fresh) = self.typing {
            let field = Rect::from_min_size(rect.min, vec2(rect.width().max(84.0), 26.0));
            let typed = kit::typed(ui, field, cx.slot.with("marks height"), words.height.as_str(), &text, "", fresh);
            if fresh {
                self.typing = Some(!typed.has_focus);
            } else if !typed.has_focus {
                self.typing = None;
            }
            if let Some(entered) = typed.entered {
                self.typing = None;
                self.enter(Axis::Height, &entered, spots, cx, words);
            }
            return;
        }
        let name = format!("{} {text}", words.height.as_str());
        let response = press(ui, rect, cx.slot.with("marks number"), &name, true).on_hover_cursor(CursorIcon::Text);
        if response.hovered() {
            ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(true), StrokeKind::Inside);
        }
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.ink);
        if response.clicked() {
            self.finish(cx);
            self.typing = Some(true);
        }
    }

    /// The pointer on the letter: it takes the place near it; two presses open Draw.
    fn grab(&mut self, ui: &Ui, canvas: &Response, cx: &mut PlaceCx<'_>, spots: &[Spot], stage: &Stage, words: &MarksWords) {
        let near = |p: Pos2| {
            let far = |s: &&Spot| stage.point(s.x, s.y).distance(p);
            spots.iter().filter(|s| far(s) <= REACH).min_by(|a, b| far(a).total_cmp(&far(b)))
        };
        if let Some(p) = canvas.hover_pos()
            && (near(p).is_some() || self.drag.is_some())
        {
            ui.ctx().set_cursor_icon(CursorIcon::Move);
        }
        if canvas.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
            && let Some(spot) = near(p)
        {
            self.finish(cx);
            self.spot = Some(Arc::clone(&spot.name));
            match &spot.from {
                None => self.drag = Some((p, stage.scale)),
                Some(part) => cx.say(fill(words.comes.as_str(), "letter", &cx.view.doc.show(part))),
            }
        }
        if let Some((from, scale)) = self.drag {
            if let Some(p) = canvas.interact_pointer_pos()
                && canvas.dragged()
                && scale > 0.0
            {
                let (mut dx, mut dy) = (f64::from((p.x - from.x) / scale).round(), f64::from((from.y - p.y) / scale).round());
                if ui.input(|i| i.modifiers.shift) {
                    if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
                }
                let was = self.change.as_ref().map_or((0.0, 0.0), |c| (c.dx, c.dy));
                if (dx, dy) != was {
                    self.move_by(dx, dy, How::Drag, cx, words);
                }
            }
            if canvas.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                self.finish(cx);
            }
            return;
        }
        if canvas.double_clicked() {
            self.finish(cx);
            let name = Arc::clone(&cx.focus.glyph);
            cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*name }));
        } else if canvas.clicked()
            && let Some(p) = canvas.interact_pointer_pos()
            && let Some(spot) = near(p)
        {
            self.finish(cx);
            if self.spot.as_ref() != Some(&spot.name) {
                self.spot = Some(Arc::clone(&spot.name));
                self.typing = None;
                self.only = None;
            }
        }
    }

    /// The letter with each mark that sits at the held place; for a mark, the letters it sits on. They follow while the
    /// place moves. A press shows that mark alone, or goes to that letter.
    #[allow(clippy::too_many_arguments)]
    fn combinations(
        &mut self,
        ui: &mut Ui,
        strip: Rect,
        cx: &mut PlaceCx<'_>,
        known: &Known,
        weight: &Weight,
        at: &Spot,
        sitting: &[Put],
        words: &MarksWords,
    ) {
        let look = Look::of(ui);
        let held = Arc::clone(&cx.focus.glyph);
        let origin = |name: &Arc<str>| Put::new(name, 0.0, 0.0);
        // What a cell shows, and the glyph a press is about.
        let mut cells: Vec<(Arc<str>, Vec<Put>)> = Vec::new();
        if let Some(on) = at.name.strip_prefix('_') {
            let script = known.bound(&held).cloned();
            let entries = known.order.entries.iter().filter(|e| (e.kind == Kind::Mark || known.letter(e)) && e.name != held);
            let same = entries.filter(|e| script.is_none() || known.script(&e.name) == script).take(CARRIERS);
            for e in same {
                if let Some(there) = known.spots(weight, &e.name).iter().find(|s| *s.name == *on) {
                    let mark = Put::new(&held, there.x - at.x, there.y - at.y);
                    cells.push((Arc::clone(&e.name), vec![origin(&e.name), mark]));
                }
            }
        } else {
            for put in sitting {
                let mark = Put::new(&put.name, at.x + put.dx, at.y + put.dy);
                cells.push((Arc::clone(&put.name), vec![origin(&held), mark]));
            }
        }
        ui.painter().hline(strip.x_range(), strip.top() + 0.5, look.rule());
        let inside = strip.shrink2(vec2(gap::L, 0.0));
        if cells.is_empty() {
            say(ui, inside.center(), Align2::CENTER_CENTER, words.no_marks.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        let fit = (inside.width() / CELL).floor().max(1.0) as usize;
        let over = cells.len() > fit;
        let shown = if over { fit.saturating_sub(1).max(1) } else { cells.len() };
        let scale = LETTER / (cx.view.em() as f32 * 1.14);
        let left = inside.center().x - (shown + usize::from(over)) as f32 * CELL / 2.0;
        let is_mark = at.name.starts_with('_');
        for (i, (name, puts)) in cells.iter().take(shown).enumerate() {
            let rect = Rect::from_min_size(pos2(left + i as f32 * CELL, strip.top() + 8.0), vec2(CELL, ROW - 16.0));
            let on = !is_mark && self.only.as_ref() == Some(name);
            let called = |n: &str| known.font.glyph(n).map_or_else(|| n.to_string(), |g| g.name.clone());
            let (letter, mark) = if is_mark { (called(name), called(&held)) } else { (cx.view.doc.show(&held), called(name)) };
            let title = fill(&fill(words.with_mark.as_str(), "letter", &letter), "mark", &mark);
            let response = press_on(ui, rect, cx.slot.with(("combination", i)), &title, true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect.shrink(1.0), look.radius, if on { look.soft } else { look.hover });
            }
            let wide = puts.first().map_or(0.0, |p| cx.view.get(&p.name).width) as f32 * scale;
            draw(ui, cx, puts, pos2(rect.center().x - wide / 2.0, rect.top() + ROW * 0.52), scale, look.ink);
            if response.on_hover_text(title).clicked() {
                self.finish(cx);
                if is_mark {
                    cx.hold(name);
                } else {
                    self.only = (!on).then(|| Arc::clone(name));
                }
            }
        }
        if over {
            let more = fill(words.and_more.as_str(), "count", &(cells.len() - shown).to_string());
            say(ui, pos2(left + (shown as f32 + 0.5) * CELL, strip.center().y), Align2::CENTER_CENTER, &more, font(size::TEXT), look.quiet);
        }
    }
}
