//! A document read from one `.glyphs` format version, made ready to be written in another.
//!
//! Most values are model fields, which every version writes in its own form. Two kinds are kept as
//! the file had them: hints, and the shapes the model cannot hold yet ([`Shape::Raw`]). Version 2
//! spells a hint's points and node index paths as brace strings where versions 3 and 4 use lists;
//! [`convert`] rewrites them for the version written. Raw shapes keep the syntax of the version
//! they were read from, so they are left out when that syntax differs (into or out of version 2,
//! and version 4's shape groups and node types going to an older version).

use glyphcraft_model::{Family, Font, Hint, Image, Layer, Shape};
use glyphcraft_plist::{Array, Dict, Number, Value};

/// Prepares `font`, read from a file of format version `from`, for writing in the version its
/// `source.glyphs_version` names (3 when it names none). Returns one line per kind of value left
/// out, for the loss report.
pub fn convert(font: &mut Font, from: u32) -> Vec<String> {
    let to = font.source.glyphs_version.unwrap_or(3);
    if from == to {
        return Vec::new();
    }
    let rule = Rule { hints: (from == 2) != (to == 2), raw: from == 2 || to == 2 || from > to, to };
    let (mut hints, mut shapes) = (0usize, 0usize);
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(|l| rule.touches(l))) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for l in g.layers.iter_mut() {
            let (h, s) = rule.apply(l);
            hints += h;
            shapes += s;
        }
    }
    let mut out = Vec::new();
    if hints > 0 {
        out.push(format!("hints that version {to} has no form for, kept from the version {from} file ({hints})"));
    }
    if shapes > 0 {
        out.push(format!("shapes kept as the version {from} file wrote them, which version {to} cannot read ({shapes})"));
    }
    out
}

/// Makes the layer image of each image among a layer's shapes (a version 4 `.glyphs` holds
/// images there), for the formats that have only a layer image: `.glyphs` before version 4 and
/// UFO. A layer (and a background) without a layer image takes the first image shape as its
/// layer image; the other image shapes are left out. Returns one line per kind of change, with
/// the number of images, for the loss report.
pub fn images_to_layer_images(font: &mut Font) -> Vec<String> {
    let (mut moved, mut dropped) = (0usize, 0usize);
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(has_image_shape)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for l in g.layers.iter_mut() {
            let (m, d) = take_image_shapes(&mut l.shapes, &mut l.info.image);
            moved += m;
            dropped += d;
            if let Some(b) = l.info.background.as_mut() {
                let (m, d) = take_image_shapes(&mut b.shapes, &mut b.image);
                moved += m;
                dropped += d;
            }
        }
    }
    let mut out = Vec::new();
    if moved > 0 {
        out.push(format!("images among the shapes, written as the layer image, which reads back as a layer image and not as a shape ({moved})"));
    }
    if dropped > 0 {
        out.push(format!("images among the shapes beyond the one the layer image holds, left out ({dropped})"));
    }
    out
}

fn has_image_shape(l: &Layer) -> bool {
    let bg = l.info.background.as_ref();
    l.shapes.iter().chain(bg.into_iter().flat_map(|b| b.shapes.iter())).any(|s| matches!(s, Shape::Image(_)))
}

/// Takes the image shapes out of `shapes`: the first goes into `slot` when it is empty; how many
/// went there and how many were left out.
fn take_image_shapes(shapes: &mut Vec<Shape>, slot: &mut Option<Image>) -> (usize, usize) {
    let (mut moved, mut dropped) = (0, 0);
    let mut kept = Vec::with_capacity(shapes.len());
    for s in std::mem::take(shapes) {
        match s {
            Shape::Image(i) if slot.is_none() => {
                *slot = Some(*i);
                moved += 1;
            }
            Shape::Image(_) => dropped += 1,
            other => kept.push(other),
        }
    }
    *shapes = kept;
    (moved, dropped)
}

struct Rule {
    /// Hints change form.
    hints: bool,
    /// Raw shapes are left out.
    raw: bool,
    to: u32,
}

impl Rule {
    fn touches(&self, l: &Layer) -> bool {
        let bg = l.info.background.as_ref();
        let hints = l.info.hints.iter().chain(bg.into_iter().flat_map(|b| b.hints.iter()));
        let shapes = l.shapes.iter().chain(bg.into_iter().flat_map(|b| b.shapes.iter()));
        (self.hints && hints.into_iter().any(|h| h.family == Family::Glyphs)) || (self.raw && shapes.into_iter().any(is_raw))
    }

    /// Converts the layer's hints and drops its raw shapes; how many of each it left out.
    fn apply(&self, l: &mut Layer) -> (usize, usize) {
        let (mut hints, mut shapes) = (0, 0);
        if self.hints {
            hints += self.hints_in(&mut l.info.hints);
            if let Some(b) = l.info.background.as_mut() {
                hints += self.hints_in(&mut b.hints);
            }
        }
        if self.raw {
            let before = l.shapes.len();
            l.shapes.retain(|s| !is_raw(s));
            shapes += before - l.shapes.len();
            if let Some(b) = l.info.background.as_mut() {
                let before = b.shapes.len();
                b.shapes.retain(|s| !is_raw(s));
                shapes += before - b.shapes.len();
            }
        }
        (hints, shapes)
    }

    fn hints_in(&self, hints: &mut Vec<Hint>) -> usize {
        let before = hints.len();
        hints.retain_mut(|h| {
            if h.family != Family::Glyphs {
                return true;
            }
            match neutral(&h.value).and_then(|v| crate::layer::hint_from_ufo(&v, self.to)) {
                Some(v) => {
                    h.value = v;
                    true
                }
                None => false,
            }
        });
        before - hints.len()
    }
}

fn is_raw(s: &Shape) -> bool {
    matches!(s, Shape::Raw(r) if r.family == Family::Glyphs)
}

/// A `.glyphs` hint of any version in the form glyphsLib gives it in a UFO, which
/// [`crate::layer::hint_from_ufo`] writes in each version's form: `horizontal` a boolean, points
/// and node index paths lists, a side bearing (`origin = lsb`) a list of its one name.
fn neutral(v: &Value) -> Option<Value> {
    let d = v.as_dict()?;
    let mut out = Dict::new();
    for (k, x) in &d.entries {
        let key = k.as_str();
        let item = match (key, x) {
            ("horizontal", Value::Number(n)) => Value::Bool(n.value().as_f64() != 0.0),
            ("target", Value::String(t)) if matches!(t.as_str(), "up" | "down") => x.clone(),
            ("origin" | "other1" | "other2" | "target" | "place" | "scale", Value::String(t)) => match braced(t.as_str()) {
                Some(list) => list,
                None if key != "place" && key != "scale" => Value::Array(Array { items: vec![x.clone()], ..Default::default() }),
                None => return None,
            },
            _ => x.clone(),
        };
        out.entries.push((k.clone(), item));
    }
    Some(Value::Dict(out))
}

/// `"{0, 3}"` as a list of its numbers.
fn braced(s: &str) -> Option<Value> {
    let n = s.matches(',').count() + 1;
    let nums = crate::v2::braced_numbers(s, n)?;
    // Index paths are whole numbers; a point's coordinates may not be.
    #[allow(clippy::cast_possible_truncation)]
    let number = |f: f64| if f.fract() == 0.0 && f.abs() < 1e15 { Some(Number::int(f as i64)) } else { Number::float(f) };
    let items = nums.into_iter().map(|f| number(f).map(Value::Number)).collect::<Option<Vec<_>>>()?;
    Some(Value::Array(Array { items, ..Default::default() }))
}
