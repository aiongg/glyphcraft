//! Where Align and Distribute put things: how far each of them moves, from the boxes around them. `super::transform`
//! finds the things and moves them.

use glyphcraft_geom::{Rect, Vec2};
use serde_json::Value;

use super::*;
use crate::params::{Params, TargetKind};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "transform.distribute",
            "Distribute",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, axis: \"horizontal\" | \"vertical\", gap?: units (within ±100000), matchLayers?: bool} moves the objects along one axis until the gaps between their boxes are equal; a node counts as a point. The first and the last object stay where they are. With `gap` the first (the leftmost or the lowest) stays and each next one follows at that distance. Three objects at least, two with `gap`; fewer change nothing. Objects as for transform.alignLeft, `matchLayers` and `freed` too → {glyph, moved: count, message?, freed?, matched?, skipped?}",
            has_doc,
            distribute
        )
        .targets(&[
            TargetKind::Layer,
            TargetKind::Points,
            TargetKind::Segments,
            TargetKind::Shapes,
            TargetKind::Anchors,
            TargetKind::Guides,
            TargetKind::Annotations,
        ]),
    ]
}

/// Largest distance `gap` may give, in units.
const MAX_GAP: f64 = 100_000.0;

/// What one align button lines up.
#[derive(Clone, Copy, Debug)]
pub(super) enum Edge {
    Left,
    CenterHorizontal,
    Right,
    Top,
    CenterVertical,
    Bottom,
}

/// The box an align button brings things to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum To {
    /// The box around the things.
    Selection,
    /// From 0 to the advance width, and as high as everything drawn on the side.
    Glyph,
    /// From 0 to the advance width, and from the baseline to the x-height, or to the cap height for an uppercase glyph.
    Heights,
}

impl To {
    pub(super) fn parse(p: &Params) -> Result<To> {
        match p.opt_str("to")? {
            None | Some("selection") => Ok(To::Selection),
            Some("glyph") => Ok(To::Glyph),
            Some("heights") => Ok(To::Heights),
            Some(other) => Err(p.bad(format!("`to` must be selection, glyph or heights, got \"{other}\""))),
        }
    }
}

/// How things are put in order.
#[derive(Clone, Copy, Debug)]
pub(super) enum Arrange {
    Align(Edge, To),
    /// Along the horizontal axis when `across`, at the distance `gap` or, without one, evenly.
    Spread {
        across: bool,
        gap: Option<f64>,
    },
}

impl Arrange {
    /// The fewest things it does something with, and what it says to one that is less.
    pub(super) fn least(self) -> (usize, &'static str) {
        match self {
            Arrange::Align(_, To::Selection) => (2, "Select at least two objects to align them with each other."),
            Arrange::Align(..) => (1, "Nothing is selected to align."),
            Arrange::Spread { gap: Some(_), .. } => (2, "Select at least two objects to set the distance between them."),
            Arrange::Spread { gap: None, .. } => (3, "Select at least three objects to distribute them evenly."),
        }
    }

    /// What it lines up with.
    pub(super) fn to(self) -> To {
        match self {
            Arrange::Align(_, to) => to,
            Arrange::Spread { .. } => To::Selection,
        }
    }

    /// How far each of `boxes` moves. `area` is the box they are brought to.
    pub(super) fn shifts(self, boxes: &[Rect], area: Rect) -> Vec<Vec2> {
        match self {
            Arrange::Align(edge, _) => boxes.iter().map(|b| align(edge, *b, area)).collect(),
            Arrange::Spread { across, gap } => {
                let sides: Vec<(f64, f64)> = boxes.iter().map(|b| if across { (b.x0, b.x1) } else { (b.y0, b.y1) }).collect();
                let along = |by: f64| if across { Vec2::new(by, 0.0) } else { Vec2::new(0.0, by) };
                spread(&sides, gap).into_iter().map(along).collect()
            }
        }
    }
}

fn align(edge: Edge, b: Rect, area: Rect) -> Vec2 {
    let centre = |lo: f64, hi: f64| f64::midpoint(lo, hi);
    match edge {
        Edge::Left => Vec2::new(area.x0 - b.x0, 0.0),
        Edge::CenterHorizontal => Vec2::new(centre(area.x0, area.x1) - centre(b.x0, b.x1), 0.0),
        Edge::Right => Vec2::new(area.x1 - b.x1, 0.0),
        Edge::Top => Vec2::new(0.0, area.y1 - b.y1),
        Edge::CenterVertical => Vec2::new(0.0, centre(area.y0, area.y1) - centre(b.y0, b.y1)),
        Edge::Bottom => Vec2::new(0.0, area.y0 - b.y0),
    }
}

/// How far each of `sides`, the two ends of a thing along an axis, moves so that the distances between them are `gap`, or
/// without one equal, with the first and the last where they are.
fn spread(sides: &[(f64, f64)], gap: Option<f64>) -> Vec<f64> {
    let mut order: Vec<(usize, f64, f64)> = sides.iter().enumerate().map(|(nth, (low, high))| (nth, *low, *high)).collect();
    order.sort_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)));
    let mut out = vec![0.0; sides.len()];
    let (Some(first), Some(last)) = (order.first(), order.last()) else { return out };
    let gap = gap.unwrap_or_else(|| {
        let sizes: f64 = order.iter().map(|(_, low, high)| high - low).sum();
        (last.2 - first.1 - sizes) / order.len().saturating_sub(1).max(1) as f64
    });
    let mut at = first.1;
    for (nth, low, high) in &order {
        if let Some(out) = out.get_mut(*nth) {
            *out = at - low;
        }
        at += high - low + gap;
    }
    out
}

fn distribute(s: &mut Session, v: &Value) -> Result<Value> {
    const ID: &str = "transform.distribute";
    let p = Params::new(ID, v)?;
    let across = match p.str("axis")? {
        "horizontal" => true,
        "vertical" => false,
        other => return Err(p.bad(format!("`axis` must be horizontal or vertical, got \"{other}\""))),
    };
    let gap = p.opt_f64("gap")?;
    if gap.is_some_and(|gap| gap.abs() > MAX_GAP) {
        return Err(p.bad(format!("`gap` must be within ±{MAX_GAP}")));
    }
    let label = if across { "Distribute Horizontally" } else { "Distribute Vertically" };
    super::transform::arrange(s, &p, label, Arrange::Spread { across, gap })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_become_equal_or_the_one_that_is_given() {
        // Out of order, and of different sizes: 0 to 10, 90 to 100, 20 to 50.
        let sides = [(0.0, 10.0), (90.0, 100.0), (20.0, 50.0)];
        assert_eq!(spread(&sides, None), [0.0, 0.0, 15.0], "25 on both sides of the middle one");
        assert_eq!(spread(&sides, Some(5.0)), [0.0, -40.0, -5.0], "15 to 45, then 50 to 60");
        assert_eq!(spread(&[(0.0, 0.0), (10.0, 10.0), (100.0, 100.0)], None), [0.0, 40.0, 0.0], "nodes");
        assert!(spread(&[], None).is_empty());
    }
}
