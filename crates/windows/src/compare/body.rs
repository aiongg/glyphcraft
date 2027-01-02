//! Under the menus: the glyphs of two fonts as tiles, a row for each value, or a column for each font of a family. Only
//! what is seen is drawn.

use std::collections::BTreeSet;

use egui::{Align, Align2, FontId, Rect, Response, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{icon_toggle, search, words_in};
use glyphcraft_kit::menu::{context_menu, menu_button, menu_check, menu_row};
use glyphcraft_kit::{Label, Look, Way, count, gap, icons, own, size, t, way};
use glyphcraft_widgets::blocks::groups_toggle;

use super::data::{ANCHORS, From, GLYPHS, GROUPS, GlyphRow, KERNING, KINDS, Made, Row, SIDES, WIDTH, Words, bearings, most, number, shown};
use super::draw::{self, ARROW, BLUE, ORANGE};
use super::head::{SIDE, label_width, ring};
use super::{Chosen, Compare, Deed};

const TOOLS: f32 = 36.0;
const TILE: [f32; 2] = [112.0, 170.0];
const GAP: f32 = 9.0;
/// The heights of a row of a value, of a kerning pair and of a glyph of a family.
const VALUE: f32 = 32.0;
const PAIR: f32 = 54.0;
const FAMILY: f32 = 46.0;
/// The room of the arrows between two columns.
const MIDDLE: f32 = 62.0;
const SHOW: [&str; 3] = ["Differences", "All", "Missing"];

pub fn show(ui: &mut Ui, rect: Rect, compare: &mut Compare, made: &Made, deeds: &mut Vec<Deed>) {
    let equal = made.columns.len() == 2 && made.rows.iter().all(Vec::is_empty) && made.glyphs.iter().all(|glyph| !glyph.listed([true; 6]));
    if equal {
        return nothing(ui, rect);
    }
    if compare.section != GLYPHS {
        return values(ui, rect, compare, made, deeds);
    }
    let tools = Rect::from_min_size(rect.min + vec2(SIDE, 0.0), vec2((rect.width() - 2.0 * SIDE).max(0.0), size::row(28.0)));
    switches(ui, tools, compare, made, deeds);
    let rest = rect.with_min_y(rect.top() + size::row(TOOLS));
    let find = compare.find.to_lowercase();
    let family = made.columns.len() > 2;
    let rows: Vec<&GlyphRow> = made
        .glyphs
        .iter()
        .filter(|glyph| match (family, compare.show) {
            (false, _) => glyph.listed(compare.on),
            (true, 0) => glyph.missing() || glyph.differs(compare.value),
            (true, 1) => true,
            (true, _) => glyph.missing(),
        })
        .filter(|glyph| find.is_empty() || glyph.name.to_lowercase().contains(&find))
        .collect();
    if rows.is_empty() {
        if find.is_empty() && !(family && compare.show == 1) {
            nothing(ui, rest);
        }
        return;
    }
    if family {
        columns(ui, rest, compare, made, &rows, deeds);
    } else {
        tiles(ui, rest, compare, made, &rows, deeds);
    }
}

/// Two fonts alike, or nothing of a kind that differs.
fn nothing(ui: &Ui, rect: Rect) {
    let look = Look::of(ui);
    let middle = rect.center();
    icons::paint(ui.painter(), middle - vec2(0.0, 18.0), "check", 28.0, look.good);
    let room = Rect::from_center_size(middle + vec2(0.0, 12.0), vec2(rect.width(), 20.0));
    words_in(ui, room, "No Differences", FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
}

/// The six switches, or for a family the choice of one of them and of what is shown, and Find.
fn switches(ui: &mut Ui, rect: Rect, compare: &mut Compare, made: &Made, deeds: &mut Vec<Deed>) {
    let family = made.columns.len() > 2;
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("switches").layout(way::from_start(Align::Center)));
    row.spacing_mut().item_spacing.x = gap::xs();
    for (at, (name, icon)) in KINDS.into_iter().enumerate() {
        let on = if family { compare.value == at } else { compare.on.get(at) == Some(&true) };
        let toggle = if at == GROUPS { groups_toggle(&mut row, name, on) } else { icon_toggle(&mut row, icon, name, on) };
        if toggle {
            deeds.push(if family { Deed::Value(at) } else { Deed::Turn(at) });
        }
    }
    row.with_layout(way::from_end(Align::Center), |ui| {
        let wide = ui.available_width().min(180.0);
        search(ui, "Find", &mut compare.find, false, wide);
        if family {
            menu_button(ui, "filter", "Show", true, |ui| {
                for (at, name) in SHOW.into_iter().enumerate() {
                    if menu_check(ui, name, Some(compare.show == at)) {
                        deeds.push(Deed::Show(at));
                    }
                }
            });
        }
    });
}

/// Which columns can take from which: the other one, when its font is open.
fn takes(made: &Made, from: usize) -> bool {
    made.columns.get(1 - from.min(1)).is_some_and(|column| matches!(column.from, From::Open(_)))
}

/// The arrow that takes the values of the column `from` over to the other, at `rect`.
fn arrow(ui: &mut Ui, id: &str, rect: Rect, from: usize, tip: &Label<'_>, rows: impl FnOnce() -> BTreeSet<String>, deeds: &mut Vec<Deed>) {
    // The first column stands at the left, and at the right in a window read from there.
    let to_right = (from == 0) != way::from_right();
    let id = ui.scope_id().with(("arrow", id, from));
    if draw::arrow(ui, id, rect, to_right, tip).clicked() {
        deeds.push(Deed::Take { from, to: 1 - from.min(1), rows: rows() });
    }
}

/// The right-click menu of a row: what its arrows do, for all the chosen rows when it is one of them.
fn use_menu(
    ui: &mut Ui,
    response: &Response,
    name: Label<'_>,
    made: &Made,
    tips: &[Label<'static>; 2],
    has: impl Fn(usize) -> bool,
    rows: impl Fn() -> BTreeSet<String>,
    deeds: &mut Vec<Deed>,
) {
    let sides: Vec<usize> = (0..2).filter(|from| takes(made, *from) && has(*from)).collect();
    if sides.is_empty() {
        return;
    }
    context_menu(ui, response, name, |ui| {
        for from in sides.iter().copied() {
            let Some(take) = tips.get(from) else { continue };
            let rows = rows();
            let words = if rows.len() > 1 { count!(rows.len(), "{take} for {n} Row", "{take} for {n} Rows", take) } else { take.clone() };
            if menu_row(ui, words, true) {
                deeds.push(Deed::Take { from, to: 1 - from, rows });
            }
        }
    });
}

/// Whether the pointer is over the row, or the row or one of its arrows has the keys.
fn in_hand(ui: &Ui, rect: Rect, response: &Response, id: &str) -> bool {
    let arrow = |from: usize| ui.memory(|memory| memory.has_focus(ui.scope_id().with(("arrow", id, from))));
    ui.rect_contains_pointer(rect) || response.has_focus() || arrow(0) || arrow(1)
}

/// A click selects; `order` is made only then.
fn select<'a>(ui: &Ui, response: &Response, chosen: &mut Chosen, id: &str, order: impl FnOnce() -> Vec<&'a str>) {
    if response.clicked() {
        chosen.click(id, &order(), ui.input(|input| input.modifiers));
    }
}

fn tiles(ui: &mut Ui, rect: Rect, compare: &mut Compare, made: &Made, rows: &[&GlyphRow], deeds: &mut Vec<Deed>) {
    let inner = Way::of(rect).rect(rect.with_min_x(rect.left() + SIDE).with_max_x(rect.right() - 4.0));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("tiles"));
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let wide = (inner.width() - SIDE + 4.0).max(TILE[0]);
    let across = (((wide + GAP) / (TILE[0] + GAP)).floor() as usize).max(1);
    let each = (wide - GAP * (across - 1) as f32) / across as f32;
    let lines = rows.len().div_ceil(across);
    ScrollArea::vertical().auto_shrink(false).show_rows(&mut ui, TILE[1] + GAP, lines, |ui, seen| {
        for line in seen {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), TILE[1] + GAP), Sense::hover());
            let way = Way::of(place);
            for (column, glyph) in rows.iter().skip(line * across).take(across).enumerate() {
                let corner = place.min + vec2(column as f32 * (each + GAP), 2.0);
                tile(ui, way.rect(Rect::from_min_size(corner, vec2(each, TILE[1]))), compare, made, glyph, rows, deeds);
            }
        }
    });
}

