//! `glyphcraft-cli outlines` (M12.28, M12.29). Each action is a shell over one `outlines.*` engine
//! command; results go to stdout as one JSON line per input.

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::io::SaveFormat;
use serde_json::{Map, Value, json};

use crate::args::{self, OptSpec, Parsed};
use crate::io::{Failure, Outcome, batch, batch_outcome, execute, face_number, layer, note, out, out_json_line, set_json, usage};

use super::Subcommand;
use super::autohint::{derived_output, judged, one_of, place, refuse_shared_outputs, refuse_unnamed_output, refuse_unused};

pub const SUBCOMMAND: Subcommand = Subcommand {
    name: "outlines",
    summary: "Repair or convert the outlines of a whole font",
    usage: USAGE,
    options: OPTIONS,
    actions: &["remove-overlaps", "direction", "extremes", "round", "to-quadratic", "to-cubic", "componentize", "decompose"],
    run,
};

const USAGE: &str = "\
  glyphcraft-cli outlines remove-overlaps|direction|extremes|round|to-quadratic|to-cubic|componentize|decompose INPUT... [args]
  glyphcraft-cli outlines remove-overlaps INPUT [GLYPH...] [--keep-hinting] [--ignore-errors] [--keep-unused-subroutines] [-o OUT]
  glyphcraft-cli outlines direction INPUT... [--flavour postscript|truetype|reverse] [-o OUT | --output-dir DIR] [-j N]
  glyphcraft-cli outlines extremes INPUT... [--min-segment N] [-o OUT | --output-dir DIR] [-j N]
  glyphcraft-cli outlines round INPUT... [--grid N] [--tolerance F] [-o OUT | --output-dir DIR] [-j N]
  glyphcraft-cli outlines to-quadratic INPUT... [--max-error EM] [--mixed] [--interpolatable] [--keep-direction] [-o OUT | --output-dir DIR]
  glyphcraft-cli outlines to-cubic INPUT... [--max-error EM] [--all-cubic] [-o OUT | --output-dir DIR]
  glyphcraft-cli outlines componentize FONT.ttf [--reference UFO | --detect] [-o OUT]
  glyphcraft-cli outlines decompose INPUT... [--nested-only] [--transformed-only] [--list] [-o OUT | --output-dir DIR]
  glyphcraft-cli outlines --fix INPUT... [check outlines options]
      --fix runs `check outlines --fix`: every repair of the outline audit, in one pass.
      --layer NAME|default|processed reads that layer of a UFO source. A folder of .ttf fonts
      given to decompose stands for the fonts in it.
";

