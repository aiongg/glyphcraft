//! Two jobs for the whole kerning, each in a small part over the list that shows the numbers before anything happens:
//! taking kerning from another drawing or font, and deleting the pairs that change nothing.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry as Choice;
use egui::Ui;
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::pairs::stored_pairs;
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, Side as Stored, Step, facing, obsolete_pairs};
use glyphcraft_spacing::metrics_source;
use serde_json::{Value, json};

use super::pane::wrapped;
use super::{Kern, KernToolWords, fill};
use crate::places::kern::reading::reads;
use crate::places::kern::values::{self, Pair};
use crate::places::kit::{self, Icon};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most combinations of letters looked at to find the pairs their groups cover.
const COMPARED: usize = 2_000_000;

/// The part that shows over the list.
pub enum Part {
    Take(Take),
    Clean(Clean),
}

/// Kerning from another drawing.
pub struct Take {
    /// Where it comes from, by its place among the drawings offered.
    from: usize,
    /// Only the chosen pairs.
    chosen: bool,
    plan: Option<Plan>,
}

impl Take {
    pub fn new(several: bool) -> Take {
        Take { from: 0, chosen: several, plan: None }
    }
}

/// What a [`Plan`] was worked out for: the two fonts, the two drawings and the chosen pairs.
type PlanOf = (Arc<Font>, Arc<Font>, String, String, Option<Rc<Vec<Pair>>>);

/// What taking kerning does, worked out once for the fonts, the drawings and the pairs.
struct Plan {
    of: PlanOf,
    steps: Vec<Value>,
    /// How many pairs get another value here.
    changes: usize,
    /// How many name a letter or a group this font does not have.
    lacking: usize,
}

/// The pairs that change nothing.
pub struct Clean {
    idle: bool,
    covered: bool,
    found: Option<(Arc<KernIndex>, Rc<Covered>)>,
}

impl Default for Clean {
    fn default() -> Self {
        Clean { idle: true, covered: true, found: None }
    }
}

/// The pairs whose groups give every letter the same value without them, by drawing.
struct Covered {
    pairs: Vec<(String, Direction, String, String)>,
    /// How many different ones, whatever drawings they are in.
    count: usize,
    /// There were too many to look at all of them.
    more: bool,
}

/// A drawing kerning can come from.
struct Drawing {
    name: String,
    font: Arc<Font>,
    master: String,
    /// It is in this font.
    own: bool,
}

/// The drawings with kerning of their own: of this font but for `into`, then of the other open ones.
fn drawings(cx: &mut PlaceCx<'_>, into: &str) -> Vec<Drawing> {
    let id = cx.view.doc.id;
    let mut open: Vec<(bool, String, Arc<Font>)> =
        cx.old_window().session.documents().iter().map(|d| (d.id == id, d.title.clone(), Arc::clone(&d.font))).collect();
    open.sort_by_key(|(own, ..)| !own);
    let mut out = Vec::new();
    for (own, title, font) in open {
        for m in font.masters.iter().filter(|m| metrics_source(&font, &m.id).is_none_or(|s| s.id == m.id)) {
            if !(own && m.id == into) {
                let name = if own { m.name.clone() } else { format!("{title}: {}", m.name) };
                out.push(Drawing { name, font: Arc::clone(&font), master: m.id.clone(), own });
            }
        }
    }
    out
}

/// What the drawing `from` has for `pairs`, by the letters of this font.
fn asked(view: &View, from: &Drawing, pairs: &[Pair]) -> HashSet<(Direction, Stored, Stored)> {
    let own = view.doc.kerning.as_ref().filter(|_| from.own).map(Arc::clone);
    let index = own.unwrap_or_else(|| Arc::new(KernIndex::new(&from.font)));
    let one = |pair: &Pair| {
        let reads = reads(view, pair)?;
        let applied = index.lookup(reads.direction, &from.master, reads.first, reads.second).ok()??;
        Some((reads.direction, Stored::from_stored(applied.first), Stored::from_stored(applied.second)))
    };
    pairs.iter().filter_map(one).collect()
}

