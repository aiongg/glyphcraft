//! Many small sets of letters under one box to tick: a line that shows the first of them and how many there are, and opens to
//! a list of them, each with its own box. In the list ↑ and ↓ go through the sets and Space ticks.

use egui::{Align, Align2, Color32, FontId, Key, Rangef, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, check, fresh, words_in};
use glyphcraft_kit::{Label, Look, Way, gap, icons, own, size, way};

use super::pick_list::{BOX, tick};
use super::side_mark::side_mark;
use super::{Drawn, Paper, grouped, whole_rows, wide};
use crate::form::room_for;

/// One set of the list.
pub struct LetterSet {
    pub letters: Vec<String>,
    pub name: String,
    /// The one glyph of a pair it is for, the first or the second; `None` when it is for both.
    pub second: Option<bool>,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gathering {
    /// The box of the line: all of them, or none.
    All,
    Open,
    One(usize),
}

pub struct Gathered<'a> {
    name: Label<'a>,
    sets: &'a [LetterSet],
    open: bool,
}

fn width(drawn: Drawn<'_>, name: &str) -> f32 {
    drawn.letters.drawn_width(drawn.doc, name, drawn.master, size::LETTER_LARGE).max(gap::s()) + gap::xs()
}

/// The letters of a set side by side from the left of `room`, as many as there is room for; gives where they end. Both are counted
/// from the left, and `way` turns them.
fn letters(ui: &Ui, drawn: Option<Drawn<'_>>, names: &[String], room: Rect, way: Way, ink: Color32) -> f32 {
    let mut x = room.left();
    let Some(drawn) = drawn else { return x };
    for name in names {
        let wide = width(drawn, name);
        if x + wide > room.right() {
            break;
        }
        let place = Rect::from_min_size(pos2(x, room.top()), vec2(wide, room.height()));
        drawn.letters.paint_middle(ui.painter(), drawn.doc, name, drawn.master, way.rect(place), size::LETTER_LARGE, ink);
        x += wide;
    }
    x
}

