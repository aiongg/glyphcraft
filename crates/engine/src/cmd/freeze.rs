//! `font.freezeFeatures` (H10.cli.1; `glyphcraft_tables::freeze`): a compiled font whose `cmap`
//! points each character at the glyph chosen `GSUB` features give it.
//!
//! Whole-file command, as [`super::file_io`] describes: paths in, the input never changed, the
//! output written atomically, a refusal on the web. `reportOnly` runs the freeze and answers what
//! it would remap without writing anything.

use std::path::PathBuf;

use glyphcraft_tables::freeze::{FreezeOptions, default_suffix, freeze_features};
use glyphcraft_tables::{TableOrder, WriteOptions};
use serde_json::{Value, json};

use super::dehint::face_index;
use super::file_io::{self, OutputRequest};
use super::stamp::Stamp;
use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// Most items one list parameter (`features`, `replaceNames`) may hold.
const MAX_LIST_ITEMS: usize = 1_024;

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "font.freezeFeatures",
        "Freeze Features",
        [],
        None,
        "{font: path, face?: int|name, features: [tag]|\"tag,tag\", script?: tag (default latn, else DFLT), lang?: tag (default: the script's default language system), suffix?: bool (add a suffix to the family names), useSuffix?: string (the suffix; default the feature tags), replaceNames?: [\"search/replace\"]|\"search/replace,…\", info?: bool (add the frozen features to the version string and unique ID), zapNames?: bool (post version 3, no glyph names), reportOnly?: bool (write nothing), timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool (not on a collection of several fonts), noClobber?: bool} each character whose glyph the chosen features substitute (single substitutions, the first choice of alternates, lookups chained in order) is mapped to the substitute in every cmap subtable → {output, script, language, lookups, remapped: [{codepoint, from, to}], skipped, namesChanged}",
        always,
        freeze
    )
    .files(const { &[FileParam::read("font"), FileParam::write("output"), FileParam::write("outputDir")] })
    .writes_files()]
}

fn freeze(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.freezeFeatures", v)?;
    let input = PathBuf::from(p.str("font")?);
    let request = OutputRequest::from_params(&p)?;
    let report_only = p.bool_or("reportOnly", false)?;
    let features = list_param(&p, "features")?.ok_or_else(|| p.bad("`features` is required: the feature tags to freeze"))?;
    let use_suffix = p.opt_str("useSuffix")?.map(str::to_string);
    // A custom suffix implies `suffix`.
    let suffix =
        if p.bool_or("suffix", false)? || use_suffix.is_some() { Some(use_suffix.unwrap_or_else(|| default_suffix(&features))) } else { None };
    let mut replace_names = Vec::new();
    for pair in list_param(&p, "replaceNames")?.unwrap_or_default() {
        let Some((search, replace)) = pair.split_once('/') else {
            return Err(p.bad(format!("`replaceNames` items take the form search/replace, got `{pair}`")));
        };
        replace_names.push((search.to_string(), replace.to_string()));
    }
    let options = FreezeOptions {
        features,
        script: p.opt_str("script")?.map(str::to_string),
        lang: p.opt_str("lang")?.map(str::to_string),
        suffix,
        replace_names,
        info: p.bool_or("info", false)?,
        zap_names: p.bool_or("zapNames", false)?,
    };

    let file = file_io::read_input(&input)?;
    if !file.kind.is_font() {
        return Err(EngineError::Unsupported(format!("freezing features in {}: give a compiled font", input.display())));
    }
    if !report_only {
        file_io::check_in_place(&file, &request)?;
    }
    let face = face_index(&p, &file.bytes)?;
    let font = crate::cmd::file_io::input_font(&file.bytes, face)?;
    let mut frozen = freeze_features(&font, &options)?;
    Stamp::from_params(&p)?.apply(&font, &mut frozen.font);

    let output = if report_only {
        Value::Null
    } else {
        let sfnt = glyphcraft_tables::write(&frozen.font, &WriteOptions { order: TableOrder::Keep })?;
        let bytes = file_io::in_container(&file, &request, sfnt)?;
        let extension = file_io::plain_extension(file.kind, frozen.font.is_cff());
        let path = file_io::output_path(&input, &request, ".frozen", extension)?;
        file_io::write_output(&path, &bytes, &request)?;
        json!(path.display().to_string())
    };
    let remapped: Vec<Value> = frozen.remapped.iter().map(|r| json!({ "codepoint": r.codepoint, "from": r.from, "to": r.to })).collect();
    Ok(json!({
        "output": output,
        "script": frozen.script,
        "language": frozen.language,
        "lookups": frozen.lookups,
        "remapped": remapped,
        "skipped": frozen.skipped,
        "namesChanged": frozen.names_changed,
    }))
}

/// A list given as an array of strings or as one comma-separated string; `None` when absent.
fn list_param(p: &Params<'_>, key: &str) -> Result<Option<Vec<String>>> {
    let items: Vec<String> = match p.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) => s.split(',').map(str::trim).filter(|w| !w.is_empty()).map(str::to_string).collect(),
        Some(Value::Array(a)) => {
            a.iter().map(|v| v.as_str().map(str::to_string).ok_or_else(|| p.bad(format!("`{key}` items must be strings")))).collect::<Result<_>>()?
        }
        Some(_) => return Err(p.bad(format!("`{key}` must be a string or a list of strings"))),
    };
    if items.len() > MAX_LIST_ITEMS {
        return Err(p.bad(format!("`{key}` lists more than {MAX_LIST_ITEMS} items")));
    }
    Ok(Some(items))
}
