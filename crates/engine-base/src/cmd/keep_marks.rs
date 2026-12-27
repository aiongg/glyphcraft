//! What becomes of the super-smooth marks ([`glyphcraft_model::super_smooth`]) of a path that a command rewrites.
//!
//! - A command that rewrites part of a path and keeps its look reads [`Path::settled`], and [`Marks::put`] looks after the marks of
//!   what it made: a node whose handles are what they were goes back to where it was drawn, and a mark that would move the outline,
//!   or has no more meaning, goes. Such a node stands on the grid then, near where the outline passed it.
//! - A command that makes a new outline from paths reads [`Path::resolved`], whose nodes have no marks. A path it leaves as it is
//!   gets its drawn nodes back with [`as_drawn`].
//! - A command that measures the outline and moves the nodes one for one moves the drawn ones with [`follow`].
//!
//! [`Marks`] look after the widths along a stroke too ([`Widths`]).

#[cfg(test)]
#[path = "keep_marks_tests.rs"]
mod tests;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use glyphcraft_geom::{Point, round_point};
use glyphcraft_model::{Node, Path, Shape};

use super::keep_widths::{MadeFrom, Widths};

/// How far a mark may move a node that no marked node stood at before. The files keep whole units, or parts of one, and an edit
/// that rounds a node moves it by no more.
const NEAR: f64 = 0.5;
/// Most marked nodes at one place, and most starts of one path, that are compared.
const MAX_ALIKE: usize = 8;
/// Most rounds of [`handles_for`], and how far a handle moves at most in one that ends it.
const MOST_ROUNDS: usize = 64;
const STILL: f64 = 1e-3;

fn key(p: Point) -> (u64, u64) {
    // `+ 0.0` turns a negative zero into zero.
    ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())
}

/// The handles that decide where a super-smooth node goes, in the direction of the path; `None` where the node is not between
/// two cubic curves.
fn handles(path: &Path, node: usize) -> Option<[Point; 4]> {
    path.joint(node).map(|joint| [joint.before.p1, joint.before.p2, joint.after.p1, joint.after.p2])
}

fn ends_path(path: &Path, node: usize) -> bool {
    !path.closed && (node == 0 || node + 1 == path.nodes.len())
}

/// Puts `node` where the marked node `drawn` is, as smooth as it is, and marked.
fn put_back(node: &mut Node, drawn: &Node) {
    (node.x, node.y, node.smooth) = (drawn.x, drawn.y, drawn.smooth);
    node.tangent = drawn.tangent;
    node.set_super_smooth(true);
    // Interpolation curves went along to the effective place.
    if let Some(info) = drawn.info.stored().filter(|info| !info.hoi.is_empty()) {
        node.info.hoi = info.hoi.clone();
    }
}

/// A marked node before the edit.
pub struct Mark {
    drawn: Node,
    handles: Option<[Point; 4]>,
    /// Whether the outline had a place for it.
    placed: bool,
    ends: bool,
}

/// The marked nodes of paths before an edit, by the place the outline has them at, and the widths of their strokes.
#[derive(Default)]
pub struct Marks(pub HashMap<(u64, u64), Vec<Mark>>, Widths);

