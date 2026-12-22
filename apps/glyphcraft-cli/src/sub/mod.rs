//! The subcommands, one file each. A subcommand file declares its usage and options as data
//! ([`Subcommand`]), parses its arguments into one engine command's parameters, and prints the
//! result (`cli.global.commandDispatch`). Files of subcommands whose package has not landed are
//! stubs: `--help` prints the usage, anything else exits 4 with "not built yet".

mod autohint;
mod bench;
mod check;
mod check_cache;
mod collection;
mod commands;
mod compile;
mod compile_opts;
mod completion;
mod control;
mod convert;
mod dehint;
mod diff;
mod dump;
mod examples;
mod extensions;
mod features;
mod glyphs;
mod info;
mod instance;
mod mcp;
mod merge;
mod metrics;
mod optimize;
mod oracle;
mod outlines;
mod proof;
mod run;
mod run_session;
mod sources;
mod stems;
mod subset;
mod tables;
mod transform;
mod variations;
mod woff;

use glyphcraft_engine::format::output;

use crate::args::{self, OptSpec};
use crate::io::{self, Failure, Outcome, out, usage};

/// Largest glyph list file read, in bytes.
const MAX_GLYPH_LIST_FILE: usize = 16 << 20;

/// The items of the file a `--glyphs-file` option names (`cli.global.glyphSelector`): separated by
/// commas or white space, `#` starting a comment.
fn glyph_list_file(path: &str) -> Result<Vec<String>, Failure> {
    let bytes = io::read_input(path)?;
    if bytes.len() > MAX_GLYPH_LIST_FILE {
        return Err(Failure::Input(format!("{path} is larger than {MAX_GLYPH_LIST_FILE} bytes")));
    }
    Ok(glyphcraft_engine::cmd::glyph_selector::file_items(&String::from_utf8_lossy(&bytes)))
}

/// `--timestamp` of the subcommands that rewrite a compiled font (`cli.global.timestamp`).
const TIMESTAMP: OptSpec = OptSpec::value(
    "timestamp",
    "keep|now|EPOCH",
    "",
    "head.modified of a compiled font: keep it, the current time, or seconds since 1970 (default: SOURCE_DATE_EPOCH, else now, when its data changes)",
);

/// Puts `--timestamp` into the parameters of an engine command.
fn timestamp(parsed: &args::Parsed, params: &mut serde_json::Map<String, serde_json::Value>) -> Outcome {
    let Some(text) = parsed.value("timestamp").filter(|v| !v.is_empty()) else { return Ok(()) };
    let value = match text {
        "keep" | "now" => serde_json::Value::from(text),
        other => other
            .parse::<i64>()
            .map(serde_json::Value::from)
            .map_err(|_| usage(format!("--timestamp takes keep, now or seconds since 1970, not `{other}`")))?,
    };
    params.insert("timestamp".into(), value);
    Ok(())
}

/// One subcommand.
pub struct Subcommand {
    pub name: &'static str,
    /// One line for the subcommand list.
    pub summary: &'static str,
    /// The synopsis lines, as help prints them.
    pub usage: &'static str,
    /// The options, as data; empty for a subcommand that parses its own arguments.
    pub options: &'static [OptSpec],
    /// The actions of a multi-action subcommand (`tables list`); empty otherwise.
    pub actions: &'static [&'static str],
    pub run: fn(&[String]) -> Outcome,
}

/// Every subcommand, in the order help lists them.
pub const ALL: &[Subcommand] = &[
    commands::SUBCOMMAND,
    run::SUBCOMMAND,
    convert::SUBCOMMAND,
    compile::SUBCOMMAND,
    info::SUBCOMMAND,
    tables::SUBCOMMAND,
    glyphs::SUBCOMMAND,
    mcp::SUBCOMMAND,
    control::SUBCOMMAND,
    oracle::SUBCOMMAND,
    dump::SUBCOMMAND,
    metrics::SUBCOMMAND,
    subset::SUBCOMMAND,
    instance::SUBCOMMAND,
    merge::SUBCOMMAND,
    transform::SUBCOMMAND,
    optimize::SUBCOMMAND,
    collection::SUBCOMMAND,
    woff::SUBCOMMAND,
    extensions::SUBCOMMAND,
    diff::SUBCOMMAND,
    outlines::SUBCOMMAND,
    autohint::SUBCOMMAND,
    stems::SUBCOMMAND,
    dehint::SUBCOMMAND,
    check::SUBCOMMAND,
    proof::SUBCOMMAND,
    features::SUBCOMMAND,
    variations::SUBCOMMAND,
    bench::SUBCOMMAND,
    completion::SUBCOMMAND,
    sources::SUBCOMMAND,
];

