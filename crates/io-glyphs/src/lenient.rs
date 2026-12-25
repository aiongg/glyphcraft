//! Reading of files that break the format's rules in ways real files do (M1.10). What is read in
//! a plainer form is reported, and only what the rows on names and code points say is lost on saving:
//!
//! | File | Reads as | Saves as |
//! |---|---|---|
//! | a metric of 9223372036854775808, the number the reference app stores for "no value" | a metric the master does not state (0 where other masters state it) | the same number, while the master's value is 0, in the form of the version written ([`convert_unset`]) |
//! | no masters | one master, with the id the glyphs' layers use | that master |
//! | layers of one glyph with the same id | all but the first get an id of their own, and stay layers of their master | with their new ids |
//! | a control character in a glyph name | the name without it, with a counter (`A.001`) where another glyph has that name; what refers to the glyph follows | the new name |
//! | a code point beyond Unicode, or more than 1,024 on one glyph | the glyph without them | without them |
//! | a path without the required `closed` key | a closed path, as glyphsLib reads it | that path, with `closed = 1` |

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Family, Font, Layer, MAX_UNICODES, Master, MetricDef, MetricValue, PerAxis, Shape};
use glyphcraft_plist::{Array, Dict, Num, Number, Value};

/// 2^63: the largest 64-bit integer plus one, as the format writes a metric without a value.
const UNSET: f64 = 9_223_372_036_854_775_808.0;
/// The native entry of a master's extra data that holds its `metricValues` as written, when some
/// of them have no value.
pub(crate) const METRIC_VALUES: &str = "com.glyphcraft.unsetMetricValues";
/// The native entry beside it: which metric each of them was read for ([`metric_ids`]).
pub(crate) const METRIC_IDS: &str = "com.glyphcraft.unsetMetricIds";
/// The id of a master made for a file whose layers name none.
const MASTER_ID: &str = "m01";
/// Most warnings about one file's glyphs.
pub(crate) const MAX_WARNINGS: usize = 100;

/// Whether a number is the format's "no value".
pub(crate) fn is_unset(v: &Value) -> bool {
    v.as_num().is_some_and(|n| Num::as_f64(n) == UNSET)
}

/// Whether an entry of `metricValues` has a number without a value.
pub(crate) fn has_unset(entry: &Value) -> bool {
    entry.as_dict().is_some_and(|d| d.entries.iter().any(|(_, v)| is_unset(v)))
}

/// The metrics of a font, each told apart by its type, name and filter, and by its place among equal ones.
pub(crate) fn metric_ids(metrics: &[MetricDef]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut id = |m: &MetricDef| {
        let id = format!("{}\n{}\n{}", m.kind, m.name.as_deref().unwrap_or_default(), m.filter.as_deref().unwrap_or_default());
        let n = seen.entry(id.clone()).and_modify(|n| *n = n.saturating_add(1)).or_insert(0);
        format!("{id}\n{n}")
    };
    metrics.iter().map(&mut id).collect()
}

/// The `metricValues` of `m` as written that have no value, by the metric they were read for.
pub(crate) fn unset_values<'a>(m: &'a Master, metrics: &'a [String]) -> HashMap<&'a str, &'a Value> {
    let list = |key: &str| m.extra.get(Family::Native, key).and_then(Value::as_array).map(|a| a.items.as_slice());
    let items = list(METRIC_VALUES).unwrap_or_default();
    let ids: Vec<&str> = match list(METRIC_IDS) {
        Some(ids) => ids.iter().map(|id| id.as_str().unwrap_or_default()).collect(),
        // A document saved without them: in the metrics' order, while there are as many.
        None => metrics.iter().map(String::as_str).filter(|_| metrics.len() == items.len()).collect(),
    };
    ids.into_iter().zip(items).filter(|(_, item)| has_unset(item)).collect()
}

