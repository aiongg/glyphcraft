//! 20.1.6 Layers: the masters, and the shapes of the open letter. A click on a master shows the letter in it, one on a
//! shape selects it.

use egui::ScrollArea;
use glyphcraft_kit::controls::{icon_button, list_row, section, words};
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, size};

/// The most shapes that get a row: a traced letter can have thousands.
const MOST: usize = 500;

pub struct Layers;

impl Part for Layers {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let foot = size::CONTROL + gap::S;
        ScrollArea::vertical().auto_shrink(false).max_height((ui.available_height() - foot).max(0.0)).show(ui, |ui| {
            section(ui, "Masters", |ui| masters(ui, cx));
            if let Some(layer) = open_layer(cx) {
                section(ui, "Shapes in the letter", |ui| shapes(ui, cx, layer));
            }
        });
        ui.horizontal(|ui| {
            for (icon, tip) in [("plus", "Add"), ("minus", "Delete")] {
                icon_button(ui, icon, tip, false);
            }
        });
    }
}

/// The layer the drawing tools work in; `None` in the Glyphs view.
fn open_layer<'a>(cx: &Cx<'a>) -> Option<&'a Layer> {
    let glyph = cx.font()?.glyph(cx.tab()?.open_letter()?)?;
    let master = cx.master()?;
    glyph.layers.iter().find(|layer| layer.id == master)
}

fn masters(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(font) = cx.font() else { return };
    for master in font.masters.iter() {
        let (rect, response) = list_row(ui, &master.id, cx.master() == Some(&master.id), size::CONTROL);
        words(ui, rect, &master.name, Look::of(ui).text);
        if response.clicked() {
            let id = master.id.clone();
            cx.desk(move |desk, stand| desk.show_master(stand, &id));
        }
    }
}

fn shapes(ui: &mut Ui, cx: &Cx<'_>, layer: &Layer) {
    let Some(tab) = cx.tab() else { return };
    for (index, shape) in layer.shapes.iter().enumerate().take(MOST) {
        let name = match shape {
            Shape::Path(_) => format!("Path {}", index.saturating_add(1)),
            Shape::Component(component) => component.glyph.clone(),
            Shape::Image(_) => "Image".to_owned(),
            Shape::Raw(_) => "Other Shape".to_owned(),
        };
        // A path is selected by its nodes, as with the Select tool.
        let nodes = if let Shape::Path(path) = shape { path.nodes.len() } else { 0 };
        let points = &tab.selection.points;
        let chosen = tab.selection.shapes.contains(&index) || (nodes > 0 && (0..nodes).all(|node| points.contains(&(index, node))));
        let (rect, response) = list_row(ui, index, chosen, size::CONTROL);
        words(ui, rect, &name, Look::of(ui).text);
        if response.clicked() {
            cx.change_tab(move |tab| {
                tab.selection.clear();
                if nodes > 0 {
                    tab.selection.points.extend((0..nodes).map(|node| (index, node)));
                } else {
                    tab.selection.shapes.insert(index);
                }
            });
        }
    }
}
