//! Where a copy of a glyph stands in a layer, and how the glyph opens from there.
//!
//! A layer has copies of other glyphs: components among its shapes, corners, caps, segments and brushes among its hints.
//! [`copy_at`] gives the place of one as an affine, whatever kind it is, and [`opens`] is the one test every way in asks:
//!
//! | The copy | [`Opens`] |
//! |---|---|
//! | a component of a letter | [`Opens::InLine`]: the letter has a place in text |
//! | a component of a mark, or of a glyph without export and character, whose place can be undone | [`Opens::InPlace`] |
//! | the same, scaled to nothing | [`Opens::Alone`] |
//! | a corner, cap, segment or brush that its place alone puts there, but for the rounding to whole units | [`Opens::InPlace`] |
//! | one that the fitting bends, cuts or stretches, that is scaled to nothing, or that can't be fitted | [`Opens::Alone`] |
//!
//! The place of an attachment is the one the fitting gives it ([`glyphcraft_model::attach::placed`]) with all the others of the
//! layer: a cap moves the nodes that a corner beside it stands on. What is fitted onto a node of the copy afterwards, such as a corner
//! on the end of a segment, takes nothing from its place.
//!
//! What opens alone is shown as it is drawn, with its origin where the copy is ([`stands_alone`]). That place comes from the hint and
//! not from the fitting, so there is one for an attachment that can't be fitted, and it stays while the attachment is drawn anew.

use glyphcraft_geom::crossings::segment_crossing_pairs_within;
use glyphcraft_geom::{Affine, Point};
use glyphcraft_glyphdata::{GlyphData, SubCategory};
use glyphcraft_model::attach::{Placed, hint_origin, placed, used_glyph};
use glyphcraft_model::corner::{CornerTarget, corner_hint};
use glyphcraft_model::{Anchor, Font, Glyph, Layer, Node, Path, Shape};

use crate::compose::is_mark;
use crate::describe::model_node;

/// The smallest determinant of a place that points can be taken back through: a scale of a thousandth both ways.
const LEAST_DETERMINANT: f64 = 1e-6;
/// How far, in font units, the nodes of a copy may lie from where its place alone puts them, rounding included.
const MOST_OFF: f64 = 1.0;
/// Most work that goes into finding where the two segments under a corner cross.
const MAX_CROSSING_WORK: usize = 100_000;

/// Where in a layer a copy is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum At {
    /// A component, by its index among the shapes.
    Shape(usize),
    /// An attachment, by its index among the hints.
    Hint(usize),
}

/// A copy of a glyph in a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedCopy {
    /// The original.
    pub glyph: String,
    /// The original's units to the layer's.
    pub by: Affine,
    /// How far the farthest node of the copy lies from where `by` puts it, in units of the layer; 0 for a component.
    pub off: f64,
    /// The original's anchors the place comes from: moving one would move the copy.
    pub hangs: Vec<String>,
}

/// Where the original of a copy stands when it shows by itself: as it is drawn, with its origin where the copy is.
#[derive(Clone, Debug, PartialEq)]
pub struct StandsAlone {
    /// The original.
    pub glyph: String,
    /// The point of the original that it is attached by: its anchor for that, else (0, 0).
    pub origin: Point,
    /// Where that point comes, in units of the layer.
    pub node: Point,
    /// As [`PlacedCopy::hangs`].
    pub hangs: Vec<String>,
}

impl StandsAlone {
    /// The original's units to those `host` takes the layer's to. It is only moved, whatever `host` does to the layer.
    pub fn by(&self, host: Affine) -> Affine {
        Affine::translate(host * self.node - self.origin)
    }
}

/// How the original of a copy opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Over the letter that has the copy, where the copy stands.
    InPlace,
    /// By itself, without the letter: the copy is no picture of it that one can draw on.
    Alone,
    /// In the line of text, as a letter.
    InLine,
}

