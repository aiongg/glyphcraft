//! The primary reference's source format, `.glyphs` (L3): reading into the model and writing back.
//!
//! The reader moves each key the model has a field for out of its dictionary and into that field;
//! every other key goes to the object's [`Extra`] as a property-list value with its spelling and
//! layout. The writer builds the dictionaries back from the fields and the extra entries, and
//! sorts their keys byte-wise, as the reference does (`docs/plans/M1.md` § 5). Keys whose value is
//! the documented default are left out, as the reference leaves them out.
//!
//! Written from the format documents and JSON schemas in GlyphsSDK (Apache-2.0) and from files in
//! the test corpus. Format versions 2 ([`v2`]), 3 and 4 are read and written. The decomposition of
//! a matrix into the format's transform fields (`decompose`) is ported from glyphsLib's
//! `decomposeGlyphs3Transform` (Apache-2.0) and fontTools' `solveQuadratic` (MIT); see `NOTICE`.
//!
//! Paths, nodes, components, anchors and format 4 image shapes are read and written by
//! [`shape`]. Shapes the model cannot hold yet (format 4 shape groups, paths with quartic, Hobby
//! or spiral nodes, paths whose node list does not make an outline) are kept as [`Shape::Raw`].
#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::{
    Anchor, Axis, Extra, Family, Features, Font, FontInfo, Glyph, GlyphTable, Instance, KernContext, KernFirst, KernGroups, KernTable, Kerning,
    Keyed, Layer, Master, MasterKerning, MetricDef, MetricValue, ModelError, PerAxis, PropertyValue, RawShape, Shape, Snippet, Source, SourceFormat,
};
use glyphcraft_plist::openstep::{self, Dialect};
use glyphcraft_plist::{Array, Dict, Layout, Num, Number, Str, Value};

mod convert;
mod design;
mod ds_axes;
mod glyph;
mod groups;
mod info;
mod kept;
mod layer;
mod lenient;
mod package;
mod palettes;
mod path_attributes;
mod read_back;
mod replaced_lists;
mod shape;
mod shape_places;
mod super_smooth;
mod ufo_records;
mod unread;
mod uvs;
mod v2;
mod version_keys;

pub use convert::{convert, images_to_layer_images, keep_attrs_mask_mode, keep_layer_mask_modes, keep_mask_modes};
pub use kept::without_stale_layouts;
pub use package::{Files, glyph_file_stem, read_package, read_package_reporting, write_package};
pub use read_back::{NoComparison, read_back_losses};

#[derive(Debug, thiserror::Error)]
pub enum GlyphsError {
    #[error(transparent)]
    Syntax(#[from] glyphcraft_plist::Error),
    #[error("{at}: {message}")]
    Bad { at: String, message: String },
    #[error("not supported yet: {0}")]
    Unsupported(String),
    #[error(transparent)]
    Model(#[from] ModelError),
}

type Result<T> = std::result::Result<T, GlyphsError>;

fn bad(at: &str, message: impl Into<String>) -> GlyphsError {
    GlyphsError::Bad { at: at.to_string(), message: message.into() }
}

/// Reads a single-file `.glyphs` document.
pub fn read(text: &str) -> Result<Font> {
    read_reporting(text).map(|(font, _)| font)
}

/// [`read`], with warnings about what breaks the format's rules and was read in a plainer form
/// (the `lenient` module), and what could not be read and is kept (the `unread` module).
pub fn read_reporting(text: &str) -> Result<(Font, Vec<String>)> {
    let doc = openstep::parse(text)?;
    let Value::Dict(root) = doc.root else { return Err(bad("the file", "the top level is not a dictionary")) };
    let (mut font, mut warnings) = read_root(root)?;
    warnings.extend(lenient::repair(&mut font));
    font.check()?;
    Ok((font, warnings))
}

/// The document a root dictionary holds, in whichever format version it states.
fn read_root(mut root: Dict) -> Result<(Font, Vec<String>)> {
    unread::drop_records(&mut root);
    let mut font = read_font(root)?;
    let mut warnings = Vec::new();
    lenient::close_paths(&mut font, &mut warnings);
    lenient::keep_metric_ids(&mut font);
    ds_axes::take(&mut font);
    path_attributes::take(&mut font, &mut warnings);
    ufo_records::take(&mut font, &mut warnings);
    super_smooth::take(&mut font, &mut warnings);
    unread::count_definitions(&mut font);
    unread::warn(&font, &mut warnings);
    Ok((font, warnings))
}

/// Writes a document as a single `.glyphs` file in the format version it was read in (version 3
/// for a document that did not come from a `.glyphs` file).
pub fn write(font: &Font) -> Result<String> {
    let (root, dialect) = write_root(font)?;
    Ok(openstep::write(&openstep::Document::new(Value::Dict(root)), dialect))
}

/// What [`write`] leaves out of the document because the format version it writes has no place
/// for it, one line each: zones beyond the overshoots (versions 3 and 4), glyph metadata the
/// version has no key for, and what versions 2 and 3 cannot hold of a version 4 `Color Palettes`
/// dictionary; a list kept from a UFO that zones or stems set since replace; and what the reader
/// could not read of the file and the version has no place for or values set since replace. The axis data only a designspace states
/// travels in the font user data (`org.glyphcraft.designspace`), and what the UFO and designspace
/// readers keep about their files under `com.glyphcraft.ufoRecords`.
///
/// What a change of the format version costs is not here: [`in_written_version`] names it.
pub fn info_losses(font: &Font) -> Vec<String> {
    let font = &*font.as_file();
    let mut out = glyph::losses(&font.glyphs, font.source.glyphs_version.unwrap_or(3));
    out.extend(layer::losses(&font.glyphs, font.source.glyphs_version.unwrap_or(3)));
    out.extend(shape::losses(&font.glyphs, font.source.glyphs_version.unwrap_or(3)));
    out.extend(palettes::losses(font, font.source.glyphs_version.unwrap_or(3)));
    out.extend(ufo_records::losses(font));
    out.extend(replaced_lists::losses(font, font.source.glyphs_version.unwrap_or(3)));
    out.extend(unread::losses(font, font.source.glyphs_version.unwrap_or(3)));
    // Versions 3 and 4 hold alignment zones only as the metrics' overshoots; version 2 writes
    // the other zones into `alignmentZones`.
    if font.source.glyphs_version.unwrap_or(3) != 2 {
        for m in font.masters.iter().filter(|m| !m.zones.is_empty()) {
            let name = if m.name.is_empty() { &m.id } else { &m.name };
            out.push(format!("master `{name}`: alignment zones other than overshoots ({})", m.zones.len()));
        }
        // Name parts are version 2's.
        for m in font.masters.iter().filter(|m| !m.name_parts.is_empty()) {
            let name = if m.name.is_empty() { &m.id } else { &m.name };
            out.push(format!("master `{name}`: name parts"));
        }
    }
    // Contextual kerning is version 4's; feature labels are not in version 2.
    let version = font.source.glyphs_version.unwrap_or(3);
    if version < 4 && !font.kerning.context.is_empty() {
        out.push(format!(
            "contextual kerning ({} {contexts})",
            font.kerning.context.len(),
            contexts = glyphcraft_model::noun(font.kerning.context.len(), "context", "contexts")
        ));
    }
    if version == 2 {
        out.extend(v2::property_losses(font));
        out.extend(v2::design_losses(font));
        out.extend(v2::instance_property_losses(font));
        let labelled = font.features.features.iter().filter(|f| !f.labels.is_empty()).count();
        if labelled > 0 {
            out.push(format!("feature labels ({labelled} {features})", features = glyphcraft_model::noun(labelled, "feature", "features")));
        }
    }
    if version >= 4 {
        out.extend(font.instances.iter().filter_map(style_name_loss));
    }
    out
}

/// The document with what it keeps from its file in the form of the version it is written in, and the
/// lines of [`convert`]. [`write`] writes no other form.
pub fn in_written_version(font: &Font) -> (Cow<'_, Font>, Vec<String>) {
    let kept = font.source.kept_version();
    if kept == font.source.glyphs_version.unwrap_or(3) {
        return (Cow::Borrowed(font), Vec::new());
    }
    let mut out = font.clone();
    let lines = convert(&mut out, kept);
    (Cow::Owned(out), lines)
}

/// The root dictionary of a document, and the dialect its version is written in.
fn write_root(font: &Font) -> Result<(Dict, Dialect)> {
    let font = &*font.as_file();
    let version = font.source.glyphs_version.unwrap_or(3);
    let dialect = match version {
        2 => Dialect::Glyphs2,
        3 => Dialect::Glyphs3,
        4 => Dialect::Glyphs4,
        v => return Err(GlyphsError::Unsupported(format!("writing format version {v}"))),
    };
    let (font, _) = in_written_version(font);
    let font = if version == 2 { shape_places::paths_first(&font) } else { Cow::Borrowed(&*font) };
    let font = replaced_lists::without(&font, version);
    let font = unread::for_version(&font, version);
    let font = super_smooth::with_entries(path_attributes::with_keys(&font, version));
    let font = ufo_records::with_records(font);
    let root = if version == 2 { v2::write_font(&font)? } else { write_font(&font, version)? };
    Ok((root, dialect))
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

fn take(d: &mut Dict, key: &str) -> Option<Value> {
    let i = d.entries.iter().position(|(k, _)| k.as_str() == key)?;
    Some(d.entries.remove(i).1)
}

fn into_extra(d: Dict) -> Extra {
    let mut x = Extra::new();
    for (k, v) in d.entries {
        let family = if k.as_str().starts_with(LAYOUT_KEY) { Family::Native } else { Family::Glyphs };
        x.push(family, k, v);
    }
    x
}

/// The prefix of the key under which an object keeps a value as read, when a field holds it
/// but the writer would write it otherwise (a one-line dictionary or list, keys in another order,
/// quotes a string does not need). [`finish`] writes the value as read while the field still gives
/// it ([`same_value`]).
pub const LAYOUT_KEY: &str = "com.glyphcraft.glyphsLayout.";

/// `extra` without its `.glyphs` entry under `key` when `stale`: a spelling kept beside a field
/// that no longer gives it, which [`finish`] would otherwise write where the field is left out.
pub(crate) fn without_key<'a>(extra: &'a Extra, key: &str, stale: bool) -> std::borrow::Cow<'a, Extra> {
    if !stale || extra.get(Family::Glyphs, key).is_none() {
        return std::borrow::Cow::Borrowed(extra);
    }
    let mut out = extra.clone();
    out.remove(Family::Glyphs, key);
    std::borrow::Cow::Owned(out)
}

/// Keeps `source`, the value read under `key`, for its layout ([`LAYOUT_KEY`]).
pub(crate) fn keep_layout(d: &mut Dict, key: &str, source: Value) {
    d.entries.push((format!("{LAYOUT_KEY}{key}").as_str().into(), source));
}

/// Whether `source`, a value as a file has it, says the same as `written`, the writer's form of
/// the field read from it: the same dictionary entries in any order, the same list items, and
/// scalars that read alike whatever their spelling (`"Bold"` for `Bold`, `1.0` for `1`), a number
/// also written as text. Version 2 also spells the flags `1` and `0` as strings.
pub(crate) fn same_value(written: &Value, source: &Value) -> bool {
    match (written, source) {
        (Value::Dict(w), Value::Dict(s)) => same_entries(&w.entries, &s.entries),
        (Value::Array(w), Value::Array(s)) => w.items.len() == s.items.len() && w.items.iter().zip(&s.items).all(|(a, b)| same_value(a, b)),
        (Value::Number(n), Value::String(s)) => s.as_str().trim().parse::<f64>().is_ok_and(|v| v == n.value().as_f64()),
        // The writer makes a flag from an integer and a smart-component value from a float.
        (Value::String(s), Value::Number(n)) => {
            let n = n.value().as_f64();
            (n == 1.0 && s.as_str() == "1") || (n == 0.0 && s.as_str() == "0")
        }
        // The user data's types, which the file has no form for.
        (Value::Bool(b), Value::Number(n)) => n.value().as_f64() == f64::from(u8::from(*b)),
        (Value::Date(d), Value::String(s)) => d == s,
        _ => written == source,
    }
}

/// [`same_value`] for two dictionaries' entries. Entries in the same order are compared in one
/// pass, others sorted by key.
fn same_entries(written: &[(Str, Value)], source: &[(Str, Value)]) -> bool {
    if written.len() != source.len() {
        return false;
    }
    let same = |(a, b): (&(Str, Value), &(Str, Value))| a.0 == b.0 && same_value(&a.1, &b.1);
    if written.iter().zip(source).all(|(a, b)| a.0 == b.0) {
        return written.iter().zip(source).all(same);
    }
    let sorted = |entries: &'_ [(Str, Value)]| -> Vec<usize> {
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by(|a, b| entries.get(*a).map(|e| e.0.as_str()).cmp(&entries.get(*b).map(|e| e.0.as_str())));
        order
    };
    sorted(written).into_iter().zip(sorted(source)).all(|(a, b)| written.get(a).zip(source.get(b)).is_some_and(same))
}

