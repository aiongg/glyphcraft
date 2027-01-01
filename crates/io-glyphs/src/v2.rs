//! Format version 2 (files without `.formatVersion`).
//!
//! What differs from version 3, as the GlyphsSDK version 2 document and the version 2 schema
//! (`glyphs-1.schema.json`) describe it and the corpus confirms:
//!
//! - Master metrics are fixed keys (`ascender`, `capHeight`, `xHeight`, `descender`, always
//!   written; `italicAngle`, left out when zero) and overshoots are a separate list of alignment
//!   zones `"{position, size}"`, written in descending order of position. In the model they are
//!   the metric definitions ascender, cap height, x-height, baseline, descender and italic angle;
//!   a zone becomes the overshoot of the metric at its position, and a zone that matches no
//!   metric is one of the master's other zones.
//! - Code points are uppercase hexadecimal, several joined by commas.
//! - A layer has separate `paths` and `components` lists. In the model the paths come first.
//! - Nodes are strings `"x y TYPE"` with an optional ` SMOOTH` and an optional dictionary of
//!   attributes (`"131 250 LINE {name = hr00;}"`, entries separated by line breaks); types `LINE`,
//!   `CURVE`, `QCURVE`, `OFFCURVE`. A closed path's start node is written last, as in version 3.
//!   Components and anchors keep version 3's keys for alignment, attachment anchor, smart values,
//!   lock and user data ([`crate::shape`]).
//! - A component names its glyph in `name` and has a `transform` string `"{a, b, c, d, tx, ty}"`;
//!   an anchor has a `position` string `"{x, y}"`.
//! - Axes are not listed: a master has up to six axis values in fixed keys (`weightValue`,
//!   `widthValue`, `customValue`, `customValue1` to `customValue3`), an instance in
//!   `interpolationWeight` and its neighbours. An `Axes` custom parameter, when the font has one,
//!   names and tags the axes; otherwise the model gets Weight (`wght`), Width (`wdth`), Custom
//!   (`XXXX`) and so on, as many as the highest key any master or instance uses. A value at its
//!   default (100, 100, then 0) is left out, as glyphsLib's writer leaves it out.
//! - A master's name may be left out: the reference then derives it from the `Master Name`
//!   parameter or from the name parts `weight`, `width` and `custom`.
//! - Stems are two plain lists, `horizontalStems` and `verticalStems`; the model's stem
//!   definitions (without names) are made from them when every master has the same number of each.
//!   Guides are `guideLines`, with a `position` string `"{x, y}"` and version 3's `orientation` as
//!   `alignment`.
//! - An instance is left out of the export by `exports = 0` (the format document) or `active = 0`
//!   (glyphsLib writes both); either key is kept as written.
//!
//! Numbers inside those strings are written canonically. A string whose numbers were written
//! another way (`1.0`) is kept beside the values and written again while it still reads as them
//! (an alignment zone's is written canonically). A flag may be the string `"1"` or `"0"`.
//!
//! Keys are sorted byte-wise except in glyphs, layers, masters and instances, which have a fixed
//! order. Those orders ([`GLYPH_ORDER`], [`LAYER_ORDER`], [`MASTER_ORDER`], [`INSTANCE_ORDER`]),
//! the default axes and the axis value defaults are taken from glyphsLib's format 2 writer
//! (`glyphsLib/classes.py`, version 6.15.0, Apache-2.0), which reproduces the reference app's
//! output; the corpus agrees wherever it has the keys.

use std::sync::Arc;

use glyphcraft_model::master_lists::{FAMILY_NAMES, default_text};
use glyphcraft_model::{
    AlignmentZone, Anchor, Axes, Axis, Component, Extra, Family, Font, FontInfo, Glyph, GlyphTable, Guide, Instance, Keyed, Layer, MAX_COORDINATE,
    Master, MetricDef, MetricValue, NameParts, Node, NodeInfo, NodeKind, Param, Params, Path, PathInfo, PerAxis, Properties, RawShape, Settings,
    Shape, Source, SourceFormat, StemDef, Transform, guide_data, guide_follow, metric,
};
use glyphcraft_plist::openstep::Dialect;
use glyphcraft_plist::openstep::canonical_number;
use glyphcraft_plist::{Array, Dict, Layout, Num, Number, Str, Value};

use crate::design::{self, same_text, take_text};
use crate::names::{one_text, other_values};
use crate::usable_name;
use crate::{
    GlyphsError, Result, as_f64, as_items, as_u16, bad, finish, int, into_extra, list, num, opt_string, push_features, push_kern_groups,
    push_ui_and_note, string, take, take_features, take_kern_groups, take_kern_table, take_note, take_strings, write_kern_table,
};
use glyphcraft_model::Kerning;

const KERN_GROUP_KEYS: [&str; 4] = ["leftKerningGroup", "rightKerningGroup", "topKerningGroup", "bottomKerningGroup"];

/// The metric definitions of a version 2 document, in this order.
const KINDS: [&str; 6] = [metric::ASCENDER, metric::CAP_HEIGHT, metric::X_HEIGHT, metric::BASELINE, metric::DESCENDER, metric::ITALIC_ANGLE];
/// Where the baseline and the italic angle are in [`KINDS`].
const BASELINE: usize = 3;
const ITALIC: usize = 5;
/// The master keys that hold the positions of [`KINDS`] (the baseline has none).
const KEYS: [Option<&str>; 6] = [Some("ascender"), Some("capHeight"), Some("xHeight"), None, Some("descender"), Some("italicAngle")];

/// The metrics version 2 has a master key for, each with its key.
pub(crate) fn keyed_metrics() -> impl Iterator<Item = (&'static str, &'static str)> {
    KINDS.into_iter().zip(KEYS).filter_map(|(kind, key)| Some((kind, key?)))
}

/// The master keys that hold metric positions.
pub(crate) fn metric_keys() -> impl Iterator<Item = &'static str> {
    keyed_metrics().map(|(_, key)| key)
}

/// Glyph keys in the order format 2 writes them (from glyphsLib, see the module notes).
const GLYPH_ORDER: &[&str] = &[
    "color",
    "export",
    "glyphname",
    "production",
    "lastChange",
    "layers",
    "locked",
    "leftKerningGroup",
    "leftMetricsKey",
    "widthMetricsKey",
    "rightKerningGroup",
    "rightMetricsKey",
    "vertWidthMetricsKey",
    "note",
    "topKerningGroup",
    "topMetricsKey",
    "bottomKerningGroup",
    "bottomMetricsKey",
    "unicode",
    "script",
    "category",
    "subCategory",
    "userData",
    "partsSettings",
];
const LAYER_ORDER: &[&str] = &[
    "anchors",
    "annotations",
    "associatedMasterId",
    "background",
    "backgroundImage",
    "color",
    "components",
    "guideLines",
    "hints",
    "layerId",
    "leftMetricsKey",
    "rightMetricsKey",
    "widthMetricsKey",
    "name",
    "paths",
    "userData",
    "vertOrigin",
    "vertWidth",
    "visible",
    "width",
];
const MASTER_ORDER: &[&str] = &[
    "alignmentZones",
    "ascender",
    "capHeight",
    "custom",
    "customValue",
    "customValue1",
    "customValue2",
    "customValue3",
    "customParameters",
    "descender",
    "guideLines",
    "horizontalStems",
    "iconName",
    "id",
    "italicAngle",
    "name",
    "userData",
    "verticalStems",
    "visible",
    "weight",
    "weightValue",
    "width",
    "widthValue",
    "xHeight",
];
const INSTANCE_ORDER: &[&str] = &[
    "active",
    "exports",
    "customParameters",
    "interpolationCustom",
    "interpolationCustom1",
    "interpolationCustom2",
    "interpolationCustom3",
    "interpolationWeight",
    "interpolationWidth",
    "instanceInterpolations",
    "isBold",
    "isItalic",
    "linkStyle",
    "manualInterpolation",
    "name",
    "userData",
    "weightClass",
    "widthClass",
];

/// How many axes version 2 can hold.
const SLOTS: usize = 6;
/// A master's axis values, axis by axis.
pub(crate) const MASTER_SLOTS: [&str; SLOTS] = ["weightValue", "widthValue", "customValue", "customValue1", "customValue2", "customValue3"];
/// An instance's axis values, axis by axis.
pub(crate) const INSTANCE_SLOTS: [&str; SLOTS] =
    ["interpolationWeight", "interpolationWidth", "interpolationCustom", "interpolationCustom1", "interpolationCustom2", "interpolationCustom3"];