fn tile(ui: &mut Ui, rect: Rect, compare: &mut Compare, made: &Made, glyph: &GlyphRow, rows: &[&GlyphRow], deeds: &mut Vec<Deed>) {
    let look = Look::of(ui);
    let name = glyph.name.as_str();
    let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
    let chosen = compare.chosen.all.contains(name);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, name));
    let ground = if chosen { look.chosen } else { look.paper };
    ui.painter().rect_filled(rect, 7.0, ground);
    let anchors = compare.on.get(ANCHORS) == Some(&true);
    draw::overlay(ui.painter(), &look, made, glyph, rect, anchors);
    let line = |from_bottom: f32| {
        Rect::from_min_max(pos2(rect.left() + 4.0, rect.bottom() - from_bottom - 15.0), pos2(rect.right() - 4.0, rect.bottom() - from_bottom))
    };
    words_in(ui, line(33.0), own(name), FontId::proportional(size::SMALL), look.text, Align2::CENTER_CENTER);
    // Where the widths or sides differ: left side, width and right side of each font, in its colour.
    if glyph.differs(WIDTH) || glyph.differs(SIDES) {
        for (at, (color, from_bottom)) in [(BLUE, 18.0), (ORANGE, 3.0)].into_iter().enumerate() {
            let Some((of, (found, layer))) = made.columns.get(at).and_then(|of| Some((of, of.layer(name)?))) else { continue };
            let width = number(layer.width);
            let said = bearings(of, found, layer).map_or_else(|| width.clone(), |(l, r)| format!("{} · {width} · {}", number(l), number(r)));
            words_in(ui, line(from_bottom), own(said), FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
        }
    }
    let in_hand = in_hand(ui, rect, &response, name);
    if in_hand {
        ui.painter().rect_stroke(rect, 7.0, egui::Stroke::new(2.0, look.edge), egui::StrokeKind::Inside);
    }
    if response.has_focus() {
        ring(ui, rect);
    }
    select(ui, &response, &mut compare.chosen, name, || rows.iter().map(|row| row.name.as_str()).collect());
    if response.double_clicked() {
        deeds.push(Deed::Open(0, glyph.name.clone()));
    }
    let chosen = &compare.chosen;
    use_menu(ui, &response, own(name), made, &compare.tips, |from| glyph.has.get(from) == Some(&true), || chosen.with(name), deeds);
    // What has no switch is told under the pointer.
    if !glyph.other.is_empty() {
        let words: Vec<&str> = glyph.other.iter().map(|other| t(other_name(other))).collect();
        response.on_hover_text(words.join(", "));
    }
    if !in_hand {
        return;
    }
    // The arrow that points away from a side takes that side's glyph over.
    let way = Way::of(rect);
    for from in [1, 0] {
        if takes(made, from)
            && glyph.has.get(from) == Some(&true)
            && let Some(tip) = compare.tips.get(from)
        {
            let x = if from == 1 { rect.left() + 6.0 } else { rect.right() - 6.0 - ARROW };
            let place = Rect::from_min_size(pos2(x, rect.top() + 6.0), vec2(ARROW, ARROW));
            let chosen = &compare.chosen;
            arrow(ui, name, way.rect(place), from, tip, || chosen.with(name), deeds);
        }
    }
}

