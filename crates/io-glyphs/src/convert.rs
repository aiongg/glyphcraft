//! A document read from one `.glyphs` format version, made ready to be written in another.
//!
//! Most values are model fields, which every version writes in its own form. Two kinds are kept as
//! the file had them: hints, and the shapes the model cannot hold yet ([`Shape::Raw`]). Version 2
//! spells a hint's points and node index paths as brace strings where versions 3 and 4 use lists;
//! [`convert`] rewrites them for the version written. Raw shapes keep the syntax of the version
//! they were read from, so they are left out when that syntax differs (into or out of version 2,
//! and version 4's shape groups and node types going to an older version).
//!
//! An instance's weight and width classes are names in version 2 (`weightClass = Bold`) and numbers
//! from version 3 on (`700`); [`convert`] rewrites those the format documents name.
//!
//! A reader keeps a value it did read beside the field too, when the file spells it in a way the
//! writer would not (version 2's `active = 0`, `unicode = 41`, a transform with other spacing).
//! Another version would take that spelling for a key of its own or for something else, so
//! [`convert`] takes it out and the field alone is written.
//!
//! `Color Palettes` takes the later version's form ([`crate::palettes::to_newer`]), and smart-glyph
//! poles left in version 2's user data for their spelling become a field ([`crate::layer::convert_poles`]).
//!
//! Below version 4 a file can state the family name twice, as `familyName` and among its `familyNames`;
//! a version 4 document gets the one its exports have ([`crate::join_family_names`]).
//!
//! What the reader kept without reading it cannot be rewritten: [`convert`] names each such value.

use std::sync::Arc;

use crate::shape::MASK_MODE;
use crate::shape_places;
use glyphcraft_model::{Anchor, Extra, Family, Font, Glyph, Hint, Image, Layer, Shape, ShapeAttrs, StyleClass};
use glyphcraft_plist::{Array, Dict, Number, Str, Value};

/// Version 2's weight classes with the numbers of later versions (`GlyphsFileFormatv2.md`; the
/// numbers are glyphsLib's `WEIGHT_CODES`, Apache-2.0). The first name of a number is written.
/// Names are read by their letters and digits alone, in either case ([`class_name`]).
const WEIGHTS: [(&str, f64); 15] = [
    ("Thin", 100.0),
    ("Hairline", 100.0),
    ("ExtraLight", 200.0),
    ("UltraLight", 200.0),
    ("Light", 300.0),
    ("Regular", 400.0),
    ("Normal", 400.0),
    ("Medium", 500.0),
    ("SemiBold", 600.0),
    ("DemiBold", 600.0),
    ("Bold", 700.0),
    ("ExtraBold", 800.0),
    ("UltraBold", 800.0),
    ("Black", 900.0),
    ("Heavy", 900.0),
];
/// Version 2's width classes, as [`WEIGHTS`].
const WIDTHS: [(&str, f64); 11] = [
    ("Ultra Condensed", 1.0),
    ("Extra Condensed", 2.0),
    ("Condensed", 3.0),
    ("SemiCondensed", 4.0),
    ("Medium (normal)", 5.0),
    ("Medium", 5.0),
    ("Normal", 5.0),
    ("Semi Expanded", 6.0),
    ("Expanded", 7.0),
    ("Extra Expanded", 8.0),
    ("Ultra Expanded", 9.0),
];

