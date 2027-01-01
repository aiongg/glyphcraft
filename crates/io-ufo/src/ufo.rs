//! A UFO directory: one master of a document.
//!
//! The reader fills the model's fields from the UFO's files and keeps, in the master's
//! [`Extra`] under [`Family::Ufo`], each property list as it was read (with its spellings), keyed
//! by file name: `metainfo.plist`, `fontinfo.plist`, `lib.plist`, `groups.plist`,
//! `kerning.plist`, `layercontents.plist`, and `layerinfo` (a dictionary of each layer's
//! `layerinfo.plist` by layer name). The writer starts from these and changes what the model
//! changed: a kept value is written as it was read as long as it still means what the model holds
//! (so `<real>500.0</real>` stays a real), a changed one is written canonically, a key the model
//! no longer has is removed, and a new key is inserted in sorted order. A document that did not
//! come from a UFO gets the files fontTools would write for it.
//!
//! How the files are laid out (declaration, document type, indentation; the same for GLIF files)
//! is taken from `metainfo.plist` and the first glyph, kept as `plistStyle` and `glifStyle`, and
//! written back the same way.
//!
//! | Model | UFO |
//! |---|---|
//! | family name, units per em, version, note | `fontinfo.plist` `familyName`, `unitsPerEm`, `versionMajor`, `versionMinor`, `note` |
//! | the font's properties, parameters and date; a master's where its file differs from the default master's | the other `fontinfo.plist` keys, through [`crate::fontinfo`] |
//! | a `styleMapStyleName` parameter other than `regular`, `italic`, `bold` and `bold italic`, which ufoLib and fontc refuse in `fontinfo.plist` | `lib.plist` `com.glyphcraft.styleMapStyleName` |
//! | the master's user data | `lib.plist`, except the keys below |
//! | the font's settings, app version, edit-tab texts and parameters with no `fontinfo.plist` key; a master's icon, name parts and such parameters; in a single UFO the font's user data and the master id | glyphsLib's `lib.plist` keys ([`crate::libkeys`]): `com.schriftgestaltung.*`, `com.github.googlei18n.ufo2ft.colorPalettes`… |
//! | master name; metrics `ascender`, `cap height`, `x-height`, `descender`, `italic angle` | `styleName`; `ascender`, `capHeight`, `xHeight`, `descender`, `italicAngle` (counter-clockwise, so the sign is flipped) |
//! | metric overshoots and the master's other alignment zones; a `baseline` metric when a zone at 0 needs one | `postscriptBlueValues`, `postscriptOtherBlues` ([`crate::design`]) |
//! | stem definitions (unnamed, horizontal first) and the master's stem values | `postscriptStemSnapH`, `postscriptStemSnapV` |
//! | the master's guides | `guidelines` |
//! | glyph order | `lib.plist` `public.glyphOrder` first, then the rest in `contents.plist` order |
//! | glyph export | `lib.plist` `public.skipExportGlyphs` |
//! | glyph production names, OpenType categories | `lib.plist` `public.postscriptNames`, `public.openTypeCategories` |
//! | glyph code points, note, colour label | the default layer's GLIF: `<unicode>`, `<note>`, the lib's `public.markColor` |
//! | kerning groups | `groups.plist` `public.kern1.*` (the glyph's right side) and `public.kern2.*` (left side); in a UFO 2 the groups ufoLib renames to those names ([`crate::kerning`]), written back under their own |
//! | the font's groups | the other `groups.plist` entries that are lists of names; other values stay as written |
//! | kerning | `kerning.plist`, as the left-to-right table, sides spelled as the UFO spells them (a UFO 2's group sides under their UFO 3 names) |
//! | features | `features.fea`, split into prefixes, classes and features by glyphsLib's markers when that gives the same text, else one unnamed prefix ([`crate::features`]) |
//! | layers | the default layer's GLIF is the master layer; `public.background` holds the master layers' backgrounds, `<name>.background` those of the layers named `<name>`; other UFO layers' GLIFs are further layers named after their UFO layer. Writing names the UFO layers as glyphsLib 6.15.0 does (`builder/layers.py`, `builders.py`; Apache-2.0, see `NOTICE`) |
//! | vertical metrics | the GLIF height and `public.verticalOrigin`, by glyphsLib's rules (`builder/glyph.py`) |
//! | glyph, layer and shape data with no GLIF element (categories, metrics keys, hints, annotations, image crops, component placement, node and anchor user data…); layer ids, order and libs; glyph user data | glyphsLib's GLIF lib keys, `layerinfo.plist` lib keys and `lib.plist` keys ([`crate::glyphkeys`], [`crate::shapekeys`]) |
//! | font, master, instance and glyph data none of these hold (settings, the parameter list as it stands, named metrics and stems, right-to-left, vertical and contextual kerning…) | GlyphCraft's own `com.glyphcraft.*` lib keys ([`crate::ownkeys`]) |
//! | `data/`, `images/`, other files | [`Font::files`] |
//!
//! A UFO 1 is read as its UFO 2 form (the `ufo1` module converts its font information and lib)
//! and becomes a UFO 3 source: saving writes UFO 3.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::parallel::{Failure, map};
use glyphcraft_model::fc_keys::CONTOUR_NAME;
use glyphcraft_model::{
    Anchor, Defs, Extra, Family, FileStore, Font, FontInfo, Glyph, GlyphTable, Group, KernFirst, KernTable, Kerning, Keyed, Layer, Master,
    MasterKerning, MetricDef, MetricValue, Param, PropertyValue, Source, SourceFormat, StemDef, UserData, metric, stated_name, ufo_kept,
};
use glyphcraft_plist::xml::{self, Node as XNode};
use glyphcraft_plist::{Array, Dict, Layout, Num, Number, Str, Value, xmlplist};

use crate::design::{self, Design};
use crate::fontinfo::{self, Info};
use crate::glif::{self, MarkColor, Style};
use crate::glyphkeys;
use crate::kerning;
use crate::libkeys;
use crate::names::{glyph_file_name, layer_dir_name};
use crate::ownkeys::{self, Carried, Doc};
use crate::ownlayer::OwnLayer;
use crate::shapekeys;
use crate::ufo1;
use crate::valid;
use crate::{Files, Result, UfoError, bad};

const METAINFO: &str = "metainfo.plist";
const FONTINFO: &str = "fontinfo.plist";
const LIB: &str = "lib.plist";
const GROUPS: &str = "groups.plist";
const KERNING: &str = "kerning.plist";
pub(crate) const LAYERCONTENTS: &str = "layercontents.plist";
const FEATURES: &str = "features.fea";
/// The key of a master's own feature code (see [`write_master`]).
pub(crate) const FEATURES_KEY: &str = glyphcraft_model::feature_text::UFO_FEATURES;
const LAYERINFO: &str = "layerinfo.plist";
const CONTENTS: &str = "contents.plist";
pub(crate) const DEFAULT_DIR: &str = "glyphs";
/// The name only the default layer may have.
pub(crate) const DEFAULT_LAYER: &str = "public.default";
/// What a layer without a name is called, with a number.
const UNNAMED: &str = "layer";
const KERN1: &str = "public.kern1.";
const KERN2: &str = "public.kern2.";
/// `lib.plist` keys that are model fields of their own rather than user data.
const TYPED_LIB: [&str; 5] = [GLYPH_ORDER, SKIP_EXPORT, POSTSCRIPT_NAMES, OPENTYPE_CATEGORIES, STYLE_MAP_STYLE_LIB];
/// The font lib's glyph order.
const GLYPH_ORDER: &str = "public.glyphOrder";
/// The font lib's list of glyphs that are not exported.
const SKIP_EXPORT: &str = "public.skipExportGlyphs";
const STYLE_MAP_STYLE: &str = "styleMapStyleName";
/// The four style-map styles a UFO's `fontinfo.plist` may state; ufoLib and fontc refuse a file
/// with any other.
const STYLE_MAP_STYLES: [&str; 4] = ["regular", "italic", "bold", "bold italic"];
/// Where the lib keeps a stated style-map style outside [`STYLE_MAP_STYLES`] (fontTools'
/// instantiator writes such a style, `thin` say, into an instance UFO's `fontinfo.plist`).
pub const STYLE_MAP_STYLE_LIB: &str = "com.glyphcraft.styleMapStyleName";
/// The font lib's production names, by glyph name.
const POSTSCRIPT_NAMES: &str = "public.postscriptNames";
/// The font lib's `GDEF` classes, by glyph name.
const OPENTYPE_CATEGORIES: &str = "public.openTypeCategories";
/// The creator written into a UFO GlyphCraft makes.
pub const CREATOR: &str = "org.glyphcraft";

/// The `fontinfo.plist` keys that are metrics, with the model's kind for each.
pub(crate) const METRICS: [(&str, &str); 5] = [
    ("ascender", metric::ASCENDER),
    ("capHeight", metric::CAP_HEIGHT),
    ("xHeight", metric::X_HEIGHT),
    ("descender", metric::DESCENDER),
    ("italicAngle", metric::ITALIC_ANGLE),
];

fn ufo_get<'a>(x: &'a Extra, key: &str) -> Option<&'a Value> {
    x.get(Family::Ufo, key)
}

fn text<'a>(files: &'a Files, path: &str) -> Result<Option<&'a str>> {
    match files.get(path) {
        None => Ok(None),
        Some(bytes) => std::str::from_utf8(bytes).map(Some).map_err(|_| bad(path, "the file is not UTF-8")),
    }
}

fn read_plist(files: &Files, path: &str) -> Result<Option<xmlplist::Document>> {
    let Some(t) = text(files, path)? else { return Ok(None) };
    xmlplist::parse(t).map(Some).map_err(|e| UfoError::Syntax { file: path.to_string(), error: e })
}

/// Reads a UFO's property lists, noting each file whose layout differs from the UFO's.
struct Plists<'a> {
    files: &'a Files,
    style: PlistStyle,
    /// Path → [`PlistStyle`] for the files laid out differently.
    styles: Dict,
}

impl Plists<'_> {
    fn value(&mut self, path: &str) -> Result<Option<Value>> {
        let Some(doc) = read_plist(self.files, path)? else { return Ok(None) };
        let style = PlistStyle::of(&doc);
        if style != self.style {
            self.styles.insert(path, style.to_value());
        }
        Ok(Some(doc.root))
    }

    /// The dictionary of `path` without the entries that hold a number that is not finite, which
    /// a property list cannot be read with here but fontTools reads; `left_out` gets their keys.
    fn finite_dict(&mut self, path: &str, left_out: &mut Vec<String>) -> Result<Option<Dict>> {
        let finite = match text(self.files, path)? {
            Some(t) if xmlplist::parse(t).is_err() => finite_plist(t, left_out),
            _ => None,
        };
        let Some(finite) = finite else { return self.dict(path) };
        let files = Files::from([(path.to_string(), finite.into_bytes())]);
        let mut one = Plists { files: &files, style: self.style.clone(), styles: Dict::new() };
        let d = one.dict(path)?;
        self.styles.entries.append(&mut one.styles.entries);
        Ok(d)
    }

    fn dict(&mut self, path: &str) -> Result<Option<Dict>> {
        match self.value(path)? {
            None => Ok(None),
            Some(Value::Dict(d)) => Ok(Some(d)),
            Some(_) => Err(bad(path, "the file does not hold a dictionary")),
        }
    }
}

/// The property list `text` without the entries of its dictionary that hold a `<real>` that is not
/// a finite number, whose keys go to `left_out`. `None` when there is none, or the text is not a
/// property list of a dictionary.
fn finite_plist(text: &str, left_out: &mut Vec<String>) -> Option<String> {
    let mut doc = xml::parse(text).ok()?;
    let dict = doc.root.elements_mut().next().filter(|d| d.name() == "dict")?;
    let mut children: Vec<XNode> = Vec::with_capacity(dict.children.len());
    // Where the last key starts, the whitespace before it included.
    let mut key: Option<(usize, String)> = None;
    let mut found = false;
    for node in std::mem::take(&mut dict.children) {
        if let XNode::Element(e) = &node {
            match key.take() {
                None if e.name() == "key" => {
                    let spaced = matches!(children.last(), Some(XNode::Text(t)) if t.is_whitespace());
                    key = Some((children.len().saturating_sub(usize::from(spaced)), e.text()));
                }
                Some((start, name)) if has_infinite(e, 0) => {
                    children.truncate(start);
                    left_out.push(name);
                    found = true;
                    continue;
                }
                _ => {}
            }
        }
        children.push(node);
    }
    dict.children = children;
    found.then(|| doc.write())
}

/// Whether a property-list value holds a `<real>` that reads as a number that is not finite.
fn has_infinite(el: &xml::Element, depth: usize) -> bool {
    if el.name() == "real" {
        return el.text().trim().parse::<f64>().is_ok_and(|f| !f.is_finite());
    }
    depth < glyphcraft_plist::MAX_DEPTH && el.elements().any(|e| has_infinite(e, depth.saturating_add(1)))
}

/// How a UFO's property lists are laid out, as written around the value.
#[derive(Clone, Debug, PartialEq)]
pub struct PlistStyle {
    /// Everything before `<plist`: declaration, document type and the line breaks between.
    pub prolog: String,
    /// The `<plist>` start tag.
    pub tag: String,
    pub indent: String,
    /// The value's indentation level (see [`xmlplist::Document::level`]).
    pub level: usize,
    /// The whitespace between `<plist>` and the value, and between the value and `</plist>`.
    pub before: String,
    pub after: String,
    /// Everything after `</plist>`.
    pub epilog: String,
}

impl PlistStyle {
    pub fn fonttools() -> Self {
        Self::of(&xmlplist::Document::new(Value::Dict(Dict::new())))
    }

    fn of(doc: &xmlplist::Document) -> Self {
        let mut prolog = String::new();
        if doc.bom {
            prolog.push('\u{feff}');
        }
        let mut epilog = String::new();
        for n in &doc.prolog {
            write_xnode(&mut prolog, n);
        }
        for n in &doc.epilog {
            write_xnode(&mut epilog, n);
        }
        let mut shell = doc.plist.clone();
        shell.set_self_closing(false);
        Self {
            prolog,
            tag: shell.start_tag_text(),
            indent: doc.indent.clone(),
            level: doc.level,
            before: doc.before.clone(),
            after: doc.after.clone(),
            epilog,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut d = Dict::new();
        for (k, v) in [
            ("after", &self.after),
            ("before", &self.before),
            ("epilog", &self.epilog),
            ("indent", &self.indent),
            ("prolog", &self.prolog),
            ("tag", &self.tag),
        ] {
            d.insert(k, Value::String(v.as_str().into()));
        }
        d.insert("level", Value::Number(Number::int(i64::try_from(self.level).unwrap_or(1))));
        Value::Dict(d)
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let d = v.as_dict()?;
        let s = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_string);
        let level = d.get("level").and_then(Value::as_num).and_then(int_of).and_then(|l| usize::try_from(l).ok())?;
        Some(Self {
            prolog: s("prolog")?,
            tag: s("tag")?,
            indent: s("indent")?,
            level,
            before: s("before")?,
            after: s("after")?,
            epilog: s("epilog")?,
        })
    }

    pub fn write(&self, value: &Value) -> Vec<u8> {
        let mut out = String::new();
        out.push_str(&self.prolog);
        out.push_str(&self.tag);
        out.push_str(&self.before);
        xmlplist::write_value(&mut out, value, &self.indent, self.level);
        out.push_str(&self.after);
        out.push_str("</plist>");
        out.push_str(&self.epilog);
        out.into_bytes()
    }
}

fn write_xnode(out: &mut String, n: &XNode) {
    match n {
        XNode::Element(e) => e.write(out),
        XNode::Text(t) => match t.raw() {
            Some(r) => out.push_str(r),
            None => xml::escape_text(out, t.as_str()),
        },
        XNode::Comment(c) => {
            out.push_str("<!--");
            out.push_str(c);
            out.push_str("-->");
        }
        XNode::CData(c) => {
            out.push_str("<![CDATA[");
            out.push_str(c);
            out.push_str("]]>");
        }
        XNode::Pi(p) => {
            out.push_str("<?");
            out.push_str(p);
            out.push_str("?>");
        }
        XNode::Doctype(d) => {
            out.push_str("<!DOCTYPE");
            out.push_str(d);
            out.push('>');
        }
    }
}

fn as_f64(v: &Value) -> Option<f64> {
    v.as_num().map(Num::as_f64)
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.items.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

/// The colour a master layer's lib gives its glyph, when its `public.markColor` reads as one.
pub(crate) fn glif_mark_color(layer: &Layer) -> Option<glyphcraft_model::ColorLabel> {
    ufo_get(&layer.extra, "lib").and_then(Value::as_dict).and_then(|d| d.get(glif::MARK_COLOR)).and_then(Value::as_str).and_then(glif::mark_color)
}

/// What one UFO holds, before it joins a document.
pub(crate) struct ReadUfo {
    pub master: Master,
    /// The `fontinfo.plist` values that are font-wide in the model.
    pub family_name: Option<String>,
    pub units_per_em: Option<f64>,
    pub version_major: u16,
    pub version_minor: u16,
    pub note: Option<String>,
    /// The other font information (see [`crate::fontinfo`]), without the design values.
    pub info: Info,
    /// The master's blue zones, stem snaps and guidelines ([`crate::design`]), placed on the
    /// master by [`place_design`] once the document's metrics are known.
    pub design: Design,
    /// Those of the design keys kept as written: parameters of the master.
    pub design_raw: Vec<Param>,
    /// Which metric kinds the file has (the master's values follow [`METRICS`]).
    pub metrics: Vec<(&'static str, f64)>,
    pub features: Option<String>,
    /// The groups that are not kerning groups, in file order.
    pub groups: Vec<Group>,
    /// In glyph order.
    pub glyphs: Vec<Glyph>,
    pub kerning: MasterKerning,
    pub files: BTreeMap<String, Arc<[u8]>>,
    pub format_version: u32,
    /// What was read in a plainer form than the files state, or left out.
    pub warnings: Vec<String>,
    /// The layer read in the default layer's place.
    pub own_layer: Option<OwnLayer>,
}

/// The master extra key of the glyphs whose files were skipped: UFO layer directory → glyph name →
/// file name. Their `contents.plist` entries are written back.
pub(crate) const SKIPPED: &str = "skippedGlifs";
/// Most glyph files of one UFO that may be missing or empty: as many as a font has glyphs.
const MAX_SKIPPED: usize = glyphcraft_model::MAX_GLYPHS;
/// Most names a warning lists.
const MAX_LISTED: usize = 10;
/// Most warnings about layers one UFO gives.
const MAX_WARNINGS: usize = 100;

/// `names` as a warning lists them.
pub(crate) fn listed<S: AsRef<str>>(names: &[S]) -> String {
    let mut out = names.iter().take(MAX_LISTED).map(AsRef::as_ref).collect::<Vec<&str>>().join(", ");
    if names.len() > MAX_LISTED {
        out.push_str(&format!(" and {} more", names.len() - MAX_LISTED));
    }
    out
}

/// Takes the entries of a `layercontents.plist` that name a directory an earlier entry has out of
/// `pairs` and out of the list as it was read: two layers cannot be written to one directory.
fn leave_out_doubled_dirs(pairs: &mut Vec<(String, String)>, root: &mut Value, warnings: &mut Vec<String>) {
    let mut dirs: HashSet<String> = HashSet::new();
    let keep: Vec<bool> = pairs.iter().map(|(_, d)| dirs.insert(d.clone())).collect();
    if keep.iter().all(|k| *k) {
        return;
    }
    let names: Vec<&str> = pairs.iter().zip(&keep).filter(|(_, k)| !**k).map(|((n, _), _)| n.as_str()).collect();
    warnings.push(format!("{LAYERCONTENTS} lists layers in the directory of an earlier layer, which were left out: {}", listed(&names)));
    let mut stays = keep.iter().copied();
    pairs.retain(|_| stays.next().unwrap_or(true));
    if let Value::Array(list) = root {
        let mut stays = keep.iter().copied();
        list.items.retain(|_| stays.next().unwrap_or(true));
    }
}

/// Gives the layers of a `layercontents.plist` that share a name a name each, in `pairs` and in
/// the list as it was read: a layer's id and place in the document follow from its name. So does
/// a layer without a name, and one other than the default layer named `public.default`. The layer at
/// `named`, which a designspace source names, keeps its name.
fn rename_doubled_layers(pairs: &mut [(String, String)], root: &mut Value, named: Option<usize>, warnings: &mut Vec<String>) {
    let mut taken: HashSet<String> = pairs.iter().map(|(n, _)| n.clone()).collect();
    let mut seen: HashSet<String> =
        pairs.iter().enumerate().filter(|(i, (_, d))| d == DEFAULT_DIR || named == Some(*i)).map(|(_, (n, _))| n.clone()).collect();
    let mut next: HashMap<String, usize> = HashMap::new();
    for (i, (name, dir)) in pairs.iter_mut().enumerate() {
        let usable = !name.is_empty() && name != DEFAULT_LAYER;
        if dir == DEFAULT_DIR || named == Some(i) || usable && seen.insert(name.clone()) {
            continue;
        }
        let base = if name.is_empty() { UNNAMED } else { name.as_str() };
        let number = next.entry(name.clone()).or_insert(if name.is_empty() { 1 } else { 2 });
        let mut new = format!("{base} #{number}");
        while taken.contains(&new) {
            *number += 1;
            new = format!("{base} #{number}");
        }
        if warnings.len() < MAX_WARNINGS {
            let what = match name.as_str() {
                "" => "a layer without a name".to_string(),
                DEFAULT_LAYER if !seen.contains(DEFAULT_LAYER) => format!("a layer named `{DEFAULT_LAYER}` that is not the default layer"),
                _ => format!("two layers named `{name}`"),
            };
            warnings.push(format!("{LAYERCONTENTS} lists {what}: the one in `{dir}` is read as `{new}`"));
        }
        taken.insert(new.clone());
        seen.insert(new.clone());
        if let Value::Array(list) = &mut *root
            && let Some(Value::Array(pair)) = list.items.get_mut(i)
            && let Some(slot) = pair.items.first_mut()
        {
            *slot = str_value(&new);
        }
        *name = new;
    }
}

/// The id of the master layer's layer in a non-default UFO layer.
fn layer_id(master: &str, layer: &str) -> String {
    glyphkeys::synthetic_id(master, layer)
}

/// The name of the default layer of the UFO a master was read from, as its `layercontents.plist`
/// says (`public.default` when it says none).
pub(crate) fn kept_default_layer(m: &Master) -> String {
    ufo_get(&m.extra, LAYERCONTENTS)
        .and_then(Value::as_array)
        .and_then(|a| {
            a.items.iter().find_map(|p| match p.as_array().map(|a| a.items.as_slice()) {
                Some([n, d]) if d.as_str() == Some(DEFAULT_DIR) => n.as_str().map(str::to_string),
                _ => None,
            })
        })
        .unwrap_or_else(|| "public.default".to_string())
}

/// A GLIF file of a layer: the glyph `contents.plist` lists it for, its name in the layer's folder, its text, and what
/// messages call it.
struct GlifJob<'a> {
    name: &'a str,
    file: &'a str,
    text: &'a str,
    at: String,
}

/// Reads the UFO in `files` as the master `master_id`.
pub(crate) fn read_master(files: &Files, master_id: &str) -> Result<ReadUfo> {
    read_master_as(files, master_id, None)
}

/// The layer a designspace source names of a UFO that no source uses without one.
#[derive(Clone, Copy)]
pub(crate) struct Named<'a> {
    pub layer: &'a str,
    /// The layers other sources of the UFO name.
    pub others: &'a [&'a str],
}

/// [`read_master`], with the layer `named` in the place of the UFO's default layer
/// ([`crate::ownlayer`]).
pub(crate) fn read_master_as(files: &Files, master_id: &str, named: Option<Named<'_>>) -> Result<ReadUfo> {
    let traded: Files;
    let meta_doc = read_plist(files, METAINFO)?.ok_or_else(|| bad(METAINFO, "missing: this is not a UFO"))?;
    let plist_style = PlistStyle::of(&meta_doc);
    let Value::Dict(mut meta) = meta_doc.root else { return Err(bad(METAINFO, "the file does not hold a dictionary")) };
    let file_version = match meta.get("formatVersion").and_then(as_f64) {
        Some(3.0) => 3,
        Some(2.0) => 2,
        Some(1.0) => ufo1::VERSION,
        Some(v) => return Err(UfoError::Unsupported(format!("UFO format version {v}"))),
        None => return Err(bad(METAINFO, "no formatVersion")),
    };
    // A UFO 1 is read as its UFO 2 form and becomes a UFO 3 source ([`crate::ufo1`]).
    let upconvert = file_version == ufo1::VERSION;
    let format_version = if upconvert { 3 } else { file_version };
    if upconvert {
        patch(&mut meta, "formatVersion", Some(Value::Number(Number::int(3))));
    }
    let glif_format = if file_version == 3 { 2 } else { 1 };

    let mut master = Master { id: master_id.to_string(), ..Default::default() };
    let mx = &mut master.extra;
    mx.push(Family::Ufo, "plistStyle", plist_style.to_value());
    mx.push(Family::Ufo, METAINFO, Value::Dict(meta));
    let mut plists = Plists { files, style: plist_style, styles: Dict::new() };
    let mut warnings: Vec<String> = Vec::new();

    // fontinfo.plist; a UFO 1's lib holds some of its values.
    let mut infinite = Vec::new();
    let mut info = plists.finite_dict(FONTINFO, &mut infinite)?;
    if !infinite.is_empty() {
        warnings.push(format!("{FONTINFO} has values that are not finite numbers, which were left out: {}", listed(&infinite)));
    }
    let mut ufo1_lib = None;
    let mut ufo1_features = None;
    if upconvert {
        let mut converted = ufo1::info(info.as_ref().unwrap_or(&Dict::new()), &mut warnings);
        let mut lib = plists.dict(LIB).ok().flatten();
        if let Some(lib) = &mut lib {
            ufo1_features = ufo1::take_lib_data(lib, &mut converted, &mut warnings);
        }
        info = (info.is_some() || !converted.is_empty()).then_some(converted);
        ufo1_lib = Some(lib);
    }
    // A lib that is not a well-formed property list (some old tools wrote keys without values)
    // is kept as a file and written back as it is while the font has no lib of its own to write; a save that
    // replaces it says so before ([`unread_files_replaced`]).
    let lib = match ufo1_lib {
        Some(lib) => lib,
        None => plists.dict(LIB).ok().flatten(),
    };
    if lib.is_none() && files.contains_key(LIB) {
        warnings
            .push(format!("{LIB} is not a property list of a dictionary and was not read; it stays as it is until the font has data to save in it"));
    }
    // A style-map style outside the four that the writer moved to the lib ([`write_master`]).
    if let (Some(info), Some(v)) = (&mut info, lib.as_ref().and_then(|d| d.get(STYLE_MAP_STYLE_LIB)))
        && info.get(STYLE_MAP_STYLE).is_none()
    {
        patch(info, STYLE_MAP_STYLE, Some(v.clone()));
    }
    let get = |k: &str| info.as_ref().and_then(|d| d.get(k));
    // A name the model refuses, such as one of blanks alone, is none; the writer leaves it as the file has it.
    let family_name = get("familyName").and_then(Value::as_str).map(|n| stated_name(n).to_string());
    master.name = get("styleName").and_then(Value::as_str).map_or("", stated_name).to_string();
    let units_per_em = get("unitsPerEm").and_then(as_f64);
    let (version_major, version_minor) = (read_version(get("versionMajor")), read_version(get("versionMinor")));
    let note = get("note").and_then(Value::as_str).map(str::to_string);
    let mut metrics = Vec::new();
    for (key, kind) in METRICS {
        if let Some(v) = get(key).and_then(as_f64) {
            // The UFO measures the italic angle counter-clockwise; the model clockwise.
            metrics.push((kind, if kind == metric::ITALIC_ANGLE { if v == 0.0 { 0.0 } else { -v } } else { v }));
        }
    }
    let upm = self::units_per_em(units_per_em).map_or(1000.0, f64::from);
    let no_info = Dict::new();
    let stated = info.as_ref().unwrap_or(&no_info);
    // What the format does not allow stays in the file and is not used.
    let bad_info = valid::bad_keys(stated, file_version);
    if !bad_info.is_empty() {
        warnings.push(format!("{FONTINFO} has values the format does not allow, which are kept as written and not used: {}", listed(&bad_info)));
    }
    for problem in design::guide_problems(stated) {
        warnings.push(format!("{FONTINFO} has guidelines with {}", problem.text()));
    }
    let mut font_info = fontinfo::read_checked(stated, upm, &bad_info);
    let design = std::mem::take(&mut font_info.design);
    let (design_raw, rest): (Vec<Param>, Vec<Param>) =
        std::mem::take(&mut font_info.params.0).into_iter().partition(|p| fontinfo::is_raw(p) && design::KEYS.contains(&p.name.as_str()));
    font_info.params.0 = rest;
    if let Some(info) = info {
        master.extra.push(Family::Ufo, FONTINFO, Value::Dict(info));
    }

    // lib.plist
    let order = strings(lib.as_ref().and_then(|d| d.get(GLYPH_ORDER)));
    let skip: HashSet<String> = strings(lib.as_ref().and_then(|d| d.get(SKIP_EXPORT))).into_iter().collect();
    let glyph_map = |key: &str| lib.as_ref().and_then(|d| d.get(key)).and_then(Value::as_dict).cloned();
    let (ps_names, ot_categories) = (glyph_map(POSTSCRIPT_NAMES), glyph_map(OPENTYPE_CATEGORIES));
    if let Some(lib) = &lib {
        let untyped = lib.entries.iter().filter(|(k, _)| !TYPED_LIB.contains(&k.as_str()));
        master.user_data = UserData(untyped.map(|(k, v)| (Str::from(k.as_str()), v.without_spellings())).collect());
    }
    if let Some(lib) = lib {
        master.extra.push(Family::Ufo, LIB, Value::Dict(lib));
    }

    // layers
    let mut list_root: Option<Value> = None;
    let named_at: Option<usize>;
    let mut layer_list: Vec<(String, String)> = match plists.value(LAYERCONTENTS)? {
        Some(mut root) => {
            let pairs = root.as_array().ok_or_else(|| bad(LAYERCONTENTS, "the file does not hold a list"))?;
            let mut out = Vec::new();
            for item in &pairs.items {
                match item.as_array().map(|a| a.items.as_slice()) {
                    Some([n, d]) => match (n.as_str(), d.as_str()) {
                        (Some(n), Some(d)) => out.push((n.to_string(), d.to_string())),
                        _ => return Err(bad(LAYERCONTENTS, "an entry is not a pair of strings")),
                    },
                    _ => return Err(bad(LAYERCONTENTS, "an entry is not a pair of strings")),
                }
            }
            leave_out_doubled_dirs(&mut out, &mut root, &mut warnings);
            named_at = named.and_then(|own| named_layer(&out, own.layer));
            rename_doubled_layers(&mut out, &mut root, named_at, &mut warnings);
            list_root = Some(root);
            out
        }
        None => {
            named_at = named.filter(|own| own.layer == DEFAULT_LAYER).map(|_| 0);
            if upconvert {
                list_root = Some(ufo1::layer_contents());
            }
            vec![("public.default".to_string(), DEFAULT_DIR.to_string())]
        }
    };
    if !layer_list.iter().any(|(_, d)| d == DEFAULT_DIR) {
        return Err(bad(LAYERCONTENTS, "no layer is stored in `glyphs`"));
    }
    // The named layer trades places with the default one. Messages name the files as they are.
    let mut own_layer: Option<OwnLayer> = None;
    if let Some(own) = named {
        let as_listed = list_root.clone().unwrap_or_else(ufo1::layer_contents);
        let trade = named_at
            .and_then(|at| OwnLayer::new(&layer_list, at, &as_listed, own.others))
            .ok_or_else(|| bad(LAYERCONTENTS, format!("the source `{master_id}` uses the layer `{}`, which the UFO does not have", own.layer)))?;
        if trade.trades() {
            traded = trade.files(files.clone());
            plists.files = &traded;
            let mut root = as_listed;
            trade.to_model(&mut layer_list, &mut root);
            list_root = Some(root);
        }
        trade.keep(&mut master);
        own_layer = Some(trade);
    }
    if let Some(root) = list_root {
        master.extra.push(Family::Ufo, LAYERCONTENTS, root);
    }
    let files = plists.files;
    let shown = |path: &str| own_layer.as_ref().map_or_else(|| path.to_string(), |own| own.path(path));
    let shown_error = |e: UfoError| match e {
        UfoError::Syntax { file, error } => UfoError::Syntax { file: shown(&file), error },
        UfoError::Bad { at, message } => UfoError::Bad { at: shown(&at), message },
        other => other,
    };
    let mut layerinfo = Dict::new();
    let mut contents_kept = Dict::new();
    let mut skipped_glifs = Dict::new();
    let mut skipped_left = MAX_SKIPPED;
    let mut missing_dirs: Vec<Value> = Vec::new();
    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut glif_style: Option<Style> = None;
    let mut consumed: HashSet<String> = HashSet::new();
    // The default layer first, wherever the list has it: a glyph's file name in another layer is
    // told apart from its own there.
    let (default_layer, other_layers): (Vec<_>, Vec<_>) = layer_list.iter().partition(|(_, d)| d == DEFAULT_DIR);
    for (layer_name, dir) in default_layer.into_iter().chain(other_layers) {
        let is_default = dir == DEFAULT_DIR;
        if !is_plain_dir(dir) {
            return Err(bad(LAYERCONTENTS, format!("`{dir}` is not a directory name")));
        }
        let contents_path = format!("{dir}/{CONTENTS}");
        let contents_shown = shown(&contents_path);
        let Some(contents) = plists.dict(&contents_path).map_err(shown_error)? else {
            // Listed but absent: an empty layer, and written as one. Files in its directory stay
            // in the document's files.
            if warnings.len() < MAX_WARNINGS {
                warnings.push(format!(
                    "{contents_shown} is missing: the layer `{}` is read as empty",
                    own_layer.as_ref().map_or_else(|| layer_name.clone(), |own| own.file_name(layer_name))
                ));
            }
            missing_dirs.push(Value::String(dir.as_str().into()));
            continue;
        };
        consumed.insert(contents_path.clone());
        let info_path = format!("{dir}/{LAYERINFO}");
        if let Some(v) = plists.value(&info_path).map_err(shown_error)? {
            let color = v.as_dict().and_then(|d| d.get("color"));
            if color.is_some_and(|c| !c.as_str().is_some_and(valid::color)) && warnings.len() < MAX_WARNINGS {
                warnings.push(format!("{} has a color that is not four numbers from 0 to 1", shown(&info_path)));
            }
            layerinfo.insert(layer_name.as_str(), v);
            consumed.insert(info_path);
        }
        // A glyph listed more than once has the file its last entry names, as ufoLib reads it.
        let last: HashMap<&str, &Value> = contents.entries.iter().map(|(n, f)| (n.as_str(), f)).collect();
        let mut seen: HashSet<&str> = HashSet::new();
        let (mut doubled, mut absent, mut empty, mut commented) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut problems: BTreeMap<glif::Problem, Vec<String>> = BTreeMap::new();
        let mut skipped = Dict::new();
        let mut jobs: Vec<GlifJob<'_>> = Vec::with_capacity(contents.entries.len());
        // Lists the files to read; an error counts once the files before it have been read.
        let listing = contents.entries.iter().try_for_each(|(name, entry)| -> Result<()> {
            let name = name.as_str();
            let file = last.get(name).copied().unwrap_or(entry);
            if entry.as_str().is_some() && entry.as_str() != file.as_str() {
                doubled.push(format!("{name} ({})", entry.as_str().unwrap_or_default()));
            }
            if !seen.insert(name) {
                return Ok(());
            }
            let file = file.as_str().ok_or_else(|| bad(&contents_shown, format!("`{name}` has no file name")))?;
            if !is_plain_file(file) {
                return Err(bad(&contents_shown, format!("`{file}` is not a file name")));
            }
            let path = format!("{dir}/{file}");
            let glif_text = match text(files, &path).map_err(shown_error)? {
                Some(t) if !t.trim_start_matches('\u{feff}').trim().is_empty() => t,
                found => {
                    let list = if found.is_some() { &mut empty } else { &mut absent };
                    list.push(format!("{name} ({file})"));
                    skipped_left = skipped_left
                        .checked_sub(1)
                        .ok_or_else(|| bad(&contents_shown, format!("more than {MAX_SKIPPED} glyph files are missing or empty")))?;
                    // The name is new here; looking for it would make reading quadratic.
                    skipped.entries.push((name.into(), str_value(file)));
                    return Ok(());
                }
            };
            jobs.push(GlifJob { name, file, text: glif_text, at: shown(&path) });
            consumed.insert(path);
            Ok(())
        });
        let id = if is_default { master_id.to_string() } else { layer_id(master_id, layer_name) };
        let read = map(&jobs, || (), |(), _, job| glif::read(job.text, &job.at, &id, master_id)).map_err(|failure| match failure {
            Failure::Failed(e) => e,
            Failure::Cancelled => bad(&contents_shown, "reading was stopped"),
            Failure::Panicked { index, message } => {
                bad(jobs.get(index).map_or(&contents_shown, |job| &job.at), format!("the reader failed on it: {message}"))
            }
        })?;
        listing?;
        for (GlifJob { name, file, .. }, g) in jobs.into_iter().zip(read) {
            if g.comments {
                commented.push(name.to_string());
            }
            for problem in g.problems {
                problems.entry(problem).or_default().push(name.to_string());
            }
            let note = g.note;
            let mut layer = g.layer;
            if g.name != name {
                // The file names another glyph than `contents.plist` does (a copied file).
                let pair = vec![Value::String(name.into()), Value::String(g.name.as_str().into())];
                layer.extra.push(Family::Ufo, "glifName", Value::Array(Array { items: pair, layout: Layout::Compact, ..Default::default() }));
            }
            let style = glif_style.get_or_insert_with(|| g.style.clone());
            if g.style != *style {
                layer.extra.push(Family::Ufo, "glifStyle", g.style.to_value());
            }
            if g.format != glif_format {
                layer.extra.push(Family::Ufo, "format", Value::Number(Number::int(i64::from(g.format))));
            }
            if !is_default {
                layer.info.name = Some(layer_name.clone());
                if !g.unicodes.is_empty() {
                    let items = g.unicodes.iter().map(|u| Value::Number(Number::int(i64::from(*u)))).collect();
                    layer.extra.push(Family::Ufo, "unicodes", Value::Array(Array { items, layout: Layout::Compact, ..Default::default() }));
                }
                // A note of another layer is that layer's own.
                if let Some(n) = &note {
                    layer.extra.push(Family::Ufo, "note", Value::String(n.as_str().into()));
                }
            }
            let i = match index.get(name) {
                Some(&i) => i,
                None => {
                    let mut glyph = Glyph::new(name);
                    glyph.export = !skip.contains(name);
                    glyphs.push(glyph);
                    index.insert(name.to_string(), glyphs.len() - 1);
                    glyphs.len() - 1
                }
            };
            let Some(glyph) = glyphs.get_mut(i) else { continue };
            if is_default {
                glyph.unicodes = g.unicodes;
                if let Some(n) = note {
                    glyph.info.note = n;
                }
                if let Some(c) = glif_mark_color(&layer) {
                    glyph.info.color = Some(c);
                }
                if glyph_file_name(name, &HashSet::new()).as_deref() != Some(file) {
                    glyph.file_name = Some(file.to_string());
                }
            } else if glyph.file_name.clone().or_else(|| glyph_file_name(name, &HashSet::new())).as_deref() != Some(file) {
                // Another file name than the glyph has in the default layer of this UFO.
                layer.extra.push(Family::Ufo, "fileName", Value::String(file.into()));
            }
            glyph.layers.push(layer);
        }
        for (what, names) in [
            ("names files that are missing; the glyphs were skipped and stay listed", &absent),
            ("names empty files; the glyphs were skipped and their files stay", &empty),
            ("lists glyphs again with other files, which were not read and stay", &doubled),
            ("names files with XML comments, which saving leaves out", &commented),
        ] {
            if !names.is_empty() {
                warnings.push(format!("{contents_shown} {what}: {}", listed(names)));
            }
        }
        for (problem, names) in &problems {
            if warnings.len() < MAX_WARNINGS {
                warnings.push(format!("{contents_shown} names files with {}: {}", problem.text(), listed(names)));
            }
        }
        if seen.len() < contents.entries.len() && doubled.is_empty() {
            warnings.push(format!("{contents_shown} lists a glyph more than once; it was read once"));
        }
        drop((last, seen));
        if !skipped.is_empty() {
            skipped_glifs.insert(dir.as_str(), Value::Dict(skipped));
        }
        contents_kept.insert(dir.as_str(), Value::Dict(contents));
    }
    if !skipped_glifs.is_empty() {
        master.extra.push(Family::Ufo, SKIPPED, Value::Dict(skipped_glifs));
    }
    master.extra.push(Family::Ufo, "contents", Value::Dict(contents_kept));
    if !missing_dirs.is_empty() {
        master.extra.push(Family::Ufo, "missingLayers", Value::Array(Array { items: missing_dirs, ..Default::default() }));
    }
    if !layerinfo.is_empty() {
        master.extra.push(Family::Ufo, "layerinfo", Value::Dict(layerinfo));
    }
    master.extra.push(Family::Ufo, "glifStyle", glif_style.unwrap_or_else(Style::fonttools).to_value());

    // Backgrounds: a glyph of `public.background` is the master layer's background, one of
    // `<name>.background` that of the layer `<name>`. Then the vertical origins, measured from
    // the ascender as the reference measures them. A glyph's master layer comes first.
    let frame = vertical_frame(&font_info.params, &metrics);
    let vhea = VHEA_PARAMS.iter().all(|n| font_info.params.get(n).is_some());
    for g in &mut glyphs {
        attach_backgrounds(g, master_id);
        for l in &mut g.layers {
            type_vertical(l, frame);
            // A GLIF without a height has height 0, which ufo2ft and fontc write when the font
            // has vertical metrics. The model's "no height" is the default height.
            if vhea
                && l.id == master_id
                && l.info.vert_width.is_none()
                && ufo_get(&l.extra, "defaultHeight").is_none()
                && ufo_get(&l.extra, "height").is_none()
            {
                l.info.vert_width = Some(0.0);
            }
        }
        g.layers.sort_by_key(|l| l.id != master_id);
    }
    // Glyph order: the lib's order first, then the rest as `contents.plist` lists them.
    let mut ordered: Vec<Glyph> = Vec::with_capacity(glyphs.len());
    let mut slots: Vec<Option<Glyph>> = glyphs.into_iter().map(Some).collect();
    for name in &order {
        if let Some(&i) = index.get(name)
            && let Some(slot) = slots.get_mut(i)
            && let Some(g) = slot.take()
        {
            ordered.push(g);
        }
    }
    ordered.extend(slots.into_iter().flatten());
    // Production names and OpenType categories.
    let (ps_names, ot_categories) = (name_map(ps_names.as_ref()), name_map(ot_categories.as_ref()));
    for g in &mut ordered {
        let says = |map: &HashMap<&str, &str>| map.get(g.name.as_str()).map(|v| (*v).to_string());
        let (production, category) = (says(&ps_names), says(&ot_categories));
        if production.is_some() {
            g.info.production = production;
        }
        if category.is_some() {
            g.info.opentype_category = category;
        }
    }

    // Kerning groups, other groups and kerning. A UFO 2's kerning groups get their UFO 3 names.
    let groups = plists.dict(GROUPS)?;
    let kerning_dict = plists.dict(KERNING)?;
    let renames = match (&groups, file_version) {
        (Some(g), 1 | 2) => {
            let names: HashSet<&str> = ordered.iter().map(|g| g.name.as_str()).collect();
            kerning::ufo2_renames(g, kerning_dict.as_ref(), &names)
        }
        _ => kerning::Renames::default(),
    };
    let mut other_groups = Vec::new();
    if let Some(groups) = &groups {
        let nameless: Vec<String> =
            groups.entries.iter().map(|(k, _)| k.as_str()).filter(|k| ["", KERN1, KERN2].contains(k)).map(|k| format!("`{k}`")).collect();
        if !nameless.is_empty() {
            warnings.push(format!("{GROUPS} has groups without a name of their own: {}", listed(&nameless)));
        }
        let read = kern_sides(groups, &renames);
        let mut doubled = Vec::new();
        for g in &mut ordered {
            let Some(sides) = read.sides.get(g.name.as_str()) else { continue };
            g.kern_groups.right = sides.right.clone();
            g.kern_groups.left = sides.left.clone();
            if sides.doubled {
                doubled.push(g.name.clone());
            }
        }
        if !doubled.is_empty() {
            warnings.push(format!(
                "{GROUPS} puts glyphs in more than one kerning group of a side; each was read in the first alone, and saving takes it out of the others: {}",
                listed(&doubled)
            ));
        }
        other_groups = read.others;
    }
    if let Some(groups) = groups {
        master.extra.push(Family::Ufo, GROUPS, Value::Dict(groups));
    }
    let mut kerning = MasterKerning { master: master_id.to_string(), firsts: Vec::new() };
    if let Some(k) = kerning_dict {
        for (first, seconds) in &k.entries {
            let seconds = seconds.as_dict().ok_or_else(|| bad(KERNING, format!("`{}` does not map to a dictionary", first.as_str())))?;
            let side = renames.new_name(true, first.as_str()).unwrap_or(first.as_str());
            let mut f = KernFirst { first: side.to_string(), seconds: Vec::with_capacity(seconds.len()) };
            for (second, value) in &seconds.entries {
                let v = as_f64(value).ok_or_else(|| bad(KERNING, format!("the pair `{}` `{}` has no number", first.as_str(), second.as_str())))?;
                f.seconds.push((renames.new_name(false, second.as_str()).unwrap_or(second.as_str()).to_string(), v));
            }
            kerning.firsts.push(f);
        }
        master.extra.push(Family::Ufo, KERNING, Value::Dict(k));
    }

    let file_features = match files.get(FEATURES) {
        Some(bytes) => match std::str::from_utf8(bytes) {
            Ok(t) => Some(t.to_string()),
            Err(_) => {
                warnings.push(format!("{FEATURES} is not UTF-8 text and was not read; it is kept, and replaced when the font gets feature code"));
                None
            }
        },
        None => None,
    };
    if file_features.is_some() {
        consumed.insert(FEATURES.to_string());
    }
    let features = ufo1_features.or(file_features);
    for f in [METAINFO, FONTINFO, GROUPS, KERNING, LAYERCONTENTS] {
        consumed.insert(f.to_string());
    }
    if ufo_get(&master.extra, LIB).is_some() {
        consumed.insert(LIB.to_string());
    }
    if !plists.styles.is_empty() {
        master.extra.push(Family::Ufo, "plistStyles", Value::Dict(plists.styles));
    }
    let mut rest = BTreeMap::new();
    for (path, bytes) in files {
        if !consumed.contains(path) {
            rest.insert(path.clone(), Arc::from(bytes.as_slice()));
        }
    }
    Ok(ReadUfo {
        master,
        family_name,
        units_per_em,
        version_major,
        version_minor,
        note,
        info: font_info,
        design,
        design_raw,
        metrics,
        features,
        groups: other_groups,
        glyphs: ordered,
        kerning,
        files: rest,
        format_version,
        warnings,
        own_layer,
    })
}