impl Marks {
    /// The marks of `paths`, as they are drawn.
    pub fn of<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let paths: Vec<&Path> = paths.into_iter().collect();
        let mut out: HashMap<(u64, u64), Vec<Mark>> = HashMap::new();
        for path in &paths {
            for (i, node) in path.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth()) {
                let place = path.effective_place(i);
                let list = out.entry(key(place.unwrap_or(node.point()))).or_default();
                if list.len() < MAX_ALIKE {
                    list.push(Mark { drawn: node.clone(), handles: handles(path, i), placed: place.is_ok(), ends: ends_path(path, i) });
                }
            }
        }
        Self(out, Widths::of(paths))
    }

    /// These marks with the widths of the strokes of `paths`.
    pub fn with_widths<'a>(self, paths: impl IntoIterator<Item = &'a Path>) -> Self {
        Self(self.0, Widths::of(paths))
    }

    /// Whether there is nothing to look after.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty() && self.1.is_empty()
    }

    /// Looks after the marks and the stroke's widths of `path`, the one path that a command made from the settled forms of the
    /// paths they were read from. `step` is the grid's.
    pub fn put(&self, path: &mut Path, step: f64) {
        self.put_all([path], step);
    }

    /// [`Marks::put`] for a command that makes several paths, `made`, each from all that were read.
    pub fn put_all<'a>(&self, made: impl IntoIterator<Item = &'a mut Path>, step: f64) {
        self.put_from(made.into_iter().map(|path| (None, path)).collect(), step);
    }

    /// [`Marks::put`] for a command that makes several paths, `made`, each with those it was made from.
    pub fn put_from(&self, mut made: Vec<(MadeFrom, &mut Path)>, step: f64) {
        self.1.put(&mut made, step);
        made.into_iter().for_each(|(_, path)| self.put_marked(path, step));
    }

    fn put_marked(&self, path: &mut Path, step: f64) {
        if !path.has_super_smooth() {
            return;
        }
        let marked: Vec<usize> = path.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth()).map(|(i, _)| i).collect();
        // Every handle is read before a node goes back to where it was drawn. That moves no handle, so the order is free.
        for i in marked {
            let Some(at) = path.nodes.get(i).map(Node::point) else { continue };
            let now = handles(path, i);
            let ends = ends_path(path, i);
            let before = self.0.get(&key(at)).map(Vec::as_slice).unwrap_or_default();
            let turned = now.map(|[a, b, c, d]| [d, c, b, a]);
            let same = before.iter().find(|mark| mark.ends == ends && (mark.handles == now || mark.handles == turned));
            let stays = match (same.or(before.first()), path.effective_place(i)) {
                _ if same.is_some() => true,
                _ if ends => false,
                // Placed at the node before, and still: an exact split moves nothing, and rounded handles move the place about
                // as far as they moved.
                (Some(mark), Ok(_)) => mark.placed,
                (None, Ok(place)) => place.distance(at) <= NEAR,
                // It would be waiting on a node that was not between two curves.
                (Some(mark), Err(_)) => mark.handles.is_some() || now.is_none(),
                (None, Err(_)) => true,
            };
            let Some(node) = path.nodes.get_mut(i) else { continue };
            if let Some(mark) = same {
                put_back(node, &mark.drawn);
            } else if !stays || (!node.smooth && before.first().is_none_or(|mark| mark.drawn.smooth || mark.placed)) {
                // A node of a corner that was cut, or an end of a path that was opened, is among these.
                node.set_super_smooth(false);
                // One without a place was not moved off its own.
                if before.first().is_none_or(|mark| mark.placed) {
                    let to = round_point(at, step);
                    (node.x, node.y) = (to.x, to.y);
                }
            }
        }
    }
}

/// `shapes` with their paths in the settled form ([`Path::settled`]).
pub fn settled_shapes(shapes: &[Shape]) -> Cow<'_, [Shape]> {
    if !shapes.iter().any(|s| matches!(s, Shape::Path(path) if path.has_super_smooth())) {
        return Cow::Borrowed(shapes);
    }
    let settled = |shape: &Shape| match shape {
        Shape::Path(path) => Shape::Path(path.settled().into_owned()),
        other => other.clone(),
    };
    Cow::Owned(shapes.iter().map(settled).collect())
}

/// Runs `edit`, which keeps the look of a path, on `path`, and looks after the marks.
pub fn keeping_look<T, E>(path: &Path, step: f64, edit: impl FnOnce(&Path) -> Result<(Path, T), E>) -> Result<(Path, T), E> {
    let (mut out, more) = edit(&path.settled())?;
    Marks::of([path]).put(&mut out, step);
    Ok((out, more))
}

