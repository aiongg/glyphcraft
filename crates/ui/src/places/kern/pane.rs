//! The right pane of Kern: the closest and the farthest pair of both groups, the letters that share the value, and the
//! pairs with a value of their own.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};

use super::near::Kin;
use super::reading::{reads, to_left};
use super::values::{self, Pair};
use super::{Kern, KernWords, Mode, call, fill, show, signed};
use crate::places::kit::{self, Chip, lay, number, press_on, say};
use crate::places::shared::cell;
use crate::places::shared::line::{Line, Side, Stage};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most letters shown of a group, and most pairs with a value of their own.
const MEMBERS: usize = 26;
const OWN: usize = 12;
/// The size of a letter of a group, of a pair with its own value, and of the closest and the farthest pair.
const LETTER: f32 = 26.0;
const PAIR: f32 = 32.0;
const FAR: f32 = 84.0;

impl Kern {
    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let Some(pair) = self.pair.clone().filter(|p| reads(&cx.view, p).is_some()) else { return };
        let words = Env::of(ui).words::<KernWords>();
        let kin = self.kin(cx, &pair);
        let mut picked: Option<Pair> = None;
        if let (Some(near), Some(far)) = (kin.first(), kin.last())
            && ((far.gap - near.gap).round() > 0.0 || near.touch)
        {
            inset(ui, gap::L, |ui| {
                ui.add_space(gap::L);
                let row = ui.allocate_space(vec2(ui.available_width(), 118.0)).1;
                let half = row.width() / 2.0;
                let (left, right) = (
                    Rect::from_min_max(row.min, pos2(row.left() + half, row.bottom())),
                    Rect::from_min_max(pos2(row.left() + half, row.top()), row.max),
                );
                for (rect, kin, title) in [(left, near, words.closest.as_str()), (right, far, words.farthest.as_str())] {
                    if extreme(ui, cx, rect, kin, title, &words) {
                        picked = Some(kin.pair.clone());
                    }
                }
            });
            let look = Look::of(ui);
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), look.rule());
        }
        cx.section(ui, "applies", words.applies.as_str(), None, false, |ui, cx| {
            // The letter read first comes first.
            let sides = if to_left(&cx.view, &pair) { [Side::Right, Side::Left] } else { [Side::Left, Side::Right] };
            for side in sides {
                if let Some(other) = self.who(ui, cx, &pair, side, &words) {
                    picked = Some(other);
                }
                ui.add_space(gap::M);
            }
        });
        let own: Vec<&Kin> = kin.iter().filter(|k| k.own).collect();
        if !own.is_empty() {
            cx.section(ui, "own values", words.own_values.as_str(), Some(own.len()), false, |ui, cx| {
                if let Some(other) = own_values(ui, cx, &own) {
                    picked = Some(other);
                }
            });
        }
        if let Some(pair) = picked {
            self.mode = Mode::Pairs;
            self.hold(pair, cx);
        }
    }

    /// The letters that share the value on one side; returns the pair with the one that was pressed.
    fn who(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, pair: &Pair, side: Side, words: &KernWords) -> Option<Pair> {
        let look = Look::of(ui);
        let alone = self.alone(cx, pair).has(side);
        let members = values::members(&cx.view, pair, side);
        let own = Arc::clone(values::letter(pair, side));
        let many = members.len() > 1;
        if many {
            let text = fill(words.only.as_str(), "letter", &call(&cx.view, &own));
            if only_button(ui, &text, if side == Side::Left { "Q" } else { "E" }, words.only_tip.as_str(), alone) {
                self.toggle_only(side, cx, words);
            }
            ui.add_space(gap::XS);
        }
        let shown = if alone { 1 } else { MEMBERS };
        let list: Vec<Chip> = members.iter().take(shown).map(|n| Chip { name: Arc::clone(n), held: *n == own, ..Chip::default() }).collect();
        let more = if alone { 0 } else { members.len().saturating_sub(shown) };
        let quiet = if more > 0 {
            fill(words.and_more.as_str(), "count", &more.to_string())
        } else if !many || alone {
            words.alone.as_str().to_string()
        } else {
            String::new()
        };
        let name = if side == Side::Left { "kern left" } else { "kern right" };
        let picked = kit::chips(ui, name, &cx.view, cx.ink, &list, LETTER, |ui| {
            if !quiet.is_empty() {
                let wide = lay(ui.painter(), &quiet, font(size::CAPTION), look.quiet).size().x;
                let rect = ui.allocate_space(vec2(wide + gap::S, LETTER + 2.0)).1;
                say(ui, pos2(rect.left() + gap::XS, rect.center().y), Align2::LEFT_CENTER, &quiet, font(size::CAPTION), look.quiet);
            }
        });
        ui.add_space(gap::XS);
        let group = fill(words.open_group.as_str(), "letter", &call(&cx.view, &own));
        if ui.push_id(name, |ui| kit::button(ui, &group, false, true).clicked()).inner {
            self.open_group(side, &own, cx);
        }
        let picked = picked.filter(|n| *n != own)?;
        Some(if side == Side::Left { (picked, Arc::clone(&pair.1)) } else { (Arc::clone(&pair.0), picked) })
    }
}

/// Where the closest and the farthest pair stand, from the top of their row.
const PAIR_LINE: f32 = 94.0;

