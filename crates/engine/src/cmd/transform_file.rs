//! `font.transform` (M12.24; `glyphcraft_tables::transform`).
//!
//! Whole-file commands follow [`super::file_io`]: paths in, the input never changed, the output
//! written atomically, a refusal on the web.
//!
//! A compiled font takes every option. A source ([`source`]) takes all but `fd`, `excludeFd` and
//! `to`, and scales its units per em as `font.info.scaleToUnitsPerEm` does. `to` converts the
//! transformed font's outlines as `font.convert` does with its defaults. `glyphTable` reads a
//! per-glyph table, from a file or given inline: the listed glyphs take their own shifts and advances, then the font keeps
//! only them (a subset with the subsetter's defaults, glyph names kept) and the glyphs whose
//! output name differs are renamed. `fd` and `excludeFd` narrow the transformed glyphs of a CFF or
//! CFF2 font to some Font DICTs.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use glyphcraft_tables::convert::{ConvertOptions, ConvertTarget, convert_with};
use glyphcraft_tables::rename::{RenameOptions, rename_glyphs};
use glyphcraft_tables::sfnt::tag_str;
use glyphcraft_tables::subset::{SubsetOptions, subset};
use glyphcraft_tables::transform::{
    GlyphKey, GlyphTableBuilder, GlyphTableEntry, MAX_GLYPH_TABLE_BYTES, MAX_GLYPH_TABLE_LINES, TransformOptions, TransformReport, Widths,
    glyph_cids, parse_glyph_table, settings_by_glyph, transform_with_report,
};
use glyphcraft_tables::{TableOrder, WriteOptions};
use serde_json::{Value, json};

use super::file_io::{self, InputKind, OutputRequest};
use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{EngineError, Result, Session};

#[cfg(not(target_arch = "wasm32"))]
mod source;

/// Most names one glyph list may hold.
const MAX_GLYPH_NAMES: usize = 65_536;

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.transform",
        "Transform Font",
        [],
        None,
        "{font: path, face?: int|name, matrix?: [a, b, c, d, e, f] (x' = a·x + c·y + e, y' = b·x + d·y + f), rotate?: degrees clockwise, translate?: {x, y} | [x, y], scale?: number | {x, y?} | [x, y], slant?: degrees, scaleEm?: bool, unitsPerEm?: 16–16384, widths?: \"auto\"|\"keep\"|\"transform\"|\"em\" (auto: transformed when the matrix's b is 0, else the em), glyphs?: [names], excludeGlyphs?: [names], fd?: [int], excludeFd?: [int] (CFF: only the glyphs of these Font DICTs, or not of these, are transformed), glyphTable?: path | [{source: name|CID, output: name|CID, advance?: number|null|\"None\", x: number, y: number}] (a file of lines 'source output advance|None x y' with '#' comments, or the same entries inline; CIDs for a CID-keyed font; .notdef listed; only listed glyphs are transformed and kept, each with its own shift and advance, renamed to its output name), to?: \"ttf\"|\"otf\"|\"otf-cff2\" (convert the outlines afterwards, as font.convert does), output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool}. The named parts apply in the order scale, slant, rotate, translate; matrix excludes them. A compiled TrueType font: the matrix transforms the selected glyphs (transformed glyphs lose their instructions; composites keep their components; on a variable font their gvar deltas turn with them), then unitsPerEm scales outlines, metrics, kerning, positioning, variation deltas and cvt and keeps instructions. A CFF or CFF2 font: the matrix transforms the selected glyphs and their stem hints (kept and turned for quarter turns, vertical ones dropped under a horizontal shear, all dropped at other angles), and unitsPerEm scales charstrings, hint values and metrics; the table is written without subroutines. A source (no fd, excludeFd or to; a glyph table names glyphs, not CIDs) takes the matrix on every layer of the selected glyphs: points, components (a base transformed too is not transformed twice), anchors, guides and advances; kerning scales and master guides move when the whole font is transformed; PostScript hints stay under a shift or positive scale, other hints are removed; master metrics and zones stay; locked glyphs are skipped, or refused when named; then unitsPerEm as font.info.scaleToUnitsPerEm. The input is never changed → {output, matrix, unitsPerEm: {from, to} | null, hintsKept, glyphsChanged, tablesChanged, tablesRemoved, warnings}",
        always,
        transform_font
    )
    .files(const { &[FileParam::read("font"), FileParam::read("glyphTable").or_inline(), FileParam::write("output"), FileParam::write("outputDir")] })
    .writes_files()]
}