/// The value an axis has when its key is left out.
const SLOT_DEFAULTS: [f64; SLOTS] = [100.0, 100.0, 0.0, 0.0, 0.0, 0.0];
/// The axes without an `Axes` parameter (glyphsLib's default definitions; its tag rule for the
/// further custom axes).
const SLOT_AXES: [(&str, &str); SLOTS] =
    [("Weight", "wght"), ("Width", "wdth"), ("Custom", "XXXX"), ("Custom1", "XXX3"), ("Custom2", "XXX4"), ("Custom3", "XXX5")];

/// [`finish`], then the keys in `order` by their place in it. A key not in `order` goes just
/// before the first listed key that sorts after it, so the result is still a total order.
fn finish_ordered(entries: Vec<(Str, Value)>, extra: &Extra, order: &[&str]) -> Dict {
    let mut d = finish(entries, extra);
    let rank = |k: &str| -> (usize, String) {
        match order.iter().position(|o| *o == k) {
            Some(i) => (2 * i + 1, String::new()),
            None => {
                let j = order.iter().position(|o| o.as_bytes() > k.as_bytes()).unwrap_or(order.len());
                (2 * j, k.to_string())
            }
        }
    };
    d.entries.sort_by_cached_key(|(k, _)| rank(k.as_str()));
    d
}

fn fmt(f: f64) -> String {
    canonical_number(Num::Float(f))
}

/// The numbers of a string such as `"{1, 0, 0, 1, 10, 0}"`, if it has exactly `n`.
pub(crate) fn braced_numbers(s: &str, n: usize) -> Option<Vec<f64>> {
    let inner = s.trim().strip_prefix('{')?.strip_suffix('}')?;
    let nums: Vec<f64> = inner.split(',').map(|p| p.trim().parse::<f64>().ok().filter(|f| f.is_finite())).collect::<Option<_>>()?;
    (nums.len() == n).then_some(nums)
}

pub(crate) fn braced(nums: &[f64]) -> String {
    format!("{{{}}}", nums.iter().map(|f| fmt(*f)).collect::<Vec<_>>().join(", "))
}

/// The string to write for `nums`: the one the file had, if it still reads as them, or the
/// canonical one.
fn spelled(kept: Option<&Value>, nums: &[f64]) -> String {
    match kept.and_then(Value::as_str) {
        Some(s) if braced_numbers(s, nums.len()).as_deref() == Some(nums) => s.to_string(),
        _ => braced(nums),
    }
}

/// Version 2 keeps these names at the top level; the model keeps them as properties.
pub(crate) const NAMES: [(&str, &str, bool); 5] = [
    ("copyright", "copyrights", true),
    ("designer", "designers", true),
    ("designerURL", "designerURL", false),
    ("manufacturer", "manufacturers", true),
    ("manufacturerURL", "manufacturerURL", false),
];

/// The font information of a version 2 root: names, parameters, settings, date and user data.
fn take_font_info(root: &mut Dict) -> FontInfo {
    let mut properties = Properties::default();
    for (key, property, localized) in NAMES {
        if root.get(key).is_some_and(|v| crate::info::set_v2_name(&mut properties, property, v, localized)) {
            take(root, key);
        }
    }
    let mut settings = Settings::default();
    crate::info::take_settings_keys(root, &mut settings);
    FontInfo {
        properties,
        params: crate::info::take_params(root),
        settings,
        date: crate::take_plain_string(root, "date"),
        user_data: crate::info::take_user_data(root),
        style_map_stated: None,
        location_labels: Vec::new(),
        variation_sequences: Vec::new(),
    }
}

/// Properties version 2 keeps in parameters of these names (glyphsLib's
/// `GLYPHS_UFO_CUSTOM_PARAMS_GLYPHS3_PROPERTIES`): (parameter, property).
const NAME_PARAMS: [(&str, &str); 8] = [
    ("description", "descriptions"),
    ("license", "licenses"),
    ("licenseURL", "licenseURL"),
    ("sampleText", "sampleTexts"),
    ("trademark", "trademarks"),
    ("uniqueID", "uniqueID"),
    ("vendorID", "vendorID"),
    ("versionString", "versionString"),
];

/// The font's parameters as version 2 holds them: [`params_with_axes`] (which says what `stated`
/// is), then the properties version 2 keeps in parameters ([`NAME_PARAMS`]) where the font has no
/// parameter of that name, and `Color Palettes` as version 2 holds it
/// ([`crate::palettes::for_version`]).
fn v2_params(font: &Font, stated: usize) -> Result<Params> {
    let mut params = params_with_axes(font, stated)?.into_owned();
    for (name, property) in NAME_PARAMS {
        if params.get(name).is_none()
            && let Some(v) = font.info.properties.get(property).and_then(one_text)
        {
            params.0.push(Param::new(name, string(v)));
        }
    }
    Ok(crate::palettes::for_version(&params, 2).into_owned())
}

/// Palettes whose colours are lists of numbers, with each colour as a string of its numbers;
/// `None` when any colour is in another form.
pub(crate) fn palettes_v2(v: &Value) -> Option<Value> {
    let mut changed = false;
    let mut palettes = Vec::new();
    for palette in &v.as_array()?.items {
        let mut colours = Vec::new();
        for c in &palette.as_array()?.items {
            match c {
                Value::String(_) => colours.push(c.clone()),
                Value::Array(a) => {
                    let parts: Vec<String> = a.items.iter().map(|n| n.as_num().map(canonical_number)).collect::<Option<_>>()?;
                    colours.push(string(&parts.join(",")));
                    changed = true;
                }
                _ => return None,
            }
        }
        palettes.push(list(colours));
    }
    changed.then(|| list(palettes))
}

/// The font's properties version 2 cannot hold, one line each: those without a key or
/// parameter, other languages than the default, and those whose parameter the font already has.
pub(crate) fn property_losses(font: &Font) -> Vec<String> {
    let mut out = Vec::new();
    for p in &font.info.properties.0 {
        // The family name has a key of its own.
        let family = p.key == FAMILY_NAMES && default_text(p) == Some(font.family_name.as_str());
        let top = family || NAMES.iter().any(|(_, k, _)| *k == p.key);
        let param = NAME_PARAMS.iter().find(|(_, k)| *k == p.key).map(|(n, _)| *n);
        if !top && param.is_none() {
            out.push(format!("property `{}` (no key in format version 2)", p.key));
            continue;
        }
        if let Some(n) = param
            && font.info.params.get(n).is_some()
        {
            out.push(format!("property `{}` (the `{n}` parameter is already set)", p.key));
            continue;
        }
        let others = other_values(p);
        if others > 0 {
            out.push(format!("property `{}`: values other than the default one ({others})", p.key));
        }
    }
    out
}

/// What version 2 has no key for among the masters' design data, one line each: every metric but the
/// plain ones of [`KINDS`], the stems' names and filters, the numbers, and settings only later
/// versions have.
pub(crate) fn design_losses(font: &Font) -> Vec<String> {
    let mut out = Vec::new();
    let mut taken = [false; KINDS.len()];
    for m in font.metrics.iter() {
        let slot = KINDS.iter().position(|k| m.kind == *k && m.name.is_none() && m.filter.is_none()).and_then(|i| taken.get_mut(i));
        match slot {
            Some(slot) if !*slot => *slot = true,
            _ => {
                let name = m.name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&m.kind);
                let filter = m.filter.as_deref().map(|f| format!(" (for `{f}`)")).unwrap_or_default();
                out.push(format!("metric `{name}`{filter} (no key in format version 2)"));
            }
        }
    }
    let named = font.stems.iter().filter(|s| !s.name.is_empty() || s.filter.is_some()).count();
    if named > 0 {
        out.push(format!("the stems' names and filters ({named} {stems})", stems = glyphcraft_model::noun(named, "stem", "stems")));
    }
    if !font.numbers.is_empty() {
        out.push(format!("the font's numbers ({})", font.numbers.len()));
    }
    for key in font.info.settings.extra.of(Family::Glyphs).map(|e| e.key.as_str()).filter(|k| !k.starts_with(crate::LAYOUT_KEY)) {
        out.push(format!("setting `{key}` (no key in format version 2)"));
    }
    out
}

/// [`take_font_info`] in reverse. A property version 2 has no key for is not written
/// ([`property_losses`]).
fn push_font_info(e: &mut Vec<(Str, Value)>, font: &Font, stated: usize) -> Result<()> {
    crate::push_font_info_common(e, font, &v2_params(font, stated)?);
    for (key, property, _) in NAMES {
        if let Some(v) = font.info.properties.get(property).and_then(crate::info::one_text) {
            e.push((key.into(), v));
        }
    }
    e.extend(crate::info::settings_entries(&font.info.settings)?);
    Ok(())
}

