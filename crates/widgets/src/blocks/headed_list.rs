//! A list in groups under headings: a picture and a name in each row, the chosen ones on gray. A row is dragged to another
//! place of its group. One stop for Tab, which the arrows go through.

use egui::{Align2, FontId, Key, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, idle_keys, words_in};
use glyphcraft_kit::menu::context_menu;
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Look, Way, gap, own, size};

use super::stop;
use crate::side_list::{Did, choose};

const ROW: f32 = 32.0;
const HEADING: f32 = 26.0;
const THUMB: f32 = 30.0;

pub struct HeadedRow<'a> {
    /// A name out of the font.
    pub name: &'a str,
    /// Switched off: shown in gray.
    pub off: bool,
}

pub struct HeadedGroup<'a> {
    pub heading: &'static str,
    pub rows: Vec<HeadedRow<'a>>,
}

/// The rows are counted through all groups, from 0.
pub struct HeadedList<'a> {
    pub groups: &'a [HeadedGroup<'a>],
    pub chosen: &'a [usize],
    /// Draws the picture of a row; `true` for a row that is off.
    pub picture: &'a dyn Fn(&Ui, usize, Rect, bool),
    /// The rows of the menu at a right click on a row.
    pub menu: &'a dyn Fn(&mut Ui, usize),
}

impl HeadedList<'_> {
    /// Shows the list `height` high.
    pub fn show(self, ui: &mut Ui, height: f32) -> Option<Did> {
        let mut did = None;
        let width = ui.available_width();
        let whole = Rect::from_min_size(ui.cursor().min, vec2(width, height));
        let keys = stop(ui, ui.scope_id().with("headed list"), whole);
        // The arrows are the list's; Copy and Paste stay with the rows of the page it chooses from.
        if keys.has {
            idle_keys(ui, keys.id);
        }
        let count: usize = self.groups.iter().map(|group| group.rows.len()).sum();
        let mut reveal = None;
        if keys.has && fresh(ui) {
            let (down, up) = ui.input(|input| (input.key_pressed(Key::ArrowDown), input.key_pressed(Key::ArrowUp)));
            let now = self.chosen.first().copied().unwrap_or(0);
            let to = if down { now.saturating_add(1) } else { now.saturating_sub(1) };
            if (down || up) && to < count && to != now {
                did = Some(Did::Chose(vec![to]));
                reveal = Some(to);
            }
        }
        ScrollArea::vertical().id_salt("headed list").auto_shrink(false).max_height(height).min_scrolled_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let look = Look::of(ui);
            let mut at = 0usize;
            for (number, group) in self.groups.iter().enumerate() {
                if number > 0 {
                    ui.add_space(gap::m());
                }
                let (heading, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(HEADING)), Sense::hover());
                words_in(
                    ui,
                    Way::of(heading).rect(heading.with_min_x(heading.left() + gap::s())),
                    group.heading,
                    FontId::proportional(size::WORDS),
                    look.quiet,
                    Align2::LEFT_CENTER,
                );
                let first = at;
                let mut rows: Vec<Rect> = Vec::with_capacity(group.rows.len());
                let (mut dragged, mut dropped) = (None, false);
                for row in &group.rows {
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::click_and_drag());
                    let chosen = self.chosen.contains(&at);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, row.name));
                    rows.push(rect);
                    if chosen {
                        ui.painter().rect_filled(rect, size::RADIUS, look.edge);
                        if keys.ring {
                            ui.painter().rect_stroke(rect, size::RADIUS, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
                        }
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                    }
                    if reveal == Some(at) {
                        ui.scroll_to_rect(rect, None);
                    }
                    let ink = if row.off { look.quiet } else { look.text };
                    let picture = Rect::from_min_size(pos2(rect.left() + gap::s(), rect.top()), vec2(THUMB, size::row(ROW)));
                    let way = Way::of(rect);
                    (self.picture)(ui, at, way.rect(picture), row.off);
                    let words = Rect::from_min_max(pos2(picture.right() + gap::s(), rect.top()), rect.max);
                    words_in(ui, way.rect(words), own(row.name), FontId::proportional(size::WORDS), ink, Align2::LEFT_CENTER);
                    if response.clicked() {
                        keys.take(ui, false);
                        did = Some(Did::Chose(choose(self.chosen, at, ui.input(|input| input.modifiers))));
                    }
                    // A right click on a row that isn't chosen chooses it alone, and the menu is about what is chosen.
                    if response.secondary_clicked() && !chosen {
                        keys.take(ui, false);
                        did = Some(Did::Chose(vec![at]));
                    }
                    context_menu(ui, &response, own(row.name), |ui| (self.menu)(ui, at));
                    if response.dragged() {
                        dragged = Some(at.saturating_sub(first));
                    }
                    if response.drag_stopped() {
                        (dragged, dropped) = (Some(at.saturating_sub(first)), true);
                    }
                    at = at.saturating_add(1);
                }
                if let (Some(from), Some(pointer)) = (dragged.filter(|_| !row_drag_given_up(ui)), ui.input(|input| input.pointer.latest_pos())) {
                    let to = rows.iter().filter(|row| row.center().y < pointer.y).count();
                    if to != from && to != from.saturating_add(1) {
                        if dropped {
                            did = Some(Did::Moved(first.saturating_add(from), first.saturating_add(to)));
                        } else if let Some(all) = rows.first() {
                            let y = rows.get(to).map_or_else(|| rows.last().map_or(0.0, |row| row.bottom()), |row| row.top());
                            ui.painter().hline(all.x_range(), y, egui::Stroke::new(2.0, look.hold));
                        }
                    }
                }
            }
        });
        // ⌘ on a row that is counted twice would choose it and leave it again.
        did.filter(|_| fresh(ui))
    }
}
