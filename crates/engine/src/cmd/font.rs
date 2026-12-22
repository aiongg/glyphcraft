//! Font Info and whole-font queries.

use glyphcraft_fontinfo::fields as fontinfo_fields;
use glyphcraft_fontinfo::{Scope, target, warnings as warn};
use glyphcraft_geom::Shape as _;
use glyphcraft_model::{StyleClass, metric};
use serde_json::{Map, Value, json};

use super::font_fields::{fields_json, params_json, params_of, properties, property_value_json, scope_of, set_field, target_of, targets_of};
use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.info.get",
            "Get Font Info",
            [],
            None,
            "{scope?: 'font'|'master'|'instance' (default font), target?: id|name|index (required below the font), keys?: [string]} the Font Info of the font, one master or one export: its built-in fields, its added fields with every language (fields: [{key, label, localizable, value: text | [{language, value}]}]) and its custom parameters (customParameters: [{name, value, enabled}]); `keys` picks top-level entries or added fields by key. Font: {familyName, unitsPerEm, versionMajor, versionMinor, date, masters: [{id, name, ascender, capHeight, xHeight, descender}], glyphCount, fields, customParameters, warnings}; master: {id, name, fields, customParameters}; instance: {id, name, weightClass, widthClass, exports, fields, customParameters, warnings}. warnings: [{field, message}], the cautions font.info.set and font.instance.set give for the current values (font: familyName, unitsPerEm; instance: styleName, styleLinking, weightClass)",
            has_doc,
            info_get
        ),
        cmd!(
            "font.info.set",
            "Set Font Info",
            [],
            None,
            "{scope?: 'font'|'master'|'instance' (default font), targets?: [id|name|index] (required below the font), values: {key: value}} write built-in and added fields as one undo step, the same values to every target. Font: familyName (at most 255 bytes), unitsPerEm (16–16384; outlines are not scaled), versionMajor (0–32767), versionMinor (0–999), date (ISO 8601 or the format's text, stored in UTC); master: name; instance: name, weightClass (1–1000), widthClass (1–9). An added field takes a text (a localizable field's default language) or [{language, value}] (all its languages), and is added when the target lacks it → {changed: [keys], warnings: [text]} (a family name with characters other than ASCII letters, digits and spaces; more than 3000, 4096 or 5000 units per em; an instance name outside ASCII letters, digits, spaces and hyphens or over 20 characters with the family; a master name that parameters go by and another master has too; a weight class outside 100, 200, … 900)",
            has_doc,
            info_set
        ),
        cmd!(
            query "font.listGlyphs",
            "List Glyphs",
            [],
            None,
            "{font?: path, face?: number, layer?: master id (default: the first master), glyphs?: selector, excludeGlyphs?: selector, columns?: [\"gid\"|\"name\"|\"cid\"|\"unicodes\"|\"advance\"|\"bbox\"|\"fd\"|\"kind\"], names?: \"final\"|\"source\", goadb?: path} the glyphs of the active document, or of the font file at `font` without opening it, in glyph order. A selector is a string or list of strings of comma-separated items: names, glyph ids, U+XXXX code points, ranges A..B (or N-M between two ids), CIDs of a CID-keyed font (/N, /N-M or cidN), re:PATTERN (a regular expression matched against whole names) and *; excluded glyphs other than .notdef are left out. names \"source\" (the default when goadb is given) shows the source name the GOADB gives each final name. Without columns each glyph is {gid, name, unicodes: [hex], export, advance, shapes, bounds: [x0, y0, x1, y1] | null}; with columns it holds gid and the columns asked for (bbox as bounds; kind is empty, simple or composite; cid and fd are the CID and Font DICT index of a CID-keyed or CFF2 font, read from its CFF table or the source's CID-keyed data, null otherwise) → {glyphs: [...]}",
            always,
            list_glyphs
        ).files(const { &[FileParam::read("font"), FileParam::read("goadb")] }),
    ]
}

