//! A list at the start of a page: a row for each thing, with a small letter in it, rows that are dragged to another place, and
//! **+** and **−** at the foot, which belong to the page.

use egui::{Align2, FontId, Modifiers, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words_in};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::tongue::own;
use glyphcraft_kit::way::Way;
use glyphcraft_kit::{Look, gap, size};

const ROW: f32 = 30.0;
/// The room of the small letter in a row.
const THUMB: f32 = 26.0;

/// What a person did to the list.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    /// These rows are chosen now, in the order of the list.
    Chose(Vec<usize>),
    /// The row goes to stand before the row that has the second place now.
    Moved(usize, usize),
}

/// One row.
pub struct Item<'a> {
    /// Out of the font or the file: it shows as it is.
    pub name: &'a str,
    /// Switched off: shown in gray.
    pub off: bool,
}

/// Draws the small letter of a row.
pub type Thumb<'a> = &'a dyn Fn(&Ui, usize, Rect);

/// Shows the list in the room there is, with the buttons of `foot` under it. Without `thumb` there is no room for a small letter.
pub fn show(ui: &mut Ui, id: &str, items: &[Item<'_>], chosen: &[usize], thumb: Option<Thumb<'_>>, foot: impl FnOnce(&mut Ui)) -> Option<Did> {
    let mut did = None;
    let height = (ui.available_height() - size::control() - gap::s()).max(size::row(ROW));
    ScrollArea::vertical().id_salt(id).auto_shrink(false).max_height(height).min_scrolled_height(height).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let look = Look::of(ui);
        let mut rows: Vec<Rect> = Vec::with_capacity(items.len());
        let mut dragged = None;
        let mut dropped = false;
        for (at, item) in items.iter().enumerate() {
            let (rect, response) = list_row(ui, (id, at), chosen.contains(&at), size::row(ROW));
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen.contains(&at), item.name));
            rows.push(response.rect);
            let ink = if item.off { look.quiet } else { look.text };
            let way = Way::of(rect);
            let mut left = rect.left();
            if let Some(thumb) = thumb {
                thumb(ui, at, way.rect(Rect::from_min_size(pos2(left, rect.top()), vec2(THUMB, rect.height()))));
                left += THUMB + gap::s();
            }
            let words = Rect::from_min_max(pos2(left, rect.top()), rect.max);
            words_in(ui, way.rect(words), own(item.name), FontId::proportional(size::WORDS), ink, Align2::LEFT_CENTER);
            if response.clicked() {
                did = Some(Did::Chose(choose(chosen, at, ui.input(|input| input.modifiers))));
            }
            if response.dragged() {
                dragged = Some(at);
            }
            if response.drag_stopped() {
                (dragged, dropped) = (Some(at), true);
            }
        }
        if let (Some(from), Some(pointer)) = (dragged.filter(|_| !row_drag_given_up(ui)), ui.input(|input| input.pointer.latest_pos())) {
            let to = rows.iter().filter(|row| row.center().y < pointer.y).count();
            // Before itself and before its neighbor is where it already stands.
            if to != from && to != from.saturating_add(1) {
                if dropped {
                    did = Some(Did::Moved(from, to));
                } else if let Some(all) = rows.first() {
                    let y = rows.get(to).map_or_else(|| rows.last().map_or(0.0, |row| row.bottom()), |row| row.top());
                    ui.painter().hline(all.x_range(), y, egui::Stroke::new(2.0, look.hold));
                }
            }
        }
        // The empty room under the rows takes a click, so that it doesn't fall through.
        let _ = ui.allocate_response(ui.available_size().max(vec2(0.0, 0.0)), Sense::click());
    });
    ui.add_space(gap::xs());
    ui.horizontal(foot);
    // ⌘ on a row that is counted twice would choose it and leave it again.
    did.filter(|_| fresh(ui))
}

/// What is chosen after a click on `at`: with ⌘ one more or one less, with ⇧ all up to it, else it alone.
pub(crate) fn choose(chosen: &[usize], at: usize, keys: Modifiers) -> Vec<usize> {
    if keys.command {
        let mut now: Vec<usize> = chosen.iter().copied().filter(|other| *other != at).collect();
        if now.len() == chosen.len() {
            now.push(at);
        }
        now.sort_unstable();
        // One stays chosen: the page has nothing to show without.
        return if now.is_empty() { vec![at] } else { now };
    }
    match chosen.first().filter(|_| keys.shift) {
        Some(&first) => (first.min(at)..=first.max(at)).collect(),
        None => vec![at],
    }
}

/// The new order of `count` rows after the row `from` was dropped before the row `to`: which old row stands at each place.
pub fn order(count: usize, from: usize, to: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).filter(|at| *at != from).collect();
    let place = if to > from { to.saturating_sub(1) } else { to };
    order.insert(place.min(order.len()), from);
    order
}
