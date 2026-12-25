//! The styles a glyph has no picture for, since its masters don't match or one of them is empty, and the master that
//! stands nearest to a place on the axes.
//!
//! Row: `compatibility.missingStyles`.
//!
//! Contract:
//! - A style is a static instance of the font. It is missing when the glyph can't be interpolated there
//!   ([`interpolate_layer`]), and where a master stands when that master has no drawing of the glyph while another
//!   source has one.
//! - A glyph shows with its components, so a style is missing too when it is for a component's base glyph. The answer
//!   names the glyph it is missing because of: the glyph itself before the ones it is made of. A base glyph the font
//!   doesn't have is no reason.
//! - A glyph nobody has drawn anywhere, such as a space, misses nothing.
//! - The nearest master is one that has a drawing of the glyph, at the same values of the discrete axes where there is
//!   one. Every axis counts by its own length; of two as near the earlier in the font is taken.
//! - The work is limited to [`MAX_STYLES`] styles and [`MAX_PARTS`] glyphs. It is meant for one glyph, when it changed.

use glyphcraft_model::{Font, Glyph, Shape};

use crate::designspace::{Designspace, Location};
use crate::instance::{InterpOptions, interpolate_layer, is_drawn, source_weights};
use crate::regions::same_sub_space;
use crate::sources::GlyphSources;

/// Most styles looked at, and most glyphs one glyph is followed through.
pub const MAX_STYLES: usize = 400;
pub const MAX_PARTS: usize = 64;

/// How far two places on an axis lie apart at least, in internal units.
const APART: f64 = 1e-6;

/// A style without a picture of the glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingStyle {
    /// Its index in `Font::instances`.
    pub instance: usize,
    /// The glyph it is missing because of: the one asked about, or one it is made of.
    pub because: String,
    /// The id of the nearest master with a drawing of the glyph asked about.
    pub nearest: Option<String>,
}

/// The styles of `font` that `glyph` has no picture for, in the order of the font. `designspace` is that of the whole
/// font.
pub fn styles(font: &Font, designspace: &Designspace, glyph: &str) -> Vec<MissingStyle> {
    let parts = Parts::of(font, designspace, glyph);
    let statics = font.instances.iter().enumerate().filter(|(_, style)| style.kind.as_deref() != Some("variable"));
    let mut out = Vec::new();
    for (instance, _) in statics.take(MAX_STYLES) {
        let Ok(at) = designspace.instance_location(font, instance) else { continue };
        if let Some(because) = parts.lacks(font, designspace, &at) {
            out.push(MissingStyle { instance, because, nearest: nearest_master(font, designspace, glyph, &at) });
        }
    }
    out
}

/// The styles of `font`, by their index, in which `glyph` is calculated from a drawing of `faulty` (layer ids) together with
/// one that is not: there is a picture, but the nodes of the two don't correspond.
pub fn distorted(font: &Font, designspace: &Designspace, glyph: &str, faulty: &[&str]) -> Vec<usize> {
    let Ok(sources) = GlyphSources::of(font, designspace, glyph) else { return Vec::new() };
    let statics = font.instances.iter().enumerate().filter(|(_, style)| style.kind.as_deref() != Some("variable"));
    let mixed = |instance: usize| {
        let Ok(at) = designspace.instance_location(font, instance) else { return false };
        let weights = source_weights(font, &sources, &at, &InterpOptions::default()).unwrap_or_default();
        let has = |of_faulty: bool| weights.iter().any(|(layer, weight)| weight.abs() > APART && faulty.contains(&layer.as_str()) == of_faulty);
        has(true) && has(false)
    };
    statics.take(MAX_STYLES).map(|(instance, _)| instance).filter(|instance| mixed(*instance)).collect()
}

/// The glyph because of which `glyph` has no picture at `at`, a place in internal coordinates: itself or one it is made
/// of; `None` where it has one.
pub fn because_of(font: &Font, designspace: &Designspace, glyph: &str, at: &Location) -> Option<String> {
    Parts::of(font, designspace, glyph).lacks(font, designspace, at)
}

