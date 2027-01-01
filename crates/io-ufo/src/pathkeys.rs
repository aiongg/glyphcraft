//! GlyphCraft's lib key for what a path holds beyond its geometry: its lock and its drawing
//! attributes (stroke, mask, fill, colours). A GLIF contour has no attribute for them, and
//! glyphsLib keeps none of them in a UFO.
//!
//! | Model | GLIF lib key |
//! |---|---|
//! | each path's `info.locked` and `info.attrs` | `com.glyphcraft.pathAttributes`: an array with one dictionary per `<contour>`, in file order; a contour without any is an empty dictionary |
//!
//! The dictionary uses the `.glyphs` attribute names: `strokeWidth`, `strokeHeight` and
//! `strokePos` (a number, or text for an expression; the position in the model's −1 to 1
//! convention), `lineCapStart`, `lineCapEnd`, `lineJoin` and `mask` (the stored codes),
//! `lineCapAxis` (the forced axis of an axis-aligned cap), `nibAngle` (degrees) and `nibTip` (`oval` or `flat`), `maskMode` (`intersect` for an
//! intersecting mask: a UFO does not record the `.glyphs` version that decides what `mask` 2
//! means, so the mode is written out; reading it gives the path the native `maskMode` entry), `fill`, `reversePaths`, `hidden` and
//! `locked` (written when true), `fillColor` and `strokeColor` (red, green, blue and alpha from 0
//! to 1, or `{palette, alpha}`), `color` (a label number, or red, green, blue and alpha), and
//! `opacity`. Gradients, shadows and other stored attributes are in the path's object lib
//! ([`crate::shapedata`]); [`lost`] says which paths have attributes this key has no form for,
//! for the shape loss report.
//!
//! The key is written only when a path has something to keep, and read only when it has one
//! dictionary per contour, each with known keys of the right type; otherwise it stays user data.

use glyphcraft_model::{Color, ColorLabel, Dimension, ExtraEntry, Family, Path, Shape, ShapeAttrs, nib};
use glyphcraft_plist::{Dict, Num, Str, Value};

use crate::glyphkeys::{array, dict, int, number, string};
use crate::shapekeys::is_contour;

pub(crate) const PATH_ATTRIBUTES: &str = "com.glyphcraft.pathAttributes";
/// The native extra key of a forced cap axis (the engine's `CAP_AXIS_KEY`).
const CAP_AXIS: &str = "lineCapAxis";
/// The native extra key of a mask's mode (the engine's `MASK_MODE_KEY`).
const MASK_MODE: &str = "maskMode";

/// The dictionary of the contour `s` writes, if it writes one.
fn contour_entry(s: &Shape, glyphs_version: u32) -> Option<Value> {
    match s {
        Shape::Path(p) => Some(attrs_dict(&p.info.attrs, p.info.locked, glyphs_version)),
        _ => is_contour(s).then(|| Value::Dict(Dict::new())),
    }
}

fn finite(v: &[f64]) -> bool {
    v.iter().all(|x| x.is_finite())
}

fn write_dimension(d: &Dimension) -> Option<Value> {
    match d {
        Dimension::Number(f) if f.is_finite() => Some(number(*f)),
        Dimension::Number(_) => None,
        Dimension::Expression(s) => Some(string(s)),
    }
}

fn write_color(c: &Color) -> Option<Value> {
    match c {
        Color::Rgba(v) if finite(v) => Some(array(v.iter().map(|x| number(*x)).collect())),
        Color::Palette { index, alpha } if alpha.is_finite() => Some(dict(vec![("alpha", number(*alpha)), ("palette", int(i64::from(*index)))])),
        _ => None,
    }
}

fn write_label(c: &ColorLabel) -> Option<Value> {
    match c {
        ColorLabel::Index(i) => Some(int(i64::from(*i))),
        ColorLabel::Rgba(v) if finite(v) => Some(array(v.iter().map(|x| number(*x)).collect())),
        ColorLabel::Rgba(_) => None,
    }
}

/// Whether the path is an intersecting mask in a document of `.glyphs` version `glyphs_version`:
/// its native mode entry says so, or it has none and stores version 4's value 2.
fn intersects(a: &ShapeAttrs, glyphs_version: u32) -> bool {
    match a.extra.get(Family::Native, MASK_MODE).and_then(Value::as_str) {
        Some(mode) => mode == "intersect" && a.mask.is_some_and(|m| m != 0),
        None => a.mask == Some(2) && glyphs_version >= 4,
    }
}

