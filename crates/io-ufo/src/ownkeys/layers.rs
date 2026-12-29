//! The data of glyphs and layers in GlyphCraft's own GLIF lib keys: [`GLYPH`] once per glyph, and
//! [`LAYER`] in each layer's file, the background's data with its layer's.
//!
//! What a GLIF element or a glyphsLib key also says is stored only when it would not come back
//! ([`glyph_fields`], [`layer_fields`]), and used only while the file still says what it would
//! say of the stored value: another tool's edit of a note, a hint, an annotation or a layer's name
//! wins. A guide's place is always the file's.
//!
//! A layer without a name, and an alternate layer that no designspace rule brings back, is written
//! to a UFO layer all the same ([`stow`]): the entry says what it is.

use std::collections::{HashMap, HashSet};

use glyphcraft_hinting::ps::is_ps;
use glyphcraft_model::{
    Annotation, AxisRule, Background, ColorLabel, Extra, Family, Font, Glyph, Guide, Hint, Image, Layer, MetricsKeys, PaletteEntry, PartProperty,
    PerAxis, SmartPole,
    backgrounds::DRAWING_LAYER,
    guide_follow::{self, Holder},
};
use glyphcraft_plist::Value;

use super::codec::{Fields, canon, dict_of, extra_field, extra_of, extra_value, field, flag, items_of, list, num, numbers, string, text};
use super::{Doc, data_layer, lib_ids, libs, set_entry, taken, with_rest};
use crate::colorglyphs::MAX_RUNS;
use crate::fontinfo::number;
use crate::{designspace, glif, glyphkeys, ufo};

/// A glyph's data, in the lib of its GLIF in the default source.
pub(super) const GLYPH: &str = "com.glyphcraft.glyph";
/// A layer's data, in the lib of its GLIF.
pub(super) const LAYER: &str = "com.glyphcraft.layer";
/// The part of a master layer's entry that says how many shapes each of its fills in the colour
/// layer list has ([`crate::colorglyphs`]).
const RUNS: &str = "fullColorRuns";
/// The part of a master layer's entry that says how many paints each full-colour layer has in the
/// glyph's entry of the colour layer list ([`crate::colorglyphs`]).
const ENTRY: &str = "fullColorLayers";
/// The name a layer without one gets in a UFO.
const UNNAMED: &str = "unnamed";
/// The `Glyphs.lastChange` key of glyphsLib, which keeps a date the font asks not to write.
const LAST_CHANGE: &str = "com.schriftgestaltung.Glyphs.lastChange";

fn unset() -> Value {
    Value::Bool(false)
}

fn is_unset(v: &Value) -> bool {
    v.as_bool() == Some(false)
}

// ── parts ──────────────────────────────────────────────────────────────────────────────────────

/// The names of the metrics keys no glyphsLib key holds.
const KEYS: [&str; 4] = ["topMetricsKey", "bottomMetricsKey", "vertWidthMetricsKey", "vertOriginMetricsKey"];

fn metrics_keys(f: &mut Fields, k: &MetricsKeys) {
    for (name, v) in KEYS.into_iter().zip([&k.top, &k.bottom, &k.vert_width, &k.vert_origin]) {
        f.opt(name, v.as_deref().map(text));
    }
}

fn set_metrics_key(k: &mut MetricsKeys, key: &str, v: &Value) -> bool {
    let slot = match key {
        "topMetricsKey" => &mut k.top,
        "bottomMetricsKey" => &mut k.bottom,
        "vertWidthMetricsKey" => &mut k.vert_width,
        "vertOriginMetricsKey" => &mut k.vert_origin,
        _ => return false,
    };
    string(v).map(|t| *slot = Some(t)).is_some()
}

fn color_value(c: &ColorLabel) -> Value {
    match c {
        ColorLabel::Index(i) => number(f64::from(*i)),
        ColorLabel::Rgba(c) => numbers(c.iter().copied()),
    }
}

fn color_of(v: &Value) -> Option<ColorLabel> {
    let c = match v {
        Value::Array(_) => match items_of(v, num)?.as_slice() {
            [r, g, b, a] => ColorLabel::Rgba([*r, *g, *b, *a]),
            _ => return None,
        },
        _ => {
            let n = num(v).filter(|n| n.fract() == 0.0 && (0.0..=255.0).contains(n))?;
            // In range and whole, so the conversion is exact.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            ColorLabel::Index(n as u8)
        }
    };
    c.is_valid().then_some(c)
}

fn part_value(p: &PartProperty) -> Value {
    let mut f = Fields::default();
    f.opt("bottomName", p.bottom_name.as_deref().map(text));
    f.put("bottomValue", number(p.bottom_value));
    f.opt("extra", extra_value(&p.extra));
    f.put("name", text(&p.name));
    f.opt("topName", p.top_name.as_deref().map(text));
    f.put("topValue", number(p.top_value));
    f.value()
}

