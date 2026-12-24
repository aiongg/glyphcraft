//! Glyphs whose drawings join, shape by shape and node by node, and are ruined in between all the
//! same (`glyphcraft_geom::astray`): a path that runs the other way round than its counterpart, or
//! begins elsewhere and folds. [`crate::compat`] calls such drawings compatible, and an
//! interpolated layer shows the damage. An export refuses the first kind and warns of the second,
//! which fonts that are in use have too.
//!
//! Paths are compared as they are stored. A glyph with higher-order interpolation curves is not
//! looked at: its nodes do not go straight from one drawing to the next.

use std::fmt;

pub use glyphcraft_geom::astray::Astray;
use glyphcraft_geom::astray::{astray, least_area};
use glyphcraft_model::{Font, Glyph, Layer, Shape};

use crate::compat::{MasterPairs, Mismatch, MismatchKind, layer_groups, outline_shapes};
use crate::hoi;
use crate::labels::layer_title;
use crate::sources::GlyphSources;

/// A path that goes astray between two drawings of a glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct AstrayPath {
    pub glyph: String,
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
    /// The path as a difference between the two layers; `None` for one that only begins elsewhere.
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
            Astray::Opposite => "runs the other way round",
            Astray::Elsewhere => "begins at another point",
        };
        write!(f, "shape {} {how} in {b} than in {a}", self.shape + 1)
    }
}

/// The paths of `b` that go astray against `a`, two layers of `glyph`.
pub(crate) fn between(font: &Font, glyph: &str, a: &Layer, b: &Layer) -> Vec<AstrayPath> {
    let (sa, sb) = (outline_shapes(a), outline_shapes(b));
    if sa.len() != sb.len() || hoi::has_curves(a) || hoi::has_curves(b) {
        return Vec::new();
    }
    let least = least_area(f64::from(font.units_per_em));
    let mut out = Vec::new();
    for (shape, pair) in sa.iter().zip(&sb).enumerate() {
        let (Shape::Path(p), Shape::Path(q)) = pair else { continue };
        if !p.closed || !q.closed {
            continue;
        }
        if let Some(how) = astray(&p.node_points(), &q.node_points(), least) {
            let names = [layer_title(font, a), layer_title(font, b)];
            out.push(AstrayPath { glyph: glyph.to_string(), layer_a: a.id.clone(), layer_b: b.id.clone(), names, shape, how });
        }
    }
    out
}

/// The paths of `layers` that go astray against one of them: the first, unless most of the others
/// differ from it, which makes it the one that is wrong.
fn among(font: &Font, glyph: &Glyph, layers: &[&Layer]) -> Vec<AstrayPath> {
    let against = |from: usize| -> Vec<AstrayPath> {
        let Some(a) = layers.get(from) else { return Vec::new() };
        layers.iter().enumerate().filter(|(i, _)| *i != from).flat_map(|(_, b)| between(font, &glyph.name, a, b)).collect()
    };
    let found = against(0);
    let differ = |l: &&Layer| found.iter().any(|x| x.layer_b == l.id);
    if layers.iter().filter(|l| differ(l)).count().saturating_mul(2) <= layers.len() {
        return found;
    }
    match layers.iter().position(|l| differ(&l)) {
        Some(from) => against(from),
        None => found,
    }
}

/// The paths of `sources`' glyph that go astray between the drawings within `scope`.
pub fn of_glyph(font: &Font, sources: &GlyphSources, scope: &MasterPairs) -> Vec<AstrayPath> {
    let Some(glyph) = font.glyph(&sources.glyph) else { return Vec::new() };
    let mut out: Vec<AstrayPath> = Vec::new();
    for (layers, _) in layer_groups(font, glyph, sources, scope) {
        for found in among(font, glyph, &layers) {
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

    use glyphcraft_model::{Axis, Component, GlyphTable, Instance, Master, Path};

    use super::*;
    use crate::instance::{InterpOptions, astray_paths};

    /// How the drawing of a master is stored.
    #[derive(Clone, Copy, PartialEq)]
    enum Stored {
        Same,
        Back,
        Elsewhere,
        Undrawn,
    }
    use Stored::{Back, Elsewhere, Same, Undrawn};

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
