//! The held pair in the panel Properties (card P20): its value, for each of its glyphs whether it is kerned with its group
//! or as an exception, the glyphs of the group, and the exceptions of the two groups.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Rect as Area;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Side as Stored};
use glyphcraft_textlayout::Item;
use serde_json::json;

use super::super::{Canvas, item};
use super::panel::draw_pair;
use super::reach::with;
use super::reading::reads;
use super::sheet::letters_of;
use super::values::{self, Alone, LARGEST, Pair};
use super::{Kern, KernToolWords, Target, drawings_beside, fill, has_value, locked, signed, value, whole_units};
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, HeadIcon, IconButton, Kind, Number, Row, RowTurn, Section, Segment, Slider, Strip, StripPick};
use crate::places::kit::{self, Icon, Way};
use crate::places::shared::line::Side;
use crate::places::shared::store::{View, WeightKey};
use crate::places::tokens::{Look, part};

/// How far the slider goes to both sides, in units; for a larger value it goes as many times as far as it takes.
const REACH: f64 = 300.0;
/// Most glyphs of a group that show until all are asked for.
const FOLDED: usize = 14;
/// Most glyphs of a group that show, and that get a pair in a new line.
const SHOWN: usize = 400;
/// The height the exceptions scroll in, and the width and the size of the letters of one.
const EXCEPTIONS: f32 = 112.0;
const PAIR: (f32, f32) = (44.0, 19.0);

/// A pair the font keeps for a glyph without its group.
pub(super) struct Exception {
    /// Its glyphs; a group stands there with the glyph of the held pair.
    pair: Pair,
    pub(super) value: f64,
    direction: Direction,
    /// As commands spell it.
    left: String,
    right: String,
}

/// The exceptions, and the kerning, the weight and the pair they were found for.
struct Found {
    index: Arc<KernIndex>,
    weight: WeightKey,
    pair: Pair,
    list: Vec<Exception>,
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    /// The groups of the first and of the second glyph that show all their glyphs.
    open: [Option<String>; 2],
    found: Option<Found>,
}

/// What was pressed under one of the two glyphs.
#[derive(Default)]
struct Pressed {
    alone: Option<bool>,
    pick: Option<StripPick>,
    icon: Option<&'static str>,
}

/// The width of a letter at the weight of `view`; while it is still being made there, that of the nearest master.
fn width(view: &View, name: &str) -> f64 {
    let near = if view.ready(name) { None } else { view.nearest(name) };
    near.unwrap_or_else(|| view.get(name)).width
}

/// The sides of the pair in the order one reads.
fn sides(view: &View, pair: &Pair) -> [Side; 2] {
    if super::to_left(view, pair) { [Side::Right, Side::Left] } else { [Side::Left, Side::Right] }
}

