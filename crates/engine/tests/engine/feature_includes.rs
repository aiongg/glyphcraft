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

/// A renaming that is not to change the feature code leaves the files it includes as they are, and says which of them keep
/// the old name, by the text they have here.
#[test]
fn a_rename_names_the_included_files_that_keep_the_old_name() {
    let (mut s, dir) = including("includes-rename", "rules.fea");
    let file = dir.join("rules.fea");
    let was = std::fs::read(&file).unwrap();
    let ask = |code: bool| json!({"glyph": "a", "newName": "a.x", "updateInfo": false, "updateFeatureCode": code, "dryRun": true});
    let kept = |r: &Value, place: &str| r["stillUsed"].as_array().unwrap().contains(&json!({"name": "a", "place": place}));
    for code in [false, true] {
        let r = run(&mut s, "glyph.rename", ask(code));
        let changed = r["updated"].as_array().unwrap().contains(&json!({"name": "a", "place": "included file `rules.fea`, line 1"}));
        assert_eq!((kept(&r, "included file `rules.fea`, line 1"), changed), (!code, code), "{r}");
    }
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\n# a\nsub a by b;\n"}));
    let mut params = ask(false);
    params["dryRun"] = json!(false);
    let r = run(&mut s, "glyph.rename", params.clone());
    assert!(kept(&r, "included file `rules.fea`, lines 1, 3"), "{r}");
    assert_eq!(std::fs::read(&file).unwrap(), was);
    let said = run(&mut s, "commands.describeResult", json!({"command": "glyph.rename", "params": params, "reply": r}));
    let text = said["notice"]["text"].as_str().unwrap();
    assert!(text.starts_with("Rename Glyph: old names still in use: ") && text.contains("a (included file `rules.fea`, lines 1, 3)"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_rename_changes_the_included_files_with_the_font_and_save_writes_them() {
    let (mut s, dir) = including("includes-rewrite", "rules.fea");
    let file = dir.join("rules.fea");
    run(&mut s, "glyph.rename", json!({"glyph": "a", "newName": "a.x", "updateInfo": false, "updateFeatureCode": true}));
    assert_eq!(listed(&mut s, "rules.fea")["code"], "sub a.x by b;\n");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(listed(&mut s, "rules.fea")["code"], "sub a by b;\n");
    assert!(!s.active().unwrap().modified());
    run(&mut s, "edit.redo", json!({}));
    // A copy away from the session, as the checks have it, reads the changed text too.
    let mut away = Session::from(s.detached().unwrap().session());
    assert_eq!(listed(&mut away, "rules.fea")["code"], "sub a.x by b;\n");
    run(&mut s, "file.save", json!({"includedFiles": "write"}));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "sub a.x by b;\r\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_code_of_a_feature_is_its_shared_blocks_and_then_its_entry() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addPrefix", json!({"code": "feature liga { sub a by b; } liga;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by f_i;"}));
    let r = run(&mut s, "font.features.rules", json!({"feature": "liga", "included": true}));
    assert_eq!(r["code"], "feature liga { sub a by b; } liga;\n\nfeature liga {\nsub f i by f_i;\n} liga;");
}

#[test]
fn the_rules_of_a_file_are_those_of_its_changed_text() {
    let (mut s, dir) = including("includes-rules", "rules.fea");
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\nsub a by b;\n"}));
    let mut rules = || run(&mut s, "font.features.rules", json!({"included": true}))["rules"].as_array().unwrap().len();
    assert_eq!(rules(), 2);
    std::fs::remove_file(dir.join("rules.fea")).unwrap();
    assert_eq!(rules(), 2, "its text stays with the font while the file is gone");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The exported file holds the code of included files, with what was changed in them here, or says that it needs them.
#[test]
fn an_exported_feature_file_stands_on_its_own_or_names_what_it_needs() {
    let (mut s, dir) = including("includes-export", "rules.fea");
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\n"}));
    let whole = run(&mut s, "file.exportFeatures", json!({}));
    let text = whole["text"].as_str().unwrap();
    assert!(text.contains("sub b by a;") && !text.contains("include"), "{text}");
    assert_eq!((&whole["includes"], &whole["dependsOn"], &whole["warnings"]), (&json!(["rules.fea"]), &json!([]), &json!([])));

    let kept = run(&mut s, "file.exportFeatures", json!({"includes": "keep"}));
    assert!(kept["text"].as_str().unwrap().contains("include(rules.fea);"), "{kept}");
    assert_eq!(kept["dependsOn"], json!(["rules.fea"]));
    assert!(kept["warnings"][0].as_str().unwrap().contains("rules.fea"), "{kept}");

    run(&mut s, "edit.undo", json!({}));
    std::fs::remove_file(dir.join("rules.fea")).unwrap();
    let e = refused(&mut s, "file.exportFeatures", json!({"path": dir.join("out.fea")}));
    assert!(e.contains("rules.fea") && !dir.join("out.fea").exists(), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A block in an included file is not the font's to replace: the reply names the file, and both apply.
#[test]
fn a_feature_in_an_included_file_is_not_replaced_by_an_import() {
    let (mut s, dir) = including("includes-import", "rules.fea");
    std::fs::write(dir.join("case.fea"), "feature case {\n  sub a by b;\n} case;\n").unwrap();
    run(&mut s, "font.features.addPrefix", json!({"name": "Files", "code": "include(case.fea);"}));
    let r = run(&mut s, "file.importFeatures", json!({"text": "feature case { sub b by a; } case;", "onSameTag": "replace"}));
    assert_eq!(r["sameTags"], json!([{"tag": "case", "entry": false, "sharedCode": true, "file": "case.fea"}]));
    assert_eq!((&r["replaced"], &r["sharedTags"]), (&json!([]), &json!(["case"])));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The font's own export holds the text of the files and nothing of what is turned off, or, with the include statements kept, the
/// files beside it are read again. Either way it brings in nothing, and the font goes on following its files.
#[test]
fn an_export_of_the_font_brings_nothing_in_whatever_its_code_includes() {
    let (mut s, dir) = including("includes-round-trip", "rules.fea");
    std::fs::write(dir.join("lookups.fea"), "lookup L {\n  sub a by b;\n} L;\nfeature calt {\n  lookup L;\n} calt;\n").unwrap();
    run(&mut s, "font.features.addPrefix", json!({"name": "Files", "code": "include(lookups.fea);"}));
    s.edit("a feature that is turned off", |font| {
        let features = std::sync::Arc::make_mut(&mut font.features);
        let mut off = features.features[0].clone();
        (off.code, off.disabled) = ("sub b by a;".into(), true);
        features.features.push(off);
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().features.clone();
    let file = dir.join("out.fea");
    for includes in ["inline", "keep"] {
        run(&mut s, "file.exportFeatures", json!({"path": file, "includes": includes}));
        let r = run(&mut s, "file.importFeatures", json!({"file": file, "onSameTag": "ask"}));
        assert_eq!((r.get("counts"), &r["sameTags"]), (Some(&json!({"prefixes": 0, "classes": 0, "features": 0})), &json!([])), "{includes}");
        assert_eq!(s.font().unwrap().features, before, "{includes}");
    }
    let r = run(&mut s, "file.importFeatures", json!({"text": "feature liga { sub b by b; } liga;", "onSameTag": "ask"}));
    assert_eq!(r["sameTags"], json!([{"tag": "liga", "entry": true, "sharedCode": false, "file": "rules.fea"}]), "it names the file");
    run(&mut s, "file.importFeatures", json!({"text": "feature liga { sub b by b; } liga;", "onSameTag": "replace"}));
    let features = s.font().unwrap().features.clone();
    let left: Vec<(&str, bool)> = features.features.iter().map(|entry| (entry.code.trim(), entry.disabled)).collect();
    assert_eq!(left, [("sub b by b;", false), ("sub b by a;", true)], "what is turned off stays");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Whatever the code is written with, the font knows its own export for every master, and the form a UFO holds, with and without
/// the text of included files; and code with one other value in it is other code.
#[test]
fn the_font_knows_its_code_in_every_form_and_for_every_master() {
    use glyphcraft_engine::model::{Axis, Features, Font, Glyph, GlyphTable, NumberDef, Snippet, feature_text};
    use std::sync::Arc;
    let entry = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Default::default() };
    let off = |name: &str, code: &str| Snippet { disabled: true, ..entry(name, code) };
    let of = |prefixes: Vec<Snippet>, classes: Vec<Snippet>, features: Vec<Snippet>| Features { prefixes, classes, features };
    // The code, whether the masters give different texts, and whether it includes files.
    let table = [
        (
            "as it is",
            false,
            false,
            of(vec![entry("Lookups", "lookup L {\n  sub a by b;\n} L;")], vec![entry("Small", "a b")], vec![entry("liga", "sub @Small by c;")]),
        ),
        (
            "turned off",
            false,
            false,
            of(
                vec![entry("On", "lookup L { sub a by b; } L;"), off("Off", "lookup M { sub b by a; } M;")],
                vec![entry("Small", "a b"), off("Large", "A B")],
                vec![entry("liga", "sub a by b;"), off("liga", "sub b by a;"), off("case", "sub a by c;")],
            ),
        ),
        ("a number", true, false, of(vec![], vec![], vec![entry("kern", "pos a b $gap;"), entry("liga", "sub a by b;")])),
        ("a list of glyphs", false, false, of(vec![], vec![entry("Found", "$[name endswith \".sc\"]")], vec![entry("liga", "sub @Found by b;")])),
        ("a variable value", true, false, of(vec![], vec![], vec![entry("kern", "pos a b 10 (wght:700) 20;")])),
        ("a condition", true, false, of(vec![], vec![], vec![entry("rlig", "sub a by c;\ncondition 600 < wght;\nsub a by b;")])),
        (
            "an extension block",
            false,
            false,
            of(vec![entry("Forms", "feature calt useExtension {\n  sub a by b;\n} calt;")], vec![], vec![entry("liga", "sub b by a;")]),
        ),
        ("files", false, true, of(vec![entry("Files", "include(lookups.fea);")], vec![], vec![entry("liga", "include(rules.fea);")])),
        (
            "a file beside a value",
            true,
            true,
            of(vec![entry("Files", "include(lookups.fea);")], vec![], vec![entry("kern", "pos a b 10 (wght:700) 20;")]),
        ),
    ];
    for (name, differs, files, code) in table {
        let dir = glyphcraft_testkit::temp_dir("includes-every-form").join("font");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rules.fea"), "sub a by b;\n").unwrap();
        std::fs::write(dir.join("lookups.fea"), "lookup N {\n  sub a by b;\n} N;\nfeature case {\n  lookup N;\n} case;\n").unwrap();
        let mut font = Font::new("Forms Sans");
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        font.numbers = vec![NumberDef { name: "gap".into(), ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        (masters[0].location, masters[0].number_values) =
            (glyphcraft_model::PerAxis::as_read(vec![400.0]), glyphcraft_model::Keyed::as_read(vec![-100.0]));
        for (id, place, gap) in [("m02", 550.0, 0.0), ("m03", 700.0, 100.0)] {
            let mut other = masters[0].clone();
            (other.id, other.name, other.location, other.number_values) =
                (id.into(), id.into(), glyphcraft_model::PerAxis::as_read(vec![place]), glyphcraft_model::Keyed::as_read(vec![gap]));
            masters.push(other);
        }
        let masters: Vec<String> = masters.iter().map(|master| master.id.to_string()).collect();
        let drawn_in_all = |glyph: &Arc<Glyph>| {
            let mut glyph = Glyph::clone(glyph);
            for id in ["m02", "m03"] {
                let mut layer = glyph.layers[0].clone();
                (layer.id, layer.master) = (id.into(), id.into());
                glyph.layers.push(layer);
            }
            Arc::new(glyph)
        };
        font.glyphs = GlyphTable::from_glyphs(font.glyphs.iter().map(drawn_in_all).collect());
        font.features = Arc::new(code);
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        run(&mut s, "glyph.newGlyph", json!({"name": "a.sc"}));
        run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphcraft")}));
        let before = s.font().unwrap().features.clone();

        let file = dir.join("out.fea");
        let mut texts = Vec::new();
        for master in &masters {
            for includes in ["inline", "keep"] {
                run(&mut s, "file.exportFeatures", json!({"path": file, "master": master, "includes": includes}));
                texts.push((format!("{name}, {master}, {includes}"), std::fs::read_to_string(&file).unwrap()));
            }
        }
        assert_eq!(texts[0].1 != texts[4].1, differs, "{name}: the first and the last master");
        assert_eq!(texts[0].1 != texts[1].1, files, "{name}: with and without files");
        texts.push((format!("{name}, as a UFO holds it"), feature_text::write(&before)));
        for (form, text) in &texts {
            std::fs::write(&file, text).unwrap();
            let r = run(&mut s, "file.importFeatures", json!({"file": file, "onSameTag": "ask"}));
            let nothing = json!({"prefixes": 0, "classes": 0, "features": 0});
            assert_eq!((r.get("counts"), &r["sameTags"]), (Some(&nothing), &json!([])), "{form}: {text}");
            assert_eq!(s.font().unwrap().features, before, "{form}");
        }
        let changed =
            texts[4].1.replacen("sub a by b;", "sub a by d;", 1).replacen("pos a b 20;", "pos a b 25;", 1).replacen("pos a b 100;", "pos a b 25;", 1);
        if changed != texts[4].1 {
            let r = run(&mut s, "file.importFeatures", json!({"text": changed}));
            assert_ne!(r["counts"], json!({"prefixes": 0, "classes": 0, "features": 0}), "{name}: {changed}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// A font that is not saved has no folder its files could lie in.
#[test]
fn an_export_that_cannot_read_the_files_says_how_it_can_be_written() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(rules.fea);"}));
    let e = refused(&mut s, "file.exportFeatures", json!({}));
    assert!(e.contains("save the font") && e.contains("keep"), "{e}");
    run(&mut s, "file.exportFeatures", json!({"includes": "keep"}));
}

/// The compiler goes on to the next file of that name too.
#[cfg(unix)]
#[test]
fn the_rules_of_a_file_that_may_not_be_read_are_those_of_the_next_one_of_its_name() {
    let (mut s, dir) = including("includes-rules-refused", "parts/all.fea");
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::write(dir.join("parts/all.fea"), "include(rules.fea);\n").unwrap();
    let secret = dir.parent().unwrap().join("secret.fea");
    std::fs::write(&secret, "sub a by b;\n").unwrap();
    std::fs::remove_file(dir.join("rules.fea")).unwrap();
    std::os::unix::fs::symlink(&secret, dir.join("rules.fea")).unwrap();
    let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap().unwrap();
    confine(Some(&roots), || {
        refused(&mut s, "font.features.rules", json!({"included": true}));
        std::fs::write(dir.join("parts/rules.fea"), "sub a by b;\nsub b by a;\n").unwrap();
        let rules = run(&mut s, "font.features.rules", json!({"included": true}));
        assert_eq!(rules["rules"].as_array().unwrap().len(), 2, "{rules}");
    });
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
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

/// What the commands that follow includes say to a request confined to the folder `dir`. The import is one of
/// `dir/main.fea`, into another font.
#[cfg(unix)]
fn told(s: &mut Session, dir: &std::path::Path, name: &str) -> Vec<String> {
    let roots = AutomationRoots::new(Some(dir), Some(dir)).unwrap().unwrap();
    let say = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).map_or_else(|e| e.to_string(), |v| v.to_string());
    confine(Some(&roots), || {
        vec![
            say(s, "font.features.compile", json!({})),
            say(s, "font.features.includedFiles", json!({})),
            say(s, "font.features.includedFiles", json!({"include": name})),
            say(s, "font.features.rules", json!({"included": true})),
            say(&mut Session::with_document(), "file.importFeatures", json!({"file": dir.join("main.fea")})),
        ]
    })
}

/// Whatever is at a place outside the read root, or behind a link that leads there, a request gets the replies it gets
/// when nothing is there.
#[cfg(unix)]
#[test]
fn a_request_does_not_learn_what_is_outside_the_folder_it_may_read() {
    use std::os::unix::fs::symlink;
    let states = ["nothing", "file", "not text", "folder", "link"];
    // The last one names a file that may be read, by way of a folder that may not.
    let names = ["../away", "../away/x.fea", "link", "link/x.fea", "../away/../font/rules.fea"];
    // The code names it itself, or through a file in a folder of its own, where it is looked for in both folders.
    for (i, (name, nested)) in names.into_iter().flat_map(|name| [(name, false), (name, true)]).enumerate() {
        let first = if nested { "parts/all.fea" } else { name };
        let (mut s, dir) = including(&format!("includes-untold-{i}"), first);
        std::fs::write(dir.join("main.fea"), format!("feature liga {{\n  include({first});\n}} liga;\n")).unwrap();
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(dir.join("parts/all.fea"), format!("include({name});\n")).unwrap();
        let away = dir.parent().unwrap().join("away");
        let other = dir.parent().unwrap().join("other.fea");
        std::fs::write(&other, "sub a by b;\n").unwrap();
        symlink(&away, dir.join(if nested { "parts/link" } else { "link" })).unwrap();
        // The first compile is not a kept one, as every later one is.
        told(&mut s, &dir, name);
        let nothing = told(&mut s, &dir, name);
        for state in states {
            match state {
                "file" => std::fs::write(&away, "sub a by b;\n").unwrap(),
                "not text" => std::fs::write(&away, [0xff, 0xfe, 0x80]).unwrap(),
                "folder" => {
                    std::fs::create_dir(&away).unwrap();
                    std::fs::write(away.join("x.fea"), "sub a by b;\n").unwrap();
                }
                "link" => symlink(&other, &away).unwrap(),
                _ => {}
            }
            assert_eq!(told(&mut s, &dir, name), nothing, "{name}, {nested}, {state}");
            match state {
                "folder" => std::fs::remove_dir_all(&away).unwrap(),
                "nothing" => {}
                _ => std::fs::remove_file(&away).unwrap(),
            }
        }
        for reply in &nothing {
            assert!(!reply.replace(name, "").contains("away"), "{name}: {reply}");
            assert_eq!(reply.contains("not found, or may not be read"), !name.ends_with("rules.fea"), "{name}: {reply}");
        }
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}

/// The person at the window is told what is wrong, and a compile kept for the one is not given to the other: also of an
/// absolute path, which is not looked for, and of a font without a file, whose code has no folder to look in.
#[test]
fn a_person_is_told_that_an_included_file_is_not_there() {
    let (mut s, dir) = including("includes-exact", "../away.fea");
    let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap().unwrap();
    let mut unsaved = Session::with_document();
    run(&mut unsaved, "font.features.addFeature", json!({"tag": "liga", "code": "include(away.fea);"}));
    let (mut absolute, of_absolute) = including("includes-exact-absolute", "/away.fea");
    for (s, of) in [(&mut unsaved, "no folder"), (&mut absolute, "absolute")] {
        let mut compile = || run(s, "font.features.compile", json!({}))["diagnostics"].to_string();
        for _ in 0..2 {
            let asked = confine(Some(&roots), &mut compile);
            assert!(asked.contains("or may not be read"), "{of}: {asked}");
            let exact = compile();
            assert!(exact.contains("not found") && !exact.contains("or may not be read"), "{of}: {exact}");
        }
    }
    std::fs::remove_dir_all(of_absolute.parent().unwrap()).unwrap();
    let compile = |s: &mut Session| run(s, "font.features.compile", json!({}))["diagnostics"].to_string();
    let asked = |s: &mut Session| confine(Some(&roots), || compile(s));
    let hedged = "or may not be read";
    assert!(asked(&mut s).contains(hedged));
    let exact = compile(&mut s);
    assert!(exact.contains("not found") && !exact.contains(hedged), "{exact}");
    assert!(asked(&mut s).contains(hedged));
    assert!(refused(&mut s, "font.features.rules", json!({"included": true})).contains("does not exist"));
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// The name of a file that was not read can go through a folder outside. The save finds the file at its new place, or
/// not, whether that folder is there or not.
#[test]
fn a_save_elsewhere_does_not_tell_of_a_folder_outside() {
    let saved = |there: bool| {
        let (mut s, dir) = including("includes-along-untold", "../../away/../font/x.fea");
        std::fs::write(dir.join("x.fea"), "sub a by b;\n").unwrap();
        std::fs::create_dir_all(dir.join("next")).unwrap();
        if there {
            std::fs::create_dir_all(dir.parent().unwrap().join("away")).unwrap();
        }
        let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap().unwrap();
        // The new file would have an include, which an agent does not add.
        let reply = confine(Some(&roots), || s.execute("file.saveAs", &json!({"path": dir.join("next/Font.glyphcraft")})));
        assert!(!dir.join("next/Font.glyphcraft").exists());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
        reply.unwrap_err().to_string()
    };
    let without = saved(false);
    assert!(without.contains("adds no include"), "{without}");
    assert_eq!(saved(true), without);
}

/// The font lies outside, and its code names a file inside through the font's folder: the save does not tell what is at
/// the place of that folder, as long as no link there leads inside.
#[cfg(unix)]
#[test]
fn a_save_elsewhere_does_not_tell_what_became_of_the_folder_the_font_was_in() {
    let saved = |state: &str| {
        let (mut s, dir) = including("includes-from-outside", "../moved/rules.fea");
        let base = dir.parent().unwrap().to_path_buf();
        let to = base.join("moved");
        std::fs::create_dir_all(to.join("a")).unwrap();
        std::fs::create_dir_all(base.join("other/font")).unwrap();
        std::fs::write(to.join("rules.fea"), "sub a by b;\n").unwrap();
        if state != "folder" {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        match state {
            "file" => std::fs::write(&dir, "").unwrap(),
            "link" => std::os::unix::fs::symlink(base.join("other/font"), &dir).unwrap(),
            "link to nothing" => std::os::unix::fs::symlink(base.join("gone"), &dir).unwrap(),
            _ => {}
        }
        let roots = AutomationRoots::new(Some(&to), Some(&to)).unwrap().unwrap();
        let reply = confine(Some(&roots), || {
            let params = json!({"path": to.join("a/Font.glyphcraft")});
            let asked = run(&mut s, "file.questions", json!({"command": "file.saveAs", "params": params}));
            let refused = s.execute("file.saveAs", &params).unwrap_err().to_string();
            assert!(!to.join("a/Font.glyphcraft").exists(), "{state}");
            (asked, refused)
        });
        std::fs::remove_dir_all(&base).unwrap();
        reply
    };
    let before = saved("folder");
    assert!(before.1.contains("include(../moved/rules.fea)"), "{before:?}");
    for state in ["nothing", "file", "link", "link to nothing"] {
        assert_eq!(saved(state), before, "{state}");
    }
}

/// A font that may be written and not read is saved in place: nothing went anywhere, so no file is named as left behind.
#[test]
fn a_save_in_place_leaves_no_file_behind_also_where_nothing_may_be_read() {
    let (mut s, dir) = including("includes-in-place", "rules.fea");
    // The font is opened by the path a request gets for it, with links followed.
    let dir = dir.canonicalize().unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphcraft"), "force": true}));
    let read = dir.parent().unwrap().join("read");
    std::fs::create_dir_all(&read).unwrap();
    let roots = AutomationRoots::new(Some(&read), Some(&dir)).unwrap().unwrap();
    for file in ["Font.glyphcraft", "Font.designspace", "Font.designspace"] {
        let params = json!({"path": dir.join(file), "force": true});
        if file == "Font.designspace" && s.active().unwrap().path.as_deref() != Some(dir.join(file).as_path()) {
            run(&mut s, "file.saveAs", params);
            continue;
        }
        let reply = confine(Some(&roots), || run(&mut s, "file.saveAs", params));
        assert!(reply["includedFilesLeft"].is_null(), "{file}: {reply}");
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// A text changed while its file might be read waits for it still: what became of the file since is not told.
#[test]
fn a_request_does_not_learn_whether_a_file_it_may_not_read_changed() {
    let (mut s, dir) = including("includes-untold", "../secret.fea");
    let secret = dir.parent().unwrap().join("secret.fea");
    std::fs::write(&secret, "sub a by b;\n").unwrap();
    run(&mut s, "font.features.setIncluded", json!({"include": "../secret.fea", "code": "sub b by a;\n"}));
    let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap().unwrap();
    let mut asked = || confine(Some(&roots), || run(&mut s, "file.questions", json!({"command": "file.save"}))["questions"][0]["includes"].clone());
    let before = asked();
    assert_eq!(before.as_array().map(Vec::len), Some(1), "{before}");
    std::fs::write(&secret, "# another program\n").unwrap();
    assert_eq!(asked(), before);
    std::fs::remove_file(&secret).unwrap();
    assert_eq!(asked(), before);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// What the commands about changed texts say to a request confined to the folder `dir` of the changed file it is told is
/// called `name`. The file is never written.
#[cfg(unix)]
fn told_of_changed(s: &mut Session, dir: &std::path::Path, name: &str) -> Vec<String> {
    let roots = AutomationRoots::new(Some(dir), Some(dir)).unwrap().unwrap();
    confine(Some(&roots), || {
        let next = json!({"path": dir.join("next/Font.glyphcraft")});
        let mut out: Vec<String> = [("file.save", json!({})), ("file.saveAs", next)]
            .into_iter()
            .map(|(command, params)| {
                let asked = run(s, "file.questions", json!({"command": command, "params": params}));
                assert_eq!(asked["questions"][0]["includes"][0]["include"], name, "{asked}");
                asked.to_string()
            })
            .collect();
        let unsaved = run(s, "file.save", json!({}))["includedFilesUnsaved"].clone();
        assert_eq!(unsaved, json!([name]));
        out.push(unsaved.to_string());
        for (id, params) in [
            ("file.save", json!({"includedFiles": "write"})),
            ("file.save", json!({"includedFiles": "write", "replaceIncluded": [name]})),
            ("file.close", json!({})),
            ("font.features.writeIncluded", json!({})),
            ("font.features.writeIncluded", json!({"includes": [name], "force": true})),
        ] {
            let e = refused(s, id, params);
            assert!(e.contains(name), "{id}: {e}");
            out.push(e);
        }
        out.push(refused(s, "font.features.setIncluded", json!({"include": name, "code": "# theirs\n"})));
        out.push(run(s, "font.features.includedFiles", json!({})).to_string());
        out
    })
}

/// A changed text can wait for a file outside the read root, or behind a link that leads there. A request gets the name
/// the code it may read has for it, and the same replies whatever is outside.
#[cfg(unix)]
#[test]
fn a_request_does_not_learn_what_is_behind_a_changed_text() {
    use std::os::unix::fs::symlink;
    // The statement in the code, the link and where it leads, the name of the changed file and what a request is told.
    let cases = [
        ("link.fea", "link.fea", "private/real.fea", "link.fea", "link.fea"),
        ("link/real.fea", "link", "private", "link/real.fea", "link/real.fea"),
        ("../private/real.fea", "unused", "private", "../private/real.fea", "../private/real.fea"),
        // Named in an included file, and found beside that.
        ("parts/all.fea", "parts/link.fea", "private/real.fea", "parts/link.fea", "link.fea"),
        // Named only in a file outside.
        ("link.fea", "link.fea", "private/real.fea", "../private/deep.fea", "an included file that may not be read"),
    ];
    for (i, (include, link, to, changed, name)) in cases.into_iter().enumerate() {
        let (mut s, dir) = including(&format!("includes-hidden-{i}"), include);
        let base = dir.parent().unwrap().to_path_buf();
        let private = base.join("private");
        let clear = || {
            let _ = std::fs::remove_dir_all(&private).or_else(|_| std::fs::remove_file(&private));
        };
        let fill = |text: &str| {
            std::fs::create_dir_all(&private).unwrap();
            std::fs::write(private.join("real.fea"), format!("include(../private/deep.fea);\n{text}")).unwrap();
            std::fs::write(private.join("deep.fea"), text).unwrap();
        };
        clear();
        fill("sub a by b;\n");
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::create_dir_all(dir.join("next")).unwrap();
        std::fs::write(dir.join("parts/all.fea"), "include(link.fea);\n").unwrap();
        symlink(base.join(to), dir.join(link)).unwrap();
        run(&mut s, "font.features.setIncluded", json!({"include": changed, "code": "# mine\n"}));
        let before = told_of_changed(&mut s, &dir, name);
        for reply in &before {
            let rest = reply.replace(name, "");
            assert!(!["private", "real.fea", "deep"].iter().any(|word| rest.contains(word)), "{changed}: {reply}");
        }
        for state in ["another text", "nothing", "no folder", "a file for the folder", "links", "folders", "links to nothing"] {
            clear();
            match state {
                "another text" => fill("# another program\n"),
                "nothing" => std::fs::create_dir(&private).unwrap(),
                "a file for the folder" => std::fs::write(&private, "sub a by b;\n").unwrap(),
                "folders" => ["real.fea", "deep.fea"].iter().for_each(|f| std::fs::create_dir_all(private.join(f)).unwrap()),
                "links" | "links to nothing" => {
                    std::fs::create_dir(&private).unwrap();
                    let other = if state == "links" { base.join("other.fea") } else { base.join("gone.fea") };
                    std::fs::write(base.join("other.fea"), "sub a by b;\n").unwrap();
                    ["real.fea", "deep.fea"].iter().for_each(|f| symlink(&other, private.join(f)).unwrap());
                }
                _ => {}
            }
            assert_eq!(told_of_changed(&mut s, &dir, name), before, "{changed}, {state}");
        }
        // The person is told where it is.
        clear();
        fill("sub a by b;\n");
        let asked = run(&mut s, "file.questions", json!({"command": "file.save"}));
        assert_eq!(asked["questions"][0]["includes"][0]["include"], changed, "{asked}");
        std::fs::remove_dir_all(&base).unwrap();
    }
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
    run(&mut s, "font.features.setIncluded", json!({"include": "../shared.fea", "code": "# changed\n"}));
    let reply = run(&mut s, "file.saveAs", json!({"path": to.join("Font.glyphcraft")}));
    assert_eq!(reply["includedFilesLeft"][0]["include"], "../shared.fea", "{reply}");
    assert!(reply["warnings"][0].as_str().unwrap().contains("../shared.fea"), "{reply}");
    assert!(to.join("Font.glyphcraft").exists() && !base.join("far/shared.fea").exists());
    // The change stays with the old file, and the next save says that this font does not read it.
    let asked = run(&mut s, "file.questions", json!({"command": "file.save"}));
    let old = base.join("shared.fea").canonicalize().unwrap();
    assert_eq!(asked["questions"][0]["includes"], json!([{"include": old, "conflict": false, "elsewhere": true}]), "{asked}");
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

/// The text of `rules.fea` in the sequences below.
fn letter(text: &str) -> &str {
    text.trim().trim_start_matches("# ")
}

/// Rows of the rules in `include_files.rs`: what is done with the file, then the text the document has for it, whether it
/// is changed and in conflict, and what the file holds. It holds A at first.
#[test]
fn a_text_is_told_from_the_file_after_any_sequence_of_edits_writes_undo_and_saves() {
    type Row<'a> = (&'a [&'a str], (&'a str, bool, bool, &'a str));
    let rows: [Row; 23] = [
        (&["edit B", "write", "undo"], ("A", true, false, "B")),
        (&["edit B", "write", "undo", "write", "redo"], ("B", true, false, "A")),
        (&["edit B", "theirs C", "undo"], ("C", false, false, "C")),
        (&["edit B", "theirs C", "undo", "redo"], ("B", true, true, "C")),
        (&["edit B", "write", "theirs C", "edit D"], ("D", true, false, "C")),
        // Begun from the text the file had at first: "begun".
        (&["theirs C", "begun D"], ("D", true, true, "C")),
        (&["theirs C", "begun D", "undo"], ("C", false, false, "C")),
        (&["theirs C", "begun D", "undo", "redo"], ("D", true, true, "C")),
        (&["theirs C", "begun D", "undo", "edit E"], ("E", true, false, "C")),
        (&["theirs C", "begun D", "edit E"], ("E", true, true, "C")),
        (&["theirs C", "begun D", "theirs D"], ("D", true, false, "D")),
        (&["theirs C", "begun D", "away"], ("D", false, false, "D")),
        // Into another folder.
        (&["edit B", "write", "theirs C", "away"], ("C", false, false, "C")),
        (&["edit B", "write", "theirs C", "away", "undo"], ("A", true, true, "C")),
        (&["edit B", "undo", "theirs C", "away"], ("C", false, false, "C")),
        (&["edit B", "undo", "theirs C", "away", "redo"], ("B", true, true, "C")),
        (&["edit B", "theirs C", "away"], ("B", false, false, "B")),
        (&["edit B", "write", "away", "undo"], ("A", true, false, "B")),
        (&["edit B", "away", "theirs C"], ("C", false, false, "C")),
        // Commands that fail.
        (&["edit B", "refused"], ("B", true, false, "A")),
        (&["edit B", "refused", "undo"], ("A", false, false, "A")),
        (&["edit B", "batch"], ("B", true, false, "A")),
        (&["batch"], ("A", false, false, "A")),
    ];
    for (i, (steps, expected)) in rows.into_iter().enumerate() {
        let (mut s, dir) = including(&format!("includes-sequence-{i}"), "rules.fea");
        let base = dir.parent().unwrap().to_path_buf();
        let mut folder = dir;
        std::fs::write(folder.join("rules.fea"), "# A\n").unwrap();
        let first = listed(&mut s, "rules.fea")["version"].clone();
        for step in steps {
            let (what, text) = step.split_once(' ').unwrap_or((*step, ""));
            let edit = |text: &str| json!({"include": "rules.fea", "code": format!("# {text}\n")});
            match what {
                "edit" => drop(run(&mut s, "font.features.setIncluded", edit(text))),
                "begun" => {
                    let mut params = edit(text);
                    params["version"] = first.clone();
                    run(&mut s, "font.features.setIncluded", params);
                }
                "theirs" => std::fs::write(folder.join("rules.fea"), format!("# {text}\n")).unwrap(),
                "write" => drop(run(&mut s, "font.features.writeIncluded", json!({}))),
                "undo" | "redo" => drop(run(&mut s, &format!("edit.{what}"), json!({}))),
                "away" => {
                    folder = base.join("away");
                    let _ = std::fs::remove_dir_all(&folder);
                    std::fs::create_dir_all(&folder).unwrap();
                    run(&mut s, "file.saveAs", json!({"path": folder.join("Font.glyphcraft")}));
                }
                // The font's own file changed on disk, so the save is refused.
                "refused" => {
                    let font = folder.join("Font.glyphcraft");
                    let was = std::fs::read(&font).unwrap();
                    std::fs::write(&font, "another program").unwrap();
                    refused(&mut s, "file.save", json!({"includedFiles": "write"}));
                    std::fs::write(&font, was).unwrap();
                }
                "batch" => {
                    let steps = json!([
                        {"command": "font.features.setIncluded", "params": edit("E")},
                        {"command": "font.features.writeIncluded", "params": {}},
                        {"command": "glyph.rename", "params": {"glyph": "none", "newName": "some"}},
                    ]);
                    refused(&mut s, "command.batch", json!({"steps": steps}));
                }
                other => panic!("{other}"),
            }
        }
        let file = listed(&mut s, "rules.fea");
        let on_disk = std::fs::read_to_string(folder.join("rules.fea")).unwrap();
        let found = (letter(file["code"].as_str().unwrap()), file["changed"] == true, file["conflict"] == true, letter(&on_disk));
        assert_eq!(found, expected, "{steps:?}");
        std::fs::remove_dir_all(&base).unwrap();
    }
}

#[test]
fn a_file_written_before_another_one_failed_stays_written_and_is_told_so() {
    let (mut s, dir) = including("includes-halfway", "a.fea); include(b.fea");
    let (a, b) = (dir.join("a.fea"), dir.join("b.fea"));
    for file in [&a, &b] {
        std::fs::write(file, "# old\n").unwrap();
    }
    let edit = |s: &mut Session, name: &str, code: &str| run(s, "font.features.setIncluded", json!({"include": name, "code": code}));
    edit(&mut s, "b.fea", "# new\n");
    assert_eq!(edit(&mut s, "a.fea", "# new\n")["changed"], true);
    assert_eq!(edit(&mut s, "a.fea", "# old\n")["changed"], false, "it is about that file, not about b.fea");
    edit(&mut s, "a.fea", "# new\n");
    let read = |file: &PathBuf| std::fs::read_to_string(file).unwrap();
    let protected = glyphcraft_engine::format::output::protect([&b]);
    let e = refused(&mut s, "font.features.writeIncluded", json!({}));
    assert!(e.contains("`b.fea` was not written") && e.contains("written all the same: `a.fea`"), "{e}");
    assert_eq!((read(&a), read(&b)), ("# new\n".into(), "# old\n".into()));
    assert_eq!((listed(&mut s, "a.fea")["changed"].clone(), listed(&mut s, "b.fea")["changed"].clone()), (json!(false), json!(true)));
    run(&mut s, "edit.undo", json!({}));
    let file = listed(&mut s, "a.fea");
    assert_eq!((&file["code"], &file["changed"], &file["conflict"]), (&json!("# old\n"), &json!(true), &json!(false)));
    // The font is saved although a file cannot be written, and the reply says so.
    let reply = run(&mut s, "file.save", json!({"includedFiles": "write"}));
    assert_eq!((&reply["includedFilesWritten"], &reply["includedFilesUnsaved"]), (&json!(["a.fea"]), &json!(["b.fea"])), "{reply}");
    assert!(reply["warnings"][0].as_str().unwrap().contains("b.fea"), "{reply}");
    drop(protected);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn a_save_for_another_document_writes_nothing_and_a_text_goes_to_the_document_it_names() {
    let (mut s, dir) = including("includes-document", "rules.fea");
    let file = dir.join("rules.fea");
    let first = s.active().unwrap().id;
    run(&mut s, "file.new", json!({}));
    let second = s.active().unwrap().id;
    run(&mut s, "font.features.setIncluded", json!({"document": first, "include": "rules.fea", "code": "sub b by a;\n"}));
    assert_eq!(s.active().unwrap().id, second, "the other document still shows");
    assert_eq!(s.documents().iter().map(|d| d.modified()).collect::<Vec<_>>(), [true, false]);
    run(&mut s, "document.activate", json!({"index": 0}));
    let e = refused(&mut s, "file.save", json!({"document": second, "includedFiles": "write"}));
    assert!(e.contains("not the active document"), "{e}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "sub a by b;\r\n");
    run(&mut s, "file.save", json!({"document": first, "includedFiles": "write"}));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "sub b by a;\r\n");
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// What is recorded or logged can run in another session, where the ids of this one name nothing or another document.
#[test]
fn a_recorded_macro_and_the_log_name_no_document_of_this_session() {
    let (mut s, dir) = including("includes-recorded", "rules.fea");
    let id = s.active().unwrap().id;
    let edit = |code: &str| json!({"document": id, "include": "rules.fea", "code": code});
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "font.features.setIncluded", edit("# one\n"));
    run(&mut s, "command.batch", json!({"steps": [{"command": "font.features.setIncluded", "params": edit("# two\n")}]}));
    let code = "include(rules.fea);\n# by hand";
    run(&mut s, "font.features.setCode", json!({"document": id, "kind": "feature", "name": "liga", "code": code}));
    let edits = run(&mut s, "script.recordMacro", json!({"action": "stop"}));
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "file.save", json!({"document": id, "includedFiles": "write"}));
    let save = run(&mut s, "script.recordMacro", json!({"action": "stop"}));
    for (recorded, steps) in [(&edits, 3), (&save, 1)] {
        assert_eq!(recorded["steps"], steps, "{recorded}");
        assert!(!recorded["macro"].to_string().contains("\"document\""), "{recorded}");
    }
    for line in s.extensions().log.since(0).map(|entry| entry.to_line()) {
        let command = line.split(" → ").next().unwrap();
        assert!(!command.contains("\"document\":"), "{line}");
    }

    // In a session with several documents it changes the one that shows.
    let (mut other, second) = including("includes-replayed", "rules.fea");
    run(&mut other, "file.new", json!({}));
    run(&mut other, "document.activate", json!({"index": 0}));
    run(&mut other, "script.run", json!({"macro": edits["macro"]}));
    assert_eq!(listed(&mut other, "rules.fea")["code"], "# two\n");
    assert_eq!(other.font().unwrap().features.features[0].code, code);
    assert_eq!(other.documents().iter().map(|d| d.modified()).collect::<Vec<_>>(), [true, false]);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::remove_dir_all(second.parent().unwrap()).unwrap();
}

/// A step without its document works on the active one, so what was for another document or project is no step.
#[test]
fn a_command_for_another_document_or_project_is_left_out_of_a_recorded_macro_and_told() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "# first"}));
    let first = s.active().unwrap().id;
    run(&mut s, "file.new", json!({}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "# second"}));
    let second = s.active().unwrap().id;
    let projects: Vec<u64> = (0..2).map(|_| run(&mut s, "file.newProject", json!({}))["project"]["id"].as_u64().unwrap()).collect();
    let code = |document: u64, code: &str| json!({"document": document, "kind": "feature", "name": "ss01", "code": code});
    let step = |command: &str, params: Value| json!({"command": command, "params": params});
    let set = |document: u64, text: &str| step("font.features.setCode", code(document, text));
    // Each command, and how many steps of the recording it is.
    let rows = [
        ("font.features.setCode", code(second, "# a"), 1),
        ("font.features.setCode", code(first, "# b"), 0),
        ("command.batch", json!({"steps": [set(second, "# c")]}), 1),
        ("command.batch", json!({"steps": [set(second, "# d"), set(first, "# d")]}), 0),
        // The active document changes in the batch: what counts is the one as each step runs.
        ("command.batch", json!({"steps": [step("document.activate", json!({"index": 0})), set(second, "# e")]}), 0),
        ("command.batch", json!({"steps": [set(first, "# f"), step("document.activate", json!({"index": 1})), set(second, "# f")]}), 1),
        ("script.run", json!({"macro": {"steps": [set(second, "# g")]}}), 1),
        ("script.run", json!({"macro": {"steps": [set(first, "# h")]}}), 0),
        ("project.close", json!({"project": projects[0]}), 0),
        ("project.close", json!({"project": projects[1]}), 1),
    ];
    for (command, params, steps) in rows {
        run(&mut s, "script.recordMacro", json!({"action": "start"}));
        run(&mut s, command, params.clone());
        assert_eq!(s.extensions_mut().take_left_out().is_none(), steps == 1, "the person is told: {params}");
        let out = run(&mut s, "script.recordMacro", json!({"action": "stop"}));
        assert_eq!((&out["steps"], &out["leftOut"]), (&json!(steps), &json!(1 - steps)), "{params}");
        assert_eq!(out["message"].is_string(), steps == 0, "{out}");
        let recorded = out["macro"].to_string();
        assert!(!recorded.contains("\"document\"") && !recorded.contains("\"project\""), "{recorded}");
    }
    let codes: Vec<String> = s.documents().iter().map(|d| d.font.features.features[0].code.clone()).collect();
    assert_eq!(codes, ["# h", "# g"], "they ran all the same");
}

/// `documents` of `compareFamily.report` takes positions, which are part of what the line says.
#[test]
fn the_log_keeps_the_positions_of_documents_and_leaves_out_their_ids() {
    let mut s = Session::with_document();
    run(&mut s, "file.new", json!({}));
    let id = s.active().unwrap().id;
    run(&mut s, "compareFamily.report", json!({"documents": [0, 1], "attribute": "glyphs"}));
    run(&mut s, "app.closePlan", json!({"purpose": "close", "documents": [id]}));
    let lines: Vec<String> = s.extensions().log.since(0).map(|entry| entry.to_line()).collect();
    let line = |command: &str| lines.iter().find(|line| line.contains(command)).unwrap_or_else(|| panic!("{lines:?}")).split(" → ").next().unwrap();
    assert!(line("compareFamily.report").contains("\"documents\":[0,1]"), "{lines:?}");
    assert!(!line("app.closePlan").contains("documents"), "{lines:?}");
}

#[test]
fn the_code_of_an_entry_goes_to_the_document_it_names() {
    let mut s = Session::with_document();
    let first = s.active().unwrap().id;
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "# old"}));
    run(&mut s, "file.new", json!({}));
    let second = s.active().unwrap().id;
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "# old"}));
    let entry = |document: u64| json!({"document": document, "kind": "feature", "name": "liga", "code": "# new"});
    run(&mut s, "font.features.setCode", entry(first));
    assert_eq!(s.active().unwrap().id, second);
    let codes: Vec<String> = s.documents().iter().map(|d| d.font.features.features[0].code.to_string()).collect();
    assert_eq!(codes, ["# new", "# old"]);
    assert!(refused(&mut s, "font.features.setCode", entry(first + second + 1)).contains("no open document"));
    assert_eq!(s.active().unwrap().id, second);
}

/// Every way to build a static font reads the changed text, not the file.
#[test]
fn static_exports_have_the_changed_text() {
    let (mut s, dir) = including("includes-export-alone", "rules.fea");
    let out = dir.join("out");
    let font = |s: &mut Session| run(s, "file.exportStatic", json!({"timestamp": 0}))["dataBase64"].clone();
    let builds = [
        ("file.exportStatic", json!({"timestamp": 0})),
        ("file.exportAll", json!({"timestamp": 0, "destination": out})),
        ("file.exportWithProfiles", json!({"profiles": ["OpenType TT"], "timestamp": 0, "destination": dir.join("profiles")})),
        ("hint.tt.renderPreview", json!({"glyphs": ["a"], "ppem": 12})),
    ];
    let before = font(&mut s);
    assert!(before.is_string());
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\n"}));
    let changed = font(&mut s);
    assert_ne!(changed, before);
    run(&mut s, "font.features.writeIncluded", json!({}));
    assert_eq!(font(&mut s), changed, "as from the file");
    for (id, params) in &builds {
        run(&mut s, id, params.clone());
    }
    run(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub a by nothing;\n"}));
    for (id, params) in builds {
        refused(&mut s, id, params);
    }
    assert_eq!(run(&mut s, "file.exportCheck", json!({}))["ok"], json!(false));
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// The rights of others say nothing about those of this user, and looking leaves the file alone.
#[cfg(unix)]
#[test]
fn a_file_this_user_may_not_write_is_locked() {
    use std::os::unix::fs::PermissionsExt as _;
    let (mut s, dir) = including("includes-locked", "rules.fea");
    let file = dir.join("rules.fea");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o466)).unwrap();
    let time = std::fs::metadata(&file).unwrap().modified().unwrap();
    // Root may write any file.
    if std::fs::OpenOptions::new().write(true).open(&file).is_err() {
        assert!(listed(&mut s, "rules.fea")["locked"].is_string());
        refused(&mut s, "font.features.setIncluded", json!({"include": "rules.fea", "code": "sub b by a;\n"}));
    }
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(listed(&mut s, "rules.fea").get("locked").is_none());
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), time);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// A folder of the new place that is a link to another one gives two files one place.
#[cfg(unix)]
#[test]
fn a_file_brought_along_does_not_replace_another_one() {
    let (mut s, dir) = including("includes-one-place", "a/x.fea); include(b/x.fea");
    for folder in ["a", "b"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join("x.fea"), format!("# {folder}\n")).unwrap();
    }
    let to = dir.parent().unwrap().join("moved");
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(to.join("a")).unwrap();
    std::os::unix::fs::symlink(to.join("a"), to.join("b")).unwrap();
    let reply = run(&mut s, "file.saveAs", json!({"path": to.join("Font.glyphcraft"), "replaceIncluded": ["b/x.fea"]}));
    assert_eq!((&reply["includedFilesBrought"], &reply["includedFilesLeft"][0]["include"]), (&json!(["a/x.fea"]), &json!("b/x.fea")), "{reply}");
    assert_eq!(std::fs::read_to_string(to.join("a/x.fea")).unwrap(), "# a\n");
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn a_file_the_code_does_not_read_in_the_new_folder_is_named() {
    // Found beside the file that includes it, until the new folder has one of that name of its own.
    let (mut s, dir) = including("includes-hidden", "parts/all.fea");
    std::fs::remove_file(dir.join("rules.fea")).unwrap();
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::write(dir.join("parts/all.fea"), "include(rules.fea);\n").unwrap();
    std::fs::write(dir.join("parts/rules.fea"), "sub a by b;\n").unwrap();
    let to = dir.parent().unwrap().join("moved");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::write(to.join("rules.fea"), "sub b by a;\n").unwrap();
    let reply = run(&mut s, "file.saveAs", json!({"path": to.join("Font.glyphcraft")}));
    assert_eq!(reply["includedFilesBrought"], json!(["parts/all.fea"]), "{reply}");
    assert_eq!(reply["includedFilesLeft"][0]["include"], "parts/rules.fea", "{reply}");
    assert!(to.join("parts/rules.fea").exists());
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn files_of_a_folder_that_may_not_be_read_are_named_after_a_save_elsewhere() {
    let (mut s, dir) = including("includes-unread", "rules.fea");
    let to = dir.parent().unwrap().join("moved");
    std::fs::create_dir_all(&to).unwrap();
    // The font there has the include already, so an agent may save over it.
    std::fs::copy(dir.join("Font.glyphcraft"), to.join("Font.glyphcraft")).unwrap();
    let roots = AutomationRoots::new(Some(&to), Some(&to)).unwrap().unwrap();
    let reply = confine(Some(&roots), || run(&mut s, "file.saveAs", json!({"path": to.join("Font.glyphcraft"), "force": true})));
    assert_eq!(reply["includedFilesLeft"][0]["include"], "rules.fea", "{reply}");
    assert!(!to.join("rules.fea").exists());
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}
