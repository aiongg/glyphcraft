//! What the options bars of all tools are made of: their parts in one row, how a tool's options are set, and the buttons at
//! the right end that every tool has.

use std::hash::Hash;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Id, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::view_state::switch_key;
use glyphcraft_model::shown_metrics::glyph_slant;
use glyphcraft_tools::ToolOptions;
use glyphcraft_tools::drag_aids::ALONG_SLANT_SETTING;
use serde_json::{Value, json};

use super::drawing::{change_every, several};
use super::{Edit, shows};
use crate::app::Msg;
use crate::canvas::tools::options::SET;
use crate::canvas::tools::{active_master, edited_glyph};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Button, IconButton, Number, Reach, Segment, Turn, segments};
use crate::places::kit::way::scroll_row;
use crate::places::kit::{self, Icon, Way, say};
use crate::places::shared::turned;
use crate::places::tokens::{Look, bold, font, part};
use crate::shell::every_master;

craft::ui::words! {
    /// The buttons every bar has.
    pub struct BarWords {
        every: "glyphcraftEditBar.every" = "Edit All Masters";
        /// The same beside its icon.
        all: "glyphcraftEditBar.all" = "All Masters";
        stems: "glyphcraftEditBar.stems" = "Show Stems";
        grid: "glyphcraftEditBar.grid" = "Snap to Grid";
        outlines: "glyphcraftEditBar.outlines" = "Snap to Outlines";
        /// The up and down keys follow the italic angle.
        slant: "glyphcraftEditBar.slant" = "Move Along Slant";
    }
}

/// The room at both sides of the words of a segment.
const INSET: f32 = 9.0;
/// The line between two groups, and the room at both of its sides.
const LINE: f32 = 18.0;
const BESIDE: f32 = 4.0;
/// The buttons at the right end, without the one of a slanted master.
const COMMON: usize = 5;
/// The narrowest window in which Edit All Masters has words.
const WITH_WORDS: f32 = 1280.0;
/// The grid of a font that sets none.
const GRID: f64 = 1.0;

/// The next `wide` points of the bar, as high as a field.
pub fn room(ui: &mut Ui, wide: f32) -> Rect {
    ui.allocate_space(vec2(wide, part::field())).1
}

pub fn line(ui: &mut Ui) {
    let rect = room(ui, 2.0 * BESIDE + 1.0);
    ui.painter().vline(rect.center().x, Rect::from_center_size(rect.center(), vec2(1.0, LINE)).y_range(), Look::of(ui).rule());
}

/// Quiet words before a control.
pub fn label(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let wide = kit::lay(ui.painter(), words, font(part::TEXT), look.quiet).size().x;
    let rect = room(ui, wide.ceil() + 2.0);
    let way = Way::of(rect);
    say(ui, way.pos(pos2(rect.left() + 2.0, rect.center().y)), way.anchor(Align2::LEFT_CENTER), words, font(part::TEXT), look.quiet);
}

pub fn number(ui: &mut Ui, number: Number<'_>, wide: f32) -> Option<Turn<f64>> {
    let rect = room(ui, wide);
    number.show(ui, rect)
}

/// Whether the button was pressed.
pub fn icon(ui: &mut Ui, button: IconButton<'_>) -> bool {
    button.next(ui, part::icon()).clicked()
}

/// A button that changes how a glyph is built, and for which masters it was pressed; `only` as in [`IconButton::reach`].
pub fn builder(ui: &mut Ui, button: IconButton<'_>, only: Option<&str>) -> Option<Reach> {
    let rect = ui.allocate_space(vec2(part::icon(), part::icon())).1;
    button.reach(ui, rect, only)
}

/// Whether the button was pressed.
pub fn button(ui: &mut Ui, button: Button<'_>) -> bool {
    let wide = button.width(ui);
    let rect = room(ui, wide);
    button.show(ui, rect).clicked()
}

