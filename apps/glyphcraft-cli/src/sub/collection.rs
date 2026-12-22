//! `glyphcraft-cli collection`: `list`, `pack` and `unpack`, over the engine commands
//! `collection.list`, `collection.pack` and `collection.unpack`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::file_io;
use glyphcraft_engine::format::output;
use serde_json::{Value, json};

use crate::args::{self, Kind, OptSpec, OptValue, Parsed};
use crate::io::{self, Failure, Outcome, out, usage};

use super::Subcommand;

pub const SUBCOMMAND: Subcommand = Subcommand {
    name: "collection",
    summary: "List, pack and unpack font collections",
    usage: USAGE,
    options: OPTIONS,
    actions: &["list", "pack", "unpack"],
    run,
};

const USAGE: &str = "\
  glyphcraft-cli collection list|pack|unpack FILE... [args]
  glyphcraft-cli collection [list] FILE.ttc [--json]
      The members of a collection (or a WOFF2 collection): index, PostScript name, outlines and
      tables; tables another member shares are marked with *.
  glyphcraft-cli collection pack FONT FONT... -o OUT.ttc [--share-table TAG=INDEX]... [--no-share] [--container plain|woff2]
      A collection of the fonts in order; members of input collections are appended in order.
  glyphcraft-cli collection unpack FILE.ttc [--face N|NAME] [--output-dir DIR] [-o OUT] [--name-by postscript-name|index]
      Each member as a font of its own, named after its PostScript name.
";

