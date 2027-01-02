//! The left of the window Links: a row for each file, and Copy All to Font Folder.

use egui::{Align, Align2, FontId, Key, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, button_if, fresh, words_as_in, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Look, Way, gap, icons, size, way};
use glyphcraft_widgets::blocks::stop;
use glyphcraft_widgets::picture_file::Pictures;

use super::{Deed, Row, SHOW, SMALL, View};
use crate::checks::ring;

pub const WIDTH: f32 = 310.0;
const ROW: f32 = 70.0;
const PICTURE: f32 = 56.0;
const FOOT: f32 = 46.0;

/// `reads`: whether pictures may be read now.
pub fn show(ui: &mut Ui, cx: &Cx<'_>, rect: Rect, view: &View, pictures: &mut Pictures, reads: bool, deeds: &mut Vec<Deed>) {
    let (look, way) = (Look::of(ui), Way::of(rect));
    ui.painter().vline(way.x(rect.right() - 0.5), rect.y_range(), look.rule());
    let low = rect.bottom() - size::row(FOOT);

    let foot = Rect::from_min_max(pos2(rect.left() + gap::m(), low), pos2(rect.right() - gap::m(), rect.bottom()));
    let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("foot").layout(way::from_start(Align::Center)));
    if button_if(&mut foot, "Copy All to Font Folder", view.has_place && view.rows.iter().any(Row::can_copy)) {
        deeds.push(Deed::CopyAll);
    }

    let rows = way.rect(Rect::from_min_max(rect.min, pos2(rect.right() - 1.0, low)));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rows).id_salt("files"));
    let keys = stop(&ui, ui.scope_id().with("keys"), rows);
    let mut to = None;
    if keys.has && fresh(&ui) {
        let (down, up) = ui.input(|input| (input.num_presses(Key::ArrowDown), input.num_presses(Key::ArrowUp)));
        let next = view.chosen.saturating_add(down).min(view.rows.len().saturating_sub(1)).saturating_sub(up);
        to = Some(next).filter(|next| *next != view.chosen);
    }
    let mut took = false;
    ScrollArea::vertical().auto_shrink(false).max_height(rows.height()).show_viewport(&mut ui, |ui, seen| {
        let high = size::row(ROW);
        ui.set_height(view.rows.len() as f32 * high + 2.0 * gap::s());
        let all = ui.max_rect();
        let place = |at: usize| {
            let corner = pos2(all.left() + gap::s(), all.top() + gap::s() + at as f32 * high);
            Rect::from_min_size(corner, vec2(rows.width() - 2.0 * gap::s(), high))
        };
        if let Some(to) = to {
            ui.scroll_to_rect(place(to).expand(gap::s()), None);
        }
        for (at, row) in view.rows.iter().enumerate() {
            let rect = place(at);
            if rect.bottom() < all.top() + seen.min.y || rect.top() > all.top() + seen.max.y {
                continue;
            }
            let response = ui.interact(rect, ui.scope_id().with(&row.link.id), Sense::click());
            let now = view.chosen == at;
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, now, row.name().shown()));
            if now {
                ui.painter().rect_filled(rect, size::RADIUS, look.soft);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, size::RADIUS, look.hover);
            }
            if keys.ring && now || response.has_focus() {
                ring(ui, rect);
            }
            let file = row.file(view.seen.map_or(0, |seen| seen.0), SMALL);
            let drawn = if row.is_drawn() { pictures.get_if(ui, cx, &file, reads) } else { None };
            file_row(ui, rect, row, drawn.map(|drawn| drawn.0).as_ref());
            context_menu(ui, &response, row.name(), |ui| menu(ui, view, at, row, deeds));
            if response.clicked() {
                (to, took) = (Some(at), true);
            }
        }
    });
    if took {
        keys.take(&ui, false);
    }
    if let Some(to) = to {
        deeds.push(Deed::Choose(to));
    }
}

fn file_row(ui: &Ui, rect: Rect, row: &Row, picture: Option<&TextureHandle>) {
    let (look, way) = (Look::of(ui), Way::of(rect));
    let first = Rect::from_min_size(pos2(rect.left() + gap::s(), rect.center().y - PICTURE / 2.0), vec2(PICTURE, PICTURE));
    let frame = way.rect(first);
    ui.painter().rect_filled(frame, 4.0, look.paper);
    match picture {
        Some(picture) => {
            // Cut to fill the square: across in the middle, and from the top.
            let [wide, high] = picture.size().map(|side| side.max(1) as f32);
            let side = wide.min(high);
            let left = (wide - side) / 2.0;
            let uv = Rect::from_min_max(pos2(left / wide, 0.0), pos2((left + side) / wide, side / high));
            let image = egui::epaint::RectShape::filled(frame, 4.0, egui::Color32::WHITE).with_texture(picture.id(), uv);
            ui.painter().add(image);
        }
        None => icons::paint(ui.painter(), frame.center(), "picture", size::ICON, look.icon),
    }
    ui.painter().rect_stroke(frame, 4.0, Stroke::new(1.0, look.edge), StrokeKind::Inside);

    let mut words = rect.with_min_x(first.right() + 10.0).with_max_x(rect.right() - gap::s());
    if row.is_wrong() {
        icons::paint(ui.painter(), way.pos(pos2(words.right() - size::ICON / 2.0, rect.center().y)), "warning", size::ICON, look.warn);
        words.max.x -= size::ICON + gap::s();
    }
    let middle = rect.center().y;
    let words = way.rect(words);
    words_as_in(ui, words.with_max_y(middle), row.name(), Face::Bold, size::WORDS, look.text, Align2::LEFT_BOTTOM);
    words_in(ui, words.with_min_y(middle + 2.0), row.used_by(), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_TOP);
}

fn menu(ui: &mut Ui, view: &View, at: usize, row: &Row, deeds: &mut Vec<Deed>) {
    if menu_row(ui, SHOW, row.on_disk().is_some()) {
        deeds.push(Deed::Show(at));
    }
    if menu_row(ui, "Relink…", true) {
        deeds.push(Deed::Relink(at));
    }
    if row.state == "changed" && menu_row(ui, "Update", true) {
        deeds.push(Deed::Update(at));
    }
    if menu_row(ui, "Copy to Font Folder", view.has_place && row.can_copy()) {
        deeds.push(Deed::Copy(at));
    }
}
