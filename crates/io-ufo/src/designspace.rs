//! A designspace and its UFOs: one document with a master per source.
//!
//! The reader reads each referenced UFO ([`crate::ufo`]) and merges them: the masters in source
//! order, the glyphs in the default source's order followed by glyphs only other sources have,
//! font-wide values from the default source (the one at every axis's default, else the first).
//! A source that names a `layer` of a UFO becomes a master whose layers are that UFO layer's
//! glyphs. Of a UFO that sources use only so, one is the UFO's master ([`crate::ownlayer`]): the
//! default source if it is among them, else the first. Values a master's UFO held differently from the default source's (code points, file
//! names, feature code, export lists, groups, font info) are kept per master and written back as
//! long as the model has not changed the default master's; font info only the default master's UFO states stays there after
//! a change too, unless the master has a value of its own or a missing key means the format's default.
//!
//! The axes ([`axes`]) and the instances and variable fonts ([`instances`]) are model fields; the
//! axes' maps are the font's `Axis Mappings` parameter, and a default source that glyphsLib would
//! not take as the origin is named by a `Variable Font Origin` parameter. The document's `<lib>`
//! is the font's user data, every key of it, as glyphsLib's `to_designspace` puts it there; the
//! font's other lib keys are in each UFO's lib ([`crate::libkeys`]), the two parameters above
//! not repeated.
//!
//! The designspace document itself is kept as read (the XML tree, comments and deprecated
//! elements included) in the font's [`Extra`] under [`Family::Designspace`] (`document`), and the
//! writer changes it only where the model changed, reading the kept element the way the reader
//! does and comparing: axes, maps, source names and locations, instances and variable fonts, and
//! sources and instances added or removed. A document that did not come from a designspace gets
//! one in the layout fontTools' `designspaceLib` writes (format 5.0), with what glyphsLib writes
//! for a `.glyphs` source.
//!
//! Locations are design coordinates in the model, parallel to [`Font::axes`]. A dimension given in
//! user coordinates is mapped through the axis's `map` elements when read and written back
//! unchanged while the design value stays the same (`roundtrip.designspaceCoordinates`).
//!
//! Intermediate layers get sparse sources ([`sparse`]) and alternate layers become glyphs of their
//! own with `<rules>` ([`rules`]), as glyphsLib writes them; the reader turns that form back into
//! layers when the result writes back the same ([`read`]).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::axes::{AXIS_MAPPINGS, DEFAULT_SOURCE, ORIGIN, ORIGIN_READ, default_source, named_origin, piecewise_linear_map};
use glyphcraft_model::fc_keys::CROSS_AXIS_MAPPINGS;
use glyphcraft_model::{
    Axes, Extra, Family, FileStore, Font, FontInfo, Glyph, GlyphTable, Instance, KernTable, Kerning, Keyed, Master, MetricDef, MetricId, MetricValue,
    Param, PerAxis, RaisedRules, Source, SourceFormat, UserData, stated_name, ufo_kept,
};
use glyphcraft_plist::xml::{self, Element, Node as XNode, Text};
use glyphcraft_plist::{Array, Dict, Value, xmlplist};

use crate::fontinfo;
use crate::ownkeys::{self, Doc};
use crate::ownlayer::{self, OwnLayer, first_free};
use crate::ufo::{self, FEATURES_KEY, Named, ReadUfo, Target};
use crate::{Files, Result, UfoError, bad};

mod axes;
mod instances;
mod location_labels;
mod rules;
mod sparse;

pub use rules::MAX_REGIONS;
/// The extra key that marks a glyph the writer made of alternate layers.
pub(crate) const BRACKET_GLYPH: &str = rules::MADE;
/// What the name of a bracket glyph has after its glyph's name.
pub(crate) const BRACKET_INFIX: &str = rules::INFIX;

const DOC: &str = "the designspace";
/// Most sources, instances or axes one designspace may have.
pub const MAX_ITEMS: usize = 10_000;

/// A designspace written out: the document and each UFO's files, by the `filename` the document
/// gives it.
pub struct Written {
    pub document: String,
    pub ufos: BTreeMap<String, Files>,
    /// The file name of the UFO each master is in, in the masters' order.
    pub files: Vec<String>,
}

struct AxisInfo {
    name: String,
    tag: String,
    /// User-space default, and the user → design map.
    user_default: f64,
    map: Vec<(f64, f64)>,
}

impl AxisInfo {
    fn to_design(&self, user: f64) -> f64 {
        piecewise_linear_map(user, &self.map)
    }

    fn design_default(&self) -> f64 {
        self.to_design(self.user_default)
    }
}

fn number(el: &Element, attr: &str) -> Result<Option<f64>> {
    match el.attr(attr) {
        None => Ok(None),
        Some(v) => match v.trim().parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(Some(f)),
            _ => Err(bad(DOC, format!("`<{} {attr}=\"{v}\">` is not a number", el.name()))),
        },
    }
}

/// Refuses a map that gives one input two outputs; a point written twice is one point.
fn check_map_inputs(axis: &str, map: &[(f64, f64)]) -> Result<()> {
    let mut points = map.to_vec();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in points.windows(2) {
        if let [(i, first), (j, second)] = w
            && i == j
            && first != second
        {
            return Err(bad(DOC, format!("axis `{axis}` maps the value {i} to both {first} and {second}")));
        }
    }
    Ok(())
}

fn read_axes(root: &Element) -> Result<Vec<AxisInfo>> {
    let Some(axes) = root.child("axes") else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for a in axes.elements().filter(|e| e.name() == "axis") {
        if out.len() >= MAX_ITEMS {
            return Err(bad(DOC, format!("more than {MAX_ITEMS} axes")));
        }
        let name = a.attr("name").ok_or_else(|| bad(DOC, "an axis has no name"))?.to_string();
        let user_default = match number(a, "default")? {
            Some(d) => d,
            // A discrete axis without a default takes its first value.
            None => a.attr("values").and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse().ok()).unwrap_or(0.0),
        };
        let mut map = Vec::new();
        for m in a.elements().filter(|e| e.name() == "map") {
            if let (Some(i), Some(o)) = (number(m, "input")?, number(m, "output")?) {
                map.push((i, o));
            }
        }
        check_map_inputs(&name, &map)?;
        out.push(AxisInfo { tag: a.attr("tag").unwrap_or("").to_string(), name, user_default, map });
    }
    Ok(out)
}

/// A location element's design coordinates, parallel to the axes; dimensions not given take the
/// axis default.
fn read_location(parent: &Element, axes: &[AxisInfo], labels: &HashMap<String, Vec<f64>>) -> Result<Vec<f64>> {
    if let Some(label) = parent.attr("location")
        && let Some(loc) = labels.get(label)
    {
        return Ok(loc.clone());
    }
    let mut loc: Vec<f64> = axes.iter().map(AxisInfo::design_default).collect();
    let Some(location) = parent.child("location") else { return Ok(loc) };
    for d in location.elements().filter(|e| e.name() == "dimension") {
        let Some(name) = d.attr("name") else { continue };
        let Some(i) = axes.iter().position(|a| a.name == name) else { continue };
        let value = match (number(d, "xvalue")?, number(d, "uservalue")?) {
            (Some(x), _) => x,
            (None, Some(u)) => axes.get(i).map_or(u, |a| a.to_design(u)),
            (None, None) => continue,
        };
        if let Some(slot) = loc.get_mut(i) {
            *slot = value;
        }
    }
    Ok(loc)
}

/// The top-level location labels (format 5), by name.
fn read_labels(root: &Element, axes: &[AxisInfo]) -> Result<HashMap<String, Vec<f64>>> {
    let mut out = HashMap::new();
    if let Some(labels) = root.child("labels") {
        for l in labels.elements().filter(|e| e.name() == "label") {
            if let Some(name) = l.attr("name") {
                let loc = read_location(l, axes, &HashMap::new())?;
                out.insert(name.to_string(), loc);
            }
        }
    }
    Ok(out)
}

struct SourceInfo {
    id: String,
    filename: String,
    layer: Option<String>,
    style_name: Option<String>,
    location: Vec<f64>,
}

fn source_elements(root: &Element) -> Vec<&Element> {
    root.child("sources").map(|s| s.elements().filter(|e| e.name() == "source").collect()).unwrap_or_default()
}

/// The master id of each source: its `name`, or `source<n>` where it has none or repeats one, with
/// the first number from its place on that gives an id no source has.
fn source_ids(sources: &[&Element]) -> Vec<String> {
    let stated: HashSet<&str> = sources.iter().filter_map(|s| s.attr("name")).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(sources.len());
    let mut next = 0;
    for (i, s) in sources.iter().enumerate() {
        let id = match s.attr("name") {
            Some(n) if !n.is_empty() && !seen.contains(n) => n.to_string(),
            _ => {
                next = i.max(next);
                let mut id = format!("source{next}");
                while stated.contains(id.as_str()) || seen.contains(&id) {
                    next += 1;
                    id = format!("source{next}");
                }
                id
            }
        };
        seen.insert(id.clone());
        out.push(id);
    }
    out
}

/// The parts of a UFO's file name that say where it is: `./A.ufo` is `A.ufo`.
fn place(name: &str) -> impl Iterator<Item = &str> {
    name.split('/').filter(|part| *part != ".")
}

/// `name` without the parts that say nothing about where the UFO is: two names of one place compare equal.
pub fn place_text(name: &str) -> String {
    place(name).collect::<Vec<_>>().join("/")
}

/// The `filename` of every source, as written, without repeats, in order: the UFOs to read. A
/// layer source that spells a master's UFO in another way (`./A.ufo` for `A.ufo`) adds none. A UFO
/// that sources use only through layers has the spelling of the one that is its master.
pub fn ufo_paths(text: &str) -> Result<Vec<String>> {
    let doc = xml::parse(text).map_err(|e| UfoError::Syntax { file: DOC.into(), error: e })?;
    let elements = source_elements(&doc.root);
    let own: HashSet<&str> = elements.iter().filter(|s| s.attr("layer").is_none()).filter_map(|s| s.attr("filename")).collect();
    let places: HashSet<String> = own.iter().map(|f| place_text(f)).collect();
    let mut layers_only: Option<Vec<String>> = None;
    let mut out: Vec<String> = Vec::new();
    for s in &elements {
        let Some(mut f) = s.attr("filename") else { continue };
        if !own.contains(f) {
            let at = place_text(f);
            if places.contains(&at) {
                continue;
            }
            if layers_only.is_none() {
                layers_only = Some(layer_only_ufos(&doc.root, &elements)?);
            }
            f = layers_only.iter().flatten().find(|m| place_text(m) == at).map_or(f, String::as_str);
        }
        if !out.iter().any(|x| x == f) {
            out.push(f.to_string());
        }
    }
    Ok(out)
}

/// The UFOs that the sources `elements` use only through layers, as the source that is the UFO's
/// master spells each.
fn layer_only_ufos(root: &Element, elements: &[&Element]) -> Result<Vec<String>> {
    let axes = read_axes(root)?;
    let labels = read_labels(root, &axes)?;
    let mut sources = Vec::with_capacity(elements.len());
    for (el, id) in elements.iter().zip(source_ids(elements)) {
        // The reader refuses a source without a file name.
        let Some(filename) = el.attr("filename") else { return Ok(Vec::new()) };
        sources.push(SourceInfo {
            id,
            filename: filename.to_string(),
            layer: el.attr("layer").map(str::to_string),
            style_name: None,
            location: read_location(el, &axes, &labels)?,
        });
    }
    let (_, holds) = masters_of_ufos(&sources, &axes);
    Ok(sources.iter().zip(holds).filter(|(s, holds)| *holds && s.layer.is_some()).map(|(s, _)| s.filename.clone()).collect())
}

/// The place of the default source among `sources`, and which sources are the master of a UFO: those
/// without a `layer`, and of a UFO that has none the default source, else the first.
fn masters_of_ufos(sources: &[SourceInfo], axes: &[AxisInfo]) -> (usize, Vec<bool>) {
    let places: Vec<String> = sources.iter().map(|s| place_text(&s.filename)).collect();
    let own: HashSet<&str> = sources.iter().zip(&places).filter(|(s, _)| s.layer.is_none()).map(|(_, p)| p.as_str()).collect();
    let locations: Vec<Option<&[f64]>> =
        sources.iter().zip(&places).map(|(s, p)| (s.layer.is_none() || !own.contains(p.as_str())).then_some(s.location.as_slice())).collect();
    let default = default_place(&locations, axes);
    let mut masters: HashMap<&str, usize> = HashMap::new();
    if let Some(p) = places.get(default) {
        masters.insert(p, default);
    }
    for (i, p) in places.iter().enumerate() {
        masters.entry(p).or_insert(i);
    }
    let holds = sources.iter().zip(&places).enumerate();
    let holds = holds.map(|(i, (s, p))| s.layer.is_none() || !own.contains(p.as_str()) && masters.get(p.as_str()) == Some(&i)).collect();
    (default, holds)
}

fn ds(x: &mut Extra, key: &str, v: Value) {
    x.push(Family::Designspace, key, v);
}

fn ds_str<'a>(x: &'a Extra, key: &str) -> Option<&'a str> {
    x.get(Family::Designspace, key).and_then(Value::as_str)
}

/// Reads a designspace and the UFOs it refers to, given by their `filename` as written.
///
/// Sparse sources and rules in glyphsLib's form become the intermediate and alternate layers they
/// were made from ([`sparse`], [`rules`]) when writing that reading gives back the files as read,
/// or the files the plain reading writes; otherwise a sparse source is a master made of a UFO
/// layer's glyphs and a rule's glyphs are glyphs of their own.
pub fn read(text: &str, ufos: &BTreeMap<String, Files>) -> Result<Font> {
    read_reporting(text, ufos).map(|(font, _)| font)
}

/// [`read`] without the intermediate and alternate layers: every source is a master, and the rules
/// stay the document's.
pub fn read_sources(text: &str, ufos: &BTreeMap<String, Files>) -> Result<Font> {
    let mut font = read_sources_plain(text, ufos)?;
    ownkeys::unstow(&mut font, Doc::Designspace);
    Ok(font)
}

/// [`read_sources`] with GlyphCraft's own lib keys ([`crate::ownkeys`]) left in the user data.
pub(crate) fn read_sources_plain(text: &str, ufos: &BTreeMap<String, Files>) -> Result<Font> {
    read_as(text, ufos, false).map(|(font, _, _)| font)
}

/// [`read`], with warnings about what was read in a plainer form than the files allow.
pub fn read_reporting(text: &str, ufos: &BTreeMap<String, Files>) -> Result<(Font, Vec<String>)> {
    let (mut font, mut warnings) = read_plain(text, ufos)?;
    warnings.extend(ownkeys::unstow(&mut font, Doc::Designspace));
    Ok((font, warnings))
}

/// [`read_reporting`] with GlyphCraft's own lib keys ([`crate::ownkeys`]) left in the user data.
fn read_plain(text: &str, ufos: &BTreeMap<String, Files>) -> Result<(Font, Vec<String>)> {
    let (font, _, warnings) = read_as(text, ufos, false)?;
    let plain = (font, warnings);
    let doc = xml::parse(text).map_err(|e| UfoError::Syntax { file: DOC.into(), error: e })?;
    let candidates = source_elements(&doc.root).iter().any(|s| s.attr("layer").is_some()) || doc.root.child("rules").is_some();
    if !candidates {
        return Ok(plain);
    }
    let Ok((converted, true, warnings)) = read_as(text, ufos, true) else { return Ok(plain) };
    let Ok(ours) = write_plain(&converted) else { return Ok(plain) };
    // The files as read, or as the plain reading writes them.
    let as_read = ours.document == text && same_ufos(&ours.ufos, ufos);
    if as_read || write_plain(&plain.0).is_ok_and(|b| b.document == ours.document && same_ufos(&ours.ufos, &b.ufos)) {
        Ok((converted, warnings))
    } else {
        Ok(plain)
    }
}

/// Whether two sets of UFOs hold the same files. The date of the last change of a bracket glyph that stands in for a
/// master layer may differ: it is its glyph's, and the reader keeps nothing of the stand-in to write it by.
fn same_ufos(a: &BTreeMap<String, Files>, b: &BTreeMap<String, Files>) -> bool {
    let same_file = |x: &Vec<u8>, y: &Vec<u8>| x == y || matches!((undated_stand_in(x), undated_stand_in(y)), (Some(x), Some(y)) if x == y);
    let same = |x: &Files, y: &Files| x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same_file(v, w)));
    a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
}