/// The closest or the farthest pair, large. Returns whether it was pressed.
fn extreme(ui: &mut Ui, cx: &PlaceCx<'_>, rect: Rect, kin: &Kin, title: &str, words: &KernWords) -> bool {
    let look = Look::of(ui);
    let touch = kin.touch;
    let text = if touch { words.touching.as_str().to_string() } else { fill(words.apart.as_str(), "units", &number(kin.gap.round())) };
    let name = format!("{title} {} {text}", show(&cx.view, &kin.pair));
    let response = press_on(ui, rect, ui.scope_id().with(("extreme", title)), &name, true, false);
    if response.hovered() {
        ui.painter().rect_filled(rect.expand2(vec2(gap::XS, 0.0)), look.radius, look.hover);
    }
    say(ui, pos2(rect.left(), rect.top() + 8.0), Align2::LEFT_CENTER, title, bold(size::SMALL), look.text);
    let colour = if touch { look.bad } else { look.quiet };
    say(ui, pos2(rect.left(), rect.top() + 24.0), Align2::LEFT_CENTER, &text, font(size::SMALL), colour);
    let line = Line::of(&cx.view, &[&kin.pair.0, &kin.pair.1]);
    // An accent stays clear of the words above, a mark below inside the row.
    let bounds = || line.letters.iter().filter_map(|l| l.letter.bounds);
    let (above, below) = (bounds().fold(0.0, |m: f64, b| m.max(b.y1)), bounds().fold(0.0, |m: f64, b| m.max(-b.y0)));
    let scale = (FAR / cx.view.em() as f32)
        .min((rect.width() - gap::S).max(10.0) / line.width.max(1.0) as f32)
        .min((PAIR_LINE - 36.0) / above.max(1.0) as f32)
        .min((rect.height() - PAIR_LINE) / below.max(1.0) as f32);
    let clip = ui.painter().with_clip_rect(rect.expand2(vec2(gap::XS, 0.0)).intersect(ui.clip_rect()));
    let ink = if touch { look.bad } else { look.ink };
    let stage = Stage { origin: pos2(rect.left(), rect.top() + PAIR_LINE), scale };
    cell::line(&clip, look, &cx.view, cx.ink, &line, stage, ink);
    response.clicked()
}

/// The switch that kerns one letter alone, with its key.
fn only_button(ui: &mut Ui, text: &str, key: &str, tip: &str, on: bool) -> bool {
    let look = Look::of(ui);
    let colour = if on { look.hold } else { look.text };
    let words = lay(ui.painter(), text, font(size::SMALL), colour);
    let cap = lay(ui.painter(), key, font(size::CAPTION), look.quiet);
    let width = words.size().x + cap.size().x + 3.0 * gap::S + 10.0;
    let rect = ui.allocate_space(vec2(width, size::line(26.0))).1;
    let response = press_on(ui, rect, ui.scope_id().with(("only", key)), text, true, on);
    let fill = if on {
        look.soft
    } else if response.hovered() {
        look.hover
    } else {
        look.paper
    };
    ui.painter().rect(rect, look.radius, fill, look.control_edge(on), egui::StrokeKind::Inside);
    kit::controls::focus_ring(ui, &response, rect, look);
    let at = Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + gap::S, rect.center().y), words.size()).min;
    let edge = rect.left() + 2.0 * gap::S + words.size().x;
    ui.painter().galley(at, words, colour);
    let frame = Rect::from_min_size(pos2(edge, rect.center().y - 8.5), vec2(cap.size().x + 10.0, 17.0));
    ui.painter().rect(frame, gap::XS, look.paper, look.control_edge(false), egui::StrokeKind::Inside);
    ui.painter().galley(Align2::CENTER_CENTER.anchor_size(frame.center(), cap.size()).min, cap, look.quiet);
    response.on_hover_text(tip).clicked()
}

/// The pairs with a value of their own, each with it; returns the one that was pressed.
fn own_values(ui: &mut Ui, cx: &PlaceCx<'_>, list: &[&Kin]) -> Option<Pair> {
    let look = Look::of(ui);
    let scale = PAIR / cx.view.em() as f32;
    let columns = 4usize;
    let width = ui.available_width() / columns as f32;
    let shown = list.len().min(OWN);
    let area = ui.allocate_space(vec2(ui.available_width(), shown.div_ceil(columns) as f32 * 52.0)).1;
    let mut picked = None;
    for (i, kin) in list.iter().take(shown).enumerate() {
        let at = vec2((i % columns) as f32 * width, (i / columns) as f32 * 52.0);
        let rect = Rect::from_min_size(area.min + at, vec2(width, 52.0));
        let text = signed(kin.value.round());
        let name = format!("{} {text}", show(&cx.view, &kin.pair));
        let response = press_on(ui, rect, ui.scope_id().with(("own", i)), &name, true, false);
        if response.hovered() {
            ui.painter().rect_filled(rect, look.radius_chip, look.hover);
        }
        let line = Line::of(&cx.view, &[&kin.pair.0, &kin.pair.1]);
        let scale = scale.min((width - 6.0).max(6.0) / line.width.max(1.0) as f32);
        let x = rect.center().x - line.width as f32 * scale / 2.0;
        let stage = Stage { origin: pos2(x, rect.top() + 29.0), scale };
        cell::line(ui.painter(), look, &cx.view, cx.ink, &line, stage, look.ink);
        say(ui, pos2(rect.center().x, rect.bottom() - 8.0), Align2::CENTER_CENTER, &text, font(size::CAPTION), look.quiet);
        if response.clicked() {
            picked = Some(kin.pair.clone());
        }
    }
    picked
}
