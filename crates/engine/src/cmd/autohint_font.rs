//! PostScript autohinting of a compiled font file (`autohint.ps.runFont`): the charstrings of its
//! `CFF ` or `CFF2` table hinted by the autohinter, and the font written again with every other
//! table as it was (`glyphcraft_tables::patch::autohint_cff` and `autohint_cff2`).
//!
//! Row: `autohint.ps.runFont`.
//!
//! In a `CFF ` table each glyph is hinted as a CFF export hints it
//! (`glyphcraft_compile::cff_hints::autohinted`), on the outline its charstring draws, against the
//! zones and stems of its own Private DICT read as otfautohint reads them from a compiled font
//! (`autohint_dict`). In a `CFF2` table the masters of each glyph (the default location and the
//! peak of each region its blends use) are hinted together as a CFF2 export hints a glyph's
//! sources (`glyphcraft_compile::var::cff2::autohint_masters`), each against its Private DICT
//! evaluated at that master, and the stems are written back as blends. Override sets from
//! fontinfo text are read against each Private DICT's set and the font's vertical extent (the
//! FontBBox, or in a `CFF2` font `head`'s box), as otfautohint reads them for a compiled font. As
//! in otfautohint, every glyph is hinted again by default and its old hints replaced. A glyph the
//! overlap options select is hinted against its outline with the overlaps removed, while its
//! charstring keeps the outline it has. A `CFF ` table has one master, so `overlap: "auto"`
//! selects only the glyphs in `overlapGlyphs`; in a `CFF2` table it also selects every glyph with
//! several masters, whose overlaps are removed in each master, or in none of them, with a warning,
//! when one master's cannot be.
//!
//! A bare CFF table or a Type 1 font (PFA, PFB) is wrapped in an OpenType CFF font, as
//! `font.convert` wraps it, hinted, and written as the bare `CFF ` table: the hinter writes no
//! Type 1. With `allowChanges` a `CFF ` glyph is written with the contour order and straightened
//! curves the autohinter worked on; a `CFF2` outline is never changed.
//!
//! A whole-file command as `super::file_io` describes: the input never changes and the output is
//! written atomically; a refusal writes nothing.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use glyphcraft_autohint::fontinfo::{self, FontInfo};
use glyphcraft_autohint::{FdDict, MAX_SEGMENTS, Options};
use glyphcraft_compile::cff_hints::{autohint_dict, autohinted_reporting};
use glyphcraft_compile::var::cff2::autohint_masters;
use glyphcraft_tables::TableOrder;
use glyphcraft_tables::convert::{PsSource, read_postscript};
use glyphcraft_tables::patch::{self, CffAutohint, CffAutohintOptions, CffHinting};
use glyphcraft_tables::sfnt::SfntFont;
use serde_json::{Value, json};