/// The copy at `at` in `layer`; `None` for what is no copy, where `font` lacks the original, and for an attachment that can't be
/// fitted. For an attachment the whole layer is fitted: [`attached_copies`] gives them all at that price.
pub fn copy_at(font: &Font, layer: &Layer, at: At) -> Option<PlacedCopy> {
    let shape = match at {
        At::Shape(shape) => shape,
        At::Hint(hint) => {
            attached(font, layer, hint)?;
            return copy_of(font, layer, placed(font, layer).into_iter().find(|place| place.hint == hint)?);
        }
    };
    let Shape::Component(component) = layer.shapes.get(shape)? else { return None };
    let original = font.glyph(&component.glyph)?;
    let drawn = component.pinned_layer(original).or_else(|| original.layer(&layer.master));
    let anchors = drawn.map(|drawn| drawn.anchors.as_slice()).unwrap_or_default();
    let hangs = anchors.iter().map(|anchor| &anchor.name).filter(|name| name.starts_with('_')).cloned().collect();
    Some(PlacedCopy { glyph: original.name.clone(), by: component.affine(), off: 0.0, hangs })
}

/// The corners, caps, segments and brushes of `layer` that are fitted, in the order of the hints.
pub fn attached_copies(font: &Font, layer: &Layer) -> Vec<(At, PlacedCopy)> {
    placed(font, layer).into_iter().filter_map(|place| Some((At::Hint(place.hint), copy_of(font, layer, place)?))).collect()
}

/// The kind of the attachment at `hint` ([`used_glyph`]) and its glyph; `None` for another hint and where `font` lacks the glyph.
fn attached<'f>(font: &'f Font, layer: &Layer, hint: usize) -> Option<(&'static str, &'f Glyph)> {
    let (kind, name) = used_glyph(layer.info.hints.get(hint)?)?;
    let glyph: &Glyph = font.glyph(name)?;
    Some((kind, glyph))
}

/// The attachment that the fitting put at `place`.
fn copy_of(font: &Font, layer: &Layer, place: Placed) -> Option<PlacedCopy> {
    let (kind, original) = attached(font, layer, place.hint)?;
    Some(PlacedCopy { glyph: original.name.clone(), by: place.by, off: place.off, hangs: hangs_by(kind, anchors(original, layer)) })
}

/// The anchors of the drawing that a copy in `layer` shows of the attachment `original`.
fn anchors<'f>(original: &'f Glyph, layer: &Layer) -> &'f [Anchor] {
    original.layer(&layer.master).map(|drawn| drawn.anchors.as_slice()).unwrap_or_default()
}

/// Those of `anchors` that an attachment of this kind ([`used_glyph`]) is placed by.
fn hangs_by(kind: &str, anchors: &[Anchor]) -> Vec<String> {
    let names: &[&str] = match kind {
        "corner" => &["origin", "left", "right"],
        "cap" => &["node1", "node2", "origin"],
        _ => &["start", "end"],
    };
    anchors.iter().map(|anchor| &anchor.name).filter(|name| names.contains(&name.as_str())).cloned().collect()
}

/// Where the original of the copy at `at` in `layer` stands when it shows by itself; `None` for what is no copy, where `font` lacks
/// the original, and where the copy is nowhere: its hint names no node of a path, or its place is not made of numbers.
pub fn stands_alone(font: &Font, layer: &Layer, at: At) -> Option<StandsAlone> {
    let alone = match at {
        At::Shape(_) => {
            let copy = copy_at(font, layer, at)?;
            StandsAlone { glyph: copy.glyph, origin: Point::ZERO, node: copy.by * Point::ZERO, hangs: copy.hangs }
        }
        At::Hint(hint) => {
            let (kind, original) = attached(font, layer, hint)?;
            let anchors = anchors(original, layer);
            let anchor = |name: &str| anchors.iter().rfind(|anchor| anchor.name == name).map(|anchor| Point::new(anchor.x, anchor.y));
            let origin = match kind {
                "corner" => anchor("origin"),
                "cap" => anchor("node1").filter(|_| anchor("node2").is_some()).or_else(|| anchor("origin")),
                _ => anchor("start"),
            };
            // The fitting has the paths as the outline has them.
            let node = host_point(&layer.resolved(), hint)?;
            StandsAlone { glyph: original.name.clone(), origin: origin.unwrap_or(Point::ZERO), node, hangs: hangs_by(kind, anchors) }
        }
    };
    (alone.origin.is_finite() && alone.node.is_finite()).then_some(alone)
}

