//! Part of `cmd::audit_fix_glyph`: what more than one area uses of it.

use glyphcraft_model::{Path, Shape};

use super::*;

/// Where node `k` of `path` stands once `path.reverseContours` has reversed it: the same order
/// that command builds (a closed path keeps its start node).
pub fn reversed_index(path: &Path, k: usize) -> Option<usize> {
    let segs = path.segments();
    let last = segs.last()?;
    let mut order = Vec::with_capacity(path.nodes.len());
    if !path.closed {
        order.push(last.end);
    }
    for seg in segs.iter().rev() {
        order.extend(seg.handles.iter().rev());
        order.push(seg.start);
    }
    if path.closed {
        order.rotate_right(1);
    }
    if order.len() != path.nodes.len() {
        return None;
    }
    order.iter().position(|&i| i == k)
}
