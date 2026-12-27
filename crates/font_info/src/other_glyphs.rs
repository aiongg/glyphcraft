//! 23.4.3 Glyphs of the other font: which of the glyphs only that font has come along with its master.

use std::collections::BTreeSet;
use std::sync::Arc;

use egui::{Id, Ui};
use glyphcraft_kit::controls::{check, words};
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::{Cx, Look, Part, Value, gap, json, size};
use glyphcraft_widgets::form::listing;

use crate::sheet::warnings;

/// The masters that are added, as the command names them, and the glyphs that are asked about.
#[derive(Clone, Default)]
pub struct Offer {
    pub sources: Vec<Value>,
    pub glyphs: Arc<Vec<String>>,
}

fn offer() -> Id {
    Id::unique("glyphcraft.fontInfo.otherGlyphs")
}

/// Asks which glyphs to add; the dialog then adds the master too.
pub fn ask(ui: &Ui, cx: &Cx<'_>, about: Offer) {
    ui.data_mut(|data| data.insert_temp(offer(), about));
    cx.open("23.4.3");
}

#[derive(Default)]
pub struct OtherGlyphs {
    about: Option<Offer>,
    ticked: BTreeSet<usize>,
}

impl Part for OtherGlyphs {
    fn show(&mut self, ui: &mut Ui, _cx: &Cx<'_>) {
        if let Some(about) = ui.data_mut(|data| data.remove_temp::<Offer>(offer())) {
            *self = OtherGlyphs { about: Some(about), ticked: BTreeSet::new() };
        }
        let Some(about) = &self.about else { return };
        let all = about.glyphs.len();
        let (place, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), size::CONTROL), egui::Sense::hover());
        words(ui, place, "These glyphs are only in the other font.", Look::of(ui).text);
        if let Some(on) = check(ui, &format!("All ({all})"), self.ticked.len() == all) {
            self.ticked = if on { (0..all).collect() } else { BTreeSet::new() };
        }
        ui.add_space(gap::XS);
        let (list, height) = listing(ui, size::CONTROL, all);
        list.show_rows(ui, height, all, |ui, rows| {
            for at in rows {
                let Some(name) = about.glyphs.get(at) else { continue };
                match check(ui, name, self.ticked.contains(&at)) {
                    Some(true) => drop(self.ticked.insert(at)),
                    Some(false) => drop(self.ticked.remove(&at)),
                    None => {}
                }
            }
        });
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(about) = self.about.take() else { return true };
        let ticked = self.ticked.iter().filter(|_| button == "Add");
        let glyphs: Vec<&String> = ticked.filter_map(|at| about.glyphs.get(*at)).collect();
        let params = json!({"sources": about.sources, "addGlyphs": glyphs});
        cx.work(move |session, _, _| match session.execute("font.master.addFromOtherFont", &params) {
            Ok(answer) => Some(warnings(&answer)).filter(|words| !words.is_empty()),
            Err(e) => Some(plain(&e)),
        });
        true
    }
}
