//! `glyphcraft-cli compile`.

use super::{Subcommand, compile_opts};
use crate::args;
use crate::io::{self, Failure, Outcome, batch, batch_outcome, error, execute, out, out_json_line, stage, usage, warn, with_input};
use crate::options_file;
use glyphcraft_engine::Session;
use serde_json::{Value, json};
use std::path::Path;

/// The user setting that opens UFO and designspace sources without aligning their composites.
const DISABLE_ALIGNMENT_FOR_IMPORTED: &str = "user.disableAutomaticAlignmentForImportedFiles";

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "compile", summary: "Compile sources to static or variable fonts", usage: USAGE, options: &[], actions: &[], run: compile };

const USAGE: &str = "\
  glyphcraft-cli compile X.designspace --master-finder TEMPLATE [--variable | --format variable-cff2] [--container C]... [-o FILE | --output-dir DIR]
                        [--variable-fonts REGEX | --settings NAME,...] [--exclude-table TAG]... [--no-optimize-gvar]
                        [--drop-implied-oncurves] [--timestamp SECS|now] [--json]
  glyphcraft-cli compile SOURCE... [--format ttf|otf|variable|variable-cff2]... [--variable]
                        [--container plain|woff|woff2]... [-o FILE | --output-dir DIR] [--output-layout flat|by-format]
                        [--name-by filename|postscript-name] [--instances[=NAME,...|=REGEX]]
                        [--masters-as-instances] [--variable-fonts REGEX | --settings NAME,...]
                        [--family-name NAME] [--keep-overlaps] [--keep-direction] [--conversion-error EM]
                        [--no-subroutinize] [--ttf-curves cu2qu|mixed|keep-quad|keep-cubic]
                        [--drop-implied-oncurves | --keep-implied-oncurves]
                        [--subset | --no-subset] [--dsig] [--pass-through-tables] [--keep-outline-table] [--device-tables]
                        [--collection]
                        [--timestamp SECS|now] [--ttfautohint PATH] [--cbdt] [--plan] [--json]
                        [--project-file FILE] [--project-defaults] [--menu-names FILE] [--goadb FILE]
                        [--fontinfo FILE] [--feature-file FILE] [--license-code CODE]
                        [--fs-selection-on N]... [--fs-selection-off N]... [--os2-version N] [project options]
                        [--cid-cmap FILE] [--cmap-v FILE] [--mac-cmap FILE] [--mac-script N] [--mac-language N] [--uvs FILE]
                        [--interpolate-binary-layout [DIR]]
                        [--skip-features] [--features FILE | --mti-source FILE] [--include-dir DIR]
                        [--feature-writer NAME,...|none|...]... [--no-generate-gdef]
                        [--debug-feature-file FILE] [--stub-gsub] [--feature-names-override]
                        [--flatten-components] [--decompose-components] [--decompose-transformed-components]
                        [--no-prefer-simple-glyphs] [--no-auto-use-my-metrics]
                        [--check-compatibility=fix] [--cff-round-tolerance F] [--optimize-cff 0|1|2]
                        [--max-subrs N] [--optimize-widths] [--glyphs NAME,...] [--notdef auto|replace|allow-missing]
                        [--glyph-data FILE]... [--production-names | --no-production-names]
                        [--bump-version[=N|X.YYY]] [--post-format 2|3] [--exclude-table TAG]... [--tables TAG,...]
                        [--autohint[=OPTIONS] | --no-autohint] [--no-optimize-gvar] [--warnings default|all|none]
  glyphcraft-cli compile --project-file FILE [options]
      Compile each SOURCE to fonts, once per format and container (default plain). --format
      (repeatable, comma-separated): ttf and otf build static fonts with TrueType or CFF outlines;
      variable and variable-cff2 build variable fonts with glyf and gvar or with CFF2 outlines;
      otf-cff2 builds otf with the outlines in a CFF2 table (not together with otf);
      ttf-interpolatable and otf-interpolatable build one font per master, with the same points
      in every glyph, plus a sparse font per location of intermediate layers. --variable is
      --format variable. Without --format a SOURCE with several masters and an axis builds a
      variable TTF, unless --instances, --masters-as-instances, --collection,
      --interpolate-binary-layout, --cbdt, --subset, --dsig, --pass-through-tables, --keep-outline-table,
      --device-tables or a project
      option asks for static fonts; any other SOURCE a static TTF.
      Static fonts: every exportable instance (a font without instances builds its first master),
      or with --instances=NAME,... the named ones, or with --instances=REGEX the exportable ones
      whose name, or family and style name, the expression matches in full (a value holding any
      of . * + ? ( ) [ ] { } | ^ $ or a backslash is an expression); plus each master with
      --masters-as-instances.
      Variable fonts: one per variable font setting, or one for the whole designspace when the
      source has none; --variable-fonts REGEX keeps those whose setting name or file name it
      matches in full, --settings NAME,... the named settings. --family-name NAME builds the
      masters and variable fonts with that family name and only the instances of that family.
      Files go into DIR (default: the current folder), named by the instance's fileName
      parameter, else by PostScript name (--name-by postscript-name: always by PostScript name);
      variable fonts by the setting's file name (--name-by postscript-name: by PostScript name
      too, unless that could replace another font's file). --output-layout flat (default) puts them in DIR,
      with both TrueType and CFF outlines each in a ttf or otf subfolder; by-format puts them in
      the reference compiler's folders: master_ttf or master_otf for a font built from its first
      master, instance_ttf or instance_otf for instances and masters built as instances,
      variable_ttf or variable_otf for variable fonts. -o names the one file a single SOURCE
      builds, or an existing folder. A SOURCE is never replaced by what is built from it; when two
      SOURCEs give a file one name, the later one's is kept, with a warning. Overlapping contours and components are merged in static fonts unless --keep-overlaps is given.
      CFF charstrings are subroutinized unless --no-subroutinize is given or the source
      sets Disable Subroutines. --ttfautohint PATH names the trusted ttfautohint program: a source whose TTFAutohint
      binary path parameter names that same file is autohinted by it (default: none runs).
      --cbdt also writes CBDT and CBLC bitmap tables from the iColor layers.
      --ttf-curves: cu2qu (default) converts cubic curves to quadratic ones for TrueType;
      keep-quad converts nothing, and a glyph with a cubic curve stops the build. mixed converts
      only the curves that one quadratic curve replaces, and keep-cubic none; the cubic curves
      left are written into glyf (glyphDataFormat 1), which few programs read.
      On-curve points halfway between two off-curve points are left out of TrueType glyphs;
      --keep-implied-oncurves keeps every on-curve node and leaves out only the points the
      conversion and quadratic splines imply (--drop-implied-oncurves: the default).
      --no-subset ignores the Keep Glyphs and Remove Glyphs parameters (--subset: the default).
      --dsig adds an empty DSIG table. --pass-through-tables copies the legacy, bitmap and Apple
      tables a compiled SOURCE kept when it was opened, while its glyph order is unchanged;
      hdmx, LTSH and VDMX only while its outlines and advances are unchanged too.
      --keep-outline-table (-dr) embeds the CFF or CFF2 table of a compiled SOURCE unchanged, in
      place of the one built from its outlines, while its glyph order, outlines and advances
      are unchanged.
      --device-tables computes hdmx, LTSH and VDMX for each static TrueType font that has
      TrueType instructions, by running its programs at every pixel size up to 255.
      --collection packs the fonts of each format into one collection that stores identical
      tables once (SOURCE.ttc, or .otc for CFF); -o FILE.ttc or FILE.otc does the same.
      With only variable formats the static options (--instances, --masters-as-instances, --cbdt)
      are refused, and --collection packs the variable fonts; a variable format does not go with
      --interpolate-binary-layout or a project compile.
      --plan prints what would be built, without building, with the feature code of each static
      font.
      --skip-features leaves out GSUB, GPOS and GDEF. --features FILE replaces the source's
      feature code (its includes read from its folder, or from --include-dir DIR);
      --mti-source FILE replaces it with the FontDame layout files a property list names for the
      default master, and runs no feature writer. --feature-writer (repeatable, comma-separated)
      chooses the generated features: kern, mark (mark, mkmk, abvm and blwm), curs and gdef, each
      optionally with (mode=append); none runs none and ... keeps the source's writers.
      --no-generate-gdef leaves GDEF to the feature code. --debug-feature-file FILE writes the
      feature code the first font compiled. --stub-gsub writes an empty GSUB when the font gets
      none. --no-variable-features and --expand-features-to-instances are refused.
      --flatten-components, --decompose-components and --decompose-transformed-components change
      how composites are written; --no-prefer-simple-glyphs keeps the components of a glyph
      that also has contours and moves the contours into a new glyph; --no-auto-use-my-metrics
      sets USE_MY_METRICS on no component.
      --cff-round-tolerance F rounds a CFF coordinate only when that moves it by at most F (0 to
      0.5, default 0.5). --optimize-cff 1 writes no subroutines, 0 also no specialized operators.
      --max-subrs N caps the subroutines of one index (0: the format's limit). --optimize-widths
      chooses defaultWidthX and nominalWidthX for the smallest widths. --glyphs NAME,... builds
      only these glyphs, with .notdef and the glyphs their components use; the feature code is
      compiled against them. --notdef replace draws a new .notdef. --glyph-data FILE adds a
      glyph data file. --no-production-names keeps the source names. --bump-version raises the
      version by 0.005, by N thousandths, or sets it to X.YYY. --post-format 3
      writes post without glyph names; --exclude-table TAG leaves a table out; --tables TAG,...
      also writes each font's tables as raw files named <stem>.<TAG> into the output folder.
      --autohint and --no-autohint set the export's Autohint option; --autohint=OPTIONS also
      gives the TrueType autohinter's options, in place of the source's. --optimize-gvar /
      --no-optimize-gvar keep or drop the deltas interpolation gives. --warnings none prints no
      warnings; --warn-unhinted adds one warning per CFF or CFF2 font naming the glyphs that
      have an outline but no stem hints. --filter STRING (repeatable) runs a filter (a name and
      its values joined by semicolons) on the outlines; --propagate-anchors and
      --no-propagate-anchors decide whether composites get their components' anchors;
      --validate-sources changes nothing, since every source is checked. --cid-keyed[=R-O-S]
      writes each static CFF font of a source without a character collection CID-keyed, glyph n
      as CID n (default collection Identity, supplement 0). --check-compatibility=fix makes a
      line a curve where the other masters have one, so that they interpolate, and reports each
      repair. The options with no counterpart (--sparse-glyphs, --emit-designspace, --ufo-structure, --build-dir, --emit-debug,
      --round-instances, --keep-mvar, --designspace) are refused with the reason.
      --master-finder TEMPLATE builds the variable fonts of a designspace from compiled TrueType
      or CFF masters, without reading its UFOs; --format variable or variable-cff2 refuses
      masters of the other kind. TEMPLATE names each master's font or TTX file from the
      source's file name ({stem}, {basename}, {dirname}, {ext}, {fullname}), relative to the
      designspace, for example master_ttf_interpolatable/{stem}.ttf; a source that names a font
      or TTX file is that master. The masters' outlines must match. GPOS and GDEF values that
      differ are made variable; their GSUB and BASE tables must be the same: --exclude-table GSUB
      builds without a table that is not. The file is <designspace>-VF.ttf (CFF masters: .otf)
      unless the designspace names its variable fonts.
      --debug-lookups adds a Debg table recording, for each GSUB and GPOS lookup, where its
      code is, its name and a feature that uses it.
      --interpolate-binary-layout [DIR] gives each instance the GPOS interpolated from the
      compiled masters in DIR (default master_ttf, or master_otf for otf, beside the source),
      named as the source's master UFOs are, and the GDEF and GSUB of the default master; masters
      built with --masters-as-instances keep their own layout. The source is a designspace or a
      .glyphs file or package. A master that cannot be found stops the build, and nothing is written.
      A project compile builds a font as the reference compiler's project workflow does (default
      format otf): composites and overlaps stay as the source has them, coordinates keep two
      decimals, and the metrics come from the glyphs and the full name. --project-file FILE reads a current.fpr project file first; the project
      options then apply left to right, a later one overriding an earlier: --release /
      --no-release (subroutinize, rename and order by the GlyphOrderAndAliasDB, stub DSIG),
      --subroutinize / --no-subroutinize, --apply-goadb / --no-apply-goadb, --subset-to-goadb /
      --no-subset-to-goadb, --stub-dsig / --no-stub-dsig, --bold / --no-bold, --italic /
      --no-italic, --mac-names / --no-mac-names, --stub-cmap4, --legacy-double-mapping,
      --kern-class0-optimization / --no-kern-class0-optimization, --show-final-names (-showFinal:
      name renamed glyphs by their final names in messages), --lookup-final-names (-lookupFinal:
      take code points from the GlyphOrderAndAliasDB's final names even without renaming);
      --fontinfo FILE fills what is
      still unset. --menu-names FILE is a FontMenuNameDB, --goadb FILE a GlyphOrderAndAliasDB
      (its code points always apply). --project-defaults finds fontinfo and a features or
      features.fea file beside the source and FontMenuNameDB and GlyphOrderAndAliasDB beside it
      or up to 4 folders above. The paths a project file names are relative to it; without
      SOURCE its InputFontPath is built, and without -o or --output-dir the font goes where its
      OutputFontPath says. --feature-file FILE (-ff) replaces the source's feature code.
      --license-code CODE (-lic) is appended to the unique font identifier (name ID 3).
      --fs-selection-on N (-osbOn) and --fs-selection-off N (-osbOff) turn an OS/2 fsSelection
      bit on or off (each may be given more than once; bits 7, 8 and 9 all need a value when one
      is turned on); --os2-version N (-osv) sets the OS/2 version where the table needs no
      higher one (default 3, or 4 with bits 7 to 9).
      A CID-keyed SOURCE builds a CID-keyed CFF. --cid-cmap FILE (-ch) is a Unicode (UTF-32)
      CMap of its character collection, which then gives every code point of the cmap table;
      --cmap-v FILE (-cv) a Unicode CMap for vertical glyphs, whose code points are added where
      --cid-cmap leaves them unmapped;
      --mac-cmap FILE (-cm) a one-byte Macintosh CMap, written as a Macintosh cmap subtable with
      the script --mac-script N (-cs; default: from the ordering) and the language
      --mac-language N (-cl; default 0). --uvs FILE (-ci) adds the Unicode Variation Sequences
      the file lists, for any SOURCE, as a cmap format 14 subtable.
      Long options also take their value as --opt=VALUE (--instances only so) and may be shortened
      to a prefix of one option only. One line per file written, the warnings on stderr; with --json, and for --plan,
      one JSON line per SOURCE. -o - writes the one font to standard output. Several SOURCEs are
      built with -j threads.
";

/// `compile`: each source is opened as a document and built by `font.compile` (or described by
/// `font.compilePlan` with `--plan`). The options are read from the table in `compile_opts`.
fn compile(args: &[String]) -> Outcome {
    let (mut sources, mut params) = compile_opts::parse(args)?;
    let from_stdin = sources.iter().any(|s| s == "-");
    // One source, a font or a project file, can come from standard input.
    if let Some(i) = sources.iter().position(|s| s == "-") {
        if sources.len() > 1 {
            return Err(usage("standard input is one source: give `-` alone"));
        }
        if let Some(slot) = sources.get_mut(i) {
            *slot = io::stdin_place()?;
        }
    }
    let cli = match params.remove("cli") {
        Some(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let text = |key: &str| cli.get(key).and_then(Value::as_str).map(str::to_string);
    let (output, output_dir, autohinter) = (text("output"), text("outputDir"), text("ttfautohint"));
    let plan = cli.get("plan") == Some(&Value::Bool(true));
    let as_json = plan || cli.get("json") == Some(&Value::Bool(true));
    io::set_json(as_json);
    if let Some(file) = io::take_save_options() {
        options_file::save(&file, &compile_opts::options_table(args))?;
    }
    if params.contains_key("masterFinder") {
        return merge_masters(&sources, params, &cli, from_stdin);
    }
    let (input, project_output) = match params.get("projectFile").and_then(Value::as_str) {
        Some(file) => project_paths(file)?,
        None => (None, None),
    };
    if sources.is_empty() {
        match input {
            Some(path) => sources.push(path.to_string_lossy().into_owned()),
            None => return Err(usage("compile needs at least one SOURCE, or a --project-file whose InputFontPath names one")),
        }
    }
    // A project compile: the subroutinize switches count among its ordered options.
    let is_project = compile_opts::is_project(&params);
    if is_project {
        let formats = params.get("formats").and_then(Value::as_array);
        if formats.is_some_and(|f| f.iter().any(|f| f.as_str().is_some_and(|f| f.starts_with("variable")))) {
            return Err(usage("a project compile builds static fonts: leave out --variable"));
        }
        if formats.is_none() {
            params.insert("formats".into(), json!(["otf"]));
        }
        params.remove("subroutinize");
    } else {
        params.remove(compile_opts::PROJECT_WORDS);
    }
    let destination = match (output, output_dir) {
        (Some(_), Some(_)) => return Err(usage("use either -o or --output-dir")),
        (Some(_), None) if sources.len() > 1 => return Err(usage("-o names one file; with several sources use --output-dir")),
        // A plan writes nothing there: standard output carries the plan.
        (Some(file), None) if file == "-" && plan => Some(format!("<stdout>.{}", extension(&params))),
        (Some(file), None) if file == "-" => Some(io::stdout_place(&extension(&params))?),
        (Some(file), None) if !names_a_font_or_folder(&file) => {
            return Err(usage(format!(
                "-o names a font file ({}) or an existing folder, not `{file}`; --output-dir makes a new folder",
                FONT_EXTENSIONS.map(|e| format!(".{e}")).join(", ")
            )));
        }
        (Some(file), None) => Some(file),
        (None, Some(dir)) => Some(dir),
        // The compile writes where the project file's OutputFontPath says.
        (None, None) if is_project && project_output.is_some() => None,
        (None, None) => Some(".".to_string()),
    };
    if let Some(destination) = destination {
        params.insert("destination".into(), json!(destination));
    }
    if sources.len() > 1 && params.get("features").is_some_and(|f| f.get("debugFile").is_some()) {
        return Err(usage("--debug-feature-file is one file: compile the sources one by one"));
    }
    let command = if plan { "font.compilePlan" } else { "font.compile" };
    if plan {
        params.remove("timestamp");
    }
    let params = Value::Object(params);
    let build = |source: &str| -> Result<Value, Failure> {
        check_debug_file(source, &params)?;
        let mut session = Session::new();
        if let Some(path) = &autohinter {
            session
                .settings_mut()
                .set(glyphcraft_engine::external_autohint::SETTING, json!(path))
                .map_err(|e| usage(format!("--ttfautohint: {e}")))?;
        }
        // The reference compiler builds composites as the file places them, so a project
        // compile opens the source without aligning them.
        if is_project {
            session.settings_mut().set(DISABLE_ALIGNMENT_FOR_IMPORTED, json!(true)).map_err(|e| usage(e.to_string()))?;
        }
        let opened = io::read(&mut session, source)?;
        let checked = if plan { Ok(()) } else { check_own_source(&mut session, source, &params) };
        let built = checked.and_then(|()| stage("compile", || execute(&mut session, command, &params)));
        if params.get("warnings") == Some(&json!("none")) {
            return built;
        }
        // What the reader left out can be why a compile fails.
        let mut result = built.inspect_err(|_| io::warn_of(source, &opened))?;
        io::add_read_warnings(&mut result, &opened);
        Ok(result)
    };
    if let [source] = sources.as_slice() {
        let result = build(source).inspect_err(|e| io::input_failed(source, e))?;
        report(source, &result, as_json)?;
        return all_built(&result);
    }
    // Several sources: one failing does not stop the others.
    let jobs = io::common_jobs()?;
    let mut results = batch(&sources, jobs, build)?;
    settle_shared_files(&sources, &mut results, jobs, &build);
    for (source, result) in sources.iter().zip(&results) {
        match result {
            Ok(result) => report(source, result, as_json)?,
            Err(e) => with_input(source, || error(e.message())),
        }
    }
    let results: Vec<Result<Value, Failure>> = results.into_iter().map(|r| r.and_then(|v| all_built(&v).map(|()| v))).collect();
    batch_outcome(&results)
}

/// `compile --master-finder`: the variable fonts of each designspace of `sources`, from its
/// compiled masters (`font.mergeMasters`). An option about compiling the sources is refused.
fn merge_masters(sources: &[String], mut params: serde_json::Map<String, Value>, cli: &serde_json::Map<String, Value>, from_stdin: bool) -> Outcome {
    if from_stdin {
        return Err(usage("--master-finder finds the masters from the designspace's folder: name the file instead of `-`"));
    }
    if sources.is_empty() {
        return Err(usage("--master-finder needs a designspace"));
    }
    if io::layer().is_some() {
        return Err(usage("--layer reads another layer of a UFO, and --master-finder reads compiled masters instead of the UFOs"));
    }
    let as_json = cli.get("json") == Some(&Value::Bool(true));
    let quiet = params.remove("warnings").is_some_and(|w| w == json!("none"));
    let mut merge = serde_json::Map::new();
    let format = match params.remove("formats") {
        None => None,
        Some(f) if f == json!(["variable"]) => Some("variable"),
        Some(f) if f == json!(["variable-cff2"]) => Some("variable-cff2"),
        Some(_) => return Err(usage("--master-finder builds variable fonts: leave --format out, or give --format variable or variable-cff2")),
    };
    if let Some(format) = format {
        merge.insert("format".into(), json!(format));
    }
    if let Some(Value::Object(mut outlines)) = params.remove("outlines") {
        if let Some(drop) = outlines.remove("dropImpliedOnCurves") {
            merge.insert("dropImpliedOncurves".into(), drop);
        }
        if let Some((key, value)) = outlines.iter().next() {
            return Err(not_for_masters(&format!("outlines.{key}"), value));
        }
    }
    // No variable COLR table is built, with or without layer reuse.
    params.remove("colrLayerReuse");
    for key in ["masterFinder", "variableFonts", "containers", "excludeTables", "optimizeDeltas", "timestamp"] {
        if let Some(v) = params.remove(key) {
            merge.insert(key.into(), v);
        }
    }
    if let Some((key, value)) = params.iter().next() {
        return Err(not_for_masters(key, value));
    }
    if let Some((key, value)) = cli.iter().find(|(k, _)| matches!(k.as_str(), "plan" | "ttfautohint")) {
        return Err(not_for_masters(&format!("cli.{key}"), value));
    }
    match (cli.get("output").and_then(Value::as_str), cli.get("outputDir").and_then(Value::as_str)) {
        (Some(_), Some(_)) => return Err(usage("use either -o or --output-dir")),
        (Some(_), None) if sources.len() > 1 => return Err(usage("-o names one file; with several sources use --output-dir")),
        (Some("-"), None) => {
            // The outlines are the masters', which --format or the finder's extension tells.
            let cff = format == Some("variable-cff2") || merge.get("masterFinder").and_then(Value::as_str).is_some_and(|f| f.ends_with(".otf"));
            let mut named = merge.clone();
            if cff {
                named.insert("formats".into(), json!(["variable-cff2"]));
            }
            let place = io::stdout_place(&extension(&named))?;
            merge.insert("output".into(), json!(place));
        }
        (Some(folder), None) if Path::new(folder).is_dir() => {
            merge.insert("outputDir".into(), json!(folder));
        }
        (Some(file), None) if !names_a_font_or_folder(file) => {
            return Err(usage(format!("-o names a font file or an existing folder, not `{file}`; --output-dir makes a new folder")));
        }
        (Some(file), None) => {
            merge.insert("output".into(), json!(file));
        }
        (None, dir) => {
            merge.insert("outputDir".into(), json!(dir.unwrap_or(".")));
        }
    }
    let build = |source: &str| -> Result<Value, Failure> {
        let mut params = merge.clone();
        params.insert("input".into(), json!(source));
        let mut result = stage("merge masters", || execute(&mut Session::new(), "font.mergeMasters", &Value::Object(params)))?;
        if quiet {
            let clear = |v: &mut Value| v.as_object_mut().and_then(|m| m.insert("warnings".into(), json!([])));
            clear(&mut result);
            for font in result.get_mut("fonts").and_then(Value::as_array_mut).into_iter().flatten() {
                clear(font);
            }
        }
        Ok(result)
    };
    if let [source] = sources {
        let result = build(source).inspect_err(|e| io::input_failed(source, e))?;
        return report(source, &result, as_json);
    }
    let jobs = io::common_jobs()?;
    let mut results = batch(sources, jobs, build)?;
    settle_shared_files(sources, &mut results, jobs, &build);
    for (source, result) in sources.iter().zip(&results) {
        match result {
            Ok(result) => report(source, result, as_json)?,
            Err(e) => with_input(source, || error(e.message())),
        }
    }
    batch_outcome(&results)
}

/// The extensions of the files `-o` can name.
const FONT_EXTENSIONS: [&str; 6] = ["ttf", "otf", "woff", "woff2", "ttc", "otc"];

/// The extension of `path`, in lower case.
fn lower_extension(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn names_a_font_or_folder(path: &str) -> bool {
    Path::new(path).is_dir() || FONT_EXTENSIONS.contains(&lower_extension(path).as_str())
}

/// Refuses a `--debug-feature-file` that is one of the files the build reads.
fn check_debug_file(source: &str, params: &Value) -> Outcome {
    let features = params.get("features");
    let Some(debug) = features.and_then(|f| f.get("debugFile")).and_then(Value::as_str) else { return Ok(()) };
    let group = ["file", "mtiSource"].iter().filter_map(|k| features.and_then(|f| f.get(*k)));
    let own = ["featureFile", "goadb", "menuNames", "fontinfo", "projectFile", "uvsFile"].iter().filter_map(|k| params.get(*k));
    let mut read = std::iter::once(source).chain(group.chain(own).filter_map(Value::as_str));
    match read.find(|input| io::same_file(Path::new(input), Path::new(debug))) {
        Some(input) => Err(usage(format!("--debug-feature-file would replace {input}, which the build reads"))),
        None => Ok(()),
    }
}

/// Refuses a build that would write over `source`, the open document. Only a compiled font can
/// have the name of a file that is built.
fn check_own_source(session: &mut Session, source: &str, params: &Value) -> Outcome {
    let extension = lower_extension(source);
    if !FONT_EXTENSIONS.contains(&extension.as_str()) {
        return Ok(());
    }
    let destination = params.get("destination").and_then(Value::as_str);
    let mut written: Vec<String> = destination.map(str::to_string).into_iter().collect();
    let collection = params.get("collection") == Some(&Value::Bool(true));
    if collection && let (Some(folder), Some(name)) = (destination, Path::new(source).file_name()) {
        // A collection is named after its source.
        let packed = if params.as_object().is_some_and(|p| self::extension(p) == "otf") { "otc" } else { "ttc" };
        if extension == packed {
            written.push(Path::new(folder).join(name).to_string_lossy().into_owned());
        }
    }
    if !collection {
        let mut plan = params.clone();
        if let Some(plan) = plan.as_object_mut() {
            plan.remove("timestamp");
            plan.insert("sections".into(), json!(["outputs"]));
        }
        // A plan that fails is left to the build, which says why.
        let plan = session.execute("font.compilePlan", &plan).unwrap_or_default();
        let outputs = plan.get("outputs").and_then(Value::as_array).into_iter().flatten();
        let files = outputs.filter_map(|o| o.get("files").and_then(Value::as_array)).flatten();
        written.extend(files.filter_map(|f| f.get("path").and_then(Value::as_str)).map(str::to_string));
    }
    match written.iter().find(|path| io::same_file(Path::new(path), Path::new(source))) {
        Some(path) => Err(usage(format!("the build would replace its source {path}: give another file with -o or another folder with --output-dir"))),
        None => Ok(()),
    }
}

/// Two sources can give a file one name. The later source's file is kept, as within one source,
/// with a warning. With several threads the earlier source may have finished last: the later one
/// is built again, so that the files do not depend on `--jobs`.
fn settle_shared_files(sources: &[String], results: &mut [Result<Value, Failure>], jobs: usize, build: &impl Fn(&str) -> Result<Value, Failure>) {
    let ignores_case = cfg!(any(windows, target_os = "macos"));
    let mut writers: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut again = std::collections::BTreeSet::new();
    for (i, result) in results.iter().enumerate() {
        for file in result.iter().flat_map(built_files) {
            let key = if ignores_case { file.to_lowercase() } else { file.clone() };
            let Some(earlier) = writers.insert(key, i).filter(|earlier| *earlier != i) else { continue };
            let name = |i: usize| sources.get(i).map(String::as_str).unwrap_or_default();
            warn(&format!("{file} is built from {} and from {}: the later one is kept (give each its own --output-dir)", name(earlier), name(i)));
            again.insert(i);
        }
    }
    if jobs < 2 {
        return;
    }
    for i in again {
        if let (Some(source), Some(result)) = (sources.get(i), results.get_mut(i)) {
            *result = with_input(source, || build(source));
        }
    }
}

/// The refusal of the option that set `path` to `value`, with `--master-finder`.
fn not_for_masters(path: &str, value: &Value) -> Failure {
    let word = value.get(0).and_then(Value::as_str).filter(|_| path == compile_opts::PROJECT_WORDS);
    let sets = |o: &&compile_opts::CompileOpt| match o.kind {
        compile_opts::Kind::Flag(on) | compile_opts::Kind::FlagAndWord(on) => *value == json!(on),
        _ => true,
    };
    let group = format!("{path}.");
    let option = compile_opts::OPTIONS.iter().filter(|o| o.path == path || o.path.starts_with(&group)).find(sets);
    let name = match (word, option.and_then(|o| o.flags.first())) {
        (Some(word), _) => format!("--{word}"),
        (None, Some(flag)) => (*flag).to_string(),
        (None, None) => path.to_string(),
    };
    usage(format!("{name} does not go with --master-finder: the masters are compiled already"))
}

/// The paths of the files a compile result lists.
fn built_files(result: &Value) -> Vec<String> {
    let mut files = Vec::new();
    for font in ["fonts", "collections", "tables"].iter().filter_map(|k| result.get(*k).and_then(Value::as_array)).flatten() {
        let own = font.get("path").and_then(Value::as_str);
        let inner = font.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(|f| f.get("path").and_then(Value::as_str));
        files.extend(own.into_iter().chain(inner).map(str::to_string));
    }
    files
}

/// Whether an entry of `skipped` is a font that was asked for and could not be made as it should be.
fn is_error(skip: &Value) -> bool {
    skip.get("error").and_then(Value::as_bool) == Some(true)
}

/// Fails when a font was not written because of an error, though the others were.
fn all_built(result: &Value) -> Outcome {
    match result.get("skipped").and_then(Value::as_array).into_iter().flatten().filter(|skip| is_error(skip)).count() {
        0 => Ok(()),
        1 => Err(Failure::Partial("1 font was not built".into())),
        n => Err(Failure::Partial(format!("{n} fonts were not built"))),
    }
}

/// Prints what was built from `source`: one JSON line, or one line per file with the warnings
/// and the skipped instances on stderr.
fn report(source: &str, result: &Value, as_json: bool) -> Outcome {
    let texts = |key: &str| -> Vec<String> {
        result.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
    };
    let warnings = texts("warnings");
    if as_json {
        return out_json_line(&json!({"source": source, "outputs": built_files(result), "warnings": warnings, "result": result}));
    }
    with_input(source, || {
        for w in &warnings {
            warn(w);
        }
        for font in result.get("fonts").and_then(Value::as_array).into_iter().flatten() {
            for w in font.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                warn(w);
            }
        }
        for skip in result.get("skipped").and_then(Value::as_array).into_iter().flatten() {
            let name = skip.get("instance").and_then(Value::as_str).unwrap_or("?");
            let said = format!("`{name}` was not built: {}", skip.get("reason").and_then(Value::as_str).unwrap_or("no reason given"));
            if is_error(skip) { error(&said) } else { warn(&said) }
        }
    });
    for file in built_files(result) {
        out(&file)?;
    }
    Ok(())
}

/// The file extension of the one font `-o -` builds.
fn extension(params: &serde_json::Map<String, Value>) -> String {
    let first = |key: &str| params.get(key).and_then(Value::as_array).and_then(|f| f.first()).and_then(Value::as_str);
    match (first("containers"), first("formats")) {
        (Some("woff"), _) => "woff",
        (Some("woff2"), _) => "woff2",
        (_, Some(f)) if f.starts_with("otf") || f == "variable-cff2" => "otf",
        _ => "ttf",
    }
    .to_string()
}

/// The `InputFontPath` and `OutputFontPath` a project file names, relative to its folder: one
/// `Key value` per line, `#` lines skipped. The compile reads the rest of the file.
fn project_paths(file: &str) -> Result<(Option<std::path::PathBuf>, Option<std::path::PathBuf>), Failure> {
    let text = args::read_small(file)?;
    let folder = Path::new(file).parent().unwrap_or_else(|| Path::new(""));
    let (mut input, mut output) = (None, None);
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let Some((key, value)) = line.split_once(char::is_whitespace) else { continue };
        let slot = match key {
            "InputFontPath" => &mut input,
            "OutputFontPath" => &mut output,
            _ => continue,
        };
        *slot = Some(folder.join(value.trim()));
    }
    Ok((input, output))
}
