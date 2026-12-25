//! PostScript autohinting of several font sources against a reference font
//! (`autohint.ps.referenceFont`, otfautohint's `-r` and `-b`).
//!
//! Row: `autohint.ps.referenceFont`.
//!
//! As in otfautohint (AFDKO 5.0.1 `autohint.py`, `hintFiles`; Apache-2.0, Copyright 2014, 2016,
//! 2021 Adobe; see `NOTICE`), the reference is the main master and each input another master of
//! one design: the glyphs of the reference are matched by name to those of each input, hinted
//! together so that every font gets the same stems in the same order, and each font is written
//! with its own hints. The glyph list is the reference's. An input may lack glyphs (a sparse
//! master); a glyph an input has and the reference lacks is not hinted. A glyph whose outlines
//! do not match across the fonts is hinted in none and listed under `skipped`.
//!
//! Each font is read as a source and hinted on its default master. Every font is read and hinted
//! before the first is written, and the outputs are checked first, so a refusal writes nothing.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use glyphcraft_autohint::fontinfo::{self, FontInfo};
use glyphcraft_autohint::{FdDict, HintInput, MAX_MASTERS, MAX_SEGMENTS, Options, hint_masters};
use glyphcraft_compile::cff_hints::{PathOp, master_autohint_dict};
use glyphcraft_geom::BezPath;
use glyphcraft_hinting::ps::{has_ps_hints, set_ps_hints};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::autohint::{Hinted, MasterDicts, Outcome as Hints, glyph_dict, hinted_outline, layer_hints, note_near_misses, overlap_free, store};
use super::autohint_marks::{hinted_on_layer, marks, unmarked_warning};
use super::file_io;
use super::*;
use crate::EngineError;
use crate::io::SaveFormat;
use crate::params::Params;

/// Inserted between a font's name and its extension when no output is named.
const SUFFIX: &str = ".autohinted";
/// Most glyph layers one run hints (glyphs times fonts).
const MAX_LAYERS_PER_RUN: usize = 1 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "autohint.ps.referenceFont",
            "Autohint PostScript Against a Reference Font",
            [],
            None,
            "{reference: path, fonts: [path], referenceOutput?: path, outputs?: [path] (one per font), outputDir?: path, inPlace?: bool, noClobber?: bool, glyphs?: [names] (default: every exporting glyph of the reference), excludeGlyphs?: [names], hintAll?: bool (also glyphs whose layer already has PostScript hints, which are replaced; default false: such a glyph is left as it is in every font, as is one whose hints on writeLayer were made for its outline in every font), flex?: bool (default true), hintSubstitution?: bool (default true), maxSegments?: number (default and at most 100), allowChanges?: bool, keepConflicts?: bool, decimal?: bool, overlap?: \"auto\"|\"all\"|\"none\" (default auto: hinted on the outline with overlaps removed), overlapGlyphs?: [names], looseOverlapMapping?: bool, fontinfo?: text (override sets read against the reference), dryRun?: bool, layer?: string (the UFO layer every font is read from: a layer name, default or processed), writeLayer?: string (a UFO layer name, or processed: write the hints on that layer of each UFO and leave its default layer as it is), verbose?: bool (also return the near misses: stems a unit or two off a standard stem width, edges just outside an alignment zone, counters almost equal, curve pairs that almost take flex; each glyph's are listed with the first file that has it)} hint the source fonts compatibly with a reference source: the reference is the main master and each font another master of one design, matched by glyph name, hinted together on their default masters, and each written with its own hints (default outputs: FONT.autohinted.EXT; the reference is written to referenceOutput, else beside itself the same way; inPlace replaces every file). A font may lack glyphs of the reference. A glyph whose outlines do not match in every font that has it is hinted in none, and listed under skipped with the reason. Nothing is written when a path is refused or a file cannot be read → {written, files: [{role: \"reference\"|\"font\", input, output, hinted: [{glyph, horizontal, vertical}], skipped: [{glyph, reason}], nearMisses?: [{glyph, message}] (with verbose)}], warnings}",
            always,
            run
        )
        .files(const { &[FileParam::read("reference"), FileParam::read("fonts"), FileParam::write("referenceOutput"), FileParam::write("outputs"), FileParam::write("outputDir")] })
        .writes_files(),
    ]
}

/// One font of the run: its document in a session of its own.
struct Member {
    role: &'static str,
    input: PathBuf,
    output: PathBuf,
    session: Session,
    master: String,
}

