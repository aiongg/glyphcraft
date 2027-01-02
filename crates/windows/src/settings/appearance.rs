//! The page Appearance: each choice as a small picture of what it gives.

use egui::{
    Align2, Color32, CornerRadius, FontId, Mesh, Rect, Response, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use glyphcraft_kit::controls::{pick, words_in};
use glyphcraft_kit::look::{DARK, LIGHT};
use glyphcraft_kit::themes::Themes;
use glyphcraft_kit::{Cx, Label, Look, Value, accent, all_own, fill, gap, json, own, size, tongue};
use glyphcraft_widgets::color_pick::{hex, parse};

use super::colors::Colors;
use super::{line, row, set, setting, switch, text};

const MODE: &str = "appearance.mode";
const ACCENT: &str = "appearance.accent";
const DENSITY: &str = "appearance.density";
const TEXT_SIZE: &str = "appearance.textSize";
const NODE_SIZE: &str = "appearance.handleSize";
/// The width of the list of languages.
const LANGUAGES: f32 = 200.0;
/// A picture of the window, and the cell around it with its name.
const PICTURE: egui::Vec2 = egui::vec2(88.0, 56.0);
const CELL: egui::Vec2 = egui::vec2(104.0, 86.0);
/// A picture of rows, and the cell around it with its name.
const ROWS: egui::Vec2 = egui::vec2(38.0, 24.0);
const ROWS_CELL: egui::Vec2 = egui::vec2(104.0, 63.0);
const DOT: f32 = 12.0;

pub fn show(ui: &mut Ui, cx: &Cx<'_>, all: &[Value], colors: &mut Colors) {
    let value = |id: &str| setting(all, id).map_or("", |one| text(one, "value"));
    ScrollArea::vertical().id_salt("appearance").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, gap::m());
        row(ui, "Language", size::control(), |ui| languages(ui, cx));
        row(ui, "Mode", CELL.y, |ui| {
            for (name, key) in [("System", "system"), ("Light", "light"), ("Dark", "dark")] {
                if mode(ui, name, key, value(MODE) == key).clicked() {
                    set(cx, MODE, json!(key));
                }
            }
        });
        row(ui, "In dark mode", size::control(), |ui| {
            ui.spacing_mut().item_spacing.x = gap::xl();
            switch(ui, cx, all, "White Canvas", "appearance.alwaysLightModeEditView");
            switch(ui, cx, all, "White Glyphs View", "appearance.alwaysLightModeFontView");
        });
        line(ui);
        row(ui, "Accent Color", 34.0, |ui| accents(ui, cx, value(ACCENT), is_set(all, ACCENT), colors));
        row(ui, "Density", ROWS_CELL.y, |ui| {
            for (name, key, count) in [("Compact", "compact", 4), ("Comfortable", "comfortable", 3)] {
                if density(ui, name, count, value(DENSITY) == key).clicked() {
                    set(cx, DENSITY, json!(key));
                }
            }
        });
        row(ui, "Text Size", 34.0, |ui| {
            ui.spacing_mut().item_spacing.x = gap::xs();
            for (name, key, high) in [("Normal", "normal", 14.0), ("Large", "large", 17.0), ("Larger", "larger", 20.0)] {
                let (rect, response) = tile(ui, vec2(44.0, 34.0), fill!("Text Size {name}", name = Label::from(name)), name, value(TEXT_SIZE) == key);
                words_in(ui, rect, own("Aa"), FontId::proportional(high), Look::of(ui).text, Align2::CENTER_CENTER);
                if response.clicked() {
                    set(cx, TEXT_SIZE, json!(key));
                }
            }
        });
        row(ui, "Node Size", 34.0, |ui| {
            ui.spacing_mut().item_spacing.x = gap::xs();
            for (name, key, half) in [("Small", "small", 2.2), ("Regular", "regular", 3.2), ("Large", "large", 4.6)] {
                let (rect, response) = tile(ui, vec2(44.0, 34.0), fill!("Node Size {name}", name = Label::from(name)), name, value(NODE_SIZE) == key);
                nodes(ui, rect, half);
                if response.clicked() {
                    set(cx, NODE_SIZE, json!(key));
                }
            }
        });
        line(ui);
        row(ui, "", size::control(), |ui| {
            ui.spacing_mut().item_spacing.x = gap::xl();
            switch(ui, cx, all, "High Contrast", "appearance.highContrast");
            switch(ui, cx, all, "Less Motion", "appearance.lessMotion");
        });
    });
}

