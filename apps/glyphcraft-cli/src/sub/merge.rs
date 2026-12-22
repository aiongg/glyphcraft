//! `glyphcraft-cli merge` (M12.23): one `font.merge` run. The per-font options (`--map`,
//! `--glyphs`, `--exclude-glyphs`, `--fd`, `--exclude-fd`, `--face`) apply to the FONT before
//! them, so they are taken out of the arguments before the rest is parsed.

use glyphcraft_engine::Session;
use serde_json::{Map, Value, json};

use crate::args::{self, Aside, Kind, OptSpec};
use crate::io::{self, Failure, Outcome, execute, note, out, out_json, read_input, usage, warn};

use super::Subcommand;
use super::collection::keep_inputs;

pub const SUBCOMMAND: Subcommand = Subcommand { name: "merge", summary: "Merge fonts into one", usage: USAGE, options: OPTIONS, actions: &[], run };

const USAGE: &str = "\
  glyphcraft-cli merge FONT [--map FILE] [--glyphs LIST] FONT [--map FILE] ... -o OUT [options]
      Combine fonts into one: compiled TrueType or CFF fonts, Type 1 fonts or bare CFF
      tables. Without maps, every glyph of every font is kept (a name already used gets .1,
      .2 ...), the cmaps are united with the earlier font keeping a shared character, and
      GSUB, GPOS and GDEF are merged; font-wide values take the extremes or the first font's.
      A map file or glyph selection after a FONT takes only those glyphs from it, renamed as
      the map says, with every font-wide value from the first font and no layout unless
      --layout asks for it. Numeric names in a map, --cid-info or a CID-keyed first font make
      a CFF result CID-keyed, with one Font DICT per input font. A font program as the first
      FONT gives a bare CFF result; --to converts the result.
";

/// The options, as data (M12.23).
const OPTIONS: &[OptSpec] = &[
    OptSpec::value("map", "FILE", "", "glyph map for the preceding FONT: 'new-name source-name' per line"),
    OptSpec::list("glyphs", "SELECTOR", "", "take only these glyphs from the preceding FONT"),
    OptSpec::list("exclude-glyphs", "SELECTOR", "", "leave these glyphs of the preceding FONT out"),
    OptSpec::list("fd", "N", "", "take only glyphs of these Font DICTs from the preceding CID-keyed FONT"),
    OptSpec::list("exclude-fd", "N", "", "leave glyphs of these Font DICTs of the preceding CID-keyed FONT out"),
    OptSpec::value("face", "N|NAME", "", "the face of the preceding FONT when it is a collection"),
    OptSpec::value("input-list", "FILE", "", "read font paths from this file, one per line, '#' comments"),
    OptSpec::value("layout", "merge|base|drop", "", "merge every font's layout, keep the first font's, or drop it (default merge, drop with maps)"),
    OptSpec::value("duplicates", "first|last|error|rename", "", "what to do with a glyph name two fonts share (default rename, first with maps)"),
    OptSpec::list("drop-tables", "TAG", "", "tables to leave out of the result"),
    OptSpec::value("import-ttx", "FILE", "", "compile this XML dump into the result after merging"),
    OptSpec::value("cid-info", "FILE", "", "make the result CID-keyed, its top-level values from this cidfontinfo file"),
    OptSpec::value("hint-dict-from", "FONT", "", "take the hint values and underline metrics of this CFF or Type 1 font"),
    OptSpec::value("ps-name", "NAME", "", "the PostScript name the first map's header would give (CFF results)"),
    OptSpec::value("language-group", "0|1", "", "the language group the first map's header would give (CFF results)"),
    OptSpec::value("to", "ttf|otf|otf-cff2|cff|cff2", "", "convert the result to this format"),
    OptSpec::value("output", "OUT", "", "the output file").short('o'),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output"),
    super::TIMESTAMP,
    OptSpec::switch("json", false, "print the result as JSON"),
];

/// Options that belong to the FONT before them, with their engine parameter names.
const PER_FONT: [(&str, &str); 6] =
    [("map", "map"), ("glyphs", "glyphs"), ("exclude-glyphs", "excludeGlyphs"), ("fd", "fd"), ("exclude-fd", "excludeFd"), ("face", "face")];