pub(crate) fn read_font(mut root: Dict) -> Result<Font> {
    let app_version = crate::take_app_version(&mut root);
    let mut font_info = take_font_info(&mut root);
    let family_name = crate::take_family_name(&mut root)?;
    let units_per_em = take(&mut root, "unitsPerEm").map(|v| as_u16(&v, "unitsPerEm")).transpose()?.unwrap_or(crate::DEFAULT_UNITS_PER_EM);
    let version_major = take(&mut root, "versionMajor").map(|v| as_u16(&v, "versionMajor")).transpose()?.unwrap_or(0);
    let version_minor = take(&mut root, "versionMinor").map(|v| as_u16(&v, "versionMinor")).transpose()?.unwrap_or(0);
    let master_values = match take(&mut root, "fontMaster") {
        Some(v) => as_items(v, "fontMaster")?,
        None => Vec::new(),
    };
    let axes = Axes::from(axes_of(&font_info.params, &master_values, root.get("instances")));
    let n = axes.len();
    let stem_layout = stem_layout(&master_values);
    let read: Vec<(Master, [bool; 6])> = master_values
        .into_iter()
        .enumerate()
        .map(|(i, m)| read_master(m, &format!("fontMaster[{i}]"), n, stem_layout.is_some()))
        .collect::<Result<_>>()?;
    // A vertical metric no master states has no definition: the font means the format's
    // default for it (glyphsLib's, which compilers apply), and writing leaves the key out again.
    // The baseline and the italic angle are always defined. A master that leaves out one that another
    // states has no value for it.
    let keep: Vec<bool> =
        (0..KINDS.len()).map(|i| i == BASELINE || i == ITALIC || read.iter().any(|(_, present)| present.get(i) == Some(&true))).collect();
    let mut left_out: Vec<Vec<&str>> = Vec::with_capacity(read.len());
    let masters: Vec<Master> = read
        .into_iter()
        .map(|(mut m, present)| {
            // An unset one is a key without a number, which the master keeps.
            let out = |((kind, key), present): ((&&'static str, &Option<&str>), bool)| {
                key.filter(|key| !present && *kind != metric::ITALIC_ANGLE && m.extra.get(Family::Glyphs, key).is_none())?;
                Some(*kind)
            };
            left_out.push(KINDS.iter().zip(&KEYS).zip(present).filter_map(out).collect());
            // Just read, so they are in the order of the kinds.
            m.metric_values = Keyed::as_read(m.metric_values.values().zip(&keep).filter(|(_, k)| **k).map(|(v, _)| *v).collect());
            guide_data::renumber_lines(&mut m, |i| keep.get(i).filter(|k| **k).map(|_| keep.iter().take(i).filter(|k| **k).count()));
            m
        })
        .collect();
    let instances = design::take_checked(&mut root, "instances", |v| read_instance(v, n), |i| write_instance(i, &axes).ok());
    let stems = match stem_layout {
        Some((h, v)) => {
            let def = |horizontal| StemDef { horizontal, ..Default::default() };
            std::iter::repeat_n(def(true), h).chain(std::iter::repeat_n(def(false), v)).collect()
        }
        None => Default::default(),
    };
    let glyphs = match take(&mut root, "glyphs") {
        Some(v) => as_items(v, "glyphs")?
            .into_iter()
            .enumerate()
            .map(|(i, g)| read_glyph(g, &format!("glyphs[{i}]")).map(Arc::new))
            .collect::<Result<Vec<_>>>()?,
        None => Vec::new(),
    };
    let kerning = Kerning { ltr: take_kern_table(&mut root, "kerning"), vertical: take_kern_table(&mut root, "vertKerning"), ..Default::default() };
    let mut features = take_features(&mut root, "name");
    let groups = crate::groups::take_groups(&mut features.classes, &mut font_info.user_data);
    crate::uvs::take(&mut font_info);
    let display_strings = take_strings(&mut root, "DisplayStrings");
    let note = take_note(&mut root);
    let mut font = Font {
        source: Source { format: SourceFormat::Glyphs, glyphs_version: Some(2), app_version, ..Default::default() },
        family_name,
        units_per_em,
        version_major,
        version_minor,
        axes,
        instances: Arc::new(instances),
        metrics: KINDS.iter().zip(&keep).filter(|(_, k)| **k).map(|(kind, _)| MetricDef::new(kind)).collect(),
        stems,
        numbers: Default::default(),
        masters: Arc::new(masters),
        glyphs: GlyphTable::from_glyphs(glyphs),
        info: Arc::new(font_info),
        kerning: Arc::new(kerning),
        features: Arc::new(features),
        groups: Arc::new(groups),
        display_strings: Arc::new(display_strings),
        note,
        files: Arc::default(),
        bitmap_strikes: Arc::default(),
        scans: Arc::default(),
        extra: Arc::new(into_extra(root)),
    };
    for (m, kinds) in Arc::make_mut(&mut font.masters).iter_mut().zip(&left_out).filter(|(_, kinds)| !kinds.is_empty()) {
        for def in font.metrics.iter().filter(|d| kinds.contains(&d.kind.as_str())) {
            m.metric_values.take(def.id);
        }
    }
    Ok(font)
}

/// A master, with which of the [`KEYS`] it states.
fn read_master(v: Value, at: &str, axes: usize, stems: bool) -> Result<(Master, [bool; 6])> {
    let mut d = crate::as_dict(v, at)?;
    let id = opt_string(&mut d, "id", at)?.ok_or_else(|| bad(at, "a master has no id"))?;
    let mut values: Vec<MetricValue> = Vec::with_capacity(KINDS.len());
    let mut present = [false; 6];
    for (key, slot) in KEYS.iter().zip(present.iter_mut()) {
        let pos = match key.and_then(|k| Some((k, take(&mut d, k)?))) {
            // No value: kept as written, so that saving gives it back.
            Some((k, v)) if crate::lenient::is_unset(&v) => {
                d.entries.push((k.into(), v));
                0.0
            }
            Some((k, v)) => {
                *slot = true;
                as_f64(&v, &format!("{at}.{k}"))?
            }
            None => 0.0,
        };
        values.push(MetricValue { pos, over: 0.0 });
    }
    // Each zone becomes the overshoot of the first metric at its position that has none yet.
    let (mut leftover, mut zones) = (Vec::new(), Vec::new());
    if let Some(list) = take(&mut d, "alignmentZones") {
        for z in as_items(list, &format!("{at}.alignmentZones"))? {
            let parsed = z.as_str().and_then(|s| braced_numbers(s, 2));
            let slot = parsed.as_ref().and_then(|p| {
                let (pos, size) = (*p.first()?, *p.get(1)?);
                // Only a metric the master states (or the baseline) takes a zone.
                let stated = |i: usize| i == BASELINE || present.get(i) == Some(&true);
                let i = values.iter().enumerate().position(|(i, v)| i != ITALIC && stated(i) && v.pos == pos && v.over == 0.0)?;
                Some((i, size))
            });
            match (slot, parsed.as_deref()) {
                (Some((i, size)), _) if size != 0.0 && size.abs() <= MAX_COORDINATE => {
                    if let Some(v) = values.get_mut(i) {
                        v.over = size;
                    }
                }
                (_, Some([pos, size])) => zones.push(AlignmentZone { pos: *pos, size: *size }),
                _ => leftover.push(z),
            }
        }
    }
    if !leftover.is_empty() {
        d.entries.push(("alignmentZones".into(), Value::Array(Array { items: leftover, layout: Layout::Multiline, ..Default::default() })));
    }
    let (icon, visible) = crate::take_master_display(&mut d)?;
    let location = take_slots(&mut d, &MASTER_SLOTS, axes);
    let name_parts = NameParts { weight: take_text(&mut d, "weight"), width: take_text(&mut d, "width"), custom: take_text(&mut d, "custom") };
    let mut stem_values = Vec::new();
    if stems {
        stem_values = design::take_values(&mut d, "horizontalStems");
        stem_values.extend(design::take_values(&mut d, "verticalStems"));
    }
    let guides =
        design::with_own_reference(&mut d, "guideLines", GUIDE_ALIGNMENT, |d| design::take_checked(d, "guideLines", read_guide, write_guide));
    let properties = crate::info::take_properties(&mut d);
    let params = crate::info::take_params(&mut d);
    let user_data = crate::info::take_user_data(&mut d);
    let italic = values.get(5).is_some_and(|v| v.pos != 0.0);
    let derived = derived_name(&params, &name_parts, italic);
    let name = match d.get("name") {
        // A name the reference would derive anyway stays as written (the writer leaves it out).
        Some(v) => match v.as_str().filter(|s| usable_name(s)).map(str::to_string) {
            Some(n) => {
                if n != derived && same_text(v, &string(&n)) {
                    take(&mut d, "name");
                }
                n
            }
            None => String::new(),
        },
        None if usable_name(&derived) => derived,
        None => String::new(),
    };
    let master = Master {
        id,
        name,
        location: PerAxis::as_read(location),
        metric_values: Keyed::as_read(values),
        icon,
        visible,
        name_parts,
        stem_values: Keyed::as_read(stem_values),
        zones,
        guides,
        properties,
        params,
        user_data,
        extra: into_extra(d),
        ..Default::default()
    };
    Ok((master, present))
}

pub(crate) fn hex_code_points(v: &Value) -> Option<Vec<u32>> {
    let text = match v {
        Value::String(s) => s.as_str().to_string(),
        Value::Number(n) => match n.value() {
            Num::Int(i) => i.to_string(),
            Num::Float(_) => return None,
        },
        _ => return None,
    };
    text.split(',').map(|h| u32::from_str_radix(h.trim(), 16).ok()).collect()
}

fn read_glyph(v: Value, at: &str) -> Result<Glyph> {
    let mut d = crate::as_dict(v, at)?;
    let name = opt_string(&mut d, "glyphname", at)?.ok_or_else(|| bad(at, "a glyph has no glyphname"))?;
    let at = format!("glyph `{name}`");
    let mut unicodes = Vec::new();
    // Code points the writer would spell otherwise (`97` for `0097`) keep their spelling beside
    // the values; those that are not hexadecimal are kept as written.
    if let Some(v) = take(&mut d, "unicode") {
        match hex_code_points(&v) {
            Some(u) if write_unicode(&u).as_ref() == Some(&v) => unicodes = u,
            Some(u) if !u.is_empty() => {
                unicodes = u;
                d.entries.push(("unicode".into(), v));
            }
            _ => d.entries.push(("unicode".into(), v)),
        }
    }
    let export = take(&mut d, "export").map(|v| crate::as_bool01(&v, &format!("{at}.export"))).transpose()?.unwrap_or(true);
    let kern_groups = take_kern_groups(&mut d, KERN_GROUP_KEYS, &at)?;
    let info = crate::glyph::take_glyph_info(&mut d, 2);
    let layers = match take(&mut d, "layers") {
        Some(v) => as_items(v, &at)?.into_iter().map(|l| read_layer(l, &at)).collect::<Result<_>>()?,
        None => Vec::new(),
    };
    Ok(Glyph { name, unicodes, export, kern_groups, info: glyphcraft_model::Rare::new(info), layers, file_name: None, extra: into_extra(d) })
}

/// How version 2 reads and writes the shapes and anchors of a background.
const SHAPES: crate::layer::Shapes = crate::layer::Shapes { take: take_shapes, push: push_shapes, finish: finish_layer };

fn finish_layer(entries: Vec<(Str, Value)>, extra: &Extra) -> Dict {
    finish_ordered(entries, extra, LAYER_ORDER)
}

/// A background's `paths`, `components` and `anchors`; an empty list stays as written.
fn take_shapes(d: &mut Dict, _version: u32) -> Option<(Vec<Shape>, Vec<Anchor>)> {
    let filled = |d: &Dict, k: &str| matches!(d.get(k), Some(Value::Array(a)) if !a.items.is_empty());
    let mut shapes = Vec::new();
    if filled(d, "paths") {
        shapes.extend(as_items(take(d, "paths")?, "paths").ok()?.into_iter().map(|p| read_path(p.clone()).unwrap_or_else(|| raw(p))));
    }
    if filled(d, "components") {
        shapes.extend(as_items(take(d, "components")?, "components").ok()?.into_iter().map(|c| read_component(c.clone()).unwrap_or_else(|| raw(c))));
    }
    let anchors = if filled(d, "anchors") {
        as_items(take(d, "anchors")?, "anchors")
            .ok()?
            .into_iter()
            .map(|a| read_anchor(a, "background").ok().filter(crate::layer::anchor_in_range))
            .collect::<Option<_>>()?
    } else {
        Vec::new()
    };
    Some((shapes, anchors))
}

/// Paths and components as version 2's two lists (paths first), and the anchors.
fn push_shapes(e: &mut Vec<(Str, Value)>, shapes: &[Shape], anchors: &[Anchor], at: &str, _version: u32) -> Result<()> {
    let (mut paths, mut components) = (Vec::new(), Vec::new());
    for s in shapes {
        match s {
            Shape::Path(p) => paths.push(write_path(p, at)?),
            Shape::Component(c) => components.push(write_component(c, at)?),
            Shape::Raw(r) if r.family == Family::Glyphs => {
                if crate::shape_places::in_paths(s) {
                    paths.push(r.value.clone());
                } else {
                    components.push(r.value.clone());
                }
            }
            Shape::Raw(_) => return Err(GlyphsError::Unsupported(format!("{at}: a shape read from another format"))),
            Shape::Image(_) => return Err(GlyphsError::Unsupported(format!("{at}: an image among the shapes in format version 2"))),
        }
    }
    if !paths.is_empty() {
        e.push(("paths".into(), list(paths)));
    }
    if !components.is_empty() {
        e.push(("components".into(), list(components)));
    }
    if !anchors.is_empty() {
        e.push(("anchors".into(), list(anchors.iter().map(write_anchor).collect())));
    }
    Ok(())
}

pub(crate) fn read_layer(v: Value, at: &str) -> Result<Layer> {
    let mut d = crate::as_dict(v, at)?;
    let id = opt_string(&mut d, "layerId", at)?.ok_or_else(|| bad(at, "a layer has no layerId"))?;
    let at = format!("{at} layer `{id}`");
    let master = opt_string(&mut d, "associatedMasterId", &at)?.unwrap_or_else(|| id.clone());
    let width = take(&mut d, "width").map(|v| as_f64(&v, &format!("{at}.width"))).transpose()?.unwrap_or(crate::DEFAULT_LAYER_WIDTH);
    let mut shapes = Vec::new();
    if let Some(v) = take(&mut d, "paths") {
        shapes.extend(as_items(v, &at)?.into_iter().map(|p| read_path(p.clone()).unwrap_or_else(|| raw(p))));
    }
    if let Some(v) = take(&mut d, "components") {
        shapes.extend(as_items(v, &at)?.into_iter().map(|c| read_component(c.clone()).unwrap_or_else(|| raw(c))));
    }
    let anchors = match take(&mut d, "anchors") {
        Some(v) => as_items(v, &at)?.into_iter().map(|a| read_anchor(a, &at)).collect::<Result<_>>()?,
        None => Vec::new(),
    };
    let info = crate::layer::take_layer_info(&mut d, 2, &SHAPES);
    Ok(Layer { id, master, width, shapes, anchors, info: glyphcraft_model::Rare::new(info), extra: into_extra(d) })
}

fn raw(value: Value) -> Shape {
    Shape::Raw(RawShape::new(Family::Glyphs, value))
}

/// The key under which a node keeps its string as read, when the writer would write another one.
const NODE_LAYOUT: &str = "com.glyphcraft.glyphsLayout.node";

/// A node string `"x y TYPE[ SMOOTH][ {attributes}]"`. One the writer would write otherwise
/// (`131.0`, more spaces) stays beside the node ([`NODE_LAYOUT`]). `None` when it does not read;
/// the caller then keeps the path as written.
fn read_node(v: &Value) -> Option<Node> {
    let s = v.as_str()?;
    let mut rest = s.trim();
    let mut word = || {
        let (word, after) = rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len()));
        rest = after.trim_start();
        word
    };
    let x = word().parse::<f64>().ok().filter(|f| f.is_finite())?;
    let y = word().parse::<f64>().ok().filter(|f| f.is_finite())?;
    let kind = match word() {
        "LINE" => NodeKind::Line,
        "CURVE" => NodeKind::Curve,
        "QCURVE" => NodeKind::QCurve,
        "OFFCURVE" => NodeKind::OffCurve,
        _ => return None,
    };
    let (smooth, attr) = match rest.strip_prefix("SMOOTH") {
        Some(after) => (true, after.trim_start()),
        None => (false, rest),
    };
    let mut node = Node::new(x, y, kind);
    node.smooth = smooth;
    if !attr.is_empty() {
        if !attr.starts_with('{') {
            return None;
        }
        let mut value = glyphcraft_plist::openstep::parse_value(attr).ok()?;
        if let Value::Dict(d) = &mut value {
            crate::unread::drop_records(d);
        }
        let info = crate::shape::node_attr_fields(&value, 2).unwrap_or_else(|| {
            let mut i = NodeInfo::default();
            i.extra.push(Family::Glyphs, "attr", value);
            i
        });
        node.info = glyphcraft_model::Rare::new(info);
    }
    // The text as written, too: a string spelled with other escapes is kept.
    let spelled_otherwise = matches!(v, Value::String(t) if t.spelling().is_some());
    let same = node_string(&node) == s && (!spelled_otherwise || crate::layer::same_text(&Value::String(Str::new(node_string(&node))), v, 2));
    if !same {
        node.info.extra.push(Family::Native, NODE_LAYOUT, v.clone());
    }
    Some(node)
}

