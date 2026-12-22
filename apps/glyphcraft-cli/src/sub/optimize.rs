//! `glyphcraft-cli optimize` (M12.26): one `font.optimize` run per input.

use std::path::Path;

use glyphcraft_engine::Session;
use serde_json::{Map, Value, json};

use crate::args::{self, Aside, OptSpec};
use crate::io::{Failure, Outcome, batch, batch_outcome, execute, out, out_json_line, usage};

use super::Subcommand;
use super::collection::{check_stdin, distinct_outputs, keep_inputs, report_errors};

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "optimize", summary: "Make a font smaller without changing what it does", usage: USAGE, options: OPTIONS, actions: &[], run };

const USAGE: &str = "\
  glyphcraft-cli optimize FONT... [--for size|speed] [--subroutinize | --desubroutinize] [--cff-widths] [--charstrings specialize|generalize] [--gpos-compaction N] [--varstore] [--gvar-iup] [options] [-o OUT]
      Re-encode compiled fonts more compactly without changing how they draw or shape. Without
      an optimisation named, the CFF default and nominal widths are chosen again, CFF and CFF2
      charstrings are subroutinised, gvar deltas are optimised, the GDEF variation store is
      merged and COLR layers are shared; naming optimisations runs only those, and --no-STEP
      leaves one out (--no-subroutinize). A step that would not make a table smaller is not applied. Each output is INPUT.optimized.EXT unless
      -o, --output-dir or --in-place says otherwise; --report only measures.
      --gpos-compaction 1 to 9 splits class-kerning subtables (default 0: left alone).
      --drop-implied-oncurves runs only when named: it renumbers points, so glyphs whose
      points instructions, composites, anchors or carets number keep them.
      --charstrings rewrites CFF and CFF2 charstrings with the compact operators (specialize)
      or with rmoveto, rlineto and rrcurveto only (generalize), even when the table grows.
      --for speed expands CFF and CFF2 subroutines and writes every gvar delta, with no size
      step; it takes no other optimisation.
";

/// The options, as data (M12.26).
const OPTIONS: &[OptSpec] = &[
    OptSpec::value("for", "size|speed", "size", "smallest file, or structures that are cheaper to read"),
    OptSpec::switch("subroutinize", false, "move repeated CFF and CFF2 charstring fragments into subroutines"),
    OptSpec::value("max-subrs", "N", "", "at most N subroutines in one INDEX (implies --subroutinize)"),
    OptSpec::switch("desubroutinize", false, "expand every subroutine"),
    OptSpec::value("charstrings", "specialize|generalize", "", "rewrite charstrings with the compact operators, or the general ones only"),
    OptSpec::switch("cff-widths", false, "choose defaultWidthX and nominalWidthX again (--cff-widths=exhaustive is the same: the search is exact)")
        .or_value(),
    OptSpec::value("gpos-compaction", "N", "", "0 leaves class kerning as it is; 1 to 9 split class-kerning subtables"),
    OptSpec::switch("varstore", false, "merge and re-pack the item variation store (--varstore=QUANTUM rounds deltas first)").or_value(),
    OptSpec::switch("gvar-iup", false, "drop gvar deltas that interpolation reproduces (--no-gvar-iup writes every delta)"),
    OptSpec::switch("drop-implied-oncurves", false, "remove on-curve points midway between their off-curve neighbours"),
    OptSpec::switch("colr-layer-reuse", false, "share identical COLR layer sequences"),
    OptSpec::switch("canonical-order", false, "write the tables in the recommended order"),
    OptSpec::switch("report", false, "only measure: print the sizes without writing"),
    OptSpec::value("output", "OUT", "", "the output file (one input only)").short('o'),
    OptSpec::value("output-dir", "DIR", "", "the folder outputs go into"),
    OptSpec::switch("in-place", false, "replace each input"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection"),
    super::TIMESTAMP,
    OptSpec::switch("json", false, "print one JSON result per input"),
];

/// The steps `--no-STEP` (or `--STEP=false`) takes out of the default run, with their engine parameters.
/// (`--no-gvar-iup` writes every delta instead.)
const OFF: [(&str, &str); 5] = [
    ("subroutinize", "subroutinize"),
    ("cff-widths", "cffWidths"),
    ("varstore", "varstore"),
    ("gvar-iup", "gvarIup"),
    ("colr-layer-reuse", "colrLayerReuse"),
];

/// The step of [`OFF`] that `arg` names, its engine parameter, and what `arg` says of it: `true`,
/// `false` or a value.
fn step_of(arg: &str) -> Option<(&'static str, &'static str, &str)> {
    let body = arg.strip_prefix("--")?;
    let (name, value) = match (body.split_once('='), body.strip_prefix("no-")) {
        (Some(given), _) => given,
        (None, Some(name)) => (name, "false"),
        (None, None) => (body, "true"),
    };
    OFF.iter().find(|(step, _)| *step == name).map(|(step, key)| (*step, *key, value))
}

/// What [`take_steps`] gives.
type Steps = (Map<String, Value>, Aside, Vec<String>);

/// What the steps of [`OFF`] on a line ask of the engine, what `--save-options` writes for those
/// with a value, and the line with each step as a plain switch, which is all the parser reads.
fn take_steps(args: &[String]) -> Result<Steps, Failure> {
    let (mut params, mut aside, mut rest) = (Map::new(), Aside::default(), Vec::with_capacity(args.len()));
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            rest.push(a.clone());
            rest.extend(it.by_ref().cloned());
            break;
        }
        let Some((step, key, value)) = step_of(a) else {
            rest.push(a.clone());
            continue;
        };
        // The last of --STEP, --STEP=VALUE and --no-STEP counts.
        params.remove(key);
        aside.saved.remove(step);
        match (step, value) {
            (_, "true") => {}
            (_, "false") => {
                params.insert(key.into(), json!(false));
                rest.push(format!("--no-{step}"));
                continue;
            }
            ("cff-widths", "exhaustive") => {
                params.insert(key.into(), json!(value));
                aside.saved.insert(step.into(), value.into());
            }
            ("cff-widths", _) => return Err(usage(format!("--cff-widths takes no value but `exhaustive`, got `{value}`"))),
            ("varstore", _) => {
                let quantum = value.parse::<u64>().map_err(|_| usage(format!("--varstore=QUANTUM needs a whole number, got `{value}`")))?;
                params.insert(key.into(), json!({"quantum": quantum}));
                aside.saved.insert(step.into(), value.into());
            }
            // The parser refuses it.
            _ => {
                rest.push(a.clone());
                continue;
            }
        }
        rest.push(format!("--{step}"));
    }
    Ok((params, aside, rest))
}