fn part_of(v: &Value) -> Option<PartProperty> {
    let d = dict_of(v, &["bottomName", "bottomValue", "extra", "name", "topName", "topValue"])?;
    Some(PartProperty {
        name: string(d.get("name")?)?,
        bottom_value: num(d.get("bottomValue")?)?,
        top_value: num(d.get("topValue")?)?,
        bottom_name: field(d, "bottomName", string)?,
        top_name: field(d, "topName", string)?,
        extra: extra_field(d)?,
    })
}

fn hint_value(h: &Hint) -> Option<Value> {
    let family = match h.family {
        Family::Glyphs => "glyphs",
        Family::Ufo => "ufo",
        Family::Native => "native",
        Family::Designspace | Family::Binary => return None,
    };
    let mut f = Fields::default();
    f.put("family", text(family));
    f.put("value", canon(&h.value));
    Some(f.value())
}

fn hint_of(v: &Value) -> Option<Hint> {
    let d = dict_of(v, &["family", "value"])?;
    let family = match d.get("family")?.as_str()? {
        "glyphs" => Family::Glyphs,
        "ufo" => Family::Ufo,
        "native" => Family::Native,
        _ => return None,
    };
    Some(Hint::new(family, d.get("value")?.without_spellings()))
}

fn hints_value(hints: &[Hint]) -> Option<Value> {
    (!hints.is_empty()).then(|| list(hints.iter().filter_map(hint_value).collect()))
}

/// What glyphsLib's form keeps of the hints that are not PostScript stems: those may stand in a
/// key of their own ([`crate::pskeys`]).
fn plain_hints(hints: &[Hint]) -> Vec<Value> {
    hints.iter().filter(|h| !is_ps(h)).filter_map(glyphkeys::hint_to_ufo).map(|(v, _)| canon(&v)).collect()
}

fn annotation_value(a: &Annotation) -> Value {
    let mut f = Fields::default();
    f.put("angle", number(a.angle));
    f.opt("extra", extra_value(&a.extra));
    f.put("position", numbers([a.x, a.y]));
    f.opt("text", a.text.as_deref().map(text));
    f.put("type", text(&a.kind));
    f.put("width", number(a.width));
    f.value()
}

fn annotation_of(v: &Value) -> Option<Annotation> {
    let d = dict_of(v, &["angle", "extra", "position", "text", "type", "width"])?;
    let (x, y) = match items_of(d.get("position")?, num)?.as_slice() {
        [x, y] => (*x, *y),
        _ => return None,
    };
    Some(Annotation {
        id: Default::default(),
        kind: string(d.get("type")?)?,
        x,
        y,
        angle: num(d.get("angle")?)?,
        text: field(d, "text", string)?,
        width: num(d.get("width")?)?,
        extra: extra_field(d)?,
    })
}

fn annotations_value(a: &[Annotation]) -> Option<Value> {
    (!a.is_empty()).then(|| list(a.iter().map(annotation_value).collect()))
}

/// What a guideline has no place for, by the guide's place in the list, with how many guides the
/// list has.
pub(super) fn guides_value(guides: &[Guide]) -> Option<Value> {
    let item = |(i, g): (usize, &Guide)| {
        let mut f = Fields::default();
        f.flag("angleLocked", g.angle_locked);
        f.opt("extra", extra_value(&guide_follow::unknown_data(&g.extra)));
        f.opt("filter", g.filter.as_deref().map(text));
        f.opt("orientation", g.orientation.as_deref().map(text));
        f.flag("showMeasurement", g.show_measurement);
        if f.0.is_empty() {
            return None;
        }
        // The stored distance of a guide that counts from the right.
        f.opt("distance", (guide_follow::reference(g) == guide_follow::Reference::Right).then(|| number(g.x)));
        f.put("index", number(f64::from(u32::try_from(i).ok()?)));
        Some(f.value())
    };
    let items: Vec<Value> = guides.iter().enumerate().filter_map(item).collect();
    if items.is_empty() {
        return None;
    }
    let mut f = Fields::default();
    f.put("count", number(f64::from(u32::try_from(guides.len()).ok()?)));
    f.put("guides", list(items));
    Some(f.value())
}

/// One guide of a [`guides_value`]: its place and what it gets.
struct GuideData {
    index: usize,
    distance: Option<f64>,
    filter: Option<String>,
    angle_locked: bool,
    show_measurement: bool,
    orientation: Option<String>,
    extra: Extra,
}

fn guide_data(v: &Value) -> Option<GuideData> {
    let d = dict_of(v, &["angleLocked", "distance", "extra", "filter", "index", "orientation", "showMeasurement"])?;
    Some(GuideData {
        index: super::place_of(d.get("index")?)?,
        distance: field(d, "distance", num)?,
        filter: field(d, "filter", string)?,
        angle_locked: flag(d, "angleLocked")?,
        show_measurement: flag(d, "showMeasurement")?,
        orientation: field(d, "orientation", string)?,
        extra: extra_field(d)?,
    })
}