/// Notes which metrics the masters' kept values were read for: the font's metrics can change before they are written.
pub(crate) fn keep_metric_ids(font: &mut Font) {
    let kept = |m: &Master| m.extra.get(Family::Native, METRIC_VALUES).is_some();
    if !font.masters.iter().any(kept) {
        return;
    }
    let items: Vec<Value> = metric_ids(&font.metrics).into_iter().map(|id| Value::String(id.as_str().into())).collect();
    let ids = Value::Array(Array { items, ..Default::default() });
    for m in Arc::make_mut(&mut font.masters).iter_mut().filter(|m| kept(m)) {
        m.extra.insert(Family::Native, METRIC_IDS, ids.clone());
    }
}

/// Which of `metrics` version 2 holds under each of its master keys.
fn keyed_places(metrics: &[MetricDef]) -> Vec<(&'static str, usize)> {
    let place = |kind: &str| metrics.iter().position(|d| d.is_plain(kind));
    crate::v2::keyed_metrics().filter_map(|(kind, key)| Some((key, place(kind)?))).collect()
}

/// Gives the masters' metrics without a value the form of format version `to`, for a document read
/// from version 2 or going into it: version 2 states the number under the metric's own key, later
/// versions in the item of `metricValues`. A metric set since has a value, and gets neither. Returns
/// a line for each overshoot of such a metric, which version 2 can only write at a position.
pub(crate) fn convert_unset(font: &mut Font, to: u32) -> Vec<String> {
    let mut lost = Vec::new();
    let unset = |m: &Master| {
        let keyed = crate::v2::metric_keys().any(|key| m.extra.get(Family::Glyphs, key).is_some_and(is_unset));
        if to == 2 { m.extra.get(Family::Native, METRIC_VALUES).is_some() } else { keyed }
    };
    if !font.masters.iter().any(unset) {
        return lost;
    }
    let places = keyed_places(&font.metrics);
    let ids = metric_ids(&font.metrics);
    for m in Arc::make_mut(&mut font.masters).iter_mut().filter(|m| unset(m)) {
        if to == 2 {
            // The field still says what was read from the item.
            let kept_item = |item: &Value, i: usize| crate::plain_metric_value(item) == Some(m.metric_values.at_place(&font.metrics, i));
            let kept: Vec<(&str, usize, Value)> = {
                let items = unset_values(m, &ids);
                let pos = |i: usize| {
                    let item: &Value = items.get(ids.get(i)?.as_str())?;
                    item.as_dict()?.get("pos").filter(|v| is_unset(v) && kept_item(item, i)).cloned()
                };
                places.iter().filter_map(|(key, i)| Some((*key, *i, pos(*i)?))).collect()
            };
            for (key, i, pos) in kept {
                m.extra.insert(Family::Glyphs, key, pos);
                if let Some(v) = font.metrics.get(i).and_then(|d| m.metric_values.on_mut(d.id)).filter(|v| v.over != 0.0) {
                    v.over = 0.0;
                    let kind = font.metrics.get(i).map(|d| d.kind.as_str()).unwrap_or_default();
                    let name = if m.name.is_empty() { &m.id } else { &m.name };
                    lost.push(format!("master `{name}`: the overshoot of the metric `{kind}`, which has no position"));
                }
            }
            m.extra.remove(Family::Native, METRIC_VALUES);
            m.extra.remove(Family::Native, METRIC_IDS);
        } else {
            let mut items = vec![Dict::new(); ids.len()];
            for key in crate::v2::metric_keys() {
                if !m.extra.get(Family::Glyphs, key).is_some_and(is_unset) {
                    continue;
                }
                let Some(pos) = m.extra.remove(Family::Glyphs, key) else { continue };
                // Without a place no master states the metric, and the document has none.
                let Some((_, i)) = places.iter().find(|(k, _)| *k == key) else { continue };
                let Some(value) = Some(m.metric_values.at_place(&font.metrics, *i)).filter(|v| v.pos == 0.0) else { continue };
                let Some(item) = items.get_mut(*i) else { continue };
                if let Some(over) = Number::float(value.over).filter(|_| value.over != 0.0) {
                    item.entries.push(("over".into(), Value::Number(over)));
                }
                item.entries.push(("pos".into(), pos));
            }
            let items = items.into_iter().map(Value::Dict).collect();
            m.extra.insert(Family::Native, METRIC_VALUES, Value::Array(Array { items, ..Default::default() }));
        }
    }
    if to != 2 {
        keep_metric_ids(font);
    }
    lost
}

