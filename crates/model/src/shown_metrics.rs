//! The metric lines Edit View shows for one glyph: the master's metrics, with a per-script
//! `ascender`, `capHeight` or `descender` parameter in place of the master's line of that kind
//! for glyphs of that script, and in place of the x-height `smallCapHeight` for a small cap or
//! `shoulderHeight` for a glyph of a Middle Eastern, South Asian or Southeast Asian script. A
//! replaced line keeps the master's overshoot, so its zone moves with it.
//!
//! The italic angle a glyph is edited and measured with is [`glyph_italic_angle`].
//!
//! A glyph's script and case are its effective ones: the value it stores, else the one the glyph
//! data gives for its name and code points, as Font View shows them. The engine's `guide.displayLines`, the
//! canvas and the tools' snapping all read the lines here with the document's glyph data, so what
//! is drawn is what is snapped to.

use glyphcraft_glyphdata::{Case, GlyphData};

use crate::param_names::{ITALIC_ANGLE, catalogue_name};
use crate::plist::Value;
use crate::{Font, Glyph, Layer, MAX_COORDINATE, Master, Params, metric};

/// The scripts whose characters stand in a square, not on the lines of the heights.
pub const CJK_SCRIPTS: [&str; 4] = ["han", "hangul", "kana", "bopomofo"];

/// The kind of the line a `shoulderHeight` parameter puts in place of the x-height.
pub const SHOULDER_HEIGHT: &str = "shoulder height";

/// The glyph data's Middle Eastern, South Asian and Southeast Asian scripts, grouped as the
/// Unicode Standard's chapters group them: a `shoulderHeight` without a script prefix is for
/// glyphs of these.
const SHOULDER_SCRIPTS: &[&str] = &[
    // Middle East.
    "arabic",
    "avestan",
    "chorasmian",
    "elymaic",
    "hebrew",
    "mandaic",
    "samaritan",
    "syriac",
    "yezidi",
    // South Asia.
    "bengali",
    "brahmi",
    "chakma",
    "devanagari",
    "divesakuru",
    "gujarati",
    "gurmukhi",
    "kannada",
    "khojki",
    "lepcha",
    "malayalam",
    "oriya",
    "sinhala",
    "tamil",
    "telugu",
    "thaana",
    "tibet",
    "tulu tigalari",
    // Southeast Asia.
    "balinese",
    "batak",
    "buginese",
    "cham",
    "javanese",
    "kawi",
    "kayahli",
    "khmer",
    "lao",
    "lue",
    "myanmar",
    "nyiakeng puachue hmong",
    "pahawh hmong",
    "tagalog",
    "thai",
    "tham",
];

/// One metric line as it is shown for a glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownMetric {
    /// The metric's index in [`Font::metrics`]; `None` for a shoulder height in a font without an
    /// x-height metric.
    pub index: Option<usize>,
    pub kind: String,
    pub name: Option<String>,
    pub filter: Option<String>,
    pub y: f64,
    /// The master's overshoot for the metric (zero for a parameter's own line).
    pub over: f64,
    /// A parameter gives the position.
    pub from_param: bool,
}

impl ShownMetric {
    /// A metric with neither a name nor a glyph scope.
    pub fn is_plain(&self) -> bool {
        self.name.is_none() && self.filter.is_none()
    }
}

/// The script a glyph's per-script parameters are looked up by, in lower case: the one it stores,
/// else the one `data` gives for its name and code points. Without `data`, the built-in database
/// is read.
pub fn glyph_script(glyph: &Glyph, data: Option<&GlyphData>) -> Option<String> {
    if let Some(stored) = glyph.info.script.as_deref() {
        return Some(stored.to_lowercase());
    }
    let from_data = |d: &GlyphData| d.lookup(&glyph.name, &glyph.unicodes).script.map(|s| s.value.to_lowercase());
    match data {
        Some(d) => from_data(d),
        None => GlyphData::new().ok().as_ref().and_then(from_data),
    }
}

