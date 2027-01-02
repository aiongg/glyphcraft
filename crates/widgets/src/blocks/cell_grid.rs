//! Letters in cells to click: each is in, or left out. What becomes of them stands over each group. Only the cells that are
//! seen are drawn, because a block of characters can have tens of thousands.

use std::collections::BTreeSet;
use std::ops::Range;

use egui::{Align2, FontId, Key, Modifiers, Rangef, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, fresh, name_in, words_as_in};
use glyphcraft_kit::{Look, Way, gap, icons, own, size, t, way};

use super::{Drawn, GlyphState, Paper, edge, glyph, grouped};
use crate::form::room_for;

/// The height of a heading.
const HEADING: f32 = 32.0;

#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub name: String,
    /// How it is shown while it has no drawing; empty for one that shows nothing.
    pub letter: String,
    pub code: Option<u32>,
    /// The group it stands in; the cells without one have no heading.
    pub state: Option<GlyphState>,
}

/// The grid, with what is left out and which cell is in hand.
#[derive(Default)]
pub struct CellGrid {
    cells: Vec<Cell>,
    out: BTreeSet<usize>,
    now: usize,
    reveal: bool,
    drawn: bool,
    fitted: bool,
    still: bool,
}

struct Line {
    top: f32,
    what: What,
}

enum What {
    Heading(GlyphState, Range<usize>),
    Cells(Range<usize>),
}

impl CellGrid {
    /// All are in at first.
    pub fn new(mut cells: Vec<Cell>) -> CellGrid {
        cells.sort_by_key(|cell| match cell.state {
            Some(GlyphState::FromComponents) => 0,
            Some(GlyphState::Empty) => 1,
            Some(GlyphState::There) => 2,
            Some(GlyphState::Missing) => 3,
            None => 4,
        });
        CellGrid { cells, ..CellGrid::default() }
    }

    /// Every cell shows the drawing of its glyph; without this only one that is built from components does.
    pub fn drawn(self) -> CellGrid {
        CellGrid { drawn: true, ..self }
    }

    /// It is only as high as its cells while they are few.
    pub fn fitted(self) -> CellGrid {
        CellGrid { fitted: true, ..self }
    }