/// A node's string: the one the file had, while it still reads as the node, or the writer's.
fn node_value(n: &Node) -> Value {
    if let Some(source) = n.info.extra.get(Family::Native, NODE_LAYOUT) {
        // As text: the node may have types in its user data that the string has none of.
        let same = read_node(source).is_some_and(|read| node_string(&read) == node_string(n));
        let kept = std::collections::HashMap::from([("node", source)]);
        let used: &[&str] = if same { &["node"] } else { &[] };
        crate::kept::record(&kept, used);
        if same {
            return source.clone();
        }
    }
    Value::String(Str::new(node_string(n)))
}

/// A dictionary on one line, entries separated by line breaks, as a node string holds it.
fn inline_dict(v: &Value) -> String {
    let mut out = String::new();
    let Value::Dict(d) = v else {
        glyphcraft_plist::openstep::write_value(&mut out, v, Dialect::Glyphs2);
        return out;
    };
    out.push('{');
    for (i, (k, v)) in d.entries.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        glyphcraft_plist::openstep::write_value(&mut out, &Value::String(k.clone()), Dialect::Glyphs2);
        out.push_str(" = ");
        glyphcraft_plist::openstep::write_value(&mut out, v, Dialect::Glyphs2);
        out.push(';');
    }
    out.push('}');
    out
}

