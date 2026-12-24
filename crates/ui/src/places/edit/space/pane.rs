//! The options row and the page of the right pane. The page works from about 200 points of width and with nothing
//! held; the options row holds what one needs when the pane is closed.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};

use super::super::Canvas;
use super::sides::Kind;
use super::{Held, Space, SpaceToolWords, fill, held, side_of};
use crate::places::kit::{self, Chip, number, press, say};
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
            let on = free.is_empty();
            let wide = kit::lay(ui.painter(), words.together.as_str(), font(size::TEXT), Look::of(ui).text).size().x + 60.0;
            let rect = ui.allocate_space(vec2(wide, 32.0)).1;
            let pressed =
                kit::part(ui, rect, "together", egui::Layout::top_down(egui::Align::Min), |ui| kit::switch(ui, words.together.as_str(), on));
            if pressed {
                tool.together(!on, canvas, cx, &words);
            }
            ui.add_space(gap::M);
        }
    }
    if ui.available_width() >= PICKER {
        tool.words.picker(ui, cx);
    }
    if kit::button(ui, words.words.as_str(), false, held(canvas).is_some()).clicked() {
        tool.words_line(canvas, cx, &words);
    }
}

fn note(ui: &mut Ui, text: &str) {
    let look = Look::of(ui);
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::S);
        ui.add(egui::Label::new(egui::RichText::new(text).font(font(size::SMALL)).color(look.quiet)).wrap());
    });
}

/// What is special about the held letter, in plain words.
fn notes(tool: &mut Space, ui: &mut Ui, one: &Held, kind: &Kind, cx: &PlaceCx<'_>, words: &SpaceToolWords) {
    let shown = cx.view.doc.show(&one.name);
    match kind {
        Kind::Mark => note(ui, words.mark.as_str()),
        Kind::Aligned(base) => note(ui, &fill(&fill(words.aligned.as_str(), "letter", &shown), "base", &cx.view.doc.show(base))),
        Kind::Empty => note(ui, words.empty.as_str()),
        Kind::Missing => note(ui, words.missing.as_str()),
        Kind::Mono => note(ui, words.mono.as_str()),
        Kind::Free => {}
    }
    if [Side::Left, Side::Right].into_iter().any(|side| Space::joined(one, cx, side)) {
        note(ui, words.joined_note.as_str());
    }
    if let Some(weight) = one.view.weight().filter(|w| w.drawn.is_none() && kind.moves(tool.side)) {
        let font = &cx.view.doc.font;
        let names: Vec<&str> = weight.sources().filter_map(|id| font.master(id).ok().map(|m| m.name.as_str())).collect();
        note(ui, &fill(words.calculated.as_str(), "weights", &names.join(", ")));
    }
}

pub(super) fn page(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<SpaceToolWords>();
    let look = Look::of(ui);
    let Some(one) = held(canvas) else {
        note(ui, words.nothing.as_str());
        return;
    };
    let kind = tool.kind(&one, cx);
    let shown = cx.view.doc.show(&one.name);
    let weight = one.view.weight().map(|w| w.name.clone()).unwrap_or_default();
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::M);
        let rect = ui.allocate_space(vec2(ui.available_width(), 24.0)).1;
        kit::lay_line(ui, rect.left_center(), &shown, bold(size::TITLE), look.text, rect.width());
        text_in(ui, &weight, look.quiet);
    });
    notes(tool, ui, &one, &kind, cx, &words);
    if !one.stands || one.missing {
        return;
    }
    let links = tool.links(cx);
    for side in [Side::Left, Side::Right] {
        let title = if side == Side::Left { words.left.as_str() } else { words.right.as_str() };
        let mut entered = None;
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::S);
            // In a narrow pane the field stands under its title.
            let stacked = ui.available_width() < NARROW;
            let row = ui.allocate_space(vec2(ui.available_width(), if stacked { 52.0 } else { 28.0 })).1;
            let on = tool.side == side;
            let wide = if stacked { row.width() } else { (row.width() * 0.5).min(104.0) };
            let head = if stacked {
                Rect::from_min_size(row.min, vec2(row.width(), 22.0))
            } else {
                Rect::from_min_max(row.min, pos2(row.right() - wide - gap::S, row.bottom()))
            };
            if press(ui, head, cx.slot.with(("edit space side", title)), title, true).clicked() {
                tool.finish(cx);
                tool.side = side;
            }
            kit::lay_line(ui, head.left_center(), title, bold(size::TEXT), if on { look.hold } else { look.text }, head.width());
            let field = Rect::from_min_max(pos2(row.right() - wide, row.bottom() - 28.0), row.max);
            let name = fill(words.value.as_str(), "side", title);
            let text = Space::reads(cx, &links, &one, side);
            entered = kit::typed(ui, field, cx.slot.with(("edit space value", title)), &name, &text, "", false).entered;
            if Space::joined(&one, cx, side) {
                text_in(ui, words.joined.as_str(), look.quiet);
            }
        });
        if let Some(text) = entered {
            tool.enter(side, &text, canvas, cx, &words);
        }
    }
    let mut entered = None;
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::S);
        text_in(ui, words.width.as_str(), look.text);
        let rect = ui.allocate_space(vec2(ui.available_width(), 28.0)).1;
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