/// What has no switch, in English.
pub fn other_name(other: &str) -> &'static str {
    match other {
        "unicodes" => "Code points",
        "category" => "Category",
        "export" => "Export",
        "metricsKeys" => "Metrics keys",
        "guides" => "Guides",
        _ => "Special layers",
    }
}

/// The ground of a row: of a selected one, and of the one in hand.
fn row_ground(ui: &Ui, rect: Rect, chosen: bool, in_hand: bool) {
    let look = Look::of(ui);
    if chosen || in_hand {
        let color = if chosen { look.chosen } else { look.ink.gamma_multiply(0.07) };
        ui.painter().rect_filled(rect.shrink2(vec2(SIDE / 2.0, 0.0)), size::RADIUS, color);
    } else {
        let line = rect.shrink2(vec2(SIDE, 0.0));
        ui.painter().hline(line.x_range(), rect.bottom() - 0.5, look.rule());
    }
}

/// A list of rows of one height, of which the seen ones are drawn.
fn rows_of(ui: &mut Ui, rect: Rect, salt: &str, height: f32, count: usize, mut row: impl FnMut(&mut Ui, Rect, usize)) {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(salt));
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    ScrollArea::vertical().auto_shrink(false).show_rows(&mut ui, height, count, |ui, seen| {
        for at in seen {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            row(ui, place, at);
        }
    });
}

