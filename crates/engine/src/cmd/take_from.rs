//! `document.takeFrom`: letters and kerning pairs of another font, or of an earlier state of this one, taken into the
//! document as one undo step ([`crate::other_font`]).

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::{Font, MAX_GLYPHS};
use glyphcraft_spacing::kerning::Side;
use serde_json::{Value, json};

use super::common::{locked_entry, report_locked};
use super::kerning_group_edits::{Along, Version, keep_all_own_values};
use super::merged_layers::left_out;
use super::shared::{direction, editable_master};
use super::*;
use crate::other_font::{KernPair, Matched, at_units_per_em};
use crate::params::Params;

/// Most pairs one call takes.
const MAX_PAIRS: usize = 100_000;

const LETTERS: &str = "Take Glyphs from Another Version";
const KERNING: &str = "Take Kerning from Another Version";
const BOTH: &str = "Take from Another Version";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "document.takeFrom",
            "Take from Another Version",
            [],
            None,
            "{path?: path, version?: string, glyphs?: [name], parts?: bool (default true), pairs?: [{left: glyph name or \"@group\", right: glyph name or \"@group\", direction?: \"ltr\"|\"rtl\"|\"vertical\" (default \"ltr\")}], master?: master id (default: every master both fonts have)} take glyphs and kerning pairs over from another font into the active document, as one undo step. The other font is the file at path (a source or a compiled font), the version of this document file.listVersions named, or, with neither, the document as it was last saved or opened; it is only read, and brought to the document's units per em. glyphs: names as the other font has them; a glyph goes to the one of the same name here, else to the one with its character, and one the document lacks is added after the glyph it followed. parts: the glyphs they are made of come along where they differ at a master or are missing. Components that do not stand where automatic alignment would put them stay in place; the glyphs built from a taken one follow it, but one that already looks as it does there, and that following would change, stays as it is. pairs: sides as the document names them, in logical order as in kerning.setPair; a pair gets the value it has there, or is removed where it has none, and a group no glyph has here goes back to the glyphs that had it. master: only at this master of the document; a glyph that is added gets every master. From a version or the saved document, taking a glyph at every master brings back its metrics keys and other layers too, with the glyphs those are made of; an intermediate layer that comes back where another source of the glyph stands by now, as a master added since, is left out of interpolation, as glyph.setSourceActive does it, with a warning. A locked glyph stays as it is and is listed. The reply names the glyphs taken, the parts that came along, those of both the document lacked, and how many pairs changed. Refused, and nothing changes: no glyphs and no pairs, a glyph the other font lacks, a pair neither font has, a pair with a value for a glyph the document lacks and that is not taken too, a master without a counterpart → {glyphs: [name], parts: [name], added: [name], pairs: number, skipped?: [{glyph, reason}], warnings?: [string]}",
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
    match (p.opt_str("path")?, p.opt_str("version")?) {
        (Some(_), Some(_)) => Err(p.bad("give `path` or `version`, not both")),
        (Some(path), None) => Ok((numbered(s.other_font(Path::new(path), units)?.font, false), false)),
        (None, Some(id)) => Ok((numbered(s.other_font(&version_file(s, p, id)?, units)?.font, false), true)),
        (None, None) => Ok((numbered(at_units_per_em(Arc::clone(&doc.saved), units)?.0, true), true)),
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
    let with_parts = p.bool_or("parts", true)?;
    let (then, kin) = other(s, &p)?;
    let glyphs = glyphs(&p, &then)?;
    if glyphs.is_empty() && pairs.is_empty() {
        return Err(p.bad("name the glyphs or the pairs to take, in `glyphs` or `pairs`"));
    }
    let matched = Matched::of(&now, &then);
    if let Some(id) = &only
        && !matched.masters.iter().any(|(here, _)| here == id)
    {
        return Err(p.bad(format!("the other font has no master that goes with `{id}`")));
    }
    let data = s.glyph_data()?;
    let plan = matched.plan(&data, glyphs.iter().copied(), with_parts, only.as_deref(), kin);
    let added = matched.added(&plan);
    let writes = matched.pairs(&pairs, only.as_deref(), &added).map_err(|e| p.bad(e))?;
    let label = match (plan.letters.is_empty(), writes.changed == 0) {
        (false, true) => LETTERS,
        (true, _) => KERNING,
        (false, false) => BOTH,
    };
    let crowded = s.edit_told(label, |font, told| {
        let before = font.clone();
        let (done, crowded) = matched.take(font, &data, &plan, only.as_deref(), kin);
        told.done = done;
        writes.write(font);
        let names = matched.renamed.iter().map(|(there, here)| (*here, *there)).collect();
        let version = Version { font: &then, masters: matched.masters.clone(), names };
        keep_all_own_values(p.command(), font, &before, &Along::Version(&version))?;
        Ok(crowded)
    })?;
    let here = |names: &[String]| -> Vec<String> { names.iter().map(|n| matched.name_here(n).to_string()).collect() };
    let mut reply = json!({"glyphs": here(&plan.letters), "parts": here(&plan.along), "added": added, "pairs": writes.changed});
    if let (Some(warning), Some(o)) = (left_out(&crowded), reply.as_object_mut()) {
        o.insert("warnings".into(), json!([warning]));
    }
    report_locked(&mut reply, plan.locked.iter().chain(&plan.locked_parts).map(|n| locked_entry(n)).collect());
    Ok(reply)
}
