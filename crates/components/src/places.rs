//! 5.5.3 The form of a component for one place in a character, such as 木 at the left: a glyph of its own, named after the
//! component with the place as its ending (`uni6728.left`). Any component can have such forms.
//!
//! - [`place_of`] says where a component stands. For a Han character with known components it is the side of the list, else
//!   it follows from the boxes: [`place_among`].
//! - [`in_same_box`] gives a component another form without moving its box.
//! - [`lacking`] finds a component that shrank a lot while the form for its place is missing.

use glyphcraft_geom::{Affine, Rect, Shape as _};
use glyphcraft_glyphdata::{han_parts, han_places};
use glyphcraft_model::{Component, Font, Glyph, Layer, Master, Review, Shape, Transform};

use crate::han::{self, Inks};

/// The places, as the ending of a form's name.
pub const PLACES: [&str; 7] = ["left", "right", "top", "bottom", "middle", "around", "inside"];
/// A character of more shapes than this has no places.
const MAX_SHAPES: usize = 64;
/// How far the boxes of neighbors may reach over each other, as a part of the smaller one.
const OVERLAP: f64 = 0.25;
/// The part of a box that lies in the one around it.
const WITHIN: f64 = 0.85;
/// A scale under this shrank a drawing a lot: its form is wanted.
const SHRUNK: f64 = 0.4;
/// Scales this near to 1 are 1: a form drawn on whole units.
const NEAR_ONE: f64 = 0.004;

/// The place of that name, as the font writes it.
pub fn known(place: &str) -> Option<&'static str> {
    PLACES.into_iter().find(|own| *own == place)
}

/// The component a form belongs to, and what follows its name: `uni6728.left.alt` is `uni6728` and `left.alt`. `None` for a
/// glyph that is no form for a place.
pub fn split(name: &str) -> Option<(&str, &str)> {
    name.match_indices('.').filter(|(at, _)| *at > 0).find_map(|(at, _)| {
        let (root, ending) = (name.get(..at)?, name.get(at.checked_add(1)?..)?);
        known(ending.split('.').next()?).map(|_| (root, ending))
    })
}

/// The component without its form.
pub fn root(name: &str) -> &str {
    split(name).map_or(name, |(root, _)| root)
}

/// The place a form is for.
pub fn made_for(name: &str) -> Option<&'static str> {
    split(name).and_then(|(_, ending)| known(ending.split('.').next()?))
}

pub fn is_drawn(font: &Font, name: &str) -> bool {
    font.glyph(name).is_some_and(|g| g.layers.iter().any(|l| l.is_master_layer() && !l.shapes.is_empty()))
}

/// The normal drawing of the component `name` and its forms, in the order of [`PLACES`]: those the font has.
pub fn forms(font: &Font, name: &str) -> Vec<String> {
    let root = root(name);
    let mut found: Vec<(usize, &str)> = (font.glyphs.iter())
        .filter_map(|g| {
            if g.name == root {
                return Some((0, g.name.as_str()));
            }
            let place = made_for(&g.name).filter(|_| self::root(&g.name) == root)?;
            Some((PLACES.iter().position(|own| *own == place)?.saturating_add(1), g.name.as_str()))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, name)| name.to_owned()).collect()
}

/// How far `a` and `b` reach over each other along one axis, as a part of the smaller one: under 0 with a gap between them.
fn over(a: (f64, f64), b: (f64, f64)) -> f64 {
    let least = (a.1 - a.0).min(b.1 - b.0).max(1.0);
    (a.1.min(b.1) - a.0.max(b.0)) / least
}

/// The boxes `group` in rows (`across` is false) or columns, and the most that two of these overlap. `None` when they don't
/// come apart that way.
fn apart(boxes: &[Rect], group: &[usize], across: bool) -> Option<(Vec<Vec<usize>>, f64)> {
    let span = |at: usize| boxes.get(at).map(|b| if across { (b.x0, b.x1) } else { (b.y0, b.y1) });
    let mut order: Vec<(usize, (f64, f64))> = group.iter().filter_map(|&at| Some((at, span(at)?))).collect();
    order.sort_by(|a, b| (a.1.0 + a.1.1).total_cmp(&(b.1.0 + b.1.1)));
    let around = |all: &[(usize, (f64, f64))]| {
        all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (_, (from, to))| (low.min(*from), high.max(*to)))
    };
    let (mut parts, mut worst, mut from) = (Vec::new(), f64::NEG_INFINITY, 0);
    for at in 1..order.len() {
        let (Some(before), Some(after)) = (order.get(..at), order.get(at..)) else { continue };
        let reach = over(around(before), around(after));
        if reach <= OVERLAP {
            worst = worst.max(reach);
            parts.push(order.get(from..at)?.iter().map(|(at, _)| *at).collect());
            from = at;
        }
    }
    parts.push(order.get(from..)?.iter().map(|(at, _)| *at).collect());
    (parts.len() > 1).then_some((parts, worst))
}

