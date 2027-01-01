//! What a save in another format version changes, found by its result: the document is written,
//! read back and compared, and every difference is a line for the person.
//!
//! What another report names already ([`crate::info_losses`], [`crate::convert`]), and what the
//! version only spells otherwise, is made equal before the comparison (the `settle` functions here,
//! in [`crate::v2`] and in [`crate::shape`]). A case missing there gives a line too many, never silence.
//! The comparison leaves out what the reader kept without reading it (`extra`), which
//! [`crate::unread`] names. What it cannot see, because this app reads keys the version does not have, is
//! named from the written file ([`crate::version_keys`]).
//!
//! The glyphs go through in parts of [`PART`], so the work is one write and one read of the document
//! and the memory that of one part.

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_model::{
    Anchor, ColorLabel, Family, Font, Glyph, GlyphTable, Guide, Hint, Image, KernTable, Kerning, LayerAttrs, Master, MetricsKeys, Node, Params,
    Properties, Shape, Transform, UserData, backgrounds::DRAWING_LAYER,
};
use glyphcraft_plist::Value;
use glyphcraft_plist::openstep;
use serde_json::Value as Json;

use crate::names::Name;
use crate::shape_places;
use crate::version_keys::{Stated, without_place};

/// Most glyphs written and read at a time.
const PART: usize = 200;
/// Most objects a line names.
const NAMED: usize = 5;
/// How far a number may be from the one written: the versions spell transforms and colours in ways
/// that round.
const TOLERANCE: f64 = 1e-6;

/// Why [`read_back_losses`] has no lines. The file is not to be written then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoComparison {
    /// `stop` said yes.
    Stopped,
    /// The file could not be opened again, or would lack a glyph: a sentence that names what is in the way.
    Unreadable(String),
}

/// The differences between `font`, in the form of the version it is written in
/// ([`crate::in_written_version`]), and what opening the written file gives, one line per kind.
/// `stop` is asked before each part. A font that cannot be written has no line: its save
/// fails with the reason.
pub fn read_back_losses(font: &Font, stop: &dyn Fn() -> bool) -> Result<Vec<String>, NoComparison> {
    // Numbered as the file read back is, so that a value goes by the same definition in both.
    let mut font = font.as_file().into_owned();
    font.masks_to_crops();
    let font = &font;
    let version = font.source.glyphs_version.unwrap_or(3);
    let mut found = Found { version, lines: Vec::new() };
    let mut unread = Found { version, lines: Vec::new() };
    if stop() {
        return Err(NoComparison::Stopped);
    }
    let mut part = font.clone();
    part.glyphs = GlyphTable::default();
    part.files = Arc::default();
    part.bitmap_strikes = Arc::default();
    let Some((text, stated)) = written(&part, version) else { return Ok(Vec::new()) };
    found.no_place(stated);
    match crate::read(&text) {
        Ok(read) => compare_font(&part, read, &mut found),
        Err(_) => unread.add("", UNREAD, ""),
    }
    let frame = frame(part);
    let mut parts: Vec<&[Arc<Glyph>]> = font.glyphs.as_arcs().chunks(PART).rev().collect();
    while let Some(glyphs) = parts.pop() {
        if stop() {
            return Err(NoComparison::Stopped);
        }
        let mut part = frame.clone();
        part.glyphs = GlyphTable::from_glyphs(glyphs.to_vec());
        let Some((text, stated)) = written(&part, version) else { return Ok(Vec::new()) };
        match crate::read(&text) {
            Ok(read) if read.glyphs.len() == glyphs.len() => {
                found.no_place(stated);
                if version == 2 {
                    part = shape_places::paths_first(&part).into_owned();
                }
                for ((own, written), read) in glyphs.iter().zip(part.glyphs.iter()).zip(read.glyphs.iter()) {
                    if !Arc::ptr_eq(own, written) {
                        found.add("glyph", "the order of paths and components", &own.name);
                    }
                    compare_glyph(written, read, &mut found);
                }
            }
            // Halved until the glyph that does not read is alone, so that it can be named.
            _ => match glyphs {
                [] => {}
                [one] => unread.add("glyph", UNREAD, &one.name),
                many => {
                    let (first, second) = many.split_at(many.len() / 2);
                    parts.extend([second, first]);
                }
            },
        }
    }
    if !unread.lines.is_empty() {
        // One part that does not open is enough for the file not to, unless it fails only by itself.
        if stop() {
            return Err(NoComparison::Stopped);
        }
        let Some((text, _)) = written(font, version) else { return Ok(Vec::new()) };
        if !crate::read(&text).is_ok_and(|read| read.glyphs.len() == font.glyphs.len()) {
            return Err(NoComparison::Unreadable(unread.refusal()));
        }
        found.lines.append(&mut unread.lines);
    }
    Ok(found.lines())
}

