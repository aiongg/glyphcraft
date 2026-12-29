//! GlyphCraft's own lib keys: the font, master and instance data that no UFO file, designspace
//! element or glyphsLib key holds, so that a document saved as a UFO or a designspace and opened
//! again is the document that was saved (`docs/spec/30-source-formats.md` § 3.1a has every key and
//! its form).
//!
//! Font data goes to the default source's `lib.plist`, a master's to its own UFO's, an instance's
//! to its element's `<lib>` (in a UFO of its own: to the lib too), and a glyph's to the lib of its
//! GLIF in the default source. Other tools keep keys they do not know.
//!
//! **Only what is needed.** [`stow`] writes the font without its glyphs, reads it back, and stores
//! what came back differently ([`records`]). A document the files hold entirely gets no key.
//!
//! **The file wins.** [`unstow`] puts the stored data back, writes and reads that the same way, and
//! compares the result with what the file says: where they differ, another tool changed the file,
//! and its value replaces ours. An entry that is damaged, or that a newer version wrote, stays in
//! the lib's user data and is reported; it never keeps a file from opening.
//!
//! **An unedited save changes nothing.** What this version would store otherwise than the file has
//! it is remembered at opening ([`READ_AS`]), and the file's form stays until the data is edited.

mod codec;
mod features;
mod layers;
mod zones;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::axes::{AXIS_MAPPINGS, ORIGIN, ORIGIN_BY_NAME, ORIGIN_READ, design_value, named_origin};
use glyphcraft_model::master_lists::{are_stated_whole, is_list_part, merged_names, other_languages, states_records};
use glyphcraft_model::{
    Axis, Family, Font, FontInfo, Glyph, GlyphTable, Instance, KernContext, KernFirst, KernTable, Keyed, Master, MasterKerning, MetricDef, MetricId,
    MetricValue, NumberDef, Param, PerAxis, Property, StemDef, StemId, metric, side_group, ufo_side,
};
use glyphcraft_plist::{Dict, Str, Value};

use crate::fontinfo::number;
use crate::ufo::{self, FilesFrom};
use crate::{designspace, libkeys};
use codec::{
    Def, Fields, INSTANCE_ORDER, INSTANCE_PARAMS, INSTANCE_PROPERTIES, Item, MAX_LIST, Metric, axes_of, axes_value, changed_names, defs_of,
    defs_value, extra_of, extra_value, instance_fields, items_of, list, list_of, list_value, location_of, location_value, num, pairs_of, pairs_value,
    same_defs, same_list, set_instance_field, set_setting, settings_fields, string, take_theirs, text, values_for, zones_of, zones_value,
};
pub(crate) use layers::{full_color_entry, full_color_runs, name_in_file};
use zones::{BLUE_LISTS, STEM_LISTS, give_to_masters, sets_list};

// The font's, in the default source.
const SETTINGS: &str = "com.glyphcraft.settings";
const FONT_PARAMS: &str = "com.glyphcraft.font.customParameters";
const FONT_PROPERTIES: &str = "com.glyphcraft.font.properties";
const DATE: &str = "com.glyphcraft.font.date";
const FONT_EXTRA: &str = "com.glyphcraft.font.extra";
/// The axes' extra data, in a designspace: its `<axis>` elements have no lib.
const AXIS_EXTRA: &str = "com.glyphcraft.font.axes";
const FEATURES: &str = "com.glyphcraft.features";
const CONTEXTUAL: &str = "com.glyphcraft.kerning.contextual";
const FLIPPED: &str = "com.glyphcraft.kerning.flippedGlyphs";
// The font's, in a UFO of its own.
const AXES: &str = "com.glyphcraft.axes";
const INSTANCES: &str = "com.glyphcraft.instances";
// A master's.
const MASTER: &str = "com.glyphcraft.master";
const MASTER_PARAMS: &str = "com.glyphcraft.master.customParameters";
const MASTER_PROPERTIES: &str = "com.glyphcraft.master.properties";
const METRICS: &str = "com.glyphcraft.metrics";
const ZONES: &str = "com.glyphcraft.alignmentZones";
const STEMS: &str = "com.glyphcraft.stems";
const NUMBERS: &str = "com.glyphcraft.numbers";
const GUIDES: &str = "com.glyphcraft.guides";
const RIGHT_TO_LEFT: &str = "com.glyphcraft.kerning.rightToLeft";
const VERTICAL: &str = "com.glyphcraft.kerning.vertical";
/// An instance's, in its element's lib.
const INSTANCE: &str = "com.glyphcraft.instance";

/// Every key of a `lib.plist`.
const LIB_KEYS: [&str; 21] = [
    SETTINGS,
    FONT_PARAMS,
    FONT_PROPERTIES,
    DATE,
    FONT_EXTRA,
    AXIS_EXTRA,
    FEATURES,
    CONTEXTUAL,
    FLIPPED,
    AXES,
    INSTANCES,
    MASTER,
    MASTER_PARAMS,
    MASTER_PROPERTIES,
    METRICS,
    ZONES,
    STEMS,
    NUMBERS,
    GUIDES,
    RIGHT_TO_LEFT,
    VERTICAL,
];

/// The keys of the font's own data, which one source of a designspace holds.
const FONT_KEYS: [&str; 9] = [SETTINGS, FONT_PARAMS, FONT_PROPERTIES, DATE, FONT_EXTRA, AXIS_EXTRA, FEATURES, CONTEXTUAL, FLIPPED];

/// The font's record (UFO family) of the entries a file has in another form than this version
/// stores: owner → key → `{"now": what this version stores, "file": what the file has}`, either
/// left out for none.
const READ_AS: &str = "ownKeysReadAs";
/// The parameters a designspace document holds as elements; their values are compared there.
const IN_DOCUMENT: [&str; 2] = [AXIS_MAPPINGS, ORIGIN];
/// The most entries a warning names.
const MAX_NAMED: usize = 10;

/// The files a font is written to or read from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Doc<'a> {
    /// The document as one UFO, that of its only master.
    Ufo(&'a str),
    /// One master of a document that stays elsewhere, as a UFO.
    Part(&'a str),
    Designspace,
}

impl Doc<'_> {
    /// The font parameters whose value the document states whatever ours is. (It states the origin too, but
    /// by a master of its own naming: [`with_origins`].)
    fn elsewhere_in_font(self) -> &'static [&'static str] {
        if self == Doc::Designspace { &[AXIS_MAPPINGS] } else { &[] }
    }

    /// The parameters whose values another part of the files holds.
    fn elsewhere(self) -> &'static [&'static str] {
        if self == Doc::Designspace { &IN_DOCUMENT } else { &[] }
    }
}

fn is_own(key: &str) -> bool {
    LIB_KEYS.contains(&key)
}

/// Whether a master is a layer of another source's UFO, which has no lib of its own.
fn is_layer(m: &Master) -> bool {
    m.extra.get(Family::Designspace, "layer").is_some()
}

/// The masters with a `lib.plist` in `doc`, by place.
fn libs(font: &Font, doc: Doc<'_>) -> Vec<usize> {
    let has = |m: &Master| match doc {
        Doc::Ufo(id) | Doc::Part(id) => m.id == id,
        Doc::Designspace => !is_layer(m),
    };
    font.masters.iter().enumerate().filter(|(_, m)| has(m)).map(|(i, _)| i).collect()
}

/// The master whose lib holds the font's data.
fn default_lib(font: &Font, doc: Doc<'_>) -> Option<usize> {
    let all = libs(font, doc);
    let id = libkeys::default_id(font);
    all.iter().copied().find(|i| font.masters.get(*i).is_some_and(|m| m.id == id)).or(all.first().copied())
}

/// Whether `doc` is the whole document in one UFO, whose lib then holds the axes and instances.
fn holds_family(font: &Font, doc: Doc<'_>) -> bool {
    matches!(doc, Doc::Ufo(_)) && font.masters.len() == 1
}

// ── what the files give back ───────────────────────────────────────────────────────────────────

/// The font without its glyphs, kerning, feature code, files and our own keys, to be written and
/// read for what the files hold of the rest. Of the kept property lists, what those need goes too.
fn skeleton(font: &Font, doc: Doc<'_>) -> Font {
    const DROPPED: [&str; 9] = [
        "groups.plist",
        "kerning.plist",
        "layercontents.plist",
        "contents",
        "layerinfo",
        "missingLayers",
        "skippedGlifs",
        "features.fea",
        ufo::FEATURES_KEY,
    ];
    let family = holds_family(font, doc) || doc == Doc::Designspace;
    let mut f = font.clone();
    f.glyphs = GlyphTable::default();
    f.kerning = Arc::default();
    f.features = Arc::default();
    f.groups = Arc::default();
    f.files = Arc::default();
    f.bitmap_strikes = Arc::default();
    f.display_strings = Arc::default();
    if f.extra.get(Family::Ufo, READ_AS).is_some() {
        Arc::make_mut(&mut f.extra).remove(Family::Ufo, READ_AS);
    }
    if !family {
        f.axes = Default::default();
        f.instances = Arc::default();
    }
    if f.instances.iter().any(|i| i.user_data.get(INSTANCE).is_some()) {
        for i in Arc::make_mut(&mut f.instances) {
            i.user_data.0.entries.retain(|(k, _)| k.as_str() != INSTANCE);
        }
    }
    let masters = Arc::make_mut(&mut f.masters);
    if let Doc::Ufo(id) | Doc::Part(id) = doc {
        masters.retain(|m| m.id == id);
    }
    let per_glyph = |k: &str| k.starts_with("com.schriftgestaltung.Glyphs.glyphUserData.") || k.starts_with("com.schriftgestaltung.layerOrder");
    let listed = |k: &str| {
        [
            "public.glyphOrder",
            "public.skipExportGlyphs",
            "public.postscriptNames",
            "public.openTypeCategories",
            glyphcraft_model::VARIATION_SEQUENCES_KEY,
        ]
        .contains(&k)
    };
    for m in masters {
        m.user_data.0.entries.retain(|(k, _)| !is_own(k.as_str()) && !per_glyph(k.as_str()));
        m.extra.retain(|e| e.family != Family::Ufo || !DROPPED.contains(&e.key.as_str()));
        if let Some(Value::Dict(lib)) = m.extra.get(Family::Ufo, "lib.plist") {
            let kept = lib.entries.iter().filter(|(k, _)| !is_own(k.as_str()) && !per_glyph(k.as_str()) && !listed(k.as_str())).cloned().collect();
            m.extra.insert(Family::Ufo, "lib.plist", Value::Dict(Dict { entries: kept, ..Default::default() }));
        }
    }
    f
}