fn info_get(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.info.get", p)?;
    let font = s.font()?;
    let scope = scope_of(&p)?;
    let i = target_of(&p, font, scope)?;
    let missing = || p.bad(format!("there is no {} #{i}", scope.name()));
    let props = properties(font, scope, i).ok_or_else(missing)?;
    let fields = fields_json(props, scope);
    let params = params_json(params_of(font, scope, i).ok_or_else(missing)?);
    let class = |c: &Option<StyleClass>| match c {
        Some(StyleClass::Number(n)) => json!(n),
        Some(StyleClass::Name(name)) => json!(name),
        None => Value::Null,
    };
    let all = match scope {
        Scope::Font => json!({
            "familyName": font.family_name,
            "unitsPerEm": font.units_per_em,
            "versionMajor": font.version_major,
            "versionMinor": font.version_minor,
            "date": font.info.date,
            "masters": font.masters.iter().map(|m| json!({
                "id": m.id, "name": m.name,
                "ascender": font.metric_pos(m, metric::ASCENDER, 0.0), "capHeight": font.metric_pos(m, metric::CAP_HEIGHT, 0.0),
                "xHeight": font.metric_pos(m, metric::X_HEIGHT, 0.0), "descender": font.metric_pos(m, metric::DESCENDER, 0.0),
            })).collect::<Vec<_>>(),
            "glyphCount": font.glyphs.len(),
            "fields": fields,
            "customParameters": params,
            "warnings": warnings_json(warn::font(font)),
        }),
        Scope::Master => {
            let m = font.masters.get(i).ok_or_else(missing)?;
            json!({"id": m.id, "name": m.name, "fields": fields, "customParameters": params})
        }
        Scope::Instance => {
            let x = font.instances.get(i).ok_or_else(missing)?;
            json!({
                "id": x.id, "name": target::instance_name(x), "weightClass": class(&x.weight_class), "widthClass": class(&x.width_class),
                "exports": x.exports, "fields": fields, "customParameters": params,
                "warnings": warnings_json(warn::instance(font, x)),
            })
        }
    };
    let Some(keys) = p.opt_strings("keys")? else { return Ok(all) };
    let mut out = Map::new();
    for key in keys {
        let value = match all.get(key) {
            Some(v) => v.clone(),
            None => {
                let stored = fontinfo_fields::field(scope, key).map_or(key, |f| f.key);
                let prop = props.get(stored).or_else(|| props.get(key)).ok_or_else(|| p.bad(format!("unknown key `{key}`")))?;
                property_value_json(&prop.value)
            }
        };
        out.insert(key.to_string(), value);
    }
    Ok(Value::Object(out))
}

/// Font Info warnings, each with the field it belongs under.
pub(super) fn warnings_json(list: Vec<warn::Warning>) -> Value {
    Value::Array(list.into_iter().map(|w| json!({"field": w.field, "message": w.message})).collect())
}

fn info_set(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.info.set", p)?;
    let scope = scope_of(&p)?;
    let values = p.opt_object("values")?.ok_or_else(|| p.bad("`values` is required"))?;
    if values.is_empty() {
        return Err(p.bad("`values` is empty"));
    }
    let targets = targets_of(&p, s.font()?, scope, "targets")?;
    let mut warnings = s.edit("Set Font Info", |font| {
        let mut warnings = Vec::new();
        for &i in &targets {
            for (key, v) in values {
                set_field(font, scope, i, key, v, &mut warnings).map_err(|m| p.bad(m))?;
            }
        }
        Ok(warnings)
    })?;
    warnings.dedup();
    Ok(json!({ "changed": values.keys().collect::<Vec<_>>(), "warnings": warnings }))
}

/// The columns `font.listGlyphs` can give, in the order they are listed.
const LIST_COLUMNS: [&str; 8] = ["gid", "name", "cid", "unicodes", "advance", "bbox", "fd", "kind"];

/// Most items the selectors of one `font.listGlyphs` call may hold.
const MAX_SELECTOR_ITEMS: usize = 100_000;

