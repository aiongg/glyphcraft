//! Extension indexes: the user's list in settings, reading local and fetched HTTPS indexes,
//! the first index winning, installing an entry after its checksum, updates, and a whole run over a pretend network.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::extension_sync::{self, SyncOptions};
use glyphcraft_engine::extensions;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_plugins::{fixtures, sha256};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

const ID: &str = "org.test.square";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn err(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} should fail, gave {v}"),
        Err(e) => e.to_string(),
    }
}

/// A filter module `id` in version `version` that returns an empty layer.
fn module(id: &str, version: &str) -> Vec<u8> {
    let manifest = format!(r#"{{"id":"{id}","name":"Square","version":"{version}","kind":"filter"}}"#);
    fixtures::returning(&manifest, r#"{"shapes":[]}"#)
}

/// An index entry for `bytes`, stored at `url`; `sha` replaces the true checksum.
fn entry(id: &str, version: &str, url: &str, bytes: &[u8], sha: Option<&str>) -> Value {
    json!({
        "id": id, "kind": "filter", "version": version,
        "titles": {"en": format!("Square {version}")}, "descriptions": {"en": "Squares every glyph."},
        "vendor": "Test Foundry", "url": url, "sha256": sha.map_or_else(|| sha256::hex(bytes), str::to_string), "size": bytes.len(),
        "homepage": "https://example.com/square",
    })
}

fn write_index(path: &Path, entries: Vec<Value>) {
    let text = json!({"format": "glyphcraft.extensions", "version": 1, "entries": entries});
    std::fs::write(path, serde_json::to_vec_pretty(&text).unwrap()).unwrap();
}

/// A session with a document and the extension folders in a fresh data folder, and a shelf
/// folder for index files.
fn setup(tag: &str) -> (Session, PathBuf, PathBuf) {
    let data = temp_dir(tag).join(format!("data-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let shelf = data.join("shelf");
    std::fs::create_dir_all(&shelf).unwrap();
    let mut s = Session::with_document();
    assert!(extensions::open_folders(s.extensions_mut(), Some(&data), false).is_empty());
    (s, data, shelf)
}

fn set_indexes(s: &mut Session, lines: &[String]) {
    run(s, "settings.set", json!({"id": "addons.alternatePluginRepos", "value": lines.join("\n")}));
}

fn installed_version(s: &Session) -> Option<String> {
    s.extensions().registry.get(ID).map(|m| m.plugin.manifest().version.clone())
}

#[test]
fn plugin_manager_reload_indexes_reads_the_list_and_the_first_index_wins() {
    let (mut s, data, shelf) = setup("indexes-merge");
    let (one, two) = (module(ID, "1"), module(ID, "2"));
    std::fs::write(shelf.join("one.wasm"), &one).unwrap();
    let first = shelf.join("first.json");
    let second = shelf.join("second.json");
    write_index(&first, vec![entry(ID, "1", "one.wasm", &one, None)]);
    write_index(&second, vec![entry(ID, "2", "two.wasm", &two, None), entry("org.test.other", "1", "other.wasm", &one, None)]);
    set_indexes(
        &mut s,
        &[
            first.display().to_string(),
            format!("manual {}", second.display()),
            "relative/index.json".into(),
            "https://u:secret@example.com/i.json".into(),
        ],
    );

    let out = run(&mut s, "pluginManager.reloadIndexes", json!({}));
    let indexes = out["indexes"].as_array().unwrap();
    assert_eq!(indexes.len(), 4);
    assert_eq!((indexes[0]["entries"].as_u64(), indexes[1]["automaticUpdates"].as_bool()), (Some(1), Some(false)));
    assert!(indexes[2]["error"].as_str().unwrap().contains("full path"), "{out}");
    assert!(indexes[3]["error"].as_str().unwrap().contains("not fetched"), "{out}");
    assert_eq!(indexes[3]["source"], "https://example.com/i.json", "credentials never reach a result");
    assert_eq!(s.extensions().indexes.len(), 2, "unreadable indexes are left out");

    let listed = run(&mut s, "pluginManager.list", json!({}));
    let rows = listed["entries"].as_array().unwrap();
    let square: Vec<&Value> = rows.iter().filter(|r| r["id"] == ID).collect();
    assert_eq!(square.len(), 1, "an id is listed once");
    assert_eq!(square[0]["version"], "1", "the first index wins");
    assert!(rows.iter().any(|r| r["id"] == "org.test.other"));

    // The first index's file is installed after its checksum is checked.
    let installed = run(&mut s, "pluginManager.install", json!({"id": ID}));
    assert_eq!(installed["version"], "1");
    assert!(data.join("Modules").join("one.wasm").exists());
}

#[test]
fn plugin_manager_install_refuses_an_index_file_over_the_limit_unread() {
    let (mut s, _data, shelf) = setup("indexes-oversized");
    // A sparse file: over the limit on disk without writing its bytes.
    let index = shelf.join("huge.json");
    std::fs::File::create(&index).unwrap().set_len(u64::try_from(glyphcraft_engine::extension_index::MAX_INDEX_BYTES).unwrap() + 1).unwrap();
    let e = err(&mut s, "pluginManager.install", json!({"id": ID, "index": index.display().to_string()}));
    assert!(e.contains("larger than"), "{e}");
}

#[test]
fn plugin_manager_install_with_a_wrong_checksum_writes_nothing() {
    let (mut s, data, shelf) = setup("indexes-checksum");
    let bytes = module(ID, "1");
    std::fs::write(shelf.join("square.wasm"), &bytes).unwrap();
    let index = shelf.join("index.json");
    write_index(&index, vec![entry(ID, "1", "square.wasm", &bytes, Some(&"0".repeat(64)))]);
    run(&mut s, "pluginManager.reloadIndexes", json!({"indexes": [index.display().to_string()]}));
    let e = err(&mut s, "pluginManager.install", json!({"id": ID}));
    assert!(e.contains("does not match"), "{e}");
    assert!(!data.join("Modules").join("square.wasm").exists());
    assert!(s.extensions().registry.is_empty());
}

#[test]
fn plugin_manager_reload_indexes_reads_a_fetched_https_index() {
    let (mut s, _data, _shelf) = setup("indexes-https");
    let bytes = module(ID, "4");
    let index = json!({"format": "glyphcraft.extensions", "version": 1, "entries": [entry(ID, "4", "files/square.wasm", &bytes, None)]});
    let fetched = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&index).unwrap());
    set_indexes(&mut s, &["https://user:pw@example.com/ext/index.json".into()]);
    let out = run(&mut s, "pluginManager.reloadIndexes", json!({"fetched": [fetched]}));
    assert_eq!(out["indexes"][0]["entries"], 1, "{out}");
    let listed = run(&mut s, "pluginManager.list", json!({"state": "notInstalled"}));
    assert_eq!(listed["entries"][0]["index"], "https://example.com/ext/index.json");
    // The entry's file is on the network: the desktop app downloads it.
    let e = err(&mut s, "pluginManager.install", json!({"id": ID}));
    assert!(e.contains("dataBase64"), "{e}");
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    assert_eq!(run(&mut s, "pluginManager.install", json!({"id": ID, "dataBase64": data}))["version"], "4");
    assert!(err(&mut s, "pluginManager.reloadIndexes", json!({"fetched": vec![Value::Null; 65]})).contains("at most"));
}

#[test]
fn plugin_manager_updates_are_offered_and_installed_when_automatic() {
    let (mut s, _data, shelf) = setup("indexes-updates");
    let (one, two) = (module(ID, "1"), module(ID, "2"));
    std::fs::write(shelf.join("square-1.wasm"), &one).unwrap();
    std::fs::write(shelf.join("square-2.wasm"), &two).unwrap();
    let index = shelf.join("index.json");
    write_index(&index, vec![entry(ID, "1", "square-1.wasm", &one, None)]);
    let line = index.display().to_string();
    set_indexes(&mut s, std::slice::from_ref(&line));
    run(&mut s, "pluginManager.reloadIndexes", json!({}));
    run(&mut s, "pluginManager.install", json!({"id": ID}));
    run(&mut s, "plugin.setEnabled", json!({"id": ID, "enabled": false}));
    assert_eq!(s.extensions().registry.get(ID).map(|m| m.enabled), Some(false));

    // The index now lists version 2. With manual updates it is offered only.
    write_index(&index, vec![entry(ID, "2", "square-2.wasm", &two, None)]);
    set_indexes(&mut s, &[format!("manual {line}")]);
    let out = run(&mut s, "pluginManager.reloadIndexes", json!({}));
    assert_eq!(out["updates"][0]["version"], "2", "{out}");
    assert_eq!((out["updates"][0]["automatic"].as_bool(), out["updates"][0]["installed"].as_bool()), (Some(false), Some(false)));
    assert_eq!(installed_version(&s).as_deref(), Some("1"));
    let listed = run(&mut s, "pluginManager.list", json!({"state": "installed"}));
    assert_eq!(listed["entries"][0]["update"], true);

    // With automatic updates the update installs, and the module stays off as the user left it.
    set_indexes(&mut s, &[line]);
    let out = run(&mut s, "pluginManager.reloadIndexes", json!({}));
    assert_eq!(out["updates"][0]["installed"], true, "{out}");
    assert_eq!(installed_version(&s).as_deref(), Some("2"));
    assert_eq!(s.extensions().registry.get(ID).map(|m| m.enabled), Some(false));
    let again = run(&mut s, "pluginManager.reloadIndexes", json!({}));
    assert!(again["updates"].as_array().unwrap().is_empty(), "nothing left to update");

    // In safe mode updates are offered but not installed.
    s.extensions_mut().safe_mode = true;
    write_index(&index, vec![entry(ID, "1", "square-1.wasm", &one, None)]);
    let out = run(&mut s, "pluginManager.reloadIndexes", json!({}));
    assert_eq!(out["updates"][0]["installed"], false);
    assert_eq!(installed_version(&s).as_deref(), Some("2"));
}

#[test]
fn plugin_set_enabled_turns_a_module_on_and_off() {
    let (mut s, data, _shelf) = setup("indexes-switch");
    let bytes = module(ID, "1");
    let path = data.join("square.wasm");
    std::fs::write(&path, &bytes).unwrap();
    run(&mut s, "plugin.installFromFile", json!({"path": path}));
    let off = run(&mut s, "plugin.setEnabled", json!({"id": ID, "enabled": false}));
    assert_eq!((off["enabled"].as_bool(), off["runs"].as_bool()), (Some(false), Some(false)));
    let switches = extensions::read_switches(&data.join("Modules")).unwrap();
    assert_eq!(switches.get("square.wasm"), Some(&false), "the switch is kept in the Modules folder");
    let on = run(&mut s, "plugin.setEnabled", json!({"id": ID, "enabled": true}));
    assert_eq!(on["runs"], true);
    assert!(err(&mut s, "plugin.setEnabled", json!({"id": "org.test.missing", "enabled": true})).contains("org.test.missing"));
    assert!(err(&mut s, "plugin.setEnabled", json!({"id": ID})).contains("enabled"));
}

const BASE: &str = "https://user:secret@example.com/ext";

/// A pretend network: files by their URL, and every request made with its limit.
#[derive(Default)]
struct Net {
    files: BTreeMap<String, Vec<u8>>,
    asked: RefCell<Vec<(String, usize)>>,
}

impl Net {
    fn put(&mut self, name: &str, bytes: Vec<u8>) {
        self.files.insert(format!("{BASE}/{name}"), bytes);
    }

    fn put_index(&mut self, entries: &[Value]) {
        self.put("index.json", serde_json::to_vec(&json!({"format": "glyphcraft.extensions", "version": 1, "entries": entries})).unwrap());
    }

    /// As a careless host's fetch: its error repeats the whole URL, and it does not enforce the limit.
    fn fetch(&self, url: &str, max: usize) -> Result<Vec<u8>, String> {
        self.asked.borrow_mut().push((url.to_string(), max));
        self.files.get(url).cloned().ok_or_else(|| format!("GET {url} failed for user:secret (password secret)"))
    }

    fn sync(&self, s: &mut Session) -> Value {
        extension_sync::sync(s, SyncOptions::default(), &|url, max| self.fetch(url, max)).unwrap()
    }
}

fn https_index(s: &mut Session) {
    set_indexes(s, &[format!("{BASE}/index.json")]);
}

fn macro_file(title: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"format": "glyphcraft.macro", "version": 1, "title": title, "description": "", "steps": []})).unwrap()
}