use super::autohint::note_near_misses;
use super::file_io::{self, OutputRequest};
use super::glyph_selector::{Roster, Rules, pick, unknown_warnings};
use super::stamp::Stamp;
use super::tables_file::{Loaded, load, postscript_name, write_font};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Inserted between the input's name and its extension when no output is named.
const SUFFIX: &str = ".autohinted";
/// A font program's output name extension: a Type 1 font is written as bare CFF.
const BARE_CFF_EXT: &str = "cff";
/// What the shared hint writer adds to a warning; here the glyph is left as it was.
const EXPORT_TAIL: &str = "; it was exported without hints";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "autohint.ps.runFont",
            "Autohint PostScript Font File",
            [],
            None,
            "{font: path, face?: number|name, glyphs?: selector (default: every glyph), excludeGlyphs?: selector, hintAll?: bool (default true: every glyph is hinted again and its hints replaced; false leaves glyphs that have hints), flex?: bool (default true), hintSubstitution?: bool (default true), maxSegments?: number (a direction with more segments is left unhinted; a value under 100 does not apply to named glyphs; default and at most 100), allowChanges?: bool (let the autohinter reorder contours and turn straight curves into lines, and write the glyphs of a CFF table so changed; a CFF2 table's outlines are never changed), overlap?: \"auto\"|\"all\"|\"none\" (hint against the outline with overlaps removed, the charstring keeping the outline it has: auto for the glyphs in overlapGlyphs and, in a CFF2 table, glyphs with several masters; default auto), overlapGlyphs?: selector (items of excludeGlyphs and overlapGlyphs that name no glyph are warned about), looseOverlapMapping?: bool (match the overlap-free outline to the original loosely), keepConflicts?: bool (in a CFF2 table, keep a stem whose order against another changes between masters; default false), decimal?: bool (keep fractional stem positions; default rounds them), fontinfo?: text (override sets: FDDict and GlyphSet blocks), dryRun?: bool (hint and report without writing), verbose?: bool (also return the near misses: stems a unit or two off a standard stem width, edges just outside an alignment zone, counters almost equal, curve pairs that almost take flex), timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool} runs the PostScript autohinter on the charstrings of a compiled font's CFF or CFF2 table (or of a bare CFF table, written back bare, or a Type 1 font, PFA or PFB, written as a bare CFF table: default FONT.autohinted.cff, no inPlace), each glyph against the zones and stems of its Private DICT, and writes the font with the hinted charstrings, subroutinised again, every other table unchanged (default output: FONT.autohinted.EXT). In a variable font's CFF2 table the masters of each glyph (the default location and the peak of each region its blends use) are hinted together, each against the Private DICT at that master, and the stems are written as blends; the outlines keep every blend, and flex is not written. Glyphs drawn with seac, glyphs that draw nothing, glyphs the autohinter finds no stems in and glyphs whose masters cannot be hinted together keep their charstrings, with the reason → {output, written, hinted: [{glyph, horizontal, vertical, outlineChanged?}], skipped: [{glyph, reason}], warnings, nearMisses?: [{glyph, message}] (with verbose), bytesBefore, bytesAfter}",
            always,
            run_font
        )
        .files(const { &[FileParam::read("font"), FileParam::write("output"), FileParam::write("outputDir")] })
        .writes_files(),
    ]
}

fn tables_err(e: glyphcraft_tables::TablesError) -> EngineError {
    EngineError::Tables(e)
}

/// One Private DICT's set in the autohinter's form, with the override sets read against it.
type FontDictSets = Option<(FdDict, Option<FontInfo>)>;

