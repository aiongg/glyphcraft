//! `document.takeFrom`: letters and kerning pairs of another font, or of an earlier state of this one, taken into the
//! document as one undo step ([`crate::other_font`]).

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::{Font, MAX_GLYPHS, is_ufo_family};
use glyphcraft_spacing::kerning::Side;
use serde_json::{Value, json};

use super::common::{locked_entry, report_locked};
use super::kerning_group_edits::{Along, Version, keep_all_own_values};
use super::merged_layers::{left_out, off_axis, stayed_behind, unpinned};
use super::shared::{direction, document_index, editable_master};
use super::*;
use crate::assets::{ImageBase, carry_image_paths};
use crate::other_font::{KernPair, Matched, Parts, at_units_per_em};
use crate::params::Params;

/// Most pairs one call takes.
const MAX_PAIRS: usize = 100_000;

const LETTERS: &str = "Take Glyphs from Another Version";
/// Glyphs of another font that the document lacked.
const ADDED: &str = "Add Glyphs from Another Font";
const KERNING: &str = "Take Kerning from Another Version";
const BOTH: &str = "Take from Another Version";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "document.takeFrom",
            "Take from Another Version",
            [],
            None,
            "{path?: path, sourceDocument?: title|path|reference, version?: string, glyphs?: [name], onExisting?: \"replace\"|\"keep\" (default \"replace\"), parts?: bool|\"missing\" (default true), pairs?: [{left: glyph name or \"@group\", right: glyph name or \"@group\", direction?: \"ltr\"|\"rtl\"|\"vertical\" (default \"ltr\")}], master?: master id (default: every master both fonts have)} take glyphs and kerning pairs over from another font into the active document, as one undo step. The other font is the file at path (a source or a compiled font), the open font sourceDocument names (as it is now, unsaved changes included), the version of this document file.listVersions named, or, with none of them, the document as it was last saved or opened; it is only read, and brought to the document's units per em. glyphs: names as the other font has them; a glyph goes to the one of the same name here, else to the one with its character, and one the document lacks is added after the glyph it followed. onExisting: with \"keep\" a glyph the document has, under its name or its character, stays as it is and is listed under existing. parts: the glyphs they are made of come along where they differ at a master or are missing; with \"missing\", and with onExisting \"keep\", only those the document lacks, and the others stay as they are. Components that do not stand where automatic alignment would put them stay in place; the glyphs built from a taken one follow it, but one that already looks as it does there, and that following would change, stays as it is. pairs: sides as the document names them, in logical order as in kerning.setPair; a pair gets the value it has there, or is removed where it has none, and a group no glyph has here goes back to the glyphs that had it. master: only at this master of the document; a glyph that is added gets every master. From a version or the saved document, taking a glyph at every master brings back its metrics keys and other layers too, with the glyphs those are made of; an intermediate layer that comes back where another source of the glyph stands by now, as a master added since, is left out of interpolation, as glyph.setSourceActive does it, with a warning. From another font a glyph that is added brings its smart poles, color layers and bitmaps, its intermediate and alternate layers where the axes of the two fonts go together, and no kept versions or layers to draw on; what is left out of the intermediate and alternate layers is a warning. A component that is drawn from a layer there which does not come follows the layer it is on, and locations of components and interpolation curves are left out on an axis that does not go together in the two fonts, each with a warning. A master that goes with none there, or with one that has no drawing of the glyph, gets the drawing of the first master there that has one. A locked glyph stays as it is and is listed. The reply names the glyphs taken, the parts that came along, those of both the document lacked, and how many pairs changed. Refused, and nothing changes: no glyphs and no pairs, a glyph the other font lacks, a pair neither font has, a pair with a value for a glyph the document lacks and that is not taken too, a master without a counterpart, an added glyph that would have more than 4096 layers → {glyphs: [name], parts: [name], added: [name], pairs: number, existing?: [name], skipped?: [{glyph, reason}], warnings?: [string]}",
            has_doc,
            take_from
        )
        .files(const { &[FileParam::read("path")] }),
    ]
}

/// The file of the version `id` of a document.
#[cfg(not(target_arch = "wasm32"))]
fn version_file(s: &Session, p: &Params, id: &str) -> Result<PathBuf> {
    let dir = s.versions_dir_any().ok_or_else(|| p.bad("this session keeps no versions"))?;
    crate::versions::path_of(dir, id).map_err(|e| p.bad(e))
}

