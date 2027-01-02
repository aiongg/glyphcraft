//! Compare commands across two open documents (M9.19).
//!
//! Rows: `compareFonts.useLeft`, `compareFonts.useRight`, `compareFonts.diff`,
//! `compareFamily.report`.
//!
//! `compareFonts.diff` lists, for two masters (of one document or of two), the values that differ
//! in eight categories. Each row has a `key` that is stable for the pair of fonts; Use Left and Use
//! Right take the same `{category, key}` and write the value from one master to the other.
//!
//! | Category | Keys |
//! |---|---|
//! | `fontInfo` | `familyName`, `unitsPerEm`, `versionMajor`, `versionMinor`, `date`, `property:<key>`, `parameter:<name>` |
//! | `masterMetrics` | `metric:<kind>[:<name>][\|<filter>]`, `stem:<name>` (`stem:#<n>` when unnamed), `number:<name>` |
//! | `glyph` | the glyph name; compares the master layer's width, shapes and anchors, the glyph's code points, category and subcategory, export flag and metrics keys, the master layer's metrics keys and guides, and which special layers (intermediate, alternate, colour, smart) the master has |
//! | `kerning` | `<first> <second>` (a tab between them when `<first>` has a space), the left-to-right pairs of the master; each row also has `first` and `second` |
//! | `kerningGroup` | the glyph name; its groups on the four sides |
//! | `feature` | `class:<name>`, `prefix:<name>`, `feature:<tag>`, with `#<n>` after the second and later ones of one name |
//! | `instance` | the instance's name, with `#<n>` after the second and later ones |
//! | `master` | the master's name, likewise; its place on the axes. Listed only: Use refuses it |

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_interp::places::Places;
use glyphcraft_model::{
    Features, Font, Glyph, Instance, KernGroups, Layer, MAX_GLYPHS, Master, MetricDef, MetricId, NumberDef, NumberId, Param, Shape, Snippet, StemDef,
    StemId, Target,
};
use serde_json::{Map, json};

use super::merged_layers::{leave_out_crowded, left_out};
use super::shared::{document_index, move_color_layers, shift_layer};
use super::style_links::{StyleLinks, is_name, with_warnings};
use super::*;
use crate::assets::ImageBase;
use crate::params::Params;
use crate::{EngineError, Told};

/// Most rows `compareFonts.diff` returns; past it the result says `truncated`.
pub const MAX_DIFF_ROWS: usize = 100_000;
/// Most entries in `compareFamily.report`'s `documents` list.
pub const MAX_REPORT_DOCUMENTS: usize = 4_096;
/// Longest row key Use Left and Use Right accept.
const MAX_KEY_BYTES: usize = 4_096;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "compareFonts.useLeft",
            "Take from Left Font",
            [],
            None,
            "{left?: {document?: index|title|path|reference, master?: id|name}, right?: {document?, master?}, row: {category: fontInfo|masterMetrics|glyph|kerning|kerningGroup|feature|instance, key: string, first?: string, second?: string} | rows: [row] (at most 100,000), kinds?: [outline|width|sidebearings|components|anchors|groups] (what a glyph row takes into a glyph the receiving font has; all six or left out: the whole glyph), file?: path (the left side is this font file, which stays closed; `left.master` names its master)} write the value of the row, or of each of `rows`, from the left master to the right one, as one undo step in the right document; of several rows, one that can't be written is left out and listed in skipped; a locked glyph is not written; `key` is the row key compareFonts.diff returns, and a kerning row's `first` and `second`, when given, name the pair. A glyph row copies the master layer's width, shapes, anchors, metrics keys and guides, the glyph's code points (those no other glyph of the receiving font maps), category, subcategory, export flag and metrics keys, and replaces the master's special layers by copies of the giving master's, with the smart-glyph properties they name that the receiving glyph lacks (adding the glyph when the right font lacks it; special layers tied to axis locations are refused when the fonts' axes differ; image paths are rewritten for the receiving document's folder; a copied intermediate layer that would stand where another source of the glyph does is left out of interpolation, as glyph.setSourceActive does it, with a warning); a row the left side has no value for removes the value on the right for font info and kerning, and is refused for metrics and glyphs → {changed, document, master, category and key (of `row`) | written: count and skipped: [{category, key, reason}] (of `rows`), warnings?: [string]}",
            has_doc,
            use_left
        )
        .files(const { &[FileParam::read("file")] }),
        cmd!(
            "compareFonts.useRight",
            "Take from Right Font",
            [],
            None,
            "{left?: {document?: index|title|path|reference, master?: id|name}, right?: {document?, master?}, row: {category: fontInfo|masterMetrics|glyph|kerning|kerningGroup|feature|instance, key: string, first?: string, second?: string} | rows: [row], kinds?: as compareFonts.useLeft, file?: path (the right side is this font file, which stays closed)} write the value of the row, or of each of `rows`, from the right master to the left one, as one undo step in the left document (see compareFonts.useLeft) → {changed, document, master, category and key (of `row`) | written: count and skipped: [{category, key, reason}] (of `rows`), warnings?: [string]}",
            has_doc,
            use_right
        )
        .files(const { &[FileParam::read("file")] }),
        cmd!(
            query "compareFonts.diff",
            "Diff Two Masters",
            [],
            None,
            "{left?: {document?: index|title|path|reference, master?: id|name}, right?: {document?, master?}, categories?: [fontInfo|masterMetrics|master|instance|glyph|kerningGroup|kerning|feature]} the rows whose values differ between two masters of one or two open documents, grouped by category in that order; a value the side lacks is null. Glyph rows summarize each glyph and master layer and list `differences` (width, shapes, anchors, unicodes, category, export, metricsKeys, guides, specialLayers) → {left: {document, title, master}, right: {…}, rows: [{category, key, label, left, right, differences?, first?, second?}], truncated}",
            has_doc,
            diff
        ),
        cmd!(
            query "compareFamily.report",
            "Family Comparison Report",
            [],
            None,
            "{documents?: [index|title|path|reference], attribute: componentNames|anchors|leftKerningGroup|rightKerningGroup|glyphs|drawing|fontValues, master?: name (a document's master of that name, else its first; default the first of each), filter?: all|missingInOne|ignoreIfMissingInOne, offset?: number, limit?: number} one glyph attribute across open documents (default: all, in the order they were opened), read from one master of each document. A cell of glyphs is {width, shapes, nodes, left, right}, with left and right the sidebearings of its outline, null without one. A drawing cell is {paths, nodes, components, sameAs}, with sameAs the position in columns of the first font that draws the glyph the same. A cell is null when the value is empty and {missing: true} when the document has no such glyph. all: glyphs with a value in some document; missingInOne: glyphs absent from at least one document; ignoreIfMissingInOne: glyphs with a value that every document has. fontValues instead compares the fonts, as an export of that master writes them, with a row for each name, vertical metric, class and for the languages of each feature; for it a filter other than all is refused → {columns: [{document, title, master}], total, rows: [{glyph, cells, same}]}, for fontValues rows: [{value: key, label, cells, same}]",
            has_doc,
            report
        ),
    ]
}

// ---------- sides ----------

/// One side of a comparison: an open document's position and one of its masters.
struct Side {
    index: usize,
    master: String,
}

fn active_index(s: &Session) -> Result<usize> {
    let id = s.doc()?.id;
    s.position_of(id).ok_or(EngineError::NoDocument)
}

fn side(s: &Session, p: &Params, key: &str) -> Result<Side> {
    let (obj, field) = side_fields(p, key)?;
    let index = match field(obj, "document") {
        Some(v) => document_index(s, p, &format!("{key}.document"), v)?,
        None => active_index(s)?,
    };
    let font = &s.documents().get(index).ok_or(EngineError::NoDocument)?.font;
    Ok(Side { index, master: master_of(p, key, font, field(obj, "master"))? })
}

type Fields<'a> = Option<&'a Map<String, Value>>;

/// The object of one side and how a field of it is read: one that is null is one that isn't given.
fn side_fields<'a>(p: &Params<'a>, key: &str) -> Result<(Fields<'a>, fn(Fields<'a>, &str) -> Option<&'a Value>)> {
    let obj = p.opt_object(key)?;
    if let Some(k) = obj.and_then(|o| o.keys().find(|k| !matches!(k.as_str(), "document" | "master"))) {
        return Err(p.bad(format!("`{key}` takes `document` and `master`, not `{k}`")));
    }
    Ok((obj, |obj, name| obj.and_then(|o| o.get(name)).filter(|v| !v.is_null())))
}