fn node_string(n: &Node) -> String {
    let kind = match n.kind {
        NodeKind::Line => "LINE",
        NodeKind::Curve => "CURVE",
        NodeKind::QCurve => "QCURVE",
        NodeKind::OffCurve => "OFFCURVE",
    };
    let smooth = if n.smooth { " SMOOTH" } else { "" };
    let mut s = format!("{} {} {kind}{smooth}", fmt(n.x), fmt(n.y));
    if let Some(attr) = crate::shape::write_node_attr(&n.info, 2) {
        s.push(' ');
        s.push_str(&inline_dict(&attr));
    }
    s
}

pub(crate) fn read_path(v: Value) -> Option<Shape> {
    let Value::Dict(mut d) = v else { return None };
    let closed = crate::as_bool01(&take(&mut d, "closed")?, "closed").ok()?;
    let mut nodes = as_items(take(&mut d, "nodes")?, "nodes").ok()?.iter().map(read_node).collect::<Option<Vec<_>>>()?;
    if closed && !nodes.is_empty() {
        nodes.rotate_right(1);
    }
    let info = if d.is_empty() {
        glyphcraft_model::Rare::default()
    } else {
        glyphcraft_model::Rare::new(PathInfo { locked: crate::layer::take_flag(&mut d, "locked", 2), ..Default::default() })
    };
    let path = Path { id: Default::default(), closed, nodes, info, extra: into_extra(d) };
    path.to_bez().ok()?;
    Some(Shape::Path(path))
}

fn read_component(v: Value) -> Option<Shape> {
    let Value::Dict(mut d) = v else { return None };
    let glyph = take(&mut d, "name")?.as_str()?.to_string();
    let m = match d.get("transform") {
        Some(t) => {
            let n = braced_numbers(t.as_str()?, 6)?;
            let m: [f64; 6] = n.try_into().ok()?;
            // A transform not written canonically stays in `extra` beside the values.
            if t.as_str() == Some(braced(&m).as_str()) {
                take(&mut d, "transform");
            }
            m
        }
        None => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    };
    let info =
        if d.is_empty() { glyphcraft_model::Rare::default() } else { glyphcraft_model::Rare::new(crate::shape::take_component_info(&mut d, 2)) };
    Some(Shape::Component(Component { id: Default::default(), glyph, transform: Transform::Matrix(m), info, extra: into_extra(d) }))
}