fn macro_entry(id: &str, version: &str, url: &str, bytes: &[u8]) -> Value {
    let mut e = entry(id, version, url, bytes, None);
    e["kind"] = json!("macro");
    e
}

fn assert_no_password(s: &Session, replies: &[&Value]) {
    for reply in replies {
        assert!(!reply.to_string().contains("secret"), "{reply}");
    }
    for line in s.extensions().log.since(0) {
        assert!(!line.to_line().contains("secret"), "{}", line.to_line());
    }
}

/// The module's file name and bytes in the Modules folder, by name.
fn modules_on_disk(data: &Path) -> BTreeMap<String, Vec<u8>> {
    let Ok(dir) = std::fs::read_dir(data.join("Modules")) else { return BTreeMap::new() };
    dir.flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
        .filter(|(name, _)| name.ends_with(".wasm"))
        .collect()
}

#[test]
fn plugin_manager_list_gives_links_languages_downloads_and_failures() {
    let (mut s, data, shelf) = setup("indexes-list");
    let bytes = module(ID, "1");
    let mut remote = entry(ID, "2", "files/square.wasm", &bytes, None);
    remote["titles"] = json!({"en": "Square", "de": "Quadrat"});
    remote["funding"] = json!("https://example.com/fund");
    remote["screenshot"] = json!("shots/square.png");
    let mut net = Net::default();
    net.put_index(&[remote]);
    let mut local = entry("org.test.local", "1", "local.wasm", &bytes, None);
    local["screenshot"] = json!("local.png");
    let index = shelf.join("index.json");
    write_index(&index, vec![local]);
    set_indexes(&mut s, &[format!("manual {BASE}/index.json"), index.display().to_string()]);
    std::fs::create_dir_all(data.join("Modules")).unwrap();
    std::fs::create_dir_all(data.join("Macros")).unwrap();
    std::fs::write(data.join("Modules").join("broken.wasm"), b"\0asm nonsense").unwrap();
    std::fs::write(data.join("Macros").join("broken.fcmacro"), b"{").unwrap();
    std::fs::write(data.join("Modules").join("square.wasm"), &bytes).unwrap();
    extensions::poll_folders(s.extensions_mut());
    s.extensions_mut().note_module_error(ID, "it failed on A");
    let report = net.sync(&mut s);
    assert_eq!(report["indexes"][0]["entries"], 1, "{report}");

    let listed = run(&mut s, "pluginManager.list", json!({"language": "de-CH"}));
    let row = |id: &str| listed["entries"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
    let square = row(ID);
    assert_eq!(
        (square["title"].as_str(), square["description"].as_str()),
        (Some("Quadrat"), Some("Squares every glyph.")),
        "no German text: English"
    );
    assert_eq!((square["homepage"].as_str(), square["funding"].as_str()), (Some("https://example.com/square"), Some("https://example.com/fund")));
    assert_eq!(square["screenshot"], "https://example.com/ext/shots/square.png");
    assert_eq!((square["network"].as_bool(), square["lastError"].as_str()), (Some(true), Some("it failed on A")));
    let local = row("org.test.local");
    assert_eq!((local["network"].as_bool(), local["title"].as_str()), (Some(false), Some("Square 1")));
    assert_eq!(local["screenshot"].as_str().map(PathBuf::from), Some(shelf.join("local.png")));
    let failed: Vec<(&str, &str)> =
        listed["failed"].as_array().unwrap().iter().map(|f| (f["file"].as_str().unwrap(), f["kind"].as_str().unwrap())).collect();
    assert_eq!(failed, [("broken.wasm", "module"), ("broken.fcmacro", "macro")]);
    assert_eq!(run(&mut s, "pluginManager.list", json!({"language": "de", "query": "quadrat"}))["count"], 1, "the search reads the shown language");
    assert!(err(&mut s, "pluginManager.list", json!({"language": "x".repeat(65)})).contains("language"));
    assert_no_password(&s, &[&report, &listed]);
}

#[test]
fn plugin_manager_downloads_lists_each_phase_without_the_password() {
    let (mut s, data, shelf) = setup("indexes-downloads");
    let (one, two) = (module(ID, "1"), module(ID, "2"));
    std::fs::create_dir_all(data.join("Modules")).unwrap();
    std::fs::write(data.join("Modules").join("square.wasm"), &one).unwrap();
    std::fs::write(shelf.join("local.wasm"), &one).unwrap();
    extensions::poll_folders(s.extensions_mut());
    let local = shelf.join("index.json");
    write_index(&local, vec![entry("org.test.local", "1", "local.wasm", &one, None)]);
    let mut remote = entry(ID, "2", "square.wasm", &two, None);
    remote["screenshot"] = json!("square.png");
    let index = json!({"format": "glyphcraft.extensions", "version": 1, "entries": [remote]});
    let fetched = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&index).unwrap());
    set_indexes(&mut s, &[local.display().to_string(), format!("{BASE}/index.json")]);

    let indexes = run(&mut s, "pluginManager.downloads", json!({"phase": "indexes"}));
    assert_eq!(
        indexes,
        json!({"downloads": [{"purpose": "index", "index": 1, "source": "https://example.com/ext/index.json", "maxBytes": 16 << 20}], "failed": [], "left": 0})
    );
    run(&mut s, "pluginManager.reloadIndexes", json!({"fetched": [null, fetched]}));
    let updates = run(&mut s, "pluginManager.downloads", json!({"phase": "updates"}));
    let wanted = json!({"purpose": "update", "id": ID, "version": "2", "source": "https://example.com/ext/square.wasm", "maxBytes": two.len()});
    assert_eq!(updates["downloads"], json!([wanted]));
    let shot = run(&mut s, "pluginManager.downloads", json!({"phase": "screenshot", "id": ID}));
    assert_eq!(shot["downloads"][0]["maxBytes"], 8 << 20);
    let none = run(&mut s, "pluginManager.downloads", json!({"phase": "install", "id": "org.test.local"}));
    assert_eq!(none["downloads"], json!([]), "the engine reads a local file itself");
    assert!(err(&mut s, "pluginManager.downloads", json!({"phase": "screenshot", "id": "org.test.local"})).contains("no screenshot"));
    assert!(err(&mut s, "pluginManager.downloads", json!({"phase": "install", "id": ID, "version": "9"})).contains("version"));
    assert!(err(&mut s, "pluginManager.downloads", json!({"phase": "install"})).contains("id"));
    assert!(err(&mut s, "pluginManager.downloads", json!({"phase": "all"})).contains("phase"));
    s.extensions_mut().safe_mode = true;
    assert_eq!(run(&mut s, "pluginManager.downloads", json!({"phase": "updates"}))["downloads"], json!([]), "nothing is installed in safe mode");
    assert_no_password(&s, &[&indexes, &updates, &shot]);
}

