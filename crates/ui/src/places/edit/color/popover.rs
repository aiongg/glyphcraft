//! The colors one chooses from, at the swatch that was pressed: the text color, a new one, the rows of the palette that
//! shows, and the picker for the chosen one. A chain with a number says how many layers change with it; a press on it gives
//! this one a color of its own.

use craft::behavior::{EditEvent, GesturePhase};
use craft::color_ui::ui::{ColorPicker, PickedColor};
use craft::ui::contract::{Bind, ShowContainer as _};
use craft::ui::popover::Popover;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::windows::WindowHost;
use egui::{Color32, Key, Response, Stroke, Ui, vec2};
use glyphcraft_engine::color::Rgba;

use super::{ColorWords, Paint, Scheme};
use crate::app::appearance::in_window;
use crate::canvas::color::swatch::{of_srgba, picked, shade};
use crate::places::kit::panel::Turn;
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, gap, size};

/// The colors in a line, and the lines that show before they scroll.
const ACROSS: usize = 10;
const LINES: usize = 6;
/// The height of a line.
const LINE: f32 = 24.0;

/// What the hand did on one of craft's controls, with what `read` makes of its value.
pub fn turn<T, U>(event: &EditEvent<U>, read: impl Fn(&U) -> T) -> Option<Turn<T>> {
    let value = event.value().map(read);
    match event.phase() {
        None => value.map(Turn::Put),
        Some(GesturePhase::Begin) => Some(Turn::Begin),
        Some(GesturePhase::Update) => value.map(Turn::To),
        Some(GesturePhase::Commit) => value.map(Turn::Done),
        Some(GesturePhase::Cancel) => Some(Turn::Back),
        _ => None,
    }
}

/// What was pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Paint(Paint),
    New,
    /// It gets a color of its own.
    Alone,
    Turn(Turn<Rgba>),
}

/// A swatch one presses for its colors.
pub fn swatch(ui: &mut Ui, name: &str, fill: Option<Color32>) -> Response {
    let look = &Look::of(ui);
    let rect = ui.allocate_space(vec2(LINE, size::control())).1;
    let response = kit::press(ui, rect, ui.scope_id().with(("swatch", kit::key(ui, name))), name, true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
    }
    ui.painter().circle(rect.center(), 7.0, fill.unwrap_or(look.paper), Stroke::new(1.0, look.edge));
    kit::controls::focus_ring(ui, &response, rect, look);
    response.on_hover_text(name)
}

/// The same mark for a color that is as it is.
pub fn still(ui: &mut Ui, fill: Color32) {
    let look = &Look::of(ui);
    let rect = ui.allocate_space(vec2(LINE, size::control())).1;
    ui.painter().circle(rect.center(), 7.0, fill, Stroke::new(1.0, look.edge));
}

/// Shows the popover while `open`, for a thing painted in `now`, whose color `shared` layers have.
pub fn show(ui: &mut Ui, opener: &Response, open: &mut bool, scheme: &Scheme, now: Paint, shared: usize) -> Vec<Pick> {
    let words = Env::of(ui).words::<ColorWords>();
    let picks = over(ui, opener, open, words.change_color.as_str(), |ui| {
        let look = &Look::of(ui);
        let mut picks = Vec::new();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::XS, 0.0);
            if kit::dot(ui, words.text_color.as_str(), Some(look.ink), now == Paint::Text) {
                picks.push(Pick::Paint(Paint::Text));
            }
            if kit::icon_button(ui, Icon::Plus, words.new_color.as_str(), "", None, true).clicked() {
                picks.push(Pick::New);
            }
            if shared > 1 {
                let text = shared.to_string();
                let rect = ui.allocate_space(kit::badge_size(ui, &text)).1;
                let id = ui.scope_id().with("shared");
                if kit::badge(ui, rect.center(), id, false, &text, words.own_color.as_str(), "", true).clicked() {
                    picks.push(Pick::Alone);
                }
            }
        });
        if let Some(paint) = rows(ui, scheme, now, &words) {
            picks.push(Pick::Paint(paint));
        }
        let color = match now {
            Paint::Text => None,
            Paint::Row(row) => scheme.row(row),
            Paint::Own(c) => Some(c),
        };
        if let Some(color) = color {
            ui.add_space(gap::S);
            let which = if let Paint::Row(row) = now { Some(row) } else { None };
            picks.extend(picker(ui, which, color, &words).into_iter().map(Pick::Turn));
        }
        picks
    });
    picks.unwrap_or_default()
}

