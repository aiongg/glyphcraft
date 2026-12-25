//! One letter: a column per drawing, with its outline, its points and its numbers.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use craft_ext::ui::runtime::clicks;
use egui::{Align, Align2, CursorIcon, Layout, Rect, Response, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_model::{Font, Shape, metric as kinds};
use serde_json::json;

use super::axis;
use super::columns::{Column, Source};
use super::edit::{Edit, batch, step};
use super::family::same;
use super::faults::{Fault, What as Broken};
use super::{Change, Drag, THICKER, Typing, Weights, WeightsWords, What, step_name};
use crate::canvas::tokens::metric_line;
use crate::places::edit::space::links::{self, Entered};
use crate::places::kit::{self, Way, lay, number, press, say};
use crate::places::shared::doc::Doc;
use crate::places::shared::line::{Side, Stage};
use crate::places::shared::order::Kind;
use crate::places::shared::store::{Drawn, View};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Seen};

/// The least room of a column; more of them than fit scroll with the held one.
const COLUMN: f32 = 118.0;
/// The room of a column above and below its letter: the name, and the numbers.
const HEAD: f32 = 44.0;
const FOOT: f32 = 84.0;
/// Columns narrower than this show their numbers in two rows.
const NARROW: f32 = 210.0;
/// How near a side the pointer takes it, in points.
const REACH: f32 = 7.0;
/// Letters with more points than this show none.
const MAX_POINTS: usize = 1_500;
/// The size of a point of the outline, and of a handle.
const POINT: f32 = 6.0;
const HANDLE: f32 = 2.4;

/// A column on the paper.
struct Cell {
    column: Column,
    letter: Rc<Drawn>,
    rect: Rect,
    stage: Stage,
    held: bool,
}

impl Cell {
    /// The room of the letter, between the name and the numbers.
    fn letters(&self) -> Rect {
        let (top, foot) = (self.rect.top() + HEAD, self.rect.bottom() - FOOT);
        Rect::from_x_y_ranges(self.rect.x_range(), top.min(foot)..=foot.max(top))
    }

    /// Where a side of the letter is.
    fn side(&self, side: Side) -> f32 {
        self.stage.x(if side == Side::Left { 0.0 } else { self.letter.width })
    }
}

/// A height of the font at a weight.
fn height(view: &View, weight: &Weight, kind: &str, part: f64) -> f64 {
    let or = view.em() * part;
    let of = |id: &str| view.doc.font.master(id).map_or(or, |m| view.doc.font.metric_pos(m, kind, or));
    if weight.blend.is_empty() { or } else { weight.blend.iter().map(|(id, part)| of(id) * part).sum() }
}

/// The metric whose line stands above the held letter, and the part of the em it has in a font that does not say.
fn line_of(cx: &PlaceCx<'_>) -> (&'static str, f64) {
    match cx.view.doc.order.entry(&cx.glyph).map(|e| e.kind.plain()) {
        Some(Kind::Upper | Kind::Figure) => (kinds::CAP_HEIGHT, 0.7),
        _ => (kinds::X_HEIGHT, 0.5),
    }
}

/// Whether the layer takes its width and sides from the letters it is made of.
fn made_of_parts(doc: &Doc, glyph: &str, layer: &str) -> bool {
    let Some(glyph) = doc.font.glyph(glyph) else { return false };
    let layer = glyph.layers.iter().find(|l| l.id == layer);
    layer.is_some_and(|l| glyphcraft_spacing::derives_metrics_with(&doc.font, doc.data.as_deref(), glyph, l))
}

