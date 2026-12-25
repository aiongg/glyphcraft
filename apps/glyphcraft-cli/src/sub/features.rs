//! `glyphcraft-cli features` (M12.11–M12.14, H10.cli.1). `list`, `decompile`, `convert`,
//! `normalize`, `compile`, `lint` and `freeze` run `layout.listFeatures`,
//! `layout.decompileFeatures`, `layout.convertSyntax`, `layout.normalize`,
//! `layout.compileFeatures`, `layout.lintFeatures` and `font.freezeFeatures`; an action whose
//! package has not landed prints its usage with `--help` and exits 4 with "not built yet" otherwise.

use glyphcraft_engine::Session;
use serde_json::{Value, json};

use crate::args::{self, OptSpec};
use crate::io::{self, Failure, Outcome, out, usage};

use super::Subcommand;
use super::autohint::{judged, refuse_inputs_as_outputs};
use super::collection::check_stdin;

pub const SUBCOMMAND: Subcommand = Subcommand {
    name: "features",
    summary: "List, compile, decompile, check, convert, normalize and freeze layout features",
    usage: USAGE,
    options: OPTIONS,
    actions: &["list", "compile", "decompile", "lint", "convert", "normalize", "freeze"],
    run,
};

const USAGE: &str = "\
  glyphcraft-cli features list|compile|decompile|lint|convert|normalize|freeze INPUT [args]
  glyphcraft-cli features list FONT [--table GSUB|GPOS] [--lookups] [--face N|NAME] [--json]
  glyphcraft-cli features compile FEATURES... --font FONT [-o OUT] [--tables TAG,...] [--debug-lookups] [--include-dir DIR] [--syntax fea|mti|volt] [--goadb FILE] [--emit-fea FILE] [--ship] [--to font|ttx]
  glyphcraft-cli features decompile FONT [--table GSUB|GPOS|GDEF|BASE,...] [--features TAG,...] [--show-extensions] [--names final|source] [--goadb FILE] [--classes auto|inline] [-o OUT.fea]
  glyphcraft-cli features lint FEATURES [--font FONT | --glyph-order FILE] [--include-dir DIR] [--warnings default|all] [--json]
  glyphcraft-cli features convert INPUT --to fea|ttx [-o OUT] [--table GSUB|GPOS|GDEF,...]
  glyphcraft-cli features normalize FONT [--table gpos|gsub|gdef|all] [--location AXIS=VALUE,...] [--face N|NAME] [-o OUT] [--no-clobber]
  glyphcraft-cli features freeze FONT [OUT] -f TAG,... [-s SCRIPT] [-l LANG] [-S [-U SUFFIX]] [-R SEARCH/REPLACE,...] [-i] [-z] [-r] [-n] [--face N|NAME] [--json]
";

/// The options, as data (M12.11–M12.14).
const OPTIONS: &[OptSpec] = &[];

/// The options of `features normalize` (M12.11).
const NORMALIZE_OPTIONS: &[OptSpec] = &[
    OptSpec::value("table", "TABLE", "all", "which part to print: gpos, gsub, gdef or all"),
    OptSpec::list(
        "location",
        "AXIS=VALUE",
        "",
        "resolve variable values at this location (user coordinates) instead of printing each master's value",
    ),
    OptSpec::value("face", "N|NAME", "", "the face of a collection, by number, full name or PostScript name"),
    OptSpec::value("output", "FILE", "", "write the text to FILE instead of stdout").short('o'),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output file"),
];

