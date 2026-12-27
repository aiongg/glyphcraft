//! The rows of the menu *Color Label*: the twelve colors of a glyph, and none.

use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::menu::{menu_color, menu_line, menu_row};
use glyphcraft_kit::{Cx, Ui, Value, json};

use crate::glyph_cell::label_color;

/// The names of the twelve color labels, in the order of their numbers.
const COLORS: [&str; 12] =
    ["Red", "Orange", "Brown", "Yellow", "Light Green", "Dark Green", "Cyan", "Blue", "Purple", "Pink", "Light Gray", "Dark Gray"];

/// Colors `glyphs`. With ⌥ the color is that of their drawing in `master` alone.
pub fn color_rows(ui: &mut Ui, cx: &Cx<'_>, glyphs: &[String], master: Option<&str>) {
    let one_master = ui.input(|input| input.modifiers.alt);
    let set = |color: Value| match master.filter(|_| one_master) {
        Some(master) => cx.run("glyph.setLayerColorLabel", json!({ "glyphs": glyphs, "color": color, "layer": master })),
        None => cx.run("glyph.setColorLabel", json!({ "glyphs": glyphs, "color": color })),
    };
    let has = |color| {
        let glyph = |name: &String| cx.font().and_then(|font| font.glyph(name)).is_some_and(|glyph| glyph.info.color == Some(color));
        !glyphs.is_empty() && glyphs.iter().all(glyph)
    };
    for (index, name) in (0u8..).zip(COLORS) {
        let color = ColorLabel::Index(index);
        if menu_color(ui, name, label_color(color), has(color)) {
            set(json!(index));
        }
    }
    menu_line(ui);
    if menu_row(ui, "No Color", true) {
        set(Value::Null);
    }
}