#[cfg(target_arch = "wasm32")]
fn version_file(_: &Session, _: &Params, _: &str) -> Result<PathBuf> {
    Err(crate::EngineError::Unsupported("versions of a file on disk in the browser".into()))
}

/// `then`, a font of another document, with its images and masks written as `into` reads them.
fn for_document(then: Arc<Font>, from: &ImageBase, into: &crate::DocState) -> Arc<Font> {
    let mut copy = None;
    if !is_ufo_family(into.font.source.format)
        && let Some(mut keyed) = crate::image_carry::keyed(&then)
    {
        crate::image_carry::settle_on_disk(&mut keyed, from.path.as_deref());
        copy = Some(keyed);
    }
    let mut out = copy.unwrap_or_else(|| Font::clone(&then));
    carry_image_paths(&mut out, from, &ImageBase::of(into));
    super::paste_scale::keep_masks(&mut out, &into.font);
    Arc::new(out.scans_apart(&into.font, None).unwrap_or(out))
}

/// The other font, its axes numbered as in the document, and whether it is the document's own at another time.
fn other(s: &Session, p: &Params) -> Result<(Arc<Font>, bool)> {
    let doc = s.doc()?;
    let units = doc.font.units_per_em;
    // In the numbers of the document its places can be taken: its own earlier state has them, any other font counts for itself.
    let numbered = |then: Arc<Font>, state: bool| {
        let to = if state { then.for_state(&doc.font) } else { then.with_ids_of(&[&*doc.font]) };
        match to {
            Cow::Owned(font) => Arc::new(font),
            Cow::Borrowed(_) => Arc::clone(&then),
        }
    };
    // A position would mean another font when the step runs again.
    let document = p.opt_str("sourceDocument")?;
    let (path, version) = (p.opt_str("path")?, p.opt_str("version")?);
    if [path.is_some(), version.is_some(), document.is_some()].into_iter().filter(|given| *given).count() > 1 {
        return Err(p.bad("give one of `path`, `sourceDocument` and `version`"));
    }
    if let Some(document) = document {
        let there = s.documents().get(document_index(s, p, "sourceDocument", &document.into())?).ok_or(crate::EngineError::NoDocument)?;
        if there.id == doc.id {
            return Err(p.bad("`sourceDocument` is the font the glyphs would go into: name another open one"));
        }
        let then = at_units_per_em(Arc::clone(&there.font), units)?.0;
        return Ok((numbered(for_document(then, &ImageBase::of(there), doc), false), false));
    }
    match (path, version) {
        (Some(path), _) => {
            let then = s.other_font(Path::new(path), units)?.font;
            let from = ImageBase::of_file(Path::new(path), &then);
            Ok((numbered(for_document(then, &from, doc), false), false))
        }
        (None, Some(id)) => Ok((numbered(s.other_font(&version_file(s, p, id)?, units)?.font, false), true)),
        (None, None) => Ok((numbered(at_units_per_em(doc.saved_whole(), units)?.0, true), true)),
    }
}

/// `glyphs`: names of `then`, each once.
fn glyphs<'p>(p: &Params<'p>, then: &Font) -> Result<Vec<&'p str>> {
    let mut names = p.opt_strings("glyphs")?.unwrap_or_default();
    if names.len() > MAX_GLYPHS {
        return Err(p.bad(format!("`glyphs` holds {} names; at most {MAX_GLYPHS} are allowed", names.len())));
    }
    if let Some(name) = names.iter().find(|n| then.glyph(n).is_none()) {
        return Err(p.bad(format!("`glyphs`: the other font has no glyph `{name}`")));
    }
    let mut seen = HashSet::new();
    names.retain(|n| seen.insert(*n));
    Ok(names)
}

/// `pairs`, each once. Which of them there are is known by their names alone, so a group may have any name a file gave it.
fn pairs(p: &Params) -> Result<Vec<KernPair>> {
    let list = p.opt_array("pairs")?.map(Vec::as_slice).unwrap_or_default();
    if list.len() > MAX_PAIRS {
        return Err(p.bad(format!("`pairs` holds {} pairs; at most {MAX_PAIRS} are allowed", list.len())));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let one = Params::new("document.takeFrom", item)?;
        let side = |key: &str| -> Result<Side> {
            let text = one.str(key)?;
            Ok(text.strip_prefix('@').map_or_else(|| Side::Glyph(text.to_string()), |group| Side::Group(group.to_string())))
        };
        let pair = KernPair { direction: direction(&one)?, first: side("left")?, second: side("right")? };
        if seen.insert(pair.clone()) {
            out.push(pair);
        }
    }
    Ok(out)
}