fn read_anchor(v: Value, at: &str) -> Result<Anchor> {
    let mut d = crate::as_dict(v, at)?;
    let name = opt_string(&mut d, "name", at)?.unwrap_or_default();
    let (x, y) = match d.get("position").and_then(Value::as_str).and_then(|s| braced_numbers(s, 2)) {
        Some(p) => {
            let (x, y) = (p.first().copied().unwrap_or(0.0), p.get(1).copied().unwrap_or(0.0));
            if d.get("position").and_then(Value::as_str) == Some(braced(&[x, y]).as_str()) {
                take(&mut d, "position");
            }
            (x, y)
        }
        None => (0.0, 0.0),
    };
    let info = if d.is_empty() { glyphcraft_model::Rare::default() } else { glyphcraft_model::Rare::new(crate::shape::take_anchor_info(&mut d, 2)) };
    Ok(Anchor { name, x, y, info, extra: into_extra(d) })
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

/// Code points as version 2 writes them: bare when the hexadecimal text has no letters and no
/// leading zero (it reads as a number then), otherwise as a string.
fn write_unicode(u: &[u32]) -> Option<Value> {
    if u.is_empty() {
        return None;
    }
    let text = u.iter().map(|c| format!("{c:04X}")).collect::<Vec<_>>().join(",");
    Some(match text.parse::<i64>() {
        Ok(i) if !text.starts_with('0') => Value::Number(Number::int(i)),
        _ => Value::String(Str::new(text)),
    })
}

pub(crate) fn write_font(font: &Font) -> Result<Dict> {
    let mut e: Vec<(Str, Value)> = Vec::new();
    if !font.family_name.is_empty() {
        e.push(("familyName".into(), string(&font.family_name)));
    }
    e.push(("unitsPerEm".into(), int(font.units_per_em)));
    e.push(("versionMajor".into(), int(font.version_major)));
    e.push(("versionMinor".into(), int(font.version_minor)));
    let masters = font.masters.iter().map(|m| write_master(font, m)).collect::<Result<Vec<_>>>()?;
    let instances = font.instances.iter().map(|i| write_instance(i, &font.axes)).collect::<Result<Vec<_>>>()?;
    let stated = stated_axes(font, &masters, &instances);
    push_font_info(&mut e, font, stated)?;
    e.push(("fontMaster".into(), list(masters)));
    e.push(("glyphs".into(), list(font.glyphs.iter().map(|g| write_glyph(g).map(Value::Dict)).collect::<Result<_>>()?)));
    push_features(&mut e, font, "name");
    push_ui_and_note(&mut e, font);
    if !instances.is_empty() {
        e.push(("instances".into(), list(instances)));
    }
    if !font.kerning.ltr.is_empty() {
        e.push(("kerning".into(), write_kern_table(&font.kerning.ltr)?));
    }
    if !font.kerning.vertical.is_empty() {
        e.push(("vertKerning".into(), write_kern_table(&font.kerning.vertical)?));
    }
    if !font.kerning.rtl.is_empty() {
        return Err(GlyphsError::Unsupported("right-to-left kerning in format version 2".into()));
    }
    Ok(finish(e, &crate::without_stale_v2_names(&font.info.properties, &font.extra)))
}

fn write_master(font: &Font, m: &Master) -> Result<Value> {
    let at = format!("master `{}`", m.id);
    let mut e = vec![("id".into(), string(&m.id))];
    let value = |kind: &str| font.metric(m, kind).unwrap_or_default();
    let derived = name_of_parts(font, m);
    let kept_name = m.extra.get(Family::Glyphs, "name");
    let name_differs = match kept_name {
        Some(kept) => kept.as_str() != Some(m.name.as_str()),
        None => m.name != derived,
    };
    // A kept name the reader took as the master's name is stale once the name changes: with the
    // name cleared it would be written in place of the field.
    let stale_name = kept_name.and_then(Value::as_str).is_some_and(|k| usable_name(k) && k != m.name);
    if !m.name.is_empty() && name_differs {
        e.push(("name".into(), string(&m.name)));
    }
    for (key, part) in [("weight", &m.name_parts.weight), ("width", &m.name_parts.width), ("custom", &m.name_parts.custom)] {
        design::push_text(&mut e, key, part);
    }
    push_slots(&mut e, &m.extra, &MASTER_SLOTS, &m.location.in_order(&font.axes), font.axes.len())?;
    let (mut h, mut v) = (Vec::new(), Vec::new());
    for (def, x) in font.stems.iter().zip(m.stem_values.in_order(&font.stems).iter()) {
        if def.horizontal { &mut h } else { &mut v }.push(num(*x, &at)?);
    }
    for (key, stems) in [("horizontalStems", h), ("verticalStems", v)] {
        if !stems.is_empty() {
            e.push((key.into(), list(stems)));
        }
    }
    if !m.guides.is_empty() {
        let guides =
            m.guides.iter().map(|g| write_guide(g).ok_or_else(|| bad(&at, "a guide position is not a finite number"))).collect::<Result<_>>()?;
        e.push(("guideLines".into(), list(guides)));
    }
    for (kind, key) in KINDS.iter().zip(KEYS) {
        // A metric the font has no definition of, or the master no value for, is no key (the format's default).
        let stated = |_: &&str| font.metrics.iter().find(|d| d.is_plain(kind)).is_some_and(|d| m.metric_values.on(d.id).is_some());
        let Some(key) = key.filter(stated) else { continue };
        let pos = value(kind).pos;
        // Stated as no value, which nothing has set since: the kept key is written.
        if pos == 0.0 && m.extra.get(Family::Glyphs, key).is_some_and(crate::lenient::is_unset) {
            continue;
        }
        if *kind != metric::ITALIC_ANGLE || pos != 0.0 {
            e.push((key.into(), num(pos, &at)?));
        }
    }
    if m.zones.iter().any(|z| !(z.pos.is_finite() && z.size.is_finite())) {
        return Err(bad(&at, "an alignment zone is not a finite number"));
    }
    // Zones: the overshoots of the vertical metrics, the master's other zones and the zones kept
    // as written, in descending order of position.
    let mut zones: Vec<(f64, Value)> = KINDS
        .iter()
        .filter(|k| **k != metric::ITALIC_ANGLE)
        .map(|k| value(k))
        .filter(|v| v.over != 0.0)
        .map(|v| (v.pos, Value::String(Str::new(braced(&[v.pos, v.over])))))
        .chain(m.zones.iter().map(|z| (z.pos, Value::String(Str::new(braced(&[z.pos, z.size]))))))
        .collect();
    if let Some(Value::Array(kept)) = m.extra.get(Family::Glyphs, "alignmentZones") {
        for z in &kept.items {
            let pos = z.as_str().and_then(|s| braced_numbers(s, 2)).and_then(|p| p.first().copied()).unwrap_or(f64::NEG_INFINITY);
            zones.push((pos, z.clone()));
        }
    }
    if !zones.is_empty() {
        zones.sort_by(|a, b| b.0.total_cmp(&a.0));
        e.push(("alignmentZones".into(), list(zones.into_iter().map(|(_, z)| z).collect())));
    }
    // The power-guide links of metric lines name a metric by its place in the list: here in [`KINDS`].
    let mut linked = m.clone();
    guide_data::renumber_lines(&mut linked, |i| {
        let plain = |d: &MetricDef, kind: &str| d.kind == kind && d.name.is_none() && d.filter.is_none();
        KINDS.iter().position(|kind| font.metrics.iter().position(|d| plain(d, kind)) == Some(i))
    });
    crate::push_master_info(&mut e, &linked, 2);
    Ok(Value::Dict(finish_ordered(e, &crate::without_key(&m.extra, "name", stale_name), MASTER_ORDER)))
}

fn write_glyph(g: &Glyph) -> Result<Dict> {
    crate::kept::in_glyph(&g.name, || write_glyph_in(g))
}

fn write_glyph_in(g: &Glyph) -> Result<Dict> {
    let at = format!("glyph `{}`", g.name);
    let mut e = vec![("glyphname".into(), string(&g.name))];
    // A spelling kept from reading, while it still reads as the code points. One that reads as
    // other code points is stale: with none left it would be written in place of the field.
    let spelling = g.extra.get(Family::Glyphs, "unicode");
    let kept = spelling.filter(|v| hex_code_points(v).as_deref() == Some(g.unicodes.as_slice())).cloned();
    let stale = kept.is_none() && spelling.and_then(hex_code_points).is_some_and(|u| !u.is_empty());
    if let Some(u) = kept.or_else(|| write_unicode(&g.unicodes)) {
        e.push(("unicode".into(), u));
    }
    if !g.export {
        e.push(("export".into(), int(0)));
    }
    push_kern_groups(&mut e, &g.kern_groups, KERN_GROUP_KEYS);
    crate::glyph::push_glyph_info(&mut e, &g.info, 2);
    e.push(("layers".into(), list(g.layers.iter().map(|l| write_layer(l, &at)).collect::<Result<_>>()?)));
    Ok(finish_ordered(e, &crate::without_key(&g.extra, "unicode", stale), GLYPH_ORDER))
}

pub(crate) fn write_layer(l: &Layer, at: &str) -> Result<Value> {
    let at = format!("{at} layer `{}`", l.id);
    let mut e = vec![("layerId".into(), string(&l.id))];
    if l.id != l.master {
        e.push(("associatedMasterId".into(), string(&l.master)));
    }
    e.push(("width".into(), num(l.width, &at)?));
    push_shapes(&mut e, &l.shapes, &l.anchors, &at, 2)?;
    crate::layer::push_layer_info(&mut e, &l.info, &[], 2, &SHAPES, &at)?;
    Ok(Value::Dict(finish_ordered(e, &l.extra, LAYER_ORDER)))
}

fn write_path(p: &Path, at: &str) -> Result<Value> {
    if p.nodes.iter().any(|n| !(n.x.is_finite() && n.y.is_finite())) {
        return Err(bad(at, "a node coordinate is not a finite number"));
    }
    let mut nodes: Vec<Value> = p.nodes.iter().map(node_value).collect();
    if p.closed && !nodes.is_empty() {
        nodes.rotate_left(1);
    }
    let mut e = vec![("closed".into(), int(i64::from(p.closed))), ("nodes".into(), list(nodes))];
    if p.info.locked {
        e.push(("locked".into(), int(1)));
    }
    Ok(Value::Dict(finish(e, &p.extra)))
}

fn write_component(c: &Component, at: &str) -> Result<Value> {
    let mut e = vec![("name".into(), string(&c.glyph))];
    let m = c.affine().as_coeffs();
    if m.iter().any(|f| !f.is_finite()) {
        return Err(bad(at, "a component transform is not a finite number"));
    }
    let spelling = c.extra.get(Family::Glyphs, "transform");
    if !c.transform.is_identity() {
        e.push(("transform".into(), Value::String(Str::new(spelled(spelling, &m)))));
    }
    // A spelling of another transform is stale: for the identity it would be written in place of
    // the field the writer leaves out.
    let stale = spelling.and_then(Value::as_str).and_then(|s| braced_numbers(s, m.len())).is_some_and(|n| n != m);
    crate::shape::push_component_info(&mut e, &c.info, 2, at)?;
    Ok(Value::Dict(finish(e, &crate::without_key(&c.extra, "transform", stale))))
}

fn write_anchor(a: &Anchor) -> Value {
    let mut e = vec![
        ("name".into(), string(&a.name)),
        ("position".into(), Value::String(Str::new(spelled(a.extra.get(Family::Glyphs, "position"), &[a.x, a.y])))),
    ];
    crate::shape::push_anchor_info(&mut e, &a.info, 2);
    Value::Dict(finish(e, &a.extra))
}

// ── axes, master names, stems, guides and instances ────────────────────────────────────────────

/// The font's axes: from the `Axes` parameter, or the default axes for as many slots as the
/// masters and instances use.
fn axes_of(params: &Params, masters: &[Value], instances: Option<&Value>) -> Vec<Axis> {
    if let Some(axes) = params.get("Axes").and_then(axes_from_param) {
        return axes;
    }
    let instances = instances.and_then(Value::as_array).map(|a| a.items.as_slice()).unwrap_or_default();
    default_axes(slots_used(masters, instances.iter()))
}

/// How many axes the masters and instances of a file state: up to the last axis key any has.
fn slots_used<'a>(masters: &'a [Value], instances: impl Iterator<Item = &'a Value>) -> usize {
    let stated =
        |v: &Value, keys: &[&str; SLOTS]| -> usize { v.as_dict().and_then(|d| keys.iter().rposition(|k| d.get(k).is_some())).map_or(0, |i| i + 1) };
    masters.iter().map(|m| stated(m, &MASTER_SLOTS)).chain(instances.map(|i| stated(i, &INSTANCE_SLOTS))).max().unwrap_or(0)
}

/// How many axes the reader finds stated in the file of `font` with these masters and instances: it
/// counts the axis keys of the instances it cannot read as well.
fn stated_axes(font: &Font, masters: &[Value], instances: &[Value]) -> usize {
    let unread = crate::unread::items(&font.extra, "instances");
    slots_used(masters, instances.iter().chain(unread.into_iter().map(|(_, v)| v)))
}

fn default_axes(n: usize) -> Vec<Axis> {
    SLOT_AXES.iter().take(n).map(|(name, tag)| Axis { name: (*name).into(), tag: (*tag).into(), ..Default::default() }).collect()
}