/// Where the box `at` stands among `boxes`, y up: they are taken apart from the whole down to it, and the last step counts,
/// as the two trees under 森 stand at the left and the right. `None` for one that stands alone.
pub fn place_among(boxes: &[Rect], at: usize) -> Option<&'static str> {
    if boxes.len() > MAX_SHAPES || at >= boxes.len() {
        return None;
    }
    let mut group: Vec<usize> = (0..boxes.len()).collect();
    let mut found = None;
    while group.len() > 1 {
        let (columns, rows) = (apart(boxes, &group, true), apart(boxes, &group, false));
        let across = match (&columns, &rows) {
            (Some((_, columns)), Some((_, rows))) => columns <= rows,
            (columns, _) => columns.is_some(),
        };
        let Some((parts, _)) = (if across { columns } else { rows }) else {
            // One around the others.
            let within = |inner: &Rect, outer: &Rect| inner.intersect(*outer).area().abs() >= WITHIN * inner.area().abs();
            let holds = |outer: &usize| {
                let outer_box = boxes.get(*outer);
                outer_box.is_some_and(|outer_box| {
                    group.iter().filter(|own| *own != outer).all(|own| boxes.get(*own).is_some_and(|b| within(b, outer_box)))
                })
            };
            let outer = group.iter().copied().filter(holds).max_by(|a, b| {
                let area = |at: &usize| boxes.get(*at).map_or(0.0, |b| b.area().abs());
                area(a).total_cmp(&area(b))
            });
            let Some(outer) = outer else { return found };
            if outer == at {
                return Some("around");
            }
            found = Some("inside");
            group.retain(|own| *own != outer);
            continue;
        };
        let part = parts.iter().position(|part| part.contains(&at))?;
        found = Some(match (part, part.checked_add(1)? == parts.len(), across) {
            (0, _, true) => "left",
            (_, true, true) => "right",
            (0, _, false) => "bottom",
            (_, true, false) => "top",
            _ => "middle",
        });
        group = parts.into_iter().nth(part)?;
    }
    found
}

/// The size of the scale of a component: by how much its width and its height count, whichever way it is turned.
pub fn scale_of(component: &Component) -> (f64, f64) {
    let [a, b, c, d, ..] = component.affine().as_coeffs();
    (a.hypot(b), c.hypot(d))
}

fn component_at(layer: &Layer, at: usize) -> Option<&Component> {
    match layer.shapes.get(at)? {
        Shape::Component(component) => Some(component),
        _ => None,
    }
}

/// The place of the component `at` in a layer of `glyph`.
pub fn place_of(font: &Font, inks: &mut Inks, glyph: &Glyph, layer: &Layer, at: usize) -> Option<&'static str> {
    component_at(layer, at)?;
    if layer.shapes.len() < 2 || layer.shapes.len() > MAX_SHAPES {
        return None;
    }
    let face = han::face_box(font, font.master(&layer.master).ok()?, layer.width);
    // Each component is a part, and all paths together are one.
    let mut boxes = Vec::with_capacity(layer.shapes.len());
    let mut paths: Option<Rect> = None;
    let mut own = 0;
    for (i, shape) in layer.shapes.iter().enumerate() {
        match shape {
            Shape::Component(c) => {
                if i == at {
                    own = boxes.len();
                }
                boxes.push(c.affine().transform_rect_bbox(inks.of(font, &c.glyph, &layer.master).unwrap_or(face)));
            }
            Shape::Path(p) => {
                let Ok(outline) = p.to_bez() else { continue };
                if !outline.elements().is_empty() {
                    let ink = outline.bounding_box();
                    paths = Some(paths.map_or(ink, |all| all.union(ink)));
                }
            }
            _ => {}
        }
    }
    let alone = paths.is_none();
    boxes.extend(paths);
    if !boxes.iter().all(|b| b.is_finite()) {
        return None;
    }
    let listed = || {
        let places = han_places::places();
        let placed = places.of(han::character(glyph)?)?;
        let side = placed.get(own).filter(|_| alone && placed.len() == boxes.len())?;
        // The list is about the layout as it was built: a component that was moved elsewhere stands where it is.
        let (is, was) = (boxes.get(own)?.center(), han::brought(side.frame, places.face, face).center());
        let near = (is.x - was.x).abs() <= 0.2 * face.width() && (is.y - was.y).abs() <= 0.2 * face.height();
        side.side.filter(|_| near).and_then(|side| han_parts::PLACES.get(usize::from(side))).and_then(|side| known(side))
    };
    listed().or_else(|| place_among(&boxes, own))
}

