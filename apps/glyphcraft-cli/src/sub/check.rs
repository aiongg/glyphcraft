//! `glyphcraft-cli check`: runs the audit (`audit.run`) on sources and compiled fonts and prints
//! the findings; `check outlines`, `check family` and `check interpolation` run the three
//! shortcut commands with the reference tools' options (`docs/spec/21-qa.md` § 3 and § 6).
//!
//! Exit status (`audit.exitStatus`): 0 when no reported result reaches `--fail-on` (default
//! fail), 1 when one does or a check failed to run, 2 for a usage error, 3 for an input that
//! cannot be read, 4 when the run itself failed. Ignored and skipped results never count.

use std::cell::Cell;
use std::collections::HashSet;
use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use glyphcraft_engine::format::{output, write_atomic};
use glyphcraft_engine::settings_file::load_check_setup;
use glyphcraft_engine::work::{self, Report, Token};
use glyphcraft_engine::{EngineError, Session};
use serde_json::{Map, Value, json};

use crate::args::{self, OptSpec};
use crate::io::{self, Failure, Outcome, out, usage};

use super::Subcommand;
use super::autohint::{derived_output, judged, place, refuse_shared_outputs};
use super::check_cache::{self, Cache};
use super::collection::check_stdin;

pub const SUBCOMMAND: Subcommand = Subcommand {
    name: "check",
    summary: "Run quality checks on fonts and sources",
    usage: USAGE,
    options: OPTIONS,
    actions: &["outlines", "family", "interpolation"],
    run,
};

const USAGE: &str = "\
  glyphcraft-cli check [outlines|family|interpolation] INPUT... [--profile ID] [--check ID]... [--exclude ID]... [--config FILE] [--set NAME=VALUE]... [--fix]
      [-o OUT | --output-dir DIR | --in-place] [--report PATH] [--settings-dir DIR] [options]
  glyphcraft-cli check outlines INPUT... [--fix] [--no-overlap-checks] [--no-basic-checks] [--min-area N] [--tolerance N] [--glyphs LIST] [--all]
      [-o OUT | --output-dir DIR | --in-place]
      [--decimal] [--no-keep-contour-order] [--keep-original backup-layer|none] [--clear-cache]
  glyphcraft-cli check family DIR|FONT... [--tolerance N] [--menu-names] [--metrics] [--panose] [--layout] [--single LIST] [--family LIST] [--no-hints] [-l PATH]
      [--expect-url URL] [--expect-vendor ID]
  glyphcraft-cli check interpolation INPUT... [--glyphs LIST] [--tolerance F] [--kinkiness F] [--show-all] [--ignore-missing] [--master NAME]... [--report PATH]
      [--pdf PATH] [--html PATH] [--progress]
  glyphcraft-cli check interpolation INPUT... --show-graph [--json] [--report PATH]
";

/// Options every form shares: output, report and exit status.
macro_rules! common {
    () => {
        [
            OptSpec::value("format", "FORMAT", "text", "how findings are printed: text, json, markdown or html"),
            OptSpec::switch("json", false, "the same as --format json"),
            OptSpec::value("report", "PATH", "", "also write the findings to PATH, in the format its extension names"),
            OptSpec::value("min-severity", "SEVERITY", "info", "lowest severity reported: info, warn or fail"),
            OptSpec::value("fail-on", "SEVERITY", "fail", "lowest severity that makes the exit status 1: info, warn or fail"),
            OptSpec::switch("include-ignored", false, "also list findings on the source's ignore list"),
            OptSpec::switch("quiet", false, "print nothing; only the exit status tells the outcome").short('q'),
        ]
    };
}

const OPTIONS: &[OptSpec] = &{
    let c = common!();
    [
        OptSpec::value("profile", "ID", "", "profile to run; default the source's own default profile, else universal"),
        OptSpec::list("check", "ID_OR_GLOB", "", "run only matching checks (an id, a prefix ending in *, or a reference checker id); repeatable")
            .repeat(),
        OptSpec::list("exclude", "ID_OR_GLOB", "", "leave matching checks out; repeatable").repeat(),
        OptSpec::value("config", "FILE", "", "read checks, severities and thresholds from a reference checker configuration file"),
        OptSpec::list("group", "NAME", "", "run only the checks of these groups; repeatable").repeat(),
        OptSpec::list("glyphs", "SELECTOR", "", "restrict glyph-level checks to these glyphs: names, indexes, first-last ranges, /CID"),
        OptSpec::value("glyphs-file", "FILE", "", "read the glyph selection from FILE"),
        OptSpec::list("master", "ID", "", "restrict to these masters; repeatable").repeat(),
        OptSpec::list(
            "set",
            "NAME=VALUE",
            "",
            "override a threshold (CHECK.NAME) or give a project value (vendorId, fsType, allowedTables…); repeatable",
        )
        .repeat(),
        OptSpec::switch("all", false, "examine every glyph, ignoring the cache of unchanged glyphs"),
        OptSpec::switch("network", false, "allow the checks that need network access"),
        OptSpec::switch("fix", false, "after the run, apply every safe repair: a source is saved over itself, a font file is written beside itself"),
        OptSpec::switch("fix-unsafe", false, "also apply repairs that alter the design"),
        OptSpec::value("output", "PATH", "", "with --fix, write the repaired source or font to PATH").short('o'),
        OptSpec::value("output-dir", "DIR", "", "with --fix on font files, the folder the repaired fonts go into"),
        OptSpec::switch("in-place", false, "with --fix, replace the input"),
        OptSpec::switch("list", false, "print the check registry and exit"),
        OptSpec::value("describe", "ID", "", "print everything about one check and exit"),
        OptSpec::switch("profiles", false, "list the available profiles and exit"),
        OptSpec::switch("include-passed", false, "also list the checks that passed"),
        OptSpec::value("settings-dir", "DIR", "", "load the check modules turned on and the audit profiles saved in this settings folder"),
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
    ]
};

const OUTLINES: &[OptSpec] = &{
    let c = common!();
    [
        OptSpec::switch("fix", false, "repair the reported problems; a font file also needs -o, --output-dir or --in-place").short('e'),
        OptSpec::switch("error-correction-mode", false, "the same as --fix"),
        OptSpec::switch("overlap-checks", true, "run the overlap, path-direction and tiny-contour tests"),
        OptSpec::switch("basic-checks", true, "run the coincident-point, flat-curve and collinear-line tests"),
        OptSpec::value("min-area", "N", "25", "bounding-box area below which a contour of at most four nodes is tiny"),
        OptSpec::value("tolerance", "N", "0", "largest distance from a straight line, in units, for a flat curve or a collinear point"),
        OptSpec::list("glyphs", "SELECTOR", "", "check only these glyphs: names, indexes, first-last ranges, /CID").short('g'),
        OptSpec::list("glyph-list", "SELECTOR", "", "the same as --glyphs"),
        OptSpec::value("glyphs-file", "FILE", "", "read the glyph selection from FILE").short('f'),
        OptSpec::value("glyph-file", "FILE", "", "the same as --glyphs-file"),
        OptSpec::switch("decimal", false, "keep fractional coordinates when fixing").short('d'),
        OptSpec::switch("keep-contour-order", true, "after overlap removal, restore the original contour order"),
        OptSpec::switch("ignore-contour-order", false, "the same as --no-keep-contour-order"),
        OptSpec::value("keep-original", "backup-layer|none", "backup-layer", "when fixing, keep the unfixed outline in a backup layer or discard it"),
        OptSpec::switch("write-to-default-layer", false, "the same as --keep-original none").short('w'),
        OptSpec::switch("all", false, "check every glyph even if it has not changed since the last run"),
        OptSpec::switch("clear-cache", false, "delete the stored glyph hashes and exit"),
        OptSpec::switch("clear-hash-map", false, "the same as --clear-cache"),
        OptSpec::value("output", "PATH", "", "with --fix, write the repaired source or font to PATH").short('o'),
        OptSpec::value("output-file", "PATH", "", "the same as --output"),
        OptSpec::value("output-dir", "DIR", "", "with --fix on font files, the folder the repaired fonts go into"),
        OptSpec::switch("in-place", false, "with --fix, replace the input"),
        OptSpec::switch("quiet-mode", false, "the same as --quiet"),
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
    ]
};

