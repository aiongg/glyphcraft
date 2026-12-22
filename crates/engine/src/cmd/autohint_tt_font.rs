//! TrueType autohinting of a compiled font file (`autohint.tt.runFont`): the font's own `glyf`
//! points hinted by the autohinter of an autohinted export
//! (`glyphcraft_compile::tt_hints::autohint_outlines`), and the font written again with the new
//! programs (`glyphcraft_tables::patch::set_tt_hinting`).
//!
//! Rows: `autohint.tt.runFont`, `autohint.tt.option.*`.
//!
//! No point is moved, added or renumbered. The TT zones are measured on the font's Latin letters
//! (`glyphcraft_hinting::measured_zones`), those of other scripts as in an export, and the standard
//! stem width on its `o`; `zones` and `stems` replace them. Composites keep their components, whose
//! programs hint them, unless the Hint Composites option turns them into contours first, as it
//! does in an export.
//!
//! What stops a run before anything is written: outlines that are not static TrueType ones, bit 1 of
//! `fsType` without the Ignore Restrictions option, an unknown glyph, and options, control
//! instructions, zones or stems that cannot be read.
//!
//! A whole-file command as `super::file_io` describes: the input never changes and the output is
//! written atomically; a refusal writes nothing.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_compile::outline::Prepared;
use glyphcraft_compile::tt_hints::{autohint_outlines, restricted};
use glyphcraft_hinting::control;
use glyphcraft_hinting::{HintSettings, MAX_TT_STEMS, MAX_TT_ZONES, TtAutohintOptions, TtStem, TtZone, measured_zones};
use glyphcraft_tables::outlines::decompose_glyphs;
use glyphcraft_tables::patch::{self, PatchValue, TtHinted, TtOutline};
use glyphcraft_tables::sfnt::{SfntFont, Tag};
use glyphcraft_tables::{TableOrder, WriteOptions};
use serde_json::{Map, Value, json};

use super::file_io::{self, OutputRequest};
use super::tables_file::{load, write_font};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Inserted between the input's name and its extension when no output is named.
const SUFFIX: &str = ".autohinted";
/// Largest zone position or size and stem width, in font units: `cvt ` holds 16-bit values.
const MAX_UNITS: f64 = 32_767.0;
/// Most glyphs one warning names.
const MAX_NAMED: usize = 10;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "autohint.tt.runFont",
            "Autohint TrueType Font File",
            [],
            None,
            "{font: path, face?: number|name, glyphs?: [names] (default: every glyph), excludeGlyphs?: [names], options?: string (TTFAutohint options as long command-line options), controlInstructions?: string (control instructions; point numbers are the font's own), zones?: [{name?, position, size}] (the TT zones, in font units, size above 0 for a top zone and below 0 for a bottom one; a zone named xHeight scales the others; default: measured on the font's letters), stems?: [{name?, width}] (the standard widths of horizontal stems; default: measured), dryRun?: bool (hint and report without writing), output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool} runs the TrueType autohinter on the glyf outlines of a compiled static TrueType font and writes the font with new glyph programs, cvt, fpgm, prep, gasp and maxp limits (default output: FONT.autohinted.EXT). Points keep their places and numbers, hdmx, LTSH and VDMX are removed, and the other tables keep their bytes, except name when the options ask for version information or a family suffix. Existing hints are replaced; a glyph that is not selected keeps its program unless it needs the font programs the run replaces. Composites keep their components unless the options hold --composites; --dehint removes the hints instead. A variable font is refused, and a font whose fsType has bit 1 set needs --ignore-restrictions → {output, written, hinted: [{glyph, instructions: bytes}], skipped: [{glyph, reason}], ignoredOptions: [names], zones: [{name, position, size}] (the font's own, without those of other scripts), warnings, bytesBefore, bytesAfter (of the glyf table)}",
            always,
            run_font
        )
        .files(const { &[FileParam::read("font"), FileParam::write("output"), FileParam::write("outputDir")] })
        .writes_files(),
    ]
}

