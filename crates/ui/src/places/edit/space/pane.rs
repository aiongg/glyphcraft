//! The options bar and the page of the right pane. The page works from about 200 points of width and with nothing
//! held; the options bar holds what one needs when the pane is closed.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Id, Rect, StrokeKind, Ui, Vec2, pos2, vec2};

use super::super::Canvas;
use super::super::bar::{self, Pull};
use super::links;
use super::sides::Kind;
use super::{Held, Space, SpaceToolWords, Tie, Typing, What, fill, held, side_of};
use crate::places::kit::panel::{Button, IconButton, Number, Text};
use crate::places::kit::{self, Chip, Icon, Typed, number, press, say};
use crate::places::shared::line::Side;
use crate::places::shared::turned;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most letters shown of those linked, and of those that look alike.
pub(super) const LINKED: usize = 24;
/// The size of a letter in a list, the width of a field, and the pane under which things stack.
const LETTER: f32 = 34.0;
const FIELD: f32 = 64.0;
const NARROW: f32 = 190.0;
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
    for (what, sign, name) in [
        (Typing::Side(Side::Left), Icon::SideLeft, words.left_bearing.as_str()),
        (Typing::Width, Icon::Advance, words.advance.as_str()),
        (Typing::Side(Side::Right), Icon::SideRight, words.right_bearing.as_str()),
    ] {
        let (now, reads) = match (&one, what) {
            (None, _) => (None, String::new()),
            (Some(one), Typing::Width) => (Some(one.drawn.width), Space::reads_width(cx, &links, one)),
            (Some(one), Typing::Side(side) | Typing::Level(side)) => (Some(side_of(&one.drawn, side)), Space::reads(cx, &links, one, side)),
        };
        // What it follows stands behind the number.
        let from = if reads.starts_with('=') { reads.as_str() } else { "" };
        let field = Number::new(name, now.map(f64::round)).icon(sign).from(from).off(one.is_none());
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
    if bar::icon(ui, IconButton::new(Icon::UpDown, words.at_height.as_str()).on(tool.level.on)) {
        tool.level.on = !tool.level.on;
    }
    if tool.level.on {
        let view = one.as_ref().map_or_else(|| cx.view.clone(), |one| one.view.clone());
        let now = tool.level.height(&view);
        let turn = bar::number(ui, Number::new(words.height.as_str(), Some(now)).icon(Icon::UpDown), NUMBER);
        if let Some(height) = turn.and_then(|turn| turned::value(ui, cx.slot.with("space bar height"), now, turn)) {
            tool.level.set(height, &view);
        }
    }
    bar::line(ui);
    tool.words.picker(ui, cx);
    if bar::button(ui, Button::new(words.words.as_str()).off(one.is_none())) {
        tool.words_line(canvas, cx, &words);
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
    for (at, (letter, says)) in two.iter().zip([words.glyph_before.as_str(), words.glyph_after.as_str()]).enumerate() {
        let letter = doc.show(letter);
        let rect = bar::room(ui, LETTER_FIELD);
        if let Some(text) = Text::new(says, Some(if on { &letter } else { "" })).placeholder(&letter).show(ui, rect) {
            typed = Some((at, text));
        }
        if at == 0 {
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

/// Signs for what is special about the held letter. Returns the letter its space comes from when that was pressed.
fn notes(side: Side, ui: &mut Ui, one: &Held, kind: &Kind, cx: &PlaceCx<'_>, words: &SpaceToolWords) -> Option<Arc<str>> {
    let look = Look::of(ui);
    let mut picked = None;
    let sign = match kind {
        Kind::Mark => Some((Icon::Lock, words.mark.as_str(), words.mark_tip.as_str())),
        Kind::Empty => Some((Icon::Sides, words.empty.as_str(), words.empty_tip.as_str())),
        Kind::Missing => Some((Icon::Warning, words.missing.as_str(), words.missing.as_str())),
        Kind::Mono => Some((Icon::OneWidth, words.mono.as_str(), words.mono_tip.as_str())),
        Kind::Free | Kind::Aligned(_) => None,
    };
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::S);
        if let Some((icon, text, tip)) = sign {
            kit::sign(ui, icon, text, tip, look.quiet);
        }
        if let Kind::Aligned(base) = kind {
            let name: Arc<str> = base.as_str().into();
            let tip = fill(words.aligned.as_str(), "base", &cx.view.doc.show(base));
            ui.horizontal(|ui| {
                kit::sign(ui, Icon::Lock, "", &tip, look.quiet);
                if cx.view.doc.font.glyph(base).is_some() {
                    let base = Chip { name: Arc::clone(&name), tip: cx.view.doc.show(base), ..Chip::default() };
                    picked = kit::chip(ui, &one.view, cx.ink, &base, LETTER).clicked().then_some(name);
                }
                // What the side has beyond the room of that letter.
                let more = one.view.weight().and_then(|w| links::offset(&cx.view.doc.font, w, &one.name, side)).unwrap_or(0.0).round();
                if more != 0.0 {
                    text_in(ui, &format!("{}{}", if more > 0.0 { "+" } else { "" }, number(more)), look.quiet);
                }
            });
        }
        // A change between two drawings moves both.
        let names = one.view.weight().filter(|_| kind.takes(side)).map(|w| w.between(&cx.view.doc.font)).unwrap_or_default();
        if !names.is_empty() {
            kit::sign(ui, Icon::Bolder, &names.join(", "), words.calculated.as_str(), look.quiet);
        }
    });
    picked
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

/// What a press beside a side that follows another asks for.
enum Followed {
    Stop,
    Show,
    Agree,
}

/// The link and the letter that the side of the held letter follows, the room it has, and the one it should have where that is
/// another.
fn follows(ui: &mut Ui, cx: &PlaceCx<'_>, one: &Held, side: Side, to: &Arc<str>, off: Option<f64>, words: &SpaceToolWords) -> Option<Followed> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap::XS;
        let chip = Chip { name: Arc::clone(to), tip: cx.view.doc.show(to), ..Chip::default() };
        let wide = kit::badge_size(ui, "").x;
        let rect = ui.allocate_space(vec2(wide, LETTER)).1;
        let id = cx.slot.with(("edit space follows", side == Side::Left));
        if kit::badge(ui, rect.center(), id, false, "", words.stop.as_str(), "", true).clicked() {
            out = Some(Followed::Stop);
        }
        if ui.push_id(side == Side::Left, |ui| kit::chip(ui, &one.view, cx.ink, &chip, LETTER).clicked()).inner {
            out = Some(Followed::Show);
        }
        let look = Look::of(ui);
        let has = number(side_of(&one.drawn, side).round());
        let room = kit::lay(ui.painter(), &has, font(size::TEXT), look.quiet).size().x + 2.0 * gap::XS;
        let rect = ui.allocate_space(vec2(room, LETTER)).1;
        say(ui, rect.center(), Align2::CENTER_CENTER, &has, font(size::TEXT), look.quiet);
        if let Some(to) = off {
            let room = set_to_size(ui, to);
            let rect = ui.allocate_space(vec2(room.x, LETTER)).1;
            let id = cx.slot.with(("edit space set to in the page", side == Side::Left));
            if set_to(ui, Rect::from_center_size(rect.center(), room), id, to, words) {
                out = Some(Followed::Agree);
            }
        }
    });
    out
}