const FAMILY: &[OptSpec] = &{
    let c = common!();
    [
        OptSpec::value("directory", "DIR", "", "folder to scan for fonts").short('d'),
        OptSpec::value("tolerance", "N", "0", "allowed difference in units before a metric mismatch is reported"),
        OptSpec::switch("menu-names", false, "print the table of menu names per font"),
        OptSpec::switch("metrics", false, "print the table of global metrics per typographic family"),
        OptSpec::switch("panose", false, "print the PANOSE digits of each font with their labels"),
        OptSpec::switch("layout", false, "print the report of features and lookups per script and language system"),
        OptSpec::list("single", "LIST", "", "run only these single-face tests, by number 1 to 34, and no family tests but those --family names"),
        OptSpec::list("family", "LIST", "", "run only these family tests, by number 1 to 21, and no single-face tests but those --single names"),
        OptSpec::switch("hints", true, "check stem-hint widths and positions"),
        OptSpec::value("expect-url", "URL", "", "the foundry URL test 6 expects in name ID 11"),
        OptSpec::value("expect-vendor", "ID", "", "the vendor ID test 6 expects in OS/2.achVendID (1 to 4 characters)"),
        OptSpec::value("log-output", "PATH", "", "write what would be printed to PATH instead of standard output").short('l'),
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
    ]
};

const INTERPOLATION: &[OptSpec] = &{
    let c = common!();
    [
        OptSpec::list("glyphs", "SELECTOR", "", "glyphs to test; default all"),
        OptSpec::value(
            "tolerance",
            "F",
            "0.95",
            "report a contour order or start point whose score falls below this share of the best (10 or more: a percentage)",
        ),
        OptSpec::value("kinkiness", "F", "0.5", "sensitivity of the kink test; larger reports smaller kinks"),
        OptSpec::switch("show-all", false, "also list glyphs without problems"),
        OptSpec::switch("ignore-missing", false, "do not report glyphs absent from a sparse master"),
        OptSpec::list("master", "NAME", "", "restrict the test to these masters; repeatable").repeat(),
        OptSpec::list("name", "NAME", "", "the same as --master").repeat(),
        OptSpec::value("output", "PATH", "", "the same as --report").short('o'),
        OptSpec::value(
            "pdf",
            "PATH",
            "",
            "also draw each glyph with problems on a page of a PDF report: both masters and their halfway interpolation",
        ),
        OptSpec::value("html", "PATH", "", "the same illustrated report as one HTML page"),
        OptSpec::switch(
            "show-graph",
            false,
            "print which master is compared with which, as a tree with their normalized locations, and run no check",
        ),
        OptSpec::switch("progress", false, "show a progress bar on standard error when that is a terminal"),
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
    ]
};

/// The options of each action, for the listings of what the subcommand accepts.
pub(super) const ACTION_OPTIONS: &[&[OptSpec]] = &[OUTLINES, FAMILY, INTERPOLATION];

fn help_for(action: &str, specs: &[OptSpec]) -> String {
    let line = USAGE.lines().find(|l| l.contains(&format!("check {action} "))).unwrap_or(USAGE);
    format!("glyphcraft-cli check {action}: {}\n\nUSAGE:\n{}", SUBCOMMAND.summary, args::help(&format!("{line}\n"), specs))
}

fn run(argv: &[String]) -> Outcome {
    match argv.split_first() {
        Some((a, rest)) if a == "outlines" => outlines(rest),
        Some((a, rest)) if a == "family" => family(rest),
        Some((a, rest)) if a == "interpolation" => interpolation(rest),
        _ => audit(argv),
    }
}

/// An engine error as an exit status: bad parameters are usage errors, unreadable inputs are 3.
fn failure(e: EngineError) -> Failure {
    match e {
        EngineError::BadParams { .. } => Failure::Usage(e.to_string()),
        // The audit commands only read sources, so a reader's error is about an input; `exec_write`
        // is for the runs that save one.
        EngineError::Glyphs(_) | EngineError::Ufo(_) | EngineError::Format(_) => Failure::Input(e.to_string()),
        other => io::engine_failure(&other),
    }
}

fn exec(s: &mut Session, id: &str, p: &Value) -> Result<Value, Failure> {
    s.execute(id, p).map_err(failure)
}

/// Runs a command that writes a file from what was read already: a file error is exit status 4.
fn exec_write(s: &mut Session, id: &str, p: &Value) -> Result<Value, Failure> {
    exec(s, id, p).map_err(|f| match f {
        Failure::Input(message) => Failure::Failed(message),
        other => other,
    })
}

/// One target value: a path, or the list of paths.
fn target(inputs: &[String]) -> Value {
    match inputs {
        [one] => json!(one),
        many => json!(many),
    }
}

fn severity_rank(s: &str) -> Option<u8> {
    match s {
        "fail" => Some(0),
        "warn" => Some(1),
        "info" => Some(2),
        _ => None,
    }
}

/// What the common options ask for.
struct Output {
    format: String,
    report: Option<String>,
    min: u8,
    fail_on: u8,
    quiet: bool,
    /// The printed text, kept for the log file instead of going to stdout (`check family -l`).
    log: Option<String>,
}

impl Output {
    fn read(p: &args::Parsed) -> Result<Self, Failure> {
        let format = if p.switch("json") { "json".to_string() } else { p.value("format").unwrap_or("text").to_string() };
        if !matches!(format.as_str(), "text" | "json" | "markdown" | "html") {
            return Err(usage(format!("--format takes text, json, markdown or html, not {format}")));
        }
        io::set_json(format == "json");
        let level = |opt: &str| {
            let v = p.value(opt).unwrap_or("info");
            severity_rank(v).ok_or_else(|| usage(format!("--{opt} takes info, warn or fail, not {v}")))
        };
        Ok(Output {
            format,
            report: p.value("report").filter(|r| !r.is_empty()).map(str::to_string),
            min: level("min-severity")?,
            fail_on: p.value("fail-on").map_or(Ok(0), |_| level("fail-on"))?,
            quiet: p.switch("quiet") || p.switch("quiet-mode"),
            log: None,
        })
    }

