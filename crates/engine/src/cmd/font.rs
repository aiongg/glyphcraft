//! Font Info and whole-font queries.

use glyphcraft_fontinfo::fields as fontinfo_fields;
use glyphcraft_fontinfo::{Scope, target, warnings as warn};
use glyphcraft_geom::Shape as _;
use glyphcraft_model::{StyleClass, metric};
use serde_json::{Map, Value, json};

use super::custom_params::hidden_records;
use super::font_fields::{
    fields_json, names_styles, params_json, params_of, properties, property_value_json, scope_of, set_field, target_of, targets_of,
};
use super::glyph_selector::{Lists, Roster, Rules, names_in, wants_cids};
use super::style_links::StyleLinks;
use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.info.get",
            "Get Font Info",
            [],
            None,
            "{scope?: 'font'|'master'|'instance' (default font), target?: id|name|index (required below the font), keys?: [string]} the Font Info of the font, one master or one instance: its built-in fields, its added fields with every language (fields: [{key, label, localizable, value: text | [{language, value}]}]) and its custom parameters (customParameters: [{name, value, enabled}]); `keys` picks top-level entries or added fields by key. Font: {familyName, unitsPerEm, versionMajor, versionMinor, date, masters: [{id, name, ascender, capHeight, xHeight, descender}], glyphCount, fields, customParameters, warnings}; master: {id, name, fields, customParameters}; instance: {id, name, weightClass, widthClass, exports, fields, customParameters, warnings}. warnings: [{field, message}], the cautions font.info.set and font.instance.set give for the current values (font: familyName, unitsPerEm; instance: styleName, styleLinking, weightClass)",
            has_doc,
            info_get
        ).own_text(const { &["value"] }),
        cmd!(
            "font.info.set",
            "Set Font Info",
            [],
            None,
            "{scope?: 'font'|'master'|'instance' (default font), targets?: [id|name|index] (required below the font), values: {key: value}} write built-in and added fields as one undo step, the same values to every target. Font: familyName (at most 255 bytes), unitsPerEm (16–16384; outlines are not scaled), versionMajor (0–32767), versionMinor (0–999), date (ISO 8601 or the format's text, stored in UTC); master: name; instance: name, weightClass (1–1000), widthClass (1–9). An added field takes a text (a localizable field's default language) or [{language, value}] (all its languages), and is added when the target lacks it → {changed: [keys], warnings: [text]} (a family name with characters other than ASCII letters, digits and spaces; more than 3000, 4096 or 5000 units per em; an instance name outside ASCII letters, digits, spaces and hyphens or over 20 characters with the family; the names a new family, style or master name leaves as they are, and the PostScript names it is too long for; a master name that parameters go by and another master has too; a weight class outside 100, 200, … 900)",
            has_doc,
            info_set
        ),
        cmd!(
            query "font.listGlyphs",
            "List Glyphs",
            [],
            None,
            "{font?: path, face?: number, layer?: master id (default: the first master), glyphs?: selector, excludeGlyphs?: selector, columns?: [\"gid\"|\"name\"|\"cid\"|\"unicodes\"|\"advance\"|\"bbox\"|\"fd\"|\"kind\"], names?: \"final\"|\"source\", goadb?: path} the glyphs of the active document, or of the font file at `font` without opening it, in glyph order. A selector is a string or list of strings of items separated by commas or white space: names, glyph ids (N or gidN), code points U+XXXX and U+XXXX-YYYY, ranges A..B by glyph order (or N-M between two ids), CIDs of a CID-keyed font (/N, /N-M or cidN), re:PATTERN (a regular expression matched against whole names) and *; an item that names no glyph is refused; excluded glyphs other than .notdef are left out. names \"source\" (the default when goadb is given) shows the source name the GOADB gives each final name. Without columns each glyph is {gid, name, unicodes: [hex], export, advance, shapes, bounds: [x0, y0, x1, y1] | null}; with columns it holds gid and the columns asked for (bbox as bounds; kind is empty, simple or composite; cid and fd are the CID and Font DICT index of a CID-keyed or CFF2 font, read from its CFF table or the source's CID-keyed data, null otherwise) → {glyphs: [...]}",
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
    let names = values.keys().any(|key| names_styles(scope, key));
    let before = s.font()?.clone();
    let mut warnings = s.edit("Set Font Info", |font| {
        let mut warnings = Vec::new();
        let links = names.then(|| StyleLinks::of(font));
        for &i in &targets {
            for (key, v) in values {
                set_field(font, scope, i, key, v, &mut warnings).map_err(|m| p.bad(m))?;
            }
        }
        if let Some(links) = links {
            warnings.extend(links.follow(font, &[]));
        }
        Ok(warnings)
    })?;
    warnings.extend(hidden_records(&before, s.font()?, scope));
    warnings.dedup();
    Ok(json!({ "changed": values.keys().collect::<Vec<_>>(), "warnings": warnings }))
}

