//! `glyphcraft-cli extensions`: `list`, `install`, `update` and `remove` over the engine's
//! Extension Manager commands (`pluginManager.list`, `pluginManager.install`,
//! `pluginManager.reloadIndexes`, `pluginManager.remove`).
//!
//! `glyphcraft_engine::extension_sync` runs the reading, the downloads and the installs; this host
//! gives it the fetch (`glyphcraft-net`, size-capped, credentials only in a header). The engine
//! checks every entry file against the size and SHA-256 its index gives before writing anything.
//! Installed modules live in the `Modules` folder of the settings folder and macros in `Macros`,
//! as the desktop app's do.

use std::path::Path;

use glyphcraft_engine::Session;
use glyphcraft_engine::extension_sync::{self, Fetch, SyncOptions};
use glyphcraft_engine::extensions;
use serde_json::{Value, json};

use crate::args::{self, OptSpec};
use crate::io::{self, Failure, Outcome, out, usage};
use crate::user_settings;

use super::Subcommand;
use super::collection::refuse_options;

pub const SUBCOMMAND: Subcommand = Subcommand {
    name: "extensions",
    summary: "List, install, update and remove extension modules and macros from the extension indexes",
    usage: USAGE,
    options: OPTIONS,
    actions: &["list", "install", "update", "remove"],
    run,
};

const USAGE: &str = "\
  glyphcraft-cli extensions list|install|update|remove [ARGS] [options]
  glyphcraft-cli extensions list [QUERY] [--state all|installed|notInstalled] [--type filter|reporter|check|script|format|macro] [--index LINE]...
      What the indexes offer and what is installed, one line each.
  glyphcraft-cli extensions install ID[@VERSION]... [--index LINE]...
      Download each entry's file, check it against the size and SHA-256 its index gives, and install it.
  glyphcraft-cli extensions update [ID...] [--index LINE]...
      Install the version an index lists for each installed module or macro that differs (without ID all of them,
      except macros you wrote or edited: name those to replace them).
  glyphcraft-cli extensions remove ID...
      Move an installed module or macro out of its folder.
";

/// The options, as data.
const OPTIONS: &[OptSpec] = &[
    OptSpec::list(
        "index",
        "LINE",
        "",
        "an index: a full path, a file:// URL or an https:// URL (user:password@ allowed); repeatable, a line starting \"manual \" is read as the setting does; default: the addons.alternatePluginRepos setting",
    )
    .repeat(),
    OptSpec::value("settings-dir", "DIR", "", "the settings folder whose settings and Modules folder apply (default: the app's)"),
    OptSpec::value("state", "all|installed|notInstalled", "all", "list: which entries"),
    OptSpec::value("type", "KIND", "", "list: only filters, reporters, checks, scripts, formats or macros"),
    OptSpec::switch("json", false, "print each result as a JSON line"),
];

/// The options `list` reads: all of them.
const LIST: &[&str] = &["index", "settings-dir", "state", "type", "json"];
/// The options `install` and `update` read.
const INSTALL: &[&str] = &["index", "settings-dir", "json"];
const REMOVE: &[&str] = &["settings-dir", "json"];

/// `value`'s member `key`, or null.
fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).unwrap_or(&Value::Null)
}

/// Sets member `key` of the object `value`.
fn put(value: &mut Value, key: &str, member: Value) {
    if let Some(o) = value.as_object_mut() {
        o.insert(key.to_string(), member);
    }
}

fn run(raw: &[String]) -> Outcome {
    run_with(raw, &|url, max| glyphcraft_net::fetch(url, max, "en"))
}

