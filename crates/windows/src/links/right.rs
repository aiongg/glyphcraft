//! The right of the window Links: the chosen file, what can be done with it, and the glyphs that use it, each with its part of the
//! picture.

use std::path::{Component, Path};

use craft::theme::Variant;
use craft::ui::buttons::Button;
use craft::ui::contract::{Props as _, Show as _};
use egui::{
    Align, Align2, Color32, FontId, Key, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use glyphcraft_kit::controls::{Face, button, button_if, fresh, name_in, words_as_in, words_in};
use glyphcraft_kit::engine::links::{Use, image_at};
use glyphcraft_kit::engine::model::{Image, Layer};
use glyphcraft_kit::{Cx, Look, Way, gap, icons, own, size, t, told, told_as, way};
use glyphcraft_widgets::blocks::stop;
use glyphcraft_widgets::picture_file::Pictures;

use super::{Deed, LARGE, Row, SHOW, SMALL, View};
use crate::checks::ring;

const SIDE: f32 = 18.0;
const HEAD: f32 = 68.0;
const FOOT: f32 = 46.0;
/// The distance from one glyph to the next, the least across, and the room its part of the picture has.
const CELL: egui::Vec2 = vec2(68.0, 82.0);
const PART: f32 = 54.0;
const BLANK: f32 = 34.0;

/// `pictures`: the small ones of the list, and the large ones.
pub fn show(ui: &mut Ui, cx: &Cx<'_>, rect: Rect, view: &View, row: &Row, pictures: (&Pictures, &mut Pictures), deeds: &mut Vec<Deed>) {
    let inner = rect.shrink2(vec2(SIDE, 0.0));
    let beside = cx.doc().and_then(|doc| doc.path.as_deref()).and_then(|path| std::path::absolute(path).ok());
    let beside = beside.as_deref().and_then(Path::parent);
    head(ui, inner.with_max_y(rect.top() + HEAD), (view.chosen, beside), row, deeds);

    let low = rect.bottom() - size::row(FOOT);
    let foot = inner.with_min_y(low);
    let mut line = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("foot").layout(way::from_end(Align::Center)));
    if button_if(&mut line, "Copy to Font Folder", view.has_place && row.can_copy()) {
        deeds.push(Deed::Copy(view.chosen));
    }
    let (look, way) = (Look::of(ui), Way::of(foot));
    if !view.words.is_empty() {
        let (words, room) = (told_as(&view.words), way.rect(foot.with_max_x(way.rect(line.min_rect()).left() - gap::s())));
        words_in(ui, room, &words, FontId::proportional(size::WORDS), look.warn, Align2::LEFT_CENTER);
        ui.interact(room, ui.scope_id().with("told"), Sense::hover()).on_hover_text(words.shown());
    }

    let paper = inner.with_min_y(rect.top() + HEAD).with_max_y(low);
    ui.painter().rect_filled(paper, size::RADIUS, look.paper);
    ui.painter().rect_stroke(paper, size::RADIUS, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    cells(ui, cx, paper.shrink(1.0), view, row, pictures, deeds);
}

/// `beside`: the folder the font lies in.
fn head(ui: &mut Ui, rect: Rect, (at, beside): (usize, Option<&Path>), row: &Row, deeds: &mut Vec<Deed>) {
    let (look, way) = (Look::of(ui), Way::of(rect));
    let top = Rect::from_min_size(pos2(rect.left(), rect.top() + gap::m()), vec2(rect.width(), size::control()));
    let mut line = ui.new_child(UiBuilder::new().max_rect(top).id_salt("head").layout(way::from_end(Align::Center)));
    line.spacing_mut().item_spacing.x = gap::s();
    let main = |ui: &mut Ui, words: &'static str| Button::new(t(words).to_owned()).variant(Variant::PRIMARY).show(ui).clicked();
    if row.state == "changed" && main(&mut line, "Update") {
        deeds.push(Deed::Update(at));
    }
    let gone = matches!(row.state, "missing" | "unreadable");
    if if gone { main(&mut line, "Relink…") } else { button(&mut line, "Relink…") } {
        deeds.push(Deed::Relink(at));
    }
    if row.on_disk().is_some() && button(&mut line, SHOW) {
        deeds.push(Deed::Show(at));
    }

    let left = rect.with_max_x(way.rect(line.min_rect()).left() - gap::m());
    let name = left.with_min_y(top.top()).with_max_y(top.top() + 20.0);
    words_as_in(ui, way.rect(name), row.name(), Face::Bold, size::TITLE, look.text, Align2::LEFT_CENTER);
    let mut about = Rect::from_min_size(name.left_bottom(), vec2(left.width(), 18.0));
    let over = ui.interact(way.rect(about), ui.scope_id().with("about"), Sense::hover());
    let ink = if row.is_wrong() { look.warn } else { look.quiet };
    if row.is_wrong() {
        icons::paint(ui.painter(), way.pos(pos2(about.left() + size::ICON / 2.0, about.center().y)), "warning", size::ICON, ink);
        about.min.x += size::ICON + 6.0;
    }
    words_in(ui, way.rect(about), own(about_file(row, beside)), FontId::proportional(size::WORDS), ink, Align2::LEFT_CENTER);
    let why = row.facts.as_ref().and_then(|facts| facts.trouble.as_ref()).filter(|_| row.state != "missing").map(|(_, why)| told(why));
    let path = row.link.file.as_deref().map(|file| file.display().to_string());
    let all = [path, why].into_iter().flatten().collect::<Vec<_>>().join("\n");
    if !all.is_empty() {
        over.on_hover_text(all);
    }
}

/// What is wrong with the file, its folder and its size, as it shows.
fn about_file(row: &Row, beside: Option<&Path>) -> String {
    let folder = folder(row, beside);
    let size = row.facts.as_ref().and_then(|facts| facts.pixels).map(|(wide, high)| format!("{wide} × {high} px"));
    let rest = [Some(folder).filter(|folder| !folder.is_empty()), size].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    let wrong = match row.state {
        "missing" => "Missing",
        "changed" => "Changed",
        "unreadable" => "Not a Picture",
        "tooLarge" => "Too Large",
        _ => return rest,
    };
    if rest.is_empty() { t(wrong).to_owned() } else { format!("{}: {rest}", t(wrong)) }
}

/// The folders from the one the font lies in to the file, and for a file elsewhere the last two of its folders.
fn folder(row: &Row, beside: Option<&Path>) -> String {
    let link = &row.link;
    let Some(file) = &link.file else { return if link.held { t("In the Font").to_owned() } else { String::new() } };
    fn names(path: Option<&Path>) -> Vec<String> {
        let names = path.into_iter().flat_map(Path::components);
        names.filter_map(|one| matches!(one, Component::Normal(_)).then(|| one.as_os_str().to_string_lossy().into_owned())).collect()
    }
    let near = names(beside.and_then(|beside| file.strip_prefix(beside).ok()).and_then(Path::parent));
    if !near.is_empty() {
        return near.join(" › ");
    }
    let parts = names(file.parent());
    parts.get(parts.len().saturating_sub(2)..).unwrap_or_default().join(" › ")
}

fn cells(ui: &mut Ui, cx: &Cx<'_>, rect: Rect, view: &View, row: &Row, (small, large): (&Pictures, &mut Pictures), deeds: &mut Vec<Deed>) {
    let Some(doc) = cx.doc() else { return };
    let look = Look::of(ui);
    let uses = &row.link.uses;
    let (free, way) = (gap::s(), Way::of(rect));
    let columns = (((rect.width() - 2.0 * free) / CELL.x) as usize).max(1);
    let wide = (rect.width() - 2.0 * free) / columns as f32;
    let file = row.file(doc.id, LARGE);
    let mut picture = if row.is_drawn() { large.get(ui, cx, &file) } else { None };
    // Until the picture is there the small one of the list stands in, and without that nothing: a letter would be gone in a moment.
    let waits = row.is_drawn() && !large.is_known(&file);
    if waits {
        picture = small.last(&row.file(doc.id, SMALL));
    }

    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("glyphs", &row.link.id)));
    let keys = stop(&ui, ui.scope_id().with("keys"), rect);
    let now = view.cell.filter(|cell| *cell < uses.len());
    let mut to = None;
    if keys.has && fresh(&ui) && !uses.is_empty() {
        let last = uses.len() - 1;
        let [right, left, down, up] =
            ui.input(|input| [Key::ArrowRight, Key::ArrowLeft, Key::ArrowDown, Key::ArrowUp].map(|key| input.num_presses(way::key(key))));
        if right + left + down + up > 0 {
            to = Some(now.map_or(0, |now| {
                let below = now.saturating_add(down.saturating_mul(columns));
                let next = if below > last { now } else { below };
                let above = next.checked_sub(up.saturating_mul(columns)).unwrap_or(next);
                above.saturating_add(right).min(last).saturating_sub(left)
            }));
        }
        if let Some(now) = now.filter(|_| ui.input(|input| input.key_pressed(Key::Enter))) {
            deeds.push(Deed::Open(now));
        }
    }
    // One that was chosen elsewhere comes into sight, too.
    let sight = ui.scope_id().with("in sight");
    let came = ui.data_mut(|data| std::mem::replace(data.get_temp_mut_or(sight, None), now)) != now;
    let reveal = to.or(now.filter(|_| came));
    let mut took = false;
    ScrollArea::vertical().auto_shrink(false).max_height(rect.height()).show_viewport(&mut ui, |ui, seen| {
        ui.set_height(uses.len().div_ceil(columns) as f32 * CELL.y + 2.0 * free);
        let start = ui.max_rect().min + vec2(free, free);
        let place = |at: usize| {
            let (column, line) = (at.checked_rem(columns).unwrap_or(0), at.checked_div(columns).unwrap_or(0));
            way.rect(Rect::from_min_size(start + vec2(column as f32 * wide, line as f32 * CELL.y), vec2(wide, CELL.y)))
        };
        if let Some(at) = reveal {
            ui.scroll_to_rect(place(at).expand(free), None);
        }
        let line = |height: f32| (height / CELL.y).max(0.0) as usize;
        let from = line(seen.min.y - free).saturating_mul(columns);
        let until = line(seen.max.y).saturating_add(1).saturating_mul(columns);
        for (at, one) in uses.iter().enumerate().take(until).skip(from) {
            let cell = Rect::from_center_size(place(at).center(), vec2(CELL.x - 2.0, CELL.y - 2.0));
            let response = ui.interact(cell, ui.scope_id().with(at), Sense::click());
            let chosen = now == Some(at);
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &one.glyph));
            if chosen {
                ui.painter().rect_filled(cell, size::RADIUS, look.soft);
                ui.painter().rect_stroke(cell, size::RADIUS, Stroke::new(1.0, look.hold), StrokeKind::Inside);
            } else if response.hovered() {
                ui.painter().rect_filled(cell, size::RADIUS, look.hover);
            }
            if keys.ring && chosen || response.has_focus() {
                ring(ui, cell);
            }
            let layer = doc.font.glyph(&one.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == one.layer));
            let room = Rect::from_min_size(cell.min + vec2(4.0, 4.0), vec2(cell.width() - 8.0, PART));
            match &picture {
                Some((texture, size)) => {
                    if let Some(image) = layer.and_then(|layer| image_at(layer, one.spot)) {
                        part(ui, room, image, texture, *size);
                    }
                }
                None if waits => {}
                None => letter(ui, cx, room, one),
            }
            let name = Rect::from_min_max(pos2(cell.left() + 2.0, room.bottom()), cell.max);
            name_in(ui, name, &one.glyph, FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER);
            if response.double_clicked() {
                deeds.push(Deed::Open(at));
            } else if response.clicked() {
                (to, took) = (Some(at), true);
            }
            response.on_hover_ui(|ui| {
                ui.label(about_use(cx, layer, one));
            });
        }
    });
    if took {
        keys.take(&ui, false);
    }
    if let Some(to) = to {
        deeds.push(Deed::Cell(to));
    }
}

