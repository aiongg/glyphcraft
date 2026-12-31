//! `font.renameGlyphs` and `font.reorderGlyphs` on compiled fonts and sources (M12.15; `glyphcraft_tables::rename`, `reorder`, `goadb`).
//!
//! Whole-file commands follow [`super::file_io`]: paths in, the input never changed, the output
//! written atomically, a refusal on the web.
//!
//! A compiled font (TrueType or CFF-flavoured sfnt) is changed table by table with
//! `glyphcraft_tables`. A source is opened, changed with the model's own rename (components,
//! kerning, groups and the glyph order parameter follow, and the glyph names in feature code are
//! rewritten) or by moving its glyphs, and saved in its own format. Names a rename list mentions
//! that the font lacks are reported as `missing`, as a GOADB usually lists more glyphs than one
//! font has.

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "glyph_order_file_tests.rs"]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_features::rename::Scope;
use glyphcraft_model::GLYPH_ORDER_PARAM;
use glyphcraft_model::plist::{Array, Str, Value as PValue};
use glyphcraft_tables::goadb::{self, Goadb};
use glyphcraft_tables::patch::set_code_points;
use glyphcraft_tables::rename::{RenameOptions, new_names, rename_glyphs};
use glyphcraft_tables::reorder::{self, ReorderOptions, SortKey};
use glyphcraft_tables::sfnt::{SfntFont, WriteOptions};
use serde_json::{Value, json};