impl Weights {
    pub(super) fn one_letter(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<WeightsWords>();
        let paper = ui.max_rect();
        let name = Arc::clone(&cx.glyph);
        if cx.view.doc.font.glyph(&name).is_none() {
            say(ui, paper.center(), Align2::CENTER_CENTER, words.no_letters.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        let fault = self.faults.of(&name);
        let list = self.columns(cx);
        let held = self.column_at(&list, cx);
        let mut cells = place(cx, &name, list, held, paper);
        let actual = cells.first().map_or(1.0, |c| 1.0 / c.stage.scale.max(f32::EPSILON));
        let zooms = self.read_view(ui, canvas, cx, actual);
        // Every column moves and zooms like the held one.
        let held = cells.iter().position(|c| c.held).unwrap_or(0);
        if let Some(cell) = cells.get(held) {
            let middle = |c: &Cell| c.letters().center();
            let room = cell.letters().translate(-middle(cell).to_vec2());
            let all = Rect::from_two_pos(cell.stage.point(0.0, cx.view.em() * 0.5), cell.stage.point(cell.letter.width, 0.0));
            let under = |p: egui::Pos2| cells.iter().find(|c| c.rect.contains(p)).map(middle);
            self.pan.place_cells(zooms, room, all.translate(-middle(cell).to_vec2()), under);
        }
        for cell in &mut cells {
            cell.stage = self.pan.in_cell(cell.stage, cell.letters().center(), zooms.1);
        }
        if self.drag.is_some() || !self.pan.busy() {
            self.take(ui, canvas, cx, &cells);
        }
        for cell in &cells {
            self.column(ui, cx, cell, &words);
            let here = |f: &Fault| match &f.what {
                Broken::Kink(kink) => same(&cell.column.weight.location, &kink.location),
                _ => cell.column.layer() == Some(f.layer.as_str()),
            };
            let marked = self.marked.as_ref().and_then(|marked| marked.on(cx.view.doc.font.glyph(&name)?, &cell.column.weight));
            let told = fault.as_ref().filter(|f| here(f)).and_then(|fault| fault.at);
            // A letter that does not blend has no outline and no width, so its node has no place in the column.
            if let Some((x, y)) = marked.or(told).filter(|_| cell.letter.bounds.is_some()) {
                ui.painter().with_clip_rect(ui.clip_rect().intersect(cell.rect)).circle_stroke(
                    cell.stage.point(x, y),
                    13.0,
                    Stroke::new(2.0, look.bad),
                );
            }
        }
    }

    fn column(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, cell: &Cell, words: &WeightsWords) {
        let look = Look::of(ui);
        let Cell { column, letter, rect, stage, held } = cell;
        let held = *held;
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(*rect));
        if held {
            painter.rect_filled(rect.shrink(4.0), look.radius + 2.0, look.soft.gamma_multiply(0.45));
        }
        // The name, and where the letter comes from when it is no drawing of the row.
        // The columns stand along the axis in every language; the words in one begin where one begins to read.
        let way = Way::of(*rect);
        let left = rect.left() + gap::L + 4.0;
        let face = if held { bold(size::TEXT) } else { font(size::TEXT) };
        let title = kit::text::lay_in(&painter, &column.weight.name, face, if held { look.hold } else { look.text }, rect.width() - 28.0);
        let after = left + title.size().x + gap::S;
        let y = rect.top() + 26.0;
        painter.galley(way.rect(Align2::LEFT_CENTER.anchor_size(pos2(left, y), title.size())).min, title, look.text);
        let note = match column.source {
            Source::Drawn(_) => "",
            Source::Only(_) => words.only.as_str(),
            Source::Between => words.calculated.as_str(),
        };
        let room = rect.right() - gap::S - after;
        if lay(&painter, note, font(size::SMALL), look.quiet).size().x <= room {
            let (at, anchor) = (way.pos(pos2(after, y)), way.anchor(Align2::LEFT_CENTER));
            kit::text::say_on(&painter, at, anchor, note, font(size::SMALL), look.quiet);
        }

        // A letter the person moved goes under the name and the numbers.
        let painter = if self.pan.moved() { ui.painter().with_clip_rect(ui.clip_rect().intersect(cell.letters())) } else { painter };
        let lines = rect.left() + gap::M..=rect.right() - gap::M;
        let (above, part) = line_of(cx);
        let color = metric_line(cx.old_window().session.settings(), look);
        for v in [0.0, height(&cx.view, &column.weight, above, part)] {
            let (y, thick) = stage.height_line(v, painter.pixels_per_point());
            painter.hline(lines.clone(), y, Stroke::new(thick, color));
        }
        let open = column.layer().is_some();
        // The sides show where one can take them.
        if open {
            let (top, foot) = (rect.top() + HEAD, rect.bottom() - FOOT);
            let near = |side: Side| ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| rect.contains(p) && (p.x - cell.side(side)).abs() <= REACH);
            for side in [Side::Left, Side::Right] {
                let taken = self.drag.as_ref().is_some_and(|d| d.side == side && d.column.key() == column.key());
                let on = taken || (self.drag.is_none() && near(side));
                painter.vline(cell.side(side), top..=foot, if on { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.hair) });
            }
        }
        cx.ink.letter(&painter, letter, stage.origin, stage.scale, if open { look.hover } else { look.side_rest });
        cx.ink.outline(&painter, letter, stage.origin, stage.scale, Stroke::new(1.2, if open { look.ink } else { look.between }));
        if let Some(layer) = column.layer() {
            points(&painter, look, &cx.view.doc.font, &cx.glyph, layer, stage);
        }
        self.buttons(ui, cx, cell, held, words);
        self.numbers(ui, cx, cell, words);
    }

    /// What one can do with a calculated letter, above its numbers.
    fn buttons(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, cell: &Cell, held: bool, words: &WeightsWords) {
        let column = &cell.column;
        if column.source != Source::Between || !(held || column.row.is_none()) || cx.view.doc.font.axes.is_empty() {
            return;
        }
        let at = pos2(cell.rect.center().x, cell.rect.bottom() - FOOT - 6.0);
        let room = Rect::from_center_size(at, vec2((cell.rect.width() - 24.0).min(200.0), size::control() + 2.0));
        let pressed = kit::part(ui, room, ("draw here", column.key()), Layout::top_down(Align::Center), |ui| {
            kit::button(ui, words.draw_here.as_str(), true, true).clicked()
        });
        if pressed {
            self.finish(cx);
            self.draw_here(cx, &column.weight, WeightsWords::english().draw_here.as_str());
        }
    }

    /// Gives this letter a drawing of its own at a weight nobody drew, as the undo step `label`.
    pub(super) fn draw_here(&mut self, cx: &mut PlaceCx<'_>, weight: &Weight, label: &str) {
        let name = Arc::clone(&cx.glyph);
        let location = axis::location(&cx.view.doc, weight);
        cx.edit(batch(label, vec![step("layers.addIntermediate", json!({ "glyph": &*name, "location": location }))]));
    }

    /// Stem, left, width and right: each one a field once it is pressed, where there is a drawing to change. Tab writes the
    /// number and goes on to the next one of the same drawing.
    fn numbers(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, cell: &Cell, words: &WeightsWords) {
        let look = Look::of(ui);
        let Cell { column, letter, rect, .. } = cell;
        let glyph = Arc::clone(&cx.glyph);
        let stem = self.stems.of(letter, cx.view.em());
        let derived = column.layer().is_some_and(|l| made_of_parts(&cx.view.doc, &glyph, l));
        let empty = letter.bounds.is_none();
        let list = [
            (What::Stem, words.stem.as_str(), stem, stem.is_some() && !derived),
            (What::Side(Side::Left), words.left.as_str(), (!empty).then(|| letter.left()), !empty && !derived),
            (What::Width, words.width.as_str(), Some(letter.width), !derived),
            (What::Side(Side::Right), words.right.as_str(), (!empty).then(|| letter.right()), !empty && !derived),
        ];
        // Left is the left of the letter: the numbers keep their order in every language.
        let (across, step) = if rect.width() < NARROW { (2, 32.0) } else { (4, 0.0) };
        let wide = (rect.width() - 28.0) / across as f32;
        let top = rect.bottom() - if across == 2 { 70.0 } else { 46.0 };
        let mut tabbed = None;
        for (i, (what, label, value, open)) in list.into_iter().enumerate() {
            let at = pos2(rect.left() + 20.0 + (i % across) as f32 * wide, top + (i / across) as f32 * step);
            say(ui, at, Align2::LEFT_CENTER, label, font(size::CAPTION), look.quiet);
            // Between two drawings the numbers have fractions nobody set.
            let text = value.map_or_else(|| "–".to_string(), |v| number(if column.layer().is_some() && what != What::Stem { v } else { v.round() }));
            let key = column.key();
            let id = cx.slot.with(("weights number", &key, i));
            let galley = lay(ui.painter(), &text, font(size::TEXT), if open && column.layer().is_some() { look.text } else { look.quiet });
            let area = Rect::from_min_size(pos2(at.x - 5.0, at.y + 7.0), vec2(galley.size().x + 10.0, 21.0));
            let name = words.number_of.fill(&[("number", label), ("weight", column.weight.name.as_str())]);
            if let Some(Typing { key: typed_key, what: typed_what, fresh }) = self.typing.clone()
                && typed_key == key
                && typed_what == what
            {
                let field = Rect::from_min_size(area.min, vec2(wide.clamp(56.0, 84.0), 24.0));
                let typed = kit::typed(ui, field, id, &name, &text, "", fresh);
                if fresh {
                    self.typing = Some(Typing { key: typed_key, what, fresh: !typed.has_focus });
                } else if !typed.has_focus {
                    self.typing = None;
                }
                tabbed = typed.left_by_tab.map(|forward| (what, forward));
                if let Some(entered) = typed.entered {
                    self.typing = None;
                    self.enter(cx, column, what, value.unwrap_or_default(), &entered, words);
                }
                continue;
            }
            if !open || column.layer().is_none() {
                ui.painter().galley(area.min + vec2(5.0, (area.height() - galley.size().y) / 2.0), galley, look.quiet);
                continue;
            }
            let response = press(ui, area, id.with("press"), &format!("{name} {text}"), true).on_hover_cursor(CursorIcon::Text);
            if response.hovered() {
                ui.painter().rect_stroke(area, look.radius_chip, look.control_edge(true), egui::StrokeKind::Inside);
            }
            ui.painter().galley(area.min + vec2(5.0, (area.height() - galley.size().y) / 2.0), galley, look.text);
            if response.clicked() {
                self.finish(cx);
                self.typing = Some(Typing { key, what, fresh: true });
                self.select_column(column, cx);
            }
        }
        if let Some((from, forward)) = tabbed {
            let row: Vec<What> = list.iter().filter(|(.., open)| *open).map(|(what, ..)| *what).collect();
            self.typing = kit::after_tab(&row, from, forward).map(|what| Typing { key: column.key(), what, fresh: true });
            ui.ctx().request_repaint();
        }
    }

    /// What was typed into a number of a column.
    fn enter(&mut self, cx: &mut PlaceCx<'_>, column: &Column, what: What, now: f64, text: &str, words: &WeightsWords) {
        let Some(Entered::Value(value)) = links::read(text, Side::Left, |_| None) else {
            cx.say(words.no_number.as_str());
            return;
        };
        let delta = value - now;
        if delta.abs() < 1e-6 {
            return;
        }
        let glyph = Arc::clone(&cx.glyph);
        let links = self.links(cx, column.weight.nearest());
        let label = step_name(WeightsWords::english().change_of.as_str(), "letter", &cx.view.doc.show(&glyph));
        let doc = Rc::clone(&cx.view.doc);
        let edit = Edit { doc: &doc, links: &links, column, all: self.all, glyph: &glyph, label: &label };
        let command = match what {
            What::Stem => edit.thicken(delta),
            What::Side(side) => edit.set_side(side, delta),
            // A width is given by the room on the right.
            What::Width => edit.set_side(Side::Right, delta),
        };
        match command {
            // It may find no room for all of it, which its reply says.
            Some(command) if what == What::Stem => cx.ask(THICKER, &command.id, command.params),
            Some(command) => cx.edit(command),
            None => {}
        }
    }

    /// The pointer on the columns: it takes a side near it, holds the weight under it, and opens Edit on two presses.
    fn take(&mut self, ui: &Ui, canvas: &Response, cx: &mut PlaceCx<'_>, cells: &[Cell]) {
        let under = |p: egui::Pos2| cells.iter().find(|c| c.rect.contains(p));
        let near = |p: egui::Pos2| {
            let cell = under(p).filter(|c| c.column.layer().is_some() && p.y < c.rect.bottom() - FOOT && p.y > c.rect.top() + HEAD)?;
            let away = |side: Side| (p.x - cell.side(side)).abs();
            let side = if away(Side::Left) <= away(Side::Right) { Side::Left } else { Side::Right };
            (away(side) <= REACH).then_some((cell, side))
        };
        if self.drag.is_some() || canvas.hover_pos().is_some_and(|p| near(p).is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if canvas.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
            && let Some((cell, side)) = near(p)
        {
            self.finish(cx);
            self.select_column(&cell.column, cx);
            self.drag = Some(Drag { x: p.x, scale: cell.stage.scale, side, column: cell.column.clone() });
        }
        if let Some(drag) = self.drag.clone() {
            if let Some(p) = canvas.interact_pointer_pos()
                && canvas.dragged()
                && drag.scale > 0.0
            {
                let sign = if drag.side == Side::Left { -1.0 } else { 1.0 };
                let delta = (f64::from((p.x - drag.x) / drag.scale) * sign).round();
                if delta != self.change.as_ref().map_or(0.0, |c| c.delta) {
                    self.move_side(cx, &drag, delta);
                }
            }
            if canvas.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                self.finish(cx);
            }
            return;
        }
        let Some(cell) = canvas.interact_pointer_pos().and_then(under) else { return };
        if canvas.clicked() {
            self.finish(cx);
            self.select_column(&cell.column, cx);
        }
        if clicks::twice(canvas) {
            let (layer, place) = self.selected_drawing(cx);
            cx.open_in_edit(Seen { layer, place, ..Seen::letter(&cx.glyph) });
        }
    }

    fn move_side(&mut self, cx: &mut PlaceCx<'_>, drag: &Drag, delta: f64) {
        let glyph = Arc::clone(&cx.glyph);
        let links = self.links(cx, drag.column.weight.nearest());
        let label = step_name(WeightsWords::english().change_of.as_str(), "letter", &cx.view.doc.show(&glyph));
        let doc = Rc::clone(&cx.view.doc);
        let edit = Edit { doc: &doc, links: &links, column: &drag.column, all: self.all, glyph: &glyph, label: &label };
        let Some(command) = edit.shift(drag.side, delta) else { return };
        if self.change.is_none() {
            cx.begin(&label);
        }
        cx.preview(command);
        self.change = Some(Change { delta });
    }
}

