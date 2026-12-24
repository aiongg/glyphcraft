//! The options row of the Kerning tool: both letters with the value between them, and beside each letter how many move
//! with it. The letters stand as on the paper, so of a pair read from right to left the first one stands at the right.

use craft::ui::runtime::env::Env;
use egui::{Align2, Pos2, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;

use super::super::Canvas;
use super::reading::{reads, to_left};
use super::values::{self, Pair};
use super::{Kern, KernToolWords, Target, call, fill, locked, signed, value};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon, press, say};
use crate::places::shared::cell;
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::shared::words::PICKER;
use crate::places::tokens::{Look, font, gap, size};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, select_entries};

/// The letters of the pair.
const SMALL: f32 = 24.0;
/// The field of the value, and a button beside it.
const FIELD: f32 = 58.0;
const STEP: f32 = 20.0;

/// Words over as many lines as they take.
pub(super) fn wrapped(ui: &mut Ui, text: &str, face: egui::FontId, colour: egui::Color32) {
    let galley = ui.painter().layout(text.to_string(), face, colour, ui.available_width().max(40.0));
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y)).1;
    ui.painter().galley(rect.min, galley, colour);
}

/// The letter `name` in the middle of `room`, `em` points to the em or as much smaller as it takes to fit. One that draws
/// nothing stands there pale.
fn letter(ui: &Ui, ink: &Ink, view: &View, name: &str, room: Rect, em: f32) {
    let look = Look::of(ui);
    let drawn = view.get(name);
    let Some(bounds) = drawn.bounds.filter(|b| b.x0.is_finite() && b.x1.is_finite() && b.y0.is_finite() && b.y1.is_finite()) else {
        cell::pale(ui.painter(), look, view, name, room);
        return;
    };
    let (up, down) = (room.height() * 0.78, room.height() * 0.22);
    let fits = |have: f32, takes: f64| if takes > 0.0 { have / takes as f32 } else { f32::INFINITY };
    let scale = (em / view.em() as f32).min(fits(room.width(), bounds.x1 - bounds.x0)).min(fits(up, bounds.y1)).min(fits(down, -bounds.y0));
    let left = room.center().x - (bounds.x0 + bounds.x1) as f32 / 2.0 * scale;
    ink.letter(ui.painter(), &drawn, pos2(left, room.top() + up), scale, look.ink);
}

/// A letter of the pair in the options row.
fn small(ui: &mut Ui, ink: &Ink, t: &Target, side: Side) {
    let name = values::letter(&t.pair, side);
    let wide = t.view.get(name).width as f32 * SMALL / t.view.em() as f32;
    let rect = ui.allocate_space(vec2(wide.clamp(SMALL, 2.0 * SMALL), size::control())).1;
    letter(ui, ink, &t.view, name, rect, SMALL);
}

/// Whether `word` stands in feature code as a word of its own.
fn has(code: &str, word: &str) -> bool {
    code.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))).any(|w| w == word)
}

/// The entry of the font's feature code that most likely moves the pair: written by hand, with a rule that moves letters,
/// and before others one that names a letter of the pair.
fn moving_entry(view: &View, pair: &Pair) -> Option<EntryKey> {
    let entries = || {
        let all = view.doc.font.features.features.iter().enumerate();
        all.filter(|(_, e)| !e.automatic && !e.disabled && (has(&e.code, "pos") || has(&e.code, "position")))
    };
    let named = entries().find(|(_, e)| has(&e.code, &pair.0) || has(&e.code, &pair.1));
    let (index, entry) = named.or_else(|| entries().next())?;
    Some(EntryKey { kind: EntryKind::Feature, name: entry.name.clone(), index })
}

/// What stands beside the value of the pair.
enum Aside {
    /// The text has its kerning off.
    Off,
    /// Feature code moves the gap too, by so many units.
    Code(f64),
}