/// The text of the file `font` is written as, with what it states where `version` has no place for it.
/// `None` when it cannot be written.
fn written(font: &Font, version: u32) -> Option<(String, Vec<Stated>)> {
    let (root, dialect) = crate::write_root(font).ok()?;
    let stated = without_place(&root, version);
    Some((openstep::write(&openstep::Document::new(Value::Dict(root)), dialect), stated))
}

/// `font` with nothing but its masters' ids and names, to write glyphs in.
fn frame(mut font: Font) -> Font {
    let bare = |m: &Master| Master { id: m.id.clone(), name: m.name.clone(), ..Default::default() };
    font.masters = Arc::new(font.masters.iter().map(bare).collect());
    font.source.app_version = None;
    font.source.glyphs_v2_kerning = false;
    font.axes = Default::default();
    font.metrics = Default::default();
    font.stems = Default::default();
    font.numbers = Default::default();
    font.instances = Arc::default();
    font.info = Arc::default();
    font.kerning = Arc::default();
    font.features = Arc::default();
    font.groups = Arc::default();
    font.display_strings = Arc::default();
    font.note = String::new();
    font.extra = Arc::default();
    font
}

// ── the lines ──────────────────────────────────────────────────────────────────────────────────

/// What of the written file does not open by itself.
const UNREAD: &str = "not read back";

struct Line {
    /// `glyph`, `master` or `instance`; empty for the font.
    of: &'static str,
    what: &'static str,
    /// Whether the file states it where the version has no place for it; otherwise it reads back
    /// differently.
    no_place: bool,
    /// The first [`NAMED`] objects.
    names: Vec<String>,
    count: usize,
}

impl Line {
    /// The objects it is about: "glyphs `a`, `b` and 3 more".
    fn named(&self) -> String {
        if self.of.is_empty() {
            return "the font's own data (masters, instances, names)".to_string();
        }
        let more = self.count.saturating_sub(self.names.len());
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        format!("{}{} {}{more}", self.of, if self.count == 1 { "" } else { "s" }, self.names.join(", "))
    }
}

struct Found {
    version: u32,
    lines: Vec<Line>,
}

impl Found {
    fn add(&mut self, of: &'static str, what: &'static str, name: &str) {
        self.count(of, what, false, name);
    }

    fn no_place(&mut self, stated: Vec<Stated>) {
        for (of, what, name) in stated {
            self.count(of, what, true, &name);
        }
    }

    fn count(&mut self, of: &'static str, what: &'static str, no_place: bool, name: &str) {
        // One line per kind of data, of which there are few.
        let at = self.lines.iter().position(|l| (l.of, l.what, l.no_place) == (of, what, no_place)).unwrap_or(self.lines.len());
        if at == self.lines.len() {
            self.lines.push(Line { of, what, no_place, names: Vec::new(), count: 0 });
        }
        if let Some(l) = self.lines.get_mut(at) {
            l.count = l.count.saturating_add(1);
            if l.names.len() < NAMED {
                l.names.push(format!("`{name}`"));
            }
        }
    }

    fn compare(&mut self, of: &'static str, name: &str, at: At, written: serde_json::Result<Json>, read: serde_json::Result<Json>) {
        let mut words = BTreeSet::new();
        match (written, read) {
            (Ok(written), Ok(read)) => walk(at, Some(&written), Some(&read), &mut words),
            _ => {
                words.insert("data that could not be compared");
            }
        }
        for word in words {
            self.add(of, word, name);
        }
    }

