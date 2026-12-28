//! A row for each group of letters: its name, the letters laid over each other and then one by one, and a number at the
//! end. Letters that are folded away, and those that don't fit, are a count; ›, or a click on the count, shows them under
//! the row. A click on a letter takes it in hand, a letter can be dragged, and a row is where dragged ones are let go.
//! With the keys: ↑ ↓ go through the rows, → and ← open and close one, Space takes it.

use std::collections::BTreeSet;

use egui::{Align2, FontId, Key, Rangef, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{fresh, rename_field, words_in};
use glyphcraft_kit::menu::context_menu;
use glyphcraft_kit::{Look, gap, size};

use super::letter_overlay::{INSET, LAID, Over, Shapes, kept, laid_over, letter_with_edge};
use super::{Drawn, Paper};

/// A row, and a line of the letters under an open one.
const ROW: f32 = 58.0;
/// The line of the heading.
const HEADING: f32 = 25.0;
/// The em of the laid letters and of those one by one.
const LARGE: f32 = 46.0;
const SMALL: f32 = 32.0;
/// Where the letters stand in a row, from its top.
const FOOT: f32 = 0.7;
/// From the left edge: ›, the name, the room of the laid letters and the first letter one by one.
const TURN: f32 = 10.0;
const NAME: f32 = 26.0;
const LAID_FROM: f32 = 118.0;
const LAID_TO: f32 = 196.0;
const LETTERS: f32 = 214.0;
/// The room of the number at the end, and of a count.
const END: f32 = 54.0;
const MORE: f32 = 34.0;

#[derive(Debug)]
pub struct GroupRow {
    pub name: String,
    /// The letters that are shown, and laid over each other.
    pub shown: Vec<String>,
    /// Those that are only counted.
    pub folded: Vec<String>,
    pub number: usize,
}

#[derive(Debug)]
pub enum RowSaid {
    /// A row was clicked, or taken with the keys.
    Chosen(usize),
    Open(usize, bool),
    /// A letter of a row was clicked, pressed with the second button, or a drag of it began.
    Clicked(usize, String),
    Menued(usize, String),
    Dragged(usize, String),
    /// The name of a row was double-clicked.
    Rename(usize),
    /// The typing of a name ended: kept or given up.
    Renamed(bool),
}

pub struct GroupRows<'a> {
    pub rows: &'a [GroupRow],
    /// The heading over the numbers.
    pub heading: &'a str,
    /// The letters are for the left glyph of a pair: their right edge meets the neighbor.
    pub right: bool,
    pub open: &'a BTreeSet<String>,
    pub chosen: Option<&'a str>,
    /// The letters in hand, and the row they are in.
    pub picked: &'a BTreeSet<String>,
    pub picked_in: Option<&'a str>,
    /// The row to bring to the top.
    pub reveal: Option<&'a str>,
    /// The row whose name is being typed, and what is typed.
    pub renaming: Option<(&'a str, &'a mut String)>,
    /// Something is being dragged: the row under the pointer is where it would go.
    pub dragging: bool,
}

/// A letter one by one: its place in its line, from where the letters begin.
struct Chip<'a> {
    name: &'a str,
    x: f32,
    line: usize,
    wide: f32,
}

struct Laid<'a> {
    large: f32,
    small: f32,
    /// Where the letters stand, from the top of the row.
    foot: f32,
    chips: Vec<Chip<'a>>,
    /// Where the count stands, and how many are not in the row.
    more: Option<(f32, usize)>,
    /// The lines that stand under the row: each as tall as its own letters reach.
    under: Vec<Band>,
}

/// A line under a row: its top from the top of the row, its height, and where its letters stand.
struct Band {
    top: f32,
    high: f32,
    foot: f32,
}

impl Laid<'_> {
    fn height(&self) -> f32 {
        self.under.last().map_or(ROW, |band| band.top + band.high + gap::S)
    }
}

fn chip_width(ui: &Ui, drawn: Option<Drawn<'_>>, shapes: &mut Shapes, name: &str, small: f32) -> f32 {
    let upm = drawn.map_or(1000.0, |drawn| f32::from(drawn.doc.font.units_per_em.max(1)));
    match drawn.and_then(|drawn| shapes.ink(drawn, name)) {
        Some(ink) => (ink.width() as f32 * small / upm + gap::S + 2.0).max(16.0),
        // A glyph without a drawing has its name.
        None => ui.painter().layout_no_wrap(name.to_owned(), FontId::proportional(size::SMALL), egui::Color32::PLACEHOLDER).size().x + gap::S,
    }
}