fn transform_font(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.transform", v)?;
    let input = PathBuf::from(p.str("font")?);
    let request = OutputRequest::from_params(&p)?;
    let mut options = options(&p)?;
    let to = target(&p)?;
    let source_to = || p.bad("`to` converts compiled fonts; convert a source with font.convert");
    let table = read_glyph_table(&p)?;
    if crate::io::is_folder(&input) {
        if to.is_some() {
            return Err(source_to());
        }
        return transform_source(&p, &input, &options, table.as_deref(), &request);
    }
    let file = file_io::read_input(&input)?;
    match file.kind {
        InputKind::Other if to.is_some() => return Err(source_to()),
        InputKind::Other => return transform_source(&p, &input, &options, table.as_deref(), &request),
        InputKind::Ttx => return Err(EngineError::Unsupported("transforming TTX files: compile the TTX first".into())),
        _ => {}
    }
    file_io::check_in_place(&file, &request)?;
    let face = super::dehint::face_index(&p, &file.bytes)?;
    let font = glyphcraft_tables::read(&file.bytes, face)?;
    options.glyphs = selection(&p, &font)?;
    if let Some(entries) = &table {
        options.per_glyph = Some(table_settings(&p, &font, entries)?);
    }
    let (mut out, mut report) = transform_with_report(&font, &options)?;
    if let Some(entries) = &table {
        out = keep_listed(&p, out, &options, entries, &mut report)?;
    }
    let mut converted = false;
    if let Some((target, outlines)) = to
        && outline_tag(&out) != outlines
    {
        let c = convert_with(&out, &ConvertOptions::new(target))?;
        out = c.font.ok_or_else(|| EngineError::Internal("the conversion gave no font".into()))?;
        report.warnings.extend(c.left_behind.into_iter().map(|l| format!("left behind by the conversion: {l}")));
        converted = true;
    }
    let bytes = file_io::in_container(&file, &request, glyphcraft_tables::write(&out, &WriteOptions { order: TableOrder::Keep })?)?;
    let extension = match file.kind {
        InputKind::TrueType | InputKind::Cff if !converted => None,
        _ if out.is_cff() => Some("otf"),
        _ => Some("ttf"),
    };
    let path = file_io::output_path(&input, &request, ".transformed", extension)?;
    file_io::write_output(&path, &bytes, &request)?;
    Ok(result(&path, &report))
}

/// The table holding a font's outlines.
fn outline_tag(font: &glyphcraft_tables::SfntFont) -> [u8; 4] {
    if font.get(*b"CFF2").is_some() {
        *b"CFF2"
    } else if font.get(*b"CFF ").is_some() {
        *b"CFF "
    } else {
        *b"glyf"
    }
}

/// The conversion `to` asks for, with the table that will hold the outlines. TrueType curves
/// keep within one font unit, `font.convert`'s default.
fn target(p: &Params<'_>) -> Result<Option<(ConvertTarget, [u8; 4])>> {
    Ok(match p.opt_str("to")? {
        None => None,
        Some("ttf") => Some((ConvertTarget::TrueType { max_error: 1.0 }, *b"glyf")),
        Some("otf") => Some((ConvertTarget::Cff, *b"CFF ")),
        Some("otf-cff2") => Some((ConvertTarget::Cff2, *b"CFF2")),
        Some(other) => return Err(p.bad(format!("`to` must be ttf, otf or otf-cff2, not `{other}`"))),
    })
}