/// The place in `list` of the layer `name`: the default layer first where it has that name.
pub(crate) fn named_layer(list: &[(String, String)], name: &str) -> Option<usize> {
    list.iter().position(|(n, d)| n == name && d == DEFAULT_DIR).or_else(|| list.iter().position(|(n, _)| n == name))
}

/// The UFO layer that holds the master layers' backgrounds.
pub(crate) const BACKGROUND: &str = "public.background";
/// What a background's UFO layer name adds to its layer's.
pub(crate) const BACKGROUND_SUFFIX: &str = ".background";
/// The layer extra key (designspace family) of a master layer whose background goes to a UFO
/// layer other than `public.background`.
pub(crate) const BACKGROUND_LAYER: &str = "backgroundLayer";

/// The ascender and descender a layer's vertical metrics are measured from: the `typoAscender`
/// and `typoDescender` parameters, else the ascender and descender metrics (glyphsLib's
/// `_get_typo_ascender_descender`).
type Frame = (Option<f64>, Option<f64>);

fn vertical_frame(params: &glyphcraft_model::Params, metrics: &[(&str, f64)]) -> Frame {
    let one = |param: &str, kind: &str| {
        let p = params.get(param).and_then(|v| match v {
            Value::String(s) => s.as_str().trim().parse::<f64>().ok(),
            v => v.as_num().map(Num::as_f64),
        });
        p.or_else(|| metrics.iter().find(|(k, _)| *k == kind).map(|(_, v)| *v)).filter(|v| v.is_finite())
    };
    (one("typoAscender", metric::ASCENDER), one("typoDescender", metric::DESCENDER))
}

/// [`vertical_frame`] of `master` in the model.
fn model_frame(font: &Font, master: &Master) -> Frame {
    let info = Info { params: font.info.params.clone(), ..Default::default() };
    let own = Info { params: master.params.clone(), ..Default::default() };
    let params = fontinfo::effective(&info, &own).params;
    let metrics: Vec<(&str, f64)> =
        [metric::ASCENDER, metric::DESCENDER].into_iter().filter_map(|k| font.metric(master, k).map(|m| (k, m.pos))).collect();
    vertical_frame(&params, &metrics)
}

/// The vertical advance a layer of `master` has when it states none: the typographic ascender
/// minus the descender, as glyphsLib measures it.
pub fn default_vertical_width(font: &Font, master: &Master) -> Option<f64> {
    default_height(model_frame(font, master))
}

/// The default advance height: the ascender minus the descender.
fn default_height((a, d): Frame) -> Option<f64> {
    Some(a? - d?)
}

/// A lib's `public.verticalOrigin` as the reference's vertical origin (the ascender minus it),
/// when it is not the ascender itself (the default), the ascender is known and the subtraction
/// gives the lib's number back exactly.
fn vertical_origin_of(lib: Option<&Dict>, ascender: Option<f64>) -> Option<f64> {
    let y = lib?.get(glif::VERTICAL_ORIGIN)?.as_num()?.as_f64();
    let a = ascender?;
    let o = a - y;
    (y.is_finite() && y != a && o.abs() <= glyphcraft_model::MAX_COORDINATE && a - o == y).then_some(o)
}

/// The parameters that make a UFO vertical for ufo2ft: its `openTypeVheaVertTypo…` keys.
const VHEA_PARAMS: [&str; 3] = ["vheaVertAscender", "vheaVertDescender", "vheaVertLineGap"];

/// Reads the vertical metrics as glyphsLib's `to_glyphs_glyph_height_and_vertical_origin` does:
/// a height that is the default and a vertical origin at the ascender are no values (the file's
/// own stay, `defaultHeight` marking the height).
fn type_vertical(l: &mut Layer, frame: Frame) {
    if l.info.vert_width.is_some() && l.info.vert_width == default_height(frame) {
        l.info.vert_width = None;
        l.extra.push(Family::Ufo, "defaultHeight", Value::Bool(true));
    }
    if let Some(o) = vertical_origin_of(ufo_get(&l.extra, "lib").and_then(Value::as_dict), frame.0) {
        l.info.vert_origin = Some(o);
    }
    l.info.tidy();
}

/// Whether glyphsLib treats the font as vertical (`_is_vertical`): the font or a master has the
/// three `vhea` parameters (either spelling of each), or a master layer has a vertical metric.
pub(crate) fn is_vertical(font: &Font) -> bool {
    let pairs =
        [["vheaVertAscender", "vheaVertTypoAscender"], ["vheaVertDescender", "vheaVertTypoDescender"], ["vheaVertLineGap", "vheaVertTypoLineGap"]];
    let all = |p: &glyphcraft_model::Params| pairs.iter().all(|pair| pair.iter().any(|n| p.get(n).is_some()));
    if all(&font.info.params) || font.masters.iter().any(|m| all(&m.params)) {
        return true;
    }
    let masters: HashSet<&str> = font.masters.iter().map(|m| m.id.as_str()).collect();
    font.glyphs
        .iter()
        .flat_map(|g| g.layers.iter())
        .any(|l| masters.contains(l.id.as_str()) && (l.info.vert_width.is_some() || l.info.vert_origin.is_some()))
}

/// Moves the glyphs of background layers into the backgrounds of their layers: `public.background`
/// to the master layer, `<name>.background` to the layer named `<name>` (glyphsLib's
/// `to_glyphs_layer`). A background whose layer is missing or has one stays a layer, and so does one that says it is a layer
/// of its own, whatever its name.
fn attach_backgrounds(g: &mut Glyph, master_id: &str) {
    let mut i = 0;
    while i < g.layers.len() {
        let target = match g.layers.get(i).filter(|l| !l.is_background_layer()).and_then(|l| l.info.name.as_deref()) {
            Some(BACKGROUND) => g.layers.iter().position(|f| f.id == master_id && f.master == master_id),
            Some(n) => n
                .strip_suffix(BACKGROUND_SUFFIX)
                .and_then(|fg| g.layers.iter().position(|f| !f.is_master_layer() && f.master == master_id && f.info.name.as_deref() == Some(fg))),
            None => None,
        };
        match target.filter(|&t| t != i && g.layers.get(t).is_some_and(|f| f.info.background.is_none())) {
            Some(t) => {
                let bg = background_of(g.layers.remove(i));
                let t = if t > i { t - 1 } else { t };
                if let Some(f) = g.layers.get_mut(t) {
                    f.info.background = Some(bg);
                }
            }
            None => i += 1,
        }
    }
}

/// A background layer's GLIF as a background: shapes, anchors, guides and image as fields; the
/// advance (`width`, `height`) and everything the GLIF reader kept in its `Extra`.
pub(crate) fn background_of(l: Layer) -> glyphcraft_model::Background {
    let mut extra = l.extra;
    if l.width != 0.0 {
        extra.push(Family::Ufo, "width", num_value(l.width));
    }
    if let Some(h) = l.info.vert_width {
        extra.push(Family::Ufo, "height", num_value(h));
    }
    glyphcraft_model::Background {
        shapes: l.shapes,
        anchors: l.anchors,
        guides: l.info.guides.clone(),
        image: l.info.image.clone(),
        extra,
        ..Default::default()
    }
}

/// A background as the layer its GLIF is written from (the inverse of [`background_of`]). Its
/// width is the file's, else the one a `.glyphs` file states in the background's user data
/// (glyphsLib's `backgroundWidth`); its user data is its lib but the keys
/// [`crate::glyphkeys`] typed. `over` is the width of the layer it belongs to, whose sidebearings
/// its guides are referenced to.
pub(crate) fn background_layer(b: &glyphcraft_model::Background, master: &str, over: f64) -> Layer {
    let number = |k: &str| ufo_get(&b.extra, k).and_then(Value::as_num).map(|n| n.as_f64());
    let mut l = Layer::new(master, number("width").or_else(|| glyphkeys::background_width(b)).unwrap_or(0.0));
    l.id = format!("{master}#{BACKGROUND}");
    l.shapes = b.shapes.clone();
    l.anchors = b.anchors.clone();
    l.info.guides = b.guides.iter().map(|g| glyphcraft_model::guide_follow::placed(g, glyphcraft_model::guide_follow::Holder::Layer, over)).collect();
    l.info.image = b.image.clone();
    l.info.vert_width = number("height").filter(|h| h.abs() <= glyphcraft_model::MAX_COORDINATE);
    if let Some(lib) = ufo_get(&b.extra, "lib").and_then(Value::as_dict) {
        l.info.user_data = glyphkeys::untyped_user_data(lib, |k| glyphkeys::background_typed(b, k));
    }
    let typed_height = l.info.vert_width.is_some();
    for e in b.extra.iter().filter(|e| !(e.family == Family::Ufo && (e.key.as_str() == "width" || e.key.as_str() == "height" && typed_height))) {
        l.extra.push(e.family, e.key.as_str(), e.value.clone());
    }
    l.info.tidy();
    l
}

/// The background a layer holds itself as a layer of its own that lies in `master`, with what the file it was read from says
/// of it in every format. The caller names it and gives it its id and width.
pub fn background_on_its_own(b: glyphcraft_model::Background, master: &str) -> Layer {
    let mut l = background_layer(&b, master, 0.0);
    let info = &mut *l.info;
    if let Some(Value::Dict(data)) = l.extra.remove(Family::Glyphs, "userData") {
        for (key, value) in data.entries {
            if info.user_data.get(key.as_str()).is_none() {
                info.user_data.0.insert(key, value);
            }
        }
    }
    (info.guides, info.hints, info.annotations) = (b.guides, b.hints, b.annotations);
    l
}

fn int_of(n: Num) -> Option<i64> {
    match n {
        Num::Int(i) => Some(i),
        // A whole number written as a real.
        #[allow(clippy::cast_possible_truncation)]
        Num::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => Some(f as i64),
        Num::Float(_) => None,
    }
}

/// A version number as the model holds it: 0 for one it has no place for, which the writer keeps
/// as the file has it.
fn read_version(v: Option<&Value>) -> u16 {
    v.and_then(Value::as_num).and_then(int_of).and_then(|v| u16::try_from(v).ok()).unwrap_or(0)
}

fn is_plain_file(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

fn is_plain_dir(name: &str) -> bool {
    is_plain_file(name)
}

/// The order of a UFO document's metric kinds: the `fontinfo.plist` metrics, with the baseline,
/// which has no key, after the x-height (as the reference orders them).
const KIND_ORDER: [&str; 6] = [metric::ASCENDER, metric::CAP_HEIGHT, metric::X_HEIGHT, metric::BASELINE, metric::DESCENDER, metric::ITALIC_ANGLE];

/// The metric kinds of a document made of these UFOs, in [`KIND_ORDER`]: every kind a file has,
/// and the baseline when a zone at 0 has no metric of its file to be the overshoot of.
pub(crate) fn metric_kinds<'a>(read: impl Iterator<Item = &'a ReadUfo> + Clone) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = Vec::new();
    for r in read.clone() {
        for (k, _) in &r.metrics {
            if !kinds.contains(k) {
                kinds.push(k);
            }
        }
    }
    let baseline = read.into_iter().any(|r| {
        r.design.zones.iter().any(|z| z.pos == 0.0 && z.size != 0.0) && !r.metrics.iter().any(|(k, v)| *k != metric::ITALIC_ANGLE && *v == 0.0)
    });
    if baseline {
        kinds.push(metric::BASELINE);
    }
    kinds.sort_by_key(|k| KIND_ORDER.iter().position(|m| m == k));
    kinds
}

/// How many horizontal and vertical stems the font's stem definitions have: those of the first
/// UFO in `read` with any.
pub(crate) fn stem_counts<'a>(mut read: impl Iterator<Item = &'a ReadUfo>) -> (usize, usize) {
    read.find(|r| !r.design.stems_h.is_empty() || !r.design.stems_v.is_empty()).map_or((0, 0), |r| (r.design.stems_h.len(), r.design.stems_v.len()))
}

/// The font's stem definitions for UFO masters: unnamed, the horizontal ones first.
pub(crate) fn stem_defs((h, v): (usize, usize)) -> Defs<StemDef> {
    (0..h + v).map(|i| StemDef { horizontal: i < h, ..Default::default() }).collect()
}

/// Puts a UFO's design values on its master, for a document whose metric kinds are `kinds` and
/// whose stems are `stems` ([`stem_counts`]). A zone at a position one of the file's metrics (or
/// the baseline) has becomes that metric's overshoot, the first such metric without one; a zone
/// of size 0 and the rest stay zones. Stems the definitions cannot hold (another count) are kept
/// as written, as the master's parameters.
pub(crate) fn place_design(
    master: &mut Master,
    metrics: &[(&'static str, f64)],
    design: Design,
    raw: Vec<Param>,
    kinds: &[&'static str],
    stems: (usize, usize),
) {
    let has = |k: &str| k == metric::BASELINE || metrics.iter().any(|(m, _)| *m == k);
    let mut values: Vec<MetricValue> =
        kinds.iter().map(|k| MetricValue { pos: metrics.iter().find(|(m, _)| m == k).map_or(0.0, |(_, v)| *v), over: 0.0 }).collect();
    let mut zones = Vec::new();
    for z in design.zones {
        let at = kinds.iter().zip(values.iter()).position(|(k, v)| *k != metric::ITALIC_ANGLE && has(k) && v.pos == z.pos && v.over == 0.0);
        match at.filter(|_| z.size != 0.0).and_then(|i| values.get_mut(i)) {
            Some(v) => v.over = z.size,
            None => zones.push(z),
        }
    }
    // Trailing metrics the file does not have stay absent, so a compile gives them the format's
    // default (ufo2ft's, which fontc follows for that UFO alone) rather than 0. One the file
    // lacks before one it has is 0: a value list has no gaps.
    let stated = kinds.iter().zip(values.iter()).rposition(|(k, v)| if *k == metric::BASELINE { v.over != 0.0 } else { has(k) });
    values.truncate(stated.map_or(0, |i| i + 1));
    master.metric_values = Keyed::as_read(values);
    master.zones = zones;
    master.guides = design.guides;
    master.params.0.extend(raw);
    let counts = (design.stems_h.len(), design.stems_v.len());
    if counts == stems || counts == (0, 0) {
        master.stem_values = Keyed::as_read(design.stems_h.into_iter().chain(design.stems_v).collect());
    } else {
        let kept = ufo_get(&master.extra, FONTINFO).and_then(Value::as_dict).cloned().unwrap_or_default();
        for key in [design::STEMS_H, design::STEMS_V] {
            let already = master.params.0.iter().any(|p| p.name == key && fontinfo::is_raw(p));
            if let Some(v) = kept.get(key).filter(|_| !already) {
                master.params.0.push(fontinfo::raw_param(key, v));
            }
        }
    }
}

/// Reads a single UFO as a document with one master.
pub fn read(files: &Files) -> Result<Font> {
    read_reporting(files).map(|(font, _)| font)
}

/// [`read`], with warnings about what was read in a plainer form than the files allow.
pub fn read_reporting(files: &Files) -> Result<(Font, Vec<String>)> {
    let (mut font, mut warnings) = read_plain(files)?;
    let id = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
    warnings.extend(ownkeys::unstow(&mut font, Doc::Ufo(&id)));
    Ok((font, warnings))
}

/// [`read_reporting`] with GlyphCraft's own lib keys ([`crate::ownkeys`]) left in the user data.
pub(crate) fn read_plain(files: &Files) -> Result<(Font, Vec<String>)> {
    // The master id glyphsLib keeps in the lib, else the reader's own.
    let lib = read_plist(files, LIB).ok().flatten().and_then(|d| match d.root {
        Value::Dict(d) => Some(d),
        _ => None,
    });
    let master_id = lib.as_ref().and_then(libkeys::single_master_id).unwrap_or_else(|| libkeys::SINGLE_MASTER_ID.to_string());
    let mut r = read_master(files, &master_id)?;
    let kinds = metric_kinds(std::iter::once(&r));
    let stems = stem_counts(std::iter::once(&r));
    let metrics: Defs<MetricDef> = kinds.iter().map(|k| MetricDef::new(k)).collect();
    let mut master = r.master;
    place_design(&mut master, &r.metrics, std::mem::take(&mut r.design), std::mem::take(&mut r.design_raw), &kinds, stems);
    let units_per_em = units_per_em(r.units_per_em)?;
    let features = r.features.as_deref().map(crate::features::read).unwrap_or_default();
    let groups = std::mem::take(&mut r.groups);
    let mut font = Font {
        source: Source { format: SourceFormat::Ufo, ufo_version: Some(r.format_version), ..Default::default() },
        family_name: r.family_name.unwrap_or_default(),
        units_per_em,
        version_major: r.version_major,
        version_minor: r.version_minor,
        axes: Default::default(),
        metrics,
        stems: stem_defs(stems),
        numbers: Default::default(),
        masters: Arc::new(vec![master]),
        instances: Arc::default(),
        glyphs: GlyphTable::from_glyphs(r.glyphs.into_iter().map(Arc::new).collect()),
        info: Arc::new(FontInfo { properties: r.info.properties, params: r.info.params, date: r.info.date, ..Default::default() }),
        kerning: Arc::new(Kerning {
            ltr: if r.kerning.firsts.is_empty() { KernTable::default() } else { KernTable::new(vec![r.kerning]) },
            ..Default::default()
        }),
        features: Arc::new(features),
        groups: Arc::new(groups),
        display_strings: Arc::default(),
        note: r.note.unwrap_or_default(),
        files: Arc::new(FileStore(r.files)),
        bitmap_strikes: Arc::default(),
        scans: Arc::default(),
        extra: Arc::default(),
    };
    // A master added to it later states its lists whole.
    glyphcraft_model::master_lists::mark_stated_whole(Arc::make_mut(&mut font.extra));
    let mut warnings = r.warnings;
    warnings.extend(crate::shapedata::read(&mut font));
    glyphkeys::read(&mut font, &master_id);
    glyphcraft_model::mark_widths::MarkWidths::keep_stated(&mut font);
    warnings.extend(crate::shapedata::read_images(&mut font));
    libkeys::read(&mut font, false, &master_id);
    warnings.extend(crate::uvs::read(&mut font, &master_id));
    warnings.extend(glyphkeys::read_warnings(&font));
    warnings.extend(crate::colorkeys::read(&mut font));
    warnings.extend(crate::ttkeys::read_warnings(&font));
    warnings.extend(crate::pskeys::read_warnings(&font));
    crate::gdef::strip_derived(&mut font, &master_id);
    font.check()?;
    Ok((font, warnings))
}

/// The model's units per em for a UFO's `unitsPerEm` (1000 when it has none; rounded).
pub(crate) fn units_per_em(v: Option<f64>) -> Result<u16> {
    let upm = v.unwrap_or(1000.0).round();
    if (1.0..=f64::from(u16::MAX)).contains(&upm) {
        // In range, so the conversion is exact.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Ok(upm as u16)
    } else {
        Err(bad(FONTINFO, format!("unitsPerEm {upm} is out of range")))
    }
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

/// Sets `key` in a dictionary to `new`: the kept value stays when it means the same (equality
/// ignores spelling, and `500` equals `500.0`), `None` removes the key, and a new key goes in
/// sorted position, as fontTools sorts keys.
pub(crate) fn patch(d: &mut Dict, key: &str, new: Option<Value>) {
    let at = d.entries.iter().position(|(k, _)| k.as_str() == key);
    match (at, new) {
        (Some(i), None) => {
            d.remove_at(i);
        }
        (Some(i), Some(v)) => {
            if let Some((_, old)) = d.entries.get_mut(i)
                && *old != v
            {
                *old = v;
            }
        }
        (None, Some(v)) => {
            let i = d.entries.iter().position(|(k, _)| k.as_str() > key).unwrap_or(d.entries.len());
            d.insert_at(i, key, v);
        }
        (None, None) => {}
    }
}

/// [`patch`] for each of many keys, in one pass over the dictionary and the removals first. The last
/// change of a key counts, and `None` removes every entry of a key that repeats.
pub(crate) fn patch_all(d: &mut Dict, changes: impl IntoIterator<Item = (String, Option<Value>)>) {
    let mut changes: BTreeMap<String, Option<Value>> = changes.into_iter().collect();
    if changes.is_empty() {
        return;
    }
    d.retain(|k, _| !matches!(changes.get(k), Some(None)));
    changes.retain(|_, v| v.is_some());
    for (k, old) in &mut d.entries {
        if let Some(Some(v)) = changes.remove(k.as_str())
            && *old != v
        {
            *old = v;
        }
    }
    // A new key goes before the first greater one, also where the entries are not sorted: that is
    // the first place where the greatest key so far is greater.
    let mut greatest = "";
    let mut so_far: Vec<&str> = Vec::with_capacity(d.entries.len());
    for (k, _) in &d.entries {
        greatest = greatest.max(k.as_str());
        so_far.push(greatest);
    }
    let new: Vec<(usize, Str, Value)> =
        changes.into_iter().filter_map(|(k, v)| Some((so_far.partition_point(|g| *g <= k.as_str()), Str::from(k), v?))).collect();
    d.insert_all(new);
}

/// The entries of a dictionary of strings by key, the first of a key that repeats.
fn name_map(d: Option<&Dict>) -> HashMap<&str, &str> {
    let mut out = HashMap::new();
    for (k, v) in d.into_iter().flat_map(|d| &d.entries) {
        if let Some(v) = v.as_str() {
            out.entry(k.as_str()).or_insert(v);
        }
    }
    out
}

/// The map `key` of a master's kept font lib.
fn lib_map<'m>(m: &'m Master, key: &str) -> HashMap<&'m str, &'m str> {
    name_map(kept_lib(m, key).and_then(Value::as_dict))
}

/// The names in the list `key` of a master's kept font lib.
fn lib_names<'m>(m: &'m Master, key: &str) -> HashSet<&'m str> {
    kept_lib(m, key).and_then(Value::as_array).into_iter().flat_map(|a| &a.items).filter_map(Value::as_str).collect()
}

fn kept_lib<'m>(m: &'m Master, key: &str) -> Option<&'m Value> {
    ufo_get(&m.extra, LIB).and_then(Value::as_dict).and_then(|d| d.get(key))
}

/// Which glyphs the font-wide lists of a master's UFO (`public.glyphOrder`, the export list, the
/// name maps, `groups.plist`) speak for. A UFO that was read speaks for the glyphs it has files
/// for: a glyph only another source has is not missing from its lists, and a name it lists
/// without a file is its own business. A new UFO speaks for every glyph.
struct Scope<'a> {
    font: &'a Font,
    from_ufo: bool,
    /// The ids of the masters this UFO holds: its own, and those stored as its layers.
    ids: Vec<&'a str>,
    /// The glyphs the UFO had files for when read, and the copies made of glyphs since.
    read: HashSet<&'a str>,
}

/// The glyphs a master's UFO had files for when read, by the names they have now, as the kept lists name
/// them, and the copies made of glyphs since.
fn names_read(master: &Master) -> HashSet<&str> {
    let dirs = |key: &str| ufo_get(&master.extra, key).and_then(Value::as_dict).into_iter().flat_map(|d| &d.entries);
    let mut read: HashSet<&str> = HashSet::new();
    for (dir, contents) in dirs("contents") {
        let skipped: HashSet<&str> = dirs(SKIPPED)
            .filter(|(d, _)| d.as_str() == dir.as_str())
            .flat_map(|(_, s)| s.as_dict().into_iter().flat_map(|s| &s.entries))
            .map(|(n, _)| n.as_str())
            .collect();
        let names = contents.as_dict().into_iter().flat_map(|c| &c.entries).map(|(n, _)| n.as_str());
        read.extend(names.filter(|n| !skipped.contains(n)));
    }
    let renamed: Vec<(&str, &str)> = ufo_kept::renamed(&master.extra).collect();
    let now: Vec<&str> = renamed.iter().filter(|(_, was)| was.is_empty() || read.contains(was)).map(|(now, _)| *now).collect();
    for (_, was) in &renamed {
        read.remove(was);
    }
    read.extend(now);
    read
}

impl<'a> Scope<'a> {
    fn new(font: &'a Font, master: &'a Master) -> Self {
        fn file(m: &Master) -> Option<&str> {
            m.extra.get(Family::Designspace, "filename").and_then(Value::as_str)
        }
        let held = crate::designspace::ufo_of(font, master);
        let in_layer = |m: &&'a Master| {
            m.extra.get(Family::Designspace, "layer").is_some()
                && file(m).zip(held).is_some_and(|(a, b)| crate::designspace::same_place(a, b))
                && crate::designspace::ufo_of(font, m) == held
        };
        Scope {
            font,
            from_ufo: read_from_ufo(master),
            ids: std::iter::once(master).chain(font.masters.iter().filter(in_layer)).map(|m| m.id.as_str()).collect(),
            read: names_read(master),
        }
    }

    /// Whether the UFO speaks for `g`.
    fn holds(&self, g: &Glyph) -> bool {
        !self.from_ufo || g.layers.iter().any(|l| self.ids.contains(&l.master.as_str()))
    }

    /// Whether `name`, which a list of the UFO has, is none of the model's business: no glyph
    /// this UFO has a file for, nor one it had when it was read.
    fn foreign(&self, name: &str) -> bool {
        match self.font.glyph(name) {
            Some(g) => !self.holds(g),
            None => !self.read.contains(name),
        }
    }
}

/// The [`Scope`]s one master's font-wide lists are written with.
///
/// The model holds one value per glyph for what every UFO of a designspace can say differently
/// (kerning groups, export, production name, class): that of the first UFO that has the glyph, the
/// default source's before the others'. Every other master that was read from a UFO
/// ([`Scopes::keeps_own`]) keeps its own value for every glyph whose value was not edited: the
/// UFO the value came from still says what the model says. An edited value is every master's.
///
/// Which UFO that was, the font records when it is read ([`ufo_kept::READ_FROM`]), and it stays so when
/// sources are removed or put in another order, or another one is made the default. Without a record
/// the masters are asked as they are now.
struct Scopes<'a> {
    own: Scope<'a>,
    /// That of the first of `bases`, while it is a master of the font.
    default: Option<Scope<'a>>,
    /// Whether the master may keep lists of its own.
    keeps_own: bool,
    /// The sources whose UFOs the glyphs' values were read from, first the one read as the default.
    bases: Vec<Cow<'a, Master>>,
    /// The place in `bases` of the glyphs read from another source than the first.
    base_of: HashMap<&'a str, usize>,
}

impl<'a> Scopes<'a> {
    /// `default` is the document's default master now. `recorded`: whether the font's record counts, as
    /// for the sources of a designspace. A UFO of its own says what the font does.
    fn new(font: &'a Font, master: &'a Master, default: &'a Master, recorded: bool) -> Self {
        let own = Scope::new(font, master);
        let read = if recorded { ufo_kept::default_source(font) } else { None };
        let has_record = read.is_some();
        let first = read.unwrap_or(Cow::Borrowed(default));
        let (default, is_first) = match &first {
            Cow::Borrowed(d) => (Some(Scope::new(font, d)), d.id == master.id),
            Cow::Owned(_) => (None, false),
        };
        let keeps_own = !is_first && own.from_ufo;
        let mut base_of = HashMap::new();
        let mut bases = Vec::new();
        if has_record {
            let mut places: HashMap<&str, usize> = HashMap::new();
            for g in font.glyphs.iter() {
                let id = ufo_kept::glyph_source(g, "");
                if id.is_empty() || id == first.id {
                    continue;
                }
                let at = *places.entry(id).or_insert_with(|| {
                    // A source nothing is known of: the glyph was pasted from another font.
                    let Some(source) = ufo_kept::source(font, id) else { return 0 };
                    bases.push(source);
                    bases.len()
                });
                base_of.insert(g.name.as_str(), at);
            }
        } else if keeps_own {
            let lacks = |g: &&Glyph| own.holds(g) && !default.as_ref().is_some_and(|d| d.holds(g));
            let not_default: Vec<&'a Glyph> = font.glyphs.iter().map(|g| &**g).filter(lacks).collect();
            if !not_default.is_empty() {
                let is_layer = |m: &Master| m.extra.get(Family::Designspace, "layer").is_some();
                let mut scopes: Vec<Scope<'a>> = Vec::new();
                for m in font.masters.iter().take_while(|m| m.id != master.id).filter(|m| !is_layer(m) && read_from_ufo(m)) {
                    scopes.push(Scope::new(font, m));
                    bases.push(Cow::Borrowed(m));
                }
                bases.push(Cow::Borrowed(master));
                let base = |g: &Glyph| scopes.iter().position(|s| s.holds(g)).unwrap_or(scopes.len()) + 1;
                base_of.extend(not_default.into_iter().map(|g| (g.name.as_str(), base(g))));
            }
        }
        bases.insert(0, first);
        Scopes { own, default, keeps_own, bases, base_of }
    }