/// Gives the guides read from a file their stored data; their places stay the file's. `width` is
/// the layer's, `None` for a master's guides, whose x is stored as it is. `false` for a malformed
/// entry, and when the list has another number of guides than it had: then none is known again.
pub(super) fn set_guides(guides: &mut [Guide], v: &Value, width: Option<f64>) -> bool {
    let read = || {
        let d = dict_of(v, &["count", "guides"])?;
        (super::place_of(d.get("count")?)? == guides.len()).then_some(())?;
        items_of(d.get("guides")?, guide_data)
    };
    let Some(data) = read().filter(|data| data.iter().all(|g| g.index < guides.len())) else { return false };
    for g in data {
        let Some(to) = guides.get_mut(g.index) else { continue };
        let place = to.x;
        to.filter = g.filter;
        to.angle_locked = g.angle_locked;
        to.show_measurement = g.show_measurement;
        to.orientation = g.orientation;
        for e in g.extra.iter() {
            to.extra.push(e.family, e.key.clone(), e.value.clone());
        }
        let (Some(width), Some(distance)) = (width, g.distance) else { continue };
        // The stored distance while the guide is where it puts it: in a non-spacing mark's file the
        // width is 0. A guide another tool moved counts from the layer's edge.
        to.x = distance;
        if place != guide_follow::placed_x(to, Holder::Layer, width) && place != guide_follow::placed_x(to, Holder::Layer, 0.0) {
            guide_follow::place_x(to, place, Holder::Layer, width);
        }
    }
    true
}

/// An image's opacity and crop where they state a default, which reads as none, and its other data.
fn image_value(i: &Image) -> Option<Value> {
    let mut f = Fields::default();
    if glyphkeys::image_lost(i) {
        f.opt("alpha", i.alpha.map(number));
        f.opt("crop", i.crop.map(numbers));
    }
    f.opt("extra", extra_value(&i.extra));
    (!f.0.is_empty()).then(|| f.value())
}

fn set_image(image: Option<&mut Image>, v: &Value) -> bool {
    let read = || {
        let d = dict_of(v, &["alpha", "crop", "extra"])?;
        let crop = field(d, "crop", |v| match items_of(v, num)?.as_slice() {
            [x, y, w, h] => Some([*x, *y, *w, *h]),
            _ => None,
        })?;
        Some((field(d, "alpha", num)?, crop, extra_field(d)?))
    };
    // An image another tool took out takes its data with it.
    let (Some((alpha, crop, extra)), Some(i)) = (read(), image) else { return read().is_some() };
    i.alpha = i.alpha.or(alpha);
    i.crop = i.crop.or(crop);
    for e in extra.iter() {
        i.extra.push(e.family, e.key.clone(), e.value.clone());
    }
    true
}

fn add_extra(to: &mut Extra, v: &Value) -> bool {
    let Some(x) = extra_of(v) else { return false };
    for e in x.iter() {
        to.insert(e.family, e.key.clone(), e.value.clone());
    }
    true
}

// ── glyphs ─────────────────────────────────────────────────────────────────────────────────────

/// The glyph's data that no GLIF element or glyphsLib key gives back; `l` is the layer whose lib
/// has it.
fn glyph_fields(font: &Font, g: &Glyph, l: &Layer) -> Fields {
    let i = &*g.info;
    let mut f = Fields::default();
    let optional = |t: &Option<String>| t.as_deref().map(text);
    f.opt("bottomKerningGroup", optional(&g.kern_groups.bottom));
    f.opt("case", optional(&i.case));
    f.opt("color", i.color.as_ref().filter(|c| glif::mark_color_text(c).is_none()).map(color_value));
    f.opt("direction", optional(&i.direction));
    f.opt("extra", extra_value(&g.extra));
    // A file that has a date keeps getting one, whatever the font asks for.
    let written = l.extra.get(Family::Ufo, "lib").and_then(Value::as_dict).is_some_and(|d| d.get(LAST_CHANGE).is_some());
    let last_change =
        i.last_change.as_deref().filter(|t| glyphkeys::last_change_to_ufo(t).is_none() || glyphkeys::last_change_lost(font, g) && !written);
    f.opt("lastChange", last_change.map(text));
    f.flag("locked", i.locked);
    metrics_keys(&mut f, &i.metrics_keys);
    f.opt("note", (!glif::note_survives(&i.note)).then(|| text(&i.note)));
    f.opt("smartProperties", glyphkeys::parts_lost(g).then(|| list(i.parts.iter().map(part_value).collect())));
    f.opt("sortName", optional(&i.sort_name));
    f.opt("sortNameKeep", optional(&i.sort_name_keep));
    f.opt("tags", (!i.tags.is_empty()).then(|| list(i.tags.iter().map(|t| text(t)).collect())));
    f.opt("topKerningGroup", optional(&g.kern_groups.top));
    f
}