fn result(path: &Path, r: &TransformReport) -> Value {
    json!({
        "output": path.display().to_string(),
        "matrix": r.matrix,
        "unitsPerEm": r.units_per_em.map(|(from, to)| json!({"from": from, "to": to})),
        "hintsKept": r.hints_kept,
        "glyphsChanged": r.glyphs_changed,
        "tablesChanged": r.tables_changed.iter().map(|t| tag_str(*t)).collect::<Vec<_>>(),
        "tablesRemoved": r.tables_removed.iter().map(|t| tag_str(*t)).collect::<Vec<_>>(),
        "warnings": r.warnings,
    })
}

/// A pair given as `[x, y]`, `{x, y}` or, when `single` is allowed, one number for both.
fn pair(p: &Params<'_>, key: &str, single: bool) -> Result<Option<(f64, f64)>> {
    let finite = |v: &Value| v.as_f64().filter(|f| f.is_finite());
    let bad = || p.bad(format!("`{key}` must be {}[x, y] or {{x, y}} with finite numbers", if single { "a number, " } else { "" }));
    match p.get(key) {
        None => Ok(None),
        Some(v @ Value::Number(_)) if single => finite(v).map(|f| Some((f, f))).ok_or_else(bad),
        Some(Value::Array(a)) => match a.as_slice() {
            [x, y] => Ok(Some((finite(x).ok_or_else(bad)?, finite(y).ok_or_else(bad)?))),
            _ => Err(bad()),
        },
        Some(Value::Object(o)) => {
            let x = o.get("x").and_then(finite).ok_or_else(bad)?;
            let y = match o.get("y") {
                None if single => x,
                None => return Err(bad()),
                Some(y) => finite(y).ok_or_else(bad)?,
            };
            Ok(Some((x, y)))
        }
        Some(_) => Err(bad()),
    }
}

fn options(p: &Params<'_>) -> Result<TransformOptions> {
    let matrix = match p.opt_array("matrix")? {
        None => None,
        Some(a) => {
            let values: Option<Vec<f64>> = a.iter().map(|v| v.as_f64().filter(|f| f.is_finite())).collect();
            let m: Option<[f64; 6]> = values.and_then(|v| v.try_into().ok());
            Some(m.ok_or_else(|| p.bad("`matrix` must hold six finite numbers"))?)
        }
    };
    let finite = |key: &str| -> Result<Option<f64>> {
        match p.opt_f64(key)? {
            Some(v) if !v.is_finite() => Err(p.bad(format!("`{key}` must be a finite number"))),
            other => Ok(other),
        }
    };
    let widths = match p.opt_str("widths")? {
        None => Widths::Auto,
        Some(text) => Widths::parse(text).map_err(|e| p.bad(e.to_string()))?,
    };
    let units_per_em = p
        .opt_int("unitsPerEm", i64::from(glyphcraft_tables::limits::MIN_UNITS_PER_EM), i64::from(glyphcraft_tables::limits::MAX_UNITS_PER_EM))?
        .and_then(|v| u16::try_from(v).ok());
    Ok(TransformOptions {
        matrix,
        scale: pair(p, "scale", true)?,
        slant: finite("slant")?,
        rotate: finite("rotate")?,
        translate: pair(p, "translate", false)?,
        scale_em: p.bool_or("scaleEm", false)?,
        widths,
        glyphs: None,
        per_glyph: None,
        fds: fd_list(p, "fd")?,
        exclude_fds: fd_list(p, "excludeFd")?,
        units_per_em,
    })
}

/// A list of Font DICT indexes.
fn fd_list(p: &Params<'_>, key: &str) -> Result<Option<BTreeSet<u16>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > MAX_GLYPH_NAMES {
        return Err(p.bad(format!("`{key}` lists more than {MAX_GLYPH_NAMES} Font DICTs")));
    }
    list.iter()
        .map(|v| v.as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| p.bad(format!("`{key}` must list Font DICT indexes from 0 to 65,535"))))
        .collect::<Result<BTreeSet<u16>>>()
        .map(Some)
}

