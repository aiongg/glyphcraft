//! 20.2 Properties: what belongs to the thing one has selected and doesn't stand in the control bar. Only the section that
//! applies is shown; its fields are not built yet, so it shows their names.

use egui::ScrollArea;
use glyphcraft_kit::controls::section;
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::{Cx, Part, Tool, Ui, list, skeleton};

/// The glyph, the line of text, a path and a component, by their numbers.
const GLYPH: &str = "20.2.1";
const LINE: &str = "20.2.2";
const PATH: &str = "20.2.3";
const COMPONENT: &str = "20.2.4";

pub struct Properties;

impl Part for Properties {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(entry) = list::entry(applies(cx)) else { return };
        // The rows up to the second heading: the others are for another selection.
        let own = entry.rows.iter().skip_while(|row| row.heading.is_some()).take_while(|row| row.heading.is_none());
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            section(ui, &entry.name, |ui| own.clone().for_each(|row| skeleton::line(ui, row)));
        });
    }
}

/// The number of the section for what is selected.
fn applies(cx: &Cx<'_>) -> &'static str {
    let Some(tab) = cx.tab() else { return GLYPH };
    if cx.tool() == Tool::Text {
        return LINE;
    }
    if !tab.selection.points.is_empty() {
        return PATH;
    }
    let layer = cx
        .font()
        .zip(tab.open_letter())
        .zip(cx.master())
        .and_then(|((font, letter), master)| font.glyph(letter)?.layers.iter().find(|layer| layer.id == master));
    match tab.selection.shapes.first().and_then(|shape| layer?.shapes.get(*shape)) {
        Some(Shape::Component(_)) => COMPONENT,
        Some(_) => PATH,
        None => GLYPH,
    }
}