/// Shows the picker alone while `open`, for the color of the row `row` of a palette.
pub fn of_row(ui: &mut Ui, opener: &Response, open: &mut bool, row: u16, color: Rgba) -> Vec<Turn<Rgba>> {
    let words = Env::of(ui).words::<ColorWords>();
    let turns = over(ui, opener, open, words.change_color.as_str(), |ui| picker(ui, Some(row), color, &words));
    turns.unwrap_or_default()
}

/// The popover `name` at `opener`. Enter, Escape and a press beside it close it, and nothing else: a change of the color is a
/// command, and the swatch may move while one types.
fn over<R>(ui: &mut Ui, opener: &Response, open: &mut bool, name: &str, mut add: impl FnMut(&mut Ui) -> R) -> Option<R> {
    let out = Popover::new(name.to_string(), Bind::bound(&mut *open)).opened_by(opener).close_on_enter(true);
    let out = out.overlay(|mut overlay| {
        overlay.dismiss = overlay.dismiss.commands(false).opener_out_of_view(false);
        overlay
    });
    let mut entered = false;
    let out = in_window(ui, opener.id.with("popover"), |ui| {
        out.show(ui, |ui, _| {
            // The field of the color code keeps Enter to itself, so the window does not hear of it.
            entered |= WindowHost::of(ui.ctx()).typing() && ui.input(|i| i.key_pressed(Key::Enter));
            add(ui)
        })
    });
    if entered {
        *open = false;
        kit::end_typing(ui.ctx());
    }
    out.inner
}

/// The picker with its opacity. Another row (`which`) is another picker: it does not keep the hue of the last one.
fn picker(ui: &mut Ui, which: Option<u16>, color: Rgba, words: &ColorWords) -> Vec<Turn<Rgba>> {
    let events =
        ui.push_id(("picker", which), |ui| ColorPicker::new(words.change_color.clone(), Bind::given(picked(color))).alpha(true).show(ui).events);
    events.inner.iter().filter_map(|event| turn(event, |p: &PickedColor| of_srgba(p.color))).collect()
}

/// The colors of the palette that shows; the one that was pressed.
fn rows(ui: &mut Ui, scheme: &Scheme, now: Paint, words: &ColorWords) -> Option<Paint> {
    let colors = scheme.palettes.palette(scheme.shown).unwrap_or_default();
    let lines = colors.len().div_ceil(ACROSS);
    let mut pressed = None;
    let mut line = |ui: &mut Ui, at: usize| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
            for (i, color) in colors.iter().enumerate().skip(at * ACROSS).take(ACROSS) {
                let Ok(row) = u16::try_from(i) else { continue };
                let name = words.palette_color.fill(&[("number", (i + 1).to_string().as_str())]);
                if kit::dot(ui, &name, Some(shade(*color)), now == Paint::Row(row)) {
                    pressed = Some(Paint::Row(row));
                }
            }
        });
    };
    if lines <= LINES {
        for at in 0..lines {
            line(ui, at);
        }
    } else {
        let scroll = egui::ScrollArea::vertical().id_salt(kit::scroll_id(ui, "colors")).max_height(LINE * LINES as f32);
        scroll.show_rows(ui, LINE, lines, |ui, shown| {
            for at in shown {
                line(ui, at);
            }
        });
    }
    pressed
}
