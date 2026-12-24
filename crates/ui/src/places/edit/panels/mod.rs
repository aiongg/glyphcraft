//! The panels of Edit, a file for each.
//!
//! A file has the entry of its panel (`DEF`, listed in [`super::frame::panels::PANELS`]), what the panel keeps (`State`, a
//! field of [`State`], reached as `edit.panels.<file>`), and what shows in it. To fill one:
//!
//! - `DEF`'s body is `Body::Own(show)`, with `fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>)`. `ui` is the
//!   whole room under the tabs; begin with `kit::panel::body` or `kit::panel::body_and_foot`.
//! - `.menu(rows, picked)` on `DEF` gives the rows behind the three dots, over Close Panel, and what a press on one does.
//! - A module inside `edit` sees the private fields of [`super::Edit`], its canvas among them.
//! - What an arrangement or this computer is to keep of `State` goes into `Edit::save` or `Edit::work`.

pub mod axes;
pub mod batch;
pub mod bitmaps;
pub mod checks;
pub mod compare;
pub mod glyphs;
pub mod history;
pub mod kerning;
pub mod layers;
pub mod palettes;
pub mod preview;
pub mod properties;
pub mod scripts;
pub mod stored;
pub mod tables;
pub mod text;
pub mod transform;

/// What the panels keep from pass to pass, by their files.
#[derive(Default)]
pub struct State {
    pub axes: axes::State,
    pub batch: batch::State,
    pub bitmaps: bitmaps::State,
    pub checks: checks::State,
    pub compare: compare::State,
    pub glyphs: glyphs::State,
    pub history: history::State,
    pub kerning: kerning::State,
    pub layers: layers::State,
    pub palettes: palettes::State,
    pub preview: preview::State,
    pub properties: properties::State,
    pub scripts: scripts::State,
    pub tables: tables::State,
    pub text: text::State,
    pub transform: transform::State,
}