fn lay<'a>(ui: &Ui, row: &'a GroupRow, open: bool, width: f32, drawn: Option<Drawn<'_>>, shapes: &mut Shapes) -> Laid<'a> {
    let upm = drawn.map_or(1000.0, |drawn| f32::from(drawn.doc.font.units_per_em.max(1)));
    let (mut top, mut bottom, mut widest) = (0.0_f32, 0.0_f32, 0.0_f32);
    for name in row.shown.iter().take(LAID) {
        if let Some(ink) = drawn.and_then(|drawn| shapes.ink(drawn, name)) {
            (top, bottom) = (top.max(ink.y1 as f32), bottom.min(ink.y0 as f32));
            widest = widest.max(ink.width() as f32);
        }
    }
    // Tall and wide letters make the row's smaller: nothing is cut off.
    let mut large = LARGE;
    if top > bottom {
        large = large.min((ROW - gap::XS) * upm / (top - bottom));
    }
    if widest > 0.0 {
        large = large.min((LAID_TO - LAID_FROM - INSET + 8.0) * upm / widest);
    }
    let small = large * SMALL / LARGE;
    let foot = (ROW * FOOT).min(ROW - 2.0 + bottom * large / upm).max(2.0 + top * large / upm);

    let mut chips = Vec::new();
    let mut x = 0.0;
    let mut fit = 0;
    let all = row.shown.len();
    for (nth, name) in row.shown.iter().enumerate() {
        let wide = chip_width(ui, drawn, shapes, name, small);
        // Room for the count stays while something is left to count.
        let count = if nth + 1 < all || !row.folded.is_empty() { MORE } else { 0.0 };
        if x + wide + count > width && nth > 0 {
            break;
        }
        chips.push(Chip { name, x, line: 0, wide });
        x += wide;
        fit += 1;
    }
    let hidden = all - fit + row.folded.len();
    let more = (hidden > 0).then_some((x + gap::XS, hidden));
    // How far each line under the row reaches over and under its foot; a name in place of a letter asks the least.
    let mut reaches: Vec<(f32, f32)> = Vec::new();
    if open && hidden > 0 {
        let (mut x, mut line) = (0.0, 1);
        for name in row.shown.iter().skip(fit).chain(&row.folded) {
            let wide = chip_width(ui, drawn, shapes, name, small);
            if x + wide > width + END - gap::M && x > 0.0 {
                (x, line) = (0.0, line + 1);
            }
            chips.push(Chip { name, x, line, wide });
            x += wide;
            if reaches.len() < line {
                reaches.push((small * 0.7, small * 0.2));
            }
            if let (Some(reach), Some(ink)) = (reaches.last_mut(), drawn.and_then(|drawn| shapes.ink(drawn, name))) {
                *reach = (reach.0.max(ink.y1 as f32 * small / upm), reach.1.max(-ink.y0 as f32 * small / upm));
            }
        }
    }
    let mut top = ROW;
    let under = reaches.into_iter().map(|(over, below)| {
        let band = Band { top: top + gap::XS, high: over + below, foot: top + gap::XS + over };
        top = band.top + band.high;
        band
    });
    let under = under.collect();
    Laid { large, small, foot, chips, more, under }
}