fn run(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("autohint.ps.referenceFont", v)?;
    let reference = PathBuf::from(p.str("reference")?);
    let fonts: Vec<PathBuf> = p.strings("fonts")?.into_iter().map(PathBuf::from).collect();
    if fonts.is_empty() {
        return Err(p.bad("`fonts` needs at least one font to hint against the reference"));
    }
    if fonts.len() >= MAX_MASTERS {
        return Err(p.bad(format!("`fonts`: at most {} fonts are hinted with one reference", MAX_MASTERS - 1)));
    }
    let dry_run = p.bool_or("dryRun", false)?;
    let verbose = p.bool_or("verbose", false)?;
    let outputs = output_paths(&p, &reference, &fonts)?;

    let mut members = Vec::with_capacity(outputs.len());
    let read_layer = p.opt_str("layer")?;
    let write_layer = p.opt_str("writeLayer")?;
    for (i, (input, output)) in std::iter::once(&reference).chain(&fonts).zip(outputs).enumerate() {
        members.push(open_member(if i == 0 { "reference" } else { "font" }, input, output, read_layer)?);
    }
    for member in &members {
        check_output(&p, member, write_layer, dry_run)?;
    }

    let mut warnings: Vec<String> = Vec::new();
    let mut hints: Vec<Hints> = members.iter().map(|_| Hints::default()).collect();
    hint_together(&p, &members, &mut hints, &mut warnings)?;
    crate::work::check()?;

    let mut files = Vec::with_capacity(members.len());
    for (member, found) in members.iter_mut().zip(hints) {
        let Hints { hinted, skipped, warnings: more, unmarked, near_misses, .. } = found;
        warnings.extend(more.into_iter().chain(unmarked_warning(&unmarked)).map(|w| format!("{}: {w}", member.input.display())));
        let list: Vec<Value> = hinted.iter().map(|h| json!({"glyph": h.glyph, "horizontal": h.counts.0, "vertical": h.counts.1})).collect();
        let reasons: Vec<Value> = skipped
            .iter()
            .map(|s| json!({"glyph": s.get("glyph").cloned().unwrap_or(Value::Null), "reason": s.get("reason").cloned().unwrap_or(Value::Null)}))
            .collect();
        if !dry_run {
            store(&mut member.session, "Autohint PostScript", Hints { hinted, skipped, ..Hints::default() })?;
        }
        let mut file = json!({"role": member.role, "input": member.input, "output": member.output, "hinted": list, "skipped": reasons});
        if let (true, Some(o)) = (verbose, file.as_object_mut()) {
            o.insert("nearMisses".into(), Value::Array(near_misses));
        }
        files.push(file);
    }
    if !dry_run {
        for member in &mut members {
            write_member(member, write_layer)?;
        }
    }
    Ok(json!({"written": !dry_run, "files": files, "warnings": warnings}))
}

/// The output of the reference, then of each font, checked together: no two alike, none the
/// input of another, and with `noClobber` none that exists.
fn output_paths(p: &Params<'_>, reference: &Path, fonts: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let in_place = p.bool_or("inPlace", false)?;
    let output_dir = p.opt_str("outputDir")?.map(PathBuf::from);
    let named = p.opt_strings("outputs")?;
    let reference_out = p.opt_str("referenceOutput")?.map(PathBuf::from);
    if in_place && (named.is_some() || reference_out.is_some() || output_dir.is_some()) {
        return Err(p.bad("`inPlace` cannot be combined with `outputs`, `referenceOutput` or `outputDir`"));
    }
    if named.is_some() && output_dir.is_some() {
        return Err(p.bad("give `outputs` or `outputDir`, not both"));
    }
    if let Some(n) = &named
        && n.len() != fonts.len()
    {
        return Err(p.bad(format!(
            "{} {fonts} and {} {outputs}: give one output per font",
            fonts.len(),
            n.len(),
            fonts = glyphcraft_model::noun(fonts.len(), "font", "fonts"),
            outputs = glyphcraft_model::noun(n.len(), "output", "outputs")
        )));
    }
    let no_clobber = p.bool_or("noClobber", false)?;
    let derive = |input: &Path, named: Option<PathBuf>| -> Result<PathBuf> {
        let req = file_io::OutputRequest { output: named, output_dir: output_dir.clone(), in_place, no_clobber };
        file_io::output_path(input, &req, SUFFIX, None)
    };
    let mut out = vec![derive(reference, reference_out)?];
    for (i, font) in fonts.iter().enumerate() {
        out.push(derive(font, named.as_ref().and_then(|n| n.get(i)).map(PathBuf::from))?);
    }
    let inputs: Vec<PathBuf> = std::iter::once(reference).chain(fonts.iter().map(PathBuf::as_path)).map(file_io::resolved).collect();
    let mut seen = HashSet::new();
    if let Some(again) = inputs.iter().find(|i| !seen.insert((*i).clone())) {
        return Err(p.bad(if again == &file_io::resolved(reference) {
            "the reference cannot also be one of `fonts`".to_string()
        } else {
            format!("{} is given twice", again.display())
        }));
    }
    let mut taken = HashSet::new();
    for (i, o) in out.iter().enumerate() {
        let resolved = file_io::resolved(o);
        if !taken.insert(resolved.clone()) {
            return Err(p.bad(format!("{} is the output of two fonts", o.display())));
        }
        if let Some(j) = inputs.iter().position(|x| *x == resolved).filter(|j| *j != i) {
            return Err(p.bad(format!(
                "the output {} is the input {}",
                o.display(),
                inputs.get(j).map_or_else(String::new, |x| x.display().to_string())
            )));
        }
        if no_clobber && !in_place && glyphcraft_format::output::exists(o) {
            return Err(p.bad(format!("{} exists and `noClobber` is set", o.display())));
        }
    }
    Ok(out)
}