pub(super) fn page(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<SpaceToolWords>();
    let look = Look::of(ui);
    let Some(one) = held(canvas) else { return };
    let kind = tool.kind(&one, cx);
    let shown = cx.view.doc.show(&one.name);
    let weight = one.view.weight().map(|w| w.name.clone()).unwrap_or_default();
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::M);
        // The weight stands beside the letter, so that both sides, the width and the letters that go along show at once.
        let rect = ui.allocate_space(vec2(ui.available_width(), 24.0)).1;
        let wide = kit::lay(ui.painter(), &shown, bold(size::TITLE), look.text).size().x.min(rect.width());
        kit::lay_line(ui, rect.left_center(), &shown, bold(size::TITLE), look.text, rect.width());
        let from = pos2(rect.left() + wide + gap::S, rect.center().y);
        if from.x < rect.right() {
            kit::lay_line(ui, from, &weight, font(size::TEXT), look.quiet, rect.right() - from.x);
        }
    });
    if let Some(name) = notes(tool.side, ui, &one, &kind, cx, &words) {
        tool.line(&name, canvas, cx);
        return;
    }
    if !one.stands || one.missing {
        return;
    }
    let links = tool.links(cx);
    for side in [Side::Left, Side::Right] {
        let title = if side == Side::Left { words.left.as_str() } else { words.right.as_str() };
        let to = links.of(&one.name, side).map(|link| Arc::clone(&link.to.0));
        let (mut typed, mut asked) = (Typed::default(), None);
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::S);
            let (head, field) = halves(ui);
            let on = tool.side == side;
            if press(ui, head, cx.slot.with(("edit space side", title)), title, true).clicked() {
                tool.finish(cx);
                tool.side = side;
            }
            kit::lay_line(ui, head.left_center(), title, bold(size::TEXT), if on { look.hold } else { look.text }, head.width());
            let name = fill(words.value.as_str(), "side", title);
            let text = Space::reads(cx, &links, &one, side);
            typed = kit::typed_number(ui, field, cx.slot.with(("edit space value", title)), &name, &text, "", false);
            if Space::joined(&one, cx, side) {
                text_in(ui, words.joined.as_str(), look.quiet).on_hover_text(words.joined_tip.as_str());
            }
            if let Some(to) = &to {
                ui.add_space(gap::XS);
                asked = follows(ui, cx, &one, side, to, tool.off(&one.name, &one.view, side), &words);
            }
        });
        match (asked, to) {
            (Some(Followed::Stop), _) => tool.release(&[(Arc::clone(&one.name), side)], cx, &words),
            (Some(Followed::Agree), _) => tool.agree(side, canvas, cx, &words),
            (Some(Followed::Show), Some(to)) => {
                tool.line(&to, canvas, cx);
                return;
            }
            _ => {}
        }
        tool.typed_value(Typing::Side(side), &typed, canvas, cx, &words);
    }
    let mut typed = Typed::default();
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::S);
        let (head, rect) = halves(ui);
        kit::lay_line(ui, head.left_center(), words.width.as_str(), bold(size::TEXT), look.text, head.width());
        let name = fill(words.value.as_str(), "side", words.width.as_str());
        let text = Space::reads_width(cx, &links, &one);
        if let Some(has) = Space::has_wide(&links, &one) {
            say(ui, head.right_center(), Align2::RIGHT_CENTER, &has, font(size::TEXT), look.quiet);
        }
        typed = kit::typed_number(ui, rect, cx.slot.with("edit space width"), &name, &text, "", false);
    });
    tool.typed_value(Typing::Width, &typed, canvas, cx, &words);
    same(tool, ui, canvas, &one, cx, &words);
    followers(tool, ui, canvas, &one, &kind, cx, &words);
    compare(tool, ui, canvas, &one, cx, &words);
}