/// Whether `glyph` is a small cap: by the case it stores, else by the one `data` gives for its
/// name and code points. Without `data`, the built-in database is read.
fn is_small_cap(glyph: &Glyph, data: Option<&GlyphData>) -> bool {
    if let Some(stored) = glyph.info.case.as_deref() {
        return stored == Case::SmallCaps.as_str();
    }
    let from_data = |d: &GlyphData| d.lookup(&glyph.name, &glyph.unicodes).case.is_some_and(|c| c.value == Case::SmallCaps);
    match data {
        Some(d) => from_data(d),
        None => GlyphData::new().ok().as_ref().is_some_and(from_data),
    }
}

/// A parameter value with an optional script prefix (`greek: 705`, `han:6`): the script in lower
/// case, and the rest as text.
fn scripted(v: &Value) -> Option<(Option<String>, String)> {
    match v {
        Value::Number(n) => Some((None, n.value().as_f64().to_string())),
        Value::String(s) => Some(match s.as_str().split_once(':') {
            Some((script, rest)) => (Some(script.trim().to_lowercase()), rest.trim().to_string()),
            None => (None, s.as_str().trim().to_string()),
        }),
        _ => None,
    }
}

/// The value of parameter `name` for a glyph's script, from the master's parameters and then the
/// font's: an entry for that script first, else (when `plain` allows it) one without a script.
pub fn script_param(font: &Font, master: &Master, name: &str, script: Option<&str>, plain: bool) -> Option<String> {
    let all: Vec<(Option<String>, String)> = master.params.all(name).chain(font.info.params.all(name)).filter_map(scripted).collect();
    let for_script = script.and_then(|sc| all.iter().find(|(s, _)| s.as_deref() == Some(sc)));
    for_script.or_else(|| if plain { all.iter().find(|(s, _)| s.is_none()) } else { None }).map(|(_, v)| v.clone())
}

/// A parameter's text as a coordinate: finite and within the model's limits.
pub fn param_number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite() && n.abs() <= MAX_COORDINATE)
}

/// An `italicAngle` entry for `script` (`None`: an entry without one), the master's before the
/// font's. An entry that is not an angle between -90 and 90 degrees is passed over.
fn italic_param(font: &Font, master: &Master, script: Option<&str>) -> Option<f64> {
    master
        .params
        .0
        .iter()
        .chain(font.info.params.0.iter())
        .filter(|p| !p.disabled && catalogue_name(&p.name) == ITALIC_ANGLE)
        .filter_map(|p| scripted(&p.value))
        .filter(|(s, _)| s.as_deref() == script)
        .find_map(|(_, text)| param_number(&text).filter(|a| a.abs() < 90.0))
}

/// The values of the enabled `italicAngle` entries of `params`, for a cache of measurements to
/// compare.
pub fn italic_entries(params: &Params) -> Vec<&Value> {
    params.0.iter().filter(|p| !p.disabled && catalogue_name(&p.name) == ITALIC_ANGLE).map(|p| &p.value).collect()
}

/// Whether an `italicAngle` entry of `params` names a script.
fn has_scripted_angle(params: &Params) -> bool {
    params.0.iter().any(|p| !p.disabled && catalogue_name(&p.name) == ITALIC_ANGLE && scripted(&p.value).is_some_and(|(s, _)| s.is_some()))
}

/// The italic angle of `master` for a glyph of `script`, in degrees clockwise: the `italicAngle`
/// entry for the script, else the one without a script, else the master's metric. `None` when
/// none of them gives one.
pub fn italic_angle(font: &Font, master: &Master, script: Option<&str>) -> Option<f64> {
    script
        .and_then(|s| italic_param(font, master, Some(s)))
        .or_else(|| italic_param(font, master, None))
        .or_else(|| font.metric(master, metric::ITALIC_ANGLE).map(|v| v.pos))
}

/// [`italic_angle`] for `glyph`. Its script is looked up only when an entry names one.
pub fn glyph_italic_angle(font: &Font, master: &Master, glyph: Option<&Glyph>, data: Option<&GlyphData>) -> Option<f64> {
    let wanted = has_scripted_angle(&master.params) || has_scripted_angle(&font.info.params);
    let script = glyph.filter(|_| wanted).and_then(|g| glyph_script(g, data));
    italic_angle(font, master, script.as_deref())
}