/// The GLIF of a bracket glyph that stands in for a master layer, without its date of the last change; `None` for
/// every other file.
fn undated_stand_in(file: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(file).ok()?;
    let mut lines = text.lines().map(str::trim);
    lines.find(|l| *l == format!("<key>{}</key>", rules::ORIGINAL_LAYER_NAME))?;
    if !matches!(lines.next()?, "<string></string>" | "<string/>") {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut skip = false;
    for line in text.lines() {
        if std::mem::take(&mut skip) {
            continue;
        }
        if line.trim() == "<key>com.schriftgestaltung.Glyphs.lastChange</key>" {
            skip = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

/// Whether the layer `l` of the UFO of the master `main` belongs to the source that names the UFO layer `name`. A
/// background that has the name by chance stays a background, unless the layer's entry says that the name is one the
/// writer gave it: then it was a background before it became this source's.
fn is_of_source(l: &glyphcraft_model::Layer, main: &str, name: &str) -> bool {
    l.master == main
        && !l.is_master_layer()
        && l.info.name.as_deref() == Some(name)
        && (!l.is_background_layer() || ownkeys::name_in_file(l) == Some(name))
}

/// The sources that are layers of the UFO of each master, by the master's id, with the model's names of their layers.
pub(crate) fn layer_sources(font: &Font) -> HashMap<String, Vec<(&Master, String)>> {
    let held_in = holding_files(font, &master_files(font));
    let mut out: HashMap<String, Vec<(&Master, String)>> = HashMap::new();
    for (main, file) in font.masters.iter().zip(&held_in).filter(|(m, _)| ds_str(&m.extra, "layer").is_none()) {
        let own =
            OwnLayer::of(font.masters.iter().zip(&held_in).find(|(m, f)| *f == file && ds_str(&m.extra, "layer").is_none()).map_or(main, |(m, _)| m));
        let on_file = font.masters.iter().zip(&held_in).filter(|(_, f)| *f == file);
        let named = on_file.filter_map(|(m, _)| ds_str(&m.extra, "layer").map(|l| (m, own.as_ref().map_or(l, |own| own.model_name(l)).to_string())));
        out.insert(main.id.clone(), named.collect());
    }
    out
}

/// The coordinates of source `i` when it is a sparse source as glyphsLib writes one for
/// intermediate layers: a `layer` of a UFO another source holds, named `<that source's name>
/// <layer>`, whose name states the source's location (axes it leaves out at the other source's;
/// coordinates beyond the axes ignored).
fn brace_source(i: usize, elements: &[&Element], sources: &[SourceInfo], main_of: &HashMap<String, usize>) -> Option<Vec<f64>> {
    let (s, el) = (sources.get(i)?, elements.get(i)?);
    let layer = s.layer.as_ref()?;
    let m = *main_of.get(&s.filename)?;
    let (main_el, main) = (elements.get(m)?, sources.get(m)?);
    if el.attr("name") != Some(sparse::source_name(main_el.attr("name").unwrap_or(""), layer).as_str()) {
        return None;
    }
    // The name may state more coordinates than there are axes; the rest are not written.
    let c = ufo::braced_coordinates(layer)?;
    let n = c.len().min(s.location.len());
    let (stated, rest) = (s.location.get(..n)?, s.location.get(n..)?);
    (c.get(..n) == Some(stated) && main.location.get(n..) == Some(rest)).then_some(c)
}

/// The layers that sources other than the one at `at`, the UFO's master, name of its UFO; an error
/// when two sources name one layer.
fn layers_named(sources: &[SourceInfo], at: usize) -> Result<Vec<&str>> {
    let Some(master) = sources.get(at) else { return Ok(Vec::new()) };
    let place = place_text(&master.filename);
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for s in sources.iter().filter(|s| place_text(&s.filename) == place) {
        let Some(layer) = s.layer.as_deref() else { continue };
        if let Some(first) = seen.insert(layer, &s.id) {
            return Err(bad(&s.filename, format!("the sources `{first}` and `{}` both use the layer `{layer}`", s.id)));
        }
    }
    let mut layers: Vec<&str> = seen.into_keys().filter(|l| Some(*l) != master.layer.as_deref()).collect();
    layers.sort_unstable();
    Ok(layers)
}

/// The place of the default source among `sources`, each its location, `None` for a layer source: the
/// first at the axes' defaults, else the first so near to them that only the rounding of the user value
/// lies between, else the first of all.
fn default_place(sources: &[Option<&[f64]>], axes: &[AxisInfo]) -> usize {
    let defaults: Vec<f64> = axes.iter().map(AxisInfo::design_default).collect();
    let near = |s: &[f64]| s.iter().zip(&defaults).all(|(a, b)| (a - b).abs() <= axes::SAME_PLACE);
    let exact = sources.iter().position(|s| *s == Some(defaults.as_slice()));
    exact.or_else(|| sources.iter().position(|s| s.is_some_and(near))).unwrap_or(0)
}

/// Reads a designspace; with `convert`, sparse sources and rules in glyphsLib's form as the
/// layers they were made from. Whether anything was so read, and the reading's warnings.
fn read_as(text: &str, ufos: &BTreeMap<String, Files>, convert: bool) -> Result<(Font, bool, Vec<String>)> {
    let doc = xml::parse(text).map_err(|e| UfoError::Syntax { file: DOC.into(), error: e })?;
    let root = &doc.root;
    if root.name() != "designspace" {
        return Err(bad(DOC, "the root element is not `<designspace>`"));
    }
    let axes = read_axes(root)?;
    let labels = read_labels(root, &axes)?;
    let elements = source_elements(root);
    if elements.is_empty() {
        return Err(bad(DOC, "it has no sources"));
    }
    if elements.len() > MAX_ITEMS {
        return Err(bad(DOC, format!("more than {MAX_ITEMS} sources")));
    }
    let ids = source_ids(&elements);
    let mut sources = Vec::new();
    for (el, id) in elements.iter().zip(ids) {
        let filename = el.attr("filename").ok_or_else(|| bad(DOC, format!("the source `{id}` has no filename")))?.to_string();
        sources.push(SourceInfo {
            id,
            filename,
            layer: el.attr("layer").map(str::to_string),
            style_name: el.attr("stylename").map(str::to_string),
            location: read_location(el, &axes, &labels)?,
        });
    }
    let (default_index, holds) = masters_of_ufos(&sources, &axes);
    let holds = |i: usize| holds.get(i).copied().unwrap_or(false);

    // Read each source's UFO as its master; a UFO two sources share is read for each.
    let mut warnings: Vec<String> = Vec::new();
    let mut read: Vec<Option<ReadUfo>> = Vec::new();
    let mut main_of: HashMap<String, usize> = HashMap::new();
    for (i, s) in sources.iter().enumerate() {
        if !holds(i) {
            read.push(None);
            continue;
        }
        let files = ufos.get(&s.filename).ok_or_else(|| bad(&s.filename, "the UFO is missing"))?;
        let r = match &s.layer {
            None => ufo::read_master(files, &s.id),
            Some(layer) => ufo::read_master_as(files, &s.id, Some(Named { layer, others: &layers_named(&sources, i)? })),
        };
        let r = r.map_err(|e| prefix_error(&s.filename, e))?;
        if !main_of.contains_key(&s.filename) {
            warnings.extend(r.warnings.iter().map(|w| format!("{}: {w}", s.filename)));
            main_of.insert(s.filename.clone(), i);
        }
        read.push(Some(r));
    }
    // A layer source may spell its UFO's name in another way than the source that reads it.
    let mut by_place: HashMap<String, usize> = HashMap::new();
    for (i, s) in sources.iter().enumerate().filter(|(i, _)| holds(*i)) {
        by_place.entry(place_text(&s.filename)).or_insert(i);
    }
    for s in sources.iter().filter(|s| s.layer.is_some()) {
        if main_of.contains_key(&s.filename) {
            continue;
        }
        let Some(main) = by_place.get(&place_text(&s.filename)) else { return Err(bad(&s.filename, "no source is the UFO's master")) };
        main_of.insert(s.filename.clone(), *main);
    }
    // The layers read in the default layer's place, by the UFO's master.
    let own_layers: HashMap<usize, OwnLayer> = read.iter().enumerate().filter_map(|(i, r)| Some((i, r.as_ref()?.own_layer.clone()?))).collect();
    let own_of = |s: &SourceInfo| main_of.get(&s.filename).and_then(|m| own_layers.get(m));
    for (i, s) in sources.iter().enumerate() {
        if let (Some(layer), Some(own)) = (&s.layer, own_of(s))
            && !holds(i)
            && !own.lists(layer)
        {
            return Err(bad(&s.filename, format!("the source `{}` uses the layer `{layer}`, which the UFO does not have", s.id)));
        }
    }
    let braced: Vec<Option<Vec<f64>>> =
        (0..sources.len()).map(|i| if convert { brace_source(i, &elements, &sources, &main_of) } else { None }).collect();
    let intermediate: Vec<bool> = braced.iter().map(Option::is_some).collect();
    let default_index =
        if read.get(default_index).is_some_and(Option::is_some) { default_index } else { main_of.values().copied().min().unwrap_or(0) };
    let Some(Some(default)) = read.get(default_index) else { return Err(bad(DOC, "no source can be read")) };

    // Metric kinds over every master; stem definitions from the default source, else the first
    // with stems.
    let kinds = ufo::metric_kinds(read.iter().flatten());
    let stems = ufo::stem_counts(std::iter::once(default).chain(read.iter().flatten()));
    let default_features = default.features.clone();
    let groups = default.groups.clone();
    let (family_name, units_per_em, version_major, version_minor, note, ufo_version) = (
        default.family_name.clone(),
        default.units_per_em,
        default.version_major,
        default.version_minor,
        default.note.clone(),
        default.format_version,
    );
    let default_id = sources.get(default_index).map(|s| s.id.clone()).unwrap_or_default();
    // The default source's font information is the font's; another master keeps what differs.
    let font_info = default.info.clone();

    // Masters, and the glyphs of each.
    let mut masters: Vec<Master> = Vec::new();
    let mut per_master_glyphs: Vec<(usize, Vec<Glyph>)> = Vec::new();
    let mut kerning = Vec::new();
    let mut files = BTreeMap::new();
    let mut main_values: HashMap<String, Keyed<MetricId, MetricValue>> = HashMap::new();
    for (i, slot) in read.iter_mut().enumerate() {
        let Some(r) = slot.take() else { continue };
        let Some(s) = sources.get(i) else { continue };
        let mut master = r.master;
        if i != default_index {
            let own = fontinfo::split(&font_info, r.info, true);
            master.properties = own.properties;
            master.params = own.params;
        }
        master.location = PerAxis::as_read(s.location.clone());
        ufo::place_design(&mut master, &r.metrics, r.design, r.design_raw, &kinds, stems);
        main_values.insert(s.filename.clone(), master.metric_values.clone());
        ds(&mut master.extra, "filename", Value::String(s.filename.as_str().into()));
        if i != default_index && r.features != default_features {
            let pair = vec![opt_text(default_features.as_deref()), opt_text(r.features.as_deref())];
            master.extra.push(Family::Ufo, FEATURES_KEY, Value::Array(Array { items: pair, ..Default::default() }));
        }
        if !r.kerning.firsts.is_empty() {
            kerning.push(r.kerning);
        }
        for (path, bytes) in r.files {
            files.entry(format!("{}/{path}", s.filename)).or_insert(bytes);
        }
        masters.push(master);
        per_master_glyphs.push((i, r.glyphs));
    }
    // Layer sources: masters made of a UFO layer's glyphs.
    let mut layer_masters: Vec<(usize, Master)> = Vec::new();
    for (i, s) in sources.iter().enumerate().filter(|(i, _)| !holds(*i)) {
        let Some(layer) = &s.layer else { continue };
        let in_model = own_of(s).map_or(layer.as_str(), |own| own.model_name(layer));
        let main = main_of.get(&s.filename).and_then(|&m| sources.get(m));
        let main_id = main.map(|m| m.id.clone()).unwrap_or_default();
        if let Some(Some(c)) = braced.get(i) {
            // The layers of that name are intermediate layers at the source's location.
            let coordinates = PerAxis::as_read(c.iter().map(|v| Some(*v)).collect());
            for (_, glyphs) in &mut per_master_glyphs {
                for g in glyphs.iter_mut() {
                    for l in g.layers.iter_mut().filter(|l| is_of_source(l, &main_id, in_model)) {
                        l.info.attrs.coordinates = coordinates.clone();
                    }
                }
            }
            continue;
        }
        let mut master = Master {
            id: s.id.clone(),
            name: stated_name(s.style_name.as_deref().unwrap_or(layer)).to_string(),
            location: PerAxis::as_read(s.location.clone()),
            metric_values: main.and_then(|m| main_values.get(&m.filename)).cloned().unwrap_or_default(),
            ..Default::default()
        };
        ds(&mut master.extra, "filename", Value::String(s.filename.as_str().into()));
        ds(&mut master.extra, "layer", Value::String(layer.as_str().into()));
        for (_, glyphs) in &mut per_master_glyphs {
            for g in glyphs.iter_mut() {
                for l in g.layers.iter_mut().filter(|l| is_of_source(l, &main_id, in_model)) {
                    l.id = s.id.clone();
                    l.master = s.id.clone();
                    l.info.name = None;
                }
            }
        }
        layer_masters.push((i, master));
    }
    // Masters in source order.
    let mut ordered: Vec<(usize, Master)> = per_master_glyphs.iter().map(|(i, _)| *i).zip(masters).collect();
    ordered.extend(layer_masters);
    ordered.sort_by_key(|(i, _)| *i);
    let masters: Vec<Master> = ordered.into_iter().map(|(_, m)| m).collect();

    // Glyphs: the default source's, then the others' new ones.
    per_master_glyphs.sort_by_key(|(i, _)| usize::from(*i != default_index));
    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    // The source of each glyph the default one does not have.
    let mut read_from: HashMap<String, String> = HashMap::new();
    for (i, list) in per_master_glyphs {
        for g in list {
            match index.get(&g.name) {
                None => {
                    if let Some(source) = sources.get(i).filter(|_| i != default_index) {
                        read_from.insert(g.name.clone(), source.id.clone());
                    }
                    index.insert(g.name.clone(), glyphs.len());
                    glyphs.push(g);
                }
                Some(&at) => {
                    let Some(merged) = glyphs.get_mut(at) else { continue };
                    merge_glyph(merged, g);
                }
            }
        }
    }
    let features = default_features.as_deref().map(crate::features::read).unwrap_or_default();
    let mut extra = Extra::new();
    ds(&mut extra, "document", Value::String(text.into()));
    ds(&mut extra, DEFAULT_SOURCE, Value::String(default_id.as_str().into()));
    ds(&mut extra, ufo_kept::READ_FROM, Value::String(default_id.as_str().into()));
    glyphcraft_model::master_lists::mark_stated_whole(&mut extra);
    let family = family_name.unwrap_or_default();
    let model_axes = Axes::from(model_axes(root)?);
    // The axes' maps, as the `Axis Mappings` parameter.
    let mut params = font_info.params;
    // The sources' locations, intermediate layers' included.
    let braced = sources.iter().zip(&intermediate).filter(|(_, b)| **b).map(|(s, _)| s.location.as_slice());
    let places: Vec<Cow<'_, [f64]>> = masters.iter().map(|m| m.location.in_order(&model_axes)).collect();
    let sources: Vec<&[f64]> = places.iter().map(|place| &**place).chain(braced).collect();
    if let Some(v) = doc_mappings(root, &model_axes, &sources)? {
        params.0.push(Param::new(AXIS_MAPPINGS, v));
    }
    let mut user_data = font_user_data(root)?;
    if let Some(v) = axes::read_cross_mappings(root, &model_axes)? {
        user_data.0.insert(CROSS_AXIS_MAPPINGS, v);
    }
    let mut font = Font {
        source: Source { format: SourceFormat::Designspace, ufo_version: Some(ufo_version), ..Default::default() },
        family_name: family.clone(),
        units_per_em: ufo::units_per_em(units_per_em)?,
        version_major,
        version_minor,
        axes: model_axes,
        metrics: kinds.iter().map(|k| MetricDef::new(k)).collect(),
        stems: ufo::stem_defs(stems),
        numbers: Default::default(),
        masters: Arc::new(masters),
        instances: Arc::new(read_instances(root, &instances::Ctx { family: &family, axes: &axes, labels: &labels, unit: &indent_unit(root) })?),
        glyphs: GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect()),
        info: Arc::new(FontInfo {
            properties: font_info.properties,
            params,
            date: font_info.date,
            user_data,
            location_labels: location_labels::read(root, &axes)?,
            ..Default::default()
        }),
        kerning: Arc::new(Kerning { ltr: KernTable::new(kerning), ..Default::default() }),
        features: Arc::new(features),
        groups: Arc::new(groups),
        display_strings: Arc::default(),
        note: note.unwrap_or_default(),
        files: Arc::new(FileStore(files)),
        bitmap_strikes: Arc::default(),
        scans: Arc::default(),
        extra: Arc::new(extra),
    };
    if names_origin(&font, &default_id) {
        Arc::make_mut(&mut font.info).params.0.push(Param::new(ORIGIN, Value::String(default_id.as_str().into())));
        ds(Arc::make_mut(&mut font.extra), ORIGIN_READ, Value::Bool(true));
    }
    warnings.extend(crate::shapedata::read(&mut font));
    crate::glyphkeys::read(&mut font, &default_id);
    glyphcraft_model::mark_widths::MarkWidths::keep_stated(&mut font);
    warnings.extend(crate::shapedata::read_images(&mut font));
    crate::libkeys::read(&mut font, true, &default_id);
    warnings.extend(crate::uvs::read(&mut font, &default_id));
    warnings.extend(crate::glyphkeys::read_warnings(&font));
    warnings.extend(crate::colorkeys::read(&mut font));
    warnings.extend(crate::ttkeys::read_warnings(&font));
    warnings.extend(crate::pskeys::read_warnings(&font));
    crate::gdef::strip_derived(&mut font, &default_id);
    let mut converted = intermediate.iter().any(|b| *b);
    if convert
        && let Some(r) = rules::read_rules(root)?
        && let Some((mut raised, mark)) = rules::raise(&font, &r)
    {
        Arc::make_mut(&mut raised.extra).push(Family::Designspace, "rules", mark);
        // The feature tag the rules' feature parameter puts in the lib.
        let tag = raised.info.params.get(rules::FEATURE_PARAM).and_then(Value::as_str).map(str::to_string);
        let lib = &raised.info.user_data;
        if let Some(tag) = tag
            && tag != "rvrn"
            && tag != "rclt"
            && lib.get(rules::FEATURE_TAG_KEY).and_then(Value::as_str) == Some(tag.as_str())
            && let Some(i) = lib.0.entries.iter().position(|(k, _)| k.as_str() == rules::FEATURE_TAG_KEY)
        {
            Arc::make_mut(&mut raised.info).user_data.0.remove_at(i);
        }
        font = raised;
        converted = true;
    }
    // Last, as the steps before take glyphs of the files for parts of other glyphs by what they hold.
    for (name, source) in read_from {
        if let Some(mut g) = font.glyphs.get_mut(&name) {
            g.extra.insert(Family::Designspace, ufo_kept::READ_FROM, Value::String(source.into()));
        }
    }
    font.check()?;
    Ok((font, converted, warnings))
}

/// Whether a designspace holds an alternate layer, as a glyph of its own that a rule substitutes
/// (one of a glyph that is not exported comes back as that glyph): an alternate layer with a bound,
/// of a master with a UFO of its own, in a font with axes.
pub(crate) fn alternate_comes_back(font: &Font, l: &glyphcraft_model::Layer) -> bool {
    !font.axes.is_empty()
        && !l.is_master_layer()
        && glyphcraft_model::alternates::has_range(l)
        && !l.info.name.as_deref().is_some_and(|n| n.contains(".background"))
        && font.masters.iter().any(|m| m.id == l.master && m.extra.get(Family::Designspace, "layer").is_none())
}

/// Whether a designspace holds an intermediate layer's coordinates, as a sparse source.
pub(crate) fn intermediate_comes_back(font: &Font, l: &glyphcraft_model::Layer) -> bool {
    sparse::comes_back(font, l)
}

/// The region an alternate layer with these rules covers in a designspace of `font`, axis by
/// axis, in design coordinates: an open end at the axis's end, `None` for an axis the rules do
/// not narrow. Rules that cover the same region read back as the same.
pub fn alternate_region(font: &Font, rules: &[glyphcraft_model::AxisRule]) -> Vec<Option<(f64, f64)>> {
    rules::region(font, rules)
}

/// The ids the alternate layers come back with: glyph, layer id, id read back.
pub(crate) fn alternate_ids(font: &Font) -> Vec<(String, String, String)> {
    rules::read_back_ids(font)
}

/// The names a designspace instance element states for an instance, derived where the model
/// leaves them to the reference's rules.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceNames {
    pub family: String,
    pub postscript: Option<String>,
    /// The instance UFO's file name.
    pub filename: String,
    /// `filename` is built from the family and instance names, the instance stating none.
    pub filename_from_names: bool,
    pub style_map_family: String,
    pub style_map_style: String,
}

/// The names of a static instance as a designspace states them.
pub fn instance_names(font: &Font, inst: &Instance) -> InstanceNames {
    let family = instances::family_of(inst, &font.family_name);
    let (style_map_family, style_map_style) = instances::stylemap(inst, &family);
    InstanceNames {
        postscript: instances::ps_name_of(inst),
        filename: instances::filename_of(inst, &family),
        filename_from_names: !instances::states_filename(inst),
        style_map_family,
        style_map_style,
        family,
    }
}

/// Whether reading a document whose default source is the master `id` names it in a
/// `Variable Font Origin` parameter: when glyphsLib would not find it by the masters' names, or
/// the variable font, which starts from the first master, would not take it.
fn names_origin(font: &Font, id: &str) -> bool {
    font.masters.len() > 1
        && (glyphcraft_model::axes::origin_without_parameter(font).is_some_and(|m| m.id != id) || font.masters.first().is_some_and(|m| m.id != id))
}

/// What saving `font` as a designspace and its UFOs leaves out of its font information, axes and
/// instances, one line each.
pub fn info_losses(font: &Font) -> Vec<String> {
    let font = &*font.as_file();
    info_losses_with(font, Some(ownkeys::carried(font, ufo::FilesFrom::Designspace)))
}

/// [`info_losses`], where `carried` says what our own lib keys bring back; `None`: only the lines the
/// glyphs or the kerning have a part in, as in [`ufo::font_losses`], but for [`ufo::own_files_replaced`].
pub(crate) fn info_losses_with(font: &Font, carried: Option<ownkeys::Carried>) -> Vec<String> {
    let mut out: Vec<String> = ufo::font_losses(font, ufo::FilesFrom::Designspace, carried);
    if carried.is_some() {
        out.extend(ufo::own_files_replaced(font));
    }
    let alternates = rules::alternate_losses(font);
    let pairs: usize = font.glyphs.iter().map(|g| glyphcraft_model::alternates::pairs(g).count()).sum();
    let lines = [
        (pairs, "alternate layers with every bound empty, which trade places with the master layer they stand for"),
        (
            alternates.ranges,
            "the rules of alternate layers that a later alternate layer of their glyph overlaps, which come back running on to the axis's end",
        ),
        (
            alternates.covered,
            "alternate layers that later alternate layers of their glyph cover entirely, for which the font's alternate and intermediate layers come back as glyphs and masters of their own",
        ),
        (alternates.order, "glyphs whose alternate layers come back after their other layers"),
        (alternates.not_exported, "the alternate layers of glyphs that are not exported, which come back as glyphs of their own"),
        (sparse::master_values(font), "intermediate layers' coordinates that take the master's value, which come back as the value"),
    ];
    for (n, what) in lines.into_iter().filter(|(n, _)| *n > 0) {
        out.push(format!("{what} ({n})"));
    }
    let Some(carried) = carried else { return out };
    let maps_back = mappings_come_back(font);
    let origin_back = font
        .info
        .params
        .get(ORIGIN)
        .and_then(Value::as_str)
        .is_some_and(|id| glyphcraft_model::axes::origin(font).is_some_and(|m| m.id == id) && names_origin(font, id));
    // The document holds these two; its UFOs do not repeat them.
    if font.info.params.get(AXIS_MAPPINGS).is_some() && !maps_back {
        out.push(format!("parameter `{AXIS_MAPPINGS}`"));
    }
    // Where the reader does not name the default source, our own key brings the parameter back.
    if font.info.params.get(ORIGIN).is_some() && !origin_back && !carried.info {
        out.push(format!("parameter `{ORIGIN}`"));
    }
    // The document states its default source, which the reader names where the masters do not give it.
    // The older parameter, which our own key holds, names it too.
    if font.info.params.get(ORIGIN).is_none()
        && !(carried.info && named_origin(font).is_some())
        && let Some(m) = default_source(font).filter(|m| names_origin(font, &m.id))
    {
        out.push(format!("the default master `{}` (comes back as `{ORIGIN}`)", font.master_label(m)));
    }
    let instances: &[Instance] = if carried.instances { &[] } else { font.instances.as_slice() };
    for i in instances {
        let fields = [("id", i.id.is_some()), ("type", i.kind.as_deref().is_some_and(|k| k != "variable")), ("visibility", !i.visible)];
        let set: Vec<&str> = fields.iter().filter(|(_, on)| *on).map(|(what, _)| *what).collect();
        if !set.is_empty() {
            out.push(format!("instance `{}`: {}", i.name, set.join(", ")));
        }
        for p in i.params.0.iter().filter(|p| p.disabled) {
            out.push(format!("instance `{}`: parameter `{}`, switched off", i.name, p.name));
        }
        // Parameters an attribute holds come back as what the reader makes of the attribute.
        for (param, back) in [("familyName", "the `familyNames` property"), ("postscriptFontName", "the property of that name")] {
            if i.params.get(param).is_some() && i.kind.as_deref() != Some("variable") {
                out.push(format!("instance `{}`: parameter `{param}`, as {back}", i.name));
            }
        }
        let other_languages = |p: &&glyphcraft_model::Property| match &p.value {
            glyphcraft_model::PropertyValue::Single(_) => false,
            glyphcraft_model::PropertyValue::Localized(v) => v.iter().any(|l| l.language != glyphcraft_model::DEFAULT_LANGUAGE),
        };
        for p in i.properties.0.iter().filter(other_languages) {
            out.push(format!("instance `{}`: property `{}` in languages other than the default", i.name, p.key));
        }
    }
    out
}

/// Whether the `Axis Mappings` parameter comes back from the designspace written for `font`: the
/// maps and ranges the writer gives the axes make the same parameter when read. The point it may
/// add for the default source lies on the map and loses nothing.
fn mappings_come_back(font: &Font) -> bool {
    let Some(model) = axes::model_mappings(font) else { return true };
    let written: Vec<(glyphcraft_model::Axis, Vec<(f64, f64)>)> = (0..font.axes.len())
        .filter_map(|i| {
            let a = font.axes.get(i)?;
            let (map, range) = axes::model_map_and_range(font, i);
            Some((glyphcraft_model::Axis { range: Some(range), ..a.clone() }, map))
        })
        .collect();
    let locations: Vec<Vec<f64>> = font.masters.iter().map(|m| (0..font.axes.len()).map(|i| m.location.design(&font.axes, i)).collect()).collect();
    let extents = axes::extents(locations.iter().map(Vec::as_slice), font.axes.len());
    let sources: Vec<axes::MapSource<'_>> =
        written.iter().zip(extents).map(|((axis, map), extent)| axes::MapSource { axis, map: map.clone(), extent }).collect();
    let Some(back) = axes::mappings_param(&sources) else { return false };
    let pairs = |v: &Value, tag: &str| -> Option<Vec<(f64, f64)>> {
        let mut f = Font::new("x");
        Arc::make_mut(&mut f.info).params.0.push(Param::new(AXIS_MAPPINGS, v.clone()));
        glyphcraft_model::axes::mapping_parameter(&f, tag)
    };
    let tags = |v: &Value| v.as_dict().map(|d| d.entries.iter().map(|(k, _)| k.as_str().to_string()).collect::<Vec<_>>()).unwrap_or_default();
    let (mut a, mut b) = (tags(model), tags(&back));
    // The reader lists every axis when one has a map. One the parameter leaves out has none, and neither does one that leads to itself.
    let has_no_map = |t: &str| !a.iter().any(|own| own == t) && pairs(&back, t).is_none_or(|map| map.iter().all(|(user, design)| user == design));
    b.retain(|t| !has_no_map(t));
    a.sort();
    b.sort();
    a == b && a.iter().all(|t| pairs(model, t) == pairs(&back, t))
}

/// The model's axes, from the `<axis>` elements.
fn model_axes(root: &Element) -> Result<Vec<glyphcraft_model::Axis>> {
    axis_elements(root).into_iter().map(axes::read_axis).collect()
}

fn axis_elements(root: &Element) -> Vec<&Element> {
    root.child("axes").map(|a| a.elements().filter(|e| e.name() == "axis").take(MAX_ITEMS).collect()).unwrap_or_default()
}

/// The `Axis Mappings` parameter the document's maps make, given the sources' design locations.
fn doc_mappings(root: &Element, model_axes: &[glyphcraft_model::Axis], sources: &[&[f64]]) -> Result<Option<Value>> {
    let extents = axes::extents(sources.iter().copied(), model_axes.len());
    let mut list = Vec::new();
    for ((el, axis), extent) in axis_elements(root).into_iter().zip(model_axes).zip(extents) {
        list.push(axes::MapSource { axis, map: axes::read_map(el)?, extent });
    }
    Ok(axes::mappings_param(&list))
}

/// The depth of the document's own `<dict>` inside `<lib>`.
const ROOT_LIB_LEVEL: usize = 2;

/// The font's user data: the document's `<lib>`, every key of it.
fn font_user_data(root: &Element) -> Result<UserData> {
    let dict = instances::lib_dict_at(root, &indent_unit(root), ROOT_LIB_LEVEL)?.unwrap_or_default();
    Ok(match Value::Dict(dict).without_spellings() {
        Value::Dict(d) => UserData(d),
        _ => UserData::default(),
    })
}

/// The font's user data that belongs in `<lib>`: all but the cross-axis mappings, which are the
/// axes' `<mappings>`.
fn lib_keys(font: &Font) -> Dict {
    let mut d = font.info.user_data.0.clone();
    if let Some(i) = d.entries.iter().position(|(k, _)| k.as_str() == CROSS_AXIS_MAPPINGS) {
        d.remove_at(i);
    }
    d
}

/// The font's user data as a new `<lib>` dictionary: sorted by key, as designspaceLib writes it.
fn root_lib_dict(font: &Font) -> Dict {
    match crate::libkeys::sorted_keys(Value::Dict(lib_keys(font)).without_spellings()) {
        Value::Dict(d) => d,
        _ => Dict::new(),
    }
}

/// Brings the document's `<lib>` to the font's user data: keys the model no longer has go,
/// changed values are replaced, new keys go in sorted place; an unchanged lib stays as written.
fn patch_root_lib(root: &mut Element, font: &Font, unit: &str) -> Result<()> {
    let kept = instances::lib_dict_at(root, unit, ROOT_LIB_LEVEL)?;
    let model = &lib_keys(font);
    let mut dict = kept.clone().unwrap_or_default();
    let gone: Vec<String> = dict.entries.iter().map(|(k, _)| k.as_str()).filter(|k| model.get(k).is_none()).map(str::to_string).collect();
    for k in gone {
        instances::set_entry(&mut dict, &k, None);
    }
    for (k, v) in &model.entries {
        if dict.get(k.as_str()) != Some(v) {
            instances::set_entry(&mut dict, k.as_str(), Some(crate::libkeys::sorted_keys(v.without_spellings())));
        }
    }
    if Some(&dict) == kept.as_ref() || kept.is_none() && dict.is_empty() {
        return Ok(());
    }
    let at = root.elements().position(|e| e.name() == "lib");
    match at {
        Some(i) if dict.is_empty() => remove_child(root, i),
        None => append_child(root, instances::lib_element(&dict), unit, 0),
        Some(_) => {
            let mut out = String::new();
            xmlplist::write_value(&mut out, &Value::Dict(dict), unit, ROOT_LIB_LEVEL);
            let new = xml::parse_element(&out).map_err(|e| UfoError::Syntax { file: DOC.into(), error: e })?;
            if let Some(lib) = root.elements_mut().find(|e| e.name() == "lib")
                && let Some(slot) = lib.children.iter_mut().find(|n| matches!(n, XNode::Element(e) if e.name() == "dict"))
            {
                *slot = XNode::Element(new);
            }
        }
    }
    Ok(())
}

fn opt_text(t: Option<&str>) -> Value {
    match t {
        Some(t) => Value::String(t.into()),
        // No file.
        None => Value::Bool(false),
    }
}

fn prefix_error(path: &str, e: UfoError) -> UfoError {
    match e {
        UfoError::Syntax { file, error } => UfoError::Syntax { file: format!("{path}/{file}"), error },
        UfoError::Bad { at, message } => UfoError::Bad { at: format!("{path}/{at}"), message },
        other => other,
    }
}

/// Adds another master's copy of a glyph to the merged glyph, keeping what differs per master.
fn merge_glyph(merged: &mut Glyph, g: Glyph) {
    let master_id = g.layers.iter().find(|l| l.id == l.master).map(|l| l.master.clone());
    let mut layers = g.layers;
    if let Some(m) = master_id
        && let Some(l) = layers.iter_mut().find(|l| l.id == m && l.master == m)
    {
        if g.unicodes != merged.unicodes {
            l.extra.push(Family::Ufo, "unicodes", code_points(&g.unicodes));
            l.extra.push(Family::Ufo, "unicodesRead", code_points(&merged.unicodes));
        }
        // The note and colour of this master's file, where they differ from the glyph's.
        if g.info.note != merged.info.note {
            l.extra.push(Family::Ufo, "note", Value::String(g.info.note.as_str().into()));
            l.extra.push(Family::Ufo, "noteRead", Value::String(merged.info.note.as_str().into()));
        }
        if g.info.color != merged.info.color {
            let text = merged.info.color.as_ref().and_then(crate::glif::mark_color_text).unwrap_or_default();
            l.extra.push(Family::Ufo, "markColorRead", Value::String(text.into()));
        }
        if g.file_name != merged.file_name && l.extra.get(Family::Ufo, "fileName").is_none() {
            let own = g.file_name.clone().or_else(|| crate::names::glyph_file_name(&g.name, &std::collections::HashSet::new()));
            if let Some(own) = own {
                l.extra.push(Family::Ufo, "fileName", Value::String(own.into()));
            }
        }
    }
    merged.layers.extend(layers);
}

fn static_elements(root: &Element) -> Vec<&Element> {
    root.child("instances").map(|i| i.elements().filter(|e| e.name() == "instance").collect()).unwrap_or_default()
}

fn variable_elements(root: &Element) -> Vec<&Element> {
    root.child("variable-fonts").map(|i| i.elements().filter(|e| e.name() == "variable-font").collect()).unwrap_or_default()
}

/// The instances, then the variable fonts as variable instances.
fn read_instances(root: &Element, ctx: &instances::Ctx<'_>) -> Result<Vec<Instance>> {
    let (statics, variables) = (static_elements(root), variable_elements(root));
    if statics.len() + variables.len() > MAX_ITEMS {
        return Err(bad(DOC, format!("more than {MAX_ITEMS} instances")));
    }
    let mut out = Vec::new();
    for el in statics {
        out.push(instances::read_static(el, ctx)?);
    }
    for el in variables {
        out.push(instances::read_variable(el, ctx)?);
    }
    Ok(out)
}

fn is_variable(i: &Instance) -> bool {
    i.kind.as_deref() == Some("variable")
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

/// designspaceLib's number format: an integer when whole, otherwise up to six decimals without
/// trailing zeros.
pub fn int_or_float(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        // In range, so the conversion is exact.
        #[allow(clippy::cast_possible_truncation)]
        let i = v as i64;
        i.to_string()
    } else {
        let s = format!("{v:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Writes a document as a designspace and its UFOs. Intermediate layers get sparse sources
/// ([`sparse`]); alternate layers become glyphs of their own with rules ([`rules`]). A master layer
/// with a range and its `[]` layer trade places first ([`glyphcraft_model::alternates`]).
pub fn write(font: &Font) -> Result<Written> {
    let font = &*font.as_file();
    let held = ufo::with_shared_backgrounds_held(font);
    let font = held.as_ref().unwrap_or(font);
    let turned = glyphcraft_model::alternates::with_pairs_turned(font);
    write_plain(&ownkeys::stow(turned.as_ref().unwrap_or(font), Doc::Designspace))
}

/// [`write`] without making GlyphCraft's own lib keys ([`crate::ownkeys`]): those of the user data
/// are written as they are.
pub(crate) fn write_plain(font: &Font) -> Result<Written> {
    if font.source.ufo_version == Some(2) && names_own_layers(font) {
        return Err(UfoError::Unsupported("a source that names a layer of its UFO in a UFO 2, which has the default layer alone".into()));
    }
    let rules::Lowered { font: mut lowered, rules, any, feature_tag, .. } = rules::lower(font)?;
    if any
        && let Some(tag) = feature_tag
        && lowered.info.user_data.get(rules::FEATURE_TAG_KEY).is_none()
    {
        Arc::make_mut(&mut lowered.to_mut().info).user_data.0.insert(rules::FEATURE_TAG_KEY, Value::String(tag.as_str().into()));
    }
    let placed = placed_layer_sources(&lowered)?;
    let font: &Font = placed.as_ref().unwrap_or(&lowered);
    let default = default_source(font).ok_or(glyphcraft_model::ModelError::NoMaster)?;
    // Each master's UFO, and which masters are layers of which UFO.
    let names = master_files(font);
    let held_in = holding_files(font, &names);
    let mut file_of: HashMap<&str, String> = font.masters.iter().map(|m| m.id.as_str()).zip(names.iter().cloned()).collect();
    let mut seen = HashSet::new();
    let filenames: Vec<String> = held_in.iter().filter(|f| seen.insert(f.as_str())).cloned().collect();
    let mut taken = filenames.clone();
    let mut ufos = BTreeMap::new();
    // The name of each layer in its UFO.
    let mut given: HashMap<*const glyphcraft_model::Layer, String> = HashMap::new();
    for f in &filenames {
        let on_file: Vec<&Master> = font.masters.iter().zip(&held_in).filter(|(_, held)| *held == f).map(|(m, _)| m).collect();
        let mut mains: Vec<&Master> = on_file.iter().filter(|m| ds_str(&m.extra, "layer").is_none()).copied().collect();
        if mains.len() > 1 {
            // The master the document says the UFO is of comes before a copy of it.
            let read = document_masters(font)?;
            mains.sort_by_key(|m| !read.contains(&m.id));
        }
        let Some(main) = mains.first().copied() else {
            return Err(UfoError::Unsupported(format!("`{f}` has only layer sources")));
        };
        let own_layer = OwnLayer::of(main);
        let in_model = |l: &str| own_layer.as_ref().map_or(l, |own| own.model_name(l)).to_string();
        let layer_masters: Vec<(&Master, String)> = on_file.iter().filter_map(|m| ds_str(&m.extra, "layer").map(|l| (*m, in_model(l)))).collect();
        for m in &mains {
            given.extend(ufo::layer_names(font, m, layer_masters.clone()));
        }
        let source_layers: Vec<String> = layer_masters.iter().map(|(_, name)| name.clone()).collect();
        let to = |master| Target {
            master,
            default,
            layer_masters: layer_masters.clone(),
            source_layers: source_layers.clone(),
            prefix: format!("{f}/"),
            designspace: true,
        };
        let target = to(main);
        let files = ufo::write_master(font, &target).map_err(|e| prefix_error(f, e))?;
        // Masters share a UFO while they agree on what is in it (a copied master does until one of
        // the two changes). One that differs gets a UFO of its own, with the shared one's other files,
        // and so does each that names a layer: two sources cannot name one layer of a UFO.
        for other in mains.iter().skip(1) {
            let names_layer = own_layer.is_some() || other.own_layer().is_some();
            let mut target = to(*other);
            if !names_layer && ufo::write_master(font, &target).map_err(|e| prefix_error(f, e))? == files {
                continue;
            }
            let own = ufo_file_name(font, other, &taken);
            target.layer_masters.clear();
            ufos.insert(own.clone(), ufo::write_master(font, &target).map_err(|e| prefix_error(&own, e))?);
            taken.push(own.clone());
            file_of.insert(&other.id, own);
        }
        ufos.insert(f.clone(), files);
    }
    let mut braces = sparse::braces(font, &given);
    for b in &mut braces {
        if let Some(own) = font.masters.iter().find(|m| m.id == b.master).and_then(OwnLayer::of) {
            b.layer = own.file_name(&b.layer);
        }
    }
    let layers = DocLayers { rules: &rules, braces: &braces };
    let document = match font.extra.get(Family::Designspace, "document").and_then(Value::as_str) {
        Some(kept) => patch_document(font, kept, &file_of, &layers)?,
        None => new_document(font, &file_of, &layers),
    };
    let file = |(m, held): (&Master, &String)| {
        let own = file_of.get(m.id.as_str()).filter(|_| ds_str(&m.extra, "layer").is_none());
        own.unwrap_or(held).clone()
    };
    let files = font.masters.iter().zip(&held_in).map(file).collect();
    Ok(Written { document, ufos, files })
}

/// The file name of the UFO [`write`] puts each master in, in the masters' order: of masters that share a UFO and
/// came to differ, all but one get a UFO of their own.
pub fn written_files(font: &Font) -> Result<Vec<String>> {
    let held_in = holding_files(font, &master_files(font));
    let shared = {
        let mut mains = HashSet::new();
        font.masters.iter().zip(&held_in).any(|(m, f)| ds_str(&m.extra, "layer").is_none() && !mains.insert(f))
    };
    if shared { Ok(write(font)?.files) } else { Ok(held_in) }
}

/// [`written_files`] without telling masters that share a UFO and came to differ apart.
pub fn held_files(font: &Font) -> Vec<String> {
    holding_files(font, &master_files(font))
}

/// Puts each master into the UFO `files` names, in the masters' order, with the other files of the UFO it was in
/// ([`Font::files`]).
pub fn give_ufos(font: &mut Font, files: &[String]) {
    let before = held_files(font);
    if !font.files.is_empty() && before != files {
        let old = std::mem::take(Arc::make_mut(&mut font.files));
        let mut moved = BTreeMap::new();
        for (path, bytes) in old.0 {
            let of = before.iter().find_map(|f| Some((f, path.strip_prefix(f.as_str())?.strip_prefix('/')?)));
            let Some((held, rest)) = of else {
                moved.insert(path, bytes);
                continue;
            };
            for (_, new) in before.iter().zip(files).filter(|(f, _)| *f == held) {
                moved.insert(format!("{new}/{rest}"), bytes.clone());
            }
        }
        font.files = Arc::new(FileStore(moved));
    }
    for (m, new) in Arc::make_mut(&mut font.masters).iter_mut().zip(files) {
        if ds_str(&m.extra, "filename") != Some(new.as_str()) {
            m.extra.insert(Family::Designspace, "filename", Value::String(new.as_str().into()));
        }
    }
}

/// `font` with a place of its own for each layer source that has none, `None` when all have one. No
/// source is written to the default layer of its UFO, nor to the layer of another source: the later one,
/// or the one the document does not have, gets a further layer (`bold #2`), and so does one whose layer has the name of
/// a background that a glyph of the source has beside it. A source of the document that
/// was read without glyphs, its layer being another's, stays as it is while it has none.
pub(crate) fn placed_layer_sources(font: &Font) -> Result<Option<Font>> {
    if font.masters.iter().all(|m| ds_str(&m.extra, "layer").is_none()) {
        return Ok(None);
    }
    let held_in: Vec<String> = holding_files(font, &master_files(font)).iter().map(|f| place_text(f)).collect();
    let read = document_masters(font)?;
    let mut sources: Vec<(usize, &Master, &String)> = font.masters.iter().zip(&held_in).enumerate().map(|(i, (m, f))| (i, m, f)).collect();
    // The master of each UFO, as the writer picks it.
    sources.sort_by_key(|(_, m, _)| !read.contains(&m.id));
    let mut mains: HashMap<&str, &Master> = HashMap::new();
    for (_, m, f) in sources.iter().filter(|(_, m, _)| ds_str(&m.extra, "layer").is_none()) {
        mains.entry(f.as_str()).or_insert(*m);
    }
    // The masters to change, with the layer each gets.
    let mut changes: Vec<(usize, String)> = Vec::new();
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    let mut given: HashSet<String> = HashSet::new();
    for (i, m, f) in &sources {
        let Some(layer) = ds_str(&m.extra, "layer") else { continue };
        let Some(main) = mains.get(f.as_str()).copied() else {
            return Err(bad(
                f,
                format!(
                    "the source `{}` is its layer `{layer}`, and no source has the rest of the UFO: undo the removal of the one that had it, or save in another format",
                    m.id
                ),
            ));
        };
        let own = OwnLayer::of(main);
        let is_default = own.as_ref().map_or_else(|| ufo::kept_default_layer(main) == layer, |own| own.layer == layer);
        // The master layer, or the layer of another source, whose background has the UFO layer.
        let beside = match layer.strip_suffix(ufo::BACKGROUND_SUFFIX) {
            Some(_) if own.is_some() => None,
            Some(_) if layer == ufo::BACKGROUND => Some(main),
            Some(of) => sources.iter().find(|(_, s, other)| other == f && ds_str(&s.extra, "layer") == Some(of)).map(|(_, s, _)| *s),
            None => None,
        };
        let is_background = beside.is_some_and(|s| {
            font.glyphs.iter().any(|g| g.layer(&m.id).is_some() && g.layer(&s.id).is_some_and(|l| s.id == main.id || l.info.background.is_some()))
        });
        let is_first = seen.insert((f.as_str(), layer));
        let as_read = || own.is_none() && read.contains(&m.id) && !font.glyphs.iter().any(|g| g.layer(&m.id).is_some());
        if is_first && !is_default && !is_background || as_read() {
            continue;
        }
        let in_file = |n: String| own.as_ref().map_or_else(|| n.clone(), |own| own.file_name(&n));
        let mut taken: HashSet<String> = own.iter().flat_map(OwnLayer::file_names).map(str::to_string).collect();
        let listed = main.extra.get(Family::Ufo, ufo::LAYERCONTENTS).map(ownlayer::pairs).unwrap_or_default();
        taken.extend(listed.into_iter().map(|(n, _)| in_file(n.to_string())));
        taken.extend(font.masters.iter().filter_map(|m| ds_str(&m.extra, "layer")).map(str::to_string));
        for g in font.glyphs.iter() {
            taken.extend(g.layers.iter().filter(|l| l.master == main.id).filter_map(|l| ufo::ufo_layer_name(font, l)).map(in_file));
        }
        let name = first_free(layer, |n| !taken.contains(n) && !given.contains(n));
        given.insert(name.clone());
        changes.push((*i, name));
    }
    if changes.is_empty() {
        return Ok(None);
    }
    let mut out = font.clone();
    let masters = Arc::make_mut(&mut out.masters);
    for (i, layer) in changes {
        if let Some(m) = masters.get_mut(i) {
            m.extra.insert(Family::Designspace, "layer", Value::String(layer.as_str().into()));
        }
    }
    Ok(Some(out))
}

/// Before the masters `gone` are removed from `font`: keeps for the sources that stay what only those
/// had of the files. What their UFOs said of the values the glyphs have stays known
/// ([`ufo_kept::keep_removed`]), and a UFO that further sources are layers of goes to the first of them.
pub fn release_masters(font: &mut Font, gone: &BTreeSet<String>) {
    ufo::release_values(font, gone);
    for at in 0..font.masters.len() {
        if font.masters.get(at).is_some_and(|m| gone.contains(&m.id) && ufo::read_from_ufo(m)) {
            hand_over_ufo(font, at, gone);
        }
    }
}

/// Gives the UFO of the master at `at`, which is removed with the others in `gone`, to the first source
/// left that is a layer of it, unless a source left has the UFO already. A UFO's data is not that of the
/// source that holds it: the new holder gets the kept files, the kerning, the layers that are no source's,
/// and the font information where it has none of its own. Its layer takes the place of the UFO's default
/// one in the model ([`OwnLayer`]). The removed source's own layer goes with it.
fn hand_over_ufo(font: &mut Font, at: usize, gone: &BTreeSet<String>) -> Option<()> {
    let holder = font.masters.get(at)?.clone();
    let file = ds_str(&holder.extra, "filename")?.to_string();
    let read = document_masters(font).unwrap_or_default();
    let on_file = |m: &Master| !gone.contains(&m.id) && ds_str(&m.extra, "filename").is_some_and(|f| same_place(f, &file));
    let mut left: Vec<(usize, Option<&str>, bool)> =
        font.masters.iter().enumerate().filter(|(_, m)| on_file(m)).map(|(i, m)| (i, ds_str(&m.extra, "layer"), !read.contains(&m.id))).collect();
    if left.iter().any(|(_, layer, _)| layer.is_none()) {
        return None;
    }
    left.sort_by_key(|(_, _, new)| *new);
    let (to, layer) = left.first().and_then(|(i, layer, _)| Some((*i, (*layer)?)))?;
    let mut others: Vec<&str> = left.iter().filter_map(|(_, l, _)| *l).filter(|l| *l != layer).collect();
    others.sort_unstable();
    others.dedup();
    let old = OwnLayer::of(&holder);
    let new = OwnLayer::for_layer(&holder, layer, &others)?;
    // From the model's names and directories with the old holder to those with the new one.
    let in_file = |name: &str| old.as_ref().map_or_else(|| name.to_string(), |own| own.file_name(name));
    let name = |n: &str| new.model_name(&in_file(n)).to_string();
    let dir = |d: &str| new.dir(old.as_ref().map_or(d, |own| own.dir(d))).to_string();
    let path = |p: &str| new.path(&old.as_ref().map_or_else(|| p.to_string(), |own| own.path(p)));
    let keyed = |v: &Value, key: &dyn Fn(&str) -> String| match v {
        Value::Dict(d) => Value::Dict(d.entries.iter().map(|(k, v)| (key(k.as_str()).as_str().into(), v.clone())).collect()),
        other => other.clone(),
    };
    let to_id = font.masters.get(to)?.id.clone();

    let mut kept: Vec<(String, Value)> = Vec::new();
    for e in holder.extra.of(Family::Ufo) {
        let value = match e.key.as_str() {
            ufo::LAYERCONTENTS => new.model_list(),
            "contents" | ufo::SKIPPED => keyed(&e.value, &dir),
            "layerinfo" => keyed(&e.value, &name),
            "plistStyles" => keyed(&e.value, &path),
            "missingLayers" => {
                let dirs = e.value.as_array().into_iter().flat_map(|a| &a.items).filter_map(Value::as_str);
                Value::Array(Array { items: dirs.map(|d| Value::String(dir(d).into())).collect(), ..Default::default() })
            }
            _ => e.value.clone(),
        };
        kept.push((e.key.as_str().to_string(), value));
    }
    // The layers' libs are in the user data by the layers' names, that of the holder's own layer too.
    let mut user_data: Vec<(String, Value)> = Vec::new();
    for (k, v) in &holder.user_data.0.entries {
        let key = match k.as_str().strip_prefix(crate::glyphkeys::LAYER_LIB) {
            Some(ufo::DEFAULT_LAYER) => continue,
            Some(n) if in_file(n) == new.layer => format!("{}{}", crate::glyphkeys::LAYER_LIB, ufo::DEFAULT_LAYER),
            Some(n) => format!("{}{}", crate::glyphkeys::LAYER_LIB, name(n)),
            None => k.as_str().to_string(),
        };
        user_data.push((key, v.clone()));
    }

    let prefix = format!("{file}/");
    if font.files.0.keys().any(|p| p.starts_with(&prefix)) {
        let files = std::mem::take(&mut Arc::make_mut(&mut font.files).0);
        let moved = files.into_iter().map(|(p, bytes)| match p.strip_prefix(&prefix) {
            Some(rest) => (format!("{prefix}{}", path(rest)), bytes),
            None => (p, bytes),
        });
        Arc::make_mut(&mut font.files).0 = moved.collect();
    }
    for i in 0..font.glyphs.len() {
        let has = |l: &glyphcraft_model::Layer| l.master == holder.id && !l.is_master_layer() || l.master == to_id && l.is_master_layer();
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(has)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let (unicodes, note, color) = (g.unicodes.clone(), g.info.note.clone(), g.info.color);
        let taken: HashSet<String> = g.layers.iter().map(|l| l.id.clone()).collect();
        for l in &mut g.layers {
            if l.master == to_id && l.is_master_layer() {
                keep_own_values(l, &unicodes, &note, color.as_ref());
            } else if l.master == holder.id && !l.is_master_layer() && l.info.attrs.axis_rules.is_empty() {
                // An alternate layer is the removed source's drawing, of a glyph of its own in the files.
                l.master.clone_from(&to_id);
                if let Some(was) = l.info.name.take() {
                    let now = name(&was);
                    // The id a layer without one in the files gets, which is not written.
                    let id = crate::glyphkeys::synthetic_id(&to_id, &now);
                    if l.id == crate::glyphkeys::synthetic_id(&holder.id, &was) && !taken.contains(&id) {
                        l.id = id;
                    }
                    l.info.name = Some(now);
                }
            }
        }
    }
    let kerning = Arc::make_mut(&mut font.kerning);
    for table in [&mut kerning.ltr, &mut kerning.rtl, &mut kerning.vertical] {
        if !table.0.iter().any(|k| k.master == to_id)
            && let Some(k) = table.0.iter_mut().find(|k| k.master == holder.id)
        {
            k.master.clone_from(&to_id);
        }
    }
    for c in &mut kerning.context {
        if !c.values.iter().any(|(m, _)| *m == to_id)
            && let Some((m, _)) = c.values.iter_mut().find(|(m, _)| *m == holder.id)
        {
            m.clone_from(&to_id);
        }
    }

    let m = Arc::make_mut(&mut font.masters).get_mut(to)?;
    m.extra.retain(|e| e.family != Family::Ufo);
    m.extra.remove(Family::Designspace, "layer");
    m.extra.insert(Family::Designspace, "filename", Value::String(file.as_str().into()));
    new.keep(m);
    for (key, value) in kept {
        m.extra.push(Family::Ufo, key, value);
    }
    for (key, value) in user_data {
        if m.user_data.get(&key).is_none() {
            m.user_data.0.insert(key, value);
        }
    }
    fn or<T: Default + PartialEq>(own: &mut T, theirs: T) {
        if *own == T::default() {
            *own = theirs;
        }
    }
    // A layer source without a style name has its layer's, which is none for a font.
    if m.name == ufo::DEFAULT_LAYER {
        m.name = holder.name;
    }
    or(&mut m.metric_values, holder.metric_values);
    or(&mut m.stem_values, holder.stem_values);
    or(&mut m.number_values, holder.number_values);
    or(&mut m.zones, holder.zones);
    or(&mut m.guides, holder.guides);
    or(&mut m.properties, holder.properties);
    or(&mut m.params, holder.params);
    Some(())
}

/// Notes on a layer that becomes a UFO's default one in the model which code points, note and colour of
/// the glyph it was read beside, where its file states others, as [`merge_glyph`] does.
fn keep_own_values(l: &mut glyphcraft_model::Layer, unicodes: &[u32], note: &str, color: Option<&glyphcraft_model::ColorLabel>) {
    let own = ufo::code_points_of(l.extra.get(Family::Ufo, "unicodes"));
    if !own.is_empty() && own != unicodes {
        l.extra.insert(Family::Ufo, "unicodesRead", code_points(unicodes));
    }
    if l.extra.get(Family::Ufo, "note").and_then(Value::as_str).is_some_and(|own| own != note) {
        l.extra.insert(Family::Ufo, "noteRead", Value::String(note.into()));
    }
    if ufo::glif_mark_color(l).is_some_and(|own| Some(&own) != color) {
        let text = color.and_then(crate::glif::mark_color_text).unwrap_or_default();
        l.extra.insert(Family::Ufo, "markColorRead", Value::String(text.into()));
    }
}

fn code_points(list: &[u32]) -> Value {
    let items = list.iter().map(|c| Value::Number(glyphcraft_plist::Number::int(i64::from(*c)))).collect();
    Value::Array(Array { items, ..Default::default() })
}

/// The ids of the masters the kept document has sources for.
fn document_masters(font: &Font) -> Result<HashSet<String>> {
    let Some(text) = ds_str(&font.extra, "document") else { return Ok(HashSet::new()) };
    let doc = xml::parse(text).map_err(|e| UfoError::Syntax { file: DOC.into(), error: e })?;
    Ok(source_ids(&source_elements(&doc.root)).into_iter().collect())
}

/// Whether a source of `font` names a layer other than the default one of a UFO that no source uses
/// without a layer, which a UFO 2 has no place for.
pub fn names_own_layers(font: &Font) -> bool {
    font.masters.iter().filter_map(OwnLayer::of).any(|own| own.trades())
}

/// The file name [`write`] gives each master's UFO: the one it was read with, else a new one no
/// other has.
pub fn master_files(font: &Font) -> Vec<String> {
    let mut taken: Vec<String> = font.masters.iter().filter_map(|m| ds_str(&m.extra, "filename")).map(str::to_string).collect();
    let mut out = Vec::with_capacity(font.masters.len());
    for m in font.masters.iter() {
        out.push(match ds_str(&m.extra, "filename") {
            Some(f) => f.to_string(),
            None => {
                let f = ufo_file_name(font, m, &taken);
                taken.push(f.clone());
                f
            }
        });
    }
    out
}

/// The file name in `mains`, those of the masters with a UFO of their own, of the UFO a layer
/// source means by `name`: the same spelling, else the first that is the same place.
fn main_file<'a>(name: &str, mains: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    mains.clone().find(|f| *f == name).or_else(|| mains.clone().find(|f| place(f).eq(place(name))))
}

/// The file name of the UFO each master is in: of `names` ([`master_files`]) its own, or for a
/// layer source that of the source whose UFO holds the layer, as that one spells it.
fn holding_files(font: &Font, names: &[String]) -> Vec<String> {
    let is_layer = |m: &Master| ds_str(&m.extra, "layer").is_some();
    let mains = font.masters.iter().zip(names).filter(|(m, _)| !is_layer(m)).map(|(_, name)| name.as_str());
    let held = |(m, name): (&Master, &String)| match is_layer(m).then(|| main_file(name, mains.clone())).flatten() {
        Some(main) => main.to_string(),
        None => name.clone(),
    };
    font.masters.iter().zip(names).map(held).collect()
}

/// The file name of the UFO master `m` of a designspace is in, the one [`Font::files`] keeps the
/// UFO's files under. A layer source may spell it in another way than the source it is a layer of
/// (`./A.ufo` for `A.ufo`): the name is that source's.
pub fn ufo_of<'a>(font: &'a Font, m: &'a Master) -> Option<&'a str> {
    let own = ds_str(&m.extra, "filename")?;
    if ds_str(&m.extra, "layer").is_none() {
        return Some(own);
    }
    let mains = font.masters.iter().filter(|m| ds_str(&m.extra, "layer").is_none()).filter_map(|m| ds_str(&m.extra, "filename"));
    Some(main_file(own, mains).unwrap_or(own))
}

/// Whether two UFO file names are one place, `./A.ufo` being `A.ufo`.
pub(crate) fn same_place(a: &str, b: &str) -> bool {
    place(a).eq(place(b))
}

/// Where [`Font::files`] keeps the files of the UFO [`write`] makes for master `master`, as a
/// prefix; the master keeps the UFO's file name, so that the writer finds the files. `None` when
/// there is no such master.
pub fn keep_ufo_name(font: &mut Font, master: &str) -> Option<String> {
    let at = font.masters.iter().position(|m| m.id == master)?;
    let name = holding_files(font, &master_files(font)).into_iter().nth(at)?;
    if font.masters.get(at).is_some_and(|m| ds_str(&m.extra, "filename").is_none()) {
        Arc::make_mut(&mut font.masters).get_mut(at)?.extra.insert(Family::Designspace, "filename", Value::String(name.as_str().into()));
    }
    Some(format!("{name}/"))
}

/// A file name for a master's UFO: `Family-Style.ufo` with only letters, digits, `-` and `_`,
/// made unique among `taken`, upper and lower case being the same to many file systems, and `./A.ufo`
/// the same as `A.ufo`.
pub fn ufo_file_name(font: &Font, m: &Master, taken: &[String]) -> String {
    let clean = |s: &str| s.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect::<String>();
    let family = if font.family_name.is_empty() { "Font".to_string() } else { clean(&font.family_name) };
    let style = if m.name.is_empty() { clean(&m.id) } else { clean(&m.name) };
    let base = format!("{family}-{style}");
    let mut name = format!("{base}.ufo");
    let mut n = 2;
    let taken: HashSet<String> = taken.iter().map(|t| place_text(t).to_lowercase()).collect();
    while taken.contains(&name.to_lowercase()) {
        name = format!("{base}-{n}.ufo");
        n += 1;
    }
    name
}

/// Longest part of a UFO's file name that a document's or a master's name makes, in bytes.
const MAX_NAME_PART: usize = 100;

/// The file name, without its extension, of a UFO for master `m` of the designspace called `document`:
/// `Document-Style` with only letters, digits, `-` and `_`.
pub fn ufo_stem(document: &str, m: &Master) -> String {
    let clean = |s: &str| {
        let mut out = String::new();
        for c in s.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_') {
            if out.len() + c.len_utf8() > MAX_NAME_PART {
                break;
            }
            out.push(c);
        }
        out
    };
    let parts = [clean(document), Some(clean(&m.name)).filter(|s| !s.is_empty()).unwrap_or_else(|| clean(&m.id))];
    let named: Vec<&str> = parts.iter().map(String::as_str).filter(|s| !s.is_empty()).collect();
    if named.is_empty() { "Font".to_string() } else { named.join("-") }
}

/// Moves the files `font` holds beside its UFOs ([`Font::files`]) from where a document of the
/// UFO format `from` keeps them to where the writer of `to` looks: a UFO's at the root, a
/// designspace's under its UFO's file name, which the master they came with then keeps. In a
/// designspace every other master gets the images its layers name in the UFO of its own. Returns
/// the files of UFOs the one written is not, which are taken out.
pub fn move_files(font: &mut Font, from: SourceFormat, to: SourceFormat) -> Vec<String> {
    let (from, to) = (from == SourceFormat::Designspace, to == SourceFormat::Designspace);
    if from == to || font.files.is_empty() {
        return Vec::new();
    }
    if to {
        // The name `write` gives the UFO.
        let Some(source) = font.masters.iter().find(|m| ufo::read_from_ufo(m)).or(font.masters.first()).map(|m| m.id.clone()) else {
            return Vec::new();
        };
        let at = font.masters.iter().position(|m| m.id == source);
        let Some(name) = at.and_then(|i| master_files(font).into_iter().nth(i)) else { return Vec::new() };
        if let Some(m) = Arc::make_mut(&mut font.masters).iter_mut().find(|m| m.id == source) {
            m.extra.insert(Family::Designspace, "filename", Value::String(name.as_str().into()));
        }
        let files = std::mem::take(Arc::make_mut(&mut font.files));
        let mut moved: BTreeMap<String, Arc<[u8]>> = files.0.iter().map(|(path, bytes)| (format!("{name}/{path}"), bytes.clone())).collect();
        let others: Vec<(String, String)> =
            font.masters.iter().map(|m| m.id.clone()).zip(master_files(font)).filter(|(id, own)| *id != source && *own != name).collect();
        for (id, own) in others {
            let named = |g: &Arc<Glyph>| -> Vec<String> {
                let layers = g.layers.iter().filter(|l| l.master == id);
                layers.flat_map(crate::images::images).filter_map(|i| i.path.as_ref()).map(|path| format!("images/{path}")).collect()
            };
            let mut any = false;
            for path in font.glyphs.as_arcs().iter().flat_map(named) {
                if let Some(bytes) = files.0.get(&path) {
                    moved.entry(format!("{own}/{path}")).or_insert_with(|| bytes.clone());
                    any = true;
                }
            }
            if any && let Some(m) = Arc::make_mut(&mut font.masters).iter_mut().find(|m| m.id == id) {
                m.extra.insert(Family::Designspace, "filename", Value::String(own.as_str().into()));
            }
        }
        font.files = Arc::new(FileStore(moved));
        return Vec::new();
    }
    // Several masters are not one UFO: `ufo::write` refuses them.
    let [master] = font.masters.as_slice() else { return Vec::new() };
    let prefix = ds_str(&master.extra, "filename").map(|f| format!("{f}/"));
    let files = std::mem::take(Arc::make_mut(&mut font.files));
    let mut kept = BTreeMap::new();
    let mut lost = Vec::new();
    for (path, bytes) in files.0 {
        match prefix.as_deref().and_then(|p| path.strip_prefix(p)) {
            Some(rel) => {
                kept.insert(rel.to_string(), bytes);
            }
            None => lost.push(path),
        }
    }
    font.files = Arc::new(FileStore(kept));
    lost
}

/// The design value a dimension element holds for an axis.
fn dimension_value(d: &Element, axis: Option<&AxisInfo>) -> Option<f64> {
    let x = d.attr("xvalue").and_then(|v| v.trim().parse::<f64>().ok());
    let u = d.attr("uservalue").and_then(|v| v.trim().parse::<f64>().ok());
    x.or_else(|| u.map(|u| axis.map_or(u, |a| a.to_design(u))))
}

/// Updates a location element under `parent` to `loc` where the model differs; `labels` are the
/// document's, which the parent may name instead.
/// Without axes nothing is written, and a kept element stays as read.
fn patch_location(
    parent: &mut Element,
    axes: &[AxisInfo],
    labels: &HashMap<String, Vec<f64>>,
    names: &[String],
    loc: &[f64],
    unit: &str,
    level: usize,
) {
    if names.is_empty() {
        return;
    }
    let current = read_location(parent, axes, labels).unwrap_or_default();
    if current.len() == loc.len() && current.iter().zip(loc).all(|(a, b)| a == b) {
        return;
    }
    parent.remove_attr("location");
    if parent.child("location").is_none() {
        append_child(parent, Element::new("location"), unit, level);
    }
    let Some(location) = parent.elements_mut().find(|e| e.name() == "location") else { return };
    for (i, (name, v)) in names.iter().zip(loc).enumerate() {
        let axis = axes.get(i);
        let existing = location.elements_mut().find(|d| d.name() == "dimension" && d.attr("name") == Some(name.as_str()));
        match existing {
            Some(d) => {
                if dimension_value(d, axis) != Some(*v) {
                    d.remove_attr("uservalue");
                    d.remove_attr("yvalue");
                    d.set_attr("xvalue", int_or_float(*v));
                }
            }
            None => {
                let d = Element::new("dimension").with_attr("name", name).with_attr("xvalue", int_or_float(*v));
                append_child(location, d, unit, level + 1);
            }
        }
    }
}

/// Appends `child` to `parent`, indented like a pretty printer would at `level` (the parent's).
fn append_child(parent: &mut Element, child: Element, unit: &str, level: usize) {
    let had_children = parent.elements().next().is_some();
    // Drop the whitespace before the end tag, add the child on its own line, put it back.
    if let Some(XNode::Text(t)) = parent.children.last()
        && t.is_whitespace()
    {
        parent.children.pop();
    }
    let _ = had_children;
    parent.children.push(XNode::Text(Text::new(format!("\n{}", unit.repeat(level + 1)))));
    let mut text = String::new();
    child.write_pretty(&mut text, unit, level + 1);
    let child = xml::parse_element(&text).unwrap_or(child);
    parent.children.push(XNode::Element(child));
    parent.children.push(XNode::Text(Text::new(format!("\n{}", unit.repeat(level)))));
}

/// Removes the `i`-th child element and the whitespace before it.
fn remove_child(parent: &mut Element, i: usize) {
    let mut seen = 0;
    let Some(pos) = parent.children.iter().position(|n| {
        let hit = matches!(n, XNode::Element(_)) && seen == i;
        if matches!(n, XNode::Element(_)) {
            seen += 1;
        }
        hit
    }) else {
        return;
    };
    parent.children.remove(pos);
    if pos > 0 && matches!(parent.children.get(pos - 1), Some(XNode::Text(t)) if t.is_whitespace()) {
        parent.children.remove(pos - 1);
    }
}

/// `document` with the axis `from` called `to` wherever a designspace names an axis: the axis
/// itself, the locations, the rules' conditions and the variable fonts' axis subsets. `None` when
/// nothing names it or the document does not parse.
pub fn rename_axis(document: &str, from: &str, to: &str) -> Option<String> {
    fn walk(el: &mut Element, from: &str, to: &str) -> bool {
        if el.name() == "lib" {
            return false;
        }
        let mut changed = matches!(el.name(), "axis" | "dimension" | "condition" | "axis-subset") && el.attr("name") == Some(from);
        if changed {
            el.set_attr("name", to);
        }
        for c in el.elements_mut() {
            changed |= walk(c, from, to);
        }
        changed
    }
    let mut doc = xml::parse(document).ok()?;
    walk(&mut doc.root, from, to).then(|| doc.write())
}

/// `document` without the axis `name`: the axis, its dimension in every location, its entry in the
/// axis subsets and its conditions in the rules. A condition set left without conditions goes too,
/// since an empty one holds everywhere. `None` when the document has no such axis or does not parse.
pub fn remove_axis(document: &str, name: &str) -> Option<String> {
    let mut doc = xml::parse(document).ok()?;
    let unit = indent_unit(&doc.root);
    let axes_el = doc.root.elements_mut().find(|e| e.name() == "axes")?;
    if !remove_named(axes_el, "axis", name) {
        return None;
    }
    let left: Vec<String> = axes_el.elements().filter(|e| e.name() == "axis").filter_map(|e| e.attr("name")).map(str::to_string).collect();
    drop_stale_dimensions(&mut doc.root, &left, &[], &unit);
    for rules in doc.root.elements_mut().filter(|e| e.name() == "rules") {
        for rule in rules.elements_mut().filter(|e| e.name() == "rule") {
            // Conditions can stand in the rule itself.
            remove_named(rule, "condition", name);
            let mut emptied = Vec::new();
            for (i, set) in rule.elements_mut().enumerate() {
                if set.name() == "conditionset" && remove_named(set, "condition", name) && !set.elements().any(|e| e.name() == "condition") {
                    emptied.push(i);
                }
            }
            for i in emptied.into_iter().rev() {
                remove_child(rule, i);
            }
        }
    }
    Some(doc.write())
}

/// `document` with every bound that the rules' conditions state for the axis `name` put through
/// `moved`; with `reverses`, for a move that turns the axis round, a minimum becomes the maximum and
/// the other way about. Text that is not a finite number stays as written. `None` when that changes
/// nothing or the document does not parse; the first error `moved` gives ends it.
pub fn move_rules<E>(
    document: &str,
    name: &str,
    reverses: bool,
    mut moved: impl FnMut(f64) -> std::result::Result<f64, E>,
) -> std::result::Result<Option<String>, E> {
    let Ok(mut doc) = xml::parse(document) else { return Ok(None) };
    let mut changed = false;
    for rules in doc.root.elements_mut().filter(|e| e.name() == "rules") {
        for rule in rules.elements_mut().filter(|e| e.name() == "rule") {
            // Conditions can stand in the rule itself.
            changed |= move_conditions(rule, name, reverses, &mut moved)?;
            for set in rule.elements_mut().filter(|e| e.name() == "conditionset") {
                changed |= move_conditions(set, name, reverses, &mut moved)?;
            }
        }
    }
    Ok(changed.then(|| doc.write()))
}

/// [`move_rules`] for the conditions directly in `parent`; whether one changed.
fn move_conditions<E>(
    parent: &mut Element,
    name: &str,
    reverses: bool,
    moved: &mut impl FnMut(f64) -> std::result::Result<f64, E>,
) -> std::result::Result<bool, E> {
    let mut changed = false;
    for c in parent.elements_mut().filter(|e| e.name() == "condition" && e.attr("name") == Some(name)) {
        let mut bound = |attr: &str| -> std::result::Result<Option<String>, E> {
            let Some(text) = c.attr(attr) else { return Ok(None) };
            let Some(value) = text.trim().parse::<f64>().ok().filter(|v| v.is_finite()) else { return Ok(Some(text.to_string())) };
            let new = moved(value)?;
            Ok(Some(if new == value { text.to_string() } else { int_or_float(new) }))
        };
        let (mut min, mut max) = (bound("minimum")?, bound("maximum")?);
        if reverses {
            std::mem::swap(&mut min, &mut max);
        }
        for (attr, value) in [("minimum", min), ("maximum", max)] {
            if c.attr(attr) == value.as_deref() {
                continue;
            }
            changed = true;
            match value {
                Some(v) => {
                    c.set_attr(attr, v);
                }
                None => {
                    c.remove_attr(attr);
                }
            }
        }
    }
    Ok(changed)
}

/// Removes the child elements `element` of `parent` whose `name` is `name`; whether there was one.
fn remove_named(parent: &mut Element, element: &str, name: &str) -> bool {
    let found: Vec<usize> =
        parent.elements().enumerate().filter(|(_, e)| e.name() == element && e.attr("name") == Some(name)).map(|(i, _)| i).collect();
    for i in found.iter().rev() {
        remove_child(parent, *i);
    }
    !found.is_empty()
}

fn indent_unit(root: &Element) -> String {
    for n in &root.children {
        if let XNode::Text(t) = n
            && let Some(line) = t.as_str().rsplit('\n').next()
            && t.as_str().contains('\n')
            // A longer one than any tool writes would multiply with the depth of the libs.
            && (1..=64).contains(&line.len())
        {
            return line.to_string();
        }
    }
    "  ".into()
}

/// Inserts `child` before the `at`-th child element of `parent` (appends it when there is no
/// such element), indented like a pretty printer would at `level` (the parent's).
fn insert_child(parent: &mut Element, at: usize, child: Element, unit: &str, level: usize) {
    let pos = parent.children.iter().enumerate().filter(|(_, n)| matches!(n, XNode::Element(_))).nth(at).map(|(i, _)| i);
    let Some(pos) = pos else { return append_child(parent, child, unit, level) };
    let mut text = String::new();
    child.write_pretty(&mut text, unit, level + 1);
    let child = xml::parse_element(&text).unwrap_or(child);
    parent.children.insert(pos, XNode::Text(Text::new(format!("\n{}", unit.repeat(level + 1)))));
    parent.children.insert(pos, XNode::Element(child));
}

/// Replaces the child elements called `name` with `new`: at the place of the first of them, else
/// after the last child element called one of `after`, else first.
fn replace_children(parent: &mut Element, name: &str, new: Vec<Element>, after: &[&str], unit: &str, level: usize) {
    let names: Vec<String> = parent.elements().map(|e| e.name().to_string()).collect();
    let first = names.iter().position(|n| n == name);
    for i in (0..names.len()).rev().filter(|i| names.get(*i).is_some_and(|n| n == name)) {
        remove_child(parent, i);
    }
    let at = first.unwrap_or_else(|| names.iter().rposition(|n| after.contains(&n.as_str())).map_or(0, |i| i + 1));
    for (k, c) in new.into_iter().enumerate() {
        insert_child(parent, at + k, c, unit, level);
    }
    // An element left without child elements closes itself, as designspaceLib writes it.
    if parent.elements().next().is_none() && !parent.has_text() {
        parent.children.clear();
        parent.set_self_closing(true);
    }
}

/// A source's `stylename` and `familyname` follow the master's and the font's names while they
/// agreed with the source's UFO when read. A name the model does not hold ([`stated_name`]) stays as it is.
fn patch_source_names(el: &mut Element, font: &Font, m: &Master) {
    let layer = ds_str(&m.extra, "layer").is_some();
    if let Some(s) = el.attr("stylename")
        && stated_name(s) != m.name
        && (layer || ufo::kept_info_str(m, "styleName").as_deref() == Some(s))
    {
        el.set_attr("stylename", &m.name);
    }
    if let Some(f) = el.attr("familyname")
        && stated_name(f) != font.family_name
        && !layer
        && ufo::kept_info_str(m, "familyName").as_deref() == Some(f)
    {
        el.set_attr("familyname", &font.family_name);
    }
}

fn patch_document(font: &Font, kept: &str, file_of: &HashMap<&str, String>, layers: &DocLayers<'_>) -> Result<String> {
    let mut doc = xml::parse(kept).map_err(|e| UfoError::Syntax { file: DOC.into(), error: e })?;
    let unit = indent_unit(&doc.root);
    let axes = read_axes(&doc.root)?;
    // A document without axes (format 3 allows it) keeps its locations as written while the
    // model has no axes either.
    let any_axes = !(axes.is_empty() && font.axes.is_empty());
    let names: Vec<String> = font.axes.iter().map(|a| a.name.clone()).collect();
    let pairing = pair_axes(&axes, &font.axes);
    // What the kept document says, read as the reader reads it.
    let kept_axes = model_axes(&doc.root)?;
    let labels = read_labels(&doc.root, &axes)?;
    let kept_locations: Vec<Vec<f64>> = source_elements(&doc.root).iter().map(|s| read_location(s, &axes, &labels)).collect::<Result<_>>()?;
    let refs: Vec<&[f64]> = kept_locations.iter().map(Vec::as_slice).collect();
    let maps_changed = doc_mappings(&doc.root, &kept_axes, &refs)?.as_ref() != axes::model_mappings(font);
    // Axes. What names a renamed one (locations, rules, subsets, mappings) follows first, so that
    // it is not taken for an axis that is gone.
    let renamed: HashMap<&str, &str> = pairing
        .iter()
        .zip(font.axes.iter())
        .filter_map(|(k, a)| Some((axes.get((*k)?)?.name.as_str(), a.name.as_str())))
        .filter(|(old, new)| old != new)
        .collect();
    if !renamed.is_empty() {
        rename_axes(&mut doc.root, &renamed);
    }
    patch_axes(&mut doc.root, font, &pairing, &kept_axes, maps_changed, &unit)?;
    let added: Vec<&str> = pairing.iter().zip(&names).filter(|(p, _)| p.is_none()).map(|(_, n)| n.as_str()).collect();
    let axes = read_axes(&doc.root)?;
    patch_rules(&mut doc.root, font, layers.rules, &unit)?;
    patch_sources(&mut doc.root, font, file_of, layers.braces, &axes, &names, &unit);
    // Instances and variable fonts.
    let labels = read_labels(&doc.root, &axes)?;
    let ctx = instances::Ctx { family: &font.family_name, axes: &axes, labels: &labels, unit: &unit };
    let statics: Vec<&Instance> = font.instances.iter().filter(|i| !is_variable(i)).collect();
    let variables: Vec<&Instance> = font.instances.iter().filter(|i| is_variable(i)).collect();
    let kept_statics: Vec<Instance> = static_elements(&doc.root).into_iter().map(|e| instances::read_static(e, &ctx)).collect::<Result<_>>()?;
    let kept_variables: Vec<Instance> = variable_elements(&doc.root).into_iter().map(|e| instances::read_variable(e, &ctx)).collect::<Result<_>>()?;
    if let Some(list) = doc.root.elements_mut().find(|e| e.name() == "instances") {
        let pairing = pair_instances(&kept_statics, &statics);
        let mut els: Vec<&mut Element> = list.elements_mut().filter(|e| e.name() == "instance").collect();
        for (model, k) in statics.iter().zip(&pairing) {
            if let Some(k) = *k
                && let (Some(el), Some(kept)) = (els.get_mut(k), kept_statics.get(k))
                && kept != *model
            {
                instances::patch_static(el, kept, model, font, &names, &ctx)?;
            }
        }
        arrange(list, "instance", &pairing, &unit, 1, |i| Some(instances::static_element(font, statics.get(i)?, &names, &axes)));
    } else if !statics.is_empty() {
        let mut list = Element::new("instances");
        for inst in &statics {
            list.children.push(XNode::Element(instances::static_element(font, inst, &names, &axes)));
        }
        append_child(&mut doc.root, list, &unit, 0);
    }
    if let Some(list) = doc.root.elements_mut().find(|e| e.name() == "variable-fonts") {
        let pairing = pair_instances(&kept_variables, &variables);
        let mut els: Vec<&mut Element> = list.elements_mut().filter(|e| e.name() == "variable-font").collect();
        for (model, k) in variables.iter().zip(&pairing) {
            if let Some(k) = *k
                && let (Some(el), Some(kept)) = (els.get_mut(k), kept_variables.get(k))
                && kept != *model
            {
                instances::patch_variable(el, kept, model, font, &unit)?;
            }
        }
        arrange(list, "variable-font", &pairing, &unit, 1, |i| Some(instances::variable_element(font, variables.get(i)?, &names, &axes)));
    } else if !variables.is_empty() {
        let mut list = Element::new("variable-fonts");
        for inst in &variables {
            list.children.push(XNode::Element(instances::variable_element(font, inst, &names, &axes)));
        }
        let at = doc.root.elements().position(|e| e.name() == "instances").unwrap_or(usize::MAX);
        insert_child(&mut doc.root, at, list, &unit, 0);
    }
    if any_axes {
        drop_stale_dimensions(&mut doc.root, &names, &added, &unit);
    }
    patch_location_labels(&mut doc.root, font, &axes, &labels, &unit)?;
    patch_cross_mappings(&mut doc.root, font, &unit)?;
    patch_root_lib(&mut doc.root, font, &unit)?;
    Ok(doc.write())
}

/// Gives the elements that name an axis its new name.
fn rename_axes(el: &mut Element, renamed: &HashMap<&str, &str>) {
    if matches!(el.name(), "dimension" | "condition" | "axis-subset")
        && let Some(new) = el.attr("name").and_then(|n| renamed.get(n))
    {
        el.set_attr("name", *new);
    }
    for c in el.elements_mut() {
        rename_axes(c, renamed);
    }
}

/// For each model axis, the kept axis it continues: by name, then by tag, then (when as many are
/// left on both sides, a rename) in order. `None`: a new axis. Kept axes no model axis continues
/// are gone.
fn pair_axes(kept: &[AxisInfo], model: &[glyphcraft_model::Axis]) -> Vec<Option<usize>> {
    let mut pairing: Vec<Option<usize>> = vec![None; model.len()];
    let mut taken = vec![false; kept.len()];
    for by in [|k: &AxisInfo, m: &glyphcraft_model::Axis| k.name == m.name, |k: &AxisInfo, m: &glyphcraft_model::Axis| k.tag == m.tag] {
        for (slot, m) in pairing.iter_mut().zip(model).filter(|(s, _)| s.is_none()) {
            if let Some(k) = kept.iter().enumerate().position(|(i, k)| !taken.get(i).copied().unwrap_or(true) && by(k, m)) {
                *slot = Some(k);
                if let Some(t) = taken.get_mut(k) {
                    *t = true;
                }
            }
        }
    }
    let free_kept: Vec<usize> = (0..kept.len()).filter(|i| !taken.get(*i).copied().unwrap_or(true)).collect();
    let free_model: Vec<usize> = (0..model.len()).filter(|i| pairing.get(*i).is_some_and(Option::is_none)).collect();
    if free_kept.len() == free_model.len() {
        for (m, k) in free_model.into_iter().zip(free_kept) {
            if let Some(slot) = pairing.get_mut(m) {
                *slot = Some(k);
            }
        }
    }
    pairing
}

/// For each of the model's instances, the kept one it continues: an equal one, then one of its name
/// and place, then of its name. The rest go in order (renamed ones), unless the model has fewer:
/// then only by place, as the others may be the ones taken out.
fn pair_instances(kept: &[Instance], model: &[&Instance]) -> Vec<Option<usize>> {
    let mut pairing: Vec<Option<usize>> = vec![None; model.len()];
    let mut free: Vec<usize> = (0..kept.len()).collect();
    let mut pair = |same: &dyn Fn(&Instance, &Instance) -> bool| {
        for (slot, m) in pairing.iter_mut().zip(model).filter(|(s, _)| s.is_none()) {
            if let Some(at) = free.iter().position(|k| kept.get(*k).is_some_and(|k| same(k, m))) {
                *slot = Some(free.remove(at));
            }
        }
    };
    pair(&|k, m| k == m);
    pair(&|k, m| k.name == m.name && k.location == m.location);
    pair(&|k, m| k.name == m.name);
    if model.len() < kept.len() {
        pair(&|k, m| k.location == m.location);
    } else {
        pair(&|_, _| true);
    }
    pairing
}

/// Brings the child elements of `list` called `name` to the model's, whose `pairing` says which
/// kept one each continues: the others go, the kept ones take the model's order, and `new` makes
/// the ones that are none, each put after the one before it.
fn arrange(list: &mut Element, name: &str, pairing: &[Option<usize>], unit: &str, level: usize, new: impl Fn(usize) -> Option<Element>) {
    fn positions(list: &Element, name: &str) -> Vec<usize> {
        list.elements().enumerate().filter(|(_, e)| e.name() == name).map(|(i, _)| i).collect()
    }
    let continued: HashSet<usize> = pairing.iter().flatten().copied().collect();
    for (_, at) in positions(list, name).into_iter().enumerate().filter(|(k, _)| !continued.contains(k)).rev() {
        remove_child(list, at);
    }
    // A reordered set is taken out and put back.
    let order: Vec<usize> = pairing.iter().flatten().copied().collect();
    let mut survivors: Vec<usize> = order.clone();
    survivors.sort_unstable();
    if order != survivors {
        let moved: Vec<Element> = list.elements().filter(|e| e.name() == name).cloned().collect();
        for at in positions(list, name).into_iter().rev() {
            remove_child(list, at);
        }
        for (n, k) in order.iter().enumerate() {
            if let Some(el) = survivors.binary_search(k).ok().and_then(|p| moved.get(p)) {
                insert_child(list, n, el.clone(), unit, level);
            }
        }
    }
    for (i, _) in pairing.iter().enumerate().filter(|(_, k)| k.is_none()) {
        let Some(el) = new(i) else { continue };
        let positions = positions(list, name);
        let at = match i.checked_sub(1) {
            None => positions.first().copied().unwrap_or(0),
            Some(prev) => positions.get(prev).map_or(usize::MAX, |p| p + 1),
        };
        insert_child(list, at, el, unit, level);
    }
}

/// Brings the `<axes>` element to the font's axes: kept axes patched, vanished ones removed, new
/// ones added at their place. The element goes when no axis is left, and comes when there was
/// none.
fn patch_axes(
    root: &mut Element,
    font: &Font,
    pairing: &[Option<usize>],
    kept_axes: &[glyphcraft_model::Axis],
    maps_changed: bool,
    unit: &str,
) -> Result<()> {
    if font.axes.is_empty() {
        let at = root.elements().position(|e| e.name() == "axes");
        if let Some(i) = at {
            remove_child(root, i);
        }
        return Ok(());
    }
    if root.child("axes").is_none() {
        let mut axes_el = Element::new("axes");
        for i in 0..font.axes.len() {
            axes_el.children.push(XNode::Element(axes::axis_element(font, i)));
        }
        insert_child(root, 0, axes_el, unit, 0);
        return Ok(());
    }
    let Some(axes_el) = root.elements_mut().find(|e| e.name() == "axes") else { return Ok(()) };
    {
        let mut els: Vec<&mut Element> = axes_el.elements_mut().filter(|e| e.name() == "axis").collect();
        for (i, (axis, kept)) in font.axes.iter().zip(pairing).enumerate() {
            let Some(k) = *kept else { continue };
            let (Some(el), Some(was)) = (els.get_mut(k), kept_axes.get(k)) else { continue };
            patch_axis(el, font, i, axis, was, maps_changed, unit)?;
        }
    }
    arrange(axes_el, "axis", pairing, unit, 1, |i| Some(axes::axis_element(font, i)));
    Ok(())
}

fn patch_axis(
    el: &mut Element,
    font: &Font,
    i: usize,
    axis: &glyphcraft_model::Axis,
    was: &glyphcraft_model::Axis,
    maps_changed: bool,
    unit: &str,
) -> Result<()> {
    el.set_attr("name", &axis.name);
    el.set_attr("tag", &axis.tag);
    let hidden = el.attr("hidden").is_some_and(|h| h == "1" || h == "true");
    if hidden != axis.hidden {
        if axis.hidden {
            el.set_attr("hidden", "1");
        } else {
            el.remove_attr("hidden");
        }
    }
    let range = glyphcraft_model::axes::range(font, i);
    let range_changed = was.range != axis.range.map(|_| range) || was.values != axis.values;
    if range_changed {
        axes::set_range(el, axis, range);
    }
    if was.label_names != axis.label_names {
        replace_children(el, "labelname", axes::label_name_elements(axis), &[], unit, 2);
    }
    if (&was.labels, was.ordering) != (&axis.labels, axis.ordering) {
        replace_children(el, "labels", axes::labels_element(axis).into_iter().collect(), &["labelname", "map"], unit, 2);
    }
    if maps_changed || range_changed {
        let kept = axes::read_map(el)?;
        let map = if maps_changed {
            glyphcraft_model::axes::mapping_parameter(font, &axis.tag).filter(|m| m.iter().any(|(u, d)| u != d)).unwrap_or_default()
        } else {
            kept.clone()
        };
        let desired = match number(el, "default")? {
            Some(default) => axes::with_default_point(font, i, map, default),
            None => map,
        };
        if kept != desired {
            replace_children(el, "map", axes::map_elements(&desired), &["labelname"], unit, 2);
        }
    }
    Ok(())
}

/// Removes what names an axis the font no longer has: `<dimension>` elements of locations (a
/// location left empty goes when no axis is), and the `<axis-subset>` of a variable font. A new
/// axis joins the subsets that list every axis.
fn drop_stale_dimensions(root: &mut Element, names: &[String], added: &[&str], unit: &str) {
    fn walk(el: &mut Element, names: &[String], added: &[&str], unit: &str) {
        if el.name() == "location" {
            let stale: Vec<usize> = el
                .elements()
                .enumerate()
                .filter(|(_, d)| d.name() == "dimension" && !d.attr("name").is_some_and(|n| names.iter().any(|x| x == n)))
                .map(|(i, _)| i)
                .collect();
            for i in stale.into_iter().rev() {
                remove_child(el, i);
            }
        }
        if el.name() == "axis-subsets" {
            let stale: Vec<usize> = el
                .elements()
                .enumerate()
                .filter(|(_, d)| d.name() == "axis-subset" && !d.attr("name").is_some_and(|n| names.iter().any(|x| x == n)))
                .map(|(i, _)| i)
                .collect();
            for i in stale.into_iter().rev() {
                remove_child(el, i);
            }
            for n in added {
                append_child(el, Element::new("axis-subset").with_attr("name", *n), unit, 3);
            }
        }
        for c in el.elements_mut() {
            walk(c, names, added, unit);
        }
    }
    walk(root, names, added, unit);
    if names.is_empty() {
        // fontTools refuses a location without axes.
        fn empty_locations(el: &mut Element) {
            let gone: Vec<usize> =
                el.elements().enumerate().filter(|(_, c)| c.name() == "location" && c.elements().next().is_none()).map(|(i, _)| i).collect();
            for i in gone.into_iter().rev() {
                remove_child(el, i);
            }
            for c in el.elements_mut() {
                empty_locations(c);
            }
        }
        empty_locations(root);
    }
}

/// Brings the axes' `<mappings>` to the font's cross-axis mappings. An unchanged value leaves the
/// kept element as written; a new one raises the document's format to 5.1.
fn patch_cross_mappings(root: &mut Element, font: &Font, unit: &str) -> Result<()> {
    let want = font.info.user_data.get(CROSS_AXIS_MAPPINGS);
    let kept = axes::read_cross_mappings(root, &font.axes)?;
    if kept.as_ref() == want {
        return Ok(());
    }
    let new = want.and_then(|v| axes::cross_mappings_element(font, v));
    let Some(axes_el) = root.elements_mut().find(|e| e.name() == "axes") else { return Ok(()) };
    let old: Vec<usize> = axes_el.elements().enumerate().filter(|(_, e)| e.name() == "mappings").map(|(i, _)| i).collect();
    // The font's value is one list: it takes the place of the first group, and the others go.
    for at in old.iter().skip(1).rev() {
        remove_child(axes_el, *at);
    }
    match (old.first().copied(), new) {
        (Some(i), None) => remove_child(axes_el, i),
        (Some(_), Some(el)) => {
            if let Some(slot) = axes_el.children.iter_mut().find(|n| matches!(n, XNode::Element(e) if e.name() == "mappings")) {
                *slot = XNode::Element(el);
            }
        }
        (None, Some(el)) => append_child(axes_el, el, unit, 1),
        (None, None) => {}
    }
    if want.is_some() && root.attr("format").is_some_and(|f| f.trim() == "5.0" || f.trim().starts_with('4')) {
        root.set_attr("format", "5.1");
    }
    Ok(())
}

/// What a kept `<source>` stands for in the model.
#[derive(Clone, PartialEq)]
enum Kept {
    /// The master of this id.
    Master(String),
    /// The sparse source of intermediate layers of a master: the master's id, the layer.
    Brace(String, String),
    /// Nothing any more.
    Gone,
}

/// Brings the sources to the model: master sources by master id, sparse sources of intermediate
/// layers by master and layer (a kept `layer` source that is no master); new ones after their
/// master's.
fn patch_sources(
    root: &mut Element,
    font: &Font,
    file_of: &HashMap<&str, String>,
    braces: &[sparse::Brace],
    axes: &[AxisInfo],
    names: &[String],
    unit: &str,
) {
    let elements = source_elements(root);
    let ids = source_ids(&elements);
    let is_master = |id: &str| font.masters.iter().any(|m| m.id == id);
    let names_own_layer = |id: &str| font.masters.iter().any(|m| m.id == id && m.own_layer().is_some());
    let mut matched: Vec<bool> = vec![false; braces.len()];
    let mut kinds: Vec<Kept> = Vec::new();
    for (el, id) in elements.iter().zip(&ids) {
        let kind = if is_master(id) {
            Kept::Master(id.clone())
        } else if let Some(layer) = el.attr("layer") {
            // The master whose UFO holds the layer: the first source of the file without one, or the one
            // whose layer has the default layer's place.
            let name = el.attr("filename").unwrap_or("");
            let main = |same: fn(&str, &str) -> bool| {
                let found = |(e, i): &(&&Element, &String)| {
                    (e.attr("layer").is_none() || names_own_layer(i.as_str()))
                        && e.attr("filename").is_some_and(|f| same(f, name))
                        && is_master(i.as_str())
                };
                elements.iter().zip(&ids).find(found)
            };
            match main(|a, b| a == b).or_else(|| main(same_place)) {
                Some((_, m)) => {
                    match braces.iter().enumerate().position(|(k, b)| !matched.get(k).copied().unwrap_or(true) && b.master == *m && b.layer == layer)
                    {
                        Some(k) => {
                            if let Some(slot) = matched.get_mut(k) {
                                *slot = true;
                            }
                            Kept::Brace(m.clone(), layer.to_string())
                        }
                        None => Kept::Gone,
                    }
                }
                None => Kept::Gone,
            }
        } else {
            Kept::Gone
        };
        kinds.push(kind);
    }
    let Some(sources) = root.elements_mut().find(|e| e.name() == "sources") else {
        if !font.masters.is_empty() {
            let mut sources = Element::new("sources");
            for m in font.masters.iter() {
                sources.children.push(XNode::Element(source_element(font, m, file_of, names)));
                for b in braces.iter().filter(|b| b.master == m.id) {
                    sources.children.push(XNode::Element(sparse::element(b, file_of.get(m.id.as_str()).map_or("", String::as_str), names)));
                }
            }
            append_child(root, sources, unit, 0);
        }
        return;
    };
    for i in (0..kinds.len()).rev() {
        if kinds.get(i) == Some(&Kept::Gone) {
            remove_child(sources, i);
            kinds.remove(i);
        }
    }
    let no_labels = HashMap::new();
    for (el, kind) in sources.elements_mut().filter(|e| e.name() == "source").zip(&kinds) {
        let (Kept::Master(id) | Kept::Brace(id, _)) = kind else { continue };
        if let Some(f) = file_of.get(id.as_str()) {
            // A sparse source keeps its own spelling of its master's UFO.
            let spelled = matches!(kind, Kept::Brace(..)) && el.attr("filename").is_some_and(|own| same_place(own, f));
            if !spelled {
                el.set_attr("filename", f);
            }
        }
        match kind {
            Kept::Master(id) => {
                if let Some(m) = font.masters.iter().find(|m| &m.id == id) {
                    patch_location(el, axes, &no_labels, names, &m.location.in_order(&font.axes), unit, 2);
                    patch_source_names(el, font, m);
                    match source_layer(m) {
                        Some(l) if el.attr("layer") != Some(l) => el.set_attr("layer", l),
                        None if el.attr("layer").is_some() => {
                            el.remove_attr("layer");
                        }
                        _ => {}
                    }
                }
            }
            Kept::Brace(m, layer) => {
                if let Some(b) = braces.iter().find(|b| &b.master == m && &b.layer == layer) {
                    patch_location(el, axes, &no_labels, names, &b.location, unit, 2);
                }
            }
            Kept::Gone => {}
        }
    }
    // New sparse sources of kept masters, after the master's last source.
    for (b, _) in braces.iter().zip(&matched).filter(|(_, m)| !**m) {
        let Some(last) = kinds.iter().rposition(|k| matches!(k, Kept::Master(id) | Kept::Brace(id, _) if *id == b.master)) else { continue };
        let filename = file_of.get(b.master.as_str()).map_or("", String::as_str);
        insert_child(sources, last + 1, sparse::element(b, filename, names), unit, 1);
        kinds.insert(last + 1, Kept::Brace(b.master.clone(), b.layer.clone()));
    }
    // New masters, each with its sparse sources.
    for m in font.masters.iter().filter(|m| !ids.contains(&m.id)) {
        append_child(sources, source_element(font, m, file_of, names), unit, 1);
        kinds.push(Kept::Master(m.id.clone()));
        for b in braces.iter().filter(|b| b.master == m.id) {
            append_child(sources, sparse::element(b, file_of.get(m.id.as_str()).map_or("", String::as_str), names), unit, 1);
            kinds.push(Kept::Brace(b.master.clone(), b.layer.clone()));
        }
    }
    // The masters' order is the sources'. Where the document has another, each source goes to its
    // master's place, sparse ones after their master's.
    let place: HashMap<&str, usize> = font.masters.iter().enumerate().map(|(i, m)| (m.id.as_str(), i)).collect();
    let main = |k: &Kept| match k {
        Kept::Master(id) => place.get(id.as_str()).copied(),
        _ => None,
    };
    if !kinds.iter().filter_map(main).is_sorted() {
        let key = |k: &Kept| match k {
            Kept::Master(id) => (place.get(id.as_str()).copied(), false),
            Kept::Brace(id, _) => (place.get(id.as_str()).copied(), true),
            Kept::Gone => (None, true),
        };
        let mut order: Vec<usize> = (0..kinds.len()).collect();
        order.sort_by_key(|i| kinds.get(*i).map(key));
        let pairing: Vec<Option<usize>> = order.into_iter().map(Some).collect();
        arrange(sources, "source", &pairing, unit, 1, |_| None);
    }
}

/// Brings `<rules>` to the model. The rules the reader took as the font's alternate layers
/// ([`RaisedRules`]) are replaced by those the layers make, each in the place of one of them and
/// the rest after the last. Without such a rule, or when one would stand after another kept rule
/// that decides a glyph of it ([`rules::out_of_order`]), the layers' rules all go before the first
/// other kept rule: every export applies the alternate layers first. The other kept rules stay as
/// written, as an unchanged element does.
fn patch_rules(root: &mut Element, font: &Font, model: &rules::Rules, unit: &str) -> Result<()> {
    let kept = rules::read_rules(root)?;
    let raised = RaisedRules::of(&font.extra);
    // Whether each kept rule is one of the layers'.
    let replaced: Vec<bool> =
        root.child("rules").into_iter().flat_map(|el| el.elements().filter(|e| e.name() == "rule")).map(|e| raised.holds(e)).collect();
    let others = replaced.contains(&false);
    // Where the model's rules go: into the places of replaced ones, and the rest before the kept
    // rule at `after`.
    let count = replaced.iter().filter(|r| **r).count();
    let mut new = model.rules.iter();
    let mut placed: Vec<Option<&rules::Rule>> = replaced.iter().map(|r| if *r { new.next() } else { None }).collect();
    let mut rest: Vec<&rules::Rule> = new.collect();
    let mut after = replaced.iter().rposition(|r| *r).map_or(0, |i| i.saturating_add(1));
    // The rules in that order, each with whether it is one of the layers'.
    let arranged = |k: &rules::Rules, placed: &[Option<&rules::Rule>], rest: &[&rules::Rule], after: usize| -> (Vec<rules::Rule>, Vec<bool>) {
        let mut all: Vec<(rules::Rule, bool)> = Vec::new();
        for (i, rule) in k.rules.iter().enumerate() {
            if i == after {
                all.extend(rest.iter().map(|r| ((*r).clone(), true)));
            }
            match replaced.get(i) {
                Some(true) => all.extend(placed.get(i).copied().flatten().map(|r| (r.clone(), true))),
                _ => all.push((rule.clone(), false)),
            }
        }
        if after >= k.rules.len() {
            all.extend(rest.iter().map(|r| ((*r).clone(), true)));
        }
        all.into_iter().unzip()
    };
    let want: Option<rules::Rules> = match &kept {
        Some(k) if others => {
            let (mut all, ours) = arranged(k, &placed, &rest, after);
            if count == 0 || !rules::out_of_order(&all, &ours).is_empty() {
                placed.fill(None);
                rest = model.rules.iter().collect();
                after = replaced.iter().position(|r| !*r).unwrap_or(0);
                all = arranged(k, &placed, &rest, after).0;
            }
            Some(rules::Rules { rules: all, last: k.last || model.last && !model.rules.is_empty() })
        }
        _ => (!model.rules.is_empty()).then(|| model.clone()),
    };
    if want == kept {
        return Ok(());
    }
    // Kept rules stay as elements; only the layers' ones change.
    if others
        && let Some(w) = &want
        && let Some(el) = root.elements_mut().find(|e| e.name() == "rules")
    {
        if w.last {
            el.set_attr("processing", "last");
        }
        // Where each kept rule is among the element's children.
        let spots: Vec<usize> = el.elements().enumerate().filter(|(_, e)| e.name() == "rule").map(|(i, _)| i).collect();
        // From the last, so that the places before stay where they are.
        if after >= spots.len() {
            for r in &rest {
                append_child(el, rules::rule_element(r), unit, 1);
            }
        }
        for (i, spot) in spots.iter().enumerate().rev() {
            if replaced.get(i) == Some(&true) {
                remove_child(el, *spot);
                if let Some(r) = placed.get(i).copied().flatten() {
                    insert_child(el, *spot, rules::rule_element(r), unit, 1);
                }
            }
            if i == after {
                for (n, r) in rest.iter().enumerate() {
                    insert_child(el, spot.saturating_add(n), rules::rule_element(r), unit, 1);
                }
            }
        }
        return Ok(());
    }
    let at = root.elements().position(|e| e.name() == "rules");
    if let Some(i) = at {
        remove_child(root, i);
    }
    if let Some(w) = want {
        let place = at.or_else(|| root.elements().position(|e| e.name() == "sources")).unwrap_or(usize::MAX);
        insert_child(root, place, rules::rules_element(&w), unit, 0);
    }
    Ok(())
}

/// A `<location>` element, or none for a font without axes: fontTools refuses any location in a
/// document without `<axes>` ("No axes defined").
pub(crate) fn location_element(names: &[String], loc: &[f64]) -> Option<Element> {
    if names.is_empty() {
        return None;
    }
    let mut el = Element::new("location");
    for (n, v) in names.iter().zip(loc) {
        el.children.push(XNode::Element(Element::new("dimension").with_attr("name", n).with_attr("xvalue", int_or_float(*v))));
    }
    Some(el)
}

/// The UFO layer the source of `m` names.
fn source_layer(m: &Master) -> Option<&str> {
    ds_str(&m.extra, "layer").or_else(|| m.own_layer())
}

fn source_element(font: &Font, m: &Master, file_of: &HashMap<&str, String>, names: &[String]) -> Element {
    let mut el = Element::new("source");
    if let Some(f) = file_of.get(m.id.as_str()) {
        el.set_attr("filename", f);
    }
    el.set_attr("name", &m.id);
    if !font.family_name.is_empty() {
        el.set_attr("familyname", &font.family_name);
    }
    if !m.name.is_empty() {
        el.set_attr("stylename", &m.name);
    }
    if let Some(l) = source_layer(m) {
        el.set_attr("layer", l);
    }
    let loc: Vec<f64> = (0..names.len()).map(|i| m.location.design(&font.axes, i)).collect();
    if let Some(l) = location_element(names, &loc) {
        el.children.push(XNode::Element(l));
    }
    el
}

/// The axes as a new document states them, for reading its instances' classes back.
fn new_axis_infos(font: &Font) -> Vec<AxisInfo> {
    (0..font.axes.len())
        .filter_map(|i| {
            let a = font.axes.get(i)?;
            let (map, range) = axes::map_and_range(font, i);
            Some(AxisInfo { name: a.name.clone(), tag: a.tag.clone(), user_default: range.default, map })
        })
        .collect()
}

/// What the document says of the font's alternate and intermediate layers.
struct DocLayers<'a> {
    rules: &'a rules::Rules,
    braces: &'a [sparse::Brace],
}

/// Rewrites `<labels>` where the font's location labels differ from what it says. A source or
/// instance that named a label which moved or went (`before` has the labels it was read with)
/// states its location itself.
fn patch_location_labels(root: &mut Element, font: &Font, axes: &[AxisInfo], before: &HashMap<String, Vec<f64>>, unit: &str) -> Result<()> {
    if location_labels::read(root, axes)? == font.info.location_labels {
        return Ok(());
    }
    let new = location_labels::patched(root.child("labels"), &font.info.location_labels, axes, unit)?;
    replace_children(root, "labels", new.into_iter().collect(), &["axes"], unit, 0);
    let after = read_labels(root, axes)?;
    for list in root.elements_mut().filter(|e| matches!(e.name(), "sources" | "instances")) {
        for el in list.elements_mut() {
            let Some(old) = el.attr("location").and_then(|n| before.get(n).filter(|old| after.get(n) != Some(*old))) else { continue };
            el.remove_attr("location");
            let stated = el.elements().position(|e| e.name() == "location");
            if let Some(at) = stated {
                remove_child(el, at);
            }
            let mut location = Element::new("location");
            for (axis, v) in axes.iter().zip(old) {
                location = location.with_child(Element::new("dimension").with_attr("name", &axis.name).with_attr("xvalue", int_or_float(*v)));
            }
            append_child(el, location, unit, 2);
        }
    }
    Ok(())
}

/// A new designspace in designspaceLib's layout.
fn new_document(font: &Font, file_of: &HashMap<&str, String>, layers: &DocLayers<'_>) -> String {
    let names: Vec<String> = font.axes.iter().map(|a| a.name.clone()).collect();
    let infos = new_axis_infos(font);
    let cross = font.info.user_data.get(CROSS_AXIS_MAPPINGS).and_then(|v| axes::cross_mappings_element(font, v));
    let mut root = Element::new("designspace").with_attr("format", if cross.is_some() { "5.1" } else { "5.0" });
    if !font.axes.is_empty() {
        let mut axes_el = Element::new("axes");
        for i in 0..font.axes.len() {
            axes_el.children.push(XNode::Element(axes::axis_element(font, i)));
        }
        axes_el.children.extend(cross.map(XNode::Element));
        root.children.push(XNode::Element(axes_el));
    }
    root.children.extend(location_labels::new_element(&font.info.location_labels, &infos).map(XNode::Element));
    if !layers.rules.rules.is_empty() {
        root.children.push(XNode::Element(rules::rules_element(layers.rules)));
    }
    let mut sources = Element::new("sources");
    for m in font.masters.iter() {
        sources.children.push(XNode::Element(source_element(font, m, file_of, &names)));
        for b in layers.braces.iter().filter(|b| b.master == m.id) {
            sources.children.push(XNode::Element(sparse::element(b, file_of.get(m.id.as_str()).map_or("", String::as_str), &names)));
        }
    }
    root.children.push(XNode::Element(sources));
    let variables: Vec<&Instance> = font.instances.iter().filter(|i| is_variable(i)).collect();
    if !variables.is_empty() {
        let mut list = Element::new("variable-fonts");
        for inst in variables {
            list.children.push(XNode::Element(instances::variable_element(font, inst, &names, &infos)));
        }
        root.children.push(XNode::Element(list));
    }
    let statics: Vec<&Instance> = font.instances.iter().filter(|i| !is_variable(i)).collect();
    if !statics.is_empty() {
        let mut list = Element::new("instances");
        for inst in statics {
            list.children.push(XNode::Element(instances::static_element(font, inst, &names, &infos)));
        }
        root.children.push(XNode::Element(list));
    }
    let lib = root_lib_dict(font);
    if !lib.is_empty() {
        root.children.push(XNode::Element(instances::lib_element(&lib)));
    }
    xml::Document::new(xmlplist::DECLARATION, root).write_pretty("  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// fontTools refuses a document without `<axes>` that holds any `<location>`, and a variable
    /// font without `<axis-subsets>` (checked with fontTools 4.66.1): neither is written for a font
    /// without axes, on a new document or on a kept one.
    #[test]
    fn a_font_without_axes_writes_no_location() {
        let mut font = glyphcraft_model::Font::new("Solo");
        font.source.format = glyphcraft_model::SourceFormat::Designspace;
        Arc::make_mut(&mut font.instances).extend([
            Instance { name: "Bold".into(), is_bold: true, ..Default::default() },
            Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() },
        ]);
        let out = write(&font).unwrap();
        assert!(!out.document.contains("<location"), "{}", out.document);
        assert!(out.document.contains("<axis-subsets/>"), "{}", out.document);
        let mut back = read(&out.document, &out.ufos).unwrap();
        assert_eq!((back.masters.len(), back.instances.len()), (1, 2));

        // A location the model holds without axes gets no element in the kept document either: our lib
        // keys have it.
        Arc::make_mut(&mut back.masters)[0].location = PerAxis::as_read(vec![400.0]);
        Arc::make_mut(&mut back.instances)[0].location = PerAxis::as_read(vec![700.0]);
        let again = write(&back).unwrap();
        assert!(!again.document.contains("<location"), "{}", again.document);
        assert!(again.document.contains("<axis-subsets/>"), "{}", again.document);
        let same = read(&again.document, &again.ufos).unwrap();
        assert_eq!(
            (&*same.masters[0].location.in_order(&same.axes), &*same.instances[0].location.in_order(&same.axes)),
            (&[400.0][..], &[700.0][..])
        );
    }

    fn two_masters() -> (String, BTreeMap<String, Files>) {
        let mut light = glyphcraft_model::Font::new("Duo");
        Arc::make_mut(&mut light.masters)[0].name = "Light".into();
        let mut bold = light.clone();
        Arc::make_mut(&mut bold.masters)[0].name = "Bold".into();
        bold.glyph_mut("a").unwrap().layer_mut("m01").unwrap().width = 650.0;
        let doc = "<?xml version='1.0' encoding='UTF-8'?>
<designspace format=\"5.0\">
  <!-- kept -->
  <axes>
    <axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\">
      <map input=\"300\" output=\"0\"/>
      <map input=\"700\" output=\"1000\"/>
    </axis>
  </axes>
  <sources>
    <source filename=\"Duo-Light.ufo\" name=\"light\" stylename=\"Light\">
      <location>
        <dimension name=\"Weight\" xvalue=\"0\"/>
      </location>
    </source>
    <source filename=\"Duo-Bold.ufo\" name=\"bold\" stylename=\"Bold\">
      <location>
        <dimension name=\"Weight\" uservalue=\"700\"/>
      </location>
    </source>
  </sources>
  <instances>
    <instance name=\"Duo Medium\" stylename=\"Medium\">
      <location>
        <dimension name=\"Weight\" xvalue=\"500\"/>
      </location>
    </instance>
  </instances>
</designspace>
";
        let ufos =
            BTreeMap::from([("Duo-Light.ufo".to_string(), ufo::write(&light).unwrap()), ("Duo-Bold.ufo".to_string(), ufo::write(&bold).unwrap())]);
        (doc.to_string(), ufos)
    }

    fn width_axis() -> glyphcraft_model::Axis {
        glyphcraft_model::Axis {
            name: "Width".into(),
            tag: "wdth".into(),
            range: Some(glyphcraft_model::AxisRange { minimum: 75.0, default: 100.0, maximum: 125.0 }),
            ..Default::default()
        }
    }

    /// Adding an axis to an opened designspace and saving patches `<axes>` and the locations;
    /// removing it again does the same, and what lies outside them stays as written.
    #[test]
    fn adding_and_removing_an_axis_patches_the_kept_document() {
        let (doc, ufos) = two_masters();
        let mut font = read(&doc, &ufos).unwrap();
        font.axes.edit().push(width_axis());
        let width = font.axes[1].id;
        for (m, w) in Arc::make_mut(&mut font.masters).iter_mut().zip([100.0, 125.0]) {
            m.location.set(width, w);
        }
        Arc::make_mut(&mut font.instances)[0].location.set(width, 90.0);
        let out = write(&font).unwrap();
        assert!(out.document.contains("<!-- kept -->"), "{}", out.document);
        assert!(out.document.contains("<axis tag=\"wdth\" name=\"Width\""), "{}", out.document);
        assert!(out.document.contains("<map input=\"300\" output=\"0\"/>"), "the Weight axis stays as written");
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(back.axes.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Weight", "Width"]);
        assert_eq!(
            back.masters.iter().map(|m| m.location.in_order(&back.axes).into_owned()).collect::<Vec<_>>(),
            [vec![0.0, 100.0], vec![1000.0, 125.0]]
        );
        assert_eq!(*back.instances[0].location.in_order(&back.axes), [500.0, 90.0]);

        // Removing the first axis leaves the second, with no dimension of the removed one.
        let mut font = back;
        let weight = font.axes.edit().remove(0).id;
        font.forget_axis(weight);
        let out = write(&font).unwrap();
        assert!(out.document.contains("<!-- kept -->"), "{}", out.document);
        assert!(!out.document.contains("Weight"), "{}", out.document);
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(back.axes.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Width"]);
        assert_eq!(back.masters.iter().map(|m| m.location.in_order(&back.axes).into_owned()).collect::<Vec<_>>(), [vec![100.0], vec![125.0]]);
        assert_eq!(*back.instances[0].location.in_order(&back.axes), [90.0]);
    }

    /// Removing the last axis takes `<axes>` and every location with it.
    #[test]
    fn removing_the_last_axis_leaves_no_location() {
        let (doc, ufos) = two_masters();
        let mut font = read(&doc, &ufos).unwrap();
        font.axes.edit().clear();
        let out = write(&font).unwrap();
        assert!(!out.document.contains("<axes") && !out.document.contains("<location"), "{}", out.document);
        assert_eq!(read(&out.document, &out.ufos).unwrap().masters.len(), 2);
    }

    /// A new axis comes into a variable font's axis subsets, and a removed one leaves them.
    #[test]
    fn variable_font_axis_subsets_follow_the_axes() {
        let mut font = duo();
        font.source.format = glyphcraft_model::SourceFormat::Designspace;
        Arc::make_mut(&mut font.instances).push(Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() });
        let first = write(&font).unwrap();
        let mut font = read(&first.document, &first.ufos).unwrap();
        font.axes.edit().push(width_axis());
        let width = font.axes[1].id;
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            m.location.set(width, 100.0);
        }
        let out = write(&font).unwrap();
        assert!(out.document.contains("<axis-subset name=\"Width\"/>"), "{}", out.document);
        let mut font = read(&out.document, &out.ufos).unwrap();
        let weight = font.axes.edit().remove(0).id;
        font.forget_axis(weight);
        let out = write(&font).unwrap();
        assert!(!out.document.contains("Weight"), "{}", out.document);
        assert!(out.document.contains("<axis-subset name=\"Width\"/>"), "{}", out.document);
    }

    /// The value a variable font takes on a discrete axis leads through the document's own map to the design value of
    /// the instance, also where the masters' `Axis Location`s, which an axis with a stated range does not go by, say
    /// something else.
    #[test]
    fn a_variable_fonts_discrete_value_goes_by_the_map_of_its_document() {
        use glyphcraft_plist::Number;
        let dict = |entries: &[(&str, Value)]| {
            let mut d = Dict::new();
            for (k, v) in entries {
                d.insert(*k, v.clone());
            }
            Value::Dict(d)
        };
        let number = |v: i64| Value::Number(Number::int(v));
        let locate = |font: &mut Font| {
            for (m, (weight, italic)) in Arc::make_mut(&mut font.masters).iter_mut().zip([(300, 20), (900, 30)]) {
                let at = |axis: &str, v: i64| dict(&[("Axis", Value::String(axis.into())), ("Location", number(v))]);
                m.params.set("Axis Location", Value::Array(Array { items: vec![at("Weight", weight), at("Italic", italic)], ..Default::default() }));
            }
        };
        let map = |pairs: [(&str, i64); 2]| dict(&pairs.map(|(user, design)| (user, number(design))));
        for (italic, mapped) in [(1_i32, false), (10, true)] {
            let mut font = duo();
            font.source.format = SourceFormat::Designspace;
            font.axes.edit().push(glyphcraft_model::Axis {
                name: "Italic".into(),
                tag: "ital".into(),
                values: vec![0.0, 1.0],
                range: Some(glyphcraft_model::AxisRange { minimum: 0.0, default: 0.0, maximum: 1.0 }),
                ..Default::default()
            });
            let design = f64::from(italic);
            let slant = font.axes[1].id;
            for (m, at) in Arc::make_mut(&mut font.masters).iter_mut().zip([0.0, design]) {
                m.location.set(slant, at);
            }
            locate(&mut font);
            let mappings = dict(&[("wght", map([("300", 400), ("900", 1000)])), ("ital", map([("0", 0), ("1", i64::from(italic))]))]);
            if mapped {
                Arc::make_mut(&mut font.info).params.set(AXIS_MAPPINGS, mappings);
            }
            let variable = Instance {
                name: "Slanted".into(),
                kind: Some("variable".into()),
                location: PerAxis::as_read(vec![400.0, design]),
                ..Default::default()
            };
            let check = |font: &Font| {
                let document = write(font).unwrap().document;
                assert!(document.contains("<axis-subset name=\"Italic\" uservalue=\"1\"/>"), "{document}");
                let axes = read_axes(&xml::parse(&document).unwrap().root).unwrap();
                assert_eq!(axes[1].to_design(1.0), design, "{document}");
            };
            // The variable font comes into the document that was read, then into a new one.
            let first = write(&font).unwrap();
            let mut kept = read(&first.document, &first.ufos).unwrap();
            if !mapped {
                Arc::make_mut(&mut kept.info).params.remove(AXIS_MAPPINGS);
            }
            locate(&mut kept);
            Arc::make_mut(&mut kept.instances).push(variable.clone());
            check(&kept);
            Arc::make_mut(&mut font.instances).push(variable);
            check(&font);
        }
    }

    #[test]
    fn a_designspace_is_one_document_and_comes_back_unchanged() {
        let (doc, ufos) = two_masters();
        assert_eq!(ufo_paths(&doc).unwrap(), ["Duo-Light.ufo", "Duo-Bold.ufo"]);
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(font.masters.len(), 2);
        assert_eq!(*font.masters[1].location.in_order(&font.axes), [1000.0], "user coordinates map to design coordinates");
        assert_eq!(font.axes[0].tag, "wght");
        assert_eq!(*font.instances[0].location.in_order(&font.axes), [500.0]);
        assert_eq!(font.glyph("a").unwrap().layer("bold").unwrap().width, 650.0);
        let out = write(&font).unwrap();
        assert_eq!(out.document, doc);
        assert_eq!(out.ufos, ufos);
    }

    #[test]
    fn each_master_keeps_its_own_zones_stems_and_guides() {
        use glyphcraft_model::Guide;
        let (doc, mut ufos) = two_masters();
        let edit = |ufos: &mut BTreeMap<String, Files>, file: &str, from: &str, to: &str| {
            let ufo = ufos.get_mut(file).unwrap();
            let info = String::from_utf8(ufo["fontinfo.plist"].clone()).unwrap();
            assert!(info.contains(from), "{info}");
            ufo.insert("fontinfo.plist".into(), info.replacen(from, to, 1).into_bytes());
        };
        let stems = |h: &str, v: &str| {
            format!(
                "<key>postscriptStemSnapH</key>\n    <array>\n      <integer>{h}</integer>\n    </array>\n    \
                 <key>postscriptStemSnapV</key>\n    <array>\n      <integer>{v}</integer>\n    </array>\n    <key>postscriptUnderlinePosition</key>"
            )
        };
        edit(&mut ufos, "Duo-Light.ufo", "<key>postscriptUnderlinePosition</key>", &stems("30", "60"));
        edit(&mut ufos, "Duo-Bold.ufo", "<key>postscriptUnderlinePosition</key>", &stems("50", "120"));
        // The bold master's x-height overshoot is larger, and it has a guide.
        edit(&mut ufos, "Duo-Bold.ufo", "<integer>516</integer>", "<integer>520</integer>");
        edit(
            &mut ufos,
            "Duo-Bold.ufo",
            "<key>openTypeOS2Type</key>",
            "<key>guidelines</key>\n    <array>\n      <dict>\n        <key>y</key>\n        <integer>520</integer>\n      </dict>\n    </array>\n    <key>openTypeOS2Type</key>",
        );
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(font.stems.len(), 2);
        let (light, bold) = (&font.masters[0], &font.masters[1]);
        assert_eq!((&*light.stem_values.in_order(&font.stems), &*bold.stem_values.in_order(&font.stems)), (&[30.0, 60.0][..], &[50.0, 120.0][..]));
        let x = |m: &Master| font.metric(m, glyphcraft_model::metric::X_HEIGHT).unwrap().over;
        assert_eq!((x(light), x(bold)), (16.0, 20.0));
        assert!(light.guides.is_empty());
        assert_eq!(bold.guides, [Guide { y: 520.0, ..Default::default() }]);
        assert!(font.masters.iter().all(|m| m.params.is_empty()));
        assert_eq!(font.info.params.0.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), [AXIS_MAPPINGS], "the axis map");
        let out = write(&font).unwrap();
        assert_eq!(out.ufos, ufos);

        // An edit of the default master leaves the other's values alone.
        let mut edited = font.clone();
        Arc::make_mut(&mut edited.masters)[0].stem_values = glyphcraft_model::Keyed::as_read(vec![32.0, 60.0]);
        let out = write(&edited).unwrap();
        assert_eq!(out.ufos["Duo-Bold.ufo"], ufos["Duo-Bold.ufo"]);
        assert!(String::from_utf8_lossy(&out.ufos["Duo-Light.ufo"]["fontinfo.plist"]).contains("<integer>32</integer>"));

        // A master with another number of stems keeps its stems as written.
        edit(&mut ufos, "Duo-Bold.ufo", "<integer>50</integer>\n    </array>", "<integer>50</integer>\n      <integer>52</integer>\n    </array>");
        let font = read(&doc, &ufos).unwrap();
        assert!(font.masters[1].stem_values.is_empty());
        assert_eq!(font.masters[1].params.0.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["postscriptStemSnapH", "postscriptStemSnapV"]);
        assert_eq!(write(&font).unwrap().ufos, ufos);
    }

    #[test]
    fn a_master_without_metrics_another_has_compiles_with_the_ufo_defaults() {
        let (doc, mut ufos) = two_masters();
        let light = ufos.get_mut("Duo-Light.ufo").unwrap();
        let info = String::from_utf8(light["fontinfo.plist"].clone()).unwrap();
        // No metrics and no zones, as in fontc's `fontinfo_var.designspace`.
        let mut lines: Vec<&str> = Vec::new();
        let (mut skip, mut in_array) = (false, false);
        for line in info.lines() {
            if in_array {
                in_array = !line.contains("</array>");
            } else if skip {
                skip = false;
                in_array = line.contains("<array>");
            } else if ["ascender", "descender", "xHeight", "capHeight", "postscriptBlueValues", "postscriptOtherBlues"]
                .iter()
                .any(|k| line.trim() == format!("<key>{k}</key>"))
            {
                skip = true;
            } else {
                lines.push(line);
            }
        }
        assert!(lines.len() < info.lines().count(), "{info}");
        light.insert("fontinfo.plist".into(), format!("{}\n", lines.join("\n")).into_bytes());
        let font = read(&doc, &ufos).unwrap();
        let light = font.resolve(&glyphcraft_model::Target::Master(font.masters[0].id.clone())).unwrap();
        assert_eq!((light.metrics.ascender, light.metrics.descender, light.metrics.x_height), (800.0, -200.0, 500.0), "ufo2ft's defaults");
        let bold = font.resolve(&glyphcraft_model::Target::Master(font.masters[1].id.clone())).unwrap();
        assert_eq!(bold.metrics.ascender, font.metric(&font.masters[1], glyphcraft_model::metric::ASCENDER).unwrap().pos);
        assert_eq!(write(&font).unwrap().ufos, ufos);
    }

    #[test]
    fn edits_change_only_what_they_touch() {
        let (doc, ufos) = two_masters();
        let mut font = read(&doc, &ufos).unwrap();
        Arc::make_mut(&mut font.masters)[1].location = PerAxis::as_read(vec![900.0]);
        font.glyph_mut("b").unwrap().layer_mut("light").unwrap().width = 1.0;
        let out = write(&font).unwrap();
        assert!(out.document.contains("<dimension name=\"Weight\" xvalue=\"900\"/>"), "{}", out.document);
        assert!(out.document.contains("<!-- kept -->"));
        assert_eq!(out.ufos["Duo-Bold.ufo"], ufos["Duo-Bold.ufo"]);
        let changed: Vec<&String> =
            out.ufos["Duo-Light.ufo"].iter().filter(|(k, v)| ufos["Duo-Light.ufo"].get(*k) != Some(*v)).map(|(k, _)| k).collect();
        assert_eq!(changed, ["glyphs/b.glif"]);
    }

    #[test]
    fn data_only_the_files_held_is_reported() {
        let (doc, mut ufos) = two_masters();
        assert_eq!(ufo::kept_data_losses(&read(&doc, &ufos).unwrap(), false), Vec::<String>::new(), "file layout is no loss");
        let bold = ufos.get_mut("Duo-Bold.ufo").unwrap();
        let glif = String::from_utf8(bold["glyphs/a.glif"].clone()).unwrap().replace("<unicode hex=\"0061\"/>", "<unicode hex=\"0062\"/>");
        bold.insert("glyphs/a.glif".into(), glif.into_bytes());
        bold.insert("features.fea".into(), b"# bold\n".to_vec());
        let doc = doc.replacen("</axes>", "</axes>\n  <labels>\n  </labels>", 1);
        let font = read(&doc, &ufos).unwrap();
        let lost = ufo::kept_data_losses(&font, false);
        assert_eq!(
            lost,
            [
                "code points of a master or UFO layer that differ from the glyph's (1)",
                "feature code of a master that differs from the default source's (1)",
                "the designspace's `labels` element",
            ],
            "{lost:?}"
        );
        assert_eq!(ufo::kept_data_losses(&font, true), ["the designspace's `labels` element"]);
    }

    #[test]
    fn per_master_differences_survive() {
        let (doc, mut ufos) = two_masters();
        // The bold master's `a` has another code point, and its UFO no family name.
        let bold = ufos.get_mut("Duo-Bold.ufo").unwrap();
        let glif = String::from_utf8(bold["glyphs/a.glif"].clone()).unwrap().replace("<unicode hex=\"0061\"/>", "<unicode hex=\"0062\"/>");
        bold.insert("glyphs/a.glif".into(), glif.into_bytes());
        let info = String::from_utf8(bold["fontinfo.plist"].clone()).unwrap().replace("    <key>familyName</key>\n    <string>Duo</string>\n", "");
        bold.insert("fontinfo.plist".into(), info.into_bytes());
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(font.glyph("a").unwrap().unicodes, [0x61]);
        assert_eq!(write(&font).unwrap().ufos, ufos);
    }

    /// A master's UFO states the master's value wherever a reader would take another without it, whichever side changed.
    #[test]
    fn each_masters_file_states_its_own_value() {
        #[derive(Clone, Copy, Debug)]
        enum Do {
            Leave,
            Clear,
            Set(i64),
        }
        use Do::{Clear, Leave, Set};
        const ASCENDER: (&str, &str) = ("openTypeOS2TypoAscender", "typoAscender");
        // A file without this key says 50.
        const THICKNESS: (&str, &str) = ("postscriptUnderlineThickness", "underlineThickness");
        // One without this key says -75, and -100 is the value the model leaves out.
        const POSITION: (&str, &str) = ("postscriptUnderlinePosition", "underlinePosition");
        // The key, what the files of Light (the default) and Bold state, what is done to each, then what Bold's file states
        // and the value Bold has once it is read again.
        type Row = ((&'static str, &'static str), [Option<i64>; 2], [Do; 2], Option<i64>, Option<i64>);
        let table: &[Row] = &[
            (ASCENDER, [Some(750), Some(750)], [Leave, Leave], Some(750), Some(750)),
            (ASCENDER, [Some(750), Some(700)], [Leave, Leave], Some(700), Some(700)),
            (ASCENDER, [Some(750), None], [Leave, Leave], None, Some(750)),
            (ASCENDER, [None, Some(700)], [Leave, Leave], Some(700), Some(700)),
            // Bold changes.
            (ASCENDER, [Some(750), Some(700)], [Leave, Set(750)], Some(750), Some(750)),
            (ASCENDER, [Some(750), Some(700)], [Leave, Set(650)], Some(650), Some(650)),
            (ASCENDER, [Some(750), Some(700)], [Leave, Clear], Some(750), Some(750)),
            (ASCENDER, [Some(750), Some(750)], [Leave, Set(700)], Some(700), Some(700)),
            (ASCENDER, [Some(750), None], [Leave, Set(750)], Some(750), Some(750)),
            (ASCENDER, [Some(750), None], [Leave, Set(700)], Some(700), Some(700)),
            (ASCENDER, [None, Some(700)], [Leave, Clear], None, None),
            // Light changes.
            (ASCENDER, [Some(750), Some(700)], [Set(700), Leave], Some(700), Some(700)),
            (ASCENDER, [Some(750), Some(700)], [Set(800), Leave], Some(700), Some(700)),
            (ASCENDER, [Some(750), Some(700)], [Clear, Leave], Some(700), Some(700)),
            (ASCENDER, [Some(750), Some(750)], [Set(800), Leave], Some(800), Some(800)),
            (ASCENDER, [Some(750), None], [Set(800), Leave], None, Some(800)),
            (ASCENDER, [None, None], [Set(800), Leave], Some(800), Some(800)),
            // Both change.
            (ASCENDER, [Some(750), Some(700)], [Set(800), Set(800)], Some(800), Some(800)),
            (ASCENDER, [Some(750), Some(700)], [Set(800), Clear], Some(800), Some(800)),
            (ASCENDER, [Some(750), Some(750)], [Set(800), Set(750)], Some(750), Some(750)),
            (ASCENDER, [Some(750), None], [Set(800), Set(750)], Some(750), Some(750)),
            // A key whose absence says a value.
            (THICKNESS, [Some(100), Some(70)], [Leave, Set(100)], Some(100), Some(100)),
            (THICKNESS, [Some(100), Some(50)], [Leave, Leave], Some(50), Some(50)),
            (THICKNESS, [Some(100), Some(50)], [Leave, Set(100)], Some(100), Some(100)),
            (THICKNESS, [Some(100), Some(50)], [Set(80), Leave], Some(50), Some(50)),
            (THICKNESS, [Some(100), None], [Leave, Leave], None, Some(50)),
            (THICKNESS, [Some(100), None], [Leave, Set(100)], Some(100), Some(100)),
            (THICKNESS, [Some(100), None], [Set(80), Leave], None, Some(50)),
            (THICKNESS, [Some(100), Some(70)], [Set(70), Leave], Some(70), Some(70)),
            (THICKNESS, [Some(100), Some(70)], [Leave, Clear], Some(100), Some(100)),
            (POSITION, [None, Some(-100)], [Leave, Leave], Some(-100), Some(-100)),
            (POSITION, [Some(-120), None], [Leave, Leave], None, Some(-75)),
            (POSITION, [Some(-120), None], [Leave, Set(-120)], Some(-120), Some(-120)),
        ];
        fn change(params: &mut glyphcraft_model::Params, name: &str, what: Do) {
            match what {
                Leave => {}
                Clear => {
                    params.remove(name);
                }
                Set(v) => params.set(name, Value::Number(glyphcraft_plist::Number::int(v))),
            }
        }
        for row @ ((key, name), files, [light, bold], in_file, value) in table {
            let (doc, mut ufos) = two_masters();
            for (style, stated) in ["Light", "Bold"].into_iter().zip(files) {
                let stated = stated.map(|v| format!("<key>{key}</key><integer>{v}</integer>")).unwrap_or_default();
                let info = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>familyName</key><string>Duo</string>\
<key>styleName</key><string>{style}</string><key>unitsPerEm</key><integer>1000</integer>{stated}</dict></plist>"
                );
                ufos.get_mut(&format!("Duo-{style}.ufo")).unwrap().insert("fontinfo.plist".into(), info.into_bytes());
            }
            let mut font = read(&doc, &ufos).unwrap();
            change(&mut Arc::make_mut(&mut font.info).params, name, *light);
            change(&mut Arc::make_mut(&mut font.masters)[1].params, name, *bold);
            let out = write(&font).unwrap();
            let info = String::from_utf8(out.ufos["Duo-Bold.ufo"]["fontinfo.plist"].clone()).unwrap();
            let info: String = info.split_whitespace().collect();
            match in_file {
                Some(v) => assert!(info.contains(&format!("<key>{key}</key><integer>{v}</integer>")), "{row:?}: {info}"),
                None => assert!(!info.contains(key), "{row:?}: {info}"),
            }
            let back = read(&out.document, &out.ufos).unwrap();
            let read = back.masters[1].params.get(name).or_else(|| back.info.params.get(name)).and_then(Value::as_num).map(|v| v.as_f64());
            assert_eq!(read, value.map(|v| v as f64), "{row:?}");
        }
    }

    /// `two_masters` and a Medium between them, each file stating `info`.
    fn three_stating(info: [&str; 3]) -> (String, BTreeMap<String, Files>) {
        let (doc, mut ufos) = two_masters();
        let medium = "    <source filename=\"Duo-Medium.ufo\" name=\"medium\" stylename=\"Medium\">\n      <location>\n        \
<dimension name=\"Weight\" xvalue=\"500\"/>\n      </location>\n    </source>\n  </sources>";
        ufos.insert("Duo-Medium.ufo".into(), ufos["Duo-Light.ufo"].clone());
        for (style, stated) in ["Light", "Bold", "Medium"].into_iter().zip(info) {
            let info = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>familyName</key><string>Duo</string>\
<key>styleName</key><string>{style}</string><key>unitsPerEm</key><integer>1000</integer>{stated}</dict></plist>"
            );
            ufos.get_mut(&format!("Duo-{style}.ufo")).unwrap().insert("fontinfo.plist".into(), info.into_bytes());
        }
        (doc.replace("  </sources>", medium), ufos)
    }

    /// The `fontinfo.plist` of a written UFO without white space.
    fn info_of(out: &Written, style: &str) -> String {
        String::from_utf8(out.ufos[&format!("Duo-{style}.ufo")]["fontinfo.plist"].clone()).unwrap().split_whitespace().collect()
    }

    /// A key that several parameters or records make up: an unedited file keeps it as it is, in its own order.
    #[test]
    fn a_list_made_of_several_parts_stays_as_each_file_has_it() {
        let ints = |key: &str, list: &[u8]| {
            let items: String = list.iter().map(|n| format!("<integer>{n}</integer>")).collect();
            format!("<key>{key}</key><array>{items}</array>")
        };
        let record = |id: u8| {
            let numbers: String = [("encodingID", 1), ("languageID", 1031), ("nameID", u32::from(id)), ("platformID", 3)]
                .map(|(key, n)| format!("<key>{key}</key><integer>{n}</integer>"))
                .concat();
            format!("<key>openTypeNameRecords</key><array><dict>{numbers}<key>string</key><string>Name{id}</string></dict></array>")
        };
        for (light, bold) in [
            (ints("openTypeOS2CodePageRanges", &[0, 1, 29]), ints("openTypeOS2CodePageRanges", &[0, 1, 2])),
            (ints("openTypeOS2Selection", &[7]), ints("openTypeOS2Selection", &[8])),
            // Not in the order a new file has.
            (ints("openTypeOS2CodePageRanges", &[29, 1, 0]), ints("openTypeOS2CodePageRanges", &[2, 0])),
            (ints("openTypeOS2Selection", &[8, 7]), ints("openTypeOS2Selection", &[8])),
            (ints("openTypeOS2Type", &[2]), ints("openTypeOS2Type", &[3])),
            (record(1), record(0)),
        ] {
            let (doc, ufos) = three_stating([&light, &bold, ""]);
            let out = write(&read(&doc, &ufos).unwrap()).unwrap();
            for (style, stated) in [("Light", light.as_str()), ("Bold", bold.as_str()), ("Medium", "openType")] {
                let info = info_of(&out, style);
                assert_eq!(info.contains(stated), style != "Medium", "{style}: {info}");
            }
        }
    }

    /// A reader takes what a file leaves out from the default master, so the file of a Medium that left out what Light says
    /// states it once Bold is the default one, whether Light is still there or not.
    #[test]
    fn a_value_left_out_is_stated_when_another_master_becomes_the_default() {
        let stated = |v: i64| format!("<key>openTypeOS2TypoAscender</key><integer>{v}</integer>");
        for light_goes in [false, true] {
            let (doc, ufos) = three_stating([&stated(750), &stated(700), ""]);
            let mut font = read(&doc, &ufos).unwrap();
            let (light, bold) = (font.masters[0].id.clone(), font.masters[1].id.clone());
            Arc::make_mut(&mut font.info).params.set(ORIGIN, Value::String(bold.as_str().into()));
            if light_goes {
                release_masters(&mut font, &BTreeSet::from([light.clone()]));
                Arc::make_mut(&mut font.masters).retain(|m| m.id != light);
                for i in 0..font.glyphs.len() {
                    font.glyphs.get_mut_at(i).unwrap().layers.retain(|l| l.master != light);
                }
            }
            let out = write(&font).unwrap();
            assert!(info_of(&out, "Medium").contains(&stated(750)), "{light_goes}: {}", info_of(&out, "Medium"));
            assert!(info_of(&out, "Bold").contains(&stated(700)), "{light_goes}: {}", info_of(&out, "Bold"));
        }
    }

    /// [`two_masters`] with a second instance, one the model holds nothing of but its name and
    /// place, and an unmodelled child in the first.
    fn two_instances() -> (String, BTreeMap<String, Files>) {
        let (doc, ufos) = two_masters();
        let doc = doc.replace(
            "    </instance>\n",
            "      <glyphs>\n        <glyph name=\"a\" mute=\"1\"/>\n      </glyphs>\n    </instance>\n    <instance name=\"Duo Black\" stylename=\"Black\" location=\"Heavy\"/>\n",
        );
        let labels = "  <labels>\n    <label name=\"Heavy\">\n      <location>\n        <dimension name=\"Weight\" uservalue=\"700\"/>\n      </location>\n    </label>\n  </labels>\n  <sources>\n";
        (doc.replace("  <sources>\n", labels), ufos)
    }

    #[test]
    fn an_instance_keeps_its_own_element_when_others_go_or_move() {
        let (doc, ufos) = two_instances();
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(*font.instances[1].location.in_order(&font.axes), [1000.0], "the label's place");
        assert_eq!(write(&font).unwrap().document, doc);
        let mut one = font.clone();
        Arc::make_mut(&mut one.instances).remove(0);
        let out = write(&one).unwrap().document;
        assert!(!out.contains("mute") && out.contains("<instance name=\"Duo Black\" stylename=\"Black\" location=\"Heavy\"/>"), "{out}");
        let mut moved = font.clone();
        Arc::make_mut(&mut moved.instances).reverse();
        let out = write(&moved).unwrap();
        assert!(out.document.find("Duo Black") < out.document.find("mute"), "{}", out.document);
        assert_eq!(read(&out.document, &out.ufos).unwrap().instances, moved.instances);
        // An edit elsewhere in an instance leaves the label it names.
        let mut renamed = font.clone();
        Arc::make_mut(&mut renamed.instances)[1].name = "Fat".into();
        let out = write(&renamed).unwrap().document;
        assert!(out.contains("stylename=\"Fat\" location=\"Heavy\""), "{out}");
    }

    /// An `<instance>` without style-map names gets them when the instance states one, not for another edit.
    #[test]
    fn a_style_map_name_set_on_an_instance_without_any_is_saved() {
        let (doc, ufos) = two_instances();
        let font = read(&doc, &ufos).unwrap();
        let stated = |doc: &str| doc.matches("stylemap").count();
        let mut other = font.clone();
        Arc::make_mut(&mut other.instances)[1].exports = false;
        let out = write(&other).unwrap();
        assert_eq!(stated(&out.document), stated(&doc), "{}", out.document);
        assert!(!read(&out.document, &out.ufos).unwrap().instances[1].exports);

        for (param, value, attributes) in [
            ("styleMapFamilyName", "Other Family", "stylemapfamilyname=\"Other Family\" stylemapstylename=\"regular\""),
            ("styleMapStyleName", "thin", "stylemapfamilyname=\"Duo Black\" stylemapstylename=\"thin\""),
        ] {
            let mut edited = font.clone();
            Arc::make_mut(&mut edited.instances)[1].params.set(param, Value::String(value.into()));
            let out = write(&edited).unwrap();
            assert!(out.document.contains(attributes), "{}", out.document);
            let back = read(&out.document, &out.ufos).unwrap();
            assert_eq!(back.instances[1].params.get(param).and_then(Value::as_str), Some(value));
            assert_eq!(back.instances[0], font.instances[0]);
            assert_eq!(write(&back).unwrap().document, out.document);
        }
    }

    #[test]
    fn the_masters_order_is_saved() {
        let (doc, ufos) = two_masters();
        let mut font = read(&doc, &ufos).unwrap();
        Arc::make_mut(&mut font.masters).reverse();
        let out = write(&font).unwrap();
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(back.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["bold", "light"]);
        assert_eq!(write(&back).unwrap().document, out.document);
    }

    #[test]
    fn a_renamed_axis_is_renamed_wherever_the_document_names_it() {
        let (doc, ufos) = two_instances();
        let doc = doc
            .replace(
                "  <instances>\n",
                "  <variable-fonts>\n    <variable-font name=\"VF\">\n      <axis-subsets>\n        <axis-subset name=\"Weight\"/>\n      </axis-subsets>\n    </variable-font>\n  </variable-fonts>\n  <instances>\n",
            )
            .replace(
                "  <labels>\n",
                "  <rules>\n    <rule name=\"r\">\n      <conditionset>\n        <condition name=\"Weight\" minimum=\"500\" maximum=\"1000\"/>\n      </conditionset>\n      <sub name=\"a\" with=\"b\"/>\n    </rule>\n  </rules>\n  <labels>\n",
            );
        let mut font = read(&doc, &ufos).unwrap();
        assert_eq!(write(&font).unwrap().document, doc);
        font.axes.edit()[0].name = "Boldness".into();
        assert_eq!(write(&font).unwrap().document, doc.replace("\"Weight\"", "\"Boldness\""));
    }

    #[test]
    fn a_copied_master_gets_its_own_ufo_once_it_differs() {
        let (doc, ufos) = two_masters();
        let mut font = read(&doc, &ufos).unwrap();
        let mut copy = font.masters[1].clone();
        copy.id = "copy".into();
        copy.location = PerAxis::as_read(vec![800.0]);
        Arc::make_mut(&mut font.masters).insert(0, copy);
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            let mut l = g.layer("bold").unwrap().clone();
            (l.id, l.master) = ("copy".into(), "copy".into());
            g.layers.push(l);
        }
        font.glyph_mut("a").unwrap().layer_mut("copy").unwrap().width = 777.0;
        let out = write(&font).unwrap();
        assert_eq!(out.ufos.len(), 3, "{:?}", out.ufos.keys());
        assert_eq!((&out.ufos["Duo-Light.ufo"], &out.ufos["Duo-Bold.ufo"]), (&ufos["Duo-Light.ufo"], &ufos["Duo-Bold.ufo"]));
        let back = read(&out.document, &out.ufos).unwrap();
        let widths: Vec<f64> = ["copy", "light", "bold"].iter().map(|m| back.glyph("a").unwrap().layer(m).unwrap().width).collect();
        assert_eq!((widths[0], widths[2]), (777.0, 650.0));
        assert_eq!(back.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["copy", "light", "bold"]);
    }

    #[test]
    fn a_new_master_does_not_take_the_file_of_a_later_one() {
        let (doc, ufos) = two_masters();
        let mut font = read(&doc, &ufos).unwrap();
        let new = Master { id: "new".into(), name: "BOLD".into(), location: PerAxis::as_read(vec![400.0]), ..Default::default() };
        Arc::make_mut(&mut font.masters).insert(0, new);
        for i in 0..font.glyphs.len() {
            font.glyphs.get_mut_at(i).unwrap().layers.push(glyphcraft_model::Layer::new("new", 500.0));
        }
        let out = write(&font).unwrap();
        assert_eq!(out.ufos.keys().collect::<Vec<_>>(), ["Duo-BOLD-2.ufo", "Duo-Bold.ufo", "Duo-Light.ufo"]);
    }

    #[test]
    fn a_new_place_for_a_masters_ufo_is_written_into_the_document() {
        let (doc, ufos) = two_masters();
        let mut font = read(&doc, &ufos).unwrap();
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            let name = format!("masters/{}", ds_str(&m.extra, "filename").unwrap());
            m.extra.insert(Family::Designspace, "filename", Value::String(name.into()));
        }
        let out = write(&font).unwrap();
        assert_eq!(out.document, doc.replace("filename=\"", "filename=\"masters/"));
        assert_eq!(read(&out.document, &out.ufos).unwrap().masters.len(), 2);
    }

    #[test]
    fn a_source_without_a_name_gets_an_id_no_other_has() {
        let (doc, ufos) = two_masters();
        let doc = doc.replace("name=\"light\"", "name=\"source1\"").replace(" name=\"bold\"", "");
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(font.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["source1", "source2"]);
        assert_eq!(write(&font).unwrap().document, doc);
    }

    /// Edits the dictionary of a property list of one UFO.
    fn edit_plist(ufos: &mut BTreeMap<String, Files>, ufo: &str, path: &str, edit: impl FnOnce(&mut Dict)) {
        let files = ufos.get_mut(ufo).unwrap();
        let mut d = match files.get(path).map(|b| xmlplist::parse(std::str::from_utf8(b).unwrap()).unwrap().root) {
            Some(Value::Dict(d)) => d,
            _ => Dict::new(),
        };
        edit(&mut d);
        files.insert(path.into(), ufo::PlistStyle::fonttools().write(&Value::Dict(d)));
    }

    #[test]
    fn a_glyph_only_another_source_has_leaves_the_default_sources_lists_alone() {
        let list = |names: &[&str]| Value::Array(Array { items: names.iter().map(|n| Value::String((*n).into())).collect(), ..Default::default() });
        let (doc, mut ufos) = two_masters();
        // `z` is in the bold source alone, which has its own groups too.
        ufos.get_mut("Duo-Light.ufo").unwrap().remove("glyphs/z.glif").unwrap();
        edit_plist(&mut ufos, "Duo-Light.ufo", "glyphs/contents.plist", |d| ufo::patch(d, "z", None));
        edit_plist(&mut ufos, "Duo-Light.ufo", "groups.plist", |d| d.insert("public.kern1.A", list(&["A", "B"])));
        edit_plist(&mut ufos, "Duo-Bold.ufo", "groups.plist", |d| {
            d.insert("public.kern1.A", list(&["A"]));
            d.insert("public.kern1.B", list(&["B"]));
            d.insert("public.kern1.z", list(&["z"]));
        });
        edit_plist(&mut ufos, "Duo-Bold.ufo", "lib.plist", |d| {
            let mut names = Dict::new();
            names.insert("z", Value::String("zed".into()));
            ufo::patch(d, "public.postscriptNames", Some(Value::Dict(names)));
            ufo::patch(d, "public.skipExportGlyphs", Some(list(&["z"])));
        });
        let mut font = read(&doc, &ufos).unwrap();
        let z = font.glyph("z").unwrap();
        assert_eq!((z.export, z.info.production.as_deref(), z.kern_groups.right.as_deref()), (false, Some("zed"), Some("z")));
        assert_eq!(write(&font).unwrap().ufos, ufos);

        // An edit goes to the source that has the glyph.
        {
            let mut z = font.glyph_mut("z").unwrap();
            z.export = true;
            z.info.production = Some("zee".into());
            z.kern_groups.right = Some("zz".into());
        }
        let out = write(&font).unwrap();
        assert_eq!(out.ufos["Duo-Light.ufo"], ufos["Duo-Light.ufo"]);
        let back = read(&out.document, &out.ufos).unwrap();
        let z = back.glyph("z").unwrap();
        assert_eq!((z.export, z.info.production.as_deref(), z.kern_groups.right.as_deref()), (true, Some("zee"), Some("zz")));
    }

    fn names(names: &[&str]) -> Value {
        Value::Array(Array { items: names.iter().map(|n| Value::String((*n).into())).collect(), ..Default::default() })
    }

    /// The lists of a UFO's `groups.plist`, `name=members` by name, with `1.` and `2.` for the
    /// kerning prefixes.
    fn groups_of(files: &Files) -> String {
        let Some(Value::Dict(d)) = files.get("groups.plist").map(|b| xmlplist::parse(std::str::from_utf8(b).unwrap()).unwrap().root) else {
            return String::new();
        };
        let sorted: BTreeMap<String, String> = d
            .entries
            .iter()
            .map(|(k, v)| {
                let members: Vec<&str> = v.as_array().unwrap().items.iter().filter_map(Value::as_str).collect();
                (k.as_str().replace("public.kern", ""), members.join(" "))
            })
            .collect();
        sorted.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
    }

    /// [`two_masters`] whose UFOs share groups with different members; the bold one has groups of
    /// its own too.
    fn two_groupings() -> (String, BTreeMap<String, Files>) {
        let (doc, mut ufos) = two_masters();
        edit_plist(&mut ufos, "Duo-Light.ufo", "groups.plist", |d| {
            d.insert("caps", names(&["A", "H"]));
            d.insert("public.kern1.H", names(&["H", "A"]));
            d.insert("public.kern2.H", names(&["H", "A"]));
        });
        edit_plist(&mut ufos, "Duo-Bold.ufo", "groups.plist", |d| {
            d.insert("boldcaps", names(&["A", "O"]));
            d.insert("caps", names(&["H", "B"]));
            d.insert("public.kern1.H", names(&["H", "N"]));
            d.insert("public.kern2.H", names(&["H"]));
            d.insert("public.kern2.boldonly", names(&["O"]));
        });
        (doc, ufos)
    }

    fn rename(font: &mut Font, pairs: &[(&str, &str)]) {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        glyphcraft_model::rename_glyphs(font, &pairs).unwrap();
    }

    /// A copy of a glyph after the font's others, as `glyph.duplicateGlyph` makes it.
    fn duplicate(font: &mut Font, name: &str, copy: &str) {
        let mut g = Glyph::clone(font.glyph(name).unwrap());
        g.name = copy.into();
        g.unicodes.clear();
        g.file_name = None;
        font.glyphs.push(g);
        glyphcraft_model::ufo_kept::copy_glyphs(font, &[(name.into(), copy.into())]);
    }

    fn edit_caps(font: &mut Font, edit: impl FnOnce(&mut Vec<String>)) {
        edit(&mut Arc::make_mut(&mut font.groups).iter_mut().find(|g| g.name == "caps").unwrap().members);
    }

    #[test]
    fn an_edit_of_a_name_or_a_group_reaches_each_sources_own_groups_and_keeps_the_rest() {
        let (doc, ufos) = two_groupings();
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(write(&font).unwrap().ufos, ufos, "nobody edited it");
        let (light, bold) = ("1.H=H A; 2.H=H A; caps=A H", "1.H=H N; 2.H=H; 2.boldonly=O; boldcaps=A O; caps=H B");
        assert_eq!((groups_of(&ufos["Duo-Light.ufo"]).as_str(), groups_of(&ufos["Duo-Bold.ufo"]).as_str()), (light, bold));

        type Edit = fn(&mut Font);
        let table: [(&str, Edit, &str, &str); 14] = [
            (
                "rename a glyph the sources group differently",
                |f| rename(f, &[("A", "Alpha.x")]),
                "1.H=H Alpha.x; 2.H=H Alpha.x; caps=Alpha.x H",
                "1.H=H N; 2.H=H; 2.boldonly=O; boldcaps=Alpha.x O; caps=H B",
            ),
            (
                "rename a member only one source has",
                |f| rename(f, &[("N", "Nu"), ("O", "Omicron")]),
                light,
                "1.H=H Nu; 2.H=H; 2.boldonly=Omicron; boldcaps=A Omicron; caps=H B",
            ),
            (
                "swap two names",
                |f| rename(f, &[("H", "N"), ("N", "H")]),
                "1.H=N A; 2.H=N A; caps=A N",
                "1.H=N H; 2.H=N; 2.boldonly=O; boldcaps=A O; caps=N B",
            ),
            ("delete a glyph", |f| f.remove_glyph("A").unwrap(), "1.H=H; 2.H=H; caps=A H", bold),
            ("delete the member of an own group", |f| f.remove_glyph("O").unwrap(), light, "1.H=H N; 2.H=H; boldcaps=A O; caps=H B"),
            (
                "duplicate a shared member",
                |f| duplicate(f, "H", "H.001"),
                "1.H=H H.001 A; 2.H=H H.001 A; caps=A H",
                "1.H=H H.001 N; 2.H=H H.001; 2.boldonly=O; boldcaps=A O; caps=H B",
            ),
            (
                "duplicate the member of an own group",
                |f| duplicate(f, "O", "O.001"),
                light,
                "1.H=H N; 2.H=H; 2.boldonly=O O.001; boldcaps=A O; caps=H B",
            ),
            (
                "add to a kerning group",
                |f| f.glyph_mut("B").unwrap().kern_groups.right = Some("H".into()),
                "1.H=H A B; 2.H=H A; caps=A H",
                "1.H=H N B; 2.H=H; 2.boldonly=O; boldcaps=A O; caps=H B",
            ),
            (
                "take a glyph out of a group it is in in one source",
                |f| f.glyph_mut("A").unwrap().kern_groups.left = None,
                "1.H=H A; 2.H=H; caps=A H",
                bold,
            ),
            (
                "take a glyph out of a group it is in in both",
                |f| f.glyph_mut("H").unwrap().kern_groups.right = None,
                "1.H=A; 2.H=H A; caps=A H",
                "1.H=N; 2.H=H; 2.boldonly=O; boldcaps=A O; caps=H B",
            ),
            (
                "rename a kerning group",
                |f| {
                    ufo::rename_kept_group(f, true, "H", "stem");
                    for g in ["H", "A"] {
                        f.glyph_mut(g).unwrap().kern_groups.right = Some("stem".into());
                    }
                },
                "1.stem=H A; 2.H=H A; caps=A H",
                "1.stem=H N; 2.H=H; 2.boldonly=O; boldcaps=A O; caps=H B",
            ),
            (
                "add to another group",
                |f| edit_caps(f, |m| m.push("O".into())),
                "1.H=H A; 2.H=H A; caps=A H O",
                "1.H=H N; 2.H=H; 2.boldonly=O; boldcaps=A O; caps=H B O",
            ),
            (
                "take out of another group",
                |f| edit_caps(f, |m| m.retain(|n| n != "H")),
                "1.H=H A; 2.H=H A; caps=A",
                "1.H=H N; 2.H=H; 2.boldonly=O; boldcaps=A O; caps=B",
            ),
            ("delete another group", |f| Arc::make_mut(&mut f.groups).clear(), "1.H=H A; 2.H=H A", "1.H=H N; 2.H=H; 2.boldonly=O; boldcaps=A O"),
        ];
        for (what, edit, light, bold) in table {
            let mut edited = font.clone();
            edit(&mut edited);
            let out = write(&edited).unwrap();
            assert_eq!(groups_of(&out.ufos["Duo-Light.ufo"]), light, "{what}: light");
            assert_eq!(groups_of(&out.ufos["Duo-Bold.ufo"]), bold, "{what}: bold");
            // The files say what the font does, and saving what they hold changes nothing.
            let again = read(&out.document, &out.ufos).unwrap();
            assert_eq!(write(&again).unwrap().ufos, out.ufos, "{what}: saved again");
        }
        // The names back, and nothing is left of the renames.
        let mut back = font.clone();
        rename(&mut back, &[("A", "Alpha.x"), ("H", "N"), ("N", "H")]);
        rename(&mut back, &[("Alpha.x", "A"), ("H", "N"), ("N", "H")]);
        assert_eq!(write(&back).unwrap().ufos, ufos);
    }

    #[test]
    fn a_source_without_groups_gets_the_fonts_only_when_a_group_was_edited() {
        let (doc, mut ufos) = two_groupings();
        ufos.get_mut("Duo-Bold.ufo").unwrap().remove("groups.plist").unwrap();
        let font = read(&doc, &ufos).unwrap();
        type Edit = fn(&mut Font);
        let table: [(&str, Edit, &str); 7] = [
            ("nothing", |_| {}, ""),
            ("delete a glyph with groups", |f| f.remove_glyph("A").unwrap(), ""),
            (
                "delete a glyph and its name in a group",
                |f| {
                    f.remove_glyph("A").unwrap();
                    edit_caps(f, |m| m.retain(|n| n != "A"));
                },
                "",
            ),
            ("rename a glyph", |f| rename(f, &[("A", "Alpha")]), ""),
            ("a kerning group", |f| f.glyph_mut("B").unwrap().kern_groups.right = Some("H".into()), "1.H=A B H; 2.H=A H; caps=A H"),
            ("another group", |f| edit_caps(f, |m| m.push("O".into())), "1.H=A H; 2.H=A H; caps=A H O"),
            ("no other group", |f| Arc::make_mut(&mut f.groups).clear(), "1.H=A H; 2.H=A H"),
        ];
        for (what, edit, bold) in table {
            let mut edited = font.clone();
            edit(&mut edited);
            assert_eq!(groups_of(&write(&edited).unwrap().ufos["Duo-Bold.ufo"]), bold, "{what}");
        }
    }

    #[test]
    fn an_edit_of_a_glyph_reaches_each_sources_own_export_list_names_and_order() {
        let (doc, mut ufos) = two_masters();
        let map = |entries: &[(&str, &str)]| {
            let mut d = Dict::new();
            for (k, v) in entries {
                d.insert(*k, Value::String((*v).into()));
            }
            Value::Dict(d)
        };
        edit_plist(&mut ufos, "Duo-Light.ufo", "lib.plist", |d| {
            ufo::patch(d, "public.glyphOrder", Some(names(&["A", "B", "C", "D"])));
            ufo::patch(d, "public.skipExportGlyphs", Some(names(&["B"])));
            ufo::patch(d, "public.postscriptNames", Some(map(&[("A", "lightA")])));
        });
        edit_plist(&mut ufos, "Duo-Bold.ufo", "lib.plist", |d| {
            ufo::patch(d, "public.glyphOrder", Some(names(&["D", "C", "B", "A"])));
            ufo::patch(d, "public.skipExportGlyphs", Some(names(&["B", "C"])));
            ufo::patch(d, "public.postscriptNames", Some(map(&[("A", "boldA"), ("N", "boldN")])));
        });
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(write(&font).unwrap().ufos, ufos, "nobody edited it");

        // A UFO's order, export list and production names, in one line.
        let lists = |files: &Files| {
            let Value::Dict(lib) = xmlplist::parse(std::str::from_utf8(&files["lib.plist"]).unwrap()).unwrap().root else { return String::new() };
            let list = |key: &str| {
                let items = lib.get(key).and_then(Value::as_array).map(|a| a.items.as_slice()).unwrap_or_default();
                items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")
            };
            let production = lib.get("public.postscriptNames").and_then(Value::as_dict).into_iter().flat_map(|d| &d.entries);
            let production: Vec<String> = production.map(|(k, v)| format!("{}:{}", k.as_str(), v.as_str().unwrap())).collect();
            format!("{} | {} | {}", list("public.glyphOrder"), list("public.skipExportGlyphs"), production.join(" "))
        };
        type Edit = fn(&mut Font);
        let table: [(&str, Edit, &str, &str); 6] = [
            (
                "rename",
                |f| rename(f, &[("A", "Alpha"), ("C", "Gamma")]),
                "Alpha B Gamma D | B | Alpha:lightA",
                "D Gamma B Alpha | B Gamma | Alpha:boldA N:boldN",
            ),
            (
                "another production name",
                |f| f.glyph_mut("A").unwrap().info.production = Some("both".into()),
                "A B C D | B | A:both",
                "D C B A | B C | A:both N:boldN",
            ),
            ("no export", |f| f.glyph_mut("D").unwrap().export = false, "A B C D | B D | A:lightA", "D C B A | B C D | A:boldA N:boldN"),
            ("export again", |f| f.glyph_mut("B").unwrap().export = true, "A B C D |  | A:lightA", "D C B A | C | A:boldA N:boldN"),
            ("a copy", |f| duplicate(f, "A", "A.001"), "A B C D | B | A:lightA A.001:lightA", "D C B A | B C | A:boldA A.001:boldA N:boldN"),
            ("delete", |f| f.remove_glyph("N").unwrap(), "A B C D | B | A:lightA", "D C B A | B C | A:boldA"),
        ];
        for (what, edit, light, bold) in table {
            let mut edited = font.clone();
            edit(&mut edited);
            let out = write(&edited).unwrap();
            assert_eq!(lists(&out.ufos["Duo-Light.ufo"]), light, "{what}: light");
            assert_eq!(lists(&out.ufos["Duo-Bold.ufo"]), bold, "{what}: bold");
        }
    }

    #[test]
    fn a_glyph_the_default_source_lacks_follows_the_first_source_that_has_it() {
        let (doc, mut ufos) = two_groupings();
        let mid = "    <source filename=\"Duo-Mid.ufo\" name=\"mid\" stylename=\"Mid\">
      <location>
        <dimension name=\"Weight\" xvalue=\"500\"/>
      </location>
    </source>
  </sources>
";
        let doc = doc.replacen("  </sources>\n", mid, 1);
        ufos.insert("Duo-Mid.ufo".into(), ufos["Duo-Bold.ufo"].clone());
        edit_plist(&mut ufos, "Duo-Mid.ufo", "fontinfo.plist", |d| ufo::patch(d, "styleName", Some(Value::String("Mid".into()))));
        ufos.get_mut("Duo-Light.ufo").unwrap().remove("glyphs/z.glif").unwrap();
        edit_plist(&mut ufos, "Duo-Light.ufo", "glyphs/contents.plist", |d| ufo::patch(d, "z", None));
        edit_plist(&mut ufos, "Duo-Bold.ufo", "groups.plist", |d| *d = [("public.kern1.z".into(), names(&["z", "x"]))].into_iter().collect());
        edit_plist(&mut ufos, "Duo-Mid.ufo", "groups.plist", |d| *d = [("public.kern1.zed".into(), names(&["z"]))].into_iter().collect());
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(font.glyph("z").unwrap().kern_groups.right.as_deref(), Some("z"), "from the bold source");
        assert_eq!(write(&font).unwrap().ufos, ufos, "nobody edited it");

        let groups = |font: &Font| {
            let out = write(font).unwrap();
            ["Duo-Light.ufo", "Duo-Bold.ufo", "Duo-Mid.ufo"].map(|u| groups_of(&out.ufos[u]))
        };
        let light = "1.H=H A; 2.H=H A; caps=A H";
        let mut renamed = font.clone();
        rename(&mut renamed, &[("z", "zeta")]);
        assert_eq!(groups(&renamed), [light, "1.z=zeta x", "1.zed=zeta"]);
        let mut moved = font.clone();
        moved.glyph_mut("z").unwrap().kern_groups.right = Some("new".into());
        assert_eq!(groups(&moved), [light, "1.new=z; 1.z=x", "1.new=z"]);
    }

    #[test]
    fn a_save_reports_the_own_code_and_order_an_edit_replaces() {
        let (doc, mut ufos) = two_masters();
        for (ufo, code, order) in [("Duo-Light.ufo", "# light\n", ["A", "B"]), ("Duo-Bold.ufo", "# bold\n", ["B", "A"])] {
            ufos.get_mut(ufo).unwrap().insert("features.fea".into(), code.as_bytes().to_vec());
            edit_plist(&mut ufos, ufo, "lib.plist", |d| ufo::patch(d, "public.glyphOrder", Some(names(&order))));
        }
        let font = read(&doc, &ufos).unwrap();
        let replaced = |font: &Font| info_losses(font).into_iter().filter(|l| l.contains("differed from the default source's")).collect::<Vec<_>>();
        assert_eq!(replaced(&font), Vec::<String>::new());
        let mut renamed = font.clone();
        rename(&mut renamed, &[("A", "Alpha")]);
        assert_eq!(replaced(&renamed), Vec::<String>::new(), "a rename is carried into both");

        let mut edited = font.clone();
        Arc::make_mut(&mut edited.features).features.push(glyphcraft_model::Snippet {
            name: "liga".into(),
            code: "sub A by B;".into(),
            ..Default::default()
        });
        let mut glyphs: Vec<Arc<Glyph>> = edited.glyphs.as_arcs().to_vec();
        glyphs.reverse();
        edited.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs);
        assert_eq!(
            replaced(&edited),
            [
                "feature code of a master that differed from the default source's, which the edited code replaces (1)",
                "glyph order of a master that differed from the default source's, which the new order replaces (1)",
            ]
        );
    }

    #[test]
    fn a_save_reports_the_family_name_and_version_of_a_ufo_an_edit_replaces() {
        let (doc, mut ufos) = two_masters();
        for (ufo, family, major, minor) in [("Duo-Light.ufo", "Duo", 1, 5), ("Duo-Bold.ufo", "Duo Bold", 2, 10)] {
            edit_plist(&mut ufos, ufo, "fontinfo.plist", |d| {
                let int = |v| Some(Value::Number(glyphcraft_plist::Number::int(v)));
                ufo::patch(d, "familyName", Some(Value::String(family.into())));
                ufo::patch(d, "versionMajor", int(major));
                ufo::patch(d, "versionMinor", int(minor));
            });
        }
        let mut font = read(&doc, &ufos).unwrap();
        let replaced = |font: &Font| info_losses(font).into_iter().filter(|l| l.contains("`Duo-")).collect::<Vec<_>>();
        assert_eq!(replaced(&font), Vec::<String>::new(), "each UFO keeps its own");

        font.family_name = "Trio".into();
        font.version_major = 3;
        let family = "family name in `Duo-Bold.ufo`: `Duo Bold`, its own when opened, replaced by `Trio`";
        let major = "major version number in `Duo-Bold.ufo`: `2`, its own when opened, replaced by `3`";
        // The two numbers are one version: with one of them edited, the bold UFO gets both.
        let minor = "minor version number in `Duo-Bold.ufo`: `10`, its own when opened, replaced by `5`";
        assert_eq!(replaced(&font), [family, major, minor]);
        let bold = String::from_utf8(write(&font).unwrap().ufos["Duo-Bold.ufo"]["fontinfo.plist"].clone()).unwrap();
        assert!(["<string>Trio</string>", "<integer>3</integer>", "<integer>5</integer>"].iter().all(|v| bold.contains(v)), "{bold}");

        font.version_minor = 7;
        let minor = "minor version number in `Duo-Bold.ufo`: `10`, its own when opened, replaced by `7`";
        assert_eq!(replaced(&font), [family, major, minor]);
    }

    #[test]
    fn a_new_master_gets_the_fonts_information() {
        let (doc, mut ufos) = two_masters();
        for ufo in ["Duo-Light.ufo", "Duo-Bold.ufo"] {
            edit_plist(&mut ufos, ufo, "fontinfo.plist", |d| {
                ufo::patch(d, "unitsPerEm", Some(Value::Number(glyphcraft_plist::Number::int(2048))));
                ufo::patch(d, "openTypeNameDesigner", Some(Value::String("Someone".into())));
            });
            edit_plist(&mut ufos, ufo, "groups.plist", |d| {
                d.insert("public.kern1.A", Value::Array(Array { items: vec![Value::String("A".into())], ..Default::default() }));
            });
        }
        let mut font = read(&doc, &ufos).unwrap();
        Arc::make_mut(&mut font.masters).push(Master {
            id: "mid".into(),
            name: "Mid".into(),
            location: PerAxis::as_read(vec![500.0]),
            ..Default::default()
        });
        for i in 0..font.glyphs.len() {
            font.glyphs.get_mut_at(i).unwrap().layers.push(glyphcraft_model::Layer::new("mid", 500.0));
        }
        let out = write(&font).unwrap();
        let file = |path: &str| String::from_utf8(out.ufos["Duo-Mid.ufo"][path].clone()).unwrap();
        let info = file("fontinfo.plist");
        for value in ["<string>Duo</string>", "<integer>2048</integer>", "<string>Someone</string>", "<string>Mid</string>"] {
            assert!(info.contains(value), "{value} in {info}");
        }
        assert!(file("groups.plist").contains("public.kern1.A"));
        assert_eq!((&out.ufos["Duo-Light.ufo"], &out.ufos["Duo-Bold.ufo"]), (&ufos["Duo-Light.ufo"], &ufos["Duo-Bold.ufo"]));
    }

    #[test]
    fn each_master_keeps_its_own_glyph_note_colour_and_production_name() {
        use glyphcraft_model::ColorLabel;
        let (doc, mut ufos) = two_masters();
        let edit = |ufos: &mut BTreeMap<String, Files>, ufo: &str, file: &str, from: &str, to: &str| {
            let files = ufos.get_mut(ufo).unwrap();
            let text = String::from_utf8(files[file].clone()).unwrap();
            assert!(text.contains(from), "{text}");
            files.insert(file.into(), text.replacen(from, to, 1).into_bytes());
        };
        let lib = |name: &str| {
            format!("<dict>\n    <key>public.postscriptNames</key>\n    <dict>\n      <key>a</key>\n      <string>{name}</string>\n    </dict>\n")
        };
        let glif = |note: &str, color: &str| {
            format!(
                "  <note>\n{note}\n</note>\n  <lib>\n    <dict>\n      <key>public.markColor</key>\n      <string>{color}</string>\n    </dict>\n  </lib>\n</glyph>"
            )
        };
        edit(&mut ufos, "Duo-Light.ufo", "lib.plist", "<dict>\n", &lib("uni0061"));
        edit(&mut ufos, "Duo-Bold.ufo", "lib.plist", "<dict>\n", &lib("a.bold"));
        edit(&mut ufos, "Duo-Light.ufo", "glyphs/a.glif", "</glyph>", &glif("light", "1,0,0,1"));
        edit(&mut ufos, "Duo-Bold.ufo", "glyphs/a.glif", "</glyph>", &glif("bold", "0,0,1,1"));
        let font = read(&doc, &ufos).unwrap();
        let a = font.glyph("a").unwrap();
        assert_eq!(a.info.note, "light", "the default source's");
        assert_eq!(a.info.color, Some(ColorLabel::Rgba([1.0, 0.0, 0.0, 1.0])));
        assert_eq!(a.info.production.as_deref(), Some("uni0061"));
        assert_eq!(write(&font).unwrap().ufos, ufos, "each master keeps its own");

        // An edit goes to every master.
        let mut edited = font.clone();
        {
            let mut a = edited.glyph_mut("a").unwrap();
            a.info.note = "both".into();
            a.info.color = Some(ColorLabel::Index(0));
            a.info.production = Some("uni0061.alt".into());
        }
        let out = write(&edited).unwrap();
        for ufo in ["Duo-Light.ufo", "Duo-Bold.ufo"] {
            let a = String::from_utf8(out.ufos[ufo]["glyphs/a.glif"].clone()).unwrap();
            assert!(a.contains("<note>\nboth\n</note>") && a.contains("<string>0.85,0.26,0.06,1</string>"), "{ufo}: {a}");
            assert!(String::from_utf8_lossy(&out.ufos[ufo]["lib.plist"]).contains("<string>uni0061.alt</string>"), "{ufo}");
        }
    }

    #[test]
    fn a_new_designspace_is_written_in_designspacelib_layout() {
        let mut font = glyphcraft_model::Font::new("Fresh");
        font.axes.edit().push(glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        let mut bold = font.masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![700.0]);
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        Arc::make_mut(&mut font.masters).push(bold);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for n in names {
            let mut g = font.glyph_mut(&n).unwrap();
            let mut l = g.layers[0].clone();
            l.id = "m02".into();
            l.master = "m02".into();
            g.layers.push(l);
        }
        let out = write(&font).unwrap();
        assert_eq!(
            out.document,
            "<?xml version='1.0' encoding='UTF-8'?>
<designspace format=\"5.0\">
  <axes>
    <axis tag=\"wght\" name=\"Weight\" minimum=\"400\" maximum=\"700\" default=\"400\"/>
  </axes>
  <sources>
    <source filename=\"Fresh-Regular.ufo\" name=\"m01\" familyname=\"Fresh\" stylename=\"Regular\">
      <location>
        <dimension name=\"Weight\" xvalue=\"400\"/>
      </location>
    </source>
    <source filename=\"Fresh-Bold.ufo\" name=\"m02\" familyname=\"Fresh\" stylename=\"Bold\">
      <location>
        <dimension name=\"Weight\" xvalue=\"700\"/>
      </location>
    </source>
  </sources>
</designspace>
"
        );
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(back.masters.len(), 2);
        assert_eq!(back.glyphs.len(), font.glyphs.len());
        assert_eq!(write(&back).unwrap().ufos, out.ufos);
    }

    #[test]
    fn broken_designspaces_are_errors() {
        let (doc, ufos) = two_masters();
        assert!(read("<nope/>", &ufos).is_err());
        assert!(read("<designspace/>", &ufos).is_err());
        assert!(read(&doc.replace("Duo-Bold.ufo", "Missing.ufo"), &ufos).is_err());
        assert!(read(&doc.replace("xvalue=\"0\"", "xvalue=\"zero\""), &ufos).is_err());
        assert!(read(&doc.replace(" filename=\"Duo-Bold.ufo\"", ""), &ufos).is_err());
    }

    /// The document's own fields as a font: a stand-in master for each source, no glyphs.
    fn document_font(text: &str) -> (Font, HashMap<String, String>) {
        let doc = xml::parse(text).unwrap();
        let root = &doc.root;
        let axes = read_axes(root).unwrap();
        let labels = read_labels(root, &axes).unwrap();
        let elements = source_elements(root);
        let mut font = Font::new("Stand-in");
        let mut file_of = HashMap::new();
        let mut masters = Vec::new();
        let mut locations: Vec<Vec<f64>> = Vec::new();
        for (el, id) in elements.iter().zip(source_ids(&elements)) {
            let location = read_location(el, &axes, &labels).unwrap();
            file_of.insert(id.clone(), el.attr("filename").unwrap_or("").to_string());
            let mut master =
                Master { id, name: el.attr("stylename").unwrap_or("").into(), location: PerAxis::as_read(location.clone()), ..Default::default() };
            if let Some(layer) = el.attr("layer") {
                ds(&mut master.extra, "layer", Value::String(layer.into()));
            }
            masters.push(master);
            locations.push(location);
        }
        // As the reader keeps it, so that no default moves.
        let places: Vec<Option<&[f64]>> =
            elements.iter().zip(&locations).map(|(el, location)| el.attr("layer").is_none().then_some(location.as_slice())).collect();
        let default = masters.get(default_place(&places, &axes)).map(|m: &Master| m.id.clone()).unwrap_or_default();
        ds(Arc::make_mut(&mut font.extra), DEFAULT_SOURCE, Value::String(default.into()));
        let model_axes = model_axes(root).unwrap();
        let refs: Vec<&[f64]> = locations.iter().map(Vec::as_slice).collect();
        if let Some(v) = doc_mappings(root, &model_axes, &refs).unwrap() {
            Arc::make_mut(&mut font.info).params.0.push(Param::new(AXIS_MAPPINGS, v));
        }
        let ctx = instances::Ctx { family: &font.family_name, axes: &axes, labels: &labels, unit: &indent_unit(root) };
        font.instances = Arc::new(read_instances(root, &ctx).unwrap());
        font.axes = model_axes.into();
        font.masters = Arc::new(masters);
        Arc::make_mut(&mut font.info).user_data = font_user_data(root).unwrap();
        Arc::make_mut(&mut font.info).location_labels = location_labels::read(root, &axes).unwrap();
        if let Some(v) = axes::read_cross_mappings(root, &font.axes).unwrap() {
            Arc::make_mut(&mut font.info).user_data.0.insert(CROSS_AXIS_MAPPINGS, v);
        }
        (font, file_of)
    }

    fn patched(font: &Font, text: &str, file_of: &HashMap<String, String>) -> String {
        let file_of: HashMap<&str, String> = file_of.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        patch_document(font, text, &file_of, &DocLayers { rules: &rules::Rules::default(), braces: &[] }).unwrap()
    }

    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../xtask/src/suites.rs"));

    #[test]
    fn an_axis_is_renamed_or_taken_out_of_a_document() {
        let text = r#"<?xml version='1.0' encoding='UTF-8'?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="400" maximum="700" default="400"/>
    <axis tag="wdth" name="Width" minimum="75" maximum="100" default="100"/>
  </axes>
  <rules>
    <rule name="narrow">
      <conditionset>
        <condition name="Width" maximum="90"/>
      </conditionset>
      <conditionset>
        <condition name="Weight" minimum="600"/>
        <condition name="Width" maximum="95"/>
      </conditionset>
      <sub name="Width" with="b"/>
    </rule>
  </rules>
  <sources>
    <source filename="A.ufo" name="Width">
      <location>
        <dimension name="Weight" xvalue="400"/>
        <dimension name="Width" xvalue="75"/>
      </location>
    </source>
  </sources>
  <variable-fonts>
    <variable-font name="Trial">
      <axis-subsets>
        <axis-subset name="Width"/>
      </axis-subsets>
    </variable-font>
  </variable-fonts>
</designspace>
"#;
        // The glyph and the source of that name keep theirs.
        let mut renamed = text.to_string();
        for element in ["axis tag=\"wdth\"", "condition", "dimension", "axis-subset"] {
            renamed = renamed.replace(&format!("<{element} name=\"Width\""), &format!("<{element} name=\"Reach\""));
        }
        assert_eq!(rename_axis(text, "Width", "Reach").as_deref(), Some(renamed.as_str()));
        assert_eq!(rename_axis(text, "Slant", "Reach"), None);
        assert_eq!(rename_axis("<designspace", "Width", "Reach"), None);

        let out = remove_axis(text, "Width").unwrap();
        let root = xml::parse(&out).unwrap().root;
        let rule = root.child("rules").unwrap().child("rule").unwrap();
        let sets: Vec<_> = rule.elements().filter(|e| e.name() == "conditionset").collect();
        assert_eq!(sets.len(), 1, "the set about the width alone goes: {out}");
        assert_eq!(sets[0].elements().filter_map(|e| e.attr("name")).collect::<Vec<_>>(), ["Weight"]);
        assert!(!out.contains("<axis-subset ") && !out.contains("xvalue=\"75\"") && !out.contains("tag=\"wdth\""), "{out}");
        assert!(out.contains("<sub name=\"Width\"") && out.contains("name=\"Width\">"), "{out}");
        assert_eq!(remove_axis(&out, "Width"), None);
    }

    #[test]
    fn the_bounds_of_rules_move_on_one_axis() {
        let text = r#"<?xml version='1.0' encoding='UTF-8'?>
<designspace format="5.0">
  <rules>
    <rule name="heavy">
      <condition name="Weight" minimum="700"/>
      <conditionset>
        <condition name="Weight" minimum="600" maximum="650.5"/>
        <condition name="Width" minimum="600" maximum="700"/>
      </conditionset>
      <conditionset>
        <condition name="Weight" minimum="much"/>
      </conditionset>
      <sub name="Weight" with="b"/>
    </rule>
  </rules>
  <sources>
    <source filename="A.ufo">
      <location>
        <dimension name="Weight" xvalue="600"/>
      </location>
    </source>
  </sources>
</designspace>
"#;
        let fine = |v: f64| -> std::result::Result<f64, String> { Ok(v * 2.0) };
        let doubled = text
            .replace(r#"name="Weight" minimum="700""#, r#"name="Weight" minimum="1400""#)
            .replace(r#"name="Weight" minimum="600" maximum="650.5""#, r#"name="Weight" minimum="1200" maximum="1301""#);
        assert_eq!(move_rules(text, "Weight", false, fine), Ok(Some(doubled)));

        // Turned round, each range keeps its two ends in order.
        let turned = move_rules(text, "Weight", true, |v| Ok::<f64, String>(1000.0 - v)).unwrap().unwrap();
        let root = xml::parse(&turned).unwrap().root;
        let rules = rules::read_rules(&root).unwrap_err().to_string();
        assert!(rules.contains("much"), "the bound that is no number stays as written: {rules}");
        assert!(turned.contains(r#"<condition name="Weight" maximum="300"/>"#), "{turned}");
        assert!(turned.contains(r#"minimum="349.5""#) && turned.contains(r#"maximum="400""#), "{turned}");
        assert!(turned.contains(r#"<condition name="Width" minimum="600" maximum="700"/>"#), "{turned}");

        assert_eq!(move_rules(text, "Slant", false, fine), Ok(None));
        assert_eq!(move_rules(text, "Weight", false, Ok::<f64, String>), Ok(None));
        assert_eq!(move_rules("<designspace", "Weight", false, fine), Ok(None));
        assert_eq!(move_rules(text, "Weight", false, |_| Err::<f64, _>("too far")), Err("too far"));
    }

    /// Every designspace document in the corpus, its UFOs or not: its axes, instances and variable
    /// fonts read, and written back unchanged.
    #[test]
    fn every_corpus_document_reads_and_comes_back() {
        let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        let mut stack = vec![corpus.clone()];
        let (mut checked, mut labelled, mut mapped, mut libs) = (0, 0, 0, 0);
        while let Some(d) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else { continue };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && !p.ends_with(".git") && !p.file_name().is_some_and(is_suite) {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "designspace") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    let (font, file_of) = document_font(&text);
                    assert_eq!(patched(&font, &text, &file_of), text, "{}", p.display());
                    checked += 1;
                    labelled += usize::from(font.axes.iter().any(|a| !a.labels.is_empty() || !a.label_names.is_empty()));
                    mapped += usize::from(font.info.params.get(AXIS_MAPPINGS).is_some());
                    libs += usize::from(font.instances.iter().any(|i| !i.user_data.is_empty()));
                }
            }
        }
        if checked > 0 {
            assert!(checked >= 100 && labelled > 0 && mapped > 0 && libs > 0, "{checked} {labelled} {mapped} {libs}");
        }
    }

    /// [`two_masters`] with a richer document: localised axis names, STAT labels, a discrete
    /// hidden axis, instances with attributes and libs, and a variable font.
    fn rich() -> (String, BTreeMap<String, Files>) {
        let (_, ufos) = two_masters();
        let doc = "<?xml version='1.0' encoding='UTF-8'?>
<designspace format=\"5.0\">
  <axes>
    <axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\">
      <labelname xml:lang=\"de\">Gewicht</labelname>
      <labelname xml:lang=\"fr\">Graisse</labelname>
      <map input=\"300\" output=\"0\"/>
      <map input=\"700\" output=\"1000\"/>
      <labels ordering=\"1\">
        <label uservalue=\"300\" name=\"Light\" elidable=\"true\"/>
        <label uservalue=\"700\" userminimum=\"600\" usermaximum=\"700\" name=\"Bold\" linkeduservalue=\"300\">
          <labelname xml:lang=\"de\">Fett</labelname>
        </label>
      </labels>
    </axis>
    <axis tag=\"ital\" name=\"Italic\" values=\"0 1\" default=\"0\" hidden=\"1\"/>
  </axes>
  <sources>
    <source filename=\"Duo-Light.ufo\" name=\"light\" familyname=\"Duo\" stylename=\"Light\">
      <location>
        <dimension name=\"Weight\" xvalue=\"0\"/>
      </location>
    </source>
    <source filename=\"Duo-Bold.ufo\" name=\"bold\" familyname=\"Duo\" stylename=\"Bold\">
      <location>
        <dimension name=\"Weight\" uservalue=\"700\"/>
      </location>
    </source>
  </sources>
  <variable-fonts>
    <variable-font name=\"Upright\" filename=\"DuoVF\">
      <axis-subsets>
        <axis-subset name=\"Weight\"/>
      </axis-subsets>
    </variable-font>
  </variable-fonts>
  <instances>
    <instance name=\"Duo Medium\" familyname=\"Duo\" stylename=\"Medium\" filename=\"instances/Duo-Medium.ufo\" postscriptfontname=\"Duo-Medium\" stylemapfamilyname=\"Duo Medium\" stylemapstylename=\"regular\">
      <location>
        <dimension name=\"Weight\" xvalue=\"500\"/>
      </location>
      <lib>
        <dict>
          <key>com.example.note</key>
          <string>kept</string>
          <key>com.schriftgestaltung.customParameters</key>
          <array>
            <array>
              <string>Remove Glyphs</string>
              <array>
                <string>b</string>
              </array>
            </array>
          </array>
          <key>com.schriftgestaltung.export</key>
          <false/>
        </dict>
      </lib>
    </instance>
    <instance familyname=\"Other\" stylename=\"Bold\" stylemapfamilyname=\"Other\" stylemapstylename=\"bold\">
      <location>
        <dimension name=\"Weight\" uservalue=\"700\"/>
      </location>
    </instance>
  </instances>
</designspace>
";
        (doc.to_string(), ufos)
    }

    /// An instance with its properties, parameters and user data in key order: the lib holds
    /// them sorted, and the attributes' values come after the lib's.
    fn sorted(i: &Instance) -> Instance {
        let mut i = i.clone();
        i.properties.0.sort_by(|a, b| a.key.cmp(&b.key));
        i.params.0.sort_by(|a, b| a.name.cmp(&b.name));
        i.user_data.0.entries.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        i.interpolation.sort_by(|a, b| a.0.cmp(&b.0));
        i
    }

    /// What the document part of a font holds: axes, axis maps, origin and instances.
    #[allow(clippy::type_complexity)]
    fn fields(f: &Font) -> (Vec<glyphcraft_model::Axis>, Vec<Option<Vec<(f64, f64)>>>, Option<Value>, Vec<Instance>) {
        let maps = f.axes.iter().map(|a| glyphcraft_model::axes::mapping_parameter(f, &a.tag)).collect();
        (f.axes.to_vec(), maps, f.info.params.get(ORIGIN).cloned(), f.instances.iter().map(sorted).collect())
    }

    #[test]
    fn axes_and_instances_are_model_fields() {
        use glyphcraft_model::{AxisLabel, AxisRange, LangName, PropertyValue, StyleClass};
        let (doc, ufos) = rich();
        let font = read(&doc, &ufos).unwrap();
        let (w, i) = (&font.axes[0], &font.axes[1]);
        assert_eq!(w.range, Some(AxisRange { minimum: 300.0, default: 300.0, maximum: 700.0 }));
        assert_eq!(
            w.label_names,
            [LangName { language: "de".into(), name: "Gewicht".into() }, LangName { language: "fr".into(), name: "Graisse".into() }]
        );
        assert_eq!(w.ordering, Some(1));
        assert_eq!(
            w.labels[1],
            AxisLabel {
                name: "Bold".into(),
                user_value: 700.0,
                user_minimum: Some(600.0),
                user_maximum: Some(700.0),
                linked_user_value: Some(300.0),
                names: vec![LangName { language: "de".into(), name: "Fett".into() }],
                ..Default::default()
            }
        );
        assert!(w.labels[0].elidable);
        assert_eq!((i.values.as_slice(), i.hidden, i.range.map(|r| r.default)), ([0.0, 1.0].as_slice(), true, Some(0.0)));
        // The map is the `Axis Mappings` parameter, with every axis.
        assert_eq!(glyphcraft_model::axes::mapping_parameter(&font, "wght").unwrap(), [(300.0, 0.0), (700.0, 1000.0)]);
        assert_eq!(glyphcraft_model::axes::mapping_parameter(&font, "ital").unwrap(), [(0.0, 0.0), (1.0, 1.0)]);
        // Instances: attributes, lib keys, user data, derived classes.
        let (medium, bold, vf) = (&font.instances[0], &font.instances[1], &font.instances[2]);
        assert_eq!((medium.name.as_str(), medium.exports, &*medium.location.in_order(&font.axes)), ("Medium", false, [500.0, 0.0].as_slice()));
        assert_eq!(medium.params.0.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Remove Glyphs", "UFO Filename"]);
        assert_eq!(medium.properties.get("postscriptFontName").map(|p| p.value.clone()), Some(PropertyValue::Single("Duo-Medium".into())));
        assert!(medium.properties.get("familyNames").is_none(), "the font's family name is not repeated");
        assert_eq!(medium.user_data.get("com.example.note").and_then(Value::as_str), Some("kept"));
        assert_eq!((medium.weight_class.clone(), medium.link_style.clone()), (Some(StyleClass::Number(500.0)), None));
        assert_eq!(bold.properties.get("familyNames").and_then(|p| p.default_value()), Some("Other"));
        assert_eq!((bold.is_bold, bold.is_italic, bold.link_style.clone()), (true, false, None));
        assert_eq!((&*bold.location.in_order(&font.axes), bold.weight_class.clone()), ([1000.0, 0.0].as_slice(), Some(StyleClass::Number(700.0))));
        assert_eq!((vf.name.as_str(), vf.kind.as_deref()), ("Upright", Some("variable")));
        assert_eq!(vf.params.get("fileName").and_then(Value::as_str), Some("DuoVF"), "not the default, Duo-UprightVF");
        assert_eq!(write(&font).unwrap().document, doc);
    }

    /// A font without a `Variable Font Origin` parameter comes back with one where other compilers would take another
    /// master than its default source by the names, which the loss report says.
    #[test]
    fn a_default_master_the_reader_names_is_reported() {
        let font = |names: [&str; 2]| {
            let mut f = glyphcraft_model::Font::new("Duo");
            f.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
            let masters = Arc::make_mut(&mut f.masters);
            masters.push(Master { id: "m02".into(), ..masters[0].clone() });
            for (m, (name, at)) in masters.iter_mut().zip(names.into_iter().zip([300.0, 400.0])) {
                m.name = name.into();
                m.location = PerAxis::as_read(vec![at]);
            }
            for i in 0..f.glyphs.len() {
                f.glyphs.get_mut_at(i).unwrap().layers.push(glyphcraft_model::Layer::new("m02", 500.0));
            }
            f.source.format = SourceFormat::Designspace;
            f
        };
        let line = |name: &str| format!("the default master `{name}` (comes back as `{ORIGIN}`)");
        for (names, named) in [(["Light", "Regular"], true), (["Regular", "Bold"], false), (["Light", "Bold"], false)] {
            let f = font(names);
            let out = write(&f).unwrap();
            let back = read(&out.document, &out.ufos).unwrap();
            assert_eq!(back.info.params.get(ORIGIN).is_some(), named, "{names:?}: {}", out.document);
            assert_eq!(info_losses(&f).contains(&line(names[0])), named, "{names:?}: {:?}", info_losses(&f));
            assert!(!info_losses(&back).iter().any(|l| l.contains(ORIGIN)), "{names:?}: it comes back from then on");
        }
    }

    #[test]
    fn edits_to_axes_and_instances_are_written_and_read_back() {
        use glyphcraft_model::{AxisLabel, LangName, StyleClass};
        let (doc, ufos) = rich();
        let mut font = read(&doc, &ufos).unwrap();
        {
            let mut axes = font.axes.edit();
            axes[0].label_names.remove(1);
            axes[0].labels.push(AxisLabel { name: "Medium".into(), user_value: 500.0, ..Default::default() });
            axes[0].range.as_mut().unwrap().maximum = 800.0;
            axes[1].range.as_mut().unwrap().default = 1.0;
            axes[1].label_names.push(LangName { language: "de".into(), name: "Kursiv".into() });
        }
        {
            let info = Arc::make_mut(&mut font.info);
            let mut map = info.params.get(AXIS_MAPPINGS).unwrap().clone();
            if let Value::Dict(d) = &mut map
                && let Some(Value::Dict(w)) = d.get_mut("wght")
            {
                w.insert("500", glyphcraft_model::axes::number_value(400.0).unwrap());
            }
            info.params.set(AXIS_MAPPINGS, map);
        }
        {
            let list = Arc::make_mut(&mut font.instances);
            let m = &mut list[0];
            m.name = "Book".into();
            m.exports = true;
            m.manual_interpolation = true;
            m.interpolation = vec![("light".into(), 0.5), ("bold".into(), 0.5)];
            m.params.0.retain(|p| p.name != "UFO Filename");
            m.user_data.0.insert("com.example.more", Value::Bool(true));
            m.location = PerAxis::as_read(vec![600.0, 0.0]);
            let b = &mut list[1];
            b.is_italic = true;
            b.link_style = Some("Light".into());
            b.weight_class = Some(StyleClass::Name("Bold".into()));
            list[2].params.set("fileName", Value::String("Other-VF".into()));
            let mut extra = list[0].clone();
            extra.name = "Black".into();
            extra.location = PerAxis::as_read(vec![1000.0, 1.0]);
            // Instances come before variable fonts in the document.
            list.insert(2, extra);
        }
        let out = write(&font).unwrap();
        for expected in [
            "<labels ordering=\"1\">",
            "<label uservalue=\"500\" name=\"Medium\"/>",
            "<map input=\"500\" output=\"400\"/>",
            "maximum=\"800\"",
            "values=\"0 1\" default=\"1\"",
            "<labelname xml:lang=\"de\">Kursiv</labelname>",
            "name=\"Duo Book\"",
            "filename=\"instance_ufos/Duo-Book.ufo\"",
            "stylemapfamilyname=\"Other Light\" stylemapstylename=\"bold italic\"",
            "filename=\"Other-VF\"",
            "<key>com.schriftgestaltung.intanceInterpolations</key>",
        ] {
            assert!(out.document.contains(expected), "{expected} in {}", out.document);
        }
        assert!(!out.document.contains("Graisse") && !out.document.contains("com.schriftgestaltung.export"), "{}", out.document);
        assert!(out.document.contains("<!--") || !doc.contains("<!--"));
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(fields(&back), fields(&font));
        // Unchanged parts keep their text: the first axis's map elements and labels are rewritten
        // only where they changed.
        assert!(out.document.contains("<label uservalue=\"300\" name=\"Light\" elidable=\"true\"/>"));
    }

    #[test]
    fn a_new_document_holds_the_instance_fields() {
        use glyphcraft_model::{Localized, Property, PropertyValue, StyleClass};
        let (doc, ufos) = rich();
        let mut font = read(&doc, &ufos).unwrap();
        // Drop the kept document: written as new, from the model.
        Arc::make_mut(&mut font.extra).remove(Family::Designspace, "document");
        {
            let list = Arc::make_mut(&mut font.instances);
            let m = &mut list[0];
            m.weight_class = Some(StyleClass::Name("SemiBold".into()));
            m.width_class = Some(StyleClass::Number(3.0));
            m.manual_interpolation = true;
            m.interpolation = vec![("light".into(), 0.25)];
            m.properties.0.push(Property {
                key: "designers".into(),
                value: PropertyValue::Localized(vec![Localized { language: "dflt".into(), value: "A. Designer".into(), extra: Extra::new() }]),
                extra: Extra::new(),
            });
            m.params.0.push(Param::new("fileName", Value::String("Medium-File".into())));
            m.params.remove("UFO Filename");
            list[1].link_style = Some("Light".into());
            list[2].params.0.push(Param::new("Export STAT Table", Value::Bool(false)));
        }
        let out = write(&font).unwrap();
        assert!(out.document.contains("filename=\"Medium-File.ufo\""), "{}", out.document);
        assert!(out.document.contains("<variable-fonts>\n    <variable-font name=\"Upright\" filename=\"DuoVF\">"), "{}", out.document);
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(back.instances.iter().map(sorted).collect::<Vec<_>>(), font.instances.iter().map(sorted).collect::<Vec<_>>());
        let ranges = |f: &Font| (0..f.axes.len()).map(|i| glyphcraft_model::axes::range(f, i)).collect::<Vec<_>>();
        assert_eq!(ranges(&back), ranges(&font));
        assert_eq!(glyphcraft_model::axes::mapping_parameter(&back, "wght"), glyphcraft_model::axes::mapping_parameter(&font, "wght"));
    }

    /// The file name of a variable font is read without folder and ending, comes back as it was, and keeps both under
    /// another name.
    #[test]
    fn a_variable_font_s_file_name_is_read_without_its_folder_and_ending() {
        let (doc, ufos) = rich();
        for (filename, name, renamed) in [
            ("DuoVF.ttf", "DuoVF", "Other.ttf"),
            ("out/DuoVF.{ext}", "DuoVF", "out/Other.{ext}"),
            // The name it has without one, with an ending: stated all the same.
            ("Duo-UprightVF.ttf", "Duo-UprightVF", "Other.ttf"),
            ("Duo1.5VF", "Duo1.5VF", "Other"),
        ] {
            let doc = doc.replace("filename=\"DuoVF\"", &format!("filename=\"{filename}\""));
            let mut font = read(&doc, &ufos).unwrap();
            assert_eq!(font.instances[2].params.get("fileName").and_then(Value::as_str), Some(name), "{filename}");
            assert_eq!(write(&font).unwrap().document, doc, "{filename}");
            Arc::make_mut(&mut font.instances)[2].params.set("Export STAT Table", Value::Bool(false));
            let out = write(&font).unwrap().document;
            assert!(out.contains(&format!("filename=\"{filename}\"")), "{out}");
            Arc::make_mut(&mut font.instances)[2].params.set("fileName", Value::String("Other".into()));
            let out = write(&font).unwrap().document;
            assert!(out.contains(&format!("filename=\"{renamed}\"")), "{out}");
        }
    }

    #[test]
    fn numbers_are_written_as_designspacelib_writes_them() {
        assert_eq!(int_or_float(400.0), "400");
        assert_eq!(int_or_float(0.5), "0.5");
        assert_eq!(int_or_float(-12.25), "-12.25");
        assert_eq!(int_or_float(1.0 / 3.0), "0.333333");
    }

    #[test]
    fn a_user_location_outside_the_map_goes_on_from_its_end() {
        // As designspaceLib's `map_forward` does: 800 is 100 beyond the 700 that is 1000.
        let (doc, ufos) = two_masters();
        let font = read(&doc.replace("uservalue=\"700\"", "uservalue=\"800\""), &ufos).unwrap();
        assert_eq!(*font.masters[1].location.in_order(&font.axes), [1100.0]);
        let font = read(&doc.replace("uservalue=\"700\"", "uservalue=\"400\""), &ufos).unwrap();
        assert_eq!(*font.masters[1].location.in_order(&font.axes), [250.0]);
    }

    #[test]
    fn maps_are_piecewise_linear() {
        let axis =
            AxisInfo { name: "Weight".into(), tag: "wght".into(), user_default: 100.0, map: vec![(700.0, 1000.0), (300.0, 0.0), (500.0, 500.0)] };
        assert_eq!(axis.to_design(400.0), 250.0);
        assert_eq!(axis.to_design(600.0), 750.0);
        // Outside the map a value keeps the nearest end's offset (piecewiseLinearMap).
        assert_eq!(axis.to_design(100.0), -200.0);
        assert_eq!(axis.to_design(900.0), 1200.0);
        assert_eq!(axis.design_default(), -200.0);
    }

    /// An axis added beside one with a map has none of its own: the map of the first is still saved whole.
    #[test]
    fn a_map_comes_back_beside_an_axis_without_one() {
        let mut f = duo();
        f.axes.edit().push(glyphcraft_model::Axis { name: "Italic".into(), tag: "ital".into(), ..Default::default() });
        let mut italic = f.masters[0].clone();
        italic.id = "m03".into();
        italic.name = "Italic".into();
        let masters = Arc::make_mut(&mut f.masters);
        masters.push(italic);
        for (master, at) in masters.iter_mut().zip([[80.0, 0.0], [150.0, 0.0], [80.0, 1.0]]) {
            master.location = PerAxis::as_read(at.to_vec());
        }
        let mut pairs = Dict::new();
        for (user, design) in [("400", 80.0), ("500", 100.0), ("700", 150.0)] {
            pairs.insert(user, glyphcraft_model::axes::number_value(design).unwrap());
        }
        let mut tags = Dict::new();
        tags.insert("wght", Value::Dict(pairs));
        Arc::make_mut(&mut f.info).params.0.push(Param::new(AXIS_MAPPINGS, Value::Dict(tags)));
        assert!(mappings_come_back(&f));
        let out = write(&f).unwrap();
        let back = read(&out.document, &out.ufos).unwrap();
        let map = |font: &Font| glyphcraft_model::axes::mapping_parameter(font, "wght");
        assert_eq!(map(&back), Some(vec![(400.0, 80.0), (500.0, 100.0), (700.0, 150.0)]));
        assert_eq!(map(&back), map(&f));
    }

    /// The user default of a source between two map points, written with six decimals, need not lead back to the
    /// source: the map then gets a point there, and only then.
    #[test]
    fn a_default_source_between_map_points_is_found_again() {
        let font = |map: &[(&str, f64)], at: f64| {
            let mut f = duo();
            let masters = Arc::make_mut(&mut f.masters);
            masters[0].location = PerAxis::as_read(vec![80.0]);
            masters[1].location = PerAxis::as_read(vec![at]);
            let mut pairs = Dict::new();
            for (user, design) in map {
                pairs.insert(*user, glyphcraft_model::axes::number_value(*design).unwrap());
            }
            let mut tags = Dict::new();
            tags.insert("wght", Value::Dict(pairs));
            let params = &mut Arc::make_mut(&mut f.info).params.0;
            params.push(Param::new(AXIS_MAPPINGS, Value::Dict(tags)));
            params.push(Param::new(ORIGIN, Value::String("m02".into())));
            f
        };
        let rising: &[(&str, f64)] = &[("400", 80.0), ("700", 150.0)];
        type Case<'a> = (&'a str, &'a [(&'a str, f64)], f64, Option<f64>);
        let cases: [Case<'_>; 5] = [
            ("between points, rounded", rising, 100.0, Some(485.714286)),
            ("on a point", rising, 150.0, None),
            ("between points, exact", &[("400", 80.0), ("700", 110.0)], 100.0, None),
            ("a falling map", &[("400", 150.0), ("700", 80.0)], 100.0, Some(614.285714)),
            ("beyond the points", rising, 60.0, None),
        ];
        let map_of = |text: &str| read_axes(&xml::parse(text).unwrap().root).unwrap().remove(0);
        for (what, map, at, point) in cases {
            let f = font(map, at);
            let out = write(&f).unwrap();
            let axis = map_of(&out.document);
            let mut wanted: Vec<(f64, f64)> = map.iter().map(|(u, d)| (u.parse().unwrap(), *d)).collect();
            wanted.extend(point.map(|user| (user, at)));
            wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(axis.map, wanted, "{what}");
            assert_eq!(axis.design_default(), at, "{what}: other tools compare exactly");
            let back = read(&out.document, &out.ufos).unwrap();
            assert_eq!(default_source(&back).unwrap().name, "Bold", "{what}");
            assert_eq!(map_of(&write(&back).unwrap().document).map, wanted, "{what}: saved again");
            assert!(mappings_come_back(&f), "{what}: the point loses nothing");
        }

        // A document without the point, as other tools and older saves leave it: the source is found all the same, and
        // an unedited save adds nothing.
        let out = write(&font(rising, 100.0)).unwrap();
        let bare: String = out.document.lines().filter(|l| !l.contains("input=\"485.714286\"")).map(|l| format!("{l}\n")).collect();
        assert_eq!(map_of(&bare).map.len(), 2);
        let mut back = read(&bare, &out.ufos).unwrap();
        assert_eq!(default_source(&back).unwrap().name, "Bold");
        assert_eq!(map_of(&write(&back).unwrap().document).map.len(), 2);

        // In an opened document the default moves to Regular, on a point, and from there to Bold, between two.
        let id = |f: &Font, name: &str| f.masters.iter().find(|m| m.name == name).unwrap().id.clone();
        let move_to = |back: &mut Font, name: &str| {
            let to = id(back, name);
            let params = &mut Arc::make_mut(&mut back.info).params;
            params.remove(ORIGIN);
            params.0.push(Param::new(ORIGIN, Value::String(to.as_str().into())));
            write(back).unwrap()
        };
        let regular = back.masters.iter().find(|m| m.name != "Bold").unwrap().name.clone();
        let out = move_to(&mut back, &regular);
        assert_eq!((map_of(&out.document).user_default, map_of(&out.document).map.len()), (400.0, 2));
        let mut back = read(&out.document, &out.ufos).unwrap();
        let out = move_to(&mut back, "Bold");
        assert_eq!(map_of(&out.document).map, [(400.0, 80.0), (485.714286, 100.0), (700.0, 150.0)]);
        assert_eq!(default_source(&read(&out.document, &out.ufos).unwrap()).unwrap().name, "Bold");
    }

    #[test]
    fn a_map_input_with_two_outputs_is_refused() {
        let doc = |second: u32| {
            format!(
                "<designspace format=\"5.0\"><axes><axis tag=\"wght\" name=\"Weight\" minimum=\"100\" default=\"400\" maximum=\"900\">\
                 <map input=\"900\" output=\"1000\"/><map input=\"400\" output=\"450\"/><map input=\"100\" output=\"100\"/>\
                 <map input=\"400\" output=\"{second}\"/></axis></axes></designspace>"
            )
        };
        let read = |text: String| read_axes(&xml::parse(&text).unwrap().root);
        let refused = read(doc(500)).err().unwrap().to_string();
        assert!(refused.contains("Weight") && refused.contains("400") && refused.contains("450") && refused.contains("500"), "{refused}");
        assert_eq!(read(doc(450)).unwrap().len(), 1, "the same point twice is one point");
    }

    // ── intermediate and alternate layers ─────────────────────────────────────────────────

    use glyphcraft_model::{AxisRule, Component, KernFirst, Layer, MasterKerning, PerAxis, Shape};

    /// [`Font::new`] with a weight axis from 400 to 1000 and a second master `m02` at 1000.
    fn duo() -> Font {
        let mut font = glyphcraft_model::Font::new("Duo");
        font.axes.edit().push(glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        let mut bold = font.masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![1000.0]);
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        Arc::make_mut(&mut font.masters).push(bold);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for n in names {
            let mut g = font.glyph_mut(&n).unwrap();
            let mut l = g.layers[0].clone();
            l.id = "m02".into();
            l.master = "m02".into();
            l.width += 50.0;
            g.layers.push(l);
        }
        font
    }

    fn other_layer(master: &str, id: &str, name: Option<&str>, width: f64) -> Layer {
        let mut l = Layer::new(master, width);
        l.id = id.into();
        l.info.name = name.map(str::to_string);
        l
    }

    fn text(files: &Files, path: &str) -> String {
        String::from_utf8(files.get(path).unwrap_or_else(|| panic!("{path}: {:?}", files.keys().collect::<Vec<_>>())).clone()).unwrap()
    }

    #[test]
    fn intermediate_layers_are_sparse_sources_and_come_back() {
        let mut font = duo();
        {
            let mut a = font.glyph_mut("a").unwrap();
            let mut l = other_layer("m01", "brace-a", Some("Apr 1 24"), 610.0);
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
            a.layers.push(l);
        }
        {
            let mut b = font.glyph_mut("b").unwrap();
            let mut l = other_layer("m01", "brace-b", None, 620.0);
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
            b.layers.push(l);
            let mut l = other_layer("m02", "brace-b2", None, 640.0);
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(800.0)]);
            b.layers.push(l);
        }
        let out = write(&font).unwrap();
        let doc = &out.document;
        let sparse = "<source filename=\"Duo-Regular.ufo\" name=\"m01 {550}\" layer=\"{550}\">\n      <location>\n        <dimension name=\"Weight\" xvalue=\"550\"/>";
        assert!(doc.contains(sparse), "{doc}");
        assert!(doc.contains("name=\"m02 {800}\" layer=\"{800}\""), "{doc}");
        // After its master's source.
        let (m01, s550, m02, s800) =
            (doc.find("name=\"m01\"").unwrap(), doc.find("m01 {550}").unwrap(), doc.find("name=\"m02\"").unwrap(), doc.find("m02 {800}").unwrap());
        assert!(m01 < s550 && s550 < m02 && m02 < s800, "{doc}");
        assert!(text(&out.ufos["Duo-Regular.ufo"], "layercontents.plist").contains("<string>{550}</string>"));

        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(back.masters.len(), 2, "no master for a sparse source");
        let layer = |f: &Font, g: &str, master: &str| {
            f.glyph(g).unwrap().layers.iter().find(|l| !l.is_master_layer() && l.master == master).cloned().unwrap()
        };
        assert_eq!(layer(&back, "a", "m01").info.attrs.coordinates, PerAxis::as_read(vec![Some(550.0)]));
        assert_eq!(layer(&back, "a", "m01").width, 610.0);
        assert_eq!(layer(&back, "b", "m02").info.attrs.coordinates, PerAxis::as_read(vec![Some(800.0)]));
        let again = write(&back).unwrap();
        assert_eq!(again.document, out.document);
        assert_eq!(again.ufos, out.ufos);

        // An edited location moves the layer and its source.
        let mut edited = back.clone();
        {
            let mut b = edited.glyph_mut("b").unwrap();
            let l = b.layers.iter_mut().find(|l| !l.is_master_layer() && l.master == "m02").unwrap();
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(850.0)]);
        }
        let out = write(&edited).unwrap();
        assert!(
            out.document.contains("name=\"m02 {850}\" layer=\"{850}\">\n      <location>\n        <dimension name=\"Weight\" xvalue=\"850\"/>"),
            "{}",
            out.document
        );
        assert!(!out.document.contains("{800}"), "{}", out.document);
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(layer(&back, "b", "m02").info.attrs.coordinates, PerAxis::as_read(vec![Some(850.0)]));
    }

    /// A layer source finds the UFO of its master however each of the two spells the name, and both keep their spelling.
    #[test]
    fn a_layer_source_may_spell_its_ufo_in_another_way() {
        let mut font = duo();
        {
            let mut a = font.glyph_mut("a").unwrap();
            let mut l = other_layer("m01", "brace-a", None, 610.0);
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
            a.layers.push(l);
        }
        let out = write(&font).unwrap();
        let main = "<source filename=\"Duo-Regular.ufo\" name=\"m01\"";
        let sparse = "<source filename=\"Duo-Regular.ufo\" name=\"m01 {550}\"";
        assert!(out.document.contains(main) && out.document.contains(sparse), "{}", out.document);
        for (main_file, layer_file) in
            [("Duo-Regular.ufo", "./Duo-Regular.ufo"), ("./Duo-Regular.ufo", "Duo-Regular.ufo"), ("m/./R.ufo", "./m/R.ufo")]
        {
            // As glyphsLib names a sparse source, and as a source of its own.
            for name in ["m01 {550}", "mid"] {
                let at = format!("{main_file} {layer_file} {name}");
                let document = out
                    .document
                    .replace(sparse, &format!("<source filename=\"{layer_file}\" name=\"{name}\""))
                    .replace(main, &format!("<source filename=\"{main_file}\" name=\"m01\""));
                let mut ufos = out.ufos.clone();
                let mut regular = ufos.remove("Duo-Regular.ufo").unwrap();
                regular.insert("data/com.example.note.txt".into(), b"kept".to_vec());
                ufos.insert(main_file.into(), regular);
                assert_eq!(ufo_paths(&document).unwrap(), [main_file, "Duo-Bold.ufo"], "{at}");

                let mut back = read(&document, &ufos).unwrap();
                let own = name == "mid";
                assert_eq!(back.masters.len(), if own { 3 } else { 2 }, "{at}");
                let again = write(&back).unwrap();
                assert_eq!(again.document, document, "{at}");
                assert_eq!(again.ufos, ufos, "{at}");

                // An edit goes into that UFO's layer.
                {
                    let mut a = back.glyph_mut("a").unwrap();
                    let l = a.layers.iter_mut().find(|l| if own { l.master == "mid" } else { !l.is_master_layer() }).unwrap();
                    assert_eq!(l.width, 610.0, "{at}");
                    l.width = 615.0;
                }
                let edited = write(&back).unwrap();
                assert_eq!(edited.document, document, "{at}");
                assert_eq!(edited.ufos.keys().collect::<Vec<_>>(), ufos.keys().collect::<Vec<_>>(), "{at}");
                let changed: Vec<&String> =
                    ufos[main_file].iter().filter(|(k, v)| edited.ufos[main_file].get(*k) != Some(*v)).map(|(k, _)| k).collect();
                assert!(matches!(changed[..], [one] if one.starts_with("glyphs.") && one.ends_with("/a.glif")), "{at}: {changed:?}");
                if own {
                    assert_eq!(keep_ufo_name(&mut back, "mid"), Some(format!("{main_file}/")), "{at}");
                }
            }
        }
        // Another folder or another case is another UFO.
        for other in ["../Duo-Regular.ufo", "m/Duo-Regular.ufo", "duo-regular.ufo"] {
            let document = out.document.replace(sparse, &format!("<source filename=\"{other}\" name=\"mid\""));
            assert_eq!(ufo_paths(&document).unwrap().len(), 3, "{other}");
            assert!(read(&document, &out.ufos).is_err(), "{other}");
        }
    }

    /// Where two sources have a UFO of their own under two spellings, a layer source is of the one it spells alike.
    #[test]
    fn a_layer_source_goes_with_the_source_that_spells_the_ufo_alike() {
        let (doc, ufos) = two_masters();
        let mut light = duo();
        light.glyph_mut("a").unwrap().layers.push(other_layer("m02", "extra", Some("Extra"), 640.0));
        let layered = ufo::write_one(&light, "m02").unwrap();
        let sources = "    <source filename=\"Duo-Light.ufo\" name=\"mid\" layer=\"Extra\">
      <location>
        <dimension name=\"Weight\" xvalue=\"500\"/>
      </location>
    </source>
  </sources>";
        let doc = doc.replace("Duo-Bold.ufo", "./Duo-Light.ufo").replace("  </sources>", sources);
        for spelled in ["Duo-Light.ufo", "./Duo-Light.ufo"] {
            let doc = doc.replace("\"Duo-Light.ufo\" name=\"mid\"", &format!("\"{spelled}\" name=\"mid\""));
            let mut ufos = BTreeMap::from([
                ("Duo-Light.ufo".to_string(), ufos["Duo-Light.ufo"].clone()),
                ("./Duo-Light.ufo".to_string(), ufos["Duo-Bold.ufo"].clone()),
            ]);
            ufos.insert(spelled.to_string(), layered.clone());
            let font = read(&doc, &ufos).unwrap();
            let mid = font.glyph("a").unwrap().layers.iter().find(|l| l.master == "mid").unwrap();
            assert_eq!(mid.width, 640.0, "{spelled}");
            assert_eq!(ufo_of(&font, font.master("mid").unwrap()), Some(spelled));
            assert_eq!(write(&font).unwrap().ufos.len(), 2, "{spelled}");
        }
    }

    /// `a` has an alternate layer in the first master; `b` is a composite of `a`; `a` kerns with
    /// `v`.
    fn alternates() -> Font {
        let mut font = duo();
        {
            let mut a = font.glyph_mut("a").unwrap();
            let mut l = other_layer("m01", "alt-a", Some("a [600]"), 700.0);
            l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
            l.shapes.push(Shape::Path(glyphcraft_model::Path::rect(0.0, 0.0, 10.0, 10.0)));
            a.layers.push(l);
        }
        {
            let mut b = font.glyph_mut("b").unwrap();
            for l in &mut b.layers {
                l.shapes.push(Shape::Component(Component::new("a", 0.0, 0.0)));
            }
        }
        let pairs = vec![KernFirst { first: "a".into(), seconds: vec![("v".into(), -20.0)] }];
        Arc::make_mut(&mut font.kerning).ltr.0.push(MasterKerning { master: "m01".into(), firsts: pairs });
        font
    }

    #[test]
    fn alternate_layers_are_glyphs_and_rules_and_come_back() {
        let font = alternates();
        let out = write(&font).unwrap();
        let doc = &out.document;
        let rules = "  <rules>\n    <rule name=\"BRACKET.Weight_600_1000\">\n      <conditionset>\n        \
                     <condition name=\"Weight\" minimum=\"600\" maximum=\"1000\"/>\n      </conditionset>\n      \
                     <sub name=\"b\" with=\"b.BRACKET.varAlt01\"/>\n      <sub name=\"a\" with=\"a.BRACKET.varAlt01\"/>\n    </rule>\n  </rules>\n  <sources>";
        assert!(doc.contains(rules), "{doc}");
        let (light, bold) = (&out.ufos["Duo-Regular.ufo"], &out.ufos["Duo-Bold.ufo"]);
        // The alternate layer in the first master, the master layer standing in in the second.
        let a1 = text(light, "glyphs/a.B_R_A_C_K_E_T_.varA_lt01.glif");
        assert!(a1.contains("<advance width=\"700\"/>") && a1.contains("<string>a [600]</string>"), "{a1}");
        assert!(!a1.contains("<unicode"), "{a1}");
        let a2 = text(bold, "glyphs/a.B_R_A_C_K_E_T_.varA_lt01.glif");
        assert!(a2.contains("<advance width=\"650\"/>") && a2.contains("<string></string>"), "{a2}");
        // The composite switches too, to a copy pointing at the bracket glyph.
        let b1 = text(light, "glyphs/b.B_R_A_C_K_E_T_.varA_lt01.glif");
        assert!(b1.contains("<component base=\"a.BRACKET.varAlt01\"/>") && b1.contains("<string></string>"), "{b1}");
        // Kerning goes to the bracket glyph; the glyph order leaves it out.
        let kerning = text(light, "kerning.plist");
        assert!(kerning.contains("<key>a.BRACKET.varAlt01</key>\n    <dict>\n      <key>v</key>"), "{kerning}");
        let lib = text(light, "lib.plist");
        assert!(lib.contains("<key>public.glyphOrder</key>") && !lib.contains("<string>a.BRACKET.varAlt01</string>"), "{lib}");

        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(back.glyphs.len(), font.glyphs.len(), "no bracket glyphs");
        let a = back.glyph("a").unwrap();
        let alt: Vec<&Layer> = a.layers.iter().filter(|l| !l.info.attrs.axis_rules.is_empty()).collect();
        assert_eq!(alt.len(), 1);
        assert_eq!((alt[0].master.as_str(), alt[0].info.name.as_deref(), alt[0].width), ("m01", Some("a [600]"), 700.0));
        assert_eq!(alt[0].info.attrs.axis_rules, PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]));
        assert!(alt[0].info.user_data.is_empty(), "the original name is no user data");
        assert!(back.glyph("b").unwrap().layers.iter().all(|l| l.info.attrs.axis_rules.is_empty()), "the composite's copies go");
        assert_eq!(back.kerning.ltr.pair_count(), 1, "the bracket glyph's kerning goes");
        let again = write(&back).unwrap();
        assert_eq!(again.document, out.document);
        assert_eq!(again.ufos, out.ufos);

        // An edited rule is written.
        let mut edited = back.clone();
        {
            let mut a = edited.glyph_mut("a").unwrap();
            let l = a.layers.iter_mut().find(|l| !l.info.attrs.axis_rules.is_empty()).unwrap();
            l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(700.0), max: Some(900.0) }]);
        }
        let out = write(&edited).unwrap();
        assert!(out.document.contains("<rule name=\"BRACKET.Weight_700_900\">"), "{}", out.document);
        assert!(!out.document.contains("Weight_600_1000"), "{}", out.document);
        let back = read(&out.document, &out.ufos).unwrap();
        let rules: Vec<Vec<AxisRule>> = back
            .glyph("a")
            .unwrap()
            .layers
            .iter()
            .map(|l| l.info.attrs.axis_rules.values().copied().collect())
            .filter(|r: &Vec<_>| !r.is_empty())
            .collect();
        assert_eq!(rules, [vec![AxisRule { min: Some(700.0), max: Some(900.0) }]]);
    }

    #[test]
    fn overlapping_alternate_layers_come_back_with_their_rules() {
        // `[300]` and `[600]`: the second takes over above 600, so the first one's rule names its
        // bracket glyph only up to 600.
        let mut font = alternates();
        {
            let mut a = font.glyph_mut("a").unwrap();
            let mut l = other_layer("m01", "alt-a2", Some("a [500]"), 710.0);
            l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(500.0), max: None }]);
            let at = a.layers.iter().position(|l| l.id == "alt-a").unwrap();
            a.layers.insert(at, l);
        }
        let out = write(&font).unwrap();
        assert!(out.document.contains("BRACKET.Weight_500_600") && out.document.contains("BRACKET.Weight_600_1000"), "{}", out.document);
        let back = read(&out.document, &out.ufos).unwrap();
        let rules: Vec<(Option<String>, Vec<AxisRule>)> = back
            .glyph("a")
            .unwrap()
            .layers
            .iter()
            .filter(|l| !l.info.attrs.axis_rules.is_empty())
            .map(|l| (l.info.name.clone(), l.info.attrs.axis_rules.values().copied().collect()))
            .collect();
        assert_eq!(
            rules,
            [
                (Some("a [500]".into()), vec![AxisRule { min: Some(500.0), max: None }]),
                (Some("a [600]".into()), vec![AxisRule { min: Some(600.0), max: None }])
            ]
        );
        assert!(info_losses(&font).iter().all(|l| !l.starts_with("the rules of alternate layers")), "{:?}", info_losses(&font));
    }

    #[test]
    fn the_feature_parameter_sets_the_rules_feature() {
        for (feature, expect) in [("rclt", "<rules processing=\"last\">"), ("calt", "<string>calt</string>")] {
            let mut font = alternates();
            Arc::make_mut(&mut font.info).params.0.push(Param::new(rules::FEATURE_PARAM, Value::String(feature.into())));
            let out = write(&font).unwrap();
            assert!(out.document.contains(expect), "{}", out.document);
            let back = read(&out.document, &out.ufos).unwrap();
            assert!(back.info.user_data.get(rules::FEATURE_TAG_KEY).is_none(), "the parameter says it");
            assert_eq!(write(&back).unwrap().document, out.document);
        }
    }

    #[test]
    fn alternate_layers_of_glyphs_not_exported_come_back_as_glyphs() {
        let mut font = alternates();
        font.glyph_mut("a").unwrap().export = false;
        let out = write(&font).unwrap();
        assert!(!out.document.contains("<sub name=\"a\""), "no rule: {}", out.document);
        assert!(text(&out.ufos["Duo-Regular.ufo"], "lib.plist").contains("<string>a.BRACKET.varAlt01</string>"), "skipped");
        let back = read(&out.document, &out.ufos).unwrap();
        assert!(back.glyph("a.BRACKET.varAlt01").is_some());
        assert!(info_losses(&font).iter().any(|l| l.starts_with("the alternate layers of glyphs that are not exported")));
    }

    #[test]
    fn a_new_bracket_glyph_takes_a_number_no_glyph_has() {
        let mut font = alternates();
        let mut held = Glyph::new("a.BRACKET.varAlt01");
        held.layers = font.glyph("a").unwrap().layers.iter().filter(|l| l.is_master_layer()).cloned().collect();
        font.glyphs.push(held);
        let out = write(&font).unwrap();
        assert!(out.document.contains("with=\"a.BRACKET.varAlt02\"") && !out.document.contains("a.BRACKET.varAlt01"), "{}", out.document);
        let back = read(&out.document, &out.ufos).unwrap();
        assert!(back.glyph("a.BRACKET.varAlt01").is_some() && back.glyph("a.BRACKET.varAlt02").is_none());
        assert_eq!(write(&back).unwrap().document, out.document);
    }

    #[test]
    fn structures_not_in_glyphslib_form_stay_as_read() {
        let font = alternates();
        let out = write(&font).unwrap();
        let reread = |doc: &str, ufos: &BTreeMap<String, Files>| read(doc, ufos).unwrap();
        // A rule not named as glyphsLib names them: the bracket glyphs stay glyphs.
        let doc = out.document.replace("BRACKET.Weight_600_1000", "heavy");
        let back = reread(&doc, &out.ufos);
        assert!(back.glyph("a.BRACKET.varAlt01").is_some());
        assert_eq!(write(&back).unwrap().document, doc, "kept as written");
        // A bracket glyph without its layer name: likewise.
        let mut ufos = out.ufos.clone();
        let glif = text(&ufos["Duo-Regular.ufo"], "glyphs/a.B_R_A_C_K_E_T_.varA_lt01.glif")
            .replace("com.schriftgestaltung.Glyphs._originalLayerName", "com.example.name");
        ufos.get_mut("Duo-Regular.ufo").unwrap().insert("glyphs/a.B_R_A_C_K_E_T_.varA_lt01.glif".into(), glif.into_bytes());
        let back = reread(&out.document, &ufos);
        assert!(back.glyph("a.BRACKET.varAlt01").is_some());
        assert_eq!(write(&back).unwrap().ufos, ufos);

        // A sparse source not named `<master source> <layer>`: a master made of the layer.
        let mut font = duo();
        {
            let mut a = font.glyph_mut("a").unwrap();
            let mut l = other_layer("m01", "brace-a", None, 610.0);
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
            a.layers.push(l);
        }
        let out = write(&font).unwrap();
        let doc = out.document.replace("name=\"m01 {550}\"", "name=\"middle\"");
        let back = reread(&doc, &out.ufos);
        assert_eq!(back.masters.len(), 3);
        assert_eq!(write(&back).unwrap().document, doc);
        // One whose location is not its layer's name: likewise.
        let doc = out.document.replace("xvalue=\"550\"", "xvalue=\"560\"");
        assert_eq!(reread(&doc, &out.ufos).masters.len(), 3);
    }

    const CROSS_DOC: &str = "<?xml version='1.0' encoding='UTF-8'?>