/// Takes one of [`glyph_fields`]; `false` when it is not one.
fn set_glyph_field(g: &mut Glyph, key: &str, v: &Value) -> bool {
    fn put(slot: &mut Option<String>, v: &Value) -> bool {
        string(v).map(|t| *slot = Some(t)).is_some()
    }
    match key {
        "bottomKerningGroup" => put(&mut g.kern_groups.bottom, v),
        "case" => put(&mut g.info.case, v),
        "color" => {
            let c = color_of(v);
            let ok = c.is_some();
            if g.info.color.is_none() {
                g.info.color = c;
            }
            ok
        }
        "direction" => put(&mut g.info.direction, v),
        "extra" => add_extra(&mut g.extra, v),
        "lastChange" => {
            // A date the file states is a later one.
            let t = string(v);
            let ok = t.is_some();
            if g.info.last_change.is_none() {
                g.info.last_change = t;
            }
            ok
        }
        "locked" => v.as_bool().map(|b| g.info.locked = b).is_some(),
        "note" => {
            let Some(t) = string(v) else { return false };
            if glif::note_as_read(&t) == g.info.note {
                g.info.note = t;
            }
            true
        }
        "smartProperties" => {
            let Some(parts) = items_of(v, part_of) else { return false };
            if glyphkeys::parts_as_read(&parts) == Some(g.info.parts.clone()) {
                g.info.parts = parts;
            }
            true
        }
        "sortName" => put(&mut g.info.sort_name, v),
        "sortNameKeep" => put(&mut g.info.sort_name_keep, v),
        "tags" => items_of(v, string).map(|t| g.info.tags = t).is_some(),
        "topKerningGroup" => put(&mut g.kern_groups.top, v),
        _ => set_metrics_key(&mut g.info.metrics_keys, key, v),
    }
}

// ── layers ─────────────────────────────────────────────────────────────────────────────────────

/// What the files say of a layer without our entry.
struct Seen<'a> {
    /// The name a layer other than a master layer is read with; `None` when it is not known (an
    /// alternate layer's comes from a rule's glyph).
    name: Option<&'a str>,
    /// The layer's id comes back, from its UFO layer's lib or by itself.
    id: bool,
    /// The layer is an alternate layer that a designspace's rules bring back.
    alternate: bool,
    /// The layer is an intermediate layer that a designspace has a source for.
    source: bool,
}

/// A missing number of a list stands as `false`.
fn gaps(values: impl IntoIterator<Item = Option<f64>>) -> Value {
    list(values.into_iter().map(|v| v.map_or_else(unset, number)).collect())
}

fn gap(v: &Value) -> Option<Option<f64>> {
    if is_unset(v) { Some(None) } else { num(v).map(Some) }
}

/// The parts of a background that have no place in its own GLIF.
fn background_value(b: &Background) -> Option<Value> {
    let mut f = Fields::default();
    f.opt("annotations", annotations_value(&b.annotations));
    f.opt("extra", extra_value(&b.extra));
    f.opt("guides", guides_value(&b.guides));
    f.opt("hints", hints_value(&b.hints));
    f.opt("image", b.image.as_ref().and_then(image_value));
    (!f.0.is_empty()).then(|| f.value())
}

fn set_background(b: Option<&mut Background>, v: &Value, width: f64) -> bool {
    // A background another tool took out takes its data with it.
    let Some(b) = b else { return v.as_dict().is_some() };
    let rest = taken(v, |k, v| match k {
        "annotations" => items_of(v, annotation_of).map(|a| b.annotations = a).is_some(),
        "extra" => add_extra(&mut b.extra, v),
        "guides" => set_guides(&mut b.guides, v, Some(width)),
        "hints" => items_of(v, hint_of).map(|h| b.hints = h).is_some(),
        "image" => set_image(b.image.as_mut(), v),
        _ => false,
    });
    rest.is_none()
}

fn runs_value(runs: &[usize]) -> Option<Value> {
    runs.iter().map(|n| u32::try_from(*n).ok().map(|n| number(f64::from(n)))).collect::<Option<Vec<_>>>().map(list)
}

/// The numbers of a [`RUNS`] or [`ENTRY`] part: whole ones above 0, at most as many as a layer has runs.
fn runs_of(v: &Value) -> Option<Vec<usize>> {
    items_of(v, |n| super::place_of(n).filter(|n| *n > 0)).filter(|r| !r.is_empty() && r.len() <= MAX_RUNS)
}

/// The [`RUNS`] of the master layer `l` as a file states them, before the layer has taken its entry.
pub(crate) fn full_color_runs(l: &Layer) -> Option<Vec<usize>> {
    stated_runs(l, RUNS)
}