fn names(p: &Params<'_>, key: &str) -> Result<Option<Vec<String>>> {
    let Some(list) = p.opt_strings(key)? else { return Ok(None) };
    if list.len() > MAX_GLYPH_NAMES {
        return Err(p.bad(format!("`{key}` lists more than {MAX_GLYPH_NAMES} names")));
    }
    Ok(Some(list.into_iter().map(str::to_string).collect()))
}

/// Each glyph name of a font with its glyph id (the first glyph when names repeat).
fn glyph_ids_by_name(sfnt: &glyphcraft_tables::SfntFont) -> Result<HashMap<String, u16>> {
    // A WOFF, WOFF2 or collection input is looked at as the plain font of the chosen face.
    let bytes = glyphcraft_tables::write(sfnt, &WriteOptions::default())?;
    let font = skrifa::FontRef::new(&bytes).map_err(|e| EngineError::Io(format!("the font cannot be read: {e}")))?;
    let glyph_names = skrifa::GlyphNames::new(&font);
    let mut by_name = HashMap::new();
    for (gid, name) in glyph_names.iter() {
        if let Ok(g) = u16::try_from(gid.to_u32()) {
            by_name.entry(name.as_str().to_string()).or_insert(g);
        }
    }
    Ok(by_name)
}

/// The number of glyphs `maxp` gives.
fn glyph_count(font: &glyphcraft_tables::SfntFont) -> usize {
    font.get(*b"maxp").and_then(|m| m.get(4..6)).and_then(|b| <[u8; 2]>::try_from(b).ok()).map_or(0, |b| usize::from(u16::from_be_bytes(b)))
}

/// The glyph ids `glyphs` and `excludeGlyphs` name; `None` when neither is given.
fn selection(p: &Params<'_>, sfnt: &glyphcraft_tables::SfntFont) -> Result<Option<BTreeSet<u16>>> {
    let include = names(p, "glyphs")?;
    let exclude = names(p, "excludeGlyphs")?;
    if include.is_none() && exclude.is_none() {
        return Ok(None);
    }
    let by_name = glyph_ids_by_name(sfnt)?;
    let resolve = |list: &[String]| -> Result<BTreeSet<u16>> {
        list.iter().map(|n| by_name.get(n).copied().ok_or_else(|| p.bad(format!("the font has no glyph named `{n}`")))).collect()
    };
    let mut set = match &include {
        Some(list) => resolve(list)?,
        // By number: several glyphs may have one name.
        None => (0..glyph_count(sfnt)).filter_map(|g| u16::try_from(g).ok()).collect(),
    };
    if let Some(list) = &exclude {
        for g in resolve(list)? {
            set.remove(&g);
        }
    }
    Ok(Some(set))
}

/// The entries of `glyphTable`: the lines of the file it names, or the entries it lists inline.
fn read_glyph_table(p: &Params<'_>) -> Result<Option<Vec<GlyphTableEntry>>> {
    let entries = match p.get("glyphTable") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(path)) => {
            let file = file_io::read_input_up_to(Path::new(path), MAX_GLYPH_TABLE_BYTES)?;
            if file.bytes.len() > MAX_GLYPH_TABLE_BYTES {
                return Err(p.bad(format!("the glyph table is larger than {MAX_GLYPH_TABLE_BYTES} bytes")));
            }
            let text = String::from_utf8(file.bytes).map_err(|_| p.bad("the glyph table is not UTF-8 text"))?;
            parse_glyph_table(&text).map_err(|e| p.bad(e.to_string()))?
        }
        Some(Value::Array(items)) => inline_glyph_table(p, items)?,
        Some(_) => return Err(p.bad("glyphTable is a path or a list of {source, output, advance?, x, y} entries")),
    };
    if entries.is_empty() {
        return Err(p.bad("the glyph table lists no glyphs"));
    }
    Ok(Some(entries))
}