/// Lays the columns out side by side, their letters at one size. `held`: the one that is selected.
fn place(cx: &PlaceCx<'_>, name: &str, list: Vec<Column>, held: Option<usize>, paper: Rect) -> Vec<Cell> {
    let em = cx.view.em();
    let inside = paper.shrink2(vec2(gap::M, gap::XS));
    let fit = ((inside.width() / COLUMN).floor() as usize).clamp(1, list.len().max(1));
    let first = held.unwrap_or(0).saturating_sub(fit / 2).min(list.len().saturating_sub(fit));
    let shown: Vec<(Column, Rc<Drawn>)> = list
        .into_iter()
        .skip(first)
        .take(fit)
        .map(|column| {
            let letter = cx.view.letter_at(&column.weight, name);
            (column, letter)
        })
        .collect();
    // From where to where a letter reaches, its width and whatever stands out of it.
    let reach = |l: &Drawn| l.bounds.map_or((0.0, l.width), |b| (b.x0.min(0.0), b.x1.max(l.width)));
    let (mut wide, mut low, mut high) = (em * 0.2, em * -0.01, em * 0.3);
    for (_, letter) in &shown {
        let (from, to) = reach(letter);
        wide = wide.max(to - from);
        if let Some(b) = letter.bounds {
            low = low.min(b.y0);
            high = high.max(b.y1);
        }
    }
    let each = inside.width() / fit as f32;
    let tall = (inside.height() - HEAD - FOOT).max(20.0);
    let scale = ((each - 48.0).max(20.0) / wide as f32).min(tall / (high - low) as f32);
    let y = (inside.top() + HEAD + (tall + (high + low) as f32 * scale) / 2.0).round();
    let cells = shown.into_iter().enumerate().map(|(i, (column, letter))| {
        let rect = Rect::from_min_size(pos2(inside.left() + i as f32 * each, inside.top()), vec2(each, inside.height()));
        let (from, to) = reach(&letter);
        let x = rect.center().x - ((from + to) / 2.0) as f32 * scale;
        Cell { column, letter, rect, stage: Stage { origin: pos2(x, y), scale }, held: held == Some(first + i) }
    });
    cells.collect()
}

