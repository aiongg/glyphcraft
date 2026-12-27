//! Glyph → Transform Metrics: one new advance width, or new sidebearings, on many layers at once
//! (`docs/spec/11-filters.md` § Transform Metrics).
//!
//! The command takes one `glyph` or a `glyphs` list (Font View). With `glyphs`, a locked glyph,
//! a glyph without the named layer and, in sidebearing mode, a layer without an outline are
//! skipped and listed in `skipped`; with one `glyph`, a locked glyph or a missing layer is an
//! error.

use std::collections::HashMap;

use glyphcraft_geom::round_to_grid;
use glyphcraft_model::guide_follow::{BothGuides, follow_width};
use glyphcraft_model::{Font, Glyph, Layer, Shape, Transform};
use glyphcraft_spacing::{Field, WIDTH_RANGE, glyph_metric};

use super::shared::shift_with_right_edge;
use super::*;
use crate::params::{Params, Targets};

/// A new value of a metric, or an amount added to the one there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub value: f64,
    pub relative: bool,
}

impl Shift {
    /// The metric after it, from `current`.
    fn after(self, current: f64) -> f64 {
        if self.relative { current + self.value } else { self.value }
    }
}

/// The side that takes the difference between the old width and the new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difference {
    Left,
    Right,
    /// Half of it each.
    Both,
}

/// What the command sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Width { width: Shift, difference: Difference },
    Sides { lsb: Option<Shift>, rsb: Option<Shift> },
}

/// What happens to one layer: a horizontal shift of everything in it, then a new width.
#[derive(Clone, Copy)]
pub struct Change {
    pub dx: f64,
    width: f64,
}

/// The change for one layer, or why it is left alone.
pub fn plan(p: &Params, font: &Font, glyph: &Glyph, layer: &Layer, mode: Mode, step: f64) -> Result<std::result::Result<Change, String>> {
    let change = match mode {
        Mode::Width { width, difference } => {
            let width = round_to_grid(width.after(layer.width), step);
            let dx = match difference {
                Difference::Left => width - layer.width,
                Difference::Right => 0.0,
                Difference::Both => round_to_grid((width - layer.width) / 2.0, step),
            };
            Change { dx, width }
        }
        Mode::Sides { lsb, rsb } => {
            let measure = |field| glyph_metric(font, glyph, layer, field);
            let (left, right) = match (measure(Field::Left), measure(Field::Right)) {
                (Ok(Some(l)), Ok(Some(r))) => (l, r),
                (Err(e), _) | (_, Err(e)) => return Ok(Err(format!("the sidebearings cannot be measured: {e}"))),
                _ => return Ok(Err("the layer has no outline, so it has no sidebearings".into())),
            };
            let delta = |shift: Option<Shift>, current: f64| shift.map_or(0.0, |s| s.after(current) - current);
            let dx = round_to_grid(delta(lsb, left), step);
            let width = round_to_grid(layer.width + dx + delta(rsb, right), step);
            Change { dx, width }
        }
    };
    if !(change.dx.is_finite() && WIDTH_RANGE.contains(&change.width)) {
        return Err(p.bad(format!("glyph `{}`, layer `{}`: the new width would be {}, outside 0 to 65535", glyph.name, layer.id, change.width)));
    }
    Ok(Ok(change))
}

/// How far the contents of the layers changed together move, by glyph and layer id.
#[derive(Default)]
pub struct Shifts<'a>(pub HashMap<&'a str, Vec<(String, f64)>>);

impl<'a> Shifts<'a> {
    pub fn add(&mut self, glyph: &'a str, layer: &str, dx: f64) {
        if dx != 0.0 {
            self.0.entry(glyph).or_default().push((layer.to_string(), dx));
        }
    }

    /// What takes back, in the components of `layer`, the move that the glyphs they show make
    /// themselves: a composite and its base shifted together are each shifted once.
    pub fn corrections(&self, font: &Font, layer: &Layer) -> Corrections {
        let of = |shapes: &[Shape]| -> Vec<(usize, (f64, f64))> {
            if self.0.is_empty() {
                return Vec::new();
            }
            let correction = |shape: &Shape| {
                let Shape::Component(c) = shape else { return None };
                let shifts = self.0.get(c.glyph.as_str())?;
                let base = font.glyph(&c.glyph)?;
                let id = &c.pinned_layer(base).or_else(|| base.layer(&layer.master))?.id;
                let dx = shifts.iter().find(|(layer, _)| layer == id)?.1;
                let [a, b, ..] = c.affine().as_coeffs();
                Some((-a * dx, -b * dx))
            };
            shapes.iter().enumerate().filter_map(|(i, shape)| Some((i, correction(shape)?))).collect()
        };
        Corrections { foreground: of(&layer.shapes), background: layer.info.background.as_ref().map(|b| of(&b.shapes)).unwrap_or_default() }
    }
}

/// Offsets added to the components of a layer, by shape index.
#[derive(Default)]
pub struct Corrections {
    foreground: Vec<(usize, (f64, f64))>,
    background: Vec<(usize, (f64, f64))>,
}

impl Corrections {
    /// Those of the background alone, for a caller that takes care of the components in front itself.
    pub fn of_background(self) -> Corrections {
        Corrections { foreground: Vec::new(), ..self }
    }

    fn apply(&self, layer: &mut Layer) {
        offset_components(&mut layer.shapes, &self.foreground);
        if !self.background.is_empty()
            && let Some(background) = layer.info.background.as_mut()
        {
            offset_components(&mut background.shapes, &self.background);
        }
    }
}

fn offset_components(shapes: &mut [Shape], by: &[(usize, (f64, f64))]) {
    for &(i, (x, y)) in by {
        let Some(Shape::Component(c)) = shapes.get_mut(i) else { continue };
        match &mut c.transform {
            Transform::Decomposed { pos, .. } => *pos = (pos.0 + x, pos.1 + y),
            Transform::Matrix([_, _, _, _, dx, dy]) => (*dx, *dy) = (*dx + x, *dy + y),
        }
    }
}

pub fn change_layer(layer: &mut Layer, change: Change, corrections: &Corrections, both: BothGuides) -> std::result::Result<(), String> {
    // The shift moves the guides with the contents; they then follow the rest of the change.
    let before = layer.width + change.dx;
    shift_with_right_edge(layer, change.dx, both)?;
    corrections.apply(layer);
    layer.width = change.width;
    follow_width(layer, before, both);
    Ok(())
}

/// Changes the metrics of the layers `targets` name as `mode` says, each from what it measures
/// before any of them changes. A layer that has no sidebearings is left alone when they are to
/// change.
pub fn change_targets(p: &Params, font: &mut Font, targets: &[Targets], mode: Mode, step: f64) -> Result<()> {
    let mut changes = Vec::with_capacity(targets.len());
    let mut shifts = Shifts::default();
    for t in targets {
        let r = t.resolve(font)?;
        let glyph = font.glyph(&t.glyph).ok_or_else(|| p.bad(format!("there is no glyph `{}`", t.glyph)))?;
        let change = plan(p, font, glyph, r.layer, mode, step)?.ok();
        if let Some(change) = change {
            shifts.add(&t.glyph, &r.layer.id, change.dx);
        }
        changes.push(change);
    }
    let both = BothGuides::of(font);
    for (t, change) in targets.iter().zip(changes) {
        let Some(change) = change else { continue };
        let corrections = shifts.corrections(font, t.resolve(font)?.layer);
        t.edit_layer(font, |l| change_layer(l, change, &corrections, both).map_err(|e| p.bad(format!("glyph `{}`: {e}", t.glyph))))?;
    }
    Ok(())
}
