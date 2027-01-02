//! What each color label of a glyph is called: the person's name for it (Settings › Colors), else the color's. The shell
//! hands the names on each time the settings change; menus and filters read them here.
//!
//! A label is a filled circle wherever it shows ([`sign`], [`paint`]); a swatch, a color to draw with, is square.

use std::sync::Arc;

use craft::ui::primitives::IconSpec;
use craft::ui::style::DataColor;
use egui::{Color32, Context, Id, Painter, Pos2};

use crate::icons;
use crate::look::size;
use crate::tongue::{Label, ours, own};

/// The names of the twelve labels, in the order of their numbers.
pub type Names = Arc<[String; 12]>;

const KEPT: &str = "label names";

pub fn set(ctx: &Context, names: [String; 12]) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(KEPT), Arc::new(names)));
}

/// The colors' own names until the shell has handed any on.
pub fn names(ctx: &Context) -> Names {
    let kept = ctx.data(|data| data.get_temp::<Names>(Id::unique(KEPT)));
    kept.unwrap_or_else(|| Arc::new(glyphcraft_engine::settings::COLOR_LABELS.map(str::to_owned)))
}

/// A name out of [`names`] as it shows: the color's own in the language of the window, a person's as it was typed.
pub fn shown(name: &str) -> Label<'_> {
    if glyphcraft_engine::settings::COLOR_LABELS.contains(&name) { ours(name) } else { own(name) }
}

/// The circle of a label in `colour`, for craft's menus and lists.
pub fn sign(colour: Color32) -> IconSpec<'static> {
    IconSpec::svg(icons::id("label")).data_color(DataColor::new(colour))
}

/// Paints the circle of a label around `centre`, the size [`sign`] has in a menu.
pub fn paint(painter: &Painter, centre: Pos2, colour: Color32) {
    icons::paint(painter, centre, "label", size::ICON, colour);
}
