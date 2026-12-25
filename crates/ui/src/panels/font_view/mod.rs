//! Font View: the glyphs of the font as a grid of cells or as a table of their properties, with the search field
//! and the mode buttons above them and the status row below them.
//!
//! | Module | Holds |
//! |---|---|
//! | [`grid`] | Grid View: one tile per shown glyph, its outline, its name from the label size up |
//! | [`list`] | List View: one row per shown glyph, a column per property, sort and column choice, edits in place |
//! | [`list_edit`] | List View's fields and the commands its edits run |
//! | [`cells`] | the outline painter of a grid cell |
//! | [`marks`] | a grid cell's colour labels, badges and Unicode mark |
//! | [`keys`] | what the grid's and the list's selection, keys and requests post |
//! | `sidebar_moves` | where a filter of the sidebar can move |
//! | [`search`] | the search field and the mode buttons |
//! | [`status`] | the New Glyph and Remove Glyph buttons, the counts and the cell size slider |
//!
//! Its view state is `app::font_view`; its shell commands are `shell::font_view`. Font changes go through engine
//! commands.

pub mod cells;
pub mod grid;
pub mod inspector;
pub mod keys;
pub mod list;
pub mod list_edit;
pub mod marks;
pub mod metrics;
pub mod search;
pub mod sidebar;
mod sidebar_moves;
pub mod status;

use craft::ui::contract::{Show as _, ShowContainer as _, Tracked};
use craft::ui::display::Text;
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::Env;
use egui::Ui;

use crate::app::Msg;
use crate::app::font_view::ViewMode;
use crate::app::models::font_view::FontViewModel;

craft::ui::words! {
    /// The words of Font View.
    pub struct FontViewWords {
        /// The grid's and the list's name.
        glyphs: "glyphcraftFontView.glyphs" = "Glyphs";
        /// The search field.
        search: "glyphcraftFontView.search" = "Search";
        /// The mode buttons' group, and each mode.
        view: "glyphcraftFontView.view" = "View";
        grid_view: "glyphcraftFontView.gridView" = "Grid View";
        list_view: "glyphcraftFontView.listView" = "List View";
        /// The plus and minus buttons.
        new_glyph: "glyphcraftFontView.newGlyph" = "New Glyph";
        remove_glyph: "glyphcraftFontView.removeGlyph" = "Remove Glyph";
        /// The cell size slider.
        cell_size: "glyphcraftFontView.cellSize" = "Cell Size";
        /// The status row's counts.
        selected: count "glyphcraftFontView.selected" = "{n} selected" | "{n} selected";
        shown: count "glyphcraftFontView.shown" = "{n} shown" | "{n} shown";
        in_font: count "glyphcraftFontView.inFont" = "{n} in font" | "{n} in font";
        /// What assistive technology reads after the name of a glyph whose layers cannot interpolate.
        incompatible: "glyphcraftFontView.incompatible" = "incompatible layers";
        /// How many selected glyphs the search or the sidebar hides, and the button that shows every glyph.
        hidden: count "glyphcraftFontView.hidden" = "{n} of the selected hidden" | "{n} of the selected hidden";
        show_all: "glyphcraftFontView.showAll" = "Show All";
        /// The grid or list of a font with no glyph shown.
        no_glyphs: "glyphcraftFontView.noGlyphs" = "No glyphs";
        /// Without an open font.
        no_font: "glyphcraftFontView.noFont" = "File › New to start a font";
        /// What the badges of a grid cell say.
        badge_annotation: "glyphcraftFontView.badgeAnnotation" = "Annotation on this master's layer";
        badge_custom: "glyphcraftFontView.badgeCustom" = "Custom glyph properties";
        badge_not_exported: "glyphcraftFontView.badgeNotExported" = "Not exported";
        badge_out_of_sync: "glyphcraftFontView.badgeOutOfSync" = "Metrics keys out of sync";
    }
}

/// What Font View reads and sends.
pub struct Props<'a> {
    pub model: &'a Tracked<FontViewModel>,
    /// The placed images the cells draw behind their glyphs.
    pub images: &'a Tracked<crate::canvas::images::cells::CellImages>,
    pub sent: &'a mut Vec<Msg>,
}

pub fn show(ui: &mut Ui, mut props: Props<'_>) {
    view(&mut props, ui);
}

fn view(props: &mut Props<'_>, ui: &mut Ui) {
    let words = Env::of(ui).words::<FontViewWords>();
    let model: &FontViewModel = props.model;
    let images = props.images;
    if !model.has_font {
        Text::new(words.no_font.clone()).show(ui);
        return;
    }
    let (mut top, mut bottom, mut body) = (Vec::new(), Vec::new(), Vec::new());
    let _ = Stack::new().fill().header(|ui, _| search::show(ui, model, &mut top)).footer(|ui, _| status::show(ui, model, &mut bottom)).show(
        ui,
        |ui, _| match model.mode {
            ViewMode::Grid => grid::show(ui, model, images, &mut body),
            ViewMode::List => list::show(ui, model, &mut body),
        },
    );
    props.sent.extend(top.into_iter().chain(body).chain(bottom));
}

#[cfg(test)]
mod tests;
