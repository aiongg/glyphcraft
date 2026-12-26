//! Copy Groups from Font (card K2): the kerning groups of another open font, for the glyphs of the same name, with its
//! pairs or without them. The engine does it (`file.importMetrics`). How many glyphs change is said before.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::cmd::groups_from;
use glyphcraft_engine::masters_together::master_for;
use glyphcraft_model::link::metrics_source;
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
        /// The master of the other font the pairs come from.
        master: "glyphcraftCopyGroups.master" = "Master";
        /// Beside the buttons while no master there goes with the one that shows, and none was picked.
        pick: "glyphcraftCopyGroups.pick" = "Choose a master";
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
    /// The master of that font the pairs come from, once one was picked.
    master: Option<String>,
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
    master: Option<String>,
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
    let now = from.map(|(id, ..)| *id);
    // Another font can call another master by the id that was picked.
    if state.from != now {
        state.master = None;
    }
    state.from = now;
    let glyphs_file = from.is_some_and(|(.., font)| matches!(font.source.format, SourceFormat::Glyphs | SourceFormat::GlyphsPackage));
    let pairs = state.pairs && !glyphs_file;
    let changes = from.map_or(0, |(.., font)| state.count(&into, font));
    // The engine writes into no master that takes its kerning from another one: what is meant is that other one. It takes
    // the groups with any master, so the first one is as good when none shows.
    let shown = cx.view.weight().and_then(|weight| weight.nearest().map(str::to_string));
    let shown = shown.or_else(|| into.masters.first().map(|master| master.id.clone()));
    let target = shown.and_then(|id| metrics_source(&into, &id));
    // The masters with pairs of their own, and the one the pairs come from: the picked one, else the one that goes with the master here.
    let theirs: Vec<(String, String)> = from.map_or_else(Vec::new, |(.., font)| {
        let own = font.masters.iter().filter(|master| metrics_source(font, &master.id).is_some_and(|source| source.id == master.id));
        own.map(|master| (master.id.clone(), master.name.clone())).collect()
    });
    let picked = theirs.iter().find(|(id, _)| Some(id) == state.master.as_ref());
    let fits = || {
        let (.., font) = from.filter(|_| pairs)?;
        let there = metrics_source(font, &master_for(&into, font, &target?.id)?)?;
        theirs.iter().find(|(id, _)| *id == there.id)
    };
    let alone = || theirs.first().filter(|_| theirs.len() == 1);
    let source = picked.or_else(fits).or_else(alone).map(|(id, _)| id.clone());
    let unpicked = pairs && source.is_none() && !theirs.is_empty();
    let off = from.is_none() || unpicked || (changes == 0 && !pairs);
    let beside = match from {
        Some(_) if unpicked => own.pick.as_str().to_string(),
        Some(_) => counted(&cx.app.tongue, &own.change, changes),
        None => own.no_font.as_str().to_string(),
    };
    let choices: Vec<Choice<u64>> = others.iter().map(|(id, title, _)| Choice::new(*id, title.as_str())).collect();
    let masters: Vec<Choice<String>> = theirs.iter().map(|(id, name)| Choice::new(id.clone(), name.as_str())).collect();
    let (done, closed) = dialog::show(ui, "kern.groups.copy", own.title.as_str(), WIDE, |ui| {
        let mut done = Done::default();
        panel::dialog(ui, "copy groups", |ui| {
            if let Some(now) = state.from.as_ref() {
                let rect = panel::row(ui, own.font.as_str());
                done.from = List::new(own.font.as_str(), Some(now), &choices).show(ui, rect);
                let why = glyphs_file.then_some(own.no_pairs.as_str());
                done.pairs = panel::switch_off_for(ui, own.pairs.as_str(), why, Some(pairs), false);
                if pairs && !masters.is_empty() {
                    let rect = panel::row(ui, own.master.as_str());
                    done.master = List::new(own.master.as_str(), source.as_ref(), &masters).show(ui, rect);
                }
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
        state.master = done.master.or(state.master).filter(|_| done.from.is_none());
        return Some(state);
    }
    // The engine takes the other font by its place among the open ones.
    let at = cx.app.session.documents().iter().position(|doc| Some(doc.id) == state.from)?;
    let mut params = Map::new();
    params.insert("sourceDocument".into(), json!(at));
    params.insert("importKerning".into(), json!(pairs));
    params.insert("importKerningGroups".into(), json!(true));
    if let Some(target) = target {
        params.insert("master".into(), json!(target.id));
    }
    if pairs && let Some(source) = source {
        params.insert("sourceMaster".into(), json!(source));
    }
    cx.edit(CommandRef::with_params("file.importMetrics", Value::Object(params)));
    None
}
