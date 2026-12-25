//! The position a hint is stored as (`place`): a stem hint's edge and width, or a ghost hint's
//! edge, as numbers instead of nodes. Nothing else in the hint says where it is, so a change that
//! moves the outline has to map it ([`map`]); a hint on nodes follows them.
//!
//! Stored as two numbers, or in format 2 as a brace string `"{100, 80}"`. The number is a height
//! for a horizontal stem and a ghost hint, else a horizontal position. A ghost hint's width names
//! its kind and is not a length.

use glyphcraft_geom::Affine;
use glyphcraft_plist::{Dict, Num, Number, Str, Value};

use crate::{Hint, param_flag};

/// Width the format stores for a numeric top ghost hint.
pub const TOP_GHOST_WIDTH: f64 = -20.0;
/// Width the format stores for a numeric bottom ghost hint.
pub const BOTTOM_GHOST_WIDTH: f64 = 21.0;

/// A factor or a share of the other axis this small is none.
const EPSILON: f64 = 1e-9;
/// Whole numbers beyond this are written as floats (exact integers in an `f64` end at 2^53).
const MAX_EXACT_INTEGER: f64 = 9_007_199_254_740_992.0;

/// The hint's position and width, or `None` when it has none or the stored value is not two
/// finite numbers.
pub fn get(hint: &Hint) -> Option<(f64, f64)> {
    let number = |text: &str| text.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    let item = |v: &Value| match v {
        Value::String(s) => number(s.as_str()),
        _ => v.as_num().map(Num::as_f64).filter(|v| v.is_finite()),
    };
    match hint.value.as_dict()?.get("place")? {
        Value::Array(a) => match a.items.as_slice() {
            [position, width] => Some((item(position)?, item(width)?)),
            _ => None,
        },
        Value::String(s) => {
            let (position, width) = s.as_str().trim().strip_prefix('{')?.strip_suffix('}')?.split_once(',')?;
            Some((number(position)?, number(width)?))
        }
        _ => None,
    }
}

/// Maps the hint's position by `m`, each edge rounded by `round`. A hint without a position that
/// reads stays as it is.
///
/// `false` when the hint has no place in the changed drawing and is to be left out: a stem keeps
/// its direction only where its lines stay horizontal or vertical, so a vertical stem ends with a
/// slant to the right and every stem with a turn. A mirrored stem keeps its lower edge first, and
/// a top ghost hint turned upside down is a bottom one. A stem with one edge on a node keeps its
/// numbers in the order they have: the edge they stand for is their sum, or the first of them.
pub fn map<E>(hint: &mut Hint, m: Affine, mut round: impl FnMut(f64) -> Result<f64, E>) -> Result<bool, E> {
    let Some((position, width)) = get(hint) else { return Ok(true) };
    let Value::Dict(d) = &mut hint.value else { return Ok(true) };
    let [xx, yx, xy, yy, dx, dy] = m.as_coeffs();
    let ghost = ghost(d);
    let linked = d.get("origin").is_some() || d.get("target").is_some();
    let height = ghost.is_some() || d.get("horizontal").and_then(param_flag).unwrap_or(false);
    let (across, factor, shift) = if height { (yx, yy, dy) } else { (xy, xx, dx) };
    if across.abs() > EPSILON || factor.abs() <= EPSILON {
        return Ok(false);
    }
    let first = round(position * factor + shift)?;
    let new = match ghost {
        Some(top) if factor < 0.0 => {
            turn_ghost(d, top);
            (first, if top { BOTTOM_GHOST_WIDTH } else { TOP_GHOST_WIDTH })
        }
        Some(_) => (first, width),
        None => {
            let second = round((position + width) * factor + shift)?;
            if factor < 0.0 && !linked { (second, first - second) } else { (first, second - first) }
        }
    };
    if new != (position, width)
        && let Some(place) = d.get_mut("place")
    {
        match place {
            Value::Array(a) => a.items = vec![number(new.0), number(new.1)],
            other => *other = Value::String(Str::new(format!("{{{}, {}}}", new.0 + 0.0, new.1 + 0.0))),
        }
    }
    Ok(true)
}

/// Whether `a` and `b` are the same hint but for its position and what [`map`] changes with it, the
/// side of a ghost hint.
pub fn same_but_place(a: &Hint, b: &Hint) -> bool {
    if a == b {
        return true;
    }
    let (Some(x), Some(y)) = (a.value.as_dict(), b.value.as_dict()) else { return false };
    if a.family != b.family || get(a).is_none() || get(b).is_none() {
        return false;
    }
    let ghosts = ghost(x).is_some() && ghost(y).is_some();
    let maps = |key: &str| key == "place" || (ghosts && (key == "type" || key == "target"));
    let rest = |d: &Dict| d.entries.iter().filter(|(key, _)| !maps(key.as_str())).cloned().collect::<Vec<_>>();
    rest(x) == rest(y)
}