    fn lines(&self) -> Vec<String> {
        let version = self.version;
        let line = |l: &Line| {
            let named = l.named();
            match l.what {
                UNREAD => format!("{named}: could not be compared with the version {version} file"),
                what if l.no_place => {
                    let named = if l.of.is_empty() { String::new() } else { format!(" ({named})") };
                    format!("{what}: version {version} files have no place for this, so other apps may not read it{named}")
                }
                what if l.of.is_empty() => format!("{what}: different when the version {version} file is opened"),
                what => format!("{what}: different when the version {version} file is opened ({named})"),
            }
        };
        self.lines.iter().map(line).collect()
    }

    /// The sentence that refuses a file nobody could open again because of what is found here.
    fn refusal(&self) -> String {
        let version = self.version;
        let named: Vec<String> = self.lines.iter().map(Line::named).collect();
        let named = named.join(" and ");
        format!(
            "a version {version} file of this font could not be opened again, because of {named}, so it is not saved. Save it in another format version, or correct what is named"
        )
    }
}

// ── the comparison ─────────────────────────────────────────────────────────────────────────────

/// Where the walk is in the saved form: an object whose keys have words of their own, or below one
/// that has its word.
#[derive(Clone, Copy)]
enum At {
    Font,
    Master,
    Instance,
    Glyph,
    Layer,
    Shape,
    Path,
    Node,
    Component,
    Anchor,
    Word(&'static str),
}

impl At {
    /// The word for a difference right here.
    fn word(self) -> &'static str {
        match self {
            At::Font => "the font's settings",
            At::Master => "the master's settings",
            At::Instance => "the instance's settings",
            At::Glyph => "the glyph's data",
            At::Layer => "layers",
            At::Shape | At::Path | At::Node => "outlines",
            At::Component => "components",
            At::Anchor => "anchors",
            At::Word(word) => word,
        }
    }

    /// Where the value under `key` is; an unknown key has the word of its object.
    fn step(self, key: &str) -> At {
        let word = match (self, key) {
            (_, "info") | (At::Word(_), _) => return self,
            (At::Glyph, "layers") | (At::Layer, "background") => return At::Layer,
            (At::Layer, "shapes") => return At::Shape,
            (At::Layer, "anchors") => return At::Anchor,
            (At::Shape, "path") => return At::Path,
            (At::Shape, "component") => return At::Component,
            (At::Path, "nodes") => return At::Node,
            (_, "user_data") => "user data",
            (_, "params") => "custom parameters",
            (_, "guides") => "guides",
            (_, "locked") => "locks",
            (_, "color") => "color labels",
            (_, "metrics_keys") => "metrics keys",
            (At::Path | At::Component, "attrs") => "drawing attributes",
            (At::Node, "name") => "node names",
            (At::Node, "hoi") => "the nodes' higher-order interpolation curves",
            (At::Shape, "image") | (At::Layer, "image") => "images",
            (At::Layer, "width") => "widths",
            (At::Layer, "vert_width" | "vert_origin") => "vertical widths and origins",
            (At::Layer, "name") => "layer names",
            (At::Layer, "attrs") => "layer attributes",
            (At::Layer, "visible") => "which layers are shown",
            (At::Layer, "hints") => "hints",
            (At::Layer, "annotations") => "annotations",
            (At::Component, "alignment") => "the alignment of components",
            (At::Component, "anchor") => "the anchors components are attached to",
            (At::Component, "smart_values") => "the settings of smart components",
            (At::Component, "master_id") => "the masters components are taken from",
            (At::Glyph, "name") => "glyph names",
            (At::Glyph, "unicodes") => "code points",
            (At::Glyph, "export") | (At::Instance, "exports") => "whether it is exported",
            (At::Glyph, "kern_groups") | (At::Font, "groups") => "kerning groups",
            (At::Glyph, "production") => "production names",
            (At::Glyph, "category" | "sub_category" | "script" | "case" | "direction") => "categories, scripts and writing directions",
            (At::Glyph, "tags") => "tags",
            (At::Glyph | At::Font, "note") => "notes",
            (At::Glyph, "last_change") => "dates of the last change",
            (At::Glyph, "sort_name" | "sort_name_keep") => "sort names",
            (At::Glyph, "parts") => "the properties of smart glyphs",
            (At::Master | At::Instance, "id" | "name") => "names",
            (At::Master | At::Instance, "location") => "axis values",
            (At::Master, "metricValues" | "metric_values") | (At::Font, "metrics") => "metrics",
            (At::Master, "icon" | "visible") => "icons and visibility",
            (At::Master, "name_parts") => "name parts",
            (At::Master, "stem_values") | (At::Font, "stems") => "stems",
            (At::Master, "number_values") | (At::Font, "numbers") => "numbers",
            (At::Master, "zones") => "alignment zones",
            (At::Master | At::Instance | At::Font, "properties") => "names in the font information",
            (At::Instance, "visible") => "which instances are hidden",
            (At::Instance, "weight_class" | "width_class") => "weight and width classes",
            (At::Instance, "is_bold" | "is_italic" | "link_style") => "style linking",
            (At::Instance, "interpolation" | "manual_interpolation") => "interpolation set by hand",
            (At::Font, "family_name") => "the family name",
            (At::Font, "units_per_em") => "the units per em",
            (At::Font, "version_major" | "version_minor") => "the font's version number",
            (At::Font, "axes") => "axes",
            (At::Font, "kerning") => "kerning",
            (At::Font, "features") => "feature code",
            (At::Font, "display_strings") => "the text of Edit tabs",
            (At::Font, "date") => "the font's date",
            (At::Font, "location_labels") => "location labels",
            (At::Font, "variation_sequences") => "variation sequences",
            _ => return At::Word(self.word()),
        };
        At::Word(word)
    }
}