/// Words that wrap, so that nothing is cut in a narrow pane.
fn text_in(ui: &mut Ui, text: &str, colour: egui::Color32) {
    ui.add(egui::Label::new(egui::RichText::new(text).font(font(size::TEXT)).color(colour)).wrap());
}

/// The switch "Change them together", its words wrapped where the pane is narrow.
fn together(ui: &mut Ui, words: &str, on: bool) -> bool {
    if ui.available_width() >= NARROW {
        return kit::switch(ui, words, on);
    }
    let look = Look::of(ui);
    let room = (ui.available_width() - 34.0).max(1.0);
    let galley = ui.painter().layout(words.to_string(), font(size::TEXT), look.text, room);
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y.max(16.0) + gap::S)).1;
    let response = kit::press_on(ui, rect, ui.scope_id().with(("switch", words)), words, true, on);
    ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, look.text);
    let track = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(26.0, 16.0));
    ui.painter().rect_filled(track, 8.0, if on { look.hold } else { look.track });
    let knob = pos2(if on { track.right() - 8.0 } else { track.left() + 8.0 }, track.center().y);
    ui.painter().circle_filled(knob, 6.0, look.paper);
    response.clicked()
}

/// The letters with the same side as the held one, and the switch.
fn same(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, one: &Held, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
    let (kin, free) = tool.same(one, cx);
    if kin.len() + free.len() <= 1 {
        return;
    }
    let side = tool.side;
    let links = tool.links(cx);
    let root = cx.view.doc.show(&links.root(&one.name, side).0);
    let head = fill(if side == Side::Left { words.same_left.as_str() } else { words.same_right.as_str() }, "letter", &root);
    let chip = |name: &Arc<str>, side: Side, loose: bool| Chip {
        name: Arc::clone(name),
        under: number(side_of(&one.view.get(name), side).round()),
        held: *name == one.name,
        loose,
        ..Chip::default()
    };
    let mut list: Vec<Chip> = kin.iter().take(LINKED).map(|(name, side)| chip(name, *side, false)).collect();
    list.extend(free.iter().map(|name| chip(name, side, true)));
    cx.section(ui, "edit.space.same", &head, None, false, |ui, cx| {
        let picked = kit::chips(ui, "same side", &one.view, cx.ink, &list, LETTER, |_| ());
        if ui.push_id("page", |ui| together(ui, words.together.as_str(), free.is_empty())).inner {
            tool.together(!free.is_empty(), canvas, cx, words);
        }
        if let Some(name) = picked {
            tool.line(&name, canvas, cx);
        }
    });
}

/// What the held letter follows, what follows it, and a field for more followers.
fn followers(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, one: &Held, kind: &Kind, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
    let links = tool.links(cx);
    let mut behind = Vec::new();
    let mut follows = Vec::new();
    for side in [Side::Left, Side::Right] {
        behind.extend(links.following(&one.name, side));
        if let Some(link) = links.of(&one.name, side) {
            follows.push((side, Arc::clone(&link.to.0)));
        }
    }
    if behind.is_empty() && follows.is_empty() && *kind != Kind::Free {
        return;
    }
    cx.section(ui, "edit.space.followers", words.follow_head.as_str(), None, false, |ui, cx| {
        for (side, to) in &follows {
            let text = if *side == Side::Left { words.follows_left.as_str() } else { words.follows_right.as_str() };
            let colour = Look::of(ui).text;
            text_in(ui, &fill(text, "letter", &cx.view.doc.show(to)), colour);
            if ui.push_id(*side == Side::Left, |ui| kit::button(ui, words.stop.as_str(), true, true).clicked()).inner {
                tool.release(&[(Arc::clone(&one.name), *side)], cx, words);
            }
            ui.add_space(gap::S);
        }
        let list: Vec<Chip> = behind.iter().take(LINKED).map(|(name, _)| Chip { name: Arc::clone(name), ..Chip::default() }).collect();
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
