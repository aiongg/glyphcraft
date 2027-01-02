//! The column Left or Right: every glyph is drawn, a group under its name. Only the lines that are seen are drawn, so that a
//! rule with many hundreds of glyphs scrolls as fast as one with three.

use std::collections::{BTreeSet, HashSet};

use egui::{Align2, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{Face, fresh, icon_button, words_as, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Label, Look, Way, fill, gap, own, size, t, way};

use crate::draw::{Pen, under, wide};
use crate::model::Member;

pub const HEAD: f32 = 38.0;
const CELL: f32 = 34.0;
const EM: f32 = 26.0;
const GROUP: f32 = 26.0;

pub enum Did {
    Add,
    /// The members at these places leave the column.
    Remove(BTreeSet<usize>),
}

/// The chosen members, by their place.
#[derive(Default)]
pub struct Column {
    chosen: BTreeSet<usize>,
    last: usize,
}

enum Line<'a> {
    Name(usize, &'a Member),
    /// Glyphs side by side, each with the member it belongs to.
    Glyphs(Vec<(usize, &'a str)>),
}

impl Column {
    pub fn clear(&mut self) {
        self.chosen.clear();
    }

    /// The heading of a column with its count and buttons.
    pub fn head(ui: &mut Ui, rect: Rect, title: &'static str, count: usize, can_remove: bool) -> (bool, bool) {
        let look = Look::of(ui);
        under(ui, rect);
        let inner = rect.shrink2(vec2(gap::m(), 0.0));
        let way = Way::of(inner);
        words_as(ui, inner, title, Face::Bold, look.text);
        let count_at = inner.with_min_x(inner.left() + wide(ui, t(title)) + gap::m());
        words_in(ui, way.rect(count_at), own(count.to_string()), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
        let buttons =
            Rect::from_min_max(pos2(inner.right() - 2.0 * size::control() - gap::xs(), inner.center().y - size::control() / 2.0), inner.max);
        let (mut add, mut remove) = (false, false);
        let buttons = way.rect(buttons.with_max_y(inner.center().y + size::control() / 2.0));
        ui.scope_builder(UiBuilder::new().max_rect(buttons), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap::xs();
                add = icon_button(ui, "plus", fill!("Add to {title}", title = Label::from(title)), true) && fresh(ui);
                remove = icon_button(ui, "minus", fill!("Take out of {title}", title = Label::from(title)), can_remove) && fresh(ui);
            });
        });
        (add, remove)
    }

    /// `rtl`: the glyphs run from the right, which they also do where the window is read that way. `taken`: glyphs an earlier
    /// rule takes, which are pale.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        title: &'static str,
        members: &[Member],
        taken: &[String],
        rtl: bool,
        pen: Pen<'_>,
    ) -> Option<Did> {
        self.chosen.retain(|at| *at < members.len());
        let from_right = rtl || way::from_right();
        let mut did = None;
        let count = members.iter().map(|m| if m.is_edge() { 0 } else { m.count }).sum();
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), size::row(HEAD)));
        let (add, remove) = Self::head(ui, head, title, count, !self.chosen.is_empty());
        if add {
            did = Some(Did::Add);
        }
        if remove {
            did = Some(Did::Remove(std::mem::take(&mut self.chosen)));
        }

        let body = rect.with_min_y(head.bottom());
        let look = Look::of(ui);
        ui.painter().rect_filled(body, 0.0, look.paper);
        let id = ui.scope_id().with(("column", title));
        let behind = ui.interact(body, id, Sense::click());
        if behind.clicked() {
            self.chosen.clear();
            behind.request_focus();
        }
        let columns = (((body.width() - 2.0 * gap::m()) / CELL).floor().max(1.0)) as usize;
        let lines = lines(members, columns);
        let heights: Vec<f32> = lines.iter().map(|line| if matches!(line, Line::Name(..)) { size::row(GROUP) } else { CELL }).collect();
        let total: f32 = heights.iter().sum::<f32>() + gap::s();
        let pale: HashSet<&str> = taken.iter().map(String::as_str).collect();
        let mut clicked = None;
        let mut menu = false;
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ScrollArea::vertical().id_salt(("column", title)).auto_shrink(false).show_viewport(ui, |ui, seen| {
                let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
                let mut top = gap::xs();
                for (line, height) in lines.iter().zip(&heights) {
                    let from = top;
                    top += height;
                    if top < seen.min.y || from > seen.max.y {
                        continue;
                    }
                    let y = all.top() + from;
                    let start = all.left() + gap::m();
                    match line {
                        Line::Name(member, group) => {
                            let place = Rect::from_min_size(pos2(start, y), vec2(all.width() - 2.0 * gap::m(), size::row(GROUP)));
                            let response = ui.interact(place, id.with(("name", *member)), Sense::click());
                            if self.chosen.contains(member) {
                                ui.painter().rect_filled(place.expand2(vec2(gap::xs(), 0.0)), size::RADIUS, look.chosen);
                            }
                            let words = if group.is_edge() { group.name() } else { own(format!("{}  {}", group.name(), group.count)) };
                            // The side is turned once more where the window is read from the right.
                            let align = if rtl && !way::from_right() { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
                            words_in(ui, place, words, FontId::proportional(size::WORDS), look.hold, align);
                            if response.clicked() || response.secondary_clicked() {
                                clicked = Some((*member, response.secondary_clicked()));
                            }
                            context_menu(ui, &response, "Glyphs of a rule", |ui| menu |= menu_row(ui, "Take Out", true));
                        }
                        Line::Glyphs(glyphs) => {
                            for (column, (member, name)) in glyphs.iter().enumerate() {
                                let x = if from_right { all.right() - gap::m() - (column + 1) as f32 * CELL } else { start + column as f32 * CELL };
                                let place = Rect::from_min_size(pos2(x, y), vec2(CELL, CELL));
                                let response = ui.interact(place, id.with(("glyph", from.to_bits(), column)), Sense::click());
                                if self.chosen.contains(member) {
                                    ui.painter().rect_filled(place, size::RADIUS, look.chosen);
                                } else if response.hovered() {
                                    ui.painter().rect_filled(place, size::RADIUS, look.hover);
                                }
                                let color = if pale.contains(name) { look.pale } else { look.ink };
                                pen.glyph(ui, place, name, EM, color);
                                if response.clicked() || response.secondary_clicked() {
                                    clicked = Some((*member, response.secondary_clicked()));
                                }
                                context_menu(ui, &response, "Glyphs of a rule", |ui| menu |= menu_row(ui, "Take Out", true));
                                response.on_hover_text(*name);
                            }
                        }
                    }
                }
            });
        });
        if let Some((member, secondary)) = clicked {
            let keys = ui.input(|input| input.modifiers);
            if secondary && self.chosen.contains(&member) {
            } else if keys.shift {
                self.chosen.extend(self.last.min(member)..=self.last.max(member));
            } else if keys.command {
                if !self.chosen.remove(&member) {
                    self.chosen.insert(member);
                }
            } else {
                self.chosen = BTreeSet::from([member]);
            }
            self.last = member;
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let pressed = ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Delete) || input.consume_key(Modifiers::NONE, Key::Backspace));
        if (menu || pressed) && !self.chosen.is_empty() {
            did = Some(Did::Remove(std::mem::take(&mut self.chosen)));
        }
        did
    }
}

/// The lines of a column: the single glyphs first, then each group under its name.
fn lines(members: &[Member], columns: usize) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let single: Vec<(usize, &str)> =
        members.iter().enumerate().filter(|(_, m)| m.is_glyph()).filter_map(|(at, m)| Some((at, m.glyphs.first()?.as_str()))).collect();
    out.extend(single.chunks(columns).map(|line| Line::Glyphs(line.to_vec())));
    for (at, member) in members.iter().enumerate().filter(|(_, m)| !m.is_glyph()) {
        out.push(Line::Name(at, member));
        let glyphs: Vec<(usize, &str)> = member.glyphs.iter().map(|name| (at, name.as_str())).collect();
        out.extend(glyphs.chunks(columns).map(|line| Line::Glyphs(line.to_vec())));
    }
    out
}
