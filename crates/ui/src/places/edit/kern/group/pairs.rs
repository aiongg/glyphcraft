//! The part Pairs of the large view (card K9): what the group is kerned with, the largest value first, and the exceptions of
//! its members. Values are changed in place. [`read`] is also what Delete Group shows of the kerning.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align2, Rect, ScrollArea, Ui, pos2, vec2};
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, Side as Stored, facing};
use serde_json::{Value, json};

use super::super::panel::draw_pair;
use super::super::values::{self, LARGEST, Pair};
use super::super::{KernToolWords, locked, show as called, step_name, whole_units};
use super::{Act, GroupWords, Page};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{IconButton, MIXED, Number, Turn, follow};
use crate::places::kit::text::lay_line;
use crate::places::kit::{self, Icon, Way, icon, say};
use crate::places::properties::p28_groups::{Both, Group, draw_row, group_side};
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::shared::store::{View, WeightKey};
use crate::places::tokens::{Look, font, part, size};

/// The height of the row of a partner and of an exception, and the size of the letters in them.
const HIGH: [f32; 2] = [44.0, 38.0];
const LETTERS: [f32; 2] = [30.0, 24.0];
/// The widths of the letters of a pair, of the number of its exceptions and of its value, and the room between two of them.
const PAIR: f32 = 74.0;
const COUNT: f32 = 44.0;
const VALUE: f32 = 66.0;
const GAP: f32 = 10.0;
/// Most glyphs of the group of a partner that a row draws: no row has room for more.
const NAMED: usize = 40;

/// A pair the font keeps, at the weight that shows.
pub(super) struct Entry {
    /// The glyphs it shows by; a group stands there with the one it goes by.
    pub pair: Pair,
    /// Its value at the weight, as the canvas has it.
    pub value: f64,
    direction: Direction,
    /// As commands spell it, the side read first as `left`.
    left: String,
    right: String,
    /// The drawings a change goes to, with the value the pair has there and whether the font keeps the pair there. Where it
    /// does not, a pair of whole groups has 0 and an exception the value that applies in its place.
    values: Vec<(String, f64, bool)>,
}

/// What stands at the other side of the gap: a direction of reading, and the glyph or the group as commands spell it.
type Key = (Direction, String);

/// A glyph or a group that the group is kerned with.
pub(super) struct Partner {
    key: Key,
    /// The pair with it, as it shows.
    pair: Pair,
    /// The pair of the whole group; `None` where only its members have one.
    pub whole: Option<Entry>,
    pub exceptions: Vec<Entry>,
}

impl Partner {
    /// Its glyph, for a group of the side `side`: that side of a member faces it.
    fn glyph(&self, side: Side) -> &Arc<str> {
        values::letter(&self.pair, side)
    }
}

impl Entry {
    /// The pair with the value `to`. Between two drawings each of them changes by as much.
    fn set(&self, to: f64, label: &str) -> CommandRef {
        let by = to - self.value;
        let one = |(master, value, _): &(String, f64, bool)| {
            let value = (value + by).round().clamp(-LARGEST, LARGEST);
            (master.clone(), self.direction, json!({ "left": self.left, "right": self.right, "value": value }))
        };
        values::batch(label, values::by_table("kerning.setPairs", self.values.iter().map(one)))
    }

    /// The pair goes, so that what its group has applies.
    fn delete(&self, label: &str) -> CommandRef {
        let one = |(master, _, _): &(String, f64, bool)| -> (String, Direction, Value) {
            (master.clone(), self.direction, json!({ "left": self.left, "right": self.right }))
        };
        // A pair that is not there is refused.
        let stored = self.values.iter().filter(|(_, _, stored)| *stored);
        values::batch(label, values::by_table("kerning.deletePairs", stored.map(one)))
    }
}

/// A partner while its pairs are gathered: the pairs by their sides, the one read first first, and whether each is that of
/// the whole group.
struct Gathered {
    pair: Pair,
    entries: HashMap<(Stored, Stored), (Entry, bool)>,
}

/// The glyph a group goes by.
pub(super) fn lead_of(index: &KernIndex, side: GroupSide, group: &str) -> Option<Arc<str>> {
    index.members(side, group).find(|name| *name == group).or_else(|| index.members(side, group).next()).map(Arc::from)
}