fn run_font(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("autohint.tt.runFont", v)?;
    let mut loaded = load(&p, "font", "face")?;
    let options_text = p.opt_str("options")?.unwrap_or_default();
    let (options, ignored) = TtAutohintOptions::parse(options_text).map_err(|e| p.bad(format!("the TTFAutohint options cannot be read: {e}")))?;
    let control_text = p.opt_str("controlInstructions")?.unwrap_or_default();
    let mut control = control::parse(control_text).map_err(|e| p.bad(format!("the control instructions cannot be read: {e}")))?;
    let zones = given_zones(&p)?;
    let stems = given_stems(&p)?;
    let dry_run = p.bool_or("dryRun", false)?;

    let mut outlines = patch::tt_outlines(&loaded.font)?;
    let fs_type = field(&loaded.font, *b"OS/2", "fsType").map_or(0, |v| v as u16);
    if restricted(fs_type, &options) {
        return Err(p.bad(format!(
            "bit 1 of the fsType of {} (restricted license embedding) is set; the option --ignore-restrictions hints it all the same",
            loaded.path.display()
        )));
    }
    let bytes_before = loaded.font.get(*b"glyf").map_or(0, <[u8]>::len);

    let mut source = read_source(&loaded.font, outlines.len())?;
    let names: Vec<String> = source.glyphs.iter().map(|g| g.name.clone()).collect();
    let selected = selection(&p, &names)?;
    let is_selected = |gid: usize| selected.get(gid).copied().unwrap_or(false);
    control
        .resolve_glyphs(&names.iter().map(String::as_str).collect::<Vec<_>>())
        .map_err(|e| p.bad(format!("the control instructions cannot be read: {e}")))?;
    let mut warnings: Vec<String> = Vec::new();

    if options.hint_composites && !options.dehint {
        let composites: Vec<usize> =
            outlines.iter().enumerate().filter(|(gid, o)| is_selected(*gid) && **o == TtOutline::Composite).map(|(gid, _)| gid).collect();
        if !composites.is_empty() {
            let (font, failed) = decompose_glyphs(&loaded.font, &composites)?;
            warnings.extend(failed.iter().map(|f| format!("glyph `{}` keeps its components: {}", f.glyph, f.reason)));
            outlines = patch::tt_outlines(&font)?;
            source = read_source(&font, outlines.len())?;
            loaded.font = font;
        }
    }
    crate::work::check()?;

    let mut result = Map::new();
    let (hinted, programs): (TtHinted, BTreeMap<usize, usize>) = if options.dehint {
        (patch::remove_tt_hinting(&loaded.font, &is_selected)?, BTreeMap::new())
    } else {
        let master = source.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        let mut settings = HintSettings::for_master(&source, &master).map_err(|e| EngineError::Internal(format!("the font as read: {e}")))?;
        settings.tt_zones = zones.unwrap_or_else(|| measured_zones(&source, &master));
        settings.tt_stems = stems.unwrap_or_default();
        settings.tt_autohint_options = Some(options_text.to_string());
        settings.tt_autohint_control = Some(control_text.to_string());
        result.insert("zones".into(), settings.tt_zones.iter().map(|z| json!({"name": z.name, "position": z.position, "size": z.size})).collect());
        let points: Vec<Prepared> = outlines
            .iter()
            .enumerate()
            .map(|(gid, o)| match o {
                TtOutline::Simple(points) if is_selected(gid) => points.clone(),
                _ => Prepared::Empty,
            })
            .collect();
        let win = |name: &str| field(&loaded.font, *b"OS/2", name).unwrap_or(f64::NAN);
        let hinting = autohint_outlines(&source, settings, &points, (win("usWinAscent"), win("usWinDescent")), fs_type, &mut warnings)?;
        let Some(hinting) = hinting else {
            let why = warnings.last().cloned().unwrap_or_else(|| "the autohinter made no font programs".into());
            return Err(p.bad(format!("{} was not hinted: {why}", loaded.path.display())));
        };
        let programs = hinting.glyphs.iter().map(|(gid, g)| (*gid, g.instructions.len())).collect();
        (patch::set_tt_hinting(&loaded.font, &hinting, &is_selected)?, programs)
    };
    crate::work::check()?;

    if !hinted.dropped.is_empty() {
        warnings.push(format!(
            "these glyphs were not selected and lost their programs, which need the font programs this run replaced: {}",
            listed(&hinted.dropped, &names)
        ));
    }
    if !hinted.kept.is_empty() {
        warnings.push(format!("these glyphs were not selected and keep the programs they had: {}", listed(&hinted.kept, &names)));
    }
    let output = if dry_run {
        file_io::output_path(&loaded.path, &OutputRequest::from_params(&p)?, SUFFIX, None)?
    } else {
        write_font(&p, &loaded, &hinted.font, TableOrder::Keep, SUFFIX)?
    };

    let mut done: Vec<Value> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    for (gid, (name, outline)) in names.iter().zip(&outlines).enumerate().filter(|(gid, _)| is_selected(*gid)) {
        if let Some(length) = programs.get(&gid) {
            done.push(json!({"glyph": name, "instructions": length}));
            continue;
        }
        let reason = match outline {
            _ if options.dehint => "the option --dehint removes hints",
            TtOutline::Composite => "a composite, which its hinted components draw",
            TtOutline::Empty => "the glyph draws nothing",
            TtOutline::Simple(_) => "the autohinter has no program for it",
        };
        skipped.push(json!({"glyph": name, "reason": reason}));
    }
    result.insert("output".into(), json!(output));
    result.insert("written".into(), json!(!dry_run));
    result.insert("hinted".into(), Value::Array(done));
    result.insert("skipped".into(), Value::Array(skipped));
    result.insert("ignoredOptions".into(), json!(ignored));
    result.insert("warnings".into(), json!(warnings));
    result.insert("bytesBefore".into(), json!(bytes_before));
    result.insert("bytesAfter".into(), json!(hinted.font.get(*b"glyf").map_or(0, <[u8]>::len)));
    Ok(Value::Object(result))
}