/// The [`ENTRY`] of the master layer `l`, as [`full_color_runs`].
pub(crate) fn full_color_entry(l: &Layer) -> Option<Vec<usize>> {
    stated_runs(l, ENTRY)
}

fn stated_runs(l: &Layer, part: &str) -> Option<Vec<usize>> {
    l.info.user_data.get(LAYER).filter(|_| l.is_master_layer()).and_then(Value::as_dict).and_then(|d| d.get(part)).and_then(runs_of)
}

/// The layer's data that its GLIF and glyphsLib's keys do not give back. `written` is the layer as the
/// files hold it. For a master layer, `runs` are its runs that the reader finds in the colour layer list
/// and `entry` the numbers of paints of the glyph's layers there.
fn layer_fields(font: &Font, l: &Layer, written: &Layer, seen: &Seen<'_>, runs: Option<&[usize]>, entry: Option<&[usize]>) -> Fields {
    let i = &*l.info;
    let a = &i.attrs;
    let mut f = Fields::default();
    if glyphkeys::own_annotations_lost(l) {
        f.opt("annotations", annotations_value(&i.annotations));
    }
    f.opt("attributeExtra", extra_value(&a.extra));
    if !seen.alternate && !a.axis_rules.is_empty() {
        f.put("axisRules", list(a.axis_rules.in_order(&font.axes).iter().map(|r| gaps([r.min, r.max])).collect()));
    }
    f.opt("background", i.background.as_ref().and_then(background_value));
    f.opt("color", i.color.as_ref().map(color_value));
    // Else the glyph's layer mapping or the colour layer list says it.
    f.opt("colorPalette", a.color_palette.filter(|_| written.info.attrs.color_palette.is_none()).map(palette_value));
    if !a.coordinates.is_empty() && !seen.source {
        f.put("coordinates", gaps(a.coordinates.in_order(&font.axes).iter().copied()));
    }
    f.opt("extra", extra_value(&l.extra));
    // Where the colour layer list paints a master layer, the list says it.
    f.flag("fullColor", a.full_color && !crate::colorglyphs::paints_master(written));
    f.opt(RUNS, runs.and_then(runs_value));
    f.opt(ENTRY, entry.and_then(runs_value));
    f.opt("guides", guides_value(&i.guides));
    if glyphkeys::own_hints_lost(l) {
        f.opt("hints", hints_value(&i.hints));
    }
    if !l.is_master_layer() && !seen.id {
        f.put("id", text(&l.id));
    }
    f.opt("image", i.image.as_ref().and_then(image_value));
    metrics_keys(&mut f, &i.metrics_keys);
    let name_back = if seen.alternate { i.name.as_deref().is_some_and(|n| !n.is_empty()) } else { i.name.as_deref() == seen.name };
    if !name_back {
        f.put("name", i.name.as_deref().map_or_else(unset, text));
        f.opt("nameInFile", seen.name.map(text));
    }
    f.opt("sbixSize", a.sbix_size.map(|s| number(f64::from(s))));
    let pole = |p: &SmartPole| {
        let mut f = Fields::default();
        f.put("property", text(&p.property));
        f.put("top", Value::Bool(p.top));
        f.value()
    };
    f.opt("smartPoles", (!a.smart_poles.is_empty()).then(|| list(a.smart_poles.iter().map(pole).collect())));
    f.flag("svg", a.svg);
    let master = font.masters.iter().find(|m| m.id == l.master);
    if i.vert_origin.is_some() && master.is_none_or(|m| ufo::has_no_ascender(font, m)) {
        f.opt("vertOrigin", i.vert_origin.map(number));
    }
    // A UFO with vertical metrics reads a missing height as 0 by itself.
    if i.vert_width == Some(0.0) && !(l.is_master_layer() && master.is_some_and(|m| ufo::states_vhea(font, m))) {
        f.put("vertWidth", number(0.0));
    }
    f.flag("visible", i.visible);
    f
}

/// A palette entry as the names of UFO layers have it: its index, 65535 for the text colour.
fn palette_value(p: PaletteEntry) -> Value {
    number(f64::from(match p {
        PaletteEntry::Index(i) => i,
        PaletteEntry::Foreground => u16::MAX,
    }))
}

fn palette_of(v: &Value) -> Option<PaletteEntry> {
    let index = word_of(v)?;
    Some(if index == u16::MAX { PaletteEntry::Foreground } else { PaletteEntry::Index(index) })
}

fn word_of(v: &Value) -> Option<u16> {
    let n = num(v).filter(|n| n.fract() == 0.0 && (0.0..=65535.0).contains(n))?;
    // In range and whole, so the conversion is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(n as u16)
}

