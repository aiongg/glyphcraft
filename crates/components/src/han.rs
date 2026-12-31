//! 5.5.1 A Han character built from its components: which drawing of each the font has, where it stands, and at what
//! size. The components and their boxes are those of [`glyphcraft_glyphdata::han_places`].

use std::collections::HashMap;

use glyphcraft_geom::{BezPath, Rect, Shape as _};
use glyphcraft_glyphdata::han_parts::{self, Kind};
use glyphcraft_glyphdata::han_places::{self, Frame};
use glyphcraft_glyphdata::{code_point_name, parse_code_point_name};
use glyphcraft_model::shown_metrics::{param_number, script_param};
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Master, Shape, Transform, metric};

use crate::compose::path_to;
use crate::places::place_among;

/// The share of a component's scale its strokes take, in percent, for a new component in a Han character or a Hangul
/// syllable.
pub const SCALE_STROKES: f64 = 30.0;
/// The face box in percent of the square, where the font states none.
const FACE: f64 = 92.0;
/// A drawing narrower or lower than this part of the em, such as a single stroke, keeps nearly its thickness.
const THIN: f64 = 0.13;

/// Whether a component added to a glyph of this script starts with [`SCALE_STROKES`].
pub fn thins_little(script: Option<&str>) -> bool {
    matches!(script, Some("han" | "hang" | "hangul"))
}

/// The code point of the character `glyph` is, when its components are known.
pub fn character(glyph: &Glyph) -> Option<u32> {
    let code = glyph.unicodes.first().copied().or_else(|| parse_code_point_name(&glyph.name))?;
    han_places::places().of(code).map(|_| code)
}

/// One component of a character, as the font has it or will have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub glyph: String,
    /// The code point of a glyph the font lacks.
    pub code_point: Option<u32>,
    frame: Frame,
}

/// Builds the characters of one font.
pub struct Builder<'a> {
    font: &'a Font,
    names: HashMap<u32, &'a str>,
    components: HashMap<u16, &'static han_parts::Component>,
}

fn drawn(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| l.is_master_layer() && !l.shapes.is_empty())
}

impl<'a> Builder<'a> {
    pub fn new(font: &'a Font) -> Self {
        let mut names = HashMap::new();
        for g in font.glyphs.as_arcs() {
            for &code in &g.unicodes {
                names.entry(code).or_insert(g.name.as_str());
            }
        }
        let components = han_parts::parts().components.iter().map(|c| (c.number, c)).collect();
        Builder { font, names, components }
    }

    /// The name of the glyph of the character, as the font has it.
    fn base(&self, code: u32) -> String {
        self.names.get(&code).map_or_else(|| code_point_name(code), |name| (*name).to_string())
    }

    fn has_drawn(&self, name: &str) -> bool {
        self.font.glyph(name).is_some_and(|g| drawn(g))
    }

    /// The components of the character `code`; `None` where they are not known. A drawing made for the side the
    /// component stands at is taken where the font has one, else the normal one; where neither is drawn, the glyph
    /// stands there empty until it is.
    pub fn parts(&self, code: u32) -> Option<Vec<Part>> {
        let places = han_places::places().of(code)?;
        let boxes: Vec<Rect> = places.iter().map(|p| rect(p.frame)).collect();
        places
            .iter()
            .enumerate()
            .map(|(at, placed)| {
                let component = self.components.get(&placed.number)?;
                let (character, side) = match component.kind {
                    Kind::Character(c) => (Some(c), placed.side),
                    Kind::Form(c, side) => (Some(c), Some(side)),
                    Kind::Part => (None, None),
                };
                let mut found = None;
                if let Some(c) = character {
                    let base = self.base(c);
                    // Where the list names no side, such as for a part within another, the boxes say it.
                    let forms = side
                        .and_then(|s| han_parts::PLACES.get(usize::from(s)).copied())
                        .or_else(|| place_among(&boxes, at))
                        .map(|end| [format!("{base}.{end}"), format!("{}.{end}", code_point_name(c))]);
                    found = forms.into_iter().flatten().chain([base]).find(|name| self.has_drawn(name));
                }
                // What stands empty: the normal drawing, or the form the list itself names.
                let (glyph, code_point) = match (found, component.kind) {
                    (Some(name), _) => (name, None),
                    (None, Kind::Character(c)) => (self.base(c), Some(c)),
                    (None, _) => (component.name(), None),
                };
                Some(Part { glyph, code_point, frame: placed.frame })
            })
            .collect()
    }

    /// The first of `parts` that holds `name` itself, so that the character can't be built of it.
    pub fn cycle(&self, name: &str, parts: &[Part]) -> Option<String> {
        parts.iter().find(|p| p.glyph == name || path_to(self.font, &p.glyph, name).is_some()).map(|p| p.glyph.clone())
    }
}