/// The options of `features list` (M12.12).
const LIST_OPTIONS: &[OptSpec] = &[
    OptSpec::value("table", "GSUB|GPOS", "", "only this table"),
    OptSpec::switch("lookups", false, "add the lookups behind each feature with their types"),
    OptSpec::value("by", "feature|script", "feature", "group by feature tag or by script and language"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection, by number, full name or PostScript name"),
    OptSpec::switch("json", false, "print the engine command's result as JSON"),
];

/// The options of `features decompile` (M12.12).
const DECOMPILE_OPTIONS: &[OptSpec] = &[
    OptSpec::list("table", "TAG", "", "tables to decompile: GSUB, GPOS, GDEF, BASE; default all the font has"),
    OptSpec::list("features", "TAG", "", "only these features and the lookups they reach"),
    OptSpec::switch("show-extensions", false, "mark lookups stored through extension lookups"),
    OptSpec::value("names", "final|source", "final", "source: write development names mapped back through --goadb"),
    OptSpec::value("goadb", "FILE", "", "the glyph name file for --names source"),
    OptSpec::value("classes", "auto|inline", "auto", "name glyph sets used more than once, or write them inline"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection, by number, full name or PostScript name"),
    OptSpec::value("output", "FILE", "", "write the feature code to FILE instead of stdout").short('o'),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output file"),
];

/// The options of `features convert` (M12.13).
const CONVERT_OPTIONS: &[OptSpec] = &[
    OptSpec::value("to", "fea|ttx", "fea", "feature code, or the TTX text of the tables that code compiles to (needs --font)"),
    OptSpec::list("table", "TAG", "", "only these of GDEF, GSUB, GPOS; for one FontDame file without a header line, the table it describes"),
    OptSpec::value("font", "FONT", "", "the font whose glyph order FontDame `# N` references and class 0 use; required by --to ttx"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection given as --font"),
    OptSpec::value("output", "FILE", "", "write the result to FILE instead of stdout").short('o'),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output file"),
];

/// The options of each action, for the listings of what the subcommand accepts.
pub(super) const ACTION_OPTIONS: &[&[OptSpec]] =
    &[LIST_OPTIONS, COMPILE_OPTIONS, DECOMPILE_OPTIONS, LINT_OPTIONS, CONVERT_OPTIONS, NORMALIZE_OPTIONS, FREEZE_OPTIONS];

/// The options of `features freeze` (H10.cli.1); the short forms are the reference feature
/// freezer's.
const FREEZE_OPTIONS: &[OptSpec] = &[
    OptSpec::list("features", "TAG", "", "the features to freeze, e.g. smcp,c2sc,onum").short('f'),
    OptSpec::value("script", "TAG", "", "the script whose features are read (default latn, else DFLT)").short('s'),
    OptSpec::value("lang", "TAG", "", "the language system under the script (default: the script's default)").short('l'),
    OptSpec::switch("suffix", false, "add a suffix to the family names: the feature tags, or --use-suffix").short('S'),
    OptSpec::value("use-suffix", "TEXT", "", "the suffix --suffix adds").short('U'),
    OptSpec::list("replace-names", "SEARCH/REPLACE", "", "replace text in every name record, e.g. Pro/Pro SC").short('R'),
    OptSpec::switch("info", false, "add the frozen features to the version string and unique ID").short('i'),
    OptSpec::switch("zap-names", false, "remove the glyph names (post table version 3)").short('z'),
    OptSpec::switch("report", false, "print the characters that would be remapped and write nothing").short('r'),
    OptSpec::switch("names", false, "also print the remapped characters when writing").short('n'),
    OptSpec::value("output", "FILE", "", "the output font (default: OUT, else the font's name with .frozen)").short('o'),
    OptSpec::switch("in-place", false, "replace the font"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output file"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection, by number, full name or PostScript name"),
    OptSpec::switch("json", false, "print the engine command's result as JSON"),
    super::TIMESTAMP,
];

/// `features freeze FONT [OUT] -f TAGS`: the characters the features substitute mapped to their
/// substitutes (`font.freezeFeatures`).
fn freeze(args: &[String]) -> Outcome {
    let parsed = args::parse_in_out(FREEZE_OPTIONS, args)?;
    if parsed.help {
        return out(&format!("{}\n{}", super::help(&SUBCOMMAND), args::help("", FREEZE_OPTIONS)));
    }
    let (font, out_path) = match parsed.positional.as_slice() {
        [font] => (font, parsed.value("output")),
        [font, output] if parsed.value("output").is_none() => (font, Some(output.as_str())),
        [_, _] => return Err(usage("give the output as OUT or -o, not both")),
        _ => return Err(usage("features freeze needs FONT and, optionally, OUT")),
    };
    refuse_inputs_as_outputs(&[font.as_str()], &[out_path])?;
    check_stdin(&parsed, std::slice::from_ref(font), out_path.is_some() || parsed.switch("report"))?;
    let features = parsed.list("features");
    if features.is_empty() {
        return Err(usage("features freeze needs -f TAG,... (the features to freeze)"));
    }
    let mut params = serde_json::Map::new();
    params.insert("font".into(), json!(font));
    params.insert("features".into(), json!(features));
    if let Some(output) = out_path {
        params.insert("output".into(), json!(output));
    }
    for (option, key) in [("script", "script"), ("lang", "lang"), ("use-suffix", "useSuffix")] {
        if let Some(v) = parsed.value(option) {
            params.insert(key.into(), json!(v));
        }
    }
    let replace = parsed.list("replace-names");
    if !replace.is_empty() {
        params.insert("replaceNames".into(), json!(replace));
    }
    for (option, key) in [
        ("suffix", "suffix"),
        ("info", "info"),
        ("zap-names", "zapNames"),
        ("report", "reportOnly"),
        ("in-place", "inPlace"),
        ("no-clobber", "noClobber"),
    ] {
        params.insert(key.into(), json!(parsed.switch(option)));
    }
    face_value(&mut params, parsed.value("face"));
    super::timestamp(&parsed, &mut params)?;
    let result = execute("font.freezeFeatures", params)?;
    if parsed.switch("json") {
        return io::with_input(font, || io::out_json(&result));
    }
    for s in result.get("skipped").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        io::warn(s);
    }
    let remapped = result.get("remapped").and_then(Value::as_array).cloned().unwrap_or_default();
    if parsed.switch("report") || parsed.switch("names") {
        for r in &remapped {
            let cp = r.get("codepoint").and_then(Value::as_u64).unwrap_or_default();
            let text = |key: &str| r.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            out(&format!("U+{cp:04X} {} -> {}", text("from"), text("to")))?;
        }
    }
    if let Some(output) = result.get("output").and_then(Value::as_str) {
        io::note(&format!("wrote {output} (characters remapped: {})", remapped.len()));
    }
    Ok(())
}

fn run(args: &[String]) -> Outcome {
    match args.first().map(String::as_str) {
        Some("normalize") => normalize(args.get(1..).unwrap_or_default()),
        Some("list") => list(args.get(1..).unwrap_or_default()),
        Some("decompile") => decompile(args.get(1..).unwrap_or_default()),
        Some("compile") => compile(args.get(1..).unwrap_or_default()),
        Some("lint") => lint(args.get(1..).unwrap_or_default()),
        Some("convert") => convert(args.get(1..).unwrap_or_default()),
        Some("freeze") => freeze(args.get(1..).unwrap_or_default()),
        _ => super::not_built(&SUBCOMMAND, args),
    }
}

/// The actions that print text: without `output` their command writes nothing.
const TEXT_COMMANDS: [&str; 3] = ["layout.decompileFeatures", "layout.convertSyntax", "layout.normalize"];

/// Runs one engine command, mapping its errors to exit statuses.
fn execute(command: &str, params: serde_json::Map<String, Value>) -> Result<Value, Failure> {
    let params = Value::Object(params);
    Session::new().execute(command, &params).map_err(|e| match e {
        glyphcraft_engine::EngineError::BadParams { .. } => Failure::Usage(e.to_string()),
        // A table error says nothing about which side of the run it came from.
        glyphcraft_engine::EngineError::Tables(_) => file_failure(command, &params, e.to_string()),
        other => crate::io::engine_failure(&other),
    })
}

/// A file error of `command`: an input that cannot be read, or an output that cannot be written.
fn file_failure(command: &str, params: &Value, message: String) -> Failure {
    if TEXT_COMMANDS.contains(&command) {
        // The same run without its output tells: it reads every input and writes nothing.
        let mut params = params.clone();
        let written = params.as_object_mut().and_then(|p| p.remove("output")).is_some();
        let reads = written && Session::new().execute(command, &params).is_ok();
        return if reads { Failure::Failed(message) } else { Failure::Input(message) };
    }
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let sources = params.get("source").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let mut files = sources.chain(text("source")).chain(text("goadb")).chain(text("glyphOrder"));
    if files.any(|f| !crate::io::is_input_file(std::path::Path::new(f))) {
        return Failure::Input(message);
    }
    match text("font") {
        Some(font) => judged(&[font], Failure::Failed(message)),
        None => Failure::Input(message),
    }
}

/// Refuses an output that is one of the files the action reads.
fn refuse_overwriting(parsed: &args::Parsed, output: Option<&str>) -> Outcome {
    let mut read: Vec<&str> = parsed.positional.iter().map(String::as_str).collect();
    read.extend(["font", "goadb"].iter().filter_map(|o| parsed.value(o)));
    refuse_inputs_as_outputs(&read, &[output, parsed.value("emit-fea")])
}

fn face_param(params: &mut serde_json::Map<String, Value>, input: &str, face: Option<&str>) -> Result<(), Failure> {
    if let Some(face) = face {
        params.insert("face".into(), json!(crate::io::face_number(input, face)?));
    }
    Ok(())
}

/// `features list FONT`: the scripts, language systems and features (`layout.listFeatures`).
fn list(args: &[String]) -> Outcome {
    let parsed = args::parse(LIST_OPTIONS, args)?;
    if parsed.help {
        return out(&format!("{}\n{}", super::help(&SUBCOMMAND), args::help("", LIST_OPTIONS)));
    }
    let [font] = parsed.positional.as_slice() else { return Err(usage("features list needs one FONT")) };
    let mut params = serde_json::Map::new();
    params.insert("font".into(), json!(font));
    if let Some(table) = parsed.value("table") {
        params.insert("table".into(), json!(table));
    }
    params.insert("lookups".into(), json!(parsed.switch("lookups")));
    if let Some(by) = parsed.value("by") {
        params.insert("by".into(), json!(by));
    }
    face_value(&mut params, parsed.value("face"));
    let result = execute("layout.listFeatures", params)?;
    if parsed.switch("json") {
        return io::with_input(font, || io::out_json(&result));
    }
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let lookups = |v: &Value| -> String {
        let Some(list) = v.get("lookups").and_then(Value::as_array) else { return String::new() };
        let items: Vec<String> = list
            .iter()
            .map(|l| {
                let index = l.get("index").and_then(Value::as_u64).unwrap_or_default();
                match l.get("type").and_then(Value::as_u64) {
                    Some(t) => format!("{index} (type {t})"),
                    None => index.to_string(),
                }
            })
            .collect();
        format!(": lookups {}", items.join(", "))
    };
    for f in result.get("features").and_then(Value::as_array).into_iter().flatten() {
        out(&format!("{} {}", text(f, "table"), text(f, "feature")))?;
        for s in f.get("systems").and_then(Value::as_array).into_iter().flatten() {
            out(&format!("  {}/{}{}", text(s, "script"), text(s, "language"), lookups(s)))?;
        }
    }
    for s in result.get("systems").and_then(Value::as_array).into_iter().flatten() {
        out(&format!("{} {}/{}", text(s, "table"), text(s, "script"), text(s, "language")))?;
        for f in s.get("features").and_then(Value::as_array).into_iter().flatten() {
            out(&format!("  {}{}", text(f, "feature"), lookups(f)))?;
        }
    }
    Ok(())
}

/// The options of `features compile` (M12.14).
const COMPILE_OPTIONS: &[OptSpec] = &[
    OptSpec::value("font", "FONT", "", "the font that gives the glyph set and receives the tables"),
    OptSpec::value("output", "FILE", "", "write the result to FILE (default: the font's name with .features)").short('o'),
    OptSpec::switch("in-place", false, "replace the font"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output file"),
    OptSpec::list("tables", "TAG", "", "build only these of BASE, GDEF, GPOS, GSUB, OS/2, head, hhea, name, vhea, STAT"),
    OptSpec::switch("debug-lookups", false, "add a Debg table recording where each lookup is defined, its name and a feature that uses it"),
    OptSpec::value("include-dir", "DIR", "", "the folder include() paths are read from (default: the source's folder)"),
    OptSpec::value("syntax", "fea|mti|volt", "", "the source's syntax (default: told from its first line)"),
    OptSpec::value("goadb", "FILE", "", "the source names glyphs by the development names this file maps"),
    OptSpec::value("emit-fea", "FILE", "", "for FontDame or VOLT input, also write the feature code it became"),
    OptSpec::switch("ship", false, "remove the VOLT source tables (TSIV, TSIS, TSIP, TSID)"),
    OptSpec::value("to", "font|ttx", "font", "write a font, or the built tables as TTX text"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection, by number, full name or PostScript name"),
    OptSpec::switch("json", false, "print the engine command's result as JSON"),
    super::TIMESTAMP,
];

/// The options of `features lint` (M12.14).
const LINT_OPTIONS: &[OptSpec] = &[
    OptSpec::value("font", "FONT", "", "check glyph names against this font"),
    OptSpec::value("glyph-order", "FILE", "", "check glyph names against this list (the first word of each line)"),
    OptSpec::value("include-dir", "DIR", "", "the folder include() paths are read from (default: the source's folder)"),
    OptSpec::value("warnings", "default|all", "default", "all: add notes on usually harmless conditions"),
    OptSpec::value("face", "N|NAME", "", "the face of a collection, by number, full name or PostScript name"),
    OptSpec::switch("json", false, "print the engine command's result as JSON"),
];

/// `file:line:column: severity: message` for one diagnostic of a compile or lint result.
fn diagnostic_line(d: &Value) -> String {
    let text = |key: &str| d.get(key).and_then(Value::as_str).unwrap_or_default();
    format!("{}{}: {}", io::diagnostic_place(d), text("severity"), text("message"))
}

fn face_value(params: &mut serde_json::Map<String, Value>, face: Option<&str>) {
    if let Some(face) = face {
        params.insert("face".into(), face.parse::<u64>().map(Value::from).unwrap_or_else(|_| json!(face)));
    }
}

/// `features compile FEATURES... --font FONT`: the code compiled into the font
/// (`layout.compileFeatures`).
fn compile(args: &[String]) -> Outcome {
    let parsed = args::parse(COMPILE_OPTIONS, args)?;
    if parsed.help {
        return out(&format!("{}\n{}", super::help(&SUBCOMMAND), args::help("", COMPILE_OPTIONS)));
    }
    if parsed.positional.is_empty() {
        return Err(usage("features compile needs FEATURES (one feature file, VOLT project, or one FontDame file per table)"));
    }
    let Some(font) = parsed.value("font") else { return Err(usage("features compile needs --font FONT")) };
    refuse_overwriting(&parsed, parsed.value("output"))?;
    let mut params = serde_json::Map::new();
    match parsed.positional.as_slice() {
        [one] => params.insert("source".into(), json!(one)),
        many => params.insert("source".into(), json!(many)),
    };
    params.insert("font".into(), json!(font));
    let tables = parsed.list("tables");
    if !tables.is_empty() {
        params.insert("tables".into(), json!(tables));
    }
    for (option, key) in
        [("output", "output"), ("include-dir", "includeDir"), ("syntax", "syntax"), ("goadb", "goadb"), ("emit-fea", "emitFea"), ("to", "to")]
    {
        if let Some(v) = parsed.value(option) {
            params.insert(key.into(), json!(v));
        }
    }
    for (option, key) in [("in-place", "inPlace"), ("no-clobber", "noClobber"), ("debug-lookups", "debugLookups"), ("ship", "ship")] {
        params.insert(key.into(), json!(parsed.switch(option)));
    }
    face_value(&mut params, parsed.value("face"));
    super::timestamp(&parsed, &mut params)?;
    let result = execute("layout.compileFeatures", params)?;
    if parsed.switch("json") {
        return io::with_input(parsed.positional.first().map(String::as_str).unwrap_or_default(), || io::out_json(&result));
    }
    for d in result.get("diagnostics").and_then(Value::as_array).into_iter().flatten() {
        io::warn(&diagnostic_line(d));
    }
    for w in result.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        io::warn(w);
    }
    let tables: Vec<&str> = result.get("tables").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let output = result.get("output").and_then(Value::as_str).unwrap_or_default();
    io::note(&format!("wrote {output} ({})", if tables.is_empty() { "no table built".to_string() } else { tables.join(", ") }));
    Ok(())
}

/// `features lint FEATURES`: the code checked without building a font (`layout.lintFeatures`).
/// Exit status 1 when it has errors.
fn lint(args: &[String]) -> Outcome {
    let parsed = args::parse(LINT_OPTIONS, args)?;
    if parsed.help {
        return out(&format!("{}\n{}", super::help(&SUBCOMMAND), args::help("", LINT_OPTIONS)));
    }
    let [source] = parsed.positional.as_slice() else { return Err(usage("features lint needs one FEATURES file")) };
    let mut params = serde_json::Map::new();
    params.insert("source".into(), json!(source));
    for (option, key) in [("font", "font"), ("glyph-order", "glyphOrder"), ("include-dir", "includeDir"), ("warnings", "warnings")] {
        if let Some(v) = parsed.value(option) {
            params.insert(key.into(), json!(v));
        }
    }
    face_value(&mut params, parsed.value("face"));
    let result = execute("layout.lintFeatures", params)?;
    if parsed.switch("json") {
        io::with_input(source, || io::out_json(&result))?;
    } else {
        for d in result.get("diagnostics").and_then(Value::as_array).into_iter().flatten() {
            out(&diagnostic_line(d))?;
        }
    }
    match result.get("errors").and_then(Value::as_u64).unwrap_or_default() {
        0 => Ok(()),
        1 => Err(Failure::Found("the feature code has 1 error".into())),
        n => Err(Failure::Found(format!("the feature code has {n} errors"))),
    }
}

/// `features decompile FONT`: the layout tables as feature code (`layout.decompileFeatures`).
fn decompile(args: &[String]) -> Outcome {
    let parsed = args::parse(DECOMPILE_OPTIONS, args)?;
    if parsed.help {
        return out(&format!("{}\n{}", super::help(&SUBCOMMAND), args::help("", DECOMPILE_OPTIONS)));
    }
    let [font] = parsed.positional.as_slice() else { return Err(usage("features decompile needs one FONT")) };
    let mut params = serde_json::Map::new();
    params.insert("font".into(), json!(font));
    let tables = parsed.list("table");
    if !tables.is_empty() {
        params.insert("tables".into(), json!(tables));
    }
    let features = parsed.list("features");
    if !features.is_empty() {
        params.insert("features".into(), json!(features));
    }
    params.insert("showExtensions".into(), json!(parsed.switch("show-extensions")));
    for (option, key) in [("names", "names"), ("goadb", "goadb"), ("classes", "classes")] {
        if let Some(v) = parsed.value(option) {
            params.insert(key.into(), json!(v));
        }
    }
    face_value(&mut params, parsed.value("face"));
    refuse_overwriting(&parsed, parsed.value("output"))?;
    if let Some(output) = parsed.value("output") {
        params.insert("output".into(), json!(output));
        params.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    }
    let result = execute("layout.decompileFeatures", params)?;
    for item in result.get("unsupported").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        io::warn(&format!("not written as feature code: {item}"));
    }
    match result.get("text").and_then(Value::as_str) {
        Some(text) if !text.is_empty() => out(text.strip_suffix('\n').unwrap_or(text)),
        _ => Ok(()),
    }
}

/// `features convert INPUT...`: a VOLT project or FontDame layout text as feature code or TTX
/// (`layout.convertSyntax`).
fn convert(args: &[String]) -> Outcome {
    let parsed = args::parse(CONVERT_OPTIONS, args)?;
    if parsed.help {
        return out(&format!("{}\n{}", super::help(&SUBCOMMAND), args::help("", CONVERT_OPTIONS)));
    }
    if parsed.positional.is_empty() {
        return Err(usage("features convert needs at least one INPUT"));
    }
    let mut params = serde_json::Map::new();
    params.insert("input".into(), json!(parsed.positional));
    let tables = parsed.list("table");
    if !tables.is_empty() {
        params.insert("tables".into(), json!(tables));
    }
    for (option, key) in [("to", "to"), ("font", "font")] {
        if let Some(v) = parsed.value(option) {
            params.insert(key.into(), json!(v));
        }
    }
    face_param(&mut params, parsed.value("font").unwrap_or_default(), parsed.value("face"))?;
    refuse_overwriting(&parsed, parsed.value("output"))?;
    if let Some(output) = parsed.value("output") {
        params.insert("output".into(), json!(output));
        params.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    }
    let result = execute("layout.convertSyntax", params)?;
    for warning in result.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        io::warn(warning);
    }
    match result.get("text").and_then(Value::as_str) {
        Some(text) if !text.is_empty() => out(text.strip_suffix('\n').unwrap_or(text)),
        _ => Ok(()),
    }
}

/// `features normalize FONT`: the layout rules as canonical text (`layout.normalize`).
fn normalize(args: &[String]) -> Outcome {
    let parsed = args::parse(NORMALIZE_OPTIONS, args)?;
    if parsed.help {
        return out(&format!("{}\n{}", super::help(&SUBCOMMAND), args::help("", NORMALIZE_OPTIONS)));
    }
    let [font] = parsed.positional.as_slice() else { return Err(usage("features normalize needs one FONT")) };
    let mut params = serde_json::Map::new();
    params.insert("font".into(), json!(font));
    if let Some(table) = parsed.value("table") {
        params.insert("table".into(), json!(table));
    }
    face_param(&mut params, font, parsed.value("face"))?;
    let mut location = serde_json::Map::new();
    for item in parsed.list("location") {
        let Some((axis, value)) = item.split_once('=') else { return Err(usage(format!("--location takes AXIS=VALUE, got `{item}`"))) };
        let value: f64 = value
            .trim()
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite())
            .ok_or_else(|| usage(format!("--location {axis}: `{value}` is not a number")))?;
        location.insert(axis.trim().to_string(), json!(value));
    }
    if !location.is_empty() {
        params.insert("location".into(), Value::Object(location));
    }
    refuse_overwriting(&parsed, parsed.value("output"))?;
    if let Some(output) = parsed.value("output") {
        params.insert("output".into(), json!(output));
        params.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    }
    let result = execute("layout.normalize", params)?;
    match result.get("text").and_then(Value::as_str) {
        Some(text) if !text.is_empty() => out(text.strip_suffix('\n').unwrap_or(text)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_normalize_exit_statuses() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!((SUBCOMMAND.run)(&a(&["normalize", "--help"])).is_ok());
        assert_eq!((SUBCOMMAND.run)(&a(&["normalize"])).unwrap_err().exit_code(), 2, "no FONT is a usage error");
        assert_eq!((SUBCOMMAND.run)(&a(&["normalize", "f.ttf", "--location", "wght"])).unwrap_err().exit_code(), 2);
        let missing = std::env::temp_dir().join(format!("glyphcraft-no-such-font-{}.ttf", std::process::id()));
        let e = (SUBCOMMAND.run)(&a(&["normalize", &missing.to_string_lossy()])).unwrap_err();
        assert_eq!(e.exit_code(), 3, "{}", e.message());
    }

    #[test]
    fn features_compile_and_lint_exit_statuses() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for action in ["compile", "lint"] {
            assert!((SUBCOMMAND.run)(&a(&[action, "--help"])).is_ok());
            assert_eq!((SUBCOMMAND.run)(&a(&[action])).unwrap_err().exit_code(), 2, "{action}: no FEATURES is a usage error");
        }
        assert_eq!((SUBCOMMAND.run)(&a(&["compile", "f.fea"])).unwrap_err().exit_code(), 2, "compile needs --font");
        let dir = std::env::temp_dir().join(format!("glyphcraft-features-lint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("missing.fea");
        assert_eq!((SUBCOMMAND.run)(&a(&["lint", &missing.to_string_lossy()])).unwrap_err().exit_code(), 3);
        let good = dir.join("good.fea");
        std::fs::write(&good, "feature liga {\n  sub f i by f_i;\n} liga;\n").unwrap();
        assert!((SUBCOMMAND.run)(&a(&["lint", &good.to_string_lossy()])).is_ok(), "glyph names are not checked without a glyph set");
        let bad = dir.join("bad.fea");
        std::fs::write(&bad, "feature liga {\n  sub f i by f_i\n} liga;\n").unwrap();
        assert_eq!((SUBCOMMAND.run)(&a(&["lint", &bad.to_string_lossy()])).unwrap_err().exit_code(), 1, "errors found");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn features_list_and_decompile_exit_statuses() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for action in ["list", "decompile"] {
            assert!((SUBCOMMAND.run)(&a(&[action, "--help"])).is_ok());
            assert_eq!((SUBCOMMAND.run)(&a(&[action])).unwrap_err().exit_code(), 2, "{action}: no FONT is a usage error");
            let missing = std::env::temp_dir().join(format!("glyphcraft-no-such-font-{}.ttf", std::process::id()));
            let e = (SUBCOMMAND.run)(&a(&[action, &missing.to_string_lossy()])).unwrap_err();
            assert_eq!(e.exit_code(), 3, "{action}: {}", e.message());
        }
    }

    #[test]
    fn features_convert_exit_statuses() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!((SUBCOMMAND.run)(&a(&["convert", "--help"])).is_ok());
        assert_eq!((SUBCOMMAND.run)(&a(&["convert"])).unwrap_err().exit_code(), 2, "no INPUT is a usage error");
        assert_eq!((SUBCOMMAND.run)(&a(&["convert", "x.vtp", "--to", "pdf"])).unwrap_err().exit_code(), 2);
        let missing = std::env::temp_dir().join(format!("glyphcraft-no-such-project-{}.vtp", std::process::id()));
        let e = (SUBCOMMAND.run)(&a(&["convert", &missing.to_string_lossy()])).unwrap_err();
        assert_eq!(e.exit_code(), 3, "{}", e.message());
    }
}
