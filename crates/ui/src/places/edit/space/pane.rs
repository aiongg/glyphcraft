//! The options bar: the sides and the width of the held letter, and how the tool works.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Id, Rect, StrokeKind, Ui, Vec2, pos2, vec2};

use super::super::Canvas;
use super::super::bar::{self, Pull};
use super::{Held, Space, SpaceToolWords, Typing, What, fill, held, side_of};
use crate::places::PlaceCx;
use crate::places::kit::panel::{IconButton, Number, Text};
use crate::places::kit::{self, Icon, Typed, number, press, say};
use crate::places::shared::line::Side;
use crate::places::shared::turned;
use crate::places::tokens::{Look, font, gap, size};

/// The widths of the fields in the options bar: for a number, and for a letter to stand between.
const NUMBER: f32 = 76.0;
const LETTER_FIELD: f32 = 32.0;
/// The size of the glyph between two fields, and the room it has: also for one without a width, and for a very wide one.
const BETWEEN: f32 = 20.0;
const LEAST: f32 = 8.0;
const MOST: f32 = 60.0;

/// The options bar: the sides and the width of the held letter, the letters it stands between, and what the canvas shows.
pub(super) fn options(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<SpaceToolWords>();
    let one = held(canvas).filter(|one| one.stands && !one.missing);
    let links = tool.links(cx);
    // The Control key, also on a Mac, where a shortcut's "Ctrl" reads as Command.
    let left_keys = if ui.ctx().os().is_mac() { "\u{2303}\u{2190}\u{2192}" } else { "Ctrl \u{2190} \u{2192}" };
    // The plain arrows move the chosen side.
    let keys = |side: Side, other: &'static str| if tool.side == side { "\u{2190} \u{2192}" } else { other };
    let (left_keys, right_keys) = (keys(Side::Left, left_keys), keys(Side::Right, ""));
    let mut fields = [
        (Typing::Side(Side::Left), Icon::SideLeft, words.left_bearing.as_str(), left_keys),
        (Typing::Width, Icon::Advance, words.advance.as_str(), ""),
        (Typing::Side(Side::Right), Icon::SideRight, words.right_bearing.as_str(), right_keys),
    ];
    // The bar fills from the right there, and the left side still stands at the left.
    if kit::way::from_right() {
        fields.reverse();
    }
    for (what, sign, name, key) in fields {
        let (now, reads) = match (&one, what) {
            (None, _) => (None, String::new()),
            (Some(one), Typing::Width) => (Some(one.drawn.width), Space::reads_width(cx, &links, one)),
            (Some(one), Typing::Side(side) | Typing::Level(side)) => (Some(side_of(&one.drawn, side)), Space::reads(cx, &links, one, side)),
        };
        // What it follows stands behind the number.
        let from = if reads.starts_with('=') { reads.as_str() } else { "" };
        let field = Number::new(name, now.map(f64::round)).key(key).icon(sign).from(from).off(one.is_none());
        let rect = bar::room(ui, NUMBER);
        let (turn, formula) = field.show_text(ui, rect);
        if let Some(text) = formula {
            tool.typed_value(what, &entered(text), canvas, cx, &words);
        }
        if let Some(pull) = turn.and_then(|turn| bar::pull(ui, cx.slot.with(("space bar", name)), now.unwrap_or(0.0).round(), turn)) {
            pulled(tool, what, pull, canvas, cx, &words);
        }
    }
    bar::line(ui);
    around(tool, ui, one.as_ref(), cx, &words);
    bar::line(ui);
    if bar::icon(ui, IconButton::new(Icon::Numbers, words.numbers.as_str()).on(tool.numbers)) {
        tool.numbers = !tool.numbers;
    }
    if bar::icon(ui, IconButton::new(Icon::UpDown, words.at_height.as_str()).on(canvas.height.on)) {
        canvas.height.on = !canvas.height.on;
    }
    if canvas.height.on {
        let view = one.as_ref().map_or_else(|| cx.view.clone(), |one| one.view.clone());
        let now = canvas.height.of(&view);
        let turn = bar::number(ui, Number::new(words.height.as_str(), Some(now)).icon(Icon::UpDown), NUMBER);
        if let Some(height) = turn.and_then(|turn| turned::value(ui, cx.slot.with("space bar height"), now, turn)) {
            canvas.height.set(height, &view);
        }
    }
}

/// As a field gives what was typed into it.
fn entered(text: String) -> Typed {
    Typed { entered: Some(text), ..Typed::default() }
}

