//! The column Changes: each glyph with what it becomes. The alternates of a glyph are chosen at its row, and one without
//! any gets one there.

use std::collections::BTreeSet;

use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::popover::Popover;
use egui::{Align2, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{button, fresh, words_in};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Look, gap, icons, size};
use glyphcraft_widgets::fields::{self, Cursor};

use crate::column::{Column, HEAD};
use crate::draw::Pen;

const ROW: f32 = 58.0;
/// The least width of a pair, and the height of the names under the alternates offered.
const PAIR: f32 = 176.0;
const NAME: f32 = 16.0;
const CELL: f32 = 40.0;
/// From one alternate offered to the next, so that their names stay apart.
const APART: f32 = 56.0;
const EM: f32 = 30.0;

pub enum Did {
    Add,
    Remove(BTreeSet<usize>),
    /// The glyph at this place becomes this one.
    Set(usize, String),
    /// The glyph at this place gets a new alternate with this name.
    Make(usize, String),
}

/// The other forms of a glyph that the font has, in its order.
pub fn alternates(font: &Font, glyph: &str) -> Vec<String> {
    let stem = |name: &str| name.char_indices().skip(1).find(|(_, c)| *c == '.').map_or(name.len(), |(at, _)| at);
    let own = glyph.get(..stem(glyph)).unwrap_or(glyph);
    let same = |name: &str| name != glyph && name.get(..stem(name)) == Some(own);
    font.glyphs.iter().filter(|g| g.export && same(&g.name)).map(|g| g.name.to_string()).collect()
}

#[derive(Default)]
pub struct Changes {
    chosen: BTreeSet<usize>,
    /// The row whose alternates are listed.
    listed: Option<usize>,
    /// The row whose field for a new alternate is open, and the name typed there.
    naming: Option<(usize, String)>,
    cursor: Cursor,
}

