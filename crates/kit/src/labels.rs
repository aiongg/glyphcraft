//! What each color label of a glyph is called: the person's name for it (Settings › Colors), else the color's. The shell
//! hands the names on each time the settings change; menus and filters read them here.

use std::sync::Arc;

use egui::{Context, Id};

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