fn run_with(raw: &[String], fetch: &Fetch) -> Outcome {
    let parsed = args::parse(OPTIONS, raw)?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let Some((action, ids)) = parsed.positional.split_first() else { return Err(usage(super::help(&SUBCOMMAND))) };
    match action.as_str() {
        "list" if ids.len() > 1 => return Err(usage("extensions list takes at most one QUERY")),
        "install" | "remove" if ids.is_empty() => return Err(usage(format!("extensions {action} needs at least one ID"))),
        "list" | "install" | "update" | "remove" => {}
        other => return Err(usage(format!("unknown extensions action `{other}` (actions: list, install, update, remove)"))),
    }
    let read = match action.as_str() {
        "list" => LIST,
        "remove" => REMOVE,
        _ => INSTALL,
    };
    refuse_options(&parsed, OPTIONS, read, &format!("extensions {action}"))?;
    let json = parsed.switch("json");
    let mut session = Session::new();
    let folder = user_settings::open(&mut session, parsed.value("settings-dir").filter(|d| !d.is_empty()));
    let dir = folder.place().dir().map(Path::to_path_buf);
    for problem in extensions::open_folders(session.extensions_mut(), dir.as_deref(), false) {
        io::warn(&format!("extensions: {problem}"));
    }
    for problem in extensions::poll_folders(session.extensions_mut()) {
        io::warn(&format!("extensions: {problem}"));
    }
    if action == "remove" {
        return remove(&mut session, ids, json);
    }
    let report = reload(&mut session, parsed.list("index"), fetch)?;
    match action.as_str() {
        "list" => list(&mut session, ids.first().map(String::as_str), &parsed, json),
        "install" => install(&mut session, fetch, ids, json),
        _ => update(&mut session, fetch, &report, ids, json),
    }
}

/// Reads the indexes (the `--index` lines, else the user's setting), downloading the HTTPS ones; the engine's report.
/// An index that cannot be read is a warning: the others still load.
fn reload(session: &mut Session, lines: &[String], fetch: &Fetch) -> Result<Value, Failure> {
    // Updates are installed by `update` itself, on request only.
    let options = SyncOptions { indexes: (!lines.is_empty()).then_some(lines), offer_only: true };
    let report = extension_sync::sync(session, options, fetch).map_err(|e| Failure::Failed(e.to_string()))?;
    for index in field(&report, "indexes").as_array().map(Vec::as_slice).unwrap_or_default() {
        if let Some(error) = field(index, "error").as_str() {
            io::warn(&format!("{}: {error}", field(index, "source").as_str().unwrap_or_default()));
        }
    }
    Ok(report)
}

fn list(session: &mut Session, query: Option<&str>, parsed: &args::Parsed, json: bool) -> Outcome {
    let mut params = json!({"state": parsed.value("state").unwrap_or("all")});
    if let Some(kind) = parsed.value("type").filter(|v| !v.is_empty()) {
        put(&mut params, "type", json!(kind));
    }
    if let Some(q) = query {
        put(&mut params, "query", json!(q));
    }
    let result = io::execute(session, "pluginManager.list", &params)?;
    if json {
        return io::out_json_line(&result);
    }
    for e in field(&result, "entries").as_array().map(Vec::as_slice).unwrap_or_default() {
        let text = |key: &str| field(e, key).as_str().unwrap_or_default();
        let state = match (field(e, "installed").as_bool().unwrap_or(false), field(e, "update").as_bool().unwrap_or(false)) {
            (false, _) => "not installed".to_string(),
            (true, true) if field(e, "edited") == &json!(true) => format!("installed, your own or edited (version {} available)", text("version")),
            (true, true) => format!("installed {} (update to {} available)", text("installedVersion"), text("version")),
            (true, false) if field(e, "enabled") == &json!(false) => "installed, off".to_string(),
            (true, false) => "installed".to_string(),
        };
        out(&format!("{}\t{}\t{}\t{}\t{}", text("id"), text("kind"), text("version"), state, text("title")))?;
    }
    Ok(())
}

fn install(session: &mut Session, fetch: &Fetch, ids: &[String], json: bool) -> Outcome {
    let results: Vec<Result<Value, Failure>> = ids
        .iter()
        .map(|spec| {
            let (id, version) = spec.split_once('@').map_or((spec.as_str(), None), |(id, v)| (id, Some(v)));
            install_entry(session, fetch, id, version)
        })
        .collect();
    finish(ids, &results, json, "installed")
}