/// The path a shape kept as written makes when it is closed: `None` for a shape that states
/// `closed`, that is no path, or whose nodes make no outline.
fn closed_path(s: &Shape, version: u32) -> Option<Shape> {
    let Shape::Raw(raw) = s else { return None };
    let d = raw.value.as_dict().filter(|_| raw.family == Family::Glyphs)?;
    if d.get("nodes").is_none() || d.get("ref").is_some() || d.get("closed").is_some() {
        return None;
    }
    let mut d = d.clone();
    d.insert_at(0, "closed", crate::int(1));
    let read = if version == 2 { crate::v2::read_path(Value::Dict(d))? } else { crate::shape::read_shape(Value::Dict(d), version) };
    matches!(read, Shape::Path(_)).then_some(read)
}

/// Reads the paths that do not say whether they are closed as closed ones. This runs before anything
/// that goes by a layer's list of paths.
pub(crate) fn close_paths(font: &mut Font, warnings: &mut Vec<String>) {
    let version = font.source.glyphs_version.unwrap_or(3);
    let has_raw = |l: &Layer| {
        let background = l.info.background.iter().flat_map(|b| b.shapes.iter());
        l.shapes.iter().chain(background).any(|s| matches!(s, Shape::Raw(_)))
    };
    let close = |shapes: &mut [Shape]| {
        let mut count = 0usize;
        for s in shapes {
            if let Some(path) = closed_path(s, version) {
                *s = path;
                count += 1;
            }
        }
        count
    };
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(has_raw)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let name = g.name.clone();
        for l in g.layers.iter_mut().filter(|l| has_raw(l)) {
            let mut count = close(&mut l.shapes);
            if l.info.background.is_some() {
                count += l.info.background.as_mut().map_or(0, |b| close(&mut b.shapes));
            }
            if count > 0 && warnings.len() < MAX_WARNINGS {
                let paths = if count == 1 { "1 path has".to_string() } else { format!("{count} paths have") };
                warnings.push(format!("the glyph `{name}`, layer `{}`: {paths} no `closed` key, read as closed", l.id));
            }
        }
    }
}

/// Makes a font read from a file that breaks the format's rules one the model takes. The warnings
/// say what was changed.
pub(crate) fn repair(font: &mut Font) -> Vec<String> {
    let mut warnings = Vec::new();
    add_master(font, &mut warnings);
    report_unset(font, &mut warnings);
    renumber_layers(font, &mut warnings);
    plain_names(font, &mut warnings);
    usable_code_points(font, &mut warnings);
    warnings
}

/// Gives a glyph whose name holds control characters its name without them.
fn plain_names(font: &mut Font, warnings: &mut Vec<String>) {
    let odd: Vec<String> = font.glyphs.iter().filter(|g| g.name.chars().any(char::is_control)).map(|g| g.name.clone()).collect();
    if odd.is_empty() {
        return;
    }
    let mut taken: HashSet<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let mut counters: HashMap<String, usize> = HashMap::new();
    let mut pairs = Vec::with_capacity(odd.len());
    for old in odd {
        let kept: String = old.chars().filter(|c| !c.is_control()).collect();
        let base = if kept.trim().is_empty() { "glyph".to_string() } else { kept };
        let mut new = base.clone();
        // A counter per base name: names are only added, so none is tried twice.
        let n = counters.entry(base.clone()).or_default();
        while !taken.insert(new.clone()) {
            *n += 1;
            new = format!("{base}.{n:03}");
        }
        pairs.push((old, new));
    }
    // A name this cannot mend (one too long) stays, and the check after this names it.
    if glyphcraft_model::rename_glyphs(font, &pairs).is_err() {
        return;
    }
    for (old, new) in pairs {
        if warnings.len() < MAX_WARNINGS {
            warnings.push(format!("the glyph name `{}` holds a control character: the glyph is now `{new}`", old.escape_debug()));
        }
    }
}