/// Segments that all show an icon.
pub fn icons<T: Copy + PartialEq>(ui: &mut Ui, now: Option<T>, all: &[Segment<'_, T>]) -> Option<T> {
    let rect = room(ui, all.len() as f32 * (part::SIGN + 2.0 * INSET + 1.0) + 4.0);
    segments(ui, rect, now, all).filter(|to| now != Some(*to))
}

/// Segments with words and the key of each, all as wide as the longest of them needs.
pub fn words<T: Copy + PartialEq>(ui: &mut Ui, now: Option<T>, all: &[(T, &str, &str)]) -> Option<T> {
    let wide = |words: &str| kit::lay(ui.painter(), words, bold(part::TEXT), Look::of(ui).text).size().x;
    let widest = all.iter().map(|(_, words, _)| wide(words)).fold(0.0, f32::max).ceil() + 2.0 * INSET;
    let rect = room(ui, all.len() as f32 * (widest + 1.0) + 4.0);
    let all: Vec<Segment<'_, T>> = all.iter().map(|(value, words, key)| Segment::words(*value, words).key(key)).collect();
    segments(ui, rect, now, &all).filter(|to| now != Some(*to))
}

pub fn options(cx: &mut PlaceCx<'_>) -> ToolOptions {
    cx.old_window().tools.options
}

/// Sets one option of the tools; it is no change of the font.
pub fn set(cx: &mut PlaceCx<'_>, name: &str, value: Value) {
    cx.run(SET, json!({ (name): value }));
}

/// A field for a number of the options, `now`, given back as the option `name` whenever the hand changes it.
pub fn option(ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &'static str, field: Number<'_>, now: f64, wide: f32) {
    let turn = number(ui, field, wide);
    take(ui, cx, name, now, turn);
}

/// What a control for the option `name` gave.
pub fn take(ui: &Ui, cx: &mut PlaceCx<'_>, name: &'static str, now: f64, turn: Option<Turn<f64>>) {
    let id = cx.slot.with(("tool option", name));
    if let Some(value) = turn.and_then(|turn| turned::value(ui, id, now, turn)) {
        set(cx, name, json!(value));
    }
}

/// What the hand did to a number that moves something from where it stood.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// It stands so far from where the drag began.
    By(f64),
    /// The same, and the button came up.
    End(f64),
    /// Another number without a drag.
    To(f64),
    Back,
}

/// `turn` on a field that holds `now`, counted from where the drag began. The font changes with the drag, so its start is
/// kept under `id`.
pub fn pull(ui: &Ui, id: impl Hash + std::fmt::Debug, now: f64, turn: Turn<f64>) -> Option<Pull> {
    let id = Id::unique(id);
    let from = |ui: &Ui| ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(now);
    match turn {
        Turn::Begin => {
            ui.data_mut(|d| d.insert_temp(id, now));
            None
        }
        Turn::To(to) => Some(Pull::By(to - from(ui))),
        Turn::Done(to) => Some(Pull::End(to - from(ui))),
        Turn::Put(to) => Some(Pull::To(to)),
        Turn::Back => Some(Pull::Back),
    }
}

/// Whether the switch of the View menu behind `command` is on.
pub fn shown(cx: &mut PlaceCx<'_>, command: &str) -> bool {
    let switches = *cx.old_window().session.view_switches();
    switch_key(command).and_then(|key| switches.get(key)).unwrap_or(false)
}

/// Runs what a button of the old palette would: its message holds the command with its targets.
pub fn act(cx: &mut PlaceCx<'_>, message: Option<Msg>) {
    if let Some(Msg::Run(command)) = message {
        cx.edit(command);
    }
}

/// [`act`] for a button of [`builder`].
pub fn build(cx: &mut PlaceCx<'_>, message: Option<Msg>, reach: Reach) {
    if let Some(Msg::Run(command)) = message {
        cx.edit(every_master::reaching(command, reach));
    }
}

/// The spacing of the font's grid; 0 where nothing is rounded.
pub fn grid(cx: &PlaceCx<'_>) -> f64 {
    cx.view.doc.font.info.settings.grid_length.unwrap_or(GRID)
}

/// Whether the master in hand leans the letter in hand.
fn slanted(cx: &mut PlaceCx<'_>) -> bool {
    let app = cx.old_window();
    let Ok(font) = app.session.font() else { return false };
    let Some(master) = active_master(font, &app.view) else { return false };
    let glyph = edited_glyph(font, &app.view).and_then(|name| font.glyph(name));
    let data = app.session.glyph_data().ok();
    glyph_slant(font, master, glyph.map(|g| &**g), data.as_deref()) != 0.0
}

