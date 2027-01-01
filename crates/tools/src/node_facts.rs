//! What a node is to the segments beside it, for the tools that change its type.

use glyphcraft_geom::Point;
use glyphcraft_model::{Layer, Path, Shape};
use serde_json::{Map, Value, json};

use crate::scene::Scene;
use crate::selection::Selection;
use crate::view::View;

/// The sign beside a handle with a locked angle: its size, and where its corner stands from the handle, in screen points.
pub const LOCK_SIZE: (f64, f64) = (20.0, 18.0);
pub const LOCK_OFFSET: (f64, f64) = (9.0, -22.0);

/// The on-curve node the handle `handle` of `path` belongs to.
pub fn owner(path: &Path, handle: usize) -> Option<usize> {
    path.segments()
        .iter()
        .find_map(|g| if g.handles.first() == Some(&handle) { Some(g.start) } else { (g.handles.last() == Some(&handle)).then_some(g.end) })
}

/// Whether `node` has a straight segment on both sides: it has no handles yet, also where it is called smooth.
pub fn between_lines(path: &Path, node: usize) -> bool {
    if path.nodes.get(node).is_none_or(|n| !n.on_curve()) {
        return false;
    }
    let segments = path.segments();
    let line = |side: Option<&glyphcraft_geom::Segment>| side.is_some_and(|g| g.is_line());
    line(segments.iter().find(|g| g.end == node)) && line(segments.iter().find(|g| g.start == node))
}

/// The command that makes corners of `points` smooth and smooth nodes corners. Nodes between straight segments get both
/// handles at once where there is nothing else among `points`; else they stay as they are. A corner beside one curve gets
/// the direction of its straight segment.
pub(crate) fn change_type(scene: &Scene, points: &[(usize, usize)], mut params: Map<String, Value>) -> (&'static str, Value) {
    let straight = |&&(s, n): &&(usize, usize)| scene.path(s).is_some_and(|path| between_lines(path, n));
    let others: Vec<_> = points.iter().filter(|point| !straight(point)).collect();
    let pulls = others.is_empty();
    let points: Vec<_> = if pulls { points.iter().collect() } else { others };
    params.insert("points".into(), json!(points.iter().map(|&&(s, n)| [s, n]).collect::<Vec<_>>()));
    if pulls {
        params.insert("to".into(), json!("smooth"));
        // The other masters get handles too, or none would match any more.
        params.insert("matchLayers".into(), json!(true));
    }
    (if pulls { "path.convertNodes" } else { "path.toggleNodeType" }, Value::Object(params))
}

/// A handle that moves only along the straight segment on the other side of its node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Locked {
    pub shape: usize,
    pub handle: usize,
    pub node: usize,
    pub at: Point,
}

/// The selected handle, when it is the only thing selected and its angle is locked.
pub fn locked_handle(layer: &Layer, selection: &Selection) -> Option<Locked> {
    let (shape, handle) = selection.points.first().copied().filter(|_| selection.len() == 1)?;
    let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return None };
    let at = path.nodes.get(handle).filter(|n| !n.on_curve())?.point();
    let node = owner(path, handle)?;
    let own = path.nodes.get(node).filter(|n| n.smooth && !n.locked)?;
    if path.info.locked || !(at.is_finite() && own.point().is_finite()) {
        return None;
    }
    let beside = path.segments().into_iter().any(|g| g.is_line() && (g.start == node || g.end == node));
    beside.then_some(Locked { shape, handle, node, at })
}

/// Whether the screen point of `pos` is on the sign beside `locked`.
pub fn on_lock(locked: &Locked, view: &View, pos: Point) -> bool {
    let (sign, at) = (view.to_screen(locked.at), view.to_screen(pos));
    let (x, y) = (at.x - sign.x - LOCK_OFFSET.0, at.y - sign.y - LOCK_OFFSET.1);
    (0.0..=LOCK_SIZE.0).contains(&x) && (0.0..=LOCK_SIZE.1).contains(&y)
}