impl Kern {
    /// Both letters with their signs, the value and its steps: what one needs with every panel closed.
    pub(super) fn row(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        let Some(t) = self.target(canvas) else { return };
        let high = size::control();
        ui.spacing_mut().item_spacing.x = gap::XS;
        for side in [Side::Left, Side::Right] {
            if side == Side::Right {
                let rect = ui.allocate_space(vec2(FIELD + 2.0 * STEP, high)).1;
                self.value_in(ui, rect, canvas, cx, &t, "row", &words);
            }
            // The signs stand between the letters and the value.
            if side == Side::Left {
                small(ui, cx.ink, &t, side);
            }
            if let Some((_, text)) = self.sign_of(&t, side) {
                let wide = kit::badge_size(ui, &text).x;
                let rect = ui.allocate_space(vec2(wide, high)).1;
                self.badge(ui, rect.center(), canvas, cx, &t, side, "row", &words);
            }
            if side == Side::Right {
                small(ui, cx.ink, &t, side);
            }
        }
        if let Some(aside) = Self::aside(&t, canvas) {
            let wide = kit::lay(ui.painter(), &Self::says(&aside, &words), font(size::SMALL), Look::of(ui).text).size().x + 2.0 * gap::S;
            let rect = ui.allocate_space(vec2(wide, high)).1;
            Self::aside_in(ui, rect, &aside, &t, cx, "row", &words);
        }
        ui.add_space(gap::M);
        if kit::icon_button(ui, Icon::Behind, words.behind.as_str(), "", Some(self.behind), true).clicked() {
            self.behind = !self.behind;
        }
        // The words a pair is offered in come from this list.
        if ui.available_width() >= PICKER + gap::M {
            ui.add_space(gap::M);
            if self.words.lists.picker(ui, cx)
                && let Some(pair) = self.asked.as_ref().filter(|asked| canvas.strip_id() == Some(asked.text)).map(|asked| asked.pair.clone())
            {
                // The pair in the strip stands in a word of that list at once.
                self.offer_pair(&pair, canvas, cx);
            }
        }
    }

    /// What the sign under a letter says: whether the letter is on its own, and the number. `None` for a letter that has
    /// nothing to follow.
    fn sign_of(&mut self, t: &Target, side: Side) -> Option<(bool, String)> {
        reads(&t.view, &t.pair)?;
        let reach = self.reach(t);
        let members = reach.at(side);
        let own = values::alone(&t.view, &t.pair).has(side);
        (own || members.shared()).then(|| (own, if own { "1".to_string() } else { members.linked.to_string() }))
    }

    /// The sign under a letter; a press takes the letter out of the group's value or gives it back.
    #[allow(clippy::too_many_arguments)]
    fn badge(
        &mut self,
        ui: &mut Ui,
        centre: Pos2,
        canvas: &Canvas,
        cx: &mut PlaceCx<'_>,
        t: &Target,
        side: Side,
        at: &'static str,
        words: &KernToolWords,
    ) {
        let Some((own, text)) = self.sign_of(t, side) else { return };
        let name = fill(if own { words.back.as_str() } else { words.only.as_str() }, "letter", &call(&t.view, values::letter(&t.pair, side)));
        let id = cx.slot.with(("kern sign", at, side == Side::Left));
        let key = if side == Side::Left { "Q" } else { "E" };
        if kit::badge(ui, centre, id, own, &text, &name, key, locked(&t.view).is_none()).clicked() {
            self.toggle_only(side, canvas, cx, words);
        }
    }