<designspace format=\"5.1\">
  <axes>
    <axis tag=\"wght\" name=\"Weight\" minimum=\"100\" maximum=\"900\" default=\"400\"/>
    <axis tag=\"wdth\" name=\"Width\" minimum=\"50\" maximum=\"100\" default=\"100\"/>
    <mappings>
      <mapping description=\"narrow is lighter\">
        <input>
          <dimension name=\"Weight\" xvalue=\"900\"/>
          <dimension name=\"Width\" xvalue=\"50\"/>
        </input>
        <output>
          <dimension name=\"Weight\" xvalue=\"800\"/>
        </output>
      </mapping>
      <mapping>
        <input>
          <dimension name=\"Weight\" xvalue=\"100\"/>
        </input>
        <output>
          <dimension name=\"Weight\" xvalue=\"150.5\"/>
        </output>
      </mapping>
    </mappings>
  </axes>
  <sources>
    <source filename=\"A.ufo\" name=\"a\" stylename=\"A\">
      <location>
        <dimension name=\"Weight\" xvalue=\"400\"/>
        <dimension name=\"Width\" xvalue=\"100\"/>
      </location>
    </source>
  </sources>
</designspace>
";

    #[test]
    fn cross_axis_mappings_are_read_kept_and_written() {
        let (font, file_of) = document_font(CROSS_DOC);
        let v = font.info.user_data.get(CROSS_AXIS_MAPPINGS).and_then(Value::as_dict).unwrap();
        let list = &v.get("mappings").and_then(Value::as_array).unwrap().items;
        assert_eq!(list.len(), 2);
        let first = list[0].as_dict().unwrap();
        assert_eq!(first.get("description").and_then(Value::as_str), Some("narrow is lighter"));
        let input = first.get("input").and_then(Value::as_dict).unwrap();
        assert_eq!(input.get("wdth").and_then(Value::as_num).map(glyphcraft_plist::Num::as_f64), Some(50.0));
        assert_eq!(patched(&font, CROSS_DOC, &file_of), CROSS_DOC, "kept as written");
        // The key is no `<lib>` entry.
        assert!(!root_lib_dict(&font).entries.iter().any(|(k, _)| k.as_str() == CROSS_AXIS_MAPPINGS));

        // A new document writes the element and format 5.1, and reads back the same value.
        let new = new_document(&font, &HashMap::new(), &DocLayers { rules: &rules::Rules::default(), braces: &[] });
        assert!(new.contains("format=\"5.1\"") && new.contains("<mappings>"), "{new}");
        let again = xml::parse(&new).unwrap();
        assert_eq!(axes::read_cross_mappings(&again.root, &font.axes).unwrap().as_ref(), font.info.user_data.get(CROSS_AXIS_MAPPINGS));

        // Every group of mappings is read, as designspaceLib reads them.
        let two = CROSS_DOC.replacen("      </mapping>\n", "      </mapping>\n    </mappings>\n    <mappings>\n", 1);
        let (grouped, file_of_two) = document_font(&two);
        assert_eq!(grouped.info.user_data.get(CROSS_AXIS_MAPPINGS), font.info.user_data.get(CROSS_AXIS_MAPPINGS));
        assert_eq!(patched(&grouped, &two, &file_of_two), two, "kept as written");

        // Removing them from the model removes the element.
        let mut bare = font.clone();
        Arc::make_mut(&mut bare.info).user_data.0.remove_at(0);
        assert!(!patched(&bare, CROSS_DOC, &file_of).contains("<mappings"));
        // Adding them to a document without any raises 5.0 to 5.1.
        let old = CROSS_DOC.replace("format=\"5.1\"", "format=\"5.0\"");
        let (head, rest) = old.split_once("    <mappings>").unwrap();
        let without = format!("{head}{}", rest.split_once("  </axes>").map(|(_, t)| format!("  </axes>{t}")).unwrap());
        let (bare, file_of) = document_font(&without);
        assert!(bare.info.user_data.get(CROSS_AXIS_MAPPINGS).is_none());
        let mut with = bare.clone();
        Arc::make_mut(&mut with.info).user_data.0.insert(CROSS_AXIS_MAPPINGS, font.info.user_data.get(CROSS_AXIS_MAPPINGS).unwrap().clone());
        let out = patched(&with, &without, &file_of);
        assert!(out.contains("format=\"5.1\""));
        assert_eq!(out, CROSS_DOC);
    }

    #[test]
    fn too_many_cross_axis_mappings_are_refused() {
        let one =
            "<mapping><input><dimension name=\"Weight\" xvalue=\"1\"/></input><output><dimension name=\"Weight\" xvalue=\"2\"/></output></mapping>";
        let text = format!(
            "<designspace format=\"5.1\"><axes><axis tag=\"wght\" name=\"Weight\" minimum=\"0\" maximum=\"9\" default=\"0\"/><mappings>{}</mappings></axes></designspace>",
            one.repeat(100_000)
        );
        let doc = xml::parse(&text).unwrap();
        let axes = model_axes(&doc.root).unwrap();
        assert!(axes::read_cross_mappings(&doc.root, &axes).is_err());
    }

    const LOCALIZED_DOC: &str = "<?xml version='1.0' encoding='UTF-8'?>