#[test]
fn a_sync_installs_network_updates_and_a_module_that_is_off_stays_off() {
    let (mut s, data, _shelf) = setup("sync-updates");
    https_index(&mut s);
    let mut net = Net::default();
    net.put("square-1.wasm", module(ID, "1"));
    net.put_index(&[entry(ID, "1", "square-1.wasm", &module(ID, "1"), None)]);
    net.sync(&mut s);
    let installed = extension_sync::install(&mut s, ID, None, &|url, max| net.fetch(url, max)).unwrap();
    assert_eq!((installed["version"].as_str(), installed["enabled"].as_bool()), (Some("1"), Some(true)));
    run(&mut s, "plugin.setEnabled", json!({"id": ID, "enabled": false}));
    s.extensions_mut().note_module_error(ID, "version 1 failed");

    let two = module(ID, "2");
    net.put_index(&[entry(ID, "2", "square-2.wasm", &two, None)]);
    net.asked.borrow_mut().clear();
    // The file is missing, then altered, then longer than its entry says: each time version 1 stays.
    let mut altered = two.clone();
    *altered.last_mut().unwrap() ^= 0xff;
    for (bytes, why) in [(None, "failed"), (Some(altered), "does not match"), (Some([two.clone(), vec![0; 8]].concat()), "larger than")] {
        if let Some(bytes) = bytes {
            net.put("square-2.wasm", bytes);
        }
        let report = net.sync(&mut s);
        assert_eq!((report["updates"][0]["installed"].as_bool(), report["failed"][0]["id"].as_str()), (Some(false), Some(ID)), "{report}");
        assert!(report["failed"][0]["error"].as_str().unwrap().contains(why), "{why}: {report}");
        assert_eq!(installed_version(&s).as_deref(), Some("1"));
        assert_eq!(modules_on_disk(&data), BTreeMap::from([("square-1.wasm".to_string(), module(ID, "1"))]));
        assert_no_password(&s, &[&report]);
    }
    net.put("square-2.wasm", two.clone());
    let report = net.sync(&mut s);
    assert_eq!((report["updates"][0]["installed"].as_bool(), report["left"].as_u64()), (Some(true), Some(0)), "{report}");
    assert_eq!(report["failed"], json!([]));
    assert_eq!(net.asked.borrow().last().unwrap(), &(format!("{BASE}/square-2.wasm"), two.len()), "the limit is the entry's size");
    assert_eq!(modules_on_disk(&data), BTreeMap::from([("square-1.wasm".to_string(), two)]), "the module keeps its file");
    assert_eq!(s.extensions().registry.get(ID).map(|m| m.enabled), Some(false));
    assert_eq!(extensions::read_switches(&data.join("Modules")).unwrap().get("square-1.wasm"), Some(&false));
    let listed = run(&mut s, "pluginManager.list", json!({}));
    assert!(listed["entries"][0].get("lastError").is_none(), "the error was version 1's");
    assert_no_password(&s, &[&report, &listed]);
}

