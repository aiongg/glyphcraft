//! `glyphcraft-cli`: GlyphCraft from the command line.
//!
//! ```text
//! glyphcraft-cli commands [PATTERN] [--cli [--json]]
//! glyphcraft-cli run [--connect] [--in FILE]... [--cmd ID [--params JSON | --params-file FILE]]... [--script FILE [--keep-going]] [--undo-group LABEL] [--session] [--save [FILE]] [--export FILE]... [--settings-dir DIR]
//! glyphcraft-cli convert IN OUT [--smart-components components|outlines]
//! glyphcraft-cli compile SOURCE... [--format ttf|otf]... [--container plain|woff|woff2]... [-o FILE | --output-dir DIR] …
//! glyphcraft-cli info INPUT... [--section NAME,...] [--all-names] [--face N] [--json]
//! glyphcraft-cli tables list FONT... [--sort file|tag|size] [--face N|all] [--json]
//! glyphcraft-cli glyphs list FONT [--one-per-line | --columns COLS] [--glyphs SELECTOR] [--json]
//! glyphcraft-cli mcp [--connect ADDR | --headless | --when-closed launch|headless|error] [--transport stdio|http] [--listen ADDR] [--automation-read-root DIR] [--automation-write-root DIR] [--read-only] [--allow P]... [--deny P]... [--settings-dir DIR]
//! glyphcraft-cli control [--listen PORT|ADDR] [--headless] [--automation-read-root DIR] [--automation-write-root DIR] [--read-only] [--allow P]... [--deny P]...
//! glyphcraft-cli oracle (SOURCE... | --corpus [DIR]) [--against fontc|fontmake] [--format ttf|otf] [--variable | --instances] [--json] …
//! ```
//! Every subcommand is a thin shell over engine commands.
//! Results are JSON on stdout (the
//! listings `info`, `tables list` and `glyphs list` print text unless `--json` is given) and
//! messages on stderr. Exit status, shared by every subcommand (`cli.global.exitCodes`): 0 success,
//! 2 usage error, 3 an input could not be read, 4 the operation failed, 5 some inputs of a batch
//! failed. (1 is reserved for "it ran and found something": differences, failed checks.) Every
//! subcommand takes the common options of [`args::GLOBAL`] it can give what they ask for
//! ([`behaviours`]), before or after its name. A
//! subcommand name, like a long option, may be shortened to a prefix that names one only.
#![forbid(unsafe_code)]

mod agents;
mod args;
mod behaviours;
mod io;
mod options_file;
mod sub;
mod user_settings;

use std::process::ExitCode;
use std::time::Instant;

use io::{out, usage};

const USAGE: &str = "\
glyphcraft-cli: GlyphCraft from the command line

