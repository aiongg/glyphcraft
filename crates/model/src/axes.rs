//! User coordinates by the reference's rules: where a master or an instance sits on an axis in
//! user space, an axis's user-to-design map and range when the source states neither, and the
//! origin master.
//!
//! The map is the font's `Axis Mappings` parameter (`{tag: {user: design}}`), as in the
//! reference's format. Without it, the map comes from the masters' `Axis Location` parameters, or
//! from the instances' weight and width classes.
//!
//! Ported from glyphsLib 6.17.2 (Apache-2.0): `builder/axes.py` (`AxisDefinition.get_user_loc`,
//! `to_designspace_axes`, `_choose_instance_or_master_mapping`, `_extend_to_masters`,
//! `_trim_to_masters`, `get_regular_master`, `find_base_style`) and the weight and width
//! tables of `classes.py` and `builder/constants.py`. [`piecewise_linear_map`] ports fontTools'
//! `varLib.models.piecewiseLinearMap` (MIT). Where these rules differ from glyphsLib, the
//! function says so.

use std::sync::Arc;

use glyphcraft_plist::{Num, Value};

use crate::{Axis, AxisRange, Family, Font, Instance, Master, Params, PerAxis, StyleClass};

/// The font parameter that holds the user-to-design map of every axis.
pub const AXIS_MAPPINGS: &str = "Axis Mappings";
/// A location the font is interpolated at as if a master were there.
pub const VIRTUAL_MASTER: &str = "Virtual Master";
/// The master or instance parameter that gives its user coordinates by axis name.
pub const AXIS_LOCATION: &str = "Axis Location";
/// The font parameter naming the origin master by id.
pub const ORIGIN: &str = "Variable Font Origin";
/// Most points one axis mapping may have, in a parameter or in an opened font's `avar` map.
pub const MAX_MAPPING_POINTS: usize = 256;
/// Coordinates closer than this are one place: a document writes user values with six decimals.
const SAME_PLACE: f64 = 0.001;
/// The older name of [`ORIGIN`], which names the master by name.
pub const ORIGIN_BY_NAME: &str = "Variation Font Origin";
/// The key of the font's `extra` (designspace family) with the id of the default source the document
/// had when it was read.
pub const DEFAULT_SOURCE: &str = "defaultSource";
/// The key of the font's `extra` (designspace family) that says the reader named that source in an
/// [`ORIGIN`] parameter, so a font without one had it taken out.
pub const ORIGIN_READ: &str = "originRead";

/// The reference's weight names and the user value of each.
const WEIGHT_CODES: &[(&str, f64)] = &[
    ("Thin", 100.0),
    ("ExtraLight", 200.0),
    ("UltraLight", 200.0),
    ("Light", 300.0),
    ("Normal", 400.0),
    ("Regular", 400.0),
    ("Medium", 500.0),
    ("DemiBold", 600.0),
    ("SemiBold", 600.0),
    ("Bold", 700.0),
    ("UltraBold", 800.0),
    ("ExtraBold", 800.0),
    ("Black", 900.0),
    ("Heavy", 900.0),
];

/// The reference's width names and the OS/2 width class of each.
const WIDTH_CODES: &[(&str, u8)] = &[
    ("Ultra Condensed", 1),
    ("Extra Condensed", 2),
    ("Condensed", 3),
    ("SemiCondensed", 4),
    ("Medium (normal)", 5),
    ("Semi Expanded", 6),
    ("Expanded", 7),
    ("Extra Expanded", 8),
    ("Ultra Expanded", 9),
];

/// The user value (percent of the normal width) of OS/2 width classes 1 to 9.
const WIDTH_CLASS_VALUES: [f64; 9] = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];

/// A code from a table by name, also with the name's spaces removed (some sources write
/// `Semi Condensed`).
fn code<T: Copy>(table: &[(&str, T)], name: &str) -> Option<T> {
    let find = |n: &str| table.iter().find(|(k, _)| *k == n).map(|(_, v)| *v);
    find(name).or_else(|| find(&name.split_whitespace().collect::<String>()))
}

/// The user value of OS/2 width class `class` (1 to 9).
pub fn width_class_value(class: f64) -> Option<f64> {
    if class.fract() != 0.0 || !(1.0..=9.0).contains(&class) {
        return None;
    }
    // 1 to 9, checked above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let i = class as usize - 1;
    WIDTH_CLASS_VALUES.get(i).copied()
}

/// A number from a parameter value that may be written as text (`"600"`).
fn number_of(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(n) => n.value().as_f64(),
        Value::String(s) => s.as_str().trim().parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// The user value an OS/2 class stands for on a weight (`wght`: the class) or width (`wdth`: the
/// percentage) axis.
fn class_value(tag: &str, class: f64) -> Option<f64> {
    match tag {
        "wght" => Some(class.trunc()),
        "wdth" => width_class_value(class.trunc()),
        _ => None,
    }
}

/// The user value a weight or width name or number of a master or instance stands for.
pub(crate) fn style_value(tag: &str, class: &StyleClass) -> Option<f64> {
    match (tag, class) {
        ("wght", StyleClass::Name(n)) => code(WEIGHT_CODES, n),
        ("wdth", StyleClass::Name(n)) => code(WIDTH_CODES, n).and_then(|c| width_class_value(f64::from(c))),
        // glyphsLib takes a whole number as the value itself.
        (_, StyleClass::Number(n)) if n.fract() == 0.0 && n.is_finite() => class_value(tag, *n),
        _ => None,
    }
}

/// The design coordinate of a location on axis `i`; a location shorter than the axes has the
/// reference's defaults (100 on the first two axes, 0 on the others).
pub fn design_value(location: &[f64], i: usize) -> f64 {
    location.get(i).copied().filter(|v| v.is_finite()).unwrap_or(if i < 2 { 100.0 } else { 0.0 })
}

/// Whether two coordinates are the same, to the rounding of a computed location.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs()))
}

/// The default of a discrete axis (one with `values`), in user coordinates.
pub fn discrete_default(axis: &Axis) -> f64 {
    axis.range.map(|r| r.default).or_else(|| axis.values.first().copied()).unwrap_or(0.0)
}

/// Whether two design locations (parallel to [`Font::axes`]) are at the same value of every
/// discrete axis; a location that does not reach one is at its default.
pub fn same_discrete_values(font: &Font, a: &[f64], b: &[f64]) -> bool {
    font.axes.iter().enumerate().filter(|(_, axis)| !axis.values.is_empty()).all(|(i, axis)| {
        let value = |l: &[f64]| l.get(i).copied().unwrap_or_else(|| mapping(font, i).to_design(discrete_default(axis)));
        same(value(a), value(b))
    })
}

/// Whether two design locations (parallel to [`Font::axes`]) are at the same place on every axis
/// that is not discrete.
pub fn same_continuous_values(font: &Font, a: &[f64], b: &[f64]) -> bool {
    font.axes.iter().enumerate().filter(|(_, axis)| axis.values.is_empty()).all(|(i, _)| same(design_value(a, i), design_value(b, i)))
}

/// The `Location` an `Axis Location` parameter gives for the axis called `name`.
fn axis_location(params: &Params, name: &str) -> Option<f64> {
    let list = params.get(AXIS_LOCATION)?.as_array()?;
    let entry = list.items.iter().filter_map(Value::as_dict).find(|d| d.get("Axis").and_then(Value::as_str) == Some(name))?;
    entry.get("Location").and_then(number_of)
}

/// Where a master or an instance sits on axis `i` in user coordinates (glyphsLib's
/// `get_user_loc`): on a weight axis 400, on others the design coordinate; then the weight or
/// width name (`class`, absent meaning `Regular` or `Medium (normal)`), then the `weightClass`
/// or `widthClass` parameter, then the `Axis Location` parameter, each overriding the last.
fn user_value(font: &Font, i: usize, location: &PerAxis<f64>, class: Option<&StyleClass>, default_class: &str, params: &Params) -> f64 {
    let Some(axis) = font.axes.get(i) else { return location.design(&font.axes, i) };
    let tag = axis.tag.as_str();
    let mut user = if tag == "wght" { 400.0 } else { location.design(&font.axes, i) };
    if tag == "wght" || tag == "wdth" {
        let named = StyleClass::Name(default_class.to_string());
        if let Some(v) = style_value(tag, class.unwrap_or(&named)) {
            user = v;
        }
        let param = if tag == "wght" { "weightClass" } else { "widthClass" };
        if let Some(v) = params.get(param).and_then(number_of).and_then(|c| class_value(tag, c)) {
            user = v;
        }
    }
    axis_location(params, &axis.name).unwrap_or(user)
}

/// Where a master sits on axis `i` in user coordinates. Its weight and width are its name parts.
pub fn master_user_value(font: &Font, i: usize, m: &Master) -> f64 {
    let tag = font.axes.get(i).map_or("", |a| a.tag.as_str());
    let part = if tag == "wght" { m.name_parts.weight.as_ref() } else { m.name_parts.width.as_ref() };
    let class = part.map(|p| StyleClass::Name(p.clone()));
    user_value(font, i, &m.location, class.as_ref(), "Regular", &m.params)
}