#[test]
fn a_sync_says_why_an_index_was_not_read_and_reads_the_others() {
    let (mut s, _data, shelf) = setup("sync-failed-index");
    let index = shelf.join("index.json");
    write_index(&index, vec![entry(ID, "1", "one.wasm", &module(ID, "1"), None)]);
    set_indexes(&mut s, &[format!("{BASE}/missing.json"), index.display().to_string()]);
    let report = Net::default().sync(&mut s);
    assert!(report["indexes"][0]["error"].as_str().unwrap().starts_with("GET https://example.com/ext/missing.json failed"), "{report}");
    assert_eq!(report["indexes"][1]["entries"], 1);
    assert_no_password(&s, &[&report]);

    // Offering only installs nothing, and a list given in place of the setting's is the one read.
    let lines = vec![index.display().to_string()];
    let options = SyncOptions { indexes: Some(&lines), offer_only: true };
    let report = extension_sync::sync(&mut s, options, &|_, _| panic!("nothing is on the network")).unwrap();
    assert_eq!(report["indexes"].as_array().unwrap().len(), 1);
    let too_many = vec![format!("{BASE}/index.json"); 65];
    let options = SyncOptions { indexes: Some(&too_many), offer_only: true };
    assert!(extension_sync::sync(&mut s, options, &|_, _| panic!("refused before any download")).is_err());
}

