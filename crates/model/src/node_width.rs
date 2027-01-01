//! Per-node stroke widths, the data the Thickness tool edits (`thickness` row,
//! `docs/plans/M13.md` § 4 › M13.38).
//!
//! A stroked path draws a band of the path's stroke width along it. An on-curve node may carry
//! its own width instead, as `[left, right]` under [`crate::fc_keys::NODE_WIDTH`] in its user
//! data: the distances, in font units, from the node to the band's left and right edges, looking
//! along the path direction. Between two nodes the band changes smoothly from one node's widths
//! to the next one's. A node without its own value takes the path's: the stroke width split by
//! the stroke position ([`path_sides`]). Between the nodes a stroke can have widths too
//! ([`crate::width_points`]).
//!
//! The stroke outline reads these values (`glyphcraft_compile::thickness`); `path.setNodeWidths`
//! writes them.

use glyphcraft_plist::{Array, Dict, Number, Value};

use crate::fc_keys::{NODE_PEN, NODE_WIDTH};
use crate::nib::Kind;
use crate::{Dimension, Node, Path, width_points};

/// Widest distance from a node to one edge of its stroke, in font units (the widest stroke).
pub const MAX_NODE_WIDTH: f64 = 10_000.0;

/// Whether `w` can be one side of a node's width: a finite number from 0 to [`MAX_NODE_WIDTH`].
pub fn valid_side(w: f64) -> bool {
    w.is_finite() && (0.0..=MAX_NODE_WIDTH).contains(&w)
}

/// The node's own `[left, right]` widths, or `None` when it has none or the stored value is not
/// two usable numbers (such a value is ignored, as if absent).
pub fn get(node: &Node) -> Option<[f64; 2]> {
    let items = &node.info.user_data.get(NODE_WIDTH)?.as_array()?.items;
    let [l, r] = items.as_slice() else { return None };
    let (l, r) = (l.as_num()?.as_f64(), r.as_num()?.as_f64());
    (valid_side(l) && valid_side(r)).then_some([l, r])
}

/// The angle of the line across the path and the rates before and after, at a node or a width point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    /// Degrees, counter-clockwise, from -[`MAX_ANGLE`] to [`MAX_ANGLE`].
    pub angle: f64,
    /// Before and after, along the path, from [`MIN_RATE`] to [`MAX_RATE`].
    pub rates: [f64; 2],
}

impl Default for Pen {
    fn default() -> Self {
        Self { angle: 0.0, rates: [1.0, 1.0] }
    }
}

/// Farthest the line across the path is turned.
pub const MAX_ANGLE: f64 = 180.0;
/// The least and most rate that is kept. More than 1 draws as 1.
pub const MIN_RATE: f64 = -1.0;
pub const MAX_RATE: f64 = 2.0;

pub fn valid_angle(a: f64) -> bool {
    a.is_finite() && (-MAX_ANGLE..=MAX_ANGLE).contains(&a)
}

pub fn valid_rate(r: f64) -> bool {
    r.is_finite() && (MIN_RATE..=MAX_RATE).contains(&r)
}

/// The angle and rates a dictionary states; what is missing or unusable is the default.
pub(crate) fn pen_of(dict: &Dict) -> Pen {
    let number = |key: &str| dict.get(key).and_then(Value::as_num).map(|n| n.as_f64());
    let d = Pen::default();
    let rate = |key: &str| number(key).filter(|r| valid_rate(*r)).unwrap_or(1.0);
    Pen { angle: number("angle").filter(|a| valid_angle(*a)).unwrap_or(d.angle), rates: [rate("before"), rate("after")] }
}

/// Adds what of `pen` is not the default to `dict`.
pub(crate) fn pen_into(dict: &mut Dict, pen: Pen) -> Result<(), String> {
    if !(valid_angle(pen.angle) && pen.rates.iter().all(|r| valid_rate(*r))) {
        return Err(format!("an angle must be from -{MAX_ANGLE} to {MAX_ANGLE} degrees and a rate from {MIN_RATE} to {MAX_RATE}"));
    }
    let [before, after] = pen.rates;
    for (key, value, usual) in [("angle", pen.angle, 0.0), ("before", before, 1.0), ("after", after, 1.0)] {
        if value != usual {
            dict.insert(key, Number::float(value).map(Value::Number).ok_or("not a finite number")?);
        }
    }
    Ok(())
}

/// The node's own angle and rates; `None` when it states none.
pub fn pen(node: &Node) -> Option<Pen> {
    node.info.user_data.get(NODE_PEN).and_then(Value::as_dict).map(pen_of).filter(|p| *p != Pen::default())
}