fn take_from(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.takeFrom", p)?;
    let now = Arc::clone(&s.doc()?.font);
    let pairs = pairs(&p)?;
    let only = match p.opt_str("master")? {
        Some(_) if !pairs.is_empty() => Some(editable_master(&p, &now)?),
        Some(id) => Some(now.master(id).map(|m| m.id.clone()).map_err(|_| p.bad(format!("the font has no master `{id}`")))?),
        None => None,
    };
    let with = match p.get("parts") {
        Some(Value::String(word)) if word == "missing" => Parts::Missing,
        Some(Value::String(_)) => return Err(p.bad("`parts` is true, false or \"missing\"")),
        _ if p.bool_or("parts", true)? => Parts::Differing,
        _ => Parts::Leave,
    };
    let (then, kin) = other(s, &p)?;
    let mut glyphs = glyphs(&p, &then)?;
    let keeps = match p.opt_str("onExisting")? {
        None | Some("replace") => false,
        Some("keep") => true,
        Some(other) => return Err(p.bad(format!("`onExisting` is \"replace\" or \"keep\", not \"{other}\""))),
    };
    // A part the font has is one of its glyphs, which stay as they are.
    let with = if keeps && with == Parts::Differing { Parts::Missing } else { with };
    if glyphs.is_empty() && pairs.is_empty() {
        return Err(p.bad("name the glyphs or the pairs to take, in `glyphs` or `pairs`"));
    }
    let matched = Matched::of(&now, &then);
    if let Some(id) = &only
        && !matched.masters.iter().any(|(here, _)| here == id)
    {
        return Err(p.bad(format!("the other font has no master that goes with `{id}`")));
    }
    let existing: Vec<&str> =
        if keeps { glyphs.iter().filter_map(|n| now.glyph(matched.name_here(n))).map(|g| g.name.as_str()).collect() } else { Vec::new() };
    if keeps {
        glyphs.retain(|n| now.glyph(matched.name_here(n)).is_none());
        if glyphs.is_empty() && pairs.is_empty() {
            return Ok(json!({"glyphs": [], "parts": [], "added": [], "pairs": 0, "existing": existing}));
        }
    }
    let data = s.glyph_data()?;
    let plan = matched.plan(&data, glyphs.iter().copied(), with, only.as_deref(), kin);
    let added = matched.added(&plan);
    if now.glyphs.len().saturating_add(added.len()) > MAX_GLYPHS {
        return Err(p.bad(format!("the font would have more than {MAX_GLYPHS} glyphs")));
    }
    let writes = matched.pairs(&pairs, only.as_deref(), &added).map_err(|e| p.bad(e))?;
    let label = match (plan.letters.is_empty(), writes.changed == 0) {
        (false, true) if !kin && added.len() == plan.letters.len().saturating_add(plan.along.len()) => ADDED,
        (false, true) => LETTERS,
        (true, _) => KERNING,
        (false, false) => BOTH,
    };
    let taken = s.edit_told(label, |font, told| {
        let before = font.clone();
        let mut taken = matched.take(font, &data, &plan, only.as_deref(), kin).map_err(|e| p.bad(e))?;
        told.done = std::mem::take(&mut taken.done);
        writes.write(font);
        let names = matched.renamed.iter().map(|(there, here)| (*here, *there)).collect();
        let version = Version { font: &then, masters: matched.masters.clone(), names };
        keep_all_own_values(p.command(), font, &before, &Along::Version(&version))?;
        Ok(taken)
    })?;
    let here = |names: &[String]| -> Vec<String> { names.iter().map(|n| matched.name_here(n).to_string()).collect() };
    let mut reply = json!({"glyphs": here(&plan.letters), "parts": here(&plan.along), "added": added, "pairs": writes.changed});
    let warnings = [stayed_behind(&taken.behind), unpinned(&taken.unpinned), off_axis(&taken.off_axis), left_out(&taken.crowded)];
    let warnings: Vec<String> = warnings.into_iter().flatten().chain(taken.images).collect();
    if let Some(o) = reply.as_object_mut() {
        if keeps {
            o.insert("existing".into(), json!(existing));
        }
        if !warnings.is_empty() {
            o.insert("warnings".into(), json!(warnings));
        }
    }
    report_locked(&mut reply, plan.locked.iter().chain(&plan.locked_parts).map(|n| locked_entry(n)).collect());
    Ok(reply)
}