/// The subcommands whose packages have not landed: each prints its usage and refuses to run.
pub const PLANNED: &[&str] = &[];

/// Subcommands that read their arguments without [`args::parse`] and do not answer `--help`
/// themselves: [`run`] answers it and takes the common options out first.
const OWN_PARSERS: &[&str] = &["compile", "control", "mcp", "oracle"];

/// The option tables of the actions of `name` that its own table ([`Subcommand::options`]) leaves out.
fn action_options(name: &str) -> &'static [&'static [OptSpec]] {
    match name {
        "features" => features::ACTION_OPTIONS,
        "check" => check::ACTION_OPTIONS,
        _ => &[],
    }
}

/// The subcommand named `name`.
pub fn find(name: &str) -> Option<&'static Subcommand> {
    ALL.iter().find(|s| s.name == name)
}

/// The name `given` stands for among the subcommands and `extra` (`help`): the name itself, or
/// in another letter case, or the one name it begins (`conv` → `convert`). `None` when it names
/// none; a prefix of several names is a usage error that lists them.
pub fn full_name(given: &str, extra: &[&'static str]) -> Result<Option<&'static str>, Failure> {
    let names: Vec<&'static str> = ALL.iter().map(|s| s.name).chain(extra.iter().copied()).collect();
    args::pick(&names, given).map_err(|e| usage(format!("subcommand {}", e.message())))
}

/// The subcommand `given` names, in full or by a prefix ([`full_name`]).
pub fn lookup(given: &str) -> Result<Option<&'static Subcommand>, Failure> {
    Ok(full_name(given, &[])?.and_then(find))
}

/// The option spellings of a subcommand in [`OWN_PARSERS`] besides `compile`, and those of them
/// that take a value ([`args::own_args`]).
fn own_spellings(name: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match name {
        "control" => (control::SPELLINGS, control::VALUED),
        "mcp" => (mcp::SPELLINGS, mcp::VALUED),
        "oracle" => (oracle::SPELLINGS, oracle::VALUED),
        _ => (&[], &[]),
    }
}

/// The short help of `-h`: the summary and the usage lines, with a pointer to `--help`.
pub fn short_help(sub: &Subcommand) -> String {
    format!(
        "glyphcraft-cli {}: {}\n\nUSAGE:\n{}\nOptions, defaults and the common options: glyphcraft-cli {} --help",
        sub.name,
        sub.summary,
        sub.usage.trim_end(),
        sub.name
    )
}

/// Whether `-h` asks for help in `args` without `--help` doing so too.
fn wants_short_help(args: &[String]) -> bool {
    let options: Vec<&String> = args.iter().take_while(|a| *a != "--").collect();
    options.iter().any(|a| *a == "-h") && !options.iter().any(|a| *a == "--help")
}

/// Runs `sub` on its arguments.
pub fn run(sub: &Subcommand, args: &[String]) -> Outcome {
    if wants_short_help(args) {
        return out(&short_help(sub));
    }
    // A line of a script leaves the next one its own switches.
    let (dry_run, no_clobber, switches) = (output::dry_run(), output::no_clobber(), io::switches());
    let action = args.first().and_then(|first| sub.actions.iter().find(|a| *a == first)).copied();
    let outer = args::set_current(Some((sub.name, action)));
    let in_script = outer.is_some();
    if in_script {
        io::enter_script_line();
    }
    // The common options given before the name. A script's lines make do without what they cannot
    // use of the run's, except where that would write a file the run promised not to.
    let given = [
        (dry_run, "dry-run"),
        (no_clobber, "no-clobber"),
        (!in_script && io::layer().is_some(), "layer"),
        (!in_script && io::write_layer().is_some(), "write-layer"),
        (!in_script && io::wants_saved_options(), "save-options"),
    ];
    let result = match given.iter().find(|(on, option)| *on && crate::behaviours::refuses(sub.name, option)) {
        Some((_, option)) => Err(usage(format!("--{option} does not apply to `{}`", sub.name))),
        None => run_current(sub, args),
    };
    let result = result.and_then(|()| io::open_log_file());
    if in_script {
        if let Err(failure) = &result {
            io::report_failure(None, failure);
        }
        output::set_dry_run(dry_run);
        output::set_no_clobber(no_clobber);
        io::restore(switches);
    }
    args::set_current(outer);
    result
}

fn run_current(sub: &Subcommand, args: &[String]) -> Outcome {
    if !OWN_PARSERS.contains(&sub.name) {
        return (sub.run)(args);
    }
    if args.iter().take_while(|a| *a != "--").any(|a| a == "-h" || a == "--help") {
        return out(&help(sub));
    }
    if sub.name == "compile" {
        return (sub.run)(&args::take_globals(&compile_opts::expand(args)?, &compile_opts::spellings())?);
    }
    let (spellings, valued) = own_spellings(sub.name);
    (sub.run)(&args::own_args(args, spellings, valued)?)
}

/// Most characters of a line of the common options in a help text.
const COMMON_WIDTH: usize = 100;

/// The common options `name` takes, wrapped, for the end of its help.
fn common_options(name: &str) -> String {
    let mut lines = vec!["COMMON OPTIONS:".to_string()];
    for spec in args::GLOBAL.iter().filter(|s| !crate::behaviours::refuses(name, s.name)) {
        let short = spec.short.map(|c| format!("-{c}/")).unwrap_or_default();
        let value = if spec.value_name.is_empty() { String::new() } else { format!(" {}", spec.value_name) };
        let word = format!(" {short}--{}{value},", spec.name);
        match lines.last_mut() {
            Some(line) if line.len().saturating_add(word.len()) <= COMMON_WIDTH => line.push_str(&word),
            _ => lines.push(word.trim_start().to_string()),
        }
    }
    format!("{} (`glyphcraft-cli help` describes them)", lines.join("\n").trim_end_matches(','))
}

/// The help text of a subcommand: its usage and options, the engine command it runs, and a
/// common options it takes.
pub fn help(sub: &Subcommand) -> String {
    let mut text = format!("glyphcraft-cli {}: {}\n\nUSAGE:\n{}", sub.name, sub.summary, args::help(sub.usage, sub.options));
    let commands: Vec<String> = commands::ENGINE_COMMANDS
        .iter()
        .filter(|(id, _)| *id == sub.name || id.strip_prefix(sub.name).is_some_and(|rest| rest.starts_with(' ')))
        .map(|(id, command)| if *id == sub.name { (*command).to_string() } else { format!("{command} ({id})") })
        .collect();
    if !commands.is_empty() {
        text.push_str(&format!("\n\nENGINE COMMANDS: {}", commands.join(", ")));
    }
    if let Some((_, lines)) = examples::EXAMPLES.iter().find(|(name, _)| *name == sub.name) {
        text.push_str("\n\nEXAMPLES:");
        for line in *lines {
            // Quoted as a shell takes it, where the argument is JSON.
            let shown: Vec<String> = line.split(' ').map(|a| if a.starts_with('{') { format!("'{a}'") } else { a.to_string() }).collect();
            text.push_str(&format!("\n  glyphcraft-cli {}", shown.join(" ")));
        }
    }
    text.push_str("\n\n");
    text.push_str(&common_options(sub.name));
    text
}

/// What a stub does: the usage for `--help`, a usage error without arguments, and exit status 4
/// otherwise.
pub fn not_built(sub: &Subcommand, args: &[String]) -> Outcome {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return out(&help(sub));
    }
    let Some(first) = args.first() else { return Err(usage(help(sub))) };
    let what = match sub.actions.iter().find(|a| **a == first.as_str()) {
        Some(action) => format!("{} {action}", sub.name),
        None if !sub.actions.is_empty() => return Err(usage(format!("unknown {} action `{first}` (actions: {})", sub.name, sub.actions.join(", ")))),
        None => sub.name.to_string(),
    };
    Err(Failure::Failed(format!("{what} is not built yet")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every subcommand of the inventory has a file here, so help and completion list them all.
    #[test]
    fn every_inventory_subcommand_is_registered() {
        let text = include_str!("../../../../spec/inventory/20-cli.toml");
        for block in text.split("\n[[cli]]").skip(1) {
            let Some(id) = block.lines().find_map(|l| l.strip_prefix("id = \"").and_then(|r| r.strip_suffix('"'))) else { continue };
            let mut words = id.split(' ');
            let name = words.next().unwrap_or_default();
            if name == "help" {
                continue;
            }
            let sub = find(name).unwrap_or_else(|| panic!("`{name}` has no subcommand file"));
            if let Some(action) = words.next() {
                assert!(sub.actions.contains(&action), "`{id}` is not among the actions of `{name}`");
            }
            assert!(help(sub).contains(&format!("glyphcraft-cli {name}")), "{name}");
        }
    }

    #[test]
    fn a_subcommand_may_be_named_by_a_unique_prefix() {
        assert_eq!(full_name("conv", &[]).unwrap(), Some("convert"));
        assert_eq!(full_name("transform", &[]).unwrap(), Some("transform"));
        assert_eq!(full_name("he", &["help"]).unwrap(), Some("help"));
        assert_eq!(full_name("nosuch", &[]).unwrap(), None);
        assert_eq!(lookup("orac").unwrap().map(|s| s.name), Some("oracle"));
        let e = full_name("co", &[]).unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(e.message().contains("compile") && e.message().contains("convert"), "{e:?}");
    }

    #[test]
    fn stubs_refuse_with_exit_status_4() {
        let e = not_built(find("optimize").unwrap(), &["in.ttf".to_string()]).unwrap_err();
        assert_eq!(e.exit_code(), 4);
        assert!(e.message().contains("not built"));
        let e = (find("collection").unwrap().run)(&["bogus".to_string()]).unwrap_err();
        assert_eq!(e.exit_code(), 2, "an unknown action is a usage error");
    }
}

#[cfg(test)]
mod example_tests {
    use super::*;

    /// Every subcommand has two or three examples, each naming itself first and using only options
    /// its help describes.
    #[test]
    fn every_example_uses_options_of_its_subcommand() {
        for sub in ALL {
            let lines = examples::EXAMPLES.iter().find(|(name, _)| *name == sub.name).map(|(_, lines)| *lines).unwrap_or_default();
            assert!((2..=3).contains(&lines.len()), "{}: {} examples", sub.name, lines.len());
            let text = help(sub);
            let reference = text.split("\n\nEXAMPLES:").next().unwrap_or_default();
            // A switch is listed as `--[no-]name`.
            let negated: String = reference.split("--[no-]").skip(1).map(|rest| format!(" --{rest} --no-{rest}")).collect();
            let reference = format!("{reference}{negated}");
            for line in lines {
                let mut words = line.split(' ');
                assert_eq!(words.next(), Some(sub.name), "{line}");
                for word in words.filter(|w| w.starts_with('-')) {
                    let option = word.split('=').next().unwrap_or_default();
                    let common = args::GLOBAL.iter().any(|spec| option.strip_prefix("--") == Some(spec.name));
                    let spelled = reference.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).any(|w| w == option);
                    assert!(common || spelled, "{line}: {option} is not an option of {}", sub.name);
                }
                // An option list given as data parses the line as a whole.
                if !sub.options.is_empty() && sub.actions.is_empty() && !OWN_PARSERS.contains(&sub.name) && sub.name != "bench" {
                    let rest: Vec<String> = line.split(' ').skip(1).map(str::to_string).collect();
                    assert!(args::parse(sub.options, &rest).is_ok(), "{line}");
                }
            }
        }
    }
}
