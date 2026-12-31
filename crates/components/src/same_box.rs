//! A component that shows another drawing and keeps the box it had.

use glyphcraft_geom::{Rect, Shape as _};
use glyphcraft_model::{Component, Font, Transform};

use crate::build::begun_box;

/// A scale this close to 1 is 1.
const NEAR_ONE: f64 = 0.004;

fn near_one(scale: f64) -> f64 {
    if (scale.abs() - 1.0).abs() < NEAR_ONE { scale.signum() } else { (scale * 100_000.0).round() / 100_000.0 }
}

/// The box a component has in a master: that of its ink. For a form that remembers the box it was begun with, that box
/// where the component puts it: what is drawn beyond it, or stays short of it, doesn't count.
pub fn component_box(font: &Font, component: &Component, master: &str) -> Option<Rect> {
    let finite = |r: Rect| r.is_finite().then_some(r);
    let outline = font.component_outline(component, master).ok()?;
    let ink = finite((!outline.elements().is_empty()).then(|| outline.bounding_box())?)?;
    let Some(begun) = begun_box(font, &component.glyph, master) else { return Some(ink) };
    let drawing = font.outline(&component.glyph, master).ok()?;
    let to = component.affine();
    let (begun, whole) = (to.transform_rect_bbox(begun), to.transform_rect_bbox(drawing.bounding_box()));
    // Kept strokes make the ink differ a little from the drawing scaled; that stays.
    finite(Rect::new(ink.x0 + begun.x0 - whole.x0, ink.y0 + begun.y0 - whole.y0, ink.x1 + begun.x1 - whole.x1, ink.y1 + begun.y1 - whole.y1))
}

/// `component` as a component of `form`, in the box it has in `master`. What was set for its own drawing alone (the values
/// of a smart glyph, a layer it was pinned to) goes. `None` when one of the two draws nothing there.
pub fn in_same_box(font: &Font, component: &Component, form: &str, master: &str) -> Option<Component> {
    let ink_of = |c: &Component| component_box(font, c, master);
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