fn list_glyphs(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.listGlyphs", p)?;
    let from_file;
    let face = p.opt_int("face", 0, i64::from(u16::MAX))?.map(|f| f as u32);
    let font = match p.opt_str("font")? {
        Some(path) => {
            from_file = open_file(path, face)?;
            &from_file
        }
        None => s.font()?,
    };
    let layer = match p.opt_str("layer")? {
        Some(id) => font.master(id)?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let columns = match p.opt_strings("columns")? {
        None => None,
        Some(cols) => {
            for c in &cols {
                if !LIST_COLUMNS.contains(c) {
                    return Err(p.bad(format!("unknown column `{c}` (columns: {})", LIST_COLUMNS.join(", "))));
                }
            }
            Some(cols)
        }
    };
    let source_names = source_names(&p)?;
    let wants_cid = columns.as_ref().is_some_and(|cols| cols.iter().any(|c| matches!(*c, "cid" | "fd")))
        || ["glyphs", "excludeGlyphs"].iter().any(|k| selector_items(&p, k).ok().flatten().is_some_and(|items| items.iter().any(|i| is_cid_item(i))));
    let cid_data = if wants_cid { Some(cid_data(&p, font, p.opt_str("font")?, face)?) } else { None };
    let chosen = chosen_glyphs(&p, font, cid_data.as_ref())?;
    let wants = |c: &str| columns.as_ref().is_none_or(|cols| cols.contains(&c));
    let glyphs: Vec<Value> = font
        .glyphs
        .iter()
        .enumerate()
        .filter(|(gid, _)| chosen.as_ref().is_none_or(|set| set.contains(gid)))
        .map(|(gid, g)| {
            let l = g.layer(&layer);
            let mut row = Map::new();
            row.insert("gid".into(), json!(gid));
            if wants("name") {
                let name = source_names.as_ref().and_then(|m| m.get(g.name.as_str())).map_or(g.name.as_str(), String::as_str);
                row.insert("name".into(), json!(name));
            }
            if columns.as_ref().is_some_and(|cols| cols.contains(&"cid")) {
                row.insert("cid".into(), json!(cid_data.as_ref().and_then(|d| d.cids.get(gid).copied().flatten())));
            }
            if wants("unicodes") {
                row.insert("unicodes".into(), json!(g.unicodes.iter().map(|u| format!("{u:04X}")).collect::<Vec<_>>()));
            }
            if columns.is_none() {
                row.insert("export".into(), json!(g.export));
            }
            if wants("advance") {
                row.insert("advance".into(), json!(l.map(|l| l.width)));
            }
            if columns.is_none() {
                row.insert("shapes".into(), json!(l.map_or(0, |l| l.shapes.len())));
            }
            if wants("bbox") {
                // A glyph whose outline cannot be resolved still lists; `bounds` is null.
                let bounds = font.outline(&g.name, &layer).ok().filter(|o| !o.elements().is_empty()).map(|o| {
                    let b = o.bounding_box();
                    json!([b.x0, b.y0, b.x1, b.y1])
                });
                row.insert("bounds".into(), json!(bounds));
            }
            if columns.as_ref().is_some_and(|cols| cols.contains(&"fd")) {
                row.insert("fd".into(), json!(cid_data.as_ref().and_then(|d| d.fds.get(gid).copied().flatten())));
            }
            if columns.as_ref().is_some_and(|cols| cols.contains(&"kind")) {
                let shapes = l.map(|l| l.shapes.as_slice()).unwrap_or_default();
                let kind = if shapes.iter().any(|s| matches!(s, glyphcraft_model::Shape::Component(_))) {
                    "composite"
                } else if shapes.iter().any(|s| matches!(s, glyphcraft_model::Shape::Path(_))) {
                    "simple"
                } else {
                    "empty"
                };
                row.insert("kind".into(), json!(kind));
            }
            Value::Object(row)
        })
        .collect();
    Ok(json!({ "glyphs": glyphs }))
}

/// The source name of each final name, read from `goadb`, when the names asked for are the
/// source names.
fn source_names(p: &Params) -> Result<Option<std::collections::HashMap<String, String>>> {
    let goadb = p.opt_str("goadb")?;
    let names = p.opt_str("names")?.unwrap_or(if goadb.is_some() { "source" } else { "final" });
    match (names, goadb) {
        ("final", _) => Ok(None),
        ("source", Some(path)) => {
            let table = read_goadb(p, path)?;
            Ok(Some(table.entries.into_iter().map(|e| (e.final_name, e.source_name)).collect()))
        }
        ("source", None) => Err(p.bad("`names` \"source\" needs a `goadb` to map the names back")),
        (other, _) => Err(p.bad(format!("`names` must be \"final\" or \"source\", got \"{other}\""))),
    }
}

/// The glyph ids `glyphs` names, less those `excludeGlyphs` names (never .notdef); `None` when
/// neither is given.
fn chosen_glyphs(p: &Params, font: &glyphcraft_model::Font, cid_data: Option<&CidData>) -> Result<Option<std::collections::BTreeSet<usize>>> {
    let include = selector_items(p, "glyphs")?;
    let exclude = selector_items(p, "excludeGlyphs")?;
    if include.is_none() && exclude.is_none() {
        return Ok(None);
    }
    let selector = Selector::new(p, font, cid_data, false);
    let mut chosen = match &include {
        Some(items) => selector.resolve("glyphs", items)?,
        None => (0..font.glyphs.len()).collect(),
    };
    if let Some(items) = &exclude {
        for gid in selector.resolve("excludeGlyphs", items)? {
            if !is_notdef(font, gid) {
                chosen.remove(&gid);
            }
        }
    }
    Ok(Some(chosen))
}

/// Whether glyph `gid` is the font's .notdef: by name, or the first glyph of a compiled font, whatever it is called.
fn is_notdef(font: &glyphcraft_model::Font, gid: usize) -> bool {
    (gid == 0 && font.source.format == glyphcraft_model::SourceFormat::Binary) || font.glyphs.as_arcs().get(gid).is_some_and(|g| g.name == ".notdef")
}

/// The indices the inclusive `ranges` cover. They are merged first, so repeated or overlapping
/// ranges cost no more than what they cover.
fn covered(mut ranges: Vec<(usize, usize)>) -> std::collections::BTreeSet<usize> {
    ranges.sort_unstable();
    let mut set = std::collections::BTreeSet::new();
    let mut next = 0;
    for (first, last) in ranges {
        let start = first.max(next);
        if start <= last {
            set.extend(start..=last);
            next = last.saturating_add(1);
        }
    }
    set
}

/// The names `items` (the shared glyph-list grammar: names, glyph ids, `U+XXXX`, ranges, `re:`,
/// `*`) pick out of any of `fonts`. An item that names nothing in a font is not an error there:
/// it may name a glyph of another font (`source.diff` compares two). Malformed items and
/// patterns still fail. `None` when `items` is `None`.
pub(super) fn selected_names(
    p: &Params,
    key: &str,
    items: Option<&[String]>,
    fonts: &[&glyphcraft_model::Font],
) -> Result<Option<std::collections::BTreeSet<String>>> {
    let Some(items) = items else { return Ok(None) };
    let mut names = std::collections::BTreeSet::new();
    for font in fonts {
        let selector = Selector::new(p, font, None, true);
        names.extend(selector.resolve(key, items)?.into_iter().filter_map(|gid| font.glyphs.as_arcs().get(gid).map(|g| g.name.clone())));
    }
    Ok(Some(names))
}

/// Resolves glyph-list items against one font. In `lenient` mode an item that names no glyph of
/// the font (a name, id, code point or CID the font lacks) selects nothing instead of failing.
struct Selector<'a, 'p> {
    p: &'a Params<'p>,
    font: &'a glyphcraft_model::Font,
    cid_data: Option<&'a CidData>,
    lenient: bool,
    by_name: std::collections::HashMap<&'a str, usize>,
    by_code: std::collections::HashMap<u32, usize>,
    count: usize,
}

impl<'a, 'p> Selector<'a, 'p> {
    fn new(p: &'a Params<'p>, font: &'a glyphcraft_model::Font, cid_data: Option<&'a CidData>, lenient: bool) -> Self {
        let by_name = font.glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
        let mut by_code: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
        for (i, g) in font.glyphs.iter().enumerate() {
            for &u in &g.unicodes {
                by_code.entry(u).or_insert(i);
            }
        }
        Selector { p, font, cid_data, lenient, by_name, by_code, count: font.glyphs.len() }
    }

    /// The glyph one name, id or `U+XXXX` item stands for; `None` in lenient mode when the font
    /// has no such glyph.
    fn one(&self, key: &str, item: &str) -> Result<Option<usize>> {
        let p = self.p;
        let missing = |message: String| -> Result<Option<usize>> { if self.lenient { Ok(None) } else { Err(p.bad(message)) } };
        if let Some(&gid) = self.by_name.get(item) {
            return Ok(Some(gid));
        }
        if let Ok(gid) = item.parse::<usize>() {
            return if gid < self.count { Ok(Some(gid)) } else { missing(format!("`{key}`: there is no glyph {gid} (the font has {})", self.count)) };
        }
        if let Some(hex) = item.strip_prefix("U+").or_else(|| item.strip_prefix("u+")) {
            let code = u32::from_str_radix(hex, 16).map_err(|_| p.bad(format!("`{key}`: `{item}` is not a code point")))?;
            return match self.by_code.get(&code) {
                Some(&gid) => Ok(Some(gid)),
                None => missing(format!("`{key}`: no glyph has the code point {item}")),
            };
        }
        missing(format!("`{key}`: there is no glyph `{item}`"))
    }

    /// The glyph ids of `items`. Items become ranges of glyph ids, or of places in the glyphs
    /// sorted by CID, that [`covered`] merges, so repeated or overlapping ranges cost no more than
    /// the glyph count.
    fn resolve(&self, key: &str, items: &[String]) -> Result<std::collections::BTreeSet<usize>> {
        let p = self.p;
        let (font, count) = (self.font, self.count);
        let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(items.len());
        // The glyphs that have a CID, by CID, and the ranges of this list the CID items pick.
        let mut by_cid: Option<Vec<(u32, usize)>> = None;
        let mut cid_ranges: Vec<(usize, usize)> = Vec::new();
        let mut patterns = 0usize;
        for item in items {
            if item == "*" {
                if count > 0 {
                    ranges.push((0, count - 1));
                }
                continue;
            }
            if let Some(pattern) = item.strip_prefix("re:") {
                patterns += 1;
                if patterns > glyphcraft_tables::metrics::MAX_PATTERN_ITEMS {
                    return Err(p.bad(format!("`{key}` holds more than {} re: items", glyphcraft_tables::metrics::MAX_PATTERN_ITEMS)));
                }
                let re = glyphcraft_tables::metrics::name_pattern(pattern).map_err(|e| p.bad(format!("`{key}`: {e}")))?;
                ranges.extend(font.glyphs.iter().enumerate().filter(|(_, g)| re.is_match(&g.name)).map(|(i, _)| (i, i)));
                continue;
            }
            if !self.by_name.contains_key(item.as_str())
                && let Some(spec) = cid_spec(item)
            {
                let Some(data) = self.cid_data else {
                    if self.lenient {
                        continue;
                    }
                    return Err(p.bad(format!("`{key}`: `{item}`: no CID map was read")));
                };
                let (low, high) = spec.ok_or_else(|| p.bad(format!("`{key}`: `{item}` is not a CID or a CID range")))?;
                if !data.keyed {
                    return Err(p.bad(format!("`{key}`: `{item}`: CID items need a CID-keyed font")));
                }
                let list = by_cid.get_or_insert_with(|| {
                    let mut list: Vec<(u32, usize)> = data.cids.iter().enumerate().filter_map(|(gid, c)| c.map(|c| (c, gid))).collect();
                    list.sort_unstable();
                    list
                });
                let (from, to) = (list.partition_point(|(c, _)| *c < low), list.partition_point(|(c, _)| *c <= high));
                if from < to {
                    cid_ranges.push((from, to - 1));
                } else if low == high {
                    return Err(p.bad(format!("`{key}`: the font has no CID {low}")));
                }
                continue;
            }
            let range = item.split_once("..").or_else(|| {
                item.split_once('-')
                    .filter(|(a, b)| a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()) && !a.is_empty() && !b.is_empty())
            });
            match range {
                Some((a, b)) if !self.by_name.contains_key(item.as_str()) => {
                    let (Some(first), Some(last)) = (self.one(key, a)?, self.one(key, b)?) else { continue };
                    if first > last {
                        return Err(p.bad(format!("`{key}`: the range `{item}` runs backwards")));
                    }
                    ranges.push((first, last));
                }
                _ => {
                    if let Some(gid) = self.one(key, item)? {
                        ranges.push((gid, gid));
                    }
                }
            }
        }
        let mut set = covered(ranges);
        let by_cid = by_cid.unwrap_or_default();
        set.extend(covered(cid_ranges).into_iter().filter_map(|at| by_cid.get(at)).map(|(_, gid)| *gid));
        Ok(set)
    }
}

