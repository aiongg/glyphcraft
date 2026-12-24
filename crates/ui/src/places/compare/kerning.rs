//! The pairs whose kerning differs, the largest differences first, and the one that is held. A side that is a group
//! shows by its first letter.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Color32, Layout, Painter, Rect, Ui, pos2, vec2};
use glyphcraft_engine::other_font::regrouped;
use glyphcraft_model::{Font, side_group};
use glyphcraft_spacing::kerning::{Position, Side, facing, members};
use serde_json::json;

use super::found::{Dir, Pair};
use super::grid::link;
use super::{Answer, Compare, CompareWords, Wish, key_of};
use crate::places::kit::{self, number, press_on, say};
use crate::places::release::parts::{line, main_button, note};
use crate::places::shared::store::{Drawn, View};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// A row of the list, and its letters, in points per em.
const ROW: f32 = 56.0;
const LETTERS: f32 = 34.0;
/// The room over the rows.
const TOP: f32 = 34.0;
/// The size of the held pair in the pane, and its room.
const LARGE: f32 = 64.0;
const LARGE_ROOM: f32 = 110.0;
/// Most letters named after a group.
const NAMED: usize = 12;

/// What a side of a pair shows by.
struct Shown {
    here: Option<Arc<str>>,
    there: Option<Arc<str>>,
    /// The letters it stands for in this font.
    count: usize,
    /// The letters that get their group back with the pair.
    back: Vec<Arc<str>>,
}

/// What sides show by, looked up once for each answer.
#[derive(Default)]
pub struct Sides {
    kept: RefCell<HashMap<(Dir, Position, String), Rc<Shown>>>,
}

impl Sides {
    pub fn clear(&mut self) {
        self.kept.get_mut().clear();
    }

    fn of(&self, answer: &Answer, pair: &Pair, position: Position) -> Rc<Shown> {
        let side = at(pair, position);
        let key = (pair.dir, position, side.to_string());
        if let Some(shown) = self.kept.borrow().get(&key) {
            return Rc::clone(shown);
        }
        let (now, then) = (&answer.of.font, &answer.other.doc.font);
        let shown = Rc::new(match Side::from_stored(side) {
            Side::Glyph(name) => {
                let of = |font: &Font| font.glyph(&name).map(|g| Arc::from(g.name.as_str()));
                Shown { count: usize::from(now.glyph(&name).is_some()), here: of(now), there: of(then), back: Vec::new() }
            }
            Side::Group(group) => {
                let facing = facing(pair.dir.direction(), position);
                let (here, there) = (members(now, facing, &group), members(then, facing, &group));
                let back = regrouped(now, then, facing, &group, |name| answer.name_here(name));
                Shown {
                    count: here.len(),
                    here: here.first().map(|n| Arc::from(*n)),
                    there: there.first().map(|n| Arc::from(*n)),
                    back: back.iter().map(|n| Arc::from(n.as_str())).collect(),
                }
            }
        });
        self.kept.borrow_mut().insert(key, Rc::clone(&shown));
        shown
    }
}

/// The first or the second side of `pair`, as it is spelled there.
fn at(pair: &Pair, position: Position) -> &str {
    match position {
        Position::First => &pair.first,
        Position::Second => &pair.second,
    }
}

/// The value `pair` has at the drawing `master` of `font`.
fn drawn_value(font: &Font, pair: &Pair, master: &str) -> Option<f64> {
    // Groups by any spelling, as this runs for every pair that shows.
    let is = |raw: &str, side: &str| match (side_group(raw), side_group(side)) {
        (None, None) => raw == side,
        (a, b) => a == b,
    };
    let firsts = pair.dir.table(font).0.iter().filter(|m| m.master == master).flat_map(|m| &m.firsts);
    let mut found = firsts.filter(|f| is(&f.first, &pair.first)).flat_map(|f| &f.seconds);
    found.find(|(second, _)| is(second, &pair.second)).map(|(_, value)| *value)
}

/// A number with its sign; a kerning of nothing has none.
pub(super) fn signed(value: f64) -> String {
    if value > 0.0 { format!("+{}", number(value)) } else { number(value) }
}

/// The value of `pair` at a weight of `font`; `None` when no drawing it is made of has one.
fn value(font: &Font, pair: &Pair, weight: &Weight) -> Option<f64> {
    let mut sum = None;
    for (master, part) in &weight.blend {
        if let Some(v) = drawn_value(font, pair, master) {
            sum = Some(sum.unwrap_or(0.0) + v * part);
        }
    }
    sum
}

