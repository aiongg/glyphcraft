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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use glyphcraft_model::Path;
    use serde_json::json;

    use super::*;
    use crate::places::shared::missing;
    use crate::places::testing::{go, started};

    /// What the canvas marks in each master of o after `change` to its path in Bold.
    fn marked(change: fn(&mut Path)) -> [Option<Unlike>; 2] {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "glyph": "o"}));
        t.frames(4);
        t.app
            .session
            .edit("a change", |font| {
                let o = &mut *font.glyph_mut("o")?;
                if let Some(Shape::Path(path)) = o.layers[1].shapes.first_mut() {
                    change(path);
                }
                Ok(())
            })
            .unwrap();
        t.frames(4);
        let slot = t.app.places.as_ref().unwrap().first.id;
        let told = missing::of(&t.frames.ctx, slot, "o").unwrap();
        let mut shown = t.app.models.canvas.glyph.clone().unwrap();
        let layers = t.app.session.font().unwrap().glyph("o").unwrap().layers.clone();
        [0, 1].map(|master: usize| {
            shown.layer = layers[master].clone();
            of(&told, &shown)
        })
    }

    #[test]
    fn only_the_named_master_shows_a_start_or_a_direction_that_differs() {
        assert_eq!(marked(Path::reverse), [None, Some(Unlike::Direction { shape: 0 })]);
        assert_eq!(marked(|path| path.nodes.rotate_left(1)), [None, Some(Unlike::Start { shape: 0, begin: Some(3) })]);
    }
}