fn update(session: &mut Session, fetch: &Fetch, report: &Value, ids: &[String], json: bool) -> Outcome {
    let offered = field(report, "updates").as_array().map(Vec::as_slice).unwrap_or_default();
    let (edited, plain): (Vec<&Value>, Vec<&Value>) = offered.iter().partition(|u| field(u, "edited") == &json!(true));
    let wanted: Vec<String> = if ids.is_empty() {
        for id in edited.iter().filter_map(|u| field(u, "id").as_str()) {
            io::note(&format!("{id}: not updated, because the macro is your own or was edited; name it to replace it"));
        }
        plain.iter().filter_map(|u| field(u, "id").as_str().map(str::to_string)).collect()
    } else {
        ids.to_vec()
    };
    let results: Vec<Result<Value, Failure>> = wanted
        .iter()
        .map(|id| match offered.iter().find(|u| field(u, "id").as_str() == Some(id)) {
            Some(u) => install_entry(session, fetch, id, field(u, "version").as_str()),
            None if session.extensions().registry.get(id).is_some() || session.extensions().find_macro(id).is_some() => {
                Ok(json!({"id": id, "upToDate": true}))
            }
            None => Err(Failure::Input(format!("no module or macro {id:?} is installed"))),
        })
        .collect();
    if offered.is_empty() && wanted.is_empty() {
        io::detail("every installed extension is up to date");
    }
    finish(&wanted, &results, json, "updated")
}

/// Prints each result and the exit status of the batch.
fn finish(names: &[String], results: &[Result<Value, Failure>], json: bool, verb: &str) -> Outcome {
    for (name, result) in names.iter().zip(results) {
        match result {
            Ok(r) if json => io::with_input(name, || io::out_json_line(r))?,
            Ok(r) if field(r, "upToDate") == &json!(true) => out(&format!("{name}: up to date"))?,
            Ok(r) => out(&format!("{verb} {} {}", field(r, "id").as_str().unwrap_or(name), field(r, "version").as_str().unwrap_or_default()))?,
            Err(e) => io::error(&format!("{name}: {}", e.message())),
        }
    }
    io::outcome_of(names, results)
}

/// Installs the entry `id` (in `version`, else the first listed), downloading its file when it is on the network. A
/// module that was off stays off.
fn install_entry(session: &mut Session, fetch: &Fetch, id: &str, version: Option<&str>) -> Result<Value, Failure> {
    if extension_sync::find_entry(session.extensions(), id, version).is_none() {
        return Err(Failure::Input(match version {
            Some(v) => format!("no extension index offers {id:?} version {v:?}"),
            None => format!("no extension index offers {id:?}"),
        }));
    }
    extension_sync::install(session, id, version, fetch).map_err(|e| Failure::Failed(e.to_string()))
}

