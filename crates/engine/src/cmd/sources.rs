//! Comparing and merging sources: `source.diff`, `source.merge`, `font.compareGlyphs` (M12.37),
//! and the same two for the open document: `document.compareWithFile`, `document.mergeFromFile`.
//! A refused or stale merge writes nothing.
//!
//! `source.diff` compares two source files part by part ([`compare`]); every change has an id.
//! `source.merge` compares the same two files again, applies the changes whose ids it is given
//! ([`apply`]), checks the result and only then writes it, in BASE's format. A change whose
//! place in BASE holds something else than the comparison saw has another id, so it is refused.
//! The document commands take the active document as A (BASE) and apply a merge to it as one
//! undo step instead of writing a file.
// In the browser only `font.compareGlyphs` on open documents runs; the file commands refuse.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

mod apply;
mod compare;
mod compare_extra;
mod compare_layout;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_model::Font;
#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_model::Glyph;
use serde_json::{Map, Value, json};

use super::common::{report_locked, skip_locked};
use super::*;
use crate::EngineError;
use crate::params::Params;
#[cfg(not(target_arch = "wasm32"))]
use compare::Place;
use compare::{Change, Options, Part, What};

/// Most changes one source diff lists.
pub const MAX_SOURCE_CHANGES: usize = 1_000_000;

/// The tolerance `font.compareGlyphs` uses for near matching when none is given, in units.
const DEFAULT_NEAR_TOLERANCE: f64 = 1.0;