    /// The `minSeverity` the engine runs with: wide enough for both the printed results and the
    /// exit status.
    fn engine_min(&self) -> &'static str {
        match self.min.max(self.fail_on) {
            0 => "fail",
            1 => "warn",
            _ => "info",
        }
    }
}

/// Prints `doc` (narrowed to `--min-severity`), writes `--report`, and turns the findings into
/// the exit status.
fn finish(s: &mut Session, doc: Value, o: &mut Output) -> Outcome {
    let rank = |r: &Value| r.get("severity").and_then(Value::as_str).and_then(severity_rank).unwrap_or(2);
    let ignored = |r: &Value| r.get("ignored").and_then(Value::as_bool).unwrap_or(false);
    let results = doc.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
    let found = results.iter().filter(|r| !ignored(r) && rank(r) <= o.fail_on).count();
    let errors = doc.pointer("/summary/errors").and_then(Value::as_u64).unwrap_or(0);
    let mut shown = doc;
    if let Some(obj) = shown.as_object_mut() {
        let kept: Vec<Value> = results.into_iter().filter(|r| rank(r) <= o.min).collect();
        let mut counts = [0usize; 3];
        for r in kept.iter().filter(|r| !ignored(r)) {
            if let Some(n) = counts.get_mut(usize::from(rank(r))) {
                *n += 1;
            }
        }
        if let Some(Value::Object(summary)) = obj.get_mut("summary") {
            for (key, n) in ["fail", "warn", "info"].iter().zip(counts) {
                summary.insert((*key).into(), json!(n));
            }
        }
        obj.insert("results".into(), Value::Array(kept));
    }
    if let Some(path) = &o.report {
        exec_write(s, "audit.export", &json!({"path": path, "results": shown}))?;
    }
    if !o.quiet {
        let format = o.format.clone();
        print_doc(s, &shown, &format, &mut o.log)?;
    }
    if found > 0 || errors > 0 {
        let level = ["fail", "warn", "info"].get(usize::from(o.fail_on)).copied().unwrap_or("fail");
        let message = if o.quiet { String::new() } else { format!("results at or above {level}: {found}, checks that failed to run: {errors}") };
        return Err(Failure::Found(message));
    }
    Ok(())
}

/// Prints one line, or keeps it in `log` when one is being written.
fn emit(log: &mut Option<String>, line: &str) -> Outcome {
    match log {
        Some(text) => {
            text.push_str(line);
            text.push('\n');
            Ok(())
        }
        None => out(line),
    }
}

/// Prints one JSON value, indented, or keeps it in `log`.
fn emit_json(log: &mut Option<String>, value: &Value) -> Outcome {
    if log.is_none() {
        return io::out_json(value);
    }
    emit(log, &serde_json::to_string_pretty(&io::with_result_keys(value)).map_err(|e| Failure::Failed(e.to_string()))?)
}

/// Prints a result document (or keeps it in `log`): JSON as is, text as one line per result and
/// a summary, Markdown and HTML through `audit.export` into a temporary file.
fn print_doc(s: &mut Session, doc: &Value, format: &str, log: &mut Option<String>) -> Outcome {
    match format {
        "json" => emit_json(log, doc),
        "text" => {
            for w in doc.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                io::warn(w);
            }
            for line in plan_lines(doc) {
                emit(log, &line)?;
            }
            for r in doc.get("results").and_then(Value::as_array).into_iter().flatten() {
                emit(log, &text_line(r))?;
            }
            emit(log, &summary_line(doc))
        }
        other => {
            let dir = std::env::temp_dir().join(format!("glyphcraft-check-{}", std::process::id()));
            // The report goes through memory: nothing is written to the temporary folder.
            output::hold(&dir);
            let path = dir.join(if other == "html" { "report.html" } else { "report.md" });
            let written = exec(s, "audit.export", &json!({"path": path, "results": doc, "format": other}));
            let text = written.and_then(|_| {
                let bytes = output::held(&path).unwrap_or_default();
                String::from_utf8(bytes).map_err(|e| Failure::Failed(format!("cannot read the report back: {e}")))
            });
            output::release(&dir);
            emit(log, text?.trim_end())
        }
    }
}

/// The repairs a dry run of `--fix` would make, one line each (`fix` of the document).
fn plan_lines(doc: &Value) -> Vec<String> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = Vec::new();
    for step in doc.pointer("/fix/planned").and_then(Value::as_array).into_iter().flatten() {
        let glyph = text(step, "glyph");
        let place = if glyph.is_empty() { String::new() } else { format!(" {glyph}") };
        out.push(format!("PLAN {}{place}: {}", text(step, "fix"), text(step, "command")));
    }
    if doc.pointer("/fix/dryRun").and_then(Value::as_bool) == Some(true) {
        for glyph in doc.pointer("/fix/changed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            out.push(format!("PLAN outlines {glyph}"));
        }
    }
    out
}

/// Whether `path` is a file with the signature of a compiled font.
fn is_font_file(path: &str) -> bool {
    io::head::<4>(std::path::Path::new(path))
        .is_some_and(|head| matches!(&head, b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"ttcf" | b"wOFF" | b"wOF2"))
}

/// Puts `-o`, `--output-dir` and `--in-place` into a command's parameters.
fn output_params(p: &args::Parsed, q: &mut Map<String, Value>) {
    for (opt, key) in [("output", "output"), ("output-file", "output"), ("output-dir", "outputDir")] {
        if let Some(path) = p.value(opt).filter(|v| !v.is_empty()) {
            q.insert(key.into(), json!(path));
        }
    }
    if p.switch("in-place") {
        q.insert("inPlace".into(), json!(true));
    }
}

/// A source is saved over itself or to `-o`; refuses the options that only suit font files.
fn source_outputs(p: &args::Parsed) -> Outcome {
    if p.value("output-dir").is_some_and(|v| !v.is_empty()) {
        return Err(usage("--output-dir is for font files; give -o for a source"));
    }
    if p.switch("in-place") && ["output", "output-file"].iter().any(|o| p.value(o).is_some_and(|v| !v.is_empty())) {
        return Err(usage("give --in-place or --output, not both"));
    }
    Ok(())
}

/// Refuses `--write-layer` when the run does not save a source.
fn refuse_write_layer(saves_source: bool) -> Outcome {
    if io::write_layer().is_some() && !saves_source {
        return Err(usage("--write-layer names the layer --fix writes in a UFO: it needs --fix on a source"));
    }
    Ok(())
}

/// Says on standard error what a repair wrote and left.
fn note_fix(fixed: &Value) {
    let count = |k: &str| fixed.get(k).and_then(Value::as_array).map_or(0, Vec::len);
    if output::dry_run() || fixed.get("dryRun").and_then(Value::as_bool) == Some(true) {
        return;
    }
    let applied = count("applied") + count("changed");
    let skipped = count("skipped") + count("failed");
    io::note(&format!("{applied} {repairs} applied", repairs = glyphcraft_engine::model::noun(applied, "repair", "repairs")));
    if skipped > 0 {
        io::note(&format!("{skipped} {repairs} not made", repairs = glyphcraft_engine::model::noun(skipped, "repair", "repairs")));
    }
    let outputs = fixed.get("outputs").and_then(Value::as_array).into_iter().flatten();
    for path in fixed.get("output").into_iter().chain(outputs).filter_map(Value::as_str) {
        io::note(&format!("wrote {path}"));
    }
}

