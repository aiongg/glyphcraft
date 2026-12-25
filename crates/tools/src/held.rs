//! A selection that can be kept while the font changes: by ids and not by numbers.
//!
//! The numbers in a [`Selection`] are of one drawing. A node, shape, guide, note or hint has one id in every state of a document
//! ([`NodeId`], [`ShapeId`]), so a [`Held`] taken from one drawing of a layer says which numbers its things have in another. What is
//! not there any more is left out; what the tools show and allow is for [`Selection::retain_valid`] and [`Selection::retain_shown`].
//!
//! A [`Held`] is of one side of one layer, and doesn't say of which: keep the glyph, the layer and the side beside it. The ids of nodes
//! count within a layer, and those of a file begin with 1 in each. So nodes are found only in a layer that has one of the shapes the
//! selection was taken from: another glyph under the same name has other nodes with the same ids. Where edits go on for long, take it
//! anew from what [`Held::on`] gives.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_model::{Guide, Hint, Layer, LayerSide, NodeId, Shape, ShapeId};

use crate::attachment::{kind, selectable_kind};
use crate::selection::{GuideRef, GuideScope, Selection};

/// A [`Selection`] by ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    points: BTreeSet<NodeId>,
    shapes: BTreeSet<ShapeId>,
    anchors: BTreeSet<String>,
    guides: BTreeSet<(GuideScope, ShapeId)>,
    annotations: BTreeSet<ShapeId>,
    hints: BTreeSet<ShapeId>,
    /// The two segments of each crossing, each by the node it ends at and the one before that.
    intersections: BTreeSet<[NodeId; 4]>,
    /// The shapes of the layer, where nodes are held.
    layer: BTreeSet<ShapeId>,
}

impl Held {
    /// `selection`, whose numbers are of the side `side` of `layer`; `global` are the guides of the layer's master.
    pub fn of(selection: &Selection, layer: &Layer, side: LayerSide, global: &[Guide]) -> Held {
        let parts = layer.parts(side);
        let node = |shape: usize, node: usize| parts.node(shape, node).map(|node| node.id).filter(|id| !id.is_none());
        let segment = |shape: usize, end: usize| Some([node(shape, end)?, node(shape, node_before(parts.shapes, shape, end)?)?]);
        let guide = |guide: &GuideRef| {
            let list = if guide.scope == GuideScope::Local { parts.guides } else { global };
            Some((guide.scope, list.get(guide.index)?.id))
        };
        let mut held = Held {
            points: selection.points.iter().filter_map(|&(shape, at)| node(shape, at)).collect(),
            shapes: selection.shapes.iter().filter_map(|&at| Some(parts.shapes.get(at)?.id())).collect(),
            anchors: selection.anchors.clone(),
            guides: selection.guides.iter().filter_map(guide).collect(),
            annotations: selection.annotations.iter().filter_map(|&at| Some(parts.annotations.get(at)?.id)).collect(),
            hints: BTreeSet::new(),
            intersections: selection
                .intersections
                .iter()
                .filter_map(|&[a, m, b, n]| {
                    let ([one, before_one], [other, before_other]) = (segment(a, m)?, segment(b, n)?);
                    Some([one, before_one, other, before_other])
                })
                .collect(),
            layer: BTreeSet::new(),
        };
        if !selection.hints.is_empty() {
            held.hints.extend(numbered(hints_of(layer, side)).filter(|(number, _)| selection.hints.contains(number)).map(|(_, hint)| hint.id));
        }
        // What no document has numbered can't be told from anything else.
        for ids in [&mut held.shapes, &mut held.annotations, &mut held.hints] {
            ids.remove(&ShapeId::default());
        }
        held.guides.retain(|(_, id)| !id.is_none());
        if !held.points.is_empty() || !held.intersections.is_empty() {
            held.layer = shapes_of(layer).collect();
        }
        held
    }

