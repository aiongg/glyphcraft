//! `glyphcraft-cli variations` (M12.33, M12.34). Each action runs one engine command: `map`
//! `variations.mapCoordinates`, `build-avar` `variations.buildAvar`, `plan-avar`
//! `variations.planAvar`, `build-hvar` `variations.buildHvar`, `model`
//! `variations.describeModel` and `plot` `variations.plot`; `reachable` runs
//! `variations.reachable`, `analyze` `variations.analyzeAvar` and `plot --avar`
//! `variations.plotAvar`.

use glyphcraft_engine::format::output;
use serde_json::{Map, Value, json};

use crate::args::{self, OptSpec, Parsed};
use crate::io::{self, Failure, Outcome, out, usage};

use super::Subcommand;
use super::autohint::{judged, refuse_inputs_as_outputs, refuse_stdout, refuse_unnamed_output, refuse_unused};

pub const SUBCOMMAND: Subcommand = Subcommand {
    name: "variations",
    summary: "Variation utilities: coordinates, avar, HVAR, models",
    usage: USAGE,
    options: OPTIONS,
    actions: &["build-avar", "plan-avar", "map", "reachable", "analyze", "build-hvar", "model", "plot"],
    run,
};

const USAGE: &str = "\
  glyphcraft-cli variations build-avar|plan-avar|map|reachable|analyze|build-hvar|model|plot INPUT [args]
  glyphcraft-cli variations build-avar FONT [DESIGNSPACE] [-o OUT]
  glyphcraft-cli variations plan-avar FONT [--weights LIST] [--widths LIST] [--slants LIST] [--sizes LIST] [--samples N] [--glyphs LIST] [--pins AXIS=FROM:TO,...] [--design-limits AXIS=MIN:DEF:MAX] [--sanitize] [--plot FILE] [-o OUT]
  glyphcraft-cli variations map FONT [AXIS=VALUE...] [--from user|normalized] [--to normalized|user] [--all-axes]
  glyphcraft-cli variations map FONT [AXIS=VALUE...] --reverse|--roundtrip [--pin AXIS[=VALUE],...] [--vary TAGS] [--tolerance N] [--show-error]
  glyphcraft-cli variations reachable FONT [AXIS=VALUE...] [--from user|normalized] [--tolerance N]
  glyphcraft-cli variations analyze FONT [--contour AXIS=LEVEL --axes TAGS [--at AXIS=VALUE,...] [--samples N]]
  glyphcraft-cli variations build-hvar FONT [--no-vvar] [--replace] [-o OUT]
  glyphcraft-cli variations model (DESIGNSPACE | --locations LOC...) [--json]
  glyphcraft-cli variations plot (DESIGNSPACE | FONT | --locations LOC...) [-o OUT.svg]
  glyphcraft-cli variations plot FONT --avar --axes TAGS [--out-axis TAG] [--at AXIS=VALUE,...] [--samples N] [--levels LIST] [-o OUT.svg]
";

