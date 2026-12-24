//! "This text" in the right pane, whatever tool is on: its size, line spacing, weight and height lines, and its place
//! among the others.

use std::rc::Rc;

use craft::ui::contract::Entry;
use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};

use super::texts::{At, LEADS, SIZES, TextId};
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::tokens::{gap, size};

/// The width of the slider of the size, and of choosing a weight.
pub const TRACK: f32 = 100.0;
const WEIGHT: f32 = 160.0;

/// The slider of the size of the text worked in.
pub fn size_of(ui: &mut Ui, canvas: &mut Canvas) {
    let words = Env::of(ui).words::<EditWords>();
    let Some((id, now)) = canvas.text().map(|text| (text.id, text.size)) else { return };
    // Room for the large sizes without crowding the small ones: the slider runs along the logarithm.
    let mut at = now.log2();
    let hint = words.size_hint.as_str().replace("{key}", &kit::controls::shortcut(ui.ctx(), "Ctrl"));
    if kit::controls::size_slider_told(ui, (words.size.as_str(), &hint), &mut at, SIZES.start().log2()..=SIZES.end().log2(), TRACK) && at.is_finite()
    {
        let value = at.exp2().round().clamp(*SIZES.start(), *SIZES.end());
        if value != now {
            canvas.look(id, |text| text.size = value);
        }
    }
}

enum Act {
    Shift(isize),
    Remove,
    New,
}

pub fn this_text(ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<EditWords>();
    let Some(text) = canvas.text() else { return };
    let (id, lead, heights, black, at) = (text.id, text.lead, text.heights, text.black, text.at.clone());
    let colored = canvas.colored(id, cx);
    let offered = canvas.stack.strip().is_some_and(|offer| offer.text.id == id);
    let weights = Rc::clone(&cx.view.doc.weights);
    cx.section(ui, "thisText", words.this_text.as_str(), None, false, |ui, cx| {
        ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
        size_of(ui, canvas);
        let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        let now = format!("{}%", (lead * 100.0).round());
        let typed = kit::typed_number(ui, row, cx.slot.with("lead"), words.line_spacing.as_str(), &now, "", false);
        if let Some(entered) = typed.entered {
            match entered.trim().trim_end_matches('%').trim().parse::<f32>().ok().filter(|v| v.is_finite()) {
                Some(value) => canvas.look(id, |text| text.lead = (value / 100.0).clamp(*LEADS.start(), *LEADS.end())),
                None => cx.say(words.no_number.as_str()),
            }
        }
        if weights.len() > 1 {
            let choices: Vec<Entry<usize>> = weights.iter().enumerate().map(|(i, w)| Entry::new(i, w.name.clone())).collect();
            let held = at.find(&weights).unwrap_or(cx.view.doc.start);
            if let Some(weight) = kit::pick(ui, words.weight.as_str(), &held, &choices, WEIGHT)
                && let Some(to) = weights.get(weight)
            {
                canvas.look(id, |text| text.at = At::of(to));
                if canvas.held().is_some_and(|(line, _)| line.text == id) {
                    cx.hold_weight(weight);
                }
            }
        }
        if kit::switch(ui, words.height_lines.as_str(), heights) {
            canvas.look(id, |text| text.heights = !heights);
        }
        if colored && kit::switch(ui, words.in_color.as_str(), !black) {
            canvas.look(id, |text| text.black = !black);
        }
        let mut act = None;
        if !offered {
            if kit::row(ui, None, words.move_up.as_str(), "", false).clicked() {
                act = Some(Act::Shift(-1));
            }
            if kit::row(ui, None, words.move_down.as_str(), "", false).clicked() {
                act = Some(Act::Shift(1));
            }
            if kit::row(ui, None, words.remove.as_str(), "", false).clicked() {
                act = Some(Act::Remove);
            }
        }
        if kit::row(ui, None, words.new_text.as_str(), "", false).clicked() {
            act = Some(Act::New);
        }
        if let Some(act) = act {
            apply(ui, act, id, canvas, cx);
        }
    });
}

fn apply(ui: &Ui, act: Act, id: TextId, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    match act {
        Act::Shift(by) => canvas.shift_text(id, by, cx),
        Act::Remove => canvas.remove_text(id, cx),
        Act::New => match canvas.new_text(cx) {
            Some(new) => canvas.hold_text(new, cx),
            None => cx.say(Env::of(ui).words::<EditWords>().full.as_str()),
        },
    }
}