/// The CID and Font DICT of each glyph, in glyph order, for the `cid` and `fd` columns and the
/// `/CID` selector items.
struct CidData {
    /// Whether the font is CID-keyed; a CFF2 font has Font DICTs but no CIDs.
    keyed: bool,
    cids: Vec<Option<u32>>,
    fds: Vec<Option<u16>>,
}

/// Whether `item` is a CID item: `/N`, `/N-M` or `cidN`.
fn is_cid_item(item: &str) -> bool {
    cid_spec(item).is_some()
}

/// The CID range of a CID item: `Some(None)` when it is one but malformed.
fn cid_spec(item: &str) -> Option<Option<(u32, u32)>> {
    let rest = item.strip_prefix('/').or_else(|| item.strip_prefix("cid").filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit())))?;
    let cid = |t: &str| t.parse::<u32>().ok().filter(|c| *c <= glyphcraft_model::cid::MAX_CID);
    Some(match rest.split_once('-') {
        Some((a, b)) => cid(a).zip(cid(b)).filter(|(a, b)| a <= b),
        None => cid(rest).map(|c| (c, c)),
    })
}

/// The CIDs and Font DICTs of `font`: from the compiled font at `path` when it is one (its CFF
/// or CFF2 table), else from the source's CID-keyed state.
fn cid_data(p: &Params, font: &glyphcraft_model::Font, path: Option<&str>, face: Option<u32>) -> Result<CidData> {
    let count = font.glyphs.len();
    if let Some(binary) = path.map(|path| compiled_font(path, face)).transpose()?.flatten() {
        let cids = glyphcraft_tables::convert::glyph_cids(&binary)?;
        let fds = glyphcraft_tables::convert::glyph_font_dicts(&binary)?;
        // The opened font lists the compiled glyphs in glyph order; a count that differs means
        // the two readings disagree, and no CID or Font DICT is shown rather than a wrong one.
        let cids = cids.filter(|c| c.len() == count);
        let fds = fds.filter(|f| f.len() == count);
        return Ok(CidData {
            keyed: cids.is_some(),
            cids: (0..count).map(|g| cids.as_ref().and_then(|c| c.get(g)).map(|&c| u32::from(c))).collect(),
            fds: (0..count).map(|g| fds.as_ref().and_then(|f| f.get(g).copied())).collect(),
        });
    }
    let cid = glyphcraft_model::cid::CidFont::read(font).map_err(|e| p.bad(format!("the font's CID-keyed data cannot be read: {e}")))?;
    let Some(cid) = cid else { return Ok(CidData { keyed: false, cids: vec![None; count], fds: vec![None; count] }) };
    let by_name: std::collections::HashMap<&str, u32> = cid.cids.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    let mut fd_of: std::collections::HashMap<&str, u16> = std::collections::HashMap::new();
    for (i, sub) in cid.subfonts.iter().enumerate() {
        let Ok(i) = u16::try_from(i) else { break };
        for g in &sub.glyphs {
            fd_of.entry(g.as_str()).or_insert(i);
        }
    }
    Ok(CidData {
        keyed: true,
        cids: font.glyphs.iter().map(|g| by_name.get(g.name.as_str()).copied()).collect(),
        fds: font.glyphs.iter().map(|g| fd_of.get(g.name.as_str()).copied()).collect(),
    })
}