/// The options, as data (M12.33, M12.34).
const OPTIONS: &[OptSpec] = &[
    // M12.33
    OptSpec::value(
        "output",
        "FILE",
        "",
        "build-avar, plan-avar, build-hvar, plot: the output file (default: FONT.avar.EXT or FONT.hvar.EXT; plot prints the SVG)",
    )
    .short('o'),
    OptSpec::value("output-dir", "DIR", "", "build-avar, plan-avar, build-hvar: the folder the output goes into"),
    OptSpec::switch("in-place", false, "build-avar, plan-avar, build-hvar: replace the input font"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output"),
    OptSpec::value("from", "SPACE", "", "map, reachable: the space of the input values, user (default) or normalized"),
    OptSpec::value(
        "to",
        "SPACE",
        "",
        "map: the space printed, normalized or user (default: the space other than --from; user with --reverse or --roundtrip)",
    ),
    OptSpec::switch("all-axes", false, "map: also print the axes that end at their default"),
    OptSpec::value("face", "N|NAME", "", "map, reachable, analyze, plot --avar: the font of a collection, from 0"),
    super::TIMESTAMP,
    // P12.cli.13
    OptSpec::switch("reverse", false, "map: find the inputs that avar maps to the values given"),
    OptSpec::switch("roundtrip", false, "map: map the values given through avar, then find inputs that map there"),
    OptSpec::list("pin", "AXIS[=VALUE],...", "", "map --reverse: inputs fixed at a user value, or at their default without one"),
    OptSpec::list("vary", "TAGS", "", "map --reverse: the only inputs that may move (overrides hidden flags)"),
    OptSpec::switch("show-error", false, "map --reverse: print the normalized distance from the target"),
    OptSpec::value("tolerance", "N", "", "map --reverse, reachable: the normalized output distance that counts as equal (default 1/16384)"),
    OptSpec::value("contour", "AXIS=LEVEL", "", "analyze: the level set of one normalized output over the --axes inputs"),
    OptSpec::list("at", "AXIS=VALUE,...", "", "analyze --contour, plot --avar: user values of the other inputs"),
    OptSpec::switch("avar", false, "plot: draw the avar mapping over the --axes inputs"),
    OptSpec::value("out-axis", "TAG", "", "plot --avar: the output drawn (default: the first of --axes)"),
    OptSpec::list("levels", "LIST", "", "plot --avar: the normalized output levels of the curves of a two-axis plot"),
    OptSpec::switch("json", false, "print the engine command's result as JSON"),
    // M12.34
    OptSpec::switch("vvar", true, "build-hvar: also build VVAR when the font has vertical metrics (--no-vvar: never)"),
    OptSpec::switch("replace", false, "build-hvar: rebuild a table the font already has"),
    OptSpec::switch(
        "locations",
        false,
        "model, plot: the arguments are master locations, normalised: comma-separated values (axes A, B, C…) or AXIS=VALUE items (put -- before a location that starts with -)",
    ),
    OptSpec::list("axes", "TAGS", "", "plot: the one or two axes to plot when there are more; analyze --contour, plot --avar: the input axes"),
    OptSpec::value("weights", "LIST", "", "plan-avar: the weights to place (default: 50 to 950 in steps of 50)"),
    OptSpec::value("widths", "LIST", "", "plan-avar: the widths to place (default: 25 to 200 in steps of 12.5)"),
    OptSpec::value("slants", "LIST", "", "plan-avar: the slant angles to place (default: the angles of tangents -1 to 1 in steps of 0.05)"),
    OptSpec::value("sizes", "LIST", "", "plan-avar: the optical sizes to place (default: 5 to 288)"),
    OptSpec::value(
        "samples",
        "N",
        "",
        "plan-avar: measurements between two pins (default 8); analyze --contour, plot --avar: grid samples along an axis (default 33)",
    ),
    OptSpec::list("glyphs", "LIST", "", "plan-avar: the glyphs to measure, each NAME or NAME:FREQUENCY (default: every glyph once)"),
    OptSpec::list("pins", "AXIS=FROM:TO,...", "", "plan-avar: user values that map exactly to design values"),
    OptSpec::list("design-limits", "AXIS=MIN:DEF:MAX,...", "", "plan-avar: the design extent of an axis"),
    OptSpec::switch("sanitize", false, "plan-avar: warn when the measurements at the axis limits disagree with the axis values"),
    OptSpec::value("plot", "FILE", "", "plan-avar: write an SVG chart of the planned maps"),
];

fn run(args: &[String]) -> Outcome {
    match args.first().map(String::as_str) {
        Some("map") => map(&parse(args)?),
        Some("reachable") => reachable(&parse(args)?),
        Some("analyze") => analyze(&parse(args)?),
        Some("build-avar") => build_avar(&parse(args)?),
        Some("build-hvar") => build_hvar(&parse(args)?),
        Some("model") => model(&parse(args)?),
        Some("plot") => plot(&parse(args)?),
        Some("plan-avar") => plan_avar(&parse(args)?),
        _ if args.iter().any(|a| a == "-h" || a == "--help") => out(&super::help(&SUBCOMMAND)),
        _ => super::not_built(&SUBCOMMAND, args),
    }
}

/// The arguments after the action word.
fn parse(args: &[String]) -> Result<Parsed, Failure> {
    let parsed = args::parse(OPTIONS, args.get(1..).unwrap_or_default())?;
    let action = args.first().map(String::as_str).unwrap_or_default();
    if !parsed.help {
        refuse_unused(&parsed, OPTIONS, &format!("variations {action}"), options_of(action))?;
        if matches!(action, "build-avar" | "plan-avar" | "build-hvar") {
            refuse_unnamed_output(&parsed)?;
            refuse_stdout(parsed.value("output"))?;
        }
    }
    Ok(parsed)
}

/// The options `action` reads.
fn options_of(action: &str) -> &'static [&'static str] {
    match action {
        "map" => &["from", "to", "all-axes", "face", "json", "reverse", "roundtrip", "pin", "vary", "show-error", "tolerance"],
        "reachable" => &["from", "face", "tolerance", "json"],
        "analyze" => &["face", "contour", "axes", "at", "samples", "json"],
        "build-avar" => &["output", "output-dir", "in-place", "no-clobber", "json", "timestamp"],
        "build-hvar" => &["output", "output-dir", "in-place", "no-clobber", "json", "vvar", "replace", "timestamp"],
        "plan-avar" => &[
            "output",
            "output-dir",
            "in-place",
            "no-clobber",
            "json",
            "timestamp",
            "weights",
            "widths",
            "slants",
            "sizes",
            "samples",
            "glyphs",
            "pins",
            "design-limits",
            "sanitize",
            "plot",
        ],
        "model" => &["locations", "json"],
        "plot" => &["output", "no-clobber", "locations", "axes", "json", "avar", "out-axis", "at", "samples", "levels", "face"],
        _ => &[],
    }
}