/// `font` written to the files of `doc` and read again, without our own keys being looked at.
fn trip(font: &Font, doc: Doc<'_>) -> Option<Font> {
    let (back, instances) = match doc {
        Doc::Ufo(_) | Doc::Part(_) => (ufo::read_plain(&ufo::write_plain(font).ok()?).ok()?.0, 0),
        Doc::Designspace => {
            let w = designspace::write_plain(font).ok()?;
            (designspace::read_sources_plain(&w.document, &w.ufos).ok()?, font.instances.len())
        }
    };
    (back.masters.len() == font.masters.len() && back.instances.len() == instances).then_some(back)
}

/// What the files of `doc` give back of `font`, without our keys.
fn visible(font: &Font, doc: Doc<'_>) -> Option<Font> {
    trip(&skeleton(font, doc), doc)
}

/// The master of `back`, read from the files of `doc`, that is the font's master `i`.
fn back_master<'a>(back: &'a Font, i: usize, doc: Doc<'_>) -> Option<&'a Master> {
    back.masters.get(if doc == Doc::Designspace { i } else { 0 })
}

/// What [`AXIS_EXTRA`] holds: the axes' names, tags and extra data, when any has extra data.
fn axis_extras(axes: &[Axis]) -> Option<Value> {
    if axes.iter().all(|a| extra_value(&a.extra).is_none()) {
        return None;
    }
    let bare: Vec<Axis> =
        axes.iter().map(|a| Axis { name: a.name.clone(), tag: a.tag.clone(), extra: a.extra.clone(), ..Default::default() }).collect();
    axes_value(&bare)
}

/// Gives `axes` the extra data of `kept`, read from [`AXIS_EXTRA`]: each entry's to the axis with its
/// name and tag, else to one with its name or its tag, for one that another tool renamed.
fn give_axis_extras(axes: &mut [Axis], kept: Vec<Axis>) {
    let mut given: HashSet<usize> = HashSet::new();
    let (mut rest, mut found) = (Vec::new(), Vec::new());
    for k in kept {
        match axes.iter().enumerate().find(|(i, a)| !given.contains(i) && a.name == k.name && a.tag == k.tag) {
            Some((i, _)) => {
                given.insert(i);
                found.push((i, k));
            }
            None => rest.push(k),
        }
    }
    for k in rest {
        let renamed = |a: &Axis| (!k.name.is_empty() && a.name == k.name) || (!k.tag.is_empty() && a.tag == k.tag);
        if let Some(i) = axes.iter().enumerate().find(|(i, a)| !given.contains(i) && renamed(a)).map(|(i, _)| i) {
            given.insert(i);
            found.push((i, k));
        }
    }
    for (i, k) in found {
        if let Some(a) = axes.get_mut(i) {
            k.extra.iter().for_each(|e| a.extra.insert(e.family, e.key.clone(), e.value.clone()));
        }
    }
}

// ── writing: what the files lose ───────────────────────────────────────────────────────────────

/// The entries to store: per master and per instance (by place), key → value.
#[derive(Clone, Debug, Default, PartialEq)]
struct Records {
    masters: BTreeMap<usize, BTreeMap<&'static str, Value>>,
    instances: BTreeMap<usize, Value>,
}

impl Records {
    fn put(&mut self, master: usize, key: &'static str, v: Option<Value>) {
        if let Some(v) = v {
            self.masters.entry(master).or_default().insert(key, v);
        }
    }

    /// Whether some master has an entry for one of `keys`.
    fn any(&self, keys: &[&str]) -> bool {
        self.masters.values().any(|m| keys.iter().any(|k| m.contains_key(k)))
    }
}

/// The items of `back` that the comparison with `ours` is about: what a document states by itself
/// ([`IN_DOCUMENT`]) is no difference.
fn comparable<'a>(ours: &[Param], back: &'a [Param], doc: Doc<'_>) -> Cow<'a, [Param]> {
    let made = |p: &Param| doc.elsewhere().contains(&p.name.as_str()) && !ours.iter().any(|o| o.name == p.name);
    if back.iter().any(made) { Cow::Owned(back.iter().filter(|p| !made(p)).cloned().collect()) } else { Cow::Borrowed(back) }
}

/// The parameters and properties of `back`, a master read from its file, as a version before
/// [`glyphcraft_model::master_lists`] read them: without the parts of a list that the font (`info`) has too or that say none, and
/// with a name that differs from the font's in some language. `ours` is the document's own.
fn as_older(info: &FontInfo, ours: &Master, back: &Master) -> (Vec<Param>, Vec<Property>) {
    let empty = |v: &Value| glyphcraft_model::param_flag(v) == Some(false) || v.as_array().is_some_and(|a| a.items.is_empty());
    let same = |p: &Param| info.params.all(&p.name).eq(back.params.all(&p.name));
    let is_part = |p: &Param| is_list_part(&p.name);
    let params = back.params.0.iter().filter(|p| !is_part(p) || !empty(&p.value) && !same(p)).cloned().collect();
    let merged = merged_names(&info.properties, &back.properties, states_records(&back.properties, &back.params));
    // Our names that say what the file does are the ones it was read with. A language that no record can hold is not in the file.
    let in_file = |p: &Property| other_languages(p).all(|l| glyphcraft_model::LANGUAGES.iter().any(|(tag, _)| *tag == l.language));
    let kept = ours.properties.0.iter().filter(|p| in_file(p) && merged.get(&p.key).is_some_and(|q| p.default_value() == q.default_value()));
    let mut properties: Vec<Property> = kept.cloned().collect();
    let more: Vec<Property> = back.properties.0.iter().filter(|p| !properties.iter().any(|q| q.key == p.key)).cloned().collect();
    properties.extend(more);
    (params, properties)
}

fn params_record(ours: &[Param], back: &[Param], doc: Doc<'_>) -> Option<Value> {
    let back = comparable(ours, back, doc);
    if same_list(ours, &back, doc.elsewhere()) { None } else { list_value(ours, &back, doc.elsewhere()) }
}

/// [`params_record`] of the font's own parameters.
fn font_params_record(font: &Font, back: &[Param], doc: Doc<'_>) -> Option<Value> {
    let ours: &[Param] = &font.info.params.0;
    let back = comparable(ours, back, doc);
    let elsewhere = doc.elsewhere_in_font();
    if same_list(ours, &back, elsewhere) { None } else { list_value(ours, &with_origins(font, &back, doc), elsewhere) }
}

/// The font parameters `params` a file gives, with the origin parameters a designspace's default
/// source stands for, whether or not the reader names it. An entry of ours that names this master
/// has no value, so it follows the default source where another tool moves or renames it.
fn with_origins<'a>(font: &Font, params: &'a [Param], doc: Doc<'_>) -> Cow<'a, [Param]> {
    if doc != Doc::Designspace {
        return Cow::Borrowed(params);
    }
    let id = libkeys::default_id(font);
    let Some(default) = font.masters.iter().find(|m| m.id == id) else { return Cow::Borrowed(params) };
    let mut out: Vec<Param> = params.iter().filter(|p| p.name != ORIGIN && p.name != ORIGIN_BY_NAME).cloned().collect();
    out.push(Param::new(ORIGIN, text(&id)));
    // The older parameter means the first master of its name.
    if font.masters.iter().find(|m| m.name == default.name).is_some_and(|m| m.id == id) {
        out.push(Param::new(ORIGIN_BY_NAME, text(&default.name)));
    }
    Cow::Owned(out)
}

fn properties_record(ours: &[Property], back: &[Property]) -> Option<Value> {
    if same_list(ours, back, &[]) { None } else { list_value(ours, back, &[]) }
}

/// The entries of `fields` that `back` does not have the same.
fn differing(mut fields: Fields, back: &Fields) -> Fields {
    fields.0.retain(|k, v| back.0.get(k) != Some(&*v));
    fields
}

fn metric_defs(defs: &[MetricDef]) -> Vec<Metric> {
    defs.iter().cloned().map(Metric).collect()
}

/// A master's fields with no list of their own: its flag, and the name parts and icon a lib key
/// reads back as not stated.
fn master_fields(m: &Master, axes: Option<&[Axis]>) -> Fields {
    let mut f = Fields::default();
    f.opt("extra", extra_value(&m.extra));
    f.opt("customName", m.name_parts.custom.as_deref().map(text));
    f.opt("iconName", m.icon.as_deref().map(text));
    f.opt("location", axes.map(|axes| location_value(&m.location.in_order(axes), axes.len())));
    f.flag("visible", m.visible);
    f.opt("weight", m.name_parts.weight.as_deref().map(text));
    f.opt("width", m.name_parts.width.as_deref().map(text));
    f
}

/// The places of the instances as a designspace lists them: the static ones, then the variable
/// fonts.
fn document_order(instances: &[Instance]) -> Vec<usize> {
    let variable = |i: &usize| instances.get(*i).is_some_and(|i| i.kind.as_deref() == Some("variable"));
    let (variables, statics): (Vec<usize>, Vec<usize>) = (0..instances.len()).partition(variable);
    statics.into_iter().chain(variables).collect()
}

/// An instance's entry, given what the files say of it; `None` when they say everything.
fn instance_record(i: &Instance, back: &Instance, (axes, whole): (&[Axis], bool), place: Option<usize>, in_element: bool) -> Option<Value> {
    let mut mine = differing(instance_fields(i, axes, whole), &instance_fields(back, axes, whole));
    if in_element {
        // The element's lib is the user data.
        mine.0.remove("userData");
    }
    if !same_list(&i.params.0, &back.params.0, &[]) {
        mine.opt(INSTANCE_PARAMS, list_value(&i.params.0, &back.params.0, &[]));
    }
    if !same_list(&i.properties.0, &back.properties.0, &[]) {
        mine.opt(INSTANCE_PROPERTIES, list_value(&i.properties.0, &back.properties.0, &[]));
    }
    mine.opt(INSTANCE_ORDER, place.and_then(|p| u32::try_from(p).ok()).map(|p| number(f64::from(p))));
    (!mine.0.is_empty()).then(|| mine.value())
}