fn near_one(scale: f64) -> f64 {
    if (scale.abs() - 1.0).abs() < NEAR_ONE { scale.signum() } else { (scale * 100_000.0).round() / 100_000.0 }
}

/// `component` as a component of `form`, in the box it has in `master`. What was set for its own drawing alone (the values
/// of a smart glyph, a layer it was pinned to) goes. `None` when one of the two draws nothing there.
pub fn in_same_box(font: &Font, component: &Component, form: &str, master: &str) -> Option<Component> {
    let ink_of = |c: &Component| {
        let outline = font.component_outline(c, master).ok()?;
        let ink = (!outline.elements().is_empty()).then(|| outline.bounding_box())?;
        ink.is_finite().then_some(ink)
    };
    let mut new = component.clone();
    new.glyph = form.into();
    new.info.smart_values = Vec::new();
    new.info.master_id = None;
    if component.location().is_some() {
        new.set_location(&Default::default());
    }
    // The drawings without scale, turn or place: how much larger or smaller the form is drawn.
    let plain = |c: &Component| {
        let mut c = c.clone();
        c.transform = Transform::default();
        ink_of(&c)
    };
    let (target, was, is) = (ink_of(component)?, plain(component)?, plain(&new)?);
    let part = |was: f64, is: f64| if was < 1.0 || is < 1.0 { 1.0 } else { was / is };
    let scaled = |t: &Transform, x: f64, y: f64| match *t {
        Transform::Decomposed { pos, scale, angle, slant } => {
            Transform::Decomposed { pos, scale: (near_one(scale.0 * x), near_one(scale.1 * y)), angle, slant }
        }
        Transform::Matrix([a, b, c, d, dx, dy]) => Transform::Matrix([a * x, b * x, c * y, d * y, dx, dy]),
    };
    new.transform = scaled(&component.transform, part(was.width(), is.width()), part(was.height(), is.height()));
    // Kept strokes can reach a little further than the scale says; a turned drawing is not measured along its own sides.
    let got = ink_of(&new)?;
    let [a, b, c, d, ..] = new.affine().as_coeffs();
    if b.abs() < 1e-9 && c.abs() < 1e-9 && a != 0.0 && d != 0.0 {
        let (x, y) = (part(target.width(), got.width()), part(target.height(), got.height()));
        if (target.width() - got.width()).abs() > 1.0 || (target.height() - got.height()).abs() > 1.0 {
            new.transform = scaled(&new.transform, x, y);
        }
    }
    let by = target.center() - ink_of(&new)?.center();
    // A form drawn in its place stays at the origin, though its nodes lie on whole units.
    let at = |v: f64| if v.abs() <= 0.5 { 0.0 } else { (v * 100.0).round() / 100.0 };
    new.transform = match new.transform {
        Transform::Decomposed { pos, scale, angle, slant } => {
            Transform::Decomposed { pos: (at(pos.0 + by.x), at(pos.1 + by.y)), scale, angle, slant }
        }
        Transform::Matrix([a, b, c, d, x, y]) => Transform::Matrix([a, b, c, d, x + by.x, y + by.y]),
    };
    new.transform.numbers().iter().all(|v| v.is_finite()).then_some(new)
}

/// A component that had to shrink a lot because the font has no form for its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lacking {
    pub component: String,
    pub place: &'static str,
}

