//! Styles in two columns, each written in itself with a box to tick. One that is there already is gray and can't be ticked.

use egui::{Align, Align2, FontId, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{check_box, fresh, words_in};
use glyphcraft_kit::{Look, Way, fill, gap, own, size, way};

use super::Sample;
use super::style_rows::set;

const ROW: f32 = 28.0;
const NAME: f32 = 17.0;

pub struct StyleBox<'a> {
    pub name: &'a str,
    /// The name set in the style; without it the name is in the letters of the window.
    pub word: Option<&'a Sample>,
    /// Whether it is ticked; `None` for a style that is there already.
    pub on: Option<bool>,
}

/// Row by row, at most `height` high. Gives the place of the one whose box or name was clicked.
pub fn style_boxes(ui: &mut Ui, boxes: &[StyleBox<'_>], height: f32) -> Option<usize> {
    let look = Look::of(ui);
    let mut clicked = None;
    let rows = boxes.len().div_ceil(2);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt("styles").auto_shrink([false, true]).max_height(height).show_rows(ui, size::row(ROW), rows, |ui, seen| {
        for row in seen {
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::hover());
            let wide = (line.width() - gap::l()) / 2.0;
            for (column, (at, one)) in boxes.iter().enumerate().skip(row.saturating_mul(2)).take(2).enumerate() {
                let rect = Rect::from_min_size(pos2(line.left() + column as f32 * (wide + gap::l()), line.top()), vec2(wide, size::row(ROW)));
                let place = Rect::from_min_size(rect.min, vec2(size::ICON + gap::xs(), size::row(ROW)));
                let way = Way::of(line);
                let of_box = UiBuilder::new().max_rect(way.rect(place)).id_salt(("box", at));
                let mut cell = ui.new_child(of_box.layout(way::from_start(Align::Center)));
                cell.add_enabled_ui(one.on.is_some(), |ui| {
                    if check_box(ui, own(one.name), one.on == Some(true)).is_some() && fresh(ui) {
                        clicked = Some(at);
                    }
                });
                let name = way.rect(rect.with_min_x(place.right() + gap::xs()));
                let ink = if one.on.is_some() { look.ink } else { look.pale };
                match one.word.filter(|word| word.width > 0.0 && word.em > 0.0) {
                    Some(word) => set(ui, name, word, NAME, ink),
                    None => words_in(ui, name, own(one.name), FontId::proportional(size::TITLE), ink, Align2::LEFT_CENTER),
                }
                let sense = if one.on.is_some() { Sense::CLICK } else { Sense::HOVER };
                let response = ui.interact(name, ui.scope_id().with(("style", at)), sense);
                let said = if one.on.is_some() { own(one.name) } else { fill!("{name}, there already", name = one.name) };
                response.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.shown()));
                if response.clicked() && fresh(ui) {
                    clicked = Some(at);
                }
            }
        }
    });
    clicked
}
