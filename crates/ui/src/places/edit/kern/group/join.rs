//! Join Groups (card K6): two groups become one. Where their values with a partner differ one chooses which counts.

use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, ScrollArea, Ui, pos2, vec2};
use glyphcraft_spacing::metrics_source;
use serde_json::{Value, json};

use super::super::{Kern, fill, signed, values};
use super::pairs::{lead_of, others_of};
use super::{GroupWords, Open, by_letter};
use crate::app::plain_text;
use crate::places::PlaceCx;
use crate::places::glyphs::dialog;
use crate::places::kit::panel::{self, Button, DialogPress, Segment, Strip};
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Way, lay_line};
use crate::places::properties::p28_groups::{down_from, draw_row, group_side, picture};
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, part};

/// The tag of the reply of the engine.
pub(super) const TAG: &str = "kern.groups.join";
const WIDE: f32 = 460.0;
/// The height of a row, and the most the rows take.
const ROW: f32 = 36.0;
const ROWS: f32 = 216.0;
/// The widths of the glyph of a partner and of the two values, and the size of the glyph.
const GLYPH: f32 = 44.0;
const VALUES: f32 = 220.0;
const LETTER: f32 = 24.0;

craft::ui::words! {
    /// The words of Join Groups.
    pub struct JoinGroupsWords {
        name: "glyphcraftJoinKernGroups.name" = "Name";
        glyphs: "glyphcraftJoinKernGroups.glyphs" = "Glyphs";
        /// How many partners the two groups have another value with.
        differ: "glyphcraftJoinKernGroups.differ" = "Different values: {count}";
        keep: "glyphcraftJoinKernGroups.keep" = "Keep other values as exceptions";
    }
}

/// A partner the two groups have different values with.
struct Difference {
    direction: String,
    /// As commands spell it.
    partner: String,
    lead: Option<Arc<str>>,
    /// The other glyphs of its group.
    others: Vec<String>,
    /// The value of the first and of the second group, in the master one sees; in another one, which is named, where they
    /// have the same there.
    values: [f64; 2],
    master: Option<String>,
    /// That of the second group counts.
    second: bool,
}

/// The state of the dialog.
pub(super) struct Joining {
    side: Side,
    groups: [String; 2],
    /// How many glyphs each has, and the glyphs of both.
    counts: [usize; 2],
    names: Vec<Arc<str>>,
    /// The name of the second group stays.
    second: bool,
    /// `None` until the engine answers.
    differences: Option<Vec<Difference>>,
    keep: bool,
    refused: Option<String>,
}

/// Join Groups was asked for the two chosen groups.
pub(super) fn ask(kern: &mut Kern, cx: &mut PlaceCx<'_>) {
    let page = &mut kern.group;
    let all = page.groups.all(cx);
    let [first, second] = page.chosen.as_slice() else { return };
    let there = all.of(page.side);
    let of = |name: &String| there.groups.iter().find(|group| group.name == *name);
    let (Some(a), Some(b)) = (of(first), of(second)) else { return };
    let params = json!({ "side": group_side(page.side).name(), "into": a.name, "from": b.name, "apply": false });
    cx.ask(TAG, "kerning.joinGroups", params);
    let joining = Joining {
        side: page.side,
        groups: [a.name.clone(), b.name.clone()],
        counts: [a.members.len(), b.members.len()],
        names: [a, b].into_iter().flat_map(|group| by_letter(&cx.view, group)).collect(),
        second: false,
        differences: None,
        keep: true,
        refused: None,
    };
    page.dialog = Some(Open::Join(Box::new(joining)));
}

