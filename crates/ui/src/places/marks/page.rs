//! The middle of Marks (card N3): one mark on every base glyph, or every mark on one, with the anchor that is dragged.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, CursorIcon, Key, Layout, Pos2, Rect, Response, ScrollArea, Shape as Painted, Stroke, StrokeKind, Ui, pos2, vec2};

use super::cells::{Cell, Head};
use super::edit::{self, Grab};
use super::known::{Known, compose_by, live};
use super::{MOVE_ANCHOR, Marks, MarksWords, SIZES, every_master, fill};
use crate::places::kit::controls::shortcut;
use crate::places::kit::panel::{self, IconButton, MenuRow};
use crate::places::kit::{self, Icon, say};
use crate::places::shared::line::Stage;
use crate::places::shared::pan;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Seen};

/// The room at the sides of the grid, and the height of a head.
const SIDE: f32 = 12.0;
const HEAD: f32 = 26.0;
/// A cell, of the size of its glyph: how wide, how high, and where its baseline stands.
const WIDE: f32 = 1.45;
const HIGH: f32 = 1.5;
const BASELINE: f32 = 0.74;
const LEAST: f32 = 64.0;
/// Points per em of a glyph in a cell, of the size that is set.
const EM: f32 = 1.05;
/// The half of the diamond of an anchor, and of the room that takes it.
const DIAMOND: f32 = 4.5;
const REACH: f32 = 10.0;

/// An anchor that is being dragged.
pub(super) struct Drag {
    grab: Grab,
    from: Pos2,
    scale: f32,
    by: (f64, f64),
}

/// A row of the grid.
enum Line {
    Head(usize),
    Cells(usize, usize),
}

/// A cell that was drawn in the last pass.
pub(super) struct Drawn {
    base: Arc<str>,
    mark: Arc<str>,
    rect: Rect,
}

fn head_words(head: &Head, words: &MarksWords) -> String {
    match head {
        Head::Uppercase => words.uppercase.as_str().to_string(),
        Head::Lowercase => words.lowercase.as_str().to_string(),
        Head::Letters => words.letters.as_str().to_string(),
        Head::Marks => words.marks.as_str().to_string(),
        Head::At(Some(at)) => at.to_string(),
        Head::At(None) => words.no_anchor.as_str().to_string(),
    }
}

impl Marks {
    /// The weights the cells show beside each other: the drawn ones, or the held one.
    fn columns(&self, cx: &PlaceCx<'_>) -> Vec<usize> {
        let drawn: Vec<usize> = cx.view.doc.weights.iter().enumerate().filter(|(_, w)| w.drawn.is_some()).map(|(i, _)| i).collect();
        if self.all_masters && drawn.len() > 1 { drawn } else { vec![cx.view.weight] }
    }