/// The id of the master `want` names in `font`, by its id or name; the first one when it names none.
fn master_of(p: &Params, key: &str, font: &Font, want: Option<&Value>) -> Result<String> {
    match want {
        None => font.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad(format!("`{key}`: the document has no master"))),
        Some(Value::String(want)) => font
            .masters
            .iter()
            .find(|m| m.id == *want)
            .or_else(|| font.masters.iter().find(|m| m.name == *want))
            .map(|m| m.id.clone())
            .ok_or_else(|| p.bad(format!("`{key}.master`: the document has no master `{want}`"))),
        Some(_) => Err(p.bad(format!("`{key}.master` must be a master id or name"))),
    }
}

/// The side that gives its values: an open document's master, or one of the font file at `file`.
struct Giving {
    font: Arc<Font>,
    master: String,
    /// Where its document is.
    path: Option<PathBuf>,
    images: ImageBase,
}

fn giving(s: &Session, p: &Params, key: &str) -> Result<Giving> {
    let Some(file) = p.opt_str("file")? else {
        let side = side(s, p, key)?;
        let doc = s.documents().get(side.index).ok_or(EngineError::NoDocument)?;
        return Ok(Giving { font: doc.font.clone(), master: side.master, path: doc.path.clone(), images: ImageBase::of(doc) });
    };
    let (obj, field) = side_fields(p, key)?;
    if field(obj, "document").is_some() {
        return Err(p.bad(format!("give `file` or `{key}.document`, not both")));
    }
    let path = Path::new(file);
    let font = crate::project::read_font_as_opened(s, path)?;
    let master = master_of(p, key, &font, field(obj, "master"))?;
    let images = ImageBase::of_file(path, &font);
    Ok(Giving { font: Arc::new(font), master, path: Some(path.to_path_buf()), images })
}

fn side_json(s: &Session, side: &Side) -> Value {
    let title = s.documents().get(side.index).map(|d| d.title.clone()).unwrap_or_default();
    json!({ "document": side.index, "title": title, "master": side.master })
}

fn font_at(s: &Session, index: usize) -> Result<Arc<Font>> {
    s.documents().get(index).map(|d| d.font.clone()).ok_or(EngineError::NoDocument)
}

/// [`Session::edit`] on the document at `index`, whichever is active; the active document stays
/// the same.
fn edit_document<T>(s: &mut Session, index: usize, label: &str, f: impl FnOnce(&mut Font, &mut Told) -> Result<T>) -> Result<T> {
    let active = active_index(s)?;
    s.set_active(index)?;
    let out = s.edit_told(label, f);
    let restored = s.set_active(active);
    let out = out?;
    restored?;
    Ok(out)
}

// ---------- categories ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Category {
    FontInfo,
    MasterMetrics,
    Glyph,
    Kerning,
    KerningGroup,
    Feature,
    Instance,
    Master,
}

impl Category {
    /// In the order of the rows.
    const ALL: [Category; 8] = [
        Category::FontInfo,
        Category::MasterMetrics,
        Category::Master,
        Category::Instance,
        Category::Glyph,
        Category::KerningGroup,
        Category::Kerning,
        Category::Feature,
    ];

    fn name(self) -> &'static str {
        match self {
            Category::FontInfo => "fontInfo",
            Category::MasterMetrics => "masterMetrics",
            Category::Glyph => "glyph",
            Category::Kerning => "kerning",
            Category::KerningGroup => "kerningGroup",
            Category::Feature => "feature",
            Category::Instance => "instance",
            Category::Master => "master",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// A keyed value of one side: key, label for people, value.
type Entry = (String, String, Value);

fn to_json<T: serde::Serialize>(v: &T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| EngineError::Internal(format!("could not describe a value: {e}")))
}

fn font_info_entries(font: &Font) -> Result<Vec<Entry>> {
    let mut out: Vec<Entry> = vec![
        ("familyName".into(), "Family Name".into(), json!(font.family_name)),
        ("unitsPerEm".into(), "Units per Em".into(), json!(font.units_per_em)),
        ("versionMajor".into(), "Version Major".into(), json!(font.version_major)),
        ("versionMinor".into(), "Version Minor".into(), json!(font.version_minor)),
        ("date".into(), "Date".into(), json!(font.info.date)),
    ];
    let mut seen = HashSet::new();
    for prop in &font.info.properties.0 {
        if seen.insert(prop.key.as_str()) {
            out.push((format!("property:{}", prop.key), prop.key.clone(), to_json(&prop.value)?));
        }
    }
    let mut seen = HashSet::new();
    for param in &font.info.params.0 {
        if seen.insert(param.name.as_str()) {
            let all: Vec<&Param> = font.info.params.0.iter().filter(|q| q.name == param.name).collect();
            out.push((format!("parameter:{}", param.name), param.name.clone(), to_json(&all)?));
        }
    }
    Ok(out)
}

fn metric_key(d: &MetricDef) -> String {
    let mut k = format!("metric:{}", d.kind);
    if let Some(n) = &d.name {
        k.push(':');
        k.push_str(n);
    }
    if let Some(f) = &d.filter {
        k.push('|');
        k.push_str(f);
    }
    k
}

fn metric_label(d: &MetricDef) -> String {
    let mut k = d.kind.clone();
    if let Some(n) = &d.name {
        k = format!("{k} {n}");
    }
    if let Some(f) = &d.filter {
        k = format!("{k} ({f})");
    }
    k
}

fn stem_key(name: &str, i: usize) -> String {
    if name.is_empty() { format!("stem:#{i}") } else { format!("stem:{name}") }
}

fn master_metric_entries(font: &Font, master: &str) -> Result<Vec<Entry>> {
    let m = font.master(master)?;
    let mut out = Vec::new();
    for d in font.metrics.iter() {
        let v = m.metric_values.on(d.id).copied().unwrap_or_default();
        out.push((metric_key(d), metric_label(d), json!({ "pos": v.pos, "over": v.over })));
    }
    for (i, d) in font.stems.iter().enumerate() {
        let label = if d.name.is_empty() { format!("Stem {}", i + 1) } else { d.name.clone() };
        out.push((stem_key(&d.name, i), label, json!(m.stem_values.on(d.id).copied().unwrap_or(0.0))));
    }
    for d in font.numbers.iter() {
        out.push((format!("number:{}", d.name), d.name.clone(), json!(m.number_values.on(d.id).copied().unwrap_or(0.0))));
    }
    Ok(out)
}

/// The row key of a kerning pair: the two sides with a space between them, or a tab when the
/// first side has a space (names hold no control characters, so the key is never ambiguous).
/// The key of the `n`th (from 0) thing called `name`.
fn numbered_key(name: &str, n: usize) -> String {
    if n == 0 { name.to_string() } else { format!("{name}#{}", n.saturating_add(1)) }
}

/// `items` with the key of each: its name, numbered where several have it.
fn keyed<'a, T>(items: &'a [T], name: impl Fn(&'a T) -> &'a str) -> impl Iterator<Item = (String, &'a T)> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    items.iter().map(move |item| {
        let name = name(item);
        let n = seen.entry(name).or_default();
        let key = numbered_key(name, *n);
        *n = n.saturating_add(1);
        (key, item)
    })
}

/// Where `key` stands in `items`, by [`keyed`].
fn place_of<'a, T>(items: &'a [T], name: impl Fn(&'a T) -> &'a str, key: &str) -> Option<usize> {
    keyed(items, name).position(|(k, _)| k == key)
}

fn group_entries(font: &Font) -> Vec<Entry> {
    let has_group = |g: &&Arc<Glyph>| g.kern_groups != KernGroups::default();
    let sides = |k: &KernGroups| json!({ "left": k.left, "right": k.right, "top": k.top, "bottom": k.bottom });
    font.glyphs.iter().filter(has_group).map(|g| (g.name.to_string(), g.name.to_string(), sides(&g.kern_groups))).collect()
}

const FEATURE_LISTS: [&str; 3] = ["class", "prefix", "feature"];

fn feature_list<'a>(features: &'a Features, kind: &str) -> Option<&'a Vec<Snippet>> {
    match kind {
        "class" => Some(&features.classes),
        "prefix" => Some(&features.prefixes),
        "feature" => Some(&features.features),
        _ => None,
    }
}

/// `entry` without what only its file has: its place there and the data kept for it.
fn of_any_file(entry: &Snippet) -> Snippet {
    Snippet { file_name: None, extra: Default::default(), ..entry.clone() }
}

