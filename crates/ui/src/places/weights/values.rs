//! Copy Values from Master (card W1): the selected master gets the heights, slant, zones, stems and numbers of another one.
//! Only what is different between the two is offered. The engine does it (`font.master.copyValues`).

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::cmd::master_values::MasterValues;
use glyphcraft_model::Font;
use serde_json::json;

use super::Weights;
use super::lists::{Listing, Pick};
use crate::places::PlaceCx;
use crate::places::glyphs::dialog;
use crate::places::kit::panel::{self, Button, Choice, DialogPress, List};

const WIDE: f32 = 340.0;

craft::ui::words! {
    /// The words of Copy Values from Master.
    pub struct CopyValuesWords {
        title: template "glyphcraftCopyValues.title" = "Copy Values to {name}";
        from: "glyphcraftCopyValues.from" = "From";
        heights: "glyphcraftCopyValues.heights" = "Heights and overshoots";
        slant: "glyphcraftCopyValues.slant" = "Italic angle";
        zones: "glyphcraftCopyValues.zones" = "Other zones";
        stems: "glyphcraftCopyValues.stems" = "Stems";
        numbers: "glyphcraftCopyValues.numbers" = "Numbers";
        /// The two masters have the same values.
        same: "glyphcraftCopyValues.same" = "Same values";
        cancel: "glyphcraftCopyValues.cancel" = "Cancel";
        copy: "glyphcraftCopyValues.copy" = "Copy";
    }
}

impl CopyValuesWords {
    fn name(&self, kind: MasterValues) -> &str {
        match kind {
            MasterValues::Heights => self.heights.as_str(),
            MasterValues::Slant => self.slant.as_str(),
            MasterValues::Zones => self.zones.as_str(),
            MasterValues::Stems => self.stems.as_str(),
            MasterValues::Numbers => self.numbers.as_str(),
        }
    }
}

/// The dialog while it is open.
pub(super) struct Copying {
    doc: u64,
    /// The master that gets the values.
    to: String,
    /// The one they come from, once one was picked.
    from: Option<String>,
    /// What was switched off.
    without: Vec<MasterValues>,
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    from: Option<String>,
    turned: Option<(MasterValues, bool)>,
    press: Option<DialogPress>,
}

/// Whether there is a master to copy from.
pub(super) fn can(font: &Font) -> bool {
    font.masters.len() > 1
}

impl Weights {
    pub(super) fn ask_values(&mut self, cx: &PlaceCx<'_>, listing: &Listing) {
        if let Some(Pick::Master(to)) = self.marked(cx, listing) {
            self.copying = Some(Copying { doc: cx.view.doc.id, to, from: None, without: Vec::new() });
        }
    }

    /// Shows the dialog that is open.
    pub(super) fn values_dialog(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.copying = self.copying.take().and_then(|state| show(ui, state, cx));
    }
}

/// `None` once it is closed.
fn show(ui: &mut Ui, mut state: Copying, cx: &mut PlaceCx<'_>) -> Option<Copying> {
    let words = Env::of(ui).words::<CopyValuesWords>();
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let font = &doc.font;
    // Another font came to the front, or the master went away.
    let at = font.masters.iter().position(|m| m.id == state.to).filter(|_| doc.id == state.doc)?;
    let to = font.masters.get(at)?;
    let others = || font.masters.iter().filter(|m| m.id != to.id);
    // The master before it in the list, unless another one was picked: a new master comes after the one it goes on from.
    let picked = others().find(|m| Some(&m.id) == state.from.as_ref());
    let from = picked.or_else(|| at.checked_sub(1).and_then(|i| font.masters.get(i))).or_else(|| others().next())?;
    let differ: Vec<MasterValues> = MasterValues::ALL.into_iter().filter(|kind| kind.differ(font, from, to)).collect();
    let chosen: Vec<&str> = differ.iter().filter(|kind| !state.without.contains(kind)).map(|kind| kind.name()).collect();
    let choices: Vec<Choice<String>> = others()
        .map(|m| {
            let name = font.master_label(m);
            let choice = Choice::new(m.id.clone(), name);
            // Two of one name are told apart by their places in the list of masters.
            let place = font.masters.iter().position(|other| other.id == m.id).unwrap_or_default() + 1;
            if others().filter(|other| font.master_label(other) == name).count() > 1 { choice.note(place.to_string()) } else { choice }
        })
        .collect();
    let title = words.title.fill(&[("name", font.master_label(to))]);

    let (done, closed) = dialog::show(ui, "masters.values", &title, WIDE, |ui| {
        let mut done = Done::default();
        panel::dialog(ui, "copy values", |ui| {
            let rect = panel::row(ui, words.from.as_str());
            done.from = List::new(words.from.as_str(), Some(&from.id), &choices).show(ui, rect);
            for kind in &differ {
                if let Some(on) = panel::switch(ui, words.name(*kind), Some(!state.without.contains(kind)), false) {
                    done.turned = Some((*kind, on));
                }
            }
        });
        let foot = ui.cursor().top();
        let copy = Button::new(words.copy.as_str()).off(chosen.is_empty());
        done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), copy);
        if differ.is_empty() {
            dialog::beside_buttons(ui, foot, words.same.as_str());
        }
        done
    });
    let done = done.unwrap_or_default();
    if closed || done.press == Some(DialogPress::Cancel) {
        return None;
    }
    if done.press == Some(DialogPress::Main) && !chosen.is_empty() {
        let params = json!({ "from": { "id": from.id }, "masters": [{ "id": to.id }], "values": chosen });
        cx.edit(CommandRef::with_params("font.master.copyValues", params));
        return None;
    }
    if done.from.is_some() {
        state.from = done.from;
    }
    if let Some((kind, on)) = done.turned {
        state.without.retain(|other| *other != kind);
        if !on {
            state.without.push(kind);
        }
    }
    Some(state)
}