#[test]
fn a_macro_with_another_checksum_is_updated_unless_the_user_changed_it() {
    let (mut s, data, _shelf) = setup("sync-macros");
    https_index(&mut s);
    let (one, two, three) = (macro_file("Tighten"), macro_file("Tighten more"), macro_file("Tighten most"));
    let mut net = Net::default();
    net.put("tighten.fcmacro", one.clone());
    net.put_index(&[macro_entry("tighten", "1", "tighten.fcmacro", &one)]);
    net.sync(&mut s);
    extension_sync::install(&mut s, "tighten", None, &|url, max| net.fetch(url, max)).unwrap();
    let file = data.join("Macros").join("tighten.fcmacro");
    assert_eq!(net.sync(&mut s)["updates"], json!([]), "the same file is no update");

    // A new session reads what was installed from the folder.
    let mut s = Session::with_document();
    assert!(extensions::open_folders(s.extensions_mut(), Some(&data), false).is_empty());
    extensions::poll_folders(s.extensions_mut());
    assert_eq!(s.extensions().macros.len(), 1, "the record is not listed as a macro");
    https_index(&mut s);
    net.put("tighten.fcmacro", two.clone());
    net.put_index(&[macro_entry("tighten", "2", "tighten.fcmacro", &two)]);
    let report = net.sync(&mut s);
    let update = &report["updates"][0];
    assert_eq!(
        (update["installedVersion"].as_str(), update["edited"].as_bool(), update["installed"].as_bool()),
        (Some("1"), Some(false), Some(true))
    );
    assert_eq!(std::fs::read(&file).unwrap(), two);
    assert_eq!(run(&mut s, "pluginManager.list", json!({}))["entries"][0]["installedVersion"], "2");

    // The user edits the file: the next version is offered, and replaces it only when asked for.
    let mine = macro_file("My own tightening");
    std::fs::write(&file, &mine).unwrap();
    extensions::poll_folders(s.extensions_mut());
    net.put("tighten.fcmacro", three.clone());
    net.put_index(&[macro_entry("tighten", "3", "tighten.fcmacro", &three)]);
    let report = net.sync(&mut s);
    let update = &report["updates"][0];
    assert_eq!((update["edited"].as_bool(), update["automatic"].as_bool(), update["installed"].as_bool()), (Some(true), Some(false), Some(false)));
    assert_eq!(std::fs::read(&file).unwrap(), mine);
    let row = run(&mut s, "pluginManager.list", json!({}))["entries"][0].clone();
    assert_eq!((row["update"].as_bool(), row["edited"].as_bool(), row.get("installedVersion")), (Some(true), Some(true), None));
    extension_sync::install(&mut s, "tighten", None, &|url, max| net.fetch(url, max)).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), three);

    // A removed macro is forgotten: a file of that name the user writes later is their own.
    run(&mut s, "pluginManager.remove", json!({"id": "tighten"}));
    assert!(extensions::read_macro_installs(&data.join("Macros")).unwrap().is_empty());
}