/// The options, as data (M12.28, M12.29).
const OPTIONS: &[OptSpec] = &[
    // M12.28
    OptSpec::value("output", "FILE", "", "the output file (one input)").short('o'),
    OptSpec::value("output-dir", "DIR", "", "the folder outputs go into, under the inputs' names"),
    OptSpec::switch("in-place", false, "replace each input"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output"),
    OptSpec::value("face", "N|NAME", "", "the font of a collection to read"),
    super::TIMESTAMP,
    OptSpec::list("glyphs", "SELECTOR", "", "only these glyphs: names, glyph ids, /CID, U+XXXX, ranges (A..Z, 3-9), re:PATTERN, *"),
    OptSpec::value("glyphs-file", "FILE", "", "read glyphs to work on from FILE, separated by commas or white space, with # comments"),
    OptSpec::list("exclude-glyphs", "SELECTOR", "", "leave these glyphs alone"),
    OptSpec::value("exclude-glyphs-file", "FILE", "", "read glyphs to leave alone from FILE"),
    OptSpec::switch("ignore-errors", false, "leave a glyph that cannot be done as it was and go on"),
    OptSpec::switch(
        "keep-hinting",
        false,
        "remove-overlaps: keep the TrueType instructions of glyphs that do not change (CFF glyphs that do not change always keep their hints)",
    ),
    OptSpec::switch("keep-unused-subroutines", false, "remove-overlaps: keep CFF subroutines that became unused"),
    OptSpec::value("min-area", "N", "25", "remove-overlaps: drop merged contours whose bounding box is smaller, in square units (compiled fonts)"),
    OptSpec::switch("keep-contour-order", true, "remove-overlaps: merged contours keep the order and start points of the contours they come from"),
    OptSpec::value("flavour", "NAME", "", "direction: postscript, truetype or reverse; default the input's convention"),
    OptSpec::value("min-segment", "N", "", "extremes: skip an extreme closer than N units to a point (0 adds every one); default as in the editor"),
    OptSpec::value("grid", "N", "1", "round: the grid, in units"),
    OptSpec::value("tolerance", "F", "", "round: only values within F of the grid"),
    OptSpec::switch("list", false, "decompose: print the names of the glyphs that were decomposed, one per line, instead of the result lines"),
    OptSpec::switch("json", false, "print one JSON result per input, as every action does without --list"),
    OptSpec::switch("nested-only", false, "decompose: only flatten components of components"),
    OptSpec::switch("transformed-only", false, "decompose: only glyphs with a scaled, rotated or slanted component"),
    // M12.29
    OptSpec::value("max-error", "EM", "0.001", "to-quadratic, to-cubic: the largest deviation, as a fraction of the em"),
    OptSpec::switch("mixed", false, "to-quadratic: keep a cubic curve that one quadratic curve cannot replace"),
    OptSpec::switch("interpolatable", false, "to-quadratic: convert the masters of the input as one compatible set"),
    OptSpec::switch("keep-direction", false, "to-quadratic: do not reverse the contours of a source"),
    OptSpec::switch("all-cubic", false, "to-cubic: make every curve cubic"),
    OptSpec::value("reference", "SOURCE", "", "componentize: the source whose composites are copied; default the .ufo beside the font"),
    OptSpec::value("goadb", "FILE", "", "componentize: maps the source's glyph names to the font's"),
    OptSpec::switch("detect", false, "componentize: find glyphs made of other glyphs without a source"),
    OptSpec::switch("allow-transforms", false, "componentize: also use scaled, rotated or flipped components of the source"),
];

fn run(args: &[String]) -> Outcome {
    // M12.28, M12.29
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        return if args.is_empty() { Err(usage(super::help(&SUBCOMMAND))) } else { out(&super::help(&SUBCOMMAND)) };
    }
    if args.iter().any(|a| a == "--fix") {
        let forwarded: Vec<String> = std::iter::once("outlines".to_string()).chain(args.iter().cloned()).collect();
        return (super::check::SUBCOMMAND.run)(&forwarded);
    }
    let Some((action, rest)) = args.split_first() else { return Err(usage(super::help(&SUBCOMMAND))) };
    let command = match action.as_str() {
        "remove-overlaps" => "outlines.removeOverlaps",
        "direction" => "outlines.correctDirection",
        "extremes" => "outlines.addExtremes",
        "round" => "outlines.roundCoordinates",
        "decompose" => "outlines.decompose",
        "to-quadratic" | "to-cubic" => "outlines.convertCurves",
        "componentize" => "outlines.componentize",
        _ => return super::not_built(&SUBCOMMAND, args),
    };
    let parsed = args::parse(OPTIONS, rest)?;
    let Some(first) = parsed.positional.first() else { return Err(usage(format!("outlines {action} needs an input"))) };
    refuse_unused(&parsed, OPTIONS, &format!("outlines {action}"), &options_of(action))?;
    one_of(&parsed, "flavour", &["postscript", "truetype", "reverse"])?;
    check_outputs(&parsed, action)?;
    // Every action prints JSON, unless --list asks for names; so does an input that fails.
    let list = parsed.switch("list") && !parsed.switch("json");
    set_json(!list);
    let mut params = shared_params(&parsed)?;
    // A name stands for its own number in each collection: looked up per input, and once for a run
    // over all of them.
    let face = parsed.value("face");
    if let Some(number) = face.and_then(|f| f.parse::<u32>().ok()) {
        params.insert("face".into(), json!(number));
    }
    // The actions whose command takes `inputs` and answers `results`; the others take `input`.
    let listed = matches!(action.as_str(), "to-quadratic" | "to-cubic" | "decompose");
    match action.as_str() {
        "remove-overlaps" => {
            // INPUT [GLYPH...], as in the reference tool.
            let mut glyphs: Vec<String> = parsed.positional.iter().skip(1).cloned().collect();
            // Read already, by `shared_params`: a list from a pipe is there once.
            glyphs.extend(params.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
            if !glyphs.is_empty() {
                params.insert("glyphs".into(), json!(glyphs));
            }
            params.insert("keepHinting".into(), json!(parsed.switch("keep-hinting")));
            params.insert("keepUnusedSubroutines".into(), json!(parsed.switch("keep-unused-subroutines")));
            params.insert("keepContourOrder".into(), json!(parsed.switch("keep-contour-order")));
            params.insert("minArea".into(), json!(number(&parsed, "min-area")?));
            params.insert("input".into(), json!(first));
            insert_face(&mut params, first, face)?;
            let result = execute(&mut Session::new(), command, &Value::Object(params)).map_err(|f| judged(&[first.as_str()], f))?;
            return out_json_line(&result);
        }
        "componentize" => {
            if parsed.positional.len() > 1 {
                return Err(usage("outlines componentize takes one font"));
            }
            params.remove("ignoreErrors");
            let mut read = vec![first.as_str()];
            for (option, key) in [("reference", "reference"), ("goadb", "goadb")] {
                if let Some(v) = parsed.value(option) {
                    params.insert(key.into(), json!(v));
                }
            }
            read.extend(parsed.value("reference"));
            params.insert("detect".into(), json!(parsed.switch("detect")));
            params.insert("allowTransforms".into(), json!(parsed.switch("allow-transforms")));
            params.insert("font".into(), json!(first));
            insert_face(&mut params, first, face)?;
            let result = execute(&mut Session::new(), command, &Value::Object(params)).map_err(|f| judged(&read, f))?;
            return out_json_line(&result);
        }
        "to-quadratic" => {
            params.insert("to".into(), json!("quadratic"));
            params.insert("maxError".into(), json!(number(&parsed, "max-error")?));
            params.insert("mixed".into(), json!(parsed.switch("mixed")));
            params.insert("interpolatable".into(), json!(parsed.switch("interpolatable")));
            params.insert("keepDirection".into(), json!(parsed.switch("keep-direction")));
        }
        "to-cubic" => {
            params.insert("to".into(), json!("cubic"));
            params.insert("maxError".into(), json!(number(&parsed, "max-error")?));
            params.insert("allCubic".into(), json!(parsed.switch("all-cubic")));
        }
        "decompose" => {
            params.insert("nestedOnly".into(), json!(parsed.switch("nested-only")));
            params.insert("transformedOnly".into(), json!(parsed.switch("transformed-only")));
        }
        "direction" => {
            if let Some(f) = parsed.value("flavour") {
                params.insert("flavour".into(), json!(f));
            }
        }
        "extremes" => {
            if parsed.value("min-segment").is_some() {
                params.insert("minSegment".into(), json!(number(&parsed, "min-segment")?));
            }
        }
        _ => {
            params.insert("grid".into(), json!(number(&parsed, "grid")?));
            if parsed.value("tolerance").is_some() {
                params.insert("tolerance".into(), json!(number(&parsed, "tolerance")?));
            }
        }
    }
    // Masters convert as one set, and the fonts of a folder are named by the engine, which checks
    // that no two of them would be written to one file: both are one run, written whole or not at all.
    if parsed.switch("interpolatable") || parsed.positional.iter().any(|i| is_font_folder(i)) {
        params.insert("inputs".into(), json!(parsed.positional));
        // One run takes one number.
        insert_face(&mut params, first, face)?;
        let read: Vec<&str> = parsed.positional.iter().filter(|i| !is_font_folder(i)).map(String::as_str).collect();
        let result = execute(&mut Session::new(), command, &Value::Object(params)).map_err(|f| judged(&read, f))?;
        let rows: Vec<&Value> = result.get("results").and_then(Value::as_array).into_iter().flatten().collect();
        return print_rows(&rows, list, rows.len() > 1 || parsed.positional.len() > 1);
    }
    // Several inputs run at once (`-j`); results come out in the order given.
    let several = parsed.positional.len() > 1;
    let results = batch(&parsed.positional, parsed.jobs()?, |input| {
        let mut p = params.clone();
        if listed {
            p.insert("inputs".into(), json!([input]));
        } else {
            p.insert("input".into(), json!(input));
        }
        insert_face(&mut p, input, face)?;
        execute(&mut Session::new(), command, &Value::Object(p)).map_err(|f| judged(&[input], f))
    })?;
    for (input, r) in parsed.positional.iter().zip(&results) {
        match r {
            Ok(result) if listed => {
                print_rows(&result.get("results").and_then(Value::as_array).into_iter().flatten().collect::<Vec<_>>(), list, several)?
            }
            Ok(result) => out_json_line(result)?,
            Err(e) if several => crate::io::error(&format!("{input}: {}", e.message())),
            Err(_) => {}
        }
    }
    batch_outcome(&results)
}

/// `--face` as the number of that font in `input`.
fn insert_face(params: &mut Map<String, Value>, input: &str, face: Option<&str>) -> Outcome {
    if let Some(face) = face {
        params.insert("face".into(), json!(face_number(input, face)?));
    }
    Ok(())
}

/// The options `action` reads.
fn options_of(action: &str) -> Vec<&'static str> {
    let mut used = vec![
        "output",
        "output-dir",
        "in-place",
        "no-clobber",
        "face",
        "glyphs",
        "glyphs-file",
        "exclude-glyphs",
        "exclude-glyphs-file",
        "json",
        "timestamp",
    ];
    if action != "componentize" {
        used.push("ignore-errors");
    }
    used.extend_from_slice(match action {
        "remove-overlaps" => &["keep-hinting", "keep-unused-subroutines", "min-area", "keep-contour-order"][..],
        "direction" => &["flavour"],
        "extremes" => &["min-segment"],
        "round" => &["grid", "tolerance"],
        "decompose" => &["list", "nested-only", "transformed-only"],
        "to-quadratic" => &["max-error", "mixed", "interpolatable", "keep-direction"],
        "to-cubic" => &["max-error", "all-cubic"],
        "componentize" => &["reference", "goadb", "detect", "allow-transforms"],
        _ => &[],
    });
    used
}