/// Takes the code points no character has, and those past the most a glyph may have, off the glyphs.
fn usable_code_points(font: &mut Font, warnings: &mut Vec<String>) {
    for i in 0..font.glyphs.len() {
        let Some(g) = font.glyphs.as_arcs().get(i) else { continue };
        if g.unicodes.len() <= MAX_UNICODES && g.unicodes.iter().all(|u| char::from_u32(*u).is_some()) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let before = g.unicodes.len();
        g.unicodes.retain(|u| char::from_u32(*u).is_some());
        g.unicodes.truncate(MAX_UNICODES);
        if warnings.len() < MAX_WARNINGS {
            let left_out = before - g.unicodes.len();
            warnings.push(format!(
                "{left_out} code points of the glyph `{}` were left out: they are beyond Unicode, or past the {MAX_UNICODES} a glyph can have",
                g.name
            ));
        }
    }
}

fn add_master(font: &mut Font, warnings: &mut Vec<String>) {
    if !font.masters.is_empty() {
        return;
    }
    let layers = || font.glyphs.iter().flat_map(|g| g.layers.iter());
    let id = layers().find(|l| l.is_master_layer()).or_else(|| layers().next()).map_or_else(|| MASTER_ID.to_string(), |l| l.master.clone());
    // An axis value a format 2 file leaves out is 100.
    let origin = if font.source.glyphs_version == Some(2) { 100.0 } else { 0.0 };
    warnings.push(format!("the file has no master: one was added, with the id `{id}`"));
    let master = Master {
        id,
        name: "Regular".into(),
        location: PerAxis::as_read(vec![origin; font.axes.len()]),
        metric_values: font.metrics.at(vec![MetricValue::default(); font.metrics.len()]),
        ..Default::default()
    };
    Arc::make_mut(&mut font.masters).push(master);
}

fn report_unset(font: &Font, warnings: &mut Vec<String>) {
    for m in font.masters.iter() {
        let mut what: Vec<String> =
            crate::v2::metric_keys().filter(|k| m.extra.get(Family::Glyphs, k).is_some_and(is_unset)).map(str::to_string).collect();
        if let Some(kept) = m.extra.get(Family::Native, METRIC_VALUES).and_then(Value::as_array) {
            let kinds = font.metrics.iter().map(|d| d.kind.as_str()).chain(std::iter::repeat("a further metric"));
            what.extend(kept.items.iter().zip(kinds).filter(|(v, _)| has_unset(v)).map(|(_, kind)| kind.to_string()));
        }
        if !what.is_empty() && warnings.len() < MAX_WARNINGS {
            let name = if m.name.is_empty() { &m.id } else { &m.name };
            warnings.push(format!("the master `{name}` has no value for {} (the file states the number that stands for none)", what.join(", ")));
        }
    }
}