/// What `back`, read from the files of `doc`, lacks of `font`. (The kerning and the feature code
/// are not in `back`; [`kerning_records`] and [`features::record`] have them.)
fn records(font: &Font, back: &Font, doc: Doc<'_>) -> Records {
    let mut out = Records::default();
    let Some(default) = default_lib(font, doc) else { return out };
    let masters: Vec<(usize, &Master, &Master)> =
        libs(font, doc).into_iter().filter_map(|i| Some((i, font.masters.get(i)?, back_master(back, i, doc)?))).collect();
    let info = &font.info;
    let settings = differing(settings_fields(&info.settings), &settings_fields(&back.info.settings));
    out.put(default, SETTINGS, (!settings.0.is_empty()).then(|| settings.value()));
    out.put(default, FONT_PARAMS, font_params_record(font, &back.info.params.0, doc));
    out.put(default, FONT_PROPERTIES, properties_record(&info.properties.0, &back.info.properties.0));
    if info.date != back.info.date {
        out.put(default, DATE, Some(info.date.as_deref().map_or(Value::Bool(false), text)));
    }
    let extra = extra_value(&font.extra);
    if extra != extra_value(&back.extra) {
        out.put(default, FONT_EXTRA, extra);
    }
    if doc == Doc::Designspace {
        let extras = axis_extras(&font.axes);
        if extras != axis_extras(&back.axes) {
            out.put(default, AXIS_EXTRA, extras);
        }
    }
    let family = holds_family(font, doc);
    if family {
        if !font.axes.is_empty() {
            out.put(default, AXES, axes_value(&font.axes));
        }
        if !font.instances.is_empty() && font.instances.len() <= MAX_LIST {
            let plain = Instance::default();
            let items = font
                .instances
                .iter()
                .map(|i| instance_record(i, &plain, (&font.axes, false), None, false).unwrap_or_else(|| Fields::default().value()));
            out.put(default, INSTANCES, Some(list(items.collect())));
        }
    }
    // The definitions go into every lib, so that each UFO says what its values are.
    let (metrics, back_metrics) = (metric_defs(&font.metrics), metric_defs(&back.metrics));
    let metrics_differ = !same_defs(&metrics, &back_metrics)
        || masters.iter().any(|(_, m, b)| m.metric_values.in_order(&font.metrics) != b.metric_values.in_order(&back.metrics));
    let stems_differ = !same_defs(&font.stems, &back.stems)
        || masters.iter().any(|(_, m, b)| m.stem_values.in_order(&font.stems) != b.stem_values.in_order(&back.stems));
    let numbers_differ = !same_defs(&font.numbers, &back.numbers)
        || masters.iter().any(|(_, m, b)| m.number_values.in_order(&font.numbers) != b.number_values.in_order(&back.numbers));
    for (i, m, b) in masters {
        let axes = (family || doc == Doc::Designspace).then_some(&*font.axes).filter(|axes| !axes.is_empty());
        let mut fields = differing(master_fields(m, axes), &master_fields(b, axes));
        // The files give no location: a UFO never, a designspace without axes neither.
        if (family || doc == Doc::Designspace) && b.location.is_empty() && !m.location.is_empty() {
            fields.put("location", location_value(&m.location.in_order(&font.axes), 0));
        }
        out.put(i, MASTER, (!fields.0.is_empty()).then(|| fields.value()));
        if are_stated_whole(font) {
            out.put(i, MASTER_PARAMS, params_record(&m.params.0, &b.params.0, doc));
            out.put(i, MASTER_PROPERTIES, properties_record(&m.properties.0, &b.properties.0));
        } else {
            let (params, properties) = as_older(&back.info, m, b);
            out.put(i, MASTER_PARAMS, params_record(&m.params.0, &params, doc));
            out.put(i, MASTER_PROPERTIES, properties_record(&m.properties.0, &properties));
        }
        if metrics_differ {
            out.put(i, METRICS, defs_value(&metrics, &m.metric_values.in_order(&font.metrics)));
        }
        if m.zones != b.zones {
            out.put(i, ZONES, zones_value(&m.zones));
        }
        if stems_differ {
            out.put(i, STEMS, defs_value(&font.stems, &m.stem_values.in_order(&font.stems)));
        }
        let guides = layers::guides_value(&m.guides);
        if guides != layers::guides_value(&b.guides) {
            out.put(i, GUIDES, guides);
        }
        if numbers_differ {
            out.put(i, NUMBERS, defs_value(&font.numbers, &m.number_values.in_order(&font.numbers)));
        }
    }
    if doc == Doc::Designspace {
        let order = document_order(&font.instances);
        let moved = order.iter().enumerate().any(|(n, i)| n != *i);
        for (n, i) in order.iter().enumerate() {
            let (Some(inst), Some(b)) = (font.instances.get(*i), back.instances.get(n)) else { continue };
            if let Some(v) = instance_record(inst, b, (&font.axes, true), moved.then_some(*i), true) {
                out.instances.insert(*i, v);
            }
        }
    }
    out
}

// ── kerning ────────────────────────────────────────────────────────────────────────────────────

/// The side of a right-to-left pair as a left-to-right table names it, and back.
fn flip(side: &str) -> String {
    for (a, b) in [("@MMK_L_", "@MMK_R_"), ("public.kern1.", "public.kern2.")] {
        if let Some(g) = side.strip_prefix(a) {
            return format!("{b}{g}");
        }
        if let Some(g) = side.strip_prefix(b) {
            return format!("{a}{g}");
        }
    }
    side.to_string()
}

/// A side as `kerning.plist` names it.
fn file_side(side: &str) -> String {
    ufo_side(side).into_owned()
}

/// The glyphs right-to-left pairs are about, by name or through a group, that are in a group: their
/// two groups change places in `groups.plist`, as glyphsLib writes them (`builder/groups.py`,
/// `_get_glyphs_with_rtl_kerning`).
fn flipped_glyphs(font: &Font, masters: &[String]) -> Vec<String> {
    let mut names: HashSet<&str> = HashSet::new();
    let (mut lefts, mut rights): (HashSet<&str>, HashSet<&str>) = (HashSet::new(), HashSet::new());
    let sides = font.kerning.rtl.0.iter().filter(|m| masters.contains(&m.master)).flat_map(|m| &m.firsts);
    for side in sides.flat_map(|f| std::iter::once(f.first.as_str()).chain(f.seconds.iter().map(|(s, _)| s.as_str()))) {
        match side_group(side) {
            Some(g) if side.starts_with("@MMK_R_") || side.starts_with("public.kern2.") => lefts.insert(g),
            Some(g) => rights.insert(g),
            None => names.insert(side),
        };
    }
    let in_pairs = |g: &Glyph| {
        let k = &g.kern_groups;
        names.contains(g.name.as_str())
            || k.left.as_deref().is_some_and(|g| lefts.contains(g))
            || k.right.as_deref().is_some_and(|g| rights.contains(g))
    };
    let grouped = |g: &Glyph| g.kern_groups.left.is_some() || g.kern_groups.right.is_some();
    font.glyphs.iter().filter(|g| grouped(g) && in_pairs(g)).map(|g| g.name.clone()).collect()
}

fn flip_groups(font: &mut Font, glyphs: &[String]) {
    for name in glyphs {
        if let Some(mut g) = font.glyphs.get_mut(name) {
            let k = &mut g.kern_groups;
            std::mem::swap(&mut k.left, &mut k.right);
        }
    }
}

/// `rtl` with sides that [`flip`] gives the names of the file's groups: a UFO's, or the reference's where
/// `groups`, those of the file as read, has the group under that name.
fn named_as_in_file(rtl: &[KernFirst], groups: &Dict) -> Vec<KernFirst> {
    let groups = groups.lookup();
    let named = |side: &str| {
        let flipped = flip(side);
        if groups.contains_key(flipped.as_str()) { side.to_string() } else { flip(&file_side(&flipped)) }
    };
    rtl.iter().map(|f| KernFirst { first: named(&f.first), seconds: f.seconds.iter().map(|(s, v)| (named(s), *v)).collect() }).collect()
}

/// Puts one master's right-to-left pairs among its left-to-right ones, their sides changed over,
/// as glyphsLib writes them (`builder/kerning.py`). Where both tables have a pair, the file gets the
/// right-to-left value; the other values are returned, spelled as the left-to-right table spells
/// them.
fn merge_pairs(ltr: &mut Vec<KernFirst>, rtl: &[KernFirst]) -> Vec<KernFirst> {
    let mut hidden: Vec<KernFirst> = Vec::new();
    let mut firsts: HashMap<String, usize> = ltr.iter().enumerate().map(|(i, f)| (file_side(&f.first), i)).collect();
    for f in rtl {
        let first = flip(&f.first);
        let at = *firsts.entry(file_side(&first)).or_insert_with(|| {
            ltr.push(KernFirst { first: first.clone(), seconds: Vec::new() });
            ltr.len() - 1
        });
        let Some(target) = ltr.get_mut(at) else { continue };
        let mut seconds: HashMap<String, usize> = target.seconds.iter().enumerate().map(|(i, (s, _))| (file_side(s), i)).collect();
        let mut under = KernFirst { first: target.first.clone(), seconds: Vec::new() };
        for (second, value) in &f.seconds {
            let second = flip(second);
            match seconds.get(&file_side(&second)).and_then(|i| target.seconds.get_mut(*i)) {
                Some(slot) => under.seconds.push((slot.0.clone(), std::mem::replace(&mut slot.1, *value))),
                None => {
                    seconds.insert(file_side(&second), target.seconds.len());
                    target.seconds.push((second, *value));
                }
            }
        }
        if !under.seconds.is_empty() {
            hidden.push(under);
        }
    }
    hidden
}