/// `SEVERITY check-id [font] glyph/master: message`.
fn text_line(r: &Value) -> String {
    let get = |k: &str| r.pointer(k).and_then(Value::as_str).unwrap_or("");
    let mut place = String::new();
    if !get("/location/glyph").is_empty() {
        place.push(' ');
        place.push_str(get("/location/glyph"));
        if !get("/location/master").is_empty() {
            place.push('/');
            place.push_str(get("/location/master"));
        }
    } else if !get("/location/table").is_empty() {
        place.push(' ');
        place.push_str(get("/location/table"));
        if !get("/location/field").is_empty() {
            place.push('.');
            place.push_str(get("/location/field"));
        }
    }
    let ignored = if r.get("ignored").and_then(Value::as_bool).unwrap_or(false) { " (ignored)" } else { "" };
    format!("{} {} [{}]{place}: {}{ignored}", get("/severity").to_uppercase(), get("/check"), get("/location/font"), get("/message"))
}

fn summary_line(doc: &Value) -> String {
    let n = |k: &str| doc.pointer(&format!("/summary/{k}")).and_then(Value::as_u64).unwrap_or(0);
    format!(
        "{} fail, {} warn, {} info; {} passed, {} skipped, {} ignored, {} errors",
        n("fail"),
        n("warn"),
        n("info"),
        n("passed"),
        n("skipped"),
        n("ignored"),
        n("errors")
    )
}

fn list_param(p: &args::Parsed, opts: &[&str]) -> Vec<String> {
    opts.iter().flat_map(|o| p.list(o).iter().cloned()).collect()
}

fn number(p: &args::Parsed, opt: &str) -> Result<Option<f64>, Failure> {
    match p.value(opt).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => v.parse::<f64>().ok().filter(|n| n.is_finite()).map(Some).ok_or_else(|| usage(format!("--{opt} takes a number, not {v}"))),
    }
}

/// The thresholds of the checks (`config`) and the project values (`values`).
type Settings = (Map<String, Value>, Map<String, Value>);

/// `--set` entries: `CHECK.NAME=VALUE` overrides a threshold (the name is the part after the
/// last dot), `NAME=VALUE` gives a project value. Returns `config` and `values`.
fn settings(sets: &[String]) -> Result<Settings, Failure> {
    let mut config: Map<String, Value> = Map::new();
    let mut values: Map<String, Value> = Map::new();
    let bad = |item: &str| usage(format!("--set takes CHECK.NAME=VALUE or NAME=VALUE, not {item}"));
    // The option splits at commas, so an item without `=` belongs to the list before it.
    let mut list: Option<String> = None;
    for item in sets {
        let Some((key, value)) = item.split_once('=') else {
            match list.as_ref().and_then(|k| values.get_mut(k)) {
                Some(Value::Array(a)) => a.push(json!(item)),
                _ => return Err(bad(item)),
            }
            continue;
        };
        list = None;
        let number = || value.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| usage(format!("--set: {value} is not a number")));
        if let Some((check, name)) = key.rsplit_once('.') {
            let v = number()?;
            if let Value::Object(m) = config.entry(check.to_string()).or_insert_with(|| json!({})) {
                m.insert(name.to_string(), json!(v));
            }
            continue;
        }
        let value = match key {
            "fsType" | "warnSize" | "failSize" => {
                json!(value.parse::<i64>().map_err(|_| usage(format!("--set {key} takes a whole number, not {value}")))?)
            }
            "keepMacNames" => json!(value.parse::<bool>().map_err(|_| usage(format!("--set {key} takes true or false, not {value}")))?),
            "allowedTables" => {
                list = Some(key.to_string());
                json!([value])
            }
            "" => return Err(bad(item)),
            _ => json!(value),
        };
        values.insert(key.to_string(), value);
    }
    Ok((config, values))
}

// ── check ───────────────────────────────────────────────────────────────────────────────────────

fn audit(argv: &[String]) -> Outcome {
    let p = args::parse(OPTIONS, argv)?;
    if p.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let mut o = Output::read(&p)?;
    let mut s = Session::new();
    if let Some(dir) = p.value("settings-dir").filter(|v| !v.is_empty()) {
        load_setup(&mut s, Path::new(dir), p.switch("quiet-mode"))?;
    }
    if p.switch("profiles") {
        return io::out_json(&exec(&mut s, "audit.profile.list", &json!({}))?);
    }
    if let Some(id) = p.value("describe").filter(|v| !v.is_empty()) {
        return io::out_json(&exec(&mut s, "audit.describe", &json!({"check": id}))?);
    }
    if p.switch("list") {
        let mut q = Map::new();
        if let Some(profile) = p.value("profile").filter(|v| !v.is_empty()) {
            q.insert("profile".into(), json!(profile));
        }
        if !p.list("group").is_empty() {
            q.insert("groups".into(), json!(p.list("group")));
        }
        let listed = exec(&mut s, "audit.list", &Value::Object(q))?;
        if o.format == "json" {
            return io::out_json(&listed);
        }
        for c in listed.get("checks").and_then(Value::as_array).into_iter().flatten() {
            let get = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
            let fixable = if c.get("fixable").and_then(Value::as_bool).unwrap_or(false) { "fixable" } else { "-" };
            out(&format!("{}\t{}\t{}\t{}\t{fixable}\t{}", get("id"), get("group"), get("severity"), get("scope"), get("description")))?;
        }
        return Ok(());
    }
    if p.positional.is_empty() {
        return Err(usage(super::help(&SUBCOMMAND)));
    }
    let mut q = Map::new();
    if let Some(profile) = p.value("profile").filter(|v| !v.is_empty()) {
        q.insert("profile".into(), json!(profile));
    }
    for (opt, key) in [("check", "checks"), ("exclude", "exclude"), ("group", "groups"), ("glyphs", "glyphs"), ("master", "masters")] {
        if !p.list(opt).is_empty() {
            q.insert(key.into(), json!(p.list(opt)));
        }
    }
    if let Some(file) = p.value("glyphs-file").filter(|v| !v.is_empty()) {
        q.insert("glyphFile".into(), json!(file));
    }
    if let Some(file) = p.value("config").filter(|v| !v.is_empty()) {
        q.insert("configFile".into(), json!(file));
    }
    let (config, values) = settings(p.list("set"))?;
    if !config.is_empty() {
        q.insert("config".into(), Value::Object(config));
    }
    if !values.is_empty() {
        q.insert("values".into(), Value::Object(values));
    }
    q.insert("minSeverity".into(), json!(o.engine_min()));
    for (opt, key) in [("network", "network"), ("include-passed", "includePassed"), ("include-ignored", "includeIgnored")] {
        if p.switch(opt) {
            q.insert(key.into(), json!(true));
        }
    }
    let fix = p.switch("fix") || p.switch("fix-unsafe");
    if fix {
        check_stdin(&p, &p.positional, p.value("output").is_some_and(|v| !v.is_empty()))?;
    }
    refuse_write_layer(fix && !p.positional.iter().any(|i| is_font_file(i)))?;
    if !fix {
        if ["output", "output-dir"].iter().any(|o| p.value(o).is_some_and(|v| !v.is_empty())) || p.switch("in-place") {
            return Err(usage("--output, --output-dir and --in-place need --fix"));
        }
        q.insert("target".into(), target(&p.positional));
        let doc = exec(&mut s, "audit.run", &Value::Object(q))?;
        return finish_inputs(&mut s, &p.positional, doc, &mut o);
    }
    let safe_only = !p.switch("fix-unsafe");
    if p.positional.iter().all(|i| is_font_file(i)) {
        let mut f = q;
        f.remove("minSeverity");
        f.remove("includeIgnored");
        f.insert("safeOnly".into(), json!(safe_only));
        f.insert("target".into(), target(&p.positional));
        output_params(&p, &mut f);
        let read: Vec<&str> = p.positional.iter().map(String::as_str).collect();
        let mut fixed = exec(&mut s, "audit.fix", &Value::Object(f)).map_err(|f| judged(&read, f))?;
        let mut doc = fixed.get_mut("remaining").map(Value::take).unwrap_or_default();
        let Some(obj) = doc.as_object_mut() else {
            let warning = fixed.pointer("/warnings/0").and_then(Value::as_str).unwrap_or("the repaired font was not checked");
            return Err(Failure::Failed(warning.to_string()));
        };
        if !o.quiet {
            note_fix(&fixed);
        }
        obj.insert("fix".into(), fixed);
        return finish_inputs(&mut s, &p.positional, doc, &mut o);
    }
    let [input] = p.positional.as_slice() else { return Err(usage("--fix takes one source, or font files")) };
    source_outputs(&p)?;
    let opened = io::read(&mut s, input)?;
    if !o.quiet {
        io::warn_of(input, &opened);
    }
    let doc = exec(&mut s, "audit.run", &Value::Object(q.clone()))?;
    let mut f = q.clone();
    f.remove("minSeverity");
    f.remove("network");
    f.remove("includePassed");
    f.remove("includeIgnored");
    f.insert("safeOnly".into(), json!(safe_only));
    let dry = output::dry_run();
    if dry {
        f.insert("dryRun".into(), json!(true));
    }
    let mut fixed = exec(&mut s, "audit.fix", &Value::Object(f))?;
    if let Some(obj) = fixed.as_object_mut() {
        obj.remove("remaining");
        obj.insert("dryRun".into(), json!(dry));
    }
    save(&mut s, &p, input)?;
    if !o.quiet {
        note_fix(&fixed);
    }
    // The findings and the status describe the document as repaired; a dry run repairs nothing.
    let mut doc = if dry { doc } else { exec(&mut s, "audit.run", &Value::Object(q))? };
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("fix".into(), fixed);
    }
    finish_inputs(&mut s, &p.positional, doc, &mut o)
}