    /// The source the font's own values were read from.
    fn first(&self) -> Option<&Master> {
        self.bases.first().map(|m| &**m)
    }

    /// The place in [`Scopes::bases`] of the source whose UFO the values of `g` were read from.
    fn base(&self, g: &Glyph) -> usize {
        self.base_of.get(g.name.as_str()).copied().unwrap_or(0)
    }

    /// The kerning groups an edit gave `g`, `read` being what the `groups.plist` of each of
    /// [`Scopes::bases`] says. `None` when neither side was edited.
    fn edits<'g>(&self, read: &[ReadGroups<'_>], g: &'g Glyph) -> Option<SideEdits<'g>> {
        let was = read.get(self.base(g)).and_then(|r| r.sides.get(g.name.as_str()));
        let now = &g.kern_groups;
        let first = (was.and_then(|s| s.right.as_ref()) != now.right.as_ref()).then_some(now.right.as_deref());
        let second = (was.and_then(|s| s.left.as_ref()) != now.left.as_ref()).then_some(now.left.as_deref());
        (first.is_some() || second.is_some()).then_some(SideEdits { first, second })
    }

    /// Whether the UFO of the source read as the default speaks for `g`.
    fn first_holds(&self, g: &Glyph) -> bool {
        self.default.as_ref().map_or_else(|| self.base(g) == 0, |d| d.holds(g))
    }

    /// The glyphs the master's lists speak for.
    fn held(&self) -> impl Iterator<Item = &'a Glyph> {
        self.own.font.glyphs.iter().map(|g| &**g).filter(|g| self.own.holds(g))
    }
}

/// `model`, with the names of `kept` that `stays` picks, each after the name it followed.
fn with_foreign_names(model: &[String], kept: &[String], stays: impl Fn(&str) -> bool) -> Vec<String> {
    let placed: HashSet<&str> = model.iter().map(String::as_str).collect();
    let (mut after, mut seen): (HashMap<Option<&str>, Vec<&str>>, HashSet<&str>) = (HashMap::new(), HashSet::new());
    let mut last = None;
    for n in kept.iter().map(String::as_str) {
        if placed.contains(n) {
            last = Some(n);
        } else if stays(n) && seen.insert(n) {
            after.entry(last).or_default().push(n);
        }
    }
    let first = after.remove(&None).unwrap_or_default();
    let rest = model.iter().map(String::as_str).flat_map(|n| std::iter::once(n).chain(after.get(&Some(n)).into_iter().flatten().copied()));
    first.into_iter().chain(rest).map(str::to_string).collect()
}

/// What a master's `public.glyphOrder` becomes.
enum Order {
    /// It stays as read; a UFO that had none gets none.
    AsRead,
    /// The master's own list, without the glyphs that were deleted and with the new ones.
    Own(Vec<String>),
    /// The model's order, in place of a list of the master's own that differed from the default
    /// source's when `replaces_own` is set.
    Model { names: Vec<String>, replaces_own: bool },
}

/// The glyph order of a master. Reading puts the glyphs the default source's list names first, in
/// its order (it may name glyphs the font lacks and leave some out, as the specification allows), so
/// the list agrees with the model while those glyphs still lead the model's order. While it does,
/// every list stays as read. Otherwise the default source's list is made from the model, names of
/// glyphs the UFO never had staying in their places, and so is a list that was the same as it.
///
/// A master with another list keeps its order through new, deleted and renamed glyphs: a new glyph
/// goes after the glyph it follows in the model. Only when the glyphs were put in another order does
/// it get the model's.
///
/// The glyphs a designspace makes of alternate layers stay out of a new list, as glyphsLib leaves
/// them out. So do the layer glyphs of full-colour layers, which are not in the model's order at all.
fn order_of(font: &Font, master: &Master, scopes: &Scopes<'_>) -> Order {
    let list = |m: &Master| kept_lib(m, GLYPH_ORDER).map(|v| strings(Some(v)));
    let from_ufo = read_from_ufo(master);
    let made = |g: &Glyph| g.extra.get(Family::Designspace, crate::designspace::BRACKET_GLYPH).is_some() || crate::colorglyphs::is_generated(g);
    let order = font.glyphs.iter().filter(|g| !crate::colorglyphs::is_generated(g) && scopes.first_holds(g));
    let place: HashMap<&str, usize> = order.enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let agrees = |kept: &[String]| {
        let mut seen = HashSet::new();
        let listed = kept.iter().filter_map(|n| place.get(n.as_str()).copied()).filter(|i| seen.insert(*i));
        listed.enumerate().all(|(at, i)| at == i)
    };
    let kept = list(master);
    let default = scopes.first().unwrap_or(master);
    let read = list(default);
    if from_ufo && (kept.is_none() || scopes.keeps_own && read.is_none() || read.as_deref().is_some_and(agrees)) {
        return Order::AsRead;
    }
    let model: Vec<String> = font.glyphs.iter().filter(|g| !made(g)).map(|g| g.name.clone()).collect();
    let mut replaces_own = false;
    if scopes.keeps_own
        && let (Some(own), Some(read)) = (&kept, &read)
        && own != read
    {
        // A renamed glyph may have gone to the place its new name sorts at.
        let renamed: HashSet<&str> = ufo_kept::renamed(&default.extra).map(|(now, _)| now).collect();
        let mut seen = HashSet::new();
        let places: Vec<usize> =
            read.iter().filter(|n| !renamed.contains(n.as_str()) && seen.insert(n.as_str())).filter_map(|n| place.get(n.as_str()).copied()).collect();
        if places.is_sorted() {
            let listed: HashSet<&str> = read.iter().map(String::as_str).collect();
            let left: Vec<String> = own.iter().filter(|n| font.glyph(n).is_some() || scopes.own.foreign(n)).cloned().collect();
            let names = with_foreign_names(&left, &model, |n| !listed.contains(n) && font.glyph(n).is_some_and(|g| scopes.own.holds(g)));
            return if names == *own { Order::AsRead } else { Order::Own(names) };
        }
        replaces_own = true;
    }
    let names = with_foreign_names(&model, &kept.unwrap_or_default(), |n| font.glyph(n).is_none() && scopes.own.foreign(n));
    Order::Model { names, replaces_own }
}

/// In a save's line about a value a UFO had of its own, what comes before the value written in its place.
const REPLACED_BY: &str = ", its own when opened, replaced by ";

/// The most characters of a stated value that a line of a save's report quotes.
const MAX_QUOTED: usize = 255;

/// A name or number of font information as a line of a save's report quotes it, also one the model
/// has no place for; empty for a value that is neither.
fn quoted(v: &Value) -> String {
    let text = match (v.as_str(), v.as_num()) {
        (Some(text), _) => text.trim().to_string(),
        (None, Some(n)) => int_of(n).map_or_else(|| n.as_f64().to_string(), |i| i.to_string()),
        (None, None) => String::new(),
    };
    text.chars().take(MAX_QUOTED).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// What makes a line of a save's report the same line at the next save: the value written in place
/// of a UFO's own follows the font, so it is no part of this.
pub fn loss_line_identity(line: &str) -> &str {
    line.split_once(REPLACED_BY).map_or(line, |(own, _)| own)
}

/// What the sources of a designspace other than the default kept of their own and an edit took
/// from them: the font has one feature code, glyph order, family name and version, so an edited one
/// is every source's. Code and order get one line each with a count; the family name and each
/// version number get a line for each source, with the value it stated of its own and the one it gets.
pub(crate) fn own_files_replaced(font: &Font) -> Vec<String> {
    let Some(default) = glyphcraft_model::axes::default_source(font) else { return Vec::new() };
    let code = crate::features::write(&font.features);
    let code = (!code.is_empty() || !font.features.is_empty()).then_some(code);
    let (mut features, mut orders) = (0, 0);
    let mut named: Vec<String> = Vec::new();
    let read = ufo_kept::default_source(font).unwrap_or(Cow::Borrowed(default));
    let (default_info, _) = kept_dict(&read, FONTINFO);
    let sources = font.masters.iter().filter(|m| !matches!(&read, Cow::Borrowed(d) if d.id == m.id) && read_from_ufo(m));
    for m in sources.filter(|m| m.extra.get(Family::Designspace, "layer").is_none()) {
        if let Some([theirs, own]) = ufo_get(&m.extra, FEATURES_KEY).and_then(Value::as_array).map(|a| a.items.as_slice()) {
            // The default source gets the font's code whether it was edited or not.
            let replaced = m.id == default.id || theirs.as_str() != code.as_deref();
            features += usize::from(replaced && own.as_str() != code.as_deref());
        }
        if kept_lib(m, GLYPH_ORDER).is_some_and(|own| Some(own) != kept_lib(&read, GLYPH_ORDER)) {
            orders += usize::from(matches!(order_of(font, m, &Scopes::new(font, m, default, true)), Order::Model { replaces_own: true, .. }));
        }
        // A save names the UFO of a master without a file name, and the font does not learn the name.
        let place = crate::designspace::ufo_of(font, m).map_or_else(|| format!("the UFO of the master `{}`", m.name), |file| format!("`{file}`"));
        let (info, _) = kept_dict(m, FONTINFO);
        let beside = m.id != default.id;
        let [major, minor] = versions_for(font, &info, &default_info, beside);
        // Each with what an absent key says. A line each, so that one lost after a save is news by itself.
        let values = [
            ("familyName", "family name", "", family_for(font, &info, &default_info, beside)),
            ("versionMajor", "major version number", "0", major),
            ("versionMinor", "minor version number", "0", minor),
        ];
        for (key, what, absent, written) in values {
            let Some(had) = info.get(key).map(quoted).filter(|had| !had.is_empty()) else { continue };
            let said = |v: Option<&Value>| v.map_or_else(|| absent.to_string(), quoted);
            let gets = said(written.as_ref());
            if had == gets || had == said(default_info.get(key)) {
                continue;
            }
            // A copy of a master has the same file until the two differ.
            let line = format!("{what} in {place}: `{had}`{REPLACED_BY}`{gets}`");
            if !named.contains(&line) {
                named.push(line);
            }
        }
    }
    let lines = [
        (features, "feature code of a master that differed from the default source's, which the edited code replaces"),
        (orders, "glyph order of a master that differed from the default source's, which the new order replaces"),
    ];
    lines.into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{what} ({n})")).chain(named).collect()
}

/// The files of the UFOs of `font` that could not be read and that a save has something to write in place of, one line
/// each. The UFO specification has a dictionary in `lib.plist` and UTF-8 text in `features.fea`; a file that holds
/// something else stays as it is while the font has nothing for it.
fn unread_files_replaced(font: &Font, files: FilesFrom) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if !glyphcraft_model::is_ufo_family(font.source.format) {
        return out;
    }
    let mut sources: Option<BTreeMap<String, Files>> = None;
    for m in font.masters.iter().filter(|m| m.extra.get(Family::Designspace, "layer").is_none()) {
        let Some(prefix) = files_prefix(font, files, &m.id) else { continue };
        // A file that was read is not among the font's files.
        let unread: Vec<(&str, String, &[u8])> = [LIB, FEATURES]
            .into_iter()
            .filter_map(|name| {
                let path = format!("{prefix}{name}");
                let bytes = font.files.0.get(&path)?;
                Some((name, path, &**bytes))
            })
            .collect();
        if unread.is_empty() {
            continue;
        }
        // Whether there is anything to write depends on all that goes into the lib, so the save is tried.
        let written = match files {
            FilesFrom::Single => write(font).ok(),
            FilesFrom::PerMaster => write_one(font, &m.id).ok(),
            FilesFrom::Designspace => sources
                .get_or_insert_with(|| crate::designspace::write(font).map(|w| w.ufos).unwrap_or_default())
                .remove(prefix.trim_end_matches('/')),
        };
        let Some(written) = written else { continue };
        for (name, path, bytes) in unread {
            let line = format!("`{path}` as it was, which could not be read: the font's own data replaces it");
            if written.get(name).is_some_and(|now| now.as_slice() != bytes) && !out.contains(&line) {
                out.push(line);
            }
        }
    }
    out
}

/// Sets a font lib dictionary that maps glyph names to one glyph field (`public.postscriptNames`,
/// `public.openTypeCategories`). `field` gives the model's value; `read_field` the same as the UFO a
/// glyph's value was read from states it, which tells whether it was edited ([`Scopes`]). The kept
/// dictionary stays while no value of a glyph the UFO speaks for ([`Scope`]) changes and it names no
/// glyph that was deleted. Otherwise it is made again: its entries for other names, and the glyphs', sorted by name.
fn patch_glyph_map(
    lib: &mut Dict,
    key: &str,
    scopes: &Scopes<'_>,
    read_field: impl Fn(&Glyph) -> Option<&str>,
    field: impl Fn(&Glyph) -> Option<&str>,
) {
    let mut entries: Vec<(Str, Value)> = {
        let kept = lib.get(key).and_then(Value::as_dict);
        let mine = name_map(kept);
        let read: Vec<HashMap<&str, &str>> = if scopes.keeps_own { scopes.bases.iter().map(|m| lib_map(m, key)).collect() } else { Vec::new() };
        let own = |g: &Glyph| mine.get(g.name.as_str()).copied();
        // Whether the UFO's own value stands.
        let stays =
            |g: &Glyph| field(g) == own(g) || read.get(scopes.base(g)).is_some_and(|read| read.get(g.name.as_str()).copied() == read_field(g));
        let deleted = |k: &str| scopes.own.font.glyph(k).is_none() && !scopes.own.foreign(k);
        if scopes.held().all(stays) && !mine.keys().any(|k| deleted(k)) {
            return;
        }
        let others = kept.into_iter().flat_map(|d| &d.entries).filter(|(k, _)| scopes.own.foreign(k.as_str())).cloned();
        let values = scopes.held().filter_map(|g| {
            let value = if stays(g) { own(g) } else { field(g) };
            value.map(|v| (Str::new(g.name.as_str()), str_value(v)))
        });
        others.chain(values).collect()
    };
    entries.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    entries.dedup_by(|a, b| a.0.as_str() == b.0.as_str());
    let value = (!entries.is_empty()).then(|| Value::Dict(Dict { entries, ..Default::default() }));
    patch(lib, key, value);
}

/// A number as fontTools would store it: an integer when whole.
fn num_value(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        // In range, so the conversion is exact.
        #[allow(clippy::cast_possible_truncation)]
        Value::Number(Number::int(v as i64))
    } else {
        Value::Number(Number::float(v).unwrap_or_else(|| Number::int(0)))
    }
}

fn int_value(v: u16) -> Value {
    Value::Number(Number::int(i64::from(v)))
}

/// What the UFO of a master gets of a value the font has one of: what its own file states (`mine`)
/// while the model holds what that was read as, which `same` tells, and in a source `beside` the
/// default one also while the model holds what the default source's file states (`theirs`). Else
/// `model`. So a value the reader took in another form (a version number out of the model's range)
/// stays until it is edited.
fn font_wide(mine: Option<&Value>, theirs: Option<&Value>, beside: bool, model: Option<Value>, same: impl Fn(&Value) -> bool) -> Option<Value> {
    let unchanged = |v: Option<&Value>| v.map_or(model.is_none(), &same);
    if unchanged(mine) || beside && unchanged(theirs) { mine.cloned() } else { model }
}

/// A family name as read from font information, empty where none is stated.
fn read_family(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).map_or("", stated_name)
}

/// [`font_wide`] for `familyName`, of the font information of the master and of the default source.
/// Whether the model has a value is judged by the default source's.
fn family_for(font: &Font, mine: &Dict, theirs: &Dict, beside: bool) -> Option<Value> {
    let theirs = theirs.get("familyName");
    let model = (!font.family_name.is_empty() || theirs.is_some()).then(|| str_value(&font.family_name));
    font_wide(mine.get("familyName"), theirs, beside, model, |v| read_family(Some(v)) == font.family_name)
}

/// [`family_for`] for the major and the minor version number. The two are one version: a source keeps its own while the
/// model has both numbers as its file, or the default source's, states them. Once one of them is edited the source gets
/// both, except a number the reader took in another form and nobody edited.
fn versions_for(font: &Font, mine: &Dict, theirs: &Dict, beside: bool) -> [Option<Value>; 2] {
    let numbers = [("versionMajor", font.version_major), ("versionMinor", font.version_minor)];
    let same = |key: &str, number: u16, v: Option<&Value>| match v {
        Some(v) => read_version(Some(v)) == number,
        None => number == 0 && theirs.get(key).is_none(),
    };
    let own = [mine, theirs].into_iter().take(if beside { 2 } else { 1 }).any(|d| numbers.iter().all(|(key, n)| same(key, *n, d.get(key))));
    numbers.map(|(key, number)| {
        if own || same(key, number, mine.get(key)) {
            mine.get(key).cloned()
        } else {
            (number != 0 || theirs.get(key).is_some()).then(|| int_value(number))
        }
    })
}

pub(crate) fn str_value(s: &str) -> Value {
    Value::String(s.into())
}

/// The kept dictionary `key` of a master, or an empty one.
/// A string of a master's `fontinfo.plist` as read.
pub(crate) fn kept_info_str(m: &Master, key: &str) -> Option<String> {
    kept_dict(m, FONTINFO).0.get(key).and_then(Value::as_str).map(str::to_string)
}

pub(crate) fn kept_dict(m: &Master, key: &str) -> (Dict, bool) {
    match ufo_get(&m.extra, key).and_then(Value::as_dict) {
        Some(d) => (d.clone(), true),
        None => (Dict::new(), false),
    }
}

/// The master whose anchors tell which classes of `public.openTypeCategories` the glyphs leave out
/// (`gdef::strip_derived`): the source read as the default, else `default`. `None` once that source is
/// removed, for which [`release_values`] made the glyphs state theirs.
fn class_source<'a>(font: &'a Font, default: &'a Master) -> Option<&'a str> {
    match ufo_kept::default_source(font) {
        Some(Cow::Borrowed(m)) => Some(&m.id),
        Some(Cow::Owned(_)) => None,
        None => Some(&default.id),
    }
}

/// Before the masters `gone` are removed: keeps what their UFOs said of the values that were read
/// from them ([`ufo_kept::keep_removed`]).
pub(crate) fn release_values(font: &mut Font, gone: &BTreeSet<String>) {
    let mut kept: Vec<Master> = Vec::new();
    for m in font.masters.iter().filter(|m| gone.contains(&m.id) && ufo_kept::is_read_source(font, m)) {
        let mut source = Master { id: m.id.clone(), ..Master::default() };
        for key in [METAINFO, FONTINFO, LIB, "contents", SKIPPED, ufo_kept::GLYPH_NAMES] {
            if let Some(v) = ufo_get(&m.extra, key) {
                source.extra.push(Family::Ufo, key, v.clone());
            }
        }
        if ufo_get(&m.extra, GROUPS).is_some() {
            // Which groups of a UFO 2 are kerning groups goes by its glyphs and its kerning.
            source.extra.push(Family::Ufo, GROUPS, Value::Dict(read_groups(font, m, 3).0));
            if let Some(Value::Dict(mut meta)) = ufo_get(&m.extra, METAINFO).cloned().filter(|_| read_from_ufo2(m)) {
                patch(&mut meta, "formatVersion", Some(Value::Number(Number::int(3))));
                source.extra.insert(Family::Ufo, METAINFO, Value::Dict(meta));
            }
        }
        // What a glyph's own file said of its export goes into the list.
        let listed = lib_names(m, SKIP_EXPORT);
        let by_key: Vec<&str> = font.glyphs.iter().filter(|g| !g.export && says_export(m, g)).map(|g| g.name.as_str()).collect();
        if by_key.iter().any(|n| !listed.contains(n)) {
            let (mut lib, _) = kept_dict(m, LIB);
            let mut list = lib.get(SKIP_EXPORT).and_then(Value::as_array).cloned().unwrap_or_default();
            push_names(&mut list, by_key);
            patch(&mut lib, SKIP_EXPORT, Some(Value::Array(list)));
            source.extra.insert(Family::Ufo, LIB, Value::Dict(lib));
        }
        kept.push(source);
    }
    // The class of a glyph that states none goes by the anchors of the source read as the default
    // ([`class_source`]). Without that source the glyph states it.
    let mut stated: Vec<(String, String)> = Vec::new();
    if let Some(Cow::Borrowed(first)) = ufo_kept::default_source(font)
        && gone.contains(&first.id)
        && font.masters.iter().any(|m| !lib_map(m, OPENTYPE_CATEGORIES).is_empty())
    {
        let derived = crate::gdef::derived(font, &first.id);
        let mut read: HashMap<&str, HashMap<String, String>> = HashMap::new();
        for g in font.glyphs.iter().filter(|g| g.info.opentype_category.is_none()) {
            let Some(class) = derived.get(&g.name) else { continue };
            let id = ufo_kept::glyph_source(g, &first.id);
            let owned = |m: Cow<'_, Master>| lib_map(&m, OPENTYPE_CATEGORIES).into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let map = read.entry(id).or_insert_with(|| ufo_kept::source(font, id).map(owned).unwrap_or_default());
            if map.get(&g.name).map(String::as_str) == Some(*class) {
                stated.push((g.name.clone(), (*class).to_string()));
            }
        }
    }
    for (name, class) in stated {
        if let Some(mut g) = font.glyphs.get_mut(&name) {
            g.info.opentype_category = Some(class);
        }
    }
    ufo_kept::keep_removed(font, &kept);
}

/// Whether the file of `g` in the UFO of `m` says itself whether the glyph is exported (glyphsLib's
/// per-glyph key).
fn says_export(m: &Master, g: &Glyph) -> bool {
    read_from_ufo(m)
        && g.layer(&m.id).and_then(|l| ufo_get(&l.extra, "lib")).and_then(Value::as_dict).is_some_and(|d| d.get(glyphkeys::EXPORT).is_some())
}

/// What one UFO of a document holds when written.
pub(crate) struct Target<'a> {
    /// The master whose UFO this is.
    pub master: &'a Master,
    /// The document's default master: font-wide values a master's file shared with it when
    /// read are written from the model.
    pub default: &'a Master,
    /// Masters stored as a layer of this UFO (a designspace source with a `layer`), with the
    /// layer's name.
    pub layer_masters: Vec<(&'a Master, String)>,
    /// The names of the layers that sources of the document have in the UFO `master` shares with them, also where
    /// `master` gets a UFO of its own and `layer_masters` is empty.
    pub source_layers: Vec<String>,
    /// The prefix of this UFO's files in [`Font::files`] (`""` for a single UFO).
    pub prefix: String,
    /// A source of a designspace, whose document holds the font's user data, axis maps and
    /// origin (else a UFO of its own, whose lib holds them).
    pub designspace: bool,
}