impl<'a> Gathered<'a> {
    pub fn new(name: impl Into<Label<'a>>, sets: &'a [LetterSet]) -> Gathered<'a> {
        Gathered { name: name.into(), sets, open: false }
    }

    /// Shows the list of the sets under the line.
    pub fn open(self, open: bool) -> Gathered<'a> {
        Gathered { open, ..self }
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<Gathering> {
        let look = Look::of(ui);
        let mut said = None;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::PART_BOX), Sense::hover());
        ui.painter().rect_filled(rect, size::RADIUS, look.paper);
        ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        let inner = rect.shrink2(vec2(gap::m(), 0.0));
        let all = !self.sets.is_empty() && self.sets.iter().all(|set| set.on);
        let way = Way::of(rect);
        let mut box_row = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(self.name.english()).layout(way::from_start(Align::Center)));
        if check(&mut box_row, &self.name, all).is_some() && fresh(ui) {
            said = Some(Gathering::All);
        }
        let after = way.rect(box_row.min_rect()).right() + gap::m();
        let more = way.rect(Rect::from_min_max(pos2(after, rect.top()), rect.max));
        let response = ui.interact(more, ui.scope_id().with((self.name.english(), "open")), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(more.shrink(1.0), size::RADIUS, look.hover);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(more, size::RADIUS, Stroke::new(2.0, look.hold), StrokeKind::Inside);
        }
        let turn = if self.open { "chevron-down" } else { "chevron-right" };
        icons::paint(ui.painter(), way.pos(pos2(inner.right() - size::ICON / 2.0, rect.center().y)), turn, size::ICON, look.quiet);
        let count = grouped(self.sets.len() as u64);
        let end = inner.right() - size::ICON - gap::s();
        words_in(ui, way.rect(inner.with_max_x(end)), own(&count), FontId::proportional(size::WORDS), look.quiet, Align2::RIGHT_CENTER);
        let end = end - wide(ui, &count, Face::Plain, size::WORDS) - gap::m();
        let mut x = after;
        for set in self.sets {
            let needed: f32 = drawn.map_or(0.0, |drawn| set.letters.iter().map(|name| width(drawn, name)).sum());
            if x + needed > end {
                break;
            }
            x = letters(ui, drawn, &set.letters, Rect::from_x_y_ranges(x..=end, rect.y_range()), way, look.quiet) + gap::m();
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}: {count}", self.name)));
        if response.clicked() && fresh(ui) {
            said = Some(Gathering::Open);
        }
        if self.open {
            said = self.list(ui, drawn).or(said);
        }
        if said.is_some() {
            ui.ctx().request_repaint();
        }
        said
    }

    fn list(&self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<Gathering> {
        let (row, count, pad) = (size::glyph_row(), self.sets.len(), gap::xs());
        let total = count as f32 * row + 2.0 * pad;
        let room = room_for(ui, total);
        let height = whole_rows(room, pad, row);
        let mut paper = Paper { name: "sets", height, total, ..Paper::default() };
        let id = paper.stop(ui);
        let kept = id.with("in hand");
        let has = ui.memory(|memory| memory.has_focus(id));
        let mut hand = ui.data(|data| data.get_temp::<usize>(kept)).unwrap_or(0).min(count.saturating_sub(1));
        let mut said = None;
        if has && fresh(ui) && count > 0 {
            let before = hand;
            let space = ui.input(|input| {
                hand = hand.saturating_add(input.num_presses(Key::ArrowDown));
                hand = hand.saturating_sub(input.num_presses(Key::ArrowUp)).min(count - 1);
                input.key_pressed(Key::Space)
            });
            if hand != before {
                let top = hand as f32 * row;
                paper.reveal = Some(Rangef::new(top, top + row + 2.0 * pad));
            }
            said = space.then_some(Gathering::One(hand));
        }
        let keys = paper.show(ui, |ui, all, seen| {
            let look = Look::of(ui);
            let way = Way::of(all);
            let first = ((seen.min - pad) / row).floor().max(0.0) as usize;
            let last = (((seen.max - pad) / row).ceil().max(0.0) as usize).min(count);
            for at in first..last {
                let Some(set) = self.sets.get(at) else { continue };
                let place = Rect::from_min_size(pos2(all.left() + pad, all.top() + pad + at as f32 * row), vec2(all.width() - 2.0 * pad, row));
                let response = ui.interact(place, id.with(at), Sense::CLICK);
                response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, set.on, set.letters.join(" ")));
                if has && at == hand {
                    ui.painter().rect_filled(place, size::RADIUS, look.chosen);
                } else if response.hovered() {
                    ui.painter().rect_filled(place, size::RADIUS, look.hover);
                }
                let rest = place.shrink2(vec2(gap::s(), 0.0));
                tick(ui, Rect::from_center_size(way.pos(pos2(rest.left() + BOX / 2.0, rest.center().y)), vec2(BOX, BOX)), set.on, false);
                let name = rest.with_min_x(rest.right() - size::LABEL);
                words_in(ui, way.rect(name), own(format!("@{}", set.name)), FontId::proportional(size::WORDS), look.hold, Align2::LEFT_CENTER);
                let mark = Rect::from_x_y_ranges(name.left() - size::control() * 2.0..=name.left(), rest.y_range());
                if let Some(second) = set.second {
                    side_mark(ui, way.rect(mark), second);
                }
                let room = Rect::from_x_y_ranges(rest.left() + BOX + gap::m()..=mark.left(), rest.y_range());
                letters(ui, drawn, &set.letters, room, way, look.ink);
                if response.clicked() && fresh(ui) {
                    hand = at;
                    said = Some(Gathering::One(at));
                }
            }
        });
        if said.is_some() && !has {
            keys.take(ui, false);
        }
        if fresh(ui) {
            ui.data_mut(|data| data.insert_temp(kept, hand));
        }
        said
    }
}