    pub(super) fn page(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(known) = self.known(cx) else { return };
        let groups = self.cells(&known, cx);
        let area = ui.max_rect();
        self.follow_drag(ui, cx);
        if groups.is_empty() {
            let text = if self.only_missing { words.nothing_missing.as_str() } else { words.no_font_places.as_str() };
            say(ui, area.center(), Align2::CENTER_CENTER, text, font(size::TEXT), Look::of(ui).quiet);
            self.drawn.clear();
            return;
        }
        if let Some(by) = pan::pinch(ui, area) {
            self.size = (self.size * by).clamp(*SIZES.start(), *SIZES.end());
        }
        let columns = self.columns(cx);
        let cell = vec2((self.size * WIDE).max(LEAST).round() * columns.len().max(1) as f32, (self.size * HIGH).round());
        let per_row = (((area.width() - 2.0 * SIDE) / cell.x).floor() as usize).max(1);
        let mut lines = Vec::new();
        let mut total = 0.0;
        for (group, (_, cells)) in groups.iter().enumerate() {
            lines.push((total, Line::Head(group)));
            total += HEAD;
            for from in (0..cells.len()).step_by(per_row) {
                lines.push((total, Line::Cells(group, from)));
                total += cell.y;
            }
        }
        let top_of = |base: &str, mark: &str| {
            lines.iter().find_map(|(top, line)| {
                let Line::Cells(group, from) = line else { return None };
                let cells = groups.get(*group)?.1.iter().skip(*from).take(per_row);
                cells.into_iter().any(|c| *c.base == *base && *c.mark == *mark).then_some(*top)
            })
        };
        // A new size keeps the glyph under the pointer at its height, or the selected one.
        let mut to = None;
        if self.laid_size != self.size {
            let pointer = ui.input(|i| i.pointer.hover_pos());
            let under = pointer.and_then(|p| self.drawn.iter().find(|d| d.rect.contains(p)));
            let selected = self.selected.as_ref().and_then(|(base, mark)| self.drawn.iter().find(|d| d.base == *base && d.mark == *mark));
            if let Some(kept) = under.or(selected)
                && let Some(top) = top_of(&kept.base, &kept.mark)
            {
                to = Some(top - (kept.rect.top() - area.top()));
            }
            self.laid_size = self.size;
        }
        if std::mem::take(&mut self.reveal)
            && let Some((base, mark)) = &self.selected
            && let Some(top) = top_of(base, mark)
        {
            to = Some(top - area.height() / 3.0);
        }
        self.drawn.clear();
        kit::part(ui, area, (cx.slot, "marks.page"), Layout::top_down(egui::Align::Min), |ui| {
            let mut scroll = ScrollArea::vertical().id_salt((cx.slot, "marks.grid")).auto_shrink([false, false]);
            if let Some(to) = to {
                scroll = scroll.vertical_scroll_offset(to.max(0.0));
            }
            scroll.show_viewport(ui, |ui, seen| {
                ui.set_height(total);
                let origin = ui.max_rect().min;
                let left = origin.x + SIDE;
                for (top, line) in &lines {
                    let high = if matches!(line, Line::Head(_)) { HEAD } else { cell.y };
                    if top + high < seen.top() || *top > seen.bottom() {
                        continue;
                    }
                    let y = origin.y + top;
                    match line {
                        Line::Head(group) => {
                            let Some((head, cells)) = groups.get(*group) else { continue };
                            let look = Look::of(ui);
                            let at = pos2(left, y + HEAD / 2.0);
                            let words = head_words(head, words);
                            let end = say(ui, at, Align2::LEFT_CENTER, &words, bold(size::SMALL), look.quiet).right();
                            let count = cells.len().to_string();
                            say(ui, pos2(end + gap::M, at.y), Align2::LEFT_CENTER, &count, font(size::SMALL), look.quiet);
                        }
                        Line::Cells(group, from) => {
                            let Some((_, cells)) = groups.get(*group) else { continue };
                            for (nth, one) in cells.iter().skip(*from).take(per_row).enumerate() {
                                let rect = Rect::from_min_size(pos2(left + nth as f32 * cell.x, y), cell);
                                self.drawn.push(Drawn { base: Arc::clone(&one.base), mark: Arc::clone(&one.mark), rect });
                                self.paint_cell(ui, canvas, cx, words, &known, one, (rect, columns.as_slice()));
                            }
                        }
                    }
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_cell(
        &mut self,
        ui: &mut Ui,
        canvas: &Response,
        cx: &mut PlaceCx<'_>,
        words: &MarksWords,
        known: &Rc<Known>,
        one: &Cell,
        (rect, columns): (Rect, &[usize]),
    ) {
        let look = Look::of(ui);
        let id = cx.slot.with(("marks.cell", &one.base, &one.mark));
        let name = fill(&fill(words.on.as_str(), "mark", &one.mark), "letter", &one.base);
        let response = kit::press(ui, rect, id, &name, true);
        let on = self.selected.as_ref().is_some_and(|(base, mark)| *base == one.base && *mark == one.mark);
        if on {
            ui.painter().rect(rect.shrink(1.0), look.radius_chip, look.soft, Stroke::new(1.0, look.hold), StrokeKind::Inside);
        } else if response.hovered() {
            ui.painter().rect_filled(rect.shrink(1.0), look.radius_chip, look.band);
        }
        if response.clicked() {
            self.select(&one.base, &one.mark, cx);
            canvas.request_focus();
        }
        if response.double_clicked() {
            cx.open_in_edit(Seen::letter(&one.base));
        }
        if one.missing || one.partly {
            ui.painter().rect_stroke(rect.shrink(2.0), look.radius_chip, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        }
        let scale = self.size * EM / known.em() as f32;
        let wide = rect.width() / columns.len().max(1) as f32;
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        for (nth, weight_at) in columns.iter().enumerate() {
            let view = cx.view.at(*weight_at);
            let Some(weight) = view.weight().cloned() else { continue };
            let font_now = Arc::clone(&view.doc.font);
            let spots = |glyph: &str| live(&font_now, &known.data, &weight, glyph);
            let base = view.get(&one.base);
            let middle = rect.left() + (nth as f32 + 0.5) * wide;
            let origin = pos2(middle - base.width as f32 * scale / 2.0, rect.top() + rect.height() * BASELINE);
            let stage = Stage { origin, scale };
            cx.ink.letter(&painter, &base, origin, scale, if one.missing { look.between } else { look.ink });
            if one.missing {
                continue;
            }
            let names = [Arc::clone(&one.base), Arc::clone(&one.mark)];
            if let Some(put) = compose_by(&names, &spots).and_then(|puts| puts.into_iter().nth(1)) {
                cx.ink.letter(&painter, &view.get(&put.name), stage.point(put.dx, put.dy), scale, look.ink);
            }
            if self.anchors
                && let Some(spot) = spots(&one.base).into_iter().find(|s| s.name == one.at)
            {
                self.anchor(ui, canvas, cx, words, known, one, (stage.point(spot.x, spot.y), *weight_at, scale, on));
            }
        }
        if one.missing || one.partly {
            let at = Rect::from_min_size(pos2(rect.right() - 2.0 * REACH - gap::XS, rect.top() + gap::XS), vec2(2.0 * REACH, 2.0 * REACH));
            let plus = ui.push_id(id, |ui| IconButton::new(Icon::Plus, words.give_one.as_str()).show(ui, at)).inner;
            if plus.clicked() {
                self.select(&one.base, &one.mark, cx);
                if let Some(command) = edit::give(known, &[Arc::clone(&one.base)], &one.at, words.give_one.as_str()) {
                    cx.edit(command);
                }
            }
        }
    }

    /// The diamond of the base glyph's anchor, which is taken and dragged.
    #[allow(clippy::too_many_arguments)]
    fn anchor(
        &mut self,
        ui: &mut Ui,
        canvas: &Response,
        cx: &mut PlaceCx<'_>,
        words: &MarksWords,
        known: &Rc<Known>,
        one: &Cell,
        (at, weight_at, scale, on): (Pos2, usize, f32, bool),
    ) {
        let look = Look::of(ui);
        let [_, red, _] = look.marks;
        let id = cx.slot.with(("marks.anchor", &one.base, &one.mark, weight_at));
        let room = Rect::from_center_size(at, vec2(2.0 * REACH, 2.0 * REACH));
        let name = fill(&fill(words.anchor_on.as_str(), "place", &one.at), "letter", &one.base);
        let response = ui.interact(room, id, egui::Sense::click_and_drag()).on_hover_cursor(CursorIcon::Move);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        let keys = shortcut(ui.ctx(), "← → ↑ ↓");
        let response = response.on_hover_text(format!("{}  {keys}", words.move_anchor.as_str()));
        let rows = [MenuRow::new("edit", words.edit_cell.as_str()).key("Enter"), MenuRow::new("remove", words.remove_anchor.as_str()).key("Delete")];
        match panel::context_menu(ui, &response, &name, &rows) {
            Some("edit") => cx.open_in_edit(Seen::letter(&one.base)),
            Some("remove") => {
                if let Some(command) = edit::remove(&cx.view.doc.font, &one.base, &one.at, words.remove_anchor.as_str()) {
                    cx.edit(command);
                }
            }
            _ => {}
        }
        let (face, edge) = if on { (look.hold, look.hold) } else { (look.paper, red) };
        let points = vec![at - vec2(0.0, DIAMOND), at + vec2(DIAMOND, 0.0), at + vec2(0.0, DIAMOND), at - vec2(DIAMOND, 0.0)];
        ui.painter().add(Painted::convex_polygon(points, face, Stroke::new(1.3, edge)));
        let dragged = response.drag_started_by(egui::PointerButton::Primary);
        if response.clicked() || dragged {
            self.select(&one.base, &one.mark, cx);
            canvas.request_focus();
        }
        let every = dragged && every_master(cx);
        if dragged
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
            && let Some(weight) = cx.view.doc.weights.get(weight_at).cloned()
            && let Some(grab) = Grab::of(known, &cx.view.doc.font, &weight, &one.base, &one.at, every)
        {
            cx.begin(MOVE_ANCHOR);
            self.drag = Some(Drag { grab, from, scale, by: (0.0, 0.0) });
        }
    }

    /// Carries the drag on, wherever its cell is by now.
    fn follow_drag(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let Some(drag) = &mut self.drag else { return };
        if !cx.changing() {
            self.drag = None;
            return;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            cx.cancel();
            self.drag = None;
            return;
        }
        let (pointer, down, shift) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.modifiers.shift));
        let mut by = drag.by;
        if let Some(p) = pointer
            && drag.scale > 0.0
        {
            let x = f64::from((p.x - drag.from.x) / drag.scale).round();
            let y = f64::from((drag.from.y - p.y) / drag.scale).round();
            by = if !shift {
                (x, y)
            } else if x.abs() > y.abs() {
                (x, 0.0)
            } else {
                (0.0, y)
            };
        }
        let changed = by != drag.by;
        drag.by = by;
        if down {
            if changed {
                cx.preview(drag.grab.moved(by.0, by.1, MOVE_ANCHOR));
            }
            return;
        }
        if by == (0.0, 0.0) {
            cx.cancel();
        } else {
            cx.preview(drag.grab.moved(by.0, by.1, MOVE_ANCHOR));
            cx.commit();
        }
        self.drag = None;
    }
}