/// The point of the letter that the attachment at `hint` sits on: the node of a corner or the crossing it is on, the first node of a
/// cap, the start of the segment under a segment or a brush. Where there is no such crossing or segment, the node that the hint names.
fn host_point(layer: &Layer, hint: usize) -> Option<Point> {
    let hint = layer.info.hints.get(hint)?;
    let (kind, _, shape, node) = hint_origin(hint)?;
    let (path, node) = host_node(layer, shape, node)?;
    let named = path.nodes.get(node).map(Node::point)?;
    let other = match kind {
        "corner" => match corner_hint(hint).ok().flatten().map(|corner| corner.target) {
            Some(CornerTarget::Intersection { other_shape, other_node, .. }) => {
                host_node(layer, other_shape, other_node).and_then(|other| crossing((path, node), other))
            }
            _ => None,
        },
        "cap" => None,
        _ => path.segment_ending_at(node).and_then(|segment| path.nodes.get(segment.start)).map(Node::point),
    };
    Some(other.unwrap_or(named))
}

/// The path `shape` and the place among its nodes of the one that a hint counts as `node`.
fn host_node(layer: &Layer, shape: usize, node: usize) -> Option<(&Path, usize)> {
    let Shape::Path(path) = layer.shapes.get(shape)? else { return None };
    (node < path.nodes.len()).then(|| (path, model_node(path, node)))
}

/// Where the segments that end at two nodes cross.
fn crossing((a, a_end): (&Path, usize), (b, b_end): (&Path, usize)) -> Option<Point> {
    let (a, b) = (a.segment_ending_at(a_end)?, b.segment_ending_at(b_end)?);
    let mut work = MAX_CROSSING_WORK;
    let found = segment_crossing_pairs_within(&[a.pieces.clone(), b.pieces.clone()], &mut work).ok()?;
    // Two segments that cross twice: the fitting takes the crossing nearest to where their chords cross.
    let (p1, p2, p3, p4) = (a.eval(0.0)?, a.eval(1.0)?, b.eval(0.0)?, b.eval(1.0)?);
    let d = (p1.x - p2.x) * (p3.y - p4.y) - (p1.y - p2.y) * (p3.x - p4.x);
    let chords = if d.abs() < 1e-9 { p2.midpoint(p4) } else { p1.lerp(p2, ((p1.x - p3.x) * (p3.y - p4.y) - (p1.y - p3.y) * (p3.x - p4.x)) / d) };
    found.iter().filter_map(|c| a.eval(c.ta)).min_by(|x, y| chords.distance(*x).total_cmp(&chords.distance(*y)))
}

/// How the original of the copy at `at` in `layer` opens. What is no copy opens nothing in place.
pub fn opens(font: &Font, data: &GlyphData, layer: &Layer, at: At) -> Opens {
    let Some(copy) = copy_at(font, layer, at) else {
        let unfitted = matches!(at, At::Hint(hint) if attached(font, layer, hint).is_some());
        return if unfitted { Opens::Alone } else { Opens::InLine };
    };
    // The glyphs of attachments have no place in text, whatever their names say.
    if matches!(at, At::Shape(_)) && !is_part(font, data, &copy.glyph) {
        return Opens::InLine;
    }
    if has_inverse(copy.by) && copy.off <= MOST_OFF { Opens::InPlace } else { Opens::Alone }
}

/// Whether points can be taken through `by` and back.
pub fn has_inverse(by: Affine) -> bool {
    let determinant = by.determinant().abs();
    by.as_coeffs().iter().all(|v| v.is_finite()) && determinant.is_finite() && determinant >= LEAST_DETERMINANT
}

/// Whether the glyph is drawn to stand on or in others: a mark, but not one with a width of its own in the line (Spacing
/// Combining), or a glyph that is neither exported nor has a character.
fn is_part(font: &Font, data: &GlyphData, name: &str) -> bool {
    let Some(glyph) = font.glyph(name) else { return false };
    if !glyph.export && glyph.unicodes.is_empty() {
        return true;
    }
    let sub_category = match glyph.info.sub_category.as_deref() {
        Some(stored) => SubCategory::parse(stored),
        None => data.lookup(name, &glyph.unicodes).sub_category.map(|s| s.value),
    };
    is_mark(font, data, name) && sub_category != Some(SubCategory::SpacingCombining)
}