fn feature_entries(font: &Font) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    for kind in FEATURE_LISTS {
        for (key, entry) in keyed(feature_list(&font.features, kind).map_or(&[], Vec::as_slice), |e| e.name.as_str()) {
            out.push((format!("{kind}:{key}"), format!("{kind} {key}"), to_json(&of_any_file(entry))?));
        }
    }
    Ok(out)
}

/// `font` as [`Font::as_file`] gives it, so that places on the axes are lists.
fn instance_entries(font: &Font) -> Result<Vec<Entry>> {
    let plain = |i: &Instance| to_json(&Instance { id: None, ..i.clone() });
    keyed(&font.instances, |i| i.name.as_str()).map(|(key, i)| Ok((key.clone(), key, plain(i)?))).collect()
}

fn master_entries(font: &Font) -> Vec<Entry> {
    let place = |m: &Master| -> Map<String, Value> { font.axes.with(&m.location).map(|(axis, v)| (axis.tag.to_string(), json!(v))).collect() };
    keyed(&font.masters, |m| m.name.as_str()).map(|(key, m)| (key.clone(), key, json!({ "location": place(m) }))).collect()
}

fn kern_key(first: &str, second: &str) -> String {
    if first.contains(' ') { format!("{first}\t{second}") } else { format!("{first} {second}") }
}

/// The two sides of a kerning row key made by [`kern_key`].
fn split_kern_key(key: &str) -> Option<(&str, &str)> {
    key.split_once('\t').or_else(|| key.split_once(' ')).filter(|(a, b)| !a.is_empty() && !b.is_empty())
}

fn kern_entries(font: &Font, master: &str) -> Vec<Entry> {
    let Some(m) = font.kerning.ltr.0.iter().find(|k| k.master == master) else { return Vec::new() };
    m.firsts
        .iter()
        .flat_map(|f| f.seconds.iter().map(move |(second, v)| (kern_key(&f.first, second), format!("{} {second}", f.first), json!(v))))
        .collect()
}

/// The rows collected so far, up to [`MAX_DIFF_ROWS`].
#[derive(Default)]
struct Rows {
    rows: Vec<Value>,
    truncated: bool,
}

impl Rows {
    /// False once the limit is reached.
    fn push(&mut self, row: Value) -> bool {
        if self.rows.len() >= MAX_DIFF_ROWS {
            self.truncated = true;
            return false;
        }
        self.rows.push(row);
        true
    }
}

/// A kerning row with its `first` and `second` sides as fields of their own; other rows as they are.
fn with_sides(category: Category, mut row: Value) -> Value {
    if matches!(category, Category::Kerning) {
        let sides = row.get("key").and_then(Value::as_str).and_then(split_kern_key).map(|(a, b)| (a.to_string(), b.to_string()));
        if let (Some((first, second)), Some(obj)) = (sides, row.as_object_mut()) {
            obj.insert("first".into(), json!(first));
            obj.insert("second".into(), json!(second));
        }
    }
    row
}

/// Rows for the keys whose values differ: the left side's keys in its order, then the keys only
/// the right side has. A key repeated on one side counts once, with its first value.
fn diff_entries(category: Category, left: Vec<Entry>, right: Vec<Entry>, rows: &mut Rows) {
    let mut right_map: HashMap<&str, (&str, &Value)> = HashMap::with_capacity(right.len());
    for (k, label, v) in &right {
        right_map.entry(k.as_str()).or_insert((label.as_str(), v));
    }
    let mut seen: HashSet<&str> = HashSet::with_capacity(left.len());
    for (k, label, v) in &left {
        if !seen.insert(k.as_str()) {
            continue;
        }
        let other = right_map.get(k.as_str()).map(|(_, v)| *v);
        if other != Some(v) {
            let row = with_sides(category, json!({ "category": category.name(), "key": k, "label": label, "left": v, "right": other }));
            if !rows.push(row) {
                return;
            }
        }
    }
    for (k, label, v) in &right {
        if !seen.insert(k.as_str()) {
            continue;
        }
        let row = with_sides(category, json!({ "category": category.name(), "key": k, "label": label, "left": Value::Null, "right": v }));
        if !rows.push(row) {
            return;
        }
    }
}

/// The non-master layers of `g` that belong to `master` and have special attributes
/// (intermediate location, alternate ranges, colour, smart pole).
fn special_layers<'a>(g: &'a Glyph, master: &'a str) -> impl Iterator<Item = &'a Layer> + 'a {
    g.layers.iter().filter(move |l| l.master == master && !l.is_master_layer() && !l.info.attrs.is_empty())
}

/// The special layers of `master` as their attributes, sorted: what Compare Fonts compares.
fn special_layer_list(g: &Glyph, master: &str) -> Vec<Value> {
    let mut list: Vec<Value> = special_layers(g, master).map(|l| serde_json::to_value(&l.info.attrs).unwrap_or(Value::Null)).collect();
    list.sort_by_cached_key(Value::to_string);
    list
}

/// Whether the receiving layers `have` are copies of `giving`: the same apart from their ids and master.
fn are_copies(have: &[&Layer], giving: &[&Layer]) -> bool {
    have.len() == giving.len()
        && have.iter().zip(giving).all(|(a, b)| {
            let mut copy = (*b).clone();
            copy.id.clone_from(&a.id);
            copy.master.clone_from(&a.master);
            copy == **a
        })
}

fn glyph_summary(g: &Glyph, l: &Layer) -> Value {
    let mut paths = 0usize;
    let mut nodes = 0usize;
    let mut components = Vec::new();
    for shape in &l.shapes {
        match shape {
            Shape::Path(p) => {
                paths += 1;
                nodes += p.nodes.len();
            }
            Shape::Component(c) => components.push(c.glyph.as_str()),
            _ => {}
        }
    }
    let anchors: Vec<Value> = l.anchors.iter().map(|a| json!({ "name": a.name, "x": a.x, "y": a.y })).collect();
    let unicodes: Vec<String> = g.unicodes.iter().map(|u| format!("{u:04X}")).collect();
    json!({
        "width": l.width,
        "paths": paths,
        "nodes": nodes,
        "components": components,
        "anchors": anchors,
        "unicodes": unicodes,
        "category": g.info.category,
        "subCategory": g.info.sub_category,
        "export": g.export,
        "metricsKeys": serde_json::to_value(&g.info.metrics_keys).unwrap_or(Value::Null),
        "layerMetricsKeys": serde_json::to_value(&l.info.metrics_keys).unwrap_or(Value::Null),
        "guides": l.info.guides.len(),
        "specialLayers": special_layer_list(g, &l.master),
    })
}

fn same_anchors(a: &Layer, b: &Layer) -> bool {
    a.anchors.len() == b.anchors.len() && a.anchors.iter().zip(&b.anchors).all(|(x, y)| x.name == y.name && x.x == y.x && x.y == y.y)
}

/// What differs between two glyphs' master layers, in the order the row lists them.
fn glyph_differences(ga: &Glyph, a: &Layer, gb: &Glyph, b: &Layer) -> Vec<&'static str> {
    let checks = [
        ("width", a.width != b.width),
        ("shapes", a.shapes != b.shapes),
        ("anchors", !same_anchors(a, b)),
        ("unicodes", ga.unicodes != gb.unicodes),
        ("category", ga.info.category != gb.info.category || ga.info.sub_category != gb.info.sub_category),
        ("export", ga.export != gb.export),
        ("metricsKeys", ga.info.metrics_keys != gb.info.metrics_keys || a.info.metrics_keys != b.info.metrics_keys),
        ("guides", a.info.guides != b.info.guides),
        ("specialLayers", special_layer_list(ga, &a.master) != special_layer_list(gb, &b.master)),
    ];
    checks.into_iter().filter_map(|(name, differs)| differs.then_some(name)).collect()
}

