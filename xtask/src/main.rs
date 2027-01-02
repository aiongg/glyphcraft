//! Workspace tooling: `cargo xtask <command>`.
//!
//! Rust only. External tools (`cargo`, `git`) are run through `std::process::Command`.

mod assets;
mod audit;
mod brands;
mod cli_options;
mod codecs;
mod commands_doc;
mod corpus;
mod glyphdata;
mod glyphdata_check;
mod glyphsets;
mod ico;
mod offset;
mod overlap;
mod overlap_check;
mod pathops_noop;
mod perf;
mod roundtrip;
mod sha256;
mod stable;
mod testfonts;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use glyphcraft_features_check::layers;

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  ci              the gate: fmt, clippy -D warnings, test, features, assets, brands, layers, i18n-report, wasm
                  (stops at the first failure; run it before every commit)
  features        check the feature list (spec/features/*.toml) and its status file (spec/status.toml):
                  numbers unique, fields valid, one status line for each number (spec/README.md);
                  `cargo features` runs the same check without building the engine
  cli-options [--listing FILE]
                  count the reference options mapped in docs/spec/20-cli.md that the command line accepts
                  (from `glyphcraft-cli commands --cli --json`, or FILE holding its output) and write
                  docs/cli-options.md; reports only, fails nothing
  commands-doc [--check]
                  write docs/commands.md, the reference of every engine command: menu, shortcut, parameter
                  table and result keys from the params doc (--check: fail if the file is out of date;
                  not part of ci)
  assets          check that every asset has a row in ASSETS.md and that no font binary is in the repository
  brands          check that user-visible text names no other vendor's products
  layers          enforce the crate dependency layering (docs/architecture.md) and dialogs built from
                  blocks (docs/window.md); `cargo layers` runs the same check without building the engine
  handbook DIR    build the handbook (docs/handbook) with mdBook into DIR/handbook, beside the app;
                  `cargo handbook DIR` does the same without building the engine
  i18n-report [--out DIR] [--dir CRAFT_I18N] [--test-language CODE=FILE]...
                  list every English text of the app as a catalog without translations (default
                  target/i18n-report), what each language lacks in i18n/locales and in the shared
                  catalogs of a craft-i18n checkout (--dir or CRAFT_I18N_DIR), and write a catalog in a test language;
                  always succeeds
  trace-bench [--out DIR] [--folder DIR] [--pages DIR] [--fonts DIR] [--only letters|pages|changes]
                  trace letters drawn from the craft fonts, measure the outlines against the true ones and
                  write sheets into DIR (default target/trace-bench); --folder also traces the PNG scans
                  in DIR. Then set whole pages, read them and count the letters found and named right, change a
                  page and time it; --pages also reads the scans in DIR, each with its text in a .txt beside it.
                  A package of its own, so that it builds without the engine
  wasm            cargo check --target wasm32-unknown-unknown for every crate that must run in the browser
  corpus [--fetch]
                  list the pinned real-file test corpora; --fetch downloads them into corpus/ (git-ignored)
  glyphdata [--fetch] [--generate] [--check [-v]]
                  --fetch downloads the pinned glyph database sources into corpus/glyphdata/ (git-ignored);
                  --generate rebuilds crates/glyphdata/data/glyphdata.bin; --check compares the database
                  with fontc's glyphs-reader and glyphsLib (known differences: crates/glyphdata/crosscheck/allow.toml)
  glyphsets [--fetch] [--generate]
                  --fetch downloads the pinned Unicode CLDR locale files and Google Fonts glyph sets into
                  data-sources/glyphsets/ (git-ignored); --generate rebuilds crates/glyphdata/data/sets.bin
                  from them and xtask/languages.toml, the languages of our own
  roundtrip [--mode plist|model|native|stable] [--kind glyphs|glyphspackage|ufo|ufoz|designspace] [--out DIR] [-v]
                  read every corpus source and write it back; count byte-identical results
                  (stable: our own output read and written again; --out keeps what is written)
                  (known differences with a reason: xtask/roundtrip-allow.toml)
  audit [--profile ID] [--match TEXT]
                  run the audit (`outlines` profile by default) on every source of the corpus comparison set
  offset [--out DIR] [--reference FILE] [--match TEXT]
                  run Offset Curve, Make Stroke and path strokes on every glyph layer of the corpus comparison
                  set and measure them (inputs for crates/pathops/crosscheck/stroke.py go to DIR/layers.jsonl)
  overlap [--out DIR] [--reference FILE]... [--match TEXT] [--quadratic] [--editor]
                  remove overlaps on every glyph layer of the corpus comparison set and measure it
                  (--quadratic: convert the input to quadratic curves first; --editor: run the command's
                  contour-level operation and report start points and merge points)
                  (inputs for crates/pathops/crosscheck/reference.py go to DIR/layers.jsonl; one
                  --reference per operation that script ran)
  overlap --check [--out DIR] [--match TEXT]
                  check the shape of Remove Overlap, Subtract, Intersect and Extrude results on every glyph
                  layer of the comparison set, Inter and Newsreader, without a reference; fails when one is wrong
                  or a font is missing (the full list goes to DIR/check.txt, or DIR/check-TEXT.txt with --match)
                  (--match newsreader, inter, oswald or fontc runs one part, so that they can run side by side)
  pathops-noop [--out DIR] [--match TEXT]
                  run Correct Path Direction and Add Extremes on every master layer of the corpus's .glyphs
                  sources and report what they change (the full lists go to DIR/summary.txt)
  perf [--runs N] [--glyphs N] [--subject synthetic|inter]... [--save FILE] [--baseline FILE] [--threshold PCT] [--json]
                  time the operations that have a budget (xtask/perf-budgets.toml) on a family built in code and
                  on corpus/inter; exits 1 when a release-build median is over its budget or over --baseline
                  by more than --threshold percent (default 20). Run it as `cargo xtask perf` in a release
                  build (`cargo run --release -p xtask -- perf`): debug-build numbers are not judged
  ico <out.ico> <in.png>...
                  pack square PNGs (<= 256 px) into a Windows .ico (see packaging/icons.sh)
  testfonts [--out DIR]
                  build the synthetic test fonts for the checks in the reference app and write them
                  as .glyphs files with a README (default DIR: plan/local/testfonts/)
";

/// `cargo xtask i18n-report`: the command line tool, built with the packages of the app, writes what the engine knows into a file, and
/// the report, a package of its own without the engine, reads it. It never fails: nothing waits for a translation.
fn i18n_report(args: &[&str]) {
    let made = || {
        let mut tool = cargo();
        tool.arg("cli");
        run(tool, "cargo cli")?;
        // Both stand beside this program, in the target folder of the build.
        let beside = std::env::current_exe().map_err(|e| e.to_string())?;
        let tables = beside.with_file_name("i18n-tables.json");
        let mut writer = Command::new(beside.with_file_name(format!("glyphcraft-cli{}", std::env::consts::EXE_SUFFIX)));
        writer.arg("i18n-tables").arg(&tables);
        run(writer, "glyphcraft-cli i18n-tables")?;
        let mut report = cargo();
        report.args(["run", "--quiet", "--package", "glyphcraft-i18n-report", "--bin", "i18n-report", "--", "--tables"]).arg(&tables).args(args);
        run(report, "i18n-report")
    };
    if let Err(e) = made() {
        println!("i18n-report: no report: {e}");
    }
}

/// `cargo xtask trace-bench`: the bench is a package of its own.
fn trace_bench(args: &[&str]) -> Result<(), String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo).args(["run", "--quiet", "--package", "glyphcraft-trace-bench", "--"]).args(args).current_dir(root()).status();
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("trace-bench ended with {s}")),
        Err(e) => Err(format!("trace-bench did not start: {e}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let result = match args.first().map(String::as_str) {
        Some("ci") => cmd_ci(),
        Some("features") => glyphcraft_features_check::run(&root()),
        Some("cli-options") => cli_options::run(&root(), &rest),
        Some("commands-doc") => commands_doc::run(&root(), rest.contains(&"--check")),
        Some("assets") => assets::run(&root()),
        Some("brands") => brands::run(&root()),
        Some("layers") => layers::run(&root()),
        Some("handbook") => glyphcraft_features_check::handbook::build(&root(), &rest),
        Some("i18n-report") => {
            i18n_report(&rest);
            Ok(())
        }
        Some("wasm") => cmd_wasm(),
        Some("corpus") => corpus::run(&root(), rest.contains(&"--fetch")),
        Some("glyphdata") => glyphdata::run(&root(), &rest),
        Some("glyphsets") => glyphsets::run(&root(), &rest),
        Some("roundtrip") => roundtrip::run(&root(), &rest),
        Some("audit") => audit::run(&root(), &rest),
        Some("offset") => offset::run(&root(), &rest),
        Some("overlap") => overlap::run(&root(), &rest),
        Some("pathops-noop") => pathops_noop::run(&root(), &rest),
        Some("perf") => perf::run(&root(), &rest),
        Some("ico") => ico::run(&rest),
        Some("trace-bench") => trace_bench(&rest),
        Some("testfonts") => testfonts::run(&root(), &rest),
        Some("-h" | "--help" | "help") | None => {
            print!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Workspace root (the parent of the xtask crate).
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask has a parent directory").to_path_buf()
}

/// Files in the repository that exist: tracked ones and untracked ones that are not ignored,
/// relative to `root`. Outside a git checkout (an unpacked archive), every file except build output.
pub fn repo_files(root: &Path) -> Result<Vec<String>, String> {
    // `-z`: names are separated by NUL and never quoted, so a file with an accent or a space in
    // its name is not lost to the checks.
    let git = Command::new("git").current_dir(root).args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"]).output();
    if let Ok(out) = git
        && out.status.success()
    {
        return Ok(String::from_utf8_lossy(&out.stdout).split('\0').filter(|l| !l.is_empty() && root.join(l).is_file()).map(str::to_owned).collect());
    }
    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    files.sort();
    Ok(files)
}

fn walk(root: &Path, dir: &Path, files: &mut Vec<String>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let rel = path.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            if !(rel == ".git"
                || rel.starts_with("target")
                || rel == "corpus"
                || rel == "data-sources"
                || rel == "dist"
                || rel == "log"
                || rel == "plan/local")
            {
                walk(root, &path, files)?;
            }
        } else {
            files.push(rel);
        }
    }
    Ok(())
}

pub fn cargo() -> Command {
    let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.current_dir(root());
    c
}

fn run(mut cmd: Command, what: &str) -> Result<(), String> {
    eprintln!("$ {what}");
    let status = cmd.status().map_err(|e| format!("{what}: failed to start: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{what}: exited with {status}")) }
}

pub fn metadata() -> Result<serde_json::Value, String> {
    layers::metadata(&root())
}

fn cmd_wasm() -> Result<(), String> {
    let crates = layers::from_metadata(&metadata()?)?;
    let set: Vec<String> = crates
        .into_iter()
        .filter(|c| matches!(layers::classify(&c.name), Some(layers::Class::Layer(_) | layers::Class::Standalone)))
        .map(|c| c.name)
        .collect();
    let mut c = cargo();
    c.args(["check", "--target", "wasm32-unknown-unknown"]);
    for pkg in &set {
        c.args(["-p", pkg]);
    }
    run(c, &format!("cargo check --target wasm32-unknown-unknown ({} crates)", set.len()))?;
    println!("wasm: {} crates build for the browser ({})", set.len(), set.iter().map(|n| layers::short_name(n)).collect::<Vec<_>>().join(", "));
    Ok(())
}

/// The gate's test step. With cargo-nextest installed, tests run in parallel, one process each
/// (the command sweep is split into 16 tests for this), and doctests run apart because nextest
/// does not run them. Without it, `cargo test --workspace` runs everything one binary at a time.
fn cmd_test() -> Result<(), String> {
    let mut probe = cargo();
    probe.args(["nextest", "--version"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if !probe.status().is_ok_and(|s| s.success()) {
        eprintln!("test: cargo-nextest is not installed (`cargo install cargo-nextest --locked`); running `cargo test --workspace` instead");
        let mut c = cargo();
        c.args(["test", "--workspace"]);
        return run(c, "cargo test --workspace");
    }
    let args =
        ["nextest", "run", "--workspace", "--no-fail-fast", "--status-level", "fail", "--final-status-level", "fail", "--failure-output", "final"];
    let mut c = cargo();
    c.args(args);
    run(c, &format!("cargo {}", args.join(" ")))?;
    let mut doc = cargo();
    doc.args(["test", "--workspace", "--doc"]);
    run(doc, "cargo test --workspace --doc")
}

fn cmd_ci() -> Result<(), String> {
    type Step = (&'static str, Box<dyn Fn() -> Result<(), String>>);
    let cargo_step = |args: &'static [&'static str]| -> Box<dyn Fn() -> Result<(), String>> {
        Box::new(move || {
            let mut c = cargo();
            c.args(args);
            run(c, &format!("cargo {}", args.join(" ")))
        })
    };
    let steps: Vec<Step> = vec![
        ("fmt", cargo_step(&["fmt", "--all", "--", "--check"])),
        ("clippy", cargo_step(&["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])),
        ("test", Box::new(cmd_test)),
        ("features", Box::new(|| glyphcraft_features_check::run(&root()))),
        ("assets", Box::new(|| assets::run(&root()))),
        ("brands", Box::new(|| brands::run(&root()))),
        ("layers", Box::new(|| layers::run(&root()))),
        (
            "i18n-report",
            Box::new(|| {
                i18n_report(&[]);
                Ok(())
            }),
        ),
        ("wasm", Box::new(cmd_wasm)),
    ];
    let mut done = Vec::new();
    for (name, step) in &steps {
        eprintln!("\n=== ci: {name} ===");
        if let Err(e) = step() {
            println!("\nCI summary:");
            for d in &done {
                println!("  ok    {d}");
            }
            println!("  FAIL  {name}: {e}");
            for (n, _) in steps.iter().skip(done.len() + 1) {
                println!("  skip  {n}");
            }
            return Err(format!("ci failed at `{name}`"));
        }
        done.push(*name);
    }
    println!("\nCI summary: all {} steps passed ({})", done.len(), done.join(", "));
    Ok(())
}