/// Runs an engine command; exit status 3 when it failed and `font` cannot be read.
fn execute(id: &str, params: &Value, font: Option<&str>) -> Result<Value, Failure> {
    let mut session = glyphcraft_engine::Session::new();
    io::execute(&mut session, id, params).map_err(|f| judged(font.as_slice(), f))
}

/// `AXIS=VALUE` arguments as an `{axis: value}` object.
fn coordinates<'a>(items: impl IntoIterator<Item = &'a String>) -> Result<Map<String, Value>, Failure> {
    let mut location = Map::new();
    for item in items {
        let (tag, value) = item
            .split_once('=')
            .filter(|(t, v)| !t.is_empty() && !v.is_empty())
            .ok_or_else(|| usage(format!("invalid coordinate `{item}`: give AXIS=VALUE, e.g. wght=500")))?;
        let v: f64 = value
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite())
            .ok_or_else(|| usage(format!("invalid coordinate value in `{item}`: give a number after `=`")))?;
        location.insert(tag.to_string(), json!(v));
    }
    Ok(location)
}

/// Adds the `--face` and `--tolerance` options to `params`.
fn with_numbers(parsed: &Parsed, params: &mut Value) -> Outcome {
    let Some(obj) = params.as_object_mut() else { return Ok(()) };
    if let Some(face) = parsed.value("face") {
        let font = obj.get("font").and_then(Value::as_str).unwrap_or_default();
        let face = io::face_number(font, face)?;
        obj.insert("face".into(), json!(face));
    }
    if let Some(t) = parsed.value("tolerance") {
        let t: f64 = t.parse().ok().filter(|t: &f64| t.is_finite()).ok_or_else(|| usage(format!("--tolerance takes a number, got `{t}`")))?;
        obj.insert("tolerance".into(), json!(t));
    }
    Ok(())
}

