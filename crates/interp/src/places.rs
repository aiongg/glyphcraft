//! Where the sources of a glyph stand, for what copies a master or its layers: two sources of one glyph at one place
//! would leave it without interpolation ([`crate::sources`] refuses them).
//!
//! Places are read as [`crate::sources`] reads them: a coordinate an intermediate layer does not state is its master's,
//! and one a master does not state is the axis's default. The layers of an alternate set count among themselves, told
//! apart by the box their ranges cover. Color, SVG, bitmap, smart-glyph and backup layers stand nowhere. A layer left out
//! of interpolation is in the way only of another such; a master layer is in the way in any case.

use std::collections::HashMap;

use glyphcraft_model::alternates::has_range;
use glyphcraft_model::axes::{design_spans, design_value};
use glyphcraft_model::{Axes, Font, Layer};

use crate::designspace::{AxisInfo, Designspace, same};
use crate::sources::{is_inactive, is_outline_layer};

/// The places of a font's masters, and the ends of its axes.
pub struct Places {
    axes: Axes,
    masters: HashMap<String, Vec<f64>>,
    spans: Vec<(f64, f64)>,
}

/// One source: the box of its alternate set, `None` for the main design, and its place.
struct Stand {
    set: Option<Vec<(f64, f64)>>,
    at: Vec<f64>,
    inactive: bool,
}

impl Stand {
    fn in_the_way_of(&self, other: &Stand) -> bool {
        self.set == other.set && (!self.inactive || other.inactive) && same_place(&self.at, &other.at)
    }
}

fn same_place(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(*a, *b))
}

/// Whether `layer` states a place of its own: an intermediate layer, alternate or not.
fn states_its_place(layer: &Layer) -> bool {
    !layer.is_master_layer() && !layer.info.attrs.coordinates.is_empty()
}

impl Places {
    pub fn of(font: &Font) -> Places {
        let count = font.axes.len();
        let place = |location: &[f64]| (0..count).map(|i| design_value(location, i)).collect::<Vec<f64>>();
        let spans = match Designspace::new(font) {
            Ok(ds) => ds.axes().iter().map(AxisInfo::internal_span).collect(),
            Err(_) => design_spans(font),
        };
        Places {
            axes: font.axes.clone(),
            masters: font.masters.iter().map(|m| (m.id.clone(), place(&m.location.in_order(&font.axes)))).collect(),
            spans,
        }
    }

    /// The indices in `layers`, all of one glyph, of the intermediate layers among the `copied` ones that stand where
    /// another source of the glyph does. Of two copied ones at one place the first keeps it.
    pub fn crowded(&self, layers: &[Layer], copied: impl Fn(&Layer) -> bool) -> Vec<usize> {
        let goes = |l: &Layer| states_its_place(l) && copied(l);
        let mut out = Vec::new();
        if !layers.iter().any(goes) {
            return out;
        }
        let mut taken: Vec<Stand> = layers.iter().filter(|l| !goes(l)).flat_map(|l| self.stands(l)).collect();
        for (i, layer) in layers.iter().enumerate().filter(|(_, l)| goes(l)) {
            let own = self.stands(layer);
            if own.iter().any(|o| taken.iter().any(|t| t.in_the_way_of(o))) {
                out.push(i);
            } else {
                taken.extend(own);
            }
        }
        out
    }

    /// Whether the masters `a` and `b` stand at one place.
    pub fn together(&self, a: &str, b: &str) -> bool {
        self.masters.get(a).zip(self.masters.get(b)).is_some_and(|(a, b)| same_place(a, b))
    }

    /// The indices in `layers`, all of one glyph, of the intermediate layers of other masters that stand where the layers
    /// of `master` do. None while another master is at the place of `master`: such a font has to be put in order first.
    pub fn under_master(&self, layers: &[Layer], master: &str) -> Vec<usize> {
        if !layers.iter().any(states_its_place) {
            return Vec::new();
        }
        let Some(place) = self.masters.get(master) else { return Vec::new() };
        if self.masters.iter().any(|(id, at)| id != master && same_place(at, place)) {
            return Vec::new();
        }
        let own: Vec<Stand> = layers.iter().filter(|l| l.master == master && !states_its_place(l)).flat_map(|l| self.stands(l)).collect();
        let there = |l: &Layer| {
            l.master != master && states_its_place(l) && !is_inactive(l) && self.stands(l).iter().any(|s| own.iter().any(|o| o.in_the_way_of(s)))
        };
        layers.iter().enumerate().filter(|(_, l)| there(l)).map(|(i, _)| i).collect()
    }