USAGE:
  glyphcraft-cli commands [PATTERN] [--cli [--json]]
      Print the command catalog as JSON (only commands whose id or label contains PATTERN).
      --cli lists the subcommands instead, with the engine command each one runs.

  glyphcraft-cli run [--connect] [--in FILE]... [--cmd ID [--params JSON | --params-file FILE]]...
                    [--script FILE [--keep-going]] [--undo-group LABEL] [--session]
                    [--automation-read-root DIR] [--automation-write-root DIR]
                    [--save [FILE]] [--export FILE]... [--settings-dir DIR]
      Headless batch: open FILE (a source; repeatable, the steps run on the last) or start a new
      font, run the commands in order and print one JSON result per line. Stops at the first
      command that fails. --script runs a file of steps. --undo-group makes the steps one undo
      step. --session then answers JSON-lines requests on standard input. --save writes the
      document (to FILE, or back to the file it was opened from); --export compiles it to a font.
      --connect runs the steps in the open GlyphCraft window, when it lets agents in.
      --settings-dir names the settings folder (below).

  glyphcraft-cli convert IN OUT [--smart-components components|outlines]
      Open IN (a source) and write OUT in the format its extension names (.glyphcraft, .glyphs,
      .glyphspackage, .ufo for one master, .ufoz for one master in a ZIP archive, .designspace
      with a UFO per master), or compile it to one static font (.ttf, .otf with CFF outlines,
      .woff, .woff2) of its first exportable instance. --smart-components: a UFO, UFOZ or
      designspace keeps smart components as components with their values (default) or holds them
      drawn as outlines.

  glyphcraft-cli compile SOURCE... [--format ttf|otf|variable|variable-cff2]... [--variable]
                        [--container plain|woff|woff2]... [-o FILE | --output-dir DIR]
                        [--instances[=NAME,...]] [--masters-as-instances] [--keep-overlaps]
                        [--timestamp SECS|now] [--plan] [--json] [options]
      Compile each SOURCE to fonts, once per format and container (default plain). Without
      --format a SOURCE with several masters and an axis builds a variable TTF, any other static
      TTFs: every exportable instance (or the named ones; a font without instances builds its
      first master), plus each master with --masters-as-instances. Files are named by PostScript
      name in DIR (default: the current folder); -o names the one file a single SOURCE builds.
      Overlapping contours and components of static fonts are merged unless --keep-overlaps is
      given. --plan prints what would be built, without building. One line per file written; with
      --json, and for --plan, one JSON line per SOURCE. `glyphcraft-cli compile --help` describes
      every option.

  glyphcraft-cli info INPUT... [--section NAME,...] [--all-names] [--face N] [--json]
      Describe each INPUT (a compiled font or a source) without opening it: format, names,
      metrics, style, tables, cmap, layout, axes, instances, masters, color, hinting, faces.
  glyphcraft-cli tables list FONT... [--sort file|tag|size] [--face N|all] [--json]
      Print the table directory of each compiled font, collection, WOFF or WOFF2 file.
  glyphcraft-cli glyphs list FONT [--one-per-line | --columns COLS] [--glyphs SELECTOR] [--json]
      List the glyphs of FONT (a compiled font or a source) in glyph order.

  glyphcraft-cli mcp [--connect ADDR | --headless | --when-closed launch|headless|error]
                    [--transport stdio|http] [--listen ADDR] [--automation-read-root DIR]
                    [--automation-write-root DIR] [--read-only]
                    [--allow PATTERN]... [--deny PATTERN]... [--settings-dir DIR] [--recovery]
      Run the MCP server on stdio. It works in the open GlyphCraft window while Settings › AI
      Agents lets agents in, and as that page says while the app is closed. Else it attaches to
      an app at 127.0.0.1:7985 (glyphcraft --control 7985), or runs a headless session.
      --transport http --listen ADDR serves HTTP instead (default 127.0.0.1:7986).
      --automation-read-root and --automation-write-root confine the files commands read and
      write (headless only); --read-only, --allow and --deny restrict the commands an agent may run.
      --recovery keeps copies of the unsaved documents of a headless session.

  run, control and a headless mcp read the settings, glyph data (Info/GlyphData*.xml) and groups
  (Info/Groups*.plist) of the app's settings folder and write changed settings back, as the app
  does. --settings-dir DIR or GLYPHCRAFT_SETTINGS_DIR names another folder; an empty DIR keeps the
  settings in memory. A dry run writes no settings.

  glyphcraft-cli control [--listen PORT|ADDR] [--headless] [--automation-read-root DIR]
                        [--automation-write-root DIR] [--read-only] [--allow PATTERN]... [--deny PATTERN]...
                        [--settings-dir DIR] [--recovery]
      Serve the control channel (docs/control-protocol.md) over an engine session in this process,
      without a window: JSON lines on 127.0.0.1:PORT (default 7985). The ui.* methods need the app.

  glyphcraft-cli oracle (SOURCE... | --corpus [DIR]) [--against fontc|fontmake] [--format ttf|otf]
                      [--reference-bin PATH] [--output-dir DIR] [--timestamp SECS] [--timeout SECS]
                      [--differences N] [--match TEXT] [--variable | --instances] [--json]
      Development aid: compile each source with GlyphCraft and with a reference compiler (fontc
      for .ttf, fontmake for .otf), read both fonts back and report per table whether they are
      identical, equivalent, allowed or different. --corpus runs over the comparison set in DIR
      (default ./corpus). Exit status 1 when a table differs or a build fails. --variable
      compares variable fonts at locations, --instances static instances against fontmake -i.

  glyphcraft-cli help [SUBCOMMAND [ACTION]] [--all] | --version
      The list of subcommands, the reference of one, or with --all the reference of every one.
";

fn main() -> ExitCode {
    let started = Instant::now();
    io::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = dispatch(&args).and_then(|()| io::flush_stdout());
    let result = match (io::write_trace(), result) {
        (Err(e), Ok(())) => Err(e),
        (_, result) => result,
    };
    io::report_dry_run();
    let code = match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            // An empty message: the subcommand has already said everything (`check --quiet`).
            io::report_failure(None, &failure);
            if !failure.message().is_empty() && !io::said(failure.message()) {
                io::error(failure.message());
            }
            ExitCode::from(failure.exit_code())
        }
    };
    io::report_timing(started);
    code
}