/// The face box of the font in a master, in font units, for a glyph of this width.
pub(crate) fn face_box(font: &Font, master: &Master, width: f64) -> Rect {
    let em = f64::from(font.units_per_em);
    let text = |name: &str| script_param(font, master, name, Some("han"), true);
    let number = |name: &str| text(name).as_deref().and_then(param_number);
    let ascender = font.metric_pos(master, metric::ASCENDER, 0.88 * em);
    let descender = font.metric_pos(master, metric::DESCENDER, -0.12 * em);
    let wide = number("CJK Square Width").filter(|n| *n >= 1.0).unwrap_or(width);
    let high = number("CJK Square Height").filter(|n| *n >= 1.0).unwrap_or(ascender - descender);
    let center = (width / 2.0, (ascender + descender) / 2.0);
    let inset = number("CJK Guide").filter(|n| (0.0..50.0).contains(n));
    let guide = text("Square Guide").and_then(|sides| sides.split(',').next().and_then(param_number)).filter(|side| *side > 0.0);
    let (wide, high) = match (inset, guide) {
        (Some(inset), _) => (wide * (100.0 - 2.0 * inset) / 100.0, high * (100.0 - 2.0 * inset) / 100.0),
        (None, Some(side)) => (side / 100.0 * em, side / 100.0 * em),
        (None, None) => (wide * FACE / 100.0, high * FACE / 100.0),
    };
    Rect::new(center.0 - wide / 2.0, center.1 - high / 2.0, center.0 + wide / 2.0, center.1 + high / 2.0)
}

fn rect([x0, y0, x1, y1]: Frame) -> Rect {
    Rect::new(f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1))
}

/// The box of `frame`, measured in the face box `from`, in the face box `to`.
pub(crate) fn brought(frame: Frame, from: Frame, to: Rect) -> Rect {
    let [l, b, r, t] = from.map(f64::from);
    let x = |v: f32| to.x0 + (f64::from(v) - l) / (r - l).max(1.0) * to.width();
    let y = |v: f32| to.y0 + (f64::from(v) - b) / (t - b).max(1.0) * to.height();
    Rect::new(x(frame[0]), y(frame[1]), x(frame[2]), y(frame[3]))
}

/// The scale and the move that bring the drawing `ink` into `target`.
pub(crate) fn fit(ink: Rect, target: Rect, em: f64) -> Transform {
    let scale = |have: f64, want: f64| {
        let scale = (want / have.max(1.0)).clamp(0.05, 20.0);
        if have < THIN * em { scale.clamp(0.8, 1.0) } else { scale }
    };
    let (x, y) = (scale(ink.width(), target.width()), scale(ink.height(), target.height()));
    let (from, to) = (ink.center(), target.center());
    let dx = (to.x - x * from.x).round();
    let dy = (to.y - y * from.y).round();
    let round = |v: f64| (v * 10_000.0).round() / 10_000.0;
    Transform::Decomposed { pos: (dx, dy), scale: (round(x), round(y)), angle: 0.0, slant: (0.0, 0.0) }
}

/// The boxes of the drawings of the components, read once each.
#[derive(Default)]
pub struct Inks(HashMap<(String, String), Option<Rect>>);

impl Inks {
    /// The box of the drawing of `glyph` in `master`; `None` where it draws nothing.
    pub fn of(&mut self, font: &Font, glyph: &str, master: &str) -> Option<Rect> {
        *self.0.entry((glyph.to_string(), master.to_string())).or_insert_with(|| {
            let outline: BezPath = font.outline(glyph, master).ok()?;
            let ink = (!outline.elements().is_empty()).then(|| outline.bounding_box())?;
            [ink.x0, ink.y0, ink.x1, ink.y1].iter().all(|v| v.is_finite()).then_some(ink)
        })
    }
}

/// Puts `parts` in place of every shape of every master layer of `glyph`, a glyph of `font`, which holds them all. A
/// component without a drawing is placed as one drawn to fill the face box. A layer that had nothing is as wide as the
/// em.
pub fn compose(font: &Font, inks: &mut Inks, glyph: &mut Glyph, parts: &[Part]) {
    let em = f64::from(font.units_per_em);
    let data = han_places::places();
    let blank = !drawn(glyph);
    for master in font.masters.iter() {
        let at = glyph.layers.iter().position(|l| l.id == master.id);
        let kept = at.and_then(|i| glyph.layers.get(i)).map(|l| l.width);
        let width = kept.filter(|w| !blank && w.is_finite() && *w > 0.0).unwrap_or(em);
        let face = face_box(font, master, width);
        let shapes = parts
            .iter()
            .map(|part| {
                let target = brought(part.frame, data.face, face);
                let ink = inks.of(font, &part.glyph, &master.id).unwrap_or(face);
                let mut component = Component::new(part.glyph.as_str(), 0.0, 0.0);
                component.transform = fit(ink, target, em);
                // Nothing moves it behind the designer's back.
                component.info.alignment = Alignment::Disabled;
                component.state_scale_strokes(SCALE_STROKES);
                Shape::Component(component)
            })
            .collect();
        match at.and_then(|i| glyph.layers.get_mut(i)) {
            Some(layer) => {
                layer.shapes = shapes;
                layer.width = width;
            }
            None => {
                let mut layer = Layer::new(master.id.as_str(), width);
                layer.shapes = shapes;
                glyph.layers.push(layer);
            }
        }
    }
}