/// Takes the pairs of `rtl` out of the file's left-to-right ones, with the values the file has now;
/// a pair the file no longer has was taken out by another tool. `hidden` gives the left-to-right
/// values [`merge_pairs`] wrote over.
fn split_pairs(ltr: &mut Vec<KernFirst>, rtl: Vec<KernFirst>, hidden: &[KernFirst]) -> Vec<KernFirst> {
    let covered: HashMap<(String, String), f64> =
        hidden.iter().flat_map(|f| f.seconds.iter().map(|(s, v)| ((file_side(&f.first), file_side(s)), *v))).collect();
    let firsts: HashMap<String, usize> = ltr.iter().enumerate().map(|(i, f)| (file_side(&f.first), i)).collect();
    // The pairs that are not left-to-right ones, by place.
    let mut gone: HashMap<usize, HashSet<usize>> = HashMap::new();
    let mut out = Vec::new();
    for f in rtl {
        let first = file_side(&flip(&f.first));
        let Some(at) = firsts.get(&first).copied() else { continue };
        let Some(source) = ltr.get_mut(at) else { continue };
        let places: HashMap<String, usize> = source.seconds.iter().enumerate().map(|(i, (s, _))| (file_side(s), i)).collect();
        let mut seconds = Vec::with_capacity(f.seconds.len());
        for (second, _) in f.seconds {
            let key = file_side(&flip(&second));
            let Some(i) = places.get(&key).copied() else { continue };
            let Some(slot) = source.seconds.get_mut(i) else { continue };
            seconds.push((second, slot.1));
            match covered.get(&(first.clone(), key)) {
                Some(v) => slot.1 = *v,
                None => {
                    gone.entry(at).or_default().insert(i);
                }
            }
        }
        if !seconds.is_empty() {
            out.push(KernFirst { first: f.first, seconds });
        }
    }
    for (at, seconds) in &gone {
        if let Some(f) = ltr.get_mut(*at) {
            let mut i = 0;
            f.seconds.retain(|_| {
                i += 1;
                !seconds.contains(&(i - 1))
            });
        }
    }
    let mut i = 0;
    ltr.retain(|f| {
        i += 1;
        !(f.seconds.is_empty() && gone.contains_key(&(i - 1)))
    });
    out
}

/// The kerning entries, with the pairs and groups of `font` put where the files have them.
fn kerning_records(font: &mut Font, doc: Doc<'_>, out: &mut Records) {
    let Some(default) = default_lib(font, doc) else { return };
    let ids: Vec<(usize, String)> = libs(font, doc).into_iter().filter_map(|i| Some((i, font.masters.get(i)?.id.clone()))).collect();
    let of = |t: &KernTable, id: &str| t.0.iter().find(|m| m.master == id).filter(|m| !m.firsts.is_empty()).cloned();
    for (i, id) in &ids {
        out.put(*i, VERTICAL, of(&font.kerning.vertical, id).map(|m| pairs_value(&m.firsts)));
    }
    if !font.kerning.context.is_empty() && font.kerning.context.len() <= MAX_LIST {
        let written = |id: &str| doc == Doc::Designspace || ids.iter().any(|(_, i)| i == id);
        let item = |c: &KernContext| {
            let mut f = Fields::default();
            f.put("context", text(&c.context));
            let values = c.values.iter().filter(|(m, _)| written(m)).map(|(m, v)| (Str::new(m.as_str()), number(*v))).collect();
            f.put("values", Value::Dict(Dict { entries: values, ..Default::default() }));
            f.value()
        };
        out.put(default, CONTEXTUAL, Some(list(font.kerning.context.iter().map(item).collect())));
    }
    if font.kerning.rtl.is_empty() {
        return;
    }
    let names: Vec<String> = ids.iter().map(|(_, id)| id.clone()).collect();
    let flipped = flipped_glyphs(font, &names);
    flip_groups(font, &flipped);
    out.put(default, FLIPPED, (!flipped.is_empty()).then(|| list(flipped.iter().map(|n| text(n)).collect())));
    let kerning = Arc::make_mut(&mut font.kerning);
    for (i, id) in &ids {
        let Some(rtl) = of(&kerning.rtl, id) else { continue };
        if !kerning.ltr.0.iter().any(|m| m.master == *id) {
            kerning.ltr.0.push(MasterKerning { master: id.clone(), firsts: Vec::new() });
        }
        let Some(ltr) = kerning.ltr.0.iter_mut().find(|m| m.master == *id) else { continue };
        let groups = font.masters.get(*i).map(|m| ufo::kept_dict(m, "groups.plist").0).unwrap_or_default();
        let hidden = merge_pairs(&mut ltr.firsts, &named_as_in_file(&rtl.firsts, &groups));
        let mut f = Fields::default();
        f.opt("leftToRight", (!hidden.is_empty()).then(|| pairs_value(&hidden)));
        f.put("pairs", pairs_value(&rtl.firsts));
        out.put(*i, RIGHT_TO_LEFT, Some(f.value()));
    }
}

/// `font` with its right-to-left kerning where a UFO has it, and none of our keys: for UFOs that are
/// built from a source, not kept as one.
pub(crate) fn with_merged_kerning(font: &Font, master: &str) -> Font {
    let mut out = font.clone();
    kerning_records(&mut out, Doc::Part(master), &mut Records::default());
    out
}

/// The two parts of a [`RIGHT_TO_LEFT`] entry.
fn rtl_of(v: &Value) -> Option<(Vec<KernFirst>, Vec<KernFirst>)> {
    let d = v.as_dict()?;
    if d.entries.iter().any(|(k, _)| !["leftToRight", "pairs"].contains(&k.as_str())) {
        return None;
    }
    let hidden = match d.get("leftToRight") {
        None => Vec::new(),
        Some(v) => pairs_of(v)?,
    };
    Some((pairs_of(d.get("pairs")?)?, hidden))
}

fn contexts_of(v: &Value) -> Option<Vec<KernContext>> {
    items_of(v, |v| {
        let d = v.as_dict().filter(|d| d.len() == 2)?;
        let values = d.get("values")?.as_dict()?.entries.iter().map(|(k, v)| Some((k.as_str().to_string(), num(v)?))).collect::<Option<_>>()?;
        Some(KernContext { context: string(d.get("context")?)?, values })
    })
}

// ── glyphs ─────────────────────────────────────────────────────────────────────────────────────

/// The layer whose GLIF holds the glyph's data: its layer of the default source, else of the first
/// source that has the glyph.
fn data_layer(g: &Glyph, masters: &[String]) -> Option<usize> {
    masters.iter().find_map(|id| g.layers.iter().position(|l| l.is_master_layer() && l.master == *id))
}

/// The ids of the masters with a lib, the default one first.
fn lib_ids(font: &Font, doc: Doc<'_>) -> Vec<String> {
    let default = default_lib(font, doc);
    let mut all = libs(font, doc);
    all.sort_by_key(|i| Some(*i) != default);
    all.into_iter().filter_map(|i| Some(font.masters.get(i)?.id.clone())).collect()
}

/// The parts of a dictionary entry `take` takes, taken; the others, as an entry of their own.
fn taken(v: &Value, mut take: impl FnMut(&str, &Value) -> bool) -> Option<Value> {
    let Some(d) = v.as_dict() else { return Some(v.clone()) };
    let rest: Vec<(Str, Value)> = d.entries.iter().filter(|(k, v)| !take(k.as_str(), v)).cloned().collect();
    (!rest.is_empty()).then(|| Value::Dict(Dict { entries: rest, ..Default::default() }))
}

/// `now` with the parts of the entry `kept` it does not have: those were not understood when the
/// file was read.
fn with_rest(now: Option<Value>, kept: Option<&Value>) -> Option<Value> {
    match (now, kept) {
        (Some(Value::Dict(mut d)), Some(Value::Dict(rest))) => {
            let more: Vec<(Str, Value)> = {
                let has = d.lookup();
                rest.lookup().into_iter().filter(|(k, _)| !has.contains_key(k)).map(|(k, v)| (Str::from(k), v.without_spellings())).collect()
            };
            d.extend(more);
            d.entries.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
            Some(Value::Dict(d))
        }
        (Some(v), _) => Some(v),
        (None, kept) => kept.cloned(),
    }
}

/// The names of the unknown or damaged parts of an entry that stayed.
fn rest_names(key: &str, rest: &Value) -> Vec<String> {
    match rest.as_dict() {
        Some(d) => d.entries.iter().map(|(k, _)| format!("`{key}` › `{}`", k.as_str())).collect(),
        None => vec![format!("`{key}`")],
    }
}

// ── stow ───────────────────────────────────────────────────────────────────────────────────────

fn set_entry(d: &mut Dict, key: &str, v: Option<Value>) {
    match v {
        Some(v) => d.insert(key, v),
        None => d.entries.retain(|(k, _)| k.as_str() != key),
    }
}

/// The entries of the font's data in the files of `doc`, `font` getting its kerning as the files
/// have it.
fn all_records(font: &mut Font, doc: Doc<'_>) -> Records {
    let mut out = visible(font, doc).map(|back| records(font, &back, doc)).unwrap_or_default();
    if let Some(i) = default_lib(font, doc) {
        out.put(i, FEATURES, features::record(&font.features));
    }
    kerning_records(font, doc, &mut out);
    out
}

fn master_owner(m: &Master) -> String {
    format!("master {}", m.id)
}

fn instance_owner(i: usize) -> String {
    format!("instance {i}")
}

/// The entry to write for `key` of `owner`: what the file had while this version still stores what
/// it did when the file was read, else `now` with what was not understood.
fn settled(font: &Font, owner: &str, key: &str, now: Option<Value>, kept: Option<&Value>) -> Option<Value> {
    let read = font.extra.get(Family::Ufo, READ_AS).and_then(Value::as_dict);
    let entry = read.and_then(|d| d.get(owner)).and_then(Value::as_dict).and_then(|d| d.get(key)).and_then(Value::as_dict);
    if let Some(e) = entry
        && e.get("now") == now.as_ref()
    {
        return e.get("file").cloned();
    }
    with_rest(now, kept)
}

