//! `glyphcraft-cli dump` (M12.4, M12.10, M12.76): a shell over `font.dumpTables`: TTX, JSON and
//! hex, the text views (`-t TAG=VIEW`, `-t @font`, `-t @glyphs`) and the normalised dump
//! (`--normalize`).

use glyphcraft_engine::{EngineError, Session};
use serde_json::{Map, Value, json};

use crate::args::{self, OptSpec};
use crate::io::{self, Failure, Outcome, note, out, out_json, usage};

use super::Subcommand;
use super::collection::{check_stdin, distinct_outputs, keep_inputs, report_errors, stem};

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "dump", summary: "Dump tables as TTX, JSON, hex or text views", usage: USAGE, options: OPTIONS, actions: &[], run };

const USAGE: &str = "\
  glyphcraft-cli dump FONT... [-t TAG[=VIEW]]... [-x TAG]... [--format ttx|json|text|hex] [--split tables|glyphs] [-o PATH]
      Write the tables of a compiled font, collection face, WOFF or WOFF2 file to standard output, or
      to -o PATH or --output-dir DIR (one FONT.ttx, .json or .txt file per font). Tables that cannot
      be read are written as hex unless --strict.
      Text views: -t GPOS=fea, -t GSUB=fea, -t GDEF=fea (feature code), -t GPOS=normalized,
      -t GDEF=normalized (flat rules), -t @font (the font program's dictionaries), -t @glyphs (one
      record per glyph; --glyph-detail medium or long adds the path with its hints).
      A table without a view in text format is listed field by field as stored (-t head --format text):
      cmap, head, hhea, vhea, hmtx, vmtx, maxp, post, OS/2, gasp, loca, LTSH, hdmx, trak, fvar,
      VORG, kern, BASE, GSUB, GDEF, glyf, CFF (its font information), CFF2, EBLC, META, SING,
      feat, fdsc and name.
      Table listings: -t cmap=hex-gid|dec-gid|hex-name|dec-name|summary, -t hmtx=advances|advances-lsb,
      -t name=raw|lines|described, -t GSUB=raw|names|features, -t GPOS=features|pairs, -t glyf=points,
      -t VORG=names, -t kern=headers|indices|names|pairs, -t BASE=list|friendly;
      -t CFF=literal and -t CFF2=literal list the table's structures as stored; with --glyphs,
      the charstrings of those glyphs with subroutine calls followed;
      -t avar=designspace writes the axes and their maps as a designspace snippet.
      @glyphs takes --fd and --exclude-fd (font dicts of a CID-keyed font), --flatten-seac (draw
      accented glyphs out) and --goadb FILE with --names source|final (the names shown).
      --unicode-data FILE writes character names as comments after the cmap mappings.
      --normalize writes the normalised dump for comparing two versions of a font.
";