/// How far sideways `master` leans `glyph` for one unit up: the tangent of its italic angle, 0 for an upright one.
pub fn glyph_slant(font: &Font, master: &Master, glyph: Option<&Glyph>, data: Option<&GlyphData>) -> f64 {
    glyph_italic_angle(font, master, glyph, data).filter(|a| a.is_finite() && a.abs() < 90.0).map_or(0.0, |a| a.to_radians().tan())
}

/// [`italic_angle`] for the glyph `layer` belongs to, with the built-in glyph data. A layer that
/// is not one of the font's own (a copy) has no script. While an entry names a script, every call
/// searches the glyphs: what has the glyph calls [`glyph_italic_angle`].
pub fn layer_italic_angle(font: &Font, master: &Master, layer: &Layer) -> Option<f64> {
    let wanted = has_scripted_angle(&master.params) || has_scripted_angle(&font.info.params);
    let glyph = if wanted { font.glyphs.iter().find(|g| g.layers.iter().any(|l| std::ptr::eq(l, layer))) } else { None };
    glyph_italic_angle(font, master, glyph.map(|g| &**g), None)
}

/// The metric lines `master` shows for `glyph`, in the font's metric order (the italic angle left
/// out). In a font without an x-height metric, a shoulder height that applies comes last. `data`
/// gives the glyph's script and case when it stores none ([`glyph_script`]).
pub fn shown_metrics(font: &Font, master: &Master, glyph: &Glyph, data: Option<&GlyphData>) -> Vec<ShownMetric> {
    let script = glyph_script(glyph, data);
    let script = script.as_deref();
    let param = |name: &str, plain: bool| script_param(font, master, name, script, plain).as_deref().and_then(param_number);
    let small_cap = param("smallCapHeight", true).filter(|_| is_small_cap(glyph, data));
    // A small cap has its own height, whatever its script.
    let mut shoulder = param("shoulderHeight", script.is_some_and(|sc| SHOULDER_SCRIPTS.contains(&sc))).filter(|_| small_cap.is_none());
    let mut out = Vec::new();
    for (i, def) in font.metrics.iter().enumerate() {
        if def.kind == metric::ITALIC_ANGLE {
            continue;
        }
        let value = master.metric_values.on(def.id).copied().unwrap_or_default();
        let plain = def.name.is_none() && def.filter.is_none();
        let mut kind = def.kind.as_str();
        let replaced = match kind {
            _ if !plain => None,
            metric::ASCENDER => param("ascender", false),
            metric::CAP_HEIGHT => param("capHeight", false),
            metric::DESCENDER => param("descender", false),
            metric::X_HEIGHT if shoulder.is_some() => {
                kind = SHOULDER_HEIGHT;
                shoulder.take()
            }
            metric::X_HEIGHT => small_cap,
            _ => None,
        };
        out.push(ShownMetric {
            index: Some(i),
            kind: kind.to_string(),
            name: def.name.clone(),
            filter: def.filter.clone(),
            y: replaced.unwrap_or(value.pos),
            over: value.over,
            from_param: replaced.is_some(),
        });
    }
    if let Some(y) = shoulder {
        out.push(ShownMetric { index: None, kind: SHOULDER_HEIGHT.into(), name: None, filter: None, y, over: 0.0, from_param: true });
    }
    out
}

