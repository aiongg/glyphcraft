//! Whole-font outline commands on sources and compiled fonts (M12.28, M12.29; `glyphcraft_tables::outlines`, `glyphcraft_tables::curves`). On a source each runs the document command on every glyph (one implementation per action).
//!
//! Each package fills its own function below, so packages that share this module do not edit
//! the same lines.

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
#[path = "outlines_file_curves_tests.rs"]
mod curve_tests;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
#[path = "outlines_file_tests.rs"]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glyphcraft_tables::outlines::{self, OutlineAction, OutlineOptions, OutlineReport, Winding};
use serde_json::{Value, json};

use super::collection::resolved;
use super::common::{COMPONENT_LOCKED, components_by_lock, locked_component, skip_locked};
use super::file_io::{self, InputKind, OutputRequest};
use super::glyph_selector::{Lists, Roster, Rules};
use super::stamp::Stamp;
use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// Most inputs one `outlines.decompose` call takes.
const MAX_INPUTS: usize = 100_000;

/// The commands of this module, in package order.
pub fn specs() -> Vec<CommandSpec> {
    let mut v = repair_specs();
    v.extend(curve_specs());
    v
}

/// `outlines.removeOverlaps`, `.correctDirection`, `.addExtremes`, `.roundCoordinates`, `.decompose` (M12.28).
fn repair_specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "outlines.removeOverlaps",
            "Remove Overlaps (Whole Font)",
            [],
            None,
            "{input: path, face?: int, glyphs?: selector, excludeGlyphs?: selector, keepHinting?: bool = false, ignoreErrors?: bool = false, keepUnusedSubroutines?: bool = false, minArea?: number = 25, keepContourOrder?: bool = true, layer?: string (UFO sources), timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool}. Merges overlapping contours of every selected glyph and writes the result; the input is never changed. With keepContourOrder a changed glyph keeps the order and start points of its contours as path.removeOverlap does, and a glyph whose contours then equal the drawn ones is left alone. A TrueType font: composites whose components overlap are decomposed first, a changed glyph loses its instructions, and without keepHinting every processed glyph does. A CFF or static CFF2 font: a changed glyph loses its hints, the others keep theirs, and subroutines no glyph calls any more are removed unless keepUnusedSubroutines. Other tables are copied. A source: path.removeOverlapForAllMasters on the glyphs; `minArea` is refused. In a source a locked glyph stays as it is and is listed in `skipped`, for every command of this kind → {input, output, kind, changed: [names], skipped?: [{glyph, reason}] (a source), failed: [{glyph, reason}]}",
            always,
            remove_overlaps
        ).files(const { &[FileParam::read("input"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
        cmd!(
            query "outlines.correctDirection",
            "Correct Contour Direction (Whole Font)",
            [],
            None,
            "{input: path, face?: int, glyphs?: selector, excludeGlyphs?: selector, flavour?: \"postscript\" | \"truetype\" | \"reverse\" (default the input's convention: truetype for a TrueType font, postscript for a CFF font or a source), layer?: string (UFO sources), ignoreErrors?: bool, timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool}. path.correctPathDirection on every selected glyph, the TrueType convention reversing the result; reverse only reverses every contour; in a CFF font a changed glyph loses its hints → {input, output, kind, changed, skipped?, failed}",
            always,
            correct_direction
        ).files(const { &[FileParam::read("input"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
        cmd!(
            query "outlines.addExtremes",
            "Add Extremes (Whole Font)",
            [],
            None,
            "{input: path, face?: int, glyphs?: selector, excludeGlyphs?: selector, minSegment?: units (skip an extreme closer than this to a point; 0: add every extreme; absent: the rule of path.addExtremes), layer?: string (UFO sources: the layer read, a name, default or processed), ignoreErrors?: bool, timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool}. path.addExtremes on every selected glyph; in a CFF font a changed glyph loses its hints → {input, output, kind, changed, skipped?, failed, pointsAdded: {glyph: count}}",
            always,
            add_extremes
        ).files(const { &[FileParam::read("input"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
        cmd!(
            query "outlines.roundCoordinates",
            "Round Coordinates (Whole Font)",
            [],
            None,
            "{input: path, face?: int, glyphs?: selector, excludeGlyphs?: selector, grid?: units (default 1, at most 1000), tolerance?: units (round only values this close to the grid), layer?: string (UFO sources), ignoreErrors?: bool, timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool}. A TrueType font: point coordinates, component offsets and advance widths to the grid. A CFF font: point coordinates; widths stay. A source: path.roundCoordinatesForAllMasters with the grid; with tolerance, the near values of every layer (points, offsets, anchors) → {input, output, kind, changed, skipped?, failed, valuesChanged}",
            always,
            round_coordinates
        ).files(const { &[FileParam::read("input"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
        cmd!(
            query "outlines.decompose",
            "Decompose Components (Whole Font)",
            [],
            None,
            "{inputs: [path] | input: path, face?: int, glyphs?: selector, excludeGlyphs?: selector, nestedOnly?: bool, transformedOnly?: bool, layer?: string (UFO sources), ignoreErrors?: bool, timestamp?: \"keep\"|\"now\"|int, output?: path (one input), outputDir?: path, inPlace?: bool, noClobber?: bool}. A TrueType font: every selected composite becomes contours without instructions; nestedOnly flattens components of components instead; transformedOnly decomposes only glyphs with a scaled, rotated or slanted component. A source: glyph.decomposeGlyphForAllMasters, with transformedOnly on the glyphs with a scaled, rotated or slanted component; nestedOnly: component.decompose on the components that are composites themselves. In a source a locked component stays as it is and is listed in `skipped` with its layer and its index in the result. A folder that is not a source stands for the TrueType fonts in it → {results: [{input, output, kind, changed, skipped?: [{glyph, layer?, component?: index, reason}], failed}]}",
            always,
            decompose
        ).files(const { &[FileParam::read("input"), FileParam::read("inputs"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
    ]
}

/// `outlines.convertCurves`, `outlines.componentize` (M12.29).
fn curve_specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "outlines.convertCurves",
            "Convert Curve Type",
            [],
            None,
            "{inputs: [path] | input: path, to: \"quadratic\" | \"cubic\", layer?: string (the layer read of a UFO source), maxError?: em fraction (default 0.001, above 0 and at most 1), mixed?: bool (quadratic: keep a cubic curve that one quadratic curve cannot replace), allCubic?: bool (cubic: every curve, not only where it saves points), interpolatable?: bool (several `inputs` are single-master sources taken as the masters of one design, converted together and each written on its own; a glyph whose masters do not have the same contours and nodes fails the call. The masters of one source convert together without it too, and there such a glyph is converted master by master), keepDirection?: bool (quadratic, sources: do not reverse the contours), face?: int, glyphs?: selector, excludeGlyphs?: selector, ignoreErrors?: bool, timestamp?: \"keep\"|\"now\"|int, output?: path (one input), outputDir?: path, inPlace?: bool, noClobber?: bool}. A TrueType font: runs of quadratic curves become cubic curves within the error where that saves points, written as cubic glyf points (glyphDataFormat 1), or cubic glyf curves become quadratic splines; changed glyphs lose their instructions; composites and other tables stay. A source: path.convertToQuadratic (masters together, new points not rounded) then path.reverseContoursForAllMasters, or path.convertToCubic; a locked glyph stays as it is and is listed in `skipped`, in every input when it is locked in one of several that are converted together. With ignoreErrors glyphs that cannot be done stay as they are, in `failed`. A UFO converted whole says so in its lib, as cu2qu writes it, and is only copied the next time (`alreadyConverted`). Without output the result goes beside the input, named with .quadratic or .cubic before the extension → {results: [{input, output, kind, changed: [names], skipped?: [{glyph, reason}] (a source), failed: [{glyph, reason}], segments, maxError: units, alreadyConverted?: true}]}",
            always,
            convert_curves
        ).files(const { &[FileParam::read("input"), FileParam::read("inputs"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
        cmd!(
            query "outlines.componentize",
            "Componentize Glyphs",
            [],
            None,
            "{font: path, reference?: path (a source; default the first .ufo in the font's folder), goadb?: path (source names to the font's names; default the source's production names, else a GlyphOrderAndAliasDB beside the source or up to 3 folders above; only its two name columns are read, and a line without two names or with a name given before is left out with a warning), detect?: bool (find glyphs made of other glyphs moved by whole units instead), allowTransforms?: bool (reference only: also scaled, rotated or flipped components), face?: int, glyphs?: selector, excludeGlyphs?: selector, timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool}. A TrueType font: each glyph the reference builds only from components (only shifted, unless allowTransforms) becomes that composite when the components give its contours; the first component supplies the metrics when the advances agree; the composite has no instructions. Without output the result goes beside the input, named with .components before the extension → {input, output, kind, changed: [names], skipped: [{glyph, reason}], reference?: path, warnings?: [text]}",
            always,
            componentize
        ).files(const { &[FileParam::read("font"), FileParam::read("reference"), FileParam::read("goadb"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
    ]
}

// ── M12.28 ──────────────────────────────────────────────────────────────────────────────────────

fn remove_overlaps(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("outlines.removeOverlaps", v)?;
    let mut o = common_options(&p, OutlineAction::RemoveOverlaps)?;
    o.keep_hinting = p.bool_or("keepHinting", false)?;
    o.keep_unused_subroutines = p.bool_or("keepUnusedSubroutines", false)?;
    o.keep_contour_order = p.bool_or("keepContourOrder", true)?;
    if let Some(area) = p.opt_f64("minArea")? {
        o.min_area = area;
    }
    let input = p.str("input")?;
    run_one(&p, Path::new(input), &o)
}

fn correct_direction(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("outlines.correctDirection", v)?;
    let mut o = common_options(&p, OutlineAction::CorrectDirection)?;
    o.winding = match p.opt_str("flavour")? {
        None => Winding::Auto,
        Some("postscript") => Winding::PostScript,
        Some("truetype") => Winding::TrueType,
        Some("reverse") => Winding::Reverse,
        Some(other) => return Err(p.bad(format!("unknown flavour `{other}`: give postscript, truetype or reverse"))),
    };
    let input = p.str("input")?;
    run_one(&p, Path::new(input), &o)
}

fn add_extremes(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("outlines.addExtremes", v)?;
    let mut o = common_options(&p, OutlineAction::AddExtremes)?;
    o.min_segment = p.opt_f64("minSegment")?;
    if o.min_segment.is_some_and(|n| !(n.is_finite() && n >= 0.0)) {
        return Err(p.bad("`minSegment` is a number of units, 0 or more"));
    }
    let input = p.str("input")?;
    run_one(&p, Path::new(input), &o)
}

fn round_coordinates(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("outlines.roundCoordinates", v)?;
    let mut o = common_options(&p, OutlineAction::Round)?;
    if let Some(grid) = p.opt_f64("grid")? {
        o.grid = grid;
    }
    o.tolerance = p.opt_f64("tolerance")?;
    let input = p.str("input")?;
    run_one(&p, Path::new(input), &o)
}

fn decompose(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("outlines.decompose", v)?;
    let mut o = common_options(&p, OutlineAction::Decompose)?;
    o.nested_only = p.bool_or("nestedOnly", false)?;
    o.transformed_only = p.bool_or("transformedOnly", false)?;
    let inputs: Vec<&str> = match (p.opt_strings("inputs")?, p.opt_str("input")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `inputs` or `input`, not both")),
        (Some(list), None) => list,
        (None, Some(one)) => vec![one],
        (None, None) => return Err(p.bad("`inputs` is required")),
    };
    if inputs.is_empty() || inputs.len() > MAX_INPUTS {
        return Err(p.bad(format!("give 1 to {MAX_INPUTS} inputs")));
    }
    let inputs = expand_folders(&p, &inputs)?;
    if inputs.len() > 1 && p.get("output").is_some() {
        return Err(p.bad("`output` names one file: give `outputDir` or `inPlace` for several inputs"));
    }
    // Every input is read and repaired before anything is written, so a failure leaves nothing.
    let mut done = Vec::with_capacity(inputs.len());
    for input in &inputs {
        done.push(prepare(&p, input, &o)?);
    }
    check_targets(&p, &inputs, &done)?;
    Ok(json!({ "results": write_all(done)? }))
}

/// The inputs, each folder that is not a source replaced by the TrueType fonts (`.ttf`) in it,
/// by name.
fn expand_folders(p: &Params, inputs: &[&str]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::with_capacity(inputs.len());
    for input in inputs {
        let path = PathBuf::from(input);
        if !path.is_dir() || is_source_folder(&path) {
            out.push(path);
        } else {
            out.extend(fonts_in(p, &path)?);
        }
        if out.len() > MAX_INPUTS {
            return Err(p.bad(format!("more than {MAX_INPUTS} inputs")));
        }
    }
    Ok(out)
}

fn is_source_folder(path: &Path) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case("ufo") || x.eq_ignore_ascii_case("glyphspackage"))
        || ["metainfo.plist", "fontinfo.plist"].iter().any(|f| path.join(f).is_file())
}

#[cfg(not(target_arch = "wasm32"))]
fn fonts_in(p: &Params, folder: &Path) -> Result<Vec<PathBuf>> {
    let entries = crate::file_access::read_dir(folder).map_err(|e| EngineError::Input(format!("cannot list {}: {e}", folder.display())))?;
    let mut fonts = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| EngineError::Input(format!("cannot list {}: {e}", folder.display())))?.path();
        if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("ttf")) && path.is_file() {
            if fonts.len() >= MAX_INPUTS {
                return Err(p.bad(format!("more than {MAX_INPUTS} fonts in {}", folder.display())));
            }
            fonts.push(path);
        }
    }
    if fonts.is_empty() {
        return Err(p.bad(format!("{} is not a source and holds no .ttf font", folder.display())));
    }
    fonts.sort();
    Ok(fonts)
}

#[cfg(target_arch = "wasm32")]
fn fonts_in(_: &Params, _: &Path) -> Result<Vec<PathBuf>> {
    Err(EngineError::Unsupported("reading and writing files by path in the browser".into()))
}

/// The options every action reads.
fn common_options(p: &Params, action: OutlineAction) -> Result<OutlineOptions> {
    if p.get("writeLayer").is_some() {
        return Err(EngineError::Unsupported("`writeLayer`: whole-font outline commands write the default layer".into()));
    }
    let mut o = OutlineOptions::new(action);
    o.ignore_errors = p.bool_or("ignoreErrors", false)?;
    Ok(o)
}

/// The names of the glyphs of `roster` that `glyphs` and `excludeGlyphs` pick, in glyph order;
/// `None` when neither names anything, for every glyph.
fn chosen(p: &Params, lists: &Lists<'_>, roster: &Roster) -> Result<Option<Vec<String>>> {
    Ok(lists.choose(p, roster, Rules::REFUSE, |_| false)?.map(|picked| roster.names_of(&picked.glyphs)))
}

/// The same for a source, every glyph named.
fn chosen_in_source(p: &Params, font: &glyphcraft_model::Font) -> Result<Vec<String>> {
    let lists = Lists::read(p)?.without_empty();
    let roster = Roster::of_source(font, &lists.all()).map_err(|e| p.bad(e))?;
    Ok(chosen(p, &lists, &roster)?.unwrap_or_else(|| font.glyphs.iter().map(|g| g.name.clone()).collect()))
}

/// The same for a compiled font, as the glyph lists of the font tools: names to work on, where an
/// empty list is every glyph, and names to leave out.
fn chosen_in_font(p: &Params, font: &glyphcraft_tables::SfntFont) -> Result<(Vec<String>, Vec<String>)> {
    let lists = Lists::read(p)?.without_empty();
    if lists.is_none() {
        return Ok((Vec::new(), Vec::new()));
    }
    let names = outlines::selection_names(font)?;
    let roster = Roster::of_sfnt(names.clone(), font, &lists.all())?;
    Ok(match chosen(p, &lists, &roster)? {
        None => (Vec::new(), Vec::new()),
        Some(picked) if picked.is_empty() => (Vec::new(), names),
        Some(picked) => (picked, Vec::new()),
    })
}

fn run_one(p: &Params, input: &Path, o: &OutlineOptions) -> Result<Value> {
    prepare(p, input, o)?.write()
}

/// A repaired input waiting to be written.
struct Done {
    input: PathBuf,
    output: PathBuf,
    request: OutputRequest,
    output_bytes: Option<Vec<u8>>,
    /// A source and the name of the format it is saved in.
    output_source: Option<(glyphcraft_model::Font, &'static str)>,
    /// What the reader of a source left out or replaced.
    read: Vec<String>,
    summary: Value,
}

impl Done {
    /// Refuses an output that may not be written.
    fn check(&self) -> Result<()> {
        if self.output_bytes.is_some() {
            file_io::check_output(&self.output, &self.request)?;
        }
        file_io::check_font_output(&self.output, &self.request)?;
        let designspace = self.output_source.as_ref().is_some_and(|(_, format)| *format == crate::io::SaveFormat::Designspace.name());
        if designspace && !self.request.in_place {
            file_io::refuse_shared_ufos(&self.input, &self.output)?;
        }
        Ok(())
    }

    fn write(self) -> Result<Value> {
        self.check()?;
        if let Some(bytes) = &self.output_bytes {
            file_io::write_output(&self.output, bytes, &self.request)?;
        }
        let mut summary = self.summary;
        if let Some((font, format)) = &self.output_source {
            let losses = save_source(font, &self.output, format)?;
            crate::io::report_source(&mut summary, self.read, losses);
        }
        if let Some(map) = summary.as_object_mut() {
            map.insert("input".into(), json!(self.input.display().to_string()));
            map.insert("output".into(), json!(self.output.display().to_string()));
        }
        Ok(summary)
    }
}

/// Writes every output, or none: all are checked before the first is written, and a write that
/// fails takes back those before it.
fn write_all(done: Vec<Done>) -> Result<Vec<Value>> {
    for d in &done {
        d.check()?;
    }
    file_io::write_together(|| done.into_iter().map(Done::write).collect())
}

fn prepare(p: &Params, input: &Path, o: &OutlineOptions) -> Result<Done> {
    let request = OutputRequest::from_params(p)?;
    let face = p.opt_int("face", 0, i64::from(u16::MAX))?.map(|f| f as u32);
    if crate::io::is_folder(input) {
        return prepare_source(p, input, o, request, face);
    }
    let read = file_io::read_input(input)?;
    match read.kind {
        InputKind::TrueType | InputKind::Cff | InputKind::Collection | InputKind::Woff | InputKind::Woff2 => {
            file_io::check_in_place(&read, &request)?;
            if p.get("layer").is_some() {
                return Err(p.bad(format!("`layer` applies to UFO sources; {} is a compiled font", input.display())));
            }
            let font = file_io::input_font(&read.bytes, face.unwrap_or(0))?;
            let (glyphs, exclude_glyphs) = chosen_in_font(p, &font)?;
            let mut report = outlines::repair_report(&font, &OutlineOptions { glyphs, exclude_glyphs, ..o.clone() })?;
            Stamp::from_params(p)?.apply(&font, &mut report.result.font);
            // A WOFF or WOFF2 input comes out as a plain font, unless it is written in place.
            let extension = file_io::plain_extension(read.kind, font.is_cff());
            let output = file_io::output_path(input, &request, "", extension)?;
            let bytes =
                file_io::in_container(&read, &request, glyphcraft_tables::write(&report.result.font, &glyphcraft_tables::WriteOptions::default())?)?;
            Ok(Done {
                input: input.to_path_buf(),
                output,
                request,
                output_bytes: Some(bytes),
                output_source: None,
                read: Vec::new(),
                summary: summary(read.kind.name(), &report),
            })
        }
        InputKind::Ttx => Err(EngineError::Unsupported("outline repairs on TTX files: compile the TTX first".into())),
        InputKind::Other => prepare_source(p, input, o, request, face),
    }
}

fn summary(kind: &str, r: &OutlineReport) -> Value {
    let failed: Vec<Value> = r.failed.iter().map(|f| json!({"glyph": f.glyph, "reason": f.reason})).collect();
    let mut out = json!({"kind": kind, "changed": r.result.changed, "failed": failed});
    if let Some(map) = out.as_object_mut() {
        if !r.points_added.is_empty() {
            map.insert("pointsAdded".into(), json!(r.points_added));
        }
        if r.values_changed > 0 {
            map.insert("valuesChanged".into(), json!(r.values_changed));
        }
    }
    out
}

/// Saves `font` and returns what the format cannot hold.
fn save_source(font: &glyphcraft_model::Font, path: &Path, format: &str) -> Result<Vec<Value>> {
    let format = crate::io::SaveFormat::parse(format).ok_or_else(|| EngineError::Internal(format!("unknown save format `{format}`")))?;
    crate::io::save(font, path, format).map(|saved| saved.losses)
}

/// Most units a rounding grid may have, as for compiled fonts.
const MAX_GRID: f64 = 1000.0;

/// A component that is scaled, rotated or slanted.
fn transformed(c: &glyphcraft_model::Component) -> bool {
    let [xx, yx, xy, yy, ..] = c.affine().as_coeffs();
    (xx - 1.0).abs() > 1e-9 || yx.abs() > 1e-9 || xy.abs() > 1e-9 || (yy - 1.0).abs() > 1e-9
}

/// `tolerance` on a source: points, component offsets and anchors of every layer that are within
/// it of the grid move onto it; the rest stay. Advance widths stay, as when every value rounds.
fn round_near(session: &mut Session, glyphs: &[String], o: &OutlineOptions) -> Result<()> {
    use glyphcraft_model::{Shape, Transform};
    let (grid, tolerance) = (o.grid, o.tolerance.unwrap_or(0.0));
    let r = |v: &mut f64| {
        let g = (*v / grid).round() * grid;
        if (*v - g).abs() <= tolerance {
            *v = g + 0.0;
        }
    };
    session.edit("Round Coordinates", |font| {
        for name in glyphs {
            let mut glyph = font.glyph_mut(name)?;
            for layer in &mut glyph.layers {
                for shape in &mut layer.shapes {
                    match shape {
                        Shape::Path(path) => {
                            for n in &mut path.nodes {
                                r(&mut n.x);
                                r(&mut n.y);
                            }
                        }
                        Shape::Component(c) => match &mut c.transform {
                            Transform::Decomposed { pos, .. } => {
                                r(&mut pos.0);
                                r(&mut pos.1);
                            }
                            Transform::Matrix([.., dx, dy]) => {
                                r(dx);
                                r(dy);
                            }
                        },
                        _ => {}
                    }
                }
                for a in &mut layer.anchors {
                    r(&mut a.x);
                    r(&mut a.y);
                }
            }
        }
        Ok(())
    })
}

/// `nestedOnly` on a source: on every master layer, a component whose own layer is made only of
/// components is replaced by them (`component.decompose`), until every composite refers to glyphs
/// that draw something of their own. A locked component stays and is listed in `skipped`.
fn flatten_nested(session: &mut Session, glyphs: &[String], skipped: &mut Vec<Value>, failed: &mut Vec<Value>) -> Result<()> {
    use glyphcraft_model::{Font, Shape};
    let composite = |font: &Font, name: &str, master: &str| {
        font.glyph(name)
            .and_then(|g| g.layer(master))
            .is_some_and(|l| !l.shapes.is_empty() && l.shapes.iter().all(|s| matches!(s, Shape::Component(_))))
    };
    let masters: Vec<String> = session.font()?.masters.iter().map(|m| m.id.clone()).collect();
    for name in glyphs {
        for master in &masters {
            let mut depth = 0;
            loop {
                let font = session.font()?;
                let Some(layer) = font.glyph(name).and_then(|g| g.layer(master)) else { break };
                let is_nested = |i: &usize| matches!(layer.shapes.get(*i), Some(Shape::Component(c)) if composite(font, &c.glyph, master));
                let (mut nested, mut held) = components_by_lock(layer);
                nested.retain(is_nested);
                if nested.is_empty() {
                    held.retain(is_nested);
                    skipped.extend(held.into_iter().map(|i| locked_component(name, master, i)));
                    break;
                }
                depth += 1;
                if depth > glyphcraft_model::MAX_COMPONENT_DEPTH {
                    failed.push(json!({"glyph": name, "reason": "components nest too deep, or a glyph uses itself"}));
                    break;
                }
                if let Err(e) = session.execute("component.decompose", &json!({"glyph": name, "layer": master, "components": nested})) {
                    failed.push(json!({"glyph": name, "reason": e.to_string()}));
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Whether an entry of `skipped` is a locked component left in place, which is no failure.
fn is_locked_component(entry: &Value) -> bool {
    entry.get("reason").and_then(Value::as_str) == Some(COMPONENT_LOCKED)
}

/// Adds a document command's `skipped` entries to `failed`, each once: two commands on the same
/// glyphs may leave out the same one. Locked components are not among them ([`is_locked_component`]).
fn add_skipped(failed: &mut Vec<Value>, result: &Value) {
    let Some(skipped) = result.get("skipped").and_then(Value::as_array) else { return };
    let mut seen: std::collections::HashSet<String> = failed.iter().map(Value::to_string).collect();
    for s in skipped.iter().filter(|s| !is_locked_component(s)) {
        let entry = json!({"glyph": s.get("glyph").cloned().unwrap_or(Value::Null), "reason": s.get("reason").cloned().unwrap_or(Value::Null)});
        if seen.insert(entry.to_string()) {
            failed.push(entry);
        }
    }
}

/// Refuses a source some of whose glyphs could not be done, unless `ignoreErrors` was given. Locked glyphs are not
/// among `failed`: they are left out before the commands run and listed under `skipped`, as locked components are.
fn refuse_failed(p: &Params, failed: &[Value], ignore: bool) -> Result<()> {
    if failed.is_empty() || ignore {
        return Ok(());
    }
    let first = failed.first().map(Value::to_string).unwrap_or_default();
    Err(p.bad(format!(
        "{} {glyphs} could not be done, the first {first}; pass ignoreErrors to write the rest",
        failed.len(),
        glyphs = glyphcraft_model::noun(failed.len(), "glyph", "glyphs")
    )))
}

/// A source: open it, run the document command on the glyphs in a session of its own, keep the
/// result for writing.
fn prepare_source(p: &Params, input: &Path, o: &OutlineOptions, request: OutputRequest, face: Option<u32>) -> Result<Done> {
    use crate::io::SaveFormat;
    Stamp::refuse(p, "a source")?;
    if p.get("minArea").is_some() {
        return Err(EngineError::Unsupported("`minArea` on a source".into()));
    }
    let mut read = Vec::new();
    let (mut font, file_format) = crate::io::open_with_format(input, face, &mut read)?;
    if file_format == glyphcraft_model::SourceFormat::Binary {
        return Err(EngineError::Unsupported("this kind of compiled font".into()));
    }
    if let Some(name) = p.opt_str("layer")? {
        font = super::file::with_layer(p, font, name, &mut Vec::new())?;
    }
    let output = file_io::output_path(input, &request, "", None)?;
    let format = SaveFormat::of_path(&output)
        .or_else(|| SaveFormat::of_source(file_format))
        .ok_or_else(|| EngineError::Io(format!("cannot tell which format to save {} in", output.display())))?;
    let mut glyphs = chosen_in_source(p, &font)?;
    let mut skipped = skip_locked(&font, &mut glyphs);
    let settings = font.info.settings.clone();
    let mut steps: Vec<(&str, Value)> = Vec::new();
    if o.action == OutlineAction::RemoveOverlaps && o.min_area != OutlineOptions::new(o.action).min_area {
        return Err(p.bad(format!("`minArea` applies to compiled fonts; {} is a source, whose merged contours all stay", input.display())));
    }
    if o.action == OutlineAction::Round && !(o.grid.is_finite() && o.grid > 0.0 && o.grid <= MAX_GRID) {
        return Err(p.bad(format!("`grid` is above 0 and at most {MAX_GRID} units")));
    }
    match o.action {
        OutlineAction::Clean { .. } => {
            return Err(EngineError::Unsupported("the outline check's repairs on a source are audit.checkOutlines".into()));
        }
        OutlineAction::RemoveOverlaps => {
            steps.push(("path.removeOverlapForAllMasters", json!({"glyphs": glyphs, "keepContourOrder": o.keep_contour_order, "ignoreLocks": true})))
        }
        OutlineAction::CorrectDirection => match o.winding {
            Winding::Auto | Winding::PostScript => steps.push(("path.correctPathDirectionForAllMasters", json!({"glyphs": glyphs}))),
            Winding::TrueType => {
                steps.push(("path.correctPathDirectionForAllMasters", json!({"glyphs": glyphs})));
                steps.push(("path.reverseContoursForAllMasters", json!({"glyphs": glyphs})));
            }
            Winding::Reverse => steps.push(("path.reverseContoursForAllMasters", json!({"glyphs": glyphs}))),
        },
        OutlineAction::AddExtremes => {
            let layers: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
            let mut params = json!({"glyphs": glyphs, "layers": layers});
            if let (Some(min), Some(map)) = (o.min_segment, params.as_object_mut()) {
                map.insert("minSegment".into(), json!(min));
            }
            steps.push(("path.addExtremes", params));
        }
        OutlineAction::Round if o.tolerance.is_some() => {
            if o.tolerance.is_some_and(|t| !(t.is_finite() && t >= 0.0)) {
                return Err(p.bad("`tolerance` is a number of units, 0 or more"));
            }
        }
        OutlineAction::Round => {
            // The document command rounds to the font's grid: the grid asked for stands in for it
            // while the command runs, and the font keeps its own.
            let info = std::sync::Arc::make_mut(&mut font.info);
            info.settings.grid_length = Some(o.grid);
            info.settings.grid_sub_division = Some(1.0);
            steps.push(("path.roundCoordinatesForAllMasters", json!({"glyphs": glyphs})));
        }
        OutlineAction::Decompose if o.nested_only => {
            if o.transformed_only {
                return Err(p.bad("give `nestedOnly` or `transformedOnly`, not both"));
            }
        }
        OutlineAction::Decompose => {
            let composites: Vec<&String> = glyphs
                .iter()
                .filter(|g| {
                    font.glyph(g).is_some_and(|g| {
                        g.layers
                            .iter()
                            .filter(|l| !o.transformed_only || l.is_master_layer())
                            .flat_map(|l| &l.shapes)
                            .any(|s| matches!(s, glyphcraft_model::Shape::Component(c) if !o.transformed_only || transformed(c)))
                    })
                })
                .collect();
            steps.push(("glyph.decomposeGlyphForAllMasters", json!({"glyphs": composites})));
        }
    }
    let font = super::shared::with_stated_positions(font);
    let before = font.clone();
    let mut session = Session::new();
    session.push_document(font, None);
    let mut failed = Vec::new();
    for (id, params) in &steps {
        let names_empty = params.get("glyphs").and_then(Value::as_array).is_none_or(Vec::is_empty);
        if names_empty {
            continue;
        }
        let result = session.execute(id, params)?;
        add_skipped(&mut failed, &result);
        let left = result.get("skipped").and_then(Value::as_array).into_iter().flatten();
        skipped.extend(left.filter(|entry| is_locked_component(entry)).cloned());
    }
    if o.action == OutlineAction::Round && o.tolerance.is_some() {
        round_near(&mut session, &glyphs, o)?;
    }
    if o.action == OutlineAction::Decompose && o.nested_only {
        flatten_nested(&mut session, &glyphs, &mut skipped, &mut failed)?;
    }
    refuse_failed(p, &failed, o.ignore_errors)?;
    let mut after = session.font()?.clone();
    std::sync::Arc::make_mut(&mut after.info).settings = settings;
    let reversed = o.action == OutlineAction::CorrectDirection && matches!(o.winding, Winding::TrueType | Winding::Reverse);
    if reversed && Lists::read(p)?.without_empty().is_none() {
        // As in `mark_curves`: the contours no longer run as opening the font left them.
        after.source.truetype_outlines = false;
    }
    let changed: Vec<&str> =
        after.glyphs.iter().filter(|g| before.glyph(&g.name).is_none_or(|old| old.layers != g.layers)).map(|g| g.name.as_str()).collect();
    let summary = json!({"kind": "source", "changed": changed, "skipped": skipped, "failed": failed});
    Ok(Done { input: input.to_path_buf(), output, request, output_bytes: None, output_source: Some((after, format.name())), read, summary })
}

// ── M12.29 ──────────────────────────────────────────────────────────────────────────────────────

/// The reference tools' default conversion error, as a fraction of the em.
const DEFAULT_MAX_ERROR_EM: f64 = 0.001;
/// Folders above a reference source searched for a GOADB (ttfcomponentizer's three).
#[cfg(not(target_arch = "wasm32"))]
const GOADB_LEVELS_UP: usize = 3;
/// The UFO `lib` key where cu2qu keeps the curves it left, `quadratic` or `mixed`. cu2qu and the
/// compilers that call it do not convert such a UFO again, nor reverse its contours a second time.
const CURVE_TYPE_KEY: &str = "com.github.googlei18n.cu2qu.curve_type";
/// Most glyph names an error lists.
const MAX_LISTED: usize = 20;

/// What `outlines.convertCurves` asks for, read once for every input.
struct CurveRequest {
    to_cubic: bool,
    max_error_em: f64,
    mixed: bool,
    all_cubic: bool,
    keep_direction: bool,
    /// The masters must match: a glyph whose masters have different contours is an error.
    interpolatable: bool,
    /// No glyph list narrows the conversion.
    whole: bool,
    ignore_errors: bool,
}

fn convert_curves(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("outlines.convertCurves", v)?;
    let to_cubic = match p.str("to")? {
        "quadratic" => false,
        "cubic" => true,
        other => return Err(p.bad(format!("unknown target `{other}`: give quadratic or cubic"))),
    };
    let max_error_em = p.opt_f64("maxError")?.unwrap_or(DEFAULT_MAX_ERROR_EM);
    if !(max_error_em.is_finite() && max_error_em > 0.0 && max_error_em <= 1.0) {
        return Err(p.bad("`maxError` is a fraction of the em, above 0 and at most 1"));
    }
    let r = CurveRequest {
        to_cubic,
        max_error_em,
        mixed: p.bool_or("mixed", false)?,
        all_cubic: p.bool_or("allCubic", false)?,
        keep_direction: p.bool_or("keepDirection", false)?,
        interpolatable: p.bool_or("interpolatable", false)?,
        whole: Lists::read(&p)?.without_empty().is_none(),
        ignore_errors: p.bool_or("ignoreErrors", false)?,
    };
    if r.mixed && to_cubic {
        return Err(p.bad("`mixed` belongs to the conversion to quadratic curves"));
    }
    if r.all_cubic && !to_cubic {
        return Err(p.bad("`allCubic` belongs to the conversion to cubic curves"));
    }
    let inputs: Vec<&str> = match (p.opt_strings("inputs")?, p.opt_str("input")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `inputs` or `input`, not both")),
        (Some(list), None) => list,
        (None, Some(one)) => vec![one],
        (None, None) => return Err(p.bad("`inputs` is required")),
    };
    if inputs.is_empty() || inputs.len() > MAX_INPUTS {
        return Err(p.bad(format!("give 1 to {MAX_INPUTS} inputs")));
    }
    if inputs.len() > 1 && p.get("output").is_some() {
        return Err(p.bad("`output` names one file: give `outputDir` or `inPlace` for several inputs"));
    }
    let done = if r.interpolatable && inputs.len() > 1 {
        prepare_curves_masters(&p, &inputs, &r)?
    } else {
        inputs.iter().map(|input| prepare_curves(&p, Path::new(input), &r)).collect::<Result<Vec<_>>>()?
    };
    check_targets(&p, &inputs, &done)?;
    Ok(json!({ "results": write_all(done)? }))
}

/// Refuses two inputs written to one file, and an output that replaces another input.
fn check_targets(p: &Params, inputs: &[impl AsRef<Path>], done: &[Done]) -> Result<()> {
    let mut sources: HashMap<PathBuf, usize> = HashMap::with_capacity(inputs.len());
    for (i, input) in inputs.iter().enumerate() {
        sources.entry(resolved(input.as_ref())).or_insert(i);
    }
    // The output of each key ([`file_io::output_key`]).
    let mut targets: HashMap<PathBuf, usize> = HashMap::with_capacity(done.len());
    let name = |k: usize| inputs.get(k).map(|input| input.as_ref().display().to_string()).unwrap_or_default();
    for (i, d) in done.iter().enumerate() {
        let target = resolved(&d.output);
        let key = file_io::output_key(&d.output, d.request.in_place);
        if let Some(&other) = targets.get(&key) {
            return Err(p.bad(format!("{} and {} would both be written to {}", name(other), name(i), d.output.display())));
        }
        if let Some(&other) = sources.get(&target)
            && resolved(&d.input) != target
        {
            return Err(p.bad(format!("the output of {} would replace the input {}", name(i), name(other))));
        }
        targets.insert(key, i);
    }
    Ok(())
}

/// A compiled font's units per em, as `head` gives them.
fn units_per_em(font: &glyphcraft_tables::sfnt::SfntFont) -> Result<f64> {
    let head = font.get(*b"head").ok_or_else(|| EngineError::Input("the font has no head table".into()))?;
    let upm = head.get(18..20).map(|b| u16::from_be_bytes([b.first().copied().unwrap_or(0), b.get(1).copied().unwrap_or(0)])).unwrap_or(0);
    if !(16..=16_384).contains(&upm) {
        return Err(EngineError::Input(format!("the font's units per em ({upm}) are outside 16 to 16384")));
    }
    Ok(f64::from(upm))
}

fn prepare_curves(p: &Params, input: &Path, r: &CurveRequest) -> Result<Done> {
    use glyphcraft_tables::curves::{self, CurveOptions, CurveTarget};
    let request = OutputRequest::from_params(p)?;
    let face = p.opt_int("face", 0, i64::from(u16::MAX))?.map(|f| f as u32);
    let suffix = if r.to_cubic { ".cubic" } else { ".quadratic" };
    if crate::io::is_folder(input) {
        return prepare_curves_source(p, input, r, request, face, suffix);
    }
    let read = file_io::read_input(input)?;
    match read.kind {
        InputKind::TrueType | InputKind::Cff | InputKind::Collection | InputKind::Woff | InputKind::Woff2 => {
            file_io::check_in_place(&read, &request)?;
            if p.get("layer").is_some() {
                return Err(p.bad(format!("`layer` applies to UFO sources; {} is a compiled font", input.display())));
            }
            let font = file_io::input_font(&read.bytes, face.unwrap_or(0))?;
            let max_error = r.max_error_em * units_per_em(&font)?;
            let target = if r.to_cubic { CurveTarget::Cubic { max_error } } else { CurveTarget::Quadratic { max_error, reverse_direction: false } };
            let mut o = CurveOptions::new(target);
            o.all_cubic = r.all_cubic;
            o.mixed = r.mixed;
            (o.glyphs, o.exclude_glyphs) = chosen_in_font(p, &font)?;
            o.ignore_errors = r.ignore_errors;
            let mut report = curves::convert_curves_report(&font, &o)?;
            Stamp::from_params(p)?.apply(&font, &mut report.result.font);
            let extension = match read.kind {
                InputKind::Woff | InputKind::Woff2 | InputKind::Collection => Some("ttf"),
                _ => None,
            };
            let output = file_io::output_path(input, &request, suffix, extension)?;
            let bytes =
                file_io::in_container(&read, &request, glyphcraft_tables::write(&report.result.font, &glyphcraft_tables::WriteOptions::default())?)?;
            let failed: Vec<Value> = report.failed.iter().map(|f| json!({"glyph": f.glyph, "reason": f.reason})).collect();
            let summary = json!({"kind": read.kind.name(), "changed": report.result.changed, "failed": failed, "segments": report.segments, "maxError": max_error});
            Ok(Done { input: input.to_path_buf(), output, request, output_bytes: Some(bytes), output_source: None, read: Vec::new(), summary })
        }
        InputKind::Ttx => Err(EngineError::Unsupported("curve conversion of TTX files: compile the TTX first".into())),
        InputKind::Other => prepare_curves_source(p, input, r, request, face, suffix),
    }
}

/// A source: the document commands on the selected glyphs of every master, the masters
/// converted together, new points not rounded.
fn prepare_curves_source(p: &Params, input: &Path, r: &CurveRequest, request: OutputRequest, face: Option<u32>, suffix: &str) -> Result<Done> {
    use crate::io::SaveFormat;
    Stamp::refuse(p, "a source")?;
    let mut read = Vec::new();
    let (mut font, file_format) = crate::io::open_with_format(input, face, &mut read)?;
    if file_format == glyphcraft_model::SourceFormat::Binary {
        return Err(EngineError::Unsupported("this kind of compiled font".into()));
    }
    if let Some(name) = p.opt_str("layer")? {
        font = super::file::with_layer(p, font, name, &mut Vec::new())?;
    }
    let output = file_io::output_path(input, &request, suffix, None)?;
    let format = SaveFormat::of_path(&output)
        .or_else(|| SaveFormat::of_source(file_format))
        .ok_or_else(|| EngineError::Io(format!("cannot tell which format to save {} in", output.display())))?;
    let mut glyphs = chosen_in_source(p, &font)?;
    let max_error = r.max_error_em * f64::from(font.units_per_em);
    if !r.to_cubic && converted_before(font.masters.iter()) {
        let output_source = Some((font, format.name()));
        return Ok(Done { input: input.to_path_buf(), output, request, output_bytes: None, output_source, read, summary: unchanged(max_error) });
    }
    let skipped = skip_locked(&font, &mut glyphs);
    let unmatched = if r.interpolatable { leave_unmatched(p, &font, &mut glyphs, r)? } else { Vec::new() };
    let before = font.clone();
    let (mut after, segments, mut failed) = convert_font(font, &glyphs, r)?;
    refuse_failed(p, &failed, r.ignore_errors)?;
    failed.extend(unmatched);
    mark_curves(&mut after, format, r, failed.is_empty() && skipped.is_empty());
    let changed: Vec<&str> =
        after.glyphs.iter().filter(|g| before.glyph(&g.name).is_none_or(|old| old.layers != g.layers)).map(|g| g.name.as_str()).collect();
    let summary = json!({"kind": "source", "changed": changed, "skipped": skipped, "failed": failed, "segments": segments, "maxError": max_error});
    Ok(Done { input: input.to_path_buf(), output, request, output_bytes: None, output_source: Some((after, format.name())), read, summary })
}

/// Do the UFOs these masters come from all say that their curves are quadratic already, or all that
/// they are mixed? cu2qu copies such sources as they are.
fn converted_before<'a>(masters: impl Iterator<Item = &'a glyphcraft_model::Master>) -> bool {
    let mut kinds = masters.map(|m| m.user_data.get(CURVE_TYPE_KEY).and_then(|v| v.as_str()));
    let first = kinds.next().flatten();
    matches!(first, Some("quadratic" | "mixed")) && kinds.all(|kind| kind == first)
}

/// The result for a source that was converted before.
fn unchanged(max_error: f64) -> Value {
    json!({"kind": "source", "changed": [], "failed": [], "segments": 0, "maxError": max_error, "alreadyConverted": true})
}

/// Takes the glyphs whose masters cannot be converted together out of `glyphs` and returns them
/// with the reason; an error that names them unless the call ignores errors.
fn leave_unmatched(p: &Params, font: &glyphcraft_model::Font, glyphs: &mut Vec<String>, r: &CurveRequest) -> Result<Vec<Value>> {
    if r.to_cubic {
        // An exact conversion, which needs no other master.
        return Ok(Vec::new());
    }
    let matches = |name: &String| {
        font.glyph(name).is_none_or(|g| super::pathops::convert_together(&g.layers.iter().filter(|l| l.is_master_layer()).collect::<Vec<_>>()))
    };
    let (kept, unmatched): (Vec<String>, Vec<String>) = std::mem::take(glyphs).into_iter().partition(matches);
    *glyphs = kept;
    if !unmatched.is_empty() && !r.ignore_errors {
        let listed: Vec<&str> = unmatched.iter().take(MAX_LISTED).map(String::as_str).collect();
        let more = if unmatched.len() > MAX_LISTED { format!(" and {} more", unmatched.len() - MAX_LISTED) } else { String::new() };
        return Err(p.bad(format!(
            "the masters of {}{more} do not have the same contours and nodes, so their curves cannot be converted together; pass ignoreErrors to leave these glyphs as they are",
            listed.join(", ")
        )));
    }
    Ok(unmatched.iter().map(|name| json!({"glyph": name, "reason": "its masters do not have the same contours and nodes"})).collect())
}

/// Records in the masters of a converted font saved as UFO which curves it has now
/// ([`CURVE_TYPE_KEY`]), when every glyph was converted: `complete` says none failed or was
/// skipped. A conversion to cubic takes the record away in any format.
///
/// A document once opened from a TrueType font whose contours were reversed here holds them the
/// TrueType way, like any other converted source: `outlines.keepDirection` has to keep them so.
fn mark_curves(font: &mut glyphcraft_model::Font, format: crate::io::SaveFormat, r: &CurveRequest, complete: bool) {
    if r.whole && !r.to_cubic && !r.keep_direction {
        font.source.truetype_outlines = false;
    }
    let whole = r.whole && complete;
    if r.to_cubic {
        if font.masters.iter().all(|m| m.user_data.get(CURVE_TYPE_KEY).is_none()) {
            return;
        }
        for master in std::sync::Arc::make_mut(&mut font.masters) {
            let lib = &mut master.user_data.0;
            if let Some(at) = lib.entries.iter().position(|(k, _)| k.as_str() == CURVE_TYPE_KEY) {
                lib.remove_at(at);
            }
        }
    } else if whole && format.is_ufo() {
        let kind = if r.mixed { "mixed" } else { "quadratic" };
        for master in std::sync::Arc::make_mut(&mut font.masters) {
            master.user_data.0.insert(CURVE_TYPE_KEY, glyphcraft_model::plist::Value::String(kind.into()));
        }
    }
}

/// The document conversion on `glyphs` of every master of `font`: the converted font, the
/// segments converted and the glyphs skipped.
fn convert_font(mut font: glyphcraft_model::Font, glyphs: &[String], r: &CurveRequest) -> Result<(glyphcraft_model::Font, u64, Vec<Value>)> {
    let max_error = r.max_error_em * f64::from(font.units_per_em);
    let settings = font.info.settings.clone();
    // The reference converter leaves new points where they fall: no grid while the command runs.
    std::sync::Arc::make_mut(&mut font.info).settings.grid_length = Some(0.0);
    let mut steps: Vec<(&str, Value)> = Vec::new();
    if r.to_cubic {
        steps.push(("path.convertToCubic", json!({"glyphs": glyphs, "allMasters": true})));
    } else {
        steps.push(("path.convertToQuadratic", json!({"glyphs": glyphs, "allMasters": true, "tolerance": max_error, "mixed": r.mixed})));
        if !r.keep_direction {
            steps.push(("path.reverseContoursForAllMasters", json!({"glyphs": glyphs})));
        }
    }
    let mut session = Session::new();
    session.push_document(super::shared::with_stated_positions(font), None);
    let mut segments = 0u64;
    let mut failed = Vec::new();
    if !glyphs.is_empty() {
        for (id, params) in &steps {
            let result = session.execute(id, params)?;
            segments = segments.saturating_add(result.get("segments").and_then(Value::as_u64).unwrap_or(0));
            add_skipped(&mut failed, &result);
        }
    }
    let mut after = session.font()?.clone();
    std::sync::Arc::make_mut(&mut after.info).settings = settings;
    Ok((after, segments, failed))
}

/// Master sources converted as one compatible set: joined, converted together, and each file's
/// outlines put back into its own font.
#[cfg(not(target_arch = "wasm32"))]
fn prepare_curves_masters(p: &Params, inputs: &[&str], r: &CurveRequest) -> Result<Vec<Done>> {
    use crate::io::SaveFormat;
    super::master_set::check_count(p, inputs.len())?;
    let mut fonts = Vec::with_capacity(inputs.len());
    let mut reads = Vec::with_capacity(inputs.len());
    for input in inputs {
        let mut read = Vec::new();
        let (font, file_format) = crate::io::open_with_format(Path::new(input), None, &mut read)?;
        let mut font = std::sync::Arc::new(font);
        if let Some(name) = p.opt_str("layer")? {
            font = std::sync::Arc::new(super::file::with_layer(p, glyphcraft_model::Font::clone(&font), name, &mut Vec::new())?);
        }
        if file_format == glyphcraft_model::SourceFormat::Binary || super::audit::is_compiled_font(Path::new(input)) {
            return Err(EngineError::Unsupported(format!("`interpolatable` converts master sources together: {input} is a compiled font")));
        }
        fonts.push(((*input).to_string(), font));
        reads.push(read);
    }
    let set = super::master_set::join(p, &fonts)?;
    let mut glyphs = chosen_in_source(p, &set.font)?;
    let max_error = r.max_error_em * f64::from(set.font.units_per_em);
    let skip = !r.to_cubic && converted_before(set.font.masters.iter());
    // A glyph locked in one of the sources stays in all of them, so that they still match.
    let mut skipped = Vec::new();
    if !skip {
        glyphs.retain(|name| {
            let held = fonts.iter().any(|(_, font)| font.glyph(name).is_some_and(|g| g.info.locked));
            if held {
                skipped.push(super::common::locked_entry(name));
            }
            !held
        });
    }
    let unmatched = if skip { Vec::new() } else { leave_unmatched(p, &set.font, &mut glyphs, r)? };
    let (converted, segments, mut failed) = if skip { (set.font, 0, Vec::new()) } else { convert_font(set.font, &glyphs, r)? };
    refuse_failed(p, &failed, r.ignore_errors)?;
    failed.extend(unmatched);
    let suffix = if r.to_cubic { ".cubic" } else { ".quadratic" };
    let mut done = Vec::with_capacity(fonts.len());
    for (((input, font), master), read) in fonts.iter().zip(&set.names).zip(reads) {
        let input = Path::new(input);
        let request = OutputRequest::from_params(p)?;
        let output = file_io::output_path(input, &request, suffix, None)?;
        let format = SaveFormat::of_path(&output)
            .or_else(|| SaveFormat::of_source(font.source.format))
            .ok_or_else(|| EngineError::Io(format!("cannot tell which format to save {} in", output.display())))?;
        let own = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        let mut out = glyphcraft_model::Font::clone(font);
        let mut changed: Vec<String> = Vec::new();
        for name in &glyphs {
            let Some(joined) = converted.glyph(name) else { continue };
            let Some(before) = font.glyph(name) else { continue };
            // Joining keeps each file's layers of a glyph in their order.
            let shapes: Vec<_> = joined.layers.iter().filter(|l| &l.master == master).map(|l| l.shapes.clone()).collect();
            let differs = before.layers.iter().filter(|l| l.master == own).zip(&shapes).any(|(l, s)| &l.shapes != s);
            if !differs {
                continue;
            }
            let Ok(mut glyph) = out.glyph_mut(name) else { continue };
            for (layer, shapes) in glyph.layers.iter_mut().filter(|l| l.master == own).zip(shapes) {
                layer.shapes = shapes;
            }
            changed.push(name.clone());
        }
        let summary = if skip {
            unchanged(max_error)
        } else {
            mark_curves(&mut out, format, r, failed.is_empty() && skipped.is_empty());
            json!({"kind": "source", "changed": changed, "skipped": skipped, "failed": failed, "segments": segments, "maxError": max_error})
        };
        done.push(Done { input: input.to_path_buf(), output, request, output_bytes: None, output_source: Some((out, format.name())), read, summary });
    }
    Ok(done)
}

#[cfg(target_arch = "wasm32")]
fn prepare_curves_masters(_: &Params, _: &[&str], _: &CurveRequest) -> Result<Vec<Done>> {
    Err(EngineError::Unsupported("reading and writing files by path in the browser".into()))
}

fn componentize(_: &mut Session, v: &Value) -> Result<Value> {
    use glyphcraft_tables::curves::{self, ComponentizeOptions};
    let p = Params::new("outlines.componentize", v)?;
    let input = Path::new(p.str("font")?);
    let detect = p.bool_or("detect", false)?;
    let allow_transforms = p.bool_or("allowTransforms", false)?;
    if detect && (p.get("reference").is_some() || p.get("goadb").is_some()) {
        return Err(p.bad("`detect` finds components without a source: leave out `reference` and `goadb`"));
    }
    if p.get("layer").is_some() {
        return Err(p.bad("`layer` applies to UFO sources; componentize takes a compiled font"));
    }
    let request = OutputRequest::from_params(&p)?;
    let face = p.opt_int("face", 0, i64::from(u16::MAX))?.map(|f| f as u32);
    let read = file_io::read_input(input)?;
    let extension = match read.kind {
        InputKind::TrueType => None,
        InputKind::Woff | InputKind::Woff2 | InputKind::Collection => Some("ttf"),
        InputKind::Cff => return Err(EngineError::Unsupported("componentizing CFF outlines; TrueType (`glyf`) outlines only".into())),
        _ => return Err(p.bad(format!("{} is not a TrueType font", input.display()))),
    };
    file_io::check_in_place(&read, &request)?;
    let font = file_io::input_font(&read.bytes, face.unwrap_or(0))?;
    let (glyphs, exclude_glyphs) = chosen_in_font(&p, &font)?;
    let mut options = ComponentizeOptions { allow_transforms, glyphs, exclude_glyphs, ..ComponentizeOptions::default() };
    let mut reference_path = None;
    let mut warnings = Vec::new();
    if !detect {
        let path = match p.opt_str("reference")? {
            Some(path) => PathBuf::from(path),
            None => source_beside(input)?,
        };
        let goadb = p.opt_str("goadb")?.map(Path::new);
        options.reference = Some(reference_glyphs(&path, goadb, &mut warnings)?);
        reference_path = Some(path);
    }
    let mut report = curves::componentize_report(&font, &options)?;
    Stamp::from_params(&p)?.apply(&font, &mut report.result.font);
    let output = file_io::output_path(input, &request, ".components", extension)?;
    let bytes = file_io::in_container(&read, &request, glyphcraft_tables::write(&report.result.font, &glyphcraft_tables::WriteOptions::default())?)?;
    let skipped: Vec<Value> = report.skipped.iter().map(|f| json!({"glyph": f.glyph, "reason": f.reason})).collect();
    let mut summary = json!({"kind": read.kind.name(), "changed": report.result.changed, "skipped": skipped});
    if let (Some(path), Some(map)) = (&reference_path, summary.as_object_mut()) {
        map.insert("reference".into(), json!(path.display().to_string()));
        if !warnings.is_empty() {
            map.insert("warnings".into(), json!(warnings));
        }
    }
    let done = Done { input: input.to_path_buf(), output, request, output_bytes: Some(bytes), output_source: None, read: Vec::new(), summary };
    done.write()
}

/// The first `.ufo` in the font's folder, by name, as ttfcomponentizer looks for it.
#[cfg(not(target_arch = "wasm32"))]
fn source_beside(font: &Path) -> Result<PathBuf> {
    let folder = font.parent().filter(|f| !f.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let entries = crate::file_access::read_dir(folder).map_err(|e| EngineError::Input(format!("cannot list {}: {e}", folder.display())))?;
    let sources = entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ufo")));
    first_by_name(sources, MAX_INPUTS)
        .map_err(|()| EngineError::Input(format!("more than {MAX_INPUTS} .ufo sources beside {}: give `reference`", font.display())))?
        .ok_or_else(|| EngineError::Input(format!("no .ufo source beside {}: give `reference`, or `detect` to work without one", font.display())))
}

/// The least of `paths` by name, whatever order they come in; `Err` when there are more than
/// `limit`, so the choice never depends on which entries a cut would have kept.
#[cfg(not(target_arch = "wasm32"))]
fn first_by_name(paths: impl Iterator<Item = PathBuf>, limit: usize) -> std::result::Result<Option<PathBuf>, ()> {
    let mut least: Option<PathBuf> = None;
    for (seen, path) in paths.enumerate() {
        if seen >= limit {
            return Err(());
        }
        if least.as_ref().is_none_or(|l| path < *l) {
            least = Some(path);
        }
    }
    Ok(least)
}

#[cfg(target_arch = "wasm32")]
fn source_beside(_: &Path) -> Result<PathBuf> {
    Err(EngineError::Unsupported("reading and writing files by path in the browser".into()))
}

/// A GlyphOrderAndAliasDB in the source's folder or up to three folders above it.
#[cfg(not(target_arch = "wasm32"))]
fn goadb_near(source: &Path) -> Option<PathBuf> {
    let mut folder = source.parent();
    for _ in 0..=GOADB_LEVELS_UP {
        let dir = folder?;
        let candidate = dir.join("GlyphOrderAndAliasDB");
        if candidate.is_file() {
            return Some(candidate);
        }
        folder = dir.parent();
    }
    None
}

/// How the reference source builds its composites, by the compiled font's glyph names: the
/// default master's layer of each glyph that has components. Lines the GOADB is read without are
/// named in `warnings`.
#[cfg(not(target_arch = "wasm32"))]
fn reference_glyphs(
    path: &Path,
    goadb: Option<&Path>,
    warnings: &mut Vec<String>,
) -> Result<std::collections::BTreeMap<String, glyphcraft_tables::curves::ReferenceGlyph>> {
    use glyphcraft_model::Shape;
    use glyphcraft_tables::curves::{ReferenceComponent, ReferenceGlyph};
    let (font, _) = crate::io::open(path, None)?;
    let master = font.default_master().map_err(|e| EngineError::Input(format!("{}: {e}", path.display())))?.id.clone();
    // Source names to the font's: an explicit GOADB, else the production names, else a GOADB
    // found near the source.
    let goadb = match goadb {
        Some(g) => Some(g.to_path_buf()),
        None if font.glyphs.iter().any(|g| g.info.production.is_some()) => None,
        None => goadb_near(path),
    };
    let table = match &goadb {
        Some(g) => {
            let read = file_io::read_input(g)?;
            let text = String::from_utf8(read.bytes).map_err(|_| EngineError::Input(format!("{} is not UTF-8 text", g.display())))?;
            let (names, left_out) = glyphcraft_tables::goadb::parse_names(&text)?;
            warnings.extend(left_out.into_iter().map(|w| format!("{}: {w}", g.display())));
            Some(names)
        }
        None => None,
    };
    let final_name = |name: &str| -> String {
        match &table {
            Some(t) => t.final_name(name).unwrap_or(name).to_string(),
            None => font.glyph(name).and_then(|g| g.info.production.clone()).unwrap_or_else(|| name.to_string()),
        }
    };
    let width = |name: &str| font.glyph(name).and_then(|g| g.layer(&master)).map(|l| l.width);
    let mut out = std::collections::BTreeMap::new();
    for g in font.glyphs.iter() {
        let Some(layer) = g.layer(&master) else { continue };
        let components: Vec<ReferenceComponent> = layer
            .shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Component(c) => Some(ReferenceComponent { glyph: final_name(&c.glyph), transform: c.transform.affine().as_coeffs() }),
                _ => None,
            })
            .collect();
        if components.is_empty() {
            continue;
        }
        let first = layer.shapes.iter().find_map(|s| match s {
            Shape::Component(c) => Some(c.glyph.as_str()),
            _ => None,
        });
        let same_advance_as_first = first.and_then(width) == Some(layer.width);
        let has_contours = layer.shapes.iter().any(|s| matches!(s, Shape::Path(_)));
        out.insert(final_name(&g.name), ReferenceGlyph { components, has_contours, same_advance_as_first });
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
fn reference_glyphs(
    _: &Path,
    _: Option<&Path>,
    _: &mut Vec<String>,
) -> Result<std::collections::BTreeMap<String, glyphcraft_tables::curves::ReferenceGlyph>> {
    Err(EngineError::Unsupported("reading and writing files by path in the browser".into()))
}