/// The name of its UFO layer that the entry of `l` states: the writer gave it another than the layer's own.
pub(crate) fn name_in_file(l: &Layer) -> Option<&str> {
    l.info.user_data.get(LAYER)?.as_dict()?.get("nameInFile")?.as_str()
}

/// Whether the entry `v` of the master layer `l` is that of a UFO layer which a designspace makes a
/// source: only the entries of other layers than master layers have these parts.
fn of_ufo_layer(l: &Layer, v: &Value) -> bool {
    let says = |key: &str| v.as_dict().and_then(|d| d.get(key)).and_then(Value::as_str).is_some();
    l.is_master_layer() && (says("id") || says("nameInFile"))
}

/// Whether the source says itself what the part `key` of such an entry ([`of_ufo_layer`]) says:
/// the layer's id, name and place in the design space.
fn said_by_source(key: &str) -> bool {
    matches!(key, "coordinates" | "id" | "name" | "nameInFile")
}

/// Takes the parts of an entry into the layer `l`; the parts that are not understood come back.
/// `taken_ids` are the ids of the glyph's other layers and of the font's masters.
fn set_layer(l: &mut Layer, v: &Value, taken_ids: &HashSet<String>) -> Option<Value> {
    let in_file = v.as_dict().and_then(|d| d.get("nameInFile")).and_then(Value::as_str).map(str::to_string);
    let (width, master, of_layer) = (l.width, l.is_master_layer(), of_ufo_layer(l, v));
    // The id is set last: it is what tells a master layer.
    let mut id = None;
    let rest = taken(v, |k, v| {
        let i = &mut *l.info;
        match k {
            _ if of_layer && said_by_source(k) => false,
            "annotations" => {
                let Some(a) = items_of(v, annotation_of) else { return false };
                if glyphkeys::annotations_as_read(&a) == Some(i.annotations.clone()) {
                    i.annotations = a;
                }
                true
            }
            "attributeExtra" => add_extra(&mut i.attrs.extra, v),
            "axisRules" => {
                let rule = |v: &Value| match items_of(v, gap)?.as_slice() {
                    [min, max] => Some(AxisRule { min: *min, max: *max }),
                    _ => None,
                };
                items_of(v, rule).map(|r| i.attrs.axis_rules = PerAxis::as_read(r)).is_some()
            }
            "background" => set_background(i.background.as_mut(), v, width),
            "color" => color_of(v).map(|c| i.color = Some(c)).is_some(),
            "colorPalette" if !master => palette_of(v).map(|p| i.attrs.color_palette = i.attrs.color_palette.or(Some(p))).is_some(),
            "coordinates" if !master => items_of(v, gap).map(|c| i.attrs.coordinates = PerAxis::as_read(c)).is_some(),
            "extra" => add_extra(&mut l.extra, v),
            "fullColor" => v.as_bool().map(|b| i.attrs.full_color = b).is_some(),
            // The colour layer list was read with it.
            RUNS | ENTRY if master => runs_of(v).is_some(),
            "guides" => set_guides(&mut i.guides, v, Some(width)),
            "hints" => {
                let Some(h) = items_of(v, hint_of) else { return false };
                if plain_hints(&h) == plain_hints(&i.hints) {
                    // Another tool may have changed the PostScript stems in their own key.
                    let stems =
                        |h: &[Hint]| h.iter().filter(|h| is_ps(h)).filter_map(glyphkeys::hint_to_ufo).map(|(v, _)| canon(&v)).collect::<Vec<_>>();
                    if stems(&h) == stems(&i.hints) {
                        i.hints = h;
                    } else {
                        let read = std::mem::take(&mut i.hints);
                        i.hints = h.into_iter().filter(|h| !is_ps(h)).chain(read.into_iter().filter(is_ps)).collect();
                    }
                }
                true
            }
            "id" if !master => match v.as_str().filter(|t| glyphkeys::usable_id(t) && !taken_ids.contains(*t)) {
                Some(t) => {
                    id = Some(t.to_string());
                    true
                }
                None => false,
            },
            "image" => set_image(i.image.as_mut(), v),
            "name" => {
                if !is_unset(v) && v.as_str().is_none() {
                    return false;
                }
                // A UFO layer another tool renamed keeps its new name.
                if in_file.is_none() || i.name.is_none() || i.name == in_file {
                    i.name = string(v);
                }
                true
            }
            "nameInFile" => v.as_str().is_some(),
            "sbixSize" => word_of(v).map(|s| i.attrs.sbix_size = Some(s)).is_some(),
            "smartPoles" => {
                let pole = |v: &Value| {
                    let d = dict_of(v, &["property", "top"])?;
                    Some(SmartPole { property: string(d.get("property")?)?, top: d.get("top")?.as_bool()? })
                };
                items_of(v, pole).map(|p| i.attrs.smart_poles = p).is_some()
            }
            "svg" => v.as_bool().map(|b| i.attrs.svg = b).is_some(),
            "vertOrigin" => num(v).map(|n| i.vert_origin = i.vert_origin.or(Some(n))).is_some(),
            "vertWidth" => num(v).map(|n| i.vert_width = i.vert_width.or(Some(n))).is_some(),
            "visible" => v.as_bool().map(|b| i.visible = b).is_some(),
            _ => set_metrics_key(&mut i.metrics_keys, k, v),
        }
    });
    if let Some(id) = id {
        l.id = id;
    }
    rest
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

/// Makes an alternate layer an ordinary one: neither the colour layer list, which would take a
/// full-colour layer without rules, nor the glyph's layer mapping, which would take a palette layer,
/// nor a compiler that reads the UFO gives it a meaning.
fn without_rules(l: &mut Layer) {
    l.info.attrs.axis_rules.clear();
    l.info.attrs.full_color = false;
    l.info.attrs.color_palette = None;
}

/// Gives the layers a UFO would leave out a place in one: an alternate layer that no rule brings
/// back is written without its rules, and a layer without a name gets one.
fn make_room(font: &mut Font, doc: Doc<'_>, masters: &[String]) {
    let mut found: Vec<(usize, usize, bool, bool)> = Vec::new();
    // A colour layer the list cannot hold needs a UFO layer too.
    let settled = crate::colorsettle::settle(font).font;
    let view = settled.as_ref().unwrap_or(font);
    for (gi, g) in view.glyphs.iter().enumerate() {
        for (li, l) in g.layers.iter().enumerate().filter(|(_, l)| !l.is_master_layer() && masters.contains(&l.master)) {
            if doc == Doc::Designspace && designspace::alternate_comes_back(view, l) {
                continue;
            }
            let rules = !l.info.attrs.axis_rules.is_empty();
            let plain = if rules {
                let mut l = l.clone();
                without_rules(&mut l);
                Some(l)
            } else {
                None
            };
            let l = plain.as_ref().unwrap_or(l);
            let nameless = ufo::ufo_layer_name(view, l).is_none() && !ufo::in_color_list(view, l);
            if rules || nameless {
                found.push((gi, li, rules, nameless));
            }
        }
    }
    for (gi, li, rules, nameless) in found {
        if let Some(mut g) = font.glyphs.get_mut_at(gi)
            && let Some(l) = g.layers.get_mut(li)
        {
            if rules {
                without_rules(l);
            }
            if nameless {
                l.info.name = Some(UNNAMED.into());
                // Coordinates that cannot be written as a name.
                l.info.attrs.coordinates.clear();
            }
        }
    }
}

/// Puts the entries of the glyphs and layers of `font` into the layers' user data in `out`, a copy
/// with the same glyphs and layers.
pub(super) fn stow(font: &Font, out: &mut Font, doc: Doc<'_>) {
    let ids = lib_ids(font, doc);
    let plain = font.source.ufo_version != Some(2);
    if plain {
        make_room(out, doc, &ids);
    }
    let designspace = doc == Doc::Designspace;
    // The entries, by glyph, layer and key.
    let mut found: Vec<(usize, usize, &'static str, Fields)> = Vec::new();
    let mut marked: Vec<(usize, usize)> = Vec::new();
    {
        // The layers as the writer takes them: which go to the colour layer list is settled first.
        let settled = crate::colorsettle::settle(out).font;
        let made = settled.as_ref().unwrap_or(out);
        let mut names: HashMap<*const Layer, String> = HashMap::new();
        if plain {
            // The glyphs are shared with `made`, and so are the layers the names are for.
            let placed = if designspace { designspace::placed_layer_sources(made).ok().flatten() } else { None };
            let view = placed.as_ref().unwrap_or(made);
            let mut sources = if designspace { designspace::layer_sources(view) } else { HashMap::new() };
            for m in libs(view, doc).into_iter().filter_map(|i| view.masters.get(i)) {
                names.extend(ufo::layer_names(view, m, sources.remove(&m.id).unwrap_or_default()));
            }
        }
        // The id every layer of a UFO layer has, which its lib then holds.
        let mut shared: HashMap<(&str, &str), Option<&str>> = HashMap::new();
        for l in made.glyphs.iter().flat_map(|g| &g.layers).filter(|l| !l.is_master_layer()) {
            if let Some(n) = names.get(&std::ptr::from_ref(l)) {
                let slot = shared.entry((l.master.as_str(), n.as_str())).or_insert(Some(l.id.as_str()));
                if *slot != Some(l.id.as_str()) {
                    *slot = None;
                }
            }
        }
        let alternates = if designspace { designspace::alternate_ids(font) } else { Vec::new() };
        let records = crate::colorglyphs::records(made);
        for (gi, (g, new)) in font.glyphs.iter().zip(made.glyphs.iter()).enumerate() {
            if let Some(li) = data_layer(g, &ids)
                && let Some(l) = g.layers.get(li)
            {
                found.push((gi, li, GLYPH, glyph_fields(font, g, l)));
            }
            for (li, (l, written)) in g.layers.iter().zip(&new.layers).enumerate() {
                let alternate = !l.is_master_layer() && designspace && designspace::alternate_comes_back(font, l);
                let name = names.get(&std::ptr::from_ref(written)).map(String::as_str);
                let has_file =
                    if l.is_master_layer() { ids.contains(&l.master) || designspace } else { alternate && ids.contains(&l.master) || name.is_some() };
                if !has_file {
                    continue;
                }
                let id = if alternate {
                    alternates.iter().any(|(glyph, id, back)| *glyph == g.name && *id == l.id && *back == l.id)
                } else {
                    name.is_some_and(|n| {
                        l.id == glyphkeys::synthetic_id(&l.master, n)
                            || glyphkeys::usable_id(&l.id) && shared.get(&(l.master.as_str(), n)).copied().flatten() == Some(l.id.as_str())
                    })
                };
                let source =
                    designspace && designspace::intermediate_comes_back(made, written) && ufo::ufo_layer_name(made, written).as_deref() == name;
                let seen = Seen { name: name.filter(|_| !l.is_master_layer()), id, alternate, source };
                let runs = records.masters.get(&(gi, li)).map(Vec::as_slice);
                let entry = records.entries.get(&(gi, l.master.as_str())).filter(|_| l.is_master_layer()).map(Vec::as_slice);
                found.push((gi, li, LAYER, layer_fields(font, l, written, &seen, runs, entry)));
                // On the layer of a source the mark of a background would make a reader leave the layer out of it.
                if (source || l.is_master_layer()) && !l.is_background_layer() && l.info.user_data.get(DRAWING_LAYER).is_some() {
                    marked.push((gi, li));
                }
            }
        }
    }
    for (gi, li) in marked {
        if let Some(mut g) = out.glyphs.get_mut_at(gi)
            && let Some(l) = g.layers.get_mut(li)
        {
            set_entry(&mut l.info.user_data.0, DRAWING_LAYER, None);
        }
    }
    for (gi, li, key, fields) in found.into_iter().filter(|f| !f.3.0.is_empty()) {
        if let Some(mut g) = out.glyphs.get_mut_at(gi)
            && let Some(l) = g.layers.get_mut(li)
        {
            let v = with_rest(Some(fields.value()), l.info.user_data.get(key));
            set_entry(&mut l.info.user_data.0, key, v);
        }
    }
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

/// Puts the entries of the layers' user data back into the glyphs and layers; what is damaged or
/// unknown stays and is named in `bad`.
pub(super) fn unstow(font: &mut Font, bad: &mut Vec<String>) {
    let has = |l: &Layer, key: &str| l.info.user_data.get(key).is_some();
    let found: Vec<usize> =
        font.glyphs.iter().enumerate().filter(|(_, g)| g.layers.iter().any(|l| has(l, GLYPH) || has(l, LAYER))).map(|(i, _)| i).collect();
    let masters: HashSet<String> = font.masters.iter().map(|m| m.id.clone()).collect();
    for gi in found {
        let Some(mut guard) = font.glyphs.get_mut_at(gi) else { continue };
        let g: &mut Glyph = &mut guard;
        let mut ids: HashSet<String> = g.layers.iter().map(|l| l.id.clone()).chain(masters.iter().cloned()).collect();
        let mut done = false;
        for li in 0..g.layers.len() {
            let Some(v) = g.layers.get(li).and_then(|l| l.info.user_data.get(GLYPH)).cloned() else { continue };
            // Another master's copy of the entry stays with its layer.
            let rest = if done { Some(v) } else { taken(&v, |k, v| set_glyph_field(g, k, v)) };
            done = true;
            if let Some(rest) = &rest {
                bad.extend(super::rest_names(GLYPH, rest).into_iter().map(|n| format!("{n} of glyph `{}`", g.name)));
            }
            if let Some(l) = g.layers.get_mut(li) {
                set_entry(&mut l.info.user_data.0, GLYPH, rest);
            }
        }
        g.info.tidy();
        let name = g.name.clone();
        for l in &mut g.layers {
            if let Some(v) = l.info.user_data.get(LAYER).cloned() {
                let of_layer = of_ufo_layer(l, &v);
                let rest = set_layer(l, &v, &ids);
                ids.insert(l.id.clone());
                let damaged = rest.as_ref().and_then(|r| taken(r, |k, _| of_layer && said_by_source(k)));
                if let Some(rest) = &damaged {
                    bad.extend(super::rest_names(LAYER, rest).into_iter().map(|n| format!("{n} of glyph `{name}`")));
                }
                set_entry(&mut l.info.user_data.0, LAYER, rest);
            }
            l.info.tidy();
        }
    }
}