/// The largest tolerance accepted, in units.
const MAX_TOLERANCE: f64 = 100_000.0;

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "source.diff",
            "Compare Sources",
            [],
            None,
            "{a: path, b: path, parts?: [\"glyphs\"|\"info\"|\"masters\"|\"instances\"|\"axes\"|\"kerning\"|\"features\"], glyphs?: [item], tolerance?: number} compare two source files (.glyphs, .glyphspackage, .glyphcraft, UFO, designspace; the two may differ in format) and list every change from A to B. Glyphs match by name, and a glyph only one side has is matched as renamed when its code points, and its outlines at the masters both have, are unchanged; masters and instances match by axis location, then by name; axes by tag. Per glyph: name, code points, export, glyph info, other layers, and per master the width, outlines, components, anchors and layer info; kerning pairs per master and direction, kerning groups (per glyph) and contexts; Font Info fields, custom parameters and properties; each field of masters, instances and axes; feature, class and prefix code and glyph groups; the order of each list. glyphs: only these glyphs, as glyph-list items (names, glyph ids, `U+XXXX`, ranges `A..Z` or `U+0041..U+0043`, `re:PATTERN`, `*`) picked in A and in B (kerning pairs are not filtered); tolerance: widths, outlines, components and anchors closer than this many units count as equal (default 0). Each change has an id that source.merge takes; it changes when either value changes. Nothing is written → {same: bool, changes: [{id, part, kind: \"added\"|\"removed\"|\"renamed\"|\"changed\", glyph?, master?, field?, a?, b?}], summary: {part: count}}",
            always,
            diff
        ).files(const { &[FileParam::read("a"), FileParam::read("b")] }),
        cmd!(
            "source.merge",
            "Merge Sources",
            [],
            None,
            "{base: path, other: path, take: [id] | \"all\", parts?: [string], glyphs?: [item], tolerance?: number, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool} compare BASE with OTHER as source.diff does (parts, glyphs and tolerance as there) and apply the chosen changes from OTHER to a copy of BASE: the ids source.diff returned, or \"all\". The result is checked and written in BASE's format to output (or BASE.merged in outputDir or beside BASE); BASE itself is replaced only with inPlace, and OTHER never. All or nothing: an id that is not among the changes as the sources are now (one of them changed since the comparison) refuses the whole merge, and so does a result that is not a consistent font; then nothing is written. A designspace is not written where its UFOs would replace BASE's (unless inPlace) or OTHER's. An intermediate layer the merge puts where another source of its glyph stands is left out of interpolation, as glyph.setSourceActive does it, with a warning, and masters it puts at one place are named in one. What the changes taken leave under the old name of a glyph they rename (kerning pairs; components, metrics keys and hints of other glyphs) follows the glyph, except what OTHER has under the old name too; where the rename itself is not taken, what the changes bring under the new name goes to the glyph under its name in BASE. The instances that an export puts into one style-linked family stay in one when the merge gives an instance or the family another name, unless everything is taken → {applied: [id], output: path, format, losses, warnings?: [string]}",
            always,
            merge
        ).files(const { &[FileParam::read("base"), FileParam::read("other"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files(),
        cmd!(
            query "document.compareWithFile",
            "Compare and Merge Version…",
            ["File", "Import"],
            None,
            "{path: path, parts?: [\"glyphs\"|\"info\"|\"masters\"|\"instances\"|\"axes\"|\"kerning\"|\"features\"], glyphs?: [item], tolerance?: number} compare the active document with a source file as source.diff compares two files, with the document as A and the file as B (parts, glyphs and tolerance as there). The document is compared as it is now, saved or not. Changes nothing → {same: bool, changes: [{id, part, kind, glyph?, master?, field?, a?, b?}], summary: {part: count}}",
            has_doc,
            compare_with_file
        ).files(const { &[FileParam::read("path")] }),
        cmd!(
            "document.mergeFromFile",
            "Merge Changes from File",
            [],
            None,
            "{path: path, take: [id] | \"all\", parts?: [string], glyphs?: [item], tolerance?: number} compare the active document with a source file as document.compareWithFile does (with the same parts, glyphs and tolerance) and apply the chosen changes from the file to the document as one undo step: the ids document.compareWithFile returned, or \"all\". All or nothing: an id that is not among the changes as the document and the file are now (either changed since the comparison) refuses the whole merge, and so does a result that is not a consistent font; then the document is unchanged. A locked glyph whose drawing the changes would alter is left as it is, except that it takes the name the file gives it and follows the glyphs it uses to their new names, and is listed (with masters or axes among the changes, the merge is refused instead). The document's locks stay on: a glyph the file has unlocked is named in warnings. Intermediate layers and masters that come to one place, and glyphs, instances or families with a new name, are treated as in source.merge. Nothing is written to disk → {applied: [id], skipped?: [{glyph, reason}], warnings?: [string]}",
            has_doc,
            merge_from_file
        ).files(const { &[FileParam::read("path")] }),
        cmd!(
            "font.compareGlyphs",
            "Compare Glyphs of Two Fonts…",
            [],
            None,
            "{a: document title, path or reference, b: document title, path or reference, what?: [\"glyphSet\"|\"outlines\"|\"names\"|\"bitmaps\"|\"substitutions\"|\"positioning\"], outlineMatch?: \"exact\"|\"near\", tolerance?: number, acceptInlinedComponents?: bool, differencesToBackground?: bool} compare the glyphs of two fonts (open documents, sources or compiled fonts) by glyph name and matched master: glyphs only one has, glyphs whose outlines or components differ, and glyphs whose code points differ (default: glyphSet, outlines and names). near: coordinates within tolerance (default 1 unit; giving a tolerance means near) count as equal. acceptInlinedComponents: compare the drawn outlines, so components and the same contours drawn in place are equal. differencesToBackground: a must be the active document; each differing outline of b is put into the background of a's layer, as one undo step; a locked glyph is skipped. bitmaps compares the bitmap strikes (matched by size and depth) glyph by glyph: difference strikeOnlyInA, strikeOnlyInB, onlyInA, onlyInB, pixels or advance. substitutions and positioning compare the compiled layout (a compiled font's own tables, else the font compiled in memory) at every master both fonts have, at most 128 (mastersCompared; the default masters when none match), as rules per glyph, each difference once with the masters it is at: GSUB single, multiple, alternate and ligature substitutions under their first input glyph; contextual, chaining and reverse chaining rules under each glyph they can start at, with their context and what the lookups they call do to its glyphs, so formats and lookup numbers do not count (orderDiffers: rules both have are tried in another order; skippedLookups: the contextual lookups left out because their rules are too many to list, else 0); and the GPOS pair, mark and cursive rules the layout normalizer prints. warnings names a source compiled at each master because its masters do not make a variable font, and says when masters both fonts have were left out → {same: bool, onlyInA: [name], onlyInB: [name], outlines: [{glyph, master}], names: [{glyph, a: [codepoint], b: [codepoint]}], bitmaps?: [{glyph, ppem, depth, difference}], mastersCompared?: [name], substitutions?: [{glyph, onlyInA: [rule], onlyInB: [rule], masters: [name], orderDiffers?: true}], skippedLookups?: number, positioning?: [{glyph, onlyInA: [rule], onlyInB: [rule], masters: [name]}], warnings?: [string], copiedToBackground?: number, skipped?: [{glyph, reason}] (glyphs whose background was left)}",
            always,
            compare_glyphs
        ).files(const { &[FileParam::read("a").document(), FileParam::read("b").document()] }),
    ]
}

/// The comparison options of `source.diff` and `source.merge`. `glyphs` takes the shared glyph-list
/// grammar and is resolved against both fonts; a name that only one has still selects.
fn options(p: &Params<'_>, fonts: &[&Font]) -> Result<Options> {
    let parts = match p.opt_strings("parts")? {
        None => Part::ALL.into_iter().collect(),
        Some(names) => names
            .into_iter()
            .map(|n| {
                Part::parse(n)
                    .ok_or_else(|| p.bad(format!("unknown part `{n}`: the parts are glyphs, info, masters, instances, axes, kerning and features")))
            })
            .collect::<Result<BTreeSet<_>>>()?,
    };
    let glyphs = super::font::selected_names(p, "glyphs", fonts)?;
    let tolerance = tolerance(p)?.unwrap_or(0.0);
    Ok(Options { parts, glyphs, tolerance })
}

fn tolerance(p: &Params<'_>) -> Result<Option<f64>> {
    match p.opt_f64("tolerance")? {
        Some(t) if !(0.0..=MAX_TOLERANCE).contains(&t) => Err(p.bad(format!("`tolerance` must be from 0 to {MAX_TOLERANCE} units"))),
        t => Ok(t),
    }
}

fn summary(changes: &[Change], parts: &BTreeSet<Part>) -> Value {
    let mut m = Map::new();
    for part in parts {
        m.insert(part.name().into(), json!(changes.iter().filter(|c| c.part == *part).count()));
    }
    Value::Object(m)
}

/// A source read from `path` with the format of its file; compiled fonts are refused (a native
/// file that holds one is a source).
#[cfg(not(target_arch = "wasm32"))]
fn load_source(path: &std::path::Path) -> Result<(Font, glyphcraft_model::SourceFormat)> {
    let mut native = false;
    let (font, _) = crate::io::open_source(path, None, &mut native)?;
    let format = crate::io::file_format_of(path, &font, native)?;
    if format == glyphcraft_model::SourceFormat::Binary {
        return Err(EngineError::Io(format!(
            "{} is a compiled font: comparing and merging sources reads .glyphs, .glyphspackage, .glyphcraft, UFO and designspace files (compare compiled fonts with font.diff)",
            path.display()
        )));
    }
    Ok((font, format))
}

#[cfg(not(target_arch = "wasm32"))]
fn diff(_: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("source.diff", p)?;
    let (a, _) = load_source(std::path::Path::new(p.str("a")?))?;
    let (b, _) = load_source(std::path::Path::new(p.str("b")?))?;
    let opts = options(&p, &[&a, &b])?;
    let d = compare::diff(&a, &b, &opts)?;
    let changes: Vec<Value> = d.changes.iter().map(Change::to_json).collect();
    Ok(json!({ "same": d.changes.is_empty(), "changes": changes, "summary": summary(&d.changes, &opts.parts) }))
}

/// The `take` parameter: `None` for "all".
fn take<'a>(p: &'a Params<'_>) -> Result<Option<Vec<&'a str>>> {
    match p.get("take") {
        Some(Value::String(s)) if s == "all" => Ok(None),
        Some(_) => Ok(Some(p.strings("take")?)),
        None => Err(p.bad("`take` is required: a list of change ids, or \"all\"")),
    }
}

/// The changes of `d` named by `take` (all of them for `None`), each once, in the order given.
/// `refusal` finishes the message for an id that is not among them.
fn chosen<'d>(d: &'d compare::Diff, take: &Option<Vec<&str>>, refusal: &str) -> Result<Vec<&'d Change>> {
    let Some(ids) = take else { return Ok(d.changes.iter().collect()) };
    // A map: both lists can be long.
    let by_id: HashMap<&str, &Change> = d.changes.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for id in ids {
        if !seen.insert(*id) {
            continue;
        }
        let c = by_id.get(id).copied().ok_or_else(|| EngineError::Interaction(format!("change {id} {refusal}")))?;
        out.push(c);
    }
    Ok(out)
}