fn run(args: &[String]) -> Outcome {
    let (mut params, aside, rest) = take_steps(&args::spell_out(OPTIONS, args)?)?;
    let parsed = args::parse_aside(OPTIONS, &rest, &aside)?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    if parsed.positional.is_empty() {
        return Err(usage(super::help(&SUBCOMMAND)));
    }
    if parsed.value("output").is_some() && parsed.positional.len() > 1 {
        return Err(usage("-o names one output: give one input, or use --output-dir"));
    }
    if let Some(preset) = parsed.value("for") {
        params.insert("preset".into(), json!(preset));
    }
    for (key, name) in [
        ("subroutinize", "subroutinize"),
        ("desubroutinize", "desubroutinize"),
        ("cffWidths", "cff-widths"),
        ("varstore", "varstore"),
        ("gvarIup", "gvar-iup"),
        ("dropImpliedOncurves", "drop-implied-oncurves"),
        ("colrLayerReuse", "colr-layer-reuse"),
        ("canonicalOrder", "canonical-order"),
        ("report", "report"),
        ("inPlace", "in-place"),
        ("noClobber", "no-clobber"),
    ] {
        if parsed.switch(name) && !params.contains_key(key) {
            params.insert(key.into(), json!(true));
        }
    }
    for (key, name) in [("maxSubrs", "max-subrs"), ("gposCompaction", "gpos-compaction")] {
        if let Some(v) = parsed.value(name) {
            let n = v.parse::<u64>().map_err(|_| usage(format!("--{name} needs a whole number, got `{v}`")))?;
            params.insert(key.into(), json!(n));
        }
    }
    for (key, name) in [("charstrings", "charstrings"), ("output", "output"), ("outputDir", "output-dir")] {
        if let Some(v) = parsed.value(name) {
            params.insert(key.into(), json!(v));
        }
    }
    if let Some(face) = parsed.value("face") {
        params.insert("face".into(), face.parse::<u64>().map(Value::from).unwrap_or_else(|_| json!(face)));
    }
    super::timestamp(&parsed, &mut params)?;
    let as_json = parsed.switch("json");
    let inputs = &parsed.positional;
    if !parsed.switch("report") {
        check_stdin(&parsed, inputs, parsed.value("output").is_some())?;
        distinct_outputs(&parsed, inputs, |i| Path::new(i).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())?;
    }

    let _inputs = keep_inputs(&parsed, inputs);
    let results = batch(inputs, parsed.jobs()?, |input| {
        let mut p = params.clone();
        p.insert("font".into(), json!(input));
        let result = execute(&mut Session::new(), "font.optimize", &Value::Object(p))?;
        Ok((input.to_string(), result))
    })?;
    for r in &results {
        match r {
            Ok((input, result)) if as_json => {
                let outputs: Vec<&Value> = result.get("output").filter(|o| !o.is_null()).into_iter().collect();
                out_json_line(&json!({"input": input, "outputs": outputs, "result": result}))?;
            }
            Ok((input, result)) => out(&summary(input, result))?,
            Err(_) => {}
        }
    }
    report_errors(inputs, &results);
    batch_outcome(&results)
}

/// One input's result as text: the sizes, each step, then the notes.
fn summary(input: &str, result: &Value) -> String {
    let n = |v: &Value, key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0);
    let target = result.get("output").and_then(Value::as_str).map_or_else(|| "(report)".to_string(), |o| format!("-> {o}"));
    let mut text = format!("{input} {target}: {} -> {} bytes", n(result, "bytesBefore"), n(result, "bytesAfter"));
    for s in result.get("steps").and_then(Value::as_array).into_iter().flatten() {
        let step = s.get("step").and_then(Value::as_str).unwrap_or("?");
        let table = s.get("table").and_then(Value::as_str).unwrap_or("?").trim_end();
        let kept = if s.get("applied") == Some(&json!(true)) { "" } else { " (not applied)" };
        text.push_str(&format!("\n  {step} {table}: {} -> {} bytes{kept}", n(s, "before"), n(s, "after")));
    }
    for note in result.get("notes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        text.push_str(&format!("\n  note: {note}"));
    }
    text
}