fn open_member(role: &'static str, input: &Path, output: PathBuf, layer: Option<&str>) -> Result<Member> {
    let mut session = Session::new();
    let mut params = serde_json::Map::new();
    params.insert("path".into(), json!(input));
    params.insert("keepGlyphNames".into(), json!(true));
    if let Some(layer) = layer {
        params.insert("layer".into(), json!(layer));
    }
    let opened = session.execute("file.open", &Value::Object(params))?;
    if opened.get("viewOnly").and_then(Value::as_bool) == Some(true) {
        return Err(EngineError::Unsupported(format!(
            "{} is a compiled font: hint its source, or hint a compiled font on its own with autohint.ps.runFont",
            input.display()
        )));
    }
    let master = session.font()?.default_master()?.id.clone();
    Ok(Member { role, input: input.to_path_buf(), output, session, master })
}

/// Whether `member` is saved over its own file.
fn over_input(member: &Member) -> bool {
    file_io::resolved(&member.output) == file_io::resolved(&member.input)
}

/// Refuses an output that saving would refuse, so that no file is written when a later one cannot
/// be: a place outside the write root, a name whose extension is no source format, and a
/// `writeLayer` for a file that is not a UFO.
fn check_output(p: &Params<'_>, member: &Member, write_layer: Option<&str>, dry_run: bool) -> Result<()> {
    let output = member.output.display();
    let format = if over_input(member) { SaveFormat::of_source(member.session.doc()?.file_format()) } else { SaveFormat::of_path(&member.output) }
        .ok_or_else(|| p.bad(format!("the output {output} does not end in .glyphcraft, .glyphs, .glyphspackage, .ufo, .ufoz or .designspace")))?;
    if write_layer.is_some() && !format.is_ufo() {
        return Err(p.bad(format!("`writeLayer` applies to UFO, UFOZ and designspace files, and {output} is none")));
    }
    if dry_run { Ok(()) } else { file_io::check_write(&member.output) }
}