    /// The cells are only shown: none can be left out.
    pub fn still(self) -> CellGrid {
        CellGrid { still: true, ..self }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// How many are in.
    pub fn count(&self) -> usize {
        self.cells.len().saturating_sub(self.out.len())
    }

    /// Those that are in.
    pub fn chosen(&self) -> impl Iterator<Item = &Cell> {
        self.cells.iter().enumerate().filter(|(at, _)| !self.out.contains(at)).map(|(_, cell)| cell)
    }

    /// Takes all of `range` in, or leaves them out when all are in.
    fn turn(&mut self, range: Range<usize>) {
        if range.clone().any(|at| self.out.contains(&at)) {
            self.out.retain(|at| !range.contains(at));
        } else {
            self.out.extend(range);
        }
    }

    /// A click turns one cell; with ⇧ all from the last one get what that one has.
    fn click(&mut self, at: usize, keys: Modifiers) {
        if keys.shift {
            let range = self.now.min(at)..self.now.max(at).saturating_add(1);
            if self.out.contains(&self.now) {
                self.out.extend(range);
            } else {
                self.out.retain(|at| !range.contains(at));
            }
        } else {
            self.turn(at..at.saturating_add(1));
        }
        self.now = at;
    }

    /// The headings and the lines of cells, and how high all of them are.
    fn lines(&self, columns: usize) -> (Vec<Line>, f32) {
        let (mut lines, mut top, mut from) = (Vec::new(), gap::xs(), 0);
        for group in self.cells.chunk_by(|one, other| one.state == other.state) {
            let to = from + group.len();
            if let Some(state) = group.first().and_then(|cell| cell.state) {
                lines.push(Line { top, what: What::Heading(state, from..to) });
                top += size::row(HEADING);
            }
            while from < to {
                let end = from.saturating_add(columns).min(to);
                lines.push(Line { top, what: What::Cells(from..end) });
                top += size::CELL + gap::xs();
                from = end;
            }
        }
        (lines, top + gap::xs())
    }

    /// The grid in the room there is. `drawn` has the glyphs as they will be.
    pub fn show(&mut self, ui: &mut Ui, drawn: Option<Drawn<'_>>) {
        let width = ui.available_width() - 2.0 * gap::s() - 2.0;
        let columns = ((width + gap::xs()) / (size::CELL_LEAST + gap::xs())).floor().max(1.0) as usize;
        let (lines, total) = self.lines(columns);
        let height = room_for(ui, if self.fitted { size::LISTED.min(total + 2.0) } else { size::LISTED });
        let line = lines.iter().position(|line| matches!(&line.what, What::Cells(range) if range.contains(&self.now)));
        let reveal = line.filter(|_| self.reveal).and_then(|at| {
            // The first line of a group comes with its heading.
            let heading = at.checked_sub(1).and_then(|before| lines.get(before)).filter(|line| matches!(line.what, What::Heading(..)));
            let line = lines.get(at)?;
            Some(Rangef::new(heading.unwrap_or(line).top - gap::xs(), line.top + size::CELL + gap::xs()))
        });
        // While none can be left out, the arrows only scroll.
        let step = self.still.then_some(size::CELL);
        let paper = Paper { name: "cells", height, total, step, reveal, ..Paper::default() };
        if fresh(ui) {
            self.reveal = false;
        }
        let id = paper.stop(ui);
        let ring = ui.memory(|memory| memory.has_focus(id)) && ui.data(|data| data.get_temp::<bool>(id.with("ring"))).unwrap_or(false);
        let (mut clicked, mut turned) = (None, None);
        let keys = paper.show(ui, |ui, all, seen| {
            let cell = (all.width() - 2.0 * gap::s() + gap::xs()) / columns as f32 - gap::xs();
            let way = Way::of(all);
            let first = lines.partition_point(|line| line.top + size::CELL < seen.min);
            for line in lines.iter().skip(first).take_while(|line| line.top < seen.max) {
                let top = all.top() + line.top;
                let range = match &line.what {
                    What::Heading(state, range) => {
                        let place = Rect::from_min_size(pos2(all.left() + gap::s(), top), vec2(all.width() - 2.0 * gap::s(), size::row(HEADING)));
                        if self.heading(ui, id, place, *state, range) {
                            turned = Some(range.clone());
                        }
                        continue;
                    }
                    What::Cells(range) => range.clone(),
                };
                for (column, at) in range.enumerate() {
                    let left = all.left() + gap::s() + column as f32 * (cell + gap::xs());
                    let place = way.rect(Rect::from_min_size(pos2(left, top), vec2(cell, size::CELL)));
                    if self.cell(ui, id, at, place, drawn, ring && at == self.now) {
                        clicked = Some(at);
                    }
                }
            }
        });
        if self.still || !fresh(ui) {
            return;
        }
        if let Some(at) = clicked {
            self.click(at, ui.input(|input| input.modifiers));
            keys.take(ui, false);
        }
        if let Some(range) = turned {
            self.turn(range);
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A)) {
            self.turn(0..self.cells.len());
        }
        if keys.has {
            self.keys(ui, &lines, id);
        }
        if clicked.is_some() {
            // The number on the button was drawn before.
            ui.ctx().request_repaint();
        }
    }