fn diff_glyphs(left: &Font, lm: &str, right: &Font, rm: &str, rows: &mut Rows) {
    let row = |name: &str, l: Option<(&Glyph, &Layer)>, r: Option<(&Glyph, &Layer)>| -> Option<Value> {
        let differences: Vec<&str> = match (l, r) {
            (None, None) => return None,
            (Some((ga, a)), Some((gb, b))) => {
                let d = glyph_differences(ga, a, gb, b);
                if d.is_empty() {
                    return None;
                }
                d
            }
            _ => vec!["missing"],
        };
        Some(json!({
            "category": Category::Glyph.name(),
            "key": name,
            "label": name,
            "left": l.map_or(Value::Null, |(g, l)| glyph_summary(g, l)),
            "right": r.map_or(Value::Null, |(g, l)| glyph_summary(g, l)),
            "differences": differences,
        }))
    };
    for g in left.glyphs.iter() {
        let l = g.layer(lm).map(|l| (&**g, l));
        let r = right.glyph(&g.name).and_then(|rg| rg.layer(rm).map(|l| (&**rg, l)));
        if let Some(v) = row(&g.name, l, r)
            && !rows.push(v)
        {
            return;
        }
    }
    for g in right.glyphs.iter().filter(|g| left.glyph(&g.name).is_none()) {
        if let Some(v) = row(&g.name, None, g.layer(rm).map(|l| (&**g, l)))
            && !rows.push(v)
        {
            return;
        }
    }
}

// ---------- compareFonts.diff ----------

fn diff(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("compareFonts.diff", p)?;
    let left = side(s, &p, "left")?;
    let right = side(s, &p, "right")?;
    let categories: Vec<Category> = match p.opt_strings("categories")? {
        None => Category::ALL.to_vec(),
        Some(names) => {
            let mut want = Vec::new();
            for n in names {
                let c = Category::parse(n).ok_or_else(|| {
                    p.bad(format!("unknown category `{n}`: use fontInfo, masterMetrics, master, instance, glyph, kerningGroup, kerning or feature"))
                })?;
                if !want.contains(&c) {
                    want.push(c);
                }
            }
            // Always in the window's order.
            Category::ALL.into_iter().filter(|c| want.contains(c)).collect()
        }
    };
    let (mut lf, mut rf) = (font_at(s, left.index)?, font_at(s, right.index)?);
    super::paste_scale::comparable_masks(&mut lf, &mut rf);
    // The places of layers are compared as lists, in the order of the axes of each.
    let (lf, rf) = (lf.as_file(), rf.as_file());
    let mut rows = Rows::default();
    for c in categories {
        if rows.truncated {
            break;
        }
        match c {
            Category::FontInfo => diff_entries(c, font_info_entries(&lf)?, font_info_entries(&rf)?, &mut rows),
            Category::MasterMetrics => {
                diff_entries(c, master_metric_entries(&lf, &left.master)?, master_metric_entries(&rf, &right.master)?, &mut rows)
            }
            Category::Glyph => diff_glyphs(&lf, &left.master, &rf, &right.master, &mut rows),
            Category::KerningGroup => diff_entries(c, group_entries(&lf), group_entries(&rf), &mut rows),
            Category::Feature => diff_entries(c, feature_entries(&lf)?, feature_entries(&rf)?, &mut rows),
            Category::Instance => diff_entries(c, instance_entries(&lf)?, instance_entries(&rf)?, &mut rows),
            Category::Master => diff_entries(c, master_entries(&lf), master_entries(&rf), &mut rows),
            Category::Kerning => diff_entries(c, kern_entries(&lf, &left.master), kern_entries(&rf, &right.master), &mut rows),
        }
    }
    Ok(json!({
        "left": side_json(s, &left),
        "right": side_json(s, &right),
        "rows": rows.rows,
        "truncated": rows.truncated,
    }))
}

// ---------- Taking over from a side ----------

fn use_left(s: &mut Session, p: &Value) -> Result<Value> {
    use_side(s, p, "compareFonts.useLeft", true)
}

fn use_right(s: &mut Session, p: &Value) -> Result<Value> {
    use_side(s, p, "compareFonts.useRight", false)
}

fn use_side(s: &mut Session, p: &Value, command: &'static str, from_left: bool) -> Result<Value> {
    let p = Params::new(command, p)?;
    let (from_key, to_key) = if from_left { ("left", "right") } else { ("right", "left") };
    let parts = Parts::read(&p)?;
    let from = giving(s, &p, from_key)?;
    let to = side(s, &p, to_key)?;
    let rows = match (p.opt_object("row")?, p.opt_array("rows")?) {
        (Some(row), None) => vec![Row::read(&p, "row", row)?],
        (None, Some(rows)) => {
            if rows.is_empty() || rows.len() > MAX_DIFF_ROWS {
                return Err(p.bad(format!("`rows` must have 1 to {MAX_DIFF_ROWS} rows")));
            }
            let read = |(i, row): (usize, &Value)| {
                let what = format!("rows[{i}]");
                Row::read(&p, &what, row.as_object().ok_or_else(|| p.bad(format!("`{what}` must be an object")))?)
            };
            rows.iter().enumerate().map(read).collect::<Result<Vec<_>>>()?
        }
        _ => return Err(p.bad("give `row`: {category, key}, or `rows`: a list of them")),
    };
    let one = p.get("row").is_some();
    let any_glyph = rows.iter().any(|row| row.category == Category::Glyph);
    let mut source = from.font;
    if any_glyph {
        let receiving = font_at(s, to.index)?;
        if super::paste_scale::mask_version(&source) != super::paste_scale::mask_version(&receiving) {
            super::paste_scale::keep_masks(Arc::make_mut(&mut source), &receiving);
        }
        let numbered = source.with_ids_of(&[&receiving]);
        if let Cow::Owned(numbered) = numbered {
            source = Arc::new(numbered);
        }
    }
    let mut unfiled = Vec::new();
    if any_glyph {
        let into = s.documents().get(to.index).ok_or(EngineError::NoDocument)?;
        if let Some(mut keyed) = crate::image_carry::keyed(&source) {
            if !glyphcraft_model::is_ufo_family(into.font.source.format)
                && crate::image_carry::settle_on_disk(&mut keyed, from.images.path.as_deref()) > 0
            {
                unfiled = rows.iter().filter(|row| row.category == Category::Glyph && lacks_file(&keyed, &from.master, &row.key)).collect();
            }
            source = Arc::new(keyed);
        }
        crate::assets::carry_image_paths(Arc::make_mut(&mut source), &from.images, &ImageBase::of(into));
        if let Some(apart) = source.scans_apart(&into.font, None) {
            source = Arc::new(apart);
        }
    }
    let before = s.documents().get(to.index).map(|d| d.revision);
    let taken_from = from.path.as_deref().and_then(Path::file_stem).map_or_else(|| "Other Font".into(), |name| name.to_string_lossy());
    let label = format!("Take from {taken_from}");
    let names = (from_key, to_key);
    let (mut warnings, skipped) = edit_document(s, to.index, &label, |font, told| {
        let copy = Transfer { p: &p, source: &source, from: &from.master, to: &to.master, names, parts };
        let (mut warnings, mut skipped) = (Vec::new(), Vec::new());
        crate::work::plan(rows.len());
        for row in &rows {
            // What a row that fails has changed is taken back with the others kept. The rows of the other categories fail before they change anything.
            let may_stop_halfway = !matches!(row.category, Category::Kerning | Category::KerningGroup | Category::Feature);
            let before = (!one && may_stop_halfway).then(|| font.clone());
            match copy.row(font, told, row) {
                Ok(told) => warnings.extend(told),
                Err(e) if one => return Err(e),
                Err(e) => {
                    if let Some(before) = before {
                        *font = before;
                    }
                    let reason = match e {
                        EngineError::BadParams { message, .. } => message,
                        e => e.to_string(),
                    };
                    skipped.push(json!({ "category": row.category.name(), "key": row.key, "reason": reason }));
                }
            }
            crate::work::advance(1, &row.key);
        }
        if any_glyph {
            font.take_scans(&source.scans);
            warnings.extend(crate::image_carry::settle(font, &source.files));
        }
        Ok((warnings, skipped))
    })?;
    warnings.extend(unfiled.iter().map(|row| {
        format!(
            "the image of `{}` names no file here: its font is a compressed or unsaved UFO; save that as a .ufo folder or a .designspace first",
            row.key
        )
    }));
    let changed = s.documents().get(to.index).map(|d| d.revision) != before;
    let mut out = json!({ "changed": changed, "document": to.index, "master": to.master });
    if let Some(out) = out.as_object_mut() {
        match rows.first() {
            Some(row) if one => {
                out.insert("category".into(), json!(row.category.name()));
                out.insert("key".into(), json!(row.key));
            }
            _ => {
                out.insert("written".into(), json!(rows.len().saturating_sub(skipped.len())));
                out.insert("skipped".into(), json!(skipped));
            }
        }
    }
    Ok(with_warnings(out, warnings))
}