fn run_font(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("autohint.ps.runFont", v)?;
    let (source, mut warnings) = read_source(&p)?;
    let font = source.font();
    // A font with both tables is read as a CFF font, as a renderer reads it.
    let setup = if font.get(*b"CFF ").is_none() && font.get(*b"CFF2").is_some() {
        Setup::Cff2(patch::cff2_hint_setup(font).map_err(tables_err)?)
    } else {
        Setup::Cff(patch::cff_hint_setup(font).map_err(tables_err)?)
    };
    let names = setup.names();

    let named = p.opt_strings("glyphs")?;
    let excluded = p.opt_strings("excludeGlyphs")?.unwrap_or_default();
    let overlapping = p.opt_strings("overlapGlyphs")?.unwrap_or_default();
    let every: Vec<&str> = named.iter().flatten().chain(&excluded).chain(&overlapping).copied().collect();
    let roster = Roster::of_sfnt(names.to_vec(), font, &every)?;
    let mut listed = |key: &str, list: &[&str], rules: Rules| -> Result<HashSet<String>> {
        let picked = pick(&p, key, &roster, list, rules)?;
        warnings.extend(unknown_warnings(&picked.unknown).into_iter().map(|w| format!("`{key}`: {w}")));
        Ok(roster.names_of(&picked.glyphs).into_iter().collect())
    };
    let selected = named.as_ref().map(|list| listed("glyphs", list, Rules::REFUSE)).transpose()?;
    // A glyph the font lacks needs no leaving out, and has no overlaps.
    let excluded = listed("excludeGlyphs", &excluded, Rules::WARN)?;
    let overlap_list: BTreeSet<String> = listed("overlapGlyphs", &overlapping, Rules::WARN)?.into_iter().collect();
    let select = |name: &str| selected.as_ref().is_none_or(|s| s.contains(name)) && !excluded.contains(name);

    let max_segments = p.opt_int("maxSegments", 1, MAX_SEGMENTS as i64)?.map_or(MAX_SEGMENTS, |n| usize::try_from(n).unwrap_or(MAX_SEGMENTS));
    let decimal = p.bool_or("decimal", false)?;
    let overlap_forcing = match p.opt_str("overlap")? {
        None | Some("auto") => None,
        Some("all") => Some(true),
        Some("none") => Some(false),
        Some(other) => return Err(p.bad(format!("`overlap` is \"auto\", \"all\" or \"none\", not `{other}`"))),
    };
    let mut options = Options {
        no_flex: !p.bool_or("flex", true)?,
        no_hint_sub: !p.bool_or("hintSubstitution", true)?,
        max_segments,
        explicit_glyphs: named.is_some(),
        allow_changes: p.bool_or("allowChanges", false)?,
        // The CFF writer below writes the outline in the order the hinter gives.
        reorder_contours: true,
        remove_conflicts: !p.bool_or("keepConflicts", false)?,
        round_coords: !decimal,
        overlap_forcing,
        overlap_list,
        loose_overlap_mapping: p.bool_or("looseOverlapMapping", false)?,
        ..Options::default()
    };
    let run_options = CffAutohintOptions { hint_all: p.bool_or("hintAll", true)?, round_stems: !decimal };
    let dry_run = p.bool_or("dryRun", false)?;
    let verbose = p.bool_or("verbose", false)?;

    if options.allow_changes && matches!(setup, Setup::Cff2(_)) {
        // The CFF2 writer keeps every outline, so the hints must be made for the outline as drawn.
        options.allow_changes = false;
        warnings.push("`allowChanges` changes nothing in a CFF2 table: its outlines are kept as they are".into());
    }
    let mut near_misses: Vec<Value> = Vec::new();
    let run = Run { p: &p, options: &options, cff: &run_options, select: &select, fontinfo: p.opt_str("fontinfo")? };
    let r = match &setup {
        Setup::Cff(setup) => hint_cff(&run, font, setup, &mut warnings, &mut near_misses)?,
        Setup::Cff2(setup) => hint_cff2(&run, font, setup, &mut warnings, &mut near_misses)?,
    };

    crate::work::check()?;

    let output = source.write(&p, &r.font, dry_run)?;
    let hinted: Vec<Value> = r
        .hinted
        .iter()
        .map(|h| {
            let mut entry = json!({"glyph": h.glyph, "horizontal": h.horizontal, "vertical": h.vertical});
            if let (true, Some(o)) = (h.outline_changed, entry.as_object_mut()) {
                o.insert("outlineChanged".into(), Value::Bool(true));
            }
            entry
        })
        .collect();
    let skipped: Vec<Value> = r.skipped.iter().map(|s| json!({"glyph": s.glyph, "reason": s.reason})).collect();
    let mut out = json!({
        "output": output,
        "written": !dry_run,
        "hinted": hinted,
        "skipped": skipped,
        "warnings": warnings,
        "bytesBefore": r.bytes_before,
        "bytesAfter": r.bytes_after,
    });
    if let (true, Some(o)) = (verbose, out.as_object_mut()) {
        o.insert("nearMisses".into(), Value::Array(near_misses));
    }
    Ok(out)
}

/// The font to hint.
enum Source {
    /// A compiled font file.
    Compiled(Box<Loaded>),
    /// A bare CFF table or Type 1 font, wrapped in an OpenType CFF font.
    Program { path: PathBuf, font: Box<SfntFont>, program: PsSource },
}

/// The input, with the notes of reading a font program.
fn read_source(p: &Params<'_>) -> Result<(Source, Vec<String>)> {
    let path = PathBuf::from(p.str("font")?);
    let input = file_io::read_input(&path)?;
    let program = if input.kind.is_font() { None } else { PsSource::sniff(&input.bytes) };
    let Some(program) = program else {
        return Ok((Source::Compiled(Box::new(load(p, "font", "face")?)), Vec::new()));
    };
    let read = read_postscript(&input.bytes).map_err(file_io::input_error)?;
    match p.get("face") {
        None => {}
        Some(v) if v.as_u64() == Some(0) || v.as_str() == Some("0") => {}
        Some(Value::String(name)) if postscript_name(&read.font).as_deref() == Some(name.as_str()) => {}
        Some(_) => return Err(p.bad(format!("{} holds one font: `face` can only be 0 or its PostScript name", path.display()))),
    }
    let mut notes = read.notes;
    if program == PsSource::Type1 {
        // Refused before anything is hinted: the file would get a table it cannot hold.
        if OutputRequest::from_params(p)?.in_place {
            return Err(p.bad("a Type 1 font is read, not written: give output or outputDir instead of inPlace"));
        }
        notes.push("the input is a Type 1 font, which is read, not written: the output is a bare CFF table".into());
    }
    Ok((Source::Program { path, font: Box::new(read.font), program }, notes))
}