/// Hints every glyph of the reference, in every font that has it, together.
fn hint_together(p: &Params<'_>, members: &[Member], found: &mut [Hints], warnings: &mut Vec<String>) -> Result<()> {
    let fonts: Vec<&Font> = members.iter().map(|m| m.session.font()).collect::<Result<_>>()?;
    let Some(main) = fonts.first() else { return Ok(()) };
    let excluded: HashSet<String> = p.opt_strings("excludeGlyphs")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    let named = p.opt_glyphs("glyphs", main)?;
    let explicit = named.is_some();
    let glyphs: Vec<String> = named
        .unwrap_or_else(|| main.glyphs.iter().filter(|g| g.export).map(|g| g.name.clone()).collect())
        .into_iter()
        .filter(|g| !excluded.contains(g))
        .collect();
    if glyphs.len().saturating_mul(fonts.len()) > MAX_LAYERS_PER_RUN {
        return Err(p.bad(format!(
            "{} {glyphs} in {} {fonts}: one run hints at most {MAX_LAYERS_PER_RUN} layers",
            glyphs.len(),
            fonts.len(),
            glyphs = glyphcraft_model::noun(glyphs.len(), "glyph", "glyphs"),
            fonts = glyphcraft_model::noun(fonts.len(), "font", "fonts")
        )));
    }
    let max_segments = p.opt_int("maxSegments", 1, MAX_SEGMENTS as i64)?.map_or(MAX_SEGMENTS, |n| usize::try_from(n).unwrap_or(MAX_SEGMENTS));
    let overlap_forcing = match p.opt_str("overlap")? {
        None | Some("auto") => None,
        Some("all") => Some(true),
        Some("none") => Some(false),
        Some(other) => return Err(p.bad(format!("`overlap` is \"auto\", \"all\" or \"none\", not `{other}`"))),
    };
    let overlap_list: BTreeSet<String> = p.opt_strings("overlapGlyphs")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    let mut options = Options {
        no_flex: !p.bool_or("flex", true)?,
        no_hint_sub: !p.bool_or("hintSubstitution", true)?,
        max_segments,
        explicit_glyphs: explicit,
        allow_changes: p.bool_or("allowChanges", false)?,
        remove_conflicts: !p.bool_or("keepConflicts", false)?,
        round_coords: !p.bool_or("decimal", false)?,
        overlap_forcing,
        overlap_list,
        loose_overlap_mapping: p.bool_or("looseOverlapMapping", false)?,
        ..Options::default()
    };
    let hint_all = p.bool_or("hintAll", false)?;
    let write_layer = p.opt_str("writeLayer")?.map(super::file::ufo_layer_name).filter(|n| *n != "default" && !hint_all);
    let names: Vec<String> = main.glyphs.iter().map(|g| g.name.clone()).collect();
    let upm = f64::from(main.units_per_em);

    // Each font's zones and stems, the override sets read against the reference's glyph order.
    let mut dicts: Vec<MasterDicts> = Vec::with_capacity(fonts.len());
    for (member, font) in members.iter().zip(&fonts) {
        let base = master_autohint_dict(font, &member.master, warnings)
            .map_err(|e| p.bad(format!("{}: {e}", member.input.display())))?
            .ok_or_else(|| p.bad(format!("{}: the alignment zones and standard stems cannot be used", member.input.display())))?;
        let info: Option<FontInfo> = match p.opt_str("fontinfo")? {
            Some(text) => Some(fontinfo::parse(text, &base, &names, 2.0 * upm, -upm).map_err(|e| p.bad(format!("`fontinfo`: {e}")))?),
            None => None,
        };
        if let Some(info) = &info {
            info.add_counter_glyphs(&mut options);
        }
        dicts.push((base, info));
    }

    for name in &glyphs {
        crate::work::check()?;
        if main.glyph(name).is_none() {
            return Err(p.bad(format!("the reference has no glyph `{name}`")));
        }
        // The fonts are hinted together, so a glyph locked in one of them keeps its hints in all of them.
        let locked_in = members
            .iter()
            .zip(&fonts)
            .find(|(member, font)| font.glyph(name).is_some_and(|g| g.info.locked && g.layer(&member.master).is_some()))
            .map(|(member, _)| member.input.display());
        if let Some(input) = locked_in {
            let reason = format!("the glyph is locked in {input}");
            for (k, slot) in found.iter_mut().enumerate() {
                if font_has(&fonts, k, name) {
                    slot.skipped.push(json!({"glyph": name, "reason": reason}));
                }
            }
            continue;
        }
        if let Some(on) = write_layer {
            let mut have = members.iter().zip(&fonts).filter_map(|(member, font)| {
                let glyph = font.glyph(name)?;
                Some((glyph, glyph.layer(&member.master)?))
            });
            if have.all(|(glyph, layer)| !has_ps_hints(layer) && hinted_on_layer(glyph, layer, on)) {
                let reason = format!("the layer `{on}` already has PostScript hints for this outline");
                for (k, slot) in found.iter_mut().enumerate() {
                    if font_has(&fonts, k, name) {
                        slot.skipped.push(json!({"glyph": name, "reason": reason}));
                    }
                }
                continue;
            }
        }
        // The fonts that draw the glyph, with their charstring paths and drawing steps.
        let mut layers: Vec<(usize, &FdDict, Vec<BezPath>, Vec<PathOp>)> = Vec::new();
        for (i, ((member, font), dict)) in members.iter().zip(&fonts).zip(&dicts).enumerate() {
            let Some(glyph) = font.glyph(name) else { continue };
            let Some(layer) = glyph.layer(&member.master) else { continue };
            if !hint_all && has_ps_hints(layer) {
                let reason = format!("{} already has PostScript hints: give hintAll to replace them", member.input.display());
                for (k, slot) in found.iter_mut().enumerate() {
                    if font_has(&fonts, k, name) {
                        slot.skipped.push(json!({"glyph": name, "reason": reason}));
                    }
                }
                layers.clear();
                break;
            }
            match font.outline_of(glyph, &member.master) {
                Ok(outline) => {
                    // Each font by itself: one may be drawn as TrueType draws and another not.
                    let (drawn, path) = hinted_outline(font, &outline, &mut None);
                    layers.push((i, glyph_dict(dict, name), drawn, path));
                }
                Err(e) => {
                    if let Some(slot) = found.get_mut(i) {
                        slot.skipped.push(json!({"glyph": name, "reason": e.to_string()}));
                    }
                }
            }
        }
        if layers.is_empty() {
            continue;
        }
        let wanted = options.overlap_forcing.unwrap_or_else(|| options.overlap_list.contains(name.as_str()) || layers.len() > 1);
        let free: Vec<Option<Vec<BezPath>>> = layers
            .iter()
            .map(|(i, _, contours, _)| {
                let master = members.get(*i).map_or("", |m| m.master.as_str());
                if wanted { overlap_free(name, master, contours, warnings) } else { None }
            })
            .collect();
        let inputs: Vec<HintInput> = layers
            .iter()
            .zip(&free)
            .map(|((_, dict, contours, _), free)| HintInput { name, contours, without_overlap: free.as_deref(), dict, options: &options })
            .collect();
        match hint_masters(&inputs) {
            Ok(list) => {
                for (k, ((i, _, _, path), h)) in layers.iter().zip(list).enumerate() {
                    let (Some(member), Some(font), Some(slot)) = (members.get(*i), fonts.get(*i), found.get_mut(*i)) else { continue };
                    let Some(layer) = font.glyph(name).and_then(|g| g.layer(&member.master)) else { continue };
                    // The fonts are hinted together and share one report list: it goes with the
                    // first font that has the glyph, the reference when it does.
                    if k == 0 {
                        note_near_misses(&mut slot.near_misses, name, None, &h.info);
                    }
                    if h.is_empty() {
                        slot.skipped.push(json!({"glyph": name, "reason": "the autohinter found no stems"}));
                        continue;
                    }
                    slot.warnings.extend(h.warnings.iter().map(|w| format!("glyph `{name}`: {w}")));
                    let stems = layer_hints(layer, &h);
                    if let Err(e) = set_ps_hints(&mut layer.clone(), &stems) {
                        slot.skipped.push(json!({"glyph": name, "reason": e.to_string()}));
                        continue;
                    }
                    let marks = marks(font, name, layer, path, &h, &options, &mut slot.unmarked);
                    slot.hinted.push(Hinted {
                        glyph: name.clone(),
                        master: member.master.clone(),
                        layer: None,
                        hints: stems,
                        marks,
                        counts: (h.h.len(), h.v.len()),
                    });
                }
            }
            Err(e) => {
                for (i, _, _, _) in &layers {
                    if let Some(slot) = found.get_mut(*i) {
                        slot.skipped.push(json!({"glyph": name, "reason": format!("not hinted in any font: {e}")}));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Whether font `i` has a layer of glyph `name` on its default master.
fn font_has(fonts: &[&Font], i: usize, name: &str) -> bool {
    fonts.get(i).is_some_and(|f| f.glyph(name).is_some())
}

/// Saves a member's document to its output: over its own file when that is where it came from.
fn write_member(member: &mut Member, layer: Option<&str>) -> Result<()> {
    if let Some(dir) = member.output.parent().filter(|d| !d.as_os_str().is_empty() && !d.exists()) {
        file_io::check_write(dir)?;
        glyphcraft_format::output::create_dir_all(dir).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", dir.display())))?;
    }
    file_io::check_write(&member.output)?;
    let same = over_input(member);
    let mut params = serde_json::Map::new();
    if let Some(layer) = layer {
        params.insert("layer".into(), json!(layer));
    }
    if same {
        member.session.execute("file.save", &Value::Object(params))?;
    } else {
        params.insert("path".into(), json!(member.output));
        params.insert("force".into(), json!("path"));
        member.session.execute("file.saveAs", &Value::Object(params))?;
    }
    Ok(())
}