fn map(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let (font, coords) = parsed.positional.split_first().ok_or_else(|| usage("variations map needs a FONT"))?;
    let location = coordinates(coords)?;
    if parsed.switch("show-error") && !parsed.switch("reverse") && !parsed.switch("roundtrip") {
        return Err(usage("--show-error needs --reverse or --roundtrip"));
    }
    let mut params = json!({ "font": font, "location": location, "allAxes": parsed.switch("all-axes") });
    for (option, key) in [("from", "from"), ("to", "to")] {
        if let (Some(v), Some(obj)) = (parsed.value(option), params.as_object_mut()) {
            obj.insert(key.into(), json!(v));
        }
    }
    if let Some(obj) = params.as_object_mut() {
        for key in ["reverse", "roundtrip"] {
            if parsed.switch(key) {
                obj.insert(key.into(), json!(true));
            }
        }
        if !parsed.list("pin").is_empty() {
            let mut pins = Map::new();
            for item in parsed.list("pin") {
                let (tag, value) = match item.split_once('=') {
                    Some((tag, v)) => {
                        let v: f64 = v
                            .parse()
                            .ok()
                            .filter(|v: &f64| v.is_finite())
                            .ok_or_else(|| usage(format!("invalid --pin item `{item}`: give AXIS=VALUE")))?;
                        (tag, json!(v))
                    }
                    None => (item.as_str(), Value::Null),
                };
                if pins.insert(tag.to_string(), value).is_some() {
                    return Err(usage(format!("--pin names the axis `{tag}` twice")));
                }
            }
            obj.insert("pins".into(), Value::Object(pins));
        }
        if !parsed.list("vary").is_empty() {
            obj.insert("vary".into(), json!(parsed.list("vary")));
        }
    }
    with_numbers(parsed, &mut params)?;
    let result = execute("variations.mapCoordinates", &params, Some(font))?;
    if result.get("complete") == Some(&json!(false)) {
        io::note("the search stopped at its work limit: these are the nearest inputs found");
    }
    if parsed.switch("json") {
        return io::out_json(&result);
    }
    if parsed.switch("show-error")
        && let Some(error) = result.get("error").and_then(Value::as_f64)
    {
        io::note(&format!("normalized residual error: {}", format_g(error)));
    }
    let shown = result.get("location").and_then(Value::as_object);
    for axis in result.get("axes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if let Some(v) = shown.and_then(|m| m.get(axis)).and_then(Value::as_f64) {
            out(&format!("{axis}={}", format_g(v)))?;
        }
    }
    Ok(())
}

fn reachable(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let (font, coords) = parsed.positional.split_first().ok_or_else(|| usage("variations reachable needs a FONT"))?;
    readable(font)?;
    let mut params = json!({ "font": font, "location": coordinates(coords)? });
    if let (Some(v), Some(obj)) = (parsed.value("from"), params.as_object_mut()) {
        obj.insert("from".into(), json!(v));
    }
    with_numbers(parsed, &mut params)?;
    io::out_json(&execute("variations.reachable", &params, Some(font))?)
}

/// The `--at` items as an `{axis: value}` object; `None` without any.
fn at_location(parsed: &Parsed) -> Result<Option<Value>, Failure> {
    let items = parsed.list("at");
    Ok(if items.is_empty() { None } else { Some(Value::Object(coordinates(items)?)) })
}

/// `--samples` as a whole number.
fn samples(parsed: &Parsed) -> Result<Option<Value>, Failure> {
    parsed
        .value("samples")
        .map(|n| n.parse::<u32>().map(|n| json!(n)).map_err(|_| usage(format!("--samples takes a whole number, got `{n}`"))))
        .transpose()
}

fn analyze(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let font = match parsed.positional.as_slice() {
        [font] => font,
        [] => return Err(usage("variations analyze needs a FONT")),
        _ => return Err(usage("variations analyze takes one FONT")),
    };
    readable(font)?;
    let mut params = json!({ "font": font });
    if let Some(level) = parsed.value("contour") {
        let items = [level.to_string()];
        let Some((output, level)) = coordinates(&items)?.into_iter().next() else { return Err(usage("--contour takes AXIS=LEVEL")) };
        if parsed.list("axes").is_empty() {
            return Err(usage("--contour needs --axes"));
        }
        let mut contour = json!({ "output": output, "level": level, "axes": parsed.list("axes") });
        if let Some(obj) = contour.as_object_mut() {
            if let Some(at) = at_location(parsed)? {
                obj.insert("at".into(), at);
            }
            if let Some(n) = samples(parsed)? {
                obj.insert("samples".into(), n);
            }
        }
        if let Some(obj) = params.as_object_mut() {
            obj.insert("contour".into(), contour);
        }
    } else if !parsed.list("axes").is_empty() || !parsed.list("at").is_empty() || parsed.value("samples").is_some() {
        return Err(usage("--axes, --at and --samples need --contour"));
    }
    with_numbers(parsed, &mut params)?;
    io::out_json(&execute("variations.analyzeAvar", &params, Some(font))?)
}

