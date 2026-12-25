//! Delete Group (card K5): whether the kerning of the group stays as pairs of its glyphs, and how many pairs that makes.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Count, Env, WordSet as _};
use egui::{Align2, Color32, Rect, Ui, pos2, vec2};
use glyphcraft_spacing::metrics_source;
use serde_json::{Value, json};

use super::super::panel::draw_pair;
use super::super::{Kern, fill, signed, values};
use super::pairs::{Partner, read};
use super::{GroupWords, Open};
use crate::places::PlaceCx;
use crate::places::glyphs::dialog;
use crate::places::kit::panel::{self, Button, DialogPress, MIXED, Segment, Strip};
use crate::places::kit::{Way, lay_line, say};
use crate::places::properties::p28_groups::group_side;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, part};

/// The tag of the reply of the engine.
pub(super) const TAG: &str = "kern.groups.delete";
const WIDE: f32 = 420.0;
/// How many pairs show, the room of one, and the size of its letters.
const PAIRS: usize = 6;
const PAIR: [f32; 2] = [58.0, 32.0];
const LETTERS: f32 = 26.0;

craft::ui::words! {
    /// The words of Delete Group.
    pub struct DeleteGroupWords {
        title: "glyphcraftDeleteKernGroup.title" = "Delete Group {group}";
        keep: "glyphcraftDeleteKernGroup.keep" = "Keep Kerning";
        drop: "glyphcraftDeleteKernGroup.drop" = "Delete Kerning";
        now: "glyphcraftDeleteKernGroup.now" = "Pairs with the group";
        afterwards: "glyphcraftDeleteKernGroup.afterwards" = "Pairs afterwards";
        glyph_pairs: count "glyphcraftDeleteKernGroup.glyphPairs" = "{n} glyph pairs" | "{n} glyph pairs";
        exceptions: "glyphcraftDeleteKernGroup.exceptions" = "Exceptions";
        /// So many exceptions stay.
        kept: count "glyphcraftDeleteKernGroup.kept" = "{n} kept" | "{n} kept";
    }
}

/// How many pairs name the group, how many of its glyphs take their place, and how many exceptions its glyphs have.
type Counts = [usize; 3];

/// The state of the dialog.
pub(super) struct Deleting {
    side: Side,
    group: String,
    names: Rc<Vec<Arc<str>>>,
    partners: Vec<Partner>,
    keep: bool,
    /// By master, as the engine told them.
    counts: Option<HashMap<String, Counts>>,
    refused: Option<String>,
}

/// Delete Group was asked for the group that shows.
pub(super) fn ask(kern: &mut Kern, cx: &mut PlaceCx<'_>) {
    let page = &mut kern.group;
    let (all, view) = (page.groups.all(cx), cx.view.clone());
    let Some(group) = page.group(&all) else { return };
    let side = page.side;
    let params = json!({ "side": group_side(side).name(), "group": group.name, "keepKerning": true, "apply": false });
    cx.ask(TAG, "kerning.deleteGroup", params);
    let (name, partners) = (group.name.clone(), read(&view, side, group));
    let names = page.names(&all, &view);
    page.dialog = Some(Open::Delete(Box::new(Deleting { side, group: name, names, partners, keep: true, counts: None, refused: None })));
}

impl Deleting {
    pub(super) fn answered(&mut self, out: &Result<Value, String>) {
        let reply = match out {
            Ok(reply) => reply,
            Err(why) => {
                self.refused = Some(why.clone());
                return;
            }
        };
        let mut counts: HashMap<String, Counts> = HashMap::new();
        for one in reply.get("masters").and_then(Value::as_array).into_iter().flatten() {
            let Some(master) = one.get("master").and_then(Value::as_str) else { continue };
            let more = ["pairs", "written", "exceptions"].map(|key| one.get(key).and_then(Value::as_u64).unwrap_or(0) as usize);
            // A master has its pairs for each direction of reading.
            let sums = counts.entry(master.to_string()).or_default();
            for (sum, more) in sums.iter_mut().zip(more) {
                *sum = sum.saturating_add(more);
            }
        }
        self.counts = Some(counts);
    }

    /// The numbers of the master one sees, or of the one with the most pairs where that has none.
    fn numbers(&self, view: &View) -> Option<Counts> {
        let counts = self.counts.as_ref()?;
        let held = view.weight().and_then(|weight| weight.nearest()).and_then(|id| metrics_source(&view.doc.font, id));
        let own = held.and_then(|master| counts.get(&master.id));
        Some(own.or_else(|| counts.values().max()).copied().unwrap_or_default())
    }
}

