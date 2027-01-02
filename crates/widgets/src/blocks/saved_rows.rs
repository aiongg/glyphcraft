//! Saved states of fonts, one under the other: a box to tick, a letter of the font, its name and a line under it.

use egui::{Align, Align2, FontId, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{check_box, words_in};
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Look, Way, gap, own, size, way};

use super::{drawn_word, drawn_word_width, edge, whole_rows};

const ROW: f32 = 48.0;
const BOX: f32 = 18.0;
const LETTER: f32 = 34.0;

pub struct SavedRow<'a> {
    /// Tells it from the others, whatever their names.
    pub key: &'a str,
    pub name: &'a str,
    /// The line under it, as it shows: a time in the language of the window.
    pub under: &'a str,
    /// Its outline, its width and the units per em of its font. Without one a pale n stands there.
    pub letter: Option<(&'a BezPath, f64, u16)>,
    pub ticked: bool,
}

/// Shows the rows, at most `height` high; more scroll. The place of the row whose box was ticked or cleared.
pub fn saved_rows(ui: &mut Ui, rows: &[SavedRow<'_>], height: f32) -> Option<usize> {
    let mut turned = None;
    let look = Look::of(ui);
    let high = (rows.len() as f32 * size::row(ROW)).min(whole_rows(height, 0.0, size::row(ROW)));
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
    ui.painter().rect_filled(whole, size::RADIUS, look.paper);
    let mut inner = ui.new_child(UiBuilder::new().max_rect(whole).id_salt("saved rows"));
    ScrollArea::vertical().id_salt("saved rows").auto_shrink(false).max_height(high).min_scrolled_height(0.0).show(&mut inner, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (at, row) in rows.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::hover());
            if at > 0 {
                ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, look.line));
            }
            let response = ui.interact(rect, ui.scope_id().with(("saved", row.key)), Sense::CLICK);
            response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, format!("{}, {}", row.name, row.under)));
            let way = Way::of(rect);
            let place = Rect::from_min_size(pos2(rect.left() + gap::m(), rect.center().y - size::control() / 2.0), vec2(BOX, size::control()));
            let mut boxed = ui.new_child(UiBuilder::new().max_rect(way.rect(place)).layout(way::from_start(Align::Center)).id_salt(row.key));
            if check_box(&mut boxed, own(row.name), row.ticked).is_some() || response.clicked() {
                turned = Some(at);
            }
            let letter = Rect::from_min_size(pos2(place.right() + gap::m(), rect.center().y - LETTER / 2.0), vec2(LETTER, LETTER));
            let picture = way.rect(letter);
            match row.letter {
                Some((path, advance, em)) => {
                    let letters = [(path, advance)];
                    let wide = drawn_word_width(LETTER, em, &letters).min(LETTER);
                    let middle = Rect::from_center_size(picture.center(), vec2(wide.max(1.0), LETTER));
                    drawn_word(ui.painter(), middle, em, &letters, look.ink);
                }
                None => {
                    ui.painter().text(picture.center(), Align2::CENTER_CENTER, "n", FontId::proportional(size::LETTER_LARGE), look.pale);
                }
            }
            let words = Rect::from_min_max(pos2(letter.right() + gap::m(), rect.top()), pos2(rect.right() - gap::m(), rect.bottom()));
            let words = way.rect(words);
            let upper = words.with_max_y(rect.center().y).with_min_y(rect.top() + gap::xs());
            let lower = words.with_min_y(rect.center().y).with_max_y(rect.bottom() - gap::xs());
            words_in(ui, upper, own(row.name), FontId::proportional(size::WORDS), look.text, Align2::LEFT_BOTTOM);
            words_in(ui, lower, own(row.under), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_TOP);
        }
    });
    edge(ui, whole, false);
    turned
}
