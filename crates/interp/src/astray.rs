//! Glyphs whose drawings join, shape by shape and node by node, and are ruined in between all the
//! same (`glyphcraft_geom::astray`): a path that runs the other way round than its counterpart, or
//! begins elsewhere and folds. [`crate::compat`] calls such drawings compatible, and an
//! interpolated layer shows the damage. An export refuses the first kind and warns of the second,
//! which fonts that are in use have too, and of a thin path that is turned over, which can be a
//! counter that closes past itself.
//!
//! Paths are compared as they are stored. A glyph with higher-order interpolation curves is not
//! looked at: its nodes do not go straight from one drawing to the next.

use std::fmt;

pub use glyphcraft_geom::astray::Astray;
use glyphcraft_geom::astray::{astray, judged};
use glyphcraft_geom::segment::NodePoint;
use glyphcraft_model::{Font, Layer, Shape};

use crate::compat::{MasterPairs, Mismatch, MismatchKind, layer_groups, outline_shapes};
use crate::hoi;
use crate::labels::layer_title;
use crate::sources::GlyphSources;

/// A path that goes astray between two drawings of a glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct AstrayPath {
    pub glyph: String,
    /// The glyph that has the drawing in the instance font: another one where a rule of the
    /// designspace swaps the two.
    pub drawn_as: String,
    /// The layer it is compared with, and the one it is in: layer ids.
    pub layer_a: String,
    pub layer_b: String,
    /// What a message calls the two ([`layer_title`]).
    pub names: [String; 2],
    /// Its place among the paths and components of `layer_b`, counted from 0.
    pub shape: usize,
    pub how: Astray,
}

impl AstrayPath {
    /// The path as a difference between the two layers; `None` unless it runs the
    /// other way round.
    pub fn mismatch(&self) -> Option<Mismatch> {
        (self.how == Astray::Opposite).then(|| Mismatch {
            glyph: self.glyph.clone(),
            layer_a: self.layer_a.clone(),
            layer_b: self.layer_b.clone(),
            names: self.names.clone(),
            kind: MismatchKind::Direction { shape: self.shape },
        })
    }
}

/// As a person reads it: `shape 2 begins at another point in Light than in Bold`.
impl fmt::Display for AstrayPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b] = &self.names;
        let how = match self.how {
            Astray::Flipped => return write!(f, "shape {} is turned over in {b} against {a}", self.shape + 1),
            Astray::Opposite => "runs the other way round",
            Astray::Elsewhere => "begins at another point",
        };
        write!(f, "shape {} {how} in {b} than in {a}", self.shape + 1)
    }
}

/// A path of a layer that can be compared.
struct Judged<'f> {
    layer: &'f Layer,
    nodes: Vec<NodePoint>,
}

/// `shape` of `layer` if it is a path that can be compared.
fn path_of<'f>(font: &Font, layer: &'f Layer, shape: &Shape) -> Option<Judged<'f>> {
    let Shape::Path(path) = shape else { return None };
    let nodes = path.node_points();
    (path.closed && judged(&nodes, f64::from(font.units_per_em))).then_some(Judged { layer, nodes })
}

/// `b` if it goes astray against `a`, the paths at `shape` of two layers of `glyph`.
fn compared(font: &Font, glyph: &str, shape: usize, a: &Judged<'_>, b: &Judged<'_>) -> Option<AstrayPath> {
    let how = astray(&a.nodes, &b.nodes, f64::from(font.units_per_em))?;
    let names = [layer_title(font, a.layer), layer_title(font, b.layer)];
    let (layer_a, layer_b) = (a.layer.id.clone(), b.layer.id.clone());
    Some(AstrayPath { glyph: glyph.to_string(), drawn_as: glyph.to_string(), layer_a, layer_b, names, shape, how })
}

/// The paths of `b` that go astray against `a`, two layers of `glyph`.
pub fn between(font: &Font, glyph: &str, a: &Layer, b: &Layer) -> Vec<AstrayPath> {
    among(font, glyph, &[a, b])
}

/// The paths of `layers` that go astray against one of them: for each shape the first layer that
/// has a path to compare there, unless most of the others differ from it, which makes it the one
/// that is wrong. Layers with another number of shapes than the first that has any do not blend
/// with it and are left out.
fn among(font: &Font, glyph: &str, layers: &[&Layer]) -> Vec<AstrayPath> {
    let mut drawn: Vec<(&Layer, Vec<&Shape>)> = layers.iter().filter(|l| !hoi::has_curves(l)).map(|l| (*l, outline_shapes(l))).collect();
    let shapes = drawn.iter().map(|(_, shapes)| shapes.len()).find(|n| *n > 0).unwrap_or(0);
    drawn.retain(|(_, of)| of.len() == shapes);
    let mut out = Vec::new();
    for shape in 0..shapes {
        let paths: Vec<Judged<'_>> = drawn.iter().filter_map(|(layer, of)| path_of(font, layer, of.get(shape)?)).collect();
        let against = |from: usize| -> Vec<(usize, AstrayPath)> {
            let Some(a) = paths.get(from) else { return Vec::new() };
            paths.iter().enumerate().filter(|(i, _)| *i != from).filter_map(|(i, b)| Some((i, compared(font, glyph, shape, a, b)?))).collect()
        };
        let mut found = against(0);
        if found.len().saturating_mul(2) > paths.len()
            && let Some((other, _)) = found.first()
        {
            found = against(*other);
        }
        out.extend(found.into_iter().map(|(_, path)| path));
    }
    out
}