/// Those of `libs`, places of masters, whose UFO is the one of the master at `i`.
fn same_ufo(font: &Font, libs: &[usize], i: usize) -> Vec<usize> {
    let file = |i: usize| font.masters.get(i).and_then(|m| m.extra.get(Family::Designspace, "filename")).and_then(Value::as_str);
    libs.iter().copied().filter(|k| *k == i || file(i).is_some() && file(*k) == file(i)).collect()
}

/// Puts the font's own data ([`FONT_KEYS`]) in the lib of a designspace's default source and takes
/// it out of the other sources' libs, so that the document has one copy. The default source's is
/// the font's; where it has none, another tool made it the default, and the first source with any
/// has the font's. One source gives all of it: a key it lacks says that the files hold that part.
fn gather(font: &mut Font, doc: Doc<'_>) -> Gathered {
    gathered(font, doc).unwrap_or_default()
}

/// What [`gather`] did.
#[derive(Default)]
struct Gathered {
    /// The default source had none of the font's data, and got another source's.
    moved: bool,
    /// Named when a copy that is left out says something else.
    warning: Option<String>,
}

fn gathered(font: &mut Font, doc: Doc<'_>) -> Option<Gathered> {
    if doc != Doc::Designspace {
        return None;
    }
    let default = default_lib(font, doc)?;
    let all = libs(font, doc);
    let held = |i: usize| -> Vec<(&'static str, Value)> {
        let Some(m) = font.masters.get(i) else { return Vec::new() };
        FONT_KEYS.into_iter().filter_map(|k| Some((k, m.user_data.get(k)?.without_spellings()))).collect()
    };
    let from = std::iter::once(default).chain(all.iter().copied()).find(|i| !held(*i).is_empty())?;
    let homes = same_ufo(font, &all, default);
    let copies: Vec<usize> = all.iter().copied().filter(|i| !homes.contains(i) && !held(*i).is_empty()).collect();
    if copies.is_empty() {
        return None;
    }
    let data = held(from);
    let name = |i: usize| font.masters.get(i).map(|m| font.master_label(m).to_string()).unwrap_or_default();
    let other: Vec<String> = copies.iter().filter(|i| held(**i) != data).map(|i| format!("`{}`", name(*i))).take(MAX_NAMED).collect();
    let warning = (!other.is_empty()).then(|| {
        format!(
            "several sources hold font data in lib keys of GlyphCraft: that of `{}` is used, and what {} say otherwise is left out",
            name(from),
            other.join(", ")
        )
    });
    let masters = Arc::make_mut(&mut font.masters);
    for i in copies {
        if let Some(m) = masters.get_mut(i) {
            m.user_data.0.entries.retain(|(k, _)| !FONT_KEYS.contains(&k.as_str()));
        }
    }
    if from != default {
        for i in homes {
            let Some(m) = masters.get_mut(i) else { continue };
            for (k, v) in &data {
                set_entry(&mut m.user_data.0, k, Some(v.clone()));
            }
        }
    }
    Some(Gathered { moved: from != default, warning })
}

/// `font` with its data that the files of `doc` have no place for in lib keys (the masters', the
/// instances' and the glyphs' user data) and its right-to-left kerning where a UFO has it.
pub(crate) fn stow(font: &Font, doc: Doc<'_>) -> Font {
    // What was not understood in the font's data goes with it when the default source changes.
    let mut gathered = font.clone();
    gather(&mut gathered, doc);
    let font = &gathered;
    let mut out = font.clone();
    let found = all_records(&mut out, doc);
    let all = libs(font, doc);
    let homes = default_lib(font, doc).map(|i| same_ufo(font, &all, i)).unwrap_or_default();
    let mut set: Vec<(usize, &'static str, Option<Value>)> = Vec::new();
    for i in all {
        let Some(m) = font.masters.get(i) else { continue };
        let owner = master_owner(m);
        for key in LIB_KEYS {
            let now = found.masters.get(&i).and_then(|r| r.get(key)).cloned();
            let kept = m.user_data.get(key);
            let elsewhere = FONT_KEYS.contains(&key) && !homes.contains(&i);
            let v = if elsewhere { None } else { settled(font, &owner, key, now, kept) };
            if v.as_ref() != kept {
                set.push((i, key, v));
            }
        }
    }
    if !set.is_empty() {
        let masters = Arc::make_mut(&mut out.masters);
        for (i, key, v) in set {
            if let Some(m) = masters.get_mut(i) {
                set_entry(&mut m.user_data.0, key, v);
            }
        }
    }
    if doc == Doc::Designspace {
        let mut set: Vec<(usize, Option<Value>)> = Vec::new();
        for (i, inst) in font.instances.iter().enumerate() {
            let kept = inst.user_data.get(INSTANCE);
            let v = settled(font, &instance_owner(i), INSTANCE, found.instances.get(&i).cloned(), kept);
            if v.as_ref() != kept {
                set.push((i, v));
            }
        }
        if !set.is_empty() {
            let instances = Arc::make_mut(&mut out.instances);
            for (i, v) in set {
                if let Some(inst) = instances.get_mut(i) {
                    set_entry(&mut inst.user_data.0, INSTANCE, v);
                }
            }
        }
    }
    layers::stow(font, &mut out, doc);
    out
}

// ── unstow ─────────────────────────────────────────────────────────────────────────────────────

/// The entry `key` of the master at `i`, read by `read` and taken out of the user data; a damaged
/// one stays and is named in `bad`.
fn claim<T>(font: &mut Font, i: usize, key: &str, bad: &mut Vec<String>, read: impl FnOnce(&Font, &Value) -> Option<T>) -> Option<T> {
    let v = font.masters.get(i)?.user_data.get(key)?.clone();
    let Some(found) = read(font, &v) else {
        bad.push(format!("`{key}` of master `{}`", font.masters.get(i).map(|m| font.master_label(m)).unwrap_or_default()));
        return None;
    };
    if let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i) {
        set_entry(&mut m.user_data.0, key, None);
    }
    Some(found)
}

/// [`claim`] for a dictionary whose parts are taken one by one by `take`; the others stay.
fn claim_parts(font: &mut Font, i: usize, key: &str, bad: &mut Vec<String>, mut take: impl FnMut(&mut Font, &str, &Value) -> bool) {
    let Some(v) = font.masters.get(i).and_then(|m| m.user_data.get(key)).cloned() else { return };
    let rest = taken(&v, |k, v| take(font, k, v));
    if let Some((rest, m)) = rest.as_ref().zip(font.masters.get(i)) {
        bad.extend(rest_names(key, rest).into_iter().map(|n| format!("{n} of master `{}`", font.master_label(m))));
    }
    if let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i) {
        set_entry(&mut m.user_data.0, key, rest);
    }
}

fn set_master_field(m: &mut Master, key: &str, v: &Value) -> bool {
    // What the file states elsewhere stays.
    let keep = |slot: &mut Option<String>| {
        let ok = v.as_str().is_some();
        if slot.is_none() {
            *slot = string(v);
        }
        ok
    };
    match key {
        "customName" => keep(&mut m.name_parts.custom),
        "extra" => extra_of(v).map(|x| x.iter().for_each(|e| m.extra.insert(e.family, e.key.clone(), e.value.clone()))).is_some(),
        "iconName" => keep(&mut m.icon),
        "location" => location_of(v).map(|l| m.location = PerAxis::as_read(l)).is_some(),
        "visible" => v.as_bool().map(|b| m.visible = b).is_some(),
        "weight" => keep(&mut m.name_parts.weight),
        "width" => keep(&mut m.name_parts.width),
        _ => false,
    }
}

/// The font's definitions, and the values of the masters with a lib, by place.
type Defs<T> = (Vec<T>, Vec<(usize, Vec<<T as Def>::Value>)>);

/// The definitions of the font and every master's values, from the entries `key`: the font's
/// definitions are the default source's, or, where it has no entry (another tool made it the
/// default), those of the first source with one. A master without an entry keeps the values the file gives
/// (`values_of`) for the definitions the file has (`plain`).
fn claim_defs<T: Def>(
    font: &mut Font,
    doc: Doc<'_>,
    key: &str,
    bad: &mut Vec<String>,
    plain: &[T],
    values_of: impl Fn(&Master) -> Vec<T::Value>,
) -> Option<Defs<T>> {
    let default = default_lib(font, doc)?;
    let has = |i: &usize| font.masters.get(*i).is_some_and(|m| m.user_data.get(key).is_some());
    let default = std::iter::once(default).chain(libs(font, doc)).find(has)?;
    let read = |_: &Font, v: &Value| defs_of::<T>(v);
    let Some((defs, own)) = claim(font, default, key, bad, read) else {
        // Values without the font's definitions say nothing.
        let left =
            libs(font, doc).into_iter().filter(|i| *i != default).filter_map(|i| font.masters.get(i)).filter(|m| m.user_data.get(key).is_some());
        bad.extend(left.map(|m| format!("`{key}` of master `{}`", font.master_label(m))));
        return None;
    };
    let mut values = vec![(default, own)];
    for i in libs(font, doc).into_iter().filter(|i| *i != default) {
        let v = match claim(font, i, key, bad, read) {
            Some((d, v)) => values_for(&defs, &d, &v),
            None => values_for(&defs, plain, &font.masters.get(i).map(&values_of).unwrap_or_default()),
        };
        values.push((i, v));
    }
    Some((defs, values))
}

/// Names the default source of the file, `stated`, in the origin parameter where the font's own
/// parameters name another master, or none and the reader named it.
fn keep_default_source(font: &mut Font, stated: &str) {
    let named = named_origin(font).map(|m| m.id.as_str());
    let unnamed = font.info.params.get(ORIGIN).is_none() && font.extra.get(Family::Designspace, ORIGIN_READ).is_some();
    if named != Some(stated) && (named.is_some() || unnamed) {
        Arc::make_mut(&mut font.info).params.set(ORIGIN, text(stated));
    }
}