/// Where a document came from, and what [`crate::unread`] names.
const NOT_COMPARED: [&str; 6] = ["extra", "source", "files", "bitmap_strikes", "file_name", "style_map_stated"];

/// What the saved form leaves out when it is on, where it leaves the others out when they are off.
fn left_out(at: At, key: &str) -> Option<&'static Json> {
    static ON: Json = Json::Bool(true);
    matches!((at, key), (At::Instance, "exports" | "visible") | (At::Glyph, "export")).then_some(&ON)
}

/// Whether a value says nothing: the saved form leaves some of them out.
fn blank(v: Option<&Json>) -> bool {
    match v {
        None | Some(Json::Null | Json::Bool(false)) => true,
        Some(Json::String(s)) => s.is_empty(),
        Some(Json::Array(a)) => a.is_empty(),
        Some(Json::Object(o)) => o.is_empty(),
        Some(_) => false,
    }
}

/// Adds the word of each difference. As deep as the model is, which does not nest.
fn walk(at: At, written: Option<&Json>, read: Option<&Json>, words: &mut BTreeSet<&'static str>) {
    if blank(written) && blank(read) {
        return;
    }
    let none = serde_json::Map::new();
    let object = |v: Option<&'_ Json>| v.is_some_and(Json::is_object);
    if (object(written) || blank(written)) && (object(read) || blank(read)) {
        let (w, r) = (written.and_then(Json::as_object).unwrap_or(&none), read.and_then(Json::as_object).unwrap_or(&none));
        let only_read = r.keys().filter(|k| !w.contains_key(*k));
        for key in w.keys().chain(only_read).filter(|k| !NOT_COMPARED.contains(&k.as_str())) {
            let left_out = left_out(at, key);
            walk(at.step(key), w.get(key).or(left_out), r.get(key).or(left_out), words);
        }
        return;
    }
    let same = match (written, read) {
        (Some(Json::Array(w)), Some(Json::Array(r))) if w.len() == r.len() => {
            for (w, r) in w.iter().zip(r) {
                walk(at, Some(w), Some(r), words);
            }
            true
        }
        (Some(Json::Number(w)), Some(Json::Number(r))) => w == r || w.as_f64().zip(r.as_f64()).is_some_and(|(w, r)| close(w, r)),
        _ => written == read,
    };
    if !same {
        words.insert(at.word());
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOLERANCE * a.abs().max(1.0)
}

// ── glyphs ─────────────────────────────────────────────────────────────────────────────────────

fn compare_glyph(written: &Glyph, read: &Glyph, found: &mut Found) {
    if written == read {
        return;
    }
    let (mut w, mut r) = (written.clone(), read.clone());
    settle_glyph(&mut w, &mut r, found.version);
    if w != r {
        found.compare("glyph", &written.name, At::Glyph, serde_json::to_value(&w), serde_json::to_value(&r));
    }
}

fn settle_glyph(w: &mut Glyph, r: &mut Glyph, version: u32) {
    // `glyph::losses` names these.
    for i in [&mut w.info, &mut r.info] {
        i.opentype_category = None;
        if version == 2 {
            (i.case, i.direction, i.sort_name, i.sort_name_keep) = (None, None, None, None);
            i.tags = Vec::new();
            i.metrics_keys.vert_origin = None;
        }
    }
    settle_color(&w.info.color, &mut r.info.color, version);
    settle_data(&w.info.user_data, &mut r.info.user_data);
    for (w, r) in w.layers.iter_mut().zip(&mut r.layers) {
        // The mark of a background says nothing on a layer with a status, and is not written there.
        if version == 2 && crate::layer::has_attr_keys(&w.info.attrs) && w.info.user_data.get(DRAWING_LAYER).is_some() {
            crate::layer::without_mark(&mut w.info.user_data.0);
        }
        // `layer::losses` names these.
        for i in [&mut w.info, &mut r.info] {
            if version == 2 {
                let smart_poles = std::mem::take(&mut i.attrs.smart_poles);
                i.attrs = LayerAttrs { smart_poles, ..Default::default() };
                let keys = std::mem::take(&mut i.metrics_keys);
                i.metrics_keys = MetricsKeys { left: keys.left, right: keys.right, width: keys.width, ..Default::default() };
            }
        }
        if version == 3 && w.info.attrs.coordinates.values().any(Option::is_none) {
            r.info.attrs.coordinates = w.info.attrs.coordinates.clone();
        }
        settle_color(&w.info.color, &mut r.info.color, version);
        settle_data(&w.info.user_data, &mut r.info.user_data);
        settle_shapes(&mut w.shapes, &mut r.shapes, version);
        settle_anchors(&mut w.anchors, &mut r.anchors);
        let (w, r) = (&mut *w.info, &mut *r.info);
        settle_guides(&mut w.guides, &mut r.guides);
        settle_hints(&mut w.hints, &mut r.hints, version);
        settle_images(&w.image, &mut r.image);
        if let (Some(w), Some(r)) = (&mut w.background, &mut r.background) {
            settle_shapes(&mut w.shapes, &mut r.shapes, version);
            settle_anchors(&mut w.anchors, &mut r.anchors);
            settle_guides(&mut w.guides, &mut r.guides);
            settle_hints(&mut w.hints, &mut r.hints, version);
            settle_images(&w.image, &mut r.image);
        }
    }
}

/// User data that says the same, whatever its spelling and types ([`crate::same_value`]).
fn settle_data(w: &UserData, r: &mut UserData) {
    if crate::same_entries(&w.0.entries, &r.0.entries) {
        r.0 = w.0.clone();
    }
}

/// A label rounded to 8 bits, which the reports of the glyphs and layers name.
fn settle_color(w: &Option<ColorLabel>, r: &mut Option<ColorLabel>, version: u32) {
    if version < 4 && r.is_some() && w.as_ref().is_some_and(crate::glyph::color_needs_floats) {
        *r = *w;
    }
}

/// The versions state a transform as a matrix or in parts.
fn settle_transform(w: &Transform, r: &mut Transform) {
    let (a, b) = (w.affine().as_coeffs(), r.affine().as_coeffs());
    if a.iter().zip(&b).all(|(a, b)| close(*a, *b)) {
        *r = *w;
    }
}

fn settle_images(w: &Option<Image>, r: &mut Option<Image>) {
    if let (Some(w), Some(r)) = (w, r) {
        settle_transform(&w.transform, &mut r.transform);
    }
}

fn settle_shapes(w: &mut [Shape], r: &mut [Shape], version: u32) {
    for (w, r) in w.iter_mut().zip(r) {
        match (w, r) {
            // Written as it was read, and named by `convert`.
            (w @ Shape::Raw(_), r) => *r = w.clone(),
            (Shape::Image(w), Shape::Image(r)) => settle_transform(&w.transform, &mut r.transform),
            (Shape::Path(w), Shape::Path(r)) => {
                if !(w.info.is_default() && r.info.is_default()) {
                    crate::shape::settle_attrs(&mut w.info.attrs, &mut r.info.attrs, version);
                    (w.info.identifier, r.info.identifier) = (None, None);
                }
                for (w, r) in w.nodes.iter_mut().zip(&mut r.nodes) {
                    settle_node(w, r, version);
                }
            }
            (Shape::Component(w), Shape::Component(r)) => {
                settle_transform(&w.transform, &mut r.transform);
                if !(w.info.is_default() && r.info.is_default()) {
                    crate::shape::settle_attrs(&mut w.info.attrs, &mut r.info.attrs, version);
                    (w.info.identifier, r.info.identifier) = (None, None);
                    settle_data(&w.info.user_data, &mut r.info.user_data);
                }
            }
            _ => {}
        }
    }
}

/// What `shape::losses` names of a node.
fn settle_node(w: &mut Node, r: &mut Node, version: u32) {
    for n in [&mut *w, &mut *r] {
        if version < 4 {
            n.tangent = false;
        }
        if version == 2 {
            n.locked = false;
            n.orientation = Default::default();
        }
        if !n.info.is_default() {
            n.info.identifier = None;
            if version < 4 {
                n.info.hoi = Default::default();
            }
        }
    }
    if !(w.info.is_default() && r.info.is_default()) {
        settle_data(&w.info.user_data, &mut r.info.user_data);
    }
}

fn settle_anchors(w: &mut [Anchor], r: &mut [Anchor]) {
    for (w, r) in w.iter_mut().zip(r) {
        if w.info.is_default() && r.info.is_default() {
            continue;
        }
        // `shape::losses` names these.
        for a in [&mut *w, &mut *r] {
            a.info.identifier = None;
            a.info.color = None;
        }
        settle_data(&w.info.user_data, &mut r.info.user_data);
    }
}

/// A guide's color and identifier are written into its name.
fn settle_guides(w: &mut [Guide], r: &mut [Guide]) {
    for g in w.iter_mut().chain(r) {
        g.name = crate::design::folded_name(g);
        g.color = None;
        g.identifier = None;
    }
}

/// The hints as the version writes them; `layer::losses` names those it has no form for.
fn settle_hints(w: &mut Vec<Hint>, r: &mut Vec<Hint>, version: u32) {
    *w = w.iter().filter_map(|h| Some(Hint::new(Family::Glyphs, crate::layer::hint_value(h, version)?))).collect();
    if w.len() == r.len() && w.iter().zip(r.iter()).all(|(w, r)| crate::same_value(&w.value, &r.value)) {
        *r = w.clone();
    }
}

// ── the font ───────────────────────────────────────────────────────────────────────────────────

fn compare_font(font: &Font, mut r: Font, found: &mut Found) {
    let version = found.version;
    let mut w = crate::replaced_lists::without(font, version).into_owned();
    {
        let info = Arc::make_mut(&mut w.info);
        info.params = crate::palettes::for_version(&info.params, version).into_owned();
        if version >= 4 {
            info.properties = Name::Family.written(&info.properties, &w.family_name);
        }
    }
    if crate::display_strings_withheld(&w) {
        w.display_strings = Arc::default();
    }
    for m in Arc::make_mut(&mut w.masters) {
        m.params = crate::palettes::for_version(&m.params, version).into_owned();
    }
    if version == 2 {
        crate::v2::settle_read_back(&mut w, &mut r);
    } else {
        // `info_losses` names these.
        for m in Arc::make_mut(&mut w.masters) {
            m.zones = Vec::new();
            m.name_parts = Default::default();
        }
    }
    if version >= 4 {
        settle_style_names(&mut w, &mut r);
    }
    settle_kerning(&mut w, &mut r);
    {
        let (w, r) = (Arc::make_mut(&mut w.info), Arc::make_mut(&mut r.info));
        settle_info(&w.user_data, &mut r.user_data, &mut w.properties, &mut r.properties, &w.params, &mut r.params);
    }
    let masters = (std::mem::take(Arc::make_mut(&mut w.masters)), std::mem::take(Arc::make_mut(&mut r.masters)));
    let instances = (std::mem::take(Arc::make_mut(&mut w.instances)), std::mem::take(Arc::make_mut(&mut r.instances)));
    found.compare("", "", At::Font, serde_json::to_value(&w), serde_json::to_value(&r));
    if masters.0.len() != masters.1.len() {
        found.add("", "the number of masters", "");
    }
    for (mut w, mut r) in masters.0.into_iter().zip(masters.1) {
        settle_info(&w.user_data, &mut r.user_data, &mut w.properties, &mut r.properties, &w.params, &mut r.params);
        settle_guides(&mut w.guides, &mut r.guides);
        let name = if w.name.is_empty() { &w.id } else { &w.name };
        found.compare("master", name, At::Master, serde_json::to_value(&w), serde_json::to_value(&r));
    }
    if instances.0.len() != instances.1.len() {
        found.add("", "the number of instances", "");
    }
    for (mut w, mut r) in instances.0.into_iter().zip(instances.1) {
        settle_info(&w.user_data, &mut r.user_data, &mut w.properties, &mut r.properties, &w.params, &mut r.params);
        found.compare("instance", &w.name, At::Instance, serde_json::to_value(&w), serde_json::to_value(&r));
    }
}

/// User data, properties (whose order says nothing) and parameters that say the same.
fn settle_info(wu: &UserData, ru: &mut UserData, wp: &mut Properties, rp: &mut Properties, w: &Params, r: &mut Params) {
    settle_data(wu, ru);
    for p in [wp, rp] {
        p.0.sort_by(|a, b| a.key.cmp(&b.key));
    }
    for (w, r) in w.0.iter().zip(&mut r.0) {
        if w.name == r.name && crate::same_value(&crate::info::written_value(w), &r.value) {
            r.value = w.value.clone();
        }
    }
}

/// Version 4 has an instance's name among its properties.
fn settle_style_names(w: &mut Font, r: &mut Font) {
    for i in Arc::make_mut(&mut w.instances).iter_mut().chain(Arc::make_mut(&mut r.instances)) {
        i.properties = Name::Style.written(&i.properties, &i.name);
    }
}

/// The sides of the pairs as the format spells them. Equal tables are left out: they can be large.
fn settle_kerning(w: &mut Font, r: &mut Font) {
    let k = Arc::make_mut(&mut w.kerning);
    for table in [&mut k.ltr, &mut k.rtl, &mut k.vertical] {
        let mut masters = std::mem::take(&mut table.0);
        for f in masters.iter_mut().flat_map(|m| m.firsts.iter_mut()) {
            f.first = glyphcraft_model::glyphs_side(&f.first).into_owned();
            for (second, _) in &mut f.seconds {
                *second = glyphcraft_model::glyphs_side(second).into_owned();
            }
        }
        *table = KernTable::new(masters);
    }
    if w.kerning == r.kerning {
        w.kerning = Arc::new(Kerning::default());
        r.kerning = Arc::new(Kerning::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::Instance;

    #[test]
    fn what_is_on_when_nothing_is_stated_is_a_difference_when_it_is_off() {
        let instance = |edit: fn(&mut Instance)| {
            let mut i = Instance::default();
            edit(&mut i);
            (At::Instance, serde_json::to_value(i).unwrap(), serde_json::to_value(Instance::default()).unwrap())
        };
        let glyph = Glyph::new("a");
        let off = Glyph { export: false, ..glyph.clone() };
        let cases = [
            (instance(|i| i.exports = false), "whether it is exported"),
            (instance(|i| i.visible = false), "which instances are hidden"),
            ((At::Glyph, serde_json::to_value(off).unwrap(), serde_json::to_value(glyph).unwrap()), "whether it is exported"),
        ];
        for ((at, off, on), word) in cases {
            for (written, read, expected) in [(&off, &on, vec![word]), (&on, &off, vec![word]), (&off, &off, vec![]), (&on, &on, vec![])] {
                let mut words = BTreeSet::new();
                walk(at, Some(written), Some(read), &mut words);
                assert_eq!(words.into_iter().collect::<Vec<_>>(), expected, "{written} read as {read}");
            }
        }
    }
}