/// Two letters as they stand from left to right, and the kerning between them.
struct Kerned {
    left: Option<Rc<Drawn>>,
    right: Option<Rc<Drawn>>,
    kern: f64,
}

impl Kerned {
    /// The letters of a pair in the order they stand in: read from right to left, the first one stands at the right.
    fn of(pair: &Pair, first: Option<Rc<Drawn>>, second: Option<Rc<Drawn>>, value: Option<f64>) -> Kerned {
        match pair.dir {
            Dir::Ltr => Kerned { left: first, right: second, kern: value.unwrap_or(0.0) },
            Dir::Rtl => Kerned { left: second, right: first, kern: value.unwrap_or(0.0) },
            // Letters one under the other are only named here, not set.
            Dir::Vertical => Kerned { left: first, right: second, kern: 0.0 },
        }
    }

    fn draw(&self, painter: &Painter, cx: &PlaceCx<'_>, middle: egui::Pos2, scale: f32, colour: Color32) {
        let wide = |letter: &Option<Rc<Drawn>>| letter.as_ref().map_or(0.0, |l| l.width);
        let whole = wide(&self.left) + self.kern + wide(&self.right);
        let start = middle.x - whole as f32 * scale / 2.0;
        if let Some(letter) = &self.left {
            cx.ink.letter(painter, letter, pos2(start, middle.y), scale, colour);
        }
        if let Some(letter) = &self.right {
            let x = start + (wide(&self.left) + self.kern) as f32 * scale;
            cx.ink.letter(painter, letter, pos2(x, middle.y), scale, colour);
        }
    }
}

impl Compare {
    /// The pair as it is in the other font and in this one, at the weight of `view`, with its values.
    fn both_pairs(&self, answer: &Answer, view: &View, pair: &Pair) -> [(Kerned, Option<f64>); 2] {
        let (first, second) = (self.sides.of(answer, pair, Position::First), self.sides.of(answer, pair, Position::Second));
        let weight = view.weight();
        let there = weight.and_then(|w| answer.other.weight(w, &answer.found.masters));
        let then = {
            let letter = |side: &Shown| side.there.as_deref().zip(there.as_ref()).map(|(name, w)| answer.other.letter(w, name));
            let v = there.as_ref().and_then(|w| value(&answer.other.doc.font, pair, w));
            (Kerned::of(pair, letter(&first), letter(&second), v), v)
        };
        let now = {
            let letter = |side: &Shown| side.here.as_deref().map(|name| view.get(name));
            let v = weight.and_then(|w| value(&view.doc.font, pair, w));
            (Kerned::of(pair, letter(&first), letter(&second), v), v)
        };
        [then, now]
    }

    /// What a side is called: its letter, or a letter of its group and how many more that has.
    fn side_name(&self, answer: &Answer, cx: &PlaceCx<'_>, pair: &Pair, position: Position, words: &CompareWords) -> String {
        let shown = self.sides.of(answer, pair, position);
        let call = |name: &Arc<str>| cx.view.doc.show(name);
        match (Side::from_stored(at(pair, position)), &shown.here) {
            (Side::Glyph(name), _) => cx.view.doc.show(&name),
            (Side::Group(_), Some(letter)) if shown.count == 1 => call(letter),
            (Side::Group(_), Some(letter)) => {
                words.group_of.fill(&[("letter", call(letter).as_str()), ("n", (shown.count - 1).to_string().as_str())])
            }
            (Side::Group(group), None) => words.empty_group.fill(&[("name", group.as_str())]),
        }
    }

