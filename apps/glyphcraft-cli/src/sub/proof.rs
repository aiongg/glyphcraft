//! `glyphcraft-cli proof` (M12.35, M12.36, M12.78, M12.79): the options of the `proof` row parsed
//! into the parameters of `font.proof`, and the files written printed one per line (or as JSON
//! with `--json`). `--set`, `--show`, `--hide` and `--panel` are read in order before the other
//! options: one after `--panel N` belongs to copy N of the digi layout.

use serde_json::{Map, Value, json};

use crate::args::{self, Aside, OptSpec};
use crate::io::{self, Failure, Outcome, out, usage};

use super::Subcommand;
use super::autohint::{judged, one_of, refuse_inputs_as_outputs, refuse_stdout, refuse_unnamed_output};

pub const SUBCOMMAND: Subcommand = Subcommand { name: "proof", summary: "Make proof sheets", usage: USAGE, options: OPTIONS, actions: &[], run };

const USAGE: &str = "\
  glyphcraft-cli proof FONT|SOURCE... [--layout NAME] [--format pdf|svg|html] [--glyphs LIST] [--size PT | --glyphs-per-page N] [-o OUT] [options]
";

/// Most sizes a `--sizes` range expands to.
const MAX_SIZES: usize = 64;

/// The options, as data (M12.35, M12.36).
const OPTIONS: &[OptSpec] = &[
    OptSpec::value(
        "layout",
        "NAME",
        "palette",
        "palette | outline | palette+outline | digi | boxes | hints | waterfall | compare | synopsis | features | cmap | vorg | text",
    ),
    OptSpec::value("format", "FORMAT", "pdf", "pdf | svg | html; svg writes one file per page"),
    OptSpec::value("glyphs", "SELECTOR", "", "glyphs to show: names, glyph ids, /CID, U+XXXX, ranges (a-b, a..b), re:PATTERN, *; default all"),
    OptSpec::value("glyphs-file", "FILE", "", "a file of glyphs to show, in the same form, with # comments"),
    OptSpec::value("exclude-glyphs", "SELECTOR", "", "glyphs to leave out"),
    OptSpec::value("glyphs-per-page", "N", "", "scale glyphs so that N fit on a page (palette and boxes 156, palette+outline 320, hints 4, digi 1)"),
    OptSpec::value("size", "PT", "", "glyph size in points; overrides --glyphs-per-page"),
    OptSpec::list("sizes", "LIST", "", "waterfall sizes in points; ranges such as 8-12 accepted; default 36,24,20,18,16,14,12,10,9,8,7,6"),
    OptSpec::value("sort", "ORDER", "gid", "gid | name | unicode | lookup (features: rules in the font's order)"),
    OptSpec::value("text", "STRING", "", "text for the text and waterfall layouts and the HTML sample"),
    OptSpec::list("features", "TAG,...", "", "features the features layout shows; '*' for all (default)"),
    OptSpec::list("location", "AXIS=VALUE", "", "proof a variable font or a source with axes at this location"),
    OptSpec::value("master", "NAME", "", "the master of a source to proof, by id or name (default the default master)"),
    OptSpec::value("instance", "NAME", "", "the static instance of a source to proof"),
    OptSpec::value("page-size", "WxH", "612x792", "page size in points"),
    OptSpec::value("metrics", "h|v|both", "", "side bearings boxes, hints and digi print: horizontal, vertical or both"),
    OptSpec::value(
        "baseline",
        "N|BASE",
        "",
        "y of the em box's bottom edge in font units (boxes, hints, digi); BASE reads the font's BASE table; default -120 for CID-keyed fonts, else 0",
    ),
    OptSpec::list("hint-groups", "LIST", "", "with the hints layout, draw only the stems of these hint-replacement groups (zero-based)"),
    OptSpec::switch("vertical", false, "set the text layout top to bottom, in columns from the right"),
    OptSpec::switch("no-palt-in-kern", false, "text layout: leave the palt advance changes out of the pair kerning"),
    OptSpec::value("units", "font|N", "font", "boxes, hints, digi, synopsis and vorg print numbers in N units per em (1000) instead of the font's"),
    OptSpec::value("precision", "N", "", "SVG: decimal places of the path data, 0 to 6 (default 3)"),
    OptSpec::list("fit-bbox", "L,B,R,T", "", "outline pages show this font-unit rectangle instead of one fitted to each glyph"),
    OptSpec::list("scale", "SX[,SY]", "", "stretch every glyph and its advance by SX horizontally and SY (default SX) vertically"),
    OptSpec::list("margins", "T,R,B,L", "", "page margins in points, top, right, bottom, left (default 36 on every side)"),
    OptSpec::value("cid-layout", "FILE", "", "a file with one page per line of glyph names, CIDs and CID ranges (100-120), for CID-keyed fonts"),
    OptSpec::value("error-log", "FILE", "", "leave out glyphs the font lacks instead of failing, and list them in this file"),
    OptSpec::value("glyph-notes", "FILE", "", "digi layout: lines of a glyph name with words to print under it and x,y points to mark on it"),
    OptSpec::switch("per-subtable", false, "cmap layout: list each cmap subtable on its own"),
    OptSpec::value("codes", "hex|decimal", "", "cmap layout: print code points in hexadecimal (default) or decimal"),
    OptSpec::list("point-labels", "LIST", "", "what point labels hold: index, type, position (default all three)"),
    OptSpec::switch("open", false, "print the path of each file written, even with --quiet; never starts a viewer"),
    OptSpec::switch("black", false, "draw in black and grey only, for printing"),
    OptSpec::list(
        "show",
        "LIST",
        "",
        "drawing elements to turn on: em-box, bbox, advance, baseline, zones, hhints, vhints, points, handles, point-labels, contour-labels, center-marks, name, numeric-labels, sidebearings, hint-counts, path-counts, filled-thumbnail",
    ),
    OptSpec::list("hide", "LIST", "", "drawing elements to turn off, as --show"),
    OptSpec::switch("no-header", false, "leave out the title line with the font name and page number"),
    OptSpec::value("set", "NAME=VALUE", "", "set a drawing parameter; repeatable; --list-settings lists them").repeat(),
    OptSpec::value("panel", "N", "", "with the digi layout, the copy (0 left, 1 right) the --set, --show and --hide options after it change"),
    OptSpec::switch("list-settings", false, "print every drawing parameter with its default and meaning, and exit"),
    OptSpec::value("face", "N|NAME", "", "the font of a collection to proof, by number or full or PostScript name"),
    OptSpec::value("output", "OUT", "", "the output file (one font only)").short('o'),
    OptSpec::value("output-dir", "DIR", "", "write proofs into this folder"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing file"),
    OptSpec::switch("json", false, "print the result as JSON"),
];

fn run(args: &[String]) -> Outcome {
    let Taken { rest, settings, show, hide, panels } = take_settings(&args::spell_out(OPTIONS, args)?)?;
    let mut aside = Aside { left_out: (!panels.is_empty()).then_some("the --set, --show and --hide options after --panel"), ..Aside::default() };
    let sets: Vec<String> = settings.iter().map(|(name, value)| format!("{name}={}", value.as_str().unwrap_or_default())).collect();
    for (option, values) in [("set", &sets), ("show", &show), ("hide", &hide)] {
        if !values.is_empty() {
            aside.saved.insert(option.into(), values.clone().into());
        }
    }
    let parsed = args::parse_aside(OPTIONS, &rest, &aside)?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let mut session = glyphcraft_engine::Session::new();
    if parsed.switch("list-settings") {
        let result = io::execute(&mut session, "font.proof", &json!({ "listSettings": true }))?;
        if parsed.switch("json") {
            return io::out_json(&result);
        }
        for s in result.get("settings").and_then(|s| s.as_array()).into_iter().flatten() {
            let field = |k: &str| s.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            out(&format!("{} = {}  {}", field("name"), field("default"), field("about")))?;
        }
        return Ok(());
    }
    if parsed.positional.is_empty() {
        return Err(usage(super::help(&SUBCOMMAND)));
    }
    let fonts: Vec<&str> = parsed.positional.iter().map(String::as_str).collect();
    let (output, error_log) = (parsed.value("output"), parsed.value("error-log"));
    if output.is_some() && parsed.value("output-dir").is_some() {
        return Err(usage("-o names the output and --output-dir its folder: give one"));
    }
    one_of(&parsed, "format", &["pdf", "svg", "html"])?;
    one_of(&parsed, "codes", &["hex", "decimal"])?;
    one_of(&parsed, "metrics", &["h", "v", "both"])?;
    refuse_unnamed_output(&parsed)?;
    refuse_stdout(output.into_iter().chain(error_log))?;
    refuse_inputs_as_outputs(&fonts, &[output, error_log])?;
    let mut params = params(&parsed)?;
    if !settings.is_empty() {
        params.insert("settings".into(), Value::Object(settings));
    }
    if !show.is_empty() {
        params.insert("show".into(), json!(show));
    }
    if !hide.is_empty() {
        params.insert("hide".into(), json!(hide));
    }
    if !panels.is_empty() {
        let list: Vec<Value> = panels
            .into_iter()
            .map(|p| {
                let mut panel = Map::new();
                panel.insert("index".into(), json!(p.index));
                if !p.settings.is_empty() {
                    panel.insert("settings".into(), Value::Object(p.settings));
                }
                if !p.show.is_empty() {
                    panel.insert("show".into(), json!(p.show));
                }
                if !p.hide.is_empty() {
                    panel.insert("hide".into(), json!(p.hide));
                }
                Value::Object(panel)
            })
            .collect();
        params.insert("panels".into(), Value::Array(list));
    }
    let mut result = io::execute(&mut session, "font.proof", &Value::Object(params)).map_err(|f| judged(&fonts, f))?;
    if parsed.switch("json") {
        let proofs = result.get("proofs").and_then(Value::as_array).into_iter().flatten();
        let mut outputs: Vec<Value> = proofs.flat_map(|p| p.get("files").and_then(Value::as_array).cloned().unwrap_or_default()).collect();
        outputs.extend(result.get("errorLog").cloned());
        if let Some(obj) = result.as_object_mut() {
            obj.insert("outputs".into(), Value::Array(outputs));
        }
        return match fonts.as_slice() {
            [one] => io::with_input(one, || io::out_json(&result)),
            _ => io::out_json(&result),
        };
    }
    if io::level() == io::Level::Error && !parsed.switch("open") {
        return Ok(());
    }
    for proof in result.get("proofs").and_then(|p| p.as_array()).into_iter().flatten() {
        for file in proof.get("files").and_then(|f| f.as_array()).into_iter().flatten() {
            out(file.as_str().unwrap_or_default())?;
        }
    }
    Ok(())
}

fn params(parsed: &args::Parsed) -> Result<Map<String, Value>, Failure> {
    let mut p = Map::new();
    p.insert("fonts".into(), json!(parsed.positional));
    for (option, key) in [
        ("layout", "layout"),
        ("format", "format"),
        ("sort", "sort"),
        ("text", "text"),
        ("output", "output"),
        ("output-dir", "outputDir"),
        ("metrics", "metrics"),
        ("master", "master"),
        ("instance", "instance"),
        ("codes", "codes"),
    ] {
        if let Some(v) = parsed.value(option).filter(|v| !v.is_empty()) {
            p.insert(key.into(), json!(v));
        }
    }
    let number = |option: &str| -> Result<Option<f64>, Failure> {
        parsed
            .value(option)
            .filter(|v| !v.is_empty())
            .map(|v| v.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| usage(format!("--{option} needs a number, got `{v}`"))))
            .transpose()
    };
    if let Some(n) = number("glyphs-per-page")? {
        p.insert("glyphsPerPage".into(), json!(n));
    }
    if let Some(n) = number("size")? {
        p.insert("size".into(), json!(n));
    }
    if let Some(v) = parsed.value("face").filter(|v| !v.is_empty()) {
        // A number is a face's position in the collection; anything else is its name.
        p.insert("face".into(), v.parse::<u32>().map_or_else(|_| json!(v), |n| json!(n)));
    }
    match parsed.value("baseline").filter(|v| !v.is_empty()) {
        Some(v) if v.eq_ignore_ascii_case("base") => {
            p.insert("baseline".into(), json!("BASE"));
        }
        Some(_) => {
            if let Some(n) = number("baseline")? {
                p.insert("baseline".into(), json!(n));
            }
        }
        None => {}
    }
    if let Some(v) = parsed.value("units").filter(|v| !v.is_empty() && *v != "font") {
        let n = v.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| usage(format!("--units takes font or a number, got `{v}`")))?;
        p.insert("units".into(), json!(n));
    }
    if let Some(v) = parsed.value("precision").filter(|v| !v.is_empty()) {
        let n = v.parse::<u8>().map_err(|_| usage(format!("--precision takes a number of decimal places, got `{v}`")))?;
        p.insert("precision".into(), json!(n));
    }
    for (option, key, count) in [("fit-bbox", "fitBbox", 4usize), ("margins", "margins", 4)] {
        let list = parsed.list(option);
        if list.is_empty() {
            continue;
        }
        let numbers = list.iter().map(|v| v.trim().parse::<f64>().ok().filter(|n| n.is_finite())).collect::<Option<Vec<f64>>>();
        match numbers {
            Some(n) if n.len() == count => {
                p.insert(key.into(), json!(n));
            }
            _ => return Err(usage(format!("--{option} takes {count} comma-separated numbers"))),
        }
    }
    let scale = parsed.list("scale");
    if !scale.is_empty() {
        let numbers = scale.iter().map(|v| v.trim().parse::<f64>().ok().filter(|n| n.is_finite())).collect::<Option<Vec<f64>>>();
        match numbers.as_deref() {
            Some([x]) => p.insert("scale".into(), json!({ "x": x })),
            Some([x, y]) => p.insert("scale".into(), json!({ "x": x, "y": y })),
            _ => return Err(usage("--scale takes SX or SX,SY".to_string())),
        };
    }
    if parsed.switch("per-subtable") {
        p.insert("perSubtable".into(), json!(true));
    }
    for (option, key) in [("cid-layout", "cidLayout"), ("error-log", "errorLog"), ("glyph-notes", "glyphNotes")] {
        if let Some(v) = parsed.value(option).filter(|v| !v.is_empty()) {
            p.insert(key.into(), json!(v));
        }
    }
    let labels: Vec<String> = parsed.list("point-labels").iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    if !labels.is_empty() {
        p.insert("pointLabels".into(), json!(labels));
    }
    if parsed.switch("vertical") {
        p.insert("vertical".into(), json!(true));
    }
    if parsed.switch("no-palt-in-kern") {
        p.insert("paltInKern".into(), json!(false));
    }
    if parsed.switch("black") {
        p.insert("black".into(), json!(true));
    }
    if parsed.switch("no-header") {
        p.insert("header".into(), json!(false));
    }
    let features: Vec<String> = parsed.list("features").iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    if !features.is_empty() {
        p.insert("features".into(), json!(features));
    }
    let groups = parsed
        .list("hint-groups")
        .iter()
        .map(|g| g.trim().parse::<u32>().map_err(|_| usage(format!("--hint-groups takes group numbers, got `{g}`"))))
        .collect::<Result<Vec<u32>, Failure>>()?;
    if !groups.is_empty() {
        p.insert("hintGroups".into(), json!(groups));
    }
    if parsed.switch("no-clobber") {
        p.insert("noClobber".into(), json!(true));
    }
    let mut glyphs: Vec<String> = parsed.value("glyphs").map(|v| vec![v.to_string()]).unwrap_or_default();
    if let Some(file) = parsed.value("glyphs-file").filter(|v| !v.is_empty()) {
        glyphs.extend(super::glyph_list_file(file)?);
    }
    if !glyphs.is_empty() {
        p.insert("glyphs".into(), json!(glyphs));
    }
    if let Some(v) = parsed.value("exclude-glyphs").filter(|v| !v.is_empty()) {
        p.insert("excludeGlyphs".into(), json!(v));
    }
    let sizes = sizes(parsed.list("sizes"))?;
    if !sizes.is_empty() {
        p.insert("sizes".into(), json!(sizes));
    }
    let mut location = Map::new();
    for item in parsed.list("location") {
        let (axis, value) = item.split_once('=').ok_or_else(|| usage(format!("--location takes AXIS=VALUE, got `{item}`")))?;
        let value = value.trim().parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| usage(format!("--location {axis} needs a number")))?;
        location.insert(axis.trim().to_string(), json!(value));
    }
    if !location.is_empty() {
        p.insert("location".into(), Value::Object(location));
    }
    if let Some(size) = parsed.value("page-size").filter(|v| !v.is_empty()) {
        let parse = |v: &str| v.trim().parse::<f64>().ok().filter(|n| n.is_finite());
        let (w, h) = size
            .split_once(['x', 'X'])
            .and_then(|(w, h)| Some((parse(w)?, parse(h)?)))
            .ok_or_else(|| usage(format!("--page-size takes WxH in points, got `{size}`")))?;
        p.insert("pageSize".into(), json!([w, h]));
    }
    Ok(p)
}