/// The part of the picture that the glyph shows, whole and as large as fits `room`.
fn part(ui: &Ui, room: Rect, image: &Image, texture: &TextureHandle, size: [u32; 2]) {
    let [wide, high] = size.map(|side| f64::from(side.max(1)));
    let [x, y, w, h] = image.shown_crop().unwrap_or([0.0, 0.0, wide, high]);
    let (x0, y0, x1, y1) = (x.max(0.0), y.max(0.0), (x + w).min(wide), (y + h).min(high));
    let (w, h) = (x1 - x0, y1 - y0);
    if !(w > 0.0 && h > 0.0) {
        return;
    }
    let scale = (f64::from(room.width()) / w).min(f64::from(room.height()) / h);
    let place = Rect::from_center_size(room.center(), vec2((w * scale) as f32, (h * scale) as f32));
    // The rows of the pixels run down, the picture's own y runs up.
    let at = |x: f64, y: f64| pos2((x / wide) as f32, (1.0 - y / high) as f32);
    ui.painter().image(texture.id(), place, Rect::from_min_max(at(x0, y1), at(x1, y0)), Color32::WHITE);
}

/// The drawing of a glyph whose picture can't be shown.
fn letter(ui: &Ui, cx: &Cx<'_>, room: Rect, one: &Use) {
    let Some(doc) = cx.doc() else { return };
    let look = Look::of(ui);
    if cx.letters.outline(doc, &one.glyph, &one.layer).is_some_and(|path| !path.elements().is_empty()) {
        cx.letters.paint_in(ui.painter(), doc, &one.glyph, &one.layer, room, look.ink);
    } else if let Some(letter) = doc.font.glyph(&one.glyph).and_then(|glyph| glyph.unicodes.iter().find_map(|code| char::from_u32(*code))) {
        // What isn't drawn yet is a pale letter of the window.
        words_in(ui, room, own(letter.to_string()), FontId::proportional(BLANK), look.pale, Align2::CENTER_CENTER);
    }
}

/// The glyph, its master or the name of its layer, and whether the picture is in the background, as it shows.
fn about_use(cx: &Cx<'_>, layer: Option<&Layer>, one: &Use) -> String {
    let master =
        cx.font().and_then(|font| font.masters.iter().find(|master| master.id == one.master).map(|master| font.master_name(master).to_owned()));
    let own = layer.filter(|layer| layer.id != one.master).and_then(|layer| layer.info.name.clone()).filter(|name| !name.trim().is_empty());
    let behind = one.spot.behind().then(|| t("Background").to_owned());
    [Some(one.glyph.clone()), master, own, behind].into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}