/// Whether `input` is a folder that stands for the fonts in it (`decompose`), not a source.
fn is_font_folder(input: &str) -> bool {
    let path = Path::new(input);
    path.is_dir() && SaveFormat::of_path(path).is_none() && !["metainfo.plist", "fontinfo.plist"].iter().any(|f| path.join(f).is_file())
}

/// Refuses, before anything is written, output options that contradict each other and outputs that
/// would replace an input or each other.
fn check_outputs(parsed: &Parsed, action: &str) -> Outcome {
    let (output, dir, in_place) = (parsed.value("output"), parsed.value("output-dir"), parsed.switch("in-place"));
    if usize::from(output.is_some()) + usize::from(dir.is_some()) + usize::from(in_place) > 1 {
        return Err(usage("give one of -o, --output-dir and --in-place"));
    }
    // The arguments after the first are glyphs for remove-overlaps.
    let count = if action == "remove-overlaps" { 1 } else { parsed.positional.len() };
    let inputs = parsed.positional.get(..count).unwrap_or_default();
    if output.is_some() && inputs.len() > 1 {
        return Err(usage("-o names one file: give --output-dir or --in-place for several inputs"));
    }
    refuse_unnamed_output(parsed)?;
    if output.is_some() || inputs.iter().any(|i| is_font_folder(i)) {
        return Ok(());
    }
    let suffix = match action {
        "to-quadratic" => ".quadratic",
        "to-cubic" => ".cubic",
        "componentize" => ".components",
        _ => "",
    };
    let face = parsed.value("face");
    let written: Vec<PathBuf> = inputs.iter().map(|i| if in_place { PathBuf::from(i) } else { derived_output(i, face, dir, suffix) }).collect();
    if !in_place && let Some((input, _)) = inputs.iter().zip(&written).find(|(i, w)| place(Path::new(i)) == place(w)) {
        return Err(usage(format!("the output of {input} would replace it: give -o, --output-dir with another folder, or --in-place")));
    }
    refuse_shared_outputs(inputs, &written)
}

