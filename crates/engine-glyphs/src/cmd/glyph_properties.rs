//! `glyph.properties`: every field the Font View inspector and the Selection Info panel show for a set of glyphs, with
//! the value the glyphs share (or a mark that they differ), where the value comes from, and the command an edit of the
//! field runs. The metric fields come from `spacing.getSharedMetrics`, read in one master. Behaviour notes:
//! `docs/spec/05-font-view.md` § 2.

use std::sync::Arc;

use glyphcraft_geom::Several;
use glyphcraft_model::{ColorLabel, Font, Glyph, GlyphProps, Prop, PropSource, glyph_props, keeps_alternates, metric};
use serde_json::{Map, Value, json};

use super::*;
use crate::params::{Params, TargetKind};

/// The metric fields, as `spacing.getSharedMetrics` names them, with their setters.
const METRICS: [(&str, &str); 7] = [
    ("left", "spacing.setLeftSidebearing"),
    ("right", "spacing.setRightSidebearing"),
    ("width", "spacing.setWidth"),
    ("top", "spacing.setTopSidebearing"),
    ("bottom", "spacing.setBottomSidebearing"),
    ("vertOrigin", "spacing.setVerticalOrigin"),
    ("vertWidth", "spacing.setVerticalWidth"),
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "glyph.properties",
            "Glyph Properties",
            [],
            None,
            "{glyphs: [names], master?: id (default: the first master)} what the inspector and Selection Info show for these glyphs together. A field shows `text` only when every glyph gives the same text; otherwise `mixed` is true and `text` is empty. `source` says where the shared value comes from: stored (set on the glyph), glyphData (the glyph data gives it; `dataSource` is custom, database, synthesised or default), none, or mixed when the glyphs differ. Each field names the command an edit runs and the parameter that takes the value; the edit goes to every glyph (`single`: only with one glyph; `perLayer`: pass `layer: master`). Metric fields read each glyph's layer in `master`: the metrics key that applies, else the measured value to two decimals; a vertical width no layer stores is the master's ascender to descender → {glyphs, master, missing: [glyphs without the master's layer], fields: {name|unicode|productionName|script|category|subCategory|case|direction|sortName|note|leftGroup|rightGroup|topGroup|bottomGroup|leftKey|rightKey|widthKey|color|layerColor: {text, mixed, source, dataSource?, command, param, single?, perLayer?}}, metrics: {left|right|width|top|bottom|vertOrigin|vertWidth: {text, mixed, value: number | null, range?: {least, most, none?: true (some have no number)} (where mixed: the smallest and the largest), key: text | null, source: \"metricsKey\" | \"measured\" | \"default\" | \"none\" | \"mixed\", derived: bool, command, param, perLayer}}, export: {value: bool | null, mixed, command, param}, tags: {value: [tags] | null, mixed, add, remove, param}, sortNameStored: bool | null}",
            has_doc,
            properties
        ).own_text(const { &["text"] })
        .targets(&[TargetKind::Glyphs]),
    ]
}

/// A colour label as the colour fields hold it: the index, `#RRGGBBAA`, or empty for none.
fn color_text(color: Option<ColorLabel>) -> String {
    match color {
        None => String::new(),
        Some(ColorLabel::Index(i)) => i.to_string(),
        Some(ColorLabel::Rgba([r, g, b, a])) => {
            let byte = |v: f64| (if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 } * 255.0).round() as u8;
            format!("#{:02X}{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b), byte(a))
        }
    }
}

