//! How a layer is built, by which layers are told apart that take the same edits: the engine's `matchLayers` and what the
//! tools free for a move.

use crate::{LayerParts, NodeKind, Shape};

/// What one shape is: a path's closedness and node types, a component's base glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sig {
    Path(bool, Vec<NodeKind>),
    Component(String),
    Other,
}

impl Sig {
    /// Whether the two are the same but for the node a closed path's list begins with
    /// ([`crate::Path::start`]).
    pub fn same_from_start(&self, other: &Sig) -> bool {
        match (self, other) {
            (Sig::Path(true, a), Sig::Path(true, b)) => {
                let start = |kinds: &[NodeKind]| kinds.iter().position(|k| *k != NodeKind::OffCurve).unwrap_or(0);
                let round = |kinds: &[NodeKind]| kinds.iter().copied().cycle().skip(start(kinds)).take(kinds.len()).collect::<Vec<_>>();
                a.len() == b.len() && round(a) == round(b)
            }
            _ => self == other,
        }
    }
}

/// The shapes of `parts`, in the order of their list.
pub fn signature(parts: LayerParts) -> Vec<Sig> {
    signature_of(parts.shapes)
}

/// What each of `shapes` is.
pub fn signature_of(shapes: &[Shape]) -> Vec<Sig> {
    shapes
        .iter()
        .map(|s| match s {
            Shape::Path(p) => Sig::Path(p.closed, p.nodes.iter().map(|n| n.kind).collect()),
            Shape::Component(c) => Sig::Component(c.glyph.clone()),
            Shape::Image(_) | Shape::Raw(_) => Sig::Other,
        })
        .collect()
}
