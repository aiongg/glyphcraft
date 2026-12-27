//! Part of `cmd::metrics_files`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::metrics_files::*;

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_spacing::kerning::pairs::{self};
use glyphcraft_spacing::{afm, metrics_source, pfm};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "file.importMetricsFile",
        "Kerning from Metrics File…",
        ["File", "Import"],
        None,
        "{path: an AFM or PFM file (told apart by content), masters?: [master ids] (default: the first master), merge?: \"replace\"|\"addMissing\" (default replace)} merges the file's kerning pairs into the left-to-right kerning of each master as glyph–glyph pairs, as one undo step. replace: a pair the master has takes the file's value; addMissing: only pairs the master lacks are added. AFM pairs name glyphs; PFM pairs name character codes, read as Windows-1252 (a symbol font's code c as U+F000+c, then c) and found by Unicode value, with amounts scaled from the file's units per em to the font's and rounded half up. Pairs whose glyphs or codes the font lacks are left out and listed; ligature and track kerning data are not read. A master that follows another's metrics is refused → {format: \"afm\"|\"pfm\", face?, merge, pairs: pairs in the file, imported: pairs merged, masters: [{master, added, replaced, unchanged, kept}], unknownGlyphs: [names], unknownCodes: [codes]}",
        has_doc,
        import_metrics_file
    ).files(const { &[FileParam::read("path")] })]
}

#[derive(Clone, Copy, PartialEq)]
enum Merge {
    Replace,
    AddMissing,
}

impl Merge {
    fn name(self) -> &'static str {
        match self {
            Merge::Replace => "replace",
            Merge::AddMissing => "addMissing",
        }
    }
}

/// The masters to merge into: each must exist and keep its own kerning.
fn target_masters(p: &Params, font: &Font) -> Result<Vec<String>> {
    let wanted: Vec<String> = match p.opt_strings("masters")? {
        Some(list) if !list.is_empty() => list.into_iter().map(str::to_string).collect(),
        _ => vec![font.default_master()?.id.clone()],
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in wanted {
        if !seen.insert(id.clone()) {
            continue;
        }
        let master = font.master(&id).map_err(|_| p.bad(format!("the font has no master `{}`", clip(&id))))?;
        if let Some(source) = metrics_source(font, &master.id).filter(|m| m.id != master.id) {
            return Err(p.bad(format!(
                "master `{}` takes its metrics and kerning from master `{}` ({}); import into that master instead",
                master.id,
                source.id,
                font.master_label(source)
            )));
        }
        out.push(master.id.clone());
    }
    Ok(out)
}

fn import_metrics_file(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.importMetricsFile", v)?;
    let path = p.str("path")?;
    let merge = match p.opt_str("merge")? {
        None | Some("replace") => Merge::Replace,
        Some("addMissing") => Merge::AddMissing,
        Some(other) => return Err(p.bad(format!("`merge` must be replace or addMissing, got `{}`", clip(other)))),
    };
    let font = s.font()?;
    let masters = target_masters(&p, font)?;
    let bytes = load(path)?;
    let plan = plan(&p, font, &bytes)?;
    let overwrite = merge == Merge::Replace;
    let direction = Direction::Ltr;
    let per_master = s.edit("Import Kerning from Metrics File", |font| {
        let mut out = Vec::new();
        for master in &masters {
            let paste = pairs::plan_paste(font, direction, master, &plan.pairs);
            let conflicts = paste.conflicts.len();
            if !paste.added.is_empty() || (overwrite && conflicts > 0) {
                pairs::apply_paste(direction.table_mut(Arc::make_mut(&mut font.kerning)), direction, master, &plan.pairs, &paste, overwrite);
            }
            let (replaced, kept) = if overwrite { (conflicts, 0) } else { (0, conflicts) };
            out.push(json!({
                "master": master,
                "added": paste.added.len(),
                "replaced": replaced,
                "unchanged": paste.unchanged.len(),
                "kept": kept,
            }));
        }
        Ok(out)
    })?;
    let mut result = json!({
        "format": plan.format,
        "merge": merge.name(),
        "pairs": plan.in_file,
        "imported": plan.pairs.len(),
        "masters": per_master,
        "unknownGlyphs": plan.unknown_glyphs,
        "unknownCodes": plan.unknown_codes,
    });
    if let (Some(face), Some(obj)) = (plan.face, result.as_object_mut()) {
        obj.insert("face".into(), json!(face));
    }
    Ok(result)
}