/// Whether an image among the drawings of `master` of the glyph `name` names no file.
fn lacks_file(font: &Font, master: &str, name: &str) -> bool {
    let layers = font.glyph(name).into_iter().flat_map(|g| &g.layers).filter(|l| l.master == master);
    layers.flat_map(crate::assets::images_of).any(|image| image.path.is_none())
}

/// A row of `compareFonts.diff` to write.
struct Row {
    category: Category,
    key: String,
    /// A kerning row's sides: its `first` and `second` fields, else the key read back.
    sides: Option<(String, String)>,
}

impl Row {
    /// `what` is the row's name in a message.
    fn read(p: &Params, what: &str, row: &Map<String, Value>) -> Result<Row> {
        let category =
            row.get("category").and_then(Value::as_str).and_then(Category::parse).ok_or_else(|| {
                p.bad(format!("`{what}.category` must be fontInfo, masterMetrics, instance, glyph, kerningGroup, kerning or feature"))
            })?;
        let key = row.get("key").and_then(Value::as_str).ok_or_else(|| p.bad(format!("`{what}.key` must be a string")))?;
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            return Err(p.bad(format!("`{what}.key` must have 1 to {MAX_KEY_BYTES} bytes")));
        }
        let sides = match (row.get("first").and_then(Value::as_str), row.get("second").and_then(Value::as_str)) {
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() && a.len() <= MAX_KEY_BYTES && b.len() <= MAX_KEY_BYTES => {
                Some((a.to_string(), b.to_string()))
            }
            _ => None,
        };
        Ok(Row { category, key: key.to_string(), sides })
    }
}

/// One Use Left or Use Right: copies a row's value from `source`'s master `from` into the
/// receiving font's master `to`.
struct Transfer<'a> {
    p: &'a Params<'a>,
    source: &'a Font,
    from: &'a str,
    to: &'a str,
    /// The names of the giving and the receiving side, for messages.
    names: (&'static str, &'static str),
    /// What a glyph row takes; `None`: the whole glyph.
    parts: Option<Parts>,
}

/// The kinds of difference a glyph row takes, where not all of them.
#[derive(Clone, Copy, Debug, Default)]
struct Parts {
    outline: bool,
    width: bool,
    sidebearings: bool,
    components: bool,
    anchors: bool,
}

impl Parts {
    /// The parameter `kinds`. Kerning groups are rows of their own, so `groups` picks nothing of a glyph row.
    fn read(p: &Params) -> Result<Option<Parts>> {
        let Some(kinds) = p.opt_strings("kinds")? else { return Ok(None) };
        let mut parts = Parts::default();
        let mut groups = false;
        for kind in &kinds {
            match *kind {
                "outline" => parts.outline = true,
                "width" => parts.width = true,
                "sidebearings" => parts.sidebearings = true,
                "components" => parts.components = true,
                "anchors" => parts.anchors = true,
                "groups" => groups = true,
                other => return Err(p.bad(format!("`kinds` has no `{other}`: give outline, width, sidebearings, components, anchors or groups"))),
            }
        }
        let all = parts.outline && parts.width && parts.sidebearings && parts.components && parts.anchors && groups;
        Ok((!all).then_some(parts))
    }
}