/// Puts the entries of the masters' and instances' user data back into the fields of `font`, which
/// was read from the files of `doc`. Damaged ones stay and are named in `bad`.
fn restore(font: &mut Font, doc: Doc<'_>, bad: &mut Vec<String>) {
    let Some(default) = default_lib(font, doc) else { return };
    let read = font.clone();
    claim_parts(font, default, SETTINGS, bad, |f, k, v| set_setting(&mut Arc::make_mut(&mut f.info).settings, k, v));
    if let Some(p) = claim(font, default, FONT_PARAMS, bad, |f, v| list_of::<Param>(v, &with_origins(f, &f.info.params.0, doc))) {
        let stated = libkeys::default_id(font);
        let info = Arc::make_mut(&mut font.info);
        // The document's own parameters stay.
        let made = info.params.0.iter().filter(|q| doc.elsewhere_in_font().contains(&q.name.as_str()) && !p.iter().any(|p| p.name == q.name));
        info.params.0 = p.iter().chain(made).cloned().collect();
        if doc == Doc::Designspace {
            keep_default_source(font, &stated);
        }
    }
    if let Some(p) = claim(font, default, FONT_PROPERTIES, bad, |f, v| list_of::<Property>(v, &f.info.properties.0)) {
        Arc::make_mut(&mut font.info).properties.0 = p;
    }
    let date = |_: &Font, v: &Value| if v.as_bool() == Some(false) { Some(None) } else { string(v).map(Some) };
    if let Some(d) = claim(font, default, DATE, bad, date) {
        Arc::make_mut(&mut font.info).date = d;
    }
    if let Some(x) = claim(font, default, FONT_EXTRA, bad, |_, v| extra_of(v)) {
        let extra = Arc::make_mut(&mut font.extra);
        x.iter().for_each(|e| extra.insert(e.family, e.key.clone(), e.value.clone()));
    }
    if doc == Doc::Designspace
        && let Some(kept) = claim(font, default, AXIS_EXTRA, bad, |_, v| axes_of(v))
    {
        give_axis_extras(&mut font.axes.edit(), kept);
    }
    if holds_family(font, doc) {
        if let Some(a) = claim(font, default, AXES, bad, |_, v| axes_of(v)) {
            font.axes = a.into();
        }
        let read = |_: &Font, v: &Value| {
            items_of(v, |v| {
                let (inst, rest, _) = instance_of(v, &Instance::default());
                rest.is_none().then_some(inst)
            })
        };
        if let Some(i) = claim(font, default, INSTANCES, bad, read) {
            font.instances = Arc::new(i);
        }
    }
    // Metrics, stems and numbers.
    let plain = metric_defs(&read.metrics);
    if let Some((defs, values)) = claim_defs::<Metric>(font, doc, METRICS, bad, &plain, |m| m.metric_values.in_order(&read.metrics).into_owned()) {
        font.metrics = defs.into_iter().map(|d| d.0).collect();
        let masters = Arc::make_mut(&mut font.masters);
        for (i, v) in values {
            if let Some(m) = masters.get_mut(i) {
                m.metric_values = font.metrics.at(v);
            }
        }
    }
    if let Some((defs, values)) = claim_defs::<StemDef>(font, doc, STEMS, bad, &read.stems, |m| m.stem_values.in_order(&read.stems).into_owned()) {
        font.stems = defs.into();
        let masters = Arc::make_mut(&mut font.masters);
        for (i, v) in values {
            if let Some(m) = masters.get_mut(i) {
                m.stem_values = font.stems.at(v);
            }
        }
    }
    if let Some((defs, values)) =
        claim_defs::<NumberDef>(font, doc, NUMBERS, bad, &read.numbers, |m| m.number_values.in_order(&read.numbers).into_owned())
    {
        font.numbers = defs.into();
        let masters = Arc::make_mut(&mut font.masters);
        for (i, v) in values {
            if let Some(m) = masters.get_mut(i) {
                m.number_values = font.numbers.at(v);
            }
        }
    }
    for i in libs(font, doc) {
        claim_parts(font, i, MASTER, bad, |f, k, v| Arc::make_mut(&mut f.masters).get_mut(i).is_some_and(|m| set_master_field(m, k, v)));
        let params = claim(font, i, MASTER_PARAMS, bad, |f, v| list_of::<Param>(v, &f.masters.get(i)?.params.0));
        let properties = claim(font, i, MASTER_PROPERTIES, bad, |f, v| list_of::<Property>(v, &f.masters.get(i)?.properties.0));
        let zones = claim(font, i, ZONES, bad, |_, v| zones_of(v));
        let guides = claim(font, i, GUIDES, bad, |f, v| {
            let mut guides = f.masters.get(i)?.guides.clone();
            layers::set_guides(&mut guides, v, None).then_some(guides)
        });
        if params.is_none() && properties.is_none() && zones.is_none() && guides.is_none() {
            continue;
        }
        let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i) else { continue };
        if let Some(p) = params {
            m.params.0 = p;
        }
        if let Some(p) = properties {
            m.properties.0 = p;
        }
        if let Some(z) = zones {
            m.zones = z;
        }
        if let Some(g) = guides {
            m.guides = g;
        }
    }
    if doc == Doc::Designspace && font.instances.iter().any(|i| i.user_data.get(INSTANCE).is_some()) {
        for inst in Arc::make_mut(&mut font.instances) {
            let Some(v) = inst.user_data.get(INSTANCE).cloned() else { continue };
            let (mut made, rest, _) = instance_of(&v, inst);
            if let Some(rest) = &rest {
                bad.extend(rest_names(INSTANCE, rest).into_iter().map(|n| format!("{n} of instance `{}`", inst.name)));
            }
            set_entry(&mut made.user_data.0, INSTANCE, rest);
            *inst = made;
        }
    }
}

/// The instance an entry and what the file says of it (`visible`) give, the parts that were not
/// understood, and its place in the document.
fn instance_of(v: &Value, visible: &Instance) -> (Instance, Option<Value>, Option<usize>) {
    let mut out = visible.clone();
    let mut order = None;
    let rest = taken(v, |k, v| match k {
        INSTANCE_PARAMS => list_of::<Param>(v, &visible.params.0).map(|p| out.params.0 = p).is_some(),
        INSTANCE_PROPERTIES => list_of::<Property>(v, &visible.properties.0).map(|p| out.properties.0 = p).is_some(),
        INSTANCE_ORDER => place_of(v).map(|p| order = Some(p)).is_some(),
        _ => set_instance_field(&mut out, k, v),
    });
    (out, rest, order)
}

fn place_of(v: &Value) -> Option<usize> {
    let n = num(v).filter(|n| n.fract() == 0.0 && (0.0..1e9).contains(n))?;
    // In range and whole, so the conversion is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(n as usize)
}

/// Gives the instances the order their entries in the files (`read`) state, when they state one.
fn reorder(font: &mut Font, read: &Font) {
    let place = |i: &Instance| i.user_data.get(INSTANCE).and_then(Value::as_dict).and_then(|d| d.get(INSTANCE_ORDER)).and_then(place_of);
    let places: Vec<Option<usize>> = read.instances.iter().map(place).collect();
    if places.len() != font.instances.len() || places.iter().all(Option::is_none) {
        return;
    }
    // An instance another tool added comes last.
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|i| places.get(*i).copied().flatten().unwrap_or(usize::MAX));
    font.instances = Arc::new(order.into_iter().filter_map(|i| font.instances.get(i).cloned()).collect());
}

/// Whether a master's own value is what the default source's files show for the font's `name`.
fn shown_by_default<T: Item>(items: &[T], name: &str) -> bool {
    items.iter().any(|i| i.on() && i.name() == name)
}