/// The id of the master nearest to `at`, a place in internal coordinates, that has a drawing of `glyph`.
pub fn nearest_master(font: &Font, designspace: &Designspace, glyph: &str, at: &Location) -> Option<String> {
    let glyph = font.glyph(glyph)?;
    let design = |place: &Location| {
        let mut out = vec![0.0; font.axes.len()];
        for (axis, v) in designspace.axes().iter().zip(&place.0) {
            if let Some(slot) = out.get_mut(axis.font_axis) {
                *slot = *v;
            }
        }
        out
    };
    let here = design(at);
    let far = |place: &Location| -> f64 {
        let along = designspace.axes().iter().zip(place.0.iter().zip(&at.0)).map(|(axis, (a, b))| {
            let (low, high) = axis.internal_span();
            let long = high - low;
            if long > APART { (a - b) / long } else { 0.0 }
        });
        along.map(|d| d * d).sum()
    };
    let drawn = designspace.masters().iter().filter(|m| glyph.layer(&m.id).is_some_and(is_drawn));
    let ranked = drawn.map(|m| (!same_sub_space(font, &design(&m.location), &here), far(&m.location), &m.id));
    ranked.min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))).map(|(_, _, id)| id.clone())
}

/// A glyph and the ones it is made of, each with its sources; `None` for sources that can't be read.
struct Parts<'f>(Vec<(&'f Glyph, Option<GlyphSources>)>);