#[cfg(not(target_arch = "wasm32"))]
fn compare_with_file(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.compareWithFile", p)?;
    let path = std::path::PathBuf::from(p.str("path")?);
    let (b, _) = load_source(&path)?;
    let font = s.font()?;
    let opts = options(&p, &[font, &b])?;
    let d = compare::diff(font, &b, &opts)?;
    let changes: Vec<Value> = d.changes.iter().map(Change::to_json).collect();
    Ok(json!({ "same": d.changes.is_empty(), "changes": changes, "summary": summary(&d.changes, &opts.parts) }))
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_from_file(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.mergeFromFile", p)?;
    let path = std::path::PathBuf::from(p.str("path")?);
    let take = take(&p)?;
    let (other, _) = load_source(&path)?;
    let base = s.font()?;
    let opts = options(&p, &[base, &other])?;
    let d = compare::diff(base, &other, &opts)?;
    let mut chosen = chosen(
        &d,
        &take,
        "is not among the changes from the document to the file as they are now (one of them changed since it was listed, or the parts or glyphs differ): the document is unchanged",
    )?;
    let skipped = leave_locked(base, &other, &mut chosen);
    let (mut merged, mut warnings) = apply::apply(p.command(), base, &other, &d, &chosen)?;
    let renamed = apply::renamed(base, &other, &chosen);
    warnings.extend(crate::locks::keep(&mut merged, base, &renamed));
    merged
        .check()
        .map_err(|e| EngineError::Interaction(format!("the merged document would not be a consistent font ({e}): the document is unchanged")))?;
    let applied: Vec<String> = chosen.iter().map(|c| c.id.clone()).collect();
    let renamed = apply::renamed(base, &other, &chosen);
    // Its metrics go by the numbers they have in the document.
    let file = other.with_ids_of(&[base]);
    let source = super::shared::Source {
        file: &file,
        masters: other.masters.iter().map(|m| (d.masters.a_id(&m.id), m.id.clone())).collect(),
        with_masters: chosen.iter().any(|c| c.part == Part::Masters),
    };
    s.edit_told("Merge Changes from File", |font, told| {
        let old = std::mem::replace(font, merged);
        super::shared::note_lists_of_file(&old, font, &source, &renamed, &mut told.done);
        told.renames = renamed;
        Ok(())
    })?;
    let mut reply = json!({ "applied": applied });
    report_locked(&mut reply, skipped);
    report_warnings(&mut reply, warnings);
    Ok(reply)
}

/// Adds the `warnings` of a merge to its reply when there are any.
#[cfg(not(target_arch = "wasm32"))]
fn report_warnings(reply: &mut Value, warnings: Vec<String>) {
    if !warnings.is_empty()
        && let Some(o) = reply.as_object_mut()
    {
        o.insert("warnings".into(), json!(warnings));
    }
}

/// Takes the changes that would alter the drawing of a locked glyph of `base` out of `chosen`,
/// every change of that glyph's layers and fields with them but its name, and returns the glyphs'
/// `skipped` entries, under the names they get. The name stays because the lock does not hold it, and
/// the other changes, such as those of its kerning and of its composites, use it. A new set of masters or axes needs every glyph, so with either chosen nothing is
/// taken out, and a locked glyph the file changes refuses the whole merge.
#[cfg(not(target_arch = "wasm32"))]
fn leave_locked(base: &Font, other: &Font, chosen: &mut Vec<&Change>) -> Vec<Value> {
    if chosen.iter().any(|c| matches!(c.part, Part::Masters | Part::Axes)) {
        return Vec::new();
    }
    let (mine, theirs) = (base.glyphs.as_arcs(), other.glyphs.as_arcs());
    let mut held = BTreeSet::new();
    for c in chosen.iter() {
        let (a, draws) = match &c.place {
            Place::Layer { a, .. } => (*a, true),
            Place::GlyphField { a, field: "otherLayers", .. } => (*a, true),
            Place::GlyphField { a, b, field: "info" } => {
                let keys = |list: &[Arc<Glyph>], i: usize| list.get(i).map(|g| g.info.metrics_keys.clone());
                (*a, keys(mine, *a) != keys(theirs, *b))
            }
            _ => continue,
        };
        if draws && mine.get(a).is_some_and(|g| g.info.locked) {
            held.insert(a);
        }
    }
    chosen.retain(|c| match &c.place {
        Place::GlyphField { field: "name", .. } => true,
        Place::Layer { a, .. } | Place::GlyphField { a, .. } => !held.contains(a),
        _ => true,
    });
    let renamed: HashMap<String, String> = apply::renamed(base, other, chosen).into_iter().map(|r| (r.from, r.to)).collect();
    held.iter().filter_map(|&a| mine.get(a)).map(|g| super::common::locked_entry(renamed.get(&g.name).unwrap_or(&g.name))).collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn merge(_: &mut Session, p: &Value) -> Result<Value> {
    use super::file_io::{OutputRequest, output_path, refuse_shared_ufos, resolved};
    use crate::io::SaveFormat;
    let p = Params::new("source.merge", p)?;
    let base_path = std::path::PathBuf::from(p.str("base")?);
    let other_path = std::path::PathBuf::from(p.str("other")?);
    let take = take(&p)?;
    let req = OutputRequest::from_params(&p)?;
    if req.output.is_none() && req.output_dir.is_none() && !req.in_place {
        return Err(p.bad("give `output`, `outputDir`, or `inPlace` to replace BASE"));
    }
    let out_path = output_path(&base_path, &req, ".merged", None)?;
    let (base, base_format) = load_source(&base_path)?;
    let (other, other_format) = load_source(&other_path)?;
    let format = SaveFormat::of_source(base_format)
        .ok_or_else(|| p.bad(format!("{} is in a format that cannot be written; convert it first", base_path.display())))?;
    if let Some(named) = SaveFormat::of_path(&out_path)
        && named != format
    {
        return Err(p.bad(format!(
            "the output {} names the {} format, but BASE is {}: the merge is written in BASE's format",
            out_path.display(),
            named.name(),
            format.name()
        )));
    }
    if !req.in_place {
        if resolved(&out_path) == resolved(&other_path) {
            return Err(p.bad(format!("the output {} would replace OTHER: give another output", out_path.display())));
        }
        // A designspace writes its UFOs beside itself, where those of BASE or OTHER can be.
        if format == SaveFormat::Designspace {
            refuse_shared_ufos(&base_path, &out_path)?;
            if other_format == glyphcraft_model::SourceFormat::Designspace {
                refuse_shared_ufos(&other_path, &out_path)?;
            }
        }
    }
    let opts = options(&p, &[&base, &other])?;
    let d = compare::diff(&base, &other, &opts)?;
    let chosen = chosen(
        &d,
        &take,
        "is not among the changes from BASE to OTHER as they are now (one of them changed since it was listed, or the parts or glyphs differ): nothing was written",
    )?;
    let (merged, warnings) = apply::apply(p.command(), &base, &other, &d, &chosen)?;
    merged.check().map_err(|e| EngineError::Interaction(format!("the merged source would not be a consistent font ({e}): nothing was written")))?;
    if req.no_clobber && !req.in_place && glyphcraft_format::output::exists(&out_path) {
        return Err(EngineError::Io(format!("{} exists and noClobber is set", out_path.display())));
    }
    let saved = crate::io::save(&merged, &out_path, format)?;
    let applied: Vec<&str> = chosen.iter().map(|c| c.id.as_str()).collect();
    let mut reply = json!({ "applied": applied, "output": out_path.to_string_lossy(), "format": format.name(), "losses": saved.losses });
    report_warnings(&mut reply, warnings);
    Ok(reply)
}

#[cfg(target_arch = "wasm32")]
fn diff(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Unsupported("comparing source files by path in the browser".into()))
}

#[cfg(target_arch = "wasm32")]
fn merge(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Unsupported("merging source files by path in the browser".into()))
}