/// Font Info, Masters, Kerning and Features.
fn values(ui: &mut Ui, rect: Rect, compare: &mut Compare, made: &Made, deeds: &mut Vec<Deed>) {
    let Some(rows) = made.rows.get(compare.section).filter(|rows| !rows.is_empty()) else { return nothing(ui, rect) };
    let family = made.columns.len() > 2;
    let kerning = compare.section == KERNING;
    let height = if kerning { PAIR } else { VALUE };
    rows_of(ui, rect, "values", height, rows.len(), |ui, place, at| {
        let Some(row) = rows.get(at) else { return };
        let look = Look::of(ui);
        let (id, called, way) = (row.id.as_str(), row.label.label(), Way::of(place));
        let response = ui.interact(place, ui.scope_id().with(id), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, called.shown()));
        let in_hand = !family && in_hand(ui, place, &response, id);
        row_ground(ui, place, !family && compare.chosen.all.contains(id), in_hand);
        if response.has_focus() {
            ring(ui, place);
        }
        let inner = place.shrink2(vec2(SIDE, 0.0));
        let label = if family { label_width(inner.width()).max(inner.width() * 0.2).min(128.0) } else { (inner.width() * 0.24).min(128.0) };
        let name = Rect::from_min_size(inner.min, vec2((label - gap::s()).max(0.0), inner.height()));
        draw::line(ui, way.rect(name), &called, look.text);
        let count = made.columns.len().max(1);
        let middle = if family { 0.0 } else { MIDDLE };
        let wide = (inner.width() - label - middle).max(0.0) / count as f32;
        let common = if family { most(&row.same, |_| true) } else { None };
        for column in 0..count {
            let past = if column > 0 { middle } else { 0.0 };
            let left = inner.left() + label + column as f32 * wide + past;
            let cell = Rect::from_min_size(pos2(left, inner.top()), vec2((wide - gap::s()).max(0.0), inner.height()));
            let color = if common.is_some() && row.same.get(column).copied() != common { look.bad } else { look.text };
            value(ui, way.rect(cell), made, row, column, color);
        }
        if !family {
            let order = || rows.iter().map(|row| row.id.as_str()).collect();
            select(ui, &response, &mut compare.chosen, id, order);
        }
        if !family {
            let chosen = &compare.chosen;
            use_menu(ui, &response, called, made, &compare.tips, |from| row.gives(from), || chosen.with(id), deeds);
        }
        if let Some(full) = row.cells.iter().flatten().map(Words::label).find(|cell| cell.len() > 40) {
            response.on_hover_text(full.shown());
        }
        if !in_hand {
            return;
        }
        let center = inner.left() + label + wide + MIDDLE / 2.0;
        for from in [1, 0] {
            if takes(made, from)
                && row.gives(from)
                && let Some(tip) = compare.tips.get(from)
            {
                let x = if from == 1 { center - ARROW - 3.0 } else { center + 3.0 };
                let button = Rect::from_min_size(pos2(x, place.center().y - ARROW / 2.0), vec2(ARROW, ARROW));
                let chosen = &compare.chosen;
                arrow(ui, id, way.rect(button), from, tip, || chosen.with(id), deeds);
            }
        }
    });
}