/// The columns `font.listGlyphs` can give, in the order they are listed.
const LIST_COLUMNS: [&str; 8] = ["gid", "name", "cid", "unicodes", "advance", "bbox", "fd", "kind"];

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
    let lists = Lists::read(&p)?;
    let wants_cid = columns.as_ref().is_some_and(|cols| cols.iter().any(|c| matches!(*c, "cid" | "fd"))) || wants_cids(&lists.all());
    let cid_data = if wants_cid { Some(cid_data(&p, font, p.opt_str("font")?, face)?) } else { None };
    let chosen = chosen_glyphs(&p, &lists, font, cid_data.as_ref())?;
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
fn chosen_glyphs(
    p: &Params,
    lists: &Lists<'_>,
    font: &glyphcraft_model::Font,
    cid_data: Option<&CidData>,
) -> Result<Option<std::collections::BTreeSet<usize>>> {
    if lists.is_none() {
        return Ok(None);
    }
    let mut roster = Roster::of_font(font);
    if let Some(data) = cid_data.filter(|d| d.keyed) {
        roster = roster.with_cids((0u32..).zip(&data.cids).filter_map(|(gid, cid)| Some(((*cid)?, gid))));
    }
    Ok(lists.choose(p, &roster, Rules::REFUSE, |gid| is_notdef(font, gid))?.map(|picked| picked.glyphs))
}

/// Whether glyph `gid` is the font's .notdef: by name, or the first glyph of a compiled font, whatever it is called.
fn is_notdef(font: &glyphcraft_model::Font, gid: usize) -> bool {
    (gid == 0 && font.source.format == glyphcraft_model::SourceFormat::Binary) || font.glyphs.as_arcs().get(gid).is_some_and(|g| g.name == ".notdef")
}

/// The names the glyph list `key` picks out of any of `fonts`. An item that names nothing in a
/// font is not an error there: it may name a glyph of another font (`source.diff` compares two).
/// `None` when the list is not given.
pub(super) fn selected_names(p: &Params, key: &str, fonts: &[&glyphcraft_model::Font]) -> Result<Option<std::collections::BTreeSet<String>>> {
    let Some(list) = p.opt_strings(key)? else { return Ok(None) };
    let mut names = std::collections::BTreeSet::new();
    for font in fonts {
        let (picked, _) = names_in(font, &list, Rules::WARN).map_err(|why| p.bad(format!("`{key}`: {why}")))?;
        names.extend(picked);
    }
    Ok(Some(names))
}

/// The CID and Font DICT of each glyph, in glyph order, for the `cid` and `fd` columns and the
/// `/CID` selector items.
struct CidData {
    /// Whether the font is CID-keyed; a CFF2 font has Font DICTs but no CIDs.
    keyed: bool,
    cids: Vec<Option<u32>>,
    fds: Vec<Option<u16>>,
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

/// The face `face` of the compiled font at `path`; `None` when the file or folder is a source.
fn compiled_font(path: &str, face: Option<u32>) -> Result<Option<glyphcraft_tables::sfnt::SfntFont>> {
    let Some(input) = super::file_io::read_unless_folder(std::path::Path::new(path))?.filter(|i| i.kind.is_font()) else {
        return Ok(None);
    };
    Ok(Some(glyphcraft_tables::sfnt::read(&input.bytes, face.unwrap_or(0))?))
}

fn read_goadb(p: &Params, path: &str) -> Result<glyphcraft_tables::goadb::Goadb> {
    let bytes = crate::io::read_file(std::path::Path::new(path))?;
    let text = String::from_utf8(bytes).map_err(|_| p.bad(format!("`goadb`: {path} is not UTF-8 text")))?;
    glyphcraft_tables::goadb::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)).map_err(|e| p.bad(format!("`goadb`: {e}")))
}

fn open_file(path: &str, face: Option<u32>) -> Result<glyphcraft_model::Font> {
    crate::io::open(std::path::Path::new(path), face).map(|(font, _)| font)
}