/// Stores the node's angle and rates; the default removes what is stored.
pub fn set_pen(node: &mut Node, pen: Pen) -> Result<(), String> {
    let mut dict = Dict::new();
    pen_into(&mut dict, pen)?;
    if dict.entries.is_empty() {
        if node.info.user_data.get(NODE_PEN).is_some() {
            node.info.user_data.0.retain(|key, _| key != NODE_PEN);
            node.info.tidy();
        }
    } else {
        node.info.user_data.0.insert(NODE_PEN, Value::Dict(dict));
    }
    Ok(())
}

/// Stores `widths` as the node's own value, or removes it with `None`. Values outside
/// [`valid_side`] are refused and change nothing.
pub fn set(node: &mut Node, widths: Option<[f64; 2]>) -> Result<(), String> {
    match widths {
        Some([l, r]) => {
            if !(valid_side(l) && valid_side(r)) {
                return Err(format!("a node's widths must be from 0 to {MAX_NODE_WIDTH} units, got [{l}, {r}]"));
            }
            let num = |v: f64| Number::float(v).map(Value::Number).ok_or_else(|| format!("the width {v} is not a finite number"));
            let value = Value::Array(Array { items: vec![num(l)?, num(r)?], ..Array::default() });
            node.info.user_data.0.insert(NODE_WIDTH, value);
        }
        None => {
            if node.info.user_data.get(NODE_WIDTH).is_none() {
                return Ok(());
            }
            let dict = &mut node.info.user_data.0;
            if let Some(i) = dict.entries.iter().position(|(k, _)| k.as_str() == NODE_WIDTH) {
                dict.remove_at(i);
            }
            node.info.tidy();
        }
    }
    Ok(())
}

/// Whether the stroke of `path` has widths of its own somewhere: at a node or at a width point.
pub fn has_any(path: &Path) -> bool {
    let points = |i: usize, n: &Node| width_points::stated(n) && path.ends_segment(i) && !width_points::get(n).is_empty();
    path.nodes.iter().enumerate().any(|(i, n)| get(n).is_some() || pen(n).is_some() || points(i, n))
}

/// The `[left, right]` widths of a stroke `width` units wide at `position` (−1 wholly left of the
/// path direction, 0 centred, 1 wholly right): what a node without its own value takes.
pub fn path_sides(width: f64, position: f64) -> [f64; 2] {
    let half = width / 2.0;
    let p = position.clamp(-1.0, 1.0);
    [half * (1.0 - p), half * (1.0 + p)]
}

/// The stroke width and position (−1 left to 1 right) of `path`, or `None` when the path has no
/// stroke (no width, a width of 0 or less, or one that is not a plain number). No stored position
/// is centred.
pub fn path_stroke(path: &Path) -> Option<(f64, f64)> {
    let attrs = &path.info.attrs;
    let width = attrs.stroke_width.as_ref().and_then(Dimension::number).filter(|w| *w > 0.0)?;
    // A flat nib lies on the line, whatever is stored for the other kinds.
    let position = attrs.stroke_pos.as_ref().and_then(Dimension::number).filter(|_| Kind::of(attrs) != Kind::Flat).unwrap_or(0.0);
    Some((width, position.clamp(-1.0, 1.0)))
}

/// The widths `node` is drawn with on a path stroked `width` wide at `position`.
pub fn resolved(node: &Node, width: f64, position: f64) -> [f64; 2] {
    get(node).unwrap_or_else(|| path_sides(width, position))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeKind;

    #[test]
    fn node_widths_round_trip_through_user_data_and_clear_cleanly() {
        let mut node = Node::new(10.0, 20.0, NodeKind::Line);
        assert_eq!(get(&node), None);
        set(&mut node, Some([12.0, 30.5])).unwrap();
        assert_eq!(get(&node), Some([12.0, 30.5]));
        assert!(set(&mut node, Some([f64::NAN, 1.0])).is_err());
        assert!(set(&mut node, Some([-1.0, 1.0])).is_err());
        assert_eq!(get(&node), Some([12.0, 30.5]), "a refused value changes nothing");
        set(&mut node, None).unwrap();
        assert_eq!(get(&node), None);
        assert_eq!(node, Node::new(10.0, 20.0, NodeKind::Line), "clearing leaves no empty user data behind");
    }

    #[test]
    fn a_path_value_splits_by_position() {
        assert_eq!(path_sides(40.0, 0.0), [20.0, 20.0]);
        assert_eq!(path_sides(40.0, -1.0), [40.0, 0.0]);
        assert_eq!(path_sides(40.0, 0.5), [10.0, 30.0]);
    }
}
