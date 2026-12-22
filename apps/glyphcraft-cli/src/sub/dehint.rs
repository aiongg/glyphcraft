//! `glyphcraft-cli dehint` (M12.27, M10.36): one `hints.remove` run per input, compiled font or
//! source.

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Map, Value, json};

use crate::args::{self, OptSpec};
use crate::io::{Outcome, batch, batch_outcome, execute, note, out, out_json_line, usage, warn};

use super::Subcommand;
use super::autohint::{derived_output, judged, one_of, refuse_shared_outputs, refuse_unnamed_output};

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "dehint", summary: "Remove hints and instructions", usage: USAGE, options: OPTIONS, actions: &[], run };

const USAGE: &str = "\
  glyphcraft-cli dehint INPUT... [--glyphs LIST] [--keep-font-hints] [--hinting-tables TAG,...] [-o OUT]
      Remove CFF stems, hint masks and flex, or TrueType instructions, from compiled fonts.
      Without a glyph selection the font-wide hinting data goes too: the CFF zones and stems,
      or the TrueType font programs, cvt, hdmx, VDMX and LTSH, the maxp hinting limits and the
      GPOS device tables. From a source, remove the PostScript hints of every layer and the
      TrueType instructions of the main master and, with a discrete axis, of the hint master of
      each other value; its zones, stems and font-wide TrueType data stay. Each output is INPUT.dehinted.EXT unless -o, --output-dir or --in-place says
      otherwise.
";

/// The options, as data (M12.27).
const OPTIONS: &[OptSpec] = &[
    OptSpec::list("glyphs", "SELECTOR", "", "remove hints only from these glyphs (font-wide data is then kept)"),
    OptSpec::list("exclude-glyphs", "SELECTOR", "", "leave these glyphs' hints alone (font-wide data is then kept)"),
    OptSpec::switch("keep-font-hints", false, "keep CFF zones and stems, or the TrueType fpgm, prep, cvt and cvar (compiled fonts)"),
    OptSpec::list("hinting-tables", "TAG", DEFAULT_HINTING_TABLES, "font-wide tables to delete (compiled fonts)"),
    OptSpec::switch("keep-flex", false, "keep flex in CFF outlines (compiled fonts)"),
    OptSpec::value(
        "gasp",
        "keep|smooth|remove",
        "keep",
        "leave gasp alone, replace it with one smoothing range for all sizes, or delete it (compiled fonts)",
    ),
    OptSpec::value("output", "OUT", "", "the output file (one input only)").short('o'),
    OptSpec::value("output-dir", "DIR", "", "the folder outputs go into"),
    OptSpec::switch("in-place", false, "replace each input"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection"),
    super::TIMESTAMP,
    OptSpec::switch("json", false, "print one JSON result per input"),
];

/// The tables `--hinting-tables` names when not given.
const DEFAULT_HINTING_TABLES: &str = "cvt,cvar,fpgm,prep,hdmx,VDMX";

fn run(args: &[String]) -> Outcome {
    let parsed = args::parse(OPTIONS, args)?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    if parsed.positional.is_empty() {
        return Err(usage(super::help(&SUBCOMMAND)));
    }
    if parsed.value("output").is_some() && parsed.positional.len() > 1 {
        return Err(usage("-o names one output: give one input, or use --output-dir"));
    }
    let (output, dir, in_place) = (parsed.value("output"), parsed.value("output-dir"), parsed.switch("in-place"));
    if usize::from(output.is_some()) + usize::from(dir.is_some()) + usize::from(in_place) > 1 {
        return Err(usage("give one of -o, --output-dir and --in-place"));
    }
    one_of(&parsed, "gasp", &["keep", "smooth", "remove"])?;
    refuse_unnamed_output(&parsed)?;
    if output.is_none() {
        let face = parsed.value("face");
        let written = |i: &String| if in_place { PathBuf::from(i) } else { derived_output(i, face, dir, ".dehinted") };
        refuse_shared_outputs(&parsed.positional, &parsed.positional.iter().map(written).collect::<Vec<_>>())?;
    }
    let mut params = Map::new();
    for (key, name) in [("glyphs", "glyphs"), ("excludeGlyphs", "exclude-glyphs")] {
        if !parsed.list(name).is_empty() {
            params.insert(key.into(), json!(parsed.list(name)));
        }
    }
    params.insert("keepFontHints".into(), json!(parsed.switch("keep-font-hints")));
    params.insert("hintingTables".into(), json!(parsed.list("hinting-tables")));
    params.insert("keepFlex".into(), json!(parsed.switch("keep-flex")));
    if let Some(gasp) = parsed.value("gasp") {
        params.insert("gasp".into(), json!(gasp));
    }
    for (key, name) in [("output", "output"), ("outputDir", "output-dir")] {
        if let Some(v) = parsed.value(name) {
            params.insert(key.into(), json!(v));
        }
    }
    params.insert("inPlace".into(), json!(parsed.switch("in-place")));
    params.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    if let Some(face) = parsed.value("face") {
        params.insert("face".into(), face.parse::<u64>().map(Value::from).unwrap_or_else(|_| json!(face)));
    }
    super::timestamp(&parsed, &mut params)?;
    let jobs = parsed.jobs()?;
    let as_json = parsed.switch("json");
    let results = batch(&parsed.positional, jobs, |input| {
        let mut p = params.clone();
        p.insert("input".into(), json!(input));
        let result = execute(&mut Session::new(), "hints.remove", &Value::Object(p)).map_err(|f| judged(&[input], f))?;
        Ok((input.to_string(), result))
    })?;
    for r in &results {
        if let Ok((input, result)) = r {
            for w in result.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                warn(&format!("{input}: {w}"));
            }
        }
        match r {
            Ok((input, result)) if as_json => out_json_line(&json!({
                "input": input,
                "output": result.get("output"),
                "warnings": result.get("warnings").cloned().unwrap_or(json!([])),
                "result": result,
            }))?,
            Ok((input, result)) => {
                let locked = result.get("locked").and_then(Value::as_array).map_or(0, Vec::len);
                if locked > 0 {
                    note(&format!("{input}: {locked} locked glyphs are left as they are"));
                }
                let removed: Vec<&str> =
                    result.get("tablesRemoved").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                out(&format!(
                    "{input} -> {}: {} glyphs changed; tables removed: {}",
                    result.get("output").and_then(Value::as_str).unwrap_or("?"),
                    result.get("glyphsChanged").and_then(Value::as_u64).unwrap_or(0),
                    if removed.is_empty() { "none".to_string() } else { removed.join(" ") }
                ))?;
            }
            Err(e) => crate::io::error(e.message()),
        }
    }
    batch_outcome(&results)
}