/// The files of one master's UFO.
pub(crate) fn write_master(font: &Font, target: &Target<'_>) -> Result<Files> {
    // Full-colour layers of paths are written as layer glyphs of their own.
    let expanded = crate::colorglyphs::expand(font);
    let font = expanded.as_ref().unwrap_or(font);
    // Colour layers in the list are measured once for the whole walk.
    let _boxes = crate::colorkeys::Scope::enter();
    let (master, default) = (target.master, target.default);
    let mut out = Files::new();
    let version = font.source.ufo_version.unwrap_or(3);
    if !(2..=3).contains(&version) {
        return Err(UfoError::Unsupported(format!("writing UFO format version {version}")));
    }
    let glif_format = if version == 2 { 1 } else { 2 };
    let plist_style = ufo_get(&master.extra, "plistStyle").and_then(PlistStyle::from_value).unwrap_or_else(PlistStyle::fonttools);
    let glif_style = ufo_get(&master.extra, "glifStyle").and_then(Style::from_value).unwrap_or_else(Style::fonttools);
    let from_ufo = ufo_get(&master.extra, METAINFO).is_some();
    let styles = ufo_get(&master.extra, "plistStyles").and_then(Value::as_dict);
    let plist = |path: &str, value: &Value| -> Vec<u8> {
        styles.and_then(|s| s.get(path)).and_then(PlistStyle::from_value).unwrap_or_else(|| plist_style.clone()).write(value)
    };

    // metainfo.plist
    let (mut meta, _) = kept_dict(master, METAINFO);
    // A format 2 source written as format 3 needs the layer list format 2 does not have.
    let upgraded = meta.entries.iter().find(|(k, _)| k.as_str() == "formatVersion").and_then(|(_, v)| v.as_num()).is_some_and(|n| n.as_f64() < 3.0);
    // The creator stays as the file says; a new UFO names us.
    if !from_ufo {
        patch(&mut meta, "creator", Some(str_value(CREATOR)));
    }
    patch(&mut meta, "formatVersion", Some(Value::Number(Number::int(i64::from(version)))));
    out.insert(METAINFO.into(), plist(METAINFO, &Value::Dict(meta)));

    // fontinfo.plist. Font-wide values come from the model, except that a master whose file
    // differed from the default source's when read keeps its own value while the model still
    // holds the default source's.
    let (mut info, had_info) = kept_dict(master, FONTINFO);
    let scopes = Scopes::new(font, master, default, target.designspace);
    let read_default = scopes.first().unwrap_or(default);
    let (default_info, _) = kept_dict(read_default, FONTINFO);
    let is_default = std::ptr::eq(master, default);
    // A source beside the default one may keep a value of its own ([`font_wide`]).
    let beside = !is_default && from_ufo;
    let same_text = |text: &str| {
        let text = text.to_string();
        move |v: &Value| v.as_str().unwrap_or("") == text
    };
    let family = family_for(font, &info, &default_info, beside);
    let style_name = match info.get("styleName") {
        // Kept as written while the master is called what it was read as: a name the model does not hold, too.
        Some(v) if v.as_str().map_or("", stated_name) == master.name => Some(v.clone()),
        stated => (!master.name.is_empty() || stated.is_some()).then(|| str_value(&master.name)),
    };
    // A UFO without unitsPerEm reads as 1000; it is not added on saving.
    let upm = (!from_ufo || font.units_per_em != 1000 || default_info.get("unitsPerEm").is_some()).then(|| num_value(f64::from(font.units_per_em)));
    // Read rounded.
    let upm = font_wide(info.get("unitsPerEm"), default_info.get("unitsPerEm"), beside, upm, |v| {
        as_f64(v).unwrap_or(1000.0).round() == f64::from(font.units_per_em)
    });
    let [major, minor] = versions_for(font, &info, &default_info, beside);
    let note = (!font.note.is_empty() || default_info.get("note").is_some()).then(|| str_value(&font.note));
    let note = font_wide(info.get("note"), default_info.get("note"), beside, note, same_text(&font.note));
    patch(&mut info, "familyName", family);
    patch(&mut info, "styleName", style_name);
    patch(&mut info, "unitsPerEm", upm);
    patch(&mut info, "versionMajor", major);
    patch(&mut info, "versionMinor", minor);
    patch(&mut info, "note", note);
    for (key, kind) in METRICS {
        let value = font.metric(master, kind).map(|m| if kind == metric::ITALIC_ANGLE && m.pos != 0.0 { -m.pos } else { m.pos });
        // A metric the master has no value for is left out, unless the file had it: it is the
        // format's default there, not 0 ([`place_design`]).
        let stated = font.metrics.iter().find(|d| d.is_plain(kind)).is_some_and(|d| master.metric_values.on(d.id).is_some());
        let value = value.filter(|v| info.get(key).is_some() || !from_ufo && stated || *v != 0.0);
        // A value that is not a number is kept as written while the model has none.
        if info.get(key).is_some_and(|v| as_f64(v).is_none()) && value.is_none_or(|v| v == 0.0) {
            continue;
        }
        patch(&mut info, key, value.map(num_value));
    }
    // The rest of the font information. A master's file states the master's value wherever a reader would take another
    // without it. What the model holds no difference for (an unusable value, the order of a list) stays as the file has it
    // while the master's value is the one the reader made of the two files. A key the file lacks stays out of it only where
    // the document's default master now, whose value a reader takes instead, says the same, in whatever form its file does.
    let (read_info, _) = kept_dict(master, FONTINFO);
    let mine_now = info_entries(font, master, &read_info).0;
    let default_now = if is_default { BTreeMap::new() } else { info_entries(font, default, &read_info).0 };
    // What the master itself states, without the font's.
    let own = Info { properties: master.properties.clone(), params: master.params.clone(), ..Default::default() };
    let mut own_now = fontinfo::write(&own, f64::from(font.units_per_em), Some(&read_info)).0;
    // A name of which the master states another language alone still has the font's text.
    for p in master.properties.0.iter().filter(|p| !glyphcraft_model::master_lists::states_default(p)) {
        if let Some((key, ..)) = glyphcraft_model::ufo_instance::NAMES.iter().find(|(_, property, ..)| *property == p.key) {
            own_now.remove(*key);
        }
    }
    // What the reader made of the two files. A font that an older version saved holds each list by the parts that differ.
    let mut as_read = Vec::new();
    if !is_default && from_ufo {
        as_read.push(entries_as_read(read_default, master, true));
        if !glyphcraft_model::master_lists::are_stated_whole(font) {
            as_read.push(entries_as_read(read_default, master, false));
        }
    }
    let mut keys: Vec<&str> = read_info.entries.iter().map(|(k, _)| k.as_str()).chain(mine_now.keys().map(String::as_str)).collect();
    keys.retain(|k| !fontinfo::ELSEWHERE.contains(k));
    keys.dedup();
    for key in keys {
        let mut value = mine_now.get(key).cloned();
        let same_as_default = value.as_ref() == default_now.get(key);
        // A master's design values are its own, never the font's.
        if !is_default
            && from_ufo
            && !design::KEYS.contains(&key)
            && as_read.iter().any(|(all, own)| value.as_ref() == all.get(key) && own_now.get(key) == own.get(key))
            && read_info.get(key) != default_info.get(key)
            && (read_info.get(key).is_some() || same_as_default)
        {
            value = read_info.get(key).cloned();
        }
        // What only the default master's file states stays there, also with another value, unless this master states it by now
        // or a file without the key means the format's default.
        if !is_default
            && from_ufo
            && !design::KEYS.contains(&key)
            && same_as_default
            && default_info.get(key).is_some()
            && read_info.get(key).is_none()
            && !fontinfo::DEFAULTED.contains(&key)
            && !own_now.contains_key(key)
        {
            value = None;
        }
        patch(&mut info, key, value);
    }
    // A master without a list that the default one has says so, or a reader takes the default's. An empty list of code pages
    // is not the same as none, which has them counted from the characters.
    for key in [fontinfo::SELECTION, fontinfo::RECORDS] {
        if !is_default && default_now.contains_key(key) && !mine_now.contains_key(key) && info.get(key).is_none() {
            patch(&mut info, key, Some(Value::Array(glyphcraft_plist::Array::default())));
        }
    }
    // Style-map names the font's instance left to be computed are not written, as in fontmake's
    // instance UFOs.
    if let Some(stated) = font.info.style_map_stated {
        if !stated.family {
            patch(&mut info, "styleMapFamilyName", None);
        }
        if !stated.style {
            patch(&mut info, "styleMapStyleName", None);
        }
    }
    let off_list = info.get(STYLE_MAP_STYLE).filter(|v| !v.as_str().is_some_and(|s| STYLE_MAP_STYLES.contains(&s))).cloned();
    if off_list.is_some() {
        patch(&mut info, STYLE_MAP_STYLE, None);
    }
    if version == 2 {
        for key in UFO3_INFO {
            patch(&mut info, key, None);
        }
    }
    if had_info || !info.is_empty() {
        out.insert(FONTINFO.into(), plist(FONTINFO, &Value::Dict(info)));
    }

    // groups.plist
    let groups = if scopes.keeps_own { own_groups(font, master, version, &scopes) } else { write_groups(font, master, version, &scopes.own) };
    // An empty file is written back where there was one.
    if !groups.is_empty() || ufo_get(&master.extra, GROUPS).is_some() {
        out.insert(GROUPS.into(), plist(GROUPS, &Value::Dict(groups)));
    }
    // kerning.plist
    let kerning = write_kerning(font, master, version);
    if !kerning.is_empty() || ufo_get(&master.extra, KERNING).is_some() {
        out.insert(KERNING.into(), plist(KERNING, &Value::Dict(kerning)));
    }
    // Layers.
    let missing: Vec<&str> = ufo_get(&master.extra, "missingLayers")
        .and_then(Value::as_array)
        .map(|a| a.items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let skipped_glifs = ufo_get(&master.extra, SKIPPED).and_then(Value::as_dict);
    let mut layers: Vec<(String, String)> = Vec::new();
    let kept_layers: Vec<(String, String)> = ufo_get(&master.extra, LAYERCONTENTS)
        .and_then(Value::as_array)
        .map(|a| {
            a.items
                .iter()
                .filter_map(|p| match p.as_array().map(|a| a.items.as_slice()) {
                    Some([n, d]) => Some((n.as_str()?.to_string(), d.as_str()?.to_string())),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let default_name = default_name_of(master);
    // Which UFO layers the glyphs use, in the kept order, then in order of appearance.
    let plan = layer_plan(font, target);
    let marks = glyphcraft_model::mark_widths::MarkWidths::of(font);
    let mut placed_in = glyphkeys::LayerNames::new();
    for (name, items) in &plan {
        for (_, part) in items {
            if let Part::Layer(l) = part {
                placed_in.insert(std::ptr::from_ref::<Layer>(l).addr(), name.as_str());
            }
        }
    }
    let orders = from_ufo.then(|| glyphkeys::LayerOrders::new(font, &default.id));
    let mut used: Vec<String> = vec![default_name.clone()];
    used.extend(plan.iter().map(|(n, _)| n.clone()));
    let kept_contents = ufo_get(&master.extra, "contents").and_then(Value::as_dict);
    let listed_empty = |d: &str| kept_contents.and_then(|c| c.get(d)).and_then(Value::as_dict).is_some_and(Dict::is_empty);
    for (n, d) in &kept_layers {
        if used.contains(n)
            || d == DEFAULT_DIR
            || listed_empty(d)
            || missing.contains(&d.as_str())
            || skipped_glifs.is_some_and(|s| s.get(d).is_some())
        {
            layers.push((n.clone(), d.clone()));
        }
    }
    if !layers.iter().any(|(_, d)| d == DEFAULT_DIR) {
        layers.insert(0, (default_name.clone(), DEFAULT_DIR.to_string()));
    }
    let mut taken: HashSet<String> = layers.iter().map(|(_, d)| d.to_lowercase()).collect();
    for n in &used {
        if !layers.iter().any(|(ln, _)| ln == n) {
            let dir = layer_dir_name(n, &taken).ok_or_else(|| bad(n, "no free directory name for the layer"))?;
            taken.insert(dir.to_lowercase());
            layers.push((n.clone(), dir));
        }
    }
    // A layer read in the default layer's place goes back to its own.
    let own_layer = if target.designspace { OwnLayer::of(master) } else { None };
    let (layer_value, kept_lc) = match &own_layer {
        Some(own) => {
            let v = own.list_back(&layers);
            (v.clone(), ufo_get(&master.extra, LAYERCONTENTS).map(|_| v))
        }
        None => {
            let v = Value::Array(Array {
                items: layers.iter().map(|(n, d)| Value::Array(Array { items: vec![str_value(n), str_value(d)], ..Default::default() })).collect(),
                ..Default::default()
            });
            let kept = ufo_get(&master.extra, LAYERCONTENTS).filter(|k| **k == v).cloned();
            (v, kept)
        }
    };
    if version >= 3 && (from_ufo && kept_lc.is_some() || !from_ufo || upgraded || layers.len() > 1 || ufo_get(&master.extra, LAYERCONTENTS).is_some())
    {
        out.insert(LAYERCONTENTS.into(), plist(LAYERCONTENTS, &kept_lc.unwrap_or(layer_value)));
    }
    // A UFO 2 has the default layer alone ([`layers_left_out_by_glyph`] names the rest).
    if version == 2 {
        layers.retain(|(_, d)| d == DEFAULT_DIR);
    }
    // lib.plist: the master's user data, glyphsLib's keys for what `fontinfo.plist` cannot hold
    // ([`crate::libkeys`]; a key the user data has is written as the user data says, unless the
    // model was edited since it was read), and the typed keys below.
    let (mut lib, _) = kept_dict(master, LIB);
    let (default_lib, _) = kept_dict(read_default, LIB);
    let glyphs_keys = libkeys::entries(&libkeys::Ctx {
        font,
        master,
        index: libkeys::master_index(font, master),
        is_default,
        designspace: target.designspace,
        new: !from_ufo,
        kept: &lib.lookup(),
        default_kept: &default_lib.lookup(),
        info: &read_info,
    })
    .map;
    // The master's layer libs go to the layers' `layerinfo.plist` ([`glyphkeys::layerinfo`]).
    let layer_names: Vec<String> = layers.iter().map(|(n, _)| n.clone()).collect();
    let read_lib = lib.clone();
    let (as_read, user_data) = (read_lib.lookup(), master.user_data.0.lookup());
    let in_layer = |k: &str| glyphkeys::in_layer_lib(k, &layer_names, &as_read);
    let record = ufo_get(&master.extra, glyphkeys::READ_AS).and_then(Value::as_dict).map(Dict::lookup);
    let edited: HashSet<String> = master
        .user_data
        .0
        .entries
        .iter()
        .map(|(k, u)| (k.as_str(), u))
        .filter(|(k, u)| glyphs_keys.get(*k).is_some_and(|now| glyphkeys::edited(k, as_read.get(k).copied(), u, record.as_ref(), now)))
        .map(|(k, _)| k.to_string())
        .collect();
    // The font-wide colour layer list, from the listed layers and the entries the user data keeps.
    let writes_list = crate::colorkeys::writes_list(font, master);
    let gradients = if writes_list { crate::colorkeys::gradients(font, master) } else { None };
    let from_layers = |k: &str| (k == crate::colorkeys::COLOR_LAYERS && writes_list) || (k == crate::colorkeys::GRADIENTS && gradients.is_some());
    let stale: Vec<(String, Option<Value>)> = lib
        .entries
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| {
            !TYPED_LIB.contains(k)
                && *k != glyphcraft_model::VARIATION_SEQUENCES_KEY
                && (!user_data.contains_key(*k) || in_layer(k))
                && !glyphs_keys.contains_key(*k)
                && !from_layers(k)
        })
        .map(|k| (k.to_string(), None))
        .collect();
    patch_all(&mut lib, stale);
    patch(&mut lib, STYLE_MAP_STYLE_LIB, off_list);
    let from_user = master.user_data.0.entries.iter().map(|(k, v)| (k.as_str(), v)).filter(|(k, _)| {
        !TYPED_LIB.contains(k) && !in_layer(k) && !from_layers(k) && !edited.contains(*k) && !crate::ttkeys::folded_master_key(k, &glyphs_keys)
    });
    patch_all(&mut lib, from_user.map(|(k, v)| (k.to_string(), Some(v.without_spellings()))));
    let from_model: Vec<(String, Option<Value>)> = {
        let now = lib.lookup();
        let writes =
            |k: &str, v: &Value| (!user_data.contains_key(k) || edited.contains(k)) && !now.get(k).is_some_and(|old| libkeys::writes_back(k, v, old));
        glyphs_keys.into_iter().filter(|(k, v)| writes(k, v)).map(|(k, v)| (k, Some(v))).collect()
    };
    patch_all(&mut lib, from_model);
    // The list as read stays while it says the same, in its own key order. Colours of the list
    // that are not palette entries go to the end of each palette.
    let palette_base = crate::colorkeys::palette_len(lib.get(crate::colorkeys::COLOR_PALETTES));
    if writes_list && let Some((v, added)) = crate::colorkeys::value(font, master, palette_base) {
        if lib.get(crate::colorkeys::COLOR_LAYERS).is_none_or(|k| !crate::colorkeys::close(k, &v)) {
            patch(&mut lib, crate::colorkeys::COLOR_LAYERS, Some(v));
        }
        if !added.is_empty() {
            let palettes = crate::colorkeys::with_added(lib.get(crate::colorkeys::COLOR_PALETTES), &added);
            patch(&mut lib, crate::colorkeys::COLOR_PALETTES, Some(palettes));
        }
    }
    if let Some(v) = gradients
        && lib.get(crate::colorkeys::GRADIENTS).is_none_or(|k| !crate::colorkeys::close(k, &v))
    {
        patch(&mut lib, crate::colorkeys::GRADIENTS, Some(v));
    }
    // The kept list stays while it names the same glyphs, in whatever order, and no deleted one. A master with a list of
    // its own (often none) keeps what it says of the glyphs whose export was not edited ([`Scopes`]).
    // A glyph whose file in this UFO says `…Glyphs.Export` (glyphsLib's per-glyph key) says it there,
    // not here.
    let kept_skip = strings(lib.get(SKIP_EXPORT));
    let skip_names: HashSet<&str> = kept_skip.iter().map(String::as_str).collect();
    let lists = |m: &Master, names: &HashSet<&str>, g: &Glyph| !g.export && (names.contains(g.name.as_str()) || !says_export(m, g));
    let read_skip: Vec<HashSet<&str>> = if scopes.keeps_own { scopes.bases.iter().map(|m| lib_names(m, SKIP_EXPORT)).collect() } else { Vec::new() };
    let skipped = |g: &Glyph| {
        let at = scopes.base(g);
        match (scopes.bases.get(at), read_skip.get(at)) {
            (Some(m), Some(names)) if lists(m, names, g) == names.contains(g.name.as_str()) => skip_names.contains(g.name.as_str()),
            _ => lists(master, &skip_names, g),
        }
    };
    let deleted = |n: &String| font.glyph(n).is_none() && !scopes.own.foreign(n);
    if scopes.held().any(|g| skipped(g) != skip_names.contains(g.name.as_str())) || kept_skip.iter().any(deleted) {
        let mut skip: Vec<&str> = scopes.held().filter(|g| skipped(g)).map(|g| g.name.as_str()).collect();
        skip.extend(kept_skip.iter().map(String::as_str).filter(|n| scopes.own.foreign(n)));
        let skip_value = (!skip.is_empty()).then(|| Value::Array(Array { items: skip.iter().map(|s| str_value(s)).collect(), ..Default::default() }));
        patch(&mut lib, SKIP_EXPORT, skip_value);
    }
    match order_of(font, master, &scopes) {
        Order::AsRead => {}
        Order::Own(names) | Order::Model { names, .. } => {
            let value = Value::Array(Array { items: names.iter().map(|n| str_value(n)).collect(), ..Default::default() });
            patch(&mut lib, GLYPH_ORDER, Some(value));
        }
    }
    fn production(g: &Glyph) -> Option<&str> {
        g.info.production.as_deref()
    }
    patch_glyph_map(&mut lib, POSTSCRIPT_NAMES, &scopes, production, production);
    // A font from another format gets classes from the glyphs' categories and anchors. A UFO's
    // own map is written as read: its entries that equal those classes are not stored on the
    // glyphs (`gdef::strip_derived`) and come back here.
    let derived = crate::gdef::derived(font, &master.id);
    let from_other = !glyphcraft_model::is_ufo_family(font.source.format);
    // The rules of the default source told which classes of a UFO are stored (`gdef::strip_derived`).
    let read_classes: Vec<HashMap<&str, &str>> =
        if scopes.keeps_own { scopes.bases.iter().map(|m| lib_map(m, OPENTYPE_CATEGORIES)).collect() } else { Vec::new() };
    let read_derived = class_source(font, default)
        .filter(|_| read_classes.iter().any(|m| !m.is_empty()))
        .map(|source| crate::gdef::derived(font, source))
        .unwrap_or_default();
    let (own_classes, default_classes) = (lib_map(master, OPENTYPE_CATEGORIES), lib_map(default, OPENTYPE_CATEGORIES));
    patch_glyph_map(
        &mut lib,
        OPENTYPE_CATEGORIES,
        &scopes,
        |g| {
            g.info.opentype_category.as_deref().or_else(|| {
                let class = read_derived.get(&g.name).copied()?;
                (read_classes.get(scopes.base(g))?.get(g.name.as_str()).copied() == Some(class)).then_some(class)
            })
        },
        |g| {
            if crate::colorglyphs::is_generated(g) {
                return None;
            }
            g.info.opentype_category.as_deref().or_else(|| {
                let class = derived.get(&g.name).copied()?;
                let kept = |m: &HashMap<&str, &str>| m.get(g.name.as_str()).copied() == Some(class);
                (from_other || kept(&own_classes) || kept(&default_classes)).then_some(class)
            })
        },
    );
    crate::uvs::write(&mut lib, font, master, is_default);
    if !lib.is_empty() {
        out.insert(LIB.into(), plist(LIB, &Value::Dict(lib)));
    }
    // features.fea
    let fea = crate::features::write(&font.features);
    // A master whose file differed from the default master's when read: `[default's, own]`.
    // `false` stands for no file.
    let model_fea = (!fea.is_empty() || !font.features.is_empty()).then_some(fea);
    let fea = match ufo_get(&master.extra, FEATURES).and_then(Value::as_array).map(|a| a.items.as_slice()) {
        Some([theirs, own]) if !is_default && theirs.as_str() == model_fea.as_deref() => own.as_str().map(str::to_string),
        _ => model_fea,
    };
    if let Some(fea) = fea {
        out.insert(FEATURES.into(), fea.into_bytes());
    }

    let layerinfo = ufo_get(&master.extra, "layerinfo").and_then(Value::as_dict);
    let text_of = |l: &Layer, key: &str| ufo_get(&l.extra, key).and_then(Value::as_str).map(str::to_string);

    let frame = model_frame(font, master);
    let vertical = !from_ufo && is_vertical(font);
    let doc_default = std::ptr::eq(master, default);
    for (layer_name, dir) in &layers {
        let is_default = dir == DEFAULT_DIR;
        let mut contents = Dict::new();
        let mut files_taken: HashSet<String> = HashSet::new();
        // (glyph name, file, glyph, layer, whether the layer is a background).
        let mut entries: Vec<(String, String, &Glyph, Cow<'_, Layer>, bool)> = Vec::new();
        let mut parts: Vec<(&Glyph, Cow<'_, Layer>, bool)> = Vec::new();
        if is_default {
            parts.extend(font.glyphs.iter().filter_map(|g| g.layer(&master.id).map(|l| (g.as_ref(), Cow::Borrowed(l), false))));
        } else if let Some((_, items)) = plan.iter().find(|(n, _)| n == layer_name) {
            for (g, part) in items {
                parts.push((*g, part.layer(&master.id), matches!(part, Part::Background(..))));
            }
        }
        for (g, layer, is_background) in parts {
            // The layer's own file name, else the one the glyph has in this UFO's default layer.
            let file_of = |l: Option<&Layer>| l.and_then(|l| ufo_get(&l.extra, "fileName")).and_then(Value::as_str).map(str::to_string);
            let kept = file_of(Some(&layer)).or_else(|| file_of(g.layer(&master.id))).or_else(|| g.file_name.clone());
            entries.push((g.name.clone(), kept.unwrap_or_default(), g, layer, is_background));
        }
        for (_, file, _, _, _) in &entries {
            if !file.is_empty() {
                files_taken.insert(file.to_lowercase());
            }
        }
        // A new glyph does not take the name of a file that was not read as a glyph, or that a
        // skipped glyph is listed with; a glyph of the skipped one's name does.
        let skipped = skipped_glifs.and_then(|s| s.get(dir)).and_then(Value::as_dict);
        let in_dir = format!("{}{dir}/", target.prefix);
        for (path, bytes) in font.files.0.range(in_dir.clone()..).take_while(|(p, _)| p.starts_with(in_dir.as_str())) {
            if let Some(file) = path.strip_prefix(in_dir.as_str())
                && !bytes.is_empty()
            {
                files_taken.insert(file.to_lowercase());
            }
        }
        if let Some(skipped) = skipped {
            let names: HashSet<&str> = entries.iter().map(|(n, _, _, _, _)| n.as_str()).collect();
            for (name, file) in &skipped.entries {
                if let Some(file) = file.as_str()
                    && !names.contains(name.as_str())
                {
                    files_taken.insert(file.to_lowercase());
                }
            }
        }
        let kept_contents = kept_contents.and_then(|c| c.get(dir)).and_then(Value::as_dict);
        let kept_names: HashSet<&str> = kept_contents.into_iter().flat_map(|d| &d.entries).map(|(n, _)| n.as_str()).collect();
        // On several threads: no text depends on another glyph's, nor on a file name.
        let text_of_entry = |(name, _, g, layer, is_background): &(String, String, &Glyph, Cow<'_, Layer>, bool)| -> Result<Vec<u8>> {
            let own = code_points_of(ufo_get(&layer.extra, "unicodes"));
            let unicodes: Vec<u32> = if is_default {
                // A master's own code points, where they differed from the default master's
                // when read and the glyph's are unchanged.
                match ufo_get(&layer.extra, "unicodesRead") {
                    Some(read) if code_points_of(Some(read)) == g.unicodes => own,
                    _ => g.unicodes.clone(),
                }
            } else if own.is_empty() && !from_ufo && !*is_background {
                // glyphsLib gives every layer's file the glyph's code points.
                g.unicodes.clone()
            } else {
                own
            };
            let style = ufo_get(&layer.extra, "glifStyle").and_then(Style::from_value).unwrap_or_else(|| glif_style.clone());
            // A file keeps the GLIF format it was read in, unless the UFO version written has no
            // place for it (a GLIF 2 file in a UFO 2).
            let format = ufo_get(&layer.extra, "format")
                .and_then(Value::as_num)
                .and_then(int_of)
                .and_then(|f| u32::try_from(f).ok())
                .filter(|f| *f <= glif_format)
                .unwrap_or(glif_format);
            // A file that named another glyph keeps doing so while the glyph keeps its name.
            let glif_name = match ufo_get(&layer.extra, "glifName").and_then(Value::as_array).map(|a| a.items.as_slice()) {
                Some([read_as, written]) if read_as.as_str() == Some(name.as_str()) => written.as_str().unwrap_or(name),
                _ => name.as_str(),
            };
            // The glyph's note and colour go to every master's file, except that a master whose
            // file had its own when read keeps it while the glyph's is what was read.
            let color_text = g.info.color.as_ref().and_then(glif::mark_color_text);
            let (note, mark_color) = if is_default {
                let note = match (text_of(layer, "noteRead"), text_of(layer, "note")) {
                    (Some(read), Some(own)) if read == g.info.note => own,
                    _ => g.info.note.clone(),
                };
                let mark = match text_of(layer, "markColorRead") {
                    Some(read) if read == color_text.as_deref().unwrap_or("") => MarkColor::Keep,
                    _ => color_text.as_deref().map_or(MarkColor::Remove, MarkColor::Set),
                };
                (note, mark)
            } else {
                (text_of(layer, "note").unwrap_or_default(), MarkColor::Keep)
            };
            // The vertical metrics, by glyphsLib's `to_ufo_glyph_height_and_vertical_origin`: in
            // a vertical font every layer gets them, the defaults where the layer has none. A
            // background's stay as read.
            let kept_lib = ufo_get(&layer.extra, "lib").and_then(Value::as_dict);
            let default_kept = ufo_get(&layer.extra, "defaultHeight").is_some();
            let (vertical_origin, height) = if *is_background {
                (None, layer.info.vert_width.or_else(|| ufo_get(&layer.extra, "height").and_then(Value::as_num).map(|n| n.as_f64())))
            } else {
                let origin = match (layer.info.vert_origin, frame.0) {
                    (Some(o), Some(a)) => Some(Some(a - o)),
                    (Some(_), None) => None,
                    (None, Some(a)) if vertical => Some(Some(a)),
                    // A value that read as one, since removed.
                    (None, a) => vertical_origin_of(kept_lib, a).map(|_| None),
                };
                let kept_height = ufo_get(&layer.extra, "height").and_then(Value::as_num).map(|n| n.as_f64());
                let height = layer.info.vert_width.or(kept_height).or_else(|| if vertical || default_kept { default_height(frame) } else { None });
                (origin, height)
            };
            // glyphsLib's lib keys, and the outline as they want it.
            let new_file = !from_ufo || !kept_names.contains(name.as_str());
            let primary = is_default && doc_default && !*is_background;
            let keys = glyphkeys::entries(&glyphkeys::Glif {
                font,
                glyph: g,
                layer,
                background: *is_background,
                primary,
                new: new_file,
                format,
                names: Some(&placed_in),
                marks: Some(&marks),
            });
            let shown = crate::shapedata::shown_image(layer, format);
            let ids = !keys.anchor_ids.is_empty() || !keys.shape_ids.is_empty();
            let shaped: Cow<'_, Layer> = if keys.paths_first || keys.zero_width || ids || shown.is_some() {
                let mut l = Layer::clone(layer);
                if let Some(image) = shown {
                    l.info.image = Some(image.clone());
                }
                // Before the shapes move: the identifiers go by their places.
                crate::shapedata::identify(&mut l, &keys.shape_ids);
                if keys.paths_first {
                    let (paths, components): (Vec<glyphcraft_model::Shape>, Vec<glyphcraft_model::Shape>) =
                        l.shapes.into_iter().partition(|s| !matches!(s, glyphcraft_model::Shape::Component(_)));
                    l.shapes = paths;
                    l.shapes.extend(components);
                }
                if keys.zero_width {
                    l.width = 0.0;
                }
                for (k, id) in &keys.anchor_ids {
                    if let Some(a) = l.anchors.get_mut(*k) {
                        a.info.identifier = Some(id.clone());
                    }
                }
                Cow::Owned(l)
            } else {
                Cow::Borrowed(&**layer)
            };
            let head = glif::Head { name: glif_name, unicodes: &unicodes, note: &note, mark_color, vertical_origin, height, lib_keys: &keys.map };
            Ok(glif::write(head, &shaped, format, &style)?.into_bytes())
        };
        let texts = map(&entries, || (), |(), _, entry| text_of_entry(entry)).map_err(|failure| match failure {
            Failure::Failed(e) => e,
            Failure::Cancelled => bad(dir, "writing was stopped"),
            Failure::Panicked { index, message } => bad(entries.get(index).map_or(dir, |(name, ..)| name), format!("writing it failed: {message}")),
        })?;
        for ((name, file, ..), text) in entries.iter_mut().zip(texts) {
            if file.is_empty() {
                *file = glyph_file_name(name, &files_taken).ok_or_else(|| bad(name, "no free file name for the glyph"))?;
                files_taken.insert(file.to_lowercase());
            }
            // Two glyphs may share a file while they hold the same; one that changed gets its own.
            if out.get(&format!("{dir}/{file}")).is_some_and(|other| *other != text) {
                *file = glyph_file_name(name, &files_taken).ok_or_else(|| bad(name, "no free file name for the glyph"))?;
                files_taken.insert(file.to_lowercase());
            }
            out.insert(format!("{dir}/{file}"), text);
        }
        // The kept contents, for its order and spellings; then the model's glyphs.
        if let Some(kept) = kept_contents {
            contents = kept.clone();
            let files: HashSet<&str> = entries.iter().map(|(_, f, _, _, _)| f.as_str()).collect();
            let names: HashSet<&str> = entries.iter().map(|(n, _, _, _, _)| n.as_str()).collect();
            let skipped: HashSet<&str> = skipped.into_iter().flat_map(|s| &s.entries).map(|(n, _)| n.as_str()).collect();
            contents.entries.retain(|(k, v)| {
                let still_skipped = skipped.contains(k.as_str()) && v.as_str().is_some_and(|f| !files.contains(f));
                names.contains(k.as_str()) || still_skipped
            });
        }
        let mut listed: HashMap<String, usize> = HashMap::with_capacity(contents.entries.len());
        for (i, (k, _)) in contents.entries.iter().enumerate() {
            // The last entry of a repeated name counts, as in reading.
            listed.insert(k.as_str().to_string(), i);
        }
        let (known, new): (Vec<_>, Vec<_>) = entries.iter().partition(|(name, ..)| listed.contains_key(name));
        for (name, file, _, _, _) in known {
            if let Some((_, old)) = listed.get(name).and_then(|&i| contents.entries.get_mut(i))
                && old.as_str() != Some(file.as_str())
            {
                *old = str_value(file);
            }
        }
        if contents.is_empty() {
            contents.entries.extend(new.iter().map(|(name, file, ..)| (Str::new(name.as_str()), str_value(file))));
            contents.entries.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        } else {
            patch_all(&mut contents, new.iter().map(|(name, file, ..)| (name.clone(), Some(str_value(file)))));
        }
        if entries.is_empty() && missing.contains(&dir.as_str()) {
            continue;
        }
        let path = format!("{dir}/{CONTENTS}");
        out.insert(path.clone(), plist(&path, &Value::Dict(contents)));
        // The layer's lib: layer ids, the glyphs' layer order and the master's layer lib.
        let kept_info = layerinfo.and_then(|d| d.get(layer_name));
        if version >= 3 || kept_info.is_some() {
            let placed: Vec<(&Glyph, &Layer)> = entries.iter().filter(|e| !e.4).map(|(_, _, g, l, _)| (*g, &**l)).collect();
            let target = glyphkeys::UfoLayer { name: layer_name, is_default, kept: kept_info, parts: &placed };
            if let Some(info) = glyphkeys::layerinfo(font, master, &target, orders.as_ref(), &read_lib) {
                let path = format!("{dir}/{LAYERINFO}");
                out.insert(path.clone(), plist(&path, &info));
            }
        }
    }
    // Other files, as read. Only a UFO's: another format's side files have no place here.
    if glyphcraft_model::is_ufo_family(font.source.format) {
        for (path, bytes) in &font.files.0 {
            if let Some(rel) = path.strip_prefix(target.prefix.as_str())
                && (version >= 3 || !in_ufo3_folder(rel))
            {
                out.entry(rel.to_string()).or_insert_with(|| bytes.to_vec());
            }
        }
    }
    let Some(own) = own_layer.filter(OwnLayer::trades) else { return Ok(out) };
    let mut out = own.files(out);
    if own.lacks_default(&layers) {
        let path = format!("{DEFAULT_DIR}/{CONTENTS}");
        let empty = plist(&path, &Value::Dict(Dict::new()));
        out.entry(path).or_insert(empty);
    }
    Ok(out)
}

/// The font information of `master` as UFO keys (those [`crate::fontinfo`] handles), and what has
/// no place there. `read` is the master's `fontinfo.plist` as read.
fn info_entries(font: &Font, master: &Master, read: &Dict) -> fontinfo::Written {
    let font_info =
        Info { properties: font.info.properties.clone(), params: font.info.params.clone(), date: font.info.date.clone(), ..Default::default() };
    let own = Info { properties: master.properties.clone(), params: master.params.clone(), date: None, design: design_of(font, master) };
    fontinfo::write(&fontinfo::effective(&font_info, &own), f64::from(font.units_per_em), Some(read))
}

/// The entries ([`info_entries`]) that `master` had when its file was read beside the one of `default`, and those of them it
/// stated itself ([`fontinfo::split`], `whole` as there). The design values are left out.
fn entries_as_read(default: &Master, master: &Master, whole: bool) -> (BTreeMap<String, Value>, BTreeMap<String, Value>) {
    let upm = |info: &Dict| units_per_em(info.get("unitsPerEm").and_then(as_f64)).map_or(1000.0, f64::from);
    // The keys a file may hold depend on its format. The files of a UFO 1 are kept as those of a UFO 3.
    let version = |m: &Master| if kept_dict(m, METAINFO).0.get("formatVersion").and_then(as_f64) == Some(2.0) { 2 } else { 3 };
    let read = |info: &Dict, m: &Master| {
        let mut read = fontinfo::read_checked(info, upm(info), &valid::bad_keys(info, version(m)));
        read.design = Design::default();
        read.params.0.retain(|p| !design::KEYS.contains(&p.name.as_str()));
        read
    };
    let (theirs, mine) = (kept_dict(default, FONTINFO).0, kept_dict(master, FONTINFO).0);
    let font = read(&theirs, default);
    let own = fontinfo::split(&font, read(&mine, master), whole);
    let entries = |info: &Info| fontinfo::write(info, upm(&theirs), Some(&mine)).0;
    (entries(&fontinfo::effective(&font, &own)), entries(&own))
}

/// A master's design values as a UFO holds them: as zones, the overshoots of every metric except
/// the italic angle, then the master's other zones (glyphsLib's alignment zones of a format 3
/// master); its stem values split by their definitions' direction; its guides. A guide referenced to
/// the right or to both sidebearings goes out at its stored x, for a UFO's global guide has one
/// place in every glyph ([`design::write`] names the reference as lost).
fn design_of(font: &Font, m: &Master) -> Design {
    Design { zones: font.alignment_zones(m), stems_h: font.stem_widths(m, true), stems_v: font.stem_widths(m, false), guides: m.guides.clone() }
}

/// Whether a UFO holds the parameter `p` in its lib, under one of glyphsLib's keys, rather than
/// in `fontinfo.plist` (or not at all).
pub fn lib_carries(p: &Param) -> bool {
    libkeys::carried(p, None)
}

/// Which writer a loss check is for. It decides where each master's UFO keeps its other files in
/// [`Font::files`]: under the prefix that writer strips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesFrom {
    /// [`write`]: one UFO, its files from the root of [`Font::files`].
    Single,
    /// [`write_one`]: one UFO per master, its files under the master's file name in a designspace,
    /// else from the root.
    PerMaster,
    /// A designspace: each UFO's files under its master's file name; a master without one gets a
    /// new name, under which the font holds no files.
    Designspace,
}

/// Where the writer `files` names finds the files of the UFO of the master `master` in
/// [`Font::files`]; `None` when it finds none.
pub(crate) fn files_prefix(font: &Font, files: FilesFrom, master: &str) -> Option<String> {
    let m = font.masters.iter().find(|m| m.id == master);
    match files {
        FilesFrom::Single => Some(String::new()),
        FilesFrom::PerMaster => Some(m.and_then(|m| designspace_file(font, m)).map(|f| format!("{f}/")).unwrap_or_default()),
        FilesFrom::Designspace => m.and_then(|m| crate::designspace::ufo_of(font, m)).map(|f| format!("{f}/")),
    }
}

/// What saving `font` as one UFO ([`write`]) leaves out of its font information and user data,
/// one line each.
pub fn info_losses(font: &Font) -> Vec<String> {
    info_losses_for(font, FilesFrom::Single)
}

/// [`info_losses`] for the writer `files` names (not a designspace: see
/// [`crate::designspace::info_losses`]).
pub fn info_losses_for(font: &Font, files: FilesFrom) -> Vec<String> {
    let font = &*font.as_file();
    info_losses_with(font, files, ownkeys::carried(font, files))
}

/// Whether the information losses ([`info_losses_for`], or [`crate::designspace::info_losses`] for a
/// designspace) of `a` and `b` may differ, where the two fonts differ in nothing but their glyphs and
/// their kerning. `false` is certain; `true` may be a line that both reports leave out.
///
/// Only the lines that the glyphs or the kerning have a part in are compared, but for the glyph order's
/// ([`order_losses_may_differ`]). The others are the same for
/// both fonts, and so is what our own lib keys bring back, which takes a trial save to find out.
pub fn info_losses_may_differ(a: &Font, b: &Font, files: FilesFrom) -> bool {
    let lines = |font: &Font| {
        let font = &*font.as_file();
        match files {
            FilesFrom::Designspace => crate::designspace::info_losses_with(font, None),
            FilesFrom::Single | FilesFrom::PerMaster => font_losses(font, files, None),
        }
    };
    lines(a) != lines(b)
}

/// Whether the glyph orders of its own that a designspace of `a` and one of `b` lose may differ, which
/// [`info_losses_may_differ`] leaves out: the order is one of all glyphs, so `a` and `b` are the fonts with
/// all of theirs. The two differ in nothing but their glyphs and their kerning.
pub fn order_losses_may_differ(a: &Font, b: &Font) -> bool {
    order_facts_differ(a, b) && own_files_replaced(a) != own_files_replaced(b)
}

/// Whether the losses of `g` can depend on glyphs it is not tied to by components, or theirs on it, so that
/// only fonts with all their glyphs can be compared: alternate layers (one bracket glyph's name that is
/// taken undoes them all, and the regions share limits), color layers (they share the names of layer glyphs
/// and a limit on measured outlines) and images (converting one takes a file name).
pub fn losses_reach_other_glyphs(g: &Glyph) -> bool {
    let image = |s: &glyphcraft_model::Shape| matches!(s, glyphcraft_model::Shape::Image(_));
    g.name.contains(crate::designspace::BRACKET_INFIX)
        || g.layers.iter().any(|l| {
            let a = &l.info.attrs;
            let background = l.info.background.as_ref().is_some_and(|b| b.image.is_some() || b.shapes.iter().any(image));
            let colored = a.full_color || a.color_palette.is_some();
            !a.axis_rules.is_empty() || colored || l.info.image.is_some() || l.shapes.iter().any(image) || background
        })
}

/// Whether what [`own_files_replaced`] reads of the glyphs differs between `a` and `b`: their names and
/// order, their extra entries and which masters they have layers of.
fn order_facts_differ(a: &Font, b: &Font) -> bool {
    let same =
        |a: &Glyph, b: &Glyph| a.name == b.name && a.extra == b.extra && a.layers.iter().map(|l| &l.master).eq(b.layers.iter().map(|l| &l.master));
    a.glyphs.len() != b.glyphs.len() || !a.glyphs.iter().zip(b.glyphs.iter()).all(|(a, b)| Arc::ptr_eq(a, b) || same(a, b))
}

fn info_losses_with(font: &Font, files: FilesFrom, carried: Carried) -> Vec<String> {
    let mut out = font_losses(font, files, Some(carried));
    // A UFO that is not the whole document leaves the instances to it.
    let instances: &[glyphcraft_model::Instance] = if carried.instances { &[] } else { font.instances.as_slice() };
    for i in instances {
        let fields = [
            ("id", i.id.is_some()),
            ("type", i.kind.is_some()),
            ("visibility", !i.visible),
            ("weight class", i.weight_class.is_some()),
            ("width class", i.width_class.is_some()),
            ("style linking", i.is_bold || i.is_italic || i.link_style.is_some()),
            ("manual interpolation", i.manual_interpolation || !i.interpolation.is_empty()),
        ];
        let set: Vec<&str> = fields.iter().filter(|(_, on)| *on).map(|(what, _)| *what).collect();
        if !set.is_empty() {
            out.push(format!("instance `{}`: {}", i.name, set.join(", ")));
        }
        for p in &i.params.0 {
            out.push(format!("instance `{}`: parameter `{}`", i.name, p.name));
        }
        for p in &i.properties.0 {
            out.push(format!("instance `{}`: property `{}`", i.name, p.key));
        }
        if !i.user_data.is_empty() {
            out.push(format!("instance `{}`: user data", i.name));
        }
    }
    out
}

/// The `fontinfo.plist` keys UFO 3 added, which a UFO 2 is written without.
pub const UFO3_INFO: [&str; 14] = [
    "guidelines",
    "openTypeGaspRangeRecords",
    "openTypeNameRecords",
    "woffMajorVersion",
    "woffMinorVersion",
    "woffMetadataUniqueID",
    "woffMetadataVendor",
    "woffMetadataCredits",
    "woffMetadataDescription",
    "woffMetadataLicense",
    "woffMetadataCopyright",
    "woffMetadataTrademark",
    "woffMetadataLicensee",
    "woffMetadataExtensions",
];

/// Whether `path`, relative to a UFO, is in one of the folders UFO 3 added (`data`, `images`).
fn in_ufo3_folder(path: &str) -> bool {
    path.starts_with("data/") || path.starts_with("images/")
}

/// What a UFO 2 has no place for beyond what a UFO 3 leaves out: the font information keys UFO 3
/// added, and the files of the `data` and `images` folders. Its single layer is reported by
/// [`layers_left_out_by_glyph`].
fn ufo2_losses(font: &Font, files: FilesFrom) -> Vec<String> {
    let mut keys: Vec<&str> = Vec::new();
    for m in font.masters.iter().filter(|m| m.extra.get(Family::Designspace, "layer").is_none()) {
        let (read, _) = kept_dict(m, FONTINFO);
        let now = info_entries(font, m, &read).0;
        for key in UFO3_INFO {
            if (now.contains_key(key) || read.get(key).is_some()) && !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    let mut out = Vec::new();
    if !keys.is_empty() {
        out.push(format!("font information keys a UFO 2 does not have: {}", keys.join(", ")));
    }
    // Only a UFO's own files are written ([`write_master`]).
    let n = if glyphcraft_model::is_ufo_family(font.source.format) {
        let in_ufo = |p: &str| match files {
            FilesFrom::Single => in_ufo3_folder(p),
            FilesFrom::PerMaster | FilesFrom::Designspace => in_ufo3_folder(p) || p.split_once('/').is_some_and(|(_, rest)| in_ufo3_folder(rest)),
        };
        font.files.0.keys().filter(|p| in_ufo(p)).count()
    } else {
        0
    };
    if n > 0 {
        out.push(format!("files in the data and images folders, which a UFO 2 does not have ({n})"));
    }
    out
}

/// Whether `t` has a character XML cannot hold.
fn unwritable(t: &str) -> bool {
    !t.bytes().all(|b| (0x20..0x7f).contains(&b)) && !t.chars().all(xml::is_xml_char)
}

/// Counts the texts with a character XML cannot hold.
#[derive(Default)]
struct Unwritable(usize);

impl Unwritable {
    fn text(&mut self, t: &str) {
        self.0 = self.0.saturating_add(usize::from(unwritable(t)));
    }

    fn texts<'a>(&mut self, texts: impl IntoIterator<Item = &'a Option<String>>) {
        for t in texts.into_iter().flatten() {
            self.text(t);
        }
    }

    fn value(&mut self, v: &Value) {
        v.visit(&mut |v: &Value| match v {
            Value::String(s) | Value::Date(s) => self.text(s.as_str()),
            Value::Dict(d) => {
                for (k, _) in &d.entries {
                    self.text(k.as_str());
                }
            }
            _ => {}
        });
    }

    fn user_data(&mut self, d: &UserData) {
        for (k, v) in &d.0.entries {
            self.text(k.as_str());
            self.value(v);
        }
    }

    fn info(&mut self, properties: &glyphcraft_model::Properties, params: &glyphcraft_model::Params) {
        for p in &properties.0 {
            match &p.value {
                PropertyValue::Single(t) => self.text(t),
                PropertyValue::Localized(all) => {
                    for l in all {
                        self.text(&l.value);
                    }
                }
            }
        }
        for p in params.0.iter().filter(|p| !p.disabled) {
            self.text(&p.name);
            self.value(&p.value);
        }
    }

    fn guides(&mut self, guides: &[glyphcraft_model::Guide]) {
        for g in guides {
            self.texts([&g.name, &g.color, &g.identifier]);
        }
    }

    fn shapes(&mut self, shapes: &[glyphcraft_model::Shape], anchors: &[Anchor]) {
        for s in shapes {
            match s {
                glyphcraft_model::Shape::Path(p) => {
                    self.texts([&p.info.identifier]);
                    for n in &p.nodes {
                        self.texts([&n.info.name, &n.info.identifier]);
                        self.user_data(&n.info.user_data);
                    }
                }
                glyphcraft_model::Shape::Component(c) => {
                    self.text(&c.glyph);
                    self.texts([&c.info.anchor, &c.info.identifier]);
                    for v in &c.info.smart_values {
                        self.text(&v.property);
                    }
                }
                glyphcraft_model::Shape::Image(_) | glyphcraft_model::Shape::Raw(_) => {}
            }
        }
        for a in anchors {
            self.text(&a.name);
            self.texts([&a.info.color, &a.info.identifier]);
            self.user_data(&a.info.user_data);
        }
    }

    fn glyph(&mut self, g: &Glyph) {
        let i = &*g.info;
        self.texts([&i.production, &i.category, &i.sub_category, &i.script, &i.opentype_category, &g.kern_groups.left, &g.kern_groups.right]);
        self.texts(i.metrics_keys.all().map(|(_, v)| v));
        self.texts([&i.case, &i.direction, &i.sort_name, &i.sort_name_keep, &g.kern_groups.top, &g.kern_groups.bottom]);
        for t in &i.tags {
            self.text(t);
        }
        for p in &i.parts {
            self.text(&p.name);
            self.texts([&p.bottom_name, &p.top_name]);
        }
        self.user_data(&i.user_data);
        for l in &g.layers {
            let i = &*l.info;
            self.texts([&i.name]);
            self.texts(i.metrics_keys.all().map(|(_, v)| v));
            self.guides(&i.guides);
            for h in &i.hints {
                self.value(&h.value);
            }
            for a in &i.annotations {
                self.text(&a.kind);
                self.texts([&a.text]);
            }
            self.texts(i.image.iter().map(|x| &x.path));
            self.user_data(&i.user_data);
            self.shapes(&l.shapes, &l.anchors);
            if let Some(b) = &i.background {
                self.shapes(&b.shapes, &b.anchors);
                self.guides(&b.guides);
                self.texts(b.image.iter().map(|x| &x.path));
            }
        }
    }
}

/// How many texts other than notes that go to a UFO's XML files (and to the designspace document,
/// with `designspace`) have a character XML cannot hold. Feature code is not XML, and the names of
/// glyphs have none. Without `whole`, only those of the glyphs and the kerning.
fn unwritable_strings(font: &Font, designspace: bool, whole: bool) -> usize {
    let mut n = Unwritable::default();
    let kerning = &font.kerning;
    for f in kerning.ltr.0.iter().chain(&kerning.rtl.0).chain(&kerning.vertical.0).flat_map(|m| m.firsts.iter()) {
        n.text(&f.first);
        for (second, _) in &f.seconds {
            n.text(second);
        }
    }
    for g in font.glyphs.iter() {
        n.glyph(g);
    }
    if !whole {
        return n.0;
    }
    n.text(&font.family_name);
    n.texts([&font.source.app_version]);
    n.info(&font.info.properties, &font.info.params);
    n.user_data(&font.info.user_data);
    for t in font.display_strings.iter() {
        n.text(t);
    }
    for g in font.groups.iter() {
        n.text(&g.name);
        for m in &g.members {
            n.text(m);
        }
    }
    for s in font.features.prefixes.iter().chain(&font.features.classes) {
        n.text(&s.notes);
    }
    for m in font.masters.iter() {
        n.text(&m.name);
        n.texts([&m.icon, &m.name_parts.weight, &m.name_parts.width, &m.name_parts.custom]);
        n.info(&m.properties, &m.params);
        n.user_data(&m.user_data);
        n.guides(&m.guides);
    }
    if designspace {
        for a in font.axes.iter() {
            n.text(&a.name);
        }
        for i in font.instances.iter() {
            n.text(&i.name);
            n.info(&i.properties, &i.params);
            n.user_data(&i.user_data);
        }
    }
    n.0
}

/// What the UFOs of `font` (the sources of a designspace, or one UFO) leave out of the font's and
/// the masters' information, one line each. `carried` says what our own lib keys bring back; `None`: only
/// the lines the glyphs or the kerning have a part in, for comparing fonts that differ in nothing else
/// ([`info_losses_may_differ`]). A line that reads glyphs or kerning goes outside the `carried` blocks.
pub(crate) fn font_losses(font: &Font, files: FilesFrom, carried: Option<Carried>) -> Vec<String> {
    // The layers and glyphs as the writer writes them.
    let original = font;
    let expanded = crate::colorglyphs::expand(font);
    let font = expanded.as_ref().unwrap_or(font);
    let designspace = files == FilesFrom::Designspace;
    let mut out: Vec<String> = Vec::new();
    if let Some(carried) = carried {
        for m in font.masters.iter().filter(|m| m.extra.get(Family::Designspace, "layer").is_none()) {
            let (read, _) = kept_dict(m, FONTINFO);
            let font_info = Info { params: font.info.params.clone(), ..Default::default() };
            let own = Info { params: m.params.clone(), ..Default::default() };
            let name = if m.name.is_empty() { &m.id } else { &m.name };
            let design = |l: &str| ["guide ", "a guide", "alignment zones", "stems"].iter().any(|what| l.starts_with(what));
            let lost = |l: &String| if design(l) { !carried.design } else { !carried.info };
            for line in info_entries(font, m, &read).1.into_iter().chain(fontinfo::replaced(&font_info, &own, name)).filter(lost) {
                let param = line.split(" (").next().unwrap_or(&line);
                if !out.iter().any(|l| l == &line || (line.contains("replaces it with") && l.split(" (").next() == Some(param))) {
                    out.push(line);
                }
            }
        }
        if font.source.ufo_version == Some(2) {
            out.extend(ufo2_losses(font, files));
        }
    }
    let texts = std::iter::once(&font.note).chain(font.glyphs.iter().map(|g| &g.info.note)).filter(|t| unwritable(t)).count();
    if texts > 0 {
        out.push(format!("control characters in notes, which XML has no place for ({texts})"));
    }
    let others = unwritable_strings(font, designspace, carried.is_some());
    if others > 0 {
        out.push(format!(
            "control characters in names, user data and other texts than notes, which XML has no place for; U+FFFD stands for each ({others})"
        ));
    }
    out.extend(glyph_losses(font));
    out.extend(layer_losses(font, files));
    out.extend(crate::colorkeys::losses(font));
    out.extend(crate::colorglyphs::losses(original));
    out.extend(shape_losses(font, designspace));
    if carried.is_some_and(|c| !c.features) {
        out.extend(crate::features::losses(&font.features));
    }
    out.extend(ownkeys::kerning_losses(font, designspace));
    out.extend(unread_files_replaced(original, files));
    match carried {
        Some(carried) => out.extend(libkeys::losses(font, designspace, carried)),
        // What is alike with nothing and with everything brought back is alike in the cases between.
        None if libkeys::reads_glyphs(font) => {
            out.extend([Carried::NONE, Carried::ALL].into_iter().flat_map(|carried| libkeys::losses(font, designspace, carried)));
        }
        None => {}
    }
    out.extend(glyphkeys::conflict_losses(font, &libkeys::default_id(font)));
    let Some(carried) = carried else { return out };
    // Stems travel as unnamed stem snaps, the horizontal ones first.
    let named = font.stems.iter().filter(|d| !d.name.is_empty() || d.filter.is_some() || !d.extra.is_empty()).count();
    if named > 0 && !carried.design {
        out.push(format!("the font's stem names and filters ({named})"));
    }
    if !font.numbers.is_empty() && !carried.design {
        out.push(format!("the font's numbers ({})", font.numbers.len()));
    }
    // A UFO has a key for the first metric of each standard kind; the overshoots of the others
    // come back as alignment zones.
    let mut seen: Vec<&str> = Vec::new();
    let other = font
        .metrics
        .iter()
        .filter(|d| {
            let first = !seen.contains(&d.kind.as_str());
            seen.push(&d.kind);
            !KIND_ORDER.contains(&d.kind.as_str()) || d.name.is_some() || d.filter.is_some() || !first
        })
        .count();
    if other > 0 && !carried.design {
        out.push(format!("the font's metrics other than the first ascender, cap height, x-height, baseline, descender and italic angle without a name or filter ({other}); their overshoots come back as alignment zones"));
    }
    let italic = font.metrics.iter().find(|d| d.kind == metric::ITALIC_ANGLE);
    for m in font.masters.iter() {
        let name = if m.name.is_empty() { &m.id } else { &m.name };
        if !carried.design && italic.and_then(|d| m.metric_values.on(d.id)).is_some_and(|v| v.over != 0.0) {
            out.push(format!("master `{name}`: the italic angle's overshoot"));
        }
        // A master stored as a layer of another source's UFO has no font information of its own.
        if m.extra.get(Family::Designspace, "layer").is_some() {
            let parts = [
                ("guides", m.guides.len()),
                ("alignment zones other than overshoots", m.zones.len()),
                ("stems", m.stem_values.len()),
                ("numbers", m.number_values.len()),
            ];
            for (what, n) in parts.into_iter().filter(|(_, n)| *n > 0) {
                out.push(format!("master `{name}`: {what} ({n}), as a layer of another UFO"));
            }
        }
    }
    out
}

/// What the UFO and designspace readers hold only in their records of the files as read (the
/// [`Family::Ufo`] and [`Family::Designspace`] entries of [`Extra`]), so that saving the document
/// in another format leaves it out, one line per kind with a count. The other records are file
/// layout (spellings, indentation, file names, element order, which files a UFO had), which the
/// other format does not need.
/// With `ufo_kept` (saving as one UFO), only the designspace document's parts.
pub fn kept_data_losses(font: &Font, ufo_kept: bool) -> Vec<String> {
    let document = font.extra.get(Family::Designspace, "document").and_then(Value::as_str);
    let mut document = document.map(|t| document_data(t, &glyphcraft_model::RaisedRules::of(&font.extra))).unwrap_or_default();
    let traded = font.masters.iter().filter_map(OwnLayer::of).filter(OwnLayer::trades).count();
    if traded > 0 {
        document.push(format!("which UFO layer is the default one, where a source names another layer ({traded})"));
    }
    if ufo_kept {
        return document;
    }
    let (mut code_points, mut notes, mut colours, mut elements) = (0, 0, 0, 0);
    for (g, l) in font.glyphs.iter().flat_map(|g| g.layers.iter().map(move |l| (g, l))) {
        let x = &l.extra;
        code_points += usize::from(ufo_get(x, "unicodes").is_some_and(|v| code_points_of(Some(v)) != g.unicodes));
        notes += usize::from(ufo_get(x, "note").and_then(Value::as_str).is_some_and(|n| n != g.info.note));
        colours += usize::from(ufo_get(x, "markColorRead").is_some());
        elements += x.iter().filter(|e| e.family == Family::Ufo && e.key.as_str().starts_with('+')).count();
    }
    let default_id = font.extra.get(Family::Designspace, "defaultSource").and_then(Value::as_str);
    let live = || font.masters.iter().find(|m| Some(m.id.as_str()) == default_id).or_else(|| font.masters.first()).map(Cow::Borrowed);
    let default = ufo_kept::default_source(font).or_else(live);
    let groups_of = |m: &Master| ufo_get(&m.extra, GROUPS).map(Value::without_spellings);
    let default_groups = default.as_deref().and_then(groups_of);
    let others = font.masters.iter().filter(|m| !matches!(&default, Some(Cow::Borrowed(d)) if d.id == m.id));
    let (mut features, mut groups, mut layer_colours) = (0, 0, 0);
    for m in others {
        features += usize::from(ufo_get(&m.extra, FEATURES_KEY).is_some());
        groups += usize::from(groups_of(m).is_some_and(|g| Some(&g) != default_groups.as_ref()));
    }
    for m in font.masters.iter() {
        if let Some(d) = ufo_get(&m.extra, "layerinfo").and_then(Value::as_dict) {
            layer_colours += d.entries.iter().filter(|(_, v)| v.as_dict().is_some_and(|i| i.get("color").is_some())).count();
        }
    }
    let mut out = Vec::new();
    let lines = [
        (code_points, "code points of a master or UFO layer that differ from the glyph's"),
        (notes, "notes of a master or UFO layer that differ from the glyph's"),
        (colours, "mark colors of a master that differ from the glyph's"),
        (elements, "GLIF elements kept as written"),
        (features, "feature code of a master that differs from the default source's"),
        (groups, "groups of a master that differ from the default source's"),
        (layer_colours, "UFO layer colors"),
    ];
    for (n, what) in lines {
        if n > 0 {
            out.push(format!("{what} ({n})"));
        }
    }
    out.extend(document);
    out
}

/// The parts of a kept designspace document no model field holds: rules that are not alternate
/// layers, variable fonts' axis subsets, and other top-level elements.
fn document_data(text: &str, raised: &glyphcraft_model::RaisedRules<'_>) -> Vec<String> {
    const TYPED: [&str; 6] = ["axes", "sources", "instances", "variable-fonts", "lib", "rules"];
    let Ok(doc) = xml::parse(text) else { return Vec::new() };
    let root = &doc.root;
    let mut out = Vec::new();
    if root.child("rules").is_some_and(|r| r.elements().any(|rule| !raised.holds(rule))) {
        out.push("the designspace's rules, which are not alternate layers".to_string());
    }
    let subsets = root
        .child("variable-fonts")
        .map(|v| v.elements().filter(|e| e.child("axis-subsets").is_some_and(|s| s.elements().next().is_some())).count())
        .unwrap_or_default();
    if subsets > 0 {
        out.push(format!("variable fonts' axis subsets ({subsets})"));
    }
    for e in root.elements().filter(|e| !TYPED.contains(&e.name())) {
        out.push(format!("the designspace's `{}` element", e.name()));
    }
    out
}

/// The glyphs a UFO has no place for: their data has none without a file.
pub(crate) fn glyph_losses(font: &Font) -> Vec<String> {
    let n = font.glyphs.iter().filter(|g| g.layers.is_empty()).count();
    if n > 0 { vec![format!("{GLYPHS_LOST} ({n})")] } else { Vec::new() }
}

/// The layer data a UFO has no place for, not even in a lib key, one line per kind with the number
/// of layers that have it. Layers a UFO cannot hold at all ([`layers_left_out`]) are not counted
/// here.
pub(crate) fn layer_losses(font: &Font, files: FilesFrom) -> Vec<String> {
    let held = if files == FilesFrom::Designspace { with_shared_backgrounds_held(font) } else { None };
    let font = held.as_ref().unwrap_or(font);
    // Colour layers in the list are measured once for the whole walk.
    let _boxes = crate::colorkeys::Scope::enter();
    let designspace = files == FilesFrom::Designspace;
    use glyphcraft_model::{Background, Image, LayerInfo};
    let layer_master = |id: &str| font.masters.iter().any(|m| m.id == id && m.extra.get(Family::Designspace, "layer").is_some());
    let unfiled = |i: &Option<Image>| i.as_ref().is_some_and(|i| i.path.is_none());
    // A GLIF image names a PNG file in the UFO's `images/` folder. Only a UFO source's files
    // travel, from where the writer finds them ([`FilesFrom`]); other formats are not converted.
    // `None`: the writer finds none of the master's files.
    let ufo_prefix = |master: &str| -> Option<String> {
        if !glyphcraft_model::is_ufo_family(font.source.format) {
            return None;
        }
        files_prefix(font, files, master)
    };
    let not_in_images = |i: Option<&Image>, prefix: Option<&str>| {
        i.and_then(|i| i.path.as_deref()).is_some_and(|p| {
            let png = std::path::Path::new(p).extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
            !png || prefix.is_none_or(|prefix| !font.files.0.contains_key(&format!("{prefix}images/{p}")))
        })
    };
    let bg = |i: &LayerInfo, f: &dyn Fn(&Background) -> bool| i.background.as_ref().is_some_and(f);
    let ufo2 = font.source.ufo_version == Some(2);
    let mut counts: Vec<(&str, usize)> = LAYER_LOSSES.iter().map(|w| (*w, 0)).collect();
    for l in font.glyphs.iter().flat_map(|g| g.layers.iter()) {
        let alternate = designspace && crate::designspace::alternate_comes_back(font, l);
        if !l.is_master_layer() && !alternate && (layer_master(&l.master) || in_color_list(font, l)) {
            continue;
        }
        let i = &*l.info;
        let prefix = ufo_prefix(&l.master);
        let among = l.shapes.iter().chain(i.background.iter().flat_map(|b| b.shapes.iter())).filter_map(|s| match s {
            glyphcraft_model::Shape::Image(image) => Some(&**image),
            _ => None,
        });
        let has = [
            unfiled(&i.image) || bg(i, &|b| unfiled(&b.image)),
            ufo2 && (!i.guides.is_empty() || i.image.is_some() || bg(i, &|b| !b.guides.is_empty() || b.image.is_some())),
            not_in_images(i.image.as_ref(), prefix.as_deref())
                || bg(i, &|b| not_in_images(b.image.as_ref(), prefix.as_deref()))
                || among.into_iter().any(|image| not_in_images(Some(image), prefix.as_deref())),
        ];
        for ((_, n), on) in counts.iter_mut().zip(has) {
            *n += usize::from(on);
        }
    }
    counts.into_iter().filter(|(_, n)| *n > 0).map(|(what, n)| format!("{what} ({n})")).collect()
}

/// Whether the lib's font-wide colour layer list holds `l`, which then has no UFO layer.
pub(crate) fn in_color_list(font: &Font, l: &Layer) -> bool {
    crate::colorkeys::listed(font, l).is_some() || crate::colorglyphs::expands(l)
}

/// The UFO layer each layer of `master` other than its master layers goes to in its UFO, of which
/// `layer_masters` are layers ([`Target::layer_masters`]).
pub(crate) fn layer_names<'a>(font: &'a Font, master: &'a Master, layer_masters: Vec<(&'a Master, String)>) -> Vec<(*const Layer, String)> {
    // Colour layers in the list are measured once for the whole walk.
    let _boxes = crate::colorkeys::Scope::enter();
    let source_layers = layer_masters.iter().map(|(_, name)| name.clone()).collect();
    let target = Target { master, default: master, layer_masters, source_layers, prefix: String::new(), designspace: false };
    let mut out = Vec::new();
    for (name, items) in layer_plan(font, &target) {
        for (_, part) in items {
            if let Part::Layer(l) = part {
                out.push((std::ptr::from_ref(l), name.clone()));
            }
        }
    }
    out
}

/// Whether a vertical origin of `master` cannot be measured: it has no ascender.
pub(crate) fn has_no_ascender(font: &Font, master: &Master) -> bool {
    model_frame(font, master).0.is_none()
}

/// Whether the UFO of `master` states vertical metrics, so that a GLIF without a height has
/// height 0.
pub(crate) fn states_vhea(font: &Font, master: &Master) -> bool {
    VHEA_PARAMS.iter().all(|n| master.params.get(n).or_else(|| font.info.params.get(n)).is_some())
}

/// The shape data a GLIF file has no place for, not even in glyphsLib's lib keys
/// ([`crate::shapekeys`]), one line per kind with the number of objects that have it, in the
/// layers a UFO holds (a designspace's: alternate layers too).
pub(crate) fn shape_losses(font: &Font, designspace: bool) -> Vec<String> {
    let held = if designspace { with_shared_backgrounds_held(font) } else { None };
    let font = held.as_ref().unwrap_or(font);
    // Colour layers in the list are measured once for the whole walk.
    let _boxes = crate::colorkeys::Scope::enter();
    use glyphcraft_model::Shape;
    let mut counts = [0usize; SHAPE_LOSSES.len()];
    let ufo2 = font.source.ufo_version == Some(2);
    let layer_master = |id: &str| font.masters.iter().any(|m| m.id == id && m.extra.get(Family::Designspace, "layer").is_some());
    let layers = font.glyphs.iter().flat_map(|g| g.layers.iter()).filter(|l| {
        l.is_master_layer()
            || (ufo_layer_name(font, l).is_some() && !layer_master(&l.master))
            || designspace && crate::designspace::alternate_comes_back(font, l)
    });
    for l in layers {
        let background = l.info.background.as_ref();
        // A full-colour layer that the colour layer list may split goes through `colorglyphs`,
        // which keeps the fills only; any attribute is counted there.
        let split = crate::colorglyphs::expands(l) || crate::colorglyphs::paints_master(l);
        counts[11] += usize::from(!ufo2 && identifiers_lost(l));
        // Whether the object libs ([`crate::shapedata`]) hold this layer's data.
        let libs = !ufo2 && l.info.user_data.get(shapekeys::OBJECT_LIBS).is_none_or(|v| v.as_dict().is_some());
        let shapes = l.shapes.iter().map(|s| (s, false)).chain(background.into_iter().flat_map(|b| b.shapes.iter().map(|s| (s, true))));
        for (s, in_background) in shapes {
            let kept = libs && !(split && !in_background);
            match s {
                Shape::Path(p) => {
                    let any = p.info.locked || !p.info.attrs.is_empty();
                    let lost = crate::pathkeys::lost(p) && !(kept && crate::shapedata::keeps_attrs(&p.info.attrs));
                    counts[0] += usize::from(if split && !in_background { any } else { lost });
                    if !kept {
                        counts[1] += p.nodes.iter().filter(|n| n.locked || !n.orientation.is_left()).count();
                        counts[2] += p.nodes.iter().filter(|n| n.tangent).count();
                        counts[3] += usize::from(!p.closed && p.nodes.first().is_some_and(|n| n.smooth));
                        counts[10] += usize::from(p.extra.get(Family::Native, CONTOUR_NAME).is_some());
                    }
                    // A GLIF of format 1, which a UFO 3 may have too, has no object libs.
                    let data = if in_background { background.map(|b| &b.extra) } else { Some(&l.extra) };
                    let older = data.and_then(|x| ufo_get(x, "format")).and_then(Value::as_num).is_some_and(|n| n.as_f64() == 1.0);
                    if !libs || older {
                        counts[12] += p.nodes.iter().filter(|n| n.is_super_smooth()).count();
                    }
                    counts[9] += usize::from(ufo2 && (p.info.identifier.is_some() || p.nodes.iter().any(|n| n.info.identifier.is_some())));
                }
                Shape::Component(c) => {
                    let i = &*c.info;
                    let placed = i.alignment != glyphcraft_model::Alignment::Default || i.anchor.is_some() || i.locked || !i.smart_values.is_empty();
                    let data = i.master_id.is_some() || !i.orientation.is_left() || !i.attrs.is_empty() || !i.user_data.is_empty();
                    counts[4] += usize::from(!kept && in_background && placed);
                    counts[5] += usize::from(data && !(kept && crate::shapedata::keeps_attrs(&i.attrs)));
                    counts[9] += usize::from(ufo2 && i.identifier.is_some());
                }
                // Their lib key needs no identifiers; what it cannot hold is counted below.
                Shape::Image(_) => counts[8] += usize::from(split && !in_background),
                Shape::Raw(_) => {}
            }
        }
        if !split {
            counts[8] += crate::shapedata::images_left_out(&l.shapes);
        }
        counts[8] += background.map_or(0, |b| crate::shapedata::images_left_out(&b.shapes));
        for a in l.anchors.iter().chain(background.into_iter().flat_map(|b| b.anchors.iter())) {
            counts[6] += usize::from(!libs && (a.info.locked || !a.info.orientation.is_left()));
            counts[9] += usize::from(ufo2 && (a.info.identifier.is_some() || a.info.color.is_some()));
        }
        counts[7] += usize::from(shapekeys::anchor_data_lost(l, ufo2));
    }
    SHAPE_LOSSES.iter().zip(counts).filter(|(_, n)| *n > 0).map(|(what, n)| format!("{what} ({n})")).collect()
}

/// Whether an object of the layer has an identifier or a colour the writer leaves out: one that is
/// not valid, or an identifier another object of the layer has.
fn identifiers_lost(l: &Layer) -> bool {
    use glyphcraft_model::Shape;
    let mut seen: HashSet<String> = HashSet::new();
    let mut lost = |id: Option<&String>| id.is_some_and(|i| !valid::identifier(i) || !seen.insert(i.clone()));
    let not_a_color = |c: Option<&String>| c.is_some_and(|c| !valid::color(c));
    l.info.guides.iter().any(|g| lost(g.identifier.as_ref()) || not_a_color(g.color.as_ref()))
        || l.shapes.iter().any(|s| match s {
            Shape::Path(p) => lost(p.info.identifier.as_ref()) || p.nodes.iter().any(|n| lost(n.info.identifier.as_ref())),
            Shape::Component(c) => lost(c.info.identifier.as_ref()),
            _ => false,
        })
        || l.anchors.iter().any(|a| lost(a.info.identifier.as_ref()) || not_a_color(a.info.color.as_ref()))
}

/// The kinds of shape data [`shape_losses`] reports, as its lines begin.
pub const SHAPE_LOSSES: [&str; 13] = [
    "the paths' locks and drawing attributes, where neither the path attributes key nor the color layer list holds them",
    "the nodes' locks and orientations",
    "tangent nodes, written as smooth",
    "smooth first nodes of open paths",
    "the alignment, anchors, locks and smart values of components in backgrounds",
    "the components' source masters, orientations, drawing attributes and user data",
    "the anchors' locks and orientations",
    "the anchors' user data, without an identifier to keep it under",
    "images among the shapes",
    "shape identifiers and anchor colors, which UFO 2 has no place for",
    "the paths' contour names",
    "layers with identifiers or colors that are not valid or that another object of the glyph has, which are left out",
    "super-smooth nodes, written as smooth nodes where the outline passes them",
];

/// The kinds of layer data [`layer_losses`] reports, as its lines begin.
pub const LAYER_LOSSES: [&str; 3] = [
    "the layers' images without a file",
    "the layers' guides and images, which UFO 2 has no place for",
    "the layers' image files, which are not PNG files in the UFO's images folder",
];

/// The line [`glyph_losses`] reports, as it begins.
pub const GLYPHS_LOST: &str = "glyphs without layers, which a UFO has no file for";

/// What one glyph puts into a UFO layer: a layer, or a layer's background with the layer's width.
enum Part<'a> {
    Layer(&'a Layer),
    Background(&'a glyphcraft_model::Background, f64),
}

impl<'a> Part<'a> {
    fn layer(&self, master: &str) -> Cow<'a, Layer> {
        match self {
            Part::Layer(l) => Cow::Borrowed(*l),
            Part::Background(b, over) => Cow::Owned(background_layer(b, master, *over)),
        }
    }
}

/// UFO layers by name, each with what the glyphs put into it.
type Plan<'a> = Vec<(String, Vec<(&'a Glyph, Part<'a>)>)>;

/// The name of the default layer of `m`'s UFO: the kept one. In a new UFO it is the one its master's
/// layer lib keeps, as glyphsLib names it.
fn default_name_of(m: &Master) -> String {
    let kept = ufo_get(&m.extra, LAYERCONTENTS).map(crate::ownlayer::pairs).unwrap_or_default();
    kept.into_iter().find(|(_, d)| *d == DEFAULT_DIR).map_or_else(|| glyphkeys::default_layer_name(m), |(n, _)| n.to_string())
}

/// The names of the layers in one UFO, as [`layer_plan`] gives them out. A name that a reader takes for
/// something goes only to the layer that is it: the default layer's, a source's, an intermediate layer's,
/// `public.background` and `<layer>.background`. Another layer that is called so gets `<name> #<n>`, and
/// [`crate::ownkeys`] keeps what it is called.
struct LayerNaming {
    /// The names of the default layer and of the layers that sources name.
    sources: HashSet<String>,
    /// Those of the intermediate layers, which a designspace has sources for.
    braces: HashSet<String>,
    /// How the names in the files differ from the model's.
    own: Option<OwnLayer>,
    /// Every name given.
    given: HashSet<String>,
    /// The number to try next for a name that a glyph has several layers of.
    next: HashMap<String, usize>,
}

/// What a glyph has in a UFO when one of its layers gets a name.
struct InGlyph {
    /// Whether it is in the UFO's default layer.
    has_master: bool,
    /// The names of the UFO layers it is in.
    names: HashSet<String>,
}

impl LayerNaming {
    fn new(font: &Font, target: &Target<'_>) -> Self {
        let mut sources: HashSet<String> = target.source_layers.iter().cloned().collect();
        sources.extend([DEFAULT_LAYER.to_string(), default_name_of(target.master)]);
        let layers = font.glyphs.iter().flat_map(|g| g.layers.iter()).filter(|l| l.master == target.master.id && !l.is_master_layer());
        let braces = layers.filter(|l| crate::designspace::intermediate_comes_back(font, l)).filter_map(|l| ufo_layer_name(font, l)).collect();
        Self { sources, braces, own: OwnLayer::of(target.master).filter(OwnLayer::trades), given: HashSet::new(), next: HashMap::new() }
    }

    /// Whether a reader would take the UFO layer `name` for something that the layer `l` of the glyph isn't.
    fn means_another(&self, l: &Layer, name: &str, is_brace: bool, of: &InGlyph) -> bool {
        let background = format!("{name}{BACKGROUND_SUFFIX}");
        let exchanged = |own: &OwnLayer| own.model_name(&own.file_name(name)) != name || l.is_background_layer() && own.exchanges(name);
        self.sources.contains(name)
            || !is_brace && self.braces.contains(name)
            || self.own.as_ref().is_some_and(exchanged)
            || name == BACKGROUND && of.has_master
            || name.strip_suffix(BACKGROUND_SUFFIX).is_some_and(|of_layer| of.names.contains(of_layer))
            // The layer's own background needs the name beside it, and another layer there would be read as one.
            || background != BACKGROUND && of.names.contains(&background)
            || l.info.background.is_some()
                && (background == BACKGROUND || self.sources.contains(&background) || self.braces.contains(&background))
    }

    /// The name for the layer `l`, called `natural`, of a glyph. Names of several layers of one glyph are numbered
    /// through the whole UFO, as in glyphsLib's `to_ufo_layer`.
    fn give(&mut self, l: &Layer, natural: String, is_brace: bool, of: &mut InGlyph) -> String {
        let doubled = of.names.contains(&natural);
        let mut name = natural.clone();
        if doubled || self.means_another(l, &natural, is_brace, of) {
            let mut n = if doubled { self.next.get(&natural).copied().unwrap_or(1) } else { 1 };
            loop {
                name = format!("{natural} #{n}");
                n = n.saturating_add(1);
                let free = !of.names.contains(&name) && !(doubled && self.given.contains(&name));
                if free && !self.means_another(l, &name, false, of) {
                    break;
                }
            }
            if doubled {
                self.next.insert(natural, n);
            }
        }
        of.names.insert(name.clone());
        if l.info.background.is_some() {
            of.names.insert(format!("{name}{BACKGROUND_SUFFIX}"));
        }
        self.given.insert(name.clone());
        name
    }
}

/// The UFO layers of `target`'s UFO other than the default one, in the order glyphsLib makes
/// them (`to_ufo_layers`): first the master layers' backgrounds (`public.background`) and the
/// layer masters' layers, then the other layers of the master glyph by glyph, each followed by
/// its background (`<UFO layer>.background`). [`LayerNaming`] names them.
fn layer_plan<'a>(font: &'a Font, target: &Target<'a>) -> Plan<'a> {
    let mut plan: Plan<'a> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut put = |name: String, g: &'a Glyph, part: Part<'a>| match places.get(&name).and_then(|at| plan.get_mut(*at)) {
        Some((_, items)) => items.push((g, part)),
        None => {
            places.insert(name.clone(), plan.len());
            plan.push((name, vec![(g, part)]));
        }
    };
    let master = target.master;
    let mut naming = LayerNaming::new(font, target);
    let mut in_glyphs: Vec<InGlyph> = Vec::with_capacity(font.glyphs.len());
    for g in font.glyphs.iter() {
        let mut names: HashSet<String> = HashSet::new();
        // No drawing is left out where two of the glyph's have one name.
        let mut add = |name: String, part: Part<'a>| {
            let name = crate::ownlayer::first_free(&name, |n| !names.contains(n));
            names.insert(name.clone());
            put(name, g, part);
        };
        let held = g.layer(&master.id);
        if let Some(l) = held
            && let Some(b) = l.info.background.as_ref()
        {
            // A glyph made of an alternate layer has that layer's background UFO layer.
            let own = l.extra.get(Family::Designspace, BACKGROUND_LAYER).and_then(Value::as_str);
            let name = own.filter(|n| !naming.sources.contains(*n) && !naming.braces.contains(*n)).unwrap_or(BACKGROUND);
            add(name.to_string(), Part::Background(b, l.width));
        }
        for (m, name) in &target.layer_masters {
            if let Some(l) = g.layers.iter().find(|l| l.id == m.id && l.master == m.id) {
                add(name.clone(), Part::Layer(l));
                if let Some(b) = &l.info.background {
                    add(format!("{name}{BACKGROUND_SUFFIX}"), Part::Background(b, l.width));
                }
            }
        }
        in_glyphs.push(InGlyph { has_master: held.is_some(), names });
    }
    for (g, of) in font.glyphs.iter().zip(&mut in_glyphs) {
        let mut waiting: Vec<(&'a Layer, String, u8)> = Vec::new();
        for l in g.layers.iter().filter(|l| l.master == master.id && !l.is_master_layer()) {
            let Some(name) = ufo_layer_name(font, l) else { continue };
            // First the layers whose names say what they are, last those that are called like a background.
            let is_brace = crate::designspace::intermediate_comes_back(font, l);
            let turn = if is_brace || l.info.attrs.color_palette.is_some() { 0 } else { 1 + u8::from(name.ends_with(BACKGROUND_SUFFIX)) };
            waiting.push((l, name, turn));
        }
        let mut names: Vec<(usize, String)> = Vec::with_capacity(waiting.len());
        for now in 0..=2 {
            for (i, (l, name, _)) in waiting.iter().enumerate().filter(|(_, (_, _, turn))| *turn == now) {
                let is_brace = crate::designspace::intermediate_comes_back(font, l);
                names.push((i, naming.give(l, name.clone(), is_brace, of)));
            }
        }
        names.sort_unstable_by_key(|(i, _)| *i);
        for ((l, _, _), (_, name)) in waiting.into_iter().zip(names) {
            if let Some(b) = &l.info.background {
                put(name.clone(), g, Part::Layer(l));
                put(format!("{name}{BACKGROUND_SUFFIX}"), g, Part::Background(b, l.width));
            } else {
                put(name, g, Part::Layer(l));
            }
        }
    }
    plan
}

/// The UFO layer glyphsLib writes a layer other than a master layer to (`to_ufo_layer`): a
/// colour palette layer to `color.<index>` (65535 for the text colour), an intermediate layer
/// of a version 3 or 4 document to its coordinates in braces (`{550, 100}`; version 2's name
/// already says them), any other to its name. `None` for an alternate layer (glyphsLib makes
/// those separate glyphs with designspace rules) and a layer without a name, which
/// [`crate::ownkeys`] gives one where a UFO is to hold them, and for a colour layer the lib's font-wide list holds ([`crate::colorkeys`]).
pub fn ufo_layer_name(font: &Font, l: &Layer) -> Option<String> {
    use glyphcraft_model::PaletteEntry;
    let a = &l.info.attrs;
    if !a.axis_rules.is_empty() || crate::colorkeys::listed(font, l).is_some() || crate::colorglyphs::expands(l) {
        return None;
    }
    if let Some(p) = a.color_palette {
        // A UFO's own layer keeps its name: the mapping in the glyph's lib names it.
        if let Some(n) = l.info.name.as_deref()
            && glyphcraft_model::is_ufo_family(font.source.format)
            && font.masters.iter().find(|m| m.id == l.master).is_some_and(|m| lists_layer(m, n))
        {
            return Some(n.to_string());
        }
        let index = match p {
            PaletteEntry::Index(i) => i,
            PaletteEntry::Foreground => u16::MAX,
        };
        return Some(format!("color.{index}"));
    }
    if !a.coordinates.is_empty() && font.source.glyphs_version != Some(2) {
        // A document read from a UFO or designspace keeps a name that states the coordinates
        // (a version 2 source's, such as `Bold {600}`).
        if font.source.glyphs_version.is_none()
            && let Some(n) = l.info.name.as_deref()
            && braced_coordinates(n).is_some_and(|c| c.iter().map(|v| Some(*v)).eq(a.coordinates.in_order(&font.axes).iter().copied()))
        {
            return Some(n.to_string());
        }
        let master = font.masters.iter().find(|m| m.id == l.master);
        let parts = a
            .coordinates
            .in_order(&font.axes)
            .iter()
            .enumerate()
            .map(|(i, c)| c.or_else(|| master.and_then(|m| m.location.in_order(&font.axes).get(i).copied())).map(|v| glif::fmt_number(v, false)))
            .collect::<Option<Vec<_>>>()?;
        return Some(format!("{{{}}}", parts.join(", ")));
    }
    l.info.name.clone().filter(|n| !n.is_empty())
}

/// Whether the UFO `m` was read from has a layer called `name` beside the default one.
fn lists_layer(m: &Master, name: &str) -> bool {
    let list = ufo_get(&m.extra, LAYERCONTENTS).and_then(Value::as_array);
    list.into_iter()
        .flat_map(|a| &a.items)
        .any(|p| matches!(p.as_array().map(|a| a.items.as_slice()), Some([n, d]) if n.as_str() == Some(name) && d.as_str() != Some(DEFAULT_DIR)))
}

/// The coordinates a layer name states between its first `{` and the `}` after it, as glyphsLib
/// reads a version 2 name (`Bold {600, 100}`).
pub(crate) fn braced_coordinates(name: &str) -> Option<Vec<f64>> {
    let open = name.find('{')?;
    let rest = name.get(open + 1..)?;
    let inner = rest.get(..rest.find('}')?)?;
    let v: Vec<f64> = inner.split(',').map(|p| p.trim().parse::<f64>().ok().filter(|f| f.is_finite())).collect::<Option<_>>()?;
    (v.len() <= glyphcraft_model::MAX_AXIS_VALUES).then_some(v)
}

/// `font` with the backgrounds of all masters that are tied to a layer of another source's UFO, which holds none of its
/// own, tied to the master of that UFO: a designspace keeps them there. `None` when it has none.
pub(crate) fn with_shared_backgrounds_held(font: &Font) -> Option<Font> {
    let holders: HashMap<&str, &str> = font
        .masters
        .iter()
        .filter(|m| m.extra.get(Family::Designspace, "layer").is_some())
        .map(|m| (m.id.as_str(), font.ufo_master(m).id.as_str()))
        .filter(|(m, holder)| m != holder)
        .collect();
    let moves = |l: &Layer| l.is_for_all_masters() && holders.contains_key(l.master.as_str());
    let found: Vec<usize> = font.glyphs.iter().enumerate().filter(|(_, g)| g.layers.iter().any(moves)).map(|(i, _)| i).collect();
    if holders.is_empty() || found.is_empty() {
        return None;
    }
    let mut out = font.clone();
    for i in found {
        let Some(mut g) = out.glyphs.get_mut_at(i) else { continue };
        for l in g.layers.iter_mut().filter(|l| moves(l)) {
            if let Some(holder) = holders.get(l.master.as_str()) {
                l.master = (*holder).to_string();
            }
        }
    }
    Some(out)
}

/// How many layers other than master layers the files cannot hold: the other layers of masters
/// stored as a layer of another source's UFO.
pub fn layers_left_out(font: &Font, designspace: bool) -> usize {
    layers_left_out_by_glyph(font, designspace).iter().map(|(_, n)| n).sum()
}

/// [`layers_left_out`] by glyph, in font order: each glyph that loses layers and how many.
pub fn layers_left_out_by_glyph(font: &Font, designspace: bool) -> Vec<(String, usize)> {
    let held = if designspace { with_shared_backgrounds_held(font) } else { None };
    let font = held.as_ref().unwrap_or(font);
    let expanded = crate::colorglyphs::expand(font);
    let font = expanded.as_ref().unwrap_or(font);
    // Colour layers in the list are measured once for the whole walk.
    let _boxes = crate::colorkeys::Scope::enter();
    if font.source.ufo_version == Some(2) {
        // A UFO 2 holds the masters' own outlines and nothing else.
        let lost = |l: &Layer| usize::from(!l.is_master_layer()) + usize::from(l.info.background.is_some());
        return font.glyphs.iter().map(|g| (g.name.clone(), g.layers.iter().map(lost).sum())).filter(|(_, n)| *n > 0).collect();
    }
    let layer_master = |id: &str| font.masters.iter().any(|m| m.id == id && m.extra.get(Family::Designspace, "layer").is_some());
    let left_out = |l: &Layer| {
        !l.is_master_layer()
            && layer_master(&l.master)
            && !(designspace && crate::designspace::alternate_comes_back(font, l))
            && crate::colorkeys::listed(font, l).is_none()
    };
    font.glyphs.iter().map(|g| (g.name.clone(), g.layers.iter().filter(|l| left_out(l)).count())).filter(|(_, n)| *n > 0).collect()
}

pub(crate) fn code_points_of(v: Option<&Value>) -> Vec<u32> {
    v.and_then(Value::as_array)
        .map(|a| a.items.iter().filter_map(|v| v.as_num().and_then(int_of)).filter_map(|i| u32::try_from(i).ok()).collect())
        .unwrap_or_default()
}

/// The renames ufoLib makes reading the UFO 2 a master was read from ([`kerning::ufo2_renames`]),
/// worked out from its kept files.
fn kept_renames(font: &Font, master: &Master, version: u32) -> kerning::Renames {
    if version != 2 {
        return kerning::Renames::default();
    }
    let (groups, had) = kept_dict(master, GROUPS);
    if !had {
        return kerning::Renames::default();
    }
    let (kept_kerning, _) = kept_dict(master, KERNING);
    let names: HashSet<&str> =
        font.glyphs.iter().filter(|g| g.layers.iter().any(|l| l.master == master.id && l.is_master_layer())).map(|g| g.name.as_str()).collect();
    kerning::ufo2_renames(&groups, Some(&kept_kerning), &names)
}

/// A kerning group's name in the file, whose groups as read are `kept`: in a UFO 2 its old name, or
/// `@MMK_L_`/`@MMK_R_` and its name for a new group.
fn file_group_name(name: &str, version: u32, renames: &kerning::Renames, kept: &HashMap<&str, &Value>) -> String {
    if version != 2 || kept.contains_key(name) {
        return name.to_string();
    }
    if let Some(old) = renames.old_name(name) {
        return old.to_string();
    }
    match (name.strip_prefix(KERN1), name.strip_prefix(KERN2)) {
        (Some(g), _) => format!("@MMK_L_{g}"),
        (_, Some(g)) => format!("@MMK_R_{g}"),
        _ => name.to_string(),
    }
}

/// The kerning groups a glyph is in.
#[derive(Default)]
struct Sides {
    /// The first-side group (`public.kern1.`), at the glyph's right.
    right: Option<String>,
    left: Option<String>,
    /// Another group of a side has the glyph too, which the specification rules out.
    doubled: bool,
}

/// What a `groups.plist` says: each glyph's kerning groups, the first of a side when it is in
/// several, and the other groups that are lists of names.
struct ReadGroups<'a> {
    sides: HashMap<&'a str, Sides>,
    others: Vec<Group>,
}

/// The UFO 3 names of the group `group` of a file. A UFO 2 group used on both sides is a kerning group
/// of each.
fn group_names<'a>(group: &'a str, renames: &'a kerning::Renames) -> Vec<&'a str> {
    let names: Vec<&str> = [true, false].into_iter().filter_map(|first| renames.new_name(first, group)).collect();
    if names.is_empty() { vec![group] } else { names }
}

fn kern_sides<'a>(groups: &'a Dict, renames: &kerning::Renames) -> ReadGroups<'a> {
    let mut out = ReadGroups { sides: HashMap::new(), others: Vec::new() };
    for (group, members) in &groups.entries {
        for name in group_names(group.as_str(), renames) {
            let (right, short) = match (name.strip_prefix(KERN1), name.strip_prefix(KERN2)) {
                (Some(s), _) => (true, s),
                (_, Some(s)) => (false, s),
                _ => {
                    if kerning::is_name_list(members) {
                        out.others.push(Group { name: name.to_string(), members: strings(Some(members)) });
                    }
                    continue;
                }
            };
            for m in members.as_array().into_iter().flat_map(|a| &a.items).filter_map(Value::as_str) {
                let sides = out.sides.entry(m).or_default();
                let slot = if right { &mut sides.right } else { &mut sides.left };
                match slot {
                    None => *slot = Some(short.to_string()),
                    Some(first) => sides.doubled |= first.as_str() != short,
                }
            }
        }
    }
    out
}