/// Whether a flag is on: `1`, which version 2 may also write as the string `"1"`.
pub(crate) fn is_one(v: &Value) -> bool {
    matches!(v.as_num(), Some(Num::Int(1))) || v.as_str() == Some("1")
}

/// Whether a flag is off: `0`, or version 2's string `"0"`.
pub(crate) fn is_zero(v: &Value) -> bool {
    matches!(v.as_num(), Some(Num::Int(0))) || v.as_str() == Some("0")
}

fn as_f64(v: &Value, at: &str) -> Result<f64> {
    match v {
        Value::Number(n) => Ok(n.value().as_f64()),
        _ => Err(bad(at, "expected a number")),
    }
}

fn as_int(v: &Value, at: &str) -> Result<i64> {
    match v.as_num() {
        Some(Num::Int(i)) => Ok(i),
        _ => Err(bad(at, "expected a whole number")),
    }
}

fn as_u16(v: &Value, at: &str) -> Result<u16> {
    u16::try_from(as_int(v, at)?).map_err(|_| bad(at, "expected a number from 0 to 65535"))
}

fn as_string(v: Value, at: &str) -> Result<String> {
    match v {
        Value::String(s) => Ok(s.as_str().to_string()),
        _ => Err(bad(at, "expected a string")),
    }
}

fn as_dict(v: Value, at: &str) -> Result<Dict> {
    match v {
        Value::Dict(d) => Ok(d),
        _ => Err(bad(at, "expected a dictionary")),
    }
}

fn as_items(v: Value, at: &str) -> Result<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a.items),
        _ => Err(bad(at, "expected a list")),
    }
}

fn as_bool01(v: &Value, at: &str) -> Result<bool> {
    if is_one(v) {
        Ok(true)
    } else if is_zero(v) {
        Ok(false)
    } else {
        Err(bad(at, "expected 0 or 1"))
    }
}

/// A compact pair such as `(10,20)`.
fn as_pair(v: &Value, at: &str) -> Result<(f64, f64)> {
    match v.as_array().map(|a| a.items.as_slice()) {
        Some([x, y]) => Ok((as_f64(x, at)?, as_f64(y, at)?)),
        _ => Err(bad(at, "expected a pair of numbers")),
    }
}

/// Whether the model accepts `s` as a family or master name (its `check_name`).
pub(crate) fn usable_name(s: &str) -> bool {
    !glyphcraft_model::stated_name(s).is_empty()
}

/// `familyName`, empty when the file has none. A name the model refuses (blanks alone, a line break
/// in it) and an empty one stay in `d` as written, so that the file still opens and is saved as it was.
pub(crate) fn take_family_name(d: &mut Dict) -> Result<String> {
    let Some(v) = take(d, "familyName") else { return Ok(String::new()) };
    let name = info::text_of(&v).ok_or_else(|| bad("familyName", "expected a string"))?;
    if usable_name(&name) {
        return Ok(name);
    }
    d.entries.push(("familyName".into(), v));
    Ok(String::new())
}

/// The property that states the family name in every version, and is its only place in version 4.
const FAMILY_NAMES: &str = "familyNames";

/// The languages that stand for the default one, the first one stated (`DEFAULT_LANGUAGES` in the compile
/// crate).
const DEFAULT_LANGUAGES: [&str; 3] = [glyphcraft_model::DEFAULT_LANGUAGE, "default", "ENG"];

/// Which of a name's values is the default one, the last where it is stated twice; `None` when there are other
/// languages alone.
fn default_value_at(values: &[glyphcraft_model::Localized]) -> Option<usize> {
    DEFAULT_LANGUAGES.iter().find_map(|language| values.iter().rposition(|l| l.language == *language))
}

/// The default value of the name `key`, which the export of a static instance takes before the `familyName` or
/// `name` of the font or instance.
fn stated_name<'a>(props: &'a glyphcraft_model::Properties, key: &str) -> Option<&'a str> {
    match &props.get(key)?.value {
        PropertyValue::Single(name) => Some(name),
        PropertyValue::Localized(values) => values.get(default_value_at(values)?).map(|l| l.value.as_str()),
    }
}

/// A name a version 4 file keeps among the `properties` alone: the default value, or the first language's
/// where there is none.
fn v4_name<'a>(props: &'a glyphcraft_model::Properties, key: &str) -> Option<&'a str> {
    stated_name(props, key).or_else(|| props.value(key))
}

/// The family name of a version 4 file.
fn v4_family_name(props: &glyphcraft_model::Properties) -> Option<String> {
    v4_name(props, FAMILY_NAMES).filter(|n| usable_name(n)).map(str::to_string)
}

/// Below version 4 a file can state two family names, and a static instance's export takes the property's. In
/// version 4 there is one, the font's. This makes them one when a document of version `from` goes to `to`: into
/// version 4 the font takes the property's, out of it the property takes the font's. The line for the name replaced.
fn join_family_names(font: &mut Font, from: u32, to: u32) -> Option<String> {
    if from >= 4 && to < 4 {
        let before = stated_name(&font.info.properties, FAMILY_NAMES).unwrap_or_default().to_string();
        if font.family_name.is_empty() || font.info.properties.get(FAMILY_NAMES).is_none() {
            return None;
        }
        let synced = sync_v4_family_name(&font.info.properties, &font.family_name);
        if synced == font.info.properties {
            return None;
        }
        Arc::make_mut(&mut font.info).properties = synced;
        return replaced_family_name(&before, &font.family_name);
    }
    if from >= 4 || to < 4 {
        return None;
    }
    if font.family_name.is_empty() {
        font.family_name = v4_family_name(&font.info.properties).unwrap_or_default();
        return None;
    }
    let stated = stated_name(&font.info.properties, FAMILY_NAMES).filter(|n| *n != font.family_name)?.to_string();
    if !usable_name(&stated) {
        return replaced_family_name(&stated, &font.family_name);
    }
    let before = std::mem::replace(&mut font.family_name, stated);
    Some(format!("the family name `{before}`, which the familyNames field replaces with `{}`", font.family_name))
}