/// The paths of `sources`' glyph that go astray between the drawings within `scope`.
pub fn of_glyph(font: &Font, sources: &GlyphSources, scope: &MasterPairs) -> Vec<AstrayPath> {
    let Some(glyph) = font.glyph(&sources.glyph) else { return Vec::new() };
    let mut out: Vec<AstrayPath> = Vec::new();
    for (layers, _) in layer_groups(font, glyph, sources, scope) {
        for found in among(font, &glyph.name, &layers) {
            if !out.contains(&found) {
                out.push(found);
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{Axis, Component, Glyph, GlyphTable, Instance, Master, Path};

    use super::*;
    use crate::instance::{InterpOptions, astray_paths};

    /// How the drawing of a master is stored.
    #[derive(Clone, Copy, PartialEq)]
    enum Stored {
        Same,
        Back,
        Elsewhere,
        Undrawn,
        /// Too small to be compared.
        Tiny,
    }
    use Stored::{Back, Elsewhere, Same, Tiny, Undrawn};

    /// Light 100, Regular 400 and Bold 700 with an instance at each hundred, an `E` stored as said,
    /// and a `u` made of it.
    fn font(stored: [Stored; 3]) -> Font {
        let mut f = Font::new("Astray");
        f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
        let masters = [("light", 100.0), ("regular", 400.0), ("bold", 700.0)];
        let master = |(id, at): (&str, f64)| Master { id: id.into(), name: id.into(), location: vec![at], ..Master::default() };
        f.masters = Arc::new(masters.into_iter().map(master).collect());
        f.instances =
            Arc::new((1..=7).map(|i| Instance { name: format!("{i}00"), location: vec![f64::from(i) * 100.0], ..Instance::default() }).collect());
        let mut e = Glyph::new("E");
        let mut u = Glyph::new("u");
        for ((id, at), stored) in masters.into_iter().zip(stored) {
            let mut path = Path::rect(0.0, 0.0, at, 700.0);
            match stored {
                Back => path.reverse(),
                Elsewhere => path.nodes.rotate_left(2),
                Tiny => path = Path::rect(0.0, 0.0, 1.0, 5.0),
                Same | Undrawn => {}
            }
            let mut layer = Layer::new(id, 600.0);
            if stored != Undrawn {
                layer.shapes = vec![Shape::Path(Path::rect(700.0, 0.0, 90.0, 700.0)), Shape::Path(path)];
            }
            e.layers.push(layer);
            let mut layer = Layer::new(id, 600.0);
            layer.shapes = vec![Shape::Component(Component::new("E", 0.0, 0.0))];
            u.layers.push(layer);
        }
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e), Arc::new(u)]);
        f
    }

    /// The layers named as astray in the whole glyph, and the instances that blend one.
    fn found(font: &Font) -> (Vec<(String, usize, Astray)>, Vec<usize>) {
        let designspace = crate::Designspace::for_discrete(font, &[]).unwrap();
        let sources = GlyphSources::of(font, &designspace, "E").unwrap();
        let scope = MasterPairs { masters: font.masters.iter().map(|m| m.id.clone()).collect(), indicators: true };
        let whole = of_glyph(font, &sources, &scope).into_iter().map(|x| (x.layer_b, x.shape, x.how)).collect();
        let at = |i: &usize| !astray_paths(font, *i, &InterpOptions::default()).unwrap().is_empty();
        (whole, (0..font.instances.len()).filter(at).map(|i| i + 1).collect())
    }

    /// The drawing that differs from the others is named, whichever it is, and an instance only
    /// counts where it blends that drawing with another.
    #[test]
    fn the_drawing_that_differs_is_named_and_the_styles_that_blend_it() {
        let (back, elsewhere) = (|id: &str| (id.to_string(), 1, Astray::Opposite), |id: &str| (id.to_string(), 1, Astray::Elsewhere));
        let cases = [
            ([Same, Same, Same], vec![], vec![]),
            ([Back, Back, Back], vec![], vec![]),
            ([Same, Back, Same], vec![back("regular")], vec![2, 3, 5, 6]),
            ([Back, Same, Same], vec![back("light")], vec![2, 3]),
            ([Same, Same, Back], vec![back("bold")], vec![5, 6]),
            ([Same, Elsewhere, Same], vec![elsewhere("regular")], vec![2, 3, 5, 6]),
            ([Same, Same, Elsewhere], vec![elsewhere("bold")], vec![5, 6]),
            // A first drawing with nothing to compare hides no other.
            ([Tiny, Back, Same], vec![back("bold")], vec![5, 6]),
            // Without the middle drawing the two others blend all the way.
            ([Same, Undrawn, Same], vec![], vec![]),
        ];
        for (i, (stored, whole, styles)) in cases.into_iter().enumerate() {
            assert_eq!(found(&font(stored)), (whole, styles), "case {i}");
        }
    }

    #[test]
    fn a_path_says_what_is_wrong_with_it() {
        let told = |stored| {
            let paths = astray_paths(&font(stored), 1, &InterpOptions::default()).unwrap();
            (paths[0].to_string(), paths[0].mismatch().map(|m| m.to_string()))
        };
        let differ = "light and regular differ: shape 2 runs the other way round".to_string();
        assert_eq!(told([Same, Back, Same]), ("shape 2 runs the other way round in regular than in light".into(), Some(differ)));
        assert_eq!(told([Same, Elsewhere, Same]), ("shape 2 begins at another point in regular than in light".into(), None));
    }
}