    fn keys(&mut self, ui: &Ui, lines: &[Line], id: egui::Id) {
        let last = self.cells.len().saturating_sub(1);
        let cells: Vec<&Range<usize>> =
            lines.iter().filter_map(|line| if let What::Cells(range) = &line.what { Some(range) } else { None }).collect();
        // The cell over or under it; at the end of a group a shorter line has fewer.
        let beside = |now: usize, down: bool| {
            let line = cells.partition_point(|range| range.end <= now);
            let column = cells.get(line).map_or(0, |range| now.saturating_sub(range.start));
            let to = if down { line.checked_add(1) } else { line.checked_sub(1) };
            let range = to.and_then(|to| cells.get(to));
            range.map_or(now, |range| range.start.saturating_add(column).min(range.end.saturating_sub(1)))
        };
        let mut to = self.now;
        let mut space = false;
        ui.input(|input| {
            to = (0..input.num_presses(way::key(Key::ArrowRight))).fold(to, |to, _| to.saturating_add(1).min(last));
            to = (0..input.num_presses(way::key(Key::ArrowLeft))).fold(to, |to, _| to.saturating_sub(1));
            to = (0..input.num_presses(Key::ArrowDown)).fold(to, |to, _| beside(to, true));
            to = (0..input.num_presses(Key::ArrowUp)).fold(to, |to, _| beside(to, false));
            if input.key_pressed(Key::Home) {
                to = 0;
            }
            if input.key_pressed(Key::End) {
                to = last;
            }
            space = input.key_pressed(Key::Space);
        });
        if to != self.now || space {
            // From here on one sees where the keys are, also after a click.
            ui.data_mut(|data| data.insert_temp(id.with("ring"), true));
        }
        if to != self.now {
            self.now = to;
            self.reveal = true;
            ui.ctx().request_repaint();
        }
        if space && self.now <= last {
            self.turn(self.now..self.now.saturating_add(1));
            ui.ctx().request_repaint();
        }
    }

    /// What becomes of a group, and how many it has; `true` after a click, which takes all of it in or leaves it out.
    fn heading(&self, ui: &Ui, id: egui::Id, place: Rect, state: GlyphState, range: &Range<usize>) -> bool {
        let look = Look::of(ui);
        let way = Way::of(place);
        let words = format!("{} · {}", t(state.name()), grouped(range.len() as u64));
        let response = ui.interact(place, id.with(("heading", range.start)), Sense::CLICK);
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, range.clone().all(|at| !self.out.contains(&at)), &words));
        let ink = if response.hovered() { look.text } else { look.quiet };
        icons::paint(ui.painter(), way.pos(pos2(place.left() + size::ICON / 2.0 + 1.0, place.center().y)), state.icon(), size::ICON, ink);
        let room = way.rect(place.with_min_x(place.left() + size::ICON + gap::s()));
        words_as_in(ui, room, own(&words), Face::Bold, size::SMALL, ink, Align2::LEFT_CENTER);
        response.clicked()
    }

    /// One letter over its name; `true` after a click.
    fn cell(&self, ui: &Ui, id: egui::Id, at: usize, place: Rect, drawn: Option<Drawn<'_>>, ring: bool) -> bool {
        let Some(cell) = self.cells.get(at) else { return false };
        let look = Look::of(ui);
        let on = !self.out.contains(&at);
        let response = ui.interact(place, id.with(at), if self.still { Sense::HOVER } else { Sense::CLICK });
        response.widget_info(|| match self.still {
            true => WidgetInfo::labeled(Role::Image, true, &cell.name),
            false => WidgetInfo::selected(Role::CheckBox, true, on, &cell.name),
        });
        if on {
            ui.painter().rect_filled(place, size::RADIUS, look.chosen);
        } else if response.hovered() && !self.still {
            ui.painter().rect_filled(place, size::RADIUS, look.hover);
        }
        let picture = Rect::from_min_size(pos2(place.left(), place.top() + gap::xs()), vec2(place.width(), place.height() * 0.6));
        let drawn = drawn.filter(|_| self.drawn || cell.state == Some(GlyphState::FromComponents));
        glyph(ui, picture, drawn, &cell.name, &cell.letter, look.ink);
        let name = Rect::from_min_max(
            pos2(place.left() + gap::xs() / 2.0, picture.bottom()),
            pos2(place.right() - gap::xs() / 2.0, place.bottom() - gap::s()),
        );
        let ink = if on { look.text } else { look.quiet };
        name_in(ui, name, &cell.name, FontId::proportional(size::SMALL), ink, Align2::CENTER_CENTER);
        if ring {
            edge(ui, place, true);
        }
        let clicked = response.clicked();
        response.on_hover_ui(|ui| {
            let code = cell.code.map(|code| format!("  {code:04X}")).unwrap_or_default();
            ui.label(format!("{}{code}", cell.name));
        });
        clicked
    }
}