fn build_avar(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let (font, designspace) = match parsed.positional.as_slice() {
        [font] => (font, None),
        [font, ds] => (font, Some(ds)),
        [] => return Err(usage("variations build-avar needs a FONT")),
        _ => return Err(usage("variations build-avar takes a FONT and at most one DESIGNSPACE")),
    };
    let mut params = json!({
        "font": font,
        "inPlace": parsed.switch("in-place"),
        "noClobber": parsed.switch("no-clobber"),
    });
    if let Some(obj) = params.as_object_mut() {
        for (key, value) in
            [("designspace", designspace.map(String::as_str)), ("output", parsed.value("output")), ("outputDir", parsed.value("output-dir"))]
        {
            if let Some(v) = value {
                obj.insert(key.into(), json!(v));
            }
        }
    }
    if let Some(ds) = designspace {
        readable(ds)?;
        refuse_inputs_as_outputs(&[ds], &[parsed.value("output")])?;
    }
    with_timestamp(parsed, &mut params)?;
    let result = execute("variations.buildAvar", &params, Some(font))?;
    if parsed.switch("json") {
        return io::out_json(&result);
    }
    if result.get("avar") == Some(&json!(false)) {
        io::note("every axis map is the identity: the font has no avar table");
    }
    out(result.get("output").and_then(Value::as_str).unwrap_or_default())
}

/// Exit status 3 for an input that cannot be read, before the engine runs.
fn readable(path: &str) -> Outcome {
    // Standard input is held in memory under a name of its own.
    if output::exists(std::path::Path::new(path)) {
        return Ok(());
    }
    std::fs::metadata(path).map(|_| ()).map_err(|e| Failure::Input(format!("cannot read {path}: {e}")))
}

/// Adds `--timestamp` to `params`.
fn with_timestamp(parsed: &Parsed, params: &mut Value) -> Outcome {
    match params.as_object_mut() {
        Some(obj) => super::timestamp(parsed, obj),
        None => Ok(()),
    }
}

/// `params` with the output options of the command line.
fn with_output(parsed: &Parsed, mut params: Value) -> Value {
    if let Some(obj) = params.as_object_mut() {
        obj.insert("inPlace".into(), json!(parsed.switch("in-place")));
        obj.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
        for (option, key) in [("output", "output"), ("output-dir", "outputDir")] {
            if let Some(v) = parsed.value(option) {
                obj.insert(key.into(), json!(v));
            }
        }
    }
    params
}

fn build_hvar(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let font = match parsed.positional.as_slice() {
        [font] => font,
        [] => return Err(usage("variations build-hvar needs a FONT")),
        _ => return Err(usage("variations build-hvar takes one FONT")),
    };
    readable(font)?;
    let mut params = with_output(parsed, json!({ "font": font, "vvar": parsed.switch("vvar"), "replace": parsed.switch("replace") }));
    with_timestamp(parsed, &mut params)?;
    let result = execute("variations.buildHvar", &params, Some(font))?;
    if parsed.switch("json") {
        return io::out_json(&result);
    }
    for table in ["hvar", "vvar"] {
        if result.get(table).and_then(Value::as_str) == Some("kept") {
            io::note(&format!("the font already has {}: kept (pass --replace to rebuild it)", table.to_uppercase()));
        }
    }
    out(result.get("output").and_then(Value::as_str).unwrap_or_default())
}

