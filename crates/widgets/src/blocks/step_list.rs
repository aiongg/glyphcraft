//! Steps that run one after the other, on paper: a grip, the name and the value of each. A row is dragged to another place,
//! and one of them is in hand. With the keys: ↑ and ↓ take another one, ⌥↑ and ⌥↓ move it, Delete removes it.

use egui::{CursorIcon, Key, Rect, Role, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words_in};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::tongue::{Label, own, t};
use glyphcraft_kit::{Look, Way, gap, icons, size};

use super::{Paper, whole_rows};
use crate::form::room_for;

/// The most rows seen at once.
const SEEN: usize = 6;

pub struct StepList<'a> {
    name: &'a str,
    /// The name of each step, and its value, which shows as it is.
    steps: &'a [(&'static str, String)],
    chosen: usize,
}

/// What a person did with the list.
#[derive(Default)]
pub struct Listed {
    pub chosen: Option<usize>,
    /// The step that is moved, and the place it then has.
    pub moved: Option<(usize, usize)>,
    pub removed: Option<usize>,
}

impl<'a> StepList<'a> {
    /// `name` is for its ids.
    pub fn new(name: &'a str, steps: &'a [(&'static str, String)], chosen: usize) -> StepList<'a> {
        StepList { name, steps, chosen }
    }

    pub fn show(self, ui: &mut Ui) -> Listed {
        let row = size::glyph_row();
        let count = self.steps.len();
        let total = count as f32 * row + 2.0 * gap::xs();
        let height = whole_rows(total.min(SEEN as f32 * row + 2.0 * gap::xs()), gap::xs(), row);
        let top = self.chosen as f32 * row;
        // The chosen row is brought into view when it becomes another one, so that one can scroll away from it.
        let was = ui.scope_id().with((self.name, "chosen"));
        let new = ui.data(|data| data.get_temp::<usize>(was)) != Some(self.chosen);
        if fresh(ui) {
            ui.data_mut(|data| data.insert_temp(was, self.chosen));
        }
        let reveal = new.then(|| egui::Rangef::new(top, top + row + 2.0 * gap::xs()));
        let mut out = Listed::default();
        let mut over = None;
        let paper = Paper { name: self.name, height, total, step: None, reveal, ..Paper::default() };
        let keys = paper.show(ui, |ui, all, _| {
            let look = Look::of(ui);
            let first = all.top() + gap::xs();
            for (at, (name, value)) in self.steps.iter().enumerate() {
                let place = Rect::from_min_size(pos2(all.left() + gap::xs(), first + at as f32 * row), vec2(all.width() - 2.0 * gap::xs(), row));
                let mut inner = ui.new_child(UiBuilder::new().max_rect(place).id_salt(("step", at)));
                let (rect, response) = list_row(&mut inner, "row", at == self.chosen, row);
                let way = Way::of(rect);
                let grip = pos2(rect.left() + gap::s() + size::ICON / 2.0, rect.center().y);
                icons::paint(ui.painter(), way.pos(grip), "grip", size::ICON, look.quiet);
                let font = egui::FontId::proportional(size::WORDS);
                let right = rect.right() - gap::s();
                let wide = ui.painter().layout_no_wrap(value.clone(), font.clone(), look.quiet).size().x.ceil();
                let end = way.rect(rect.with_min_x(right - wide).with_max_x(right));
                words_in(ui, end, own(value), font.clone(), look.quiet, egui::Align2::RIGHT_CENTER);
                let words = rect.with_min_x(grip.x + size::ICON / 2.0 + gap::s()).with_max_x(right - wide - gap::s());
                words_in(ui, way.rect(words), *name, font, look.text, egui::Align2::LEFT_CENTER);
                response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, at == self.chosen, t(name)));
                if response.clicked() {
                    out.chosen = Some(at);
                }
                if response.dragged() || response.drag_stopped() {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    let y = ui.input(|input| input.pointer.latest_pos()).map(|at| at.y);
                    over = y.map(|y| (at, (((y - first) / row).round().max(0.0) as usize).min(count), response.drag_stopped()));
                }
            }
            if over.is_some() && row_drag_given_up(ui) {
                over = None;
            }
            // Where the dragged row would go.
            if let Some((from, before, false)) = over
                && before != from
                && before != from.saturating_add(1)
            {
                ui.painter().hline(all.x_range().shrink(gap::xs()), first + before as f32 * row, Stroke::new(2.0, look.hold));
            }
        });
        if let Some((from, before, true)) = over {
            let to = if before > from { before.saturating_sub(1) } else { before };
            out.moved = (to != from).then_some((from, to));
        }
        if keys.has && fresh(ui) {
            let (up, down, alt, gone) = ui.input(|input| {
                let gone = input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace);
                (input.key_pressed(Key::ArrowUp), input.key_pressed(Key::ArrowDown), input.modifiers.alt, gone)
            });
            let next = match (up, down) {
                (true, _) => self.chosen.checked_sub(1),
                (_, true) => Some(self.chosen + 1).filter(|next| *next < count),
                _ => None,
            };
            match next {
                Some(next) if alt => out.moved = Some((self.chosen, next)),
                Some(next) => out.chosen = Some(next),
                None => {}
            }
            out.removed = gone.then_some(self.chosen);
        }
        out
    }
}