impl<'f> Parts<'f> {
    /// Those that are drawn somewhere, the glyph itself first.
    fn of(font: &'f Font, designspace: &Designspace, glyph: &str) -> Parts<'f> {
        let mut all: Vec<&'f Glyph> = Vec::new();
        if let Some(glyph) = font.glyph(glyph) {
            all.push(glyph);
        }
        let mut next = 0;
        while let Some(glyph) = all.get(next).copied() {
            next += 1;
            for shape in glyph.layers.iter().filter(|l| l.is_source_layer()).flat_map(|l| &l.shapes) {
                if let Shape::Component(c) = shape
                    && all.len() < MAX_PARTS
                    && !all.iter().any(|g| g.name == c.glyph)
                    && let Some(part) = font.glyph(&c.glyph)
                {
                    all.push(part);
                }
            }
        }
        let drawn = all.into_iter().filter(|g| g.layers.iter().any(|l| l.is_source_layer() && is_drawn(l)));
        Parts(drawn.map(|g| (g, GlyphSources::of(font, designspace, &g.name).ok())).collect())
    }

    /// The first of them that has no picture at `at`.
    fn lacks(&self, font: &Font, designspace: &Designspace, at: &Location) -> Option<String> {
        let shown =
            |glyph: &Glyph, sources: &Option<GlyphSources>| sources.as_ref().is_some_and(|sources| shows(font, designspace, glyph, sources, at));
        self.0.iter().find(|(glyph, sources)| !shown(glyph, sources)).map(|(glyph, _)| glyph.name.clone())
    }
}

/// Whether `glyph` has a picture at `at`, from its drawing there or from its `sources`.
fn shows(font: &Font, designspace: &Designspace, glyph: &Glyph, sources: &GlyphSources, at: &Location) -> bool {
    let same = |place: &Location| place.0.len() == at.0.len() && place.0.iter().zip(&at.0).all(|(a, b)| (a - b).abs() < APART);
    // A master that is left out of the interpolation has its picture from the others.
    let left_out = |id: &str| sources.inactive.iter().any(|s| s.is_master && s.master == id);
    match designspace.masters().iter().find(|m| same(&m.location) && !left_out(&m.id)) {
        Some(master) => glyph.layer(&master.id).is_some_and(is_drawn),
        None => interpolate_layer(font, sources, at, &InterpOptions::default()).is_ok(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_model::{Component, Instance, Layer};

    use super::*;
    use crate::sources::tests::{font_with, glyph, layer, master, rect};

    fn style(name: &str, at: f64) -> Instance {
        Instance { name: name.into(), location: vec![at], ..Instance::default() }
    }

    /// Light (100), Regular (400) and Bold (900) with a style at each and one between each two.
    fn font(glyphs: Vec<Glyph>) -> Font {
        let masters = vec![master("light", "Light", &[100.0]), master("regular", "Regular", &[400.0]), master("bold", "Bold", &[900.0])];
        let mut styles: Vec<Instance> =
            [("Light", 100.0), ("Book", 200.0), ("Regular", 400.0), ("Medium", 500.0), ("SemiBold", 700.0), ("Bold", 900.0)]
                .map(|(name, at)| style(name, at))
                .to_vec();
        styles.push(Instance { kind: Some("variable".into()), ..style("VF", 0.0) });
        font_with(&[("Weight", "wght")], masters, styles, glyphs)
    }

    fn drawn(name: &str, shapes: [Vec<Shape>; 3]) -> Glyph {
        let layers = ["light", "regular", "bold"].into_iter().zip(shapes).map(|(id, shapes)| layer(id, id, shapes)).collect();
        glyph(name, layers)
    }

    /// Each missing style with the glyph it is missing because of and its nearest master.
    fn missing(font: &Font, name: &str) -> Vec<(String, String, String)> {
        let found = styles(font, &Designspace::new(font).unwrap(), name);
        let told = |m: MissingStyle| (font.instances.get(m.instance).unwrap().name.clone(), m.because, m.nearest.unwrap_or_default());
        found.into_iter().map(told).collect()
    }

    fn told(rows: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
        rows.iter().map(|(style, because, nearest)| (style.to_string(), because.to_string(), nearest.to_string())).collect()
    }

    #[test]
    fn a_style_is_missing_where_nothing_can_be_shown() {
        let one = || vec![rect(100.0)];
        let part = |name: &str| vec![Shape::Component(Component::new(name, 0.0, 0.0))];
        let font = font(vec![
            drawn("fine", [one(), one(), one()]),
            drawn("space", [vec![], vec![], vec![]]),
            drawn("two", [one(), one(), vec![rect(100.0), rect(20.0)]]),
            drawn("empty", [one(), one(), vec![]]),
            drawn("made", [part("two"), part("two"), part("two")]),
            drawn("lost", [part("nowhere"), part("nowhere"), part("nowhere")]),
        ]);
        for name in ["fine", "space", "lost", "nowhere"] {
            assert!(missing(&font, name).is_empty(), "{name}");
        }
        let past_regular = |because| told(&[("Medium", because, "regular"), ("SemiBold", because, "bold")]);
        assert_eq!(missing(&font, "two"), past_regular("two"), "Light and Regular match, so Book is there");
        assert_eq!(missing(&font, "made"), past_regular("two"), "the base glyph is named");
        assert_eq!(missing(&font, "empty"), told(&[("Bold", "empty", "regular")]), "the master itself; the others blend without it");
    }

    #[test]
    fn a_layer_that_is_not_there_is_as_an_empty_one() {
        let mut g = drawn("g", [vec![rect(100.0)], vec![rect(100.0)], vec![]]);
        g.layers.pop();
        // A kept version is no drawing of the font.
        g.layers.push(Layer { id: "kept".into(), ..layer("bold", "bold", vec![rect(100.0)]) });
        let font = font(vec![g]);
        assert_eq!(missing(&font, "g"), told(&[("Bold", "g", "regular")]));
        let ds = Designspace::new(&font).unwrap();
        assert_eq!(because_of(&font, &ds, "g", &Location(vec![900.0])).as_deref(), Some("g"));
        assert_eq!(because_of(&font, &ds, "g", &Location(vec![500.0])), None);
    }

    #[test]
    fn a_style_is_distorted_where_a_faulty_drawing_is_mixed_with_another() {
        let one = || vec![rect(100.0)];
        let font = font(vec![drawn("o", [one(), one(), one()])]);
        let ds = Designspace::new(&font).unwrap();
        let of = |faulty: &[&str]| -> Vec<String> {
            distorted(&font, &ds, "o", faulty).into_iter().map(|i| font.instances.get(i).unwrap().name.clone()).collect()
        };
        assert_eq!(of(&["bold"]), ["Medium", "SemiBold"], "Bold itself is as it is drawn");
        assert_eq!(of(&["regular"]), ["Book", "Medium", "SemiBold"]);
        assert!(of(&[]).is_empty());
    }

    #[test]
    fn components_in_a_circle_come_to_an_end() {
        let part = |name: &str| vec![Shape::Component(Component::new(name, 0.0, 0.0))];
        let font = font(vec![drawn("a", [part("b"), part("b"), part("b")]), drawn("b", [part("a"), part("a"), part("a")])]);
        assert!(missing(&font, "a").is_empty());
    }
}