/// The face `face` of the compiled font at `path`; `None` when the file is a source.
fn compiled_font(path: &str, face: Option<u32>) -> Result<Option<glyphcraft_tables::sfnt::SfntFont>> {
    let input = super::file_io::read_input(std::path::Path::new(path))?;
    if !input.kind.is_font() {
        return Ok(None);
    }
    Ok(Some(glyphcraft_tables::sfnt::read(&input.bytes, face.unwrap_or(0))?))
}

/// The items of the selector `key`: one string or a list of strings, each split at commas.
pub(super) fn selector_items(p: &Params, key: &str) -> Result<Option<Vec<String>>> {
    let Some(strings) = p.opt_strings(key)? else { return Ok(None) };
    let mut items = Vec::new();
    for s in strings {
        for item in s.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            if items.len() >= MAX_SELECTOR_ITEMS {
                return Err(p.bad(format!("`{key}` holds more than {MAX_SELECTOR_ITEMS} items")));
            }
            items.push(item.to_string());
        }
    }
    Ok(Some(items))
}

fn read_goadb(p: &Params, path: &str) -> Result<glyphcraft_tables::goadb::Goadb> {
    let bytes = crate::io::read_file(std::path::Path::new(path))?;
    let text = String::from_utf8(bytes).map_err(|_| p.bad(format!("`goadb`: {path} is not UTF-8 text")))?;
    glyphcraft_tables::goadb::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)).map_err(|e| p.bad(format!("`goadb`: {e}")))
}

fn open_file(path: &str, face: Option<u32>) -> Result<glyphcraft_model::Font> {
    crate::io::open(std::path::Path::new(path), face).map(|(font, _)| font)
}