/// The options, as data (M12.3).
const OPTIONS: &[OptSpec] = &[
    OptSpec::value("output", "FILE", "", "the output file (pack; unpack with one --face)").short('o'),
    OptSpec::value("output-dir", "DIR", "", "the folder unpacked fonts go into (default: beside the collection)"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing file"),
    OptSpec::value("face", "N|NAME", "", "unpack only this member, by index or PostScript name"),
    OptSpec::list("share-table", "TAG=INDEX", "", "pack: every member uses table TAG of input font INDEX (zero-based); repeatable").repeat(),
    OptSpec::switch("share", true, "pack: store identical tables once (--no-share stores every table separately)"),
    OptSpec::value("container", "plain|woff2", "plain", "pack: write a plain collection or a WOFF2 collection"),
    OptSpec::value("name-by", "postscript-name|index", "postscript-name", "unpack: name files by PostScript name or as STEM-fontN"),
    OptSpec::switch("json", false, "print the engine's result as JSON"),
];

/// The options `list` reads.
const LIST: &[&str] = &["json"];
const PACK: &[&str] = &["output", "no-clobber", "share-table", "share", "container", "json"];
const UNPACK: &[&str] = &["output", "output-dir", "no-clobber", "face", "name-by", "json"];

fn run(raw: &[String]) -> Outcome {
    let merged = merge_repeated(&args::spell_out(OPTIONS, raw)?, "share-table");
    let parsed = args::parse(OPTIONS, &merged)?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let Some((first, rest)) = parsed.positional.split_first() else { return Err(usage(super::help(&SUBCOMMAND))) };
    let (action, files): (&str, &[String]) = if SUBCOMMAND.actions.contains(&first.as_str()) {
        (first.as_str(), rest)
    } else if io::is_input_file(std::path::Path::new(first)) {
        ("list", parsed.positional.as_slice())
    } else {
        return Err(usage(format!("unknown collection action `{first}` (actions: {})", SUBCOMMAND.actions.join(", "))));
    };
    let read = match action {
        "list" => LIST,
        "pack" => PACK,
        _ => UNPACK,
    };
    refuse_options(&parsed, OPTIONS, read, &format!("collection {action}"))?;
    let is_file = |f: &str| if io::is_input_file(Path::new(f)) { Ok(()) } else { Err(Failure::Input(format!("cannot read {f}: not a file"))) };
    if action != "list" {
        files.iter().try_for_each(|f| is_file(f))?;
    }
    let json_out = parsed.switch("json");
    let _inputs = keep_inputs(&parsed, files);
    match action {
        "list" => {
            if files.is_empty() {
                return Err(usage("collection list needs FILE"));
            }
            let results = io::batch(files, 1, |file| {
                is_file(file)?;
                io::execute(&mut Session::new(), "collection.list", &json!({ "file": file })).map_err(reading)
            })?;
            for (file, result) in files.iter().zip(&results) {
                match result {
                    Ok(r) if json_out => io::with_input(file, || if files.len() > 1 { io::out_json_line(r) } else { io::out_json(r) })?,
                    Ok(r) => print_list(file, r)?,
                    Err(_) => {}
                }
            }
            report_errors(files, &results);
            io::batch_outcome(&results)
        }
        "pack" => {
            if files.is_empty() {
                return Err(usage("collection pack needs at least one FONT"));
            }
            let output = parsed.value("output").ok_or_else(|| usage("collection pack needs -o OUT"))?;
            let mut forced = Vec::new();
            for item in parsed.list("share-table") {
                let (tag, index) = item.rsplit_once('=').ok_or_else(|| usage(format!("--share-table takes TAG=INDEX, got `{item}`")))?;
                let index: u64 = index.trim().parse().map_err(|_| usage(format!("--share-table: `{index}` is not a font index")))?;
                forced.push(json!({ "tag": tag.trim_matches(|c| c == '\'' || c == '"'), "index": index }));
            }
            let params = json!({
                "fonts": files,
                "output": output,
                "share": parsed.switch("share"),
                "shareTables": forced,
                "container": parsed.value("container").unwrap_or("plain"),
                "noClobber": parsed.switch("no-clobber"),
            });
            let result = io::execute(&mut Session::new(), "collection.pack", &params).map_err(reading)?;
            if json_out {
                return io::out_json(&result);
            }
            io::note(&format!("packed {} fonts into {}", result.get("fonts").unwrap_or(&serde_json::Value::Null), output));
            if let Some(saved) = result.get("savedBySharing").and_then(|s| s.as_object()).filter(|s| !s.is_empty()) {
                let shared: Vec<String> = saved.iter().map(|(tag, bytes)| format!("{tag} ({bytes} bytes)")).collect();
                io::detail(&format!("shared: {}", shared.join(", ")));
            }
            Ok(())
        }
        _ => {
            let [file] = files else { return Err(usage("collection unpack needs one FILE")) };
            check_stdin(&parsed, files, ["output", "output-dir"].iter().any(|o| parsed.value(o).is_some()))?;
            let mut params = json!({
                "file": file,
                "nameBy": parsed.value("name-by").unwrap_or("postscript-name"),
                "noClobber": parsed.switch("no-clobber"),
            });
            if let Some(obj) = params.as_object_mut() {
                if let Some(face) = parsed.value("face") {
                    obj.insert("face".into(), face.parse::<u64>().map(Value::from).unwrap_or_else(|_| json!(face)));
                }
                if let Some(dir) = parsed.value("output-dir") {
                    obj.insert("outputDir".into(), json!(dir));
                }
                if let Some(o) = parsed.value("output") {
                    obj.insert("output".into(), json!(o));
                }
            }
            let result = io::execute(&mut Session::new(), "collection.unpack", &params).map_err(reading)?;
            if json_out {
                return io::with_input(file, || io::out_json(&result));
            }
            for o in result.get("outputs").and_then(|o| o.as_array()).map(Vec::as_slice).unwrap_or_default() {
                out(o.get("path").and_then(|p| p.as_str()).unwrap_or_default())?;
            }
            Ok(())
        }
    }
}

fn print_list(file: &str, result: &Value) -> Outcome {
    let members = result["members"].as_array().map(Vec::as_slice).unwrap_or_default();
    out(&format!("{file}: {} font{}", members.len(), if members.len() == 1 { "" } else { "s" }))?;
    for m in members {
        let shared: Vec<&str> = m["shared"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let tables: Vec<String> = m["tables"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).map(|t| if shared.contains(&t) { format!("{t}*") } else { t.to_string() }).collect())
            .unwrap_or_default();
        out(&format!(
            "  {:>3}  {:<32}  {:<8}  {}",
            m["index"].as_u64().unwrap_or(0),
            m["postscriptName"].as_str().unwrap_or("-"),
            m["flavour"].as_str().unwrap_or("?"),
            tables.join(" ")
        ))?;
    }
    Ok(())
}

// ── Checks the subcommands that write files share ────────────────────────────────────────────────

/// What `-` among the inputs is read into ([`io::stdin_place`]).
const STDIN: &str = "<stdin>";

/// A failure to read an input, which the engine reports as any other, with its own exit status.
pub(super) fn reading(failure: Failure) -> Failure {
    match failure {
        Failure::Failed(m) => io_failure(m),
        other => other,
    }
}

/// The failure an engine's message about a file means: an input that cannot be read, or an output
/// that cannot be written.
pub(super) fn io_failure(message: String) -> Failure {
    const READING: [&str; 4] = ["cannot open", "cannot read", "is larger than", "is not a compiled font"];
    if READING.iter().any(|r| message.contains(r)) { Failure::Input(message) } else { Failure::Failed(message) }
}

/// Whether the line sets `spec` to something other than its default.
pub(super) fn is_given(parsed: &Parsed, spec: &OptSpec) -> bool {
    match parsed.values.get(spec.name) {
        None => false,
        Some(OptValue::Switch(on)) => *on != (spec.default == "true"),
        Some(OptValue::Value(v)) => spec.kind == Kind::OptionalValue || v != spec.default,
        Some(OptValue::List(items)) => items.join(",") != spec.default,
    }
}

/// Refuses an option of `specs` given on the line that is not among those `what` reads.
pub(super) fn refuse_options(parsed: &Parsed, specs: &[OptSpec], read: &[&str], what: &str) -> Outcome {
    match specs.iter().find(|s| !read.contains(&s.name) && is_given(parsed, s)) {
        Some(spec) => Err(usage(format!("--{} does not apply to {what}", spec.name))),
        None => Ok(()),
    }
}

/// Keeps every output of the run off `files`, the files it reads, until the answer is dropped.
/// With `--in-place` they are there to be replaced.
pub(super) fn keep_inputs<P: AsRef<Path>>(parsed: &Parsed, files: impl IntoIterator<Item = P>) -> output::Protected {
    if parsed.switch("in-place") {
        return output::protect(Vec::<PathBuf>::new());
    }
    output::protect(files)
}

/// Refuses standard input where the run would need its name: to call the output after it (`named`
/// says the line names the output), or to replace it.
pub(super) fn check_stdin(parsed: &Parsed, inputs: &[String], named: bool) -> Outcome {
    if !inputs.iter().any(|i| i == STDIN) {
        return Ok(());
    }
    if parsed.switch("in-place") {
        return Err(usage("--in-place cannot replace standard input: give -o OUT"));
    }
    if named { Ok(()) } else { Err(usage("standard input has no name to call the output after: give -o OUT (- is standard output)")) }
}

/// Refuses, before anything is written, two inputs whose results would be one file. `name` gives an
/// output's name, without what the run adds to every name.
pub(super) fn distinct_outputs(parsed: &Parsed, inputs: &[String], name: impl Fn(&str) -> String) -> Outcome {
    let mut taken: BTreeMap<PathBuf, &String> = BTreeMap::new();
    for input in inputs {
        let path = if parsed.switch("in-place") {
            PathBuf::from(input)
        } else {
            let dir = match parsed.value("output-dir").filter(|d| !d.is_empty()) {
                Some(dir) => PathBuf::from(dir),
                None => Path::new(input).parent().map(Path::to_path_buf).unwrap_or_default(),
            };
            file_io::resolved(&dir.join(".")).join(name(input))
        };
        let mut place = file_io::resolved(&path);
        if cfg!(any(windows, target_os = "macos")) {
            // Names that differ in letter case only are usually one file there.
            place = PathBuf::from(place.to_string_lossy().to_lowercase());
        }
        if let Some(first) = taken.insert(place, input) {
            return Err(usage(format!("{first} and {input} would be written to one file: run them separately, or into different folders")));
        }
    }
    Ok(())
}

/// The name of `path` without its folder and extension.
pub(super) fn stem(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Reports the failure of each input of a run with several; a lone one's is reported when the run
/// ends.
pub(super) fn report_errors<T>(inputs: &[String], results: &[Result<T, Failure>]) {
    if inputs.len() < 2 {
        return;
    }
    for (input, result) in inputs.iter().zip(results) {
        if let Err(e) = result {
            io::with_input(input, || io::error(e.message()));
        }
    }
}

/// The values of every `--NAME V` and `--NAME=V` in `args` joined into one `--NAME=V1,V2`, so a
/// list option can be repeated.
pub(super) fn merge_repeated(args: &[String], name: &str) -> Vec<String> {
    let flag = format!("--{name}");
    let prefix = format!("--{name}=");
    let mut values: Vec<String> = Vec::new();
    let mut rest: Vec<String> = Vec::with_capacity(args.len());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            rest.push(a.clone());
            rest.extend(it.by_ref().cloned());
            break;
        }
        if *a == flag {
            match it.next() {
                Some(v) => values.push(v.clone()),
                None => rest.push(a.clone()),
            }
        } else if let Some(v) = a.strip_prefix(&prefix) {
            values.push(v.to_string());
        } else {
            rest.push(a.clone());
        }
    }
    if !values.is_empty() {
        rest.push(format!("{prefix}{}", values.join(",")));
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn collection_cli_merges_repeated_share_tables_and_refuses_bad_lines() {
        assert_eq!(
            merge_repeated(&s(&["pack", "--share-table", "CFF =2", "a.otf", "--share-table=name=0", "-o", "x.ttc"]), "share-table"),
            s(&["pack", "a.otf", "-o", "x.ttc", "--share-table=CFF =2,name=0"])
        );
        let e = run(&s(&["bogus"])).unwrap_err();
        assert_eq!(e.exit_code(), 2, "an unknown action is a usage error");
        let e = run(&s(&["pack", "missing.ttf", "-o", "x.ttc"])).unwrap_err();
        assert_eq!(e.exit_code(), 3, "an unreadable input");
        assert!(run(&s(&["--help"])).is_ok());
    }
}