/// One location argument: `0,0.5` (axes A, B, …) or `wght=0.5,wdth=-1`.
fn location_arg(item: &str) -> Result<Value, Failure> {
    let number = |v: &str| {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| usage(format!("invalid location `{item}`: give numbers, e.g. 0,0.5 or wght=0.5")))
    };
    if item.contains('=') {
        let mut map = Map::new();
        for part in item.split(',') {
            let (axis, v) = part
                .split_once('=')
                .filter(|(a, _)| !a.is_empty())
                .ok_or_else(|| usage(format!("invalid location `{item}`: give AXIS=VALUE items")))?;
            map.insert(axis.trim().to_string(), json!(number(v)?));
        }
        Ok(Value::Object(map))
    } else {
        Ok(json!(item.split(',').map(number).collect::<Result<Vec<_>, _>>()?))
    }
}

/// The `designspace`, `font` or `locations` parameter of `model` and `plot`.
fn model_source(parsed: &Parsed, action: &str, font_allowed: bool) -> Result<Map<String, Value>, Failure> {
    let mut params = Map::new();
    if parsed.switch("locations") {
        if parsed.positional.is_empty() {
            return Err(usage(format!("variations {action} --locations needs at least one location")));
        }
        let locations = parsed.positional.iter().map(|l| location_arg(l)).collect::<Result<Vec<_>, _>>()?;
        params.insert("locations".into(), Value::Array(locations));
        return Ok(params);
    }
    match parsed.positional.as_slice() {
        [input] => {
            readable(input)?;
            let key = if font_allowed && !input.to_ascii_lowercase().ends_with(".designspace") { "font" } else { "designspace" };
            params.insert(key.into(), json!(input));
            Ok(params)
        }
        [] => Err(usage(format!("variations {action} needs a DESIGNSPACE{} or --locations", if font_allowed { ", a FONT" } else { "" }))),
        _ => Err(usage(format!("variations {action} takes one input; give --locations for several locations"))),
    }
}

/// `{axis: value}` as `{axis=value, …}`, the axes in the order given.
fn location_text(loc: &Value) -> String {
    let items: Vec<String> = loc.as_object().into_iter().flatten().map(|(k, v)| format!("{k}={}", format_g(v.as_f64().unwrap_or(0.0)))).collect();
    format!("{{{}}}", items.join(", "))
}

fn model(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let params = Value::Object(model_source(parsed, "model", false)?);
    let result = execute("variations.describeModel", &params, None)?;
    if parsed.switch("json") {
        return io::out_json(&result);
    }
    let names: Vec<&str> = result.get("names").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    out("Normalized locations:")?;
    for (i, loc) in result.get("locations").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let name = names.get(i).filter(|n| !n.is_empty()).map(|n| format!(" ({n})")).unwrap_or_default();
        out(&format!("  {i}{name}: {}", location_text(loc)))?;
    }
    out("Sorted locations and supports:")?;
    let sorted = result.get("sorted").and_then(Value::as_array).cloned().unwrap_or_default();
    let supports = result.get("supports").and_then(Value::as_array).cloned().unwrap_or_default();
    let order = result.get("order").and_then(Value::as_array).cloned().unwrap_or_default();
    for ((master, loc), support) in order.iter().zip(&sorted).zip(&supports) {
        let tents: Vec<String> = support
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| {
                let t: Vec<String> = v.as_array().into_iter().flatten().map(|x| format_g(x.as_f64().unwrap_or(0.0))).collect();
                format!("{k}=({})", t.join(", "))
            })
            .collect();
        out(&format!("  {}: {}  support {{{}}}", master, location_text(loc), tents.join(", ")))?;
    }
    Ok(())
}

fn plot(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    if parsed.switch("avar") {
        return plot_avar(parsed);
    }
    let given = |option: &str| parsed.value(option).is_some();
    if !parsed.list("at").is_empty() || !parsed.list("levels").is_empty() || given("out-axis") || given("samples") || given("face") {
        return Err(usage("--at, --levels, --out-axis, --samples and --face need --avar"));
    }
    let mut params = model_source(parsed, "plot", true)?;
    if !parsed.list("axes").is_empty() {
        params.insert("axes".into(), json!(parsed.list("axes")));
    }
    // The chart goes to standard output anyway.
    if let Some(o) = parsed.value("output").filter(|o| *o != "-") {
        if !parsed.switch("locations") {
            refuse_inputs_as_outputs(&parsed.positional.iter().map(String::as_str).collect::<Vec<_>>(), &[Some(o)])?;
        }
        params.insert("output".into(), json!(o));
        params.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    }
    let font = params.get("font").and_then(Value::as_str).map(str::to_string);
    let result = execute("variations.plot", &Value::Object(params), font.as_deref())?;
    if parsed.switch("json") {
        return io::out_json(&result);
    }
    match (result.get("output").and_then(Value::as_str), result.get("svg").and_then(Value::as_str)) {
        (Some(path), _) => out(path),
        (None, Some(svg)) => out(svg.trim_end()),
        _ => Ok(()),
    }
}

