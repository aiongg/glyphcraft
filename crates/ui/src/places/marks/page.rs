//! The middle of Marks (card N3): one mark on every base glyph, or every mark on one, with the anchor that is dragged.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use craft_ext::ui::runtime::clicks;
use egui::{Align2, CursorIcon, Key, Layout, Pos2, Rect, Response, ScrollArea, Shape as Painted, Stroke, StrokeKind, Ui, pos2, vec2};

use super::cells::{Cell, Head};
use super::edit::{self, Grab};
use super::known::{Known, live, put_on};
use super::{Groups, MOVE_ANCHOR, Marks, MarksWords, SIZES, every_master};
use crate::app::tongue::Tongue;
use crate::places::kit::controls::shortcut;
use crate::places::kit::panel::{self, IconButton, MenuRow};
use crate::places::kit::{self, Icon, Way, say};
use crate::places::shared::line::Stage;
use crate::places::shared::pan;
use crate::places::shared::store::{Drawn as Glyph, View, WeightKey};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Seen};

/// The room at the sides of the grid, and the height of a head.
const SIDE: f32 = 12.0;
const HEAD: f32 = 26.0;
/// A cell, of the size of its glyph: how wide, and how high at least over and under its baseline.
const WIDE: f32 = 1.45;
const OVER: f32 = 1.11;
const UNDER: f32 = 0.39;
const LEAST: f32 = 64.0;
/// How high a row gets over and under its baseline for a glyph that reaches further, of the size of its glyphs. What does
/// not fit even then is drawn smaller.
const MOST_OVER: f32 = 2.6;
const MOST_UNDER: f32 = 1.6;
/// The room between a glyph and the edge of its cell.
const AIR: f32 = 6.0;
/// Most cells that are measured; the rows after them have the usual height.
const MEASURED: usize = 5_000;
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
    Cells(usize, usize, Room),
}

/// The height of a row over and under its baseline.
#[derive(Clone, Copy)]
struct Room {
    over: f32,
    under: f32,
}

/// How far the glyphs of a cell reach in all the weights it shows: over and under the baseline, and to the sides from the
/// middle, in font units.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Reach {
    over: f64,
    under: f64,
    side: f64,
}

impl Reach {
    fn and(self, other: Reach) -> Reach {
        Reach { over: self.over.max(other.over), under: self.under.max(other.under), side: self.side.max(other.side) }
    }

    /// How large the glyphs are drawn in a cell `wide` for each weight, at most `scale`.
    fn fit(self, scale: f32, room: Room, wide: f32) -> f32 {
        let least = |scale: f32, (room, reach): (f32, f64)| {
            let reach = reach as f32;
            if reach * scale > room - AIR { ((room - AIR) / reach).max(0.0) } else { scale }
        };
        [(room.over, self.over), (room.under, self.under), (wide / 2.0, self.side)].into_iter().fold(scale, least)
    }
}

/// The reach of the first cells, group after group, with the cells and the weights they were measured at.
pub(super) struct Measured {
    cells: Groups,
    at: Vec<WeightKey>,
    reach: Rc<Vec<Reach>>,
}

/// A cell that was drawn in the last pass.
pub(super) struct Drawn {
    cell: Cell,
    rect: Rect,
}