fn name_list<'a>(names: impl Iterator<Item = &'a str>) -> Value {
    Value::Array(Array { items: names.map(str_value).collect(), ..Default::default() })
}

/// `groups.plist`: the kept groups, with kerning groups made from the kerning groups of the
/// glyphs the UFO speaks for and the other groups from the font's groups. A kept group that is
/// not a list of names stays.
fn write_groups(font: &Font, master: &Master, version: u32, scope: &Scope<'_>) -> Dict {
    let (mut groups, _) = kept_dict(master, GROUPS);
    let renames = kept_renames(font, master, version);
    let mut made: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let as_read = groups.lookup();
    for g in font.glyphs.iter().filter(|g| scope.holds(g)) {
        if let Some(r) = &g.kern_groups.right {
            made.entry(file_group_name(&format!("{KERN1}{r}"), version, &renames, &as_read)).or_default().push(&g.name);
        }
        if let Some(l) = &g.kern_groups.left {
            made.entry(file_group_name(&format!("{KERN2}{l}"), version, &renames, &as_read)).or_default().push(&g.name);
        }
    }
    // Kerning groups that no glyph is in any more go, unless they were empty already or name glyphs
    // the UFO does not have; other groups go when the font no longer has them.
    let is_kern = |k: &str| k.starts_with(KERN1) || k.starts_with(KERN2) || renames.is_old(k);
    for (k, v) in groups.entries.iter().filter(|(k, _)| is_kern(k.as_str())) {
        if strings(Some(v)).iter().any(|m| scope.foreign(m)) {
            made.entry(k.as_str().to_string()).or_default();
        }
    }
    let others: HashSet<&str> = font.groups.iter().map(|g| g.name.as_str()).collect();
    groups.retain(
        |k, v| {
            if is_kern(k) { made.contains_key(k) || strings(Some(v)).is_empty() } else { !kerning::is_name_list(v) || others.contains(k) }
        },
    );
    patch_all(&mut groups, font.groups.iter().map(|g| (g.name.clone(), Some(name_list(g.members.iter().map(String::as_str))))));
    let kept = groups.lookup();
    let mut kerning_groups: Vec<(String, Option<Value>)> = Vec::with_capacity(made.len());
    for (name, members) in made {
        let kept_members = strings(kept.get(name.as_str()).copied());
        // Kept order for the members that stay; new members after them, in glyph order.
        let now: HashSet<&str> = members.iter().copied().collect();
        let mut ordered: Vec<&str> = kept_members.iter().map(String::as_str).filter(|m| now.contains(m) || scope.foreign(m)).collect();
        let mut placed: HashSet<&str> = ordered.iter().copied().collect();
        ordered.extend(members.iter().copied().filter(|m| placed.insert(m)));
        kerning_groups.push((name, Some(name_list(ordered.into_iter()))));
    }
    patch_all(&mut groups, kerning_groups);
    groups
}