/// `n` as a field shows it: at most two decimals, no trailing zeros, no negative zero.
fn number_text(n: f64) -> String {
    let rounded = (n * 100.0).round() / 100.0;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{rounded:.2}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The entry every item equals, or `None` when two differ or there is none.
fn common<T: PartialEq + Clone>(items: impl IntoIterator<Item = T>) -> Option<T> {
    let mut items = items.into_iter();
    let first = items.next()?;
    items.all(|x| x == first).then_some(first)
}

/// One glyph's text and source for a field.
struct Cell {
    text: String,
    source: &'static str,
    data_source: Option<&'static str>,
}

impl Cell {
    /// A value kept on the glyph: stored when not empty.
    fn stored(text: String) -> Cell {
        let source = if text.is_empty() { "none" } else { "stored" };
        Cell { text, source, data_source: None }
    }

    /// A property the glyph data can give.
    fn prop(prop: &Prop) -> Cell {
        let (source, data_source) = match prop.source {
            PropSource::Stored => ("stored", None),
            PropSource::None => ("none", None),
            other => ("glyphData", Some(other.as_str())),
        };
        Cell { text: prop.value.clone().unwrap_or_default(), source, data_source }
    }
}

/// The field entry for the cells of every glyph.
fn field(cells: &[Cell], command: &str, param: &str) -> Value {
    let text = common(cells.iter().map(|c| c.text.as_str()));
    let source = common(cells.iter().map(|c| c.source)).unwrap_or("mixed");
    let mut out = json!({
        "text": text.unwrap_or_default(),
        "mixed": text.is_none() && !cells.is_empty(),
        "source": source,
        "command": command,
        "param": param,
    });
    if let (Some(map), Some(Some(data))) = (out.as_object_mut(), common(cells.iter().map(|c| c.data_source))) {
        map.insert("dataSource".into(), json!(data));
    }
    out
}

/// The vertical width a layer that stores none takes: the master's ascender to its descender.
fn default_vertical_width(font: &Font, master: &str) -> Option<f64> {
    let upm = f64::from(font.units_per_em);
    let m = font.masters.iter().find(|m| m.id == master)?;
    let width = font.metric_pos(m, metric::ASCENDER, upm * 0.8) - font.metric_pos(m, metric::DESCENDER, -upm * 0.2);
    width.is_finite().then_some(width)
}

/// The metric fields, from `spacing.getSharedMetrics`. A glyph without the master's layer shows an empty field, so
/// a value the others share is mixed with it.
fn metrics(s: &mut Session, names: &[String], master: &str) -> Result<(Map<String, Value>, Vec<String>)> {
    let shared = super::spacing_shared::get_shared(s, &json!({"glyphs": names, "layer": master})).ok();
    let missing: Vec<String> = match &shared {
        Some(r) => r.get("missing").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()),
        None => Some(names.to_vec()),
    }
    .unwrap_or_default();
    let derived: Vec<&str> = shared
        .as_ref()
        .and_then(|r| r.get("derived"))
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let font = s.font()?;
    let mut out = Map::new();
    for (name, command) in METRICS {
        let entry = shared.as_ref().and_then(|r| r.get("fields")).and_then(|f| f.get(name));
        let mut mixed = entry.and_then(|e| e.get("mixed")).and_then(Value::as_bool).unwrap_or(false);
        let key = entry.and_then(|e| e.get("key")).and_then(Value::as_str).filter(|_| !mixed);
        let mut value = entry.and_then(|e| e.get("value")).and_then(Value::as_f64).filter(|v| v.is_finite() && !mixed);
        let mut source = if mixed {
            "mixed"
        } else if key.is_some() {
            "metricsKey"
        } else if value.is_some() {
            "measured"
        } else {
            "none"
        };
        if name == "vertWidth" && source == "none" && shared.is_some() {
            value = default_vertical_width(font, master);
            if value.is_some() {
                source = "default";
            }
        }
        let mut text = match (key, value) {
            (Some(k), _) => k.to_string(),
            (None, Some(v)) => number_text(v),
            (None, None) => String::new(),
        };
        let mut range = entry.and_then(|e| e.get("range")).cloned();
        if !missing.is_empty() && shared.is_some() && !text.is_empty() {
            range = value.map(|value| json!(Several { least: value, most: value, none: true }));
            (mixed, text, value, source) = (true, String::new(), None, "mixed");
        }
        let key = if mixed { None } else { key };
        let mut field = json!({
            "text": text, "mixed": mixed, "value": value, "key": key, "source": source,
            "derived": derived.contains(&name), "command": command, "param": "value", "perLayer": true,
        });
        if let (Some(field), Some(mut range)) = (field.as_object_mut(), range) {
            if let Some(range) = range.as_object_mut().filter(|_| !missing.is_empty()) {
                range.insert("none".into(), json!(true));
            }
            field.insert("range".into(), range);
        }
        out.insert(name.into(), field);
    }
    Ok((out, missing))
}