/// The line for a value of [`FAMILY_NAMES`] the font's family name replaces; a blank one said nothing.
fn replaced_family_name(stated: &str, family: &str) -> Option<String> {
    (!stated.trim().is_empty()).then(|| format!("the familyNames field `{stated}`, which the family name `{family}` replaces"))
}

/// The instance property that holds the instance's name in version 4, which has no `name` key for
/// it (`styleNames`, as the reference app saves it).
const STYLE_NAMES: &str = "styleNames";

/// `properties` with `name` as the default-language value of [`STYLE_NAMES`], added at the
/// property's sorted place. Unchanged when `name` is empty or the property states a
/// default value of its own ([`stated_name`]), which replaces the name.
fn with_style_name(properties: &glyphcraft_model::Properties, name: &str) -> glyphcraft_model::Properties {
    let mut out = properties.clone();
    if name.is_empty() {
        return out;
    }
    let value = || glyphcraft_model::Localized { language: glyphcraft_model::DEFAULT_LANGUAGE.into(), value: name.into(), extra: Extra::new() };
    match out.0.iter_mut().find(|p| p.key == STYLE_NAMES) {
        Some(p) => {
            let stated = p.default_value() == Some(name);
            if let PropertyValue::Localized(values) = &mut p.value
                && !stated
                && default_value_at(values).is_none()
            {
                values.insert(0, value());
            }
        }
        None => {
            let sorted_after = |p: &glyphcraft_model::Property| p.key.to_lowercase() > STYLE_NAMES.to_lowercase();
            let at = out.0.iter().position(sorted_after).unwrap_or(out.0.len());
            let property =
                glyphcraft_model::Property { key: STYLE_NAMES.into(), value: PropertyValue::Localized(vec![value()]), extra: Extra::new() };
            out.0.insert(at, property);
        }
    }
    out
}

/// What version 4 leaves out of an instance's name: all of it when the instance's `styleNames`
/// states another one.
fn style_name_loss(i: &Instance) -> Option<String> {
    if i.name.is_empty() || i.extra.get(Family::Glyphs, "name").is_some() {
        return None;
    }
    let stated = v4_name(&with_style_name(&i.properties, &i.name), STYLE_NAMES).map(str::to_string)?;
    (stated != i.name).then(|| format!("instance `{}`: its name, which its styleNames field replaces with `{stated}`", i.name))
}

/// A version 4 instance: its name is the default-language value of [`STYLE_NAMES`], taken out of
/// the property when [`with_style_name`] puts it back the same. A `name` key, which the version
/// does not have, is read as the name and kept.
fn read_v4_instance(v: &Value) -> Option<Instance> {
    let mut i = read_instance(v)?;
    if let Some(stated) = v.as_dict().and_then(|d| d.get("name")) {
        i.extra.push(Family::Glyphs, "name", stated.clone());
        return Some(i);
    }
    let Some(name) = v4_name(&i.properties, STYLE_NAMES).map(str::to_string) else { return Some(i) };
    let mut rest = i.properties.clone();
    if let Some(at) = rest.0.iter().position(|p| p.key == STYLE_NAMES)
        && let Some(p) = rest.0.get_mut(at)
        && let PropertyValue::Localized(values) = &mut p.value
    {
        values.retain(|l| l.language != glyphcraft_model::DEFAULT_LANGUAGE);
        if values.is_empty() {
            rest.0.remove(at);
        }
    }
    if with_style_name(&rest, &name) == i.properties {
        i.properties = rest;
    }
    i.name = name;
    Some(i)
}

/// `.appVersion`, when the writer would spell it the same way.
pub(crate) fn take_app_version(d: &mut Dict) -> Option<String> {
    match d.get(".appVersion") {
        Some(Value::String(s)) if s.spelling().is_none() => take(d, ".appVersion").and_then(|v| v.as_str().map(str::to_string)),
        _ => None,
    }
}

/// The font information of a version 3 or 4 root: properties, parameters, settings, date and
/// user data.
fn take_font_info(d: &mut Dict) -> Result<FontInfo> {
    Ok(FontInfo {
        properties: info::take_properties(d),
        params: info::take_params(d),
        settings: info::take_settings(d),
        date: take_plain_string(d, "date"),
        user_data: info::take_user_data(d),
        style_map_stated: None,
        location_labels: Vec::new(),
        variation_sequences: Vec::new(),
    })
}

/// Version 2's top-level names that a version 3 or 4 file holds (hand-written files do): each
/// fills its property when the file has none, as fontc reads them. The key stays in the font's
/// extra data, and [`without_kept_v2_names`] keeps the writer from writing the name twice. The
/// keys taken.
fn v2_names_as_properties(root: &Dict, properties: &mut glyphcraft_model::Properties) -> Vec<String> {
    let mut taken = Vec::new();
    for (key, property, localized) in v2::NAMES {
        if properties.get(property).is_none()
            && let Some(text) = root.get(key).and_then(Value::as_str)
        {
            properties.set(property, text, localized);
            taken.push(key.to_string());
        }
    }
    taken
}

/// The native entry of the font's extra data that lists the version 2 top-level keys of a version
/// 3 or 4 file the reader took a value from (a name's property, a setting). It starts with
/// [`LAYOUT_KEY`], as it records where the file had those values, but [`finish`] never writes it.
pub(crate) const V2_KEYS: &str = "com.glyphcraft.glyphsLayout.#v2TopLevel";

/// The version 2 top-level keys the reader took a value from ([`V2_KEYS`]).
fn taken_v2_keys(extra: &Extra) -> Vec<String> {
    let Some(Value::Array(a)) = extra.get(Family::Native, V2_KEYS) else { return Vec::new() };
    a.items.iter().filter_map(Value::as_str).map(str::to_string).collect()
}

/// The version 2 settings keys at the top level of `root` that glyphsLib reads there: those
/// without a `settings` dictionary after them ([`info::V2_SETTINGS`]).
fn top_level_v2_settings(root: &Dict) -> Dict {
    let settings_at = root.entries.iter().position(|(k, _)| k.as_str() == "settings");
    let entries = root
        .entries
        .iter()
        .enumerate()
        .filter(|(i, (k, _))| info::V2_SETTINGS.contains(&k.as_str()) && settings_at.is_none_or(|s| s < *i))
        .map(|(_, e)| e.clone())
        .collect();
    Dict { entries, ..Default::default() }
}

/// The settings for the `settings` dictionary of a font whose version 2 top-level settings keys
/// the reader took ([`V2_KEYS`]). While the settings hold nothing but those keys' values,
/// unchanged, the keys are written back at the top level as read and the dictionary is left out.
/// Otherwise every setting goes into the dictionary (which, after them in the file, would
/// override them on reading), and the keys are dropped from `extra`, as is a key whose setting
/// was cleared.
fn v2_settings_to_write<'a>(
    settings: &'a glyphcraft_model::Settings,
    extra: &mut std::borrow::Cow<'_, Extra>,
) -> std::borrow::Cow<'a, glyphcraft_model::Settings> {
    let keys: Vec<String> =
        taken_v2_keys(extra).into_iter().filter(|k| info::V2_SETTINGS.contains(&k.as_str()) && extra.get(Family::Glyphs, k).is_some()).collect();
    if keys.is_empty() {
        return std::borrow::Cow::Borrowed(settings);
    }
    let mut rest = settings.clone();
    let unchanged: Vec<&String> =
        keys.iter().filter(|k| extra.get(Family::Glyphs, k).is_some_and(|v| info::clear_if_same(&mut rest, k, v))).collect();
    let top = rest.is_empty() && extra.get(Family::Glyphs, "settings").is_none();
    for k in &keys {
        if !(top && unchanged.contains(&k)) {
            extra.to_mut().remove(Family::Glyphs, k);
        }
    }
    if top { std::borrow::Cow::Owned(rest) } else { std::borrow::Cow::Borrowed(settings) }
}

/// Whether the property holds `text` and nothing else, as a version 2 top-level name gives it.
fn holds_v2_name(p: &glyphcraft_model::Property, text: &str) -> bool {
    match &p.value {
        PropertyValue::Single(s) => s == text,
        PropertyValue::Localized(v) => matches!(v.as_slice(), [only] if only.language == glyphcraft_model::DEFAULT_LANGUAGE && only.value == text),
    }
}

/// The properties to write: those [`v2_names_as_properties`] made from a top-level key that
/// still holds the same text are left out (the key is written instead).
fn without_kept_v2_names<'a>(properties: &'a glyphcraft_model::Properties, extra: &Extra) -> std::borrow::Cow<'a, glyphcraft_model::Properties> {
    let kept = |p: &glyphcraft_model::Property| {
        v2::NAMES.iter().any(|(key, property, _)| {
            p.key == *property && extra.get(Family::Glyphs, key).and_then(Value::as_str).is_some_and(|text| holds_v2_name(p, text))
        })
    };
    if properties.0.iter().any(kept) {
        std::borrow::Cow::Owned(glyphcraft_model::Properties(properties.0.iter().filter(|p| !kept(p)).cloned().collect()))
    } else {
        std::borrow::Cow::Borrowed(properties)
    }
}