/// Takes off the marks that `path`, made from `was` with the same marked nodes in the same order, wakes: those of nodes that had no
/// place in the outline of their own and would get one.
pub fn clear_woken(was: &Path, path: &mut Path) {
    let marked = |path: &Path| -> Vec<(usize, bool)> {
        let on = path.nodes.iter().enumerate().filter(|(_, node)| node.is_super_smooth());
        on.map(|(i, _)| (i, path.effective_place(i).is_ok())).collect()
    };
    let woken: Vec<usize> = marked(was).into_iter().zip(marked(path)).filter(|((_, was), (_, now))| !was && *now).map(|(_, (i, _))| i).collect();
    for i in woken {
        if let Some(node) = path.nodes.get_mut(i) {
            node.set_super_smooth(false);
        }
    }
}

/// Gives `path` the drawn nodes of `drawn` back, with their marks, when a command that read `read`, the resolved form of `drawn`,
/// left the outline as it was. The path may begin at another node and run the other way. Says whether it did.
pub fn as_drawn(path: &mut Path, read: &Path, drawn: &Path) -> bool {
    let count = read.nodes.len();
    if !drawn.has_super_smooth() || path.closed != read.closed || path.nodes.len() != count || drawn.nodes.len() != count {
        return false;
    }
    let Some(first) = path.nodes.first() else { return false };
    let alike = |a: &Node, b: &Node| a.point() == b.point() && a.on_curve() == b.on_curve();
    // The node of `read` that the node `i` of `path` is, when the first is `start`.
    let was = |start: usize, back: bool, i: usize| -> Option<usize> {
        if back { (start + count - i).checked_rem(count) } else { (start + i).checked_rem(count) }
    };
    let starts = read.nodes.iter().enumerate().filter(|(i, n)| (read.closed || *i == 0 || i + 1 == count) && alike(n, first));
    let found = starts.map(|(i, _)| i).take(MAX_ALIKE).flat_map(|start| [(start, false), (start, true)]).find(|&(start, back)| {
        let mut nodes = path.nodes.iter().enumerate();
        nodes.all(|(i, n)| was(start, back, i).and_then(|k| read.nodes.get(k)).is_some_and(|old| alike(n, old)))
    });
    let Some((start, back)) = found else { return false };
    for (i, node) in path.nodes.iter_mut().enumerate() {
        let Some(old) = was(start, back, i).and_then(|k| drawn.nodes.get(k)).filter(|n| n.is_super_smooth()) else { continue };
        put_back(node, old);
    }
    true
}

/// Where the outline has the node `at` of `path`.
pub fn outline_place(path: &Path, at: usize) -> Option<Point> {
    let node = path.nodes.get(at)?;
    Some(if node.is_super_smooth() { path.effective_place(at).unwrap_or(node.point()) } else { node.point() })
}

/// The new places of handles that `measure` works out from the ends of their curves in the outline ([`outline_place`]), by node
/// index. The handles of a super-smooth node decide where the outline passes it, so `measure` reads the path again with the
/// handles it gave until they stay where they are. Where they never do, what the first reading gave counts. With the curves on both
/// sides measured, the handles slide along their line, and the place in the outline with them.
pub fn handles_for(path: &Path, measure: impl Fn(&Path) -> Vec<(usize, Point)>) -> BTreeMap<usize, Point> {
    let first: BTreeMap<usize, Point> = measure(path).into_iter().collect();
    if !path.has_super_smooth() {
        return first;
    }
    let mut found = first.clone();
    let mut now = path.clone();
    for _ in 0..MOST_ROUNDS {
        let mut far = 0.0f64;
        for (&i, to) in &found {
            if let Some(node) = now.nodes.get_mut(i) {
                far = far.max(node.point().distance(*to));
                (node.x, node.y) = (to.x, to.y);
            }
        }
        if far <= STILL {
            return found;
        }
        found.extend(measure(&now));
    }
    first
}

/// Moves `node` as a command moves the place `from` the outline has it at to `to`. A node drawn elsewhere keeps its distance from
/// that place, on the grid.
pub fn follow(node: &mut Node, from: Point, to: Point, step: f64) {
    let at = node.point();
    if at == from {
        (node.x, node.y) = (to.x, to.y);
    } else if to != from {
        let to = round_point(at + (to - from), step);
        (node.x, node.y) = (to.x, to.y);
    }
}