fn remove(session: &mut Session, ids: &[String], json: bool) -> Outcome {
    let results: Vec<Result<Value, Failure>> = ids.iter().map(|id| io::execute(session, "pluginManager.remove", &json!({"id": id}))).collect();
    for (id, result) in ids.iter().zip(&results) {
        match result {
            Ok(r) if json => io::with_input(id, || io::out_json_line(r))?,
            Ok(r) => out(&format!("removed {id}{}", field(r, "movedTo").as_str().map(|p| format!(" (moved to {p})")).unwrap_or_default()))?,
            Err(e) => io::error(&format!("{id}: {}", e.message())),
        }
    }
    io::outcome_of(ids, &results)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::cell::RefCell;
    use std::path::PathBuf;

    use glyphcraft_plugins::{fixtures, sha256};

    use glyphcraft_engine::extension_index::MAX_INDEX_BYTES;

    use super::*;

    const ID: &str = "org.test.square";

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_string()).collect()
    }

    fn module(version: &str) -> Vec<u8> {
        let manifest = format!(r#"{{"id":"{ID}","name":"Square","version":"{version}","kind":"filter"}}"#);
        fixtures::returning(&manifest, r#"{"shapes":[]}"#)
    }

    fn entry(version: &str, url: &str, bytes: &[u8]) -> Value {
        json!({
            "id": ID, "kind": "filter", "version": version, "titles": {"en": "Square"}, "descriptions": {"en": "Squares."},
            "vendor": "Tests", "url": url, "sha256": sha256::hex(bytes), "size": bytes.len(),
        })
    }

    fn write_index(path: &Path, entries: Vec<Value>) {
        let text = json!({"format": "glyphcraft.extensions", "version": 1, "entries": entries});
        std::fs::write(path, serde_json::to_vec(&text).unwrap()).unwrap();
    }

    /// A fresh folder with a settings folder and a shelf for index files.
    fn folders(tag: &str) -> (PathBuf, PathBuf) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let base = glyphcraft_testkit::temp_dir(tag).join(format!("run-{nanos}"));
        let (settings, shelf) = (base.join("settings"), base.join("shelf"));
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::create_dir_all(&shelf).unwrap();
        (settings, shelf)
    }

    fn installed_files(settings: &Path) -> usize {
        std::fs::read_dir(settings.join("Modules")).map_or(0, |d| d.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".wasm")).count())
    }

    fn no_network(url: &str, _: usize) -> Result<Vec<u8>, String> {
        Err(format!("{url}: no network in this test"))
    }

    #[test]
    fn a_local_index_installs_lists_and_removes() {
        let (settings, shelf) = folders("ext-cli-local");
        let bytes = module("1");
        std::fs::write(shelf.join("square.wasm"), &bytes).unwrap();
        let index = shelf.join("index.json");
        write_index(&index, vec![entry("1", "square.wasm", &bytes)]);
        let (dir, idx) = (settings.display().to_string(), index.display().to_string());
        let common = |first: &[&str]| s(&[first, &["--index", &idx, "--settings-dir", &dir, "-q"]].concat());

        run_with(&common(&["install", ID]), &no_network).unwrap();
        assert_eq!(installed_files(&settings), 1);
        run_with(&common(&["list", "--state", "installed"]), &no_network).unwrap();
        run_with(&s(&["remove", ID, "--settings-dir", &dir, "-q"]), &no_network).unwrap();
        assert_eq!(installed_files(&settings), 0);
        assert_eq!(run_with(&s(&["remove", ID, "--settings-dir", &dir, "-q"]), &no_network).unwrap_err().exit_code(), 4);
    }

    #[test]
    fn an_https_index_and_its_entry_file_come_through_the_fetch_within_the_caps() {
        let (settings, _) = folders("ext-cli-https");
        let bytes = module("1");
        let index =
            serde_json::to_vec(&json!({"format": "glyphcraft.extensions", "version": 1, "entries": [entry("1", "files/square.wasm", &bytes)]}))
                .unwrap();
        let asked: RefCell<Vec<(String, usize)>> = RefCell::default();
        let served = bytes.clone();
        let fetch = |url: &str, max: usize| {
            asked.borrow_mut().push((url.to_string(), max));
            match url {
                "https://u:p@example.test/ext/index.json" => Ok(index.clone()),
                "https://u:p@example.test/ext/files/square.wasm" => Ok(served.clone()),
                other => Err(format!("{other}: not found")),
            }
        };
        let dir = settings.display().to_string();
        run_with(&s(&["install", ID, "--index", "https://u:p@example.test/ext/index.json", "--settings-dir", &dir, "-q"]), &fetch).unwrap();
        assert_eq!(installed_files(&settings), 1);
        let asked = asked.borrow();
        assert_eq!(asked[0], ("https://u:p@example.test/ext/index.json".to_string(), MAX_INDEX_BYTES));
        assert_eq!(asked[1].1, bytes.len(), "the entry file is capped at the size its index states");
    }

    #[test]
    fn a_file_that_does_not_match_its_entry_is_refused_and_nothing_is_written() {
        let (settings, _) = folders("ext-cli-sha");
        let bytes = module("1");
        let mut tampered = bytes.clone();
        if let Some(last) = tampered.last_mut() {
            *last ^= 0xff;
        }
        let index =
            serde_json::to_vec(&json!({"format": "glyphcraft.extensions", "version": 1, "entries": [entry("1", "square.wasm", &bytes)]})).unwrap();
        let fetch = |url: &str, _: usize| if url.ends_with("index.json") { Ok(index.clone()) } else { Ok(tampered.clone()) };
        let dir = settings.display().to_string();
        let e = run_with(&s(&["install", ID, "--index", "https://example.test/index.json", "--settings-dir", &dir, "-q"]), &fetch).unwrap_err();
        assert_eq!(e.exit_code(), 4);
        assert_eq!(installed_files(&settings), 0);
        // A download over the cap fails in the fetch; the same.
        let big = |url: &str, _: usize| if url.ends_with("index.json") { Ok(index.clone()) } else { Err("larger than 10 bytes".to_string()) };
        assert!(run_with(&s(&["install", ID, "--index", "https://example.test/index.json", "--settings-dir", &dir, "-q"]), &big).is_err());
        assert_eq!(installed_files(&settings), 0);
    }

    #[test]
    fn update_installs_the_listed_version_and_leaves_current_modules_alone() {
        let (settings, shelf) = folders("ext-cli-update");
        let (one, two) = (module("1"), module("2"));
        std::fs::write(shelf.join("one.wasm"), &one).unwrap();
        std::fs::write(shelf.join("two.wasm"), &two).unwrap();
        let index = shelf.join("index.json");
        let (dir, idx) = (settings.display().to_string(), index.display().to_string());
        let args = |first: &[&str]| s(&[first, &["--index", &idx, "--settings-dir", &dir, "-q"]].concat());

        write_index(&index, vec![entry("1", "one.wasm", &one)]);
        run_with(&args(&["install", ID]), &no_network).unwrap();
        run_with(&args(&["update"]), &no_network).unwrap();
        write_index(&index, vec![entry("2", "two.wasm", &two)]);
        run_with(&args(&["update", ID]), &no_network).unwrap();

        let mut session = Session::new();
        let _folder = user_settings::open(&mut session, Some(&dir));
        extensions::open_folders(session.extensions_mut(), Some(&settings), false);
        extensions::poll_folders(session.extensions_mut());
        assert_eq!(session.extensions().registry.get(ID).map(|m| m.plugin.manifest().version.clone()).as_deref(), Some("2"));
        assert_eq!(run_with(&args(&["update", "org.test.none"]), &no_network).unwrap_err().exit_code(), 3);
    }

    #[test]
    fn update_takes_macros_and_replaces_an_edited_one_only_by_name() {
        let (settings, shelf) = folders("ext-cli-macros");
        let text = |title: &str| {
            serde_json::to_vec(&json!({"format": "glyphcraft.macro", "version": 1, "title": title, "description": "", "steps": []})).unwrap()
        };
        let index = shelf.join("index.json");
        let offer = |version: &str, title: &str| {
            let bytes = text(title);
            std::fs::write(shelf.join("tighten.fcmacro"), &bytes).unwrap();
            let mut e = entry(version, "tighten.fcmacro", &bytes);
            e["id"] = json!("tighten");
            e["kind"] = json!("macro");
            write_index(&index, vec![e]);
        };
        let (dir, idx) = (settings.display().to_string(), index.display().to_string());
        let args = |first: &[&str]| s(&[first, &["--index", &idx, "--settings-dir", &dir, "-q"]].concat());
        let file = settings.join("Macros").join("tighten.fcmacro");

        offer("1", "One");
        run_with(&args(&["install", "tighten"]), &no_network).unwrap();
        offer("2", "Two");
        run_with(&args(&["update"]), &no_network).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), text("Two"));

        std::fs::write(&file, text("Mine")).unwrap();
        run_with(&args(&["update"]), &no_network).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), text("Mine"));
        run_with(&args(&["update", "tighten"]), &no_network).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), text("Two"));
    }

    #[test]
    fn every_index_line_is_read_and_options_of_other_actions_are_refused() {
        let parsed = args::parse(OPTIONS, &s(&["list", "--index", "/a.json", "--index", "/b.json"])).unwrap();
        assert_eq!(parsed.list("index"), ["/a.json", "/b.json"]);
        assert_eq!(run_with(&s(&["remove", ID, "--index", "/a.json"]), &no_network).unwrap_err().exit_code(), 2);
        assert_eq!(run_with(&s(&["install", ID, "--state", "installed"]), &no_network).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn bad_lines_are_usage_errors() {
        assert_eq!(run_with(&s(&["squash"]), &no_network).unwrap_err().exit_code(), 2);
        assert_eq!(run_with(&s(&["install"]), &no_network).unwrap_err().exit_code(), 2);
        assert_eq!(run_with(&s(&["list", "a", "b"]), &no_network).unwrap_err().exit_code(), 2);
    }
}
