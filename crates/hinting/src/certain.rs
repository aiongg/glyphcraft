//! Which node of a list of shapes is which after an edit, told from their places alone: for what is chosen, where a wrong node is
//! worse than none.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_model::{Node, NodeKind, Path, Shape};

use crate::NodeRef;
use crate::remap::{ShapeNode, slots};

/// Places closer than this are the same place.
const SAME: f64 = 1e-6;

/// Where the nodes `wanted` of the shapes `old` are in `new`, for a selection: only those there is no doubt about.
/// A node keeps its index in a path that kept its place in the list and has
/// the same classes of nodes in the same order, unless another path of `old` has moved there. In a path that was
/// reordered, reversed or given a new start node, and in one that lost or gained nodes, it is the one node of its class at
/// its very place. The nodes left out are gone, or could be more than one: the one left of two paths alike is neither.
pub fn certain_nodes(old: &[Shape], new: &[Shape], wanted: &BTreeSet<ShapeNode>) -> BTreeMap<ShapeNode, ShapeNode> {
    if wanted.is_empty() {
        return BTreeMap::new();
    }
    let (old_slots, new_slots) = (slots(old), slots(new));
    let mut m = Matcher::of(shape_paths(old), shape_paths(new));
    wanted
        .iter()
        .filter_map(|&(shape, node)| {
            let path = old_slots.binary_search(&shape).ok()?;
            let now = m.certain(NodeRef::new(path, node))?;
            Some(((shape, node), (*new_slots.get(now.path)?, now.node)))
        })
        .collect()
}

fn shape_paths(shapes: &[Shape]) -> Vec<&Path> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p),
            _ => None,
        })
        .collect()
}

fn on_curve(n: &Node) -> bool {
    n.kind != NodeKind::OffCurve
}

fn same_place(a: &Node, b: &Node) -> bool {
    (a.x - b.x).abs() <= SAME && (a.y - b.y).abs() <= SAME
}

fn same_nodes(a: &Path, b: &Path) -> bool {
    std::ptr::eq(a, b) || (a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(m, n)| m.kind == n.kind && same_place(m, n)))
}

/// The new index of each path of `old` where `new` has more paths, those of `old` with the same nodes
/// and in the same order among them.
fn kept_paths(old: &[&Path], new: &[&Path]) -> Option<Vec<usize>> {
    if new.len() <= old.len() {
        return None;
    }
    let mut rest = new.iter().enumerate();
    old.iter().map(|path| rest.find(|(_, now)| same_nodes(path, now)).map(|(i, _)| i)).collect()
}

/// The grid cell of a place; coordinates are finite and bounded by the model's check, and the
/// casts saturate in any case.
fn cell(x: f64, y: f64) -> (i64, i64) {
    (x.floor() as i64, y.floor() as i64)
}

/// Where a node was, and its class.
#[derive(Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
    on: bool,
}

impl Place {
    fn of(n: &Node) -> Self {
        Self { x: n.x, y: n.y, on: on_curve(n) }
    }

    /// Whether `n` is of this class and at this place.
    fn holds(self, n: &Node) -> bool {
        on_curve(n) == self.on && (n.x - self.x).abs() <= SAME && (n.y - self.y).abs() <= SAME
    }
}

struct Matcher<'a> {
    old: Vec<&'a Path>,
    new: Vec<&'a Path>,
    /// The new index of each old path, when paths were only added.
    kept: Option<Vec<usize>>,
    /// The nodes by grid cell, and the paths' node places, all built on first use.
    old_grid: Option<Grid>,
    new_grid: Option<Grid>,
    keys: Option<Keys>,
    /// By index of an old path: whether another old path is there now, and where its nodes are in another order.
    taken: HashMap<usize, bool>,
    permuted: HashMap<usize, Option<usize>>,
}

/// Nodes by the grid cell of their place.
type Grid = HashMap<(i64, i64), Vec<NodeRef>>;

fn grid_of(paths: &[&Path]) -> Grid {
    let mut grid = Grid::new();
    for (pi, p) in paths.iter().enumerate() {
        for (ni, n) in p.nodes.iter().enumerate() {
            grid.entry(cell(n.x, n.y)).or_default().push(NodeRef::new(pi, ni));
        }
    }
    grid
}

/// The nodes of `paths` of the class and at the very place of `o`.
fn there<'g>(grid: &'g Grid, paths: &'g [&Path], o: Place) -> impl Iterator<Item = NodeRef> + 'g {
    let (cx, cy) = cell(o.x, o.y);
    let cells = (-1..=1i64).flat_map(move |dx| (-1..=1i64).map(move |dy| (cx.saturating_add(dx), cy.saturating_add(dy))));
    let nodes = cells.filter_map(move |at| grid.get(&at)).flatten().copied();
    nodes.filter(move |r| paths.get(r.path).and_then(|p| p.nodes.get(r.node)).is_some_and(|n| o.holds(n)))
}