/// The font's extra data without the version 2 names whose property was deleted, or edited after
/// the reader made it from the key: writing the key back would bring the property back on
/// reopening, or leave a stale name beside the edited one.
pub(crate) fn without_stale_v2_names<'a>(properties: &glyphcraft_model::Properties, extra: &'a Extra) -> std::borrow::Cow<'a, Extra> {
    let taken = taken_v2_keys(extra);
    let stale = |key: &str, property: &str| {
        let Some(text) = extra.get(Family::Glyphs, key).and_then(Value::as_str) else { return false };
        match properties.get(property) {
            None => true,
            Some(p) => taken.iter().any(|k| k == key) && !holds_v2_name(p, text),
        }
    };
    let deleted: Vec<&str> = v2::NAMES.iter().filter(|(key, property, _)| stale(key, property)).map(|(key, _, _)| *key).collect();
    if deleted.is_empty() {
        return std::borrow::Cow::Borrowed(extra);
    }
    let mut out = extra.clone();
    for key in deleted {
        out.remove(Family::Glyphs, key);
    }
    std::borrow::Cow::Owned(out)
}

/// A string the writer would spell the same way.
pub(crate) fn take_plain_string(d: &mut Dict, key: &str) -> Option<String> {
    match d.get(key) {
        Some(Value::String(s)) if s.spelling().is_none() => take(d, key).and_then(|v| v.as_str().map(str::to_string)),
        _ => None,
    }
}

/// The parts of the font information every version writes the same way, with the font's
/// parameters as `params` (version 2 may rewrite its `Axes` parameter).
pub(crate) fn push_font_info_common(e: &mut Vec<(Str, Value)>, font: &Font, params: &glyphcraft_model::Params) {
    if let Some(v) = &font.source.app_version {
        e.push((".appVersion".into(), string(v)));
    }
    if let Some(d) = &font.info.date {
        e.push(("date".into(), string(d)));
    }
    info::push_params(e, params);
    info::push_user_data(e, &ds_axes::user_data(font, uvs::user_data(font, groups::user_data(font))));
}

fn read_font(mut root: Dict) -> Result<Font> {
    let version = match take(&mut root, ".formatVersion") {
        Some(v) => as_int(&v, ".formatVersion")?,
        None => return v2::read_font(root),
    };
    if !(3..=4).contains(&version) {
        return Err(GlyphsError::Unsupported(format!("format version {version}")));
    }
    let app_version = take_app_version(&mut root);
    let v2_settings = top_level_v2_settings(&root);
    let mut font_info = take_font_info(&mut root)?;
    let mut v2_keys = v2_names_as_properties(&root, &mut font_info.properties);
    v2_keys.extend(info::take_v2_settings(v2_settings, &mut font_info.settings));
    let family_name = if version >= 4 { v4_family_name(&font_info.properties).unwrap_or_default() } else { take_family_name(&mut root)? };
    let units_per_em = as_u16(&take(&mut root, "unitsPerEm").ok_or_else(|| bad("the file", "no unitsPerEm"))?, "unitsPerEm")?;
    let version_major = take(&mut root, "versionMajor").map(|v| as_u16(&v, "versionMajor")).transpose()?.unwrap_or(0);
    let version_minor = take(&mut root, "versionMinor").map(|v| as_u16(&v, "versionMinor")).transpose()?.unwrap_or(0);
    let mut features = take_features(&mut root, "tag");
    let groups = groups::take_groups(&mut features.classes, &mut font_info.user_data);
    uvs::take(&mut font_info);
    let display_strings = take_strings(&mut root, "DisplayStrings");
    let note = take_note(&mut root);
    let axes = take_typed_list(&mut root, "axes", |v| Some(read_axis(v)));
    let instances = take_typed_list(&mut root, "instances", if version >= 4 { read_v4_instance } else { read_instance });
    let stems = design::take_stem_defs(&mut root);
    let numbers = design::take_number_defs(&mut root);
    let metrics = match take(&mut root, "metrics") {
        Some(v) => as_items(v, "metrics")?.into_iter().enumerate().map(|(i, m)| read_metric(m, &format!("metrics[{i}]"))).collect::<Result<_>>()?,
        None => Default::default(),
    };
    let masters = match take(&mut root, "fontMaster") {
        Some(v) => {
            as_items(v, "fontMaster")?.into_iter().enumerate().map(|(i, m)| read_master(m, &format!("fontMaster[{i}]"))).collect::<Result<_>>()?
        }
        None => Vec::new(),
    };
    let glyphs = match take(&mut root, "glyphs") {
        Some(v) => as_items(v, "glyphs")?
            .into_iter()
            .enumerate()
            .map(|(i, g)| read_glyph(g, &format!("glyphs[{i}]"), version).map(Arc::new))
            .collect::<Result<Vec<_>>>()?,
        None => Vec::new(),
    };
    // A version 3 file may spell its left-to-right kerning with the version 2 key, which
    // glyphsLib reads as the same table. The key stays in the font's extra and is written back
    // as read while the table is unchanged.
    let (ltr, v2_kerning) = match (root.get("kerningLTR"), root.get(V2_KERNING).and_then(kern_table)) {
        (None, Some(table)) => (table, true),
        _ => (take_kern_table(&mut root, "kerningLTR"), false),
    };
    let kerning = Kerning {
        ltr,
        rtl: take_kern_table(&mut root, "kerningRTL"),
        vertical: take_kern_table(&mut root, "kerningVertical"),
        context: if version >= 4 { take_kern_context(&mut root) } else { Vec::new() },
    };
    Ok(Font {
        source: Source {
            format: SourceFormat::Glyphs,
            glyphs_version: u32::try_from(version).ok(),
            app_version,
            glyphs_v2_kerning: v2_kerning,
            ..Default::default()
        },
        info: Arc::new(font_info),
        family_name,
        units_per_em,
        version_major,
        version_minor,
        features: Arc::new(features),
        groups: Arc::new(groups),
        display_strings: Arc::new(display_strings),
        note,
        axes: axes.into(),
        instances: Arc::new(instances),
        metrics,
        stems: stems.into(),
        numbers: numbers.into(),
        masters: Arc::new(masters),
        glyphs: GlyphTable::from_glyphs(glyphs),
        kerning: Arc::new(kerning),
        files: Arc::default(),
        bitmap_strikes: Arc::default(),
        extra: Arc::new(with_v2_keys(into_extra(root), v2_keys)),
    })
}

/// `extra` with the list of version 2 top-level keys the reader took a value from ([`V2_KEYS`]).
fn with_v2_keys(mut extra: Extra, keys: Vec<String>) -> Extra {
    if !keys.is_empty() {
        let items = keys.iter().map(|k| string(k)).collect();
        extra.push(Family::Native, V2_KEYS, Value::Array(Array { items, ..Default::default() }));
    }
    extra
}

/// The version 2 key of the left-to-right kerning.
const V2_KERNING: &str = "kerning";

/// A kerning table `{master: {first: {second: value}}}`, taken out of `d`. What in it is not a
/// number, or not a dictionary where one belongs, is kept beside it ([`unread`]).
fn take_kern_table(d: &mut Dict, key: &str) -> KernTable {
    let Some(Value::Dict(masters)) = d.get(key) else { return KernTable::default() };
    let (table, rest) = split_kern_table(masters);
    if let Some(source) = take(d, key)
        && !rest.is_empty()
    {
        unread::keep(d, key, rest);
        keep_layout(d, key, source);
    }
    table
}

/// A kerning table every value of which is a number.
fn kern_table(v: &Value) -> Option<KernTable> {
    let (table, rest) = split_kern_table(v.as_dict()?);
    rest.is_empty().then_some(table)
}

/// The kerning a table holds, and the table of its other entries. A side or master with nothing but
/// other entries is in that table alone; an empty one is a side or master without pairs.
fn split_kern_table(masters: &Dict) -> (KernTable, Dict) {
    let mut out = Vec::with_capacity(masters.len());
    let mut rest = Dict::new();
    for (master, value) in &masters.entries {
        let Some(firsts) = value.as_dict() else {
            rest.entries.push((master.clone(), value.clone()));
            continue;
        };
        let mut read = Vec::with_capacity(firsts.len());
        let mut firsts_rest = Dict::new();
        for (first, value) in &firsts.entries {
            let Some(seconds) = value.as_dict() else {
                firsts_rest.entries.push((first.clone(), value.clone()));
                continue;
            };
            let mut pairs = Vec::with_capacity(seconds.len());
            let mut seconds_rest = Dict::new();
            for (second, value) in &seconds.entries {
                match value.as_num() {
                    Some(n) => pairs.push((second.as_str().to_string(), n.as_f64())),
                    None => seconds_rest.entries.push((second.clone(), value.clone())),
                }
            }
            if !seconds_rest.is_empty() {
                firsts_rest.entries.push((first.clone(), Value::Dict(seconds_rest)));
            }
            if !pairs.is_empty() || seconds.is_empty() {
                read.push(KernFirst { first: first.as_str().to_string(), seconds: pairs });
            }
        }
        if !firsts_rest.is_empty() {
            rest.entries.push((master.clone(), Value::Dict(firsts_rest)));
        }
        if !read.is_empty() || firsts.is_empty() {
            out.push(MasterKerning { master: master.as_str().to_string(), firsts: read });
        }
    }
    (KernTable::new(out), rest)
}

/// A kerning table as the format writes it: in the table's own order, not sorted. Group sides
/// read from a UFO get this format's prefixes.
fn write_kern_table(t: &KernTable) -> Result<Value> {
    let mut masters = Dict::new();
    for m in &t.0 {
        let mut firsts = Dict::new();
        for f in &m.firsts {
            let mut seconds = Dict::new();
            for (s, v) in &f.seconds {
                seconds.entries.push((Str::new(glyphcraft_model::glyphs_side(s).as_ref()), num(*v, "kerning")?));
            }
            firsts.entries.push((Str::new(glyphcraft_model::glyphs_side(&f.first).as_ref()), Value::Dict(seconds)));
        }
        masters.entries.push((Str::new(m.master.as_str()), Value::Dict(firsts)));
    }
    Ok(Value::Dict(masters))
}