/// Shows the dialog. `None` once it is closed.
pub(super) fn show(ui: &mut Ui, mut state: Box<Deleting>, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Box<Deleting>> {
    let own = Env::of(ui).words::<DeleteGroupWords>();
    let view = cx.view.clone();
    let ink = cx.ink;
    let title = fill(own.title.as_str(), "group", &state.group);
    let numbers = state.numbers(&view);
    let off = state.refused.is_some();
    let t = &cx.app.tongue;
    let number = |count: usize| if t.is_english() { crate::shell::text_preview::grouped(count) } else { t.count(count) };
    // An English window groups the digits here, which a count word does not.
    let many = |word: &Count, count: usize| {
        let forms = word.counted();
        let english = if count == 1 { forms.one } else { forms.word.english };
        if t.is_english() { craft::i18n::fmt(english, &[("n", number(count).as_str())]) } else { word.text(count as u64, &number(count)) }
    };
    let (done, closed) = dialog::show(ui, "kern.groups.delete", &title, WIDE, |ui| {
        let look = &Look::of(ui);
        let mut keep = None;
        panel::dialog(ui, "delete group", |ui| {
            let _ = Strip::new("delete group", &state.names).show(ui, &view, ink);
            let ways = [Segment::words(true, own.keep.as_str()), Segment::words(false, own.drop.as_str())];
            let rect = panel::one(ui);
            keep = panel::segments(ui, rect, Some(state.keep), &ways);
            pairs(ui, &state, &view, ink);
            let row = |ui: &mut Ui, words: &str, text: Option<String>, colour: Color32| {
                let at = panel::row(ui, words);
                lay_line(ui, at.left_center(), text.as_deref().unwrap_or(MIXED), font(part::TEXT), colour, at.width());
            };
            let of = |nth: usize| numbers.and_then(|all| all.get(nth).copied());
            row(ui, own.now.as_str(), of(0).map(number), look.text);
            if state.keep {
                row(ui, own.afterwards.as_str(), of(1).map(|count| many(&own.glyph_pairs, count)), look.text);
            } else {
                row(ui, own.afterwards.as_str(), Some("0".to_string()), look.bad);
            }
            row(ui, own.exceptions.as_str(), of(2).map(|count| many(&own.kept, count)), look.text);
            if let Some(why) = state.refused.as_deref() {
                dialog::refusal(ui, why);
            }
        });
        let press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(words.deleted.as_str()).off(off));
        (keep, press)
    });
    let (keep, press) = done.unwrap_or_default();
    state.keep = keep.unwrap_or(state.keep);
    if closed || press == Some(DialogPress::Cancel) {
        return None;
    }
    if press != Some(DialogPress::Main) || off {
        return Some(state);
    }
    let params = json!({ "side": group_side(state.side).name(), "group": state.group, "keepKerning": state.keep });
    cx.edit(values::batch(GroupWords::english().deleted.as_str(), vec![json!({ "command": "kerning.deleteGroup", "params": params })]));
    None
}

/// The pairs of the group with the largest values, pale when they are to go.
fn pairs(ui: &mut Ui, state: &Deleting, view: &View, ink: &crate::places::shared::ink::Ink) {
    let some: Vec<_> = state.partners.iter().filter_map(|partner| partner.whole.as_ref()).take(PAIRS).collect();
    if some.is_empty() {
        return;
    }
    dialog::paper(ui, part::S as i8, |ui| {
        if !state.keep {
            ui.multiply_opacity(part::OFF);
        }
        let look = &Look::of(ui);
        let [wide, high] = PAIR;
        let line = ui.allocate_space(vec2(ui.available_width(), high + part::L + part::S)).1;
        for (nth, entry) in some.into_iter().enumerate() {
            let at = Rect::from_min_size(pos2(line.left() + nth as f32 * wide, line.top()), vec2(wide, high));
            if at.right() > line.right() {
                break;
            }
            let at = Way::of(line).rect(at);
            draw_pair(ui, view, ink, &entry.pair, (at, LETTERS, true), look.ink);
            say(ui, at.center_bottom(), Align2::CENTER_TOP, &signed(entry.value), font(part::OVER_LIST), look.quiet);
        }
    });
}
