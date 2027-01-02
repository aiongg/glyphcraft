//! 12.2.12 The page Themes: a small picture of the window in each theme, one column of choices for light and one for dark.

use egui::{Align, CornerRadius, FontId, Rect, Response, Role, ScrollArea, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{button, check};
use glyphcraft_kit::look::{DARK, LIGHT};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::themes::{ThemeAsk, Themes, Tile, ask};
use glyphcraft_kit::{Label, Look, fill, gap, ours, own, size, t, way};

use super::line;

const PICTURE: egui::Vec2 = egui::vec2(90.0, 54.0);
/// A picture with its name, which may take two lines.
const CELL: egui::Vec2 = egui::vec2(104.0, 96.0);

pub fn show(ui: &mut Ui) {
    let themes = Themes::of(ui.ctx());
    // The button and the box stay in view under the themes.
    let room = (ui.available_height() - size::control() - 2.0 * gap::m()).max(0.0);
    ScrollArea::vertical().id_salt("themes").max_height(room).auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(gap::s(), gap::s());
        for dark in [false, true] {
            let (heading, chosen) = if dark { ("Dark", &themes.dark) } else { ("Light", &themes.light) };
            ui.label(egui::RichText::new(t(heading)).strong().color(Look::of(ui).text));
            ui.horizontal_wrapped(|ui| {
                for theme in themes.tiles.iter() {
                    let Some(look) = (if dark { theme.dark } else { theme.light }) else { continue };
                    let response = tile(ui, theme, look, dark, *chosen == theme.id);
                    if response.clicked() {
                        ask(ui.ctx(), ThemeAsk::Pick { id: theme.id.clone(), dark });
                    }
                    if theme.added {
                        context_menu(ui, &response, name_of(theme), |ui| {
                            if menu_row(ui, "Remove Theme", true) {
                                ask(ui.ctx(), ThemeAsk::Remove(theme.id.clone()));
                            }
                        });
                    }
                }
            });
            if !dark {
                line(ui);
            }
        }
    });
    line(ui);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::from_start(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::xl();
        if button(ui, "Add Theme…") {
            ask(ui.ctx(), ThemeAsk::Add);
        }
        if let Some(on) = check(ui, "All Craft Apps", themes.all_apps) {
            ask(ui.ctx(), ThemeAsk::AllApps(on));
        }
    });
}

/// A theme from a file keeps the name it has there.
fn name_of(theme: &Tile) -> Label<'_> {
    if theme.added { own(&theme.name) } else { ours(&theme.name) }
}

/// A small window in the colors of `look`: title bar, tools, the letter on the canvas, a panel with its words and button.
fn tile(ui: &mut Ui, theme: &Tile, look: Look, dark: bool, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(CELL, Sense::click());
    let name = name_of(theme);
    let whole = if dark { fill!("Dark Theme {name}", name) } else { fill!("Light Theme {name}", name) };
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, whole.shown()));
    let own = Look::of(ui);
    if on {
        ui.painter().rect_filled(rect, 8.0, own.chosen);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 8.0, own.hover);
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    // The canvas follows light or dark, not the theme.
    let canvas = if dark { DARK } else { LIGHT };
    let picture = Rect::from_min_size(pos2(rect.center().x - PICTURE.x / 2.0, rect.top() + 6.0), PICTURE);
    let painter = ui.painter();
    painter.rect_filled(picture, 5.0, look.pane);
    let top = CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 };
    painter.rect_filled(Rect::from_min_size(picture.min, vec2(picture.width(), 8.0)), top, look.shade);
    let paper = Rect::from_min_max(picture.min + vec2(11.0, 8.0), picture.max - vec2(28.0, 0.0));
    painter.rect_filled(paper, 0.0, canvas.paper);
    painter.text(paper.center(), egui::Align2::CENTER_CENTER, "n", FontId::proportional(28.0), canvas.ink);
    painter.rect_filled(Rect::from_min_size(picture.min + vec2(3.0, 12.0), vec2(5.0, 5.0)), 1.0, look.hold);
    let left = paper.right() + 6.0;
    for (at, wide) in [16.0, 16.0, 11.0].into_iter().enumerate() {
        let line = Rect::from_min_size(pos2(left, picture.top() + 15.0 + 7.0 * at as f32), vec2(wide, 2.0));
        painter.rect_filled(line, 0.0, look.text);
    }
    painter.rect_filled(Rect::from_min_size(pos2(left, picture.bottom() - 11.0), vec2(16.0, 7.0)), 2.0, look.fill);
    painter.rect_stroke(picture, 5.0, own.rule(), StrokeKind::Outside);
    let mut job = egui::text::LayoutJob::simple(name.shown().to_owned(), FontId::proportional(size::SMALL), own.text, CELL.x - 4.0);
    job.halign = Align::Center;
    job.wrap.max_rows = 2;
    let words = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(pos2(rect.center().x, picture.bottom() + 4.0), words, own.text);
    response
}
