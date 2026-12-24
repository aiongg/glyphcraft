//! The texts of the files the feature code includes: changed beside the font, written when asked, and never outside the
//! folders that may be read and written.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    s.execute(id, &p).expect_err(id).to_string()
}

/// A saved font in the folder `font` of a fresh folder; its code includes `include`, and `font/rules.fea` holds a rule.
fn including(name: &str, include: &str) -> (Session, PathBuf) {
    let dir = glyphcraft_testkit::temp_dir(name).join("font");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.fea"), "sub a by b;\r\n").unwrap();
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": format!("include({include});")}));
    run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphcraft")}));
    (s, dir)
}

fn listed(s: &mut Session, include: &str) -> Value {
    run(s, "font.features.includedFiles", json!({"include": include}))["includes"][0].clone()
}

#[test]
fn a_changed_text_is_compiled_undone_and_written_with_its_line_ends() {
    let (mut s, dir) = including("includes-change", "rules.fea");
    let file = dir.join("rules.fea");
    let was = std::fs::read_to_string(&file).unwrap();
    assert_eq!(listed(&mut s, "rules.fea")["code"], "sub a by b;\n");
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub a by nothing;\n"}));
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], json!(false), "the compile reads the changed text");
    assert!(s.active().unwrap().modified());
    let e = refused(&mut s, "file.close", json!({}));
    assert!(e.contains("rules.fea"), "{e}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], json!(true));
    assert!(!s.active().unwrap().modified());

    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub a by b;\nsub b by a;\n"}));
    let reply = run(&mut s, "file.save", json!({}));
    assert_eq!((&reply["includedFilesUnsaved"], std::fs::read_to_string(&file).unwrap()), (&json!(["rules.fea"]), was));
    run(&mut s, "file.save", json!({"includedFiles": "write"}));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "sub a by b;\r\nsub b by a;\r\n");
    assert!(!s.active().unwrap().modified());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_changed_on_disk_is_not_overwritten_unasked() {
    let (mut s, dir) = including("includes-conflict", "rules.fea");
    let file = dir.join("rules.fea");
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\n"}));
    std::fs::write(&file, "# another program\n").unwrap();
    for (id, params) in [("font.features.writeIncluded", json!({})), ("file.save", json!({"includedFiles": "write"}))] {
        let e = refused(&mut s, id, params);
        assert!(e.contains("changed on disk"), "{e}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# another program\n");
    }
    let asked = run(&mut s, "file.questions", json!({"command": "file.save"}));
    let question = &asked["questions"][0];
    assert_eq!((&question["kind"], &question["includes"]), (&json!("includedFiles"), &json!([{"include": "rules.fea", "conflict": true}])));
    // The answer Write replaces what the question named.
    run(&mut s, "file.save", question["answers"][0]["params"].clone());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "sub b by a;\r\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_include_outside_the_folder_that_may_be_read_is_neither_shown_nor_written() {
    let (mut s, dir) = including("includes-outside", "../secret.fea");
    let secret = dir.parent().unwrap().join("secret.fea");
    std::fs::write(&secret, "sub a by b; # secret\n").unwrap();
    let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap().unwrap();
    confine(Some(&roots), || {
        let all = run(&mut s, "font.features.includedFiles", json!({}));
        let name = all["includes"][0]["include"].as_str().unwrap().to_string();
        let one = listed(&mut s, &name);
        assert!(one["unread"].is_string() && one["code"] == "", "{one}");
        assert!(!one.to_string().contains("# secret"), "{one}");
        refused(&mut s, "font.features.setIncluded", json!({"include": name, "code": "sub b by a;"}));
    });
    // Changed while it was allowed, it still is not written from inside.
    let name = run(&mut s, "font.features.includedFiles", json!({}))["includes"][0]["include"].as_str().unwrap().to_string();
    run(&mut s, "font.features.setIncluded", json!({"include": name, "code": "sub b by a;"}));
    confine(Some(&roots), || refused(&mut s, "font.features.writeIncluded", json!({})));
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "sub a by b; # secret\n");
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn a_save_into_another_folder_takes_the_files_along_as_changed() {
    let (mut s, dir) = including("includes-along", "parts/all.fea");
    let to = dir.parent().unwrap().join("moved");
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(&to).unwrap();
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::write(dir.join("parts/all.fea"), "include(../rules.fea);\r\n").unwrap();
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\n"}));
    let params = json!({"path": to.join("Font.glyphcraft")});
    let asked = run(&mut s, "file.questions", json!({"command": "file.saveAs", "params": params}));
    assert_eq!(asked["questions"], json!([]), "nothing is in the way");
    let reply = run(&mut s, "file.saveAs", params);
    assert_eq!(reply["includedFilesBrought"], json!(["parts/all.fea", "rules.fea"]), "{reply}");
    assert!(reply.get("warnings").is_none() && reply.get("includedFilesUnsaved").is_none(), "{reply}");
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    assert_eq!((read(to.join("parts/all.fea")), read(to.join("rules.fea"))), ("include(../rules.fea);\r\n".into(), "sub b by a;\r\n".into()));
    assert_eq!(read(dir.join("rules.fea")), "sub a by b;\r\n", "the old file stays as it was");
    assert!(!s.active().unwrap().modified());
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], json!(true));
    // Undo goes on with the new file.
    run(&mut s, "edit.undo", json!({}));
    let file = listed(&mut s, "rules.fea");
    assert_eq!((&file["changed"], &file["code"]), (&json!(true), &json!("sub a by b;\n")), "{file}");
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn an_include_outside_the_fonts_folder_stays_and_is_named_after_a_save_elsewhere() {
    let (mut s, dir) = including("includes-stay", "../shared.fea");
    let base = dir.parent().unwrap().to_path_buf();
    std::fs::write(base.join("shared.fea"), "sub a by b;\n").unwrap();
    let to = base.join("far/away");
    std::fs::create_dir_all(&to).unwrap();
    let reply = run(&mut s, "file.saveAs", json!({"path": to.join("Font.glyphcraft")}));
    assert_eq!(reply["includedFilesLeft"][0]["include"], "../shared.fea", "{reply}");
    assert!(reply["warnings"][0].as_str().unwrap().contains("../shared.fea"), "{reply}");
    assert!(to.join("Font.glyphcraft").exists() && !base.join("far/shared.fea").exists());
    // From a folder beside the first the code finds the same file.
    let (mut s, _) = including("includes-stay", "../shared.fea");
    std::fs::create_dir_all(base.join("beside")).unwrap();
    let reply = run(&mut s, "file.saveAs", json!({"path": base.join("beside/Font.glyphcraft")}));
    assert!(reply.get("includedFilesLeft").is_none(), "{reply}");
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_different_file_in_the_way_is_replaced_only_when_the_answer_says_so() {
    for replace in [false, true] {
        let (mut s, dir) = including("includes-taken", "rules.fea");
        let to = dir.parent().unwrap().join("taken");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("rules.fea"), "# theirs\n").unwrap();
        run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\n"}));
        let params = json!({"path": to.join("Font.glyphcraft")});
        let asked = run(&mut s, "file.questions", json!({"command": "file.saveAs", "params": params}));
        let question = &asked["questions"][0];
        assert_eq!(question["includes"], json!([{"include": "rules.fea", "conflict": false, "taken": true}]), "{asked}");
        let reply = run(&mut s, "file.saveAs", if replace { question["answers"][0]["params"].clone() } else { params });
        let there = std::fs::read_to_string(to.join("rules.fea")).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("rules.fea")).unwrap(), "sub a by b;\r\n");
        if replace {
            assert_eq!((there.as_str(), s.active().unwrap().modified()), ("sub b by a;\r\n", false), "{reply}");
        } else {
            assert_eq!((there.as_str(), &reply["includedFilesUnsaved"]), ("# theirs\n", &json!(["rules.fea"])), "{reply}");
            let file = listed(&mut s, "rules.fea");
            assert_eq!((&file["code"], &file["conflict"]), (&json!("sub b by a;\n"), &json!(true)), "the change stays, unsaved");
        }
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}

#[test]
fn files_that_include_each_other_go_along_once() {
    let (mut s, dir) = including("includes-loop", "rules.fea");
    std::fs::write(dir.join("rules.fea"), "include(more.fea);\n").unwrap();
    std::fs::write(dir.join("more.fea"), "include(rules.fea);\n").unwrap();
    let to = dir.parent().unwrap().join("moved");
    std::fs::create_dir_all(&to).unwrap();
    let reply = run(&mut s, "file.saveAs", json!({"path": to.join("Font.glyphcraft")}));
    assert_eq!(reply["includedFilesBrought"], json!(["rules.fea", "more.fea"]), "{reply}");
    assert!(to.join("more.fea").exists());
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}