/// Version 4's `kerningContext`, `{context: {master: value}}`, taken out of `d` when every value
/// is a number and writing it back gives the same text; otherwise it stays as written.
fn take_kern_context(d: &mut Dict) -> Vec<KernContext> {
    const KEY: &str = "kerningContext";
    let Some(v) = d.get(KEY) else { return Vec::new() };
    let Some(contexts) = v.as_dict() else { return Vec::new() };
    if contexts.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(contexts.len());
    for (context, values) in &contexts.entries {
        let Some(values) = values.as_dict() else { return Vec::new() };
        let Some(values) = values.entries.iter().map(|(m, v)| Some((m.as_str().to_string(), v.as_num()?.as_f64()))).collect::<Option<Vec<_>>>()
        else {
            return Vec::new();
        };
        out.push(KernContext { context: context.as_str().to_string(), values });
    }
    match write_kern_context(&out) {
        Ok(w) if design::same_text(&w, v) => {
            take(d, KEY);
            out
        }
        _ => Vec::new(),
    }
}

/// `kerningContext` as version 4 writes it, in the model's order.
fn write_kern_context(contexts: &[KernContext]) -> Result<Value> {
    let mut out = Dict::new();
    for c in contexts {
        let mut values = Dict::new();
        for (master, v) in &c.values {
            values.entries.push((Str::new(master.as_str()), num(*v, "kerningContext")?));
        }
        out.entries.push((Str::new(c.context.as_str()), Value::Dict(values)));
    }
    Ok(Value::Dict(out))
}

/// A glyph's kerning groups under the given keys (left, right, top, bottom).
fn take_kern_groups(d: &mut Dict, keys: [&str; 4], at: &str) -> Result<KernGroups> {
    let [l, r, t, b] = keys;
    Ok(KernGroups { left: opt_string(d, l, at)?, right: opt_string(d, r, at)?, top: opt_string(d, t, at)?, bottom: opt_string(d, b, at)? })
}

fn push_kern_groups(e: &mut Vec<(Str, Value)>, g: &KernGroups, keys: [&str; 4]) {
    for (value, key) in [&g.left, &g.right, &g.top, &g.bottom].into_iter().zip(keys) {
        if let Some(v) = value {
            e.push((key.into(), string(v)));
        }
    }
}

const KERN_GROUP_KEYS: [&str; 4] = ["kernLeft", "kernRight", "kernTop", "kernBottom"];

fn opt_string(d: &mut Dict, key: &str, at: &str) -> Result<Option<String>> {
    take(d, key).map(|v| as_string(v, &format!("{at}.{key}"))).transpose()
}

/// The items of the list under `key` that read as a `T`; the others are kept beside them
/// ([`unread`]).
fn take_typed_list<T>(d: &mut Dict, key: &str, read: fn(&Value) -> Option<T>) -> Vec<T> {
    if matches!(d.get(key), Some(Value::Array(a)) if a.items.is_empty()) {
        take(d, key);
    }
    unread::take_items(d, key, false, |v| read(v).map(|t| (t, true)))
}

/// The prefixes, classes and features; `tag_key` is the key a feature names its tag with
/// (`tag`, or `name` in format version 2).
fn take_features(d: &mut Dict, tag_key: &'static str) -> Features {
    let prefixes = take_typed_list(d, "featurePrefixes", |v| read_snippet(v, "name"));
    let classes = take_typed_list(d, "classes", |v| read_snippet(v, "name"));
    let features = if tag_key == "tag" {
        take_typed_list(d, "features", |v| read_snippet(v, "tag"))
    } else {
        take_typed_list(d, "features", |v| read_snippet(v, "name"))
    };
    Features { prefixes, classes, features }
}

fn read_snippet(v: &Value, name_key: &str) -> Option<Snippet> {
    let mut d = v.as_dict()?.clone();
    let name = info::text_of(&take(&mut d, name_key)?)?;
    // Left out when it is empty (the format documents' default).
    let code = match take(&mut d, "code") {
        Some(c) => c.as_str()?.to_string(),
        None => String::new(),
    };
    let flag = |d: &mut Dict, k: &str| match take(d, k) {
        Some(x) => as_bool01(&x, k).ok(),
        None => Some(false),
    };
    let automatic = flag(&mut d, "automatic")?;
    let disabled = flag(&mut d, "disabled")?;
    let notes = match take(&mut d, "notes") {
        Some(n) => n.as_str()?.to_string(),
        None => String::new(),
    };
    let labels = design::take_checked(&mut d, "labels", info::read_localized, |l| Some(info::write_localized(l)));
    Some(Snippet { name, code, automatic, disabled, notes, labels, file_name: None, extra: into_extra(d) })
}

/// `raw_lines`: the line breaks of the code are written as they are, in every format version.
fn write_snippet(s: &Snippet, name_key: &str, raw_lines: bool) -> Value {
    let code = if raw_lines { Value::String(Str::with_raw_line_breaks(&s.code)) } else { string(&s.code) };
    let mut e = vec![(name_key.into(), string(&s.name)), ("code".into(), code)];
    if s.automatic {
        e.push(("automatic".into(), int(1)));
    }
    if s.disabled {
        e.push(("disabled".into(), int(1)));
    }
    if !s.notes.is_empty() {
        e.push(("notes".into(), string(&s.notes)));
    }
    if !s.labels.is_empty() {
        e.push(("labels".into(), list(s.labels.iter().map(info::write_localized).collect())));
    }
    Value::Dict(finish(e, &s.extra))
}

/// The font parameter that writes feature code with raw line breaks.
const USE_LINE_BREAKS: &str = "Use Line Breaks";

/// The prefixes, the classes (the font's groups after the feature classes) and the features.
fn push_features(e: &mut Vec<(Str, Value)>, font: &Font, tag_key: &str) {
    let f = &font.features;
    let raw_lines = font.info.params.get(USE_LINE_BREAKS).and_then(glyphcraft_model::param_flag) == Some(true);
    let classes = groups::classes(font);
    for (key, list_of, name_key) in
        [("featurePrefixes", f.prefixes.as_slice(), "name"), ("classes", &classes, "name"), ("features", f.features.as_slice(), tag_key)]
    {
        if !list_of.is_empty() {
            e.push((key.into(), list(list_of.iter().map(|s| write_snippet(s, name_key, raw_lines)).collect())));
        }
    }
}

/// A list of strings, such as `DisplayStrings`; anything else in it is kept beside them.
fn take_strings(d: &mut Dict, key: &str) -> Vec<String> {
    take_typed_list(d, key, design::str_of)
}

fn take_note(d: &mut Dict) -> String {
    match d.get("note").and_then(Value::as_str).map(str::to_string) {
        Some(n) => {
            take(d, "note");
            n
        }
        None => String::new(),
    }
}

/// Whether the font's Write DisplayStrings parameter is off: the file then holds no Edit tab text.
fn display_strings_withheld(font: &Font) -> bool {
    font.info.params.get("Write DisplayStrings").and_then(glyphcraft_model::param_flag) == Some(false)
}

fn push_ui_and_note(e: &mut Vec<(Str, Value)>, font: &Font) {
    if !font.display_strings.is_empty() && !display_strings_withheld(font) {
        e.push(("DisplayStrings".into(), list(font.display_strings.iter().map(|s| string(s)).collect())));
    }
    if !font.note.is_empty() {
        e.push(("note".into(), string(&font.note)));
    }
}

/// A list of numbers, such as `axesValues`.
fn numbers(v: &Value) -> Option<Vec<f64>> {
    v.as_array()?.items.iter().map(|n| n.as_num().map(Num::as_f64)).collect()
}

/// An axis of versions 3 and 4. The masters' `axesValues` count the axes, so an item that cannot be
/// read is an axis too, and a key that cannot be read stays as written.
fn read_axis(v: &Value) -> Axis {
    let Some(mut d) = v.as_dict().cloned() else { return unread_axis(v) };
    // Both are empty when left out (the format documents' default); a stated empty one stays as
    // written.
    let mut text = |key: &str| {
        let text = d.get(key).and_then(info::text_of).filter(|t| !t.is_empty());
        if text.is_some() {
            take(&mut d, key);
        }
        text.unwrap_or_default()
    };
    let (name, tag) = (text("name"), text("tag"));
    let hidden = d.get("hidden").and_then(|h| as_bool01(h, "hidden").ok());
    if hidden.is_some() {
        take(&mut d, "hidden");
    }
    Axis { name, tag, hidden: hidden.unwrap_or(false), extra: into_extra(d), ..Default::default() }
}

/// The axis that stands for an item of the axis list that is not a dictionary.
pub(crate) fn unread_axis(raw: &Value) -> Axis {
    Axis { extra: unread::item_extra(raw), ..Default::default() }
}

fn read_instance(v: &Value) -> Option<Instance> {
    let mut d = v.as_dict()?.clone();
    let name = match take(&mut d, "name") {
        Some(n) => n.as_str()?.to_string(),
        None => String::new(),
    };
    let location = match take(&mut d, "axesValues") {
        Some(a) => numbers(&a)?,
        None => Vec::new(),
    };
    let exports = match take(&mut d, "exports") {
        Some(x) => as_bool01(&x, "exports").ok()?,
        None => true,
    };
    let mut i = Instance { name, location: PerAxis::as_read(location), exports, ..Default::default() };
    design::take_instance_fields(&mut d, &mut i);
    i.properties = info::take_properties(&mut d);
    i.params = info::take_params(&mut d);
    i.user_data = info::take_user_data(&mut d);
    i.extra = into_extra(d);
    Some(i)
}

