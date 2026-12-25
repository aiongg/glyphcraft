//! The Space Center (`window.spaceCenter`): text at reading size with a spacing matrix under it.
//!
//! | Input | Does |
//! |---|---|
//! | text, before and after fields | `window.spaceCenter {text}`, `{before}`, `{after}` on every change |
//! | size, line mode | `window.spaceCenter {size}`, `{lineMode}` |
//! | Cut-Off, suffix field | `view.setSpacingCutOff {on}`, `view.setPreferredSuffix {suffix}` |
//! | Display menu, line space, tracking | `view.setSpaceCenterDisplay` with the option changed |
//! | matrix row press, arrows | selects the glyph (`window.spaceCenter {select}`) |
//! | Left Margin, Advance Width and Right Margin fields | `spaceCenter.setColumnValue` for the selected glyph: a number or `=` and an expression |
//! | press, drag or arrow keys in the preview | selects the glyph; drags and arrows change its margins (`shell::space_center::drag`) |
//!
//! The preview ([`preview`]) paints the projected lines (`app::models::space_center`) and wraps multi-line text at
//! the panel's width. The Display menu's Images item draws each glyph's placed image behind it; its Color item draws a
//! colour glyph in its colour drawing in place of its outline.

mod preview;

use std::borrow::Cow;

use craft::behavior::{ColumnKey, ColumnWidth, DisplayOrder, ItemSource, Selection};
use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{Bind, ColumnSpec, Entry, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Tracked, Trigger};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::ListRow;
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::table::Table;
use craft::ui::text::{NumberField, TextField};
use egui::Ui;
use serde_json::{Value, json};

use super::widgets::labelled;
use crate::app::Msg;
use crate::app::models::space_center::{MatrixColumn, SpaceCenterModel};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::canvas::images::cells::CellImages;
use crate::canvas::tokens::Tokens;
use crate::shell::space_center::drag::SpacePreview;
use crate::shell::space_center::text::Row as MatrixRow;
use crate::shell::space_center::{DISPLAY_FLAGS, LineMode};

craft::ui::words! {
    /// The words of the Space Center.
    pub struct SpaceCenterWords {
        text: "glyphcraftSpaceCenter.text" = "Text";
        before: "glyphcraftSpaceCenter.before" = "Before";
        after: "glyphcraftSpaceCenter.after" = "After";
        size: "glyphcraftSpaceCenter.size" = "Size";
        line_mode: "glyphcraftSpaceCenter.lineMode" = "Lines";
        multi: "glyphcraftSpaceCenter.multi" = "Lines";
        single: "glyphcraftSpaceCenter.single" = "One Line";
        waterfall: "glyphcraftSpaceCenter.waterfall" = "Waterfall";
        suffix: "glyphcraftSpaceCenter.suffix" = "Suffix";
        cut_off: "glyphcraftSpaceCenter.cutOff" = "Cut-Off";
        display: "glyphcraftSpaceCenter.display" = "Display";
        right_to_left: "glyphcraftSpaceCenter.rightToLeft" = "Right to Left";
        centered: "glyphcraftSpaceCenter.centered" = "Centered";
        upside_down: "glyphcraftSpaceCenter.upsideDown" = "Upside Down";
        metrics: "glyphcraftSpaceCenter.metrics" = "Metrics";
        beam: "glyphcraftSpaceCenter.beam" = "Beam";
        fill: "glyphcraftSpaceCenter.fill" = "Fill";
        stroke: "glyphcraftSpaceCenter.stroke" = "Stroke";
        inverse: "glyphcraftSpaceCenter.inverse" = "Inverse";
        guides: "glyphcraftSpaceCenter.guides" = "Guides";
        zones: "glyphcraftSpaceCenter.zones" = "Zones";
        images: "glyphcraftSpaceCenter.images" = "Images";
        color: "glyphcraftSpaceCenter.color" = "Color";
        line_space: "glyphcraftSpaceCenter.lineSpace" = "Line Space";
        tracking: "glyphcraftSpaceCenter.tracking" = "Tracking";
        matrix: "glyphcraftSpaceCenter.matrix" = "Spacing matrix";
        /// The preview canvas.
        preview: "glyphcraftSpaceCenter.preview" = "Preview";
        glyph: "glyphcraftSpaceCenter.glyph" = "Glyph";
        width: "glyphcraftSpaceCenter.width" = "Width";
        left: "glyphcraftSpaceCenter.left" = "Left";
        right: "glyphcraftSpaceCenter.right" = "Right";
        /// The selected glyph's fields under the matrix.
        cell_left: "glyphcraftSpaceCenter.cellLeft" = "Left Margin";
        cell_width: "glyphcraftSpaceCenter.cellWidth" = "Advance Width";
        cell_right: "glyphcraftSpaceCenter.cellRight" = "Right Margin";
        empty: "glyphcraftSpaceCenter.empty" = "No glyphs in the text";
        no_font: "glyphcraftSpaceCenter.noFont" = "No font is open";
    }
}

