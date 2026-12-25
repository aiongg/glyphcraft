//! The reversed arrangement of alternate layers: a master layer that carries the range itself and
//! a layer under the same master with every bound empty (`[]`), which holds the master's normal
//! drawing. Row: `alternateLayer.onMasterLayer`.
//!
//! What counts as such a pair follows fontc's `resolve_reverse_bracket_layers`
//! (`glyphs-reader/src/font.rs` at 4504578, Apache-2.0, see `NOTICE`): the master layer has a
//! bound and exactly one layer under the master is a `[]` layer. Any other `[]` layer is an
//! ordinary layer that no font is made from.

use std::collections::HashSet;
use std::sync::Arc;

use crate::pinned::is_outline_layer;
use crate::{AxisRule, Font, Glyph, GlyphTable, Layer, Shape};

/// Whether `layer` has a range with at least one bound.
pub fn has_range(layer: &Layer) -> bool {
    layer.info.attrs.axis_rules.values().any(|r| r.min.is_some() || r.max.is_some())
}

/// The least part of an axis a range counts as covering in [`coverage`].
const LEAST_PART: f64 = 1e-9;

/// How much of the designspace the ranges `rules` cover, as the logarithm of the part: 0 for all
/// of it, and lower the narrower the ranges are. `spans` are the axes' lowest and highest design
/// coordinates ([`crate::axes::design_spans`]); a range counts only as far as it lies on its axis.
///
/// Of the alternate layers whose ranges hold at one location, the ones that cover least apply, in
/// a static font and in a variable one.
pub fn coverage(rules: &[AxisRule], spans: &[(f64, f64)]) -> f64 {
    let part = |rule: &AxisRule, (lowest, highest): (f64, f64)| {
        if highest <= lowest {
            return 1.0;
        }
        let on_axis = |v: f64| v.max(lowest).min(highest);
        let (from, to) = (rule.min.map_or(lowest, on_axis), rule.max.map_or(highest, on_axis));
        ((to - from) / (highest - lowest)).max(LEAST_PART)
    };
    rules.iter().zip(spans).map(|(rule, span)| part(rule, *span).ln()).sum()
}

/// Whether `layer` is a `[]` layer: an alternate layer with every bound empty and no other role.
pub fn is_blank_alternate(layer: &Layer) -> bool {
    let a = &layer.info.attrs;
    !layer.is_master_layer() && !a.axis_rules.is_empty() && !has_range(layer) && a.coordinates.is_empty() && is_outline_layer(layer)
}

/// The `[]` layer that holds the normal drawing of `glyph` at `master`, when the master layer
/// carries a range and there is exactly one such layer.
pub fn partner<'a>(glyph: &'a Glyph, master: &str) -> Option<&'a Layer> {
    glyph.layer(master).filter(|l| has_range(l))?;
    let mut blank = glyph.layers.iter().filter(|l| l.master == master && is_blank_alternate(l));
    let found = blank.next()?;
    blank.next().is_none().then_some(found)
}

/// The layer with the normal drawing of `glyph` at `master`: the master layer, or its [`partner`].
pub fn normal_layer<'a>(glyph: &'a Glyph, master: &str) -> Option<&'a Layer> {
    partner(glyph, master).or_else(|| glyph.layer(master))
}

/// `font` with the pairs turned round, so that each master layer holds the normal drawing and an
/// ordinary alternate layer the ranged one, and with every other `[]` layer made an ordinary
/// layer. `None` when the font has no `[]` layer.
///
/// The two layers of a pair trade places and ids; each keeps its own name.
pub fn in_plain_form(font: &Font) -> Option<Font> {
    with_glyphs(font, |g| g.layers.iter().any(is_blank_alternate), true)
}

/// [`in_plain_form`] for the pairs alone: any other `[]` layer stays as it is. `None` when the font
/// has no pair.
pub fn with_pairs_turned(font: &Font) -> Option<Font> {
    with_glyphs(font, |g| pairs(g).next().is_some(), false)
}

/// The master layers of `g` that have a [`partner`], and it.
pub fn pairs(g: &Glyph) -> impl Iterator<Item = (&Layer, &Layer)> {
    g.layers.iter().filter(|l| l.is_master_layer()).filter_map(move |l| Some((l, partner(g, &l.id)?)))
}