/// Whether a master was read from a UFO 1 or 2, whose kerning groups have names of their own.
fn read_from_ufo2(master: &Master) -> bool {
    let version = ufo_get(&master.extra, METAINFO).and_then(Value::as_dict).and_then(|d| d.get("formatVersion")).and_then(as_f64);
    version.is_some_and(|v| v < 3.0)
}

/// The groups a master's UFO had when read, under the names a file of the format `version` gives
/// them, and the renames that tell its kerning groups.
fn read_groups(font: &Font, master: &Master, version: u32) -> (Dict, kerning::Renames) {
    let (groups, _) = kept_dict(master, GROUPS);
    if !read_from_ufo2(master) {
        return (groups, kerning::Renames::default());
    }
    let renames = kept_renames(font, master, 2);
    if version == 2 {
        return (groups, renames);
    }
    let mut out = Dict::new();
    for (group, members) in &groups.entries {
        out.entries.extend(group_names(group.as_str(), &renames).into_iter().map(|name| (Str::new(name), members.clone())));
    }
    (out, kerning::Renames::default())
}

/// Adds the names a list does not have.
fn push_names<'n>(list: &mut Array, names: impl IntoIterator<Item = &'n str>) {
    let mut placed: HashSet<String> = list.items.iter().filter_map(Value::as_str).map(str::to_string).collect();
    list.items.extend(names.into_iter().filter(|n| placed.insert((*n).to_string())).map(str_value));
}

/// The kerning groups an edit gave a glyph: per side `None` while the side was not edited.
#[derive(Clone, Copy)]
struct SideEdits<'a> {
    first: Option<Option<&'a str>>,
    second: Option<Option<&'a str>>,
}

/// Whether a glyph's kerning group or another group of the font was edited since the sources were read.
/// A deleted glyph's groups are no edit, nor is its name gone from a group.
fn groups_edited(font: &Font, version: u32, scopes: &Scopes<'_>) -> bool {
    let files: Vec<(Dict, kerning::Renames)> = scopes.bases.iter().map(|m| read_groups(font, m, version)).collect();
    let read: Vec<ReadGroups<'_>> = files.iter().map(|(groups, renames)| kern_sides(groups, renames)).collect();
    // Without a record the source of a glyph that neither this master nor the default one has is not known.
    let known = |g: &&Glyph| scopes.base_of.contains_key(g.name.as_str()) || scopes.first_holds(g);
    if font.glyphs.iter().map(|g| &**g).filter(known).any(|g| scopes.edits(&read, g).is_some()) {
        return true;
    }
    let had = scopes.first().map(names_read).unwrap_or_default();
    let deleted = |n: &str| had.contains(n) && font.glyph(n).is_none();
    let others = read.first().map(|r| r.others.as_slice()).unwrap_or_default();
    let was: HashMap<&str, &Group> = others.iter().map(|g| (g.name.as_str(), g)).collect();
    let same = |now: &Group| {
        was.get(now.name.as_str()).is_some_and(|was| {
            let left = |g: &Group| g.members.iter().filter(|n| !deleted(n)).cloned().collect::<Vec<_>>();
            left(was) == left(now)
        })
    };
    font.groups.len() != others.len() || !font.groups.iter().all(same)
}

/// `groups.plist` of a master that keeps its own ([`Scopes`]): the file as read, with what was edited
/// since. A glyph whose kerning group on a side was edited leaves its groups of that side and joins
/// the new one, and a deleted glyph leaves every kerning group. Members that were taken out of or put
/// into one of the font's other groups are taken out of or put into the master's group of that name.
/// Everything else stays: groups only this file has, and members only it gives a group.
fn own_groups(font: &Font, master: &Master, version: u32, scopes: &Scopes<'_>) -> Dict {
    if ufo_get(&master.extra, GROUPS).is_none() {
        // A source without the file gets the font's groups once they were edited.
        let edited = groups_edited(font, version, scopes);
        return if edited { write_groups(font, master, version, &scopes.own) } else { Dict::new() };
    }
    let (mut groups, renames) = read_groups(font, master, version);
    let files: Vec<(Dict, kerning::Renames)> = scopes.bases.iter().map(|m| read_groups(font, m, version)).collect();
    let read: Vec<ReadGroups<'_>> = files.iter().map(|(groups, renames)| kern_sides(groups, renames)).collect();

    let mut edits: HashMap<&str, SideEdits<'_>> = HashMap::new();
    for g in scopes.held() {
        if let Some(e) = scopes.edits(&read, g) {
            edits.insert(g.name.as_str(), e);
        }
    }
    let mut emptied: HashSet<String> = HashSet::new();
    for (key, members) in &mut groups.entries {
        let Value::Array(members) = members else { continue };
        let sides: Vec<(bool, &str)> = group_names(key.as_str(), &renames)
            .into_iter()
            .filter_map(|n| n.strip_prefix(KERN1).map(|s| (true, s)).or_else(|| n.strip_prefix(KERN2).map(|s| (false, s))))
            .collect();
        if sides.is_empty() || members.items.is_empty() {
            continue;
        }
        let stays = |n: &str| match edits.get(n) {
            Some(e) => sides.iter().any(|(first, name)| {
                let edit = if *first { e.first } else { e.second };
                edit.is_none_or(|now| now == Some(*name))
            }),
            None => font.glyph(n).is_some() || scopes.own.foreign(n),
        };
        members.items.retain(|v| v.as_str().is_none_or(stays));
        if members.items.is_empty() {
            emptied.insert(key.as_str().to_string());
        }
    }
    let mut added: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    {
        let kept = groups.lookup();
        for g in scopes.held() {
            let Some(e) = edits.get(g.name.as_str()) else { continue };
            for (prefix, now) in [(KERN1, e.first), (KERN2, e.second)] {
                if let Some(Some(name)) = now {
                    added.entry(file_group_name(&format!("{prefix}{name}"), version, &renames, &kept)).or_default().push(&g.name);
                }
            }
        }
    }

    // The other groups. An edit is told by the members the group had in the source read as the default.
    let is_kern = |key: &str| group_names(key, &renames).iter().any(|n| n.starts_with(KERN1) || n.starts_with(KERN2));
    let read_others = read.first().map(|r| r.others.as_slice()).unwrap_or_default();
    let now: HashMap<&str, &Group> = font.groups.iter().map(|g| (g.name.as_str(), g)).collect();
    let was: HashSet<&str> = read_others.iter().map(|g| g.name.as_str()).collect();
    let mut removed: HashSet<&str> = HashSet::new();
    for w in read_others {
        let Some(n) = now.get(w.name.as_str()) else {
            removed.insert(w.name.as_str());
            continue;
        };
        if w.members == n.members {
            continue;
        }
        let had: HashSet<&str> = w.members.iter().map(String::as_str).collect();
        let has: HashSet<&str> = n.members.iter().map(String::as_str).collect();
        if let Some(Value::Array(list)) = groups.get_mut(&w.name).filter(|v| kerning::is_name_list(v)) {
            list.items.retain(|v| v.as_str().is_none_or(|m| has.contains(m) || !had.contains(m)));
            push_names(list, n.members.iter().map(String::as_str).filter(|m| !had.contains(m)));
        }
    }
    for n in font.groups.iter().filter(|g| !was.contains(g.name.as_str())) {
        added.entry(n.name.clone()).or_default().extend(n.members.iter().map(String::as_str));
    }
    let mut new: Vec<(String, Option<Value>)> = Vec::new();
    for (key, names) in added {
        match groups.get_mut(&key) {
            Some(Value::Array(list)) => push_names(list, names),
            _ => new.push((key, Some(name_list(names.into_iter())))),
        }
    }
    patch_all(&mut groups, new);
    groups.retain(|k, v| {
        !(emptied.contains(k) && v.as_array().is_some_and(|a| a.items.is_empty()) || removed.contains(k) && kerning::is_name_list(v) && !is_kern(k))
    });
    groups
}

/// Renames the kerning group `from` of one side of the glyphs in the `groups.plist` each master
/// keeps from its UFO, before the glyphs' groups are renamed: every source's group follows, with the
/// members only it has. `first` is the side of a pair's first glyph (a glyph's right side). A group
/// `to` that a file has already takes the members in.
pub fn rename_kept_group(font: &mut Font, first: bool, from: &str, to: &str) {
    let side = |g: &Glyph, right: bool| if right { g.kern_groups.right.clone() } else { g.kern_groups.left.clone() };
    // The groups of glyphs with right-to-left pairs change places in the file: it has them in a group
    // of the other side, which follows when no glyph is in that one as the model has it.
    let named = |right: bool| font.glyphs.iter().filter(move |g| side(g, right).as_deref() == Some(from)).map(|g| g.name.as_str());
    let flipped = named(!first).next().is_none() && {
        let key = format!("{}{from}", if first { KERN2 } else { KERN1 });
        let members: HashSet<&str> = named(first).collect();
        let read = ufo_kept::default_source(font).or_else(|| glyphcraft_model::axes::default_source(font).map(Cow::Borrowed));
        read.is_some_and(|m| {
            let (groups, renames) = read_groups(font, &m, 2);
            let key = renames.old_name(&key).unwrap_or(&key);
            strings(groups.get(key)).iter().any(|n| members.contains(n.as_str()))
        })
    };
    let sides: &[bool] = if flipped { &[first, !first] } else { &[first] };
    // The removed sources that values were read from come after the masters.
    let mut removed = ufo_kept::removed_sources(font);
    let mut changed: Vec<(usize, Dict)> = Vec::new();
    for (i, m) in font.masters.iter().chain(&removed).enumerate().filter(|(_, m)| ufo_get(&m.extra, GROUPS).is_some()) {
        let (mut groups, renames) = read_groups(font, m, 2);
        let mut renamed = false;
        for &first in sides {
            let (prefix, old_prefix) = if first { (KERN1, "@MMK_L_") } else { (KERN2, "@MMK_R_") };
            let name = format!("{prefix}{from}");
            let old = renames.old_name(&name);
            let key = old.unwrap_or(&name);
            let Some(at) = groups.entries.iter().position(|(k, _)| k.as_str() == key) else { continue };
            // A UFO 2 group used on both sides stays for the other one.
            let shared = renames.new_name(!first, key).is_some();
            let target = if old.is_some() { format!("{old_prefix}{to}") } else { format!("{prefix}{to}") };
            let Some(value) = groups.entries.get(at).map(|(_, v)| v.clone()) else { continue };
            renamed = true;
            if let Some(Value::Array(list)) = groups.get_mut(&target) {
                push_names(list, strings(Some(&value)).iter().map(String::as_str));
                if !shared {
                    groups.remove_at(at);
                }
            } else if shared {
                groups.insert_at(at, target, value);
            } else if let Some((k, _)) = groups.entries.get_mut(at) {
                *k = Str::new(target);
            }
        }
        if renamed {
            changed.push((i, groups));
        }
    }
    if changed.is_empty() {
        return;
    }
    let masters = Arc::make_mut(&mut font.masters);
    let mut all: Vec<&mut Master> = masters.iter_mut().chain(&mut removed).collect();
    for (i, groups) in changed {
        if let Some(m) = all.get_mut(i) {
            m.extra.insert(Family::Ufo, GROUPS, Value::Dict(groups));
        }
    }
    ufo_kept::keep_removed(font, &removed);
}

/// `kerning.plist`: the master's left-to-right pairs, keeping the kept values' spellings.
fn write_kerning(font: &Font, master: &Master, version: u32) -> Dict {
    let (kept, _) = kept_dict(master, KERNING);
    let mut out = Dict { layout: kept.layout, ..Default::default() };
    let Some(mk) = font.kerning.ltr.0.iter().find(|m| m.master == master.id) else {
        // No pairs: the kept file, if it had none either, with its whitespace.
        return if kept.is_empty() { kept } else { out };
    };
    // Group sides read from the reference's format get the UFO prefixes. A UFO's own sides stay
    // as they are: older UFO 3 files name kerning groups `@MMK_L_…` themselves. A UFO 2 gets its
    // groups' old names back.
    let from_ufo = ufo_get(&master.extra, METAINFO).is_some();
    let renames = kept_renames(font, master, version);
    let (kept_groups, _) = kept_dict(master, GROUPS);
    let kept_groups = kept_groups.lookup();
    let side = |s: &str| {
        let s = if from_ufo { Cow::Borrowed(s) } else { glyphcraft_model::ufo_side(s) };
        if (s.starts_with(KERN1) || s.starts_with(KERN2)) && version == 2 {
            file_group_name(&s, version, &renames, &kept_groups)
        } else {
            s.into_owned()
        }
    };
    let kept_firsts: HashMap<&str, &Dict> = kept.entries.iter().rev().filter_map(|(k, v)| Some((k.as_str(), v.as_dict()?))).collect();
    for f in &mk.firsts {
        let first = side(&f.first);
        let kept_first: HashMap<&str, &Value> =
            kept_firsts.get(first.as_str()).into_iter().flat_map(|d| d.entries.iter().rev()).map(|(k, v)| (k.as_str(), v)).collect();
        let mut seconds = Dict::new();
        for (second, v) in &f.seconds {
            let second = side(second);
            let value = match kept_first.get(second.as_str()) {
                Some(old) if as_f64(old) == Some(*v) => (*old).clone(),
                _ => num_value(*v),
            };
            seconds.entries.push((Str::new(second.as_str()), value));
        }
        out.entries.push((Str::new(first.as_str()), Value::Dict(seconds)));
    }
    // Unchanged pairs, in whatever order: the kept file, with its whitespace.
    let same = |a: &Dict, b: &Dict| {
        let of_b = b.lookup();
        a.len() == b.len() && a.entries.iter().all(|(k, v)| of_b.get(k.as_str()).copied() == Some(v))
    };
    let unchanged = out.len() == kept.len() && {
        let kept = kept.lookup();
        out.entries.iter().all(|(k, v)| match (v.as_dict(), kept.get(k.as_str()).and_then(|v| v.as_dict())) {
            (Some(x), Some(y)) => same(x, y),
            _ => false,
        })
    };
    if unchanged { kept } else { out }
}

/// The file name of `master`'s UFO in `font`, a designspace: a designspace's masters keep their UFO's other files under
/// it ([`Font::files`]). `None` in any other document, also one that was a designspace before.
pub(crate) fn designspace_file<'a>(font: &'a Font, master: &'a Master) -> Option<&'a str> {
    (font.source.format == SourceFormat::Designspace).then(|| crate::designspace::ufo_of(font, master))?
}

/// Whether `master` was read from a UFO.
pub(crate) fn read_from_ufo(master: &Master) -> bool {
    ufo_get(&master.extra, METAINFO).is_some()
}

/// Writes one master of a document as a UFO of its own, with the document's font-wide values.
pub fn write_one(font: &Font, master_id: &str) -> Result<Files> {
    let font = &*font.as_file();
    let turned = glyphcraft_model::alternates::with_pairs_turned(font);
    let font = turned.as_ref().unwrap_or(font);
    let master = font.master(master_id)?;
    let prefix = designspace_file(font, master).map(|f| format!("{f}/")).unwrap_or_default();
    let font = &ownkeys::stow(font, Doc::Part(master_id));
    let master = font.master(master_id)?;
    write_master(font, &Target { master, default: master, layer_masters: Vec::new(), source_layers: Vec::new(), prefix, designspace: false })
}

/// [`write_one`] for a UFO that is built from a source, as an instance's is, rather than kept as one:
/// without GlyphCraft's own lib keys ([`crate::ownkeys`]).
pub fn write_built(font: &Font, master_id: &str) -> Result<Files> {
    let font = &*font.as_file();
    let prefix = designspace_file(font, font.master(master_id)?).map(|f| format!("{f}/")).unwrap_or_default();
    let font = &ownkeys::with_merged_kerning(font, master_id);
    let master = font.master(master_id)?;
    write_master(font, &Target { master, default: master, layer_masters: Vec::new(), source_layers: Vec::new(), prefix, designspace: false })
}

/// Writes a document as a single UFO; it must have exactly one master.
pub fn write(font: &Font) -> Result<Files> {
    let font = &*font.as_file();
    let turned = glyphcraft_model::alternates::with_pairs_turned(font);
    let font = turned.as_ref().unwrap_or(font);
    let [master] = font.masters.as_slice() else {
        return Err(UfoError::Unsupported(format!("a document with {} masters as a single UFO: save it as a designspace", font.masters.len())));
    };
    write_plain(&ownkeys::stow(font, Doc::Ufo(&master.id)))
}