/// The axes an `Axes` parameter names (`{Name, Tag?, Hidden?}` each), if it is a list of no more
/// than version 2 can hold. A missing tag is glyphsLib's stand-in (`XXXX`, then `XXX<i>`). The axis
/// values follow the list's order, so an item that cannot be read is an axis too, and a key that
/// cannot be read stays as written.
fn axes_from_param(v: &Value) -> Option<Vec<Axis>> {
    let items = &v.as_array()?.items;
    if items.len() > SLOTS {
        return None;
    }
    let text = |d: &mut Dict, key: &str| -> Option<String> {
        let text = d.get(key).and_then(crate::info::text_of)?;
        take(d, key);
        Some(text)
    };
    let read = |(i, a): (usize, &Value)| -> Axis {
        let Some(mut d) = a.as_dict().cloned() else { return crate::unread_axis(a) };
        let name = text(&mut d, "Name").unwrap_or_default();
        let tag = match text(&mut d, "Tag") {
            Some(t) => t,
            None if d.get("Tag").is_some() => String::new(),
            None if i == 0 => "XXXX".into(),
            None => format!("XXX{i}"),
        };
        let hidden = d.get("Hidden").and_then(|h| h.as_bool().or_else(|| crate::as_bool01(h, "Hidden").ok()));
        if hidden.is_some() {
            take(&mut d, "Hidden");
        }
        Axis { name, tag, hidden: hidden.unwrap_or(false), extra: into_extra(d), ..Default::default() }
    };
    Some(items.iter().enumerate().map(read).collect())
}

fn axes_param_value(axes: &[Axis]) -> Value {
    let items = axes
        .iter()
        .map(|a| {
            if let Some(raw) = crate::unread::kept_axis(a) {
                return raw.clone();
            }
            let mut e = Vec::new();
            for (key, text) in [("Name", &a.name), ("Tag", &a.tag)] {
                // One that could not be read stays as written until it is set.
                if !text.is_empty() || a.extra.get(Family::Glyphs, key).is_none() {
                    e.push((key.into(), string(text)));
                }
            }
            if a.hidden {
                e.push(("Hidden".into(), int(1)));
            }
            Value::Dict(finish(e, &a.extra))
        })
        .collect();
    list(items)
}

/// The font's parameters as version 2 writes them: the `Axes` parameter is rewritten only when the
/// axes no longer match what it says, or without one it can read the axes the reader makes of the
/// `stated` axis keys alone ([`axes_of`]). An axis whose value every master and instance leaves out as the default
/// has no key, so the parameter has to name it (`docs/spec/30-source-formats.md` § 2.2, Fixed axes).
fn params_with_axes(font: &Font, stated: usize) -> Result<std::borrow::Cow<'_, Params>> {
    if font.axes.len() > SLOTS {
        return Err(GlyphsError::Unsupported(format!("{} axes in format version 2, which holds {SLOTS}", font.axes.len())));
    }
    let expected = font.info.params.get("Axes").and_then(axes_from_param).unwrap_or_else(|| default_axes(stated));
    if same_axes(&font.axes, &expected) {
        return Ok(std::borrow::Cow::Borrowed(&font.info.params));
    }
    let mut params = font.info.params.clone();
    if font.axes.is_empty() {
        params.remove("Axes");
    } else {
        let value = axes_param_value(&font.axes);
        match params.0.iter_mut().find(|p| p.name == "Axes" && !p.disabled) {
            Some(p) => p.value = value,
            None => params.0.insert(0, Param::new("Axes", value)),
        }
    }
    Ok(std::borrow::Cow::Owned(params))
}

/// Whether an `Axes` parameter says the same of both; ranges, maps and labels come from elsewhere.
fn same_axes(a: &[Axis], b: &[Axis]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (&a.name, &a.tag, a.hidden) == (&b.name, &b.tag, b.hidden))
}

/// Whether the font has an `Axes` parameter that cannot be read.
pub(crate) fn has_unread_axes(font: &Font) -> bool {
    font.info.params.get("Axes").is_some_and(|v| axes_from_param(v).is_none())
}

/// Whether the font's axes replace an `Axes` parameter that could not be read ([`params_with_axes`]).
pub(crate) fn replaces_unread_axes(font: &Font) -> bool {
    let stated = || -> Result<usize> {
        let masters = font.masters.iter().map(|m| write_master(font, m)).collect::<Result<Vec<_>>>()?;
        let instances = font.instances.iter().map(|i| write_instance(i, &font.axes)).collect::<Result<Vec<_>>>()?;
        Ok(stated_axes(font, &masters, &instances))
    };
    // A font that cannot be written loses nothing: its save fails.
    has_unread_axes(font) && stated().is_ok_and(|n| !same_axes(&font.axes, &default_axes(n)))
}

/// The number of horizontal and vertical stems, when every master has the same numbers and each
/// list reads and writes back the same.
fn stem_layout(masters: &[Value]) -> Option<(usize, usize)> {
    let count = |d: &Dict, key: &str| -> Option<usize> {
        let v = d.get(key)?;
        let mut alone = Dict::new();
        alone.entries.push((key.into(), v.clone()));
        let n = design::take_values(&mut alone, key).len();
        (n > 0).then_some(n)
    };
    let mut layout = None;
    for m in masters {
        let d = m.as_dict()?;
        let one = |key: &str| if d.get(key).is_some() { count(d, key) } else { Some(0) };
        let this = (one("horizontalStems")?, one("verticalStems")?);
        if layout.is_some_and(|l| l != this) {
            return None;
        }
        layout = Some(this);
    }
    layout.filter(|(h, v)| h + v > 0)
}

/// The location in the first `n` slots. A key at its default, or written in another way than
/// the writer would, stays in `d` and is written from there.
fn take_slots(d: &mut Dict, keys: &[&str; SLOTS], n: usize) -> Vec<f64> {
    keys.iter()
        .zip(SLOT_DEFAULTS)
        .take(n)
        .map(|(key, default)| {
            let Some(v) = d.get(key) else { return default };
            let Some(x) = v.as_num().map(Num::as_f64) else { return default };
            if x != default && num(x, key).is_ok_and(|w| same_text(&w, v)) {
                take(d, key);
            }
            x
        })
        .collect()
}

/// [`take_slots`] in reverse: a value is written unless it is the default or the kept key
/// already says it.
fn push_slots(e: &mut Vec<(Str, Value)>, extra: &Extra, keys: &[&str; SLOTS], location: &[f64], n: usize) -> Result<()> {
    for (i, (key, default)) in keys.iter().zip(SLOT_DEFAULTS).take(n).enumerate() {
        let x = location.get(i).copied().unwrap_or(default);
        let write = match extra.get(Family::Glyphs, key) {
            Some(kept) => kept.as_num().map_or(default, Num::as_f64) != x,
            None => x != default,
        };
        if write {
            e.push(((*key).into(), num(x, key)?));
        }
    }
    Ok(())
}

/// The name the reference gives a master that states none: its `Master Name` parameter, or its
/// name parts joined.
fn derived_name(params: &Params, parts: &NameParts, italic: bool) -> String {
    match params.get("Master Name").and_then(Value::as_str) {
        Some(n) => n.to_string(),
        None => parts.joined(italic),
    }
}

/// The name version 2 gives `m` where its file states none.
pub(crate) fn name_of_parts(font: &Font, m: &Master) -> String {
    derived_name(&m.params, &m.name_parts, font.metric(m, metric::ITALIC_ANGLE).unwrap_or_default().pos != 0.0)
}

/// Version 2's key of a guide's sidebearing reference.
pub(crate) const GUIDE_ALIGNMENT: &str = "alignment";

pub(crate) fn read_guide(v: &Value) -> Option<Guide> {
    let mut d = v.as_dict()?.clone();
    let mut g = Guide::default();
    if let Some(p) = take(&mut d, "position") {
        let n = braced_numbers(p.as_str()?, 2)?;
        (g.x, g.y) = (*n.first()?, *n.get(1)?);
    }
    design::take_guide_rest(&mut d, &mut g, GUIDE_ALIGNMENT)?;
    g.extra = into_extra(d);
    Some(g)
}

pub(crate) fn write_guide(g: &Guide) -> Option<Value> {
    let mut e = Vec::new();
    if (g.x, g.y) != (0.0, 0.0) {
        if !(g.x.is_finite() && g.y.is_finite()) {
            return None;
        }
        e.push(("position".into(), Value::String(Str::new(braced(&[g.x, g.y])))));
    }
    design::push_guide_rest(&mut e, g, GUIDE_ALIGNMENT)?;
    Some(Value::Dict(finish(e, &guide_follow::unknown_data(&g.extra))))
}

/// Whether a kept `active` or `exports` key says 0.
fn says_zero(v: Option<&Value>) -> bool {
    v.is_some_and(crate::is_zero)
}