<designspace format=\"5.0\">
  <axes>
    <axis tag=\"wght\" name=\"Weight\" minimum=\"100\" maximum=\"900\" default=\"400\"/>
  </axes>
  <sources>
    <source filename=\"A.ufo\" name=\"a\" stylename=\"A\">
      <location>
        <dimension name=\"Weight\" xvalue=\"400\"/>
      </location>
    </source>
  </sources>
  <instances>
    <instance name=\"Duo Bold\" familyname=\"Duo\" stylename=\"Bold\" filename=\"instance_ufos/Duo-Bold.ufo\" stylemapfamilyname=\"Duo\" stylemapstylename=\"bold\">
      <stylename xml:lang=\"de\">Fett</stylename>
      <familyname xml:lang=\"ja\">\u{30c7}\u{30e5}\u{30aa}</familyname>
      <stylemapfamilyname xml:lang=\"ja\">\u{30c7}\u{30e5}\u{30aa}</stylemapfamilyname>
      <location>
        <dimension name=\"Weight\" xvalue=\"700\"/>
      </location>
    </instance>
  </instances>
</designspace>
";

    #[test]
    fn instance_names_in_other_languages_are_read_and_written() {
        let (font, file_of) = document_font(LOCALIZED_DOC);
        let inst = &font.instances[0];
        let names = |key: &str| match &inst.properties.get(key).unwrap().value {
            glyphcraft_model::PropertyValue::Localized(l) => l.iter().map(|l| (l.language.clone(), l.value.clone())).collect::<Vec<_>>(),
            glyphcraft_model::PropertyValue::Single(_) => panic!("not localised"),
        };
        assert_eq!(names("styleNames"), vec![("DEU".to_string(), "Fett".to_string())]);
        assert_eq!(names("familyNames"), vec![("dflt".to_string(), "Duo".to_string()), ("JPN".to_string(), "\u{30c7}\u{30e5}\u{30aa}".to_string())]);
        assert_eq!(names("styleMapFamilyNames").len(), 1);
        assert_eq!(instances::family_of(inst, &font.family_name), "Duo", "the default family stays the attribute's");
        assert_eq!(patched(&font, LOCALIZED_DOC, &file_of), LOCALIZED_DOC, "kept as written");

        // The elements are not lib entries, and a new document writes them again.
        let new = new_document(&font, &HashMap::new(), &DocLayers { rules: &rules::Rules::default(), braces: &[] });
        assert!(new.contains("<stylename xml:lang=\"de\">Fett</stylename>"), "{new}");
        assert!(new.contains("<familyname xml:lang=\"ja\">"), "{new}");
        assert!(!new.contains("styleNames"), "{new}");
        let (again, _) = document_font(&new);
        assert_eq!(again.instances[0].properties, inst.properties);

        // A changed name replaces the kept elements; removing them removes the elements.
        let mut changed = font.clone();
        {
            let i = &mut Arc::make_mut(&mut changed.instances)[0];
            i.properties.0.retain(|p| p.key != "styleNames");
            i.properties.0.push(glyphcraft_model::Property {
                key: "styleNames".into(),
                value: glyphcraft_model::PropertyValue::Localized(vec![glyphcraft_model::Localized {
                    language: "FRA".into(),
                    value: "Gras".into(),
                    extra: Default::default(),
                }]),
                extra: Default::default(),
            });
        }
        let out = patched(&changed, LOCALIZED_DOC, &file_of);
        assert!(out.contains("<stylename xml:lang=\"fr\">Gras</stylename>") && !out.contains("Fett"), "{out}");
        let (back, _) = document_font(&out);
        for key in ["familyNames", "styleNames", "styleMapFamilyNames"] {
            assert_eq!(back.instances[0].properties.get(key), changed.instances[0].properties.get(key), "{key}");
        }
    }
}