impl GroupRows<'_> {
    /// Draws the list in `rect`. Gives what was done, and the row under the pointer while something is dragged.
    pub fn show(
        mut self,
        ui: &mut Ui,
        rect: Rect,
        drawn: Option<Drawn<'_>>,
        mut menu: impl FnMut(&mut Ui, usize, Option<&str>),
    ) -> (Vec<RowSaid>, Option<usize>) {
        let look = Look::of(ui);
        let mut said = Vec::new();
        let mut over = None;
        ui.painter().rect_filled(rect, 0.0, look.paper);
        let heading = rect.with_max_y(rect.top() + HEADING);
        words_in(ui, heading.shrink2(vec2(14.0, 0.0)), self.heading, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
        ui.painter().hline(rect.x_range(), heading.bottom(), Stroke::new(1.0, look.line));
        let list = rect.with_min_y(heading.bottom() + 1.0);

        let shapes = kept(ui);
        let Ok(mut shapes) = shapes.0.lock() else { return (said, over) };
        if let Some(drawn) = drawn {
            shapes.fit(drawn, ui.ctx().pixels_per_point());
        }
        let width = (list.width() - LETTERS - END).max(40.0);
        // Only an open row has a height of its own: the others are not laid out until they are seen.
        let mut tops = Vec::with_capacity(self.rows.len() + 1);
        let mut total = 0.0;
        for row in self.rows {
            tops.push(total);
            total += if self.open.contains(&row.name) { lay(ui, row, true, width, drawn, &mut shapes).height() } else { ROW };
        }
        tops.push(total);

        let mut inner = ui.new_child(UiBuilder::new().max_rect(list).id_salt("group rows"));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut paper = Paper { name: "group rows", height: list.height(), total, bare: true, ..Paper::default() };
        let id = paper.stop(&inner);
        let has = inner.memory(|memory| memory.has_focus(id));
        let count = self.rows.len();
        let hand_id = id.with("in hand");
        let chosen = self.chosen.and_then(|chosen| self.rows.iter().position(|row| row.name == chosen));
        let mut hand = inner.data(|data| data.get_temp::<usize>(hand_id)).or(chosen).unwrap_or(0).min(count.saturating_sub(1));
        if has && fresh(&inner) && count > 0 {
            let before = hand;
            let (space, open, close) = inner.input(|input| {
                hand = hand.saturating_add(input.num_presses(Key::ArrowDown));
                hand = hand.saturating_sub(input.num_presses(Key::ArrowUp)).min(count - 1);
                (input.key_pressed(Key::Space), input.key_pressed(Key::ArrowRight), input.key_pressed(Key::ArrowLeft))
            });
            if space {
                said.push(RowSaid::Chosen(hand));
            }
            if open || close {
                said.push(RowSaid::Open(hand, open));
            }
            if hand != before
                && let Some((top, end)) = tops.get(hand).zip(tops.get(hand + 1))
            {
                paper.reveal = Some(Rangef::new(*top, *end));
            }
        }
        if let Some(at) = self.reveal.and_then(|name| self.rows.iter().position(|row| row.name == name)) {
            if let Some(top) = tops.get(at) {
                paper.reveal = Some(Rangef::new(*top, top + list.height()));
            }
            hand = at;
        }

        let pointer = inner.input(|input| input.pointer.interact_pos());
        let mut renaming = self.renaming.take();
        let mut took = false;
        let keys = paper.show(&mut inner, |ui, all, seen| {
            let first = tops.partition_point(|top| *top <= seen.min).saturating_sub(1);
            for (at, row) in self.rows.iter().enumerate().skip(first) {
                let Some((top, end)) = tops.get(at).zip(tops.get(at + 1)) else { break };
                if *top > seen.max {
                    break;
                }
                let place = Rect::from_min_max(pos2(all.left(), all.top() + top), pos2(all.right(), all.top() + end));
                let open = self.open.contains(&row.name);
                let laid = lay(ui, row, open, width, drawn, &mut shapes);
                let under = self.dragging && pointer.is_some_and(|at| list.contains(at) && place.contains(at));
                let chosen = self.chosen == Some(row.name.as_str());
                if under {
                    over = Some(at);
                    ui.painter().rect_filled(place, size::RADIUS, look.soft);
                } else if chosen {
                    ui.painter().rect_filled(place.with_max_y(place.top() + ROW), 0.0, look.chosen);
                }
                let row_id = id.with(&row.name);
                let whole = ui.interact(place, row_id, Sense::CLICK);
                whole.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, format!("@{}", row.name)));
                if whole.clicked() || whole.secondary_clicked() {
                    said.push(RowSaid::Chosen(at));
                    (hand, took) = (at, true);
                }
                context_menu(ui, &whole, "Group in Kerning Groups", |ui| menu(ui, at, None));

                let first_line = place.with_max_y(place.top() + ROW);
                if laid.more.is_some() {
                    let turn = Rect::from_center_size(pos2(place.left() + TURN + 2.0, first_line.center().y), vec2(20.0, 32.0));
                    let response = ui.interact(turn, row_id.with("turn"), Sense::CLICK);
                    response.widget_info(|| WidgetInfo::selected(Role::Button, true, open, format!("Open @{}", row.name)));
                    let mark = if open { "⌄" } else { "›" };
                    words_in(ui, turn, mark, FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER);
                    if response.clicked() {
                        said.push(RowSaid::Open(at, !open));
                    }
                }
                let name = Rect::from_min_max(
                    pos2(place.left() + NAME, first_line.center().y - size::CONTROL / 2.0),
                    pos2(place.left() + LAID_FROM - gap::XS, first_line.center().y + size::CONTROL / 2.0),
                );
                match renaming.as_mut().filter(|renaming| renaming.0 == row.name) {
                    Some((_, typed)) => {
                        if let Some(keep) = rename_field(ui, name, typed) {
                            said.push(RowSaid::Renamed(keep));
                        }
                    }
                    None => {
                        words_in(ui, name, &format!("@{}", row.name), FontId::proportional(size::WORDS), look.hold, Align2::LEFT_CENTER);
                        let response = ui.interact(name, row_id.with("name"), Sense::CLICK);
                        if response.clicked() || response.secondary_clicked() {
                            said.push(RowSaid::Chosen(at));
                            (hand, took) = (at, true);
                        }
                        if response.double_clicked() {
                            said.push(RowSaid::Rename(at));
                        }
                        context_menu(ui, &response, "Name of a Group", |ui| menu(ui, at, None));
                    }
                }

                let painter = ui.painter().with_clip_rect(place.intersect(ui.clip_rect()));
                let mut pointed = None;
                for chip in &laid.chips {
                    let band = chip.line.checked_sub(1).and_then(|line| laid.under.get(line));
                    let (top, high, foot) = band.map_or((gap::S, ROW - 2.0 * gap::S, laid.foot), |band| (band.top, band.high, band.foot));
                    let room = Rect::from_min_size(pos2(place.left() + LETTERS + chip.x, place.top() + top), vec2(chip.wide, high));
                    let response = ui.interact(room, row_id.with(("letter", chip.name)), Sense::click_and_drag());
                    let picked = self.picked_in == Some(row.name.as_str()) && self.picked.contains(chip.name);
                    response.widget_info(|| WidgetInfo::selected(Role::Button, true, picked, format!("{} in @{}", chip.name, row.name)));
                    if picked {
                        painter.rect_filled(room, size::RADIUS, look.soft);
                    }
                    if response.hovered() && !self.dragging {
                        pointed = Some(chip.name);
                        if !picked {
                            painter.rect_filled(room, size::RADIUS, look.hover);
                        }
                    }
                    let drew = drawn.is_some_and(|drawn| {
                        letter_with_edge(
                            &painter,
                            &mut shapes,
                            drawn,
                            chip.name,
                            self.right,
                            laid.small,
                            room.center().x,
                            place.top() + foot,
                            look.ink,
                            look.hand,
                        )
                    });
                    if !drew {
                        words_in(ui, room, chip.name, FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER);
                    }
                    if response.clicked() {
                        said.push(RowSaid::Clicked(at, chip.name.to_owned()));
                        (hand, took) = (at, true);
                    }
                    if response.secondary_clicked() {
                        said.push(RowSaid::Menued(at, chip.name.to_owned()));
                    }
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        said.push(RowSaid::Dragged(at, chip.name.to_owned()));
                    }
                    context_menu(ui, &response, "Glyph in a Group", |ui| menu(ui, at, Some(chip.name)));
                    response.on_hover_text(chip.name);
                }
                if let Some((x, more)) = laid.more {
                    let count =
                        Rect::from_min_size(pos2(place.left() + LETTERS + x, first_line.center().y - size::CONTROL / 2.0), vec2(MORE, size::CONTROL));
                    let response = ui.interact(count, row_id.with("more"), Sense::CLICK);
                    words_in(ui, count, &format!("+{more}"), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
                    if response.clicked() {
                        said.push(RowSaid::Open(at, !open));
                    }
                }
                if let Some(drawn) = drawn {
                    let names: Vec<&str> = row.shown.iter().take(LAID).map(String::as_str).collect();
                    let at = if self.right { place.left() + LAID_TO - 13.0 } else { place.left() + LAID_FROM + 13.0 };
                    let over = Over {
                        names: &names,
                        front: pointed,
                        right: self.right,
                        at,
                        foot: place.top() + laid.foot,
                        em: laid.large,
                        strength: 1.0,
                        solid_one: true,
                    };
                    laid_over(&painter, &mut shapes, drawn, &look, &over);
                }
                let number = first_line.with_min_x(first_line.right() - END).with_max_x(first_line.right() - 14.0);
                words_in(ui, number, &row.number.to_string(), FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
                ui.painter().hline(place.x_range(), place.bottom(), Stroke::new(1.0, look.line));
                if under {
                    ui.painter().rect_stroke(place, size::RADIUS, Stroke::new(2.0, look.hold), StrokeKind::Inside);
                } else if has && at == hand && ui.data(|data| data.get_temp::<bool>(id.with("ring"))) == Some(true) {
                    ui.painter().rect_stroke(place.shrink(2.0), size::RADIUS, Stroke::new(2.0, look.hold), StrokeKind::Inside);
                }
            }
            // A drag near the top or the bottom moves the list.
            if self.dragging
                && let Some(at) = pointer.filter(|at| list.x_range().contains(at.x))
            {
                let step = if (list.top() - HEADING..list.top() + 32.0).contains(&at.y) {
                    12.0
                } else if (list.bottom() - 32.0..list.bottom()).contains(&at.y) {
                    -12.0
                } else {
                    0.0
                };
                if step != 0.0 {
                    ui.scroll_with_delta(vec2(0.0, step));
                    ui.ctx().request_repaint();
                }
            }
        });
        if took && !has {
            keys.take(&inner, false);
        }
        if fresh(&inner) {
            inner.data_mut(|data| data.insert_temp::<usize>(hand_id, hand));
        }
        if !said.is_empty() {
            inner.ctx().request_repaint();
        }
        (said, over)
    }
}