/// Prints result rows: one JSON line each, or with `list` the names of the changed glyphs, after
/// their input when there are several, and notes of how many locked glyphs, paths and components of a source were left as
/// they are.
fn print_rows(rows: &[&Value], list: bool, several: bool) -> Outcome {
    for r in rows {
        if !list {
            out_json_line(r)?;
            continue;
        }
        let input = r.get("input").and_then(Value::as_str).unwrap_or_default();
        for name in r.get("changed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            out(&if several { format!("{input}: {name}") } else { name.to_string() })?;
        }
        // A compiled font has no locks; its `skipped` lists other things.
        let source = r.get("kind").and_then(Value::as_str) == Some("source");
        let left = r.get("skipped").and_then(Value::as_array).filter(|_| source).into_iter().flatten();
        let (components, others): (Vec<&Value>, Vec<&Value>) = left.partition(|entry| entry.get("component").is_some());
        // Of a layer whose paths are all locked only the layer is named.
        let (paths, glyphs): (Vec<&Value>, Vec<&Value>) = others.into_iter().partition(|entry| entry.get("layer").is_some());
        for (count, what) in [(glyphs.len(), "glyphs"), (paths.len(), "paths"), (components.len(), "components")] {
            if count > 0 {
                note(&format!("{input}: {count} locked {what} are left as they are"));
            }
        }
    }
    Ok(())
}