    /// The paths `paths` of a layer, such as those in focus.
    pub fn of_paths(paths: &[usize], layer: &Layer, side: LayerSide) -> Held {
        Held::of(&Selection { shapes: paths.iter().copied().collect(), ..Selection::default() }, layer, side, &[])
    }

    /// The selection with the numbers its things have on the side `side` of `layer`, whose master has the guides `global`.
    pub fn on(&self, layer: &Layer, side: LayerSide, global: &[Guide]) -> Selection {
        let parts = layer.parts(side);
        let mut out = Selection { anchors: self.anchors.clone(), ..Selection::default() };
        out.shapes.extend(self.paths_on(layer, side));
        for (scope, list) in [(GuideScope::Local, parts.guides), (GuideScope::Global, global)] {
            let is_held = |guide: &Guide| self.guides.contains(&(scope, guide.id));
            out.guides.extend(list.iter().enumerate().filter(|(_, guide)| is_held(guide)).map(|(index, _)| GuideRef { scope, index }));
        }
        out.annotations.extend(parts.annotations.iter().enumerate().filter(|(_, note)| self.annotations.contains(&note.id)).map(|(at, _)| at));
        if !self.hints.is_empty() {
            out.hints.extend(numbered(hints_of(layer, side)).filter(|(_, hint)| self.hints.contains(&hint.id)).map(|(number, _)| number));
        }
        if self.layer.is_empty() || !shapes_of(layer).any(|id| self.layer.contains(&id)) {
            return out;
        }

        let mut wanted: BTreeMap<NodeId, Option<(usize, usize)>> =
            self.points.iter().chain(self.intersections.iter().flatten()).map(|id| (*id, None)).collect();
        for (at, shape) in parts.shapes.iter().enumerate() {
            let Shape::Path(path) = shape else { continue };
            for (nth, node) in path.nodes.iter().enumerate() {
                if let Some(place) = wanted.get_mut(&node.id) {
                    *place = Some((at, nth));
                }
            }
        }
        let place = |id: &NodeId| wanted.get(id).copied().flatten();
        out.points.extend(self.points.iter().filter_map(place));
        // A crossing names a segment by the node it ends at, so the node before that has to be the same one too.
        let segment = |end: &NodeId, before: &NodeId| {
            let (shape, end) = place(end)?;
            (place(before)? == (shape, node_before(parts.shapes, shape, end)?)).then_some((shape, end))
        };
        out.intersections.extend(self.intersections.iter().filter_map(|[one, before_one, other, before_other]| {
            let ((a, m), (b, n)) = (segment(one, before_one)?, segment(other, before_other)?);
            Some([a, m, b, n])
        }));
        out
    }

    /// The numbers the held shapes have on the side `side` of `layer`, in their order there.
    pub fn paths_on(&self, layer: &Layer, side: LayerSide) -> Vec<usize> {
        if self.shapes.is_empty() {
            return Vec::new();
        }
        layer.parts(side).shapes.iter().enumerate().filter(|(_, shape)| self.shapes.contains(&shape.id())).map(|(at, _)| at).collect()
    }

    /// Whether both hold the same things, of one layer as it was at two times.
    pub fn is_same_choice(&self, other: &Held) -> bool {
        let Held { points, shapes, anchors, guides, annotations, hints, intersections, layer: _ } = self;
        (points, shapes, anchors, guides, annotations, hints, intersections)
            == (&other.points, &other.shapes, &other.anchors, &other.guides, &other.annotations, &other.hints, &other.intersections)
    }

    pub fn is_empty(&self) -> bool {
        *self == Held::default()
    }

    /// How many nodes are held.
    pub fn count_of_nodes(&self) -> usize {
        self.points.len()
    }
}

/// The node before node `end` of a path, round its list.
fn node_before(shapes: &[Shape], shape: usize, end: usize) -> Option<usize> {
    let Some(Shape::Path(path)) = shapes.get(shape) else { return None };
    end.checked_sub(1).or_else(|| path.nodes.len().checked_sub(1))
}