/// The font as a source whose glyphs stand in glyph-id order, `count` of them.
fn read_source(font: &SfntFont, count: usize) -> Result<glyphcraft_model::Font> {
    let bytes = glyphcraft_tables::write(font, &WriteOptions::default())?;
    let source = glyphcraft_decompile::decompile_glyphs(&bytes)?.font;
    if source.glyphs.len() != count {
        return Err(EngineError::Internal(format!("the font was read with {} glyphs, not {count}", source.glyphs.len())));
    }
    Ok(source)
}

/// A number in a header table; `None` when the font has no such table or field.
fn field(font: &SfntFont, table: Tag, name: &str) -> Option<f64> {
    match patch::read_field(font, table, name) {
        Ok(PatchValue::Number(v)) => Some(v),
        _ => None,
    }
}

/// Which glyphs `glyphs` and `excludeGlyphs` select, by glyph id. A name the font does not have
/// is refused.
fn selection(p: &Params<'_>, names: &[String]) -> Result<Vec<bool>> {
    let index: HashMap<&str, usize> = names.iter().enumerate().map(|(gid, n)| (n.as_str(), gid)).collect();
    let gids = |key: &str| -> Result<Option<HashSet<usize>>> {
        let Some(list) = p.opt_strings(key)? else { return Ok(None) };
        list.into_iter().map(|n| index.get(n).copied().ok_or_else(|| p.bad(format!("the font has no glyph `{n}`")))).collect::<Result<_>>().map(Some)
    };
    let (included, excluded) = (gids("glyphs")?, gids("excludeGlyphs")?.unwrap_or_default());
    Ok((0..names.len()).map(|gid| included.as_ref().is_none_or(|s| s.contains(&gid)) && !excluded.contains(&gid)).collect())
}

/// The names of `gids`, the first [`MAX_NAMED`] of them.
fn listed(gids: &[usize], names: &[String]) -> String {
    let shown: Vec<String> = gids.iter().take(MAX_NAMED).filter_map(|gid| names.get(*gid)).map(|n| format!("`{n}`")).collect();
    match gids.len().saturating_sub(MAX_NAMED) {
        0 => shown.join(", "),
        rest => format!("{} and {rest} more", shown.join(", ")),
    }
}

/// The objects of the list `key`, at most `limit`; `None` when it is not given.
fn objects<'a>(p: &Params<'a>, key: &str, limit: usize) -> Result<Option<Vec<&'a Map<String, Value>>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > limit {
        return Err(p.bad(format!("`{key}` holds more than {limit} entries")));
    }
    list.iter().map(|v| v.as_object().ok_or_else(|| p.bad(format!("`{key}` must be a list of objects")))).collect::<Result<_>>().map(Some)
}

/// The number `name` of an entry of the list `key`.
fn units(p: &Params<'_>, key: &str, entry: &Map<String, Value>, name: &str) -> Result<f64> {
    entry
        .get(name)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && v.abs() <= MAX_UNITS)
        .ok_or_else(|| p.bad(format!("each entry of `{key}` needs a number `{name}` of at most {MAX_UNITS} units")))
}

/// The `name` of an entry of the list `key`, else `standard`.
fn entry_name(p: &Params<'_>, key: &str, entry: &Map<String, Value>, standard: String) -> Result<String> {
    match entry.get("name") {
        None | Some(Value::Null) => Ok(standard),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(p.bad(format!("`name` in `{key}` must be text"))),
    }
}

fn given_zones(p: &Params<'_>) -> Result<Option<Vec<TtZone>>> {
    let Some(list) = objects(p, "zones", MAX_TT_ZONES)? else { return Ok(None) };
    let mut out: Vec<TtZone> = Vec::with_capacity(list.len());
    for (i, entry) in list.into_iter().enumerate() {
        let name = entry_name(p, "zones", entry, format!("zone {}", i + 1))?;
        if out.iter().any(|z| z.name == name) {
            return Err(p.bad(format!("`zones` has two zones named `{name}`")));
        }
        let (position, size) = (units(p, "zones", entry, "position")?, units(p, "zones", entry, "size")?);
        if size == 0.0 {
            return Err(p.bad("the `size` of a zone is above 0 for a top zone and below 0 for a bottom one"));
        }
        out.push(TtZone { name, position, size, ..TtZone::default() });
    }
    Ok(Some(out))
}

fn given_stems(p: &Params<'_>) -> Result<Option<Vec<TtStem>>> {
    let Some(list) = objects(p, "stems", MAX_TT_STEMS)? else { return Ok(None) };
    let mut out: Vec<TtStem> = Vec::with_capacity(list.len());
    for (i, entry) in list.into_iter().enumerate() {
        let name = entry_name(p, "stems", entry, format!("stem {}", i + 1))?;
        let size = units(p, "stems", entry, "width")?;
        if size <= 0.0 {
            return Err(p.bad("the `width` of a stem is above 0"));
        }
        out.push(TtStem { name, horizontal: true, size, ..TtStem::default() });
    }
    Ok(Some(out))
}