fn write_axis(a: &Axis) -> Value {
    if let Some(raw) = unread::kept_axis(a) {
        return raw.clone();
    }
    let mut e = Vec::new();
    for (key, text) in [("name", &a.name), ("tag", &a.tag)] {
        if !text.is_empty() {
            e.push((key.into(), string(text)));
        }
    }
    if a.hidden {
        e.push(("hidden".into(), int(1)));
    }
    Value::Dict(finish(e, &a.extra))
}

fn write_numbers(n: &[f64], at: &str) -> Result<Value> {
    Ok(list(n.iter().map(|v| num(*v, at)).collect::<Result<_>>()?))
}

fn write_instance(i: &Instance, axes: &[Axis], version: u32) -> Result<Value> {
    let mut e = Vec::new();
    let in_properties = version >= 4 && i.extra.get(Family::Glyphs, "name").is_none();
    if !i.name.is_empty() && !in_properties {
        e.push(("name".into(), string(&i.name)));
    }
    if !i.location.is_empty() {
        e.push(("axesValues".into(), write_numbers(&i.location.in_order(axes), "instance")?));
    }
    if !i.exports {
        e.push(("exports".into(), int(0)));
    }
    design::push_instance_fields(&mut e, i)?;
    if in_properties {
        info::push_properties(&mut e, &with_style_name(&i.properties, &i.name));
    } else {
        info::push_properties(&mut e, &i.properties);
    }
    info::push_params(&mut e, &i.params);
    info::push_user_data(&mut e, &i.user_data);
    // The reader always takes `exports`, so an entry of that key is version 2's spelling of the field.
    Ok(Value::Dict(finish(e, &without_key(&i.extra, "exports", true))))
}

fn read_metric(v: Value, at: &str) -> Result<MetricDef> {
    let mut d = as_dict(v, at)?;
    let kind = opt_string(&mut d, "type", at)?.unwrap_or_default();
    let name = opt_string(&mut d, "name", at)?;
    let filter = opt_string(&mut d, "filter", at)?;
    Ok(MetricDef { kind, name, filter, extra: into_extra(d), id: Default::default() })
}

fn read_master(v: Value, at: &str) -> Result<Master> {
    let mut d = as_dict(v, at)?;
    let id = opt_string(&mut d, "id", at)?.ok_or_else(|| bad(at, "a master has no id"))?;
    let mut name = String::new();
    if let Some(stated) = opt_string(&mut d, "name", at)? {
        if usable_name(&stated) {
            name = stated;
        } else {
            // One the model refuses (blanks alone, a line break in it) and an empty one stay as written.
            d.entries.push(("name".into(), string(&stated)));
        }
    }
    let mut location = Vec::new();
    if let Some(v) = take(&mut d, "axesValues") {
        match numbers(&v) {
            Some(n) => location = n,
            None => d.entries.push(("axesValues".into(), v)),
        }
    }
    // Metric values become fields only when every entry is a plain `{over, pos}`; anything else
    // stays as written.
    let mut metric_values = Keyed::default();
    let mut unset_values = None;
    if let Some(values) = take(&mut d, "metricValues") {
        match plain_metric_values(&values) {
            Some(mv) => {
                metric_values = Keyed::as_read(mv);
                let unset = values.as_array().is_some_and(|a| a.items.iter().any(lenient::has_unset));
                unset_values = unset.then_some(values);
            }
            None => d.entries.push(("metricValues".into(), values)),
        }
    }
    let (icon, visible) = take_master_display(&mut d)?;
    let stem_values = Keyed::as_read(design::take_values(&mut d, "stemValues"));
    let number_values = Keyed::as_read(design::take_values(&mut d, "numberValues"));
    let guides = design::take_guides(&mut d);
    let properties = info::take_properties(&mut d);
    let params = info::take_params(&mut d);
    let user_data = info::take_user_data(&mut d);
    let mut extra = into_extra(d);
    if let Some(values) = unset_values {
        extra.push(Family::Native, lenient::METRIC_VALUES, values);
    }
    Ok(Master {
        id,
        name,
        location: PerAxis::as_read(location),
        metric_values,
        icon,
        visible,
        stem_values,
        number_values,
        guides,
        properties,
        params,
        user_data,
        extra,
        ..Default::default()
    })
}

/// A master's `iconName` and `visible`.
pub(crate) fn take_master_display(d: &mut Dict) -> Result<(Option<String>, bool)> {
    let icon = take_plain_string(d, "iconName");
    let visible = match d.get("visible") {
        Some(v) if matches!(v.as_num(), Some(Num::Int(1))) => {
            take(d, "visible");
            true
        }
        _ => false,
    };
    Ok((icon, visible))
}

/// What [`take_master_display`] took, and the master's properties, parameters and user data.
/// `Color Palettes` takes the form of format `version` ([`palettes::for_version`]).
pub(crate) fn push_master_info(e: &mut Vec<(Str, Value)>, m: &Master, version: u32) {
    if let Some(i) = &m.icon {
        e.push(("iconName".into(), string(i)));
    }
    if m.visible {
        e.push(("visible".into(), int(1)));
    }
    info::push_properties(e, &m.properties);
    info::push_params(e, &palettes::for_version(&m.params, version));
    info::push_user_data(e, &m.user_data);
}

fn plain_metric_values(v: &Value) -> Option<Vec<MetricValue>> {
    v.as_array()?.items.iter().map(plain_metric_value).collect()
}

fn plain_metric_value(v: &Value) -> Option<MetricValue> {
    let d = v.as_dict()?;
    if d.entries.iter().any(|(k, _)| !matches!(k.as_str(), "pos" | "over")) {
        return None;
    }
    let get = |k: &str| d.get(k).map_or(Some(0.0), |v| if lenient::is_unset(v) { Some(0.0) } else { v.as_num().map(Num::as_f64) });
    Some(MetricValue { pos: get("pos")?, over: get("over")? })
}

fn read_glyph(v: Value, at: &str, version: i64) -> Result<Glyph> {
    let mut d = as_dict(v, at)?;
    let name = opt_string(&mut d, "glyphname", at)?.ok_or_else(|| bad(at, "a glyph has no glyphname"))?;
    let at = format!("glyph `{name}`");
    // Code points the writer would spell otherwise (`0062`, read as decimal like other numbers)
    // keep their spelling beside the values; those that are not numbers are kept as written.
    let unicodes = match take(&mut d, "unicode") {
        None => Vec::new(),
        Some(v) => match code_points(&v) {
            Some(u) => {
                if write_code_points(&u).as_ref() != Some(&v) {
                    d.entries.push(("unicode".into(), v));
                }
                u
            }
            None => {
                d.entries.push(("unicode".into(), v));
                Vec::new()
            }
        },
    };
    let export = take(&mut d, "export").map(|v| as_bool01(&v, &format!("{at}.export"))).transpose()?.unwrap_or(true);
    let kern_groups = take_kern_groups(&mut d, KERN_GROUP_KEYS, &at)?;
    let info = glyph::take_glyph_info(&mut d, u32::try_from(version).unwrap_or(3));
    let layers = match take(&mut d, "layers") {
        Some(v) => as_items(v, &at)?.into_iter().map(|l| read_layer(l, &at, u32::try_from(version).unwrap_or(3))).collect::<Result<_>>()?,
        None => Vec::new(),
    };
    Ok(Glyph { name, unicodes, export, kern_groups, info: glyphcraft_model::Rare::new(info), layers, file_name: None, extra: into_extra(d) })
}

fn code_points(v: &Value) -> Option<Vec<u32>> {
    // A number, or a string of digits read as a decimal number (as fontc reads `0062`).
    let one = |v: &Value| match v {
        Value::Number(n) => match n.value() {
            Num::Int(i) => u32::try_from(i).ok(),
            Num::Float(_) => None,
        },
        Value::String(s) if !s.as_str().is_empty() && s.as_str().bytes().all(|b| b.is_ascii_digit()) => s.as_str().parse().ok(),
        _ => None,
    };
    match v {
        Value::Array(a) => a.items.iter().map(one).collect(),
        v => one(v).map(|u| vec![u]),
    }
}

/// The canonical `unicode` value of code points: a number, or a one-line list of them.
fn write_code_points(u: &[u32]) -> Option<Value> {
    match u {
        [] => None,
        [u] => Some(int(*u)),
        // Several code points go on one line, unlike other lists.
        many => Some(Value::Array(Array { items: many.iter().map(|u| int(*u)).collect(), layout: Layout::Compact, ..Default::default() })),
    }
}

/// How versions 3 and 4 read and write the shapes and anchors of a background.
const SHAPES: layer::Shapes = layer::Shapes { take: take_shapes, push: push_shapes, finish };

/// A background's `shapes` and `anchors`; an empty list stays as written.
fn take_shapes(d: &mut Dict, version: u32) -> Option<(Vec<Shape>, Vec<Anchor>)> {
    let filled = |d: &Dict, k: &str| matches!(d.get(k), Some(Value::Array(a)) if !a.items.is_empty());
    let shapes = if filled(d, "shapes") {
        as_items(take(d, "shapes")?, "shapes").ok()?.into_iter().map(|s| shape::read_shape(s, version)).collect()
    } else {
        Vec::new()
    };
    let anchors = if filled(d, "anchors") {
        as_items(take(d, "anchors")?, "anchors")
            .ok()?
            .into_iter()
            .map(|a| shape::read_anchor(a, "background", version).ok().filter(crate::layer::anchor_in_range))
            .collect::<Option<_>>()?
    } else {
        Vec::new()
    };
    Some((shapes, anchors))
}