/// 12.2.3: the languages the app has, each in its own name. The one that shows stays chosen until another is.
fn languages(ui: &mut Ui, cx: &Cx<'_>) {
    let (codes, names): (Vec<String>, Vec<String>) = tongue::offered().into_iter().unzip();
    let now = tongue::with(|tongue| codes.iter().position(|code| code == tongue.code())).unwrap_or(0);
    if let Some(code) = pick(ui, "Language", now, &all_own(&names), LANGUAGES).and_then(|at| codes.get(at)) {
        set(cx, tongue::SETTING, json!(code));
    }
}

fn is_set(all: &[Value], id: &str) -> bool {
    setting(all, id).and_then(|one| one.get("isSet")).and_then(Value::as_bool).unwrap_or(false)
}

/// A choice of density: `count` rows in the same height, with the name under them.
fn density<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, count: u8, on: bool) -> Response {
    let name = name.into();
    let (rect, response) = ui.allocate_exact_size(ROWS_CELL, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name.shown()));
    let look = Look::of(ui);
    if on {
        ui.painter().rect_filled(rect, 8.0, look.chosen);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 8.0, look.hover);
    }
    let picture = Rect::from_min_size(pos2(rect.center().x - ROWS.x / 2.0, rect.top() + 9.0), ROWS);
    let step = (ROWS.y + 1.0) / f32::from(count);
    for at in 0..count {
        let one = Rect::from_min_size(picture.min + vec2(0.0, step * f32::from(at)), vec2(ROWS.x, step - 1.0));
        ui.painter().rect_stroke(one, 1.5, Stroke::new(1.0, look.icon), StrokeKind::Inside);
    }
    let words = Rect::from_min_max(pos2(rect.left(), picture.bottom()), rect.max);
    words_in(ui, words, name, FontId::proportional(size::WORDS), look.text, Align2::CENTER_CENTER);
    response
}

/// A choice that is a picture: gray ground while it is the one, its name under the pointer.
fn tile<'l, 't>(ui: &mut Ui, size_: egui::Vec2, name: impl Into<Label<'l>>, tip: impl Into<Label<'t>>, on: bool) -> (Rect, Response) {
    let (name, tip) = (name.into(), tip.into());
    let (rect, response) = ui.allocate_exact_size(size_, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name.shown()));
    let look = Look::of(ui);
    if on {
        ui.painter().rect_filled(rect, size::RADIUS, look.chosen);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    (rect, response.on_hover_text(tip.shown()))
}

/// A small window in the light, the dark, or half of each.
fn mode<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, key: &str, on: bool) -> Response {
    let name = name.into();
    let (rect, response) = ui.allocate_exact_size(CELL, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name.shown()));
    let look = Look::of(ui);
    if on {
        ui.painter().rect_filled(rect, 8.0, look.chosen);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 8.0, look.hover);
    }
    let picture = Rect::from_min_size(pos2(rect.center().x - PICTURE.x / 2.0, rect.top() + 6.0), PICTURE);
    let middle = picture.center().x;
    // In the colors of the themes chosen for light and for dark.
    let (light, dark) = Themes::of(ui.ctx()).chosen();
    let (light, dark) = (light.unwrap_or(LIGHT), dark.unwrap_or(DARK));
    let (first, second) = match key {
        "light" => (light, light),
        "dark" => (dark, dark),
        _ => (light, dark),
    };
    for (side, part) in [(first, true), (second, false)] {
        let half = match part {
            true => Rect::from_min_max(picture.min, pos2(middle, picture.bottom())),
            false => Rect::from_min_max(pos2(middle, picture.top()), picture.max),
        };
        let painter = ui.painter().with_clip_rect(half.intersect(ui.clip_rect()));
        painter.rect_filled(picture, 5.0, side.paper);
        let (top, foot) = (CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, |sw, se| CornerRadius { nw: 0, ne: 0, sw, se });
        painter.rect_filled(Rect::from_min_size(picture.min, vec2(picture.width(), 8.0)), top, side.chosen);
        let bar = vec2(14.0, picture.height() - 8.0);
        painter.rect_filled(Rect::from_min_size(picture.left_top() + vec2(0.0, 8.0), bar), foot(5, 0), side.chosen);
        painter.rect_filled(Rect::from_min_size(picture.right_top() + vec2(-bar.x, 8.0), bar), foot(0, 5), side.chosen);
        painter.text(picture.center() + vec2(0.0, 4.0), Align2::CENTER_CENTER, "n", FontId::proportional(30.0), side.text);
    }
    ui.painter().rect_stroke(picture, 5.0, look.rule(), StrokeKind::Outside);
    let below = Rect::from_min_max(pos2(rect.left(), picture.bottom() + 3.0), rect.max);
    words_in(ui, below, name, FontId::proportional(size::WORDS), look.text, Align2::CENTER_CENTER);
    response
}