#[test]
fn an_update_with_an_address_that_is_refused_is_reported() {
    let (mut s, _data, _shelf) = setup("sync-refused");
    https_index(&mut s);
    let mut net = Net::default();
    let (one, two) = (module(ID, "1"), module(ID, "2"));
    net.put("square-1.wasm", one.clone());
    net.put_index(&[entry(ID, "1", "square-1.wasm", &one, None)]);
    net.sync(&mut s);
    extension_sync::install(&mut s, ID, None, &|url, max| net.fetch(url, max)).unwrap();
    net.put_index(&[entry(ID, "2", "file:///srv/square-2.wasm", &two, None)]);
    let report = net.sync(&mut s);
    assert_eq!((report["failed"][0]["id"].as_str(), report["left"].as_u64()), (Some(ID), Some(0)), "{report}");
    assert!(report["failed"][0]["error"].as_str().unwrap().contains("https://"), "{report}");
    let listed = run(&mut s, "pluginManager.downloads", json!({"phase": "updates"}));
    assert_eq!((&listed["downloads"], &listed["failed"][0]["id"]), (&json!([]), &json!(ID)), "{listed}");
    assert_eq!(installed_version(&s).as_deref(), Some("1"));
}

#[test]
fn a_macro_with_an_extensions_id_as_its_title_is_the_users_own() {
    let (mut s, data, _shelf) = setup("macro-titles");
    let mine = data.join("Macros").join("mine.fcmacro");
    std::fs::create_dir_all(data.join("Macros")).unwrap();
    std::fs::write(&mine, macro_file("tighten")).unwrap();
    extensions::poll_folders(s.extensions_mut());
    https_index(&mut s);
    let theirs = macro_file("Tighten all");
    let mut net = Net::default();
    net.put("tighten.fcmacro", theirs.clone());
    net.put_index(&[macro_entry("tighten", "1", "tighten.fcmacro", &theirs)]);
    net.sync(&mut s);

    let listed = run(&mut s, "pluginManager.list", json!({}));
    let row = |id: &str| listed["entries"].as_array().unwrap().iter().find(|e| e["id"] == id).cloned().unwrap_or_else(|| panic!("{id}: {listed}"));
    assert_eq!((&row("tighten")["installed"], &row("mine.fcmacro")["installed"]), (&json!(false), &json!(true)), "{listed}");
    let e = err(&mut s, "pluginManager.remove", json!({"id": "tighten"}));
    assert!(e.contains("mine.fcmacro") && mine.exists(), "{e}");
    run(&mut s, "pluginManager.remove", json!({"id": "mine.fcmacro"}));
    assert!(!mine.exists());
}