    /// The sources `layer` is: none, one, or two for a master layer that has ranges too.
    fn stands(&self, layer: &Layer) -> Vec<Stand> {
        let attrs = &layer.info.attrs;
        let main = layer.is_master_layer();
        let Some(master) = self.masters.get(&layer.master).filter(|_| main || is_outline_layer(layer)) else { return Vec::new() };
        let stated = |i: usize| attrs.coordinates.at_place(&self.axes, i).filter(|v| v.is_finite());
        let at = || master.iter().enumerate().map(|(i, own)| if main { *own } else { stated(i).unwrap_or(*own) }).collect::<Vec<f64>>();
        let inactive = !main && is_inactive(layer);
        let mut out = Vec::new();
        if main || (attrs.axis_rules.is_empty() && !attrs.coordinates.is_empty()) {
            out.push(Stand { set: None, at: at(), inactive });
        }
        if has_range(layer) {
            let ends = |(i, (low, high)): (usize, &(f64, f64))| {
                let rule = attrs.axis_rules.at_place(&self.axes, i);
                (rule.min.unwrap_or(*low), rule.max.unwrap_or(*high))
            };
            out.push(Stand { set: Some(self.spans.iter().enumerate().map(ends).collect()), at: at(), inactive });
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{AxisRule, Glyph, GlyphTable, PaletteEntry, PerAxis};

    use super::*;
    use crate::sources::GlyphSources;
    use crate::sources::tests::{font_with, master};

    fn layer(master: &str, id: &str, at: &[Option<f64>], from: Option<f64>) -> Layer {
        let mut l = Layer::new(master, 500.0);
        l.id = id.into();
        l.info.attrs.coordinates = PerAxis::as_read(at.to_vec());
        l.info.attrs.axis_rules = PerAxis::as_read(from.map(|min| AxisRule { min: Some(min), max: None }).into_iter().collect());
        l
    }

    /// Without the layers named, and only without them, the glyph has its sources; what a layer does not state is its
    /// master's. The wide master is at 400, 125 and the thin one states no width, so it is at 100, 100.
    #[test]
    fn a_copied_layer_is_named_where_the_glyph_has_a_source_already() {
        let brace = |id: &str, at: &[Option<f64>]| layer("wide", id, at, None);
        let mut color = brace("copy", &[Some(700.0)]);
        color.info.attrs.color_palette = Some(PaletteEntry::Index(0));
        let mut out_of_use = layer("thin", "own", &[Some(700.0)], None);
        crate::sources::set_inactive(&mut out_of_use, true);
        let mut both_out = brace("copy", &[Some(700.0), Some(100.0)]);
        crate::sources::set_inactive(&mut both_out, true);
        let own = || layer("thin", "own", &[Some(700.0)], None);
        let cases: Vec<(&str, Vec<Layer>, bool)> = vec![
            ("the width of its own master", vec![own(), brace("copy", &[Some(700.0)])], false),
            ("the place of the other, spelled out", vec![own(), brace("copy", &[Some(700.0), Some(100.0)])], true),
            ("no weight stated", vec![own(), brace("copy", &[None, Some(125.0)])], true),
            ("the place of another master", vec![own(), brace("copy", &[Some(100.0), Some(100.0)])], true),
            ("a color layer", vec![layer("wide", "own", &[Some(700.0)], None), color], false),
            ("beside one out of use", vec![out_of_use.clone(), brace("copy", &[Some(700.0), Some(100.0)])], false),
            ("both out of use", vec![out_of_use, both_out], true),
            ("an alternate layer beside a normal one", vec![own(), layer("wide", "copy", &[Some(700.0), Some(100.0)], Some(600.0))], false),
            (
                "two alternate layers of one set",
                vec![layer("thin", "own", &[Some(700.0)], Some(600.0)), layer("wide", "copy", &[Some(700.0), Some(100.0)], Some(600.0))],
                true,
            ),
            (
                "two alternate layers of two sets",
                vec![layer("thin", "own", &[Some(700.0)], Some(600.0)), layer("wide", "copy", &[Some(700.0), Some(100.0)], Some(650.0))],
                false,
            ),
            ("an alternate layer at its master", vec![layer("wide", "copy", &[], Some(600.0))], false),
            ("a backup layer", vec![layer("wide", "copy", &[], None)], false),
        ];
        for (what, others, named) in cases {
            let mut layers: Vec<Layer> = ["thin", "wide", "black"].into_iter().map(|m| layer(m, m, &[], None)).collect();
            layers.extend(others);
            let mut g = Glyph::new("n");
            g.layers = layers.clone();
            let masters = vec![master("thin", "Thin", &[100.0]), master("wide", "Wide", &[400.0, 125.0]), master("black", "Black", &[900.0, 100.0])];
            let mut font = font_with(&[("Weight", "wght"), ("Width", "wdth")], masters, Vec::new(), vec![g.clone()]);
            let found = Places::of(&font).crowded(&layers, |l| l.id == "copy");
            assert_eq!(found, if named { vec![layers.len() - 1] } else { Vec::new() }, "{what}");
            g.layers = layers.iter().enumerate().filter(|(i, _)| !found.contains(i)).map(|(_, l)| l.clone()).collect();
            font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(g)]);
            let sources = GlyphSources::of(&font, &Designspace::new(&font).unwrap(), "n");
            assert!(sources.is_ok(), "{what}: {sources:?}");
        }
    }

    #[test]
    fn a_master_put_on_an_intermediate_layer_is_told_which_one() {
        let layers = vec![
            layer("thin", "thin", &[], None),
            layer("black", "black", &[], None),
            layer("new", "new", &[], None),
            layer("thin", "there", &[Some(500.0)], None),
            layer("thin", "elsewhere", &[Some(600.0)], None),
        ];
        let at = |v: f64| {
            let masters = vec![master("thin", "Thin", &[100.0]), master("black", "Black", &[900.0]), master("new", "New", &[v])];
            Places::of(&font_with(&[("Weight", "wght")], masters, Vec::new(), Vec::new())).under_master(&layers, "new")
        };
        assert_eq!((at(500.0), at(550.0), at(900.0)), (vec![3], vec![], vec![]));
    }
}