/// A segment with a handle at each end, as large as nodes are drawn.
fn nodes(ui: &Ui, rect: Rect, half: f32) {
    let look = Look::of(ui);
    let (at, ink) = (rect.center(), look.hand);
    let (left, right) = (at - vec2(15.0, 0.0), at + vec2(15.0, 0.0));
    let painter = ui.painter();
    painter.line_segment([left, right], Stroke::new(1.0, ink));
    painter.rect_filled(Rect::from_center_size(at, vec2(half * 2.0, half * 2.0)), 0.0, ink);
    for end in [left, right] {
        painter.circle(end, half * 0.8, look.paper, Stroke::new(1.0, ink));
    }
}

/// The ready colors as dots, and one that opens the picker for a color of one's own.
fn accents(ui: &mut Ui, cx: &Cx<'_>, value: &str, chosen: bool, colors: &mut Colors) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let [r, g, b, _] = parse(value);
    let themes = Themes::of(ui.ctx());
    // The first dot is the theme's own color, which counts until another is chosen and is the way back to it.
    let theme = if themes.own { LIGHT.fill } else { themes.accent };
    let now = chosen.then(|| Color32::from_rgb(r, g, b));
    // With the app's own theme its color is the first of the ready ones.
    let ready = |color: Color32| now == Some(color) || now.is_none() && color == theme;
    let skip = usize::from(themes.own);
    let marked = now.is_none() || accent::READY.iter().skip(skip).any(|(_, color)| ready(*color)) || themes.own && now == Some(theme);
    let picking = colors.picks(ACCENT);
    let first = if themes.own { "Accent Color Wine" } else { "Accent Color of the Theme" };
    let tip = if themes.own { "Wine" } else { "Theme's Color" };
    let (rect, response) = dot(ui, first, tip, (now.is_none() || themes.own && now == Some(theme)) && !picking);
    ui.painter().circle_filled(rect.center(), DOT, theme);
    if response.clicked() {
        colors.leave();
        set(cx, ACCENT, Value::Null);
    }
    for (name, color) in accent::READY.iter().skip(skip) {
        let (rect, response) = dot(ui, fill!("Accent Color {name}", name = Label::from(*name)), *name, now == Some(*color) && !picking);
        ui.painter().circle_filled(rect.center(), DOT, *color);
        if response.clicked() {
            colors.leave();
            let [r, g, b, a] = color.to_array();
            set(cx, ACCENT, json!(hex([r, g, b, a])));
        }
    }
    let (rect, response) = dot(ui, "Custom Accent Color", "Choose a Color", !marked || picking);
    wheel(ui, rect);
    // One's own color inside the ring of all hues.
    if let Some(now) = now.filter(|_| !marked) {
        ui.painter().circle_filled(rect.center(), DOT - 4.0, now);
    }
    colors.pick_at(ui, cx, ACCENT, value, false, &response);
}

fn dot<'l, 't>(ui: &mut Ui, name: impl Into<Label<'l>>, tip: impl Into<Label<'t>>, on: bool) -> (Rect, Response) {
    let (name, tip) = (name.into(), tip.into());
    let (rect, response) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name.shown()));
    if on {
        ui.painter().circle_stroke(rect.center(), DOT + 3.0, Stroke::new(2.0, Look::of(ui).quiet));
    }
    (rect, response.on_hover_text(tip.shown()))
}

/// A wheel of all hues.
fn wheel(ui: &Ui, rect: Rect) {
    const PARTS: u32 = 48;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), Color32::from_gray(200));
    for part in 0..=PARTS {
        let turn = part as f32 / PARTS as f32;
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        let color = Color32::from(egui::ecolor::HsvaGamma { h: turn, s: 0.8, v: 0.85, a: 1.0 });
        mesh.colored_vertex(rect.center() + vec2(cos, sin) * DOT, color);
        if part > 0 {
            mesh.add_triangle(0, part, part + 1);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}