/// Prepares `font`, read from a file of format version `from`, for writing in the version its
/// `source.glyphs_version` names (3 when it names none). Returns the lines for the loss report: one
/// for each value the file had that no field holds, and one per kind of value left out.
pub fn convert(font: &mut Font, from: u32) -> Vec<String> {
    let to = font.source.glyphs_version.unwrap_or(3);
    font.source.glyphs_kept_version = None;
    if from == to {
        return Vec::new();
    }
    let mut out = crate::unread::not_read(font, from, to);
    if from >= 4 && font.instances.iter().any(|i| has_entry(&i.extra, |key, _| key == "name")) {
        // It says that a version 4 file has the name under this key and not among the properties.
        for i in Arc::make_mut(&mut font.instances) {
            drop_entries(&mut i.extra, |key, _| key == "name");
        }
    }
    if (from == 2) != (to == 2) {
        out.extend(convert_classes(font, to));
        drop_spellings(font, from);
        if from == 2 {
            out.extend(crate::layer::convert_poles(font));
        }
        out.extend(crate::lenient::convert_unset(font, to));
    }
    if from < to {
        out.extend(crate::palettes::to_newer(font, to));
    }
    if from < 4 && to >= 4 {
        out.extend(crate::join_family_names(font));
    }
    let rule = Rule { hints: (from == 2) != (to == 2), raw: from == 2 || to == 2 || from > to, to };
    let mut hints = 0usize;
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(|l| rule.touches(l))) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for l in g.layers.iter_mut() {
            hints += rule.hints_of(l);
        }
    }
    let gone = if rule.raw { shape_places::arrange(font, |shapes| shape_places::without(shapes, is_raw)) } else { shape_places::Gone::default() };
    if hints > 0 {
        out.push(format!("hints that version {to} has no form for, kept from the version {from} file ({hints})"));
    }
    let kept = if rule.raw { 0 } else { raw_shapes(font) };
    if kept > 0 {
        out.push(format!("shapes kept as the version {from} file wrote them, which version {to} may read as something else ({kept})"));
    }
    if gone.shapes > 0 {
        out.push(format!("shapes kept as the version {from} file wrote them, which version {to} cannot read ({})", gone.shapes));
    }
    out.extend(gone.lines());
    out
}

/// Takes out the spellings of version `from` kept beside the fields they were read into, whether or
/// not the field still has that value.
fn drop_spellings(font: &mut Font, from: u32) {
    let v2 = from == 2;
    if v2 {
        // A master's name stays beside the field where its name parts give the same one.
        // A slot the file has no axis for is in no field, and stays.
        let axes = crate::unread::slots_read(font);
        let slot = |keys: &[&str], key: &str, v: &Value| v.as_num().is_some() && keys.iter().take(axes).any(|k| *k == key);
        for m in Arc::make_mut(&mut font.masters) {
            drop_entries(&mut m.extra, |key, v| {
                (key == "name" && v.as_str().is_some_and(crate::usable_name)) || slot(&crate::v2::MASTER_SLOTS, key, v)
            });
        }
        for i in Arc::make_mut(&mut font.instances) {
            drop_entries(&mut i.extra, |key, v| matches!(key, "active" | "exports") || slot(&crate::v2::INSTANCE_SLOTS, key, v));
        }
    }
    let unicode = |key: &str, v: &Value| key == "unicode" && reads_as_code_points(v, from);
    // Version 2's keys of a component's transform and an anchor's position, as strings of numbers.
    let numbers = |v: &Value, n: usize| v2 && v.as_str().is_some_and(|s| crate::v2::braced_numbers(s, n).is_some());
    let transform = |key: &str, v: &Value| key == "transform" && numbers(v, 6);
    let position = |key: &str, v: &Value| key == "position" && numbers(v, 2);
    let in_side = |shapes: &[Shape], anchors: &[Anchor]| {
        shapes.iter().any(|s| matches!(s, Shape::Component(c) if has_entry(&c.extra, transform)))
            || anchors.iter().any(|a| has_entry(&a.extra, position))
    };
    let in_layer = |l: &Layer| in_side(&l.shapes, &l.anchors) || l.info.background.as_ref().is_some_and(|b| in_side(&b.shapes, &b.anchors));
    let clean = |shapes: &mut [Shape], anchors: &mut [Anchor]| {
        for s in shapes {
            if let Shape::Component(c) = s {
                drop_entries(&mut c.extra, transform);
            }
        }
        for a in anchors {
            drop_entries(&mut a.extra, position);
        }
    };
    let in_glyph = |g: &Glyph| has_entry(&g.extra, unicode) || (v2 && g.layers.iter().any(in_layer));
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| in_glyph(g)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        drop_entries(&mut g.extra, unicode);
        for l in g.layers.iter_mut().filter(|l| in_layer(l)) {
            clean(&mut l.shapes, &mut l.anchors);
            if let Some(b) = l.info.background.as_mut() {
                clean(&mut b.shapes, &mut b.anchors);
            }
        }
    }
}