/// `glyphTable` given inline: one `{source, output, advance?, x, y}` object per glyph, read as
/// the lines of a glyph table file are. A name or CID is a string or a whole number; `advance`
/// null or "None" follows the widths policy.
fn inline_glyph_table(p: &Params<'_>, items: &[Value]) -> Result<Vec<GlyphTableEntry>> {
    if items.len() > MAX_GLYPH_TABLE_LINES {
        return Err(p.bad(format!("the glyph table lists more than {MAX_GLYPH_TABLE_LINES} entries")));
    }
    let mut table = GlyphTableBuilder::default();
    for (index, item) in items.iter().enumerate() {
        let at = format!("glyph table entry {}", index + 1);
        let Value::Object(entry) = item else {
            return Err(p.bad(format!("{at}: give an object {{source, output, advance?, x, y}}")));
        };
        if let Some(key) = entry.keys().find(|k| !matches!(k.as_str(), "source" | "output" | "advance" | "x" | "y")) {
            return Err(p.bad(format!("{at}: unknown key `{key}`")));
        }
        let glyph = |key: &str| -> Result<String> {
            match entry.get(key) {
                Some(Value::String(name)) => Ok(name.clone()),
                Some(Value::Number(n)) if n.is_u64() => Ok(n.to_string()),
                _ => Err(p.bad(format!("{at}: `{key}` is a glyph name, or a CID as a whole number"))),
            }
        };
        let number = |key: &str| -> Result<f64> { entry.get(key).and_then(Value::as_f64).ok_or_else(|| p.bad(format!("{at}: `{key}` is a number"))) };
        let advance = match entry.get("advance") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if text == "None" => None,
            Some(v) => Some(v.as_f64().ok_or_else(|| p.bad(format!("{at}: `advance` is a number, null or \"None\"")))?),
        };
        let (source, output) = (glyph("source")?, glyph("output")?);
        table.push(&at, &source, &output, advance, (number("x")?, number("y")?)).map_err(|e| p.bad(e.to_string()))?;
    }
    Ok(table.finish())
}

/// The glyph table's settings by glyph id; glyph 0 (`.notdef`) must be listed.
fn table_settings(
    p: &Params<'_>,
    font: &glyphcraft_tables::SfntFont,
    entries: &[GlyphTableEntry],
) -> Result<BTreeMap<u16, glyphcraft_tables::transform::GlyphSettings>> {
    let by_name = glyph_ids_by_name(font)?;
    let by_cid: HashMap<u16, u16> = match glyph_cids(font)? {
        Some(cids) => cids.iter().enumerate().rev().filter_map(|(g, c)| u16::try_from(g).ok().map(|g| (*c, g))).collect(),
        None => HashMap::new(),
    };
    if entries.iter().any(|e| matches!(e.source, GlyphKey::Cid(_))) && by_cid.is_empty() {
        return Err(p.bad("the glyph table names CIDs, which only a CID-keyed CFF font has"));
    }
    let settings = settings_by_glyph(entries, |key| match key {
        GlyphKey::Name(n) => by_name.get(n).copied(),
        GlyphKey::Cid(c) => by_cid.get(c).copied(),
    })
    .map_err(|e| p.bad(e.to_string()))?;
    if !settings.contains_key(&0) {
        return Err(p.bad("the glyph table must list .notdef (glyph 0)"));
    }
    Ok(settings)
}