/// Gives `ours` what another tool changed: the values of `file`, as read, that differ from what the
/// files of `ours` say (`base`). Returns whether anything did. With `moved` ([`Gathered`]) the default
/// source was never written with the font's data: a date it does not state is not one taken out.
fn take_edits(ours: &mut Font, base: &Font, file: &Font, doc: Doc<'_>, moved: bool) -> bool {
    let Some(default) = default_lib(ours, doc) else { return false };
    let mut any = false;
    // The font's lists. The default source's files show its master's own value over the font's.
    let names = changed_names(&base.info.params.0, &file.info.params.0, doc.elsewhere());
    for n in names {
        any = true;
        if ours.masters.get(default).is_some_and(|m| shown_by_default(&m.params.0, &n))
            && let Some(m) = Arc::make_mut(&mut ours.masters).get_mut(default)
        {
            take_theirs(&mut m.params.0, &file.info.params.0, &n);
        } else {
            take_theirs(&mut Arc::make_mut(&mut ours.info).params.0, &file.info.params.0, &n);
        }
    }
    for n in changed_names(&base.info.properties.0, &file.info.properties.0, &[]) {
        any = true;
        if ours.masters.get(default).is_some_and(|m| shown_by_default(&m.properties.0, &n))
            && let Some(m) = Arc::make_mut(&mut ours.masters).get_mut(default)
        {
            take_theirs(&mut m.properties.0, &file.info.properties.0, &n);
        } else {
            take_theirs(&mut Arc::make_mut(&mut ours.info).properties.0, &file.info.properties.0, &n);
        }
    }
    let undated = moved && file.info.date.is_none();
    if base.info.date != file.info.date && !undated {
        any = true;
        Arc::make_mut(&mut ours.info).date = file.info.date.clone();
    }
    // Stems: by direction, in order; another number of them is another list.
    let (stems, base_stems) = (ours.stems.clone(), base.stems.clone());
    // Where the user set a list of stems, the files have it in place of the master's widths: an edit
    // then gives every master the file's lists.
    let stem_lists_edited = libs(ours, doc).into_iter().any(|i| ours.masters.get(i).is_some_and(|m| sets_list(ours, m, &STEM_LISTS)))
        && libs(ours, doc).into_iter().any(|i| match (back_master(base, i, doc), file.masters.get(i)) {
            (Some(b), Some(f)) => {
                b.stem_values != f.stem_values
                    || changed_names(&b.params.0, &f.params.0, doc.elsewhere()).iter().any(|n| STEM_LISTS.contains(&n.as_str()))
            }
            _ => false,
        });
    let same_stems = same_defs(&base_stems, &file.stems) && !stem_lists_edited;
    if !same_stems {
        any = true;
        let sources = libs(ours, doc);
        give_to_masters(ours, &sources, &STEM_LISTS);
        ours.stems = file.stems.clone();
        for (m, f) in Arc::make_mut(&mut ours.masters).iter_mut().zip(file.masters.iter()) {
            m.stem_values = f.stem_values.clone();
        }
    }
    // The font's stem of each of the file's: the horizontal ones first.
    let of_file: Vec<StemId> = [true, false].into_iter().flat_map(|h| stems.iter().filter(move |d| d.horizontal == h).map(|d| d.id)).collect();
    let mut zone_edits: Vec<(usize, zones::Edit)> = Vec::new();
    for i in libs(ours, doc) {
        let (Some(m), Some(b), Some(f)) = (ours.masters.get(i), back_master(base, i, doc), file.masters.get(i)) else { continue };
        let params = changed_names(&b.params.0, &f.params.0, doc.elsewhere());
        let mut zones = zones::Edit::new((&*ours, m), (base, b), (file, f), &params);
        // The lists of which the master gets all the file has, and none of its own. The file's stems are
        // every master's then, so a master whose lists the reader kept as written needs both of them.
        let retaken: Vec<&str> = [(BLUE_LISTS, zones.replaces_lists), (STEM_LISTS, !same_stems)]
            .into_iter()
            .filter(|(_, whole)| *whole)
            .flat_map(|(names, _)| names)
            .collect();
        if zones.replaces_lists {
            let sources = libs(ours, doc);
            give_to_masters(ours, &sources, &BLUE_LISTS);
        }
        let properties = changed_names(&b.properties.0, &f.properties.0, &[]);
        let metrics: Vec<(MetricDef, MetricValue)> = file
            .metrics
            .with(&f.metric_values)
            .filter_map(|(d, now)| {
                let was = base.metrics.iter().find(|b| b.kind == d.kind).and_then(|there| b.metric_values.on(there.id));
                // A UFO does not say where the baseline is, only that a zone lies at 0.
                let theirs = if d.kind == metric::BASELINE { zones.adds(now.pos, now.over) } else { was.map(|v| v.pos) != Some(now.pos) };
                theirs.then(|| (d.clone(), *now))
            })
            .collect();
        zones.moved = metrics.iter().map(|(d, _)| d.kind.clone()).filter(|k| k != metric::BASELINE).collect();
        let stem_values: Vec<(StemId, f64)> = if same_stems {
            let stems = file.stems.iter().zip(base_stems.iter()).zip(&of_file);
            let edited = |((now, was), own): ((&StemDef, &StemDef), &StemId)| {
                let now = f.stem_values.on(now.id)?;
                (b.stem_values.on(was.id) != Some(now)).then_some((*own, *now))
            };
            stems.filter_map(edited).collect()
        } else {
            Vec::new()
        };
        let moved = doc == Doc::Designspace && !same_place(&b.location.in_order(&ours.axes), &f.location.in_order(&ours.axes), ours.axes.len());
        // One source without stems beside others that have them.
        let unstemmed = same_stems && f.stem_values.is_empty() && !b.stem_values.is_empty();
        let lists = params.is_empty() && retaken.is_empty() && properties.is_empty() && metrics.is_empty() && stem_values.is_empty() && !unstemmed;
        let same_zones = zones.is_empty();
        zone_edits.push((i, zones));
        if lists && same_zones && !moved {
            continue;
        }
        any = true;
        for (d, v) in metrics {
            // The one whose value the file states: the plain metric of its kind.
            let plain = |o: &&MetricDef| o.kind == d.kind && o.name.is_none() && o.filter.is_none();
            if !ours.metrics.iter().any(|o| plain(&o)) {
                ours.metrics.edit().push(MetricDef::new(&d.kind));
            }
            let Some(own) = ours.metrics.iter().find(plain).map(|o| o.id) else { continue };
            let Some(m) = Arc::make_mut(&mut ours.masters).get_mut(i) else { continue };
            if let Some(slot) = m.metric_values.entry(&ours.metrics, own).filter(|_| d.kind != metric::BASELINE) {
                slot.pos = v.pos;
            }
        }
        let Some(m) = Arc::make_mut(&mut ours.masters).get_mut(i) else { continue };
        for n in params.iter().map(String::as_str).filter(|n| !retaken.contains(n)).chain(retaken.iter().copied()) {
            take_theirs(&mut m.params.0, &f.params.0, n);
        }
        for n in properties {
            take_theirs(&mut m.properties.0, &f.properties.0, &n);
        }
        if unstemmed {
            m.stem_values.clear();
        }
        for (own, v) in stem_values {
            m.stem_values.put(&ours.stems, own, v);
        }
        if moved {
            m.location = f.location.clone();
        }
    }
    // The other sources' dates are the font's then, not their own.
    if undated && let Some(date) = ours.info.date.clone() {
        for m in Arc::make_mut(&mut ours.masters) {
            m.params.0.retain(|p| !crate::fontinfo::repeats_date(p, &date));
        }
    }
    let dropped = drop_metrics(ours, base, file, doc);
    any |= dropped;
    for (i, edit) in zone_edits {
        if (dropped || !edit.is_empty())
            && let Some(f) = file.masters.get(i)
            && let Some(m) = Arc::make_mut(&mut ours.masters).get_mut(i)
        {
            edit.settle(&ours.metrics, m, (file, f));
        }
    }
    share_with_layers(ours);
    if doc == Doc::Designspace {
        let axes = ours.axes.clone();
        for (k, (b, f)) in base.instances.iter().zip(file.instances.iter()).enumerate() {
            let (was, now) = (instance_fields(b, &axes, true), instance_fields(f, &axes, true));
            let fields: Vec<(&str, &Value)> =
                now.0.iter().filter(|(key, v)| **key != "userData" && was.0.get(*key) != Some(*v)).map(|(k, v)| (*k, v)).collect();
            let params = changed_names(&b.params.0, &f.params.0, &[]);
            let properties = changed_names(&b.properties.0, &f.properties.0, &[]);
            if fields.is_empty() && params.is_empty() && properties.is_empty() {
                continue;
            }
            any = true;
            let Some(inst) = Arc::make_mut(&mut ours.instances).get_mut(k) else { continue };
            for (key, v) in fields {
                set_instance_field(inst, key, v);
            }
            for n in params {
                take_theirs(&mut inst.params.0, &f.params.0, &n);
            }
            for n in properties {
                take_theirs(&mut inst.properties.0, &f.properties.0, &n);
            }
        }
    }
    any
}

/// Gives each master that is a layer of a UFO the metric values of that UFO's master.
fn share_with_layers(font: &mut Font) {
    let file = |m: &Master| m.extra.get(Family::Designspace, "filename").and_then(Value::as_str).map(str::to_string);
    let mut by_file: HashMap<String, Keyed<MetricId, MetricValue>> = HashMap::new();
    for m in font.masters.iter().filter(|m| !is_layer(m)) {
        if let Some(name) = file(m) {
            by_file.entry(name).or_insert_with(|| m.metric_values.clone());
        }
    }
    let of_layers: Vec<(usize, Keyed<MetricId, MetricValue>)> = font
        .masters
        .iter()
        .enumerate()
        .filter(|(_, m)| is_layer(m))
        .filter_map(|(i, m)| Some((i, by_file.get(designspace::ufo_of(font, m)?)?.clone())))
        .collect();
    if of_layers.is_empty() {
        return;
    }
    let masters = Arc::make_mut(&mut font.masters);
    for (i, v) in of_layers {
        if let Some(m) = masters.get_mut(i) {
            m.metric_values = v;
        }
    }
}

/// Takes the metrics out of `ours` that its files hold (`base`) and `file` no longer does: another
/// tool removed them. Their overshoots go with them; [`zones::Edit::settle`] keeps those the file still
/// has as zones. Returns whether there were any.
fn drop_metrics(ours: &mut Font, base: &Font, file: &Font, doc: Doc<'_>) -> bool {
    let stated = |font: &Font, m: Option<&Master>, kind: &str| {
        let def = font.metrics.iter().find(|d| d.kind == kind)?;
        m?.metric_values.on(def.id).copied()
    };
    let mut any = false;
    for def in base.metrics.iter() {
        let kind = def.kind.as_str();
        // The files say of the baseline only that a zone lies at 0.
        if kind == metric::BASELINE {
            continue;
        }
        // The files hold the plain metric of each kind.
        let Some(own) = ours.metrics.iter().find(|o| o.is_plain(kind)).map(|o| o.id) else { continue };
        let gone = |i: &usize| stated(base, back_master(base, *i, doc), kind).is_some() && stated(file, file.masters.get(*i), kind).is_none();
        let gone: Vec<usize> = libs(ours, doc).into_iter().filter(gone).collect();
        if gone.is_empty() {
            continue;
        }
        any = true;
        if file.metrics.iter().all(|d| d.kind != kind) {
            ours.metrics.edit().retain(|o| o.id != own);
            ours.forget(own);
            continue;
        }
        for i in gone {
            let Some(m) = Arc::make_mut(&mut ours.masters).get_mut(i) else { continue };
            let last = ours.metrics.with(&m.metric_values).last().map(|(def, _)| def.id);
            if last == Some(own) {
                m.metric_values.take(own);
            } else if let Some(v) = m.metric_values.on_mut(own) {
                *v = MetricValue::default();
            }
        }
    }
    any
}

fn same_place(a: &[f64], b: &[f64], axes: usize) -> bool {
    (0..axes).all(|i| design_value(a, i) == design_value(b, i))
}

