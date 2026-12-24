//! The options row: the sides and the width of the held letter, and how the tool works.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Id, Rect, StrokeKind, Ui, Vec2, pos2, vec2};

use super::super::Canvas;
use super::between::Between;
use super::links::{self, Entered};
use super::{Space, SpaceToolWords, Tie, Typing, fill, held};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon, Typed, number, press, say};
use crate::places::shared::line::Side;
use crate::places::shared::words::PICKER;
use crate::places::tokens::{Look, font, gap, size};

/// Most letters linked at once of those that look alike.
pub(super) const LINKED: usize = 24;
/// The width of a field.
const FIELD: f32 = 64.0;
/// The width of the choice of the letters between.
const BETWEEN: f32 = 84.0;

/// A field for a number with words before it.
fn labelled(ui: &mut Ui, cx: &PlaceCx<'_>, words: &str, name: &str, text: &str) -> Typed {
    let look = Look::of(ui);
    let said = kit::lay(ui.painter(), words, font(size::SMALL), look.quiet).size().x;
    let rect = ui.allocate_space(vec2(said + gap::S + FIELD, 28.0)).1;
    say(ui, rect.left_center(), Align2::LEFT_CENTER, words, font(size::SMALL), look.quiet);
    let field = Rect::from_min_max(pos2(rect.right() - FIELD, rect.top()), rect.max);
    let typed = kit::typed_number(ui, field, cx.slot.with(("edit space option", name)), name, text, "", false);
    ui.add_space(gap::M);
    typed
}

pub(super) fn options(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<SpaceToolWords>();
    if let Some(one) = held(canvas).filter(|one| one.stands && !one.missing) {
        let links = tool.links(cx);
        for (side, label, name) in
            [(Side::Left, words.left_short.as_str(), words.left.as_str()), (Side::Right, words.right_short.as_str(), words.right.as_str())]
        {
            let name = format!("{name} in the options row");
            let typed = labelled(ui, cx, label, &name, &Space::reads(cx, &links, &one, side));
            tool.typed_value(Typing::Side(side), &typed, canvas, cx, &words);
            if let Some(to) = tool.off(&one.name, &one.view, side) {
                let room = set_to_size(ui, to);
                let rect = ui.allocate_space(vec2(room.x, size::control())).1;
                let id = cx.slot.with(("edit space set to in the row", side == Side::Left));
                if set_to(ui, Rect::from_center_size(rect.center(), room), id, to, &words) {
                    tool.agree(side, canvas, cx, &words);
                }
                ui.add_space(gap::M);
            }
        }
        let name = format!("{} in the options row", words.width.as_str());
        let typed = labelled(ui, cx, words.width.as_str(), &name, &Space::reads_width(cx, &links, &one));
        tool.typed_value(Typing::Width, &typed, canvas, cx, &words);
        let (kin, free) = tool.same(&one, cx);
        if kin.len() + free.len() > 1 {
            let tie = tool.tie(&one, &kin, &free);
            if together(ui, cx, &one.name, (kin.len(), free.len()), tie, "row", &words) {
                tool.set_tie(tie, canvas, cx, &words);
            }
            ui.add_space(gap::M);
        }
    }
    if kit::icon_button(ui, Icon::Sides, words.numbers.as_str(), "", Some(tool.numbers), true).clicked() {
        tool.numbers = !tool.numbers;
    }
    let name = held(canvas).map_or_else(|| Arc::clone(&cx.focus.glyph), |one| one.name);
    let choices = Between::choices(&tool.compare, &cx.view.doc, &name, &words);
    if let Some(which) = kit::pick(ui, words.between.as_str(), &tool.between.which(), &choices, BETWEEN) {
        tool.between.choose(which);
    }
    if kit::icon_button(ui, Icon::Ruler, words.at_height.as_str(), "", Some(canvas.height.on), true).clicked() {
        canvas.height.on = !canvas.height.on;
    }
    if canvas.height.on {
        let view = held(canvas).map_or_else(|| cx.view.clone(), |one| one.view);
        let height = number(canvas.height.of(&view));
        ui.add_space(gap::S);
        let name = format!("{} in the options row", words.height.as_str());
        if let Some(text) = labelled(ui, cx, words.height.as_str(), &name, &height).entered {
            match links::read(&text, Side::Left, |_| None) {
                Some(Entered::Value(height)) => canvas.height.set(height, &view),
                _ => cx.say(words.unknown_number.as_str()),
            }
        }
    }
    ui.add_space(gap::M);
    if ui.available_width() >= PICKER {
        tool.words.picker(ui, cx);
    }
    if kit::button(ui, words.words.as_str(), false, held(canvas).is_some()).clicked() {
        tool.words_line(canvas, cx, &words);
    }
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

/// The sign of the letters with the same side as `letter`, of which `kin` move together and `free` do not: it says what a
/// press does. Returns whether it was pressed.
fn together(ui: &mut Ui, cx: &PlaceCx<'_>, letter: &str, (kin, free): (usize, usize), tie: Tie, at: &str, words: &SpaceToolWords) -> bool {
    let text = match tie {
        Tie::Together if kin > 1 => fill(words.tie_more.as_str(), "count", &free.to_string()),
        Tie::Together => fill(words.tie.as_str(), "count", &(kin + free).to_string()),
        Tie::Alone => fill(words.untie.as_str(), "letter", &cx.view.doc.show(letter)),
        Tie::Apart => fill(words.untie_all.as_str(), "count", &kin.to_string()),
    };
    let room = vec2(kit::badge_size(ui, &text).x, size::control());
    let rect = ui.allocate_space(room).1;
    kit::badge(ui, rect.center(), cx.slot.with(("edit space together", at)), kin <= 1, &text, &text, "", true).clicked()
}