/// What the engine told of one partner.
fn difference(view: &View, side: Side, told: &Value) -> Option<Difference> {
    let text = |key: &str| told.get(key).and_then(Value::as_str).map(str::to_string);
    let (partner, direction) = (text("partner")?, text("direction")?);
    let number = |one: &Value, key: &str| one.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let all: Vec<(&str, [f64; 2])> = told
        .get("masters")?
        .as_array()?
        .iter()
        .filter_map(|one| Some((one.get("master")?.as_str()?, [number(one, "into"), number(one, "from")])))
        .filter(|(_, [a, b])| a != b)
        .collect();
    let held = view.weight().and_then(|weight| weight.nearest()).and_then(|id| metrics_source(&view.doc.font, id));
    let here = all.iter().find(|(id, _)| held.is_some_and(|master| master.id == *id));
    let (id, values) = here.or_else(|| all.first())?;
    let master = if here.is_some() { None } else { view.doc.font.master(id).ok().map(|master| master.name.clone()) };
    let across = group_side(side.other());
    let (lead, others) = match (partner.strip_prefix('@'), &view.doc.kerning) {
        (Some(group), Some(index)) => {
            let lead = lead_of(index, across, group);
            let others = lead.as_ref().map(|lead| others_of(view, across, group, lead)).unwrap_or_default();
            (lead, others)
        }
        (Some(_), None) => (None, Vec::new()),
        (None, _) => (Some(Arc::from(partner.as_str())), Vec::new()),
    };
    Some(Difference { direction, partner, lead, others, values: *values, master, second: false })
}

impl Joining {
    pub(super) fn answered(&mut self, out: &Result<Value, String>, view: &View) {
        match out {
            Ok(reply) => {
                let list = reply.get("differences").and_then(Value::as_array).into_iter().flatten();
                let mut all: Vec<Difference> = list.filter_map(|told| difference(view, self.side, told)).collect();
                let far = |one: &Difference| {
                    let [a, b] = one.values;
                    (a - b).abs()
                };
                all.sort_by(|a, b| far(b).total_cmp(&far(a)));
                self.differences = Some(all);
            }
            Err(why) => self.refused = Some(why.clone()),
        }
    }

    /// The change: the group whose name stays takes in the other one.
    fn params(&self) -> Value {
        let [first, second] = &self.groups;
        let (into, from) = if self.second { (second, first) } else { (first, second) };
        let partners = self.differences.iter().flatten().map(|one| {
            let values = if one.second == self.second { "into" } else { "from" };
            json!({ "partner": one.partner, "direction": one.direction, "values": values })
        });
        json!({
            "side": group_side(self.side).name(), "into": into, "from": from, "partners": partners.collect::<Vec<_>>(), "keepOthers": self.keep,
        })
    }
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    name: Option<bool>,
    /// The second group counts, or not: for all partners, and for the one at a place.
    all: Option<bool>,
    one: Option<(usize, bool)>,
    keep: Option<bool>,
    press: Option<DialogPress>,
}

/// Shows the dialog. `None` once it is closed.
pub(super) fn show(ui: &mut Ui, mut state: Box<Joining>, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Box<Joining>> {
    let own = Env::of(ui).words::<JoinGroupsWords>();
    let (view, ink) = (cx.view.clone(), cx.ink);
    // Which values differ is seen before the groups are joined.
    let off = state.differences.is_none() || state.refused.is_some();
    let t = &cx.app.tongue;
    let (done, closed) = dialog::show(ui, "kern.groups.join", words.joined.as_str(), WIDE, |ui| {
        let mut done = Done::default();
        panel::dialog(ui, "join groups", |ui| {
            let [first, second] = &state.groups;
            let rect = panel::row(ui, own.name.as_str());
            done.name = panel::segments(ui, rect, Some(state.second), &[Segment::words(false, first), Segment::words(true, second)]);
            let rect = panel::row(ui, own.glyphs.as_str());
            down_from(ui, rect, |ui| Strip::new("join groups", &state.names).show(ui, &view, ink));
            if let Some(differences) = state.differences.as_deref().filter(|all| !all.is_empty()) {
                differ(ui, (state.as_ref(), differences), (&view, ink), &own, &mut done);
                done.keep = panel::switch(ui, own.keep.as_str(), Some(state.keep), false);
            }
            if let Some(why) = state.refused.as_deref() {
                dialog::refusal(ui, &plain_text::refusal(t, why, Some(&view.doc.font)));
            }
        });
        done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(words.joined.as_str()).off(off));
        done
    });
    let done = done.unwrap_or_default();
    state.second = done.name.unwrap_or(state.second);
    state.keep = done.keep.unwrap_or(state.keep);
    for (nth, one) in state.differences.iter_mut().flatten().enumerate() {
        let own = done.one.filter(|(at, _)| *at == nth).map(|(_, second)| second);
        one.second = own.or(done.all).unwrap_or(one.second);
    }
    if closed || done.press == Some(DialogPress::Cancel) {
        return None;
    }
    if done.press != Some(DialogPress::Main) || off {
        return Some(state);
    }
    cx.edit(values::batch(GroupWords::english().joined.as_str(), vec![json!({ "command": "kerning.joinGroups", "params": state.params() })]));
    None
}