/// Whether the hint is a ghost hint, and if so whether of a top edge.
fn ghost(d: &Dict) -> Option<bool> {
    match d.get("type")? {
        Value::String(s) if s.as_str().eq_ignore_ascii_case("TopGhost") => Some(true),
        Value::String(s) if s.as_str().eq_ignore_ascii_case("BottomGhost") => Some(false),
        Value::Number(n) => match n.value() {
            Num::Int(-1) => Some(true),
            Num::Int(1) => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Makes a ghost hint of a top edge one of a bottom edge, or the other way round.
fn turn_ghost(d: &mut Dict, top: bool) {
    match d.get_mut("type") {
        Some(Value::Number(n)) => *n = Number::int(if top { 1 } else { -1 }),
        Some(kind) => *kind = Value::String(Str::new(if top { "BottomGhost" } else { "TopGhost" })),
        None => {}
    }
    if let Some(Value::String(target)) = d.get_mut("target") {
        *target = Str::new(if top { "up" } else { "down" });
    }
}

/// A finite number as a stored value: an integer when it is whole.
fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < MAX_EXACT_INTEGER {
        return Value::Number(Number::int(v as i64));
    }
    Value::Number(Number::float(v).unwrap_or_else(|| Number::int(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Family;
    use glyphcraft_plist::openstep::parse_value;
    use std::convert::Infallible;

    /// The hint that `text` states, mapped by `m`; `None` when it is left out.
    fn mapped(text: &str, m: [f64; 6]) -> Option<Hint> {
        let mut hint = Hint { family: Family::Glyphs, value: parse_value(text).unwrap() };
        map(&mut hint, Affine::new(m), Ok::<f64, Infallible>).unwrap().then_some(hint)
    }

    fn place(text: &str, m: [f64; 6]) -> Option<(f64, f64)> {
        mapped(text, m).and_then(|h| get(&h))
    }

    #[test]
    fn a_stored_position_goes_with_the_axis_it_is_on() {
        let stem = "{horizontal = 1; place = (100, 80); type = Stem;}";
        let upright = "{place = (100, 80); type = Stem;}";
        let half = [0.5, 0.0, 0.0, 2.0, 10.0, -20.0];
        assert_eq!((place(stem, half), place(upright, half)), (Some((180.0, 160.0)), Some((60.0, 40.0))));
        assert_eq!(place("{horizontal = 1; place = \"{100, 80}\"; type = Stem;}", half), Some((180.0, 160.0)), "format 2");
        // Turned over, the lower edge still comes first.
        let over = [-1.0, 0.0, 0.0, -1.0, 600.0, 700.0];
        assert_eq!((place(stem, over), place(upright, over)), (Some((520.0, 80.0)), Some((420.0, 80.0))));
        // A slant to the right leaves heights where they are and no line upright.
        let slant = [1.0, 0.0, 0.2, 1.0, 0.0, 0.0];
        assert_eq!((place(stem, slant), place(upright, slant)), (Some((100.0, 80.0)), None));
        assert_eq!(place(stem, [0.0, 1.0, -1.0, 0.0, 0.0, 0.0]), None);
    }

    #[test]
    fn a_stem_with_one_edge_on_a_node_keeps_the_other_edge() {
        let over = [-1.0, 0.0, 0.0, 1.0, 600.0, 0.0];
        // The number is the edge at 100 + 80, and at 100.
        assert_eq!(place("{origin = (0, 1); place = (100, 80); type = Stem;}", over).map(|(p, w)| p + w), Some(420.0));
        assert_eq!(place("{place = (100, 0); target = (0, 1); type = Stem;}", over), Some((500.0, 0.0)));
    }

    #[test]
    fn hints_that_differ_by_their_position_alone() {
        let same = |a: &str, b: &str| {
            let hint = |text: &str| Hint { family: Family::Glyphs, value: parse_value(text).unwrap() };
            same_but_place(&hint(a), &hint(b))
        };
        assert!(same("{place = (100, 80); type = Stem;}", "{place = (120, 80); type = Stem;}"));
        assert!(!same("{place = (100, 80); type = Stem;}", "{horizontal = 1; place = (120, 80); type = Stem;}"));
        assert!(!same("{origin = (0, 1); place = (100, 0); type = Stem;}", "{origin = (0, 2); place = (100, 0); type = Stem;}"));
        assert!(!same("{origin = (0, 1); type = Stem;}", "{place = (100, 0); type = Stem;}"));
        assert!(same("{place = (0, -20); target = down; type = TopGhost;}", "{place = (9, 21); target = up; type = BottomGhost;}"));
    }

    #[test]
    fn a_ghost_hint_keeps_the_width_of_its_kind() {
        let top = "{place = (700, -20); target = down; type = TopGhost;}";
        assert_eq!(place(top, [2.0, 0.0, 0.0, 2.0, 5.0, 10.0]), Some((1410.0, -20.0)));
        let over = mapped(top, [1.0, 0.0, 0.0, -1.0, 0.0, 700.0]).unwrap();
        let text = |key: &str| over.value.as_dict().and_then(|d| d.get(key)).and_then(Value::as_str);
        assert_eq!((get(&over), text("type"), text("target")), (Some((0.0, 21.0)), Some("BottomGhost"), Some("up")));
    }

    #[test]
    fn a_hint_without_numbers_for_a_position_stays() {
        let turn = [0.0, 1.0, -1.0, 0.0, 0.0, 0.0];
        for text in ["{origin = (0, 0); target = (0, 1); type = Stem;}", "{place = wide; type = Stem;}", "{place = (1, 2, 3); type = Stem;}"] {
            assert_eq!(mapped(text, turn).map(|h| h.value), Some(parse_value(text).unwrap()), "{text}");
        }
    }
}