/// Loads the check modules and audit profiles of `--settings-dir`. A folder that is not there is refused, so that
/// a mistyped name does not pass as a run without them.
fn load_setup(s: &mut Session, dir: &Path, quiet: bool) -> Outcome {
    if !dir.is_dir() {
        return Err(Failure::Input(format!("--settings-dir: {} is not a folder", dir.display())));
    }
    let problems = load_check_setup(s, dir);
    if !quiet {
        problems.iter().for_each(|problem| io::warn(&format!("settings: {problem}")));
    }
    Ok(())
}

/// [`finish`], naming the input when there is one.
fn finish_inputs(s: &mut Session, inputs: &[String], doc: Value, o: &mut Output) -> Outcome {
    match inputs {
        [one] => io::with_input(one, || finish(s, doc, o)),
        _ => finish(s, doc, o),
    }
}

/// Saves the fixed document to `--output` (or `--output-file`), else over the input.
fn save(s: &mut Session, p: &args::Parsed, input: &str) -> Outcome {
    let output = p.value("output").or_else(|| p.value("output-file")).filter(|v| !v.is_empty());
    match output {
        Some(path) => exec_write(s, "file.saveAs", &io::save_params(json!({"path": path}))).map(|_| ()),
        None if std::path::Path::new(input).exists() => exec_write(s, "file.save", &io::save_params(json!({}))).map(|_| ()),
        None => Err(Failure::Failed(format!("cannot save {input}"))),
    }
}

// ── check outlines ──────────────────────────────────────────────────────────────────────────────

fn outlines(argv: &[String]) -> Outcome {
    let p = args::parse(OUTLINES, argv)?;
    if p.help {
        return out(&help_for("outlines", OUTLINES));
    }
    let mut o = Output::read(&p)?;
    let mut s = Session::new();
    if p.switch("clear-cache") || p.switch("clear-hash-map") {
        if p.positional.is_empty() {
            return Err(usage("--clear-cache needs the UFO whose glyph hashes go"));
        }
        if let Some(missing) = p.positional.iter().find(|i| !Path::new(i).exists()) {
            return Err(Failure::Input(format!("cannot open {missing}: there is no such file")));
        }
        for input in p.positional.iter().filter(|i| check_cache::is_ufo(i)) {
            if check_cache::remove(Path::new(input))? && !o.quiet && !output::dry_run() {
                io::note(&format!("{input}: deleted the glyph hashes"));
            }
        }
        return Ok(());
    }
    if p.positional.is_empty() {
        return Err(usage(help_for("outlines", OUTLINES)));
    }
    let fix = p.switch("fix") || p.switch("error-correction-mode");
    let mut q = Map::new();
    let glyphs = list_param(&p, &["glyphs", "glyph-list"]);
    if !glyphs.is_empty() {
        q.insert("glyphs".into(), json!(glyphs));
    }
    if let Some(file) = p.value("glyphs-file").or_else(|| p.value("glyph-file")).filter(|v| !v.is_empty()) {
        q.insert("glyphFile".into(), json!(file));
    }
    for (opt, key) in [("min-area", "minArea"), ("tolerance", "tolerance")] {
        if let Some(n) = number(&p, opt)? {
            q.insert(key.into(), json!(n));
        }
    }
    q.insert("overlapChecks".into(), json!(p.switch("overlap-checks")));
    q.insert("basicChecks".into(), json!(p.switch("basic-checks")));
    q.insert("keepContourOrder".into(), json!(p.switch("keep-contour-order") && !p.switch("ignore-contour-order")));
    q.insert("decimal".into(), json!(p.switch("decimal")));
    let keep = match (p.switch("write-to-default-layer"), p.value("keep-original").unwrap_or("backup-layer")) {
        (true, _) | (false, "none") => "none",
        (false, "backup-layer") => "backupLayer",
        (false, other) => return Err(usage(format!("--keep-original takes backup-layer or none, not {other}"))),
    };
    q.insert("keepOriginal".into(), json!(keep));
    q.insert("all".into(), json!(p.switch("all")));
    check_outline_outputs(&p, fix)?;
    let quiet = o.quiet;
    let docs = io::batch(&p.positional, p.jobs()?, |input| outlines_of(&mut Session::new(), &p, input, q.clone(), fix, quiet))?;
    // Findings are a result, not a failure of the input.
    let mut found = None;
    let mut ran = Vec::with_capacity(docs.len());
    for (input, doc) in p.positional.iter().zip(docs) {
        let result = doc.and_then(|doc| io::with_input(input, || finish(&mut s, doc, &mut o)));
        ran.push(match result {
            Err(Failure::Found(message)) => {
                found = Some(message);
                Ok(())
            }
            Err(e) => {
                if p.positional.len() > 1 {
                    io::error(&format!("{input}: {}", e.message()));
                }
                Err(e)
            }
            Ok(()) => Ok(()),
        });
    }
    io::batch_outcome(&ran)?;
    match found {
        Some(message) => Err(Failure::Found(if p.positional.len() == 1 { message } else { String::new() })),
        None => Ok(()),
    }
}

