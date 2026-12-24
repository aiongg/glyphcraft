//! The options row and the page of the right pane. The page works from about 200 points of width and with nothing
//! held; the options row holds what one needs when the pane is closed.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};

use super::super::Canvas;
use super::sides::Kind;
use super::{Held, Space, SpaceToolWords, fill, held, side_of};
use crate::places::kit::{self, Chip, Icon, number, press, say};
use crate::places::shared::line::Side;
use crate::places::shared::words::PICKER;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most letters shown of those linked, and of those that look alike.
pub(super) const LINKED: usize = 24;
/// The size of a letter in a list, the width of a field in the options row, and the pane under which things stack.
const LETTER: f32 = 34.0;
const FIELD: f32 = 64.0;
const NARROW: f32 = 190.0;

/// A field with words before it; gives what was entered.
fn labelled(ui: &mut Ui, cx: &PlaceCx<'_>, words: &str, name: &str, text: &str) -> Option<String> {
    let look = Look::of(ui);
    let said = kit::lay(ui.painter(), words, font(size::SMALL), look.quiet).size().x;
    let rect = ui.allocate_space(vec2(said + gap::S + FIELD, 28.0)).1;
    say(ui, rect.left_center(), Align2::LEFT_CENTER, words, font(size::SMALL), look.quiet);
    let field = Rect::from_min_max(pos2(rect.right() - FIELD, rect.top()), rect.max);
    let entered = kit::typed(ui, field, cx.slot.with(("edit space option", name)), name, text, "", false).entered;
    ui.add_space(gap::M);
    entered
}

pub(super) fn options(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<SpaceToolWords>();
    if let Some(one) = held(canvas).filter(|one| one.stands && !one.missing) {
        let links = tool.links(cx);
        for (side, label, name) in
            [(Side::Left, words.left_short.as_str(), words.left.as_str()), (Side::Right, words.right_short.as_str(), words.right.as_str())]
        {
            let name = format!("{name} in the options row");
            if let Some(text) = labelled(ui, cx, label, &name, &Space::reads(cx, &links, &one, side)) {
                tool.enter(side, &text, canvas, cx, &words);
            }
        }
        let name = format!("{} in the options row", words.width.as_str());
        if let Some(text) = labelled(ui, cx, words.width.as_str(), &name, &number(one.drawn.width.round())) {
            tool.enter_width(&text, canvas, cx, &words);
        }
        let (kin, free) = tool.same(&one, cx);
        if kin.len() + free.len() > 1 {
            if together(ui, cx, kin.len(), free.len(), "row", &words) {
                tool.together(!free.is_empty(), canvas, cx, &words);
            }
            ui.add_space(gap::M);
        }
    }
    if kit::icon_button(ui, Icon::Sides, words.numbers.as_str(), "", Some(tool.numbers), true).clicked() {
        tool.numbers = !tool.numbers;
    }
    ui.add_space(gap::M);
    if ui.available_width() >= PICKER {
        tool.words.picker(ui, cx);
    }
    if kit::button(ui, words.words.as_str(), false, held(canvas).is_some()).clicked() {
        tool.words_line(canvas, cx, &words);
    }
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
            });
        }
        // A change between two drawings moves both.
        if let Some(weight) = one.view.weight().filter(|w| w.drawn.is_none() && kind.moves(side)) {
            let font = &cx.view.doc.font;
            let names: Vec<&str> = weight.sources().filter_map(|id| font.master(id).ok().map(|m| m.name.as_str())).collect();
            kit::sign(ui, Icon::Bolder, &names.join(", "), words.calculated.as_str(), look.quiet);
        }
    });
    picked
}

/// The sign of how many of the letters with the same side move together. Returns whether it was pressed, which links all
/// of them or lets them go.
fn together(ui: &mut Ui, cx: &PlaceCx<'_>, kin: usize, free: usize, at: &str, words: &SpaceToolWords) -> bool {
    let text = if free == 0 { kin.to_string() } else { format!("{kin} / {}", kin + free) };
    let name = if free == 0 { words.alone.as_str() } else { words.together.as_str() };
    let room = vec2(kit::badge_size(ui, &text).x, size::control());
    let rect = ui.allocate_space(room).1;
    kit::badge(ui, rect.center(), cx.slot.with(("edit space together", at)), kin <= 1, &text, name, "", true).clicked()
}

/// What a press beside a side that follows another asks for.
enum Followed {
    Stop,
    Show,
}

/// The link and the letter that the side of the held letter follows.
fn follows(ui: &mut Ui, cx: &PlaceCx<'_>, one: &Held, side: Side, to: &Arc<str>, words: &SpaceToolWords) -> Option<Followed> {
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
        let (mut entered, mut asked) = (None, None);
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
            entered = kit::typed(ui, field, cx.slot.with(("edit space value", title)), &name, &text, "", false).entered;
            if Space::joined(&one, cx, side) {
                text_in(ui, words.joined.as_str(), look.quiet).on_hover_text(words.joined_tip.as_str());
            }
            if let Some(to) = &to {
                ui.add_space(gap::XS);
                asked = follows(ui, cx, &one, side, to, &words);
            }
        });
        match (asked, to) {
            (Some(Followed::Stop), _) => tool.release(&[(Arc::clone(&one.name), side)], cx, &words),
            (Some(Followed::Show), Some(to)) => {
                tool.line(&to, canvas, cx);
                return;
            }
            _ => {}
        }
        if let Some(text) = entered {
            tool.enter(side, &text, canvas, cx, &words);
        }
    }
    let mut entered = None;
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::S);
        let (head, rect) = halves(ui);
        kit::lay_line(ui, head.left_center(), words.width.as_str(), bold(size::TEXT), look.text, head.width());
        let name = fill(words.value.as_str(), "side", words.width.as_str());
        let text = number(one.drawn.width.round());
        entered = kit::typed(ui, rect, cx.slot.with("edit space width"), &name, &text, "", false).entered;
    });
    if let Some(text) = entered {
        tool.enter_width(&text, canvas, cx, &words);
    }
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
        if together(ui, cx, kin.len(), free.len(), "page", words) {
            tool.together(!free.is_empty(), canvas, cx, words);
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