/// Where an instance sits on axis `i` in user coordinates.
pub fn instance_user_value(font: &Font, i: usize, inst: &Instance) -> f64 {
    let tag = font.axes.get(i).map_or("", |a| a.tag.as_str());
    let (class, default) = if tag == "wght" { (inst.weight_class.as_ref(), "Regular") } else { (inst.width_class.as_ref(), "Medium (normal)") };
    user_value(font, i, &inst.location, class, default, &inst.params)
}

/// The user value on axis `i` that a master's or an instance's own name or numbers state: its weight or width
/// (`class`), the parameter for it, or an `Axis Location`. `None` where they state none and [`master_user_value`] and
/// [`instance_user_value`] fall back on the design coordinate or the normal weight or width.
fn stated_value(font: &Font, i: usize, location: &PerAxis<f64>, class: Option<&StyleClass>, params: &Params) -> Option<f64> {
    let axis = font.axes.get(i)?;
    let (tag, param) = (axis.tag.as_str(), if axis.tag == "wght" { "weightClass" } else { "widthClass" });
    let named = class.and_then(|c| style_value(tag, c)).is_some();
    let numbered = matches!(tag, "wght" | "wdth") && params.get(param).and_then(number_of).and_then(|c| class_value(tag, c)).is_some();
    let located = axis_location(params, &axis.name).is_some();
    let value = (named || numbered || located).then(|| user_value(font, i, location, class, "", params))?;
    value.is_finite().then_some(value)
}

/// The user value a master states for itself on axis `i`, by its weight or width, their parameters or its `Axis Location`.
pub fn master_stated_value(font: &Font, i: usize, m: &Master) -> Option<f64> {
    let tag = font.axes.get(i)?.tag.as_str();
    let part = if tag == "wght" { m.name_parts.weight.as_ref() } else { m.name_parts.width.as_ref() };
    let class = part.map(|p| StyleClass::Name(p.clone()));
    stated_value(font, i, &m.location, class.as_ref(), &m.params)
}

/// The same of an instance.
pub fn instance_stated_value(font: &Font, i: usize, inst: &Instance) -> Option<f64> {
    let class = if font.axes.get(i)?.tag == "wght" { inst.weight_class.as_ref() } else { inst.width_class.as_ref() };
    stated_value(font, i, &inst.location, class, &inst.params)
}

/// An instance's weight (`wght`: the value an OS/2 weight class holds) or width (`wdth`: percent
/// of the normal width) from its Weight Class or Width Class (absent meaning `Regular` or
/// `Medium (normal)`), then its `weightClass` or `widthClass` parameter, as the handbook says the
/// classes reach the `OS/2` table. A static export of a font with an axis of that tag takes the
/// instance's location on the axis instead.
pub fn instance_class_value(inst: &Instance, tag: &str) -> f64 {
    let (class, default_name, default) =
        if tag == "wght" { (inst.weight_class.as_ref(), "Regular", 400.0) } else { (inst.width_class.as_ref(), "Medium (normal)", 100.0) };
    let named = StyleClass::Name(default_name.to_string());
    let mut value = style_value(tag, class.unwrap_or(&named)).unwrap_or(default);
    let param = if tag == "wght" { "weightClass" } else { "widthClass" };
    if let Some(v) = inst.params.get(param).and_then(number_of).and_then(|c| class_value(tag, c)) {
        value = v;
    }
    value
}

/// The words every master name shares, in the first master's order (glyphsLib's
/// `find_base_style`).
fn base_style(names: &[&str]) -> String {
    let Some(first) = names.first() else { return String::new() };
    let mut base: Vec<&str> = first.split_whitespace().collect();
    for name in names {
        base = name.split_whitespace().filter(|w| base.contains(w)).collect();
    }
    base.join(" ")
}

/// The master the origin parameters name: `Variable Font Origin` by id (or by name, as the variable
/// font export reads it too), else, in a font without that one, the older `Variation Font Origin`
/// by name.
pub fn named_origin(font: &Font) -> Option<&Master> {
    let masters = font.masters.as_slice();
    let by_name = |n: &str| masters.iter().find(|m| m.name == n);
    match font.info.params.get(ORIGIN) {
        Some(id) => id.as_str().and_then(|id| masters.iter().find(|m| m.id == id).or_else(|| by_name(id))),
        None => font.info.params.get(ORIGIN_BY_NAME).and_then(Value::as_str).and_then(by_name),
    }
}

/// The master whose source is the default one of the font's designspace: the one the origin
/// parameters name, else the default source of the document that was read, else the origin. An
/// [`ORIGIN`] parameter that was read and taken out since takes the document's default source with
/// it.
pub fn default_source(font: &Font) -> Option<&Master> {
    let read = |key: &str| font.extra.get(Family::Designspace, key);
    let cleared = read(ORIGIN_READ).is_some() && font.info.params.get(ORIGIN).is_none();
    let stated = || read(DEFAULT_SOURCE).filter(|_| !cleared).and_then(Value::as_str);
    named_origin(font).or_else(|| stated().and_then(|id| font.masters.iter().find(|m| m.id == id))).or_else(|| origin(font))
}

/// The default master: the one the origin parameters name ([`named_origin`]), else the first. A variable font is built from
/// it and it stands at every axis's default. Whoever asks for the default master asks here; `None` only without masters.
pub fn origin(font: &Font) -> Option<&Master> {
    named_origin(font).or_else(|| font.masters.first())
}

/// The master glyphsLib and fontc build a `.glyphs` source from when no parameter names one, which can be another than
/// [`origin`]: the one named by the words all master names share (`Regular` when none), else one with that name once
/// `Regular` is left out of it, else the first. For exchanging files with them and comparing with their fonts.
pub fn origin_without_parameter(font: &Font) -> Option<&Master> {
    let masters = font.masters.as_slice();
    let names: Vec<&str> = masters.iter().map(|m| font.master_name(m)).collect();
    let base = base_style(&names);
    let base = if base.is_empty() { "Regular".to_string() } else { base };
    let at = names
        .iter()
        .position(|n| *n == base)
        .or_else(|| names.iter().position(|n| n.split(' ').filter(|w| *w != "Regular").collect::<Vec<_>>().join(" ") == base))
        .unwrap_or(0);
    masters.get(at)
}

/// The master glyphsLib and fontc build a `.glyphs` source from: the named one, else [`origin_without_parameter`].
pub fn reference_origin(font: &Font) -> Option<&Master> {
    named_origin(font).or_else(|| origin_without_parameter(font))
}

/// fontTools' `piecewiseLinearMap`: `v` through the `(input, output)` points, interpolated
/// between them and shifted by the nearest end's offset outside them. So the result rises with `v`
/// beyond the points even where the points fall.
pub fn piecewise_linear_map(v: f64, pairs: &[(f64, f64)]) -> f64 {
    if let Some((_, out)) = pairs.iter().find(|(k, _)| *k == v) {
        return *out;
    }
    let (Some(lo), Some(hi)) = (pairs.iter().min_by(|a, b| a.0.total_cmp(&b.0)).copied(), pairs.iter().max_by(|a, b| a.0.total_cmp(&b.0)).copied())
    else {
        return v;
    };
    if v < lo.0 {
        return v + lo.1 - lo.0;
    }
    if v > hi.0 {
        return v + hi.1 - hi.0;
    }
    let below = pairs.iter().filter(|(k, _)| *k < v).max_by(|a, b| a.0.total_cmp(&b.0));
    let above = pairs.iter().filter(|(k, _)| *k > v).min_by(|a, b| a.0.total_cmp(&b.0));
    match (below, above) {
        (Some((a, va)), Some((b, vb))) if b != a => va + (vb - va) * (v - a) / (b - a),
        _ => v,
    }
}

/// `pairs` as a dictionary keyed by the first value, later pairs replacing earlier ones with the
/// same key but keeping its place, then sorted by key (Python's `sorted(dict.items())`).
/// Pairs that are not finite are left out.
fn as_sorted_map(pairs: impl IntoIterator<Item = (f64, f64)>) -> Vec<(f64, f64)> {
    let mut all: Vec<(f64, f64)> = pairs.into_iter().filter(|(k, v)| k.is_finite() && v.is_finite()).collect();
    // A stable sort keeps equal keys in input order: the first gives the key, the last the value.
    // Adding 0 turns −0 into 0, so the two sort as one key.
    all.sort_by(|a, b| (a.0 + 0.0).total_cmp(&(b.0 + 0.0)));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(all.len());
    for (k, v) in all {
        match out.last_mut() {
            // −0 and 0 are one key, as in a dictionary.
            Some(slot) if slot.0 == k => slot.1 = v,
            _ => out.push((k, v)),
        }
    }
    out
}

/// `pairs` (`(user, design)`, sorted by user value) to be read backwards by [`piecewise_linear_map`]:
/// `(design, user)`, sorted by design value. Every user value of a design value is kept, in the order
/// of the map, so the values on each side of a flat piece run from its own end, and the first answers
/// for that design value (fontTools' `AxisDescriptor.map_backward`, fontdrasil's `PiecewiseLinearMap::reverse`).
/// That is the lowest user value where the design values rise with the user values, and the highest where they
/// fall. fontTools takes the lowest there too, and so runs the values beside the flat piece from its far end.
/// Pairs that are not finite are left out.
fn read_backwards(pairs: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = pairs.iter().map(|(u, d)| (*d, *u)).filter(|(d, u)| d.is_finite() && u.is_finite()).collect();
    if out.first().zip(out.last()).is_some_and(|(first, last)| last.0 < first.0) {
        out.reverse();
    }
    out.sort_by(|a, b| (a.0 + 0.0).total_cmp(&(b.0 + 0.0)));
    out
}

