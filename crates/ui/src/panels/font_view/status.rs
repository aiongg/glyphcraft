//! The row under the glyphs (`fontView.statusBar`): the New Glyph and Remove Glyph buttons at the start (Remove Glyph
//! opens its dialog on the selection and is greyed without one), the selected, shown and total counts, how many selected
//! glyphs the search or the sidebar hides with a button that shows every glyph, and the cell size slider
//! (`fontView.setCellSize`) in Grid View.

use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft::ui::display::Text;
use craft::ui::layout_components::Row;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::value_drag::Slider;
use egui::Ui;
use serde_json::json;

use super::{FontViewWords, keys};
use crate::app::Msg;
use crate::app::font_view::{MAX_CELL_SIZE, MIN_CELL_SIZE, ViewMode};
use crate::app::models::font_view::FontViewModel;
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::icons;

/// The counts as the status row prints them.
pub fn counts_text(words: &FontViewWords, t: &Tongue, selected: usize, shown: usize, total: usize) -> String {
    [counted(t, &words.selected, selected), counted(t, &words.shown, shown), counted(t, &words.in_font, total)].join(" · ")
}

/// Clears the search and the sidebar's choice, keeps the glyphs `selected` and scrolls to the first of them.
pub fn show_all(selected: &[&str]) -> [Msg; 3] {
    let shell = |id: &str, params| Msg::Shell(CommandRef::with_params(id, params));
    [
        shell("fontView.setSearch", json!({ "query": "" })),
        shell("fontView.selectSidebarEntries", json!({ "entries": ["all"] })),
        shell("fontView.setSelection", json!({ "glyphs": selected, "reveal": true })),
    ]
}

pub fn show(ui: &mut Ui, model: &FontViewModel, sent: &mut Vec<Msg>) {
    let (words, t) = (Env::of(ui).words::<FontViewWords>(), Tongue::of(ui));
    let selected: Vec<&str> = model.selected.iter().filter_map(|&i| model.name(i)).collect();
    let mut size = model.cell_size;
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        if icons::button("plus").label(words.new_glyph.clone()).show(ui).clicked() {
            sent.push(Msg::run("glyph.newGlyph", json!({})));
        }
        let remove = icons::button("minus").label(words.remove_glyph.clone()).enabled(!selected.is_empty()).show(ui);
        if remove.clicked() && !selected.is_empty() {
            sent.push(keys::remove(selected.iter().map(|g| (*g).to_string()).collect()));
        }
        Text::new(counts_text(&words, &t, model.selected.len(), model.visible.len(), model.rows.len())).show(ui);
        if model.hidden > 0 {
            Text::new(counted(&t, &words.hidden, model.hidden)).show(ui);
            if Button::new(words.show_all.clone()).show(ui).clicked() {
                sent.extend(show_all(&selected));
            }
        }
        if let Some(error) = &model.error {
            Text::new(plain_text::refusal(&t, error, None)).show(ui);
        }
        if model.mode == ViewMode::Grid {
            // `fontView.setCellSize` keeps whole points: a slider that proposes others loses its drag to the rounded value.
            Slider::new(Bind::bound(&mut size), MIN_CELL_SIZE..=MAX_CELL_SIZE).step(1.0).label(words.cell_size.clone()).show(ui);
        }
    });
    if (size - model.cell_size).abs() >= 0.5 {
        sent.push(Msg::Shell(CommandRef::with_params("fontView.setCellSize", json!({ "size": size }))));
    }
}