#[cfg(target_arch = "wasm32")]
fn compare_with_file(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Unsupported("comparing the document with a source file by path in the browser".into()))
}

#[cfg(target_arch = "wasm32")]
fn merge_from_file(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Unsupported("merging from a source file by path in the browser".into()))
}

/// The compiled font at `r`; `None` for a source and for an open document.
fn compiled_file(r: &str, open_document: bool) -> Result<Option<glyphcraft_tables::sfnt::SfntFont>> {
    #[cfg(not(target_arch = "wasm32"))]
    if !open_document && let Some(input) = super::file_io::read_unless_folder(std::path::Path::new(r))?.filter(|i| i.kind.is_font()) {
        return super::file_io::input_font(&input.bytes, 0).map(Some);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (r, open_document);
    Ok(None)
}

/// The open document `r`, the parameter `what`, names, else a file read from `r`; with the open
/// document's id.
fn font_ref(s: &Session, p: &Params, what: &str, r: &str) -> Result<(Arc<Font>, Option<u64>)> {
    if let Some(d) = super::shared::open_document(s, p, what, r)? {
        return Ok((d.font.clone(), Some(d.id)));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (font, _) = crate::io::open(std::path::Path::new(r), None)?;
        Ok((Arc::new(font), None))
    }
    #[cfg(target_arch = "wasm32")]
    Err(EngineError::Io(format!("no open document is called `{r}`")))
}

fn compare_glyphs(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.compareGlyphs", p)?;
    let (a, a_doc) = font_ref(s, &p, "a", p.str("a")?)?;
    let (b, b_doc) = font_ref(s, &p, "b", p.str("b")?)?;
    let mut what = What::default();
    let (mut bitmaps, mut substitutions, mut positioning) = (false, false, false);
    match p.opt_strings("what")? {
        None => what = What { glyph_set: true, outlines: true, names: true },
        Some(items) => {
            for item in items {
                match item {
                    "glyphSet" => what.glyph_set = true,
                    "outlines" => what.outlines = true,
                    "names" => what.names = true,
                    "bitmaps" => bitmaps = true,
                    "substitutions" => substitutions = true,
                    "positioning" => positioning = true,
                    other => {
                        return Err(
                            p.bad(format!("unknown comparison `{other}`: use glyphSet, outlines, names, bitmaps, substitutions or positioning"))
                        );
                    }
                }
            }
        }
    }
    let given = tolerance(&p)?;
    let near = match p.opt_str("outlineMatch")? {
        None => given.is_some(),
        Some("exact") => false,
        Some("near") => true,
        Some(other) => return Err(p.bad(format!("`outlineMatch` must be \"exact\" or \"near\", got \"{other}\""))),
    };
    let tol = if near { given.unwrap_or(DEFAULT_NEAR_TOLERANCE) } else { 0.0 };
    let inlined = p.bool_or("acceptInlinedComponents", false)?;
    let to_background = p.bool_or("differencesToBackground", false)?;
    if to_background && (a_doc.is_none() || a_doc != s.active().map(|d| d.id)) {
        return Err(p.bad("differencesToBackground needs `a` to be the active document"));
    }
    let report = compare::compare_glyphs(&a, &b, what, tol, inlined)?;
    let bitmap_rows = if bitmaps { compare_extra::compare_bitmaps(&a, &b)? } else { Vec::new() };
    let layout = if substitutions || positioning {
        let options = |r: &str, doc: Option<u64>| match doc {
            Some(id) => s.documents().iter().find(|d| d.id == id).map(super::compile::document_options).unwrap_or_default(),
            None => super::compile::source_options(Some(std::path::Path::new(r)), &Default::default()),
        };
        let (ra, rb) = (p.str("a")?, p.str("b")?);
        let side_a = compare_layout::Input { font: &a, options: options(ra, a_doc), file: compiled_file(ra, a_doc.is_some())? };
        let side_b = compare_layout::Input { font: &b, options: options(rb, b_doc), file: compiled_file(rb, b_doc.is_some())? };
        Some(compare_layout::compare(side_a, side_b, substitutions, positioning)?)
    } else {
        None
    };
    let mut reply = json!({
        "same": report.only_a.is_empty()
            && report.only_b.is_empty()
            && report.outlines.is_empty()
            && report.names.is_empty()
            && bitmap_rows.is_empty()
            && layout.as_ref().is_none_or(|l| l.substitutions.is_empty() && l.positioning.is_empty()),
        "onlyInA": report.only_a,
        "onlyInB": report.only_b,
        "outlines": report.outlines.iter().map(|(g, m, ..)| json!({ "glyph": g, "master": m })).collect::<Vec<_>>(),
        "names": report.names.iter().map(|(g, x, y)| json!({ "glyph": g, "a": x, "b": y })).collect::<Vec<_>>(),
    });
    if let Value::Object(m) = &mut reply {
        if bitmaps {
            m.insert("bitmaps".into(), Value::Array(bitmap_rows));
        }
        if let Some(layout) = layout {
            m.insert("mastersCompared".into(), json!(layout.masters));
            if substitutions {
                m.insert("substitutions".into(), Value::Array(layout.substitutions));
                m.insert("skippedLookups".into(), json!(layout.skipped));
            }
            if positioning {
                m.insert("positioning".into(), Value::Array(layout.positioning));
            }
            if !layout.warnings.is_empty() {
                m.insert("warnings".into(), json!(layout.warnings));
            }
        }
    }
    if to_background {
        let mut names: Vec<String> = Vec::new();
        for (glyph, ..) in &report.outlines {
            if names.last() != Some(glyph) {
                names.push(glyph.clone());
            }
        }
        let locked = skip_locked(s.font()?, &mut names);
        let copied = s.edit("Compare Glyphs", |font| {
            let mut n = 0usize;
            for (glyph, _, master_a, j, master_b) in &report.outlines {
                if font.glyph(glyph).is_some_and(|g| g.info.locked) {
                    continue;
                }
                let Some(shapes) = compare::glyph_at(&b, *j).and_then(|g| g.layer(master_b)).map(|l| l.shapes.clone()) else { continue };
                let Some(mut g) = font.glyphs.get_mut(glyph) else { continue };
                let Some(layer) = g.layer_mut(master_a) else { continue };
                layer.info.background.get_or_insert_with(Default::default).shapes = shapes;
                n += 1;
            }
            Ok(n)
        })?;
        if let Value::Object(m) = &mut reply {
            m.insert("copiedToBackground".into(), json!(copied));
        }
        report_locked(&mut reply, locked);
    }
    Ok(reply)
}