impl Transfer<'_> {
    /// Writes one row and returns what to tell about it.
    fn row(&self, font: &mut Font, told: &mut Told, row: &Row) -> Result<Vec<String>> {
        let key = row.key.as_str();
        let locked = || match font.glyph(key) {
            Some(g) if g.info.locked => Err(self.p.bad(format!("the glyph `{key}` is locked"))),
            _ => Ok(()),
        };
        match row.category {
            Category::FontInfo => {
                let field = key.split_once(':').map_or(key, |(_, name)| name);
                let links = is_name(field).then(|| StyleLinks::of(font));
                self.font_info(font, key)?;
                Ok(links.map(|links| links.follow(font, &[])).unwrap_or_default())
            }
            Category::MasterMetrics => self.master_metric(font, key).map(|()| Vec::new()),
            Category::Glyph => {
                locked()?;
                let warnings = self.glyph(font, key)?;
                // The special layers come whole. A copy of one can have the id of the copy it replaces.
                if let Some(glyph) = font.glyph(key) {
                    special_layers(glyph, self.to).for_each(|layer| told.done.put_back(key, &layer.id));
                }
                Ok(warnings)
            }
            Category::Kerning => self.kerning(font, key, row.sides.clone()).map(|()| Vec::new()),
            Category::KerningGroup => {
                locked()?;
                self.groups(font, key).map(|()| Vec::new())
            }
            Category::Feature => self.feature(font, key).map(|()| Vec::new()),
            Category::Instance => {
                let links = StyleLinks::of(font);
                self.instance(font, key)?;
                Ok(links.follow(font, &[]))
            }
            Category::Master => Err(self.p.bad("a master isn't copied from one font to another: add it in Font Info, then take over its glyphs")),
        }
    }

    fn groups(&self, font: &mut Font, name: &str) -> Result<()> {
        let groups = self.source.glyph(name).map(|g| g.kern_groups.clone()).unwrap_or_default();
        if font.glyph(name).is_none() {
            return Err(self.p.bad(format!("the {} font has no glyph `{name}`: take over the glyph first", self.names.1)));
        }
        font.glyph_mut(name)?.kern_groups = groups;
        Ok(())
    }

    fn feature(&self, font: &mut Font, key: &str) -> Result<()> {
        let missing = || self.p.bad(format!("the {} font has no `{key}`; Use copies values, it does not delete feature code", self.names.0));
        let (kind, name) = key.split_once(':').ok_or_else(missing)?;
        let list = feature_list(&self.source.features, kind).ok_or_else(missing)?;
        let entry = place_of(list, |e| e.name.as_str(), name).and_then(|i| list.get(i)).ok_or_else(missing)?;
        let features = Arc::make_mut(&mut font.features);
        let place = feature_list(features, kind).and_then(|list| place_of(list, |e| e.name.as_str(), name));
        let into = match kind {
            "class" => &mut features.classes,
            "prefix" => &mut features.prefixes,
            _ => &mut features.features,
        };
        let new = of_any_file(entry);
        match place.and_then(|i| into.get_mut(i)) {
            Some(old) => *old = Snippet { file_name: old.file_name.take(), extra: std::mem::take(&mut old.extra), ..new },
            None => into.push(new),
        }
        Ok(())
    }

    fn instance(&self, font: &mut Font, key: &str) -> Result<()> {
        let (giver, receiver) = self.names;
        let given = place_of(&self.source.instances, |i| i.name.as_str(), key).and_then(|i| self.source.instances.get(i));
        let given =
            given.ok_or_else(|| self.p.bad(format!("the {giver} font has no instance `{key}`; Use copies values, it does not delete instances")))?;
        if !self.source.axes.iter().map(|a| &a.tag).eq(font.axes.iter().map(|a| &a.tag)) {
            return Err(self.p.bad(format!("the {receiver} font has other axes than the {giver} one")));
        }
        let place: Vec<f64> = self.source.axes.with(&given.location).map(|(_, v)| *v).collect();
        let location = font.axes.at(place);
        let at = place_of(&font.instances, |i| i.name.as_str(), key);
        let instances = Arc::make_mut(&mut font.instances);
        match at.and_then(|i| instances.get_mut(i)) {
            Some(old) => *old = Instance { style_id: old.style_id, id: old.id.take(), location, ..given.clone() },
            None => instances.push(Instance { style_id: Default::default(), id: None, location, ..given.clone() }),
        }
        Ok(())
    }

    fn font_info(&self, font: &mut Font, key: &str) -> Result<()> {
        let src = self.source;
        match key {
            "familyName" => font.family_name.clone_from(&src.family_name),
            "unitsPerEm" => font.units_per_em = src.units_per_em,
            "versionMajor" => font.version_major = src.version_major,
            "versionMinor" => font.version_minor = src.version_minor,
            "date" => Arc::make_mut(&mut font.info).date.clone_from(&src.info.date),
            _ => {
                if let Some(name) = key.strip_prefix("property:") {
                    let props = &mut Arc::make_mut(&mut font.info).properties.0;
                    match src.info.properties.get(name) {
                        Some(prop) => match props.iter_mut().find(|q| q.key == name) {
                            Some(slot) => *slot = prop.clone(),
                            None => props.push(prop.clone()),
                        },
                        None => props.retain(|q| q.key != name),
                    }
                } else if let Some(name) = key.strip_prefix("parameter:") {
                    let given: Vec<Param> = src.info.params.0.iter().filter(|q| q.name == name).cloned().collect();
                    let list = &mut Arc::make_mut(&mut font.info).params.0;
                    // The first entry's place; nothing named `name` comes before it.
                    let at = list.iter().position(|q| q.name == name).unwrap_or(list.len());
                    list.retain(|q| q.name != name);
                    let at = at.min(list.len());
                    list.splice(at..at, given);
                } else {
                    return Err(self.p.bad(format!("`{key}` is not a font info row")));
                }
            }
        }
        Ok(())
    }

    fn master_metric(&self, font: &mut Font, key: &str) -> Result<()> {
        let src = self.source;
        let sm = src.master(self.from)?;
        let (giver, _) = self.names;
        let missing = || self.p.bad(format!("the {giver} font has no `{key}`; there is no value to copy"));
        if key.starts_with("metric:") {
            let def = src.metrics.iter().find(|d| metric_key(d) == key).ok_or_else(missing)?;
            let value = sm.metric_values.on(def.id).copied().unwrap_or_default();
            if !font.metrics.iter().any(|d| metric_key(d) == key) {
                font.metrics.edit().push(MetricDef { id: MetricId::default(), ..def.clone() });
            }
            let defs = font.metrics.clone();
            let id = defs.iter().find(|d| metric_key(d) == key).ok_or_else(missing)?.id;
            self.receiving_master(font)?.metric_values.put(&defs, id, value);
        } else if key.starts_with("stem:") {
            let named = |font: &Font| font.stems.iter().enumerate().find(|(i, d)| stem_key(&d.name, *i) == key).map(|(_, d)| d.clone());
            let def = named(src).ok_or_else(missing)?;
            let value = sm.stem_values.on(def.id).copied().unwrap_or(0.0);
            if named(font).is_none() {
                if def.name.is_empty() {
                    return Err(self.p.bad(format!("the receiving font has no `{key}`; an unnamed stem is not added")));
                }
                font.stems.edit().push(StemDef { id: StemId::default(), ..def });
            }
            let id = named(font).ok_or_else(missing)?.id;
            let defs = font.stems.clone();
            self.receiving_master(font)?.stem_values.put(&defs, id, value);
        } else if let Some(name) = key.strip_prefix("number:") {
            let def = src.numbers.iter().find(|d| d.name == name).ok_or_else(missing)?;
            let value = sm.number_values.on(def.id).copied().unwrap_or(0.0);
            if !font.numbers.iter().any(|d| d.name == name) {
                font.numbers.edit().push(NumberDef { id: NumberId::default(), ..def.clone() });
            }
            let defs = font.numbers.clone();
            let id = defs.iter().find(|d| d.name == name).ok_or_else(missing)?.id;
            self.receiving_master(font)?.number_values.put(&defs, id, value);
        } else {
            return Err(self.p.bad(format!("`{key}` is not a master metrics row")));
        }
        Ok(())
    }

    fn receiving_master<'f>(&self, font: &'f mut Font) -> Result<&'f mut glyphcraft_model::Master> {
        let to = self.to;
        Arc::make_mut(&mut font.masters).iter_mut().find(|m| m.id == to).ok_or_else(|| self.p.bad(format!("the receiving font has no master `{to}`")))
    }

    /// → what to tell the user about its code points and special layers.
    fn glyph(&self, font: &mut Font, name: &str) -> Result<Vec<String>> {
        let (giver, _) = self.names;
        let src_glyph = self
            .source
            .glyph(name)
            .ok_or_else(|| self.p.bad(format!("the {giver} font has no glyph `{name}`; Use copies values, it does not delete glyphs")))?;
        let layer = src_glyph.layer(self.from).ok_or_else(|| self.p.bad(format!("glyph `{name}` has no layer for the {giver} master")))?;
        let to = self.to;
        // A glyph or a layer the receiving font lacks comes whole.
        let had = font.glyph(name).is_some_and(|g| g.layer(to).is_some());
        if font.glyph(name).is_none() {
            add_glyph_like(font, src_glyph, layer.width)?;
        }
        let mut g = font.glyph_mut(name)?;
        if g.layer(to).is_none() {
            g.layers.push(Layer::new(to, layer.width));
        }
        if let Some(parts) = self.parts.filter(|_| had) {
            drop(g);
            self.take_parts(font, src_glyph, layer, name, parts)?;
            return Ok(Vec::new());
        }
        let target = g.layer_mut(to).ok_or_else(|| EngineError::Internal(format!("glyph `{name}` lost its new layer")))?;
        target.width = layer.width;
        target.shapes.clone_from(&layer.shapes);
        target.anchors.clone_from(&layer.anchors);
        if target.info.metrics_keys != layer.info.metrics_keys {
            target.info.metrics_keys.clone_from(&layer.info.metrics_keys);
        }
        // Also where they are the same: the links of the others name nodes of the drawing that comes with them.
        if !(target.info.guides.is_empty() && layer.info.guides.is_empty()) {
            target.info.guides.clone_from(&layer.info.guides);
        }
        if g.export != src_glyph.export {
            g.export = src_glyph.export;
        }
        if g.info.category != src_glyph.info.category || g.info.sub_category != src_glyph.info.sub_category {
            g.info.category.clone_from(&src_glyph.info.category);
            g.info.sub_category.clone_from(&src_glyph.info.sub_category);
        }
        if g.info.metrics_keys != src_glyph.info.metrics_keys {
            g.info.metrics_keys.clone_from(&src_glyph.info.metrics_keys);
        }
        drop(g);
        let codes = self.unicodes(font, src_glyph, name)?;
        Ok(codes.into_iter().chain(self.special_layers(font, src_glyph, name)?).collect())
    }

    /// Writes the `parts` of the giving layer into the receiving one, which keeps everything else.
    fn take_parts(&self, font: &mut Font, src_glyph: &Glyph, source: &Layer, name: &str, parts: Parts) -> Result<()> {
        let to = self.to;
        let lost = || EngineError::Internal(format!("glyph `{name}` lost its layer"));
        if parts.outline || parts.components {
            let mut g = font.glyph_mut(name)?;
            let target = g.layer_mut(to).ok_or_else(lost)?;
            let taken = |shape: &Shape| if matches!(shape, Shape::Component(_)) { parts.components } else { parts.outline };
            if parts.outline && parts.components {
                target.shapes.clone_from(&source.shapes);
            } else if !source.shapes.iter().filter(|s| taken(s)).eq(target.shapes.iter().filter(|s| taken(s))) {
                // Shapes of two drawings in one layer: their ids are given anew, so that no two are one.
                let mut given = source.clone();
                given.forget_ids();
                let mut shapes: Vec<Shape> = target.shapes.iter().filter(|s| !taken(s)).cloned().collect();
                let came = given.shapes.into_iter().filter(|s| taken(s));
                // Paths come before components.
                if parts.outline {
                    shapes.splice(0..0, came);
                } else {
                    shapes.extend(came);
                }
                target.shapes = shapes;
            }
        }
        if parts.anchors {
            let mut g = font.glyph_mut(name)?;
            g.layer_mut(to).ok_or_else(lost)?.anchors.clone_from(&source.anchors);
        }
        let bounds = |font: &Font, glyph: &Glyph, layer: &Layer| {
            use glyphcraft_geom::Shape as _;
            let path = font.layer_outline_of(glyph, layer).ok()?;
            (!path.elements().is_empty()).then(|| path.bounding_box())
        };
        // The left and right space of the giving drawing, and the receiving drawing as it is now.
        let sides = if parts.sidebearings {
            let now = font.glyph(name).and_then(|g| Some(bounds(font, g, g.layer(to)?)?));
            bounds(self.source, src_glyph, source).map(|b| (b.x0, source.width - b.x1)).zip(now)
        } else {
            None
        };
        let mut g = font.glyph_mut(name)?;
        let mut moved = 0.0;
        {
            let target = g.layer_mut(to).ok_or_else(lost)?;
            if let Some(((left, right), ink)) = sides {
                moved = left - ink.x0;
                if moved != 0.0 {
                    shift_layer(target, moved).map_err(|why| self.p.bad(format!("glyph `{name}`: {why}")))?;
                }
                target.width = if parts.width { source.width } else { left + ink.width() + right };
            } else if parts.width {
                target.width = source.width;
            }
        }
        move_color_layers(&mut g, to, moved, false).map_err(|why| self.p.bad(format!("glyph `{name}`: {why}")))
    }

    /// Gives glyph `name` the giving glyph's code points, leaving out those another glyph of
    /// `font` maps.
    fn unicodes(&self, font: &mut Font, src_glyph: &Glyph, name: &str) -> Result<Option<String>> {
        let used: HashSet<u32> = font.glyphs.iter().filter(|g| g.name != name).flat_map(|g| g.unicodes.iter().copied()).collect();
        let unicodes: Vec<u32> = src_glyph.unicodes.iter().copied().filter(|u| !used.contains(u)).collect();
        if font.glyph(name).is_some_and(|g| g.unicodes != unicodes) {
            font.glyph_mut(name)?.unicodes = unicodes;
        }
        let taken: Vec<String> = src_glyph.unicodes.iter().filter(|u| used.contains(u)).map(|u| format!("U+{u:04X}")).collect();
        Ok((!taken.is_empty()).then(|| format!("`{name}` came without {}: another glyph has it", taken.join(", "))))
    }

    /// Replaces the receiving master's special layers of glyph `name` by copies of the giving
    /// master's, with new ids. Layers tied to axis locations need both fonts to have the same axes; one
    /// that would stand where another source of the glyph does is left out of interpolation, and the
    /// warning about it returned.
    fn special_layers(&self, font: &mut Font, src_glyph: &Glyph, name: &str) -> Result<Option<String>> {
        let (from, to) = (self.from, self.to);
        let giving: Vec<&Layer> = special_layers(src_glyph, from).collect();
        let Some(g) = font.glyph(name) else { return Ok(None) };
        // The poles of a smart glyph's layers name its properties.
        let named = |property: &str| giving.iter().any(|l| l.info.attrs.smart_poles.iter().any(|pole| pole.property == property));
        let lacking: Vec<_> =
            src_glyph.info.parts.iter().filter(|p| named(&p.name) && !g.info.parts.iter().any(|have| have.name == p.name)).cloned().collect();
        if are_copies(&special_layers(g, to).collect::<Vec<_>>(), &giving) {
            if !lacking.is_empty() {
                font.glyph_mut(name)?.info.parts.extend(lacking);
            }
            return Ok(None);
        }
        let located = |l: &Layer| !l.info.attrs.coordinates.is_empty() || !l.info.attrs.axis_rules.is_empty();
        let tags = |f: &Font| f.axes.iter().map(|a| a.tag.clone()).collect::<Vec<_>>();
        if giving.iter().any(|l| located(l)) && tags(self.source) != tags(font) {
            let (giver, _) = self.names;
            return Err(self.p.bad(format!(
                "glyph `{name}` has intermediate or alternate layers, and the {giver} font's axes differ from the receiving font's; they cannot be copied"
            )));
        }
        let mut next = Glyph::clone(g);
        next.layers.retain(|l| !(l.master == to && !l.is_master_layer() && !l.info.attrs.is_empty()));
        for src in giving {
            let taken = |id: &str| next.layers.iter().any(|l| l.id == id);
            let id = super::layers::new_layer_id(&format!("{name}|{to}|{}", src.id), taken)
                .ok_or_else(|| self.p.bad(format!("could not find a free layer id in glyph `{name}`")))?;
            let mut copy = src.clone();
            copy.forget_ids();
            copy.id = id;
            copy.master = to.to_string();
            next.layers.push(copy);
        }
        // The master's other layers state no place, so its intermediate ones are the copies.
        let crowded = leave_out_crowded(&Places::of(font), &mut next.layers, |l| l.master == to);
        let warning = if crowded { left_out(&[name.to_string()]) } else { None };
        // Taking the same row again changes nothing.
        let same = are_copies(&special_layers(g, to).collect::<Vec<_>>(), &special_layers(&next, to).collect::<Vec<_>>());
        if same && lacking.is_empty() {
            return Ok(warning);
        }
        if !lacking.is_empty() {
            next.info.parts.extend(lacking);
        }
        *font.glyph_mut(name)? = next;
        Ok(warning)
    }

    fn kerning(&self, font: &mut Font, key: &str, sides: Option<(String, String)>) -> Result<()> {
        let (first, second) = match &sides {
            Some((a, b)) => (a.as_str(), b.as_str()),
            None => split_kern_key(key).ok_or_else(|| self.p.bad(format!("`{key}` is not a kerning row: give `<first> <second>`")))?,
        };
        let value = self.source.kerning.ltr.get(self.from, first, second);
        let table = &mut Arc::make_mut(&mut font.kerning).ltr;
        match value {
            Some(v) => table.set(self.to, first, second, v),
            None => {
                table.remove(self.to, first, second);
            }
        }
        Ok(())
    }
}