/// Checks the output options of `check outlines` against every input, before anything is written.
fn check_outline_outputs(p: &args::Parsed, fix: bool) -> Outcome {
    let named = |opt: &str| p.value(opt).filter(|v| !v.is_empty());
    let output = named("output").or(named("output-file"));
    let (dir, in_place) = (named("output-dir"), p.switch("in-place"));
    if !fix {
        if output.is_some() || dir.is_some() || in_place {
            return Err(usage("--output, --output-dir and --in-place need --fix"));
        }
        return refuse_write_layer(false);
    }
    if output.is_some() && p.positional.len() > 1 {
        return Err(usage("--output takes one input"));
    }
    if usize::from(output.is_some()) + usize::from(dir.is_some()) + usize::from(in_place) > 1 {
        return Err(usage("give one of --output, --output-dir and --in-place"));
    }
    check_stdin(p, &p.positional, output.is_some())?;
    let fonts: Vec<&String> = p.positional.iter().filter(|i| is_font_file(i)).collect();
    refuse_write_layer(fonts.is_empty())?;
    if fonts.len() < p.positional.len() {
        source_outputs(p)?;
    }
    if !fonts.is_empty() && output.is_none() && dir.is_none() && !in_place {
        return Err(usage("--fix on a font file needs --output, --output-dir or --in-place"));
    }
    if output.is_some() {
        return Ok(());
    }
    // A source is saved over itself.
    let written: Vec<PathBuf> =
        p.positional.iter().map(|i| if dir.is_none() { PathBuf::from(i) } else { derived_output(i, None, dir, "") }).collect();
    if let Some((input, _)) = p.positional.iter().zip(&written).find(|(i, w)| dir.is_some() && place(Path::new(i)) == place(w)) {
        return Err(usage(format!("the repaired {input} would replace it: give --in-place, or another --output-dir")));
    }
    refuse_shared_outputs(&p.positional, &written)
}

/// Runs `audit.checkOutlines` on `input` and returns the document to print, after a fix the one
/// [`repaired`] gives. A font file is fixed through `target`, into the output the options name; a
/// source is opened, fixed and saved. A UFO is opened and keeps the hashes of the glyphs it
/// examined in its `data` folder; a later run leaves the glyphs whose hash is unchanged out
/// (`--all` examines them again). Other inputs keep no hashes, and neither does a run with other
/// tests or limits than the default ones: a hash does not say which tests examined the glyph.
fn outlines_of(s: &mut Session, p: &args::Parsed, input: &str, mut call: Map<String, Value>, fix: bool, quiet: bool) -> Result<Value, Failure> {
    if fix {
        call.insert("fix".into(), json!(true));
    }
    if fix && is_font_file(input) {
        call.insert("target".into(), json!(input));
        output_params(p, &mut call);
        return exec(s, "audit.checkOutlines", &Value::Object(call)).map_err(|f| judged(&[input], f)).map(|doc| repaired(doc, false, quiet));
    }
    let ufo = check_cache::is_ufo(input) && default_tests(&call);
    if !fix && !ufo {
        call.insert("target".into(), json!(input));
        return exec(s, "audit.checkOutlines", &Value::Object(call));
    }
    let opened = io::read(s, input)?;
    if !quiet {
        io::warn_of(input, &opened);
    }
    let mut kept = None;
    let mut before = Map::new();
    if ufo {
        match Cache::read(Path::new(input)) {
            Ok(cache) => {
                before = glyph_hashes(s)?;
                let unchanged = cache.unchanged(&before, p.switch("all"));
                if !unchanged.is_empty() {
                    call.insert("skipGlyphs".into(), json!(unchanged));
                }
                kept = Some(cache);
            }
            Err(_) if quiet => {}
            Err(why) => io::warn(&format!("{input}: {why}; every glyph is examined and no hashes are kept")),
        }
    }
    let doc = exec(s, "audit.checkOutlines", &Value::Object(call))?;
    if fix {
        save(s, p, input)?;
    }
    if let Some(mut cache) = kept {
        let after = if fix { glyph_hashes(s)? } else { before };
        keep_hashes(&mut cache, &doc, &after);
        let count = |key: &str| doc.get(key).and_then(Value::as_array).map_or(0, Vec::len);
        let (examined, unchanged) = (count("examined"), count("skipped"));
        if !quiet {
            io::note(&format!(
                "{input}: {examined} {glyphs} examined, {unchanged} unchanged since the last run",
                glyphs = glyphcraft_engine::model::noun(examined, "glyph", "glyphs")
            ));
        }
        let output = p.value("output").or_else(|| p.value("output-file")).filter(|v| !v.is_empty());
        let home = if fix { output.unwrap_or(input) } else { input };
        if check_cache::is_ufo(home)
            && let Err(e) = cache.write(Path::new(home))
            && !quiet
        {
            io::warn(&format!("{home}: the glyph hashes were not kept: {}", e.message()));
        }
    }
    Ok(if fix { repaired(doc, output::dry_run(), quiet) } else { doc })
}

/// Whether the `audit.checkOutlines` parameters `call` ask for every test with its default limits.
fn default_tests(call: &Map<String, Value>) -> bool {
    let on = |key: &str| call.get(key).and_then(Value::as_bool).unwrap_or(true);
    let is = |key: &str, default: f64| call.get(key).and_then(Value::as_f64).is_none_or(|v| v == default);
    on("overlapChecks") && on("basicChecks") && is("minArea", 25.0) && is("tolerance", 0.0)
}

/// The hash of each glyph of the open document (`audit.glyphHashes`).
fn glyph_hashes(s: &mut Session) -> Result<Map<String, Value>, Failure> {
    let result = exec(s, "audit.glyphHashes", &json!({}))?;
    Ok(result.get("hashes").and_then(Value::as_object).cloned().unwrap_or_default())
}

/// Records the hash of each glyph the run examined, except those it reported and did not repair,
/// or that still have a finding after the repair: a later run reports them again.
fn keep_hashes(cache: &mut Cache, doc: &Value, hashes: &Map<String, Value>) {
    let glyphs_at = |list: &str, glyph: &str| -> HashSet<String> {
        let items = doc.pointer(list).and_then(Value::as_array).into_iter().flatten();
        items
            .filter(|r| !r.get("ignored").and_then(Value::as_bool).unwrap_or(false))
            .filter_map(|r| r.pointer(glyph).and_then(Value::as_str).map(str::to_string))
            .collect()
    };
    let reported = glyphs_at("/results", "/location/glyph");
    let repaired = glyphs_at("/fix/applied", "/glyph");
    let remaining = glyphs_at("/remaining/results", "/location/glyph");
    for name in doc.get("examined").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if remaining.contains(name) || (reported.contains(name) && !repaired.contains(name)) {
            continue;
        }
        if let Some(hash) = hashes.get(name).and_then(Value::as_str) {
            cache.record(name, hash);
        }
    }
}