fn plot_avar(parsed: &Parsed) -> Outcome {
    if parsed.switch("locations") {
        return Err(usage("--locations gives the masters of a model, and --avar plots the mapping of a font: use one of them"));
    }
    let font = match parsed.positional.as_slice() {
        [font] => font,
        _ => return Err(usage("variations plot --avar takes one FONT")),
    };
    readable(font)?;
    if parsed.list("axes").is_empty() {
        return Err(usage("variations plot --avar needs --axes"));
    }
    let mut params = json!({ "font": font, "axes": parsed.list("axes") });
    with_numbers(parsed, &mut params)?;
    let Some(obj) = params.as_object_mut() else { return Err(usage("variations plot: bad parameters")) };
    if let Some(tag) = parsed.value("out-axis") {
        obj.insert("outputAxis".into(), json!(tag));
    }
    if let Some(at) = at_location(parsed)? {
        obj.insert("at".into(), at);
    }
    if let Some(n) = samples(parsed)? {
        obj.insert("samples".into(), n);
    }
    if !parsed.list("levels").is_empty() {
        let levels = parsed
            .list("levels")
            .iter()
            .map(|v| {
                v.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| usage(format!("invalid --levels value `{v}`: give numbers")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        obj.insert("levels".into(), json!(levels));
    }
    // The chart goes to standard output anyway.
    if let Some(o) = parsed.value("output").filter(|o| *o != "-") {
        refuse_inputs_as_outputs(&[font], &[Some(o)])?;
        obj.insert("output".into(), json!(o));
        obj.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    }
    let result = execute("variations.plotAvar", &params, Some(font))?;
    if parsed.switch("json") {
        return io::out_json(&result);
    }
    match (result.get("output").and_then(Value::as_str), result.get("svg").and_then(Value::as_str)) {
        (Some(path), _) => out(path),
        (None, Some(svg)) => out(svg.trim_end()),
        _ => Ok(()),
    }
}

/// `AXIS=A:B[:C]` items of a list option, grouped by axis.
fn axis_items(parsed: &Parsed, option: &str, arity: usize) -> Result<Map<String, Value>, Failure> {
    let mut map = Map::new();
    for item in parsed.list(option) {
        let (axis, values) = item
            .split_once('=')
            .filter(|(a, _)| !a.is_empty())
            .ok_or_else(|| usage(format!("invalid --{option} item `{item}`: give AXIS=VALUES")))?;
        let numbers: Vec<f64> =
            values.split(':').map(|v| v.trim().parse::<f64>().ok().filter(|v| v.is_finite())).collect::<Option<Vec<_>>>().unwrap_or_default();
        if numbers.len() != arity {
            return Err(usage(format!("invalid --{option} item `{item}`: give {arity} numbers separated by `:`")));
        }
        if arity == 2 {
            let entry = map.entry(axis.to_string()).or_insert_with(|| json!([]));
            if let Some(list) = entry.as_array_mut() {
                list.push(json!(numbers));
            }
        } else {
            map.insert(axis.to_string(), json!(numbers));
        }
    }
    Ok(map)
}

fn plan_avar(parsed: &Parsed) -> Outcome {
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let font = match parsed.positional.as_slice() {
        [font] => font,
        [] => return Err(usage("variations plan-avar needs a FONT")),
        _ => return Err(usage("variations plan-avar takes one FONT")),
    };
    readable(font)?;
    let mut targets = Map::new();
    for (option, axis) in [("weights", "wght"), ("widths", "wdth"), ("slants", "slnt"), ("sizes", "opsz")] {
        let Some(list) = parsed.value(option).filter(|v| !v.trim().is_empty()) else { continue };
        let values = list
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|v| !v.is_empty())
            .map(|v| {
                v.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| usage(format!("invalid --{option} value `{v}`: give numbers")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        targets.insert(axis.into(), json!(values));
    }
    let mut params = with_output(parsed, json!({ "font": font, "sanitize": parsed.switch("sanitize") }));
    let Some(obj) = params.as_object_mut() else { return Err(usage("variations plan-avar: bad parameters")) };
    if !targets.is_empty() {
        obj.insert("targets".into(), Value::Object(targets));
    }
    if let Some(n) = parsed.value("samples") {
        let n: u32 = n.parse().map_err(|_| usage(format!("--samples takes a whole number, got `{n}`")))?;
        obj.insert("samples".into(), json!(n));
    }
    let glyphs = parsed.list("glyphs");
    if !glyphs.is_empty() {
        let mut map = Map::new();
        for g in glyphs {
            let (name, frequency) = match g.rsplit_once(':') {
                Some((name, f)) => (
                    name,
                    f.parse::<f64>()
                        .ok()
                        .filter(|f| f.is_finite())
                        .ok_or_else(|| usage(format!("invalid --glyphs item `{g}`: give NAME or NAME:FREQUENCY")))?,
                ),
                None => (g.as_str(), 1.0),
            };
            map.insert(name.to_string(), json!(frequency));
        }
        obj.insert("glyphs".into(), Value::Object(map));
    }
    let pins = axis_items(parsed, "pins", 2)?;
    if !pins.is_empty() {
        obj.insert("pins".into(), Value::Object(pins));
    }
    let limits = axis_items(parsed, "design-limits", 3)?;
    if !limits.is_empty() {
        obj.insert("designLimits".into(), Value::Object(limits));
    }
    if let Some(plot) = parsed.value("plot") {
        obj.insert("plot".into(), json!(plot));
    }
    with_timestamp(parsed, &mut params)?;
    let result = execute("variations.planAvar", &params, Some(font))?;
    if parsed.switch("json") {
        return io::out_json(&result);
    }
    for (axis, plan) in result.get("axes").and_then(Value::as_object).into_iter().flatten() {
        for w in plan.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            io::warn(&format!("{axis}: {w}"));
        }
    }
    let snippet = result.get("designspace").and_then(Value::as_str).unwrap_or_default();
    if !snippet.is_empty() {
        out(snippet.trim_end_matches('\n'))?;
    }
    io::note(&format!("wrote {}", result.get("output").and_then(Value::as_str).unwrap_or_default()));
    Ok(())
}

/// `v` as C's `%g` prints it: six significant digits, trailing zeros dropped, exponent form
/// below 1e-4 and from 1e6.
fn format_g(v: f64) -> String {
    const DIGITS: i32 = 6;
    if v == 0.0 || !v.is_finite() {
        return if v.is_nan() {
            "nan".into()
        } else if v.is_infinite() {
            if v > 0.0 { "inf".into() } else { "-inf".into() }
        } else {
            "0".into()
        };
    }
    let sci = format!("{:.*e}", (DIGITS - 1) as usize, v);
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if !(-4..DIGITS).contains(&exp) {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exp.abs())
    } else {
        trim(&format!("{:.*}", (DIGITS - 1 - exp).max(0) as usize, v))
    }
}

#[cfg(test)]
mod tests {
    use super::format_g;

    #[test]
    fn numbers_print_as_fonttools_prints_them() {
        for (v, text) in [
            (-0.70001220703125, "-0.700012"),
            (189.996337890625, "189.996"),
            (733.3163784333673, "733.316"),
            (900.0, "900"),
            (0.4, "0.4"),
            (-0.0, "0"),
            (0.00001234, "1.234e-05"),
            (1234567.0, "1.23457e+06"),
            (999999.5, "1e+06"),
            (0.0001, "0.0001"),
        ] {
            assert_eq!(format_g(v), text, "{v}");
        }
    }
}