    /// The value in `rect` between its two steps, which go the way the second letter does. Where it cannot be changed it is
    /// a number with the reason.
    #[allow(clippy::too_many_arguments)]
    fn value_in(&mut self, ui: &mut Ui, rect: Rect, canvas: &Canvas, cx: &mut PlaceCx<'_>, t: &Target, at: &'static str, words: &KernToolWords) {
        let look = Look::of(ui);
        let fixed = |ui: &mut Ui, icon: Option<Icon>, text: &str, name: &str| {
            let response = ui.interact(rect, cx.slot.with(("kern fixed", at)), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name}: {text}")));
            match icon {
                Some(icon) => {
                    let wide = kit::mark_width(ui, text);
                    kit::mark(ui, pos2(rect.center().x - wide / 2.0, rect.center().y), icon, text, look.quiet);
                }
                None => {
                    say(ui, rect.center(), Align2::CENTER_CENTER, text, font(size::TEXT), look.quiet);
                }
            }
            response.on_hover_text(name);
        };
        if reads(&t.view, &t.pair).is_none() {
            fixed(ui, None, "–", words.turns.as_str());
            return;
        }
        let text = signed(value(&t.view, &t.pair));
        if let Some(from) = locked(&t.view) {
            fixed(ui, Some(Icon::Lock), &text, &fill(words.locked.as_str(), "weight", &from));
            return;
        }
        let field = Rect::from_center_size(rect.center(), vec2(rect.width() - 2.0 * STEP, size::control()));
        let id = cx.slot.with(("kern value", at, &t.pair));
        let typed = kit::typed_number(ui, field, id, words.value.as_str(), &text, "", false);
        self.typed_value(&typed, canvas, cx, words);
        let step = super::STEPS.first().copied().unwrap_or(5.0);
        let (closer, wider) = ((words.closer.as_str(), -step), (words.wider.as_str(), step));
        let (left, right) = if to_left(&t.view, &t.pair) { (wider, closer) } else { (closer, wider) };
        for (sign, x, (name, by)) in [("‹", field.left() - STEP / 2.0, left), ("›", field.right() + STEP / 2.0, right)] {
            let area = Rect::from_center_size(pos2(x, field.center().y), vec2(STEP, field.height()));
            let response = press(ui, area, cx.slot.with(("kern step", at, sign)), name, true);
            if response.hovered() {
                ui.painter().rect_filled(area, look.radius_chip, look.hover);
            }
            kit::controls::focus_ring(ui, &response, area, look);
            say(ui, area.center(), Align2::CENTER_CENTER, sign, font(20.0), look.icon);
            if response.on_hover_text(name).clicked() {
                self.nudge(by, canvas, cx, words);
            }
        }
    }

    fn aside(t: &Target, canvas: &Canvas) -> Option<Aside> {
        let line = canvas.laid.lines.get(t.line)?;
        if canvas.unkerned(line) {
            return Some(Aside::Off);
        }
        canvas.by_code(line, line.gaps.get(t.gap)?).map(Aside::Code)
    }

    fn says(aside: &Aside, words: &KernToolWords) -> String {
        match aside {
            Aside::Off => words.off.as_str().to_string(),
            Aside::Code(units) => format!("{{ }} {}", signed(*units)),
        }
    }

    /// Says beside the value that kerning is off, or what feature code adds; a press on that opens the rule in Features.
    fn aside_in(ui: &mut Ui, rect: Rect, aside: &Aside, t: &Target, cx: &mut PlaceCx<'_>, at: &'static str, words: &KernToolWords) {
        let look = Look::of(ui);
        let text = Self::says(aside, words);
        let galley = kit::text::lay_in(ui.painter(), &text, font(size::SMALL), look.warn, rect.width());
        let area = Rect::from_center_size(rect.center(), galley.size() + vec2(gap::S, gap::XS));
        let from = area.center() - galley.size() / 2.0;
        if matches!(aside, Aside::Off) {
            let response = ui.interact(area, cx.slot.with(("kern off", at)), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
            ui.painter().galley(from, galley, look.warn);
            return;
        }
        let name = words.open_rule.as_str();
        let response = press(ui, area, cx.slot.with(("kern code", at)), &format!("{name}, {text}"), true);
        if response.hovered() {
            ui.painter().rect_filled(area, look.radius_chip, look.hover);
        }
        kit::controls::focus_ring(ui, &response, area, look);
        ui.painter().galley(from, galley, look.warn);
        if response.on_hover_text(name).clicked() {
            if let Some(entry) = moving_entry(&t.view, &t.pair) {
                cx.edit(select_entries(&[entry]));
            }
            cx.go(crate::places::features::DEF.id, Value::Null);
        }
    }
}