/// The document to print after `check outlines --fix`: the findings left after the repair (those
/// before it when nothing was written, a dry run of a source), with what the repair did and the
/// glyphs the run examined and skipped.
fn repaired(mut doc: Value, dry: bool, quiet: bool) -> Value {
    let fixed = doc.get_mut("fix").map(Value::take).unwrap_or_default();
    let covered = ["examined", "skipped"].map(|key| (key, doc.get_mut(key).map(Value::take).unwrap_or_default()));
    if !quiet && !dry {
        note_fix(&fixed);
    }
    let mut left = match doc.get_mut("remaining").map(Value::take) {
        Some(remaining @ Value::Object(_)) if !dry => remaining,
        _ => doc,
    };
    if let Some(obj) = left.as_object_mut() {
        obj.remove("remaining");
        obj.insert("fix".into(), fixed);
        obj.extend(covered.map(|(key, names)| (key.to_string(), names)));
    }
    left
}

// ── check family ────────────────────────────────────────────────────────────────────────────────

fn family(argv: &[String]) -> Outcome {
    let p = args::parse(FAMILY, argv)?;
    if p.help {
        return out(&help_for("family", FAMILY));
    }
    refuse_write_layer(false)?;
    let mut o = Output::read(&p)?;
    // -l: everything printed goes to the file instead, as the reference's log option does.
    let log_path = p.value("log-output").filter(|v| !v.is_empty()).map(str::to_string);
    if log_path.is_some() {
        o.log = Some(String::new());
    }
    // The log holds what was printed before a failure too, as standard output would.
    let result = family_run(&p, &mut o);
    write_log(log_path.as_deref(), &o)?;
    result
}

/// The work of `check family` once the output is set up.
fn family_run(p: &args::Parsed, o: &mut Output) -> Outcome {
    let mut s = Session::new();
    let mut fonts: Vec<String> = p.positional.clone();
    if let Some(dir) = p.value("directory").filter(|v| !v.is_empty()) {
        fonts.push(dir.to_string());
    }
    if fonts.is_empty() {
        fonts.push(".".to_string());
    }
    let mut q = Map::new();
    q.insert("fonts".into(), json!(fonts));
    for (opt, key) in [("single", "singleTests"), ("family", "familyTests")] {
        let items = p.list(opt);
        if !items.is_empty() {
            let numbers = items
                .iter()
                .map(|v| v.parse::<u64>().map_err(|_| usage(format!("--{opt} takes test numbers, not {v}"))))
                .collect::<Result<Vec<_>, _>>()?;
            q.insert(key.into(), json!(numbers));
        }
    }
    if let Some(t) = number(p, "tolerance")? {
        q.insert("tolerance".into(), json!(t));
    }
    if !p.switch("hints") {
        q.insert("noHints".into(), json!(true));
    }
    // The reference tool's environment variables are the defaults.
    for (opt, key, var) in [("expect-url", "expectUrl", "CF_DEFAULT_URL"), ("expect-vendor", "expectVendor", "CF_DEFAULT_FOUNDRY_CODE")] {
        let given = p.value(opt).filter(|v| !v.is_empty()).map(str::to_string);
        if let Some(v) = given.or_else(|| std::env::var(var).ok().filter(|v| !v.is_empty())) {
            q.insert(key.into(), json!(v));
        }
    }
    let reports = [
        ("menu-names", "audit.report.menuNames"),
        ("metrics", "audit.report.metrics"),
        ("panose", "audit.report.panose"),
        ("layout", "audit.report.featureLanguages"),
    ];
    let asked: Vec<&str> = reports.iter().filter(|(opt, _)| p.switch(opt)).map(|(_, id)| *id).collect();
    for id in &asked {
        let report = exec(&mut s, id, &json!({"fonts": fonts}))?;
        if !o.quiet {
            emit_json(&mut o.log, &report)?;
        }
    }
    if asked == ["audit.report.featureLanguages"] && o.report.is_none() {
        return Ok(());
    }
    let doc = exec(&mut s, "audit.compareFamily", &Value::Object(q))?;
    finish(&mut s, doc, o)
}

/// Writes the text kept for `-l` to its file.
fn write_log(path: Option<&str>, o: &Output) -> Outcome {
    match (path, &o.log) {
        (Some(path), Some(text)) => {
            write_atomic(Path::new(path), text.as_bytes()).map_err(|e| Failure::Failed(format!("cannot write the log file {path}: {e}")))
        }
        _ => Ok(()),
    }
}

// ── check interpolation ─────────────────────────────────────────────────────────────────────────

fn interpolation(argv: &[String]) -> Outcome {
    let p = args::parse(INTERPOLATION, argv)?;
    if p.help {
        return out(&help_for("interpolation", INTERPOLATION));
    }
    refuse_write_layer(false)?;
    let mut o = Output::read(&p)?;
    if o.report.is_none() {
        o.report = p.value("output").filter(|v| !v.is_empty()).map(str::to_string);
    }
    if p.positional.is_empty() {
        return Err(usage("give one variable font, designspace or multi-master source, or the master files"));
    }
    if p.switch("show-graph") {
        return show_graph(&p, &o);
    }
    let progress = p.switch("progress") && !o.quiet && std::io::stderr().is_terminal();
    let mut s = Session::new();
    let mut q = Map::new();
    q.insert("target".into(), target(&p.positional));
    if !p.list("glyphs").is_empty() {
        q.insert("glyphs".into(), json!(p.list("glyphs")));
    }
    let masters = list_param(&p, &["master", "name"]);
    if !masters.is_empty() {
        q.insert("masters".into(), json!(masters));
    }
    for (opt, key) in [("tolerance", "tolerance"), ("kinkiness", "kinkiness")] {
        if let Some(n) = number(&p, opt)? {
            q.insert(key.into(), json!(n));
        }
    }
    for (opt, key) in [("show-all", "showAll"), ("ignore-missing", "ignoreMissing")] {
        if p.switch(opt) {
            q.insert(key.into(), json!(true));
        }
    }
    let drawn: Vec<(&str, String)> =
        ["pdf", "html"].into_iter().filter_map(|k| p.value(k).filter(|v| !v.is_empty()).map(|v| (k, v.to_string()))).collect();
    if drawn.is_empty() {
        let doc = with_progress(progress, || exec(&mut s, "audit.checkInterpolation", &Value::Object(q)))?;
        return finish(&mut s, doc, &mut o);
    }
    // The illustrated report runs the same check and returns its findings.
    for (k, v) in drawn {
        q.insert(k.into(), json!(v));
    }
    let read: Vec<&str> = p.positional.iter().map(String::as_str).collect();
    let mut drawn = with_progress(progress, || exec(&mut s, "audit.interpolationReport", &Value::Object(q))).map_err(|f| judged(&read, f))?;
    let doc = drawn.get_mut("report").map(Value::take).unwrap_or(Value::Null);
    finish(&mut s, doc, &mut o)
}