const GLYPH: ColumnKey = ColumnKey::new("glyph");
const LEFT: ColumnKey = ColumnKey::new("left");
const WIDTH: ColumnKey = ColumnKey::new("width");
const RIGHT: ColumnKey = ColumnKey::new("right");

pub struct Props<'a> {
    pub model: &'a Tracked<SpaceCenterModel>,
    /// The placed images drawn behind the glyphs while the Images option is on (`canvas::images::cells::space_center`).
    pub images: &'a CellImages,
    /// The canvas's colours and sizes: the preview draws glyphs as the canvas does.
    pub tokens: &'a Tokens,
    /// The preview canvas's view and drag tool (`shell::space_center::drag`).
    pub preview: &'a mut SpacePreview,
    pub sent: &'a mut Vec<Msg>,
}

pub fn show(ui: &mut Ui, mut props: Props<'_>) {
    view(&mut props, ui);
}

fn shell(id: &str, params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params(id, params))
}

/// A matrix value as the matrix writes it: at most two decimals; empty for none.
pub fn format_value(v: Option<f64>) -> String {
    let Some(v) = v else { return String::new() };
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") }
}

fn view(props: &mut Props<'_>, ui: &mut Ui) {
    let model: &SpaceCenterModel = props.model;
    let images = props.images;
    let tokens = props.tokens;
    let space_preview = &mut *props.preview;
    let sent = &mut *props.sent;
    let words = Env::of(ui).words::<SpaceCenterWords>();
    let _ = Stack::new().fill().show(ui, |ui, _| {
        fields(ui, &words, model, sent);
        options(ui, &words, model, sent);
        if !model.has_font {
            Text::new(words.no_font.clone()).shade(Shade::Muted).show(ui);
            return;
        }
        if let Some(message) = &model.message {
            Text::new(plain_text::refusal(&Tongue::of(ui), message, None)).show(ui);
        }
        // The selected glyph's fields come before the two parts that share the room left.
        cells(ui, &words, model, sent);
        preview::show(ui, &words, model, images, tokens, space_preview, sent);
        matrix(ui, &words, model, sent);
    });
}

fn fields(ui: &mut Ui, words: &SpaceCenterWords, model: &SpaceCenterModel, sent: &mut Vec<Msg>) {
    let state = &model.state;
    let mut field = |ui: &mut Ui, key: &str, label: &Label, current: &String| {
        let mut typed = current.clone();
        let _ = labelled(ui, label, |ui| {
            TextField::new(label.clone(), Bind::bound(&mut typed)).show(ui);
        });
        if typed != *current {
            sent.push(shell("window.spaceCenter", json!({ key: typed })));
        }
    };
    field(ui, "text", &words.text, &state.text);
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        field(ui, "before", &words.before, &state.before);
        field(ui, "after", &words.after, &state.after);
    });
}

/// The number committed in a field over `value` with `label` beside it.
fn number(ui: &mut Ui, label: &Label, value: f64) -> Option<f64> {
    labelled(ui, label, |ui| NumberField::new(label.clone(), Bind::given(Some(value))).show(ui).edit.events.committed().copied().flatten()).flatten()
}

fn options(ui: &mut Ui, words: &SpaceCenterWords, model: &SpaceCenterModel, sent: &mut Vec<Msg>) {
    let state = &model.state;
    let display = &state.display;
    let modes: Vec<Entry<LineMode>> =
        LineMode::ALL.into_iter().zip([&words.multi, &words.single, &words.waterfall]).map(|(mode, label)| Entry::new(mode, label.clone())).collect();
    let _ = Row::new().fill_width().wrap(true).show(ui, |ui, _| {
        if let Some(size) = number(ui, &words.size, state.size) {
            sent.push(shell("window.spaceCenter", json!({ "size": size })));
        }
        if let Some(mode) = Segmented::new(words.line_mode.clone(), Bind::given(state.line_mode), &modes).show(ui).events.committed()
            && *mode != state.line_mode
        {
            sent.push(shell("window.spaceCenter", json!({ "lineMode": mode.id() })));
        }
        let suffix = state.suffix.clone().unwrap_or_default();
        let typed =
            labelled(ui, &words.suffix, |ui| TextField::new(words.suffix.clone(), Bind::given(suffix.clone())).show(ui).events.committed().cloned());
        if let Some(typed) = typed.flatten()
            && typed != suffix
        {
            sent.push(shell("view.setPreferredSuffix", json!({ "suffix": typed })));
        }
        if let Some(on) = Checkbox::new(Bind::given(state.cut_off.on)).label(words.cut_off.clone()).show(ui).events.committed() {
            sent.push(shell("view.setSpacingCutOff", json!({ "on": on })));
        }
        display_menu(ui, words, model, sent);
        if let Some(v) = number(ui, &words.line_space, display.line_space) {
            sent.push(shell("view.setSpaceCenterDisplay", json!({ "lineSpace": v })));
        }
        if let Some(v) = number(ui, &words.tracking, display.tracking) {
            sent.push(shell("view.setSpaceCenterDisplay", json!({ "tracking": v })));
        }
    });
}