fn push_shapes(e: &mut Vec<(Str, Value)>, shapes: &[Shape], anchors: &[Anchor], at: &str, version: u32) -> Result<()> {
    if !shapes.is_empty() {
        e.push(("shapes".into(), list(shapes.iter().map(|s| shape::write_shape(s, at, version)).collect::<Result<_>>()?)));
    }
    if !anchors.is_empty() {
        e.push(("anchors".into(), list(anchors.iter().map(|a| shape::write_anchor(a, at, version)).collect::<Result<_>>()?)));
    }
    Ok(())
}

/// The width of a layer that states none. The reference app always writes one; hand-written
/// files may not, and glyphsLib and fontc read 600 then.
pub(crate) const DEFAULT_LAYER_WIDTH: f64 = 600.0;

fn read_layer(v: Value, at: &str, version: u32) -> Result<Layer> {
    let mut d = as_dict(v, at)?;
    let id = opt_string(&mut d, "layerId", at)?.ok_or_else(|| bad(at, "a layer has no layerId"))?;
    let at = format!("{at} layer `{id}`");
    let master = opt_string(&mut d, "associatedMasterId", &at)?.unwrap_or_else(|| id.clone());
    let width = take(&mut d, "width").map(|v| as_f64(&v, &format!("{at}.width"))).transpose()?.unwrap_or(DEFAULT_LAYER_WIDTH);
    let shapes = match take(&mut d, "shapes") {
        Some(v) => as_items(v, &at)?.into_iter().map(|s| shape::read_shape(s, version)).collect(),
        None => Vec::new(),
    };
    let anchors = match take(&mut d, "anchors") {
        Some(v) => as_items(v, &at)?.into_iter().map(|a| shape::read_anchor(a, &at, version)).collect::<Result<_>>()?,
        None => Vec::new(),
    };
    let info = layer::take_layer_info(&mut d, version, &SHAPES);
    Ok(Layer { id, master, width, shapes, anchors, info: glyphcraft_model::Rare::new(info), extra: into_extra(d) })
}

