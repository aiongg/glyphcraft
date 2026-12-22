//! Which of the shared behaviours (`cli.global.*` rows) each subcommand gives. The behaviours the
//! common options bring apply to every subcommand but the ones listed here; the rest follow from
//! the subcommand's own options. `commands --cli --json` prints the table, and
//! `cargo xtask cli-options` writes it to `docs/cli-options.md`.

use serde_json::{Map, Value, json};

/// Every behaviour, as the table's columns name it.
pub const COLUMNS: &[&str] = &[
    "dry-run",
    "no-clobber",
    "in-place",
    "output-dir",
    "stdin",
    "stdout",
    "face",
    "jobs",
    "json",
    "options",
    "save-options",
    "trace",
    "layer",
    "write-layer",
];

/// Subcommands whose work runs outside this process or lasts as long as a client wants, so a dry
/// run or a refusal to overwrite cannot cover it.
const OUTSIDE: &[&str] = &["mcp", "oracle", "bench"];

/// Subcommands that take a font, or a source (a UFOZ, a .glyphs file, a native file), from standard
/// input as `-`.
const STDIN: &[&str] = &[
    "info",
    "tables",
    "dump",
    "subset",
    "instance",
    "transform",
    "optimize",
    "woff",
    "outlines",
    "dehint",
    "proof",
    "variations",
    "convert",
    "compile",
    "metrics",
    "merge",
    "diff",
    "glyphs",
    "autohint",
    "stems",
    "check",
    "features",
    "collection",
];

/// Subcommands that write one font to standard output with `-o -`.
const STDOUT: &[&str] = &[
    "compile",
    "subset",
    "instance",
    "merge",
    "transform",
    "optimize",
    "woff",
    "outlines",
    "dehint",
    "convert",
    "features",
    "tables",
    "glyphs",
    "collection",
    "sources",
];

/// Subcommands whose own code writes text to standard output for `-o -`.
const OWN_STDOUT: &[&str] = &["dump", "stems"];

/// Subcommands that work on several inputs at once.
const JOBS: &[&str] =
    &["compile", "transform", "info", "tables", "subset", "optimize", "woff", "outlines", "autohint", "stems", "dehint", "check", "metrics"];

/// Subcommands that open a UFO as a document, so `--layer` can choose its glyph layer.
const LAYER: &[&str] = &["compile", "convert", "autohint", "stems", "run", "outlines"];

/// Subcommands that write a changed UFO, so `--write-layer` can choose the layer that gets the
/// changes. `stems` only writes reports.
const WRITE_LAYER: &[&str] = &["autohint", "check", "run"];

/// Subcommands without an option table to fill from a file.
const NO_OPTIONS_FILE: &[&str] = &["mcp", "control", "oracle", "run", "commands", "completion"];

/// Whether the subcommand `name`, which accepts the long options `own`, gives `behaviour`.
pub fn gives(name: &str, own: &[String], behaviour: &str) -> bool {
    let has = |option: &str| own.iter().any(|o| o == option);
    match behaviour {
        "dry-run" | "no-clobber" => !OUTSIDE.contains(&name),
        "stdin" => STDIN.contains(&name),
        "stdout" => STDOUT.contains(&name) || OWN_STDOUT.contains(&name),
        "jobs" => JOBS.contains(&name),
        "options" | "save-options" => !NO_OPTIONS_FILE.contains(&name),
        "trace" => true,
        "layer" => LAYER.contains(&name),
        "write-layer" => WRITE_LAYER.contains(&name),
        option => has(option),
    }
}

/// The places among the positional arguments of `name` that hold input files: the action of a
/// subcommand with actions, output names, glyph names and `NAME=VALUE` items are left out. Empty
/// for a subcommand whose arguments are not files. `tables`, `variations` and `features` read their
/// arguments without the action, which is `action`; the others keep it as the first positional one.
pub fn inputs(name: &str, action: Option<&str>, positional: &[String]) -> Vec<usize> {
    let first = positional.first().map(String::as_str).unwrap_or_default();
    let all = 0..positional.len();
    match name {
        "info" | "dump" | "optimize" | "woff" | "outlines" | "autohint" | "stems" | "dehint" | "metrics" | "transform" | "merge" | "diff"
        | "proof" | "check" => all.collect(),
        "subset" | "instance" | "convert" => all.take(1).collect(),
        "tables" if action == Some("list") => all.collect(),
        "variations" if action == Some("model") => Vec::new(),
        "tables" | "variations" => all.take(1).collect(),
        "collection" if matches!(first, "list" | "pack" | "unpack") => all.skip(1).collect(),
        "collection" => all.collect(),
        "sources" => all.skip(1).collect(),
        "features" if matches!(action, Some("compile" | "convert")) => all.collect(),
        "features" => all.take(1).collect(),
        _ => Vec::new(),
    }
}

/// Whether `-` among the inputs of `name` is replaced by standard input before it runs.
pub fn reads_stdin(name: &str) -> bool {
    STDIN.contains(&name)
}

/// Whether `-o -` of `name` is replaced by a place whose content goes to standard output.
pub fn writes_stdout(name: &str) -> bool {
    STDOUT.contains(&name)
}

/// The common options `name` refuses: it does not give what they ask for.
pub fn refuses(name: &str, option: &str) -> bool {
    match option {
        "dry-run" | "no-clobber" | "options" | "save-options" | "layer" | "write-layer" => !gives(name, &[], option),
        _ => false,
    }
}

/// The row of `name` as JSON: each column with whether the subcommand gives it.
pub fn row(name: &str, own: &[String]) -> Value {
    let cells: Map<String, Value> = COLUMNS.iter().map(|c| ((*c).to_string(), json!(gives(name, own, c)))).collect();
    Value::Object(cells)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inputs_are_found_with_and_without_the_action() {
        let at = |name, action, line: &[&str]| inputs(name, action, &line.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert_eq!(at("tables", Some("list"), &["a.ttf", "b.ttf"]), [0, 1]);
        assert_eq!(at("tables", Some("extract"), &["a.ttf", "cmap"]), [0]);
        assert_eq!(at("variations", Some("map"), &["a.ttf", "wght=400"]), [0]);
        assert_eq!(at("features", Some("freeze"), &["a.ttf", "out.ttf"]), [0]);
        assert_eq!(at("features", Some("convert"), &["a.vtp", "b.vtp"]), [0, 1]);
        assert_eq!(at("collection", Some("pack"), &["pack", "a.ttf", "b.ttf"]), [1, 2]);
        assert_eq!(at("sources", Some("diff"), &["diff", "a.ufo", "b.ufo"]), [1, 2]);
    }

    #[test]
    fn the_lists_name_subcommands() {
        for name in [OUTSIDE, STDIN, STDOUT, OWN_STDOUT, JOBS, LAYER, WRITE_LAYER, NO_OPTIONS_FILE].concat() {
            assert!(crate::sub::find(name).is_some(), "{name}");
        }
        assert!(refuses("bench", "dry-run") && !refuses("compile", "dry-run"));
        assert!(refuses("merge", "layer") && !refuses("compile", "layer"));
    }
}