/// The exceptions of the groups of `pair` in the drawings the weight of `view` is made of. A drawing without the exception has
/// the value that applies in its place.
pub(super) fn find(view: &View, pair: &Pair) -> Vec<Exception> {
    let (Some(index), Some(weight), Some(reads)) = (&view.doc.kerning, view.weight(), reads(view, pair)) else { return Vec::new() };
    let [first_at, second_at] = sides(view, pair);
    let (first_group, second_group) = (values::group(index, pair, first_at), values::group(index, pair, second_at));
    // Whether what is stored on a side is the group there, a glyph of it, or the glyph itself.
    let belongs = |stored: &Stored, side: Side, group: Option<&str>| match (stored, group) {
        (Stored::Group(name), group) => Some(name.as_str()) == group,
        (Stored::Glyph(name), Some(group)) => index.group(name, values::group_side(side)) == Some(group),
        (Stored::Glyph(name), None) => name.as_str() == &**values::letter(pair, side),
    };
    let glyph = |stored: &Stored, side: Side| match stored {
        Stored::Glyph(name) => Arc::from(name.as_str()),
        Stored::Group(_) => Arc::clone(values::letter(pair, side)),
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for master in weight.sources() {
        let Ok(table) = index.table(reads.direction, master) else { continue };
        for (first, second, _) in table.pairs() {
            let (first, second) = (Stored::from_stored(first), Stored::from_stored(second));
            let alone = (first_group.is_some() && !first.is_group()) || (second_group.is_some() && !second.is_group());
            if !alone || !belongs(&first, first_at, first_group) || !belongs(&second, second_at, second_group) {
                continue;
            }
            if !seen.insert((first.clone(), second.clone())) {
                continue;
            }
            let of = |master: &str| index.table(reads.direction, master).ok().and_then(|table| table.value(&first, &second)).unwrap_or(0.0);
            let value = whole_units(view, weight.blended(of));
            let (a, b): (Arc<str>, Arc<str>) = (glyph(&first, first_at), glyph(&second, second_at));
            let pair = if first_at == Side::Left { (a, b) } else { (b, a) };
            out.push(Exception { pair, value, direction: reads.direction, left: first.command(), right: second.command() });
        }
    }
    let place = |name: &Arc<str>| view.doc.order.at.get(name).copied().unwrap_or(usize::MAX);
    out.sort_by_key(|e| (place(&e.pair.0), place(&e.pair.1), e.left.clone()));
    out
}

impl Kern {
    /// Shows the form; it draws nothing while no pair is held.
    pub fn form(&mut self, form: &mut Form, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        let Some(t) = self.target(canvas) else { return };
        let order = sides(&t.view, &t.pair);
        let off = reads(&t.view, &t.pair).is_none() || locked(&t.view).is_some();
        self.head(ui, order, &t, canvas, cx, &words);
        self.number(ui, off, &t, cx, &words);
        for (nth, side) in order.into_iter().enumerate() {
            let of = form.open.get_mut(nth);
            let pressed = Self::glyph_of(ui, (nth, side), of, off, &t, cx, &words);
            if pressed.alone.is_some() {
                self.toggle_only(side, canvas, cx, &words);
            }
            if let Some(StripPick::Glyph(name)) = pressed.pick {
                self.go_to(&with(&t.pair, side, &name), canvas, cx);
            }
            match pressed.icon {
                Some("line") => self.line_of_members(side, &t, canvas, cx, &words),
                Some(_) => {
                    // At the gap the left glyph has its right side.
                    self.show_groups(values::letter(&t.pair, side), side.other(), cx);
                }
                None => {}
            }
        }
        self.exceptions(form, ui, &t, canvas, cx, &words);
    }

    /// The pair, and the way to the one before and the one after it.
    fn head(&mut self, ui: &mut Ui, order: [Side; 2], t: &Target, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let [first, second] = order.map(|side| values::letter(&t.pair, side));
        let icons = vec![
            HeadIcon::new("previous", Icon::ChevronUp, words.previous_pair.as_str()).key("↑"),
            HeadIcon::new("next", Icon::Down, words.next_pair.as_str()).key("↓"),
        ];
        let ink = cx.ink;
        let paint = |ui: &Ui, rect: Rect| draw_pair(ui, &t.view, ink, &t.pair, (rect, part::STRIP_GLYPH, true), Look::of(ui).ink);
        match panel::what(ui, Kind::Paint(&paint), &format!("{first} {second}"), "", icons) {
            Some("previous") => self.walk(-1, canvas, cx),
            Some(_) => self.walk(1, canvas, cx),
            None => {}
        }
    }

    /// The value, on a slider and in a field.
    fn number(&mut self, ui: &mut Ui, off: bool, t: &Target, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let now = value(&t.view, &t.pair);
        // While it is dragged the ends of the slider stay where they are.
        let from = self.turning.as_ref().map_or(now, |turning| turning.from);
        let (turn, deletes) = Section::bare(ui, "pair.value", |ui| {
            let line = panel::one(ui);
            let side = part::slot();
            let slot = Rect::from_center_size(pos2(line.right() + part::OUT - side / 2.0, line.center().y), vec2(side, side));
            let field =
                Rect::from_min_max(pos2(slot.left() - part::XS - part::SLIDER_FIELD, line.top()), pos2(slot.left() - part::XS, line.bottom()));
            let track = Rect::from_min_max(line.min, pos2((field.left() - part::M).max(line.left()), line.bottom()));
            let [slot, field, track] = [slot, field, track].map(|at| Way::of(line).rect(at));
            let reach = REACH * (from.abs() / REACH).ceil().max(1.0);
            let number = Number::new(words.kerning.as_str(), Some(now)).key("← →").off(off);
            let slid = Slider::new(number.clone().range(-reach..=reach)).still().track(ui, track);
            let typed = number.range(-LARGEST..=LARGEST).key("=").show(ui, field);
            let trash = IconButton::new(Icon::Trash, words.delete.as_str()).key("Del").off(off || !has_value(&t.view, &t.pair));
            let deletes = trash.show(ui, slot).clicked();
            if let Some((text, name)) = drawings_beside(&t.view, words).filter(|_| !off) {
                kit::sign(ui, Icon::Bolder, &text, &name, Look::of(ui).quiet);
            }
            if let Some(from) = locked(&t.view) {
                kit::sign(ui, Icon::Lock, &from, &fill(words.locked.as_str(), "weight", &from), Look::of(ui).quiet);
            }
            (typed.or(slid), deletes)
        });
        if let Some(turn) = turn {
            self.turn_value(turn, &t.view, (&t.pair, std::slice::from_ref(&t.pair)), cx, words);
        }
        if deletes {
            self.delete_rows(std::slice::from_ref(&t.pair), false, cx, words);
        }
    }

    /// One of the two glyphs: with its group or as an exception, and the glyphs that kern as it does.
    fn glyph_of(
        ui: &mut Ui,
        (nth, side): (usize, Side),
        open: Option<&mut Option<String>>,
        off: bool,
        t: &Target,
        cx: &mut PlaceCx<'_>,
        words: &KernToolWords,
    ) -> Pressed {
        let (id, title) = if nth == 0 { ("pair.first", &words.first_glyph) } else { ("pair.second", &words.second_glyph) };
        let own = values::letter(&t.pair, side);
        let group = t.view.doc.kerning.as_ref().and_then(|index| values::group(index, &t.pair, side)).map(str::to_string);
        let alone = values::alone(&t.view, &t.pair).has(side);
        let all = letters_of(&t.view, &t.pair, side, Alone::default());
        let many = all.len();
        let mut names = if alone { vec![Arc::clone(own)] } else { all };
        let unfolded = open.as_ref().is_some_and(|open| open.is_some() && **open == group);
        let most = if names.len() > FOLDED && !unfolded { FOLDED - 1 } else { SHOWN };
        // The glyph of the pair is always among those that show.
        if let Some(at) = names.iter().position(|name| name == own).filter(|at| *at >= most) {
            let name = names.remove(at);
            names.insert(most - 1, name);
        }
        let mut pressed = Pressed::default();
        let icon = Section::new(id, title.as_str())
            .icon(HeadIcon::new("line", Icon::LineAdd, words.add_line.as_str()).off(group.is_none()))
            .icon(HeadIcon::new("groups", Icon::KernGroup, words.show_groups.as_str()))
            .show(ui, cx, |ui, cx| {
                let line = panel::one(ui);
                let (with, without) = if group.is_some() { (&words.group, &words.exception) } else { (&words.no_group, &words.glyph) };
                let off = off || group.is_none();
                let choices = [Segment::words(false, with.as_str()).off(off), Segment::words(true, without.as_str()).off(off)];
                pressed.alone = panel::segments(ui, line, Some(alone), &choices);
                if let Some(group) = &group {
                    let count = words.glyphs.text(many as u64, &cx.app.tongue.count(many));
                    panel::over_list(ui, group, &count);
                }
                pressed.pick = Strip::new(id, &names).on(Some(&**own)).wrap().most(most).show(ui, &t.view, cx.ink);
            });
        pressed.icon = icon;
        if pressed.pick == Some(StripPick::More)
            && let Some(open) = open
        {
            *open = group;
        }
        pressed
    }

    /// The exceptions of the two groups of the held pair.
    fn exceptions(&mut self, form: &mut Form, ui: &mut Ui, t: &Target, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let Some(index) = &t.view.doc.kerning else { return };
        let same = |found: &Found| found.pair == t.pair && found.weight == t.view.key() && (Arc::ptr_eq(&found.index, index) || self.changing());
        if !form.found.as_ref().is_some_and(same) {
            let list = find(&t.view, &t.pair);
            form.found = Some(Found { index: Arc::clone(index), weight: t.view.key(), pair: t.pair.clone(), list });
        }
        let Some(found) = &form.found else { return };
        let off = locked(&t.view).is_some();
        let mut turned: Option<(usize, RowTurn)> = None;
        let mut section = Section::new("pair.exceptions", words.exceptions.as_str()).empty(found.list.is_empty());
        if !found.list.is_empty() {
            section = section.count(found.list.len());
        }
        section.show(ui, cx, |ui, cx| {
            panel::long_list(ui, "pair.exceptions", EXCEPTIONS, found.list.len(), |ui, nth| {
                let Some(one) = found.list.get(nth) else { return };
                let ink = cx.ink;
                let paint = |ui: &Ui, rect: Rect| draw_pair(ui, &t.view, ink, &one.pair, (rect, PAIR.1, false), Look::of(ui).ink);
                let [first, second] = sides(&t.view, &one.pair).map(|side| values::letter(&one.pair, side));
                let (name, number) = (format!("{first} {second}"), signed(one.value));
                let trash = HeadIcon::new("delete", Icon::Trash, words.delete_exception.as_str()).off(off);
                let row = Row::new((&one.left, &one.right), &name).paint(PAIR.0, &paint).quiet(&number).icons(vec![trash]).on(one.pair == t.pair);
                if let Some(turn) = row.show(ui).1 {
                    turned = Some((nth, turn));
                }
            });
        });
        let Some((one, turn)) = turned.and_then(|(nth, turn)| Some((found.list.get(nth)?, turn))) else { return };
        if !matches!(turn, RowTurn::Icon(_)) {
            self.go_to(&one.pair, canvas, cx);
            return;
        }
        self.finish(cx);
        let gone = json!({ "left": one.left, "right": one.right });
        // Between two drawings only one of them may have it, and a pair that is not there is refused.
        let has = |master: &str| {
            let stored = |side: &str| Stored::from_stored(side).command();
            let table = index.table(one.direction, master);
            table.is_ok_and(|table| table.pairs().any(|(first, second, _)| stored(first) == one.left && stored(second) == one.right))
        };
        let weight = t.view.weight();
        let masters: Vec<String> = weight.into_iter().flat_map(|w| w.sources()).filter(|master| has(master)).map(str::to_string).collect();
        let gone = masters.into_iter().map(|master| (master, one.direction, gone.clone()));
        cx.edit(values::batch(KernToolWords::english().delete_exception.as_str(), values::by_table("kerning.deletePairs", gone)));
    }

    /// A new line with the held pair once for every glyph of the group at `side`, so that one sees the value at each.
    fn line_of_members(&mut self, side: Side, t: &Target, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let names = letters_of(&t.view, &t.pair, side, Alone::default());
        let pairs: Vec<Pair> = names.into_iter().take(SHOWN).map(|name| with(&t.pair, side, &name)).collect();
        self.line_of_pairs(&t.view, &pairs, canvas, cx, words);
    }

    /// A new text with `pairs` one after the other, each as it is read. It goes on in a new line where the canvas ends, so that
    /// every pair stands in view, and then has room for the values under each line.
    pub(super) fn line_of_pairs(&mut self, view: &View, pairs: &[Pair], canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        self.finish(cx);
        let doc = Rc::clone(&view.doc);
        canvas.keep(cx);
        let like = canvas.like(Vec::new(), cx);
        let there = cx.view_at(like.at());
        let room = canvas.line_room() * there.em() / f64::from(like.size);
        let mut items = Vec::with_capacity(3 * pairs.len().min(SHOWN));
        let (mut wide, mut breaks) = (0.0, false);
        let mut last: Option<&Arc<str>> = None;
        for pair in pairs.iter().take(SHOWN) {
            let [first, second] = sides(view, pair).map(|side| values::letter(pair, side));
            let between = last.map_or(0.0, |last| if super::to_left(view, pair) { there.kern(first, last) } else { there.kern(last, first) });
            let own = width(&there, first) + there.kern(&pair.0, &pair.1) + width(&there, second);
            if last.is_some() && wide + between + own > room {
                items.push(Item::LineBreak);
                (wide, breaks) = (own, true);
            } else {
                wide += between + own;
            }
            items.extend([first, second].map(|name| item(&doc, name)));
            last = Some(second);
        }
        let text = canvas.like(items, cx);
        let text = if breaks { text.with_numbers() } else { text };
        let font_step = super::super::font_step(cx);
        let Some(id) = canvas.stack.add(font_step, text, None) else {
            cx.say(words.no_line.as_str());
            return;
        };
        self.paired = Some((id, pairs.iter().take(SHOWN).cloned().collect()));
        canvas.lay(cx);
        if let Some(block) = canvas.laid.blocks.last() {
            canvas.reveal(Area::new(0.0, canvas.top_of(block), 0.0, block.bottom));
        }
    }
}