/// Runs a command line: the common options before the subcommand's name, then the subcommand.
/// An `--options FILE` before the name is read by the subcommand, whose options it holds.
fn dispatch(args: &[String]) -> io::Outcome {
    let leading = args::leading_globals(args);
    let (globals, rest) = args.split_at(leading);
    let (globals, options_files) = args::split_options_files(globals);
    if !globals.is_empty() {
        args::parse(&[], &globals)?;
    }
    let tail = rest.get(1..).unwrap_or_default();
    match rest.first().map(String::as_str) {
        Some("-h") => print_summary(),
        Some("--help") | None => print_usage(),
        Some("help") => help(tail),
        // Before the names are completed: no prefix of it stands for it.
        Some(sub::i18n_tables::NAME) => sub::i18n_tables::run(tail),
        Some(name) => {
            let full = sub::full_name(name, &["help"])?;
            match full.map(|f| (f, sub::find(f))) {
                Some(("help", _)) => help(tail),
                Some((_, Some(sub))) => {
                    // The action of a multi-action subcommand stays first.
                    let action = usize::from(tail.first().is_some_and(|a| sub.actions.contains(&a.as_str())));
                    let (action, rest) = tail.split_at(action);
                    sub::run(sub, &[action, options_files.as_slice(), rest].concat())
                }
                _ => Err(usage(format!("unknown subcommand `{name}`\n\n{USAGE}"))),
            }
        }
    }
}

/// The options of `help`, which is not a subcommand of [`sub::ALL`]; `commands --cli --json` lists them.
const HELP_OPTIONS: &[args::OptSpec] = &[args::OptSpec::switch("all", false, "print the reference of every subcommand")];

/// `glyphcraft-cli help [SUBCOMMAND [ACTION]] [--all]`.
fn help(args: &[String]) -> io::Outcome {
    let parsed = args::parse(HELP_OPTIONS, args)?;
    if parsed.switch("all") {
        print_usage()?;
        for sub in sub::ALL {
            out(&format!("\n{}", sub::help(sub)))?;
        }
        return Ok(());
    }
    match parsed.positional.as_slice() {
        [] => print_usage(),
        [name, action @ ..] if action.len() <= 1 => {
            let sub = sub::lookup(name)?.ok_or_else(|| usage(format!("unknown subcommand `{name}`")))?;
            if let Some(action) = action.first().filter(|a| !sub.actions.contains(&a.as_str())) {
                let known = if sub.actions.is_empty() { "it has none".to_string() } else { format!("actions: {}", sub.actions.join(", ")) };
                return Err(usage(format!("`{}` has no action `{action}` ({known})", sub.name)));
            }
            let mut rest: Vec<String> = action.to_vec();
            rest.push("--help".to_string());
            // An action that reads its own arguments may not know --help: the general text then.
            match sub::run(sub, &rest) {
                Err(io::Failure::Usage(_)) => out(&sub::help(sub)),
                other => other,
            }
        }
        _ => Err(usage("help takes a subcommand and at most one action")),
    }
}

/// The help of `-h`: what fits one screen.
fn print_summary() -> io::Outcome {
    out("glyphcraft-cli: GlyphCraft from the command line\n\nUSAGE:\n  glyphcraft-cli SUBCOMMAND [OPTIONS] [INPUT...]\n\nSUBCOMMANDS:")?;
    for sub in sub::ALL {
        out(&format!("  {:<12} {}", sub.name, sub.summary))?;
    }
    out("\nMore: glyphcraft-cli --help; one subcommand: glyphcraft-cli SUBCOMMAND --help")
}

/// The general usage, then the other subcommands with their summaries: built ones first, then
/// the ones whose packages have not landed.
fn print_usage() -> io::Outcome {
    out(USAGE.trim_end())?;
    let rest = || sub::ALL.iter().filter(|s| !USAGE.contains(&format!("glyphcraft-cli {} ", s.name)));
    out("\nMORE SUBCOMMANDS (each prints its usage with --help):")?;
    for sub in rest().filter(|s| !sub::PLANNED.contains(&s.name)) {
        out(&format!("  {:<12} {}", sub.name, sub.summary))?;
    }
    if rest().any(|s| sub::PLANNED.contains(&s.name)) {
        out("\nPLANNED (each prints its usage with --help; not built yet):")?;
        for sub in rest().filter(|s| sub::PLANNED.contains(&s.name)) {
            out(&format!("  {:<12} {}", sub.name, sub.summary))?;
        }
    }
    out("\nCOMMON OPTIONS (a subcommand's --help lists those it takes; one of its own with the same name takes precedence):")?;
    out(args::option_lines(args::GLOBAL).trim_end())
}