/// Whether a reader of version `from` takes `v` for a glyph's code points.
pub(crate) fn reads_as_code_points(v: &Value, from: u32) -> bool {
    let read = if from == 2 { crate::v2::hex_code_points } else { crate::code_points };
    read(v).is_some()
}

/// Whether `extra` has a `.glyphs` entry that `is` says yes to.
fn has_entry(extra: &Extra, is: impl Fn(&str, &Value) -> bool) -> bool {
    extra.of(Family::Glyphs).any(|e| is(e.key.as_str(), &e.value))
}

/// Takes the `.glyphs` entries out that `is` says yes to.
fn drop_entries(extra: &mut Extra, is: impl Fn(&str, &Value) -> bool) {
    if has_entry(extra, &is) {
        extra.retain(|e| e.family != Family::Glyphs || !is(e.key.as_str(), &e.value));
    }
}

/// Rewrites the instances' weight and width classes for version `to`. A class without a form
/// there stays as it is, with a line for it.
fn convert_classes(font: &mut Font, to: u32) -> Vec<String> {
    let mut lost = Vec::new();
    for i in Arc::make_mut(&mut font.instances) {
        for (class, table, what) in [(&mut i.weight_class, WEIGHTS.as_slice(), "weight"), (&mut i.width_class, WIDTHS.as_slice(), "width")] {
            let converted = match class.as_ref() {
                Some(StyleClass::Number(n)) if to == 2 => match table.iter().find(|(_, v)| v == n) {
                    Some((name, _)) => StyleClass::Name((*name).to_string()),
                    None => {
                        lost.push(format!("instance `{}`: {what} class {n}, which version 2 has no name for (written as the number)", i.name));
                        continue;
                    }
                },
                Some(StyleClass::Name(name)) if to != 2 => match class_number(name, table) {
                    Some(n) => StyleClass::Number(n),
                    None => {
                        lost.push(format!("instance `{}`: {what} class `{name}`, which has no number in version {to} (written as the name)", i.name));
                        continue;
                    }
                },
                _ => continue,
            };
            *class = Some(converted);
        }
    }
    lost
}

/// The number of a class version 2 names, or states as a number in text.
fn class_number(name: &str, table: &[(&str, f64)]) -> Option<f64> {
    let wanted = class_name(name);
    let named = table.iter().find(|(known, _)| class_name(known) == wanted).map(|(_, n)| *n);
    named.or_else(|| name.trim().parse::<u16>().ok().map(f64::from))
}

