//! The path of the drawing on the canvas that keeps the masters from matching, where its start node or its direction does.

use glyphcraft_engine::model::Shape;

use crate::app::models::canvas::EditedGlyph;
use crate::canvas::Unlike;
use crate::places::shared::missing::{Kind, Told};

/// What `told` says of the drawing of `glyph`; `None` when it names another master or glyph, or another cause.
pub fn of(told: &Told, glyph: &EditedGlyph) -> Option<Unlike> {
    let cause = told.cause.as_ref().filter(|cause| cause.layer == glyph.layer.id && *told.about == *glyph.name)?;
    let mut paths = glyph.layer.shapes.iter().enumerate().filter(|(_, shape)| matches!(shape, Shape::Path(_)));
    let shape = paths.nth(cause.path.checked_sub(1)?)?.0;
    match cause.kind {
        Kind::Direction => Some(Unlike::Direction { shape }),
        Kind::Start => Some(Unlike::Start { shape, begin: cause.begin }),
        _ => None,
    }
}