fn run(args: &[String]) -> Outcome {
    let (mut fonts, rest) = split(&args::spell_out(OPTIONS, args)?)?;
    let per_font = fonts.iter().any(|f| f.keys().any(|k| k != "path"));
    let left_out = per_font.then_some("the options that follow a FONT (--map, --glyphs, --exclude-glyphs, --fd, --exclude-fd and --face)");
    let parsed = args::parse_aside(OPTIONS, &rest, &Aside { left_out, ..Aside::default() })?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    for (name, _) in PER_FONT {
        if parsed.values.get(name).is_some_and(|v| !matches!(v, args::OptValue::List(l) if l.is_empty())) {
            return Err(usage(format!("--{name} must follow the FONT it applies to")));
        }
    }
    let mut listed: Vec<Map<String, Value>> = Vec::new();
    if let Some(list) = parsed.value("input-list") {
        let text = String::from_utf8(read_input(list)?).map_err(|_| Failure::Input(format!("{list} is not UTF-8 text")))?;
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            listed.push(font_item(line));
        }
    }
    listed.extend(parsed.positional.iter().map(|p| font_item(p)));
    listed.append(&mut fonts);
    let listed = named_fonts(listed)?;
    if listed.is_empty() {
        return Err(usage(super::help(&SUBCOMMAND)));
    }
    let Some(output) = parsed.value("output") else { return Err(usage("give the output file with -o")) };

    let read: Vec<String> =
        listed.iter().flat_map(|f| ["path", "map"].into_iter().filter_map(move |k| f.get(k)).filter_map(Value::as_str)).map(str::to_string).collect();
    let files = ["input-list", "import-ttx", "cid-info", "hint-dict-from"].into_iter().filter_map(|o| parsed.value(o)).map(str::to_string);
    let _inputs = keep_inputs(&parsed, read.into_iter().chain(files));
    let mut params = Map::new();
    params.insert("fonts".into(), Value::Array(listed.into_iter().map(Value::Object).collect()));
    params.insert("output".into(), json!(output));
    params.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    for (key, name) in [
        ("layout", "layout"),
        ("duplicates", "duplicates"),
        ("importTtx", "import-ttx"),
        ("cidInfo", "cid-info"),
        ("hintDictFrom", "hint-dict-from"),
        ("psName", "ps-name"),
        ("to", "to"),
    ] {
        if let Some(v) = parsed.value(name) {
            params.insert(key.into(), json!(v));
        }
    }
    if let Some(group) = parsed.value("language-group") {
        params.insert("languageGroup".into(), group.parse::<u64>().map(Value::from).unwrap_or_else(|_| json!(group)));
    }
    super::timestamp(&parsed, &mut params)?;
    if !parsed.list("drop-tables").is_empty() {
        params.insert("dropTables".into(), json!(parsed.list("drop-tables")));
    }

    let result = execute(&mut Session::new(), "font.merge", &Value::Object(params))?;
    if parsed.switch("json") {
        return out_json(&result);
    }
    let strings = |key: &str| -> Vec<String> {
        result.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    };
    for line in strings("conflicts") {
        note(&line);
    }
    for line in strings("warnings") {
        warn(&line);
    }
    out(&format!(
        "{} glyphs -> {}",
        result.get("glyphCount").and_then(Value::as_u64).unwrap_or(0),
        result.get("output").and_then(Value::as_str).unwrap_or("?")
    ))
}

/// The fonts with standard input in place of `-`, wildcards expanded on Windows, and a warning
/// for each name that disagrees with its content. The options of a wildcard go to every match.
fn named_fonts(listed: Vec<Map<String, Value>>) -> Result<Vec<Map<String, Value>>, Failure> {
    let mut fonts = Vec::with_capacity(listed.len());
    let mut piped = false;
    for item in listed {
        let given = item.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
        let paths = if given == "-" {
            if std::mem::replace(&mut piped, true) {
                return Err(usage("standard input can be read once"));
            }
            vec![io::stdin_place()?]
        } else if cfg!(windows) {
            args::expand_wildcards(&given)?
        } else {
            vec![given]
        };
        for path in paths {
            io::warn_mismatch(&path);
            let mut font = item.clone();
            font.insert("path".into(), json!(path));
            fonts.push(font);
        }
    }
    Ok(fonts)
}

fn font_item(path: &str) -> Map<String, Value> {
    let mut item = Map::new();
    item.insert("path".into(), json!(path));
    item
}

type Split = (Vec<Map<String, Value>>, Vec<String>);

/// The FONT arguments with the per-font options attached, and every other argument.
fn split(args: &[String]) -> Result<Split, Failure> {
    let mut fonts: Vec<Map<String, Value>> = Vec::new();
    let mut rest: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--" {
            fonts.extend(it.by_ref().map(|a| font_item(a)));
            break;
        }
        let Some(body) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-').filter(|b| b.len() == 1)) else {
            // `-vv`, which is not the short option of one letter read below.
            if arg.starts_with('@') || (arg.starts_with('-') && arg.len() > 1) {
                rest.push(arg.clone());
            } else {
                fonts.push(font_item(arg));
            }
            continue;
        };
        let (name, inline) = match body.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (body, None),
        };
        if let Some((_, key)) = PER_FONT.iter().find(|(n, _)| *n == name) {
            let value = match inline {
                Some(v) => v,
                None => it.next().cloned().ok_or_else(|| usage(format!("--{name} needs a value")))?,
            };
            let Some(font) = fonts.last_mut() else { return Err(usage(format!("--{name} must follow the FONT it applies to"))) };
            let value = match *key {
                "glyphs" | "excludeGlyphs" => json!(value.split(',').filter(|s| !s.is_empty()).collect::<Vec<_>>()),
                "fd" | "excludeFd" => {
                    let number = |s: &str| s.trim().parse::<u64>().map_err(|_| usage(format!("--{name} needs Font DICT indexes: `{s}` is not one")));
                    json!(value.split(',').filter(|s| !s.trim().is_empty()).map(number).collect::<Result<Vec<u64>, Failure>>()?)
                }
                "face" => value.parse::<u64>().map(Value::from).unwrap_or_else(|_| json!(value)),
                _ => json!(value),
            };
            font.insert((*key).into(), value);
            continue;
        }
        rest.push(arg.clone());
        // A value option given as two arguments takes the next one with it.
        let spec = OPTIONS.iter().chain(args::GLOBAL).find(|s| s.name == name || (name.len() == 1 && s.short.is_some_and(|c| name.starts_with(c))));
        if inline.is_none()
            && spec.is_some_and(|s| s.kind != Kind::Switch)
            && let Some(value) = it.next()
        {
            rest.push(value.clone());
        }
    }
    Ok((fonts, rest))
}