/// What `group` of the side `side` is kerned with at the weight of `view`, the largest value first and those without one at
/// the end. Pairs with glyphs or groups the font does not have are left out.
pub(super) fn read(view: &View, side: Side, group: &Group) -> Vec<Partner> {
    let (Some(index), Some(weight), Some(lead)) = (&view.doc.kerning, view.weight(), group.lead()) else { return Vec::new() };
    let (own, across) = (group_side(side), group_side(side.other()));
    let members: HashSet<&str> = group.members.iter().map(|name| &**name).collect();
    let masters: Vec<&str> = weight.sources().collect();
    let paper = |other: &Arc<str>, member: &Arc<str>| match side {
        Side::Left => (Arc::clone(other), Arc::clone(member)),
        Side::Right => (Arc::clone(member), Arc::clone(other)),
    };
    let mut found: HashMap<Key, Gathered> = HashMap::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let first = facing(direction, Position::First) == own;
        for (nth, master) in masters.iter().enumerate() {
            let Ok(table) = index.table(direction, master) else { continue };
            for (a, b, value) in table.pairs() {
                let (a, b) = (Stored::from_stored(a), Stored::from_stored(b));
                let (this, other) = if first { (&a, &b) } else { (&b, &a) };
                let member = match this {
                    Stored::Group(name) if *name == group.name => Arc::clone(lead),
                    Stored::Glyph(name) if members.contains(name.as_str()) => Arc::from(name.as_str()),
                    _ => continue,
                };
                let of = match other {
                    Stored::Group(name) => Some(name.as_str()),
                    Stored::Glyph(name) => index.group(name, across),
                };
                let other_lead = match (of, other) {
                    (Some(of), _) => lead_of(index, across, of),
                    (None, Stored::Glyph(name)) => view.doc.font.glyph(name).map(|glyph| Arc::from(glyph.name.as_str())),
                    (None, Stored::Group(_)) => None,
                };
                let Some(other_lead) = other_lead else { continue };
                let shown = match other {
                    Stored::Glyph(name) => Arc::from(name.as_str()),
                    Stored::Group(_) => Arc::clone(&other_lead),
                };
                let whole = this.is_group() && (other.is_group() || of.is_none());
                let key = (direction, of.map_or_else(|| other.command(), |of| format!("@{of}")));
                let gathered = found.entry(key).or_insert_with(|| Gathered { pair: paper(&other_lead, lead), entries: HashMap::new() });
                let (entry, _) = gathered.entries.entry((a.clone(), b.clone())).or_insert_with(|| {
                    let (left, right) = (a.command(), b.command());
                    let values = masters.iter().map(|master| (master.to_string(), 0.0, false)).collect();
                    (Entry { pair: paper(&shown, &member), value: 0.0, direction, left, right, values }, whole)
                });
                if let Some(slot) = entry.values.get_mut(nth) {
                    (slot.1, slot.2) = (value, true);
                }
            }
        }
    }
    let place = |name: &Arc<str>| view.doc.order.at.get(name).copied().unwrap_or(usize::MAX);
    let mut out: Vec<Partner> = Vec::with_capacity(found.len());
    for (key, Gathered { pair, entries }) in found {
        let (mut whole, mut exceptions) = (None, Vec::new());
        for ((first, second), (mut entry, is_whole)) in entries {
            for (master, value, stored) in &mut entry.values {
                if !*stored {
                    *value = index.table(entry.direction, master).ok().and_then(|table| table.value(&first, &second)).unwrap_or(0.0);
                }
            }
            let of = |master: &str| entry.values.iter().find(|(id, _, _)| id == master).map_or(0.0, |(_, value, _)| *value);
            entry.value = whole_units(view, weight.blended(of));
            if is_whole {
                whole = Some(entry);
            } else {
                exceptions.push(entry);
            }
        }
        exceptions
            .sort_by_cached_key(|one| (place(values::letter(&one.pair, side.other())), place(values::letter(&one.pair, side)), one.left.clone()));
        out.push(Partner { key, pair, whole, exceptions });
    }
    let rank = |partner: &Partner| partner.whole.as_ref().map(|whole| whole.value.abs());
    out.sort_by(|a, b| {
        let by_value = match (rank(a), rank(b)) {
            (Some(a), Some(b)) => b.total_cmp(&a),
            (a, b) => b.is_some().cmp(&a.is_some()),
        };
        by_value.then_with(|| (place(a.glyph(side)), &a.key).cmp(&(place(b.glyph(side)), &b.key)))
    });
    out
}

/// The partners, and the kerning, the weight and the group they were read for.
struct Kept {
    index: Arc<KernIndex>,
    weight: WeightKey,
    side: Side,
    group: String,
    list: Rc<Vec<Partner>>,
}

/// What the part keeps from pass to pass.
#[derive(Default)]
pub(super) struct State {
    kept: Option<Kept>,
    /// The partner whose exceptions show.
    open: Option<Key>,
}