fn read_instance(v: &Value, axes: usize) -> Option<Instance> {
    let mut d = v.as_dict()?.clone();
    let mut i = Instance { name: take_text(&mut d, "name").unwrap_or_default(), ..Default::default() };
    i.location = PerAxis::as_read(take_slots(&mut d, &INSTANCE_SLOTS, axes));
    // Both keys stay as written; the writer adds one only when the field changes.
    i.exports = !(says_zero(d.get("active")) || says_zero(d.get("exports")));
    design::take_instance_fields(&mut d, &mut i);
    i.properties = crate::info::take_properties(&mut d);
    i.params = crate::info::take_params(&mut d);
    i.user_data = crate::info::take_user_data(&mut d);
    i.extra = into_extra(d);
    Some(i)
}

fn write_instance(i: &Instance, axes: &[Axis]) -> Result<Value> {
    let mut e = Vec::new();
    if !i.name.is_empty() {
        e.push(("name".into(), string(&i.name)));
    }
    push_slots(&mut e, &i.extra, &INSTANCE_SLOTS, &i.location.in_order(axes), axes.len())?;
    let off: Vec<&str> = ["active", "exports"].into_iter().filter(|k| says_zero(i.extra.get(Family::Glyphs, k))).collect();
    if i.exports {
        e.extend(off.into_iter().map(|k| (k.into(), int(1))));
    } else if off.is_empty() {
        e.push(("exports".into(), int(0)));
    }
    design::push_instance_fields(&mut e, i)?;
    let (properties, params) = instance_names_v2(i);
    crate::info::push_properties(&mut e, &properties);
    crate::info::push_params(&mut e, &params);
    crate::info::push_user_data(&mut e, &i.user_data);
    Ok(Value::Dict(finish_ordered(e, &i.extra, INSTANCE_ORDER)))
}

/// Instance properties version 2 holds as parameters of these names (the names glyphsLib reads
/// a version 2 instance's names from): (property, parameter).
const INSTANCE_NAME_PARAMS: [(&str, &str); 10] = [
    ("familyNames", "familyName"),
    ("postscriptFontName", "postscriptFontName"),
    ("postscriptFullNames", "postscriptFullName"),
    ("styleMapFamilyNames", "styleMapFamilyName"),
    ("styleMapStyleNames", "styleMapStyleName"),
    ("preferredFamilyNames", "preferredFamilyName"),
    ("preferredSubfamilyNames", "preferredSubfamilyName"),
    ("compatibleFullNames", "compatibleFullName"),
    ("WWSFamilyName", "WWSFamilyName"),
    ("WWSSubfamilyName", "WWSSubfamilyName"),
];

/// Those of [`INSTANCE_NAME_PARAMS`] of which an export takes the default value alone: one in another language names nothing
/// for all languages, which a parameter would.
const DEFAULT_ALONE: [&str; 3] = ["familyNames", "styleMapFamilyNames", "styleMapStyleNames"];

/// An instance's properties and parameters as version 2 writes them: the names of
/// [`INSTANCE_NAME_PARAMS`] (their one value, [`one_text`]) as parameters, where the instance has no
/// parameter of that name; other properties stay a `properties` list, which only this app reads.
fn instance_names_v2(i: &Instance) -> (Properties, Params) {
    let mut params = i.params.clone();
    let mut properties = Properties::default();
    for p in &i.properties.0 {
        let name = INSTANCE_NAME_PARAMS.iter().find(|(k, _)| *k == p.key).map(|(_, n)| *n).filter(|n| params.get(n).is_none());
        let text = if DEFAULT_ALONE.contains(&p.key.as_str()) { default_text(p) } else { one_text(p) };
        match (name, text) {
            (Some(name), Some(v)) => params.0.push(Param::new(name, string(v))),
            _ => properties.0.push(p.clone()),
        }
    }
    (properties, params)
}

/// The instances' properties version 2 does not hold as parameters, and other languages of
/// those it does, one line each.
pub(crate) fn instance_property_losses(font: &Font) -> Vec<String> {
    let mut out = Vec::new();
    for i in font.instances.iter() {
        let (properties, _) = instance_names_v2(i);
        for p in &properties.0 {
            out.push(format!("instance `{}`: property `{}` (no parameter in format version 2)", i.name, p.key));
        }
        for p in i.properties.0.iter().filter(|p| !properties.0.iter().any(|q| q.key == p.key)) {
            let others = other_values(p);
            if others > 0 {
                out.push(format!("instance `{}`: property `{}`: values other than the default one ({others})", i.name, p.key));
            }
        }
    }
    out
}

// ── reading back ───────────────────────────────────────────────────────────────────────────────

/// Makes the font data of a document (`w`) and of the version 2 file written of it as read back (`r`)
/// equal where version 2 says the same in another way, or a report names the difference already
/// ([`property_losses`], [`design_losses`], [`instance_property_losses`]). A value without a
/// definition stays, so that it is a difference: version 2 has no place for it.
pub(crate) fn settle_read_back(w: &mut Font, r: &mut Font) {
    let axes = w.axes.len();
    // The axes themselves are compared.
    let own_axes = !has_unread_axes(w);
    {
        let info = Arc::make_mut(&mut w.info);
        for (name, property) in NAME_PARAMS {
            if info.params.get(name).is_none()
                && let Some(v) = info.properties.get(property).and_then(one_text)
            {
                let param = Param::new(name, string(v));
                info.params.0.push(param);
            }
        }
        info.properties.0.retain(|p| NAMES.iter().any(|(_, key, _)| *key == p.key));
        for info in [info, Arc::make_mut(&mut r.info)] {
            if own_axes {
                info.params.0.retain(|p| p.name != "Axes" || p.disabled);
            }
            for p in &mut info.properties.0 {
                p.value = glyphcraft_model::PropertyValue::Single(one_text(p).unwrap_or_default().to_string());
            }
        }
    }
    let stems = std::mem::take(&mut w.stems);
    let of = |horizontal: bool| stems.iter().enumerate().filter(move |(_, s)| s.horizontal == horizontal).map(|(i, _)| i);
    let order: Vec<usize> = of(true).chain(of(false)).collect();
    let bare = |i: &usize| stems.get(*i).map(|s| StemDef { horizontal: s.horizontal, ..Default::default() });
    w.stems = order.iter().filter_map(bare).collect();
    let numbers = std::mem::take(&mut w.numbers);
    for m in Arc::make_mut(&mut w.masters) {
        let widths = m.stem_values.in_order(&stems).into_owned();
        let placed = order.iter().filter_map(|i| widths.get(*i));
        m.stem_values = Keyed::as_read(placed.chain(widths.iter().skip(stems.len())).copied().collect());
        m.number_values = Keyed::as_read(m.number_values.in_order(&numbers).iter().skip(numbers.len()).copied().collect());
    }
    for i in Arc::make_mut(&mut w.instances) {
        (i.properties, i.params) = instance_names_v2(i);
    }
    // A master without a name reads back with the one its name parts make.
    for (w, r) in w.masters.iter().zip(Arc::make_mut(&mut r.masters)) {
        if w.name.is_empty() {
            r.name = String::new();
        }
    }
    for font in [w, r] {
        settle_metrics(font);
        let defs = font.axes.clone();
        let masters = Arc::make_mut(&mut font.masters).iter_mut().map(|m| &mut m.location);
        for location in masters.chain(Arc::make_mut(&mut font.instances).iter_mut().map(|i| &mut i.location)) {
            let mut values = location.in_order(&defs).into_owned();
            values.extend((values.len()..axes).map(|i| glyphcraft_model::axes::design_value(&[], i)));
            *location = PerAxis::as_read(values);
        }
    }
}

/// The metrics as version 2 states them: a position for each of [`KINDS`], and the overshoots among
/// the zones. Values without a definition go last, and the links of metrics without a key keep a
/// place no key has.
fn settle_metrics(font: &mut Font) {
    let metrics = std::mem::take(&mut font.metrics);
    let places: Vec<Option<usize>> = KINDS.iter().map(|kind| metrics.iter().position(|d| d.is_plain(kind))).collect();
    for m in Arc::make_mut(&mut font.masters) {
        guide_data::renumber_lines(m, |i| Some(places.iter().position(|p| *p == Some(i)).unwrap_or(KINDS.len().saturating_add(i))));
        let given = std::mem::take(&mut m.metric_values).in_order(&metrics).into_owned();
        let mut values: Vec<MetricValue> = places.iter().map(|p| p.and_then(|i| given.get(i).copied()).unwrap_or_default()).collect();
        for (_, v) in values.iter_mut().enumerate().filter(|(i, v)| *i != ITALIC && v.over != 0.0) {
            m.zones.push(AlignmentZone { pos: v.pos, size: v.over });
            v.over = 0.0;
        }
        m.zones.sort_by(|a, b| a.pos.total_cmp(&b.pos).then(a.size.total_cmp(&b.size)));
        values.extend(given.iter().skip(metrics.len()));
        m.metric_values = Keyed::as_read(values);
    }
}