#[test]
fn an_index_address_given_to_install_is_refused_without_its_password() {
    let (mut s, _data, _shelf) = setup("install-address");
    for index in ["https://u:secret@example.com/i.json", "u:secret@example.com/i.json"] {
        let e = err(&mut s, "pluginManager.install", json!({"id": ID, "index": index}));
        assert!(e.contains("example.com") && !e.contains("secret"), "{e}");
    }
    assert_no_password(&s, &[]);
}

#[test]
fn a_sync_stops_at_the_download_cap_and_counts_what_is_left() {
    // Without folders macros are kept for the session.
    let mut s = Session::with_document();
    https_index(&mut s);
    let (one, two) = (macro_file("One"), macro_file("Two"));
    let count = extension_sync::MAX_SYNC_DOWNLOADS + 3;
    let entries = |version: &str, bytes: &[u8]| -> Vec<Value> {
        (0..count).map(|i| macro_entry(&format!("m{i}"), version, &format!("m{i}.fcmacro"), bytes)).collect()
    };
    let mut net = Net::default();
    net.put_index(&entries("1", &one));
    net.sync(&mut s);
    let data = base64::engine::general_purpose::STANDARD.encode(&one);
    for i in 0..count {
        run(&mut s, "pluginManager.install", json!({"id": format!("m{i}"), "dataBase64": data}));
    }
    net.put_index(&entries("2", &two));
    for i in 0..count {
        net.put(&format!("m{i}.fcmacro"), two.clone());
    }
    net.asked.borrow_mut().clear();
    let report = net.sync(&mut s);
    assert_eq!(report["left"], 3);
    assert_eq!(net.asked.borrow().len(), extension_sync::MAX_SYNC_DOWNLOADS + 1, "the index and the capped updates");
    let installed = report["updates"].as_array().unwrap().iter().filter(|u| u["installed"] == true).count();
    assert_eq!(installed, extension_sync::MAX_SYNC_DOWNLOADS);
    let report = net.sync(&mut s);
    assert_eq!((report["left"].as_u64(), report["updates"].as_array().unwrap().len()), (Some(0), 3), "the next run takes the rest");
}

#[test]
fn an_index_reaches_no_other_modules_file_and_nothing_outside_the_folder() {
    let (mut s, data, _shelf) = setup("indexes-paths");
    let mine = module("org.test.mine", "1");
    let path = data.join("tool.wasm");
    std::fs::write(&path, &mine).unwrap();
    run(&mut s, "plugin.installFromFile", json!({"path": path}));

    let bytes = module(ID, "1");
    let mut net = Net::default();
    let climb = macro_file("Climb");
    net.put("tool.wasm", bytes.clone());
    net.put("other.wasm", mine.clone());
    net.put("climb.fcmacro", climb.clone());
    net.put_index(&[
        entry(ID, "1", "tool.wasm", &bytes, None),
        entry("org.test.liar", "2", "other.wasm", &mine, None),
        macro_entry("../../climb", "1", "climb.fcmacro", &climb),
        entry("org.test.disk", "1", &format!("file://{}", path.display()), &mine, None),
    ]);
    https_index(&mut s);
    net.sync(&mut s);
    let install = |s: &mut Session, id: &str| extension_sync::install(s, id, None, &|url, max| net.fetch(url, max)).map_err(|e| e.to_string());

    let out = install(&mut s, ID).unwrap();
    assert_eq!(out["file"], format!("{ID}.wasm"), "the name the index gives is another module's");
    let wanted = BTreeMap::from([("tool.wasm".to_string(), mine.clone()), (format!("{ID}.wasm"), bytes)]);
    assert_eq!(modules_on_disk(&data), wanted);
    let e = install(&mut s, "org.test.liar").unwrap_err();
    assert!(e.contains("org.test.mine"), "{e}");
    let e = install(&mut s, "../../climb").unwrap_err();
    assert!(e.contains("file name"), "{e}");
    // An HTTPS index that names a file on this computer: neither the host nor the engine reads it.
    net.asked.borrow_mut().clear();
    assert!(install(&mut s, "org.test.disk").unwrap_err().contains("only https"));
    assert!(net.asked.borrow().is_empty());
    let e = err(&mut s, "pluginManager.install", json!({"id": "org.test.disk"}));
    assert!(e.contains("network"), "{e}");
    assert_eq!(modules_on_disk(&data), wanted);
    let outside = data.parent().unwrap();
    assert!(!outside.join("climb.fcmacro").exists() && !data.join("climb.fcmacro").exists());
}

#[test]
fn the_index_list_is_logged_without_its_password() {
    let (mut s, _data, _shelf) = setup("indexes-log");
    https_index(&mut s);
    let text = run(&mut s, "settings.exportText", json!({}))["text"].clone();
    run(&mut s, "settings.get", json!({"id": "addons.alternatePluginRepos"}));
    run(&mut s, "settings.get", json!({}));
    run(&mut s, "settings.schema", json!({}));
    run(&mut s, "settings.importText", json!({"text": text}));
    assert_no_password(&s, &[]);
    let logged = s.extensions().log.since(0).map(|l| l.to_line()).collect::<Vec<_>>().join("\n");
    assert!(logged.contains("https://example.com/ext/index.json"), "the rest of the list stays readable");
    assert_eq!(s.settings().get("addons.alternatePluginRepos").unwrap(), json!(format!("{BASE}/index.json")), "the setting is untouched");
}