/// A row for a title and its field; in a narrow pane the field stands under the title.
fn halves(ui: &mut Ui) -> (Rect, Rect) {
    let stacked = ui.available_width() < NARROW;
    let row = ui.allocate_space(vec2(ui.available_width(), if stacked { 52.0 } else { 28.0 })).1;
    let wide = if stacked { row.width() } else { (row.width() * 0.5).min(104.0) };
    let head = if stacked {
        Rect::from_min_size(row.min, vec2(row.width(), 22.0))
    } else {
        Rect::from_min_max(row.min, pos2(row.right() - wide - gap::S, row.bottom()))
    };
    (head, Rect::from_min_max(pos2(row.right() - wide, row.bottom() - 28.0), row.max))
}

/// Words that wrap, so that nothing is cut in a narrow pane.
fn text_in(ui: &mut Ui, text: &str, colour: egui::Color32) -> egui::Response {
    ui.add(egui::Label::new(egui::RichText::new(text).font(font(size::TEXT)).color(colour)).wrap())
}

/// The letters with the same side as the held one, those that do not move with it marked, and the sign that links them.
fn same(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, one: &Held, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
    let (kin, free) = tool.same(one, cx);
    if kin.len() + free.len() <= 1 {
        return;
    }
    let side = tool.side;
    let head = if side == Side::Left { words.same_left.as_str() } else { words.same_right.as_str() };
    let chip = |name: &Arc<str>, side: Side, broken: bool| Chip {
        name: Arc::clone(name),
        under: number(side_of(&one.view.get(name), side).round()),
        held: *name == one.name,
        broken,
        ..Chip::default()
    };
    let mut list: Vec<Chip> = kin.iter().take(LINKED).map(|(name, side)| chip(name, *side, false)).collect();
    list.extend(free.iter().map(|name| chip(name, side, true)));
    cx.section(ui, "edit.space.same", head, None, false, |ui, cx| {
        let picked = kit::chips(ui, "same side", &one.view, cx.ink, &list, LETTER, |_| ());
        ui.add_space(gap::XS);
        let tie = tool.tie(one, &kin, &free);
        if together(ui, cx, &one.name, (kin.len(), free.len()), tie, "page", words) {
            tool.set_tie(tie, canvas, cx, words);
        }
        // The sign lets the held letter alone go: the others have a button.
        if tie == Tie::Alone && kin.len() > 2 {
            ui.add_space(gap::XS);
            if kit::button(ui, &fill(words.untie_all.as_str(), "count", &kin.len().to_string()), false, true).clicked() {
                tool.set_tie(Tie::Apart, canvas, cx, words);
            }
        }
        if let Some(name) = picked {
            tool.line(&name, canvas, cx);
        }
    });
}