/// How deep [`switches_at`] follows components, and how many glyphs it looks at.
const SWITCH_DEPTH: usize = 12;
const SWITCH_GLYPHS: usize = 1_000;

/// Whether an alternate layer can take the place of the master layers of `glyph` at `location` (design coordinates, one
/// per axis), in it or in a part of it. A font made there does not draw such a glyph as the master layer has it, not
/// even at the location of a master. The bounds of a range belong to it.
pub fn switches_at(font: &Font, glyph: &Glyph, location: &[f64]) -> bool {
    let holds = |layer: &Layer| {
        let within = |(rule, at): (&AxisRule, &f64)| rule.min.is_none_or(|min| *at >= min) && rule.max.is_none_or(|max| *at <= max);
        !layer.is_master_layer() && has_range(layer) && layer.info.attrs.axis_rules.in_order(&font.axes).iter().zip(location).all(within)
    };
    if location.is_empty() {
        return false;
    }
    let mut seen: HashSet<&str> = HashSet::from([glyph.name.as_str()]);
    let mut open = vec![(glyph, 0)];
    while let Some((glyph, depth)) = open.pop() {
        // The master layer of a pair holds the ranged drawing: outside its range the partner applies.
        if glyph.layers.iter().any(holds) || pairs(glyph).next().is_some() {
            return true;
        }
        if depth >= SWITCH_DEPTH {
            continue;
        }
        for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = shape
                && let Some(part) = font.glyph(&c.glyph)
                && seen.len() < SWITCH_GLYPHS
                && seen.insert(part.name.as_str())
            {
                open.push((part, depth + 1));
            }
        }
    }
    false
}

/// `font` with the glyphs `changes` picks in plain form; `others`: also their `[]` layers without a
/// pair. `None` when it picks none.
fn with_glyphs(font: &Font, changes: impl Fn(&Glyph) -> bool, others: bool) -> Option<Font> {
    if !font.glyphs.iter().any(|g| changes(g)) {
        return None;
    }
    let glyphs = font.glyphs.as_arcs().iter().map(|g| if changes(g) { Arc::new(turned(g, others)) } else { Arc::clone(g) }).collect();
    let mut out = font.clone();
    out.glyphs = GlyphTable::from_glyphs(glyphs);
    Some(out)
}