/// The transformed font with only the glyphs the table lists, renamed as it says.
fn keep_listed(
    p: &Params<'_>,
    font: glyphcraft_tables::SfntFont,
    options: &TransformOptions,
    entries: &[GlyphTableEntry],
    report: &mut TransformReport,
) -> Result<glyphcraft_tables::SfntFont> {
    let listed: Vec<u32> = options.per_glyph.iter().flat_map(|t| t.keys()).map(|g| u32::from(*g)).collect();
    let count = glyph_count(&font);
    let mut font = font;
    if listed.len() < count {
        let options = SubsetOptions {
            gids: listed,
            layout_closure: false,
            bidi_closure: false,
            notdef_outline: true,
            glyph_names: true,
            all_name_ids: true,
            all_name_languages: true,
            legacy_kern: true,
            ..SubsetOptions::default()
        };
        let result = subset(&font, &options)?;
        report
            .warnings
            .extend(result.dropped.iter().map(|d| format!("the subset to the listed glyphs drops {}: {}", tag_str(d.tag).trim_end(), d.reason)));
        font = result.font;
    }
    let mut map = Vec::new();
    for e in entries {
        match (&e.source, &e.output) {
            (GlyphKey::Name(from), GlyphKey::Name(to)) if from != to => map.push((from.clone(), to.clone())),
            (GlyphKey::Cid(from), GlyphKey::Cid(to)) if from != to => {
                return Err(EngineError::Unsupported(format!("giving glyph CID {from} the CID {to} in a glyph table")));
            }
            (GlyphKey::Name(_), GlyphKey::Cid(_)) | (GlyphKey::Cid(_), GlyphKey::Name(_)) => {
                return Err(p.bad("a glyph table line names its source and its output glyph differently"));
            }
            _ => {}
        }
    }
    if map.is_empty() {
        return Ok(font);
    }
    let renamed = rename_glyphs(font, &RenameOptions { map, ..RenameOptions::default() })?;
    Ok(renamed.font)
}

fn transform_source(p: &Params<'_>, input: &Path, o: &TransformOptions, table: Option<&[GlyphTableEntry]>, request: &OutputRequest) -> Result<Value> {
    use crate::io::SaveFormat;
    let (font, _) = crate::io::open(input, None)?;
    if font.source.format == glyphcraft_model::SourceFormat::Binary {
        return Err(EngineError::Unsupported("this kind of compiled font".into()));
    }
    let output = file_io::output_path(input, request, ".transformed", None)?;
    let format = SaveFormat::of_path(&output)
        .or_else(|| SaveFormat::of_source(font.source.format))
        .ok_or_else(|| EngineError::Io(format!("cannot tell which format to save {} in", output.display())))?;
    if format == SaveFormat::Designspace && !request.in_place {
        file_io::refuse_shared_ufos(input, &output)?;
    }
    if request.no_clobber && !request.in_place && glyphcraft_format::output::exists(&output) {
        return Err(EngineError::Io(format!("{} exists and noClobber is set", output.display())));
    }
    if format == SaveFormat::Designspace && !request.in_place {
        refuse_shared_ufos(input, &output)?;
    }
    let done = source::transform(p, font, o, table)?;
    file_io::check_write(&output)?;
    let created = file_io::create_output_dir(request)?;
    if let Err(e) = crate::io::save(&done.font, &output, format) {
        file_io::remove_created(&created);
        return Err(e);
    }
    let report = TransformReport {
        matrix: done.matrix,
        units_per_em: done.units_per_em,
        hints_kept: done.hints_kept,
        glyphs_changed: done.glyphs_changed,
        warnings: done.warnings,
        ..TransformReport::default()
    };
    Ok(result(&output, &report))
}

/// A designspace written beside its input would write its UFOs over the input's.
fn refuse_shared_ufos(input: &Path, output: &Path) -> Result<()> {
    if crate::io::SaveFormat::of_path(input) != Some(crate::io::SaveFormat::Designspace) {
        return Ok(());
    }
    let text = std::fs::read_to_string(input).map_err(|e| EngineError::Io(format!("cannot read {}: {e}", input.display())))?;
    let ufos = glyphcraft_io_ufo::designspace::ufo_paths(&text).map_err(|e| EngineError::Io(format!("{}: {e}", input.display())))?;
    let (from, to) = (input.parent().unwrap_or(Path::new(".")), output.parent().unwrap_or(Path::new(".")));
    match ufos.iter().find(|ufo| file_io::resolved(&from.join(ufo)) == file_io::resolved(&to.join(ufo))) {
        Some(ufo) => {
            Err(EngineError::Io(format!("the transformed UFO {ufo} would replace the input's: give an output in another folder, or inPlace")))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "transform_file_tests.rs"]
mod tests;

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
#[path = "transform_file_source_tests.rs"]
mod source_tests;
