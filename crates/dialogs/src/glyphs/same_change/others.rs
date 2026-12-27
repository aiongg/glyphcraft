//! The other glyphs that have a component in the same place, and how they look with the change.

use std::collections::HashSet;

use glyphcraft_geom::{BezPath, Rect, Shape as _};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer, Shape};
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_widgets::changed_component::{ChangedComponent, component_at};

use super::change::Change;

/// How far the middle of a component may be from where it was in the first glyph, as a part of the width and the height of
/// the glyph: an accent over a narrow letter and over a wide one are in the same place, a stroke at the left and one in the
/// middle are not.
const NEAR: f64 = 0.2;

/// A glyph with the component.
pub struct Other {
    pub name: String,
    pub character: Option<char>,
    pub width: f64,
    /// Its place among the shapes.
    pub at: usize,
    /// The component where it is now, and the glyph with the change.
    pub was: BezPath,
    pub then: BezPath,
    /// Why it can't be changed.
    pub problem: Option<String>,
    /// Marked Reviewed: only changed when one ticks it.
    pub reviewed: bool,
}

/// The glyphs that have the component of `source` where that was before, each with the change made in `session`, which is a copy.
pub fn others(session: &mut Session, source: &ChangedComponent) -> Result<Vec<Other>, String> {
    let reviewed = json!({ "rules": { "all": [{ "property": "reviewed", "op": "is", "value": true }] }, "knownCompatibility": true });
    let reviewed = session.query("fontView.queryGlyphs", &reviewed).map_err(|e| plain(&e))?;
    let reviewed: HashSet<&str> = reviewed.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let data = session.glyph_data().map_err(|e| plain(&e))?;
    let font = session.font().map_err(|e| plain(&e))?;
    let Some(change) = Change::in_master(source, font, &data, &source.master) else { return Ok(Vec::new()) };
    let Some(place) = place_of_source(source) else { return Ok(Vec::new()) };
    let Some(base) = font.glyph(&source.base).and_then(|base| font.outline_of(base, &source.master).ok()) else { return Ok(Vec::new()) };
    let mut found: Vec<Other> =
        font.glyphs.iter().filter(|glyph| glyph.name != source.glyph).filter_map(|glyph| other(font, glyph, source, &base, place)).collect();
    for other in &mut found {
        other.reviewed = reviewed.contains(other.name.as_str());
        other.problem = change.make(session, &data, &other.name, &source.master, other.at).err();
        let Ok(font) = session.font() else { continue };
        let Some((glyph, layer)) = font.glyph(&other.name).and_then(|glyph| Some((glyph, glyph.layer(&source.master)?))) else { continue };
        other.width = layer.width;
        other.then = font.layer_outline_of(glyph, layer).unwrap_or_default();
    }
    Ok(found)
}

fn other(font: &Font, glyph: &Glyph, source: &ChangedComponent, base: &BezPath, place: (f64, f64)) -> Option<Other> {
    let layer = glyph.layer(&source.master)?;
    let mut places = layer
        .shapes
        .iter()
        .enumerate()
        .filter_map(|(at, shape)| match shape {
            Shape::Component(component) if component.glyph == source.base => Some((at, component.affine() * base.clone())),
            _ => None,
        })
        .peekable();
    places.peek()?;
    let whole = font.layer_outline_of(glyph, layer).ok()?.bounding_box();
    let far = |path: &BezPath| {
        let (x, y) = middle_in(path.bounding_box(), whole);
        (x - place.0).abs().max((y - place.1).abs())
    };
    let nearest = places.map(|(at, path)| (far(&path), at, path)).min_by(|one, other| one.0.total_cmp(&other.0));
    let (_, at, was) = nearest.filter(|(far, ..)| *far <= NEAR)?;
    Some(Other {
        name: glyph.name.to_string(),
        character: glyph.unicodes.first().copied().and_then(char::from_u32),
        width: layer.width,
        at,
        was,
        then: BezPath::new(),
        problem: None,
        reviewed: false,
    })
}

/// Where the component was in its glyph before the change.
fn place_of_source(source: &ChangedComponent) -> Option<(f64, f64)> {
    let font = &source.before;
    let glyph = font.glyph(&source.glyph)?;
    let layer: &Layer = glyph.layer(&source.master)?;
    let base = font.outline_of(font.glyph(&source.base)?, &source.master).ok()?;
    let part = component_at(layer, source.was_at)?.affine() * base;
    Some(middle_in(part.bounding_box(), font.layer_outline_of(glyph, layer).ok()?.bounding_box()))
}

/// The middle of `part` from the left and from the bottom of `whole`, as parts of its width and height.
fn middle_in(part: Rect, whole: Rect) -> (f64, f64) {
    let share = |middle: f64, from: f64, size: f64| if size > 0.0 { (middle - from) / size } else { 0.5 };
    (share(part.center().x, whole.x0, whole.width()), share(part.center().y, whole.y0, whole.height()))
}