/// The letters that follow the held one, and a field for more.
fn followers(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, one: &Held, kind: &Kind, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
    let links = tool.links(cx);
    let mut behind: Vec<Arc<str>> = Vec::new();
    for (name, _) in [Side::Left, Side::Right].into_iter().flat_map(|side| links.following(&one.name, side)) {
        // A letter that follows with both sides is one letter.
        if !behind.contains(&name) {
            behind.push(name);
        }
    }
    if behind.is_empty() && *kind != Kind::Free {
        return;
    }
    let count = (!behind.is_empty()).then_some(behind.len());
    cx.section(ui, "edit.space.followers", words.followers.as_str(), count, false, |ui, cx| {
        let list: Vec<Chip> = behind.iter().take(LINKED).map(|name| Chip { name: Arc::clone(name), ..Chip::default() }).collect();
        if let Some(name) = kit::chips(ui, "followers", &one.view, cx.ink, &list, LETTER, |_| ()) {
            tool.line(&name, canvas, cx);
        }
        if *kind != Kind::Free {
            return;
        }
        let rect = ui.allocate_space(vec2(ui.available_width(), 28.0)).1;
        let name = words.add.as_str();
        if let Some(text) = kit::typed(ui, rect, cx.slot.with("edit space add"), name, "", name, false).entered {
            let names = cx.view.doc.letters(&text);
            if names.is_empty() {
                cx.say(words.unknown.as_str());
            } else {
                let side = tool.side;
                tool.follow(&names, side, canvas, cx, words);
            }
        }
    });
}

/// The two letters one compares with.
fn compare(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, one: &Held, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let two = tool.compare.of(&doc, &one.name);
    cx.section(ui, "edit.space.compare", words.compare.as_str(), None, false, |ui, cx| {
        let row = ui.allocate_space(vec2(ui.available_width(), 28.0)).1;
        let wide = ((row.width() - gap::S) / 2.0).clamp(1.0, FIELD);
        let names = [words.compare_first.as_str(), words.compare_second.as_str()];
        let mut entered = None;
        for (at, (letter, name)) in two.iter().zip(names).enumerate() {
            let min = pos2(row.left() + at as f32 * (wide + gap::S), row.top());
            let field = Rect::from_min_size(min, vec2(wide, row.height()));
            if let Some(text) = kit::typed(ui, field, cx.slot.with(("edit space compare", at)), name, &doc.show(letter), "", false).entered {
                entered = Some((at, text));
            }
        }
        ui.add_space(gap::S);
        let mut show = kit::button(ui, words.show_line.as_str(), true, true).clicked();
        if let Some((at, text)) = entered {
            let text = text.trim();
            let letter = doc.font.glyph(text).map(|g| Arc::from(g.name.as_str())).or_else(|| doc.letters(text).into_iter().next());
            match letter {
                Some(letter) => {
                    tool.compare.set(&doc, &one.name, at, &letter);
                    tool.between.renew();
                    show = true;
                }
                None => cx.say(words.unknown.as_str()),
            }
        }
        if show {
            tool.line(&one.name, canvas, cx);
        }
    });
}
