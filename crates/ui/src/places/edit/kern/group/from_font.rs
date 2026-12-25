//! Copy Groups from Font (card K2): the kerning groups of another open font, for the glyphs of the same name, with its
//! pairs or without them. The engine does it (`file.importMetrics`). How many glyphs change is said before.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::cmd::groups_from;
use glyphcraft_model::{Font, SourceFormat};
use serde_json::{Map, Value, json};

use super::super::Kern;
use super::{GroupWords, Open};
use crate::app::notices::counted;
use crate::places::PlaceCx;
use crate::places::glyphs::dialog;
use crate::places::kit::panel::{self, Button, Choice, DialogPress, List};

const WIDE: f32 = 380.0;

craft::ui::words! {
    /// The words of Copy Groups from Font.
    pub struct CopyGroupsWords {
        title: "glyphcraftCopyGroups.title" = "Copy Groups from Font";
        font: "glyphcraftCopyGroups.font" = "Font";
        pairs: "glyphcraftCopyGroups.pairs" = "Copy pairs too";
        /// Why the pairs cannot be taken.
        no_pairs: "glyphcraftCopyGroups.noPairs" = "Not from a .glyphs file";
        no_font: "glyphcraftCopyGroups.noFont" = "No other open font";
        copy: "glyphcraftCopyGroups.copy" = "Copy";
        change: count "glyphcraftCopyGroups.change" = "{n} glyph changes" | "{n} glyphs change";
    }
}

/// The state of the dialog.
#[derive(Default)]
pub(super) struct Copying {
    /// The document the groups come from.
    from: Option<u64>,
    pairs: bool,
    /// How many glyphs get other groups, and the two fonts that was counted for.
    counted: Option<(Arc<Font>, Arc<Font>, usize)>,
}

impl Copying {
    fn count(&mut self, into: &Arc<Font>, from: &Arc<Font>) -> usize {
        match &self.counted {
            Some((a, b, count)) if Arc::ptr_eq(a, into) && Arc::ptr_eq(b, from) => *count,
            _ => {
                let count = groups_from(into, from).count();
                self.counted = Some((Arc::clone(into), Arc::clone(from), count));
                count
            }
        }
    }
}

/// Copy Groups from Font was picked in the menu.
pub(in super::super) fn ask(kern: &mut Kern) {
    kern.group.dialog = Some(Open::Copy(Box::default()));
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    from: Option<u64>,
    pairs: Option<bool>,
    press: Option<DialogPress>,
}

/// Shows the dialog. `None` once it is closed.
pub(super) fn show(ui: &mut Ui, mut state: Box<Copying>, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Box<Copying>> {
    let own = Env::of(ui).words::<CopyGroupsWords>();
    let into = Arc::clone(&cx.view.doc.font);
    let here = cx.view.doc.id;
    let others = cx.app.session.documents().iter().filter(|doc| doc.id != here);
    let others: Vec<(u64, String, Arc<Font>)> = others.map(|doc| (doc.id, doc.title.clone(), Arc::clone(&doc.font))).collect();
    // The one that was picked may have been closed since.
    let from = others.iter().find(|(id, ..)| Some(*id) == state.from).or_else(|| others.first());
    state.from = from.map(|(id, ..)| *id);
    let glyphs_file = from.is_some_and(|(.., font)| matches!(font.source.format, SourceFormat::Glyphs | SourceFormat::GlyphsPackage));
    let pairs = state.pairs && !glyphs_file;
    let changes = from.map_or(0, |(.., font)| state.count(&into, font));
    let off = from.is_none() || (changes == 0 && !pairs);
    let beside = match from {
        Some(_) => counted(&cx.app.tongue, &own.change, changes),
        None => own.no_font.as_str().to_string(),
    };
    let choices: Vec<Choice<u64>> = others.iter().map(|(id, title, _)| Choice::new(*id, title.as_str())).collect();
    let (done, closed) = dialog::show(ui, "kern.groups.copy", own.title.as_str(), WIDE, |ui| {
        let mut done = Done::default();
        panel::dialog(ui, "copy groups", |ui| {
            if let Some(now) = state.from.as_ref() {
                let rect = panel::row(ui, own.font.as_str());
                done.from = List::new(own.font.as_str(), Some(now), &choices).show(ui, rect);
                let why = glyphs_file.then_some(own.no_pairs.as_str());
                done.pairs = panel::switch_off_for(ui, own.pairs.as_str(), why, Some(pairs), false);
            }
        });
        let foot = ui.cursor().top();
        done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(own.copy.as_str()).off(off));
        dialog::beside_buttons(ui, foot, &beside);
        done
    });
    let done = done.unwrap_or_default();
    if closed || done.press == Some(DialogPress::Cancel) {
        return None;
    }
    if done.press != Some(DialogPress::Main) || off {
        state.from = done.from.or(state.from);
        state.pairs = done.pairs.unwrap_or(state.pairs);
        return Some(state);
    }
    // The engine takes the other font by its place among the open ones.
    let documents = cx.app.session.documents();
    let at = documents.iter().position(|doc| Some(doc.id) == state.from)?;
    let other = documents.get(at)?;
    let mut params = Map::new();
    params.insert("sourceDocument".into(), json!(at));
    params.insert("importKerning".into(), json!(pairs));
    params.insert("importKerningGroups".into(), json!(true));
    if let Some(master) = cx.view.weight().and_then(|weight| weight.nearest().map(str::to_string)) {
        params.insert("master".into(), json!(&master));
        // The pairs come from the master of the same name, where the other font has one.
        let name = into.masters.iter().find(|m| m.id == master).map(|m| &m.name);
        if let Some(name) = name.filter(|name| pairs && other.font.masters.iter().any(|m| m.name == **name)) {
            params.insert("sourceMaster".into(), json!(name));
        }
    }
    cx.edit(CommandRef::with_params("file.importMetrics", Value::Object(params)));
    None
}