impl Source {
    fn font(&self) -> &SfntFont {
        match self {
            Source::Compiled(loaded) => &loaded.font,
            Source::Program { font, .. } => font,
        }
    }

    /// Writes `font`, the hinted form of the input, in the input's form (a Type 1 font as bare
    /// CFF) where the output parameters say; with `dry_run` only names that file.
    fn write(&self, p: &Params<'_>, font: &SfntFont, dry_run: bool) -> Result<PathBuf> {
        let req = OutputRequest::from_params(p)?;
        let stamp = Stamp::from_params(p)?;
        match self {
            Source::Compiled(loaded) if dry_run => file_io::output_path(&loaded.path, &req, SUFFIX, None),
            Source::Compiled(loaded) => {
                let mut font = font.clone();
                stamp.apply(&loaded.font, &mut font);
                write_font(p, loaded, &font, TableOrder::Keep, SUFFIX)
            }
            Source::Program { path, program, .. } => {
                let extension = (*program == PsSource::Type1).then_some(BARE_CFF_EXT);
                let out = file_io::output_path(path, &req, SUFFIX, extension)?;
                if !dry_run {
                    let table = font.get(*b"CFF ").ok_or_else(|| p.bad("the hinted font has no CFF table"))?;
                    file_io::write_output(&out, table, &req)?;
                }
                Ok(out)
            }
        }
    }
}

/// What the font's table gives the hinter.
enum Setup {
    Cff(patch::CffHintSetup),
    Cff2(patch::Cff2HintSetup),
}

impl Setup {
    fn names(&self) -> &[String] {
        match self {
            Setup::Cff(s) => &s.names,
            Setup::Cff2(s) => &s.names,
        }
    }
}

/// The parameters of one run, shared by both tables.
struct Run<'a, 'p> {
    p: &'a Params<'p>,
    options: &'a Options,
    cff: &'a CffAutohintOptions,
    select: &'a dyn Fn(&str) -> bool,
    fontinfo: Option<&'a str>,
}

/// One Private DICT's set (`base`, `None` when its zones and stems cannot be used) with the
/// override sets read against it.
fn with_overrides(base: Option<FdDict>, fontinfo: Option<&str>, names: &[String], y_range: (f64, f64)) -> std::result::Result<FontDictSets, String> {
    match (base, fontinfo) {
        (Some(base), Some(text)) => {
            let (min_y, max_y) = y_range;
            let info = fontinfo::parse(text, &base, names, max_y, min_y).map_err(|e| format!("`fontinfo`: {e}"))?;
            Ok(Some((base, Some(info))))
        }
        (Some(base), None) => Ok(Some((base, None))),
        (None, _) => Ok(None),
    }
}

/// The set in force for glyph `name`: its override set, else the Private DICT's.
fn dict_for<'s>(sets: &'s FontDictSets, name: &str) -> Option<&'s FdDict> {
    let (base, info) = sets.as_ref()?;
    Some(info.as_ref().and_then(|i| i.dict_for(name)).unwrap_or(base))
}

/// `options` with the counter glyphs the override sets list.
fn with_counters(options: &Options, sets: &[FontDictSets]) -> Options {
    let mut out = options.clone();
    for info in sets.iter().flatten().filter_map(|(_, info)| info.as_ref()) {
        info.add_counter_glyphs(&mut out);
    }
    out
}

/// Appends the warnings of `notes` that `warnings` does not hold yet.
fn push_unique(warnings: &mut Vec<String>, notes: Vec<String>) {
    for n in notes {
        if !warnings.contains(&n) {
            warnings.push(n);
        }
    }
}

