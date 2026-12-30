//! The part Outlines: the canvas with its tools and its foot, and the numbers beside it.

use egui::{Align, Align2, FontId, Key as Press, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_canvas::lone::{LEAST, MOST};
use glyphcraft_kit::controls::{button_if, check, icon_button, pick, words_in};
use glyphcraft_kit::engine::model::metric;
use glyphcraft_kit::{Cx, Look, Tool, gap, icons, size};
use glyphcraft_scan::Kind;
use glyphcraft_widgets::fields::Num;

use crate::board::{Board, corner, frame};
use crate::drawings::Drawings;
use crate::numbers::{Existing, Field, Key, Outlines};
use crate::work::State;

const RAIL: f32 = 31.0;
const FOOT: f32 = 30.0;
/// From one tool to the next, and from one row of the numbers to the next.
const TOOL: f32 = 29.5;
const ROW: f32 = 33.5;
const FIELD: f32 = 108.0;
/// The x-height in a master that says none.
const USUAL: f64 = 500.0;
/// Changes of one field within this many seconds are one step of Undo.
const TOGETHER: f64 = 1.0;

const TOOLS: [(Tool, &str, &str, Press); 6] = [
    (Tool::Select, "tool-selection", "Select (V)", Press::V),
    (Tool::Pen, "tool-pen", "Pen (P)", Press::P),
    (Tool::Knife, "tool-knife", "Knife (E)", Press::E),
    (Tool::Measure, "tool-measure", "Measure (L)", Press::L),
    (Tool::Hand, "tool-hand", "Hand (H)", Press::H),
    (Tool::Zoom, "tool-zoom", "Zoom (Z)", Press::Z),
];

/// What the last step was made with: a field, the selection, and when.
type Last = (&'static str, Vec<Key>, f64);

pub struct Part {
    pub board: Board,
    pub drawings: Drawings,
    originals: bool,
    last: Option<Last>,
    pub said: Option<String>,
}

impl Default for Part {
    fn default() -> Self {
        Part { board: Board::default(), drawings: Drawings::default(), originals: true, last: None, said: None }
    }
}

/// A change of what is set; `more`: it belongs to the step before.
pub struct Change {
    pub outlines: Outlines,
    pub more: bool,
}

/// The master the letters go into.
pub fn master<'a>(cx: &Cx<'a>, outlines: &'a Outlines) -> Option<&'a str> {
    let own = outlines.master.as_deref().filter(|own| cx.font().is_some_and(|font| font.masters.iter().any(|master| master.id == *own)));
    own.or_else(|| cx.master())
}

pub fn x_height(cx: &Cx<'_>, outlines: &Outlines) -> f64 {
    let of_master = || {
        let font = cx.font()?;
        let master = font.master(master(cx, outlines)?).ok()?;
        Some(font.metric_pos(master, metric::X_HEIGHT, USUAL)).filter(|height| *height >= 1.0)
    };
    outlines.x_height.or_else(of_master).unwrap_or(USUAL)
}

/// One number for all, or the least and the largest.
enum Shared {
    None,
    One(f64),
    Range(f64, f64),
}

fn shared(numbers: impl Iterator<Item = f64>) -> Shared {
    let mut out = Shared::None;
    for number in numbers {
        out = match out {
            Shared::None => Shared::One(number),
            Shared::One(one) if one == number => Shared::One(one),
            Shared::One(one) => Shared::Range(one.min(number), one.max(number)),
            Shared::Range(least, most) => Shared::Range(least.min(number), most.max(number)),
        };
    }
    out
}

impl Part {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, right: Rect, state: &State, outlines: &Outlines) -> Option<Change> {
        let look = Look::of(ui);
        let height = x_height(cx, outlines);
        let foot = rect.with_min_y(rect.bottom() - size::row(FOOT));
        let rail = Rect::from_min_max(rect.min, pos2(rect.left() + RAIL, foot.top()));
        let room = Rect::from_min_max(pos2(rail.right() + 1.0, rect.top() + 1.0), pos2(rect.right() - 1.0, foot.top() - 1.0));
        frame(ui, rect, rail, foot, &look);
        self.tools(ui, rail, &look);
        let mut next = outlines.clone();
        let mut what = None;
        let done = self.board.show(ui, room, state, &mut self.drawings, height, self.originals);
        corner(ui, rect, &look);
        if let Some((key, shapes)) = done.by_hand {
            next.draw_by_hand(key, shapes, height);
            what = Some("by hand");
        }
        self.said = done.said.or(self.said.take().filter(|_| !ui.input(|input| input.pointer.any_pressed())));
        self.foot(ui, foot, room, state, &look);
        let print = state.reading.kind() == Kind::Print;
        if let Some(field) = self.numbers(ui, cx, right, &mut next, print, height) {
            what = Some(field);
        }
        let what = what?;
        let (now, down) = ui.input(|input| (input.time, input.pointer.any_down() || input.pointer.any_released()));
        let selected = self.board.selected(&self.drawings);
        let more =
            what != "by hand" && self.last.as_ref().is_some_and(|(field, of, at)| *field == what && *of == selected && (now - at < TOGETHER || down));
        self.last = Some((what, selected, now));
        Some(Change { outlines: next, more })
    }

    fn tools(&mut self, ui: &mut Ui, rail: Rect, look: &Look) {
        let types = ui.ctx().egui_wants_keyboard_input();
        for (at, (tool, icon, name, key)) in TOOLS.into_iter().enumerate() {
            let place = Rect::from_min_size(pos2(rail.left() + 3.0, rail.top() + 6.0 + TOOL * at as f32), vec2(26.0, 26.0));
            let own = ui.interact(place, ui.scope_id().with(("tool", icon)), Sense::click());
            let on = self.board.tool == tool;
            own.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, on, name));
            if on {
                ui.painter().rect_filled(place, size::RADIUS, look.fill);
            } else if own.hovered() {
                ui.painter().rect_filled(place, size::RADIUS, look.hover);
            }
            icons::paint(ui.painter(), place.center(), icon, size::ICON, if on { look.on_hold } else { look.icon });
            let pressed = !types && !self.board.is_busy() && ui.input(|input| input.modifiers.is_none() && input.key_pressed(key));
            if own.on_hover_text(name).clicked() || pressed {
                self.board.tool = tool;
            }
        }
    }

    fn foot(&mut self, ui: &mut Ui, foot: Rect, room: Rect, state: &State, look: &Look) {
        let inner = foot.shrink2(vec2(gap::s(), 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner).id_salt("board.foot").layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = gap::s();
            let all = self.drawings.list.len();
            if button_if(ui, "Select All", all > 0) {
                self.board.select_all(true);
            }
            let words = format!("{} of {all}", self.board.selected(&self.drawings).len());
            let from = ui.cursor().left();
            let place = Rect::from_min_max(pos2(from, foot.top()), pos2(from + 80.0, foot.bottom()));
            words_in(ui, place, &words, FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
            if let Some(said) = &self.said {
                let place = Rect::from_min_max(pos2(from + 88.0, foot.top()), pos2(inner.right() - 160.0, foot.bottom()));
                words_in(ui, place, said, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
            }
        });
        ui.scope_builder(UiBuilder::new().max_rect(inner).id_salt("board.zoom").layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = gap::xs();
            glyphcraft_kit::controls::caption(ui, "%");
            let sign = ui.min_rect();
            let zoom = Num::new("Zoom", self.board.percent()).decimals(0).held(sign).between(LEAST * 100.0, MOST * 100.0).grows();
            if let Some(percent) = zoom.show(ui, 68.0).filter(|percent| *percent > 0.0) {
                self.board.zoom_to(percent, room);
            }
            if icon_button(ui, "fit-glyph", "Zoom to Letter", true) {
                self.board.fit_letter(state, room);
            }
            if icon_button(ui, "fit-line", "Zoom to Line", true) {
                self.board.fit_line(room);
            }
        });
    }

    /// The numbers and what else is set. Gives the name of what was changed.
    fn numbers(&mut self, ui: &mut Ui, cx: &Cx<'_>, right: Rect, next: &mut Outlines, print: bool, height: f64) -> Option<&'static str> {
        let look = Look::of(ui);
        let words = FontId::proportional(size::WORDS);
        let row = |at: f32| Rect::from_min_size(right.min + vec2(0.0, at), vec2(right.width(), size::control() + 2.0));
        let field = |at: f32| row(at).with_min_x(right.right() - FIELD);
        let selected = self.board.selected(&self.drawings);
        let every: Vec<Key> =
            if selected.is_empty() { self.drawings.list.iter().map(|drawing| drawing.key.clone()).collect() } else { selected.clone() };
        let (by_hand, traced): (Vec<Key>, Vec<Key>) = every.into_iter().partition(|key| next.by_hand(key).is_some());
        let enabled = by_hand.is_empty() || !traced.is_empty();
        let of = if enabled { &traced } else { &by_hand };
        let of_all = next.of_all(print);
        let numbers = || of.iter().map(|key| next.numbers(key)).chain(of.is_empty().then_some(of_all));
        let stems = |upright: bool| {
            let set = |key: &Key| if upright { next.numbers(key).upright } else { next.numbers(key).level };
            shared(
                of.iter().flat_map(|key| set(key).map_or_else(|| self.drawings.stems(key, upright).map(f64::round).collect(), |width| vec![width])),
            )
        };
        let tidy = (Field::Tidy, "Tidy", "Tidy", "similar", shared(numbers().map(|own| own.tidy)), (0.0, 100.0));
        let rows = [
            (Field::Tolerance, "Tolerance", "Tolerance", "node-smooth", shared(numbers().map(|own| own.tolerance_at(height))), (0.5, 200.0)),
            (Field::Corners, "Corners", "Corners", "node-corner", shared(numbers().map(|own| own.corners)), (6.0, 174.0)),
            (Field::Offset, "Offset", "Offset", "expand", shared(numbers().map(|own| own.offset)), (-200.0, 200.0)),
            (Field::Upright, "Stems", "Upright Stems", "stem-vertical", stems(true), (1.0, 1000.0)),
            (Field::Level, "", "Level Stems", "stem-horizontal", stems(false), (1.0, 1000.0)),
        ];
        let rows = rows.into_iter().chain((!print).then_some(tidy));
        let mut given = None;
        let mut top = 0.0;
        // Another selection is another field: what is typed in one never goes to the letters of the next.
        let whose = format!("{:?}", selected.iter().take(40).collect::<Vec<_>>());
        for (what, label, name, icon, now, (least, most)) in rows {
            words_in(ui, row(top), label, words.clone(), if enabled { look.text } else { look.quiet.gamma_multiply(0.6) }, Align2::LEFT_CENTER);
            let range = if let Shared::Range(least, most) = now { format!("({}\u{2013}{})", least.round(), most.round()) } else { String::new() };
            let num = match now {
                Shared::None => Num::maybe(name, None).from_empty(0.0),
                Shared::One(one) => Num::maybe(name, Some(one)),
                Shared::Range(..) => Num::shared(name, None).range(&range),
            };
            // A letter without a straight stem has nothing to set.
            let enabled = enabled && !matches!(now, Shared::None);
            let num = num.icon(icon).decimals(if what == Field::Tidy { 0 } else { 1 }).between(least, most).enabled(enabled).of(&whose);
            let num = match what {
                Field::Corners => num.unit("°"),
                Field::Tidy => num.unit("%"),
                _ => num,
            };
            ui.scope_builder(UiBuilder::new().max_rect(field(top)).id_salt(name).layout(Layout::left_to_right(Align::Center)), |ui| {
                if let Some(value) = num.entered(ui, FIELD) {
                    given = Some((what, name, value.map(|value| if what == Field::Tidy { value.round() } else { value }.clamp(least, most))));
                }
            });
            top += size::row(ROW);
        }
        let mut changed = None;
        if let Some((what, name, value)) = given {
            // An emptied field: as at the start.
            next.set(print, &selected, what, value);
            changed = Some(name);
        }
        if !selected.is_empty() && !by_hand.is_empty() {
            let place = Rect::from_min_size(right.min + vec2(0.0, top + 3.0), vec2(right.width(), size::control() + 2.0));
            ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("again").layout(Layout::top_down_justified(Align::Center)), |ui| {
                if button_if(ui, "Trace Again", true) {
                    next.trace_again(&by_hand);
                    self.board.forget();
                    changed = Some("Trace Again");
                }
            });
            top += size::row(ROW) + 6.0;
        }
        let rule = |ui: &Ui, top: f32| ui.painter().hline(right.x_range(), right.top() + top, look.rule());
        rule(ui, top + 4.0);
        top += 17.0;
        words_in(ui, row(top), "x-Height", words.clone(), look.text, Align2::LEFT_CENTER);
        ui.scope_builder(UiBuilder::new().max_rect(field(top)).id_salt("x-height").layout(Layout::left_to_right(Align::Center)), |ui| {
            let num = Num::maybe("x-Height", Some(height)).icon("x-height").decimals(1).between(10.0, 4000.0);
            if let Some(value) = num.entered(ui, FIELD) {
                next.x_height = value.map(|value| value.clamp(10.0, 4000.0));
                changed = Some("x-Height");
            }
        });
        top += size::row(ROW) + 3.0;
        let ticked = |ui: &mut Ui, top: f32, label: &str, on: bool| {
            ui.scope_builder(UiBuilder::new().max_rect(row(top)).id_salt(label).layout(Layout::left_to_right(Align::Center)), |ui| {
                check(ui, label, on)
            })
            .inner
        };
        if !print {
            if let Some(on) = ticked(ui, top, "Alternates in turn", next.in_turn) {
                next.in_turn = on;
                changed = Some("Alternates in turn");
            }
            top += size::row(ROW);
        }
        rule(ui, top);
        top += 11.0;
        if let Some(on) = ticked(ui, top, "Show originals", self.originals) {
            self.originals = on;
        }
        top += size::row(ROW) + 5.0;
        rule(ui, top);
        top += 13.0;
        let masters = cx.font().map(|font| font.masters.as_slice()).unwrap_or_default();
        words_in(ui, row(top), "Master", words.clone(), look.text, Align2::LEFT_CENTER);
        let names: Vec<String> = masters.iter().map(|master| master.name.clone()).collect();
        let now = master(cx, next).and_then(|own| masters.iter().position(|master| master.id == own)).unwrap_or(0);
        ui.scope_builder(UiBuilder::new().max_rect(row(top).with_min_x(right.right() - 118.0)).id_salt("master"), |ui| {
            if let Some(master) = pick(ui, "Master", now, &names, 118.0).and_then(|at| masters.get(at)) {
                next.master = Some(master.id.clone());
                changed = Some("Master");
            }
        });
        top += size::row(ROW) + 6.0;
        words_in(ui, row(top), "Existing glyphs", words, look.text, Align2::LEFT_CENTER);
        let names = Existing::ALL.map(|(_, name, _)| name.to_owned());
        let now = Existing::ALL.iter().position(|(own, ..)| *own == next.existing).unwrap_or(0);
        ui.scope_builder(UiBuilder::new().max_rect(row(top).with_min_x(right.right() - 102.0)).id_salt("existing"), |ui| {
            if let Some((existing, ..)) = pick(ui, "Existing glyphs", now, &names, 102.0).and_then(|at| Existing::ALL.get(at)) {
                next.existing = *existing;
                changed = Some("Existing glyphs");
            }
        });
        changed
    }
}
