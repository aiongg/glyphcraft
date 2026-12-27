//! 20.2.1 An anchor whose name starts with `*`: beside which letters it takes the place of the ordinary one.

use std::collections::HashSet;

use glyphcraft_features::marks::contextual::{anchor_context, unknown_in_context};
use glyphcraft_kit::controls::section;
use glyphcraft_kit::engine::model::Glyph;
use glyphcraft_kit::{Cx, Look, Ui, gap, json, plain, sentence};
use glyphcraft_widgets::fields::Line;
use glyphcraft_widgets::form::{note, tall_row, warn};

use super::shared;

/// One line for each context.
const LINES: usize = 3;

/// Shows the context of the selected anchors that have one, `names`, of the layer in view.
pub fn show(ui: &mut Ui, cx: &Cx<'_>, glyph: &Glyph, layer: &str, names: &[String]) {
    let Some(font) = cx.font() else { return };
    // The master in view first; where it has none, the font takes that of another master.
    let layers = glyph.layers.iter().filter(|other| other.id == layer).chain(glyph.layers.iter().filter(|other| other.is_master_layer()));
    let context = |name: &String| {
        let own = layers.clone().filter_map(|layer| layer.anchors.iter().find(|anchor| anchor.name == *name));
        own.filter_map(anchor_context).next().unwrap_or_default().to_owned()
    };
    let now = shared(names.iter().map(context));
    let of = format!("{} {}", glyph.name, names.join(" "));
    section(ui, "Anchor", |ui| {
        ui.spacing_mut().item_spacing.y = gap::S;
        let field = Line::new("Anchor Context", now.as_deref()).lines(LINES).of(&of).tip("A line for each context, such as reh-ar *");
        tall_row(ui, "Anchor Context", field.height(), |ui| {
            let width = ui.available_width();
            if let Some(words) = field.show(ui, width) {
                enter(cx, glyph, layer, names, words);
            }
        });
        let problem = now.as_deref().and_then(|text| {
            let glyphs: HashSet<&str> = font.glyphs.iter().map(|glyph| glyph.name.as_str()).collect();
            unknown_in_context(text, &glyphs)
        });
        match problem {
            Some(name) => warn(ui, &format!("The font has no glyph {name}")),
            None => note(ui, "The letters beside it, as in feature code. * is this letter.", Look::of(ui).quiet),
        }
    });
}

/// The context counts for the whole font, so every master that has the anchor gets it.
fn enter(cx: &Cx<'_>, glyph: &Glyph, layer: &str, names: &[String], words: String) {
    let mut steps = Vec::new();
    for other in glyph.layers.iter().filter(|other| other.id == layer || other.is_master_layer()) {
        for name in names.iter().filter(|name| other.anchors.iter().any(|anchor| anchor.name == **name)) {
            steps.push(json!({"glyph": glyph.name, "layer": other.id, "anchor": name, "context": words}));
        }
    }
    cx.work(move |session, _, _| {
        let done = session.one_step("Set Anchor Context", |session| {
            for step in &steps {
                session.execute("anchor.setContext", step)?;
            }
            Ok(())
        });
        done.err().map(|e| sentence(&plain(&e)))
    });
}