/// A class name as it is compared: sources differ in spaces and capitals (`Semi Bold`, `semibold`).
fn class_name(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// Keeps what each mask does when a document of version `from` is written as version `to`.
/// `mask` 2 intersects in version 4 and subtracts before it, so an intersecting mask going below
/// version 4 gets the native mode entry ([`MASK_MODE`]), which [`crate::info_losses`] reports and
/// which keeps the mask intersecting in the document; going to version 4, `mask` is set to the
/// value that says what the mask does.
pub fn keep_mask_modes(font: &mut Font, from: u32, to: u32) {
    for i in 0..font.glyphs.len() {
        let changes = |l: &Layer| {
            let bg = l.info.background.as_ref();
            l.shapes.iter().chain(bg.into_iter().flat_map(|b| b.shapes.iter())).any(|s| mask_change(s, from, to).is_some())
        };
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(changes)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for l in g.layers.iter_mut() {
            keep_layer_mask_modes(l, from, to);
        }
    }
}

/// [`keep_mask_modes`] for a layer that goes from a document of version `from` into one of version
/// `to`.
pub fn keep_layer_mask_modes(l: &mut Layer, from: u32, to: u32) {
    // A layer without a mask to change is not written to: its shapes may be shared.
    let bg = l.info.background.as_ref().is_some_and(|b| b.shapes.iter().any(|s| mask_change(s, from, to).is_some()));
    let bg = if bg { l.info.background.as_mut() } else { None };
    for s in l.shapes.iter_mut().chain(bg.into_iter().flat_map(|b| b.shapes.iter_mut())) {
        let Some(change) = mask_change(s, from, to) else { continue };
        match s {
            Shape::Path(p) => change.apply(&mut p.info.attrs),
            Shape::Component(c) => change.apply(&mut c.info.attrs),
            Shape::Image(_) | Shape::Raw(_) => {}
        }
    }
}

/// [`keep_mask_modes`] for the attributes of one shape.
pub fn keep_attrs_mask_mode(attrs: &mut ShapeAttrs, from: u32, to: u32) {
    if let Some(change) = attrs_mask_change(attrs, from, to) {
        change.apply(attrs);
    }
}

/// What [`keep_mask_modes`] does to one mask.
#[derive(Clone, Copy)]
enum MaskChange {
    /// Below version 4: add the native mode entry.
    Name,
    /// Version 4: store this `mask` value.
    Store(u8),
}

impl MaskChange {
    fn apply(self, attrs: &mut ShapeAttrs) {
        match self {
            MaskChange::Name => attrs.extra.insert(Family::Native, MASK_MODE, Value::String(Str::new("intersect"))),
            MaskChange::Store(code) => attrs.mask = Some(code),
        }
    }
}

fn mask_change(s: &Shape, from: u32, to: u32) -> Option<MaskChange> {
    let a = match s {
        Shape::Path(p) => &p.info.attrs,
        Shape::Component(c) => &c.info.attrs,
        Shape::Image(_) | Shape::Raw(_) => return None,
    };
    attrs_mask_change(a, from, to)
}

fn attrs_mask_change(a: &ShapeAttrs, from: u32, to: u32) -> Option<MaskChange> {
    let code = a.mask.filter(|m| *m != 0)?;
    let named = a.extra.get(Family::Native, MASK_MODE).and_then(Value::as_str);
    let intersects = match named {
        Some("intersect") => true,
        Some("subtract") => false,
        _ => code == 2 && from >= 4,
    };
    if to >= 4 {
        (intersects != (code == 2)).then_some(MaskChange::Store(if intersects { 2 } else { 1 }))
    } else {
        (intersects && named != Some("intersect")).then_some(MaskChange::Name)
    }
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
            let (m, d) = image_of_shapes(&l.shapes, &mut l.info.image);
            moved += m;
            dropped += d;
            if let Some(b) = l.info.background.as_mut() {
                let (m, d) = image_of_shapes(&b.shapes, &mut b.image);
                moved += m;
                dropped += d;
            }
        }
    }
    if moved + dropped == 0 {
        return Vec::new();
    }
    let gone = shape_places::arrange(font, |shapes| shape_places::without(shapes, |s| matches!(s, Shape::Image(_))));
    let mut out = Vec::new();
    if moved > 0 {
        out.push(format!("images among the shapes, written as the layer image, which reads back as a layer image and not as a shape ({moved})"));
    }
    if dropped > 0 {
        out.push(format!("images among the shapes beyond the one the layer image holds, left out ({dropped})"));
    }
    out.extend(gone.lines());
    out
}

fn has_image_shape(l: &Layer) -> bool {
    let bg = l.info.background.as_ref();
    l.shapes.iter().chain(bg.into_iter().flat_map(|b| b.shapes.iter())).any(|s| matches!(s, Shape::Image(_)))
}