/// The one thing of `found`, if there is no second.
fn only<T>(mut found: impl Iterator<Item = T>) -> Option<T> {
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// A path's node places and classes, sorted, so that two permutations of the same nodes have the
/// same key. Places are counted in steps of [`SAME`].
type PathKey = Vec<(bool, i64, i64)>;

struct Keys {
    old: Vec<PathKey>,
    new: Vec<PathKey>,
    /// How many old and how many new paths have each key.
    old_count: HashMap<PathKey, usize>,
    new_count: HashMap<PathKey, usize>,
    /// Every old path reappears permuted, one to one.
    rearranged: bool,
}

impl Keys {
    fn of(old: &[&Path], new: &[&Path]) -> Self {
        let (old, new): (Vec<PathKey>, Vec<PathKey>) = (old.iter().map(|p| path_key(p)).collect(), new.iter().map(|p| path_key(p)).collect());
        let count = |keys: &[PathKey]| {
            let mut c: HashMap<PathKey, usize> = HashMap::new();
            for k in keys {
                *c.entry(k.clone()).or_default() += 1;
            }
            c
        };
        let (old_count, new_count) = (count(&old), count(&new));
        let rearranged = old.len() == new.len() && old_count == new_count;
        Self { old, new, old_count, new_count, rearranged }
    }
}

fn path_key(p: &Path) -> PathKey {
    // Coordinates are finite and bounded by the model's check; the casts saturate in any case.
    let step = |v: f64| (v / SAME).round() as i64;
    let mut k: PathKey = p.nodes.iter().map(|n| (on_curve(n), step(n.x), step(n.y))).collect();
    k.sort_unstable();
    k
}

impl<'a> Matcher<'a> {
    fn of(old: Vec<&'a Path>, new: Vec<&'a Path>) -> Self {
        let kept = kept_paths(&old, &new);
        Self { old, new, kept, old_grid: None, new_grid: None, keys: None, taken: HashMap::new(), permuted: HashMap::new() }
    }
}

impl Matcher<'_> {
    fn old_node(&self, r: NodeRef) -> Option<&Node> {
        self.old.get(r.path)?.nodes.get(r.node)
    }

    fn new_node(&self, r: NodeRef) -> Option<&Node> {
        self.new.get(r.path)?.nodes.get(r.node)
    }

    /// Whether the path `path` is made up as it was, of nodes that are elsewhere.
    fn keeps_index(&mut self, path: usize) -> bool {
        let keys = self.keys();
        if keys.rearranged || keys.new.get(path) == keys.old.get(path) {
            return false;
        }
        let (Some(old), Some(new)) = (self.old.get(path), self.new.get(path)) else { return false };
        old.nodes.len() == new.nodes.len() && old.nodes.iter().zip(&new.nodes).all(|(m, n)| on_curve(m) == on_curve(n))
    }

    fn keys(&mut self) -> &Keys {
        let (old, new) = (&self.old, &self.new);
        self.keys.get_or_insert_with(|| Keys::of(old, new))
    }

    fn sort_into_grids(&mut self) {
        self.old_grid.get_or_insert_with(|| grid_of(&self.old));
        self.new_grid.get_or_insert_with(|| grid_of(&self.new));
    }

    /// Where `r` is after the edit, when only one node can be meant ([`certain_nodes`]).
    fn certain(&mut self, r: NodeRef) -> Option<NodeRef> {
        let o = self.old_node(r).map(Place::of)?;
        if let Some(path) = self.kept.as_ref().and_then(|paths| paths.get(r.path)) {
            return Some(NodeRef::new(*path, r.node));
        }
        let taken = self.is_taken(r.path);
        // Of two nodes at one place in a path that lost one, it can't be told which is left.
        let as_long = self.old.get(r.path).map(|p| p.nodes.len()) == self.new.get(r.path).map(|p| p.nodes.len());
        if !taken && as_long && self.new_node(r).is_some_and(|n| o.holds(n)) {
            return Some(r);
        }
        if let Some(path) = self.permuted(r.path) {
            self.sort_into_grids();
            return only(there(self.new_grid.as_ref()?, &self.new, o).filter(|n| n.path == path));
        }
        let in_place = !taken && self.old.len() == self.new.len();
        if in_place && self.keeps_index(r.path) {
            return Some(r);
        }
        self.sort_into_grids();
        // A path in its place lost or gained nodes: those of another path at the same place are not meant.
        let meant = |n: &NodeRef| !in_place || n.path == r.path;
        only(there(self.old_grid.as_ref()?, &self.old, o).filter(meant))?;
        only(there(self.new_grid.as_ref()?, &self.new, o).filter(meant))
    }

    /// Whether the path at index `path` is another one of the old paths now, or could be one: of two paths alike, one went.
    fn is_taken(&mut self, path: usize) -> bool {
        if let Some(taken) = self.taken.get(&path) {
            return *taken;
        }
        let keys = self.keys();
        let taken = keys.new.get(path).is_some_and(|now| {
            let alike = keys.old_count.get(now).copied().unwrap_or(0);
            if keys.old.get(path) == Some(now) { alike > 1 && keys.old.len() != keys.new.len() } else { alike > 0 }
        });
        self.taken.insert(path, taken);
        taken
    }

    /// The index of the path that has the nodes of the old path `path`, each at its place, in whatever order.
    fn permuted(&mut self, path: usize) -> Option<usize> {
        if let Some(found) = self.permuted.get(&path) {
            return *found;
        }
        let taken = self.is_taken(path);
        let keys = self.keys();
        let found = keys.old.get(path).and_then(|mine| {
            if !taken && keys.new.get(path) == Some(mine) {
                return Some(path);
            }
            let one = |count: &HashMap<PathKey, usize>| count.get(mine) == Some(&1);
            if one(&keys.old_count) && one(&keys.new_count) { keys.new.iter().position(|now| now == mine) } else { None }
        });
        self.permuted.insert(path, found);
        found
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests;