fn hint_cff(
    run: &Run<'_, '_>,
    font: &SfntFont,
    setup: &patch::CffHintSetup,
    warnings: &mut Vec<String>,
    near: &mut Vec<Value>,
) -> Result<CffAutohint> {
    let mut sets: Vec<FontDictSets> = Vec::with_capacity(setup.privates.len());
    for (fd, private) in setup.privates.iter().enumerate() {
        let name = if setup.privates.len() > 1 { format!("Font DICT {fd}") } else { "Private DICT".to_string() };
        let base = autohint_dict(private, setup.em, &name, warnings);
        sets.push(with_overrides(base, run.fontinfo, &setup.names, setup.y_range).map_err(|e| run.p.bad(e))?);
    }
    let options = with_counters(run.options, &sets);
    patch::autohint_cff(font, setup, run.cff, run.select, &mut |g| {
        if crate::work::cancelled() {
            return Err("cancelled".to_string());
        }
        let Some(dict) = sets.get(g.fd).and_then(|s| dict_for(s, g.name)) else {
            return Err("the alignment zones and standard stems of its Private DICT cannot be used".to_string());
        };
        let mut found = Vec::new();
        let mut info = Vec::new();
        let hints = autohinted_reporting(g.name, g.path, dict, &options, &mut found, &mut info);
        note_near_misses(near, g.name, None, &info);
        // A failure leaves the glyph as it was; the other notes (overlaps that could not be
        // removed) go with the run's warnings.
        if let Some(why) = found.iter().find(|w| w.ends_with(EXPORT_TAIL)) {
            return Err(why.replace(EXPORT_TAIL, ""));
        }
        warnings.extend(found);
        Ok(hints.map(|h| CffHinting { hints: h.hints, path: h.path }))
    })
    .map_err(tables_err)
}

/// Hints the masters of each glyph of a `CFF2` table together. The sets of each Font DICT at the
/// masters of each region list are made once, when a glyph first needs them.
fn hint_cff2(
    run: &Run<'_, '_>,
    font: &SfntFont,
    setup: &patch::Cff2HintSetup,
    warnings: &mut Vec<String>,
    near: &mut Vec<Value>,
) -> Result<CffAutohint> {
    let several = setup.privates.len() > 1;
    let dict_name = |fd: usize| if several { format!("Font DICT {fd}") } else { "Private DICT".to_string() };
    // Override sets that cannot be read are refused before anything is hinted.
    let mut defaults: Vec<FontDictSets> = Vec::with_capacity(setup.privates.len());
    for (fd, private) in setup.privates.iter().enumerate() {
        let base = autohint_dict(private, setup.em, &dict_name(fd), warnings);
        defaults.push(with_overrides(base, run.fontinfo, &setup.names, setup.y_range).map_err(|e| run.p.bad(e))?);
    }
    let options = with_counters(run.options, &defaults);
    let mut notes: Vec<String> = Vec::new();
    let mut cache: HashMap<(usize, u16), Vec<FontDictSets>> = HashMap::new();
    let r = patch::autohint_cff2(font, setup, run.cff, run.select, &mut |g| {
        if crate::work::cancelled() {
            return Err("cancelled".to_string());
        }
        if let Entry::Vacant(slot) = cache.entry((g.fd, g.vsindex)) {
            let mut list = Vec::with_capacity(g.privates.len());
            for (m, private) in g.privates.iter().enumerate() {
                // The default location's warnings were given above.
                let mut dict_notes = Vec::new();
                let name = format!("{} at master {m}", dict_name(g.fd));
                let base = autohint_dict(private, setup.em, &name, &mut dict_notes);
                if m > 0 {
                    notes.append(&mut dict_notes);
                }
                list.push(with_overrides(base, run.fontinfo, &setup.names, setup.y_range)?);
            }
            slot.insert(list);
        }
        let sets = cache.get(&(g.fd, g.vsindex)).map_or(&[][..], Vec::as_slice);
        let dicts: Vec<&FdDict> = sets
            .iter()
            .map(|s| dict_for(s, g.name))
            .collect::<Option<Vec<_>>>()
            .ok_or("the alignment zones and standard stems of its Private DICT at one of its masters cannot be used")?;
        let mut info = Vec::new();
        let hinted = autohint_masters(g.name, g.paths, &dicts, &options, &mut notes, &mut info).map_err(|e| e.replace(EXPORT_TAIL, ""));
        note_near_misses(near, g.name, None, &info);
        hinted
    })
    .map_err(tables_err)?;
    push_unique(warnings, notes);
    Ok(r)
}