/// How long the progress bar stands before it is drawn again.
const REDRAW: Duration = Duration::from_millis(100);

/// The progress bar of `done` out of `total` units, 20 cells wide.
fn bar(done: u64, total: u64) -> String {
    let total = total.max(1);
    let done = done.min(total);
    let filled = usize::try_from(done.saturating_mul(20) / total).unwrap_or(0).min(20);
    format!("[{}{}] {done}/{total}", "#".repeat(filled), "-".repeat(20 - filled))
}

/// Runs `f`, showing how far it is on standard error when `wanted`.
fn with_progress<T>(wanted: bool, f: impl FnOnce() -> T) -> T {
    if !wanted {
        return f();
    }
    // The last counts, when the bar was last drawn, and whether it was drawn at all.
    let state = Rc::new(Cell::new((0u64, 0u64, Instant::now(), false)));
    let seen = Rc::clone(&state);
    let draw = |done: u64, total: u64| {
        let mut err = std::io::stderr();
        // A closed standard error stops no check.
        let _ = write!(err, "\r{}", bar(done, total)).and_then(|()| err.flush());
    };
    let report: Report = Rc::new(move |done, total, _: &str| {
        let (_, _, last, drawn) = seen.get();
        if last.elapsed() < REDRAW {
            seen.set((done, total, last, drawn));
            return;
        }
        draw(done, total);
        seen.set((done, total, Instant::now(), true));
    });
    let result = work::with(Token::new(), Some(report), f);
    let (done, total, _, drawn) = state.get();
    if drawn {
        draw(done, total);
        let _ = writeln!(std::io::stderr());
    }
    result
}

/// `--show-graph`: prints which master is compared with which, and writes it to `--report`.
fn show_graph(p: &args::Parsed, o: &Output) -> Outcome {
    let given = |name: &str| {
        let default = INTERPOLATION.iter().find(|s| s.name == name).map_or("", |s| s.default);
        p.switch(name) || !p.list(name).is_empty() || p.value(name).is_some_and(|v| v != default)
    };
    let refused = [
        "glyphs",
        "master",
        "name",
        "tolerance",
        "kinkiness",
        "show-all",
        "ignore-missing",
        "pdf",
        "html",
        "min-severity",
        "fail-on",
        "include-ignored",
    ];
    if let Some(name) = refused.into_iter().find(|name| given(name)) {
        return Err(usage(format!("--{name} does not apply with --show-graph, which runs no check")));
    }
    if !matches!(o.format.as_str(), "text" | "json") {
        return Err(usage(format!("--show-graph prints text or json, not {}", o.format)));
    }
    if let Some(report) = &o.report
        && p.positional.iter().any(|input| place(Path::new(input)) == place(Path::new(report)))
    {
        return Err(usage(format!("the report {report} would replace an input: give another path")));
    }
    let doc = exec(&mut Session::new(), "audit.checkInterpolation", &json!({"target": target(&p.positional), "graphOnly": true}))?;
    let masters = doc.get("masterGraph").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let tree = tree_lines(masters);
    if let Some(path) = &o.report {
        let json = Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let mut text = if json { serde_json::to_string_pretty(&doc).map_err(|e| Failure::Failed(e.to_string()))? } else { tree.join("\n") };
        text.push('\n');
        write_atomic(Path::new(path), text.as_bytes()).map_err(|e| Failure::Failed(format!("cannot write the report {path}: {e}")))?;
    }
    match o.format.as_str() {
        _ if o.quiet => Ok(()),
        "json" => io::out_json(&doc),
        _ => tree.iter().try_for_each(|line| out(line)),
    }
}

/// The masters of a `masterGraph` as a tree, each under the one it is compared with. A master is
/// listed after its neighbour, so a neighbour is looked for among the earlier ones only.
fn tree_lines(masters: &[Value]) -> Vec<String> {
    let id = |m: &Value, key: &str| m.get(key).and_then(Value::as_str).map(str::to_string);
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); masters.len()];
    let mut roots = Vec::new();
    for (i, m) in masters.iter().enumerate() {
        let parent = id(m, "comparedWith").and_then(|up| masters.iter().take(i).position(|m| id(m, "master").as_ref() == Some(&up)));
        match parent.and_then(|p| children.get_mut(p)) {
            Some(list) => list.push(i),
            None => roots.push(i),
        }
    }
    let mut lines = Vec::with_capacity(masters.len());
    let mut stack: Vec<(usize, String, &str)> = roots.into_iter().rev().map(|i| (i, String::new(), "")).collect();
    while let Some((i, prefix, branch)) = stack.pop() {
        let Some(m) = masters.get(i) else { continue };
        let mut line = format!("{prefix}{branch}{}", id(m, "name").unwrap_or_default());
        if let Some(location) = m.get("location").and_then(Value::as_object) {
            let place: Vec<String> = location.iter().map(|(tag, v)| format!("{tag}={v}")).collect();
            line.push_str(&if place.is_empty() { " (default)".to_string() } else { format!(" (normalized: {})", place.join(" ")) });
        }
        lines.push(line);
        let below = match branch {
            "" => prefix,
            "└── " => prefix + "    ",
            _ => prefix + "│   ",
        };
        let own = children.get(i).map(Vec::as_slice).unwrap_or_default();
        for (n, &child) in own.iter().enumerate().rev() {
            stack.push((child, below.clone(), if n + 1 == own.len() { "└── " } else { "├── " }));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_fills_with_the_units_done() {
        assert_eq!(bar(0, 0), "[--------------------] 0/1");
        assert_eq!(bar(5, 20), "[#####---------------] 5/20");
        assert_eq!(bar(30, 20), "[####################] 20/20");
        assert!(bar(u64::MAX, u64::MAX).starts_with("[#"));
    }

    #[test]
    fn the_tree_puts_each_master_under_its_neighbour() {
        let m = |id: &str, up: Value, location: Value| json!({"master": id, "name": id.to_uppercase(), "comparedWith": up, "location": location});
        let graph = [
            m("a", Value::Null, json!({})),
            m("b", json!("a"), json!({"wght": -1.0})),
            m("c", json!("a"), json!({"wght": 0.5})),
            m("d", json!("b"), json!({"wdth": 1.0, "wght": -1.0})),
            m("i", Value::Null, json!({"ital": 1.0})),
        ];
        let want = [
            "A (default)",
            "├── B (normalized: wght=-1.0)",
            "│   └── D (normalized: wdth=1.0 wght=-1.0)",
            "└── C (normalized: wght=0.5)",
            "I (normalized: ital=1.0)",
        ];
        assert_eq!(tree_lines(&graph), want);
        // Not a tree: a master is its own neighbour, or names one that comes later.
        let odd = [m("a", json!("a"), json!({})), m("b", json!("c"), json!({})), m("c", Value::Null, json!({}))];
        assert_eq!(tree_lines(&odd), ["A (default)", "B (default)", "C (default)"]);
    }
}