/// What a row has in one column. `cell` is where that stands on the screen.
fn value(ui: &Ui, cell: Rect, made: &Made, row: &Row, column: usize, color: egui::Color32) {
    let look = Look::of(ui);
    let Some(Some(words)) = row.cells.get(column) else {
        return draw::line(ui, cell, own("–"), look.pale);
    };
    let (words, way) = (words.label(), Way::of(cell));
    match row.pairs.get(column).and_then(Option::as_ref) {
        Some(pair) => {
            let drawn = cell.with_max_x(cell.left() + (cell.width() - 40.0).clamp(0.0, 72.0));
            draw::pair(ui.painter(), made, column, pair, way.rect(drawn), color);
            draw::line(ui, way.rect(cell.with_min_x(drawn.right() + gap::s())), words, color);
        }
        None => draw::line(ui, cell, words, color),
    }
}

/// The glyphs of a family: a column for each font with a small letter and the chosen value.
fn columns(ui: &mut Ui, rect: Rect, compare: &mut Compare, made: &Made, rows: &[&GlyphRow], deeds: &mut Vec<Deed>) {
    let value = compare.value;
    rows_of(ui, rect, "family", FAMILY, rows.len(), |ui, place, at| {
        let Some(glyph) = rows.get(at) else { return };
        let look = Look::of(ui);
        let (name, way) = (glyph.name.as_str(), Way::of(place));
        row_ground(ui, place, false, ui.rect_contains_pointer(place));
        let inner = place.shrink2(vec2(SIDE, 0.0));
        let label = label_width(inner.width());
        draw::line(ui, way.rect(inner.with_max_x(inner.left() + label - gap::xs())), own(name), look.text);
        let count = made.columns.len().max(1);
        let wide = (inner.width() - label).max(0.0) / count as f32;
        let has = |column: usize| glyph.has.get(column) == Some(&true);
        let same = glyph.same.get(value);
        let common = same.and_then(|same| most(same, has));
        for column in 0..count {
            let left = inner.left() + label + column as f32 * wide;
            let cell = Rect::from_min_size(pos2(left, inner.top()), vec2((wide - 4.0).max(0.0), inner.height()));
            let response = ui.interact(way.rect(cell), ui.scope_id().with((name, column)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if response.has_focus() {
                ring(ui, way.rect(cell));
            }
            let picture = cell.with_max_x(cell.left() + (cell.width() * 0.4).min(44.0));
            let (drawn, words) = (way.rect(picture), way.rect(cell.with_min_x(picture.right() + gap::xs())));
            if !has(column) {
                draw::missing(ui.painter(), Rect::from_center_size(drawn.center(), vec2(24.0, 32.0)), look.bad);
                draw::line(ui, words, "Missing", look.bad);
                continue;
            }
            draw::letter(ui.painter(), made, column, name, drawn, 40.0, look.text);
            let odd = same.and_then(|same| same.get(column)).copied() != common;
            let said = made.columns.get(column).map_or_else(|| own(""), |of| shown(of, name, value));
            draw::line(ui, words, &said, if odd { look.bad } else { look.text });
            if response.double_clicked() {
                deeds.push(Deed::Open(column, glyph.name.clone()));
            }
            response.on_hover_text(said.shown());
        }
    });
}