/// The partners with different values, under a row that chooses for all of them.
fn differ(ui: &mut Ui, (state, all): (&Joining, &[Difference]), (view, ink): (&View, &Ink), words: &JoinGroupsWords, done: &mut Done) {
    dialog::paper(ui, 1, |ui| {
        let look = Look::of(ui);
        let head = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
        ui.painter().rect_filled(head, 0.0, look.band);
        let field = |row: Rect| Rect::from_center_size(pos2(row.right() - part::M - VALUES / 2.0, row.center().y), vec2(VALUES, part::field()));
        let [first, second] = &state.groups;
        let [a, b] = state.counts;
        let [a, b] = [format!("{first}, {a}"), format!("{second}, {b}")];
        let title = fill(words.differ.as_str(), "count", &all.len().to_string());
        let left = head.left() + part::SIDE;
        let (way, wide) = (Way::of(head), field(head).left() - part::M - left);
        let from = way.rect(Rect::from_min_size(pos2(left, head.center().y), vec2(wide, 0.0))).min;
        lay_line(ui, from, &title, bold(part::TEXT), look.text, wide);
        let same = all.first().map(|one| one.second).filter(|second| all.iter().all(|one| one.second == *second));
        done.all = panel::segments(ui, way.rect(field(head)), same, &[Segment::words(false, a.as_str()), Segment::words(true, b.as_str())]);

        kit::bare_scroll(ui);
        let scroll = ScrollArea::vertical().id_salt("join differences").max_height(ROWS).auto_shrink([false, true]);
        scroll.show_rows(ui, ROW, all.len(), |ui, seen| {
            for nth in seen {
                let row = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
                let Some(one) = all.get(nth) else { continue };
                let way = Way::of(row);
                let glyph = Rect::from_min_size(row.min + vec2(part::S, 0.0), vec2(GLYPH, ROW));
                if let Some(lead) = &one.lead {
                    picture(ui, view, ink, lead, (way.rect(glyph), LETTER));
                }
                // The master of the values, then the glyphs, or the name of a group that has none.
                let named = if one.lead.is_some() { "" } else { one.partner.as_str() };
                let follows = !named.is_empty() || !one.others.is_empty();
                let words = match &one.master {
                    Some(master) if follows => format!("{master}: {named}"),
                    Some(master) => master.clone(),
                    None => named.to_string(),
                };
                let from = glyph.right() + part::M;
                let room = Rect::from_min_max(pos2(from, row.top()), pos2((field(row).left() - part::M).max(from), row.bottom()));
                let words = lay_in(ui.painter(), &words, font(part::TEXT), look.quiet, room.width());
                let glyphs = Rect::from_min_max(pos2((from + words.size().x).min(room.right()), room.top()), room.max);
                let at = way.rect(Rect::from_min_size(pos2(from, row.center().y - words.size().y / 2.0), words.size())).min;
                ui.painter().galley(at, words, look.quiet);
                draw_row(ui, view, ink, one.others.iter().map(String::as_str), way.rect(glyphs));
                let [a, b] = one.values.map(signed);
                let choices = [Segment::words(false, a.as_str()), Segment::words(true, b.as_str())];
                let chosen = ui.push_id(("difference", nth), |ui| panel::segments(ui, way.rect(field(row)), Some(one.second), &choices)).inner;
                if let Some(second) = chosen {
                    done.one = Some((nth, second));
                }
            }
        });
    });
}