/// The `(user, design)` pairs the `Axis Mappings` parameter gives for the axis tagged `tag`,
/// sorted by user value; `None` when the parameter has no entry for it.
pub fn mapping_parameter(font: &Font, tag: &str) -> Option<Vec<(f64, f64)>> {
    let d = font.info.params.get(AXIS_MAPPINGS)?.as_dict()?.get(tag)?.as_dict()?;
    let pairs = d.entries.iter().filter_map(|(k, v)| Some((k.as_str().trim().parse::<f64>().ok()?, number_of(v)?)));
    Some(as_sorted_map(pairs))
}

/// The user-to-design map of an axis and its default in user coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    /// `(user, design)`, sorted by user value; never empty.
    pairs: Vec<(f64, f64)>,
    /// `pairs` as [`read_backwards`] gives them.
    inverse: Vec<(f64, f64)>,
    pub default: f64,
    /// The instances state user values the map does not give back: it was not made from all of
    /// them ([`instance_axis_value`] takes theirs).
    unmapped: bool,
}

impl Mapping {
    /// The map of `pairs` (`(user, design)`, sorted by user value) with user default `default`.
    pub fn new(pairs: Vec<(f64, f64)>, default: f64) -> Mapping {
        let inverse = read_backwards(&pairs);
        Mapping { pairs, inverse, default, unmapped: false }
    }

    /// The `(user, design)` points, sorted by user value.
    pub fn pairs(&self) -> &[(f64, f64)] {
        &self.pairs
    }

    /// The `(user, design)` points, taken out of the map.
    pub fn into_pairs(self) -> Vec<(f64, f64)> {
        self.pairs
    }

    pub fn is_identity(&self) -> bool {
        self.pairs.iter().all(|(u, d)| u == d)
    }

    pub fn minimum(&self) -> f64 {
        self.pairs.first().map_or(self.default, |p| p.0)
    }

    pub fn maximum(&self) -> f64 {
        self.pairs.last().map_or(self.default, |p| p.0)
    }

    /// The design value of a user value.
    pub fn to_design(&self, user: f64) -> f64 {
        piecewise_linear_map(user, &self.pairs)
    }

    /// Whether the design values fall as the user values rise.
    pub fn falls(&self) -> bool {
        self.pairs.first().zip(self.pairs.last()).is_some_and(|(first, last)| last.1 < first.1)
    }

    /// The lowest and the highest user value of a design value: two where the map is flat there. Beyond the points they
    /// go on away from the map, also where it falls ([`Mapping::to_user`] turns back there).
    pub fn user_ends(&self, design: f64) -> (f64, f64) {
        let user = if self.falls() { stated_user_value(self, design) } else { self.to_user(design) };
        let there = self.pairs.iter().filter(|(_, d)| same(*d, design)).map(|(u, _)| *u);
        there.fold((user, user), |(lowest, highest), u| (lowest.min(u), highest.max(u)))
    }

    /// The user value of a design value. Of several that share it, the lowest where the map rises, as in fontc's and
    /// fontmake's variable fonts, and the highest where it falls ([`read_backwards`]).
    pub fn to_user(&self, design: f64) -> f64 {
        piecewise_linear_map(design, &self.inverse)
    }
}

/// Whether every master has an `Axis Location` parameter, so that the masters' user coordinates
/// make the map.
pub fn uses_axis_locations(font: &Font) -> bool {
    !font.axes.is_empty()
        && font.masters.iter().all(|m| m.params.get(AXIS_LOCATION).is_some_and(|v| v.as_array().is_some_and(|a| !a.items.is_empty())))
}

/// The points `(user, design)` that the `Axis Location`s of the masters and the exported instances give axis `i`, where every
/// master has one.
fn stated_points(font: &Font, i: usize) -> Option<Vec<(f64, f64)>> {
    let axis = font.axes.get(i).filter(|_| uses_axis_locations(font))?;
    let masters = font.masters.iter().map(|m| (master_user_value(font, i, m), m.location.design(&font.axes, i)));
    let instances = active_instances(font).filter_map(|inst| Some((axis_location(&inst.params, &axis.name)?, inst.location.design(&font.axes, i))));
    Some(as_sorted_map(masters.chain(instances)))
}

/// The points `(user, design)` that the exported instances give axis `i` by their weights and widths.
fn instance_points(font: &Font, i: usize) -> Vec<(f64, f64)> {
    as_sorted_map(active_instances(font).map(|inst| (instance_user_value(font, i, inst), inst.location.design(&font.axes, i))))
}

/// The map that `Axis Location`s make of axis `i`, to place a new master by: also with the instances that lie beyond the masters,
/// which [`mapping`] cuts off. One point shows no scale, so there the instances do. `None` where something else makes the map.
///
/// The map stays as long as every master has an `Axis Location`, the new one included.
pub fn location_map(font: &Font, i: usize) -> Option<Mapping> {
    let axis = font.axes.get(i)?;
    if mapping_parameter(font, &axis.tag).is_some_and(|pairs| !pairs.is_empty()) {
        return None;
    }
    let mut points = stated_points(font, i)?;
    if points.len() < 2 {
        let instances = instance_points(font, i);
        if instances.len() > 1 {
            points = instances;
        }
    }
    let default = points.first()?.0;
    Some(Mapping::new(points, default))
}

/// The static instances that are exported.
fn active_instances(font: &Font) -> impl Iterator<Item = &Instance> {
    font.instances.iter().filter(|i| i.exports && i.kind.as_deref() != Some("variable"))
}

/// `v` as `fvar` stores it, in 16.16 (fontTools' `floatToFixedToFloat`).
fn fixed(v: f64) -> f64 {
    (v * 65_536.0 + 0.5).floor() / 65_536.0
}

/// The user value `pairs` interpolates to at `design`, as `fvar` stores it.
fn interpolated_user(pairs: &[(f64, f64)], design: f64) -> f64 {
    fixed(piecewise_linear_map(design, &read_backwards(pairs)))
}