/// What a cell is called, with the anchor on a part of a ligature, which has a cell for each.
fn cell_words(one: &Cell, words: &MarksWords) -> String {
    let (mark, letter) = (("mark", &*one.mark), ("letter", &*one.base));
    if one.part().is_some() { words.on_part.fill(&[mark, letter, ("place", &*one.at)]) } else { words.on.fill(&[mark, letter]) }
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

    /// How far the first [`MEASURED`] cells reach, worked out once for the cells and the weights that show.
    fn reach(&mut self, cx: &PlaceCx<'_>, known: &Known, groups: &Groups, columns: &[usize]) -> Rc<Vec<Reach>> {
        let views: Vec<_> = columns.iter().map(|weight| cx.view.at(*weight)).collect();
        let at: Vec<WeightKey> = views.iter().map(View::key).collect();
        if let Some(kept) = self.reach.as_ref().filter(|kept| Rc::ptr_eq(&kept.cells, groups) && kept.at == at) {
            return Rc::clone(&kept.reach);
        }
        let mut whole = true;
        let mut of = |one: &Cell| {
            let mut reach = Reach::default();
            for view in &views {
                let Some(weight) = view.weight() else { continue };
                whole &= view.ready(&one.base) && (one.missing || view.ready(&one.mark));
                let base = view.get(&one.base);
                let mut add = |glyph: &Glyph, dx: f64, dy: f64| {
                    if let Some(b) = glyph.bounds {
                        let side = (b.x0 + dx - base.width / 2.0).abs().max((b.x1 + dx - base.width / 2.0).abs());
                        reach = reach.and(Reach { over: b.y1 + dy, under: -(b.y0 + dy), side });
                    }
                };
                add(&base, 0.0, 0.0);
                if one.missing {
                    continue;
                }
                let spots = |glyph: &str| live(&view.doc.font, &known.data, weight, glyph);
                if let Some(put) = put_on(&one.base, &one.mark, &one.at, &spots) {
                    add(&view.get(&put.name), put.dx, put.dy);
                }
            }
            reach
        };
        let reach = Rc::new(groups.iter().flat_map(|(_, cells)| cells).take(MEASURED).map(&mut of).collect::<Vec<_>>());
        // A weight between two drawings comes a pass later: it is measured again then.
        self.reach = whole.then(|| Measured { cells: Rc::clone(groups), at, reach: Rc::clone(&reach) });
        reach
    }

    pub(super) fn page(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(known) = self.known(cx) else { return };
        let groups = self.cells(&known, cx);
        let selected = self.selected_cell(&known, cx);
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
        let wide = (self.size * WIDE).max(LEAST).round() * columns.len().max(1) as f32;
        let per_row = (((area.width() - 2.0 * SIDE) / wide).floor() as usize).max(1);
        let reach = self.reach(cx, &known, &groups, &columns);
        let scale = self.size * EM / known.em() as f32;
        let mut lines = Vec::new();
        let mut total = 0.0;
        // The place of a cell among all of them.
        let mut before = 0;
        for (group, (_, cells)) in groups.iter().enumerate() {
            lines.push((total, Line::Head(group)));
            total += HEAD;
            for from in (0..cells.len()).step_by(per_row) {
                let first = (before + from).min(reach.len());
                let last = (before + (from + per_row).min(cells.len())).min(reach.len());
                let row = reach.get(first..last).unwrap_or_default().iter().fold(Reach::default(), |all, one| all.and(*one));
                let high = |least: f32, most: f32, reach: f64| (reach as f32 * scale + AIR).clamp(least * self.size, most * self.size).round();
                let room = Room { over: high(OVER, MOST_OVER, row.over), under: high(UNDER, MOST_UNDER, row.under) };
                lines.push((total, Line::Cells(group, from, room)));
                total += room.over + room.under;
            }
            before += cells.len();
        }
        let top_of = |cell: &Cell| {
            lines.iter().find_map(|(top, line)| {
                let Line::Cells(group, from, _) = line else { return None };
                let cells = groups.get(*group)?.1.iter().skip(*from).take(per_row);
                cells.into_iter().any(|c| c.is(cell)).then_some(*top)
            })
        };
        // A new size keeps the glyph under the pointer at its height, or the selected one.
        let mut to = None;
        if self.laid_size != self.size {
            let pointer = ui.input(|i| i.pointer.hover_pos());
            let under = pointer.and_then(|p| self.drawn.iter().find(|d| d.rect.contains(p)));
            let selected = selected.as_ref().and_then(|cell| self.drawn.iter().find(|d| d.cell.is(cell)));
            if let Some(kept) = under.or(selected)
                && let Some(top) = top_of(&kept.cell)
            {
                to = Some(top - (kept.rect.top() - area.top()));
            }
            self.laid_size = self.size;
        }
        if std::mem::take(&mut self.reveal)
            && let Some(cell) = &selected
            && let Some(top) = top_of(cell)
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
                let way = Way::of(ui.max_rect());
                let left = origin.x + SIDE;
                for (top, line) in &lines {
                    let high = if let Line::Cells(_, _, room) = line { room.over + room.under } else { HEAD };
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
                            let anchor = way.anchor(Align2::LEFT_CENTER);
                            let end = way.rect(say(ui, way.pos(at), anchor, &words, bold(size::SMALL), look.quiet)).right();
                            let count = Tongue::of(ui).count(cells.len());
                            say(ui, way.pos(pos2(end + gap::M, at.y)), anchor, &count, font(size::SMALL), look.quiet);
                        }
                        Line::Cells(group, from, room) => {
                            let Some((_, cells)) = groups.get(*group) else { continue };
                            let before: usize = groups.iter().take(*group).map(|(_, cells)| cells.len()).sum();
                            for (nth, one) in cells.iter().skip(*from).take(per_row).enumerate() {
                                let rect = way.rect(Rect::from_min_size(pos2(left + nth as f32 * wide, y), vec2(wide, high)));
                                let reach = reach.get(before + from + nth).copied().unwrap_or_default();
                                let fits = reach.fit(scale, *room, wide / columns.len().max(1) as f32);
                                self.drawn.push(Drawn { cell: one.clone(), rect });
                                let on = selected.as_ref().is_some_and(|cell| cell.is(one));
                                self.paint_cell(ui, canvas, cx, words, &known, (one, on), (rect, y + room.over, fits, columns.as_slice()));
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
        (one, on): (&Cell, bool),
        (rect, baseline, scale, columns): (Rect, f32, f32, &[usize]),
    ) {
        let look = Look::of(ui);
        let id = cx.slot.with(("marks.cell", &one.base, &one.mark, &one.at));
        let name = cell_words(one, words);
        let response = kit::press(ui, rect, id, &name, true).on_hover_text(&name);
        if on {
            ui.painter().rect(rect.shrink(1.0), look.radius_chip, look.soft, Stroke::new(1.0, look.hold), StrokeKind::Inside);
        } else if response.hovered() {
            ui.painter().rect_filled(rect.shrink(1.0), look.radius_chip, look.band);
        }
        if response.clicked() {
            self.select(one, cx);
            canvas.request_focus();
        }
        if clicks::twice(&response) {
            cx.open_in_edit(Seen::letter(&one.base));
        }
        if one.missing || one.partly {
            ui.painter().rect_stroke(rect.shrink(2.0), look.radius_chip, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        }
        let wide = rect.width() / columns.len().max(1) as f32;
        // An anchor can be dragged out of its cell, and its mark goes along.
        let painter = ui.painter().clone();
        // The weights stand in the order of their axis in every language.
        for (nth, weight_at) in columns.iter().enumerate() {
            let view = cx.view.at(*weight_at);
            let Some(weight) = view.weight().cloned() else { continue };
            let font_now = Arc::clone(&view.doc.font);
            let spots = |glyph: &str| live(&font_now, &known.data, &weight, glyph);
            let base = view.get(&one.base);
            let middle = rect.left() + (nth as f32 + 0.5) * wide;
            let origin = pos2(middle - base.width as f32 * scale / 2.0, baseline);
            let stage = Stage { origin, scale };
            cx.ink.letter(&painter, &base, origin, scale, if one.missing { look.between } else { look.ink });
            if one.missing {
                continue;
            }
            if let Some(put) = put_on(&one.base, &one.mark, &one.at, &spots) {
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
            let at = Way::of(rect).rect(at);
            let plus = ui.push_id(id, |ui| IconButton::new(Icon::Plus, words.give_one.as_str()).show(ui, at)).inner;
            if plus.clicked() {
                self.select(one, cx);
                if let Some(command) = edit::give(known, &[Arc::clone(&one.base)], &one.at, MarksWords::english().give_one.as_str()) {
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
        let id = cx.slot.with(("marks.anchor", &one.base, &one.mark, &one.at, weight_at));
        let room = Rect::from_center_size(at, vec2(2.0 * REACH, 2.0 * REACH));
        let name = words.anchor_on.fill(&[("place", &*one.at), ("letter", &*one.base)]);
        let response = ui.interact(room, id, egui::Sense::click_and_drag()).on_hover_cursor(CursorIcon::Move);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        let keys = shortcut(ui.ctx(), "← → ↑ ↓");
        let response = response.on_hover_text(format!("{}  {keys}", words.move_anchor.as_str()));
        let rows = [MenuRow::new("edit", words.edit_cell.as_str()).key("Enter"), MenuRow::new("remove", words.remove_anchor.as_str()).key("Delete")];
        match panel::context_menu(ui, &response, &name, &rows) {
            Some("edit") => cx.open_in_edit(Seen::letter(&one.base)),
            Some("remove") => {
                if let Some(command) = edit::remove(&cx.view.doc.font, &one.base, &one.at, MarksWords::english().remove_anchor.as_str()) {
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
            self.select(one, cx);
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
        if kit::gives_up(ui.ctx()) {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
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