/// The person runs a macro of the folder as their own, so a confined request installs none, by file, bytes or index. A
/// module, which reaches no file, it can install.
#[test]
fn a_confined_request_installs_modules_and_no_macros() {
    let (mut s, data, shelf) = setup("indexes-confined-macro");
    let (program, square) = (macro_file("Mine"), module(ID, "1"));
    std::fs::write(shelf.join("mine.fcmacro"), &program).unwrap();
    std::fs::write(shelf.join("square.wasm"), &square).unwrap();
    let index = shelf.join("index.json");
    write_index(&index, vec![macro_entry("org.test.mine", "1", "mine.fcmacro", &program)]);
    let roots = AutomationRoots::new(Some(&shelf), Some(&shelf)).unwrap().unwrap();
    run(&mut s, "pluginManager.reloadIndexes", json!({"indexes": [index.display().to_string()]}));
    confine(Some(&roots), || {
        for (command, params) in [
            ("plugin.installFromFile", json!({"path": shelf.join("mine.fcmacro")})),
            ("plugin.installFromFile", json!({"dataBase64": base64::engine::general_purpose::STANDARD.encode(&program), "name": "mine.fcmacro"})),
            ("pluginManager.install", json!({"id": "org.test.mine"})),
        ] {
            let e = err(&mut s, command, params);
            assert!(e.contains("Macros folder"), "{command}: {e}");
        }
        run(&mut s, "plugin.installFromFile", json!({"path": shelf.join("square.wasm")}));
    });
    assert_eq!(installed_version(&s).as_deref(), Some("1"));
    let macros = data.join(extensions::MACROS_FOLDER);
    assert!(!macros.exists() || std::fs::read_dir(&macros).unwrap().next().is_none());
}

/// The person installs from the list later: of an index that a confined request names, the macros and the entries whose file
/// or picture lies outside its folder are left out.
#[test]
fn an_index_a_confined_request_names_lists_no_file_outside() {
    let (mut s, data, shelf) = setup("indexes-confined-list");
    let bytes = module(ID, "1");
    let outside = data.join("outside.wasm");
    std::fs::write(&outside, &bytes).unwrap();
    std::fs::write(shelf.join("in.wasm"), &bytes).unwrap();
    let mut pictured = entry("org.test.pictured", "1", "in.wasm", &bytes, None);
    pictured["screenshot"] = json!(data.join("outside.png"));
    let program = macro_file("Mine");
    std::fs::write(shelf.join("mine.fcmacro"), &program).unwrap();
    let index = shelf.join("index.json");
    write_index(
        &index,
        vec![
            macro_entry("org.test.macro", "1", "mine.fcmacro", &program),
            entry("org.test.in", "1", "in.wasm", &bytes, None),
            entry("org.test.out", "1", &format!("file://{}", outside.display()), &bytes, None),
            pictured,
        ],
    );
    let given = json!({"indexes": [index.display().to_string()]});
    let listed = |s: &mut Session| -> Vec<String> {
        let out = run(s, "pluginManager.reloadIndexes", given.clone());
        assert!(out["indexes"][0]["error"].is_null(), "{out}");
        s.extensions().indexes.iter().flat_map(|index| &index.index.entries).map(|entry| entry.id.clone()).collect()
    };
    let roots = AutomationRoots::new(Some(&shelf), Some(&shelf)).unwrap().unwrap();
    assert_eq!(confine(Some(&roots), || listed(&mut s)), ["org.test.in"]);
    assert_eq!(listed(&mut s).len(), 4);
}

/// The content a confined request gives for an index of the person's list is the request's: its macros are left out too.
#[test]
fn a_confined_request_gives_no_index_with_macros() {
    let (mut s, _data, shelf) = setup("indexes-confined-fetched");
    let (program, square) = (macro_file("Mine"), module(ID, "1"));
    let entries = [macro_entry("org.test.macro", "1", "mine.fcmacro", &program), entry(ID, "1", "square.wasm", &square, None)];
    let index = json!({"format": "glyphcraft.extensions", "version": 1, "entries": entries});
    let given = json!({"fetched": [base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&index).unwrap())]});
    https_index(&mut s);
    let roots = AutomationRoots::new(Some(&shelf), None).unwrap().unwrap();
    let count = |s: &mut Session| run(s, "pluginManager.reloadIndexes", given.clone())["indexes"][0]["entries"].clone();
    assert_eq!(confine(Some(&roots), || count(&mut s)), 1);
    assert_eq!(count(&mut s), 2);
}