impl State {
    /// The partners of `group`. While a value is dragged they stay as they were.
    fn list(&mut self, view: &View, side: Side, group: &Group, changing: bool) -> Rc<Vec<Partner>> {
        let Some(index) = &view.doc.kerning else { return Rc::default() };
        if let Some(kept) = &self.kept
            && (kept.side, kept.group.as_str()) == (side, group.name.as_str())
            && (Arc::ptr_eq(&kept.index, index) || changing)
            && kept.weight == view.key()
        {
            return Rc::clone(&kept.list);
        }
        let list = Rc::new(read(view, side, group));
        self.kept = Some(Kept { index: Arc::clone(index), weight: view.key(), side, group: group.name.clone(), list: Rc::clone(&list) });
        list
    }
}

/// What was done in a row.
enum Did<'a> {
    /// Its exceptions are to show, or no longer.
    Fold(&'a Key),
    Value(&'a Entry, Turn<f64>),
    Delete(&'a Entry),
    /// A line with the group beside this glyph.
    Line(&'a Arc<str>),
}

/// Draws the part over the whole room of `ui`. `page` has the group and the side; [`Act::Line`] adds a line beside a glyph.
pub(super) fn show(page: &mut Page, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
    let view = cx.view.clone();
    let group = page.group(all)?;
    let side = page.side;
    let list = page.pairs.list(&view, side, group, cx.changing());
    let look = &Look::of(ui);
    if list.is_empty() {
        let at = ui.max_rect().min + vec2(part::DIALOG_SIDE, part::DIALOG_SIDE);
        let way = Way::of(ui.max_rect());
        say(ui, way.pos(at), way.anchor(Align2::LEFT_TOP), words.no_pairs.as_str(), font(part::TEXT), look.quiet);
        return None;
    }
    let mut rows: Vec<(&Partner, Option<&Entry>)> = Vec::with_capacity(list.len());
    for partner in list.iter() {
        rows.push((partner, None));
        if page.pairs.open.as_ref() == Some(&partner.key) {
            rows.extend(partner.exceptions.iter().map(|one| (partner, Some(one))));
        }
    }
    let [high, low] = HIGH;
    let height = |one: &Option<&Entry>| if one.is_some() { low } else { high };
    let kern = Env::of(ui).words::<KernToolWords>();
    let row = Rows { view: &view, ink: cx.ink, side, off: locked(&view).is_some(), open: page.pairs.open.as_ref(), words, kern: &kern };
    let mut did = None;
    kit::bare_scroll(ui);
    let scroll = ScrollArea::vertical().id_salt(("kerning group pairs", side == Side::Left, &group.name)).auto_shrink([false, false]);
    scroll.show_viewport(ui, |ui, seen| {
        let room = ui.max_rect();
        ui.set_height(rows.iter().map(|(_, one)| height(one)).sum());
        let mut top = 0.0;
        for (partner, one) in &rows {
            let bottom = top + height(one);
            if bottom >= seen.top() && top <= seen.bottom() {
                let rect = Rect::from_min_max(room.min + vec2(0.0, top), pos2(room.right(), room.top() + bottom));
                let spelled = one.map(|one| (&one.left, &one.right));
                let done = ui.push_id(("pair", &partner.key, spelled), |ui| row.show(ui, rect, partner, *one)).inner;
                did = done.or(did.take());
            }
            top = bottom;
        }
    });
    match did? {
        Did::Fold(key) => {
            page.pairs.open = if page.pairs.open.as_ref() == Some(key) { None } else { Some(key.clone()) };
            None
        }
        Did::Value(one, turn) => {
            let label = step_name(KernToolWords::english().kern_of.as_str(), "pair", &called(&view, &one.pair));
            follow(cx, &label, turn, |to| one.set(to, &label));
            None
        }
        Did::Delete(one) => {
            cx.edit(one.delete(KernToolWords::english().delete_exception.as_str()));
            None
        }
        Did::Line(glyph) => Some(Act::Line(Some(Arc::clone(glyph)))),
    }
}

/// What all rows are drawn with.
struct Rows<'a> {
    view: &'a View,
    ink: &'a Ink,
    side: Side,
    /// The kerning of the weight is that of another one.
    off: bool,
    open: Option<&'a Key>,
    words: &'a GroupWords,
    kern: &'a KernToolWords,
}

impl Rows<'_> {
    /// The row of `partner`, or that of its exception `one`, in `rect`.
    fn show<'p>(&self, ui: &mut Ui, rect: Rect, partner: &'p Partner, one: Option<&'p Entry>) -> Option<Did<'p>> {
        let look = &Look::of(ui);
        if one.is_some() {
            ui.painter().rect_filled(rect, 0.0, look.band);
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
        let (way, middle) = (Way::of(rect), rect.center().y);
        let button = |left: f32| Rect::from_min_size(pos2(left, middle - part::row_icon() / 2.0), vec2(part::row_icon(), part::row_icon()));
        let over = ui.rect_contains_pointer(rect);
        let mut did = None;

        let fold = button(rect.left() + part::XS);
        if one.is_none() && !partner.exceptions.is_empty() {
            let open = self.open == Some(&partner.key);
            let (icon, name) = if open { (Icon::Down, &self.words.hide_exceptions) } else { (Icon::Fold, &self.words.show_exceptions) };
            if IconButton::new(icon, name.as_str()).show(ui, way.rect(fold)).clicked() {
                did = Some(Did::Fold(&partner.key));
            }
        }
        let [large, small] = LETTERS;
        let letters = Rect::from_min_max(pos2(fold.right() + GAP, rect.top()), pos2(fold.right() + GAP + PAIR, rect.bottom()));
        let (pair, high) = one.map_or((&partner.pair, large), |one| (&one.pair, small));
        draw_pair(ui, self.view, self.ink, pair, (way.rect(letters), high, true), look.ink);

        let last = button(rect.right() - GAP - part::row_icon());
        if over {
            match one {
                Some(one) => {
                    if IconButton::new(Icon::Trash, self.kern.delete_exception.as_str()).off(self.off).show(ui, way.rect(last)).clicked() {
                        did = Some(Did::Delete(one));
                    }
                }
                None => {
                    if IconButton::new(Icon::LineAdd, self.words.add_line.as_str()).show(ui, way.rect(last)).clicked() {
                        did = Some(Did::Line(partner.glyph(self.side)));
                    }
                }
            }
        }
        let value = Rect::from_min_size(pos2(last.left() - GAP - VALUE, middle - part::field() / 2.0), vec2(VALUE, part::field()));
        match one.or(partner.whole.as_ref()) {
            Some(entry) => {
                let number = Number::new(self.kern.kerning.as_str(), Some(entry.value)).range(-LARGEST..=LARGEST).decimals(0).off(self.off);
                if let Some(turn) = number.show(ui, way.rect(value)) {
                    did = Some(Did::Value(entry, turn));
                }
            }
            None => {
                say(ui, way.pos(value.center()), Align2::CENTER_CENTER, MIXED, font(part::TEXT), look.quiet);
            }
        }
        let count = Rect::from_min_max(pos2(value.left() - GAP - COUNT, rect.top()), pos2(value.left() - GAP, rect.bottom()));
        if one.is_none() && !partner.exceptions.is_empty() {
            let at = Rect::from_min_size(pos2(count.left(), middle - size::icon() / 2.0), vec2(size::icon(), size::icon()));
            icon::paint(ui.painter(), way.rect(at), Icon::Exception, size::icon(), look.quiet);
            let text = Tongue::of(ui).count(partner.exceptions.len());
            let (from, start) = (way.pos(pos2(at.right() + part::XS, middle)), way.anchor(Align2::LEFT_CENTER));
            say(ui, from, start, &text, font(part::TEXT), look.quiet);
            kit::tip(ui, "exceptions", way.rect(count), self.kern.exceptions.as_str());
        }
        let from = letters.right() + GAP;
        let room = Rect::from_min_max(pos2(from, rect.top()), pos2((count.left() - GAP).max(from), rect.bottom()));
        let room = way.rect(room);
        match one {
            Some(one) => {
                let name = format!("{} {}", one.pair.0, one.pair.1);
                lay_line(ui, room.left_center(), &name, font(part::TITLE), look.quiet, room.width());
            }
            None => draw_row(ui, self.view, self.ink, self.others(partner).iter().map(String::as_str), room),
        }
        did
    }

    /// The other glyphs of the group of `partner`.
    fn others(&self, partner: &Partner) -> Vec<String> {
        let group = partner.key.1.strip_prefix('@');
        group.map(|group| others_of(self.view, group_side(self.side.other()), group, partner.glyph(self.side))).unwrap_or_default()
    }
}

/// The glyphs of a group beside `lead`, for its row.
pub(super) fn others_of(view: &View, side: GroupSide, group: &str, lead: &str) -> Vec<String> {
    let Some(index) = &view.doc.kerning else { return Vec::new() };
    index.members(side, group).filter(|name| *name != lead).take(NAMED).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;
    use crate::places::shared::doc::Doc;
    use crate::places::testing;

    /// Medium lies halfway between two drawings, and a pair that only Light keeps is changed there. In Bold the change
    /// starts from what the pair itself has: the group from 0 or its own value, whatever its glyphs have alone, and an
    /// exception from what applied to its glyphs before.
    #[test]
    fn between_two_drawings_a_change_starts_from_the_value_the_pair_itself_has() {
        const LIGHT: f64 = -40.0;
        const BY: f64 = -10.0;
        // The changed pair, what Bold has, and what the pair starts from there.
        type Pairs = &'static [(&'static str, &'static str, f64)];
        let cases: [((&str, &str), Pairs, f64); 11] = [
            (("@n", "@o"), &[], 0.0),
            (("@n", "@o"), &[("n", "o", -90.0)], 0.0),
            (("@n", "@o"), &[("n", "@o", -70.0)], 0.0),
            (("@n", "@o"), &[("@n", "o", -60.0)], 0.0),
            (("@n", "@o"), &[("@n", "@o", 0.0), ("n", "o", -90.0)], 0.0),
            (("@n", "@o"), &[("@n", "@o", -25.0), ("n", "@o", -70.0), ("n", "o", -90.0)], -25.0),
            // An exception of one side is that of the whole group at the other.
            (("n", "@o"), &[("n", "o", -90.0), ("@n", "o", -60.0)], 0.0),
            (("n", "@o"), &[("n", "o", -90.0), ("@n", "@o", -25.0)], -25.0),
            (("@n", "o"), &[("n", "o", -90.0), ("@n", "@o", -25.0)], -25.0),
            (("n", "o"), &[("n", "@o", -70.0), ("@n", "o", -60.0), ("@n", "@o", -25.0)], -70.0),
            (("n", "o"), &[("@n", "o", -60.0), ("@n", "@o", -25.0)], -60.0),
        ];
        for direction in [Direction::Ltr, Direction::Rtl] {
            for ((left, right), bold, from) in cases {
                let what = format!("{left} {right} {} beside {bold:?}", direction.name());
                let mut s = testing::font();
                let masters = testing::masters(&s);
                let [light, heavy] = masters.as_slice() else { panic!("two drawings") };
                for command in ["kerning.setRightGroup", "kerning.setLeftGroup"] {
                    s.execute(command, &json!({ "glyphs": ["n", "h"], "group": "n" })).unwrap();
                    s.execute(command, &json!({ "glyphs": ["o", "H"], "group": "o" })).unwrap();
                }
                let pairs = bold.iter().map(|pair| (heavy, *pair)).chain([(light, (left, right, LIGHT))]);
                for (master, (left, right, value)) in pairs {
                    let params = json!({ "left": left, "right": right, "value": value, "master": master, "direction": direction.name() });
                    s.execute("kerning.setPair", &params).unwrap();
                }

                let doc = Doc::read(&mut s, None).unwrap();
                let weight = doc.weights.iter().position(|w| w.drawn.is_none()).unwrap();
                let view = View { doc, weight, store: Rc::default() };
                assert_eq!(view.weight().unwrap().sources().count(), 2, "{what}");
                let group = Group { name: "n".into(), members: vec!["n".into(), "h".into()] };
                // The group is read first, so it faces the gap with its left side where one reads to the left.
                let side = if direction == Direction::Rtl { Side::Left } else { Side::Right };
                let partners = read(&view, side, &group);
                let mut entries = partners.iter().flat_map(|partner| partner.whole.iter().chain(&partner.exceptions));
                let entry = entries.find(|entry| (entry.left.as_str(), entry.right.as_str()) == (left, right)).unwrap();
                assert!((entry.value - (LIGHT + from) / 2.0).abs() < 0.51, "{what}: the number is {}", entry.value);

                let command = entry.set(entry.value + BY, "Kern");
                s.execute(&command.id, &command.params).unwrap();
                let index = KernIndex::new(s.font().unwrap());
                let has = |master: &str, left: &str, right: &str| {
                    let table = index.table(direction, master).unwrap();
                    let mut pairs = table.pairs();
                    let spelled = |stored: &str| Stored::from_stored(stored).command();
                    pairs.find(|(a, b, _)| spelled(a) == left && spelled(b) == right).map(|(_, _, value)| value)
                };
                assert_eq!((has(light, left, right), has(heavy, left, right)), (Some(LIGHT + BY), Some(from + BY)), "{what}");
                for (a, b, value) in bold.iter().filter(|(a, b, _)| (*a, *b) != (left, right)) {
                    assert_eq!(has(heavy, a, b), Some(*value), "{what}: {a} {b} stays");
                }
            }
        }
    }
}