    /// The letters of the held pair in the row of weights, from left to right.
    pub(super) fn pair_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let held = self.answer.as_ref().and_then(|a| Some((a, a.found.pairs.get(self.pair)?)));
        let Some((answer, pair)) = held else { return vec![Arc::clone(&cx.focus.glyph)] };
        let (first, second) = (self.sides.of(answer, pair, Position::First), self.sides.of(answer, pair, Position::Second));
        let mut out: Vec<Arc<str>> = [&first.here, &second.here].into_iter().flatten().cloned().collect();
        if pair.dir == Dir::Rtl {
            out.reverse();
        }
        out
    }

    /// What the row of weights says of the held pair: its values then and now.
    pub(super) fn pair_note(&self, view: &View, _: &PlaceCx<'_>) -> String {
        let Some(answer) = &self.answer else { return String::new() };
        let Some((pair, weight)) = answer.found.pairs.get(self.pair).zip(view.weight()) else { return String::new() };
        let then = answer.other.weight(weight, &answer.found.masters).map(|w| value(&answer.other.doc.font, pair, &w));
        let now = value(&view.doc.font, pair, weight);
        let show = |v: Option<f64>| v.map_or("–".to_string(), |v| signed(v.round()));
        let Some(then) = then else { return show(now) };
        if then == now { show(now) } else { format!("{} \u{2192} {}", show(then), show(now)) }
    }

    pub(super) fn kerning_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, room: Rect, words: &CompareWords) {
        let look = Look::of(ui);
        let reveal = std::mem::take(&mut self.reveal);
        let ready = self.fresh(cx);
        let (then_name, now_name) = self.sides(words);
        let Some(answer) = &self.answer else { return };
        let pairs = &answer.found.pairs;
        if pairs.is_empty() {
            say(ui, room.center(), Align2::CENTER_CENTER, words.same_pairs.as_str(), font(size::TITLE), look.quiet);
            return;
        }
        // The columns: the names, the pair in both fonts, and the values.
        let inside = room.shrink2(vec2(gap::XL, 0.0));
        let column = inside.width() / 4.0;
        let middle = |i: usize| inside.left() + (i as f32 + 0.5) * column;
        let y = room.top() + TOP / 2.0;
        let mut all = false;
        let mut x = inside.left();
        if answer.found.pair_count > pairs.len() {
            let text = words.listed.fill(&[("n", pairs.len().to_string().as_str())]);
            x = say(ui, pos2(x, y), Align2::LEFT_CENTER, &text, font(size::SMALL), look.quiet).right() + gap::L;
        }
        // A pair of a letter the font lacks comes only with that letter, so these are not among all.
        let lacking = pairs.iter().filter(|p| p.lacks).count();
        let takeable = pairs.len() - lacking;
        if takeable > 1 {
            let template = if answer.of.with.kin() { &words.back_many } else { &words.take_many };
            let text = template.fill(&[("n", takeable.to_string().as_str())]);
            let link = link(ui, pos2(x, y), &text, words.kerning.as_str(), ready);
            all = link.clicked();
            x = link.rect.right() + gap::L;
        }
        if lacking > 0 {
            let text = words.lacking.fill(&[("n", lacking.to_string().as_str())]);
            kit::lay_line(ui, pos2(x, y), &text, font(size::SMALL), look.quiet, (middle(2) - column / 2.0 - x).max(0.0));
        }
        for (i, name) in [(2, then_name), (3, now_name)] {
            say(ui, pos2(middle(i), y), Align2::CENTER_CENTER, name, font(size::SMALL), look.quiet);
        }
        let list = Rect::from_min_max(pos2(room.left(), room.top() + TOP), room.max);
        let scale = LETTERS / cx.view.em() as f32;
        let (mut hold, mut open) = (None, false);
        kit::part(ui, list, "compare.pairs", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("pairs").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
                let origin = ui.max_rect().min;
                ui.set_height(pairs.len() as f32 * ROW + gap::L);
                let held = self.pair as f32 * ROW;
                if reveal && (held < seen.top() || held + ROW > seen.bottom()) {
                    let rect = Rect::from_min_size(origin + vec2(0.0, held), vec2(1.0, ROW));
                    ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                }
                let first = (seen.top() / ROW).floor().max(0.0) as usize;
                let count = (seen.height() / ROW).ceil().max(1.0) as usize + 1;
                for (i, pair) in pairs.iter().enumerate().skip(first).take(count) {
                    let rect = Rect::from_min_size(pos2(room.left() + gap::S, origin.y + i as f32 * ROW), vec2(room.width() - 2.0 * gap::S, ROW));
                    let on = i == self.pair;
                    let called = |position: Position| self.side_name(answer, cx, pair, position, words);
                    let name = format!("{}  {}", called(Position::First), called(Position::Second));
                    let response = press_on(ui, rect, ui.scope_id().with(("pair", i)), &name, true, on);
                    if on || response.hovered() {
                        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                    }
                    let colour = if on { look.hold } else { look.text };
                    kit::lay_line(ui, pos2(inside.left(), rect.center().y), &name, font(size::TEXT), colour, 2.0 * column - gap::M);
                    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
                    for (at, (kerned, value)) in [2, 3].into_iter().zip(self.both_pairs(answer, &cx.view, pair)) {
                        let x = middle(at);
                        kerned.draw(&painter, cx, pos2(x - column * 0.14, rect.center().y + LETTERS * 0.3), scale, look.ink);
                        let text = value.map_or_else(|| words.no_value.as_str().to_string(), |v| signed(v.round()));
                        let right = pos2(x + column * 0.44, rect.center().y);
                        say(ui, right, Align2::RIGHT_CENTER, &text, font(size::TEXT), if value.is_some() { look.text } else { look.quiet });
                    }
                    if response.clicked() || response.double_clicked() {
                        hold = Some(i);
                        open = response.double_clicked();
                    }
                }
            });
        });
        let asked = all.then(|| Wish::Pairs { pairs: pairs.iter().filter(|p| !p.lacks).map(key_of).collect(), only: None });
        self.wishes.extend(asked);
        if let Some(i) = hold {
            self.hold_pair(i);
        }
        if open {
            self.open_in_kern(cx);
        }
    }

    /// The held pair in the right pane.
    pub(super) fn about_pair(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<CompareWords>();
        let look = Look::of(ui);
        let drawn = Compare::drawn_here(cx);
        let (then_name, now_name) = self.sides(&words);
        let Some(answer) = &self.answer else { return };
        let Some(pair) = answer.found.pairs.get(self.pair) else { return };
        let (mut take, mut only, mut open) = (false, None, false);
        let both = self.both_pairs(answer, &cx.view, pair);
        inset(ui, gap::L, |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), LARGE_ROOM)).1;
            let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
            for ((kerned, _), (part, name)) in both.iter().zip([(0.25, then_name), (0.75, now_name)]) {
                let x = rect.left() + rect.width() * part;
                let wide = [&kerned.left, &kerned.right].into_iter().flatten().map(|l| l.width).sum::<f64>().max(1.0) as f32;
                let scale = (LARGE / cx.view.em() as f32).min((rect.width() / 2.0 - gap::S).max(1.0) / wide);
                kerned.draw(&painter, cx, pos2(x, rect.top() + LARGE + gap::S), scale, look.ink);
                say(ui, pos2(x, rect.bottom() - 6.0), Align2::CENTER_CENTER, name, font(size::CAPTION), look.quiet);
            }
            for position in [Position::First, Position::Second] {
                let rect = ui.allocate_space(vec2(ui.available_width(), 22.0)).1;
                let name = self.side_name(answer, cx, pair, position, &words);
                kit::lay_line(ui, rect.left_center(), &name, bold(size::TEXT), look.text, rect.width());
            }
            ui.add_space(gap::M);
            let title = if answer.of.with.kin() { words.go_back.as_str() } else { words.take_shape.as_str() };
            take = main_button(ui, title, true).on_hover_text("T").clicked();
            // At one drawing alone, when the pair differs there and elsewhere.
            if let Some((id, name)) = &drawn
                && pair.values.len() > 1
                && pair.values.iter().any(|v| v.master == *id)
            {
                ui.add_space(gap::S);
                let text = words.only.fill(&[("weight", name.as_str())]);
                if kit::button(ui, &text, true, true).clicked() {
                    only = Some(id.clone());
                }
            }
            for position in [Position::First, Position::Second] {
                let shown = self.sides.of(answer, pair, position);
                let back = &shown.back;
                if !back.is_empty() {
                    let mut names: Vec<String> = back.iter().take(NAMED).map(|n| cx.view.doc.show(n)).collect();
                    if back.len() > NAMED {
                        names.push("…".to_string());
                    }
                    ui.add_space(gap::S);
                    note(ui, &words.regroup.fill(&[("letters", names.join(" ").as_str())]));
                }
            }
        });
        cx.section(ui, "values", words.kerning.as_str(), None, false, |ui, cx| {
            let font = &cx.view.doc.font;
            let show = |v: Option<f64>| v.map_or_else(|| words.no_value.as_str().to_string(), signed);
            for (here, there) in &answer.found.masters {
                let Ok(master) = font.master(here) else { continue };
                let (then, now) = (drawn_value(&answer.other.doc.font, pair, there), drawn_value(font, pair, here));
                let text = if then == now { show(now) } else { format!("{} \u{2192} {}", show(then), show(now)) };
                line(ui, font.master_name(master), &text);
            }
            ui.add_space(gap::M);
            open = kit::button(ui, words.in_kern.as_str(), true, true).clicked();
        });
        if take || only.is_some() {
            self.take_pair(only);
        }
        if open {
            self.open_in_kern(cx);
        }
    }

    /// Opens the held pair in Edit with Kern on, by the letters its sides show by.
    pub(super) fn open_in_kern(&self, cx: &mut PlaceCx<'_>) {
        let Some(answer) = &self.answer else { return };
        let Some(pair) = answer.found.pairs.get(self.pair) else { return };
        let (first, second) = (self.sides.of(answer, pair, Position::First), self.sides.of(answer, pair, Position::Second));
        if let (Some(first), Some(second)) = (&first.here, &second.here) {
            cx.go(crate::places::edit::DEF.id, json!({ "tool": "kern", "pair": [&**first, &**second] }));
        }
    }
}
