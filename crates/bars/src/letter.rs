//! 19.2.1 Fields of the letter: name, left side, width, right side and the two kerning groups.

use glyphcraft_kit::controls::{caption, number, text};
use glyphcraft_kit::{Cx, Part, Ui, json};
use glyphcraft_spacing::Field;
use glyphcraft_spacing::measure::metric;

const NAME: f32 = 110.0;
const NUMBER: f32 = 52.0;
const GROUP: f32 = 64.0;

pub struct Letter;

impl Part for Letter {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let found = cx.font().zip(cx.letter()).and_then(|(font, name)| font.glyph(name).map(|glyph| (font, glyph)));
        let layer = found.zip(cx.master()).and_then(|((_, glyph), master)| glyph.layers.iter().find(|layer| layer.id == master));
        let name = found.map_or("", |(_, glyph)| glyph.name.as_str()).to_owned();
        if let Some(new) = text(ui, "Name", &name, found.is_some(), NAME) {
            cx.run("glyph.rename", json!({ "glyphs": [name.clone()], "newName": new }));
        }
        for (label, tip, field, command) in [
            ("L", "Left", Field::Left, "spacing.setLeftSidebearing"),
            ("W", "Width", Field::Width, "spacing.setWidth"),
            ("R", "Right", Field::Right, "spacing.setRightSidebearing"),
        ] {
            let value = found.zip(layer).and_then(|((font, _), layer)| metric(font, layer, field).ok().flatten());
            caption(ui, label);
            if let (Some(new), Some(layer)) = (number(ui, tip, value, value.is_some(), NUMBER), layer) {
                cx.run(command, json!({ "glyphs": [name.clone()], "layer": layer.id, "value": new }));
            }
        }
        let groups = found.map(|(_, glyph)| &glyph.kern_groups);
        for (tip, group, command) in [
            ("Left Group", groups.and_then(|groups| groups.left.as_deref()), "kerning.setLeftGroup"),
            ("Right Group", groups.and_then(|groups| groups.right.as_deref()), "kerning.setRightGroup"),
        ] {
            if let Some(new) = text(ui, tip, group.unwrap_or(""), found.is_some(), GROUP) {
                cx.run(command, json!({ "glyphs": [name.clone()], "group": new }));
            }
        }
    }
}