/// What the hand did to a number of the held letter.
fn pulled(tool: &mut Space, what: Typing, pull: Pull, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
    // The width moves with the right side.
    let side = if let Typing::Side(side) = what { side } else { Side::Right };
    let by = match pull {
        Pull::To(to) => {
            tool.typed_value(what, &entered(number(to)), canvas, cx, words);
            return;
        }
        Pull::Back => {
            cx.cancel();
            tool.change = None;
            return;
        }
        Pull::By(by) | Pull::End(by) => by,
    };
    if what == Typing::Width && !held(canvas).is_some_and(|one| tool.has_width(&one, cx)) {
        cx.say(words.cannot.as_str());
        return;
    }
    tool.side = side;
    tool.move_by((What::Side(side), false), by, None, canvas, cx, words);
    if matches!(pull, Pull::End(_)) {
        tool.finish(cx);
    }
}

/// The letters that stand before and after every one, with the held letter between the two fields. Empty fields put none
/// there and show in pale which ones would.
fn around(tool: &mut Space, ui: &mut Ui, one: Option<&Held>, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let name = one.map_or_else(|| Arc::clone(&cx.focus.glyph), |one| Arc::clone(&one.name));
    let two = tool.compare.of(&doc, &name);
    let on = tool.between.on();
    let mut typed = None;
    let mut fields: Vec<_> = two.iter().zip([words.glyph_before.as_str(), words.glyph_after.as_str()]).enumerate().collect();
    // As in [`options`]: the letters stand as in a line of the font.
    if kit::way::from_right() {
        fields.reverse();
    }
    for (nth, (at, (letter, says))) in fields.into_iter().enumerate() {
        let letter = doc.show(letter);
        let rect = bar::room(ui, LETTER_FIELD);
        if let Some(text) = Text::new(says, Some(if on { &letter } else { "" })).placeholder(&letter).show(ui, rect) {
            typed = Some((at, text));
        }
        if nth == 0 {
            stands(ui, &name, cx);
        }
    }
    let Some((at, text)) = typed else { return };
    let text = text.trim();
    if text.is_empty() {
        tool.between.choose(false);
        return;
    }
    match doc.font.glyph(text).map(|glyph| Arc::from(glyph.name.as_str())).or_else(|| doc.letters(text).into_iter().next()) {
        Some(letter) => {
            tool.compare.set(&doc, &name, at, &letter);
            tool.between.choose(true);
        }
        None => cx.say(words.unknown.as_str()),
    }
}

/// The glyph `name` as the held weight draws it.
fn stands(ui: &mut Ui, name: &str, cx: &PlaceCx<'_>) {
    let drawn = cx.view.get(name);
    let scale = BETWEEN / cx.view.em() as f32;
    let wide = (drawn.width as f32 * scale).clamp(LEAST, MOST);
    let rect = bar::room(ui, wide);
    // The x-height of most fonts then stands in the middle of the bar.
    let origin = pos2(rect.center().x - drawn.width as f32 * scale / 2.0, rect.center().y + BETWEEN * 0.3);
    cx.ink.letter(ui.painter(), &drawn, origin, scale, Look::of(ui).ink);
}

/// What the sign at a side that no longer follows says.
fn arrow(to: f64) -> String {
    format!("→ {}", number(to.round()))
}

/// The room [`set_to`] takes.
pub(super) fn set_to_size(ui: &Ui, to: f64) -> Vec2 {
    vec2(kit::lay(ui.painter(), &arrow(to), font(size::SMALL), Look::of(ui).warn).size().x + 2.0 * gap::S, 22.0)
}

/// The sign at a side that no longer has the room of the one it follows: the room it should have. Whether it was pressed,
/// which sets it.
pub(super) fn set_to(ui: &mut Ui, rect: Rect, id: Id, to: f64, words: &SpaceToolWords) -> bool {
    let look = Look::of(ui);
    let name = fill(words.set_to.as_str(), "value", &number(to.round()));
    let response = press(ui, rect, id, &name, true);
    ui.painter().rect(rect, look.radius_chip, look.paper, look.control_edge(response.hovered()), StrokeKind::Inside);
    kit::controls::focus_ring(ui, &response, rect, look);
    say(ui, rect.center(), Align2::CENTER_CENTER, &arrow(to), font(size::SMALL), look.warn);
    response.on_hover_text(name).clicked()
}