pub(crate) fn raw(value: Value) -> Shape {
    Shape::Raw(RawShape::new(Family::Glyphs, value))
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

fn num(f: f64, at: &str) -> Result<Value> {
    Number::float(f).map(Value::Number).ok_or_else(|| bad(at, "a value is not a finite number"))
}

fn int(i: impl Into<i64>) -> Value {
    Value::Number(Number::int(i.into()))
}

fn string(s: &str) -> Value {
    Value::String(Str::new(s))
}

fn list(items: Vec<Value>) -> Value {
    Value::Array(Array { items, layout: Layout::Multiline, ..Default::default() })
}

fn pair(a: f64, b: f64, at: &str) -> Result<Value> {
    Ok(Value::Array(Array { items: vec![num(a, at)?, num(b, at)?], layout: Layout::Compact, ..Default::default() }))
}

/// The fields' entries plus the extra entries of this family, keys sorted byte-wise. A field
/// wins over an extra entry with the same key.
///
/// A value kept for its layout ([`LAYOUT_KEY`]) replaces its field's value while the two say the
/// same ([`same_value`]), whichever version is written; once the field is edited the kept value no
/// longer matches and is left out, and the writer's layout is used. A key an object has twice is
/// written twice, unless a field has it. Items the reader could not read go back into the lists and
/// tables they are from ([`unread::merge`]).
fn finish(mut entries: Vec<(Str, Value)>, extra: &Extra) -> Dict {
    unread::merge(&mut entries, extra);
    let kept: HashMap<&str, &Value> = extra
        .iter()
        .filter(|e| matches!(e.family, Family::Native | Family::Glyphs) && e.key.as_str() != V2_KEYS)
        .filter_map(|e| e.key.as_str().strip_prefix(LAYOUT_KEY).map(|k| (k, &e.value)))
        .collect();
    if !kept.is_empty() {
        let mut written = Vec::new();
        for (k, v) in &mut entries {
            if let Some((key, source)) = kept.get_key_value(k.as_str())
                && same_value(v, source)
            {
                *v = (*source).clone();
                written.push(*key);
            }
        }
        kept::record(&kept, &written);
    }
    let fields = entries.len();
    for e in extra.of(Family::Glyphs) {
        let record = e.key.as_str().starts_with(LAYOUT_KEY) || unread::is_record(e.key.as_str());
        if !record && !entries.iter().take(fields).any(|(k, _)| k.as_str() == e.key.as_str()) {
            entries.push((e.key.clone(), e.value.clone()));
        }
    }
    entries.sort_by(|a, b| a.0.as_str().as_bytes().cmp(b.0.as_str().as_bytes()));
    Dict { entries, layout: Layout::Multiline, ..Default::default() }
}

/// The properties with `family` as the family name they state. Values of other languages stay; the
/// default language gets a value where it has none, and the property goes first where there is none.
fn sync_v4_family_name(props: &glyphcraft_model::Properties, family: &str) -> glyphcraft_model::Properties {
    let mut props = props.clone();
    if v4_family_name(&props).as_deref() == Some(family) {
        return props;
    }
    let value = || glyphcraft_model::Localized { language: glyphcraft_model::DEFAULT_LANGUAGE.into(), value: family.into(), extra: Extra::new() };
    match props.0.iter_mut().find(|p| p.key == FAMILY_NAMES) {
        Some(p) => match &mut p.value {
            PropertyValue::Localized(v) => match default_value_at(v).and_then(|at| v.get_mut(at)) {
                Some(l) => l.value = family.into(),
                None => v.insert(0, value()),
            },
            PropertyValue::Single(s) => *s = family.into(),
        },
        None => props
            .0
            .insert(0, glyphcraft_model::Property { key: FAMILY_NAMES.into(), value: PropertyValue::Localized(vec![value()]), extra: Extra::new() }),
    }
    props
}

fn write_font(font: &Font, version: u32) -> Result<Dict> {
    let mut e: Vec<(Str, Value)> = vec![(".formatVersion".into(), int(version))];
    let mut extra = without_stale_v2_names(&font.info.properties, &font.extra);
    // Left-to-right kerning read from the version 2 key is written back as kept while the table
    // is unchanged. A changed table, empty included, goes under the version 3 key, and the stale
    // version 2 table is dropped so that reopening the file does not bring it back. A version 2
    // key the reader did not take the kerning from (the file had `kerningLTR`, or the table did
    // not parse) is written back as read.
    let kept = extra.get(Family::Glyphs, V2_KERNING).filter(|_| font.source.glyphs_v2_kerning).and_then(kern_table);
    let ltr_key = match &kept {
        Some(table) if *table == font.kerning.ltr => None,
        _ => Some("kerningLTR"),
    };
    if kept.is_some() && ltr_key.is_some() {
        extra.to_mut().remove(Family::Glyphs, V2_KERNING);
    }
    let settings = v2_settings_to_write(&font.info.settings, &mut extra);
    let extra: &Extra = &extra;
    if version < 4 && !font.family_name.is_empty() {
        e.push(("familyName".into(), string(&font.family_name)));
    }
    push_font_info_common(&mut e, font, &palettes::for_version(&font.info.params, version));
    design::push_defs(&mut e, &font.stems, &font.numbers);
    let properties = without_kept_v2_names(&font.info.properties, extra);
    if version >= 4 && !font.family_name.is_empty() {
        info::push_properties(&mut e, &sync_v4_family_name(&properties, &font.family_name));
    } else {
        info::push_properties(&mut e, &properties);
    }
    info::push_settings(&mut e, &settings)?;
    e.push(("unitsPerEm".into(), int(font.units_per_em)));
    e.push(("versionMajor".into(), int(font.version_major)));
    e.push(("versionMinor".into(), int(font.version_minor)));
    if !font.metrics.is_empty() {
        e.push(("metrics".into(), list(font.metrics.iter().map(write_metric).collect())));
    }
    if !font.axes.is_empty() {
        e.push(("axes".into(), list(font.axes.iter().map(write_axis).collect())));
    }
    push_features(&mut e, font, "tag");
    push_ui_and_note(&mut e, font);
    if !font.instances.is_empty() {
        e.push(("instances".into(), list(font.instances.iter().map(|i| write_instance(i, &font.axes, version)).collect::<Result<_>>()?)));
    }
    let metrics = lenient::metric_ids(&font.metrics);
    e.push(("fontMaster".into(), list(font.masters.iter().map(|m| write_master(m, font, &metrics, version)).collect::<Result<_>>()?)));
    e.push(("glyphs".into(), list(font.glyphs.iter().map(|g| write_glyph(g, &font.axes, version).map(Value::Dict)).collect::<Result<_>>()?)));
    let tables = [(ltr_key, &font.kerning.ltr), (Some("kerningRTL"), &font.kerning.rtl), (Some("kerningVertical"), &font.kerning.vertical)];
    for (key, table) in tables {
        if let Some(key) = key
            && !table.is_empty()
        {
            e.push((key.into(), write_kern_table(table)?));
        }
    }
    if version >= 4 && !font.kerning.context.is_empty() {
        e.push(("kerningContext".into(), write_kern_context(&font.kerning.context)?));
    }
    Ok(finish(e, extra))
}

fn write_metric(m: &MetricDef) -> Value {
    let mut e = Vec::new();
    if !m.kind.is_empty() {
        e.push(("type".into(), string(&m.kind)));
    }
    if let Some(n) = &m.name {
        e.push(("name".into(), string(n)));
    }
    if let Some(f) = &m.filter {
        e.push(("filter".into(), string(f)));
    }
    Value::Dict(finish(e, &m.extra))
}

fn write_master(m: &Master, font: &Font, metrics: &[String], version: u32) -> Result<Value> {
    let mut e = vec![("id".into(), string(&m.id))];
    if !m.name.is_empty() {
        e.push(("name".into(), string(&m.name)));
    }
    if !m.location.is_empty() {
        e.push(("axesValues".into(), write_numbers(&m.location.in_order(&font.axes), "axesValues")?));
    }
    if !m.metric_values.is_empty() {
        // Values the file has none for are written as it has them while nothing set them.
        let unset = lenient::unset_values(m, metrics);
        let values = m
            .metric_values
            .in_order(&font.metrics)
            .iter()
            .enumerate()
            .map(|(i, v)| {
                if let Some(item) = metrics.get(i).and_then(|id| unset.get(id.as_str()))
                    && plain_metric_value(item).as_ref() == Some(v)
                {
                    return Ok((*item).clone());
                }
                let mut d = Vec::new();
                if v.over != 0.0 {
                    d.push(("over".into(), num(v.over, "metricValues")?));
                }
                if v.pos != 0.0 {
                    d.push(("pos".into(), num(v.pos, "metricValues")?));
                }
                Ok(Value::Dict(Dict { entries: d, layout: Layout::Multiline, ..Default::default() }))
            })
            .collect::<Result<_>>()?;
        e.push(("metricValues".into(), list(values)));
    }
    design::push_values(&mut e, "stemValues", &m.stem_values.in_order(&font.stems))?;
    design::push_values(&mut e, "numberValues", &m.number_values.in_order(&font.numbers))?;
    design::push_guides(&mut e, &m.guides)?;
    push_master_info(&mut e, m, version);
    Ok(Value::Dict(finish(e, &m.extra)))
}

/// One glyph's dictionary in format version 3 or 4.
fn write_glyph(g: &Glyph, axes: &[Axis], version: u32) -> Result<Dict> {
    kept::in_glyph(&g.name, || write_glyph_in(g, axes, version))
}

fn write_glyph_in(g: &Glyph, axes: &[Axis], version: u32) -> Result<Dict> {
    let at = format!("glyph `{}`", g.name);
    let mut e = vec![("glyphname".into(), string(&g.name))];
    // A spelling kept from reading, while it still reads as the code points. One that reads as
    // other code points is stale: with none left it would be written in place of the field.
    let spelling = g.extra.get(Family::Glyphs, "unicode");
    let kept = spelling.filter(|v| code_points(v).as_deref() == Some(g.unicodes.as_slice())).cloned();
    let stale = kept.is_none() && spelling.and_then(code_points).is_some();
    if let Some(v) = kept.or_else(|| write_code_points(&g.unicodes)) {
        e.push(("unicode".into(), v));
    }
    if !g.export {
        e.push(("export".into(), int(0)));
    }
    push_kern_groups(&mut e, &g.kern_groups, KERN_GROUP_KEYS);
    glyph::push_glyph_info(&mut e, &g.info, version);
    e.push(("layers".into(), list(g.layers.iter().map(|l| write_layer(l, axes, &at, version)).collect::<Result<_>>()?)));
    Ok(finish(e, &without_key(&g.extra, "unicode", stale)))
}

fn write_layer(l: &Layer, axes: &[Axis], at: &str, version: u32) -> Result<Value> {
    let at = format!("{at} layer `{}`", l.id);
    let mut e = vec![("layerId".into(), string(&l.id))];
    if l.id != l.master {
        e.push(("associatedMasterId".into(), string(&l.master)));
    }
    e.push(("width".into(), num(l.width, &at)?));
    push_shapes(&mut e, &l.shapes, &l.anchors, &at, version)?;
    layer::push_layer_info(&mut e, &l.info, axes, version, &SHAPES, &at)?;
    Ok(Value::Dict(finish(e, &l.extra)))
}

/// A matrix as position, scale, rotation in degrees and slant in degrees.
pub(crate) type Decomposed = ((f64, f64), (f64, f64), f64, (f64, f64));

/// The real roots of `a·x² + b·x + c` (fontTools' `solveQuadratic`: a linear equation when `a`
/// is close to 0).
fn quadratic_roots(a: f64, b: f64, c: f64) -> Vec<f64> {
    const EPSILON: f64 = 1e-10;
    if a.abs() < EPSILON {
        return if b.abs() < EPSILON { Vec::new() } else { vec![-c / b] };
    }
    let dd = b * b - 4.0 * a * c;
    if dd < 0.0 {
        return Vec::new();
    }
    let r = dd.sqrt();
    vec![(-b + r) / 2.0 / a, (-b - r) / 2.0 / a]
}

/// A matrix as the format's component fields, applied as translate · slant · rotate · scale
/// ([`glyphcraft_model::Transform::affine`]); `None` for a singular matrix. Ported from
/// glyphsLib's `decomposeGlyphs3Transform` (Apache-2.0): of the slants that leave a rotation and
/// a scale, the one without a vertical slant is preferred, then the gentlest; a mirror is a
/// negative horizontal scale rather than a turn by 180°.
pub(crate) fn decompose([a, b, c, d, dx, dy]: [f64; 6]) -> Option<Decomposed> {
    const TINY: f64 = 1e-12;
    if ![a, b, c, d, dx, dy].iter().all(|v| v.is_finite()) {
        return None;
    }
    if b == 0.0 && c == 0.0 {
        return Some(((dx, dy), (a, d), 0.0, (0.0, 0.0)));
    }
    // The linear part as rows [[a, c], [b, d]]: M = K · R · S with K = [[1, kx], [ky, 1]],
    // kx = tan(slant x), ky = tan(slant y). That holds exactly when the columns of K⁻¹ · M are
    // orthogonal, which puts (kx, ky) on a conic; its points on the axes, and the one without
    // rotation, are the candidates.
    let linear = a * d + c * b;
    let constant = a * c + b * d;
    let mut candidates: Vec<(f64, f64)> = quadratic_roots(b * d, -linear, constant).into_iter().map(|kx| (kx, 0.0)).collect();
    candidates.extend(quadratic_roots(a * c, -linear, constant).into_iter().map(|ky| (0.0, ky)));
    if a.abs() > TINY && d.abs() > TINY {
        candidates.push((c / d, b / a));
    }
    let close = |x: [f64; 4], y: [f64; 4]| {
        let magnitude = y.iter().fold(1.0f64, |m, v| m.max(v.abs()));
        x.iter().zip(&y).all(|(p, q)| (p - q).abs() <= 1e-9 * magnitude)
    };
    let mut best: Option<((u8, f64), Decomposed)> = None;
    for (kx, ky) in candidates {
        let det = 1.0 - kx * ky;
        if det.abs() < 1e-9 {
            continue;
        }
        let (n00, n01) = ((a - kx * b) / det, (c - kx * d) / det);
        let (n10, n11) = ((b - ky * a) / det, (d - ky * c) / det);
        let sx = n00.hypot(n10);
        if sx < TINY {
            continue;
        }
        let angle = n10.atan2(n00);
        let sy = -angle.sin() * n01 + angle.cos() * n11;
        let fields: Decomposed = ((dx, dy), (sx, sy), angle.to_degrees(), (kx.atan().to_degrees(), ky.atan().to_degrees()));
        let t = glyphcraft_model::Transform::Decomposed { pos: fields.0, scale: fields.1, angle: fields.2, slant: fields.3 };
        let m = t.affine().as_coeffs();
        if !close([m[0], m[1], m[2], m[3]], [a, b, c, d]) {
            continue;
        }
        let rank = (u8::from(ky.abs() >= TINY), kx * kx + ky * ky);
        if best.as_ref().is_none_or(|(r, _)| rank.0 < r.0 || (rank.0 == r.0 && rank.1 < r.1)) {
            best = Some((rank, fields));
        }
    }
    let (_, (pos, (mut sx, mut sy), mut angle, slant)) = best?;
    if (angle.abs() - 180.0).abs() < 1e-9 && sy < 0.0 {
        (angle, sx, sy) = (0.0, -sx, -sy);
    }
    let snap = |v: f64| if v.abs() < 1e-9 { 0.0 } else { v };
    let fields = (pos, (sx, sy), snap(angle), (snap(slant.0), snap(slant.1)));
    Some(tidy(fields, [a, b, c, d]))
}

/// The decomposed fields with the noise of the arithmetic taken off: each value rounded to the
/// fewest decimals (4 to 10; the reference app writes up to 4) that still give the same matrix.
fn tidy(fields: Decomposed, m: [f64; 4]) -> Decomposed {
    let (pos, scale, angle, slant) = fields;
    for decimals in 4..=10 {
        let f = 10f64.powi(decimals);
        let r = |v: f64| (v * f).round() / f;
        let t = glyphcraft_model::Transform::Decomposed { pos, scale: (r(scale.0), r(scale.1)), angle: r(angle), slant: (r(slant.0), r(slant.1)) };
        let c = t.affine().as_coeffs();
        let magnitude = m.iter().fold(1.0f64, |x, v| x.max(v.abs()));
        if c.iter().zip(&m).all(|(p, q)| (p - q).abs() <= 1e-12 * magnitude) {
            return (pos, (r(scale.0), r(scale.1)), r(angle), (r(slant.0), r(slant.1)));
        }
    }
    fields
}

#[cfg(test)]
mod reader_cases_tests;
#[cfg(test)]
mod tests;