/// The options, as data (M12.4, M12.10).
const OPTIONS: &[OptSpec] = &[
    OptSpec::list("table", "TAG", "", "dump only these tables, in this order; repeatable").short('t').repeat(),
    OptSpec::list("exclude-table", "TAG", "", "dump every table except these; repeatable").short('x').repeat(),
    OptSpec::value("format", "FORMAT", "ttx", "ttx, json, hex or text"),
    OptSpec::value("split", "WHAT", "", "tables: one file per table beside the main file (needs -o or --output-dir)"),
    OptSpec::value("output", "PATH", "", "the file to write; - or none for standard output").short('o'),
    OptSpec::value("output-dir", "DIR", "", "the folder to write FONT.ttx (or .json, .txt) into"),
    OptSpec::value("face", "N|NAME", "0", "the font of a collection"),
    OptSpec::value(
        "bitmap-format",
        "raw|row|bitwise|extfile",
        "raw",
        "how bitmap images are written: hex, hex per pixel row, a character per pixel, or files in bitmaps/ beside the dump (needs -o or --output-dir)",
    )
    .short('z'),
    OptSpec::switch("disassemble", true, "write TrueType programs as assembly (--no-disassemble: as hex)"),
    OptSpec::switch("strict", false, "stop at the first table that cannot be read"),
    OptSpec::switch("no-clobber", false, "refuse to replace an existing output file"),
    OptSpec::value("newline", "lf|cr|crlf", "lf", "line ending of the output"),
    OptSpec::switch("normalize", false, "write the normalised dump: sorted tables, no values that always differ, outlines and layout as text"),
    OptSpec::switch("version", true, "with --normalize, keep the version fields (--no-version blanks them)"),
    OptSpec::switch("hints", true, "write stem hints in outline dumps (--no-hints leaves them out)"),
    OptSpec::switch("show-extensions", false, "with --normalize, mark lookups stored as extension lookups"),
    OptSpec::value("glyphs", "LIST", "", "the glyphs @glyphs or the CFF literal view lists, comma-separated; default every glyph"),
    OptSpec::value("exclude-glyphs", "LIST", "", "the glyphs @glyphs leaves out, comma-separated"),
    OptSpec::value("glyph-detail", "short|medium|long", "short", "what @glyphs writes per glyph"),
    OptSpec::value("cmap-subtable", "N", "", "the cmap encoding record the cmap listings write; default all"),
    OptSpec::value("units", "font|1000", "font", "the units of the hmtx listings: the font's own or 1000 per em"),
    OptSpec::value("cff-parts", "LETTERS", "all", "the structures of -t CFF=literal or CFF2=literal: h n t s g e C f F c p l, or all"),
    OptSpec::value("cff-level", "offsets|bytes|values", "values", "the detail of the CFF literal view"),
    OptSpec::switch("wrap", true, "break the flowed data of the CFF literal view into lines (--no-wrap: one line)"),
    OptSpec::switch("allow-virtual-gids", false, "accept glyph indices past the glyph count (always written as glyphNNNNN)"),
    OptSpec::value("unicode-data", "FILE", "", "a UnicodeData.txt file whose names the TTX dump writes after cmap mappings"),
    OptSpec::value("fd", "LIST", "", "the font dicts whose glyphs @glyphs lists, comma-separated indexes from 0"),
    OptSpec::value("exclude-fd", "LIST", "", "the font dicts whose glyphs @glyphs leaves out"),
    OptSpec::switch("flatten-seac", false, "draw accented seac glyphs out in @glyphs"),
    OptSpec::value("names", "source|final", "", "with --goadb, the names @glyphs shows (default source)"),
    OptSpec::value("goadb", "FILE", "", "a glyph name database (final name, source name) for --names"),
];

/// The `tables` items: `TAG` as a tag, `TAG=VIEW` as `{tag, view}`.
fn tags(given: &[String]) -> Vec<Value> {
    given
        .iter()
        .map(|t| match t.split_once('=') {
            Some((tag, view)) => json!({"tag": tag, "view": view}),
            None => json!(t),
        })
        .collect()
}