/// The dictionary of one path's (or, for [`crate::shapedata`], one component's) lock and
/// attributes; empty when there is nothing to keep.
pub(crate) fn attrs_dict(a: &ShapeAttrs, locked: bool, glyphs_version: u32) -> Value {
    let mut e: Vec<(&str, Value)> = Vec::new();
    for (k, d) in [("strokeWidth", &a.stroke_width), ("strokeHeight", &a.stroke_height), ("strokePos", &a.stroke_pos)] {
        if let Some(v) = d.as_ref().and_then(write_dimension) {
            e.push((k, v));
        }
    }
    for (k, b) in [("lineCapStart", a.line_cap_start), ("lineCapEnd", a.line_cap_end), ("lineJoin", a.line_join), ("mask", a.mask)] {
        if let Some(b) = b {
            e.push((k, int(i64::from(b))));
        }
    }
    if let Some(axis) = a.extra.get(Family::Native, CAP_AXIS).and_then(Value::as_str) {
        e.push((CAP_AXIS, string(axis)));
    }
    e.extend(nib::entries(&a.extra).map(|(key, v)| (key, v.clone())));
    if intersects(a, glyphs_version) {
        e.push((MASK_MODE, string("intersect")));
    }
    for (k, on) in [("fill", a.fill), ("reversePaths", a.reverse_paths), ("hidden", a.hidden), ("locked", locked)] {
        if on {
            e.push((k, Value::Bool(true)));
        }
    }
    for (k, c) in [("fillColor", &a.fill_color), ("strokeColor", &a.stroke_color)] {
        if let Some(v) = c.as_ref().and_then(write_color) {
            e.push((k, v));
        }
    }
    if let Some(v) = a.color.as_ref().and_then(write_label) {
        e.push(("color", v));
    }
    if let Some(o) = a.opacity.filter(|o| o.is_finite()) {
        e.push(("opacity", number(o)));
    }
    dict(e)
}

/// Whether the key keeps this entry of a shape's extra.
fn held(x: &ExtraEntry) -> bool {
    x.family == Family::Native
        && ([CAP_AXIS, MASK_MODE].contains(&x.key.as_str()) && x.value.as_str().is_some() || nib::is_value(x.key.as_str(), &x.value))
}

/// The attributes the key has no form for, alone: the gradient, the shadows and the other stored
/// entries.
pub(crate) fn rest(a: &ShapeAttrs) -> ShapeAttrs {
    let mut out = ShapeAttrs { gradient: a.gradient.clone(), shadow: a.shadow, shadow_in: a.shadow_in, ..Default::default() };
    for x in a.extra.iter().filter(|x| !held(x)) {
        out.extra.push(x.family, x.key.clone(), x.value.clone());
    }
    out
}

/// Adds the attributes of a [`rest`] to `a`.
pub(crate) fn merge_rest(a: &mut ShapeAttrs, rest: &ShapeAttrs) {
    a.gradient = rest.gradient.clone();
    a.shadow = rest.shadow;
    a.shadow_in = rest.shadow_in;
    for x in rest.extra.iter() {
        a.extra.push(x.family, x.key.clone(), x.value.clone());
    }
}

/// Whether a path has attributes the key cannot keep.
pub(crate) fn lost(p: &Path) -> bool {
    let a = &p.info.attrs;
    let dimension = |d: &Option<Dimension>| d.as_ref().is_some_and(|d| write_dimension(d).is_none());
    let color = |c: &Option<Color>| c.as_ref().is_some_and(|c| write_color(c).is_none());
    a.gradient.is_some()
        || a.shadow.is_some()
        || a.shadow_in.is_some()
        || dimension(&a.stroke_width)
        || dimension(&a.stroke_height)
        || dimension(&a.stroke_pos)
        || color(&a.fill_color)
        || color(&a.stroke_color)
        || a.color.as_ref().is_some_and(|c| write_label(c).is_none())
        || a.opacity.is_some_and(|o| !o.is_finite())
        || a.extra.iter().any(|x| !held(x))
}