fn properties(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.properties", v)?;
    let names = p.opt_glyphs("glyphs", s.font()?)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let master = match p.opt_str("master")? {
        Some(id) => {
            if !s.font()?.masters.iter().any(|m| m.id == id) {
                return Err(p.bad(format!("there is no master `{id}`")));
            }
            id.to_string()
        }
        None => s.font()?.default_master()?.id.clone(),
    };
    let cache = s.effective_props()?;
    let data = s.glyph_data()?;
    let (metric_fields, missing) = metrics(s, &names, &master)?;
    let font = s.font()?;
    let keep = keeps_alternates(font);
    let glyphs: Vec<&Glyph> = names.iter().filter_map(|n| font.glyph(n)).map(Arc::as_ref).collect();
    let props: Vec<Arc<GlyphProps>> = glyphs.iter().map(|g| cache.get(g).cloned().unwrap_or_else(|| Arc::new(glyph_props(g, &data, keep)))).collect();
    let rows: Vec<(&Glyph, &GlyphProps)> = glyphs.iter().copied().zip(props.iter().map(Arc::as_ref)).collect();

    let cells = |f: &dyn Fn(&Glyph, &GlyphProps) -> Cell| rows.iter().map(|(g, p)| f(g, p)).collect::<Vec<_>>();
    let key = |k: &Option<String>| Cell::stored(k.as_deref().map(str::trim).unwrap_or_default().to_string());
    let group = |k: &Option<String>| Cell::stored(k.clone().unwrap_or_default());
    let mut fields = Map::new();
    let mut add = |name: &str, cells: Vec<Cell>, command: &str, param: &str| {
        fields.insert(name.into(), field(&cells, command, param));
    };
    add("name", cells(&|g, _| Cell::stored(g.name.clone())), "glyph.rename", "newName");
    let unicode = |g: &Glyph| g.unicodes.iter().map(|u| format!("{u:04X}")).collect::<Vec<_>>().join(" ");
    add("unicode", cells(&|g, _| Cell::stored(unicode(g))), "glyph.setUnicodes", "unicodes");
    add("productionName", cells(&|_, p| Cell::prop(&p.production_name)), "glyph.setProductionName", "productionName");
    add("script", cells(&|_, p| Cell::prop(&p.script)), "glyph.setScript", "script");
    add("category", cells(&|_, p| Cell::prop(&p.category)), "glyph.setCategory", "category");
    add("subCategory", cells(&|_, p| Cell::prop(&p.sub_category)), "glyph.setCategory", "subCategory");
    add("case", cells(&|_, p| Cell::prop(&p.case)), "glyph.setCase", "case");
    add("direction", cells(&|_, p| Cell::prop(&p.direction)), "glyph.setDirection", "direction");
    add("sortName", cells(&|_, p| Cell::prop(&p.sort_name)), "glyph.setSortName", "sortName");
    add("note", cells(&|g, _| Cell::stored(g.info.note.clone())), "glyph.setNote", "note");
    add("leftGroup", cells(&|g, _| group(&g.kern_groups.left)), "kerning.setLeftGroup", "group");
    add("rightGroup", cells(&|g, _| group(&g.kern_groups.right)), "kerning.setRightGroup", "group");
    add("topGroup", cells(&|g, _| group(&g.kern_groups.top)), "kerning.setTopGroup", "group");
    add("bottomGroup", cells(&|g, _| group(&g.kern_groups.bottom)), "kerning.setBottomGroup", "group");
    add("leftKey", cells(&|g, _| key(&g.info.metrics_keys.left)), "spacing.setLeftSidebearing", "value");
    add("rightKey", cells(&|g, _| key(&g.info.metrics_keys.right)), "spacing.setRightSidebearing", "value");
    add("widthKey", cells(&|g, _| key(&g.info.metrics_keys.width)), "spacing.setWidth", "value");
    add("color", cells(&|g, _| Cell::stored(color_text(g.info.color))), "glyph.setColorLabel", "color");
    let layer_color = |g: &Glyph| color_text(g.layer(&master).and_then(|l| l.info.color));
    add("layerColor", cells(&|g, _| Cell::stored(layer_color(g))), "glyph.setLayerColorLabel", "color");
    let mut flag = |name: &str, key: &str| {
        if let Some(entry) = fields.get_mut(name).and_then(Value::as_object_mut) {
            entry.insert(key.into(), json!(true));
        }
    };
    flag("name", "single");
    for name in ["leftKey", "rightKey", "widthKey", "layerColor"] {
        flag(name, "perLayer");
    }

    let export = common(rows.iter().map(|(g, _)| g.export));
    let tags = common(rows.iter().map(|(g, _)| &g.info.tags)).cloned();
    let sort_name_stored = common(rows.iter().map(|(_, p)| matches!(p.sort_name.source, PropSource::Stored)));
    Ok(json!({
        "glyphs": rows.iter().map(|(g, _)| g.name.as_str()).collect::<Vec<_>>(),
        "master": master,
        "missing": missing,
        "fields": fields,
        "metrics": metric_fields,
        "export": {"value": export, "mixed": export.is_none(), "command": "glyph.setExport", "param": "export"},
        "tags": {"value": tags, "mixed": tags.is_none(), "add": "glyph.addTag", "remove": "glyph.removeTag", "param": "tag"},
        "sortNameStored": sort_name_stored,
    }))
}