/// The button Edit All Masters, with words where the window has room for them.
fn every_button<'a>(ui: &Ui, words: &'a BarWords) -> IconButton<'a> {
    let button = IconButton::new(Icon::AllMasters, words.every.as_str()).key("Ctrl Shift E");
    if ui.ctx().content_rect().width() < WITH_WORDS { button } else { button.words(words.all.as_str()) }
}

impl Edit {
    /// The bar: first what the tool in hand has, and at the end what all have. In a narrow window the first part scrolls under
    /// the other one.
    pub(super) fn bar(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let whole = ui.available_rect_before_wrap();
        let words = Env::of(ui).words::<BarWords>();
        let every = every_button(ui, &words).width(ui, part::icon());
        let slanted = slanted(cx);
        let wide = every + (COMMON - 1 + usize::from(slanted)) as f32 * (part::icon() + part::S);
        let middle = (whole.right() - wide).max(whole.left());
        let left = Rect::from_min_max(whole.min, pos2((middle - part::L).max(whole.left()), whole.bottom()));
        let right = Rect::from_min_max(pos2(middle, whole.top()), whole.max);
        let row = Layout::left_to_right(Align::Center);
        let way = Way::of(whole);
        kit::part(ui, way.rect(left), "bar of the tool", row, |ui| {
            kit::bare_scroll(ui);
            scroll_row(ui, "bar", |ui| {
                ui.spacing_mut().item_spacing = vec2(part::S, 0.0);
                self.tool(|tool, canvas| tool.options(ui, canvas, cx));
            });
        });
        kit::part(ui, way.rect(right), "bar of all tools", row, |ui| {
            ui.spacing_mut().item_spacing = vec2(part::S, 0.0);
            self.common(ui, slanted, cx);
        });
    }

    fn common(&mut self, ui: &mut Ui, slanted: bool, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<BarWords>();
        let many = several(cx);
        let every = many && cx.old_window().view.display.match_when_editing;
        let button = every_button(ui, &words);
        let rect = ui.allocate_space(vec2(button.width(ui, part::icon()), part::icon())).1;
        if button.on(every).off(!many).show(ui, rect).clicked() {
            change_every(cx);
        }
        // The tools that draw measure the strokes; the others have no glyph open.
        let stems = self.tool(|tool, _| tool.stems().map(|on| *on)).flatten();
        let button = IconButton::new(Icon::Stems, words.stems.as_str()).key("M").on(stems == Some(true)).off(stems.is_none());
        if icon(ui, button) {
            self.tool(|tool, _| {
                if let Some(on) = tool.stems() {
                    *on = !*on;
                }
            });
        }
        let ToolOptions { snap, snap_grid, .. } = options(cx);
        // A font whose grid is 0 has none to snap to. The grid itself is set in Font Info.
        let none = grid(cx) <= 0.0;
        if icon(ui, IconButton::new(Icon::GridSnap, words.grid.as_str()).on(snap_grid && !none).off(none)) {
            set(cx, "snapGrid", json!(!snap_grid));
        }
        if icon(ui, IconButton::new(Icon::Magnet, words.outlines.as_str()).on(snap)) {
            set(cx, "snap", json!(!snap));
        }
        if slanted {
            let on = cx.old_window().session.settings().get_bool(ALONG_SLANT_SETTING).unwrap_or(false);
            if icon(ui, IconButton::new(Icon::Slant, words.slant.as_str()).on(on)) {
                cx.run("path.toggleMoveAlongSlant", json!({ "on": !on }));
            }
        }
        shows::eye(ui, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The font changes under the field while one drags, so every place of the drag counts from its start.
    #[test]
    fn a_drag_counts_from_where_it_began() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let turns = [(50.0, Turn::Begin), (50.0, Turn::To(53.0)), (53.0, Turn::To(48.0)), (48.0, Turn::Done(47.0)), (47.0, Turn::Put(60.0))];
            let pulls: Vec<Option<Pull>> = turns.into_iter().map(|(now, turn)| pull(ui, "side", now, turn)).collect();
            assert_eq!(pulls, [None, Some(Pull::By(3.0)), Some(Pull::By(-2.0)), Some(Pull::End(-3.0)), Some(Pull::To(60.0))]);
        });
        output.textures_delta.clear();
    }
}