/// Adds a glyph called like `like` to `font` with an empty layer per master, at the end of the glyph order,
/// with the code points of `like` that no glyph of `font` maps yet.
pub(super) fn add_glyph_like(font: &mut Font, like: &Glyph, width: f64) -> Result<()> {
    let used: HashSet<u32> = font.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
    let unicodes: Vec<u32> = like.unicodes.iter().copied().filter(|u| !used.contains(u)).collect();
    font.add_glyph(&like.name, unicodes, width)?;
    Ok(())
}

// ---------- compareFamily.report ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attribute {
    ComponentNames,
    Anchors,
    LeftKerningGroup,
    RightKerningGroup,
    Glyphs,
    Drawing,
    FontValues,
}

impl Attribute {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "componentNames" => Attribute::ComponentNames,
            "anchors" => Attribute::Anchors,
            "leftKerningGroup" => Attribute::LeftKerningGroup,
            "rightKerningGroup" => Attribute::RightKerningGroup,
            "glyphs" => Attribute::Glyphs,
            "drawing" => Attribute::Drawing,
            "fontValues" => Attribute::FontValues,
            _ => return None,
        })
    }

    /// The cell of a glyph that exists: null when it has no value.
    fn cell(self, g: &Glyph, master: &str) -> Value {
        let layer = g.layer(master);
        let list = |items: Vec<&str>| if items.is_empty() { Value::Null } else { json!(items) };
        let group = |name: &Option<String>| name.as_deref().filter(|n| !n.is_empty()).map_or(Value::Null, |n| json!(n));
        match self {
            // One row per value of the fonts, not per glyph.
            Attribute::FontValues => Value::Null,
            Attribute::ComponentNames => list(
                layer
                    .map(|l| {
                        l.shapes
                            .iter()
                            .filter_map(|s| match s {
                                Shape::Component(c) => Some(c.glyph.as_str()),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            Attribute::Anchors => list(layer.map(|l| l.anchors.iter().map(|a| a.name.as_str()).collect()).unwrap_or_default()),
            Attribute::LeftKerningGroup => group(&g.kern_groups.left),
            Attribute::RightKerningGroup => group(&g.kern_groups.right),
            Attribute::Glyphs => {
                let (width, shapes) = layer.map_or((0.0, 0), |l| (l.width, l.shapes.len()));
                json!({ "width": width, "shapes": shapes })
            }
            Attribute::Drawing => {
                let shapes = layer.map_or(&[][..], |l| &l.shapes);
                let (mut paths, mut nodes, mut components) = (0usize, 0usize, 0usize);
                for shape in shapes {
                    match shape {
                        Shape::Path(path) => {
                            paths += 1;
                            nodes += path.nodes.len();
                        }
                        Shape::Component(_) => components += 1,
                        _ => {}
                    }
                }
                if shapes.is_empty() { Value::Null } else { json!({ "paths": paths, "nodes": nodes, "components": components }) }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    MissingInOne,
    IgnoreIfMissingInOne,
}

/// The space left and right of the outline `layer` draws; `None` without an outline.
fn side_bearings(font: &Font, layer: &Layer) -> Option<(f64, f64)> {
    use glyphcraft_geom::Shape as _;
    let outline = glyphcraft_compile::drawing::layer_outline(font, layer).ok()?;
    let bounds = outline.iter().filter(|p| !p.elements().is_empty()).map(|p| p.bounding_box()).reduce(|a, b| a.union(b))?;
    Some((bounds.x0, layer.width - bounds.x1))
}

/// The values of a font one after the other: key, label and value.
type FontValues = Vec<(String, String, Value)>;

/// The values an export of `master` writes for the font as a whole.
fn font_values(font: &Font, master: &str) -> Result<FontValues> {
    let bare = Font { glyphs: Default::default(), kerning: Default::default(), ..font.clone() };
    let resolved = glyphcraft_compile::drawing::resolve(&bare, &Target::Master(master.to_string()))?;
    let info = glyphcraft_compile::info::derive(&resolved, "", &mut Vec::new());
    let m = &info.metrics;
    let mut out: FontValues = Vec::new();
    let mut add = |key: &str, label: &str, value: Value| out.push((key.to_string(), label.to_string(), value));
    for (id, key, label) in [
        (1, "familyName", "Family name in menus"),
        (2, "styleName", "Style name in menus"),
        (16, "typographicFamilyName", "Typographic family name"),
        (17, "typographicStyleName", "Typographic style name"),
        (4, "fullName", "Full name"),
        (6, "postscriptName", "PostScript name"),
        (5, "versionString", "Version"),
        (0, "copyright", "Copyright"),
    ] {
        add(key, label, json!(info.name(id)));
    }
    add("vendor", "Vendor", json!(info.vendor.to_string().trim()));
    add("unitsPerEm", "Units per em", json!(font.units_per_em));
    for (key, label, value) in [
        ("ascender", "Ascender", m.ascender),
        ("capHeight", "Cap height", m.cap_height),
        ("xHeight", "x-height", m.x_height),
        ("descender", "Descender", m.descender),
        ("typoAscender", "Typo ascender", m.typo_ascender),
        ("typoDescender", "Typo descender", m.typo_descender),
        ("typoLineGap", "Typo line gap", m.typo_line_gap),
        ("winAscent", "Win ascent", m.win_ascent),
        ("winDescent", "Win descent", m.win_descent),
        ("hheaAscender", "hhea ascender", m.hhea_ascender),
        ("hheaDescender", "hhea descender", m.hhea_descender),
        ("hheaLineGap", "hhea line gap", m.hhea_line_gap),
        ("underlinePosition", "Underline position", m.underline_position),
        ("underlineThickness", "Underline thickness", m.underline_thickness),
        ("italicAngle", "Italic angle", info.italic_angle + 0.0),
    ] {
        add(key, label, json!(value));
    }
    add("weightClass", "Weight class", json!(info.weight_class));
    add("widthClass", "Width class", json!(info.width_class));
    add("panose", "PANOSE", json!(info.panose));
    add("embedding", "Embedding", json!(info.fs_type));
    for (tag, languages) in glyphcraft_features::auto::feature_languages(&font.features) {
        add(&format!("feature:{tag}"), &format!("Feature {tag}"), json!(languages));
    }
    Ok(out)
}

/// One row per value that some font has, in the order of the first font, then what each later font adds.
fn value_rows(fonts: &[FontValues]) -> Vec<Value> {
    let by_key: Vec<HashMap<&str, &Value>> = fonts.iter().map(|f| f.iter().map(|(key, _, value)| (key.as_str(), value)).collect()).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut rows = Vec::new();
    for (key, label, _) in fonts.iter().flatten() {
        if !seen.insert(key) {
            continue;
        }
        let cells: Vec<Value> = by_key.iter().map(|f| f.get(key.as_str()).map_or(Value::Null, |v| (*v).clone())).collect();
        if cells.iter().all(Value::is_null) {
            continue;
        }
        let same = cells.windows(2).all(|w| matches!(w, [a, b] if a == b));
        rows.push(json!({ "value": key, "label": label, "cells": cells, "same": same }));
    }
    rows
}

fn report(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("compareFamily.report", p)?;
    let attribute = p.str("attribute")?;
    let attribute = Attribute::parse(attribute).ok_or_else(|| {
        p.bad(format!(
            "unknown attribute `{attribute}`: use componentNames, anchors, leftKerningGroup, rightKerningGroup, glyphs, drawing or fontValues"
        ))
    })?;
    let filter = match p.opt_str("filter")? {
        None | Some("all") => Filter::All,
        Some("missingInOne") => Filter::MissingInOne,
        Some("ignoreIfMissingInOne") => Filter::IgnoreIfMissingInOne,
        Some(other) => return Err(p.bad(format!("unknown filter `{other}`: use all, missingInOne or ignoreIfMissingInOne"))),
    };
    let offset = p.opt_int("offset", 0, i64::from(u32::MAX))?.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let max_limit = i64::try_from(MAX_GLYPHS).unwrap_or(i64::MAX);
    let limit = p.opt_int("limit", 0, max_limit)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(MAX_GLYPHS);
    let indices: Vec<usize> = match super::shared::font_list(&p, "documents")? {
        None => (0..s.documents().len()).collect(),
        Some(list) => {
            if list.len() > MAX_REPORT_DOCUMENTS {
                return Err(p.bad(format!("`documents` has {} entries; at most {MAX_REPORT_DOCUMENTS}", list.len())));
            }
            let mut out = Vec::new();
            for v in list {
                let i = document_index(s, &p, "documents", v)?;
                if !out.contains(&i) {
                    out.push(i);
                }
            }
            out
        }
    };
    let wanted = p.opt_str("master")?;
    let mut columns = Vec::with_capacity(indices.len());
    for &i in &indices {
        let doc = s.documents().get(i).ok_or(EngineError::NoDocument)?;
        let named = wanted.and_then(|name| doc.font.masters.iter().find(|m| m.name == name));
        let master = named.or(doc.font.masters.first()).map(|m| m.id.clone());
        let column = json!({ "document": i, "title": doc.title, "master": master.as_deref() });
        columns.push((doc.font.clone(), master.unwrap_or_default(), column));
    }
    if columns.is_empty() {
        return Err(EngineError::NoDocument);
    }
    if attribute == Attribute::FontValues {
        if filter != Filter::All {
            return Err(p.bad("fontValues has no glyphs to filter: leave `filter` out"));
        }
        let values = columns.iter().map(|(font, master, _)| font_values(font, master)).collect::<Result<Vec<_>>>()?;
        let rows = value_rows(&values);
        let total = rows.len();
        let rows: Vec<Value> = rows.into_iter().skip(offset).take(limit).collect();
        let columns: Vec<Value> = columns.into_iter().map(|(_, _, c)| c).collect();
        return Ok(json!({ "columns": columns, "total": total, "rows": rows }));
    }
    // Glyph names in the first document's order, then the names each later document adds.
    let mut names: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for (font, _, _) in &columns {
        for g in font.glyphs.iter() {
            if seen.insert(g.name.as_str()) {
                names.push(g.name.as_str());
            }
        }
    }
    let mut total = 0usize;
    let mut rows = Vec::new();
    for name in names {
        let mut present = 0usize;
        let mut relevant = false;
        let mut cells: Vec<Value> = columns
            .iter()
            .map(|(font, master, _)| match font.glyph(name) {
                Some(g) => {
                    present += 1;
                    let v = attribute.cell(g, master);
                    relevant |= !v.is_null();
                    v
                }
                None => json!({ "missing": true }),
            })
            .collect();
        let keep = match filter {
            Filter::All => relevant,
            Filter::MissingInOne => present < columns.len(),
            Filter::IgnoreIfMissingInOne => present == columns.len() && relevant,
        };
        if !keep {
            continue;
        }
        total += 1;
        if total > offset && rows.len() < limit {
            if attribute == Attribute::Glyphs {
                for (cell, (font, master, _)) in cells.iter_mut().zip(&columns) {
                    let (Some(cell), Some(layer)) = (cell.as_object_mut(), font.glyph(name).and_then(|g| g.layer(master))) else { continue };
                    let nodes: usize = layer.shapes.iter().map(|s| if let Shape::Path(path) = s { path.nodes.len() } else { 0 }).sum();
                    let (left, right) = side_bearings(font, layer).unzip();
                    cell.insert("nodes".into(), json!(nodes));
                    cell.insert("left".into(), json!(left));
                    cell.insert("right".into(), json!(right));
                }
            }
            if attribute == Attribute::Drawing {
                let drawings: Vec<_> = columns.iter().map(|(font, master, _)| font.glyph(name)?.layer(master).map(|l| &l.shapes)).collect();
                for (cell, drawing) in cells.iter_mut().zip(&drawings) {
                    if let Some(cell) = cell.as_object_mut().filter(|c| !c.contains_key("missing")) {
                        cell.insert("sameAs".into(), json!(drawings.iter().position(|d| d == drawing)));
                    }
                }
            }
            let same = cells.windows(2).all(|w| matches!(w, [a, b] if a == b));
            rows.push(json!({ "glyph": name, "cells": cells, "same": same }));
        }
    }
    let columns: Vec<Value> = columns.into_iter().map(|(_, _, c)| c).collect();
    Ok(json!({ "columns": columns, "total": total, "rows": rows }))
}