impl Changes {
    pub fn clear(&mut self) {
        self.chosen.clear();
        self.naming = None;
        self.listed = None;
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, changes: &[(String, Option<String>)], rtl: bool, pen: Pen<'_>) -> Option<Did> {
        self.chosen.retain(|at| *at < changes.len());
        let mut did = None;
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD));
        let (add, remove) = Column::head(ui, head, "Changes", changes.len(), !self.chosen.is_empty());
        if add {
            did = Some(Did::Add);
        }
        if remove {
            did = Some(Did::Remove(std::mem::take(&mut self.chosen)));
        }
        let body = rect.with_min_y(head.bottom());
        let look = Look::of(ui);
        ui.painter().rect_filled(body, 0.0, look.paper);
        let id = ui.scope_id().with("changes");
        if ui.interact(body, id, Sense::click()).clicked() {
            self.chosen.clear();
        }
        // Several with their alternates still to choose take a row each.
        let waiting = changes.iter().any(|(glyph, to)| to.is_none() && !alternates(&pen.doc.font, glyph).is_empty());
        let columns = if waiting { 1 } else { ((body.width() / PAIR).floor() as usize).max(1) };
        let wide = body.width() / columns as f32;
        let rows = changes.len().div_ceil(columns);
        let height = ROW + if waiting { NAME } else { 0.0 };
        let mut clicked = None;
        let mut menu = false;
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ScrollArea::vertical().id_salt("changes").auto_shrink(false).show_viewport(ui, |ui, seen| {
                let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * height + gap::M), Sense::hover());
                for (at, (from, to)) in changes.iter().enumerate() {
                    let (line, column) = (at / columns, at % columns);
                    let top = line as f32 * height + gap::S;
                    if top + height < seen.min.y || top > seen.max.y {
                        continue;
                    }
                    let column = if rtl { columns - 1 - column } else { column };
                    let place = Rect::from_min_size(pos2(all.left() + column as f32 * wide, all.top() + top), vec2(wide, height));
                    let response = ui.interact(place.shrink2(vec2(gap::S, 2.0)), id.with(at), Sense::click());
                    if self.chosen.contains(&at) {
                        ui.painter().rect_filled(response.rect, size::RADIUS, look.chosen);
                    }
                    if response.clicked() || response.secondary_clicked() {
                        clicked = Some(at);
                    }
                    context_menu(ui, &response, "Glyph that changes", |ui| menu |= menu_row(ui, "Take Out", true));
                    if let Some(picked) = self.pair(ui, place, at, from, to.as_deref(), rtl, pen) {
                        did = Some(picked);
                    }
                }
            });
        });
        if let Some(at) = clicked {
            if ui.input(|input| input.modifiers.command) {
                if !self.chosen.remove(&at) {
                    self.chosen.insert(at);
                }
            } else {
                self.chosen = BTreeSet::from([at]);
            }
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let pressed = ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Delete) || input.consume_key(Modifiers::NONE, Key::Backspace));
        if (menu || pressed) && !self.chosen.is_empty() {
            did = Some(Did::Remove(std::mem::take(&mut self.chosen)));
        }
        did
    }

    /// One glyph, an arrow and what it becomes. From right to left the arrow points left.
    #[allow(clippy::too_many_arguments)]
    fn pair(&mut self, ui: &mut Ui, place: Rect, at: usize, from: &str, to: Option<&str>, rtl: bool, pen: Pen<'_>) -> Option<Did> {
        let look = Look::of(ui);
        let id = ui.scope_id().with(("pair", at));
        let others = alternates(&pen.doc.font, from);
        let offered = if to.is_none() { others.len().min(3) } else { 0 };
        // The glyph, the arrow, then what it becomes or what it could become, then the button.
        let step = if to.is_none() { APART } else { CELL };
        let width = CELL + offered.max(1) as f32 * step + 28.0 + size::CONTROL;
        let left = place.center().x - width / 2.0;
        let cell = |x: f32| {
            let x = if rtl { 2.0 * place.center().x - x - CELL } else { x };
            Rect::from_min_size(pos2(x, place.top() + (ROW - CELL) / 2.0), vec2(CELL, CELL))
        };
        pen.glyph(ui, cell(left), from, EM, look.ink);
        let arrow = Rect::from_min_size(pos2(left + CELL, place.top()), vec2(28.0, ROW));
        let arrow = if rtl { Rect::from_center_size(pos2(2.0 * place.center().x - arrow.center().x, arrow.center().y), arrow.size()) } else { arrow };
        words_in(ui, arrow, if rtl { "←" } else { "→" }, FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
        let mut did = None;
        let mut x = left + CELL + 28.0;
        let anchor;
        if let Some(to) = to {
            let spot = cell(x);
            let response = ui.interact(spot, id.with("to"), Sense::click());
            pen.glyph(ui, spot, to, EM, look.ink);
            x += CELL;
            let chevron = Rect::from_center_size(cell(x).left_center() + vec2(if rtl { CELL - 8.0 } else { 8.0 }, 0.0), vec2(20.0, 20.0));
            let turn = ui.interact(chevron, id.with("other"), Sense::click());
            turn.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Other Alternates"));
            icons::paint(ui.painter(), chevron.center(), "chevron-down", size::ICON, look.icon);
            response.clone().on_hover_text(to);
            anchor = Some(turn.union(response));
        } else {
            for name in others.iter().take(offered) {
                let spot = cell(x);
                let response = ui.interact(spot, id.with(name), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(spot, size::RADIUS, look.hover);
                }
                pen.glyph(ui, spot, name, EM, look.ink);
                let under = Rect::from_center_size(pos2(spot.center().x, spot.bottom() + NAME / 2.0), vec2(APART, NAME));
                words_in(ui, under, name, FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER);
                if response.clicked() {
                    did = Some(Did::Set(at, name.clone()));
                }
                x += APART;
            }
            let plus = cell(x);
            let response = ui.interact(plus, id.with("plus"), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Add Alternate"));
            if response.hovered() {
                ui.painter().rect_filled(plus.shrink(6.0), size::RADIUS, look.hover);
            }
            icons::paint(ui.painter(), plus.center(), "plus", size::ICON, look.icon);
            anchor = Some(response);
        }
        let anchor = anchor?;
        if anchor.clicked() {
            self.naming = to.is_none().then(|| (at, format!("{from}.alt")));
            self.listed = Some(at);
            self.cursor = Cursor::default();
        }
        if self.listed != Some(at) {
            return did;
        }
        let mut open = true;
        let mut done = false;
        let under_it = anchor.rect.left_bottom() + vec2(0.0, gap::XS);
        let popover = Popover::new("Alternates".to_owned(), Bind::bound(&mut open)).at_point(under_it).id_salt(("alternates", at));
        let _ = popover.show(ui, |ui, _| {
            let naming = self.naming.as_ref().is_some_and(|(row, _)| *row == at);
            if !naming {
                ui.horizontal(|ui| {
                    for name in &others {
                        let (spot, response) = ui.allocate_exact_size(vec2(72.0, CELL + NAME + gap::S), Sense::click());
                        let is = to == Some(name.as_str());
                        if is || response.hovered() {
                            ui.painter().rect_filled(spot, size::RADIUS, if is { look.chosen } else { look.hover });
                        }
                        let top = Rect::from_min_size(spot.min + vec2(0.0, gap::XS), vec2(spot.width(), CELL));
                        pen.glyph(ui, top, name, EM, look.ink);
                        let under = Rect::from_min_size(pos2(spot.left(), top.bottom()), vec2(spot.width(), NAME));
                        let color = if is { look.text } else { look.quiet };
                        words_in(ui, under, name, FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is, name));
                        if response.clicked() {
                            did = Some(Did::Set(at, name.clone()));
                            done = true;
                        }
                    }
                    let (spot, response) = ui.allocate_exact_size(vec2(CELL, CELL + NAME + gap::S), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New Alternate"));
                    icons::paint(ui.painter(), spot.center(), "plus", size::ICON, look.icon);
                    if response.clicked() {
                        self.naming = Some((at, format!("{from}.alt")));
                        self.cursor = Cursor::default();
                    }
                });
            } else if let Some((_, name)) = &mut self.naming {
                let mut add = false;
                ui.horizontal(|ui| {
                    fields::typing(ui, "Name of the alternate", name, "", 64, Some(&self.cursor), 140.0);
                    add = button(ui, "Add Alternate") && fresh(ui);
                    add |= ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                });
                let name = name.trim().to_owned();
                if add && !name.is_empty() {
                    did = Some(Did::Make(at, name));
                    done = true;
                }
            }
        });
        if done || !open {
            self.listed = None;
            self.naming = None;
        }
        did
    }
}