/// [`write`] without making GlyphCraft's own lib keys ([`crate::ownkeys`]): those of the user data
/// are written as they are. For a document of one master.
pub(crate) fn write_plain(font: &Font) -> Result<Files> {
    let [master] = font.masters.as_slice() else { return Err(UfoError::Unsupported("a document without exactly one master".into())) };
    write_master(
        font,
        &Target { master, default: master, layer_masters: Vec::new(), source_layers: Vec::new(), prefix: String::new(), designspace: false },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::{Component, Node, NodeKind, Path, PerAxis, Shape, Transform};

    fn s(b: &[u8]) -> &str {
        std::str::from_utf8(b).unwrap()
    }

    const PLIST_HEAD: &str = "<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n";

    /// A UFO of `Font::new` with these `groups.plist` and `kerning.plist` dictionaries, in the
    /// given format version.
    fn ufo_with(groups: &str, kerning: &str, version: u32) -> Files {
        let mut files = write(&Font::new("Groups")).unwrap();
        files.insert(GROUPS.into(), format!("{PLIST_HEAD}  <dict>\n{groups}  </dict>\n</plist>\n").into_bytes());
        files.insert(KERNING.into(), format!("{PLIST_HEAD}  <dict>\n{kerning}  </dict>\n</plist>\n").into_bytes());
        if version == 2 {
            let meta = s(&files[METAINFO]).replace("<integer>3</integer>", "<integer>2</integer>");
            files.insert(METAINFO.into(), meta.into_bytes());
            files.remove(LAYERCONTENTS);
            // UFO 2 glyphs are GLIF format 1.
            for (path, bytes) in files.iter_mut() {
                if path.ends_with(".glif") {
                    *bytes = s(bytes).replacen("format=\"2\"", "format=\"1\"", 1).into_bytes();
                }
            }
        }
        files
    }

    fn list(names: &[&str]) -> String {
        let items: String = names.iter().map(|n| format!("      <string>{n}</string>\n")).collect();
        format!("    <array>\n{items}    </array>\n")
    }

    /// A one-master UFO with the glyphs Alpha, Beta and Gamma, and a layer `sketch` with
    /// Alpha.
    fn lenient_ufo() -> Files {
        let mut font = Font::new("Lenient");
        let master = font.masters[0].id.clone();
        for name in ["Alpha", "Beta", "Gamma"] {
            font.add_glyph(name, Vec::new(), 500.0).unwrap();
        }
        let mut sketch = Layer::new(&master, 400.0);
        sketch.id = "sketch-id".into();
        sketch.info.name = Some("sketch".into());
        font.glyph_mut("Alpha").unwrap().layers.push(sketch);
        write(&font).unwrap()
    }

    #[test]
    fn many_keys_are_patched_as_one_after_another() {
        let number = |n: i64| Value::Number(Number::int(n));
        // Unsorted, as a file may be.
        let start: Dict = ["d", "b", "f", "a", "h"].into_iter().zip(0..).map(|(k, n)| (Str::from(k), number(n))).collect();
        let keys = ["", "a", "aa", "b", "c", "e", "f", "g", "i", "j"];
        // Each key is left alone, removed or set, in every way three neighbours can be.
        for turn in 0..27usize {
            let changes = || {
                keys.iter().enumerate().filter_map(move |(i, k)| match turn / [1, 3, 9][i % 3] % 3 {
                    0 => None,
                    1 => Some((k.to_string(), None)),
                    _ => Some((k.to_string(), Some(Value::Number(Number::int(9))))),
                })
            };
            let (mut at_once, mut in_turn) = (start.clone(), start.clone());
            patch_all(&mut at_once, changes());
            let (removed, set): (Vec<_>, Vec<_>) = changes().partition(|(_, v)| v.is_none());
            removed.into_iter().chain(set).for_each(|(k, v)| patch(&mut in_turn, &k, v));
            assert_eq!(at_once, in_turn, "{turn}");
        }
    }

    #[test]
    fn a_large_lib_and_many_kerning_groups_come_back() {
        // Searching the lib or the groups once for each entry takes minutes at this size.
        const MANY: usize = 60_000;
        let groups: String = (0..MANY).map(|i| format!("    <key>@MMK_L_{i:06}</key>\n{}", list(&[]))).collect();
        let kerning: String = (0..MANY)
            .map(|i| format!("    <key>@MMK_L_{i:06}</key>\n    <dict>\n      <key>A</key>\n      <integer>-10</integer>\n    </dict>\n"))
            .collect();
        let mut files = ufo_with(&groups, &kerning, 2);
        let lib: String = (0..MANY).map(|i| format!("    <key>org.example.{i:06}</key>\n    <integer>{i}</integer>\n")).collect();
        files.insert(LIB.into(), format!("{PLIST_HEAD}  <dict>\n{lib}  </dict>\n</plist>\n").into_bytes());
        let mut font = read(&files).unwrap();
        let same = |out: &Files, path: &str| out.get(path) == files.get(path);
        let out = write(&font).unwrap();
        assert!(same(&out, GROUPS) && same(&out, KERNING) && same(&out, LIB));
        // The user data in new places: half of it goes and as much comes.
        let data = &mut Arc::make_mut(&mut font.masters)[0].user_data.0;
        let mut at = 0..MANY;
        data.retain(|_, _| at.next().is_some_and(|i| i % 2 == 0));
        data.extend((0..MANY / 2).map(|i| (Str::from(format!("org.example.{:06}b", i * 2)), Value::Bool(true))));
        let out = write(&font).unwrap();
        let written = read_plist(&out, LIB).unwrap().unwrap().root;
        let keys: Vec<&str> = written.as_dict().unwrap().entries.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys.len(), MANY);
        assert!(keys.is_sorted(), "new keys are in their sorted places");
    }

    #[test]
    fn user_data_of_many_glyphs_comes_back() {
        const MANY: usize = 20_000;
        let mut font = Font::new("Many");
        let master = font.masters[0].id.clone();
        for i in 0..MANY {
            let mut g = Glyph::new(format!("g{i:06}"));
            g.layers.push(Layer::new(&master, 500.0));
            g.info.user_data.0.insert("org.example", str_value(&i.to_string()));
            font.glyphs.push(g);
        }
        let files = write(&font).unwrap();
        let back = read(&files).unwrap();
        assert_eq!(back.glyph("g000007").unwrap().info.user_data, font.glyph("g000007").unwrap().info.user_data);
        assert_eq!(back.glyphs.iter().filter(|g| !g.info.user_data.is_empty()).count(), MANY);
        assert_eq!(write(&back).unwrap().get(LIB), files.get(LIB));
    }

    #[test]
    fn a_font_info_value_that_is_not_finite_is_left_out() {
        let mut files = write(&Font::new("Finite")).unwrap();
        let info = "  <dict>\n    <key>familyName</key>\n    <string>Finite</string>\n    <key>postscriptBlueValues</key>\n    <array>\n      <real>nan</real>\n      <integer>0</integer>\n    </array>\n    <key>postscriptSlantAngle</key>\n    <real>-inf</real>\n    <key>unitsPerEm</key>\n    <integer>2000</integer>\n  </dict>\n";
        files.insert(FONTINFO.into(), format!("{PLIST_HEAD}{info}</plist>\n").into_bytes());
        let (font, warnings) = read_reporting(&files).unwrap();
        assert_eq!((font.family_name.as_str(), font.units_per_em), ("Finite", 2000));
        assert!(
            warnings.iter().any(|w| w.starts_with(FONTINFO) && w.ends_with("postscriptBlueValues, postscriptSlantAngle")),
            "the keys are named: {warnings:?}"
        );
        // Any other damage still refuses the file.
        files.insert(FONTINFO.into(), format!("{PLIST_HEAD}{}</plist>\n", info.replace("<integer>2000", "<integer>two")).into_bytes());
        assert!(read(&files).is_err());
    }

    #[test]
    fn control_characters_outside_notes_are_reported() {
        let count = |font: &Font| {
            info_losses(font).iter().find(|l| l.starts_with("control characters in names")).and_then(|l| l.rsplit('(').next().map(str::to_string))
        };
        let mut font = Font::new("Controls");
        assert_eq!(count(&font), None);
        font.family_name = "Con\u{1}trols".into();
        Arc::make_mut(&mut font.masters)[0]
            .user_data
            .0
            .insert("org.example", Value::Array(Array { items: vec![str_value("a\u{b}b")], ..Default::default() }));
        font.glyph_mut("A").unwrap().layers[0].info.user_data.0.insert("org.example\u{2}", str_value("tab\tand line\nbreak"));
        assert_eq!(count(&font).as_deref(), Some("3)"));
    }

    /// The warnings of reading `files`, which must come back unchanged when written.
    fn unchanged(files: &Files) -> (Font, Vec<String>) {
        let (font, warnings) = read_reporting(files).unwrap();
        let out = write(&font).unwrap();
        assert_eq!(out.keys().collect::<Vec<_>>(), files.keys().collect::<Vec<_>>());
        for (path, bytes) in files {
            // Not every file is UTF-8 text.
            assert!(*bytes == out[path], "{path}: {}\nwritten as {}", String::from_utf8_lossy(bytes), String::from_utf8_lossy(&out[path]));
        }
        (font, warnings)
    }

    fn one(warnings: &[String], needle: &str) {
        assert!(warnings.len() == 1 && warnings[0].contains(needle), "{warnings:?}");
    }

    #[test]
    fn a_missing_glif_is_skipped_and_stays_listed() {
        let mut files = lenient_ufo();
        assert!(unchanged(&files).1.is_empty());
        files.remove("glyphs/B_eta.glif").unwrap();
        let (mut font, warnings) = unchanged(&files);
        one(&warnings, "missing; the glyphs were skipped and stay listed: Beta (B_eta.glif)");
        assert!(font.glyph("Beta").is_none() && font.glyph("Alpha").is_some());
        // A new glyph of that name takes the entry's place.
        font.add_glyph("Beta", Vec::new(), 321.0).unwrap();
        let out = write(&font).unwrap();
        assert!(s(&out["glyphs/B_eta.glif"]).contains("321"));
        let (font, warnings) = read_reporting(&out).unwrap();
        assert!(warnings.is_empty() && font.glyph("Beta").is_some(), "{warnings:?}");
    }

    #[test]
    fn many_missing_glifs_are_read_and_written_back_up_to_a_limit() {
        let path = format!("{DEFAULT_DIR}/{CONTENTS}");
        let with = |missing: usize| {
            let mut files = lenient_ufo();
            let listed = s(&files[&path]).to_string();
            let entries: String = (0..missing).map(|i| format!("    <key>z{i:06}</key>\n    <string>z{i:06}.glif</string>\n")).collect();
            files.insert(path.clone(), listed.replacen("  </dict>", &format!("{entries}  </dict>"), 1).into_bytes());
            files
        };
        let (font, warnings) = unchanged(&with(30_000));
        one(&warnings, "and 29990 more");
        assert_eq!(font.glyphs.len(), unchanged(&lenient_ufo()).0.glyphs.len());
        let refused = read_reporting(&with(MAX_SKIPPED + 1)).unwrap_err().to_string();
        assert!(refused.contains("missing or empty"), "{refused}");
    }

    #[test]
    fn an_empty_glif_is_skipped_and_its_file_stays() {
        let mut files = lenient_ufo();
        files.insert("glyphs/G_amma.glif".into(), b"\n".to_vec());
        let (font, warnings) = unchanged(&files);
        one(&warnings, "empty files; the glyphs were skipped and their files stay: Gamma (G_amma.glif)");
        assert!(font.glyph("Gamma").is_none());
    }

    #[test]
    fn a_layer_without_contents_is_read_as_empty_and_its_files_stay() {
        let mut files = lenient_ufo();
        let dir = files.keys().find(|k| k.contains("sketch") && k.ends_with(CONTENTS)).unwrap().rsplit_once('/').unwrap().0.to_string();
        files.remove(&format!("{dir}/{CONTENTS}")).unwrap();
        files.remove(&format!("{dir}/{LAYERINFO}"));
        let (font, warnings) = read_reporting(&files).unwrap();
        one(&warnings, "the layer `sketch` is read as empty");
        assert_eq!(font.glyph("Alpha").unwrap().layers.len(), 1);
        let out = write(&font).unwrap();
        assert_eq!(out[LAYERCONTENTS], files[LAYERCONTENTS]);
        assert_eq!(out[&format!("{dir}/A_lpha.glif")], files[&format!("{dir}/A_lpha.glif")]);
        assert!(!out.contains_key(&format!("{dir}/{CONTENTS}")));
        // The default layer too: a new glyph does not take a file that is there.
        let mut files = lenient_ufo();
        files.remove("glyphs/contents.plist").unwrap();
        files.remove("glyphs/layerinfo.plist");
        let (mut font, warnings) = read_reporting(&files).unwrap();
        assert!(warnings.iter().any(|w| w.contains("glyphs/contents.plist is missing")), "{warnings:?}");
        assert!(font.glyph("Beta").is_none());
        font.add_glyph("Beta", Vec::new(), 321.0).unwrap();
        let out = write(&font).unwrap();
        assert_eq!(out["glyphs/B_eta.glif"], files["glyphs/B_eta.glif"], "the file that was not read");
        assert!(s(&out["glyphs/contents.plist"]).contains("<key>Beta</key>"));
    }

    #[test]
    fn layers_of_one_name_and_glyphs_listed_twice_are_told_apart() {
        let mut files = lenient_ufo();
        let path = files.keys().find(|k| k.contains("sketch") && k.ends_with(CONTENTS)).unwrap().clone();
        let dir = path.rsplit_once('/').unwrap().0.to_string();
        let copies: Vec<(String, Vec<u8>)> =
            files.iter().filter(|(k, _)| k.starts_with(&format!("{dir}/"))).map(|(k, v)| (k.replacen(&dir, "glyphs.copy", 1), v.clone())).collect();
        files.extend(copies);
        let mut list = s(&files[LAYERCONTENTS]).to_string();
        let end = list.rfind("</array>").unwrap();
        list.insert_str(end, "<array><string>sketch</string><string>glyphs.copy</string></array>");
        files.insert(LAYERCONTENTS.into(), list.into_bytes());
        let (font, warnings) = read_reporting(&files).unwrap();
        assert!(warnings.iter().any(|w| w.contains("the one in `glyphs.copy` is read as `sketch #2`")), "{warnings:?}");
        // Both layers' libs give the id `sketch-id`: the second layer has one of its own.
        let names: Vec<Option<&str>> = font.glyph("Alpha").unwrap().layers.iter().map(|l| l.info.name.as_deref()).collect();
        assert!(names.contains(&Some("sketch")) && names.contains(&Some("sketch #2")), "{names:?}");
        let out = write(&font).unwrap();
        assert!(out.contains_key("glyphs.copy/A_lpha.glif") && out.contains_key(&format!("{dir}/A_lpha.glif")));
        assert!(read_reporting(&out).unwrap().0.glyph("Alpha").unwrap().layers.len() == 3);

        // A glyph listed twice with one file is read once; with two, the last entry counts and
        // the other file stays.
        let mut files = lenient_ufo();
        let contents = s(&files["glyphs/contents.plist"]).to_string();
        let with =
            |entry: &str| contents.replace("  </dict>", &format!("    <key>Alpha</key>\n    <string>{entry}</string>\n  </dict>")).into_bytes();
        files.insert("glyphs/contents.plist".into(), with("A_lpha.glif"));
        one(&unchanged(&files).1, "lists a glyph more than once");
        let other = s(&files["glyphs/A_lpha.glif"]).replace("500", "510");
        files.insert("glyphs/A_two.glif".into(), other.into_bytes());
        files.insert("glyphs/contents.plist".into(), with("A_two.glif"));
        let (font, warnings) = read_reporting(&files).unwrap();
        one(&warnings, "were not read and stay: Alpha (A_lpha.glif)");
        assert_eq!(font.glyph("Alpha").unwrap().layers[0].width, 510.0);
        let out = write(&font).unwrap();
        assert_eq!((&out["glyphs/A_lpha.glif"], &out["glyphs/A_two.glif"]), (&files["glyphs/A_lpha.glif"], &files["glyphs/A_two.glif"]));
    }

    /// A layer without a name and one that takes the default layer's get names of their own; of
    /// two layers in one directory the first is read. After `UFO3ReadLayersTestCase` of fontTools'
    /// `Tests/ufoLib/UFO3_test.py` (MIT; see `NOTICE`), where ufoLib refuses all three.
    #[test]
    fn layers_named_or_stored_as_the_format_does_not_allow_stay_apart() {
        let base = lenient_ufo();
        let dir = sketch_dir(&base);
        for (list, warning, name) in [
            (vec![names(&["public.default", "glyphs"]), names(&["", &dir])], "a layer without a name", "layer #1"),
            (vec![names(&["fore", "glyphs"]), names(&["public.default", &dir])], "that is not the default layer", "public.default #2"),
            (
                vec![names(&["public.default", "glyphs"]), names(&["sketch", &dir]), names(&["again", &dir])],
                "in the directory of an earlier layer, which were left out: again",
                "sketch",
            ),
            (
                vec![names(&["public.default", "glyphs"]), names(&["sketch", &dir]), names(&["again", "glyphs"])],
                "in the directory of an earlier layer, which were left out: again",
                "sketch",
            ),
        ] {
            let mut files = base.clone();
            edit_layers(&mut files, |l| *l = list);
            let (font, warnings) = read_reporting(&files).unwrap();
            assert!(warnings.iter().any(|w| w.starts_with(LAYERCONTENTS) && w.contains(warning)), "{warning}: {warnings:?}");
            let layers: Vec<Option<&str>> = font.glyph("Alpha").unwrap().layers.iter().skip(1).map(|l| l.info.name.as_deref()).collect();
            assert_eq!(layers, [Some(name)], "{warning}");
            let out = write(&font).unwrap();
            assert!(out.contains_key(&format!("{dir}/A_lpha.glif")), "{warning}");
            assert!(read_reporting(&out).unwrap().1.is_empty(), "{warning}: what is written is in order");
        }
        // Without the default layer, or with entries of another form, the file is refused.
        for list in [vec![names(&["sketch", &dir])], vec![names(&["public.default"])], vec![str_value("glyphs")], vec![int(1)]] {
            let mut files = base.clone();
            edit_layers(&mut files, |l| *l = list);
            assert!(read(&files).is_err());
        }
    }

    /// What a UFO's files hold that the format does not allow is named with the files' glyphs.
    #[test]
    fn problems_of_glyph_files_groups_and_layers_are_named() {
        let mut files = lenient_ufo();
        for (file, body) in [
            ("glyphs/A_lpha.glif", "<anchor x=\"1\" y=\"2\" name=\"a\" color=\"red\"/>"),
            (
                "glyphs/B_eta.glif",
                "<anchor x=\"1\" y=\"2\" name=\"a\" color=\"red\"/><outline><contour><point x=\"1\" y=\"2\" type=\"odd\"/></contour></outline>",
            ),
        ] {
            let name = if file.contains("A_") { "Alpha" } else { "Beta" };
            files.insert(
                file.into(),
                format!("<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"{name}\" format=\"2\">{body}</glyph>\n").into_bytes(),
            );
        }
        let dir = sketch_dir(&files);
        edit_plist(&mut files, &format!("{dir}/{LAYERINFO}"), |d| d.insert("color", str_value("1,0,0")));
        edit_plist(&mut files, GROUPS, |d| d.insert("public.kern1.", names(&["Alpha"])));
        let (_, warnings) = read_reporting(&files).unwrap();
        for want in [
            "glyphs/contents.plist names files with colors that are not four numbers from 0 to 1, which are not used: Alpha, Beta",
            "glyphs/contents.plist names files with contours whose points the format does not allow, which are kept as written and not drawn: Beta",
            "groups.plist has groups without a name of their own: `public.kern1.`",
        ] {
            assert!(warnings.iter().any(|w| w == want), "{want}: {warnings:#?}");
        }
        assert!(warnings.iter().any(|w| w.starts_with(&dir) && w.ends_with("has a color that is not four numbers from 0 to 1")), "{warnings:#?}");
        // Kerning that is not a number, and a first side without pairs, refuse the file.
        for (value, name) in [(str_value("-10"), "text"), (Value::Dict(Dict::new()), "a dictionary")] {
            let mut files = lenient_ufo();
            let mut seconds = Dict::new();
            seconds.insert("Beta", value);
            edit_plist(&mut files, KERNING, |d| d.insert("Alpha", Value::Dict(seconds)));
            assert!(read(&files).is_err(), "{name}");
        }
        let mut files = lenient_ufo();
        edit_plist(&mut files, KERNING, |d| d.insert("Alpha", int(-10)));
        assert!(read(&files).is_err());
    }

    /// Edits the dictionary of a property list of `files` (an empty one when it is not there).
    fn edit_plist(files: &mut Files, path: &str, edit: impl FnOnce(&mut Dict)) {
        let mut d = match files.get(path).map(|b| xmlplist::parse(s(b)).unwrap().root) {
            Some(Value::Dict(d)) => d,
            Some(_) => panic!("{path} holds no dictionary"),
            None => Dict::new(),
        };
        edit(&mut d);
        files.insert(path.into(), PlistStyle::fonttools().write(&Value::Dict(d)));
    }

    fn names(list: &[&str]) -> Value {
        Value::Array(Array { items: list.iter().map(|n| str_value(n)).collect(), ..Default::default() })
    }

    /// Rewrites the layer list of `files`.
    fn edit_layers(files: &mut Files, edit: impl FnOnce(&mut Vec<Value>)) {
        let Value::Array(mut list) = xmlplist::parse(s(&files[LAYERCONTENTS])).unwrap().root else { panic!("no list") };
        edit(&mut list.items);
        files.insert(LAYERCONTENTS.into(), PlistStyle::fonttools().write(&Value::Array(list)));
    }

    #[test]
    fn a_layer_listed_empty_stays() {
        let mut files = lenient_ufo();
        edit_layers(&mut files, |l| l.push(names(&["ideas", "glyphs.ideas"])));
        edit_plist(&mut files, "glyphs.ideas/contents.plist", |_| {});
        edit_plist(&mut files, "glyphs.ideas/layerinfo.plist", |d| d.insert("color", str_value("1,0,0,1")));
        assert!(unchanged(&files).1.is_empty());
    }

    /// The lib of a UFO layer's `layerinfo.plist`.
    fn edit_layer_lib(files: &mut Files, dir: &str, edit: impl FnOnce(&mut Dict)) {
        edit_plist(files, &format!("{dir}/{LAYERINFO}"), |d| {
            let mut lib = d.get("lib").and_then(Value::as_dict).cloned().unwrap_or_default();
            edit(&mut lib);
            d.insert("lib", Value::Dict(lib));
        });
    }

    fn int(i: i64) -> Value {
        Value::Number(Number::int(i))
    }

    fn sketch_dir(files: &Files) -> String {
        files.keys().find(|k| k.contains("sketch") && k.ends_with(CONTENTS)).unwrap().rsplit_once('/').unwrap().0.to_string()
    }

    #[test]
    fn layer_ids_and_order_numbers_of_other_files_stay_and_a_new_order_is_saved() {
        const ORDER: &str = "com.schriftgestaltung.layerOrderInGlyph.";
        let mut files = lenient_ufo();
        let sketch = sketch_dir(&files);
        edit_layer_lib(&mut files, "glyphs", |d| {
            d.insert("com.schriftgestaltung.layerId", str_value("m02"));
            d.insert(format!("{ORDER}Alpha"), int(3));
            d.insert(format!("{ORDER}ghost"), int(1));
        });
        edit_layer_lib(&mut files, &sketch, |d| d.insert(format!("{ORDER}Alpha"), int(5)));
        let (mut font, _) = unchanged(&files);
        let names = |f: &Font| f.glyph("Alpha").unwrap().layers.iter().map(|l| l.info.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&font), [None, Some("sketch".to_string())]);
        font.glyph_mut("Alpha").unwrap().layers.reverse();
        assert_eq!(names(&read(&write(&font).unwrap()).unwrap()), names(&font));
        // The same in a UFO without the keys.
        files.retain(|k, _| !k.ends_with(LAYERINFO));
        let (mut font, _) = unchanged(&files);
        font.glyph_mut("Alpha").unwrap().layers.reverse();
        assert_eq!(names(&read(&write(&font).unwrap()).unwrap()), names(&font));
    }

    /// A font whose glyph Alpha has two layers with these names and shapes of their own.
    fn two_layers(first: &str, second: &str) -> Font {
        let mut font = Font::new("Colour");
        let master = font.masters[0].id.clone();
        font.add_glyph("Alpha", Vec::new(), 500.0).unwrap();
        for (id, name, width) in [("layer-1", first, 100.0), ("layer-2", second, 200.0)] {
            let mut l = Layer::new(&master, 500.0);
            l.id = id.into();
            l.info.name = Some(name.into());
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
            font.glyph_mut("Alpha").unwrap().layers.push(l);
        }
        font
    }

    #[test]
    fn colour_layers_of_any_name_are_palette_layers() {
        use glyphcraft_model::PaletteEntry;
        let palette = |f: &Font| f.glyph("Alpha").unwrap().layers.iter().filter_map(|l| l.info.attrs.color_palette).collect::<Vec<_>>();
        let mut font = two_layers("front", "back");
        let pair = |n: &str, i: i64| Value::Array(Array { items: vec![str_value(n), int(i)], ..Default::default() });
        let mapping = Value::Array(Array { items: vec![pair("front", 1), pair("back", 0)], ..Default::default() });
        font.glyph_mut("Alpha").unwrap().layers[0].info.user_data.0.insert("com.github.googlei18n.ufo2ft.colorLayerMapping", mapping);
        let (back, _) = unchanged(&write(&font).unwrap());
        assert_eq!(palette(&back), [PaletteEntry::Index(1), PaletteEntry::Index(0)]);

        // Two layers of one colour go to two UFO layers, and the mapping names both.
        let mut font = two_layers("a", "b");
        for l in font.glyph_mut("Alpha").unwrap().layers.iter_mut().skip(1) {
            l.info.attrs.color_palette = Some(PaletteEntry::Index(0));
        }
        let (back, _) = unchanged(&write(&font).unwrap());
        assert_eq!(palette(&back), [PaletteEntry::Index(0), PaletteEntry::Index(0)]);
    }

    #[test]
    fn a_label_colour_with_spaces_stays_and_xml_comments_are_named() {
        let mut files = lenient_ufo();
        let alpha = "glyphs/A_lpha.glif";
        let lib =
            "  <lib>\n    <dict>\n      <key>public.markColor</key>\n      <string>0.85, 0.26, 0.06, 1</string>\n    </dict>\n  </lib>\n</glyph>";
        let glif = s(&files[alpha]).replace("</glyph>", lib);
        files.insert(alpha.into(), glif.clone().into_bytes());
        assert!(unchanged(&files).1.is_empty());
        files.insert(alpha.into(), glif.replace("  <lib>", "  <!-- draft -->\n  <lib>").into_bytes());
        one(&read_reporting(&files).unwrap().1, "XML comments, which saving leaves out: Alpha");
    }

    #[test]
    fn a_default_layer_listed_last_keeps_the_file_names_of_both_layers() {
        let mut files = lenient_ufo();
        edit_layers(&mut files, |l| l.reverse());
        let glif = files.remove("glyphs/A_lpha.glif").unwrap();
        files.insert("glyphs/first.glif".into(), glif);
        edit_plist(&mut files, "glyphs/contents.plist", |d| d.insert("Alpha", str_value("first.glif")));
        assert!(unchanged(&files).1.is_empty());
    }

    #[test]
    fn names_of_glyphs_the_ufo_does_not_have_stay_in_its_lists() {
        let mut files = lenient_ufo();
        edit_plist(&mut files, LIB, |d| {
            let Some(Value::Array(order)) = d.get_mut(GLYPH_ORDER) else { panic!("no glyph order") };
            let at = order.items.iter().position(|n| n.as_str() == Some("A")).unwrap();
            order.items.insert(at + 1, str_value("ghost"));
            patch(d, SKIP_EXPORT, Some(names(&["C", "ghost"])));
        });
        edit_plist(&mut files, GROUPS, |d| {
            d.insert("public.kern1.A", names(&["ghost", "A"]));
            d.insert("public.kern1.ghosts", names(&["ghost"]));
        });
        let (mut font, warnings) = unchanged(&files);
        assert!(warnings.is_empty(), "{warnings:?}");

        // Edits keep them; a glyph the UFO had, and its group, go.
        let mut glyphs = font.glyphs.as_arcs().to_vec();
        glyphs.reverse();
        glyphs.retain(|g| g.name != "A");
        font.glyphs = GlyphTable::from_glyphs(glyphs);
        font.glyph_mut("C").unwrap().export = true;
        font.glyph_mut("D").unwrap().export = false;
        font.glyph_mut("B").unwrap().kern_groups.right = Some("ghosts".into());
        let out = write(&font).unwrap();
        let Value::Dict(lib) = xmlplist::parse(s(&out[LIB])).unwrap().root else { panic!("no dictionary") };
        assert_eq!(strings(lib.get(SKIP_EXPORT)), ["D", "ghost"]);
        let order = strings(lib.get(GLYPH_ORDER));
        assert!(order.contains(&"ghost".to_string()) && !order.contains(&"A".to_string()), "{order:?}");
        let Value::Dict(groups) = xmlplist::parse(s(&out[GROUPS])).unwrap().root else { panic!("no dictionary") };
        assert_eq!(strings(groups.get("public.kern1.ghosts")), ["ghost", "B"]);
        assert_eq!(strings(groups.get("public.kern1.A")), ["ghost"], "what is left of it names no glyph of the UFO");
    }

    #[test]
    fn a_name_without_a_glyph_keeps_its_place_in_a_new_order() {
        let list = |v: &[&str]| v.iter().map(|n| (*n).to_string()).collect::<Vec<_>>();
        let got = with_foreign_names(&list(&["c", "a", "b"]), &list(&["x", "a", "y", "gone", "z", "b"]), |n| n != "gone");
        assert_eq!(got, ["x", "c", "a", "y", "z", "b"]);
    }

    #[test]
    fn version_numbers_the_model_cannot_hold_stay_until_changed() {
        let mut files = lenient_ufo();
        edit_plist(&mut files, FONTINFO, |d| {
            patch(d, "versionMajor", Some(Value::Number(Number::int(-1))));
            patch(d, "versionMinor", Some(Value::Number(Number::int(100_000))));
        });
        let (mut font, _) = unchanged(&files);
        font.version_minor = 5;
        let out = write(&font).unwrap();
        let info = s(&out[FONTINFO]);
        assert!(info.contains("<integer>-1</integer>") && info.contains("<key>versionMinor</key>\n    <integer>5</integer>"), "{info}");
    }

    /// The two numbers are one version: a source with 2.010 beside a default source with 1.005 gets both of a new 3.005.
    #[test]
    fn a_new_version_never_mixes_with_the_one_a_source_had() {
        let version = |major: i64, minor: i64| {
            let mut d = Dict::new();
            patch(&mut d, "versionMajor", Some(Value::Number(Number::int(major))));
            patch(&mut d, "versionMinor", Some(Value::Number(Number::int(minor))));
            d
        };
        let mut font = Font::new("R");
        let mut written = |major, minor| {
            (font.version_major, font.version_minor) = (major, minor);
            versions_for(&font, &version(2, 10), &version(1, 5), true).map(|v| read_version(v.as_ref()))
        };
        assert_eq!(written(3, 5), [3, 5]);
        assert_eq!(written(1, 5), [2, 10], "nobody changed the font's version");
    }

    /// An unreadable `lib.plist` stays while the font has nothing to save there, and the save says when it goes.
    #[test]
    fn an_unreadable_lib_stays_until_the_font_has_one() {
        let bad = format!("{PLIST_HEAD}  <dict>\n    <key>org.example.kept</key>\n  </dict>\n</plist>\n").into_bytes();
        let mut files = write(&Font::new("Odd")).unwrap();
        files.insert(LIB.into(), bad.clone());
        let (mut font, warnings) = unchanged(&files);
        one(&warnings, "lib.plist is not a property list of a dictionary and was not read; it stays as it is");
        let named = |font: &Font| info_losses(font).into_iter().filter(|l| l.contains("`lib.plist`")).count();
        assert_eq!(named(&font), 0);

        font.note = "beside".into();
        let out = write(&font).unwrap();
        assert!(out[LIB] == bad, "{}", s(&out[LIB]));
        assert_eq!(named(&font), 0);
        let (mut font, warnings) = read_reporting(&out).unwrap();
        one(&warnings, "lib.plist");
        assert_eq!(font.note, "beside");

        let without = font.clone();
        Arc::make_mut(&mut font.masters)[0].user_data.0.insert("org.example.new", str_value("ours"));
        assert_eq!(named(&font), 1, "{:?}", info_losses(&font));
        let (back, warnings) = read_reporting(&write(&font).unwrap()).unwrap();
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(back.masters[0].user_data.get("org.example.new").and_then(Value::as_str), Some("ours"));

        // An edit of a glyph can give the font a lib too, which the comparison after an edit has to see.
        let mut hidden = without.clone();
        hidden.glyph_mut("A").unwrap().export = false;
        assert!(info_losses_may_differ(&without, &hidden, FilesFrom::Single));
        assert_eq!(named(&hidden), 1);
    }

    #[test]
    fn what_the_model_cannot_take_from_groups_and_features_is_named() {
        let mut files = lenient_ufo();
        files.insert(FEATURES.into(), b"# caf\xe9\n".to_vec());
        let (_, warnings) = unchanged(&files);
        one(&warnings, "features.fea is not UTF-8 text");
        files.remove(FEATURES);
        edit_plist(&mut files, GROUPS, |d| {
            d.insert("public.kern1.A", names(&["A", "B"]));
            d.insert("public.kern1.B", names(&["B", "C"]));
        });
        let (font, warnings) = read_reporting(&files).unwrap();
        one(&warnings, "more than one kerning group of a side");
        assert_eq!(font.glyph("B").unwrap().kern_groups.right.as_deref(), Some("A"));
    }

    #[test]
    fn a_copy_of_a_glyph_gets_files_of_its_own_in_every_layer() {
        let mut files = lenient_ufo();
        let dir = files.keys().find(|k| k.contains("sketch") && k.ends_with(CONTENTS)).unwrap().rsplit_once('/').unwrap().0.to_string();
        let glif = files.remove(&format!("{dir}/A_lpha.glif")).unwrap();
        files.insert(format!("{dir}/odd.glif"), glif);
        edit_plist(&mut files, &format!("{dir}/{CONTENTS}"), |d| d.insert("Alpha", str_value("odd.glif")));
        let (mut font, _) = unchanged(&files);
        let mut copy = Glyph::clone(font.glyph("Alpha").unwrap());
        copy.name = "Alpha.001".into();
        copy.unicodes.clear();
        copy.file_name = None;
        copy.layers.iter_mut().for_each(|l| l.width = 77.0);
        font.glyphs.push(copy);
        let back = read(&write(&font).unwrap()).unwrap();
        let widths = |name: &str| back.glyph(name).unwrap().layers.iter().map(|l| l.width).collect::<Vec<_>>();
        assert_eq!((widths("Alpha"), widths("Alpha.001")), (vec![500.0, 400.0], vec![77.0, 77.0]));
    }

    #[test]
    fn a_format_3_ufo_written_as_format_2_keeps_what_format_2_holds_and_names_the_rest() {
        let mut files = lenient_ufo();
        let info = s(&files[FONTINFO]).replacen(
            "<dict>",
            "<dict>\n    <key>guidelines</key>\n    <array><dict><key>x</key><integer>10</integer></dict></array>",
            1,
        );
        files.insert(FONTINFO.into(), info.into_bytes());
        files.insert("data/com.example.notes.txt".into(), b"notes".to_vec());
        let mut font = read(&files).unwrap();
        assert_eq!(font.source.ufo_version, Some(3));
        font.source.ufo_version = Some(2);
        let out = write(&font).unwrap();
        assert!(s(&out[METAINFO]).contains("<integer>2</integer>"));
        assert!(!out.contains_key(LAYERCONTENTS), "a UFO 2 has no layer list");
        assert!(out.keys().all(|k| !k.ends_with(".glif") || k.starts_with("glyphs/")), "the default layer alone: {:?}", out.keys());
        assert!(s(&out["glyphs/A_lpha.glif"]).contains("format=\"1\""), "GLIF format 1 in a UFO 2");
        assert!(!out.keys().any(|k| k.starts_with("data/")) && !s(&out[FONTINFO]).contains("guidelines"));
        let lost = info_losses_for(&font, FilesFrom::Single);
        for line in
            ["font information keys a UFO 2 does not have: guidelines", "files in the data and images folders, which a UFO 2 does not have (1)"]
        {
            assert!(lost.iter().any(|l| l == line), "{line}: {lost:?}");
        }
        assert_eq!(layers_left_out_by_glyph(&font, false), [("Alpha".to_string(), 1)]);
        // Read back, it is a UFO 2 with the default layer's glyphs.
        let back = read(&out).unwrap();
        assert_eq!((back.source.ufo_version, back.glyphs.len()), (Some(2), font.glyphs.len()));
    }

    #[test]
    fn a_format_2_ufo_written_as_format_3_lists_its_layers() {
        let mut font = read(&ufo_with("", "", 2)).unwrap();
        assert!(!write(&font).unwrap().contains_key(LAYERCONTENTS), "format 2 stays without a layer list");
        font.source.ufo_version = Some(3);
        let files = write(&font).unwrap();
        assert!(s(&files[METAINFO]).contains("<integer>3</integer>"));
        assert!(s(&files[LAYERCONTENTS]).contains("<string>glyphs</string>"), "format 3 requires layercontents.plist");
    }

    #[test]
    fn groups_that_are_not_kerning_groups_are_the_fonts_groups() {
        let groups = format!(
            "    <key>Upper</key>\n{}    <key>odd</key>\n    <string>not a list</string>\n    <key>public.kern1.A</key>\n{}    <key>vowels</key>\n{}",
            list(&["A", "E", "missing"]),
            list(&["A"]),
            list(&["a", "e"])
        );
        let files = ufo_with(&groups, "", 3);
        let mut font = read(&files).unwrap();
        let names: Vec<(&str, usize)> = font.groups.iter().map(|g| (g.name.as_str(), g.members.len())).collect();
        assert_eq!(names, [("Upper", 3), ("vowels", 2)], "kerning groups and values that are not name lists are not groups");
        assert_eq!(font.glyph("A").unwrap().kern_groups.right.as_deref(), Some("A"));
        assert_eq!(write(&font).unwrap(), files);
        // Edits: a member, a removed group and a new one.
        let g = Arc::make_mut(&mut font.groups);
        g[0].members.pop();
        g.remove(1);
        g.push(Group { name: "Zed".into(), members: vec!["Z".into()] });
        let out = write(&font).unwrap();
        let text = s(&out[GROUPS]);
        assert!(text.contains(&format!("<key>Upper</key>\n{}", list(&["A", "E"]))), "{text}");
        assert!(!text.contains("vowels") && text.contains("<key>odd</key>") && text.contains("<key>public.kern1.A</key>"), "{text}");
        assert!(text.contains(&format!("<key>Zed</key>\n{}    <key>odd</key>", list(&["Z"]))), "a new group in sorted order: {text}");
        assert_eq!(read(&out).unwrap().groups, font.groups);
    }

    #[test]
    fn groups_go_to_groups_plist_not_to_the_feature_code() {
        let mut font = Font::new("Groups");
        Arc::make_mut(&mut font.groups).push(Group { name: "round".into(), members: vec!["O".into(), "Q".into()] });
        Arc::make_mut(&mut font.features).classes.push(glyphcraft_model::Snippet { name: "Upper".into(), code: "A B".into(), ..Default::default() });
        let files = write(&font).unwrap();
        assert!(s(&files[GROUPS]).contains(&format!("<key>round</key>\n{}", list(&["O", "Q"]))));
        assert_eq!(s(&files[FEATURES]), "@Upper = [ A B\n];\n");
        let back = read(&files).unwrap();
        assert_eq!((back.groups.as_slice(), back.features.classes.len()), (font.groups.as_slice(), 1));
    }

    #[test]
    fn ufo2_kerning_groups_get_ufo3_names_and_keep_their_own_in_the_file() {
        let groups =
            format!("    <key>@MMK_L_A</key>\n{}    <key>caps</key>\n{}    <key>round</key>\n{}", list(&["A"]), list(&["A", "B"]), list(&["O", "Q"]));
        let kerning = "    <key>@MMK_L_A</key>\n    <dict>\n      <key>round</key>\n      <integer>-20</integer>\n    </dict>\n";
        let files = ufo_with(&groups, kerning, 2);
        let mut font = read(&files).unwrap();
        assert_eq!(font.glyph("A").unwrap().kern_groups.right.as_deref(), Some("A"));
        assert_eq!(font.glyph("Q").unwrap().kern_groups.left.as_deref(), Some("round"));
        assert_eq!(font.kerning.ltr.get("m01", "public.kern1.A", "public.kern2.round"), Some(-20.0));
        assert_eq!(font.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["caps"], "only the group no kerning uses");
        assert_eq!(write(&font).unwrap(), files, "the old names are written back");
        // A new kerning group gets the old prefixes; existing ones keep their names.
        font.glyph_mut("V").unwrap().kern_groups.left = Some("V".into());
        Arc::make_mut(&mut font.kerning).ltr.set("m01", "public.kern1.A", "public.kern2.V", -40.0);
        let out = write(&font).unwrap();
        assert!(s(&out[GROUPS]).contains(&format!("<key>@MMK_R_V</key>\n{}", list(&["V"]))), "{}", s(&out[GROUPS]));
        let k = s(&out[KERNING]);
        assert!(k.contains("<key>@MMK_L_A</key>") && k.contains("<key>@MMK_R_V</key>") && k.contains("<key>round</key>"), "{k}");
        assert_eq!(read(&out).unwrap().kerning, font.kerning);
    }

    #[test]
    fn feature_markers_are_read_into_snippets_and_written_back() {
        let fea = "# Prefix: Languagesystems\n# automatic\nlanguagesystem DFLT dflt;\n\n\nfeature ccmp {\n# automatic\nsub a by b;\n\n} ccmp;\n";
        let mut files = write(&Font::new("Fea")).unwrap();
        files.insert(FEATURES.into(), fea.as_bytes().to_vec());
        let mut font = read(&files).unwrap();
        let f = &font.features;
        assert_eq!(
            (f.prefixes[0].name.as_str(), f.prefixes[0].code.as_str(), f.prefixes[0].automatic),
            ("Languagesystems", "languagesystem DFLT dflt;\n", true)
        );
        assert_eq!((f.features[0].name.as_str(), f.features[0].code.as_str(), f.features[0].automatic), ("ccmp", "sub a by b;\n", true));
        assert_eq!(write(&font).unwrap(), files);
        Arc::make_mut(&mut font.features).features[0].code = "sub a by c;".into();
        assert!(s(&write(&font).unwrap()[FEATURES]).contains("feature ccmp {\n# automatic\nsub a by c;\n} ccmp;\n"));
    }

    #[test]
    fn layerless_glyphs_are_reported_and_what_our_keys_hold_is_not() {
        let mut font = Font::new("Lost");
        let params = &mut Arc::make_mut(&mut font.info).params.0;
        params.push(Param::new("postscriptIsFixedPitch", Value::Number(Number::int(0))));
        params.push(Param::new("openTypeOS2Panose", Value::Array(Array { items: vec![Value::Number(Number::int(2)); 10], ..Default::default() })));
        let panose = Param::new("panose", Value::Array(Array { items: vec![Value::Number(Number::int(3)); 10], ..Default::default() }));
        Arc::make_mut(&mut font.masters)[0].params.0.push(panose);
        font.glyphs.push(Glyph::new("empty"));
        let mut d = MetricDef::new(metric::X_HEIGHT);
        d.filter = Some("case == 3".into());
        font.metrics.edit().push(d);
        let losses = info_losses(&font);
        assert!(losses.iter().any(|l| l == "glyphs without layers, which a UFO has no file for (1)"), "{losses:?}");
        assert_eq!(losses.len(), 1, "our own keys hold the rest: {losses:?}");
    }

    #[test]
    fn a_new_font_is_written_as_fonttools_writes_it() {
        let mut font = Font::new("Test Sans");
        font.set_metric_pos("m01", metric::ITALIC_ANGLE, 12.0).unwrap();
        {
            let mut a = font.glyph_mut("A").unwrap();
            let layer = a.layer_mut("m01").unwrap();
            layer.shapes.push(Shape::Path(Path::new(
                true,
                vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(300.5, 700.0, NodeKind::Line), Node::new(600.0, 0.0, NodeKind::Line)],
            )));
            a.kern_groups.right = Some("A".into());
        }
        font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new("A", 10.0, 0.0)));
        font.glyph_mut("C").unwrap().export = false;
        let files = write(&font).unwrap();
        assert_eq!(
            s(&files["metainfo.plist"]),
            "<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n  <dict>\n    <key>creator</key>\n    <string>org.glyphcraft</string>\n    <key>formatVersion</key>\n    <integer>3</integer>\n  </dict>\n</plist>\n"
        );
        let info = s(&files["fontinfo.plist"]);
        assert!(info.contains("<key>italicAngle</key>\n    <integer>-12</integer>"), "{info}");
        assert!(info.contains("<key>familyName</key>\n    <string>Test Sans</string>"));
        let glif = s(&files["glyphs/A_.glif"]);
        assert!(glif.contains("<point x=\"300.5\" y=\"700\" type=\"line\"/>"), "{glif}");
        assert!(s(&files["glyphs/B_.glif"]).contains("<component base=\"A\" xOffset=\"10\"/>"));
        assert!(s(&files["groups.plist"]).contains("<key>public.kern1.A</key>"));
        assert!(s(&files["lib.plist"]).contains("<key>public.skipExportGlyphs</key>\n    <array>\n      <string>C</string>"));
        assert!(s(&files["layercontents.plist"]).contains("<string>public.default</string>\n      <string>glyphs</string>"));
        assert!(s(&files["glyphs/contents.plist"]).contains("<key>.notdef</key>\n    <string>_notdef.glif</string>"));

        let back = read(&files).unwrap();
        assert_eq!(back.family_name, "Test Sans");
        assert_eq!(back.glyphs.len(), font.glyphs.len());
        assert_eq!(back.metric_pos(back.default_master().unwrap(), metric::ITALIC_ANGLE, 0.0), 12.0);
        assert_eq!(back.glyph("A").unwrap().kern_groups.right.as_deref(), Some("A"));
        assert!(!back.glyph("C").unwrap().export);
        assert_eq!(back.outline("B", "m01").unwrap().elements().len(), font.outline("B", "m01").unwrap().elements().len());
        assert_eq!(write(&back).unwrap(), files, "a UFO we wrote comes back unchanged");
    }

    #[test]
    fn a_font_from_another_format_gets_opentype_categories_and_a_ufo_keeps_its_own() {
        use glyphcraft_model::Anchor;
        let mut font = Font::new("Classes");
        let m = font.masters[0].id.clone();
        font.add_glyph("acutecomb", vec![0x301], 0.0).unwrap();
        font.add_glyph("f_f", vec![], 600.0).unwrap();
        font.add_glyph("Aacute", vec![0xC1], 600.0).unwrap();
        font.glyph_mut("A").unwrap().layers[0].anchors.push(Anchor::new("top", 300.0, 700.0));
        font.glyph_mut("acutecomb").unwrap().layers[0].anchors.push(Anchor::new("_top", 0.0, 500.0));
        font.glyph_mut("f_f").unwrap().layers[0].anchors.push(Anchor::new("top_1", 100.0, 700.0));
        // A composite without anchors of its own takes its components'.
        let mut aacute = font.glyph_mut("Aacute").unwrap();
        aacute.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
        aacute.layers[0].shapes.push(Shape::Component(Component::new("acutecomb", 300.0, 200.0)));
        drop(aacute);
        // A stored class wins.
        font.glyph_mut("B").unwrap().info.opentype_category = Some("component".into());
        assert_eq!(font.glyph("A").unwrap().layer(&m).map(|l| l.anchors.len()), Some(1));
        let lib = s(&write(&font).unwrap()["lib.plist"]).to_string();
        let classes = "<key>public.openTypeCategories</key>\n    <dict>\n      <key>A</key>\n      <string>base</string>\n      <key>Aacute</key>\n      <string>base</string>\n      <key>B</key>\n      <string>component</string>\n      <key>acutecomb</key>\n      <string>mark</string>\n      <key>f_f</key>\n      <string>ligature</string>\n    </dict>";
        assert!(lib.contains(classes), "{lib}");
        // Read back, only the class the rules do not give is stored; written again, the map is
        // the same.
        let files = write(&font).unwrap();
        let back = read(&files).unwrap();
        let stored: Vec<(&str, &str)> = back.glyphs.iter().filter_map(|g| Some((g.name.as_str(), g.info.opentype_category.as_deref()?))).collect();
        assert_eq!(stored, [("B", "component")]);
        assert!(s(&write(&back).unwrap()["lib.plist"]).contains(classes));
        // The compiler still sees every class the map states.
        let data = glyphcraft_model::glyphdata::GlyphData::new().unwrap();
        let rules = glyphcraft_model::ufo_classes::rule_classes(&back, &m, &data);
        let mut effective: Vec<(String, String)> = glyphcraft_model::ufo_classes::stated(&back, &m, &rules).into_iter().collect();
        effective.sort();
        let want = [("A", "base"), ("Aacute", "base"), ("B", "component"), ("acutecomb", "mark"), ("f_f", "ligature")];
        assert_eq!(effective, want.map(|(g, c)| (g.to_string(), c.to_string())));
        font.source.format = SourceFormat::Ufo;
        let lib = s(&write(&font).unwrap()["lib.plist"]).to_string();
        assert!(
            lib.contains("<key>public.openTypeCategories</key>\n    <dict>\n      <key>B</key>\n      <string>component</string>\n    </dict>"),
            "{lib}"
        );
    }

    #[test]
    fn glyph_notes_colours_production_names_and_categories_travel() {
        use glyphcraft_model::ColorLabel;
        let mut font = Font::new("Meta");
        {
            let mut a = font.glyph_mut("A").unwrap();
            a.info.note = "first line\nsecond".into();
            a.info.color = Some(ColorLabel::Index(4));
            a.info.production = Some("uni0041".into());
            a.info.opentype_category = Some("base".into());
        }
        {
            let mut b = font.glyph_mut("B").unwrap();
            b.info.color = Some(ColorLabel::Rgba([1.0, 128.0 / 255.0, 0.0, 1.0]));
            b.info.production = Some("B".into());
            b.info.category = Some("Letter".into());
        }
        let files = write(&font).unwrap();
        let a = s(&files["glyphs/A_.glif"]);
        assert!(a.contains("  <note>\nfirst line\nsecond\n</note>\n"), "{a}");
        assert!(a.contains("<key>public.markColor</key>\n      <string>0.67,0.95,0.38,1</string>"), "{a}");
        assert!(s(&files["glyphs/B_.glif"]).contains("<string>1,0.502,0,1</string>"), "8-bit components as glyphsLib writes them");
        let lib = s(&files["lib.plist"]);
        assert!(
            lib.contains("<key>public.openTypeCategories</key>\n    <dict>\n      <key>A</key>\n      <string>base</string>\n    </dict>"),
            "{lib}"
        );
        assert!(lib.contains("<key>public.postscriptNames</key>\n    <dict>\n      <key>A</key>\n      <string>uni0041</string>\n      <key>B</key>\n      <string>B</string>"), "{lib}");
        assert!(info_losses(&font).is_empty(), "{:?}", info_losses(&font));
        assert!(s(&files["glyphs/B_.glif"]).contains("<key>com.schriftgestaltung.Glyphs.category</key>"), "the category goes to glyphsLib's key");

        let back = read(&files).unwrap();
        let (a, b) = (back.glyph("A").unwrap(), back.glyph("B").unwrap());
        assert_eq!(a.info.note, "first line\nsecond");
        assert_eq!(a.info.color, Some(ColorLabel::Index(4)));
        assert_eq!((a.info.production.as_deref(), a.info.opentype_category.as_deref()), (Some("uni0041"), Some("base")));
        assert_eq!(b.info.category.as_deref(), Some("Letter"));
        assert_eq!(b.info.color, Some(ColorLabel::Rgba([1.0, 0.502, 0.0, 1.0])));
        assert!(back.default_master().unwrap().user_data.is_empty(), "the lib keys are glyph fields, not user data");
        assert_eq!(write(&back).unwrap(), files, "written back unchanged");

        // Edits are written; a removed colour leaves the lib.
        let mut edited = back.clone();
        {
            let mut a = edited.glyph_mut("A").unwrap();
            a.info.note = "changed".into();
            a.info.color = None;
            a.info.production = None;
        }
        let out = write(&edited).unwrap();
        let a = s(&out["glyphs/A_.glif"]);
        assert!(a.contains("<note>\nchanged\n</note>") && !a.contains("markColor"), "{a}");
        assert!(!s(&out["lib.plist"]).contains("uni0041"));
    }

    #[test]
    fn notes_and_mark_colours_keep_their_spelling() {
        let mut files = write(&Font::new("Spell")).unwrap();
        let glif = s(&files["glyphs/a.glif"]).replace(
            "  <advance",
            "  <note>\n    Indented\n\n    note\n  </note>\n  <lib>\n    <dict>\n      <key>public.markColor</key>\n      <string>1, 0, 0, 1</string>\n      <key>z</key>\n      <string>1</string>\n    </dict>\n  </lib>\n  <advance",
        );
        files.insert("glyphs/a.glif".into(), glif.clone().into_bytes());
        let font = read(&files).unwrap();
        let a = font.glyph("a").unwrap();
        assert_eq!(a.info.note, "Indented\nnote", "read as fontTools reads it");
        assert_eq!(a.info.color, Some(glyphcraft_model::ColorLabel::Rgba([1.0, 0.0, 0.0, 1.0])));
        assert_eq!(s(&write(&font).unwrap()["glyphs/a.glif"]), glif);
        // A production name map with entries for glyphs the font lacks stays as written.
        let lib = s(&files["lib.plist"]).replace(
            "<dict>\n",
            "<dict>\n    <key>public.postscriptNames</key>\n    <dict>\n      <key>zz</key>\n      <string>uniFFFF</string>\n      <key>a</key>\n      <string>a</string>\n    </dict>\n",
        );
        files.insert("lib.plist".into(), lib.clone().into_bytes());
        let font = read(&files).unwrap();
        assert_eq!(font.glyph("a").unwrap().info.production.as_deref(), Some("a"));
        assert_eq!(s(&write(&font).unwrap()["lib.plist"]), lib);
    }

    #[test]
    fn an_edit_changes_only_its_files() {
        let font = Font::new("Edit");
        let files = write(&font).unwrap();
        let mut font = read(&files).unwrap();
        font.glyph_mut("a").unwrap().layer_mut("m01").unwrap().width = 512.0;
        font.family_name = "Edited".into();
        let out = write(&font).unwrap();
        let changed: Vec<&str> = out.iter().filter(|(k, v)| files.get(*k) != Some(*v)).map(|(k, _)| k.as_str()).collect();
        assert_eq!(changed, ["fontinfo.plist", "glyphs/a.glif"]);
        assert!(s(&out["glyphs/a.glif"]).contains("<advance width=\"512\"/>"));
    }

    #[test]
    fn kept_spellings_survive_and_changed_values_do_not() {
        let mut files = write(&Font::new("Spell")).unwrap();
        let info = s(&files["fontinfo.plist"]).replace("<integer>800</integer>", "<real>800.0</real>");
        files.insert("fontinfo.plist".into(), info.clone().into_bytes());
        let mut font = read(&files).unwrap();
        assert_eq!(s(&write(&font).unwrap()["fontinfo.plist"]), info);
        font.set_metric_pos("m01", metric::ASCENDER, 810.0).unwrap();
        assert!(s(&write(&font).unwrap()["fontinfo.plist"]).contains("<key>ascender</key>\n    <integer>810</integer>"));
    }

    #[test]
    fn zones_stems_and_guides_reach_fontinfo_and_come_back() {
        use glyphcraft_model::{AlignmentZone, Guide, StemDef};
        let mut font = Font::new("Design");
        font.stems = vec![StemDef { name: "stem".into(), ..Default::default() }, StemDef { horizontal: true, ..Default::default() }].into();
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.stem_values = glyphcraft_model::Keyed::as_read(vec![80.0, 40.5]);
        m.zones = vec![AlignmentZone { pos: 400.0, size: -8.0 }];
        m.guides = vec![
            Guide { x: 250.0, angle: 90.0, ..Default::default() },
            Guide { y: 600.0, name: Some("top".into()), locked: true, color: Some("1,0,0,1".into()), ..Default::default() },
        ];
        let files = write(&font).unwrap();
        let info = s(&files["fontinfo.plist"]);
        let list = |key: &str, items: &[&str]| {
            let body: String = items.iter().map(|i| format!("\n      <integer>{i}</integer>")).collect();
            format!("<key>{key}</key>\n    <array>{body}\n    </array>")
        };
        // The overshoots of the five metrics and the master's other zone, by glyphsLib's rule.
        assert!(info.contains(&list("postscriptBlueValues", &["-16", "0", "500", "516", "700", "716", "800", "816"])), "{info}");
        assert!(info.contains(&list("postscriptOtherBlues", &["-216", "-200", "392", "400"])), "{info}");
        assert!(info.contains("<key>postscriptStemSnapH</key>\n    <array>\n      <real>40.5</real>"), "{info}");
        assert!(info.contains(&list("postscriptStemSnapV", &["80"])), "{info}");
        assert!(info.contains("<dict>\n        <key>x</key>\n        <integer>250</integer>\n      </dict>"), "{info}");
        assert!(info.contains("<key>color</key>\n        <string>1,0,0,1</string>\n        <key>name</key>\n        <string>top [locked]</string>"));

        let back = read(&files).unwrap();
        let b = back.default_master().unwrap();
        assert_eq!(b.metric_values, font.masters[0].metric_values, "each zone at a metric is its overshoot again");
        assert_eq!(b.zones, [AlignmentZone { pos: 400.0, size: -8.0 }], "a zone at no metric stays a zone");
        assert_eq!(back.stems, font.stems, "the names and the order come back from our key");
        assert_eq!(*b.stem_values.in_order(&back.stems), [80.0, 40.5]);
        assert_eq!(b.guides, font.masters[0].guides);
        assert!(back.info.params.is_empty() && b.params.is_empty(), "nothing kept as written");
        assert_eq!(write(&back).unwrap(), files);
        assert!(info_losses(&font).is_empty() && info_losses(&back).is_empty());

        // Writing regenerates the arrays from the model.
        let mut edited = back.clone();
        let m = &mut Arc::make_mut(&mut edited.masters)[0];
        m.zones.clear();
        m.metric_values.on_mut(edited.metrics[0].id).unwrap().over = 12.0;
        let info = s(&write(&edited).unwrap()["fontinfo.plist"]).to_string();
        assert!(info.contains(&list("postscriptBlueValues", &["-16", "0", "500", "516", "700", "716", "800", "812"])), "{info}");
        assert!(info.contains(&list("postscriptOtherBlues", &["-216", "-200"])), "{info}");
    }

    #[test]
    fn a_zone_at_zero_makes_a_baseline_and_odd_values_stay_as_written() {
        let mut files = write(&Font::new("Zero")).unwrap();
        let info = s(&files["fontinfo.plist"]).to_string();
        // A UFO has no baseline key: the zone at 0 needs the metric.
        let back = read(&files).unwrap();
        assert_eq!(back.metric(back.default_master().unwrap(), metric::BASELINE), Some(MetricValue { pos: 0.0, over: -16.0 }));
        // Pairs glyphsLib's rule would reorder are kept as written, both blue keys together.
        let odd = info.replace("<integer>-216</integer>\n      <integer>-200</integer>", "<integer>-200</integer>\n      <integer>-216</integer>");
        assert_ne!(odd, info);
        files.insert("fontinfo.plist".into(), odd.clone().into_bytes());
        let font = read(&files).unwrap();
        let m = font.default_master().unwrap();
        let raw: Vec<&str> = m.params.0.iter().filter(|p| fontinfo::is_raw(p)).map(|p| p.name.as_str()).collect();
        assert_eq!(raw, ["postscriptBlueValues", "postscriptOtherBlues"]);
        assert!(m.metric_values.values().all(|v| v.over == 0.0) && m.zones.is_empty());
        assert_eq!(s(&write(&font).unwrap()["fontinfo.plist"]), odd);
        // Zones set since are written, in place of both keys.
        let mut font = font;
        let zone = glyphcraft_model::AlignmentZone { pos: 650.0, size: 12.0 };
        Arc::make_mut(&mut font.masters)[0].zones.push(zone);
        let files = write(&font).unwrap();
        let info = s(&files["fontinfo.plist"]);
        assert!(info.contains("<integer>650</integer>\n      <integer>662</integer>") && !info.contains("postscriptOtherBlues"), "{info}");
        // Our lib key has the replaced lists, so they are no loss.
        let back = read(&files).unwrap();
        let m = back.default_master().unwrap();
        assert_eq!(m.zones, [zone]);
        assert_eq!(m.params, font.masters[0].params);
        assert_eq!(info_losses(&font), Vec::<String>::new());
    }

    #[test]
    fn a_guideline_in_another_form_is_a_guide_and_keeps_its_form() {
        use glyphcraft_model::Guide;
        let mut files = lenient_ufo();
        let guide = |x: i64, y: i64, angle: i64| {
            let mut d = Dict::new();
            for (k, v) in [("x", x), ("y", y), ("angle", angle)] {
                d.insert(k, Value::Number(Number::int(v)));
            }
            Value::Dict(d)
        };
        let list = Value::Array(Array { items: vec![guide(0, 500, 0), guide(5, 0, 90)], ..Default::default() });
        edit_plist(&mut files, FONTINFO, |d| patch(d, "guidelines", Some(list)));
        let (mut font, _) = unchanged(&files);
        let at = |font: &Font| font.default_master().unwrap().guides.iter().map(|g| (g.x, g.y, g.angle)).collect::<Vec<_>>();
        assert_eq!(at(&font), [(0.0, 500.0, 0.0), (5.0, 0.0, 90.0)]);
        let guides = &mut Arc::make_mut(&mut font.masters)[0].guides;
        guides[0].y = 510.0;
        guides.push(Guide { x: 1.0, y: 2.0, angle: 30.0, ..Default::default() });
        let back = read(&write(&font).unwrap()).unwrap();
        assert_eq!(at(&back), [(0.0, 510.0, 0.0), (5.0, 0.0, 90.0), (1.0, 2.0, 30.0)]);
    }

    #[test]
    fn a_palette_colour_between_8_bit_steps_stays_as_written() {
        let mut files = lenient_ufo();
        edit_plist(&mut files, LIB, |d| {
            let array = |items: Vec<Value>| Value::Array(Array { items, ..Default::default() });
            let color = array(vec![num_value(1.0), num_value(0.0), num_value(0.0), num_value(0.5)]);
            patch(d, crate::colorkeys::COLOR_PALETTES, Some(array(vec![array(vec![color])])));
        });
        unchanged(&files);
    }

    #[test]
    fn a_renamed_glyph_keeps_the_class_its_ufo_states() {
        let mut font = Font::new("Classes");
        font.add_glyph("acutecomb", vec![0x301], 0.0).unwrap();
        font.glyph_mut("acutecomb").unwrap().layers[0].anchors.push(glyphcraft_model::Anchor::new("_top", 0.0, 500.0));
        let mut back = read(&write(&font).unwrap()).unwrap();
        assert_eq!(back.glyph("acutecomb").unwrap().info.opentype_category, None, "the rules give it");
        glyphcraft_model::rename_glyphs(&mut back, &[("acutecomb".into(), "acutecomb.x".into())]).unwrap();
        let out = write(&back).unwrap();
        let lib = s(&out[LIB]);
        assert!(lib.contains("<key>acutecomb.x</key>\n      <string>mark</string>") && !lib.contains("<key>acutecomb</key>"), "{lib}");
    }

    #[test]
    fn ufo2_groups_that_would_get_one_new_name_stay_apart() {
        let groups = format!("    <key>@MMK_L_round</key>\n{}    <key>round</key>\n{}", list(&["O"]), list(&["C"]));
        let side = |name: &str, v: i32| format!("    <key>{name}</key>\n    <dict>\n      <key>A</key>\n      <integer>{v}</integer>\n    </dict>\n");
        let files = ufo_with(&groups, &format!("{}{}", side("@MMK_L_round", -10), side("round", -20)), 2);
        assert_eq!(write(&read(&files).unwrap()).unwrap(), files);
    }

    #[test]
    fn broken_ufos_are_errors() {
        let good = write(&Font::new("Broken")).unwrap();
        let mut no_meta = good.clone();
        no_meta.remove("metainfo.plist");
        assert!(read(&no_meta).is_err());
        let mut v4 = good.clone();
        v4.insert("metainfo.plist".into(), s(&good["metainfo.plist"]).replace("<integer>3</integer>", "<integer>4</integer>").into_bytes());
        assert!(read(&v4).is_err());
        let mut bad_glif = good.clone();
        bad_glif.insert("glyphs/a.glif".into(), b"<glyph name=\"a\"".to_vec());
        assert!(read(&bad_glif).is_err());
        let mut escape = good.clone();
        escape.insert(
            "glyphs/contents.plist".into(),
            s(&good["glyphs/contents.plist"]).replace("<string>a.glif</string>", "<string>../a.glif</string>").into_bytes(),
        );
        assert!(read(&escape).is_err());
        let mut not_xml = good;
        not_xml.insert("fontinfo.plist".into(), b"\xff\xfe".to_vec());
        assert!(read(&not_xml).is_err());
    }

    #[test]
    fn right_referenced_guides_go_to_their_place() {
        use glyphcraft_model::{Background, Guide};
        let mut font = Font::new("Guides");
        let right = Guide { x: -74.0, angle: 90.0, orientation: Some("right".into()), ..Default::default() };
        {
            let mut a = font.glyph_mut("A").unwrap();
            let l = a.layer_mut("m01").unwrap();
            l.width = 459.0;
            l.info.guides.push(right.clone());
            l.info.background =
                Some(Background { shapes: vec![Shape::Path(Path::rect(0.0, 0.0, 9.0, 9.0))], guides: vec![right.clone()], ..Default::default() });
        }
        let both = Guide { x: -31.0, angle: 90.0, orientation: Some("center".into()), ..Default::default() };
        Arc::make_mut(&mut font.masters)[0].guides.extend([right, both]);
        let files = write(&font).unwrap();
        let placed = files.values().filter(|f| std::str::from_utf8(f).is_ok_and(|t| t.contains("<guideline x=\"385\"/>"))).count();
        assert_eq!(placed, 2, "the layer's guide and the background's");
        for x in ["<integer>-74</integer>", "<integer>-31</integer>"] {
            assert!(s(&files["fontinfo.plist"]).contains(x), "a global guide has no width to add: {x}");
        }
    }

    /// A font whose glyph `A` has, beside its master layer, the layers a `.glyphs` source has.
    fn layered() -> Font {
        use glyphcraft_model::{AxisRule, Background, Guide, Image, PaletteEntry};
        let mut font = Font::new("Layers");
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        let mut a = font.glyph_mut("A").unwrap();
        let rect = || Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0));
        {
            let m = a.layer_mut("m01").unwrap();
            m.info.guides.push(Guide { x: 10.0, angle: 90.0, ..Default::default() });
            m.info.image = Some(Image { path: Some("a.png".into()), transform: Transform::translate(5.0, 0.0), ..Default::default() });
            m.info.background = Some(Background { shapes: vec![rect()], ..Default::default() });
            m.info.user_data.0.insert("org.example", Value::Bool(true));
        }
        let other = |id: &str, name: Option<&str>| {
            let mut l = Layer::new("m01", 600.0);
            l.id = id.into();
            l.info.name = name.map(str::to_string);
            l.shapes.push(rect());
            l
        };
        let backup = other("L1", Some("Backup"));
        let mut second = other("L2", Some("Backup"));
        second.info.background = Some(Background { shapes: vec![rect()], ..Default::default() });
        let mut brace = other("L3", Some("Apr 1 24"));
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
        let mut color = other("L4", None);
        color.info.attrs.color_palette = Some(PaletteEntry::Foreground);
        let mut bracket = other("L5", Some("Alt"));
        bracket.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(500.0), max: None }]);
        let unnamed = other("L6", None);
        a.layers.extend([backup, second, brace, color, bracket, unnamed]);
        drop(a);
        font
    }

    #[test]
    fn backgrounds_and_other_layers_go_to_ufo_layers_as_glyphslib_names_them() {
        let font = layered();
        let files = write(&font).unwrap();
        let lc = s(&files["layercontents.plist"]);
        let names: Vec<&str> = lc.lines().filter_map(|l| l.trim().strip_prefix("<string>")?.strip_suffix("</string>")).step_by(2).collect();
        assert_eq!(
            names,
            ["public.default", "public.background", "Backup", "Backup #1", "Backup #1.background", "{550}", "color.65535", "Alt", "unnamed"]
        );
        assert!(s(&files["glyphs/A_.glif"]).contains("<image fileName=\"a.png\" xOffset=\"5\"/>"));
        assert!(s(&files["glyphs/A_.glif"]).contains("<guideline x=\"10\"/>"));
        assert!(s(&files["glyphs/A_.glif"]).contains("<key>org.example</key>"));
        assert!(s(&files["glyphs.public.background/A_.glif"]).contains("<contour>"));
        assert!(s(&files["glyphs.B_ackup/A_.glif"]).contains("<unicode hex=\"0041\"/>"), "glyphsLib gives every layer the code points");
        assert_eq!(layers_left_out(&font, false), 0);
        assert!(info_losses(&font).iter().all(|l| l.starts_with(LAYER_LOSSES[2])), "{:?}", info_losses(&font));

        // Read back without our keys: the backgrounds are backgrounds again, the rest named layers.
        let back = read_plain(&files).unwrap().0;
        let a = back.glyph("A").unwrap();
        let m = a.layer("m01").unwrap();
        assert_eq!(m.info.background.as_ref().map(|b| b.shapes.len()), Some(1));
        assert_eq!((m.info.guides.len(), m.info.image.as_ref().and_then(|i| i.path.as_deref())), (1, Some("a.png")));
        assert!(m.info.user_data.get("org.example").is_some());
        let names: Vec<Option<&str>> = a.layers.iter().filter(|l| !l.is_master_layer()).map(|l| l.info.name.as_deref()).collect();
        assert_eq!(names, [Some("Backup"), Some("Backup #1"), Some("{550}"), Some("color.65535"), Some("Alt"), Some("unnamed")]);
        assert!(a.layers.iter().find(|l| l.info.name.as_deref() == Some("Backup #1")).unwrap().info.background.is_some());
        // With them the layers are the font's: their names, and what the coordinates and rules make of them.
        let back = read(&files).unwrap();
        let kinds = |f: &Font| -> Vec<_> {
            let a = f.glyph("A").unwrap();
            let kind = |l: &Layer| {
                let i = &l.info;
                (l.id.clone(), i.name.clone(), i.attrs.coordinates.clone(), i.attrs.color_palette, i.attrs.axis_rules.clone(), i.background.is_some())
            };
            a.layers.iter().map(kind).collect()
        };
        assert_eq!(kinds(&back), kinds(&font));
        assert_eq!(write(&back).unwrap(), files, "a UFO we wrote comes back unchanged");
    }

    #[test]
    fn image_files_that_do_not_travel_are_losses() {
        const LOST: &str = "the layers' image files, which are not PNG files in the UFO's images folder (1)";
        let lost = |losses: Vec<String>| losses.iter().any(|l| l == LOST);
        let holding = |font: &Font, path: &str| {
            let mut font = font.clone();
            let mut files = glyphcraft_model::FileStore::default();
            files.0.insert(path.into(), std::sync::Arc::from(&b"png"[..]));
            font.files = std::sync::Arc::new(files);
            font
        };
        let mut font = layered();
        font.source.format = SourceFormat::Ufo;
        assert!(lost(info_losses(&font)), "a file the font does not hold");
        // Another UFO's images folder, or a folder whose name only ends in `images`, is not the
        // UFO's own.
        for other in ["Other.ufo/images/a.png", "fooimages/a.png"] {
            assert!(lost(info_losses(&holding(&font, other))), "{other}");
        }
        let single = holding(&font, "images/a.png");
        assert!(!lost(info_losses(&single)));
        assert!(!lost(info_losses_for(&single, FilesFrom::PerMaster)));
        // Saved as a designspace, a master without a file name gets a new UFO, which the root's
        // files do not reach.
        assert!(lost(crate::designspace::info_losses(&single)));
        let mut glyphs_source = single.clone();
        glyphs_source.source.format = SourceFormat::Glyphs;
        assert!(lost(info_losses(&glyphs_source)), "only a UFO source's files are written");

        // Read from a designspace: the master's UFO keeps its files under its file name, which
        // the designspace writer and the one-UFO-per-master export strip, and the single-UFO
        // writer does not.
        let mut ds = holding(&font, "Layered.ufo/images/a.png");
        ds.source.format = SourceFormat::Designspace;
        std::sync::Arc::make_mut(&mut ds.masters)[0].extra.insert(Family::Designspace, "filename", Value::String("Layered.ufo".into()));
        assert!(!lost(crate::designspace::info_losses(&ds)));
        assert!(!lost(info_losses_for(&ds, FilesFrom::PerMaster)));
        assert!(lost(info_losses(&ds)));
        assert!(lost(crate::designspace::info_losses(&holding(&ds, "images/a.png"))), "a file at the root is not in the UFO's folder");

        let mut jpeg = single;
        {
            let mut a = jpeg.glyph_mut("A").unwrap();
            a.layer_mut("m01").unwrap().info.image.as_mut().unwrap().path = Some("a.jpg".into());
        }
        assert!(lost(info_losses(&jpeg)), "a JPEG is not converted");
    }

    #[test]
    fn vertical_metrics_follow_glyphslib() {
        let mut font = Font::new("Vert");
        font.set_metric_pos("m01", metric::ASCENDER, 800.0).unwrap();
        font.set_metric_pos("m01", metric::DESCENDER, -200.0).unwrap();
        font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().info.vert_width = Some(900.0);
        font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().info.vert_origin = Some(-20.0);
        let files = write(&font).unwrap();
        // A vertical font: every layer gets a height and an origin, the defaults where it has none.
        assert!(s(&files["glyphs/A_.glif"]).contains("<advance height=\"900\" width=\"600\"/>"), "{}", s(&files["glyphs/A_.glif"]));
        assert!(s(&files["glyphs/A_.glif"]).contains("<key>public.verticalOrigin</key>\n      <integer>800</integer>"));
        assert!(s(&files["glyphs/B_.glif"]).contains("height=\"1000\""));
        assert!(s(&files["glyphs/B_.glif"]).contains("<integer>820</integer>"), "the ascender minus the origin");
        let back = read(&files).unwrap();
        let info = |n: &str| back.glyph(n).unwrap().layer("m01").unwrap().info.clone();
        assert_eq!((info("A").vert_width, info("A").vert_origin), (Some(900.0), None), "the defaults read as none");
        assert_eq!((info("B").vert_width, info("B").vert_origin), (None, Some(-20.0)));
        assert_eq!(write(&back).unwrap(), files, "the defaults are written back where they were");
        // Without an ascender the origin cannot be placed.
        let mut flat = Font::new("Flat");
        let i = flat.metrics.iter().position(|d| d.kind == metric::ASCENDER).unwrap();
        let gone = flat.metrics.edit().remove(i).id;
        flat.forget(gone);
        flat.glyph_mut("A").unwrap().layer_mut("m01").unwrap().info.vert_origin = Some(5.0);
        assert!(info_losses(&flat).is_empty(), "GlyphCraft's own key holds it: {:?}", info_losses(&flat));
    }

    #[test]
    fn a_glyph_without_a_height_in_a_vertical_ufo_has_height_0() {
        let mut font = Font::new("Vert");
        for (name, v) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 0)] {
            Arc::make_mut(&mut font.info).params.0.push(Param::new(name, Value::Number(Number::int(v))));
        }
        let mut files = write(&font).unwrap();
        let b = s(&files["glyphs/B_.glif"]).to_string();
        assert!(b.contains(" height=\"1000\""), "{b}");
        files.insert("glyphs/B_.glif".into(), b.replace(" height=\"1000\"", "").into_bytes());
        let back = read(&files).unwrap();
        let height = |n: &str| back.glyph(n).unwrap().layer("m01").unwrap().info.vert_width;
        assert_eq!((height("A"), height("B")), (None, Some(0.0)), "the default height, and none at all (ufo2ft's 0)");
        assert_eq!(write(&back).unwrap(), files);
    }

    /// A property list of a dictionary whose entries are XML snippets, keys sorted when `sorted`.
    fn plist_dict(entries: &[(&str, &str)], sorted: bool) -> Vec<u8> {
        let mut entries = entries.to_vec();
        if sorted {
            entries.sort_by_key(|(k, _)| *k);
        }
        let body: String = entries.iter().map(|(k, v)| format!("    <key>{k}</key>\n    {v}\n")).collect();
        format!("{PLIST_HEAD}  <dict>\n{body}  </dict>\n</plist>\n").into_bytes()
    }

    /// The same small font as a UFO 1, with its feature code and hint data in the lib, and in the
    /// UFO 3 form the up-conversion gives it.
    fn ufo1_and_ufo3() -> (Files, Files) {
        let shared_info = [
            ("familyName", "<string>Sample</string>"),
            ("styleName", "<string>Bold Italic</string>"),
            ("unitsPerEm", "<integer>1000</integer>"),
            ("ascender", "<integer>750</integer>"),
            ("descender", "<integer>-250</integer>"),
            ("capHeight", "<integer>700</integer>"),
            ("xHeight", "<integer>500</integer>"),
            ("italicAngle", "<integer>-10</integer>"),
            ("versionMajor", "<integer>1</integer>"),
            ("versionMinor", "<integer>2</integer>"),
            ("copyright", "<string>Copyright notice</string>"),
            ("note", "<string>A note</string>"),
        ];
        let renamed = [
            ("menuName", "styleMapFamilyName", "<string>Sample</string>", "<string>Sample</string>"),
            ("fontStyle", "styleMapStyleName", "<integer>33</integer>", "<string>bold italic</string>"),
            ("fullName", "postscriptFullName", "<string>Sample Bold Italic</string>", "<string>Sample Bold Italic</string>"),
            ("fontName", "postscriptFontName", "<string>Sample-BoldItalic</string>", "<string>Sample-BoldItalic</string>"),
            ("designer", "openTypeNameDesigner", "<string>A Designer</string>", "<string>A Designer</string>"),
            ("notice", "openTypeNameDescription", "<string>A description</string>", "<string>A description</string>"),
            ("widthName", "openTypeOS2WidthClass", "<string>Condensed</string>", "<integer>3</integer>"),
            ("weightValue", "openTypeOS2WeightClass", "<integer>700</integer>", "<integer>700</integer>"),
            ("weightName", "postscriptWeightName", "<string>Bold</string>", "<string>Bold</string>"),
            ("ttVendor", "openTypeOS2VendorID", "<string>NONE</string>", "<string>NONE</string>"),
            ("msCharSet", "postscriptWindowsCharacterSet", "<integer>0</integer>", "<integer>1</integer>"),
        ];
        let hints = [
            ("postscriptBlueValues", "<array><integer>-10</integer><integer>0</integer><integer>700</integer><integer>710</integer></array>"),
            ("postscriptStemSnapH", "<array><integer>80</integer></array>"),
            ("postscriptStemSnapV", "<array><integer>90</integer></array>"),
            ("postscriptBlueScale", "<real>0.039625</real>"),
        ];
        let kern = "feature kern {\n    pos A B -20;\n} kern;\n";
        let classes = "@UC = [A B];\n";
        let glif = |name: &str, unicode: &str, format: u32, body: &str| {
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"{format}\">\n  <advance width=\"600\"/>\n  <unicode hex=\"{unicode}\"/>\n{body}</glyph>\n").into_bytes()
        };
        let triangle = "    <contour>\n      <point x=\"0\" y=\"0\" type=\"line\"/>\n      <point x=\"600\" y=\"0\" type=\"line\"/>\n      <point x=\"300\" y=\"700\" type=\"line\"/>\n    </contour>\n";
        let component = "  <outline>\n    <component base=\"A\" xOffset=\"10\"/>\n  </outline>\n";
        let contents = plist_dict(&[("A", "<string>A_.glif</string>"), ("B", "<string>B_.glif</string>")], false);

        let mut one = Files::new();
        one.insert(
            METAINFO.into(),
            plist_dict(&[("creator", "<string>org.robofab.ufoLib</string>"), ("formatVersion", "<integer>1</integer>")], false),
        );
        let mut info1: Vec<(&str, &str)> = shared_info.to_vec();
        info1.extend(renamed.iter().map(|(old, _, v, _)| (*old, *v)));
        one.insert(FONTINFO.into(), plist_dict(&info1, false));
        let features = format!("<dict><key>kern</key><string>{kern}</string></dict>");
        let hint_data = "<dict><key>blueValues</key><array><array><integer>-10</integer><integer>0</integer></array><array><integer>700</integer><integer>710</integer></array></array><key>hStems</key><array><integer>80</integer></array><key>vStems</key><array><integer>90</integer></array><key>blueScale</key><real>0.039625</real></dict>";
        let classes_xml = format!("<string>{classes}</string>");
        one.insert(
            LIB.into(),
            plist_dict(
                &[
                    ("com.example.keep", "<string>yes</string>"),
                    ("org.robofab.opentype.classes", classes_xml.as_str()),
                    ("org.robofab.opentype.featureorder", "<array><string>kern</string></array>"),
                    ("org.robofab.opentype.features", features.as_str()),
                    ("org.robofab.postScriptHintData", hint_data),
                ],
                false,
            ),
        );
        let groups = [("UC", "<array><string>A</string><string>B</string></array>")];
        let mut groups1 = groups.to_vec();
        groups1.push(("@MMK_L_A", "<array><string>A</string></array>"));
        one.insert(GROUPS.into(), plist_dict(&groups1, false));
        one.insert(KERNING.into(), plist_dict(&[("@MMK_L_A", "<dict><key>B</key><integer>-20</integer></dict>")], false));
        one.insert("glyphs/contents.plist".into(), contents.clone());
        let anchor1 = "    <contour>\n      <point x=\"300\" y=\"700\" type=\"move\" name=\"top\"/>\n    </contour>\n";
        one.insert("glyphs/A_.glif".into(), glif("A", "0041", 1, &format!("  <outline>\n{anchor1}{triangle}  </outline>\n")));
        one.insert("glyphs/B_.glif".into(), glif("B", "0042", 1, component));

        let mut three = Files::new();
        three.insert(
            METAINFO.into(),
            plist_dict(&[("creator", "<string>org.robofab.ufoLib</string>"), ("formatVersion", "<integer>3</integer>")], false),
        );
        let mut info3: Vec<(&str, &str)> = shared_info.to_vec();
        info3.extend(renamed.iter().map(|(_, new, _, v)| (*new, *v)));
        info3.extend(hints);
        three.insert(FONTINFO.into(), plist_dict(&info3, true));
        three.insert(LIB.into(), plist_dict(&[("com.example.keep", "<string>yes</string>")], false));
        three.insert(FEATURES.into(), format!("{classes}\n{kern}").into_bytes());
        let mut groups3 = groups.to_vec();
        groups3.push(("public.kern1.A", "<array><string>A</string></array>"));
        three.insert(GROUPS.into(), plist_dict(&groups3, true));
        three.insert(KERNING.into(), plist_dict(&[("public.kern1.A", "<dict><key>B</key><integer>-20</integer></dict>")], false));
        three.insert(
            LAYERCONTENTS.into(),
            format!("{PLIST_HEAD}  <array>\n    <array>\n      <string>public.default</string>\n      <string>glyphs</string>\n    </array>\n  </array>\n</plist>\n")
                .into_bytes(),
        );
        three.insert("glyphs/contents.plist".into(), contents);
        let anchor3 = "  <anchor x=\"300\" y=\"700\" name=\"top\"/>\n";
        three.insert("glyphs/A_.glif".into(), glif("A", "0041", 2, &format!("{anchor3}  <outline>\n{triangle}  </outline>\n")));
        three.insert("glyphs/B_.glif".into(), glif("B", "0042", 2, component));
        (one, three)
    }

    /// Asserts that two documents hold the same model, leaving out what each file format keeps
    /// for itself (`Extra`).
    fn same_model(a: &Font, b: &Font) {
        assert_eq!(
            (&a.family_name, a.units_per_em, a.version_major, a.version_minor, &a.note),
            (&b.family_name, b.units_per_em, b.version_major, b.version_minor, &b.note)
        );
        assert_eq!(a.info, b.info, "font info");
        assert_eq!((&a.metrics, &a.stems), (&b.metrics, &b.stems));
        let (ma, mb) = (&a.masters[0], &b.masters[0]);
        assert_eq!(
            (&ma.id, &ma.name, &ma.metric_values, &ma.zones, &ma.stem_values),
            (&mb.id, &mb.name, &mb.metric_values, &mb.zones, &mb.stem_values)
        );
        assert_eq!((&ma.properties, &ma.params, &ma.user_data), (&mb.properties, &mb.params, &mb.user_data), "master values");
        assert_eq!(a.groups, b.groups);
        assert_eq!(a.kerning, b.kerning);
        assert_eq!(a.features, b.features);
        let outline = |l: &Layer| -> Vec<String> {
            l.shapes
                .iter()
                .map(|s| match s {
                    glyphcraft_model::Shape::Path(p) => format!("{} {:?}", p.closed, p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect::<Vec<_>>()),
                    glyphcraft_model::Shape::Component(c) => format!("{} {:?}", c.glyph, c.transform),
                    other => format!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(a.glyphs.len(), b.glyphs.len());
        for (ga, gb) in a.glyphs.iter().zip(b.glyphs.iter()) {
            assert_eq!((&ga.name, &ga.unicodes, &ga.kern_groups, ga.export), (&gb.name, &gb.unicodes, &gb.kern_groups, gb.export));
            let (la, lb) = (ga.layer(&ma.id).unwrap(), gb.layer(&mb.id).unwrap());
            assert_eq!(la.width, lb.width, "{}", ga.name);
            assert_eq!(outline(la), outline(lb), "{}", ga.name);
            let anchors = |l: &Layer| l.anchors.iter().map(|a| (a.name.clone(), a.x, a.y)).collect::<Vec<_>>();
            assert_eq!(anchors(la), anchors(lb), "{}", ga.name);
        }
    }

    #[test]
    fn the_ufo2ft_feature_writers_lib_key_is_kept_as_it_is() {
        const KEY: &str = "com.github.googlei18n.ufo2ft.featureWriters";
        let text = "({class = KernFeatureWriter; options = {mode = append; quantization = 10;};}, {class = MarkFeatureWriter;})";
        let setting = glyphcraft_model::plist::openstep::parse_value(text).unwrap();
        let mut font = Font::new("Writers");
        Arc::make_mut(&mut font.masters)[0].user_data.0.insert(KEY, setting.clone());
        let files = write(&font).unwrap();
        assert!(s(&files[LIB]).contains("<string>KernFeatureWriter</string>"), "{}", s(&files[LIB]));
        let back = read(&files).unwrap();
        assert_eq!(back.masters[0].user_data.get(KEY), Some(&setting), "the setting is the master's user data, which the compile reads");
        assert_eq!(write(&back).unwrap(), files);
    }

    #[test]
    fn a_ufo1_opens_as_its_ufo3_form_and_saves_as_ufo3() {
        let (one, three) = ufo1_and_ufo3();
        let font = read(&one).unwrap();
        let expected = read(&three).unwrap();
        assert_eq!(font.source.ufo_version, Some(3));
        same_model(&font, &expected);
        assert_eq!(font.kerning.ltr.get(&font.masters[0].id, "public.kern1.A", "B"), Some(-20.0));
        assert_eq!(font.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["UC"]);
        assert!(!font.masters[0].user_data.0.entries.iter().any(|(k, _)| k.as_str().starts_with("org.robofab")), "the lib keeps only its own keys");

        let out = write(&font).unwrap();
        assert!(s(&out[METAINFO]).contains("<integer>3</integer>"), "{}", s(&out[METAINFO]));
        assert!(out.contains_key(LAYERCONTENTS), "a UFO 3 lists its layers");
        let a = s(&out["glyphs/A_.glif"]);
        assert!(a.contains("format=\"2\"") && a.contains("<anchor"), "{a}");
        assert_eq!(s(&out[FEATURES]), s(&three[FEATURES]));
        let info = s(&out[FONTINFO]);
        assert!(info.contains("<key>styleMapStyleName</key>") && !info.contains("<key>menuName</key>"), "{info}");
        assert!(!s(&out[LIB]).contains("org.robofab"), "{}", s(&out[LIB]));
        let groups = s(&out[GROUPS]);
        assert!(groups.contains("<key>public.kern1.A</key>") && !groups.contains("@MMK_L_A"), "{groups}");
        same_model(&read(&out).unwrap(), &font);
    }

    /// ufoLib and fontc refuse a `fontinfo.plist` whose style-map style is not one of the four
    /// lower-case names; the lib keeps such a style, and reading puts it back.
    #[test]
    fn a_style_map_style_outside_the_four_is_kept_in_the_lib() {
        let stated = |font: &Font| {
            let m = &font.masters[0];
            m.params.get(STYLE_MAP_STYLE).or_else(|| font.info.params.get(STYLE_MAP_STYLE)).and_then(Value::as_str).map(str::to_string)
        };
        for (style, in_info) in [("thin", false), ("Bold", false), ("bold", true)] {
            let mut font = Font::new("Solo");
            Arc::make_mut(&mut font.masters)[0].params.set(STYLE_MAP_STYLE, str_value(style));
            let out = write(&font).unwrap();
            let (info, lib) = (s(&out[FONTINFO]), out.get(LIB).map_or("", |b| s(b)));
            assert_eq!(info.contains("<key>styleMapStyleName</key>"), in_info, "{info}");
            assert_eq!(lib.contains(STYLE_MAP_STYLE_LIB), !in_info, "{lib}");
            let back = read(&out).unwrap();
            assert_eq!(stated(&back).as_deref(), Some(style));
            assert!(back.masters[0].user_data.get(STYLE_MAP_STYLE_LIB).is_none(), "the key is not user data");
            assert_eq!(write(&back).unwrap(), out, "{style}");
        }
    }
}