/// Puts the kerning and the feature data back.
fn restore_text(font: &mut Font, doc: Doc<'_>, bad: &mut Vec<String>) {
    let Some(default) = default_lib(font, doc) else { return };
    let features = claim(font, default, FEATURES, bad, |f, v| features::apply(v, &f.features));
    if let Some((f, all)) = features {
        if !all {
            bad.push(format!("`{FEATURES}`, where the feature code was edited since"));
        }
        font.features = Arc::new(f);
    }
    if let Some(mut c) = claim(font, default, CONTEXTUAL, bad, |_, v| contexts_of(v)) {
        // One source of a designspace, opened by itself, has another master id than it had there.
        if let [m] = font.masters.as_slice() {
            for c in &mut c {
                if let [(id, _)] = c.values.as_mut_slice() {
                    id.clone_from(&m.id);
                }
            }
        }
        Arc::make_mut(&mut font.kerning).context = c;
    }
    let (mut vertical, mut rtl) = (Vec::new(), Vec::new());
    for i in libs(font, doc) {
        let Some(id) = font.masters.get(i).map(|m| m.id.clone()) else { continue };
        if let Some(firsts) = claim(font, i, VERTICAL, bad, |_, v| pairs_of(v)) {
            vertical.push(MasterKerning { master: id.clone(), firsts });
        }
        if let Some((pairs, hidden)) = claim(font, i, RIGHT_TO_LEFT, bad, |_, v| rtl_of(v)) {
            let kerning = Arc::make_mut(&mut font.kerning);
            let Some(at) = kerning.ltr.0.iter().position(|m| m.master == id) else { continue };
            let Some(ltr) = kerning.ltr.0.get_mut(at) else { continue };
            let firsts = split_pairs(&mut ltr.firsts, pairs, &hidden);
            if ltr.firsts.is_empty() {
                kerning.ltr.0.remove(at);
            }
            if !firsts.is_empty() {
                rtl.push(MasterKerning { master: id, firsts });
            }
        }
    }
    if !vertical.is_empty() {
        Arc::make_mut(&mut font.kerning).vertical = KernTable::new(vertical);
    }
    if !rtl.is_empty() {
        Arc::make_mut(&mut font.kerning).rtl = KernTable::new(rtl);
    }
    // Pairs that stay left-to-right ones, their entry being damaged, need the groups as they are.
    if font.masters.iter().any(|m| m.user_data.get(RIGHT_TO_LEFT).is_some()) {
        return;
    }
    if let Some(names) = claim(font, default, FLIPPED, bad, |_, v| v.as_array()?.items.iter().map(string).collect::<Option<Vec<String>>>()) {
        flip_groups(font, &names);
    }
}

/// Puts the data of our lib keys back into `font`, just read from the files of `doc`, and returns
/// what could not be read, as warnings.
pub(crate) fn unstow(font: &mut Font, doc: Doc<'_>) -> Vec<String> {
    let Gathered { moved, warning } = gather(font, doc);
    let mut warnings: Vec<String> = warning.into_iter().collect();
    let read = font.clone();
    let mut bad: Vec<String> = Vec::new();
    let in_libs =
        libs(font, doc).into_iter().any(|i| font.masters.get(i).is_some_and(|m| m.user_data.0.entries.iter().any(|(k, _)| is_own(k.as_str()))));
    let in_instances = doc == Doc::Designspace && font.instances.iter().any(|i| i.user_data.get(INSTANCE).is_some());
    if in_libs || in_instances {
        restore(font, doc, &mut bad);
        match visible(font, doc) {
            Some(base) => {
                take_edits(font, &base, &read, doc, moved);
                reorder(font, &read);
                libkeys::settle(font, doc == Doc::Designspace);
            }
            None => {
                *font = read.clone();
                bad.push("the entries of the font, its masters and instances, which do not give a font that can be written".into());
            }
        }
        restore_text(font, doc, &mut bad);
    }
    layers::unstow(font, &mut bad);
    if let Err(e) = font.check() {
        *font = read.clone();
        bad = vec![format!("every entry ({e})")];
    }
    if !bad.is_empty() {
        let more = bad.len().saturating_sub(MAX_NAMED);
        bad.truncate(MAX_NAMED);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        warnings
            .push(format!("some of the data GlyphCraft keeps in lib keys could not be used and stays in the lib as it is: {}{more}", bad.join(", ")));
    }
    remember(font, &read, doc);
    warnings
}

/// Records where this version stores something else than the files `read` came from have
/// ([`READ_AS`]).
fn remember(font: &mut Font, read: &Font, doc: Doc<'_>) {
    let mut scratch = font.clone();
    let found = all_records(&mut scratch, doc);
    let mut out = Dict::new();
    let mut note = |owner: String, key: &str, now: Option<&Value>, kept: Option<&Value>, file: Option<&Value>| {
        if with_rest(now.cloned(), kept).as_ref() == file {
            return;
        }
        let mut e = Dict::new();
        for (k, v) in [("file", file), ("now", now)] {
            if let Some(v) = v {
                e.insert(k, v.without_spellings());
            }
        }
        if out.get(&owner).is_none() {
            out.insert(owner.as_str(), Value::Dict(Dict::new()));
        }
        if let Some(Value::Dict(d)) = out.get_mut(&owner) {
            d.insert(key, Value::Dict(e));
        }
    };
    for i in libs(font, doc) {
        let (Some(m), Some(r)) = (font.masters.get(i), read.masters.get(i)) else { continue };
        for key in LIB_KEYS {
            note(master_owner(m), key, found.masters.get(&i).and_then(|r| r.get(key)), m.user_data.get(key), r.user_data.get(key));
        }
    }
    if doc == Doc::Designspace {
        // The files' instances, in the document's order.
        let files: Vec<Option<&Value>> = read.instances.iter().map(|i| i.user_data.get(INSTANCE)).collect();
        let place = |v: &Option<&Value>| v.and_then(Value::as_dict).and_then(|d| d.get(INSTANCE_ORDER)).and_then(place_of);
        let mut order: Vec<usize> = (0..files.len()).collect();
        order.sort_by_key(|i| files.get(*i).and_then(place).unwrap_or(usize::MAX));
        let ordered = files.iter().any(|v| place(v).is_some());
        for (i, inst) in font.instances.iter().enumerate() {
            let at = if ordered { order.get(i).copied() } else { Some(i) };
            let file = at.and_then(|k| files.get(k)).copied().flatten();
            note(instance_owner(i), INSTANCE, found.instances.get(&i), inst.user_data.get(INSTANCE), file);
        }
    }
    if !out.is_empty() {
        Arc::make_mut(&mut font.extra).insert(Family::Ufo, READ_AS, Value::Dict(out));
    }
}

// ── losses ─────────────────────────────────────────────────────────────────────────────────────

/// Which data comes back whole from the files, with our keys: what a loss report leaves out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Carried {
    /// Properties, parameters and the date, of the font and the masters.
    pub info: bool,
    /// The font's settings, the masters' names and flags and a designspace's axes' extra data.
    pub settings: bool,
    /// Metrics, alignment zones, stems, numbers and the masters' guides.
    pub design: bool,
    /// The instances (in a UFO of its own: and the axes).
    pub instances: bool,
    pub features: bool,
}

impl Carried {
    pub const ALL: Self = Carried { info: true, settings: true, design: true, instances: true, features: true };
    pub const NONE: Self = Carried { info: false, settings: false, design: false, instances: false, features: false };
}

#[cfg(test)]
thread_local! {
    /// How often [`carried`] has run on this thread.
    pub(crate) static CARRIED_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Writes `font` without its glyphs to the files `files` names and reads it back with our keys, for
/// what is still not the same. The answer depends on neither the glyphs nor the kerning ([`skeleton`]),
/// which [`ufo::info_losses_may_differ`] builds on.
pub(crate) fn carried(font: &Font, files: FilesFrom) -> Carried {
    #[cfg(test)]
    CARRIED_CALLS.with(|n| n.set(n.get().saturating_add(1)));
    let docs: Vec<Doc<'_>> = if files == FilesFrom::Designspace {
        vec![Doc::Designspace]
    } else {
        let whole = files == FilesFrom::Single && font.masters.len() == 1;
        font.masters.iter().map(|m| if whole { Doc::Ufo(&m.id) } else { Doc::Part(&m.id) }).collect()
    };
    let f = &font.features;
    let features = match features::record(f) {
        None => [&f.prefixes, &f.classes, &f.features].iter().all(|l| l.len() <= MAX_LIST),
        Some(v) => features::apply(&v, &features::read_back(f)).is_some_and(|(f, all)| all && features::record(&f) == Some(v)),
    };
    let mut out = Carried { features, ..Carried::ALL };
    for doc in docs {
        let bare = skeleton(font, doc);
        let back = trip(&stow(&bare, doc), doc).map(|mut back| {
            // A UFO of its own may give its master another id.
            let id = back.masters.first().map(|m| m.id.clone()).unwrap_or_default();
            unstow(&mut back, if doc == Doc::Designspace { doc } else { Doc::Ufo(&id) });
            back
        });
        let Some(back) = back else { return Carried { features, ..Carried::NONE } };
        let left = records(&bare, &back, doc);
        out.info &= !left.any(&[FONT_PARAMS, FONT_PROPERTIES, DATE, MASTER_PARAMS, MASTER_PROPERTIES]);
        out.settings &= !left.any(&[SETTINGS, FONT_EXTRA, AXIS_EXTRA, MASTER]);
        out.design &= !left.any(&[METRICS, ZONES, STEMS, NUMBERS, GUIDES]);
        let same = |a: &Instance, b: &Instance| instance_record(a, b, (&bare.axes, true), None, false).is_none();
        out.instances &= !matches!(doc, Doc::Part(_))
            && bare.instances.len() == back.instances.len()
            && bare.instances.iter().zip(back.instances.iter()).all(|(a, b)| same(a, b))
            && (doc == Doc::Designspace || axes_value(&bare.axes) == axes_value(&back.axes));
    }
    out
}

/// The kerning no lib holds: that of masters that are layers of another source's UFO.
pub(crate) fn kerning_losses(font: &Font, designspace: bool) -> Vec<String> {
    let layer = |id: &str| designspace && font.masters.iter().any(|m| m.id == id && is_layer(m));
    let k = &font.kerning;
    let n: usize = [&k.rtl, &k.vertical]
        .into_iter()
        .flat_map(|t| t.0.iter())
        .filter(|m| layer(&m.master))
        .flat_map(|m| m.firsts.iter())
        .map(|f| f.seconds.len())
        .sum();
    if n > 0 { vec![format!("right-to-left and vertical kerning pairs of masters that are layers of another UFO ({n})")] } else { Vec::new() }
}

#[cfg(test)]
#[allow(clippy::string_slice)]
#[path = "ownkeys_tests.rs"]
mod tests;