/// Names to take one of, such as the filters a step can be added from, all on one paper, with a line above the one at `split`: a
/// click takes one, as does Return on the one ↑ and ↓ went to. Gives the place of the one taken. With `take` the list gets the keys.
/// `name` is for its ids.
pub fn step_choices<'a>(
    ui: &mut Ui,
    name: &str,
    names: &[impl Clone + Into<Label<'a>>],
    chosen: &mut usize,
    split: usize,
    take: bool,
) -> Option<usize> {
    let row = size::control();
    let total = names.len() as f32 * row + 2.0 * gap::xs();
    let mut taken = None;
    let mut moved = false;
    if fresh(ui) {
        let (up, down, enter) = ui.input(|input| (input.key_pressed(Key::ArrowUp), input.key_pressed(Key::ArrowDown), input.key_pressed(Key::Enter)));
        if up {
            *chosen = chosen.saturating_sub(1);
        }
        if down {
            *chosen = chosen.saturating_add(1).min(names.len().saturating_sub(1));
        }
        moved = up || down;
        taken = Some(*chosen).filter(|at| enter && *at < names.len());
    }
    let reveal = moved.then(|| {
        let top = *chosen as f32 * row;
        egui::Rangef::new(top, top + row + 2.0 * gap::xs())
    });
    let height = whole_rows(room_for(ui, total), gap::xs(), row);
    let keys = Paper { name, height, total, step: None, reveal, ..Paper::default() }.show(ui, |ui, all, _| {
        for (at, one) in names.iter().enumerate() {
            let one: Label<'_> = one.clone().into();
            let place =
                Rect::from_min_size(pos2(all.left() + gap::xs(), all.top() + gap::xs() + at as f32 * row), vec2(all.width() - 2.0 * gap::xs(), row));
            let mut inner = ui.new_child(UiBuilder::new().max_rect(place).id_salt(("choice", at)));
            let (rect, response) = list_row(&mut inner, "row", at == *chosen, row);
            words_in(ui, rect, &one, egui::FontId::proportional(size::WORDS), Look::of(ui).text, egui::Align2::LEFT_CENTER);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, one.shown()));
            if at == split && at > 0 {
                ui.painter().hline(all.x_range().shrink(gap::s()), place.top(), Stroke::new(1.0, Look::of(ui).line));
            }
            if response.clicked() {
                taken = Some(at);
            }
        }
    });
    if take && !keys.has && fresh(ui) {
        keys.take(ui, false);
    }
    taken
}
