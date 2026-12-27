//! Part of `cmd::node::ops`: what more than one area uses of it.

use glyphcraft_model::{Node, NodeKind, Path};

/// The node before `i` in path order (wrapping round a closed path).
pub fn prev(path: &Path, i: usize) -> Option<usize> {
    let n = path.nodes.len();
    if i >= n {
        None
    } else if i > 0 {
        Some(i - 1)
    } else if path.closed && n > 1 {
        Some(n - 1)
    } else {
        None
    }
}

/// The node after `i` in path order (wrapping round a closed path).
pub fn next(path: &Path, i: usize) -> Option<usize> {
    let n = path.nodes.len();
    if i + 1 < n {
        Some(i + 1)
    } else if i < n && path.closed && n > 1 {
        Some(0)
    } else {
        None
    }
}

pub fn on(path: &Path, i: usize) -> bool {
    path.nodes.get(i).is_some_and(Node::on_curve)
}

/// For an off-curve node: the on-curve node it belongs to, and that node's neighbour on the
/// other side (the opposite handle, or the other end of a straight segment).
pub fn handle_owner(path: &Path, j: usize) -> Option<(usize, Option<usize>)> {
    if on(path, j) {
        return None;
    }
    if let Some(k) = prev(path, j).filter(|&k| on(path, k)) {
        return Some((k, prev(path, k)));
    }
    if let Some(k) = next(path, j).filter(|&k| on(path, k)) {
        return Some((k, next(path, k)));
    }
    None
}

pub fn with_kind(n: &Node, kind: NodeKind) -> Node {
    let mut c = n.clone();
    c.kind = kind;
    c
}

pub fn malformed() -> String {
    "its node list is malformed".into()
}

/// The path drawn the other way round. A closed path keeps its start node.
pub fn reversed(path: &Path) -> Result<Path, String> {
    if path.is_implied_spline() {
        let mut out = path.clone();
        if let Some(rest) = out.nodes.get_mut(1..) {
            rest.reverse();
        }
        return Ok(out);
    }
    let segs = path.segments();
    let Some(last) = segs.last() else { return Ok(path.clone()) };
    let node = |i: usize| path.nodes.get(i).ok_or_else(malformed);
    let mut nodes = Vec::with_capacity(path.nodes.len());
    if !path.closed {
        nodes.push(with_kind(node(last.end)?, NodeKind::Line));
    }
    for seg in segs.iter().rev() {
        for &h in seg.handles.iter().rev() {
            nodes.push(node(h)?.clone());
        }
        nodes.push(with_kind(node(seg.start)?, node(seg.end)?.kind));
    }
    if path.closed {
        // The start node was pushed last.
        nodes.rotate_right(1);
    }
    if nodes.len() != path.nodes.len() {
        return Err(malformed());
    }
    let mut out = path.clone();
    out.nodes = nodes;
    Ok(out)
}