/// The lowest and the highest of `values`.
fn ends(mut values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    let first = values.next()?;
    Some(values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
}

fn has_design(pairs: &[(f64, f64)], design: f64) -> bool {
    pairs.iter().any(|(_, d)| *d == design)
}

/// The instances' map `pairs` with its end segments drawn out to the outermost masters, at the
/// design values `first` and `last`, whether the map rises or falls. `None` when that would be no
/// sensible guess: the map has one point, none of its points is within the masters, the segment
/// on a master's side is flat, or the user value would be outside what the axis may hold (weights
/// from 1 to 1,000, widths above 0).
fn extended_to_masters(tag: &str, pairs: &[(f64, f64)], first: f64, last: f64) -> Option<Vec<(f64, f64)>> {
    let mut points: Vec<(f64, f64)> = pairs.iter().map(|(u, d)| (*d, *u)).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let ([low0, low1, ..], [.., high0, high1]) = (points.as_slice(), points.as_slice()) else { return None };
    if !points.iter().any(|(d, _)| (first..=last).contains(d)) {
        return None;
    }
    let mut out = pairs.to_vec();
    for design in [first, last] {
        let ((d0, u0), (d1, u1)) = if design < low0.0 {
            (*low0, *low1)
        } else if design > high1.0 {
            (*high0, *high1)
        } else {
            continue;
        };
        if d0 == d1 || u0 == u1 {
            return None;
        }
        let user = fixed(u0 + (design - d0) * (u1 - u0) / (d1 - d0));
        let valid = match tag {
            "wght" => (1.0..=1000.0).contains(&user),
            "wdth" => user > 0.0,
            _ => user.is_finite(),
        };
        if !valid {
            return None;
        }
        out.push((user, design));
    }
    Some(as_sorted_map(out))
}

/// `pairs` without the points beyond the outermost masters, at the design values `first` and
/// `last`: the axis spans the masters only, and an instance beyond them is extrapolated. An
/// outermost master between two points gets the user value it interpolates to.
fn trimmed_to_masters(pairs: &[(f64, f64)], first: f64, last: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = pairs.iter().copied().filter(|(_, d)| (first..=last).contains(d)).collect();
    if out.len() == pairs.len() {
        return out;
    }
    for design in [first, last] {
        if !has_design(&out, design) {
            out.push((interpolated_user(pairs, design), design));
        }
    }
    as_sorted_map(out)
}

/// The map of an axis without `Axis Location`s, and whether the instances state user values it
/// does not give back: the instances' map where it is not the identity and reaches every master,
/// or can be drawn out to them, cut to the masters and with a point at the origin (`regular`);
/// else the masters' design values as their user values.
fn from_instances_or_masters(tag: &str, instances: &[(f64, f64)], masters: &[f64], regular: f64) -> (Vec<(f64, f64)>, bool) {
    let by_masters = || as_sorted_map(masters.iter().map(|d| (*d, *d)));
    let (Some((first, last)), Some((low, high))) = (ends(masters.iter().copied()), ends(instances.iter().map(|p| p.1))) else {
        return (by_masters(), false);
    };
    if instances.iter().all(|(u, d)| u == d) {
        return (by_masters(), low < first || high > last);
    }
    let spanning = if low <= first && last <= high { Some(instances.to_vec()) } else { extended_to_masters(tag, instances, first, last) };
    let Some(spanning) = spanning else { return (by_masters(), true) };
    let mut pairs = trimmed_to_masters(&spanning, first, last);
    let unmapped = pairs != spanning;
    if !has_design(&pairs, regular) {
        pairs.push((interpolated_user(&pairs, regular), regular));
        pairs = as_sorted_map(pairs);
    }
    (pairs, unmapped)
}

/// The map and user default of axis `i` by glyphsLib's `to_designspace_axes`: from the `Axis
/// Mappings` parameter; else, when every master has an `Axis Location`, from the masters' user
/// coordinates and the instances' `Axis Location`s; else from the exported instances' user
/// coordinates; else the masters' design coordinates as their user coordinates. Of two masters
/// or instances at one user value the last one counts. The default is the origin master's user
/// coordinate.
///
/// Only an `Axis Mappings` parameter reaches beyond the masters. The other maps are cut to them,
/// and a map from instances that do not reach every master is drawn out to them, or left out
/// where that would be no sensible guess ([`extended_to_masters`]), as fontc does too.
///
/// Unlike glyphsLib, an axis the `Axis Mappings` parameter leaves out gets the next rule's map
/// (glyphsLib leaves the axis out of the designspace).
///
/// When the map is the identity, the font's `Virtual Master` parameters widen the range: each
/// one's location on the axis becomes a point of the map (glyphsLib's issue 859 rule).
pub fn mapping(font: &Font, i: usize) -> Mapping {
    let Some(axis) = font.axes.get(i) else { return Mapping::new(vec![(0.0, 0.0)], 0.0) };
    let regular = origin(font);
    let regular_design = regular.map_or(0.0, |m| m.location.design(&font.axes, i));
    let reverse_default = |pairs: &[(f64, f64)]| piecewise_linear_map(regular_design, &read_backwards(pairs));
    let designs: Vec<f64> = font.masters.iter().map(|m| m.location.design(&font.axes, i)).collect();
    let mut unmapped = false;
    let (pairs, default) = if let Some(pairs) = mapping_parameter(font, &axis.tag).filter(|p| !p.is_empty()) {
        let default = reverse_default(&pairs);
        (pairs, default)
    } else if let Some(stated) = stated_points(font, i) {
        let (first, last) = ends(designs.iter().copied()).unwrap_or_default();
        let pairs = trimmed_to_masters(&stated, first, last);
        unmapped = pairs != stated;
        let default = regular.map_or(regular_design, |m| master_user_value(font, i, m));
        (pairs, default)
    } else {
        let instances = instance_points(font, i);
        let (pairs, apart) = from_instances_or_masters(&axis.tag, &instances, &designs, regular_design);
        unmapped = apart;
        let default = reverse_default(&pairs);
        (pairs, default)
    };
    let pairs = if pairs.is_empty() { vec![(default, default)] } else { pairs };
    let pairs = if pairs.iter().all(|(u, d)| u == d) {
        let virtual_points = virtual_locations(font, &axis.name).into_iter().map(|v| (v, v));
        as_sorted_map(pairs.into_iter().chain(virtual_points))
    } else {
        pairs
    };
    let mut mapping = Mapping::new(pairs, default);
    mapping.unmapped = unmapped;
    // The default, clamped to the range.
    mapping.default = default.max(mapping.minimum()).min(mapping.maximum());
    if !mapping.default.is_finite() {
        mapping.default = mapping.minimum();
    }
    mapping
}

/// How far apart two user values are at most that a person reads as one.
pub const SAME_VALUE: f64 = 0.01;

/// The design value of `user` by `pairs`, `(user, design)` sorted by user value. Beyond them their end segments go on.
fn drawn_out(pairs: &[(f64, f64)], user: f64) -> f64 {
    let end = match pairs {
        [first, second, ..] if user < first.0 => Some((*second, *first)),
        [.., second, last] if user > last.0 => Some((*second, *last)),
        _ => None,
    };
    match end {
        Some((from, to)) if from.0 != to.0 => to.1 + (user - to.0) * (to.1 - from.1) / (to.0 - from.0),
        _ => piecewise_linear_map(user, pairs),
    }
}

/// `v` without the digits that say nothing on an axis whose drawings lie `spread` apart: two decimals, and five on an axis from
/// 0 to 1, where a hundredth is many user units.
fn tidy(v: f64, spread: f64) -> f64 {
    let steps = if spread > 0.0 && spread < 10.0 { 1e5 } else { 100.0 };
    (v * steps).round() / steps
}

/// The design value on axis `i` at which `master`, once it is one of the masters of `font`, has the user value `user`. Its own
/// value is kept where it has it there already.
///
/// The `Axis Mappings` parameter holds whatever masters the font has; the caller takes it as far as the new one. The map of
/// `Axis Location`s ([`location_map`]) holds too; the caller gives the new master one. Every other map follows from the masters and the instances, so each place that may be right is tried with the master in the font: the
/// others have to keep their user values too.
pub fn design_for_user(font: &Font, i: usize, master: &Master, user: f64) -> f64 {
    let own = master.location.design(&font.axes, i);
    let Some(axis) = font.axes.get(i).filter(|_| user.is_finite()) else { return own };
    let map = mapping(font, i);
    // The styles show the scale of the axis where the font has one master only.
    let designs = font.masters.iter().map(|m| m.location.design(&font.axes, i)).chain(map.pairs().iter().map(|(_, design)| *design));
    let designs = designs.chain(active_instances(font).map(|inst| inst.location.design(&font.axes, i)));
    let spread = ends(designs).map_or(0.0, |(low, high)| high - low);
    let tidy = |v: f64| tidy(v, spread);
    if mapping_parameter(font, &axis.tag).is_some_and(|pairs| !pairs.is_empty()) {
        return if (map.to_user(own) - user).abs() < SAME_VALUE { own } else { tidy(drawn_out(map.pairs(), user)) };
    }
    if let Some(map) = location_map(font, i) {
        return if (map.to_user(own) - user).abs() < SAME_VALUE { own } else { tidy(drawn_out(map.pairs(), user)) };
    }
    let mut with = font.clone();
    let mut off = |design: f64| {
        let mut new = master.clone();
        new.location.set(axis.id, design);
        with.masters = font.masters.iter().cloned().chain([new]).collect::<Vec<_>>().into();
        let then = mapping(&with, i);
        let moved = |m: &Master| (then.to_user(m.location.design(&font.axes, i)) - map.to_user(m.location.design(&font.axes, i))).abs();
        (then.to_user(design) - user).abs() + font.masters.iter().map(moved).sum::<f64>()
    };
    let instances = instance_points(font, i);
    let by_instances = if instances.is_empty() { user } else { drawn_out(&instances, user) };
    // Of two places that are as good, not the one where another master stands: two at one place leave nothing between them.
    let beside = |m: &&Master| (0..font.axes.len()).all(|k| k == i || same(m.location.design(&font.axes, k), master.location.design(&font.axes, k)));
    let held: Vec<f64> = font.masters.iter().filter(beside).map(|m| m.location.design(&font.axes, i)).collect();
    let is_held = |design: f64| held.iter().any(|at| same(*at, design));
    let mut best = (off(own), own);
    for design in [by_instances, drawn_out(map.pairs(), user), user].map(tidy) {
        if best.0 < SAME_VALUE {
            break;
        }
        let there = off(design);
        if there < best.0 || (there - best.0 < SAME_VALUE && is_held(best.1) && !is_held(design)) {
            best = (there, design);
        }
    }
    best.1
}

/// Where an instance sits on axis `i` in user coordinates once the axis is mapped: its location
/// through [`mapping`]; its own weight or width class or `Axis Location` on a weight or width axis
/// whose map does not come from all the instances, as glyphsLib keeps those classes apart.
pub fn instance_axis_value(font: &Font, i: usize, inst: &Instance) -> f64 {
    let map = mapping(font, i);
    if map.unmapped && font.axes.get(i).is_some_and(|a| a.tag == "wght" || a.tag == "wdth") {
        return instance_user_value(font, i, inst);
    }
    map.to_user(inst.location.design(&font.axes, i))
}

/// The coordinates of one `Virtual Master` value (a list of `{Axis, Location}`) by axis name, a
/// location being a number or its text, as some versions of the format write it. `None` when a
/// location is not a number: the whole virtual master is then left out, as glyphsLib does.
fn virtual_master_coordinates(value: &Value) -> Option<Vec<(&str, f64)>> {
    fn entry(v: &Value) -> Option<(&str, f64)> {
        let d = v.as_dict()?;
        Some((d.get("Axis").and_then(Value::as_str)?, d.get("Location").and_then(number_of)?))
    }
    value.as_array()?.items.iter().map(entry).collect()
}

/// The locations on the axis named `axis` of the font's switched-on `Virtual Master` parameters.
fn virtual_locations(font: &Font, axis: &str) -> Vec<f64> {
    font.info.params.all(VIRTUAL_MASTER).filter_map(virtual_master_coordinates).flatten().filter(|(name, _)| *name == axis).map(|(_, v)| v).collect()
}

/// The lowest and highest design coordinate on axis `i` that the masters and the switched-on virtual
/// masters reach; `None` without either.
pub fn drawn_span(font: &Font, i: usize) -> Option<(f64, f64)> {
    let axis = font.axes.get(i)?;
    let masters = font.masters.iter().map(|m| m.location.design(&font.axes, i));
    ends(masters.chain(virtual_locations(font, &axis.name)).filter(|v| v.is_finite()))
}

/// The lowest and highest design coordinate of each axis that the masters, the switched-on virtual
/// masters and the `Axis Mappings` parameter reach.
pub fn design_spans(font: &Font) -> Vec<(f64, f64)> {
    font.axes
        .iter()
        .enumerate()
        .map(|(i, axis)| {
            let masters = font.masters.iter().map(|m| m.location.design(&font.axes, i));
            let mapped = mapping_parameter(font, &axis.tag).unwrap_or_default().into_iter().map(|(_, design)| design);
            ends(masters.chain(virtual_locations(font, &axis.name)).chain(mapped).filter(|v| v.is_finite())).unwrap_or((0.0, 0.0))
        })
        .collect()
}

/// `user`, an end of an axis's range, cut to what the drawings cover: where `map` leads it beyond `span`, the design values of
/// the outermost masters, the user value of that master. An export never states a range that no drawing reaches, whatever an
/// `Axis Mappings` table says. A span of one place cuts nothing: rules and alternate layers use such an axis.
pub fn covered_end(map: &Mapping, span: (f64, f64), user: f64) -> f64 {
    let (low, high) = span;
    if high - low <= SAME_PLACE {
        return user;
    }
    let design = map.to_design(user);
    if design < low - SAME_PLACE {
        map.to_user(low)
    } else if design > high + SAME_PLACE {
        map.to_user(high)
    } else {
        user
    }
}

/// The stated range `r` of axis `i`, its default moved to the default source ([`default_source`])
/// where that is not the one the document was read with.
fn with_default(font: &Font, i: usize, r: AxisRange) -> AxisRange {
    let read = font.extra.get(Family::Designspace, DEFAULT_SOURCE).and_then(Value::as_str);
    let Some(m) = default_source(font).filter(|m| Some(m.id.as_str()) != read) else { return r };
    let design = m.location.design(&font.axes, i);
    // A stated range is in the user coordinates of the parameter's map, or of the identity.
    let map = font.axes.get(i).and_then(|a| mapping_parameter(font, &a.tag)).unwrap_or_default();
    if (piecewise_linear_map(r.default, &map) - design).abs() <= SAME_PLACE {
        return r;
    }
    let default = piecewise_linear_map(design, &read_backwards(&map));
    if !default.is_finite() {
        return r;
    }
    AxisRange { minimum: r.minimum.min(default), default, maximum: r.maximum.max(default) }
}

/// The user range of axis `i`: the one the source states, its default at the font's default source,
/// else the one [`mapping`] derives.
pub fn range(font: &Font, i: usize) -> AxisRange {
    if let Some(r) = font.axes.get(i).and_then(|a| a.range) {
        return with_default(font, i, r);
    }
    let m = mapping(font, i);
    AxisRange { minimum: m.minimum(), default: m.default, maximum: m.maximum() }
}

/// The user value of `design` on axis `i` in the numbers its stated range is in ([`Axis::range`]).
pub fn stated_range_value(font: &Font, i: usize, design: f64) -> f64 {
    stated_user_value(&stated_map(font, i), design)
}

/// [`stated_range_value`] of each of `designs`, in their order.
pub fn stated_range_values(font: &Font, i: usize, designs: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let map = stated_map(font, i);
    designs.into_iter().map(|design| stated_user_value(&map, design)).collect()
}

/// The user value of `design` in the numbers a stated range is in: through the axis's `Axis Mappings`
/// `map`, or as it is where that has no points. Beyond the points the values go on unit by unit, away
/// from the map on the side they are on, also where the map falls ([`Mapping::to_user`] turns back
/// there).
fn stated_user_value(map: &Mapping, design: f64) -> f64 {
    let (Some(first), Some(last)) = (map.pairs.first(), map.pairs.last()) else { return design };
    let falls = last.1 < first.1;
    let (low, high) = if falls { (last, first) } else { (first, last) };
    let end = if design < low.1 {
        low
    } else if design > high.1 {
        high
    } else {
        return map.to_user(design);
    };
    let beyond = design - end.1;
    if falls { end.0 - beyond } else { end.0 + beyond }
}

/// The user values on axis `i` of the masters and of the static instances, those instances only that
/// lie within `reach` (design values) where it is given.
fn places(font: &Font, i: usize, map: &Mapping, reach: Option<(f64, f64)>) -> Vec<f64> {
    let within = |v: &f64| reach.is_none_or(|(lo, hi)| (lo - SAME_PLACE..=hi + SAME_PLACE).contains(v));
    let drawn = font.masters.iter().map(|m| m.location.design(&font.axes, i));
    let styles = font.instances.iter().filter(|s| s.kind.as_deref() != Some("variable")).map(|s| s.location.design(&font.axes, i)).filter(within);
    drawn.chain(styles).map(|v| stated_user_value(map, v)).filter(|v| v.is_finite()).collect()
}

/// The map of axis `i` a stated range goes by: its `Axis Mappings`, without points when it has none.
fn stated_map(font: &Font, i: usize) -> Mapping {
    Mapping::new(font.axes.get(i).and_then(|a| mapping_parameter(font, &a.tag)).unwrap_or_default(), 0.0)
}

/// The range and the new map points axis `i` of `font` needs for what an edit of `before` put outside
/// its stated range ([`widen_stated_ranges`]); `None` when nothing was.
fn widened(font: &Font, before: &Font, i: usize) -> Option<(AxisRange, Vec<(f64, f64)>)> {
    let axis = font.axes.get(i)?;
    let range = axis.range.filter(|_| axis.values.is_empty())?;
    // The axis as it was, which may have had another place in the list.
    let same_axis = |a: &Axis| a.tag == axis.tag && a.name == axis.name;
    let was = if before.axes.get(i).is_some_and(same_axis) { i } else { before.axes.iter().position(same_axis)? };
    if before.axes.get(was).and_then(|a| a.range) != Some(range) {
        return None;
    }
    let reach = drawn_span(font, i)?;
    let map = stated_map(font, i);
    let outside = |v: &f64| *v < range.minimum - SAME_PLACE || *v > range.maximum + SAME_PLACE;
    let mut now = places(font, i, &map, Some(reach));
    now.retain(outside);
    if now.is_empty() {
        return None;
    }
    let mut held = places(before, was, &stated_map(before, was), None);
    held.retain(outside);
    now.sort_by(f64::total_cmp);
    held.sort_by(f64::total_cmp);
    // Each place outside that was there already accounts for one that is there now.
    let mut held = held.into_iter().peekable();
    let mut wider = range;
    for v in now {
        while held.next_if(|h| *h < v - SAME_PLACE).is_some() {}
        if held.next_if(|h| *h <= v + SAME_PLACE).is_none() {
            wider.minimum = wider.minimum.min(v);
            wider.maximum = wider.maximum.max(v);
        }
    }
    if wider == range {
        return None;
    }
    // Beyond the points of a falling map a user value leads back towards the map, so a new end needs
    // a point of its own.
    let mut points = Vec::new();
    if let (Some(first), Some(last)) = (map.pairs.first(), map.pairs.last())
        && last.1 < first.1
    {
        if wider.minimum < range.minimum && wider.minimum < first.0 {
            points.push((wider.minimum, first.1 + (first.0 - wider.minimum)));
        }
        if wider.maximum > range.maximum && wider.maximum > last.0 {
            points.push((wider.maximum, last.1 - (wider.maximum - last.0)));
        }
        // A full map takes no point, and an end without its point would lead to another place.
        if map.pairs.len() + points.len() > MAX_MAPPING_POINTS {
            for (user, _) in points.drain(..) {
                if user < range.minimum {
                    wider.minimum = range.minimum;
                } else {
                    wider.maximum = range.maximum;
                }
            }
        }
    }
    (wider != range).then_some((wider, points))
}

/// Adds `points` (`(user, design)`) to the `Axis Mappings` of the axis tagged `tag`, which has some.
fn add_mapping_points(font: &mut Font, tag: &str, points: &[(f64, f64)]) {
    let params = &mut Arc::make_mut(&mut font.info).params;
    let Some(param) = params.0.iter_mut().find(|p| p.name == AXIS_MAPPINGS && !p.disabled) else { return };
    let mut value = param.value.clone();
    if let Value::Dict(axes) = &mut value
        && let Some(Value::Dict(map)) = axes.get_mut(tag)
    {
        for (user, design) in points {
            if let Some(design) = number_value(*design) {
                map.insert(user.to_string(), design);
            }
        }
    }
    param.set_value(value);
}

/// Widens the stated range ([`Axis::range`]) of each axis to what an edit, which made `font` from
/// `before`, put outside it: a master, or a static instance that lies within the reach of the masters.
///
/// What was outside before the edit and still is where it was changes nothing, so a document that
/// states a narrower range than its sources need keeps it until one of them moves. A range never gets
/// smaller, its default stays, and an axis without a stated range gets none. Left alone too: an axis
/// whose range the edit itself changed, a discrete axis, which has a list of values, and an end that
/// needs a point in a falling axis map that has no room for one.
///
/// An instance beyond every master widens nothing. A variable font has no drawing to go on to there:
/// its outlines would return to the default towards the new end.
pub fn widen_stated_ranges(font: &mut Font, before: &Font) {
    let unmoved =
        Arc::ptr_eq(&font.masters, &before.masters) && Arc::ptr_eq(&font.instances, &before.instances) && Arc::ptr_eq(&font.info, &before.info);
    if unmoved || font.axes.iter().all(|a| a.range.is_none()) {
        return;
    }
    for i in 0..font.axes.len() {
        let Some((range, points)) = widened(font, before, i) else { continue };
        if let Some(axis) = font.axes.edit().get_mut(i) {
            axis.range = Some(range);
        }
        if let Some(tag) = font.axes.get(i).map(|axis| axis.tag.clone())
            && !points.is_empty()
        {
            add_mapping_points(font, &tag, &points);
        }
    }
}

/// The integer form of a whole number, for map keys and the like.
pub fn whole(v: f64) -> Option<i64> {
    // In range and whole, so the conversion is exact.
    #[allow(clippy::cast_possible_truncation)]
    (v.fract() == 0.0 && v.abs() < 1e15).then_some(v as i64)
}

/// A number as a property-list value: an integer when whole.
pub fn number_value(v: f64) -> Option<Value> {
    match whole(v) {
        Some(i) => Some(Value::Number(glyphcraft_plist::Number::int(i))),
        None => glyphcraft_plist::Number::float(v).map(Value::Number),
    }
}

/// Whether a parameter value is a whole number.
pub fn is_whole(v: &Value) -> bool {
    matches!(v.as_num(), Some(Num::Int(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Axis, Param};
    use glyphcraft_plist::{Dict, Number, Str};

    fn font(axes: &[(&str, &str)], masters: &[(&str, &[f64])]) -> Font {
        let mut f = Font::new("Axes");
        f.axes = axes.iter().map(|(n, t)| Axis { name: (*n).into(), tag: (*t).into(), ..Default::default() }).collect();
        let template = f.masters[0].clone();
        f.masters = Arc::new(
            masters
                .iter()
                .enumerate()
                .map(|(k, (name, loc))| Master {
                    id: format!("m{k}"),
                    name: (*name).into(),
                    location: PerAxis::as_read(loc.to_vec()),
                    ..template.clone()
                })
                .collect(),
        );
        f
    }

    fn mappings(tag: &str, pairs: &[(&str, f64)]) -> Param {
        let inner = Dict { entries: pairs.iter().map(|(k, v)| (Str::new(*k), number_value(*v).unwrap())).collect(), ..Default::default() };
        Param::new(AXIS_MAPPINGS, Value::Dict(Dict { entries: vec![(Str::new(tag), Value::Dict(inner))], ..Default::default() }))
    }

    #[test]
    fn the_axis_mappings_parameter_gives_the_map_and_the_origin_the_default() {
        let mut f = font(&[("Weight", "wght")], &[("ExtraLight", &[200.0]), ("Regular", &[400.0]), ("Bold", &[710.0])]);
        Arc::make_mut(&mut f.info).params.0.push(mappings("wght", &[("200", 200.0), ("400", 400.0), ("700", 710.0), ("300", 275.0)]));
        Arc::make_mut(&mut f.info).params.0.push(Param::new(ORIGIN, Value::String(Str::new("m1"))));
        let m = mapping(&f, 0);
        assert_eq!(m.pairs(), [(200.0, 200.0), (300.0, 275.0), (400.0, 400.0), (700.0, 710.0)]);
        assert_eq!((m.minimum(), m.default, m.maximum()), (200.0, 400.0, 700.0), "Regular is the origin");
        assert_eq!(m.to_user(275.0), 300.0);
        assert_eq!(m.to_design(350.0), 337.5);
    }

    #[test]
    fn virtual_masters_widen_an_identity_map() {
        let mut f = font(&[("Weight", "wght"), ("Cap Height", "CHGT")], &[("Regular", &[400.0, 700.0])]);
        let vm = |axis: &str, loc: i64| {
            let mut d = Dict::new();
            d.insert("Axis", Value::String(Str::new(axis)));
            d.insert("Location", Value::Number(Number::int(loc)));
            Value::Dict(d)
        };
        let params = &mut Arc::make_mut(&mut f.info).params.0;
        params.push(Param::new(
            VIRTUAL_MASTER,
            Value::Array(glyphcraft_plist::Array { items: vec![vm("Cap Height", 600), vm("Weight", 400)], ..Default::default() }),
        ));
        params.push(Param::new(VIRTUAL_MASTER, Value::Array(glyphcraft_plist::Array { items: vec![vm("Cap Height", 800)], ..Default::default() })));
        let m = mapping(&f, 1);
        assert_eq!((m.minimum(), m.default, m.maximum()), (600.0, 700.0, 800.0));
        assert!(m.is_identity());
        assert_eq!(range(&f, 0), crate::AxisRange { minimum: 400.0, default: 400.0, maximum: 400.0 });
        // A switched-off one does not count, and a map that is not the identity stays as it is.
        Arc::make_mut(&mut f.info).params.0[1].disabled = true;
        assert_eq!(mapping(&f, 1).maximum(), 700.0);
        Arc::make_mut(&mut f.info).params.0.push(mappings("CHGT", &[("650", 700.0), ("700", 720.0)]));
        assert_eq!(mapping(&f, 1).pairs(), [(650.0, 700.0), (700.0, 720.0)]);
    }

    #[test]
    fn without_parameters_masters_or_instances_make_the_map() {
        let mut f = font(&[("Weight", "wght"), ("Width", "wdth")], &[("Light", &[40.0, 100.0]), ("Bold", &[90.0, 100.0])]);
        // Masters only: the identity over their design coordinates; the first is the origin.
        let m = mapping(&f, 0);
        assert!(m.is_identity());
        assert_eq!((m.minimum(), m.default, m.maximum()), (40.0, 40.0, 90.0));
        // Instances with weight classes make a map.
        let inst = |name: &str, w: f64, class: &str| Instance {
            name: name.into(),
            location: PerAxis::as_read(vec![w, 100.0]),
            weight_class: Some(StyleClass::Name(class.into())),
            ..Default::default()
        };
        f.instances =
            Arc::new(vec![inst("Light", 40.0, "Light"), inst("Bold", 90.0, "Bold"), Instance { exports: false, ..inst("X", 60.0, "Black") }]);
        let m = mapping(&f, 0);
        assert_eq!(m.pairs(), [(300.0, 40.0), (700.0, 90.0)]);
        assert_eq!(m.default, 300.0);
        // Two instances at one user value: the last one counts, and the map is drawn out to the
        // Light master it leaves out.
        let mut g = f.clone();
        Arc::make_mut(&mut g.instances).push(inst("Light 2", 50.0, "Light"));
        assert_eq!(mapping(&g, 0).pairs(), [(200.0, 40.0), (300.0, 50.0), (700.0, 90.0)]);
        // The width axis: every instance is at the normal width.
        assert_eq!(mapping(&f, 1).pairs(), [(100.0, 100.0)]);
        // A `weightClass` parameter and an `Axis Location` override the name.
        let mut i = inst("Semi", 70.0, "Bold");
        i.params.0.push(Param::new("weightClass", Value::Number(Number::int(600))));
        assert_eq!(instance_user_value(&f, 0, &i), 600.0);
        let loc = |name: &str, v: i64| {
            let d = Dict {
                entries: vec![(Str::new("Axis"), Value::String(Str::new(name))), (Str::new("Location"), Value::Number(Number::int(v)))],
                ..Default::default()
            };
            Param::new(AXIS_LOCATION, Value::Array(glyphcraft_plist::Array { items: vec![Value::Dict(d)], ..Default::default() }))
        };
        i.params.0.push(loc("Weight", 650));
        assert_eq!(instance_user_value(&f, 0, &i), 650.0);
        // Every master with an `Axis Location`: their user coordinates.
        for (m, v) in Arc::make_mut(&mut f.masters).iter_mut().zip([300, 800]) {
            m.params.0.push(loc("Weight", v));
        }
        let m = mapping(&f, 0);
        assert_eq!(m.pairs(), [(300.0, 40.0), (800.0, 90.0)]);
        assert_eq!(m.default, 300.0);
    }

    /// glyphsLib's `test_extend_to_masters` and fontc's `extend_axis_map_to_masters`
    /// (`glyphs-reader/src/font.rs` at 4504578); both Apache-2.0.
    #[test]
    fn a_map_from_instances_is_drawn_out_to_the_masters() {
        // The map, the outermost masters, and the points the masters get.
        type Case<'a> = (&'a str, &'a [(f64, f64)], (f64, f64), Option<&'a [(f64, f64)]>);
        let rising: &[(f64, f64)] = &[(400.0, 50.0), (700.0, 100.0), (800.0, 150.0)];
        let cases: &[Case<'_>] = &[
            ("each master along the segment on its side", rising, (10.0, 160.0), Some(&[(160.0, 10.0), (820.0, 160.0)])),
            ("both masters towards one end", rising, (10.0, 50.0), Some(&[(160.0, 10.0)])),
            ("no point within the masters", rising, (10.0, 20.0), None),
            ("one point", &[(400.0, 100.0)], (50.0, 100.0), None),
            ("a falling map", &[(400.0, 100.0), (300.0, 150.0)], (50.0, 200.0), Some(&[(500.0, 50.0), (200.0, 200.0)])),
            ("a flat segment", &[(400.0, 100.0), (700.0, 100.0)], (50.0, 100.0), None),
            ("a weight above 1000", &[(400.0, 90.0), (900.0, 100.0)], (90.0, 190.0), None),
            ("a weight below 1", &[(100.0, 50.0), (400.0, 100.0)], (0.0, 100.0), None),
        ];
        let mut wrong = Vec::new();
        for (name, map, (first, last), added) in cases {
            let got = extended_to_masters("wght", map, *first, *last);
            let want = added.map(|points| as_sorted_map(map.iter().chain(points).copied()));
            if got != want {
                wrong.push(format!("{name}: {got:?} against {want:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        // A width may not be 0 or less; other axes have no such bound.
        let steep: &[(f64, f64)] = &[(50.0, 50.0), (100.0, 60.0)];
        assert_eq!(extended_to_masters("wdth", steep, 10.0, 60.0), None);
        assert_eq!(extended_to_masters("opsz", steep, 10.0, 60.0).unwrap()[0], (-150.0, 10.0));
    }

    #[test]
    fn other_compilers_take_the_named_master_or_the_one_with_the_shared_style() {
        let mut f = font(&[("Weight", "wght")], &[("Light Italic", &[1.0]), ("Italic", &[2.0]), ("Bold Italic", &[3.0])]);
        assert_eq!(reference_origin(&f).unwrap().id, "m1", "the words every name shares");
        let mut g = font(&[("Weight", "wght")], &[("Thin", &[1.0]), ("Regular", &[2.0])]);
        assert_eq!(reference_origin(&g).unwrap().id, "m1");
        Arc::make_mut(&mut g.info).params.0.push(Param::new(ORIGIN, Value::String(Str::new("m0"))));
        assert_eq!(reference_origin(&g).unwrap().id, "m0");
        assert_eq!(origin_without_parameter(&g).unwrap().id, "m1");
        Arc::make_mut(&mut f.masters)[1].name = "Medium".into();
        assert_eq!(reference_origin(&f).unwrap().id, "m0", "no shared style and no Regular: the first");
    }

    /// Masters at `masters` on a weight axis that states `range`, with the map `map` (user, design).
    fn stated(range: (f64, f64, f64), map: &[(&str, f64)], masters: &[f64]) -> Font {
        let locations: Vec<[f64; 1]> = masters.iter().map(|v| [*v]).collect();
        let named: Vec<(&str, &[f64])> = locations.iter().map(|l| ("Master", l.as_slice())).collect();
        let mut f = font(&[("Weight", "wght")], &named);
        f.axes.edit()[0].range = Some(AxisRange { minimum: range.0, default: range.1, maximum: range.2 });
        if !map.is_empty() {
            Arc::make_mut(&mut f.info).params.0.push(mappings("wght", map));
        }
        f
    }

    fn ends_of(f: &Font) -> (f64, f64, f64) {
        let r = f.axes[0].range.unwrap();
        (r.minimum, r.default, r.maximum)
    }

    #[test]
    fn a_master_moved_out_of_a_stated_range_widens_it() {
        type Case<'a> = (&'a str, &'a [(&'a str, f64)], &'a [f64], &'a [f64], (f64, f64, f64));
        let rising: &[(&str, f64)] = &[("400", 40.0), ("800", 160.0)];
        let falling: &[(&str, f64)] = &[("400", 160.0), ("800", 40.0)];
        let flat: &[(&str, f64)] = &[("400", 40.0), ("700", 160.0), ("800", 160.0)];
        // The map, the masters before and after, and the range after; it was 400 to 800.
        let cases: &[Case<'_>] = &[
            ("above", &[], &[400.0, 800.0], &[400.0, 900.0], (400.0, 400.0, 900.0)),
            ("below", &[], &[400.0, 800.0], &[300.0, 800.0], (300.0, 400.0, 800.0)),
            ("within", &[], &[400.0, 800.0], &[400.0, 700.0], (400.0, 400.0, 800.0)),
            ("a new master", &[], &[400.0, 800.0], &[400.0, 800.0, 900.0], (400.0, 400.0, 900.0)),
            ("beyond a rising map", rising, &[40.0, 160.0], &[40.0, 180.0], (400.0, 400.0, 820.0)),
            ("beyond a map that ends flat", flat, &[40.0, 160.0], &[40.0, 180.0], (400.0, 400.0, 820.0)),
            ("the high design end of a falling map", falling, &[160.0, 40.0], &[180.0, 40.0], (380.0, 400.0, 800.0)),
            ("the low design end of a falling map", falling, &[160.0, 40.0], &[160.0, 30.0], (400.0, 400.0, 810.0)),
            ("outside and unmoved", &[], &[400.0, 900.0], &[500.0, 900.0], (400.0, 400.0, 800.0)),
            ("outside and unmoved, in another order", &[], &[300.0, 900.0], &[900.0, 300.0], (400.0, 400.0, 800.0)),
            ("outside and moved", &[], &[400.0, 900.0], &[400.0, 950.0], (400.0, 400.0, 950.0)),
            ("a second one at a place outside", &[], &[400.0, 900.0], &[400.0, 900.0, 900.0], (400.0, 400.0, 900.0)),
        ];
        let mut wrong = Vec::new();
        for (name, map, before, after, want) in cases {
            let before = stated((400.0, 400.0, 800.0), map, before);
            let mut f = stated((400.0, 400.0, 800.0), map, after);
            widen_stated_ranges(&mut f, &before);
            let got = ends_of(&f);
            if got != *want {
                wrong.push(format!("{name}: {got:?} against {want:?}"));
            }
            // Every master is where the map leads from its user value.
            let m = stated_map(&f, 0);
            for at in after.iter().filter(|_| !map.is_empty()) {
                let back = piecewise_linear_map(stated_user_value(&m, *at), m.pairs());
                if (back - at).abs() > 1e-9 {
                    wrong.push(format!("{name}: {at} is reached at {back}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_stated_range_stays_where_its_full_falling_map_takes_no_new_end() {
        for (len, widens) in [(MAX_MAPPING_POINTS - 1, true), (MAX_MAPPING_POINTS, false)] {
            let users: Vec<String> = (0..len).map(|k| (400 + k).to_string()).collect();
            let map: Vec<(&str, f64)> = users.iter().zip(0i32..).map(|(u, k)| (u.as_str(), 1000.0 - f64::from(k))).collect();
            let low = map.last().unwrap().1;
            let last = 400.0 + (1000.0 - low);
            let before = stated((400.0, 400.0, last), &map, &[1000.0, low]);
            let mut f = stated((400.0, 400.0, last), &map, &[1000.0, 700.0]);
            widen_stated_ranges(&mut f, &before);
            let maximum = if widens { last + (low - 700.0) } else { last };
            assert_eq!(ends_of(&f), (400.0, 400.0, maximum), "{len} points");
            assert_eq!(stated_map(&f, 0).pairs().len(), MAX_MAPPING_POINTS, "{len} points");
        }
    }

    #[test]
    fn only_a_style_the_masters_reach_widens_a_stated_range() {
        let style = |at: f64| Instance { name: "Style".into(), location: PerAxis::as_read(vec![at]), ..Default::default() };
        // A document whose heaviest source lies outside the range it states.
        let before = stated((400.0, 400.0, 800.0), &[], &[400.0, 1000.0]);
        for (at, maximum) in [(700.0, 800.0), (900.0, 900.0), (1100.0, 800.0)] {
            let mut f = before.clone();
            f.instances = Arc::new(vec![style(at)]);
            widen_stated_ranges(&mut f, &before);
            assert_eq!(ends_of(&f), (400.0, 400.0, maximum), "a style at {at}");
        }
        // A master where the style lies takes both in.
        let mut before = stated((400.0, 400.0, 800.0), &[], &[400.0, 800.0]);
        before.instances = Arc::new(vec![style(900.0)]);
        let mut f = stated((400.0, 400.0, 800.0), &[], &[400.0, 800.0, 900.0]);
        f.instances = before.instances.clone();
        widen_stated_ranges(&mut f, &before);
        assert_eq!(ends_of(&f), (400.0, 400.0, 900.0));
        // A variable font setting is no style.
        let before = stated((400.0, 400.0, 800.0), &[], &[400.0, 1000.0]);
        let mut f = before.clone();
        f.instances = Arc::new(vec![Instance { kind: Some("variable".into()), ..style(900.0) }]);
        widen_stated_ranges(&mut f, &before);
        assert_eq!(ends_of(&f), (400.0, 400.0, 800.0));
    }

    #[test]
    fn axes_without_a_range_of_their_own_to_widen_stay_as_they_are() {
        let range = |maximum: f64| Some(AxisRange { minimum: 0.0, default: 0.0, maximum });
        let mut before = font(&[("Weight", "wght"), ("Italic", "ital"), ("Width", "wdth")], &[("Regular", &[0.0, 0.0, 0.0])]);
        {
            let mut axes = before.axes.edit();
            axes[1].range = range(1.0);
            axes[1].values = vec![0.0, 1.0];
            axes[2].range = range(10.0);
        }
        // No stated range, a discrete axis, and one that is widened.
        let mut f = before.clone();
        Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![5.0, 5.0, 50.0]);
        widen_stated_ranges(&mut f, &before);
        assert_eq!(f.axes.iter().map(|a| a.range).collect::<Vec<_>>(), [None, range(1.0), range(50.0)]);
        // The edit states the range itself.
        let mut f = before.clone();
        Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![0.0, 0.0, 50.0]);
        f.axes.edit()[2].range = range(20.0);
        widen_stated_ranges(&mut f, &before);
        assert_eq!(f.axes[2].range, range(20.0));
        // Another order of the axes moves nothing.
        Arc::make_mut(&mut before.masters)[0].location = PerAxis::as_read(vec![0.0, 0.0, 50.0]);
        let mut f = before.clone();
        f.axes.edit().swap(1, 2);
        Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![0.0, 50.0, 0.0]);
        widen_stated_ranges(&mut f, &before);
        assert_eq!(f.axes[1].range, range(10.0));
    }

    #[test]
    fn piecewise_maps_extrapolate_by_the_end_offset() {
        let m = [(100.0, 10.0), (200.0, 30.0)];
        assert_eq!(piecewise_linear_map(150.0, &m), 20.0);
        assert_eq!(piecewise_linear_map(50.0, &m), -40.0);
        assert_eq!(piecewise_linear_map(250.0, &m), 80.0);
        assert_eq!(piecewise_linear_map(7.0, &[]), 7.0);
        let falls = [(300.0, 100.0), (700.0, 50.0)];
        assert_eq!([200.0, 500.0, 800.0].map(|v| piecewise_linear_map(v, &falls)), [0.0, 75.0, 150.0]);
    }

    #[test]
    fn sorted_maps_keep_the_first_key_and_the_last_value() {
        let got = as_sorted_map([(2.0, 1.0), (1.0, 5.0), (2.0, 3.0), (0.0, 7.0), (-0.0, 8.0), (f64::NAN, 1.0), (3.0, f64::INFINITY)]);
        assert_eq!(got, [(0.0, 8.0), (1.0, 5.0), (2.0, 3.0)]);
        assert!(got[0].0.is_sign_positive(), "the first key of a run is kept");
        let m = Mapping::new(vec![(100.0, 10.0), (200.0, 30.0), (300.0, 30.0)], 100.0);
        assert_eq!(m.to_user(30.0), 200.0, "the first point wins backwards");
        assert_eq!(m.to_user(20.0), 150.0);
    }

    /// A map with a flat piece in it, read backwards. Where it rises the values are those of fontTools'
    /// `AxisDescriptor.map_backward`.
    #[test]
    fn a_flat_piece_read_backwards_keeps_both_its_ends() {
        let points = vec![(100.0, 10.0), (200.0, 30.0), (300.0, 30.0), (400.0, 40.0)];
        let m = Mapping::new(points.clone(), 100.0);
        for (design, user) in [(20.0, 150.0), (30.0, 200.0), (35.0, 350.0), (40.0, 400.0)] {
            assert_eq!(m.to_user(design), user, "design {design}");
            assert_eq!(m.to_design(user), design, "user {user}");
        }
        let ends_flat = Mapping::new(points[..3].to_vec(), 100.0);
        assert_eq!(ends_flat.to_user(60.0), 330.0, "past a flat end the values go on from its last point");
        // Where the design values fall, each side of the flat piece runs from its own end too.
        let falling = Mapping::new(vec![(100.0, 40.0), (200.0, 30.0), (300.0, 30.0), (400.0, 10.0)], 100.0);
        for (design, user) in [(40.0, 100.0), (35.0, 150.0), (30.0, 300.0), (20.0, 350.0), (10.0, 400.0)] {
            assert_eq!(falling.to_user(design), user, "design {design}");
            assert_eq!(falling.to_design(user), design, "user {user}");
        }
        // The default of the map is what the map says of the origin master.
        let mut f = font(&[("Weight", "wght")], &[("Light", &[10.0]), ("Regular", &[30.0]), ("Bold", &[40.0])]);
        Arc::make_mut(&mut f.info).params.0.push(mappings("wght", &[("100", 10.0), ("200", 30.0), ("300", 30.0), ("400", 40.0)]));
        Arc::make_mut(&mut f.info).params.0.push(Param::new(ORIGIN, Value::String(Str::new("m1"))));
        let made = mapping(&f, 0);
        assert_eq!((made.default, made.to_user(30.0), range(&f, 0).default), (200.0, 200.0, 200.0));
    }

    #[test]
    fn large_maps_are_built_without_pairwise_work() {
        // Tens of thousands of points and instances: comparing every pair would not finish.
        let mut f = font(&[("Weight", "wght")], &[("Light", &[40.0]), ("Bold", &[90.0])]);
        let points: Vec<(String, f64)> = (0..200_000).map(|k| (format!("{k}"), f64::from(k) * 2.0)).collect();
        let refs: Vec<(&str, f64)> = points.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        Arc::make_mut(&mut f.info).params.0.push(mappings("wght", &refs));
        let m = mapping(&f, 0);
        assert_eq!(m.pairs().len(), 200_000);
        assert_eq!(m.to_user(1000.0), 500.0);
        Arc::make_mut(&mut f.info).params.0.clear();
        let inst = |name: &str, w: f64| Instance {
            name: name.into(),
            location: PerAxis::as_read(vec![w]),
            weight_class: Some(StyleClass::Name(name.into())),
            ..Default::default()
        };
        f.instances = Arc::new((0..60_000).map(|k| if k % 2 == 0 { inst("Light", 40.0) } else { inst("Bold", 90.0) }).collect());
        assert_eq!(mapping(&f, 0).pairs(), [(300.0, 40.0), (700.0, 90.0)]);
        Arc::make_mut(&mut f.instances).push(inst("Light", 41.0));
        let light = fixed(300.0 - 400.0 / 49.0);
        assert_eq!(mapping(&f, 0).pairs(), [(light, 40.0), (300.0, 41.0), (700.0, 90.0)], "the last Light instance counts");
    }

    /// A master from another font, on axes of its own scale.
    #[test]
    fn a_new_master_stands_at_its_user_value_and_not_on_another_one() {
        let inst = |class: f64, at: f64| Instance {
            location: PerAxis::as_read(vec![at]),
            weight_class: Some(StyleClass::Number(class)),
            ..Default::default()
        };
        let from = |at: f64| Master { id: "new".into(), location: PerAxis::as_read(vec![at]), ..Default::default() };
        // On an axis from 0 to 1 a hundredth is 8 user units.
        let mut fine = font(&[("Weight", "wght")], &[("Thin", &[0.0]), ("Black", &[1.0])]);
        fine.instances = Arc::new(vec![inst(100.0, 0.0), inst(900.0, 1.0)]);
        let at = design_for_user(&fine, 0, &from(0.9), 433.0);
        assert!((at - 0.41625).abs() < 1e-4, "{at}");
        // So it is where Thin is the only master and the styles alone reach 1.
        let mut thin = font(&[("Weight", "wght")], &[("Thin", &[0.0])]);
        thin.instances = fine.instances.clone();
        let at = design_for_user(&thin, 0, &from(0.9), 433.0);
        assert!((at - 0.41625).abs() < 1e-4, "{at}");
        // Regular alone, at 100: a Bold of 700 fits as badly there as at 700, where nothing stands.
        let mut one = font(&[("Weight", "wght")], &[("Regular", &[100.0])]);
        one.instances = Arc::new(vec![inst(400.0, 100.0)]);
        assert_eq!(design_for_user(&one, 0, &from(100.0), 700.0), 700.0);
    }

    #[test]
    fn a_many_to_one_map_read_backwards_takes_the_first_user_value() {
        // ManyToOneAxisMap: 900 and 1000 both map to design 1000; fontc and fontmake place the
        // Black instance (design 1000) at 900.
        let m = Mapping::new(vec![(100.0, 100.0), (800.0, 780.0), (900.0, 1000.0), (1000.0, 1000.0)], 100.0);
        assert_eq!(m.to_user(1000.0), 900.0);
        assert_eq!(m.to_user(780.0), 800.0);
    }

    #[test]
    fn weight_and_width_names_have_user_values() {
        assert_eq!(style_value("wght", &StyleClass::Name("Semi Bold".into())), Some(600.0));
        assert_eq!(style_value("wdth", &StyleClass::Name("SemiCondensed".into())), Some(87.5));
        assert_eq!(style_value("wdth", &StyleClass::Number(7.0)), Some(125.0));
        assert_eq!(style_value("wdth", &StyleClass::Number(12.0)), None);
        assert_eq!(style_value("wght", &StyleClass::Name("Clearly Not".into())), None);
        assert_eq!(width_class_value(f64::NAN), None);
    }
}