/// The drawing changes of one copy of the digi layout.
#[derive(Debug, Default)]
struct PanelArgs {
    index: usize,
    settings: Map<String, Value>,
    show: Vec<String>,
    hide: Vec<String>,
}

/// What [`take_settings`] takes out of the arguments.
#[derive(Debug, Default)]
struct Taken {
    /// The other arguments, for [`args::parse`].
    rest: Vec<String>,
    settings: Map<String, Value>,
    show: Vec<String>,
    hide: Vec<String>,
    panels: Vec<PanelArgs>,
}

/// The drawing changes of `--set NAME=VALUE`, `--show LIST` and `--hide LIST`, global and per
/// `--panel N`, taken out of `args` in order.
fn take_settings(args: &[String]) -> Result<Taken, Failure> {
    const TAKEN: [&str; 4] = ["--set", "--panel", "--show", "--hide"];
    let mut taken = Taken { rest: Vec::with_capacity(args.len()), ..Taken::default() };
    let mut panel: Option<usize> = None;
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        i += 1;
        if arg == "--" {
            taken.rest.extend(args.iter().skip(i - 1).cloned());
            break;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if TAKEN.contains(&n) => (n, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        if !TAKEN.contains(&name) {
            taken.rest.push(arg.clone());
            continue;
        }
        let value = match inline {
            Some(v) => v,
            None => {
                let v = args.get(i).cloned().ok_or_else(|| usage(format!("{name} needs a value")))?;
                i += 1;
                v
            }
        };
        if name == "--panel" {
            let index = value.trim().parse::<usize>().ok().filter(|n| *n < 2).ok_or_else(|| usage(format!("--panel takes 0 or 1, got `{value}`")))?;
            panel = Some(index);
            continue;
        }
        let target = match panel {
            None => None,
            Some(index) => {
                if !taken.panels.iter().any(|p| p.index == index) {
                    taken.panels.push(PanelArgs { index, ..PanelArgs::default() });
                }
                taken.panels.iter_mut().find(|p| p.index == index)
            }
        };
        if name == "--show" || name == "--hide" {
            let names = value.split(',').map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
            match (name == "--show", target) {
                (true, None) => taken.show.extend(names),
                (false, None) => taken.hide.extend(names),
                (true, Some(p)) => p.show.extend(names),
                (false, Some(p)) => p.hide.extend(names),
            }
            continue;
        }
        let (key, setting) = value.split_once('=').ok_or_else(|| usage(format!("--set takes NAME=VALUE, got `{value}`")))?;
        let (key, setting) = (key.trim().to_string(), Value::String(setting.trim().to_string()));
        match target {
            None => taken.settings.insert(key, setting),
            Some(p) => p.settings.insert(key, setting),
        };
    }
    Ok(taken)
}

/// `--sizes` items: numbers, or whole-number ranges `8-12` (every size from 8 to 12).
fn sizes(items: &[String]) -> Result<Vec<f64>, Failure> {
    let mut out = Vec::new();
    for item in items {
        let bad = || usage(format!("--sizes takes numbers and ranges such as 8-12, got `{item}`"));
        match item.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (a.trim().parse::<u32>().map_err(|_| bad())?, b.trim().parse::<u32>().map_err(|_| bad())?);
                if b < a || (b - a) as usize >= MAX_SIZES {
                    return Err(bad());
                }
                out.extend((a..=b).map(f64::from));
            }
            None => out.push(item.trim().parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(bad)?),
        }
        if out.len() > MAX_SIZES {
            return Err(usage(format!("--sizes takes at most {MAX_SIZES} sizes")));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_options_become_font_proof_parameters() {
        let args: Vec<String> =
            ["A.ttf", "--format", "svg", "--sizes", "8-10,12", "--location", "wght=700", "--page-size", "595x842", "-o", "out.svg"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let parsed = args::parse(OPTIONS, &args).unwrap();
        let p = params(&parsed).unwrap();
        assert_eq!(p["fonts"], json!(["A.ttf"]));
        assert_eq!(p["layout"], "palette");
        assert_eq!(p["format"], "svg");
        assert_eq!(p["sizes"], json!([8.0, 9.0, 10.0, 12.0]));
        assert_eq!(p["location"], json!({"wght": 700.0}));
        assert_eq!(p["pageSize"], json!([595.0, 842.0]));
        assert_eq!(p["output"], "out.svg");
        assert!(sizes(&["12-8".to_string()]).is_err());
    }

    #[test]
    fn set_options_after_a_panel_belong_to_that_copy() {
        let args: Vec<String> =
            ["A.otf", "--layout", "digi", "--set", "hintColorRGB=(0, 0.75, 0)", "--panel", "1", "--set=drawPoint_PointLabels=0", "--black"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let taken = take_settings(&args).unwrap();
        assert_eq!(taken.rest, ["A.otf", "--layout", "digi", "--black"]);
        assert_eq!(taken.settings["hintColorRGB"], "(0, 0.75, 0)");
        assert_eq!(taken.panels.len(), 1);
        assert_eq!(taken.panels[0].index, 1);
        assert_eq!(taken.panels[0].settings["drawPoint_PointLabels"], "0");
        assert!(take_settings(&["--panel".to_string(), "3".to_string()]).is_err());
    }

    #[test]
    fn show_and_hide_go_to_the_proof_or_to_the_panel_before_them() {
        let args: Vec<String> = ["A.otf", "--hide", "name,numeric-labels", "--show=bbox", "--panel", "1", "--hide", "handles", "--no-header"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let taken = take_settings(&args).unwrap();
        assert_eq!(taken.rest, ["A.otf", "--no-header"]);
        assert_eq!(taken.hide, ["name", "numeric-labels"]);
        assert_eq!(taken.show, ["bbox"]);
        assert_eq!(taken.panels[0].index, 1);
        assert_eq!(taken.panels[0].hide, ["handles"]);
        let parsed = args::parse(OPTIONS, &taken.rest).unwrap();
        assert_eq!(params(&parsed).unwrap()["header"], false);
    }

    #[test]
    fn source_and_cmap_options_become_font_proof_parameters() {
        let args: Vec<String> =
            ["A.ufo", "--master", "Bold", "--glyph-notes", "n.txt", "--per-subtable", "--codes", "decimal", "--face", "Vary-Bold"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let p = params(&args::parse(OPTIONS, &args).unwrap()).unwrap();
        assert_eq!((p["master"].as_str(), p["glyphNotes"].as_str()), (Some("Bold"), Some("n.txt")));
        assert_eq!((p["perSubtable"].as_bool(), p["codes"].as_str()), (Some(true), Some("decimal")));
        assert_eq!(p["face"], "Vary-Bold");
        let second: Vec<String> = ["a.ttc", "--face", "1", "--instance", "Light"].iter().map(|s| s.to_string()).collect();
        let p = params(&args::parse(OPTIONS, &second).unwrap()).unwrap();
        assert_eq!((p["face"].as_u64(), p["instance"].as_str()), (Some(1), Some("Light")));
    }

    #[test]
    fn layout_options_become_font_proof_parameters() {
        let args: Vec<String> = [
            "A.otf",
            "--baseline",
            "BASE",
            "--units",
            "1000",
            "--precision",
            "2",
            "--fit-bbox",
            "0,-200,1000,800",
            "--scale",
            "1.5",
            "--margins",
            "10,20,30,40",
            "--cid-layout",
            "p.txt",
            "--error-log",
            "e.log",
            "--point-labels",
            "index,type",
            "--vertical",
            "--no-palt-in-kern",
            "--open",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let p = params(&args::parse(OPTIONS, &args).unwrap()).unwrap();
        assert_eq!(p["baseline"], "BASE");
        assert_eq!(p["units"], 1000.0);
        assert_eq!(p["precision"], 2);
        assert_eq!(p["fitBbox"], json!([0.0, -200.0, 1000.0, 800.0]));
        assert_eq!(p["scale"], json!({ "x": 1.5 }));
        assert_eq!(p["margins"], json!([10.0, 20.0, 30.0, 40.0]));
        assert_eq!((p["cidLayout"].as_str(), p["errorLog"].as_str()), (Some("p.txt"), Some("e.log")));
        assert_eq!(p["pointLabels"], json!(["index", "type"]));
        assert_eq!((p["vertical"].as_bool(), p["paltInKern"].as_bool()), (Some(true), Some(false)));
        for bad in [["A.otf", "--margins", "1,2"], ["A.otf", "--precision", "fine"]] {
            let bad: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
            assert!(params(&args::parse(OPTIONS, &bad).unwrap()).is_err());
        }
    }
}
