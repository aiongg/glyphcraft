//! Setting a metric of a layer: what moves with it, and the step that brings a metric to the value of its key.

use glyphcraft_geom::Affine;
use glyphcraft_model::drawing::{self, NodeAt, NoteMut, PartAt};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{self, Reference, follow_width};
use glyphcraft_model::pinned::is_outline_layer;
use glyphcraft_model::{Font, Glyph, Guide, Hint, HoiCurve, Layer, LayerSide, MAX_COORDINATE, RawShape, Transform, hint_place};

use crate::{Field, LayerAt, Slot, WIDTH_RANGE, centres_in_width, evaluate_with, glyph_metric, measure, round_half_up};

fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

/// What brings one metric to the value of its key ([`step`]).
pub struct Step {
    /// The metric before.
    pub actual: f64,
    /// The value of the key.
    pub value: f64,
    change: Change,
}

/// The step that brings the metric of `slot` to its key's value; `None` when no key applies or the metric is in sync.
pub fn step(font: &Font, data: &GlyphData, interp: Option<&dyn LayerAt>, slot: &Slot) -> Result<Option<Step>, String> {
    let value = match evaluate_with(font, data, interp, &slot.glyph, &slot.layer, slot.field) {
        Ok(Some(v)) => v,
        Ok(None) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let glyph = font.glyph(&slot.glyph).ok_or_else(|| format!("there is no glyph `{}`", slot.glyph))?;
    let layer = glyph.layers.iter().find(|l| l.id == slot.layer).ok_or_else(|| no_layer(slot))?;
    let actual = match glyph_metric(font, glyph, layer, slot.field) {
        Ok(Some(a)) => a,
        Ok(None) => return Err("the layer is empty, so it has no sidebearing".into()),
        Err(e) => return Err(e.to_string()),
    };
    if round_half_up(actual) == value {
        return Ok(None);
    }
    Ok(Some(Step { actual, value, change: plan(font, glyph, layer, slot.field, value, actual)? }))
}

fn no_layer(slot: &Slot) -> String {
    format!("glyph `{}` has no layer `{}`", slot.glyph, slot.layer)
}

impl Step {
    /// How far it moves the outline sideways.
    pub fn moved(&self) -> f64 {
        match self.change {
            Change::Left(dx) => dx,
            Change::InWidth { field: Field::Left, delta } => delta,
            Change::InWidth { field: Field::Right, delta } => -delta,
            _ => 0.0,
        }
    }

    /// Takes it on the layer of `slot` in `font`, with the color layers that lie on that one. An error leaves the font as it was.
    pub fn take(&self, font: &mut Font, slot: &Slot) -> Result<(), String> {
        let own = font.glyph(&slot.glyph).ok_or_else(|| format!("there is no glyph `{}`", slot.glyph))?;
        let mut new = Glyph::clone(own);
        apply(new.layers.iter_mut().find(|l| l.id == slot.layer).ok_or_else(|| no_layer(slot))?, &self.change)?;
        move_color_layers(&mut new, &slot.layer, self.moved(), matches!(self.change, Change::Left(_)))?;
        *font.glyph_mut(&slot.glyph).map_err(|e| e.to_string())? = new;
        Ok(())
    }
}

/// Whether `layer` is a color layer with the spacing of its master: one between the masters keeps its own.
fn is_color_of_master(layer: &Layer) -> bool {
    let attrs = &layer.info.attrs;
    !layer.is_master_layer() && !is_outline_layer(layer) && attrs.smart_poles.is_empty() && attrs.coordinates.is_empty()
}

/// What setting one metric does to a layer.
enum Change {
    /// Move everything sideways by `dx` and add it to the width.
    Left(f64),
    Width(f64),
    /// The vertical origin and the vertical width.
    Vertical {
        origin: Option<f64>,
        width: f64,
    },
    /// The vertical origin alone: the vertical box moves and keeps its height.
    Origin(f64),
    /// The sidebearing `field` by `delta`, the outline moving inside a width that stays.
    InWidth {
        field: Field,
        delta: f64,
    },
}

/// How to bring `field` of `layer` from `actual` to `value`.
fn plan(font: &Font, glyph: &Glyph, layer: &Layer, field: Field, value: f64, actual: f64) -> Result<Change, String> {
    let delta = value - actual;
    if centres_in_width(font, glyph, layer, field) {
        return Ok(Change::InWidth { field, delta });
    }
    let width = |w: f64| {
        if WIDTH_RANGE.contains(&w) { Ok(w) } else { Err(format!("the width would be {w}, outside 0 to 65535")) }
    };
    match field {
        Field::Left => {
            width(layer.width + delta)?;
            Ok(Change::Left(delta))
        }
        Field::Right => Ok(Change::Width(width(layer.width + delta)?)),
        Field::Width => Ok(Change::Width(width(value)?)),
        Field::Top | Field::Bottom => {
            let m = |f: Field| glyph_metric(font, glyph, layer, f).ok().flatten();
            let bounds = measure::glyph_bounds(font, glyph, layer).ok().flatten();
            let (Some(top), Some(bottom), Some(b)) = (m(Field::Top), m(Field::Bottom), bounds) else {
                return Err("the layer is empty, so it has no sidebearing".into());
            };
            let current = top + bottom + (b.y1 - b.y0);
            let vertical = current + delta;
            if !WIDTH_RANGE.contains(&vertical) {
                return Err(format!("the vertical width would be {vertical}, outside 0 to 65535"));
            }
            let origin = match field {
                Field::Top => Some(layer.info.vert_origin.unwrap_or(0.0) - delta),
                _ => layer.info.vert_origin,
            };
            Ok(Change::Vertical { origin, width: vertical })
        }
        Field::VertWidth => {
            if !WIDTH_RANGE.contains(&value) {
                return Err(format!("the vertical width would be {value}, outside 0 to 65535"));
            }
            Ok(Change::Vertical { origin: layer.info.vert_origin, width: value })
        }
        Field::VertOrigin => Ok(Change::Origin(value)),
    }
}

fn apply(layer: &mut Layer, change: &Change) -> Result<(), String> {
    match *change {
        Change::Left(dx) => {
            shift_with_right_edge(layer, dx)?;
            layer.width += dx;
        }
        Change::Width(w) => {
            let before = layer.width;
            layer.width = w;
            follow_width(layer, before);
        }
        Change::Vertical { origin, width } => {
            if layer.info.vert_origin != origin {
                layer.info.vert_origin = origin;
            }
            layer.info.vert_width = Some(width);
        }
        Change::Origin(origin) => layer.info.vert_origin = Some(origin),
        Change::InWidth { field, delta } => move_in_width(layer, field, delta)?,
    }
    Ok(())
}

/// Changes a sidebearing of `layer` by `delta` by moving the outline inside the width, or for the top and bottom ones
/// inside the vertical width, which stays; the opposite sidebearing changes by as much the other way.
pub fn move_in_width(layer: &mut Layer, field: Field, delta: f64) -> Result<(), String> {
    let origin = layer.info.vert_origin.unwrap_or(0.0);
    match field {
        Field::Left => shift_layer(layer, delta),
        Field::Right => shift_layer(layer, -delta),
        Field::Top => set_vert_origin(layer, origin - delta),
        Field::Bottom => set_vert_origin(layer, origin + delta),
        Field::Width | Field::VertWidth | Field::VertOrigin => Err("only a sidebearing is centered in the width".into()),
    }
}

/// Sets the vertical origin, within the limit of coordinates.
pub fn set_vert_origin(layer: &mut Layer, origin: f64) -> Result<(), String> {
    if !in_range(origin) {
        return Err(format!("the vertical origin would be {origin}, beyond ±{MAX_COORDINATE}"));
    }
    layer.info.vert_origin = Some(origin);
    Ok(())
}

/// Moves everything drawn in a layer sideways by `dx`, the background and the placed images too
/// ([`drawing`]). Fails when a coordinate would leave the model's range or a shape cannot be moved,
/// and then leaves the layer as it was. `both` says whether guides referenced to both sidebearings move too.
pub fn shift_layer(layer: &mut Layer, dx: f64) -> Result<(), String> {
    shift(layer, dx, |_| false)
}

/// Moves the drawings of the color layers of the master layer `master`, and the further backgrounds that lie behind it alone, by
/// the `dx` its drawing was moved, so that they stay on top of each other. `right_edge`: the width changed by as much, as for a left sidebearing
/// ([`shift_with_right_edge`]); else the drawing moved inside the width. All of them move, or none.
pub fn move_color_layers(glyph: &mut Glyph, master: &str, dx: f64, right_edge: bool) -> Result<(), String> {
    if dx == 0.0 {
        return Ok(());
    }
    let mut moved = Vec::new();
    for (at, layer) in glyph.layers.iter().enumerate() {
        let color = is_color_of_master(layer) && glyph.layer(master).is_some();
        let behind = layer.is_background_layer() && !layer.is_for_all_masters();
        if layer.master != master || layer.id == master || !(color || behind) {
            continue;
        }
        let mut layer = layer.clone();
        if right_edge {
            shift_with_right_edge(&mut layer, dx)?;
            // The master's own width follows from here (`color_layers_follow_master`).
            if color {
                layer.width += dx;
            }
        } else {
            shift_layer(&mut layer, dx)?;
        }
        moved.push((at, layer));
    }
    for (at, layer) in moved {
        if let Some(own) = glyph.layers.get_mut(at) {
            *own = layer;
        }
    }
    Ok(())
}

/// Moves a layer as [`shift_layer`] does for an edit that moves the right edge as well: a guide
/// referenced to the right sidebearing keeps its distance from that edge, so its stored x stays
/// (`guide_follow`).
pub fn shift_with_right_edge(layer: &mut Layer, dx: f64) -> Result<(), String> {
    shift(layer, dx, |r| r == Reference::Right)
}

/// `kept` names the references of the guides whose stored x stays.
fn shift(layer: &mut Layer, dx: f64, kept: impl Fn(Reference) -> bool) -> Result<(), String> {
    if dx == 0.0 {
        return Ok(());
    }
    let mut moved = layer.clone();
    drawing::change_layer(&mut moved, &mut Sideways { dx, kept })?;
    *layer = moved;
    Ok(())
}

/// Everything a layer holds, moved by `dx`, but for the guides whose reference `kept` names. The
/// advances are lengths, and stay.
struct Sideways<K> {
    dx: f64,
    kept: K,
}

type Moved = Result<(), String>;

impl<K: Fn(Reference) -> bool> drawing::Change for Sideways<K> {
    type Error = String;

    fn width(&mut self, _width: &mut f64) -> Moved {
        Ok(())
    }

    fn vert_width(&mut self, _height: &mut f64) -> Moved {
        Ok(())
    }

    fn vert_origin(&mut self, _origin: &mut f64) -> Moved {
        Ok(())
    }

    fn node(&mut self, _at: NodeAt, x: &mut f64, _y: &mut f64) -> Moved {
        shift_x(x, self.dx)
    }

    fn curve(&mut self, _at: NodeAt, curve: &mut HoiCurve) -> Moved {
        curve.position_mut().map_or(Ok(()), |(x, _)| shift_x(x, self.dx))
    }

    fn node_widths(&mut self, _at: NodeAt, _widths: &mut [f64; 2]) -> Moved {
        Ok(())
    }

    fn component(&mut self, _at: PartAt, _base: &str, placement: &mut Transform) -> Moved {
        shift_transform(placement, self.dx)
    }

    fn image(&mut self, _side: LayerSide, _shape: Option<usize>, placement: &mut Transform) -> Moved {
        shift_transform(placement, self.dx)
    }

    /// Its points are not in the model, so it cannot follow the rest.
    fn raw(&mut self, _at: PartAt, _shape: &mut RawShape) -> Moved {
        Err("the layer holds a shape of a kind that cannot be moved yet".into())
    }

    fn stroke(&mut self, _at: PartAt, _size: &mut f64) -> Moved {
        Ok(())
    }

    /// A size or a move does not turn it.
    fn nib(&mut self, _at: PartAt, _angle: &mut f64) -> Moved {
        Ok(())
    }

    fn shadow(&mut self, _at: PartAt, _blur: &mut f64, _offset: &mut [f64; 2]) -> Moved {
        Ok(())
    }

    fn anchor(&mut self, _at: PartAt, x: &mut f64, _y: &mut f64) -> Moved {
        shift_x(x, self.dx)
    }

    fn guide(&mut self, _at: PartAt, guide: &mut Guide) -> Moved {
        if (self.kept)(guide_follow::reference(guide)) { Ok(()) } else { shift_x(&mut guide.x, self.dx) }
    }

    fn hint(&mut self, _at: PartAt, hint: &mut Hint) -> Result<bool, String> {
        hint_place::map(hint, Affine::translate((self.dx, 0.0)), |v| if in_range(v) { Ok(v) } else { Err(beyond(v)) })
    }

    fn annotation(&mut self, _at: PartAt, note: NoteMut<'_>) -> Moved {
        shift_x(note.x, self.dx)
    }
}

/// Why nothing goes to `x`.
fn beyond(x: f64) -> String {
    format!("the change puts a point at x = {x}, beyond ±{MAX_COORDINATE}")
}

fn shift_transform(t: &mut Transform, dx: f64) -> Result<(), String> {
    match t {
        Transform::Decomposed { pos, .. } => shift_x(&mut pos.0, dx),
        Transform::Matrix([.., x, _]) => shift_x(x, dx),
    }
}

fn shift_x(x: &mut f64, dx: f64) -> Result<(), String> {
    let v = *x + dx;
    if !in_range(v) {
        return Err(beyond(v));
    }
    *x = v;
    Ok(())
}