fn plan(view: &View, from: &Drawing, into: &str, chosen: Option<&Rc<Vec<Pair>>>) -> Plan {
    let ours = &view.doc.font;
    let asked = chosen.map(|pairs| asked(view, from, pairs));
    let lacks = |side: &Stored, direction: Direction, at: Position| match side {
        Stored::Glyph(name) => ours.glyph(name).is_none(),
        Stored::Group(group) => view.doc.kerning.as_ref().is_none_or(|index| index.members(facing(direction, at), group).next().is_none()),
    };
    let (mut steps, mut changes, mut lacking) = (Vec::new(), 0, 0);
    for direction in Direction::ALL {
        let mut here: HashMap<(Stored, Stored), f64> = HashMap::new();
        for p in stored_pairs(ours, direction, into) {
            here.entry((p.left(), p.right())).or_insert(p.value);
        }
        let mut seen: HashSet<(Stored, Stored)> = HashSet::new();
        let mut pairs: Vec<Value> = Vec::new();
        for p in stored_pairs(&from.font, direction, &from.master) {
            let (left, right) = (p.left(), p.right());
            if asked.as_ref().is_some_and(|asked| !asked.contains(&(direction, left.clone(), right.clone()))) {
                continue;
            }
            if !p.value.is_finite() || !seen.insert((left.clone(), right.clone())) {
                continue;
            }
            if lacks(&left, direction, Position::First) || lacks(&right, direction, Position::Second) {
                lacking += 1;
                continue;
            }
            let value = glyphcraft_spacing::round_half_up(p.value);
            let (first, second) = (left.command(), right.command());
            if here.get(&(left, right)).is_none_or(|now| (now - value).abs() > 1e-6) {
                pairs.push(json!({ "left": first, "right": second, "value": value }));
            }
        }
        if !pairs.is_empty() {
            changes += pairs.len();
            let params = json!({ "pairs": pairs, "master": into, "direction": direction.name(), "onConflict": "overwrite" });
            steps.push(json!({ "command": "kerning.pastePairs", "params": params }));
        }
    }
    let of = (Arc::clone(ours), Arc::clone(&from.font), from.master.clone(), into.to_string(), chosen.map(Rc::clone));
    Plan { of, steps, changes, lacking }
}

/// The pairs that could go without any letter getting another value. The next pair that applies has to have the same value
/// for every two letters the pair stands for, also where a closer one applies now: so all of them can go at once.
fn covered(view: &View) -> Covered {
    let mut out = Covered { pairs: Vec::new(), count: 0, more: false };
    let Some(index) = &view.doc.kerning else { return out };
    let mut left = COMPARED;
    'all: for master in values::own_masters(view) {
        for direction in Direction::ALL {
            let Ok(table) = index.table(direction, &master) else { continue };
            for (first, second, value) in table.pairs() {
                let (a, b) = (Stored::from_stored(first), Stored::from_stored(second));
                let below: &[Step] = match (a.is_group(), b.is_group()) {
                    (false, false) => &[Step::GlyphGroup, Step::GroupGlyph, Step::GroupGroup],
                    (false, true) => &[Step::GroupGlyph, Step::GroupGroup],
                    (true, false) => &[Step::GroupGroup],
                    (true, true) => continue,
                };
                let letters = |side: &Stored, at: Position| -> Vec<usize> {
                    match side {
                        Stored::Glyph(name) => index.glyph_id(name).into_iter().collect(),
                        Stored::Group(group) => index.members(facing(direction, at), group).filter_map(|n| index.glyph_id(n)).collect(),
                    }
                };
                let (firsts, seconds) = (letters(&a, Position::First), letters(&b, Position::Second));
                let Some(rest) = left.checked_sub(firsts.len().saturating_mul(seconds.len())) else {
                    out.more = true;
                    break 'all;
                };
                left = rest;
                let same = |a: usize, b: usize| {
                    let next = below.iter().find_map(|step| table.at_step(a, b, *step));
                    next.is_some_and(|next| (next.value - value).abs() < 1e-6)
                };
                let some = !firsts.is_empty() && !seconds.is_empty();
                if some && firsts.iter().all(|a| seconds.iter().all(|b| same(*a, *b))) {
                    let (left, right) = (a.command(), b.command());
                    // A name no command can spell stays.
                    if Stored::parse(&left).is_ok() && Stored::parse(&right).is_ok() {
                        out.pairs.push((master.clone(), direction, left, right));
                    }
                }
            }
        }
    }
    out.pairs.sort();
    out.count = out.pairs.iter().map(|(_, direction, left, right)| (*direction, left, right)).collect::<BTreeSet<_>>().len();
    out
}

/// The steps that delete the pairs without use in every drawing.
fn delete_unused(view: &View) -> Vec<Value> {
    let font = &view.doc.font;
    let mut steps = Vec::new();
    for master in values::own_masters(view) {
        for direction in Direction::ALL.into_iter().filter(|d| !obsolete_pairs(font, *d, &master).is_empty()) {
            steps.push(json!({ "command": "kerning.cleanUp", "params": { "master": master, "direction": direction.name() } }));
        }
    }
    steps
}