/// Puts the first image shape into `slot` when that is empty; how many go there and how many are
/// left out.
fn image_of_shapes(shapes: &[Shape], slot: &mut Option<Image>) -> (usize, usize) {
    let mut images = shapes.iter().filter_map(|s| if let Shape::Image(i) = s { Some(i) } else { None });
    let moved = if slot.is_none()
        && let Some(first) = images.next()
    {
        *slot = Some((**first).clone());
        1
    } else {
        0
    };
    (moved, images.count())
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
        let mut hints = l.info.hints.iter().chain(bg.into_iter().flat_map(|b| b.hints.iter()));
        self.hints && hints.any(|h| h.family == Family::Glyphs)
    }

    /// Converts the hints of the layer and its background; how many have no form and were left out.
    fn hints_of(&self, l: &mut Layer) -> usize {
        let hints = self.hints_in(&mut l.info.hints);
        hints.saturating_add(l.info.background.as_mut().map_or(0, |b| self.hints_in(&mut b.hints)))
    }

    /// A hint in the version's form. Its `settings`, a dictionary in every version, stay as they are.
    fn hint(&self, v: &Value) -> Option<Value> {
        let mut d = v.as_dict()?.clone();
        let settings = d.entries.iter().position(|(k, _)| k.as_str() == "settings").and_then(|at| d.remove_at(at));
        let mut out = crate::layer::hint_from_ufo(&neutral(&d)?, self.to)?;
        if let Value::Dict(h) = &mut out {
            if self.to == 2 {
                brace_sides(h);
            }
            if let Some((key, value)) = settings {
                let at = h.entries.iter().position(|(k, _)| k.as_str() > key.as_str()).unwrap_or(h.entries.len());
                h.insert_at(at, key, value);
            }
        }
        Some(out)
    }

    fn hints_in(&self, hints: &mut Vec<Hint>) -> usize {
        let before = hints.len();
        hints.retain_mut(|h| {
            if h.family != Family::Glyphs {
                return true;
            }
            match self.hint(&h.value) {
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

/// How many shapes are kept as their file wrote them.
fn raw_shapes(font: &Font) -> usize {
    let layers = font.glyphs.iter().flat_map(|g| g.layers.iter());
    layers.flat_map(|l| l.shapes.iter().chain(l.info.background.iter().flat_map(|b| b.shapes.iter()))).filter(|s| is_raw(s)).count()
}

fn is_raw(s: &Shape) -> bool {
    matches!(s, Shape::Raw(r) if r.family == Family::Glyphs)
}

/// A `.glyphs` hint of any version in the form glyphsLib gives it in a UFO, which
/// [`crate::layer::hint_from_ufo`] writes in each version's form: `horizontal` a boolean, points
/// and node index paths lists, a side bearing (`origin = lsb`, in version 2 `"{lsb}"`) a list of
/// its one name.
fn neutral(d: &Dict) -> Option<Value> {
    let mut out = Dict::new();
    for (k, x) in &d.entries {
        let key = k.as_str();
        let item = match (key, x) {
            ("horizontal", Value::Number(n)) => Value::Bool(n.value().as_f64() != 0.0),
            ("horizontal", Value::String(_)) if crate::is_one(x) || crate::is_zero(x) => Value::Bool(crate::is_one(x)),
            ("target", Value::String(t)) if matches!(t.as_str(), "up" | "down") => x.clone(),
            ("origin" | "other1" | "other2" | "target" | "place" | "scale", Value::String(t)) => match braced(t.as_str()) {
                Some(list) => list,
                None if key != "place" && key != "scale" => {
                    let side = SIDES.iter().find(|(_, braced)| *braced == t.as_str()).map_or(t.as_str(), |(side, _)| *side);
                    Value::Array(Array { items: vec![Value::String(Str::new(side))], ..Default::default() })
                }
                None => return None,
            },
            _ => x.clone(),
        };
        out.entries.push((k.clone(), item));
    }
    Some(Value::Dict(out))
}

/// The side bearings a hint may name, with version 2's spelling (`GlyphsFileFormatv2.md`).
static SIDES: [(&str, &str); 2] = [("lsb", "{lsb}"), ("rsb", "{rsb}")];

/// Spells the side bearings a hint names as version 2 does.
fn brace_sides(hint: &mut Dict) {
    for (_, v) in hint.entries.iter_mut().filter(|(k, _)| matches!(k.as_str(), "origin" | "other1" | "other2" | "target")) {
        let braced = v.as_str().and_then(|s| SIDES.iter().find(|(side, _)| *side == s)).map(|(_, braced)| *braced);
        if let Some(braced) = braced {
            *v = Value::String(Str::new(braced));
        }
    }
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
