//! Shapes drawn, pasted or dropped inside others: the `holes` parameter of the commands that add a path.
//!
//! A closed path put wholly inside a filled one becomes a hole in it, and one put into a hole is filled
//! ([`po::turned_inside`]). Only new paths turn, in the step that adds them.

use glyphcraft_model::Shape;
use glyphcraft_pathops as po;

use super::detect::contour;
use super::node::reversed;

/// Which of the shapes `new` have to be turned round. A shape that is no closed path is left alone.
pub(super) fn to_turn(shapes: &[Shape], new: &[usize]) -> Vec<usize> {
    let (mut at, mut contours, mut added) = (Vec::new(), Vec::new(), Vec::new());
    for (i, shape) in shapes.iter().enumerate() {
        if let Shape::Path(path) = shape
            && path.closed
        {
            if new.contains(&i) {
                added.push(contours.len());
            }
            at.push(i);
            contours.push(contour(path));
        }
    }
    let turned = po::turned_inside(&contours, &added).unwrap_or_default();
    turned.into_iter().filter_map(|n| at.get(n).copied()).collect()
}

/// Turns those of the shapes `new` round that [`to_turn`] names, and returns the ones it turned.
pub(super) fn turn(shapes: &mut [Shape], new: &[usize]) -> Vec<usize> {
    let which = to_turn(shapes, new);
    turn_round(shapes, &which)
}

/// Turns the paths among `shapes` round that `which` names, and returns the ones it turned.
pub(super) fn turn_round(shapes: &mut [Shape], which: &[usize]) -> Vec<usize> {
    let mut done = Vec::with_capacity(which.len());
    for i in which {
        if let Some(Shape::Path(path)) = shapes.get_mut(*i)
            && let Ok(turned) = reversed(path)
        {
            *path = turned;
            done.push(*i);
        }
    }
    done
}