/// The ids of the shapes on both sides of a layer.
fn shapes_of(layer: &Layer) -> impl Iterator<Item = ShapeId> {
    let both = [LayerSide::Foreground, LayerSide::Background].into_iter().flat_map(move |side| layer.parts(side).shapes);
    both.map(Shape::id).filter(|id| !id.is_none())
}

fn hints_of(layer: &Layer, side: LayerSide) -> &[Hint] {
    match side {
        LayerSide::Foreground => &layer.info.hints,
        LayerSide::Background => layer.info.background.as_ref().map(|background| background.hints.as_slice()).unwrap_or_default(),
    }
}

/// The hints that can be selected, each with the number a [`Selection`] has for it: an attachment its place in the list, a PostScript
/// hint its place among the PostScript hints alone. A number that names an attachment is no PostScript hint.
fn numbered(hints: &[Hint]) -> impl Iterator<Item = (usize, &Hint)> {
    let attached = move |at: usize| hints.get(at).and_then(kind).is_some_and(selectable_kind);
    let mut postscript = 0;
    hints.iter().enumerate().filter_map(move |(at, hint)| {
        if hint.is_postscript() {
            let number = postscript;
            postscript += 1;
            return (!attached(number)).then_some((number, hint));
        }
        attached(at).then_some((at, hint))
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::plist::openstep::parse_value;
    use glyphcraft_model::{Annotation, Background, Component, Extra, Family, Font, Ids, Node, NodeKind, Path};

    use super::*;

    const FRONT: LayerSide = LayerSide::Foreground;

    fn hint(text: &str) -> Hint {
        Hint::new(Family::Glyphs, parse_value(text).unwrap())
    }

    fn note(x: f64) -> Annotation {
        Annotation { id: ShapeId::default(), kind: "Circle".into(), x, y: 0.0, angle: 0.0, text: None, width: 0.0, extra: Extra::default() }
    }

    /// A document with two glyphs that are drawn alike and a global guide in its one master: two paths and a component, and two of
    /// each other thing.
    fn document() -> (Font, Ids) {
        let mut font = Font::new("Test");
        let guides = || [10.0, 20.0].map(|x| Guide { x, ..Guide::default() }).to_vec();
        std::sync::Arc::make_mut(&mut font.masters)[0].guides = guides();
        let id = font.masters[0].id.clone();
        for name in ["A", "B"] {
            let mut glyph = font.glyph_mut(name).unwrap();
            let layer = glyph.layer_mut(&id).unwrap();
            layer.shapes = vec![
                Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)),
                Shape::Component(Component::new("C", 0.0, 0.0)),
                Shape::Path(Path::rect(50.0, 50.0, 200.0, 200.0)),
            ];
            layer.info.guides = guides();
            layer.info.annotations = [10.0, 20.0].map(note).to_vec();
            layer.info.hints = ["{type = TTStem;}", "{type = Stem; place = \"{0, 1}\";}", "{type = Stem; place = \"{0, 2}\";}"].map(hint).to_vec();
        }
        let ids = Ids::of_opened(&mut font, true);
        (font, ids)
    }

    fn layer(font: &Font, glyph: &str) -> Layer {
        font.glyph(glyph).unwrap().layers[0].clone()
    }

    fn global(index: usize) -> GuideRef {
        GuideRef { scope: GuideScope::Global, index }
    }

    fn local(index: usize) -> GuideRef {
        GuideRef { scope: GuideScope::Local, index }
    }

    /// The second of everything, and the crossing of the upper side of the first path with the left one of the last.
    fn second() -> Selection {
        Selection {
            points: [(0, 1), (2, 3)].into(),
            shapes: [1].into(),
            anchors: ["top".to_string()].into(),
            guides: [local(1), global(1)].into(),
            annotations: [1].into(),
            hints: [1].into(),
            intersections: [[0, 3, 2, 0]].into(),
        }
    }

    #[test]
    fn a_held_selection_has_the_numbers_of_each_drawing() {
        let (mut font, mut ids) = document();
        let before = font.clone();
        let was = layer(&font, "A");
        let held = Held::of(&second(), &was, FRONT, &font.masters[0].guides);
        assert_eq!(held.on(&was, FRONT, &font.masters[0].guides), second());

        std::sync::Arc::make_mut(&mut font.masters)[0].guides.remove(0);
        let mut glyph = font.glyph_mut("A").unwrap();
        let edited = &mut glyph.layers[0];
        if let Shape::Path(path) = &mut edited.shapes[0] {
            path.nodes.insert(1, Node::new(50.0, 0.0, NodeKind::Line));
        }
        edited.shapes.rotate_left(1);
        edited.info.guides.remove(0);
        edited.info.annotations.insert(0, note(5.0));
        edited.info.hints.remove(1);
        drop(glyph);
        ids.number(&mut font, &before, &[]);
        let now = layer(&font, "A");
        let expected = Selection {
            points: [(2, 2), (1, 3)].into(),
            shapes: [0].into(),
            guides: [local(0), global(0)].into(),
            annotations: [2].into(),
            hints: [0].into(),
            intersections: [[2, 4, 1, 0]].into(),
            ..second()
        };
        let there = held.on(&now, FRONT, &font.masters[0].guides);
        assert_eq!(there, expected);
        // And back, from either one.
        assert_eq!(held.on(&was, FRONT, &before.masters[0].guides), second());
        assert_eq!(Held::of(&there, &now, FRONT, &font.masters[0].guides).on(&was, FRONT, &before.masters[0].guides), second());
        assert_eq!(Held::of_paths(&[2, 0], &was, FRONT).paths_on(&now, FRONT), [1, 2]);
    }

    #[test]
    fn what_is_gone_is_not_held_by_what_took_its_number() {
        let (mut font, mut ids) = document();
        let before = font.clone();
        let held = Held::of(&second(), &layer(&font, "A"), FRONT, &font.masters[0].guides);
        let mut glyph = font.glyph_mut("A").unwrap();
        let edited = &mut glyph.layers[0];
        if let Shape::Path(path) = &mut edited.shapes[0] {
            path.nodes.remove(1);
            // Splits the segment of the crossing.
            path.nodes.insert(2, Node::new(50.0, 100.0, NodeKind::Line));
        }
        edited.shapes.remove(1);
        edited.info.guides.remove(1);
        edited.info.annotations.remove(1);
        edited.info.hints.remove(2);
        drop(glyph);
        ids.number(&mut font, &before, &[]);
        let expected = Selection { points: [(1, 3)].into(), anchors: second().anchors, guides: [global(1)].into(), ..Selection::default() };
        assert_eq!(held.on(&layer(&font, "A"), FRONT, &font.masters[0].guides), expected);
    }

    /// The other glyph has nodes with the same ids, and so may the background.
    #[test]
    fn nothing_is_found_in_another_glyph_or_on_the_other_side() {
        let (font, _) = document();
        let (one, other) = (layer(&font, "A"), layer(&font, "B"));
        let held = Held::of(&second(), &one, FRONT, &[]);
        let names = Selection { anchors: second().anchors, ..Selection::default() };
        assert_eq!(held.on(&other, FRONT, &[]), names);

        let mut swapped = one.clone();
        let shapes = std::mem::take(&mut swapped.shapes);
        swapped.info.background = Some(Background { shapes, ..Background::default() });
        let points = Held::of(&Selection { points: second().points, ..Selection::default() }, &one, FRONT, &[]);
        assert!(points.on(&swapped, FRONT, &[]).is_empty());
        assert_eq!(points.on(&swapped, LayerSide::Background, &[]).points, second().points);
    }
}