impl Kern {
    /// The part over the list, while one is open.
    pub(super) fn part(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let Some(mut part) = self.list.part.take() else { return };
        let mut open = true;
        inset(ui, gap::S, |ui| {
            ui.add_space(gap::S);
            let done = match &mut part {
                Part::Take(take) => self.take_part(ui, cx, take, words),
                Part::Clean(clean) => self.clean_part(ui, cx, clean, words),
            };
            ui.add_space(gap::XS);
            open = !(kit::button(ui, words.cancel.as_str(), true, true).clicked() || done);
            ui.add_space(gap::S);
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Look::of(ui).rule());
        ui.add_space(1.0);
        if open {
            self.list.part = Some(part);
        } else {
            self.list.keys.take();
        }
    }

    /// Returns whether it is done.
    fn take_part(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, take: &mut Take, words: &KernToolWords) -> bool {
        let look = Look::of(ui);
        // Between two drawings it goes into the nearest one, which the button names.
        let Some(into) = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string) else { return true };
        let weight = cx.view.doc.font.master(&into).map(|m| m.name.clone()).unwrap_or_default();
        let from = drawings(cx, &into);
        let choices: Vec<Choice<usize>> = from.iter().enumerate().map(|(i, f)| Choice::new(i, f.name.clone())).collect();
        if let Some(picked) = kit::pick(ui, words.take_from.as_str(), &take.from, &choices, ui.available_width()) {
            take.from = picked;
        }
        let Some(from) = from.get(take.from).or(from.first()) else {
            wrapped(ui, words.take_none.as_str(), font(size::SMALL), look.quiet);
            return false;
        };
        let rows = self.list.shown.clone().map(|list| self.list.chosen.rows(&list)).filter(|rows| rows.len() > 1 && !self.idle_shows());
        if let Some(rows) = &rows
            && kit::switch(ui, &fill(words.take_chosen.as_str(), "count", &rows.len().to_string()), take.chosen)
        {
            take.chosen = !take.chosen;
        }
        let rows = rows.filter(|_| take.chosen);
        let same = |p: &Plan| {
            let (ours, theirs, master, to, of) = &p.of;
            let pairs = match (of, &rows) {
                (None, None) => true,
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                _ => false,
            };
            Arc::ptr_eq(ours, &cx.view.doc.font) && Arc::ptr_eq(theirs, &from.font) && *master == from.master && *to == into && pairs
        };
        if !take.plan.as_ref().is_some_and(same) {
            take.plan = Some(plan(&cx.view, from, &into, rows.as_ref()));
        }
        let Some(plan) = &take.plan else { return false };
        ui.horizontal_wrapped(|ui| {
            kit::sign(ui, Icon::Kerning, &plan.changes.to_string(), words.kerns.as_str(), look.text);
            if plan.lacking > 0 {
                kit::sign(ui, Icon::Warning, &plan.lacking.to_string(), words.take_lacking.as_str(), look.warn);
            }
        });
        ui.add_space(gap::XS);
        let locked = super::locked(&cx.view);
        if let Some(whose) = &locked {
            kit::sign(ui, Icon::Lock, whose, &fill(words.locked.as_str(), "weight", whose), look.quiet);
        }
        let ready = plan.changes > 0 && locked.is_none();
        if !kit::button(ui, &fill(words.take_into.as_str(), "weight", &weight), true, ready).clicked() {
            return false;
        }
        let steps = plan.steps.clone();
        self.finish(cx);
        cx.edit(values::batch(words.take_label.as_str(), steps));
        true
    }

    /// Returns whether it is done.
    fn clean_part(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, clean: &mut Clean, words: &KernToolWords) -> bool {
        let Some(index) = cx.view.doc.kerning.clone() else { return true };
        let idle = self.idle_pairs(&cx.view).len();
        let covered = match &clean.found {
            // While a change is under way the numbers stay as they are.
            Some((of, found)) if Arc::ptr_eq(of, &index) || self.changing() => Rc::clone(found),
            _ => {
                let found = Rc::new(covered(&cx.view));
                clean.found = Some((index, Rc::clone(&found)));
                found
            }
        };
        let more = if covered.more { "+" } else { "" };
        if kit::switch(ui, &format!("{}: {idle}", words.idle.as_str()), clean.idle) {
            clean.idle = !clean.idle;
        }
        if kit::switch(ui, &format!("{}: {}{more}", words.covered.as_str(), covered.count), clean.covered) {
            clean.covered = !clean.covered;
        }
        let count = if clean.idle { idle } else { 0 } + if clean.covered { covered.count } else { 0 };
        if !kit::button(ui, &fill(words.clean_up.as_str(), "count", &count.to_string()), true, count > 0).clicked() {
            return false;
        }
        self.finish(cx);
        let mut steps = Vec::new();
        if clean.covered {
            let pair = |(master, direction, left, right): &(String, Direction, String, String)| {
                (master.clone(), *direction, json!({ "left": left, "right": right }))
            };
            steps.extend(values::by_table("kerning.deletePairs", covered.pairs.iter().map(pair)));
        }
        if clean.idle {
            steps.extend(delete_unused(&cx.view));
        }
        cx.edit(values::batch(words.clean_label.as_str(), steps));
        true
    }
}