use super::file_io::{self, InputKind, OutputRequest, output_path, read_input, read_unless_folder, write_output};
use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// Most lines in an order file (one name per line).
const MAX_ORDER_LINES: usize = glyphcraft_tables::limits::MAX_GLYPHS;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.renameGlyphs",
            "Rename Glyphs in Font",
            [],
            None,
            "{font: path, face?: int, renames?: {old: new}, goadb?: path, map?: path, reverse?: bool, productionNames?: bool, updateUnicodes?: bool, order?: bool, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool} renames glyphs of a compiled font (post names and the CFF charset; the glyphs of a CID-keyed font are named cidNNNNN and take new CIDs as names, cidN or /N) or a source (with its components, kerning and groups). A GOADB renames from its second column to its first and is applied before `map` (new name, then old name per line) and `renames`; `reverse` applies the GOADB and map the other way; `productionNames` derives names from code points for the glyphs the GOADB, `map` and `renames` leave as they are; `updateUnicodes` gives the glyphs the code points of the GOADB's third column; `order` also puts the glyphs in the GOADB's order. In a source the glyph names of the feature code follow, and `stillUsed` lists the places that may still use an old name. Fails, writing nothing, when two glyphs would get the same name → {output, renamed: [{from, to}], missing: [names], stillUsed: [{name, place}]}",
            always,
            rename
        ).files(const { &[FileParam::read("font"), FileParam::read("goadb"), FileParam::read("map"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
        cmd!(
            "font.reorderGlyphs",
            "Reorder Glyphs in Font",
            [],
            None,
            "{font: path, face?: int, order?: [name], orderFile?: path, goadb?: path, sort?: \"unicode\"|\"name\"|\"cid\"|\"size\", output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool} gives a compiled font or a source a new glyph order and rewrites every table indexed by glyph. Glyphs the order leaves out follow in their old order; .notdef stays first A source's glyphOrder parameter, when it has one, is rewritten to the new order, without its section headers → {output, order: [[old index, new index]]}",
            always,
            reorder_cmd
        ).files(const { &[FileParam::read("font"), FileParam::read("orderFile"), FileParam::read("goadb"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
    ]
}

/// The compiled font of `bytes`, refusing the containers this command cannot write back.
fn binary(p: &Params<'_>, kind: InputKind, bytes: &[u8]) -> Result<SfntFont> {
    if !matches!(kind, InputKind::TrueType | InputKind::Cff) {
        return Err(p.bad(format!("a {} file cannot be changed in place: convert it to a TrueType or CFF font first", kind.name())));
    }
    let face = p.opt_int("face", 0, 255)?.unwrap_or(0) as u32;
    super::file_io::input_font(bytes, face)
}

fn text_file(p: &Params<'_>, key: &str) -> Result<Option<String>> {
    let Some(path) = p.opt_str(key)? else { return Ok(None) };
    let input = read_input(std::path::Path::new(path))?;
    String::from_utf8(input.bytes).map(Some).map_err(|_| p.bad(format!("`{key}`: {path} is not UTF-8 text")))
}

fn goadb_param(p: &Params<'_>, key: &str) -> Result<Option<Goadb>> {
    match text_file(p, key)? {
        Some(text) => goadb::parse(&text).map(Some).map_err(|e| p.bad(format!("`{key}`: {e}"))),
        None => Ok(None),
    }
}

/// `renames`, then the `map` file, as (old, new) pairs.
fn map_pairs(p: &Params<'_>, reverse: bool) -> Result<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    if let Some(map) = goadb_param(p, "map")? {
        // A map line is the new name, then the old one: the GOADB layout without code points.
        pairs.extend(map.pairs(reverse));
    }
    if let Some(obj) = p.opt_object("renames")? {
        for (old, new) in obj {
            let new = new.as_str().ok_or_else(|| p.bad(format!("`renames`: the new name of `{old}` is not a string")))?;
            pairs.push((old.clone(), new.to_string()));
        }
    }
    Ok(pairs)
}

/// Writes `font` where the parameters say; `suffix` names the operation in a derived file name.
fn write_binary(p: &Params<'_>, path: &std::path::Path, font: &SfntFont, suffix: &str) -> Result<String> {
    let req = OutputRequest::from_params(p)?;
    let out = output_path(path, &req, suffix, None)?;
    let bytes = glyphcraft_tables::write(font, &WriteOptions::default())?;
    write_output(&out, &bytes, &req)?;
    Ok(out.display().to_string())
}

fn rename(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.renameGlyphs", v)?;
    let path = std::path::PathBuf::from(p.str("font")?);
    let reverse = p.bool_or("reverse", false)?;
    let goadb = goadb_param(&p, "goadb")?;
    let pairs = map_pairs(&p, reverse)?;
    let production = p.bool_or("productionNames", false)?;
    let update_unicodes = p.bool_or("updateUnicodes", false)?;
    let reorder_too = p.bool_or("order", false)?;
    if (update_unicodes || reorder_too) && goadb.is_none() {
        return Err(p.bad("`updateUnicodes` and `order` need a `goadb`"));
    }
    if let Some(input) = read_unless_folder(&path)?.filter(|i| i.kind.is_font()) {
        let font = binary(&p, input.kind, &input.bytes)?;
        let old = reorder::glyph_names(&font)?;
        // The library applies the GOADB first, then the map; reversing swaps the GOADB's columns.
        let mut goadb_opt = goadb.clone();
        if reverse && let Some(g) = &mut goadb_opt {
            for e in &mut g.entries {
                std::mem::swap(&mut e.source_name, &mut e.final_name);
            }
        }
        let mut options = RenameOptions { map: pairs, goadb: goadb_opt, post_names: false };
        if production {
            let data = s.glyph_data()?;
            let codes = reorder::glyph_code_points(&font)?;
            let (explicit, _) = new_names(&old, &options);
            for (i, (name, given)) in old.iter().zip(&explicit).enumerate().skip(1) {
                if name != given {
                    continue;
                }
                let cps = codes.get(i).cloned().unwrap_or_default();
                let new = data.production_name(name, &cps);
                if new != *name {
                    options.map.push((name.clone(), new));
                }
            }
        }
        let result = rename_glyphs(font, &options)?;
        let new = reorder::glyph_names(&result.font)?;
        let mut font = result.font;
        if update_unicodes && let Some(g) = &goadb {
            font = set_code_points(&font, &goadb_code_points(g, reverse, &old, &new))?;
        }
        if reorder_too && let Some(g) = &goadb {
            let after: HashMap<String, String> = old.iter().cloned().zip(new.iter().cloned()).collect();
            // Two lines can name one glyph: the first places it.
            let mut placed: std::collections::HashSet<&String> = std::collections::HashSet::new();
            let wanted: Vec<String> =
                g.entries.iter().filter_map(|e| renamed_to(e, reverse, &after)).filter(|n| placed.insert(*n)).cloned().collect();
            font = reorder::reorder_glyphs(font, &ReorderOptions { order: wanted })?;
        }
        let renamed: Vec<Value> = old.iter().zip(&new).filter(|(a, b)| a != b).map(|(a, b)| json!({"from": a, "to": b})).collect();
        let output = write_binary(&p, &path, &font, ".renamed")?;
        return Ok(json!({ "output": output, "renamed": renamed, "missing": result.missing, "stillUsed": [] }));
    }
    rename_source(s, &p, &path, goadb, pairs, reverse, production, update_unicodes, reorder_too)
}

/// The name after every rename of the glyph a GOADB line names: by the name it had, or by its new
/// name when the font already carried that. `after` gives each old name its last one.
fn renamed_to<'n>(e: &goadb::GoadbEntry, reverse: bool, after: &'n HashMap<String, String>) -> Option<&'n String> {
    let (from, to) = if reverse { (&e.final_name, &e.source_name) } else { (&e.source_name, &e.final_name) };
    after.get(from).or_else(|| after.get(to))
}

/// The code points the GOADB gives glyphs of a compiled font, by glyph id. A line names its
/// glyph by the name it had, or by its new name when the font already carried that.
fn goadb_code_points(goadb: &Goadb, reverse: bool, old: &[String], new: &[String]) -> Vec<(u16, Vec<u32>)> {
    use std::collections::HashMap;
    let index = |names: &[String]| -> HashMap<String, u16> { names.iter().cloned().zip(0..).collect() };
    let (old, new) = (index(old), index(new));
    goadb
        .entries
        .iter()
        .filter(|e| !e.code_points.is_empty())
        .filter_map(|e| {
            let (from, to) = if reverse { (&e.final_name, &e.source_name) } else { (&e.source_name, &e.final_name) };
            old.get(from).or_else(|| new.get(to)).map(|g| (*g, e.code_points.clone()))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn rename_source(
    s: &mut Session,
    p: &Params<'_>,
    path: &std::path::Path,
    goadb: Option<Goadb>,
    pairs: Vec<(String, String)>,
    reverse: bool,
    production: bool,
    update_unicodes: bool,
    reorder_too: bool,
) -> Result<Value> {
    let (mut font, read) = crate::io::open(path, None)?;
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let mut wanted: Vec<(String, String)> = Vec::new();
    let mut missing = Vec::new();
    if let Some(g) = &goadb {
        wanted.extend(g.pairs(reverse));
    }
    // The map and `renames` apply to the names after the GOADB.
    let mut after: HashMap<String, String> = names.iter().map(|n| (n.clone(), n.clone())).collect();
    for (from, to) in &wanted {
        if let Some(slot) = after.get_mut(from) {
            *slot = to.clone();
        } else {
            missing.push(from.clone());
        }
    }
    let by_current: HashMap<String, String> = after.iter().map(|(orig, cur)| (cur.clone(), orig.clone())).collect();
    for (from, to) in &pairs {
        match by_current.get(from) {
            Some(orig) => {
                after.insert(orig.clone(), to.clone());
            }
            None => missing.push(from.clone()),
        }
    }
    if production {
        let data = s.glyph_data()?;
        for g in font.glyphs.iter() {
            if after.get(&g.name).is_some_and(|given| *given == g.name) {
                let new = data.production_name(&g.name, &g.unicodes);
                after.insert(g.name.clone(), new);
            }
        }
    }
    let renames: Vec<(String, String)> = names.iter().filter_map(|n| after.get(n).filter(|t| *t != n).map(|t| (n.clone(), t.clone()))).collect();
    // The command writes the font's file alone: what included files name is reported.
    let included = crate::include_files::texts(&font, Some(path), &crate::include_files::IncludeTexts::default()).into_iter();
    let mut files: Vec<crate::include_files::Included> =
        included.map(|(name, text)| crate::include_files::Included { name, path: None, text, writable: false, renamed: None }).collect();
    // No Update runs on the file, so automatic entries are rewritten too.
    let report = super::rename_code::glyphs(p.command(), &mut font, &renames, Scope::All, &mut files, |font| {
        Ok(glyphcraft_model::rename_glyphs(font, &renames)?)
    })?;
    if update_unicodes && let Some(g) = &goadb {
        for e in g.entries.iter().filter(|e| !e.code_points.is_empty()) {
            let Some(name) = renamed_to(e, reverse, &after) else { continue };
            if let Ok(mut glyph) = font.glyph_mut(name) {
                glyph.unicodes = e.code_points.clone();
            }
        }
    }
    if reorder_too && let Some(g) = &goadb {
        let listed = g.entries.iter().filter_map(|e| renamed_to(e, reverse, &after).cloned());
        let order: Vec<String> = std::iter::once(".notdef".to_string()).chain(listed).collect();
        reorder_source(&mut font, &order)?;
    }
    let (output, losses) = save_source(p, path, &font, ".renamed")?;
    let still = super::rename_code::references(&report.still_used);
    let renamed: Vec<Value> = report.renamed.iter().map(|r| json!({"from": r.from, "to": r.to})).collect();
    let mut out = json!({ "output": output, "renamed": renamed, "missing": missing, "stillUsed": still });
    crate::io::report_source(&mut out, read, losses);
    Ok(out)
}

/// Moves the glyphs named in `order` to the front, in that order; the others follow in the order
/// they had ([`glyphcraft_model::glyph_order`]). Names the font lacks are skipped. A `glyphOrder`
/// parameter, which would go on deciding the order, lists the new one: without section headers, and
/// with the names the font lacks at the end.
fn reorder_source(font: &mut glyphcraft_model::Font, order: &[String]) -> Result<Vec<(usize, usize)>> {
    let index: HashMap<&str, usize> = font.glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let mut taken = vec![false; index.len()];
    let mut new_to_old = Vec::with_capacity(taken.len());
    for name in order {
        if let Some(i) = index.get(name.as_str())
            && let Some(t) = taken.get_mut(*i)
            && !*t
        {
            *t = true;
            new_to_old.push(*i);
        }
    }
    for i in glyphcraft_model::glyph_order(font) {
        if taken.get(i).is_some_and(|t| !*t) {
            new_to_old.push(i);
        }
    }
    let listed = font.info.params.get(GLYPH_ORDER_PARAM).is_some().then(|| {
        let absent = glyphcraft_model::glyph_order_names(font).into_iter().filter(|n| font.glyph(n).is_none()).map(str::to_string);
        absent.collect::<Vec<String>>()
    });
    let glyphs: Vec<_> = font.glyphs.iter().map(Arc::clone).collect();
    let moved: Vec<_> = new_to_old.iter().filter_map(|i| glyphs.get(*i).cloned()).collect();
    font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(moved);
    if let Some(absent) = listed {
        let names = font.glyphs.iter().map(|g| g.name.clone()).chain(absent).map(|n| PValue::String(Str::new(n.as_str()))).collect();
        Arc::make_mut(&mut font.info).params.set(GLYPH_ORDER_PARAM, PValue::Array(Array { items: names, ..Default::default() }));
    }
    Ok(new_to_old.iter().enumerate().map(|(new, old)| (*old, new)).collect())
}

/// [`write_binary`] for a source read from `path`, in the format the output's name says. Also returns what that format
/// cannot hold.
fn save_source(p: &Params<'_>, path: &std::path::Path, font: &glyphcraft_model::Font, suffix: &str) -> Result<(String, Vec<Value>)> {
    use crate::io::SaveFormat;
    let req = OutputRequest::from_params(p)?;
    let path = &crate::io::font_path(path.to_path_buf());
    let out = output_path(path, &req, suffix, None)?;
    if req.no_clobber && !req.in_place && glyphcraft_format::output::exists(&out) {
        return Err(EngineError::Io(format!("{} exists and noClobber is set", out.display())));
    }
    let own = SaveFormat::of_path(path).map_or(font.source.format, SaveFormat::source);
    let format = SaveFormat::named(&out, own)
        .or_else(|| SaveFormat::of_path(path))
        .ok_or_else(|| p.bad(format!("{} is not a source format that can be saved", out.display())))?;
    if format == SaveFormat::Designspace && font.source.format == glyphcraft_model::SourceFormat::Designspace && !req.in_place {
        file_io::refuse_shared_ufos(path, &out)?;
    }
    file_io::check_write(&out)?;
    let created = file_io::create_output_dir(&req)?;
    let saved = crate::io::save(font, &out, format);
    if saved.is_err() {
        file_io::remove_created(&created);
    }
    Ok((out.display().to_string(), saved?.losses))
}

/// The names of an order file: one per line, `#` comments, blank lines skipped.
fn order_lines(p: &Params<'_>, text: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let name = line.split('#').next().unwrap_or_default().trim();
        if name.is_empty() {
            continue;
        }
        if out.len() >= MAX_ORDER_LINES || name.len() > glyphcraft_tables::limits::MAX_LIST_LINE {
            return Err(p.bad("`orderFile` has too many lines or a line that is too long"));
        }
        out.push(name.to_string());
    }
    Ok(out)
}

/// The order the parameters ask for, as glyph names; `None` for `sort`.
fn order_param(p: &Params<'_>) -> Result<Option<Vec<String>>> {
    let given = [p.get("order").is_some(), p.get("orderFile").is_some(), p.get("goadb").is_some(), p.get("sort").is_some()];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err(p.bad("give exactly one of `order`, `orderFile`, `goadb` and `sort`"));
    }
    if let Some(list) = p.opt_array("order")? {
        if list.len() > MAX_ORDER_LINES {
            return Err(p.bad("`order` lists too many glyphs"));
        }
        return list
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| p.bad("`order` must list glyph names")))
            .collect::<Result<_>>()
            .map(Some);
    }
    if let Some(text) = text_file(p, "orderFile")? {
        return order_lines(p, &text).map(Some);
    }
    if let Some(g) = goadb_param(p, "goadb")? {
        return Ok(Some(g.entries.into_iter().map(|e| e.final_name).collect()));
    }
    Ok(None)
}

/// The names `wanted` as `names` has them, the glyph names of `font` by glyph id. `glyphs list` names a glyph without a name of its own,
/// and one of several with the same name, in another way.
fn as_named(font: &glyphcraft_tables::sfnt::SfntFont, names: &[String], wanted: Vec<String>) -> Result<Vec<String>> {
    let known: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
    if wanted.iter().all(|name| known.contains(name.as_str())) {
        return Ok(wanted);
    }
    let listed = crate::cmd::glyph_selector::sfnt_names(font)?;
    let by_listed: std::collections::HashMap<&str, &String> = listed.iter().map(String::as_str).zip(names).collect();
    let own = |name: String| match by_listed.get(name.as_str()) {
        Some(own) if !known.contains(name.as_str()) => (*own).clone(),
        _ => name,
    };
    Ok(wanted.into_iter().map(own).collect())
}

fn reorder_cmd(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.reorderGlyphs", v)?;
    let path = std::path::PathBuf::from(p.str("font")?);
    let sort = match p.opt_str("sort")? {
        Some(key) => Some(SortKey::parse(key).ok_or_else(|| p.bad(format!("`sort`: unknown key `{key}` (unicode, name, cid, size)")))?),
        None => None,
    };
    let order = order_param(&p)?;
    if let Some(input) = read_unless_folder(&path)?.filter(|i| i.kind.is_font()) {
        let font = binary(&p, input.kind, &input.bytes)?;
        let names = reorder::glyph_names(&font)?;
        let wanted = match (order, sort) {
            (Some(list), _) => as_named(&font, &names, list)?,
            (None, Some(key)) => reorder::sort_order(&font, key)?,
            (None, None) => Vec::new(),
        };
        let new_to_old = reorder::new_order(&names, &wanted)?;
        let font = reorder::reorder_glyphs(font, &ReorderOptions { order: wanted })?;
        let output = write_binary(&p, &path, &font, ".reordered")?;
        let pairs: Vec<Value> = new_to_old.iter().enumerate().map(|(new, old)| json!([old, new])).collect();
        return Ok(json!({ "output": output, "order": pairs }));
    }
    reorder_source_file(&p, &path, order, sort)
}

fn reorder_source_file(p: &Params<'_>, path: &std::path::Path, order: Option<Vec<String>>, sort: Option<SortKey>) -> Result<Value> {
    let (mut font, read) = crate::io::open(path, None)?;
    let wanted = match (order, sort) {
        (Some(list), _) => list,
        (None, Some(SortKey::Name)) => {
            let mut names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
            names.sort();
            names
        }
        (None, Some(SortKey::Unicode)) => {
            let mut glyphs: Vec<(u32, String)> =
                font.glyphs.iter().map(|g| (g.unicodes.iter().min().copied().unwrap_or(u32::MAX), g.name.clone())).collect();
            glyphs.sort_by_key(|g| g.0);
            glyphs.into_iter().map(|g| g.1).collect()
        }
        (None, Some(_)) => return Err(p.bad("a source can be sorted by `unicode` or `name`")),
        (None, None) => Vec::new(),
    };
    for name in &wanted {
        if font.glyph(name).is_none() {
            return Err(p.bad(format!("the font has no glyph `{name}`")));
        }
    }
    let notdef_first: Vec<String> = font.glyph(".notdef").map(|_| ".notdef".to_string()).into_iter().chain(wanted).collect();
    let pairs = reorder_source(&mut font, &notdef_first)?;
    let (output, losses) = save_source(p, path, &font, ".reordered")?;
    let mut out = json!({ "output": output, "order": pairs.iter().map(|(o, n)| json!([o, n])).collect::<Vec<_>>() });
    crate::io::report_source(&mut out, read, losses);
    Ok(out)
}
