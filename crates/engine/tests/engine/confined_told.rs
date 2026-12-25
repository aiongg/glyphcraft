//! A request confined to a folder learns nothing of the files outside, also not from what the person at the computer did
//! before: neither that a file is there, nor where, nor what is in it (`file_access::tell`, `file_access::PerReader`).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::file_access::{AutomationRoots, confine, tell};
use glyphcraft_engine::{CommandSpec, Session, command_specs};
use glyphcraft_testkit::param_keys;
use serde_json::{Value, json};

/// In the name of the folder outside, and of a word that only a file in it has.
const MARK: &str = "zzsecret";

/// `in`, the read root, holds a font whose code includes `link/rules.fea`; `link` leads to a folder outside that has the
/// mark in its name. `out` is the write root.
struct Folders {
    base: PathBuf,
    roots: Arc<AutomationRoots>,
}

impl Folders {
    fn new(name: &str) -> Folders {
        let base = glyphcraft_testkit::temp_dir(&format!("confined-told-{name}"));
        let _ = std::fs::remove_dir_all(&base);
        for folder in ["in", "out", "zzsecret-folder"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        std::os::unix::fs::symlink(base.join("zzsecret-folder"), base.join("in/link")).unwrap();
        let folders = Folders { roots: AutomationRoots::new(Some(&base.join("in")), Some(&base.join("out"))).unwrap().unwrap(), base };
        for (file, code) in [(folders.font(), "include(link/rules.fea);"), (folders.outside("Other.glyphcraft"), "sub a by b;")] {
            let mut s = Session::with_document();
            run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": code}));
            run(&mut s, "file.saveAs", json!({"path": file}));
        }
        folders
    }

    fn font(&self) -> PathBuf {
        self.base.join("in/Font.glyphcraft")
    }

    fn outside(&self, name: &str) -> PathBuf {
        self.base.join("zzsecret-folder").join(name)
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// What a host sends a request for `id`: its answer or its error, through the one function every answer passes.
fn told(s: &mut Session, id: &str, p: &Value) -> String {
    let answer = s.execute(id, p).map_err(|e| e.to_string());
    tell(id, answer).map_or_else(|e| e, |v| v.to_string())
}

/// What the person does with the font that leaves a result behind. What a fault in the included file stops counts too.
fn work(s: &mut Session, folders: &Folders) {
    for (id, params) in [
        ("font.features.compile", json!({})),
        ("font.proof", json!({"document": true, "layout": "palette", "format": "html"})),
        ("textPreview.layout", json!({"text": "ab"})),
        ("audit.run", json!({})),
        ("audit.start", json!({})),
        ("file.exportStatic", json!({"destination": folders.outside("Out.ttf"), "timestamp": 0})),
    ] {
        let _ = s.execute(id, &params);
    }
}

/// What tells of the last compile, build, audit, preview or export, and of the files on disk.
const ASKS: &[(&str, &str)] = &[
    ("font.features.listErrors", "{}"),
    ("font.features.includedFiles", "{}"),
    ("font.features.rules", r#"{"included": true}"#),
    ("editView.featureList", "{}"),
    ("audit.results", "{}"),
    ("audit.listResults", "{}"),
    ("textPreview.fontFiles", "{}"),
    ("document.openReport", "{}"),
    ("file.recentDocuments", "{}"),
    ("file.changedOnDisk", "{}"),
    ("file.questions", r#"{"command": "file.save"}"#),
    ("file.listVersions", "{}"),
];

/// Asked first, by a request that works on the font itself.
const WORKS: &[(&str, &str)] = &[
    ("font.features.compile", "{}"),
    ("textPreview.layout", r#"{"text": "ab"}"#),
    ("font.proof", r#"{"document": true, "layout": "palette", "format": "html"}"#),
];

fn round(s: &mut Session, roots: &Arc<AutomationRoots>, asks: &[&[(&str, &str)]]) -> Vec<(String, String)> {
    confine(Some(roots), || {
        asks.iter()
            .flat_map(|asks| asks.iter())
            .map(|(id, params)| ((*id).to_string(), told(s, id, &serde_json::from_str(params).unwrap())))
            .collect()
    })
}

/// Two requests, one that compiles, previews and audits the font itself and one that only asks, are told the same whatever
/// is in the file outside, and whatever the person's own compile, proof, preview, audit and export made of it.
#[test]
fn what_the_person_did_changes_no_answer_to_a_confined_request() {
    let folders = Folders::new("same");
    let rules = folders.outside("rules.fea");
    std::fs::write(&rules, "sub a by b;\n").unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": folders.font()}));
    let asks_only = AutomationRoots::new(Some(&folders.base.join("in")), Some(&folders.base.join("out"))).unwrap().unwrap();
    confine(Some(&folders.roots), || _ = run(&mut s, "audit.run", json!({})));
    // The first round leaves the request its own results, which it finds from then on.
    round(&mut s, &folders.roots, &[WORKS, ASKS]);
    let before = (round(&mut s, &folders.roots, &[WORKS, ASKS]), round(&mut s, &asks_only, &[ASKS]));
    for (id, reply) in before.0.iter().chain(&before.1) {
        assert!(!reply.contains(MARK), "{id}: {reply}");
    }

    for (state, code, errors) in [
        ("good rules", Some("sub a by b;\n"), Some(false)),
        ("a glyph the font lacks", Some("sub a by zzsecretglyph;\n"), Some(true)),
        ("no file", None, Some(true)),
        ("other good rules", Some("sub b by a;\nsub a by b;\n"), Some(false)),
    ] {
        match code {
            Some(code) => std::fs::write(&rules, code).unwrap(),
            None => std::fs::remove_file(&rules).unwrap(),
        }
        work(&mut s, &folders);
        let own = run(&mut s, "font.features.listErrors", json!({}));
        assert_eq!(own["errors"].as_u64().map(|n| n > 0), errors, "{state}: the person's compile reads the file: {own}");
        let after = (round(&mut s, &folders.roots, &[WORKS, ASKS]), round(&mut s, &asks_only, &[ASKS]));
        for (after, before) in after.0.iter().chain(&after.1).zip(before.0.iter().chain(&before.1)) {
            assert_eq!(after, before, "{state}");
        }
    }
}

/// A session in which the person used the files outside in every way there is, some of which failed. The first document
/// lies in the read root and the second one outside.
fn used(folders: &Folders) -> Session {
    let mut s = Session::new();
    s.set_versions_dir(Some(folders.outside("versions")));
    run(&mut s, "file.open", json!({"path": folders.font()}));
    run(&mut s, "file.open", json!({"path": folders.outside("Other.glyphcraft")}));
    run(&mut s, "audit.run", json!({"checks": ["check.outlines.openPath"]}));
    run(&mut s, "file.newProject", json!({"font": folders.outside("Other.glyphcraft")}));
    run(&mut s, "project.setExportDestination", json!({"folder": folders.outside("web")}));
    // The second font can be built, the first one not: its code has a word that is no rule.
    run(&mut s, "file.exportStatic", json!({"destination": folders.outside("Out.ttf"), "timestamp": 0}));
    run(&mut s, "document.activate", json!({"index": 0}));
    work(&mut s, folders);
    run(&mut s, "audit.run", json!({"target": folders.outside("Out.ttf"), "checks": ["check.outlines.openPath"]}));
    let failed = s.execute("file.saveAs", &json!({"path": folders.outside("Out.ttf/Font.glyphcraft")}));
    assert!(failed.is_err_and(|e| e.to_string().contains(MARK)), "a failure that names the folder");
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "file.exportFeatures", json!({"path": folders.outside("Out.fea"), "includes": "keep"}));
    let dialog = run(&mut s, "dialog.open", json!({"dialog": "dialog.exportUfo"}))["session"].clone();
    run(&mut s, "dialog.set", json!({"session": dialog, "key": "destination", "value": folders.outside("ufo")}));
    s
}

/// Parameters for `spec`: none, and one or two of those it takes, with the documents and the files there are. A path
/// outside is one the request guessed.
fn params(spec: &CommandSpec, folders: &Folders) -> Vec<Value> {
    let keys = param_keys(spec.params);
    let mut out = vec![json!({})];
    let mut add = |key: &str, value: Value| {
        if keys.iter().any(|k| k == key) {
            out.push(json!({ key: value }));
        }
    };
    for (key, value) in [
        ("document", json!(1)),
        ("document", json!(2)),
        ("document", json!(folders.outside("Other.glyphcraft"))),
        ("project", json!(1)),
        ("target", json!(folders.outside("Out.ttf"))),
        ("session", json!(1)),
        ("action", json!("stop")),
        ("command", json!("file.save")),
        ("command", json!("file.saveAs")),
        ("dialog", json!("dialog.exportUfo")),
        ("purpose", json!("quit")),
        ("purpose", json!("close")),
        ("include", json!("link/rules.fea")),
        ("text", json!("ab")),
        ("glyph", json!("a")),
        ("glyphs", json!(["a"])),
        ("included", json!(true)),
        ("force", json!(true)),
    ] {
        add(key, value);
    }
    for file in spec.files {
        for path in [folders.font(), folders.outside("Other.glyphcraft"), folders.outside("absent.ttf"), folders.base.join("in/link/Out.ttf")] {
            add(file.name, json!(path));
            add(file.name, json!([path]));
        }
    }
    out
}

/// The documents that are open, by their files, and the active one: what a request must leave for the next one to find
/// what the person did.
fn open(s: &Session) -> (Vec<Option<PathBuf>>, Option<u64>) {
    (s.documents().iter().map(|d| d.path.clone()).collect(), s.active().map(|d| d.id))
}

/// Every command there is, asked by a confined request after the person used the files outside: no answer and no error
/// holds the name of the folder outside or what a file in it says. Each of [`PARTS`] tests asks its share of the commands.
fn walk(part: usize) {
    let folders = Folders::new(&format!("walk-{part}"));
    std::fs::write(folders.outside("rules.fea"), "sub a by b;zzsecretglyph").unwrap();
    let mut s = used(&folders);
    let as_it_was = open(&s);
    // The person is told both, or the walk would look for what is nowhere. The message of a word that is no rule names the word;
    // that of a glyph the font lacks doesn't name the glyph.
    let person = [("font.features.listErrors", "zzsecretglyph"), ("document.inspect", "zzsecret-folder"), ("settings.get", "zzsecret-folder")];
    for (id, mark) in person {
        assert!(told(&mut s, id, &json!({})).contains(mark), "{id} tells the person of {mark}");
    }

    let mut found = Vec::new();
    // Those that only read first: the others change what there is to tell.
    for reads in [true, false] {
        for spec in command_specs().iter().skip(part).step_by(PARTS).filter(|spec| spec.journal != reads) {
            for params in params(spec, &folders) {
                let reply = confine(Some(&folders.roots), || told(&mut s, spec.id, &params));
                if let Some(at) = reply.find(MARK) {
                    let around: String =
                        reply.chars().skip(reply.get(..at).unwrap_or_default().chars().count().saturating_sub(120)).take(240).collect();
                    found.push(format!("{} {params}: …{around}…", spec.id));
                }
                if open(&s) != as_it_was || s.interaction().is_some() {
                    s = used(&folders);
                }
            }
        }
    }
    assert!(found.is_empty(), "{} answers:\n{}", found.len(), found.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

/// The font's own texts name files wherever they lie. A request that writes back what it read changes nothing: no text comes
/// cut.
#[test]
fn a_request_can_write_back_the_text_it_read() {
    const TEXT: &str = "drawn after /home/ann/zzsecret/Sketch.pdf, page 3";
    let folders = Folders::new("back");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": folders.font()}));
    let answer = |s: &mut Session, id: &str, p: Value| -> Value {
        confine(Some(&folders.roots), || {
            let answer = s.execute(id, &p).map_err(|e| e.to_string());
            tell(id, answer).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
        })
    };
    run(&mut s, "font.note.set", json!({"text": TEXT}));
    let read = answer(&mut s, "font.note.get", json!({}));
    answer(&mut s, "font.note.set", json!({"text": read["text"]}));
    assert_eq!(run(&mut s, "font.note.get", json!({}))["text"], TEXT);

    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Drawn After", "value": TEXT}));
    let listed = answer(&mut s, "font.customParameters.list", json!({"scope": "font"}));
    assert!(listed["parameters"].as_array().unwrap().iter().any(|row| row["value"] == TEXT), "{listed}");

    let code = format!("# {TEXT}\nsub a by b;");
    run(&mut s, "font.features.addFeature", json!({"tag": "calt", "code": code}));
    assert_eq!(answer(&mut s, "font.features.get", json!({"kind": "feature", "name": "calt"}))["code"], code);

    // The texts of an instance, the editor of a parameter, and the steps an edit of a row would run.
    run(&mut s, "font.instance.add", json!({"styleName": "Text"}));
    run(&mut s, "font.info.set", json!({"scope": "instance", "targets": [0], "values": {"descriptions": TEXT}}));
    let instance = answer(&mut s, "font.instance.get", json!({"instance": 0}));
    assert_eq!(instance["instance"]["properties"], run(&mut s, "font.instance.get", json!({"instance": 0}))["instance"]["properties"]);
    assert!(instance.to_string().contains(TEXT), "{instance}");
    let editor = answer(&mut s, "font.customParameters.editor", json!({"name": "Drawn After", "scope": "font"}));
    assert_eq!(editor, json!({"kind": "plain", "value": TEXT}));
    let edit = json!({"kind": "value", "value": TEXT});
    let row = json!({"scope": "font", "row": {"kind": "param", "key": "Drawn After"}, "edit": edit, "dryRun": true});
    let steps = answer(&mut s, "font.info.editRow", row);
    assert!(steps["steps"].to_string().contains(TEXT), "{steps}");

    // In a batch each answer is told as its own command's.
    run(&mut s, "settings.set", json!({"id": "export.ttfAutohintBinary", "value": folders.outside("ttfautohint")}));
    let steps = json!([{"command": "font.note.get"}, {"command": "settings.get"}]);
    let batch = answer(&mut s, "command.batch", json!({"steps": steps}));
    assert_eq!(batch["results"][0]["text"], TEXT);
    assert_eq!(batch["results"][1], answer(&mut s, "settings.get", json!({})));
    assert!(!batch["results"][1].to_string().contains(MARK), "{batch}");
}

/// Every command that reads settings leaves out the same: a program and an extension source below a folder no list knows.
#[test]
fn a_setting_tells_no_place_outside_whichever_command_reads_it() {
    let folders = Folders::new("places");
    let mut s = Session::new();
    let (program, sources) = ("export.ttfAutohintBinary", "addons.alternatePluginRepos");
    run(&mut s, "settings.set", json!({"id": program, "value": "/work/tools/autohint"}));
    run(&mut s, "settings.set", json!({"id": sources, "value": "/work/plugins\nhttps://example.com/index.json"}));
    for (id, params) in [
        ("settings.get", json!({})),
        ("settings.get", json!({"id": program})),
        ("settings.get", json!({"id": sources})),
        ("settings.schema", json!({})),
        ("settings.exportText", json!({})),
    ] {
        assert!(told(&mut s, id, &params).contains("/work/"), "{id} {params}: the person is told");
        let reply = confine(Some(&folders.roots), || told(&mut s, id, &params));
        assert!(!reply.contains("/work/"), "{id} {params}: {reply}");
    }
    let kept = confine(Some(&folders.roots), || run(&mut s, "settings.get", json!({"id": sources})));
    assert_eq!(kept["value"], "https://example.com/index.json");
}

/// Settings that name a folder outside are left out of the exported text, which can be imported again and changes nothing.
#[test]
fn the_settings_text_of_a_request_can_be_imported_again() {
    use glyphcraft_engine::settings::{Kind, SETTINGS};
    let folders = Folders::new("settings");
    let mut s = Session::new();
    let place = json!(folders.outside("fonts"));
    let named = SETTINGS.iter().filter(|def| matches!(def.kind, Kind::Text | Kind::Name)).map(|def| def.id);
    let named: Vec<&str> = named.filter(|id| s.execute("settings.set", &json!({"id": id, "value": place})).is_ok()).collect();
    assert!(!named.is_empty(), "a setting that holds a folder");
    let revision = s.settings().revision();
    confine(Some(&folders.roots), || {
        let text = tell("settings.exportText", s.execute("settings.exportText", &json!({})).map_err(|e| e.to_string())).unwrap()["text"].clone();
        assert!(!text.as_str().unwrap().contains(MARK), "{text}");
        assert_eq!(run(&mut s, "settings.importText", json!({"text": text})), json!({"changed": []}));
    });
    assert_eq!(s.settings().revision(), revision);
    assert_eq!(s.settings().get(named[0]).unwrap(), place);
}

/// A font with a UFO outside, which nobody changed: a request's save asks for `force` and does not say that something changed.
#[test]
fn a_save_that_asks_for_force_does_not_claim_a_change() {
    use super::automation_roots::{designspace, save_ufo};
    let folders = Folders::new("claim");
    let file = folders.base.join("in/x.designspace");
    save_ufo(&folders.outside("A.ufo"), "zz.one");
    std::fs::write(&file, designspace("../zzsecret-folder/A.ufo")).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": file}));
    let inside = folders.base.join("in");
    let roots = AutomationRoots::new(Some(&inside), Some(&inside)).unwrap();
    let refused = confine(roots.as_ref(), || told(&mut s, "file.save", &json!({"path": file})));
    assert!(refused.contains("may have changed on disk") && !refused.contains(MARK), "{refused}");
}

/// The font lies inside and one of its UFOs outside: that a file of it changed is told to the person only.
#[test]
fn a_change_of_a_ufo_outside_is_not_told() {
    use super::automation_roots::{designspace, save_ufo};
    let folders = Folders::new("changed");
    let (ufo, file) = (folders.outside("A.ufo"), folders.base.join("in/x.designspace"));
    save_ufo(&ufo, "zz.one");
    std::fs::write(&file, designspace("../zzsecret-folder/A.ufo")).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": file}));
    let info = ufo.join("fontinfo.plist");
    let longer = std::fs::read_to_string(&info).unwrap() + "\n\n";
    std::fs::write(&info, longer).unwrap();
    assert_eq!(run(&mut s, "file.changedOnDisk", json!({}))["documents"].as_array().map(Vec::len), Some(1));
    let confined = confine(Some(&folders.roots), || run(&mut s, "file.changedOnDisk", json!({})));
    assert_eq!(confined["documents"], json!([]));
}

/// A request that guesses a path is not told whether a font is open from there.
#[test]
fn a_guessed_path_does_not_tell_what_is_open() {
    let folders = Folders::new("guess");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": folders.font()}));
    run(&mut s, "file.open", json!({"path": folders.outside("Other.glyphcraft")}));
    run(&mut s, "document.activate", json!({"index": 0}));
    let at = |name: &str| [folders.outside(name), folders.base.join("in/link").join(name)];
    for (open, absent) in at("Other.glyphcraft").into_iter().zip(at("Absent.glyphcraft")) {
        for (id, key) in [("document.activate", "path"), ("file.exportSettings", "document"), ("file.exportCheck", "document")] {
            let mut ask = |path: &PathBuf| confine(Some(&folders.roots), || told(&mut s, id, &json!({ key: path })));
            assert_eq!(ask(&open), ask(&absent), "{id}");
        }
    }
    assert_eq!(s.active().map(|d| d.id), Some(s.documents()[0].id));
    run(&mut s, "document.activate", json!({"path": folders.outside("Other.glyphcraft")}));
}

const PARTS: usize = 4;

#[test]
fn no_command_names_a_file_outside_to_a_confined_request_1() {
    walk(0);
}

#[test]
fn no_command_names_a_file_outside_to_a_confined_request_2() {
    walk(1);
}

#[test]
fn no_command_names_a_file_outside_to_a_confined_request_3() {
    walk(2);
}

#[test]
fn no_command_names_a_file_outside_to_a_confined_request_4() {
    walk(3);
}