fn flag_label(words: &SpaceCenterWords, key: &str) -> Label {
    match key {
        "rightToLeft" => words.right_to_left.clone(),
        "centered" => words.centered.clone(),
        "upsideDown" => words.upside_down.clone(),
        "metrics" => words.metrics.clone(),
        "beam" => words.beam.clone(),
        "fill" => words.fill.clone(),
        "stroke" => words.stroke.clone(),
        "inverse" => words.inverse.clone(),
        "guides" => words.guides.clone(),
        "images" => words.images.clone(),
        "color" => words.color.clone(),
        _ => words.zones.clone(),
    }
}

fn display_menu(ui: &mut Ui, words: &SpaceCenterWords, model: &SpaceCenterModel, sent: &mut Vec<Msg>) {
    let display = &model.state.display;
    let opener = Button::new(words.display.clone()).show(ui);
    let entries: Vec<Entry<&'static str>> =
        DISPLAY_FLAGS.iter().map(|key| Entry::new(*key, flag_label(words, key)).checked(display.flag(key).unwrap_or(false))).collect();
    let menu =
        Menu::new(words.display.clone()).id_salt("glyphcraftSpaceCenter.display").opened_by(&opener.response, Trigger::Click).pick(ui, &entries);
    if let Some(key) = menu.picked {
        let on = !display.flag(key).unwrap_or(false);
        sent.push(shell("view.setSpaceCenterDisplay", json!({ key: on })));
    }
}

/// The matrix columns as table rows: a row's key is its column.
struct Columns<'a>(&'a [MatrixColumn]);

impl DisplayOrder<usize> for Columns<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.len()).then_some(*key)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|c| Cow::Borrowed(c.glyph.as_str()))
    }
}

impl ItemSource<usize> for Columns<'_> {}

/// Rows the matrix shows before it scrolls; a table with no cap takes all the room and leaves the preview none.
const MATRIX_ROWS: u16 = 8;

fn matrix(ui: &mut Ui, words: &SpaceCenterWords, model: &SpaceCenterModel, sent: &mut Vec<Msg>) {
    let columns = vec![
        ColumnSpec::new(GLYPH, words.glyph.clone(), ColumnWidth::Content).resizable(),
        ColumnSpec::new(LEFT, words.left.clone(), ColumnWidth::Content).resizable().numeric(),
        ColumnSpec::new(WIDTH, words.width.clone(), ColumnWidth::Content).resizable().numeric(),
        ColumnSpec::new(RIGHT, words.right.clone(), ColumnWidth::Content).resizable().numeric(),
    ];
    let selected = model.state.selected.filter(|s| *s < model.columns.len());
    let before = Selection::new(selected.into_iter().collect(), selected, selected);
    let mut after = before.clone();
    let rows = &model.columns;
    let _ = Table::<usize>::new(words.matrix.clone(), columns)
        .max_rows(MATRIX_ROWS)
        .empty(words.empty.clone())
        .striped(true)
        .selection(Bind::bound(&mut after))
        .show_items(ui, &Columns(rows), &mut |at, icx| {
            let Some(c) = rows.get(*at) else { return ListRow::new("") };
            ListRow::new(c.glyph.clone())
                .cells(icx.cells())
                .striped(icx.row.striped)
                .cell(LEFT, format_value(c.left))
                .cell(WIDTH, format_value(c.width))
                .cell(RIGHT, format_value(c.right))
        });
    if after.lead != before.lead {
        let pick = after.lead.or_else(|| after.items.last().copied());
        sent.push(shell("window.spaceCenter", json!({ "select": pick })));
    }
}

/// The selected glyph's values: typing a number or an expression and committing enters it.
fn cells(ui: &mut Ui, words: &SpaceCenterWords, model: &SpaceCenterModel, sent: &mut Vec<Msg>) {
    let selected = model.state.selected.and_then(|s| model.columns.get(s).map(|c| (s, c)));
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        // The short names of the matrix's columns stand beside the fields: three fields share the panel's width.
        for (row, label, beside) in [
            (MatrixRow::Left, &words.cell_left, &words.left),
            (MatrixRow::Width, &words.cell_width, &words.width),
            (MatrixRow::Right, &words.cell_right, &words.right),
        ] {
            let shown = format_value(selected.and_then(|(_, c)| c.value(row)));
            let typed = labelled(ui, beside, |ui| {
                let field = TextField::new(label.clone(), Bind::given(shown.clone())).enabled(selected.is_some());
                field.show(ui).events.committed().cloned()
            });
            if let (Some(typed), Some((column, _))) = (typed.flatten(), selected)
                && typed.trim() != shown
                && !typed.trim().is_empty()
            {
                sent.push(shell("spaceCenter.setColumnValue", json!({ "column": column, "row": row.id(), "text": typed.trim() })));
            }
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
