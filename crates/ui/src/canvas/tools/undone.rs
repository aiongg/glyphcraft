//! The nodes that stay selected over Undo and Redo.
//!
//! The selection names a node by its place in the path. Where a step gives a path other nodes, the same number is another
//! node or a handle, so the selected ones are looked for again where they stood.

use glyphcraft_editing::target::Target;
use glyphcraft_engine::model::{Node, Path};

use super::target;
use crate::app::GlyphCraftApp;

/// Two nodes stand at one place when they are this near, in font units.
const NEAR: f64 = 0.01;

/// The paths with selected nodes before a step is undone or redone.
pub struct Was {
    target: Target,
    paths: Vec<(usize, Path)>,
}

impl Was {
    /// Of the command `id`; `None` where nothing has to be found again.
    pub fn before(app: &GlyphCraftApp, id: &str) -> Option<Was> {
        if !matches!(id, "edit.undo" | "edit.redo") || app.tools.selection.points.is_empty() {
            return None;
        }
        let target = target(&app.session, &app.view)?;
        let layer = target.layer_in(app.session.font().ok()?)?;
        let mut shapes: Vec<usize> = app.tools.selection.points.iter().map(|(shape, _)| *shape).collect();
        shapes.dedup();
        let paths = shapes.into_iter().filter_map(|shape| Some((shape, layer.parts(target.side).path(shape)?.clone()))).collect();
        Some(Was { target, paths })
    }

    /// After the command: the selected nodes of a path that has another number of nodes now are the ones that stand where
    /// they stood; the others are no longer selected.
    pub fn find_again(self, app: &mut GlyphCraftApp) {
        if target(&app.session, &app.view).as_ref() != Some(&self.target) {
            return;
        }
        let Some(layer) = app.session.font().ok().and_then(|font| self.target.layer_in(font)) else { return };
        let parts = layer.parts(self.target.side);
        let again = |&(shape, node): &(usize, usize)| {
            let old = &self.paths.iter().find(|(at, _)| *at == shape)?.1;
            let new = parts.path(shape)?;
            if old.nodes.len() == new.nodes.len() {
                return Some((shape, node));
            }
            let was = old.nodes.get(node)?;
            let same = |now: &Node| now.on_curve() == was.on_curve() && now.point().distance(was.point()) < NEAR;
            Some((shape, new.nodes.iter().position(same)?))
        };
        let points = app.tools.selection.points.iter().filter_map(again).collect();
        app.tools.selection.points = points;
    }
}