/// `g` with the layers of each pair in each other's place; `others`: also without the axis rules of
/// its other `[]` layers.
fn turned(g: &Glyph, others: bool) -> Glyph {
    let pairs: Vec<(String, String)> = pairs(g).map(|(master, blank)| (master.id.clone(), blank.id.clone())).collect();
    let mut out = g.clone();
    let paired = |l: &Layer| pairs.iter().any(|(master, blank)| *blank == l.id && *master == l.master);
    for layer in out.layers.iter_mut().filter(|l| is_blank_alternate(l) && (others || paired(l))) {
        layer.info.attrs.axis_rules.clear();
    }
    for (master, blank) in pairs {
        let place = |id: &str| out.layers.iter().position(|l| l.id == id && l.master == master);
        let (Some(ranged), Some(normal)) = (place(&master), place(&blank)) else { continue };
        if let Some(l) = out.layers.get_mut(ranged) {
            l.id = blank;
        }
        if let Some(l) = out.layers.get_mut(normal) {
            l.id = master;
        }
        out.layers.swap(ranged, normal);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PerAxis;

    /// (layer id, master, bounds of each axis); the width tells the drawings apart.
    type Row<'a> = (&'a str, &'a str, &'a [(Option<f64>, Option<f64>)]);

    fn glyph(rows: &[Row<'_>]) -> Glyph {
        let mut g = Glyph::new("A");
        g.layers = rows
            .iter()
            .zip([100.0, 200.0, 300.0, 400.0, 500.0])
            .map(|((id, master, rules), width)| {
                let mut l = Layer::new(*master, width);
                l.id = (*id).into();
                l.info.attrs.axis_rules = PerAxis::as_read(rules.iter().map(|&(min, max)| AxisRule { min, max }).collect());
                l
            })
            .collect();
        g
    }

    /// A range counts at its bounds and between them, on every axis, in the glyph and in its parts; a pair counts anywhere.
    #[test]
    fn a_glyph_switches_where_a_range_of_it_or_of_a_part_holds() {
        let both: &[(Option<f64>, Option<f64>)] = &[(Some(600.0), Some(800.0)), (None, Some(50.0))];
        let mut font = Font::new("Alternates");
        let mut around = Glyph::new("B");
        let mut layer = Layer::new("M1", 600.0);
        layer.shapes.push(Shape::Component(crate::Component::new("A", 0.0, 0.0)));
        around.layers.push(layer);
        let mut alone = glyph(&[("M1", "M1", &[])]);
        alone.name = "C".into();
        let rows = [("M1", "M1", &[][..]), ("R1", "M1", both)];
        font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph(&rows)), Arc::new(around), Arc::new(alone)]);
        let at = |name: &str, location: &[f64]| switches_at(&font, font.glyph(name).unwrap(), location);
        for name in ["A", "B"] {
            for (location, holds) in
                [([600.0, 0.0], true), ([800.0, 50.0], true), ([599.0, 0.0], false), ([801.0, 0.0], false), ([700.0, 51.0], false)]
            {
                assert_eq!(at(name, &location), holds, "{name} at {location:?}");
            }
        }
        assert!(!at("C", &[700.0, 0.0]), "no range");
        let min: &[(Option<f64>, Option<f64>)] = &[(Some(600.0), None)];
        let pair = glyph(&[("M1", "M1", min), ("B1", "M1", &[(None, None)])]);
        assert!(switches_at(&font, &pair, &[100.0]) && switches_at(&font, &pair, &[700.0]), "a pair");
    }

    /// Of the `[]` layers, the pairs' alone are touched when only the pairs are turned.
    #[test]
    fn a_blank_layer_without_a_pair_stays_when_the_pairs_are_turned() {
        let min: &[(Option<f64>, Option<f64>)] = &[(Some(100.0), None)];
        let blank: &[(Option<f64>, Option<f64>)] = &[(None, None)];
        let mut font = Font::new("Alternates");
        let turned = |font: &Font| -> Option<Vec<(String, f64, bool, bool)>> {
            let out = with_pairs_turned(font)?;
            let row = |l: &Layer| (l.id.clone(), l.width, l.info.attrs.axis_rules.is_empty(), has_range(l));
            Some(out.glyph("A").unwrap().layers.iter().map(row).collect())
        };
        let rows = [("M1", "M1", min), ("B1", "M1", blank), ("M2", "M2", &[][..]), ("B2", "M2", blank)];
        font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph(&rows))]);
        let want = [("M1", 200.0, true, false), ("B1", 100.0, false, true), ("M2", 300.0, true, false), ("B2", 400.0, false, false)];
        assert_eq!(turned(&font).unwrap(), want.map(|(id, width, plain, range)| (id.to_string(), width, plain, range)));
        font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph(&rows[2..]))]);
        assert_eq!(turned(&font), None);
    }

    fn plain(g: Glyph) -> Vec<(String, String, f64, usize)> {
        let mut font = Font::new("Alternates");
        font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(g)]);
        let out = in_plain_form(&font).unwrap_or(font);
        out.glyph("A").unwrap().layers.iter().map(|l| (l.id.clone(), l.master.clone(), l.width, l.info.attrs.axis_rules.len())).collect()
    }

    /// The cases of fontc's `resolve_reverse_bracket_layers_*` tests (`glyphs-reader/src/font.rs`
    /// at 4504578, Apache-2.0).
    #[test]
    fn pairs_are_turned_round_as_fontc_turns_them() {
        const MIN: &[(Option<f64>, Option<f64>)] = &[(Some(100.0), None)];
        const MAX: &[(Option<f64>, Option<f64>)] = &[(None, Some(50.0))];
        const BLANK: &[(Option<f64>, Option<f64>)] = &[(None, None)];
        // The rows, then each layer after: id, master, the drawing's width, rules.
        type Case<'a> = (&'a str, &'a [Row<'a>], &'a [(&'a str, &'a str, f64, usize)]);
        let cases: &[Case<'_>] = &[
            (
                "a pair under every master",
                &[("M1", "M1", MIN), ("B1", "M1", BLANK), ("X1", "M1", MAX), ("M2", "M2", MIN), ("B2", "M2", BLANK)],
                &[("M1", "M1", 200.0, 0), ("B1", "M1", 100.0, 1), ("X1", "M1", 300.0, 1), ("M2", "M2", 500.0, 0), ("B2", "M2", 400.0, 1)],
            ),
            (
                "two axes",
                &[("M1", "M1", &[(Some(100.0), None), (None, None)]), ("B1", "M1", &[(None, None), (None, None)])],
                &[("M1", "M1", 200.0, 0), ("B1", "M1", 100.0, 2)],
            ),
            ("a master without a range", &[("M1", "M1", &[]), ("B1", "M1", BLANK)], &[("M1", "M1", 100.0, 0), ("B1", "M1", 200.0, 0)]),
            (
                "a master with empty bounds, the other layer first",
                &[("B1", "M1", BLANK), ("M1", "M1", BLANK)],
                &[("B1", "M1", 100.0, 0), ("M1", "M1", 200.0, 1)],
            ),
            (
                "two layers with empty bounds",
                &[("M1", "M1", MIN), ("B1", "M1", BLANK), ("B2", "M1", BLANK), ("X1", "M1", MAX)],
                &[("M1", "M1", 100.0, 1), ("B1", "M1", 200.0, 0), ("B2", "M1", 300.0, 0), ("X1", "M1", 400.0, 1)],
            ),
            ("no layer with empty bounds", &[("M1", "M1", MIN), ("X1", "M1", MAX)], &[("M1", "M1", 100.0, 1), ("X1", "M1", 200.0, 1)]),
            ("a backup layer", &[("M1", "M1", MIN), ("X1", "M1", &[])], &[("M1", "M1", 100.0, 1), ("X1", "M1", 200.0, 0)]),
        ];
        let mut wrong = Vec::new();
        for (name, rows, want) in cases {
            let got = plain(glyph(rows));
            let want: Vec<_> = want.iter().map(|(id, m, w, n)| ((*id).to_string(), (*m).to_string(), *w, *n)).collect();
            if got != want {
                wrong.push(format!("{name}: {got:?} against {want:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn coverage_orders_ranges_by_the_part_of_the_axes_they_take() {
        let spans = [(0.0, 1000.0), (50.0, 100.0), (7.0, 7.0)];
        let rule = |min, max| AxisRule { min, max };
        let open = AxisRule::default();
        // From wide to narrow, each strictly narrower than the one before.
        let narrowing: Vec<Vec<AxisRule>> = vec![
            vec![],
            vec![rule(Some(100.0), None)],
            vec![rule(Some(600.0), None)],
            vec![rule(Some(600.0), Some(900.0))],
            vec![open, rule(Some(90.0), None)],
            // One bound, but less of the axis than the range with two.
            vec![rule(Some(850.0), None)],
            vec![rule(Some(850.0), None), rule(None, Some(75.0))],
            vec![rule(Some(700.0), Some(700.0))],
        ];
        let parts: Vec<f64> = narrowing.iter().map(|r| coverage(r, &spans)).collect();
        assert_eq!(parts[0], 0.0);
        assert!(parts.windows(2).all(|w| w[1] < w[0]), "{parts:?}");
        let same = |a: &[AxisRule], b: &[AxisRule]| assert_eq!(coverage(a, &spans), coverage(b, &spans));
        same(&[rule(Some(600.0), None)], &[rule(Some(600.0), Some(2000.0))]);
        same(&[], &[open, open, rule(Some(7.0), Some(7.0))]);
        assert!(coverage(&[rule(Some(f64::NAN), Some(5000.0))], &spans).is_finite());
        assert!(coverage(&[rule(Some(2000.0), None)], &spans).is_finite(), "beyond the axis");
    }

    #[test]
    fn a_layer_with_another_role_is_no_partner() {
        let pair = || glyph(&[("M1", "M1", &[(Some(100.0), None)]), ("B1", "M1", &[(None, None)])]);
        assert_eq!(normal_layer(&pair(), "M1").map(|l| l.width), Some(200.0));
        let mut brace = pair();
        brace.layers[1].info.attrs.coordinates = PerAxis::as_read(vec![Some(75.0)]);
        let mut color = pair();
        color.layers[1].info.attrs.full_color = true;
        let mut second_axis = pair();
        second_axis.layers[1].info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule::default(), AxisRule { min: Some(1.0), max: None }]);
        for (name, g) in [("intermediate", brace), ("colour", color), ("bounded second axis", second_axis)] {
            assert!(partner(&g, "M1").is_none(), "{name}");
            assert_eq!(normal_layer(&g, "M1").map(|l| l.width), Some(100.0), "{name}");
        }
    }
}