/// The parameters every action takes.
fn shared_params(parsed: &Parsed) -> Result<Map<String, Value>, Failure> {
    let mut params = Map::new();
    for (option, key) in [("output", "output"), ("output-dir", "outputDir")] {
        if let Some(v) = parsed.value(option) {
            params.insert(key.into(), json!(v));
        }
    }
    for (option, key) in [("in-place", "inPlace"), ("no-clobber", "noClobber"), ("ignore-errors", "ignoreErrors")] {
        params.insert(key.into(), json!(parsed.switch(option)));
    }
    if let Some(layer) = layer() {
        params.insert("layer".into(), json!(layer));
    }
    super::timestamp(parsed, &mut params)?;
    for (option, key) in [("glyphs", "glyphs"), ("exclude-glyphs", "excludeGlyphs")] {
        let glyphs = glyph_list(parsed, option)?;
        if !glyphs.is_empty() {
            params.insert(key.into(), json!(glyphs));
        }
    }
    Ok(params)
}

/// The items of `--{option}` and of the file `--{option}-file` names. A `--glyphs-file`
/// without an item is refused: an empty list would stand for every glyph.
fn glyph_list(parsed: &Parsed, option: &str) -> Result<Vec<String>, Failure> {
    let mut glyphs = parsed.list(option).to_vec();
    if let Some(file) = parsed.value(&format!("{option}-file")).filter(|f| !f.is_empty()) {
        let listed = super::glyph_list_file(file)?;
        if listed.is_empty() && option == "glyphs" {
            return Err(Failure::Input(format!("{file} lists no glyph")));
        }
        glyphs.extend(listed);
    }
    Ok(glyphs)
}

fn number(parsed: &Parsed, option: &str) -> Result<f64, Failure> {
    let text = parsed.value(option).unwrap_or_default();
    text.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| usage(format!("--{option} takes a number, not `{text}`")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_actions_parse_and_refuse() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let e = run(&args(&["round"])).unwrap_err();
        assert_eq!(e.exit_code(), 2, "an input is required");
        let e = run(&args(&["round", "x.ttf", "--grid", "fine"])).unwrap_err();
        assert_eq!(e.exit_code(), 2);
        let e = run(&args(&["to-cubic", "x.ttf", "--max-error", "much"])).unwrap_err();
        assert_eq!(e.exit_code(), 2);
        let e = run(&args(&["componentize", "a.ttf", "b.ttf"])).unwrap_err();
        assert_eq!(e.exit_code(), 2, "componentize takes one font");
        let e = run(&args(&["to-cubic", "/nonexistent/x.ttf", "-o", "/nonexistent/y.ttf"])).unwrap_err();
        assert_eq!(e.exit_code(), 3, "an input that cannot be read");
        let e = run(&args(&["round", "/nonexistent/x.ttf", "-o", "/nonexistent/y.ttf"])).unwrap_err();
        assert_eq!(e.exit_code(), 3);
        for line in [
            &["round", "x.ttf", "-o", "y.ttf", "--mixed"][..],
            &["componentize", "x.ttf", "--ignore-errors"],
            &["round", "x.ttf", "-o", "y.ttf", "--in-place"],
            &["round", "x.ttf"],
            &["to-cubic", "a/x.ttf", "b/x.ttf", "--output-dir", "out"],
        ] {
            assert_eq!(run(&args(line)).unwrap_err().exit_code(), 2, "{line:?}");
        }
        assert!(run(&args(&["--help"])).is_ok());
    }
}