fn renumber_layers(font: &mut Font, warnings: &mut Vec<String>) {
    for i in 0..font.glyphs.len() {
        let Some(g) = font.glyphs.as_arcs().get(i) else { continue };
        let mut ids: HashSet<&str> = HashSet::with_capacity(g.layers.len());
        if g.layers.iter().all(|l| ids.insert(l.id.as_str())) {
            continue;
        }
        let mut taken: HashSet<String> = g.layers.iter().map(|l| l.id.clone()).collect();
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let name = g.name.clone();
        let mut seen: HashSet<String> = HashSet::new();
        let mut next: HashMap<String, usize> = HashMap::new();
        for l in &mut g.layers {
            if seen.insert(l.id.clone()) {
                continue;
            }
            let number = next.entry(l.id.clone()).or_insert(2);
            let mut id = format!("{} #{number}", l.id);
            while taken.contains(&id) {
                *number += 1;
                id = format!("{} #{number}", l.id);
            }
            if warnings.len() < MAX_WARNINGS {
                warnings.push(format!("the glyph `{name}` has several layers with the id `{}`: one of them has the id `{id}` now", l.id));
            }
            taken.insert(id.clone());
            seen.insert(id.clone());
            l.id = id;
        }
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::metric;

    use super::*;
    use crate::{read_reporting, write};

    fn read(text: &str) -> (Font, Vec<String>) {
        read_reporting(text).unwrap_or_else(|e| panic!("{e}"))
    }

    fn v2(masters: &str, glyphs: &str) -> String {
        format!(
            "{{\nfamilyName = Lenient;\nfontMaster = ({masters});\nglyphs = ({glyphs});\nunitsPerEm = 1000;\nversionMajor = 1;\nversionMinor = 0;\n}}\n"
        )
    }

    const UNSET_MASTER: &str = "{\nascender = 800;\ncapHeight = 9223372036854775808;\ndescender = 0;\nid = m01;\nxHeight = 9223372036854775808;\n}";

    #[test]
    fn a_format_2_metric_without_a_value_reads_as_unset_and_is_saved_so() {
        let (font, warnings) = read(&v2(UNSET_MASTER, ""));
        assert!(warnings.len() == 1 && warnings[0].contains("no value for capHeight, xHeight"), "{warnings:?}");
        let m = &font.masters[0];
        assert!(font.metric(m, metric::CAP_HEIGHT).is_none() && font.metric(m, metric::ASCENDER).is_some());
        let out = write(&font).unwrap();
        assert!(out.contains("capHeight = 9223372036854775808;") && out.contains("xHeight = 9223372036854775808;"), "{out}");

        // Another master states the cap height: this one's is 0 until it is set.
        let two = format!("{UNSET_MASTER},\n{{\nascender = 800;\ncapHeight = 700;\ndescender = 0;\nid = m02;\n}}");
        let (mut font, _) = read(&v2(&two, ""));
        assert_eq!(font.metric(&font.masters[0], metric::CAP_HEIGHT).map(|v| v.pos), Some(0.0));
        assert!(write(&font).unwrap().contains("capHeight = 9223372036854775808;"));
        let at = font.metrics.iter().position(|d| d.kind == metric::CAP_HEIGHT).unwrap();
        Arc::make_mut(&mut font.masters)[0].metric_values.on_mut(font.metrics[at].id).unwrap().pos = 650.0;
        let out = write(&font).unwrap();
        assert!(out.contains("capHeight = 650;") && !out.contains("capHeight = 9223372036854775808;"), "{out}");
    }

    #[test]
    fn a_format_3_metric_without_a_value_reads_as_unset_and_is_saved_so() {
        let text = "{\n.formatVersion = 3;\nfamilyName = Lenient;\nfontMaster = (\n{\nid = m01;\nmetricValues = (\n{\npos = 800;\n},\n{\npos = 9223372036854775808;\n}\n);\nname = Regular;\n}\n);\nglyphs = (\n);\nmetrics = (\n{\ntype = ascender;\n},\n{\ntype = \"x-height\";\n}\n);\nunitsPerEm = 1000;\nversionMajor = 1;\nversionMinor = 0;\n}\n";
        let (mut font, warnings) = read(text);
        assert!(warnings.len() == 1 && warnings[0].contains("`Regular` has no value for x-height"), "{warnings:?}");
        assert_eq!(font.masters[0].metric_values.on(font.metrics[1].id), Some(&MetricValue::default()));
        assert!(write(&font).unwrap().contains("pos = 9223372036854775808;"));
        Arc::make_mut(&mut font.masters)[0].metric_values.on_mut(font.metrics[1].id).unwrap().pos = 500.0;
        let out = write(&font).unwrap();
        assert!(out.contains("pos = 500;") && out.contains("pos = 800;") && !out.contains("9223372036854775808"), "{out}");
    }

    #[test]
    fn a_metric_that_takes_the_place_of_one_without_a_value_has_its_own() {
        let text = "{\n.formatVersion = 3;\nfamilyName = Lenient;\nfontMaster = (\n{\nid = m01;\nmetricValues = (\n{\npos = 800;\n},\n{\npos = 9223372036854775808;\n}\n);\nname = Regular;\n}\n);\nglyphs = (\n);\nmetrics = (\n{\ntype = ascender;\n},\n{\ntype = \"x-height\";\n}\n);\nunitsPerEm = 1000;\nversionMajor = 1;\nversionMinor = 0;\n}\n";
        // Another metric of 0 in its place.
        let (mut font, _) = read(text);
        font.metrics.edit()[1].kind = metric::BASELINE.into();
        assert!(!write(&font).unwrap().contains("9223372036854775808"));
        // The same metrics in another order.
        let (mut font, _) = read(text);
        font.metrics.edit().swap(0, 1);
        let out = write(&font).unwrap();
        let (unset, set) = (out.find("pos = 9223372036854775808;"), out.find("pos = 800;"));
        assert!(unset.is_some() && unset < set, "{out}");
    }

    #[test]
    fn a_file_without_masters_gets_one_that_takes_the_layers() {
        let glyph = "\n{\nglyphname = a;\nlayers = (\n{\nlayerId = m7;\nwidth = 611;\n}\n);\nunicode = 0061;\n}\n";
        let (font, warnings) = read(&v2("", glyph));
        assert!(warnings.len() == 1 && warnings[0].contains("no master: one was added, with the id `m7`"), "{warnings:?}");
        assert_eq!(font.glyph("a").unwrap().layer("m7").unwrap().width, 611.0);
        let (again, warnings) = read(&write(&font).unwrap());
        assert!(warnings.is_empty() && again.masters.len() == 1, "{warnings:?}");
        assert_eq!(again.glyph("a").unwrap().layer("m7").unwrap().width, 611.0);
        // No layers to take an id from.
        assert_eq!(read(&v2("", "")).0.masters[0].id, MASTER_ID);
    }

    #[test]
    fn a_name_with_a_control_character_and_code_points_beyond_unicode_are_mended() {
        let layer = "layers = (\n{\nlayerId = m01;\nwidth = 500;\n}\n);";
        let user = "layers = (\n{\ncomponents = (\n{\nname = \"a\\001\";\n}\n);\nlayerId = m01;\nwidth = 500;\n}\n);";
        let glyphs = format!(
            "\n{{\nglyphname = a;\n{layer}\nunicode = 0061;\n}},\n{{\nglyphname = \"a\\001\";\n{layer}\nunicode = \"0062,110000\";\n}},\n{{\nglyphname = c;\n{user}\n}}\n"
        );
        let (font, warnings) = read(&v2("{\nascender = 800;\ndescender = -200;\nid = m01;\n}", &glyphs));
        let names: Vec<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["a", "a.001", "c"], "{warnings:?}");
        assert_eq!(font.glyph("a.001").unwrap().unicodes, [0x62]);
        let glyphcraft_model::Shape::Component(c) = &font.glyph("c").unwrap().layers[0].shapes[0] else { panic!("no component") };
        assert_eq!(c.glyph, "a.001", "what refers to the glyph follows");
        assert!(warnings.len() == 2 && warnings[0].contains("control character") && warnings[1].contains("beyond Unicode"), "{warnings:?}");
    }

    #[test]
    fn two_layers_with_one_id_are_both_kept() {
        let layer = |width: u32| format!("{{\nlayerId = m01;\nwidth = {width};\n}}");
        let glyph = format!("\n{{\nglyphname = a;\nlayers = (\n{},\n{},\n{}\n);\nunicode = 0061;\n}}\n", layer(500), layer(510), layer(520));
        let (font, warnings) = read(&v2("{\nascender = 800;\ndescender = -200;\nid = m01;\n}", &glyph));
        assert!(warnings.len() == 2 && warnings[0].contains("the glyph `a` has several layers with the id `m01`"), "{warnings:?}");
        let (again, warnings) = read(&write(&font).unwrap());
        assert!(warnings.is_empty(), "{warnings:?}");
        let layers: Vec<(&str, &str, f64)> = again.glyph("a").unwrap().layers.iter().map(|l| (l.id.as_str(), l.master.as_str(), l.width)).collect();
        assert_eq!(layers, [("m01", "m01", 500.0), ("m01 #2", "m01", 510.0), ("m01 #3", "m01", 520.0)]);
    }

    #[test]
    fn a_path_without_the_closed_key_reads_as_closed_in_every_version() {
        let master = "{\nascender = 800;\ndescender = -200;\nid = m01;\n}";
        let nodes = "nodes = (\n\"100 0 LINE\",\n\"300 0 LINE\",\n\"200 500 LINE\"\n);";
        // The second path says it is open and stays so; the third has no outline and stays as written.
        let layer = format!(
            "layers = (\n{{\nbackground = {{\npaths = (\n{{\n{nodes}\n}}\n);\n}};\nlayerId = m01;\npaths = (\n{{\n{nodes}\n}},\n{{\nclosed = 0;\n{nodes}\n}},\n{{\nnodes = (\n\"1 2 WAVE\"\n);\n}}\n);\nwidth = 500;\n}}\n);"
        );
        let two = v2(master, &format!("\n{{\nglyphname = a;\n{layer}\n}}\n"));
        let v34 = |version: u32| {
            let nodes = "nodes = (\n(100,0,l),\n(300,0,l),\n(200,500,l)\n);";
            format!(
                "{{\n.formatVersion = {version};\nfamilyName = Lenient;\nfontMaster = (\n{{\nid = m01;\nname = Regular;\n}}\n);\nglyphs = (\n{{\nglyphname = a;\nlayers = (\n{{\nbackground = {{\nshapes = (\n{{\n{nodes}\n}}\n);\n}};\nlayerId = m01;\nshapes = (\n{{\n{nodes}\n}},\n{{\nclosed = 0;\n{nodes}\n}},\n{{\nnodes = (\n(1,2,w)\n);\n}}\n);\nwidth = 500;\n}}\n);\n}}\n);\nunitsPerEm = 1000;\nversionMajor = 1;\nversionMinor = 0;\n}}\n"
            )
        };
        for text in [two, v34(3), v34(4)] {
            let (font, warnings) = read(&text);
            let closed: Vec<&String> = warnings.iter().filter(|w| w.contains("`closed`")).collect();
            assert!(closed.len() == 1 && closed[0].contains("the glyph `a`, layer `m01`: 2 paths have no `closed` key"), "{warnings:?}");
            let layer = &font.glyph("a").unwrap().layers[0];
            let Shape::Path(first) = &layer.shapes[0] else { panic!("no path") };
            // The file writes a closed path's start node last.
            let xs: Vec<f64> = first.nodes.iter().map(|n| n.x).collect();
            assert!(first.closed && xs == [200.0, 100.0, 300.0], "{xs:?}");
            assert!(matches!(&layer.shapes[1], Shape::Path(p) if !p.closed));
            assert!(matches!(&layer.shapes[2], Shape::Raw(_)));
            let background = layer.info.background.as_ref().unwrap();
            assert!(matches!(&background.shapes[0], Shape::Path(p) if p.closed));
            // Saved with the key, so the next reading has nothing to say of it.
            let out = write(&font).unwrap();
            assert_eq!(out.matches("closed = 1;").count(), 2, "{out}");
            let (again, warnings) = read(&out);
            assert!(!warnings.iter().any(|w| w.contains("`closed`")), "{warnings:?}");
            assert_eq!(write(&again).unwrap(), out);
        }
    }
}