/// The position of the plain metric `kind` among `lines`, or `default` when none is shown.
pub fn shown_pos(lines: &[ShownMetric], kind: &str, default: f64) -> f64 {
    lines.iter().find(|m| m.is_plain() && m.kind == kind).map_or(default, |m| m.y)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_script_ascender_replaces_the_masters_line_and_keeps_its_zone() {
        let font = Font::new("Test");
        let master_id = font.masters.first().unwrap().id.clone();
        let mut master = font.master(&master_id).unwrap().clone();
        master.params.set("ascender", Value::String("greek: 705".into()));
        let over = font.metric(&master, metric::ASCENDER).unwrap().over;
        let mut glyph: Glyph = (**font.glyph("A").unwrap()).clone();
        let latin = shown_metrics(&font, &master, &glyph, None);
        glyph.info.script = Some("Greek".into());
        let greek = shown_metrics(&font, &master, &glyph, None);
        let asc = |lines: &[ShownMetric]| lines.iter().filter(|m| m.kind == metric::ASCENDER).cloned().collect::<Vec<_>>();
        assert_eq!(asc(&greek).len(), 1, "one ascender line, in place of the master's");
        assert_eq!((asc(&greek)[0].y, asc(&greek)[0].over, asc(&greek)[0].from_param), (705.0, over, true));
        assert!(!asc(&latin)[0].from_param);
        assert_eq!(latin.len(), greek.len());
    }

    /// The plain lines of the x-height's place: kind, position and overshoot.
    fn x_lines(lines: &[ShownMetric]) -> Vec<(&str, f64, f64)> {
        lines
            .iter()
            .filter(|m| m.is_plain() && [metric::X_HEIGHT, SHOULDER_HEIGHT].contains(&m.kind.as_str()))
            .map(|m| (m.kind.as_str(), m.y, m.over))
            .collect()
    }

    fn named(name: &str) -> Glyph {
        Glyph::new(name)
    }

    #[test]
    fn a_small_cap_by_the_glyph_data_takes_the_small_cap_height() {
        let font = Font::new("Test");
        let mut master = font.masters.first().unwrap().clone();
        let x = font.metric(&master, metric::X_HEIGHT).unwrap();
        let (pos, over) = (x.pos, x.over);
        master.params.set("smallCapHeight", Value::String("540".into()));
        master.params.set("shoulderHeight", Value::String("latin: 470".into()));
        let data = GlyphData::new().unwrap();
        let mut sc = named("a.sc");
        assert_eq!(x_lines(&shown_metrics(&font, &master, &sc, Some(&data))), [(metric::X_HEIGHT, 540.0, over)]);
        assert_eq!(x_lines(&shown_metrics(&font, &master, &sc, None)), [(metric::X_HEIGHT, 540.0, over)], "the built-in database without data");
        // A stored case wins over the glyph data's, both ways.
        sc.info.case = Some("lower".into());
        master.params.set("shoulderHeight", Value::String("thai: 470".into()));
        assert_eq!(x_lines(&shown_metrics(&font, &master, &sc, Some(&data))), [(metric::X_HEIGHT, pos, over)]);
        let mut a = named("a");
        assert_eq!(x_lines(&shown_metrics(&font, &master, &a, Some(&data))), [(metric::X_HEIGHT, pos, over)]);
        a.info.case = Some("smallCaps".into());
        assert_eq!(x_lines(&shown_metrics(&font, &master, &a, Some(&data))), [(metric::X_HEIGHT, 540.0, over)]);
    }

    #[test]
    fn the_shoulder_height_replaces_the_x_height_in_the_scripts_it_is_for() {
        let mut font = Font::new("Test");
        let id = font.masters.first().unwrap().id.clone();
        font.set_metric_pos(&id, metric::X_HEIGHT, 510.0).unwrap();
        let mut master = font.master(&id).unwrap().clone();
        let over = font.metric(&master, metric::X_HEIGHT).unwrap().over;
        let data = GlyphData::new().unwrap();
        let lines = |font: &Font, master: &Master, name: &str| -> Vec<(String, f64, f64)> {
            x_lines(&shown_metrics(font, master, &named(name), Some(&data))).into_iter().map(|(k, y, o)| (k.to_string(), y, o)).collect()
        };
        let x = vec![(metric::X_HEIGHT.to_string(), 510.0, over)];
        let shoulder = |y: f64| vec![(SHOULDER_HEIGHT.to_string(), y, over)];
        master.params.set("shoulderHeight", Value::String("620".into()));
        for name in ["beh-ar", "alef-hb", "ka-deva", "koKai-thai"] {
            assert_eq!(lines(&font, &master, name), shoulder(620.0), "{name}");
        }
        for name in ["a", "alpha", "uni4E00", "_part.stem"] {
            assert_eq!(lines(&font, &master, name), x, "{name}");
        }
        // An entry with a script prefix is for that script alone, any script.
        master.params.set("shoulderHeight", Value::String("greek: 480".into()));
        assert_eq!(lines(&font, &master, "alpha"), shoulder(480.0));
        assert_eq!(lines(&font, &master, "beh-ar"), x);
        // A value that is no coordinate leaves the x-height.
        master.params.set("shoulderHeight", Value::String("inf".into()));
        assert_eq!(lines(&font, &master, "beh-ar"), x);
        // Without an x-height metric the line comes on its own.
        master.params.set("shoulderHeight", Value::String("620".into()));
        let at = font.metrics.iter().position(|d| d.kind == metric::X_HEIGHT).unwrap();
        let gone = font.metrics.edit().remove(at);
        master.metric_values.take(gone.id);
        assert_eq!(lines(&font, &master, "beh-ar"), [(SHOULDER_HEIGHT.to_string(), 620.0, 0.0)]);
        assert!(lines(&font, &master, "a").is_empty());
    }

    #[test]
    fn a_glyph_without_a_stored_script_takes_the_glyph_datas() {
        let font = Font::new("Test");
        let master_id = font.masters.first().unwrap().id.clone();
        let mut master = font.master(&master_id).unwrap().clone();
        master.params.set("ascender", Value::String("greek: 705".into()));
        let mut alpha: Glyph = (**font.glyph("A").unwrap()).clone();
        alpha.name = "alpha".into();
        alpha.unicodes = vec![0x03B1];
        alpha.info.script = None;
        let data = GlyphData::new().unwrap();
        assert_eq!(glyph_script(&alpha, Some(&data)).as_deref(), Some("greek"));
        let lines = shown_metrics(&font, &master, &alpha, Some(&data));
        let asc = lines.iter().find(|m| m.kind == metric::ASCENDER).unwrap();
        assert_eq!((asc.y, asc.from_param), (705.0, true), "the Greek ascender line");
        assert_eq!(shown_metrics(&font, &master, &alpha, None), lines, "the built-in database without data");
        // A stored script wins over the glyph data's.
        alpha.info.script = Some("latin".into());
        assert!(!shown_metrics(&font, &master, &alpha, Some(&data)).iter().any(|m| m.from_param));
    }

    #[test]
    fn the_italic_angle_is_the_scripts_entry_else_the_plain_one_else_the_metric() {
        let mut font = Font::new("Test");
        let master_id = font.masters.first().unwrap().id.clone();
        let angle = |font: &Font, script: Option<&str>| italic_angle(font, font.master(&master_id).unwrap(), script);
        assert_eq!(angle(&font, Some("cyrillic")), None, "no metric and no parameter");
        font.set_metric_pos(&master_id, metric::ITALIC_ANGLE, 4.0).unwrap();
        assert_eq!(angle(&font, Some("cyrillic")), Some(4.0));

        Arc::make_mut(&mut font.info).params.set("italicAngle", Value::String("cyrillic: 9".into()));
        assert_eq!(angle(&font, Some("cyrillic")), Some(9.0));
        assert_eq!(angle(&font, Some("latin")), Some(4.0));
        assert_eq!(angle(&font, None), Some(4.0));

        // The master's plain entry replaces the metric, not the font's entry for a script.
        Arc::make_mut(&mut font.masters).first_mut().unwrap().params.set("italicAngle", Value::String("6".into()));
        assert_eq!(angle(&font, Some("latin")), Some(6.0));
        assert_eq!(angle(&font, Some("cyrillic")), Some(9.0));

        // An entry that is no angle is passed over.
        Arc::make_mut(&mut font.info).params.set("italicAngle", Value::String("cyrillic: 90".into()));
        assert_eq!(angle(&font, Some("cyrillic")), Some(6.0));

        // By glyph and by layer.
        Arc::make_mut(&mut font.info).params.set("italicAngle", Value::String("cyrillic: 9".into()));
        font.glyphs.get_mut("A").unwrap().info.script = Some("Cyrillic".into());
        let master = font.master(&master_id).unwrap();
        let a = font.glyph("A").unwrap();
        assert_eq!(glyph_italic_angle(&font, master, Some(a), None), Some(9.0));
        assert_eq!(layer_italic_angle(&font, master, a.layers.first().unwrap()), Some(9.0));
        assert_eq!(layer_italic_angle(&font, master, font.glyph("B").unwrap().layers.first().unwrap()), Some(6.0));
    }
}