/// The first component of a layer of `glyph` that shrank a lot while the form for its place is missing. A glyph marked
/// Reviewed was looked at and found good.
pub fn lacking(font: &Font, inks: &mut Inks, glyph: &Glyph, layer: &Layer) -> Option<Lacking> {
    if glyph.info.review() == Some(Review::Reviewed) || layer.shapes.len() < 2 {
        return None;
    }
    layer.shapes.iter().enumerate().find_map(|(at, shape)| {
        let Shape::Component(c) = shape else { return None };
        let (x, y) = scale_of(c);
        // Most components are not small: no box is measured for them.
        if x.min(y) >= SHRUNK || split(&c.glyph).is_some() || !is_drawn(font, &c.glyph) {
            return None;
        }
        let place = place_of(font, inks, glyph, layer, at)?;
        let along = match place {
            "left" | "right" => x,
            "top" | "bottom" => y,
            _ => x.min(y),
        };
        (along < SHRUNK && !is_drawn(font, &format!("{}.{place}", c.glyph))).then(|| Lacking { component: c.glyph.to_string(), place })
    })
}

/// Where the component `name` usually stands at `place`, in the face box of `master` in a glyph of this width.
pub fn usual_box(font: &Font, master: &Master, width: f64, code_point: Option<u32>, place: &str) -> Rect {
    let face = han::face_box(font, master, width);
    let places = han_places::places();
    let side = han_parts::PLACES.iter().position(|own| *own == place).and_then(|side| u8::try_from(side).ok());
    let usual = code_point.zip(side).and_then(|(code, side)| {
        let is = |c: &&han_parts::Component| matches!(c.kind, han_parts::Kind::Character(own) | han_parts::Kind::Form(own, _) if own == code);
        let numbers: Vec<u16> = han_parts::parts().components.iter().filter(is).map(|c| c.number).collect();
        places.usual(&numbers, side)
    });
    if let Some(frame) = usual {
        return han::brought(frame, places.face, face);
    }
    let [x0, y0, x1, y1] = match place {
        "left" => [0.0, 0.0, 0.45, 1.0],
        "right" => [0.45, 0.0, 1.0, 1.0],
        "top" => [0.0, 0.5, 1.0, 1.0],
        "bottom" => [0.0, 0.0, 1.0, 0.5],
        "middle" => [0.33, 0.0, 0.67, 1.0],
        "inside" => [0.2, 0.15, 0.8, 0.8],
        _ => [0.0, 0.0, 1.0, 1.0],
    };
    let (x, y) = (|v: f64| face.x0 + v * face.width(), |v: f64| face.y0 + v * face.height());
    Rect::new(x(x0), y(y0), x(x1), y(y1))
}

/// The scale and the move that bring a drawing with this box into `target`.
pub fn into_box(ink: Rect, target: Rect, em: f64) -> Transform {
    han::fit(ink, target, em)
}

/// `transform` without its turn, slant and mirroring: only by how much it scales.
pub fn upright(component: &Component) -> Affine {
    let (x, y) = scale_of(component);
    Affine::scale_non_uniform(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(all: &[[f64; 4]]) -> Vec<Rect> {
        all.iter().map(|[a, b, c, d]| Rect::new(*a, *b, *c, *d)).collect()
    }

    #[test]
    fn places_follow_from_the_boxes() {
        let places = |all: &[[f64; 4]]| {
            let boxes = boxes(all);
            (0..boxes.len()).map(|at| place_among(&boxes, at)).collect::<Vec<_>>()
        };
        // 林, 森 and 樹 with three beside each other, 國 with two parts within, and one alone.
        assert_eq!(places(&[[0., 0., 480., 900.], [420., 0., 900., 900.]]), [Some("left"), Some("right")]);
        assert_eq!(places(&[[100., 450., 800., 900.], [0., 0., 440., 480.], [450., 0., 900., 480.]]), [Some("top"), Some("left"), Some("right")]);
        assert_eq!(places(&[[0., 0., 300., 900.], [300., 0., 600., 900.], [600., 0., 900., 900.]]), [Some("left"), Some("middle"), Some("right")]);
        assert_eq!(places(&[[0., 0., 900., 900.], [200., 200., 700., 700.]]), [Some("around"), Some("inside")]);
        assert_eq!(places(&[[0., 0., 900., 900.]]), [None]);
    }

    #[test]
    fn a_form_has_the_name_of_its_component() {
        assert_eq!(split("uni6728.left.alt"), Some(("uni6728", "left.alt")));
        assert_eq!(split("a.sc.left"), Some(("a.sc", "left")));
        assert_eq!((split(".left"), split("a.sc"), made_for("uni6728.around")), (None, None, Some("around")));
    }
}
