//! `file_access::command` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine_base::Result;
use glyphcraft_engine_base::cmd::FileAccess;
use glyphcraft_engine_base::cmd::FileParam;
use glyphcraft_engine_base::file_access::Access;
use glyphcraft_engine_base::file_access::AutomationRoots;
use glyphcraft_engine_base::file_access::command::*;
use serde_json::Value;
use serde_json::json;

/// `in` is both roots; `outside` is not.
fn roots(name: &str) -> (std::path::PathBuf, std::sync::Arc<AutomationRoots>) {
    let base = std::env::temp_dir().join(format!("glyphcraft-access-cmd-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("in")).unwrap();
    let inside = std::fs::canonicalize(base.join("in")).unwrap();
    let roots = AutomationRoots::new(Some(&inside), Some(&inside)).unwrap().unwrap();
    (inside, roots)
}

fn check(roots: &AutomationRoots, open: &[&str], f: &FileParam, mut value: Value) -> std::result::Result<Value, String> {
    let access = if f.access == FileAccess::Read { Access::Read } else { Access::Write };
    let mut checker = Checker { roots, open, left: MAX_PATHS, access, base: None, reads: Vec::new() };
    checker.value(f, &mut value).map(|()| value)
}

#[test]
fn table_items_keywords_and_open_documents() {
    let (inside, roots) = roots("forms");
    let file = |n: &str| inside.join(n).to_str().unwrap().to_string();
    let tables = FileParam::write("tables").tables();
    for refused in [
        json!(["head=/outside/x"]),
        json!("head=/outside/x"),
        json!(["GPOS,head=../x"]),
        json!([{"tag": "head", "file": "/outside"}]),
        json!([{"tag": "head", "from": {"font": "/outside.ttf"}}]),
        json!([7]),
        json!([["nested"]]),
    ] {
        assert!(check(&roots, &[], &tables, refused.clone()).is_err(), "{refused}");
    }
    let given = json!(["GPOS", format!("head={},cmap", file("h.bin")), {"tag": "name", "file": file("n.bin")}]);
    let checked = check(&roots, &[], &tables, given.clone()).unwrap();
    assert_eq!(checked, given, "paths inside the root are kept, absolute");

    let names = FileParam::read("namelist").keywords(&["nice"]);
    assert_eq!(check(&roots, &[], &names, json!("nice")).unwrap(), json!("nice"));
    assert!(check(&roots, &[], &names, json!("/etc/names")).unwrap_err().contains("outside the read root"));

    let doc = FileParam::read("a").document();
    let open = ["Untitled", "/elsewhere/A.glyphs"];
    for name in open {
        assert_eq!(check(&roots, &open, &doc, json!(name)).unwrap(), json!(name), "an open document is no file");
    }
    assert!(check(&roots, &open, &doc, json!("/elsewhere/B.glyphs")).is_err());
    assert!(check(&roots, &[], &FileParam::read("index"), json!(3)).unwrap_err().contains("cannot be checked as a path"));

    let table = FileParam::read("glyphTable").or_inline();
    let inline = json!([{"source": ".notdef", "output": ".notdef", "x": 0, "y": 0}]);
    assert_eq!(check(&roots, &[], &table, inline.clone()).unwrap(), inline, "inline entries hold no path");
    assert!(check(&roots, &[], &table, json!("/outside/table.txt")).is_err());
    let _ = std::fs::remove_dir_all(inside.parent().unwrap());
}

#[test]
fn commands_refused_whatever_their_parameters() {
    for id in INDIRECT_COMMANDS.iter().copied().chain([RECOVER_COMMAND]) {
        assert!(always_refused(id) && glyphcraft_engine::cmd::find_command(id).is_some(), "{id}");
    }
    // Refused only without `path`.
    assert!(!always_refused("script.saveActionSet"));
}

#[test]
fn hidden_places_are_named() {
    assert_eq!(implicit_place("file.save", &json!({})), Some(Implicit::Documents));
    assert_eq!(implicit_place("file.save", &json!({"path": "x"})), None);
    assert_eq!(implicit_place("project.save", &json!({"path": null})), Some(Implicit::ProjectFiles));
    assert_eq!(implicit_place("project.export", &json!({})), Some(Implicit::ProjectExports));
    assert_eq!(implicit_place("file.exportWithProfiles", &json!({"bySource": true})), Some(Implicit::Documents));
    assert_eq!(implicit_place("file.exportWithProfiles", &json!({"bySource": false})), None);
    assert!(matches!(implicit_place("script.saveActionSet", &json!({"name": "m"})), Some(Implicit::Hidden(_))));
    assert!(matches!(implicit_place("script.recordMacro", &json!({"action": "stop", "name": "m"})), Some(Implicit::Hidden(_))));
    assert_eq!(implicit_place("script.recordMacro", &json!({"action": "stop"})), None);
    assert!(matches!(implicit_place("app.recoverDocuments", &json!({})), Some(Implicit::Hidden(_))));
    assert_eq!(implicit_place("font.features.listSnippets", &json!({})), Some(Implicit::SnippetFolder(Access::Read)));
    assert_eq!(implicit_place("font.features.showSnippetFolder", &json!({})), Some(Implicit::SnippetFolder(Access::Write)));
    assert_eq!(implicit_place("font.features.insertSnippet", &json!({"folder": "/x"})), None);
}