/// The key's value for `shapes` of a document of `.glyphs` version `glyphs_version` (3 when it
/// has none); `None` when no path has anything to keep.
pub(crate) fn entry(shapes: &[Shape], glyphs_version: u32) -> Option<Value> {
    let items: Vec<Value> = shapes.iter().filter_map(|s| contour_entry(s, glyphs_version)).collect();
    let any = items.iter().any(|v| v.as_dict().is_some_and(|d| !d.is_empty()));
    any.then(|| array(items))
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

fn read_number(v: &Value) -> Option<f64> {
    v.as_num().map(Num::as_f64).filter(|f| f.is_finite())
}

fn read_dimension(v: &Value) -> Option<Dimension> {
    match v {
        Value::String(s) => Some(Dimension::Expression(s.as_str().to_string())),
        _ => read_number(v).map(Dimension::Number),
    }
}

fn read_byte(v: &Value) -> Option<u8> {
    match v.as_num()? {
        Num::Int(i) => u8::try_from(i).ok(),
        Num::Float(_) => None,
    }
}

fn read_four(v: &Value) -> Option<[f64; 4]> {
    let items = &v.as_array()?.items;
    match items.as_slice() {
        [r, g, b, a] => Some([read_number(r)?, read_number(g)?, read_number(b)?, read_number(a)?]),
        _ => None,
    }
}

fn read_color(v: &Value) -> Option<Color> {
    match v {
        Value::Array(_) => read_four(v).map(Color::Rgba),
        Value::Dict(d) => {
            if d.len() != 2 {
                return None;
            }
            let index = match d.get("palette")?.as_num()? {
                Num::Int(i) => u16::try_from(i).ok()?,
                Num::Float(_) => return None,
            };
            Some(Color::Palette { index, alpha: read_number(d.get("alpha")?)? })
        }
        _ => None,
    }
}

fn read_label(v: &Value) -> Option<ColorLabel> {
    match v {
        Value::Array(_) => read_four(v).map(ColorLabel::Rgba),
        _ => read_byte(v).map(ColorLabel::Index),
    }
}

/// One contour's dictionary: the path's lock and attributes. `None` when a key is unknown or
/// has a value of the wrong type.
pub(crate) fn read_dict(d: &Dict) -> Option<(bool, ShapeAttrs)> {
    let mut a = ShapeAttrs::default();
    let mut locked = false;
    for (k, v) in &d.entries {
        match k.as_str() {
            "strokeWidth" => a.stroke_width = Some(read_dimension(v)?),
            "strokeHeight" => a.stroke_height = Some(read_dimension(v)?),
            "strokePos" => a.stroke_pos = Some(read_dimension(v)?),
            "lineCapStart" => a.line_cap_start = Some(read_byte(v)?),
            "lineCapEnd" => a.line_cap_end = Some(read_byte(v)?),
            "lineJoin" => a.line_join = Some(read_byte(v)?),
            "mask" => a.mask = Some(read_byte(v)?),
            CAP_AXIS => a.extra.insert(Family::Native, CAP_AXIS, Value::String(Str::new(v.as_str()?))),
            MASK_MODE => match v.as_str()? {
                mode @ ("intersect" | "subtract") => a.extra.insert(Family::Native, MASK_MODE, Value::String(Str::new(mode))),
                _ => return None,
            },
            key @ (nib::ANGLE_KEY | nib::TIP_KEY) if nib::is_value(key, v) => a.extra.insert(Family::Native, key, v.clone()),
            "fill" => a.fill = v.as_bool()?,
            "reversePaths" => a.reverse_paths = v.as_bool()?,
            "hidden" => a.hidden = v.as_bool()?,
            "locked" => locked = v.as_bool()?,
            "fillColor" => a.fill_color = Some(read_color(v)?),
            "strokeColor" => a.stroke_color = Some(read_color(v)?),
            "color" => a.color = Some(read_label(v)?),
            "opacity" => a.opacity = Some(read_number(v)?),
            _ => return None,
        }
    }
    Some((locked, a))
}

/// Gives the paths of `shapes` their lock and attributes from the key's value `v`, all or none;
/// `false` when the value does not fit the shapes (see the module doc) or a path has some of the
/// key's already (those of [`rest`] stay).
pub(crate) fn apply(shapes: &mut [Shape], v: &Value) -> bool {
    let Some(items) = v.as_array() else { return false };
    if items.items.len() != shapes.iter().filter(|s| is_contour(s)).count() {
        return false;
    }
    let mut read: Vec<Option<(bool, ShapeAttrs)>> = Vec::with_capacity(items.items.len());
    for (s, e) in shapes.iter().filter(|s| is_contour(s)).zip(&items.items) {
        let Some(d) = e.as_dict() else { return false };
        match s {
            Shape::Path(p) => {
                if p.info.locked || rest(&p.info.attrs) != p.info.attrs {
                    return false;
                }
                let Some(x) = read_dict(d) else { return false };
                read.push(Some(x));
            }
            _ if d.is_empty() => read.push(None),
            _ => return false,
        }
    }
    for (s, r) in shapes.iter_mut().filter(|s| is_contour(s)).zip(read) {
        if let (Shape::Path(p), Some((locked, mut attrs))) = (s, r) {
            merge_rest(&mut attrs, &p.info.attrs);
            p.info.locked = locked;
            p.info.attrs = attrs;
            p.info.tidy();
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ufo;
    use glyphcraft_model::{Background, Font, Rare};

    fn stroked_font() -> Font {
        let mut font = Font::new("Strokes");
        {
            let mut a = font.glyph_mut("A").unwrap();
            let l = a.layers.get_mut(0).unwrap();
            let mut line = Path::new(false, Path::rect(0.0, 0.0, 100.0, 10.0).nodes.into_iter().take(2).collect());
            line.info.attrs = ShapeAttrs {
                stroke_width: Some(Dimension::Number(30.0)),
                stroke_height: Some(Dimension::Expression("{stem}".into())),
                stroke_pos: Some(Dimension::Number(-0.5)),
                line_cap_start: Some(1),
                line_cap_end: Some(4),
                line_join: Some(2),
                stroke_color: Some(Color::Rgba([0.25, 0.5, 1.0, 1.0])),
                ..Default::default()
            };
            line.info.attrs.extra.insert(Family::Native, CAP_AXIS, Value::String(Str::new("x")));
            nib::set(&mut line.info.attrs, nib::Nib { angle: 32.5, tip: nib::Tip::Flat });
            let plain = Path::rect(200.0, 0.0, 300.0, 100.0);
            let mut mask = Path::rect(0.0, 0.0, 50.0, 50.0);
            mask.info.attrs = ShapeAttrs { mask: Some(1), fill: true, color: Some(ColorLabel::Index(3)), opacity: Some(0.5), ..Default::default() };
            mask.info.attrs.fill_color = Some(Color::Palette { index: 2, alpha: 0.75 });
            mask.info.locked = true;
            l.shapes = vec![Shape::Path(line), Shape::Path(plain), Shape::Path(mask)];
            let mut bg = Path::rect(0.0, 0.0, 10.0, 10.0);
            bg.info = Rare::new(glyphcraft_model::PathInfo {
                attrs: ShapeAttrs { stroke_width: Some(Dimension::Number(5.0)), ..Default::default() },
                ..Default::default()
            });
            l.info.background = Some(Background { shapes: vec![Shape::Path(bg)], ..Default::default() });
        }
        font
    }

    #[test]
    fn strokes_and_masks_survive_a_ufo() {
        let font = stroked_font();
        let files = ufo::write(&font).unwrap();
        let glif = String::from_utf8(files["glyphs/A_.glif"].clone()).unwrap();
        assert!(glif.contains("<key>com.glyphcraft.pathAttributes</key>"), "{glif}");
        assert!(glif.contains("<key>strokeWidth</key>") && glif.contains("<dict/>"), "the plain path has an empty entry: {glif}");
        let bg = String::from_utf8(files["glyphs.public.background/A_.glif"].clone()).unwrap();
        assert!(bg.contains("<key>com.glyphcraft.pathAttributes</key>"), "{bg}");

        let back = ufo::read(&files).unwrap();
        let (l, was) = (&back.glyph("A").unwrap().layers[0], &font.glyph("A").unwrap().layers[0]);
        assert_eq!(l.shapes, was.shapes, "strokes, the mask, colors and the lock come back");
        assert_eq!(l.info.background.as_ref().unwrap().shapes, was.info.background.as_ref().unwrap().shapes);
        assert!(l.info.user_data.is_empty(), "{:?}", l.info.user_data);
        assert_eq!(ufo::write(&back).unwrap(), files, "it comes back unchanged");
        assert!(!ufo::shape_losses(&font, false).iter().any(|x| x.starts_with(ufo::SHAPE_LOSSES[0])), "nothing is reported lost");
    }

    #[test]
    fn an_intersecting_mask_keeps_its_mode_in_a_ufo() {
        let mode = |l: &glyphcraft_model::Layer| match l.shapes.first() {
            Some(Shape::Path(p)) => {
                (p.info.attrs.mask, p.info.attrs.extra.get(Family::Native, MASK_MODE).and_then(Value::as_str).map(str::to_string))
            }
            _ => (None, None),
        };
        for (version, native) in [(Some(4), false), (None, true)] {
            let mut font = Font::new("Masks");
            font.source.glyphs_version = version;
            {
                let mut a = font.glyph_mut("A").unwrap();
                let l = a.layers.get_mut(0).unwrap();
                let mut mask = Path::rect(0.0, 0.0, 50.0, 50.0);
                mask.info.attrs.mask = Some(2);
                if native {
                    mask.info.attrs.extra.insert(Family::Native, MASK_MODE, string("intersect"));
                }
                l.shapes = vec![Shape::Path(mask), Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0))];
            }
            let files = ufo::write(&font).unwrap();
            let glif = String::from_utf8(files["glyphs/A_.glif"].clone()).unwrap();
            assert!(glif.contains("<key>maskMode</key>") && glif.contains("<string>intersect</string>"), "{glif}");
            let back = ufo::read(&files).unwrap();
            assert_eq!(mode(&back.glyph("A").unwrap().layers[0]), (Some(2), Some("intersect".into())), "version {version:?}");
            assert_eq!(ufo::write(&back).unwrap(), files, "it comes back unchanged");
            assert!(!ufo::shape_losses(&font, false).iter().any(|x| x.starts_with(ufo::SHAPE_LOSSES[0])), "nothing is reported lost");
        }
        // Value 2 in a version 3 document without the entry is a subtracting mask: no mode is written.
        let mut p = Path::rect(0.0, 0.0, 1.0, 1.0);
        p.info.attrs.mask = Some(2);
        let v = entry(&[Shape::Path(p)], 3).unwrap();
        assert!(v.as_array().unwrap().items[0].as_dict().unwrap().get(MASK_MODE).is_none());
    }

    #[test]
    fn contour_names_are_reported_lost_in_a_ufo_2() {
        let mut font = stroked_font();
        // UFO 2 has no identifiers to keep them under.
        font.source.ufo_version = Some(2);
        assert!(!ufo::shape_losses(&font, false).iter().any(|x| x.contains("contour names")));
        {
            let mut a = font.glyph_mut("A").unwrap();
            let l = a.layers.get_mut(0).unwrap();
            let background = l.info.background.iter_mut().flat_map(|b| b.shapes.iter_mut());
            for s in l.shapes.iter_mut().take(2).chain(background) {
                if let Shape::Path(p) = s {
                    p.extra.insert(Family::Native, glyphcraft_model::fc_keys::CONTOUR_NAME, string("stem"));
                }
            }
        }
        let lost = ufo::shape_losses(&font, false);
        assert!(lost.iter().any(|x| x == "the paths' contour names (3)"), "{lost:?}");
    }

    #[test]
    fn a_value_that_does_not_fit_stays_user_data_and_unkept_attributes_are_reported() {
        let mut font = stroked_font();
        {
            let mut a = font.glyph_mut("A").unwrap();
            let l = a.layers.get_mut(0).unwrap();
            l.info.background = None;
            let mut d = Dict::new();
            d.insert(PATH_ATTRIBUTES, array(vec![dict(vec![("strokeWidth", int(1))])]));
            l.info.user_data = glyphcraft_model::UserData(d);
            for s in &mut l.shapes {
                if let Shape::Path(p) = s {
                    p.info = Rare::default();
                }
            }
        }
        let files = ufo::write(&font).unwrap();
        let back = ufo::read(&files).unwrap();
        let l = &back.glyph("A").unwrap().layers[0];
        assert!(l.info.user_data.get(PATH_ATTRIBUTES).is_some(), "one entry for three contours does not read");
        assert!(l.shapes.iter().all(|s| matches!(s, Shape::Path(p) if p.info.attrs.is_empty())));

        let mut p = Path::rect(0.0, 0.0, 1.0, 1.0);
        p.info.attrs.extra.push(Family::Glyphs, "compositing", int(1));
        assert!(lost(&p), "a stored attribute has no entry");
        p.info.attrs.extra = glyphcraft_model::Extra::new();
        p.info.attrs.stroke_width = Some(Dimension::Number(f64::NAN));
        assert!(lost(&p) && entry(&[Shape::Path(p)], 3).is_none(), "a number that is not finite is not written");
    }
}