/// The points of the outline of a drawing with their handles.
fn points(painter: &egui::Painter, look: &Look, font: &Font, glyph: &str, layer: &str, stage: &Stage) {
    let Some(layer) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == layer)) else { return };
    let layer = layer.resolved();
    let paths = || layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None });
    if paths().map(|p| p.nodes.len()).sum::<usize>() > MAX_POINTS {
        return;
    }
    let line = Stroke::new(1.0, look.dot);
    for path in paths() {
        let nodes = &path.nodes;
        let count = nodes.len();
        let at = |i: usize| nodes.get(i).map(|n| (stage.point(n.x, n.y), n.on_curve(), n.smooth));
        for i in 0..count {
            let Some((p, on, _)) = at(i) else { continue };
            // A handle hangs on the point beside it.
            let last = i + 1 == count;
            if let Some((q, beside, _)) = at(if last { 0 } else { i + 1 })
                && on != beside
                && (path.closed || !last)
            {
                painter.line_segment([p, q], line);
            }
        }
        for (p, on, smooth) in (0..count).filter_map(at) {
            if !on {
                painter.circle(p, HANDLE, look.paper, line);
            } else if smooth {
                painter.circle(p, POINT / 2.0, look.paper, Stroke::new(1.2, look.ink));
            } else {
                let square = Rect::from_center_size(p, Vec2::splat(POINT));
                painter.rect(square, 0.0, look.paper, Stroke::new(1.2, look.ink), egui::StrokeKind::Middle);
            }
        }
    }
}