fn run(args: &[String]) -> Outcome {
    let parsed = args::parse(OPTIONS, args)?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    if parsed.positional.is_empty() {
        return Err(usage(super::help(&SUBCOMMAND)));
    }
    let output = parsed.value("output").filter(|o| !o.is_empty() && *o != "-");
    if output.is_some() && parsed.positional.len() > 1 {
        return Err(usage("-o names one file: give --output-dir to dump several fonts"));
    }
    let mut base = Map::new();
    base.insert("tables".into(), Value::Array(tags(parsed.list("table"))));
    base.insert("excludeTables".into(), Value::Array(tags(parsed.list("exclude-table"))));
    base.insert("format".into(), json!(parsed.value("format").unwrap_or("ttx")));
    base.insert("disassemble".into(), json!(parsed.switch("disassemble")));
    base.insert("bitmapFormat".into(), json!(parsed.value("bitmap-format").unwrap_or("raw")));
    base.insert("strict".into(), json!(parsed.switch("strict")));
    base.insert("noClobber".into(), json!(parsed.switch("no-clobber")));
    base.insert("newline".into(), json!(parsed.value("newline").unwrap_or("lf")));
    base.insert("normalize".into(), json!(parsed.switch("normalize")));
    base.insert("version".into(), json!(parsed.switch("version")));
    base.insert("hints".into(), json!(parsed.switch("hints")));
    base.insert("showExtensions".into(), json!(parsed.switch("show-extensions")));
    base.insert("glyphDetail".into(), json!(parsed.value("glyph-detail").unwrap_or("short")));
    if let Some(n) = parsed.value("cmap-subtable").filter(|n| !n.is_empty()) {
        let n: u64 = n.parse().map_err(|_| usage("--cmap-subtable takes a number"))?;
        base.insert("cmapSubtable".into(), json!(n));
    }
    base.insert("units".into(), json!(parsed.value("units").unwrap_or("font")));
    base.insert("cffParts".into(), json!(parsed.value("cff-parts").unwrap_or("all")));
    base.insert("cffLevel".into(), json!(parsed.value("cff-level").unwrap_or("values")));
    base.insert("wrap".into(), json!(parsed.switch("wrap")));
    if parsed.switch("allow-virtual-gids") {
        base.insert("allowVirtualGids".into(), json!(true));
    }
    if parsed.switch("flatten-seac") {
        base.insert("flattenSeac".into(), json!(true));
    }
    for (option, key) in [("unicode-data", "unicodeData"), ("fd", "fd"), ("exclude-fd", "excludeFd"), ("names", "names"), ("goadb", "goadb")] {
        if let Some(v) = parsed.value(option).filter(|v| !v.is_empty()) {
            base.insert(key.into(), json!(v));
        }
    }
    if let Some(glyphs) = parsed.value("exclude-glyphs").filter(|g| !g.is_empty()) {
        base.insert("excludeGlyphs".into(), json!(glyphs));
    }
    if let Some(glyphs) = parsed.value("glyphs").filter(|g| !g.is_empty()) {
        base.insert("glyphs".into(), json!(glyphs));
    }
    if let Some(split) = parsed.value("split").filter(|s| !s.is_empty()) {
        base.insert("split".into(), json!(split));
    }
    if let Some(o) = output {
        base.insert("output".into(), json!(o));
    }
    if let Some(dir) = parsed.value("output-dir").filter(|d| !d.is_empty()) {
        base.insert("outputDir".into(), json!(dir));
    }
    let fonts = &parsed.positional;
    if parsed.value("output-dir").is_some_and(|d| !d.is_empty()) {
        check_stdin(&parsed, fonts, output.is_some())?;
        distinct_outputs(&parsed, fonts, stem)?;
    }
    let lists = ["unicode-data", "goadb"].into_iter().filter_map(|o| parsed.value(o)).map(str::to_string);
    let _inputs = keep_inputs(&parsed, fonts.iter().cloned().chain(lists));
    // One font at a time: a dump can be large, and each is printed as soon as it is made.
    let mut results: Vec<Outcome> = Vec::with_capacity(fonts.len());
    for font in fonts {
        // A name one font does not have says nothing about the others.
        let face = match io::with_input(font, || io::face_number(font, parsed.value("face").unwrap_or("0"))) {
            Ok(face) => face,
            Err(e) => {
                results.push(Err(e));
                continue;
            }
        };
        let result = io::with_input(font, || dump(&base, font, face));
        if let Err(Failure::Usage(_)) = &result {
            return result;
        }
        results.push(result);
    }
    report_errors(fonts, &results);
    io::batch_outcome(&results)
}

/// Dumps `font` with the parameters of the line.
fn dump(base: &Map<String, Value>, font: &str, face: u32) -> Outcome {
    let mut params = base.clone();
    params.insert("face".into(), json!(face));
    params.insert("font".into(), json!(font));
    let result = Session::new().execute("font.dumpTables", &Value::Object(params)).map_err(|e| match e {
        EngineError::BadParams { message, .. } => usage(message),
        other => crate::io::engine_failure(&other),
    })?;
    if let Some(text) = result.get("text").and_then(Value::as_str) {
        out(text.strip_suffix('\n').unwrap_or(text))?;
    } else if let Some(tree) = result.get("json") {
        out_json(tree)?;
    } else if let Some(paths) = result.get("paths").and_then(Value::as_array) {
        for p in paths.iter().filter_map(Value::as_str) {
            note(&format!("wrote {p}"));
        }
        if let Some(images) = result.get("images").and_then(Value::as_u64).filter(|n| *n > 0) {
            note(&format!("wrote {images} bitmap image files"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_table_options_are_all_kept() {
        let args: Vec<String> =
            ["A.ttf", "-t", "head", "--table=name", "-x", "glyf", "--table", "GPOS=fea,@font"].iter().map(|s| s.to_string()).collect();
        let parsed = args::parse(OPTIONS, &args).unwrap();
        assert_eq!(tags(parsed.list("table")), vec![json!("head"), json!("name"), json!({"tag": "GPOS", "view": "fea"}), json!("@font")]);
        assert_eq!(tags(parsed.list("exclude-table")), vec![json!("glyf")]);
        assert_eq!(parsed.positional, ["A.ttf"]);
        let e = run(&["missing.ttf".to_string()]).unwrap_err();
        assert_eq!(e.exit_code(), 3, "an unreadable input is exit status 3");
    }
}
