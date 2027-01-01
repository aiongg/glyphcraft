//! Feature files (`file.importFeatures`, `file.exportFeatures`): a file splits into entries that
//! go after the font's, clashing names get suffixes, includes are inlined from inside the file's
//! folder, the UFO writer's form keeps its flags, an import exported again gives the same
//! entries, kerning exports as `kern` and `vkrn` features, and hostile files fail with messages.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Features, Font, Snippet};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Runs a command that must fail, checks that the font is the same object as before, and
/// returns the message.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let e = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}: a refused command changed the font");
    e
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-features-io-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn snippet(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Default::default() }
}

fn session(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn features(s: &Session) -> Features {
    Features::clone(&s.font().unwrap().features)
}

fn names(list: &[Snippet]) -> Vec<&str> {
    list.iter().map(|s| s.name.as_str()).collect()
}

#[test]
fn import_features_adds_entries_after_the_fonts_and_renames_clashing_classes() {
    let mut f = Font::new("Features Test");
    {
        let fx = Arc::make_mut(&mut f.features);
        fx.prefixes.push(snippet("Prefix", "languagesystem DFLT dflt;"));
        fx.classes.push(snippet("Upper", "A B"));
        fx.features.push(snippet("liga", "sub f i by fi;"));
    }
    let mut s = session(f);
    let steps = s.doc().unwrap().history.undo.len();
    let text = "# Prefix: Lookups\nlookup L { sub a by b; } L;\n\n@Upper = [A B C];\n@Lower = [a b];\n\nfeature liga {\n  sub f l by fl;\n} liga;\n\nfeature smcp {\n  sub @Lower by @Upper; # @Upper\n} smcp;\n\n# closing remark\n";
    let r = run(&mut s, "file.importFeatures", json!({"text": text}));
    assert_eq!(r["source"], "text");
    assert_eq!(r["prefixes"], json!(["Lookups", "Prefix2"]));
    assert_eq!(r["classes"], json!(["Upper2", "Lower"]));
    assert_eq!(r["features"], json!(["liga", "smcp"]));
    assert_eq!(r["counts"], json!({"prefixes": 2, "classes": 2, "features": 2}));
    assert_eq!(r["renamed"], json!([{"kind": "class", "from": "Upper", "to": "Upper2"}, {"kind": "prefix", "from": "Prefix", "to": "Prefix2"}]));
    assert_eq!(r["sharedTags"], json!(["liga"]));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "one undo step");

    let fx = features(&s);
    assert_eq!(names(&fx.prefixes), ["Prefix", "Lookups", "Prefix2"]);
    assert_eq!(fx.prefixes[1].code, "lookup L { sub a by b; } L;");
    assert_eq!(fx.prefixes[2].code, "# closing remark");
    assert_eq!(names(&fx.classes), ["Upper", "Upper2", "Lower"]);
    assert_eq!(fx.classes[1].code, "A B C");
    assert_eq!(names(&fx.features), ["liga", "liga", "smcp"], "a feature keeps its tag");
    assert_eq!(fx.features[1].code, "  sub f l by fl;");
    assert_eq!(fx.features[2].code, "  sub @Lower by @Upper2; # @Upper", "references follow the renamed class; comments do not");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&features(&s).features), ["liga"]);
}

#[test]
fn import_features_keeps_the_flags_of_the_ufo_writers_form() {
    let mut s = session(Font::new("Features Test"));
    let text = "@Foo = [ a b\n];\n\n# Prefix: Languagesystems\n# automatic\nlanguagesystem DFLT dflt;\n\nfeature liga {\n# disabled\n#sub a b by c;\n} liga;\n";
    run(&mut s, "file.importFeatures", json!({"text": text}));
    let fx = features(&s);
    assert_eq!(names(&fx.classes), ["Foo"]);
    assert_eq!(fx.classes[0].code, "a b");
    assert!(fx.prefixes[0].automatic && fx.prefixes[0].name == "Languagesystems");
    assert!(fx.features[0].disabled);
    assert_eq!(fx.features[0].code, "sub a b by c;");
}

#[test]
fn import_features_then_export_then_import_gives_the_same_entries() {
    let text = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\n\n@Upper = [A B C];\n\nfeature liga {\n  sub f i by f_i;\n} liga;\n\nfeature ss01 {\n  sub a by a.ss01;\n} ss01;\n";
    let mut first = session(Font::new("Features Test"));
    run(&mut first, "file.importFeatures", json!({"text": text}));
    let exported = run(&mut first, "file.exportFeatures", json!({"format": "fea"}));
    let written = exported["text"].as_str().unwrap();
    assert!(written.contains("@Upper") && written.contains("feature liga") && written.contains("languagesystem latn dflt;"), "{written}");
    assert_eq!(exported["entries"], 4);

    let mut second = session(Font::new("Features Test"));
    run(&mut second, "file.importFeatures", json!({"text": written}));
    assert_eq!(features(&second), features(&first), "the exported file imports to the same entries");
}

#[test]
fn import_features_inlines_includes_from_inside_the_files_folder() {
    let dir = temp("includes");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("classes.fea"), "@Upper = [A B];\n").unwrap();
    std::fs::write(dir.join("sub/liga.fea"), "sub f i by f_i;\ninclude(more.fea);\n").unwrap();
    std::fs::write(dir.join("sub/more.fea"), "sub f l by f_l;").unwrap();
    std::fs::write(dir.join("main.fea"), "include(classes.fea);\nfeature liga {\n  include(sub/liga.fea)\n} liga;\n# include(nothing.fea);\n")
        .unwrap();
    let mut s = session(Font::new("Features Test"));
    let r = run(&mut s, "file.importFeatures", json!({"file": dir.join("main.fea")}));
    assert_eq!(r["source"], "file");
    assert_eq!(
        r["includes"],
        json!(["classes.fea", "sub/liga.fea", "sub/more.fea"]),
        "an include is tried in the top file's folder, then the including file's"
    );
    let fx = features(&s);
    assert_eq!(fx.classes[0].code, "A B");
    assert_eq!(fx.features[0].code, "  sub f i by f_i;\nsub f l by f_l;");

    let r = run(&mut s, "file.importFeatures", json!({"text": "include(classes.fea);\nfeature kern { pos A V -10; } kern;\n"}));
    assert_eq!(r["unresolvedIncludes"], json!(["classes.fea"]), "text keeps its includes as written");

    let inner = dir.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(inner.join("escape.fea"), "include(../classes.fea);\n").unwrap();
    let e = refused(&mut s, "file.importFeatures", json!({"file": inner.join("escape.fea")}));
    assert!(e.contains("outside the folder"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn text_that_is_no_feature_code_is_refused_in_every_way_in() {
    let mut s = session(Font::new("Features Test"));
    let dir = temp("other");
    // Sources, data and prose are text too; the first of them has a string no feature file could have.
    let others = [
        (
            "{\n.appVersion = \"3208\";\nDisplayStrings = (\n\"a \\\" b\"\n);\nclasses = (\n{\ncode = \"include(x.fea);\";\n}\n);\n}\n",
            "line 1 begins with `{`",
        ),
        ("<?xml version=\"1.0\"?>\n<plist><dict/></plist>\n", "line 1 begins with `<`"),
        ("\nglyph,width\nA,600\n", "line 2 begins with `glyph`"),
        ("Features of this font; see below; all of them", "line 1 begins with `Features`"),
    ];
    for (text, expected) in others {
        std::fs::write(dir.join("other.glyphs"), text).unwrap();
        for (id, params) in [
            ("file.importFeatures", json!({"text": text})),
            ("file.importFeatures", json!({"file": dir.join("other.glyphs")})),
            ("font.features.pasteEntries", json!({"text": text})),
        ] {
            let e = refused(&mut s, id, params);
            assert!(e.contains("not feature code") && e.contains(expected), "{id} {text:?}: {e}");
        }
    }
    // One wrong word in feature code is a mistake to mend in the window.
    run(&mut s, "file.importFeatures", json!({"text": "languagesytem DFLT dflt;\n@Upper = [A B];\nfeature smcp {\n  sub a by A;\n} smcp;\n"}));
    assert_eq!(names(&features(&s).features), ["smcp"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Code of another font: `A.alt` and `f_i` are in neither class nor font here.
const FOREIGN: &str = "languagesystem DFLT dflt;\n\n@Upper = [A A.alt B];\n@Alts = [A.alt];\n\nfeature liga {\n  sub f i by f_i;\n} liga;\n\nfeature ss01 {\n  sub A by A.alt;\n  sub a by b;\n  sub c by @Alts;\n} ss01;\n\nfeature smcp {\n  sub [a b] by [A B];\n} smcp;\n";

#[test]
fn glyphs_the_font_lacks_are_listed_before_the_code_comes_in() {
    let mut s = session(Font::new("Features Test"));
    let listed = json!([
        {"glyph": "A.alt", "entries": [{"kind": "class", "name": "Upper"}, {"kind": "class", "name": "Alts"}, {"kind": "feature", "name": "ss01"}]},
        {"glyph": "f_i", "entries": [{"kind": "feature", "name": "liga"}]},
    ]);
    let before = s.doc().unwrap().font.clone();
    let asked = run(&mut s, "file.importFeatures", json!({"text": FOREIGN, "onMissingGlyphs": "ask"}));
    assert_eq!((&asked["missingGlyphs"], &asked["missingCount"]), (&listed, &json!(2)));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before) && asked.get("counts").is_none(), "nothing is imported");

    let kept = run(&mut s, "file.importFeatures", json!({"text": FOREIGN}));
    assert_eq!((&kept["missingGlyphs"], &kept["counts"]["features"]), (&listed, &json!(3)), "a script gets the code as it is, and the list");

    let fits = run(
        &mut session(Font::new("Features Test")),
        "file.importFeatures",
        json!({"text": "feature smcp {\n  sub a by A;\n} smcp;\n", "onMissingGlyphs": "ask"}),
    );
    assert_eq!((&fits["missingCount"], &fits["counts"]["features"]), (&json!(0), &json!(1)), "without missing glyphs there is no question");
    let e = refused(&mut s, "file.importFeatures", json!({"text": FOREIGN, "onMissingGlyphs": "add"}));
    assert!(e.contains("keep, ask or leaveOut"), "{e}");
}

#[test]
fn what_needs_a_missing_glyph_can_stay_out() {
    let mut s = session(Font::new("Features Test"));
    let r = run(&mut s, "file.importFeatures", json!({"text": FOREIGN, "onMissingGlyphs": "leaveOut"}));
    let fx = features(&s);
    assert_eq!((names(&fx.classes), fx.classes[0].code.as_str()), (vec!["Upper"], "A B"));
    assert_eq!(names(&fx.features), ["ss01", "smcp"], "Standard Ligatures had one rule");
    assert_eq!(fx.features[0].code.trim(), "sub a by b;", "a rule over a class that is empty now goes too");
    assert_eq!(fx.features[1].code.trim(), "sub [a b] by [A B];");
    assert_eq!((&r["leftOut"]["rules"], &r["leftOut"]["classes"], &r["leftOut"]["entries"]), (&json!(3), &json!(["Alts"]), &json!(["liga"])));
    let listed = run(&mut s, "file.importFeatures", json!({"text": FOREIGN, "onMissingGlyphs": "ask"}));
    assert_eq!(listed["missingCount"], 2, "the list is of the file, whatever the font holds");

    let e = refused(&mut s, "file.importFeatures", json!({"text": "feature liga {\n  sub f i by f_i;\n} liga;\n", "onMissingGlyphs": "leaveOut"}));
    assert!(e.contains("nothing is left to import"), "{e}");
}

/// `DFLT dflt` has to be the first of all language systems, so code of another font would never compile beside those the
/// font has.
#[test]
fn a_language_system_the_font_has_is_not_brought_in_again() {
    let mut f = Font::new("Features Test");
    Arc::make_mut(&mut f.features).prefixes.push(snippet("Languagesystems", "languagesystem DFLT dflt;\nlanguagesystem latn dflt;"));
    let mut s = session(f);
    let text = "# Prefix: Languagesystems\nlanguagesystem DFLT dflt;\nlanguagesystem latn dflt;\n\n# Prefix: More\nlanguagesystem latn dflt;\nlanguagesystem latn TRK ;\nlookup L {\n  sub a by b;\n} L;\n";
    let r = run(&mut s, "file.importFeatures", json!({"text": text}));
    let fx = features(&s);
    assert_eq!(names(&fx.prefixes), ["Languagesystems", "More"]);
    assert_eq!(fx.prefixes[1].code.trim(), "languagesystem latn TRK ;\nlookup L {\n  sub a by b;\n} L;");
    assert_eq!(r["languageSystemsLeftOut"], json!(["DFLT dflt", "latn dflt", "latn dflt"]));
}

/// A feature the font has with other code comes in beside it, in its place, or not at all, and the reply says which.
#[test]
fn a_feature_the_font_has_is_asked_about_replaced_or_left_out() {
    let font = || {
        let mut f = Font::new("Features Test");
        let fx = Arc::make_mut(&mut f.features);
        fx.prefixes.push(snippet("Forms", "feature calt useExtension {\n  sub a by b;\n} calt;"));
        fx.features = vec![
            snippet("liga", "sub f i by fi;"),
            snippet("case", "sub a by b;"),
            snippet("liga", "sub f l by fl;"),
            snippet("ss01", "sub c by d;"),
        ];
        f
    };
    let text = "feature smcp { sub a by c; } smcp;\nfeature liga { sub f f by ff; } liga;\nfeature calt { sub b by a; } calt;\nfeature ss01 {\n  sub c\n    by d;\n} ss01;\n";
    let import = |how: &str| {
        let mut s = session(font());
        let reply = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": how}));
        let code: Vec<(String, String)> = features(&s).features.iter().map(|f| (f.name.clone(), f.code.trim().to_string())).collect();
        (reply, code.into_iter().map(|(tag, code)| format!("{tag}: {code}")).collect::<Vec<_>>())
    };
    let own = ["liga: sub f i by fi;", "case: sub a by b;", "liga: sub f l by fl;", "ss01: sub c by d;"];
    let same = json!([{"tag": "liga", "entry": true, "sharedCode": false}, {"tag": "calt", "entry": false, "sharedCode": true}]);

    let (asked, code) = import("ask");
    assert_eq!((&asked["sameTags"], asked.get("counts"), code), (&same, None, own.map(String::from).to_vec()), "nothing is imported yet");

    let (reply, code) = import("replace");
    assert_eq!(code, ["liga: sub f f by ff;", "case: sub a by b;", "ss01: sub c by d;", "smcp: sub a by c;", "calt: sub b by a;"]);
    assert_eq!((&reply["replaced"], &reply["sharedTags"]), (&json!(["liga"]), &json!(["calt"])), "a block in shared code stays");
    assert_eq!(reply["alreadyThere"]["features"], json!(["ss01"]), "the same code laid out in another way");

    let (reply, code) = import("leaveOut");
    assert_eq!(code, [&own[..], &["smcp: sub a by c;"]].concat());
    assert_eq!(reply["tagsLeftOut"], json!(["liga", "calt"]));

    let (reply, code) = import("add");
    assert_eq!(code, [&own[..], &["smcp: sub a by c;", "liga: sub f f by ff;", "calt: sub b by a;"]].concat());
    assert_eq!((&reply["sharedTags"], &reply["replaced"]), (&json!(["liga", "calt"]), &json!([])));

    let e = refused(&mut session(font()), "file.importFeatures", json!({"text": text, "onSameTag": "merge"}));
    assert!(e.contains("add, ask, replace or leaveOut"), "{e}");
}

/// What a font exported adds nothing to it.
#[test]
fn what_the_font_has_word_for_word_is_not_brought_in_again() {
    let mut f = Font::new("Features Test");
    {
        let fx = Arc::make_mut(&mut f.features);
        fx.prefixes = vec![snippet("Languagesystems", "languagesystem DFLT dflt;"), snippet("Lookups", "lookup L {\n  sub a by b;\n} L;")];
        fx.classes = vec![snippet("Upper", "A B"), snippet("Letters", "@Upper a b")];
        fx.features = vec![snippet("liga", "sub f i by fi;"), snippet("smcp", "sub a by @Letters;")];
    }
    let mut s = session(f);
    let before = s.doc().unwrap().font.clone();
    let text = run(&mut s, "file.exportFeatures", json!({}))["text"].as_str().unwrap().to_string();
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "ask"}));
    assert_eq!(r["counts"], json!({"prefixes": 0, "classes": 0, "features": 0}));
    assert_eq!(r["alreadyThere"], json!({"prefixes": ["Languagesystems", "Lookups"], "classes": ["Upper", "Letters"], "features": ["liga", "smcp"]}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "no change and no undo step");

    // With other glyphs in one class, whatever is built on it is other code too.
    let r = run(&mut s, "file.importFeatures", json!({"text": text.replace("A B", "A C"), "onSameTag": "replace"}));
    assert_eq!((&r["classes"], &r["replaced"]), (&json!(["Upper2", "Letters2"]), &json!(["smcp"])));
    let fx = features(&s);
    assert_eq!(fx.classes[3].code.trim(), "@Upper2 a b");
    assert_eq!((names(&fx.features), fx.features[1].code.trim()), (vec!["liga", "smcp"], "sub a by @Letters2;"));
}

/// What an export writes in the place of a token is known as well, and so is one of two entries when the other is turned off.
#[test]
fn an_export_is_known_in_the_form_it_is_written_in() {
    let mut f = Font::new("Features Test");
    {
        let fx = Arc::make_mut(&mut f.features);
        fx.classes = vec![snippet("Small", "$[name endswith \".sc\"]")];
        fx.features = vec![snippet("liga", "sub f i by fi;"), snippet("liga", "sub f l by fl;")];
        fx.features[1].disabled = true;
    }
    let mut s = session(f);
    run(&mut s, "glyph.newGlyph", json!({"name": "a.sc"}));
    let text = run(&mut s, "file.exportFeatures", json!({}))["text"].as_str().unwrap().to_string();
    assert!(text.contains("a.sc") && !text.contains('$'), "{text}");
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "ask"}));
    assert_eq!(r["counts"], json!({"prefixes": 0, "classes": 0, "features": 0}), "{r}");
}

/// A `useExtension` feature stays in shared code, where it counts as the feature it is: it is asked about, takes the place of the
/// font's entry, or stays out while the code around it comes in.
#[test]
fn a_feature_that_stays_in_shared_code_is_the_same_feature() {
    let text = "lookup L { sub a by c; } L;\nfeature liga useExtension {\n  sub f f by ff;\n} liga;\n";
    let import = |how: &str| {
        let mut f = Font::new("Features Test");
        Arc::make_mut(&mut f.features).features = vec![snippet("liga", "sub f i by fi;"), snippet("case", "sub a by b;")];
        let mut s = session(f);
        let reply = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": how}));
        let fx = features(&s);
        let shared: String = fx.prefixes.iter().map(|p| p.code.as_str()).collect();
        let tags: Vec<String> = fx.features.iter().map(|entry| entry.name.clone()).collect();
        (reply, tags, shared.contains("lookup L"), shared.contains("useExtension"))
    };
    let (reply, ..) = import("ask");
    assert_eq!((&reply["sameTags"][0]["tag"], reply.get("counts")), (&json!("liga"), None));
    let (reply, tags, lookup, block) = import("add");
    assert_eq!((&reply["sharedTags"], tags.len(), lookup, block), (&json!(["liga"]), 2, true, true));
    let (reply, tags, lookup, block) = import("replace");
    assert_eq!((&reply["replaced"], &reply["sharedTags"]), (&json!(["liga"]), &json!([])));
    assert_eq!((tags, lookup, block), (vec!["case".to_string()], true, true));
    let (reply, tags, lookup, block) = import("leaveOut");
    assert_eq!((&reply["tagsLeftOut"], tags.len(), lookup, block), (&json!(["liga"]), 2, true, false));
}

/// A feature is its entries and its blocks in shared code together: where one part differs, all of it comes in, so that `replace`
/// takes nothing out that the file has too. A block that is the font's stays out of the shared code around it.
#[test]
fn a_feature_is_known_with_all_its_parts_or_not_at_all() {
    let font = || {
        let mut f = Font::new("Features Test");
        let fx = Arc::make_mut(&mut f.features);
        fx.prefixes.push(snippet("Forms", "feature liga useExtension {\n  sub a by b;\n} liga;"));
        fx.features.push(snippet("liga", "sub f i by fi;"));
        f
    };
    let mut s = session(font());
    let text = "feature liga useExtension {\n  sub a by c;\n} liga;\nfeature liga { sub f i by fi; } liga;\n";
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "replace"}));
    let fx = features(&s);
    assert_eq!((names(&fx.features), fx.features[0].code.trim()), (vec!["liga"], "sub f i by fi;"), "{r}");

    let mut s = session(font());
    let text = "lookup L { sub a by c; } L;\nfeature liga useExtension {\n  sub a by b;\n} liga;\nfeature liga { sub f i by fi; } liga;\n";
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "ask"}));
    assert_eq!((&r["sameTags"], &r["alreadyThere"]["features"]), (&json!([]), &json!(["liga"])), "{r}");
    let fx = features(&s);
    assert_eq!((fx.features.len(), fx.prefixes.len()), (1, 2));
    assert!(fx.prefixes[1].code.contains("lookup L") && !fx.prefixes[1].code.contains("useExtension"), "{}", fx.prefixes[1].code);
}

/// What of a file is left to import beside the font's code: entries and blocks each count by themselves, and shared code without
/// the blocks in it as a whole.
#[test]
fn what_the_font_has_of_a_file_is_not_added_beside_it() {
    let off = |name: &str, code: &str| Snippet { disabled: true, ..snippet(name, code) };
    let block = |code: &str| format!("feature calt useExtension {{\n  {code}\n}} calt;");
    let font = || {
        let mut f = Font::new("Features Test");
        let fx = Arc::make_mut(&mut f.features);
        fx.prefixes =
            vec![snippet("A", "lookup A { sub a by b; } A;"), snippet("Forms", &block("sub a by b;")), snippet("B", "lookup B { sub b by a; } B;")];
        fx.features =
            vec![snippet("liga", "sub f i by fi;"), snippet("liga", "sub f l by fl;"), off("liga", "sub f f by ff;"), snippet("calt", "sub c by d;")];
        f
    };
    let calt = block("sub a by b;");
    // The file, what comes in, and the features that are asked about first.
    let table = [
        ("one of two entries", "feature liga { sub f l by fl; } liga;".to_string(), "", vec!["liga"]),
        (
            "another entry beside it",
            "feature liga { sub f l by fl; } liga;\nfeature liga { sub f j by fj; } liga;".into(),
            "liga: sub f j by fj;",
            vec!["liga"],
        ),
        ("the block without the entry", calt.clone(), "", vec!["calt"]),
        ("the block and the entry", format!("{calt}\nfeature calt {{ sub c by d; }} calt;"), "", vec![]),
        ("shared code around a block", format!("lookup A {{ sub a by b; }} A;\n{calt}"), "", vec!["calt"]),
        ("another lookup around it", format!("lookup C {{ sub c by a; }} C;\n{calt}"), "Prefix: lookup C { sub c by a; } C;", vec!["calt"]),
        (
            "another block among known code",
            format!("lookup A {{ sub a by b; }} A;\n{}", block("sub a by c;")),
            "Prefix: feature calt useExtension {\n  sub a by c;\n} calt;",
            vec!["calt"],
        ),
        (
            "one turned off",
            "feature liga {\n# disabled\n#sub f f by ff;\n} liga;\n\nfeature liga {\nsub f i by fi;\n} liga;\n".into(),
            "",
            vec!["liga"],
        ),
    ];
    for (name, text, comes, asked) in table {
        let mut s = session(font());
        let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "ask"}));
        let tags: Vec<&str> = r["sameTags"].as_array().unwrap().iter().map(|one| one["tag"].as_str().unwrap()).collect();
        assert_eq!(tags, asked, "{name}: {r}");
        let mut s = session(font());
        run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "add"}));
        let (was, is) = (font().features, features(&s));
        let new = is.prefixes.iter().skip(was.prefixes.len()).chain(is.features.iter().skip(was.features.len()));
        let new: Vec<String> = new.map(|entry| format!("{}: {}", entry.name, entry.code.trim())).collect();
        assert_eq!(new.join("\n"), comes, "{name}");
    }
}

/// The same file again changes nothing more, whatever was chosen and whatever parts the font and the file have: an entry, one that
/// is turned off, a block in shared code. With `replace` the font has the file's parts then, each once, and of its own those that
/// can't be replaced.
#[test]
fn the_same_file_twice_is_the_file_once() {
    let block = |code: &str| format!("feature calt useExtension {{\n  {code}\n}} calt;");
    // An entry, one that is turned off and a block, each missing, the same in both or another one.
    let pick = |n: usize, same: &'static str, other: &'static str| [None, Some(same), Some(other)][n];
    for case in 0..729_usize {
        let at = |place: u32| case / 3_usize.pow(place) % 3;
        let parts = |first: u32| {
            (
                pick(at(first), "sub a by b;", "sub a by c;"),
                pick(at(first + 1), "sub b by a;", "sub b by c;"),
                pick(at(first + 2), "sub c by a;", "sub c by b;"),
            )
        };
        let features_of = |(entry, off, shared): (Option<&str>, Option<&str>, Option<&str>)| Features {
            prefixes: shared.map(|code| snippet("Forms", &block(code))).into_iter().collect(),
            classes: Vec::new(),
            features: entry
                .map(|code| snippet("calt", code))
                .into_iter()
                .chain(off.map(|code| Snippet { disabled: true, ..snippet("calt", code) }))
                .collect(),
        };
        let (have, file) = (parts(0), parts(3));
        if file == (None, None, None) {
            continue;
        }
        let text = glyphcraft_engine::model::feature_text::write(&features_of(file));
        for how in ["add", "replace", "leaveOut"] {
            let mut f = Font::new("Features Test");
            f.features = Arc::new(features_of(have));
            let mut s = session(f);
            let mut import = || {
                run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": how}));
                features(&s)
            };
            let (once, twice) = (import(), import());
            assert_eq!(once, twice, "{how}: {have:?} and {file:?}");
            let on: Vec<&str> = once.features.iter().filter(|entry| !entry.disabled).map(|entry| entry.code.trim()).collect();
            let off: Vec<&str> = once.features.iter().filter(|entry| entry.disabled).map(|entry| entry.code.trim()).collect();
            let shared = once.prefixes.iter().map(|entry| entry.code.as_str()).collect::<String>();
            for code in ["sub c by a;", "sub c by b;"] {
                assert!(shared.matches(code).count() <= 1, "{how}: {have:?} and {file:?}: {shared}");
            }
            // Everything the font can't give up is there still, and nothing twice.
            // A feature that is turned off altogether gives way to the file's.
            let gives_way = how == "replace" && have.0.is_none() && have.2.is_none();
            assert!(gives_way || have.1.is_none_or(|code| off.contains(&code)), "{how}: {have:?} and {file:?}");
            assert!(have.2.is_none_or(|code| shared.contains(code)), "{how}: {have:?} and {file:?}");
            assert!(!gives_way || off == file.1.into_iter().collect::<Vec<_>>(), "{how}: {have:?} and {file:?}: {off:?}");
            assert!([&on, &off].iter().all(|list| list.len() < 2 || list[0] != list[1]), "{how}: {have:?} and {file:?}: {on:?} {off:?}");
            if how == "replace" {
                // Only turned-off code of the file replaces nothing.
                let entries: Vec<&str> =
                    if file.0.is_none() && file.2.is_none() { have.0.into_iter().collect() } else { file.0.into_iter().collect() };
                assert_eq!(on, entries, "{have:?} and {file:?}");
                assert!(file.1.is_none_or(|code| off.contains(&code)) && file.2.is_none_or(|code| shared.contains(code)), "{have:?} and {file:?}");
            }
        }
    }
}

/// A feature that is turned off in the font is there: it is asked about, and the file's takes its place.
#[test]
fn a_feature_that_is_turned_off_is_not_doubled() {
    let font = || {
        let mut f = Font::new("Features Test");
        Arc::make_mut(&mut f.features).features =
            vec![Snippet { disabled: true, ..snippet("smcp", "sub a by b;") }, snippet("liga", "sub f i by fi;")];
        f
    };
    let text = "feature smcp { sub a by c; } smcp;";
    let mut s = session(font());
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "ask"}));
    assert_eq!(r["sameTags"], json!([{"tag": "smcp", "entry": true, "sharedCode": false, "off": true}]));
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "replace"}));
    assert_eq!(r["replaced"], json!(["smcp"]));
    let entries: Vec<(String, bool, String)> =
        features(&s).features.iter().map(|entry| (entry.name.clone(), entry.disabled, entry.code.trim().to_string())).collect();
    assert_eq!(entries, [("smcp".into(), false, "sub a by c;".to_string()), ("liga".into(), false, "sub f i by fi;".to_string())]);
    let mut s = session(font());
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "leaveOut"}));
    assert_eq!((&r["tagsLeftOut"], features(&s).features.len()), (&json!(["smcp"]), 2));
}

/// A class with the same glyphs is the font's own, but where the rules of the file pair its glyphs one by one and the order
/// differs. One with other glyphs gets a number, takes the font's place or stays out.
#[test]
fn a_class_the_font_has_is_known_by_its_glyphs() {
    let font = || {
        let mut f = Font::new("Features Test");
        let fx = Arc::make_mut(&mut f.features);
        fx.classes = vec![snippet("Up", "A B C"), snippet("All", "@Up d")];
        fx.features = vec![snippet("cpsp", "pos @Up <5 0 10 0>;")];
        f
    };
    let import = |text: &str, how: &str| {
        let mut s = session(font());
        let reply = run(&mut s, "file.importFeatures", json!({"text": text, "onSameClass": how}));
        let fx = features(&s);
        let classes: Vec<String> = fx.classes.iter().map(|class| format!("{}: {}", class.name, class.code)).collect();
        (reply, classes, fx.features.last().unwrap().code.trim().to_string())
    };
    let own = ["Up: A B C", "All: @Up d"];
    let (r, classes, code) = import("@Up = [C B A];\n@All = [d A B C];\nfeature ss01 { pos @Up 5; } ss01;", "ask");
    assert_eq!((classes, code.as_str()), (own.map(String::from).to_vec(), "pos @Up 5;"), "{r}");
    let (r, classes, code) = import("@Up = [C B A];\n@Small = [c b a];\nfeature ss01 { sub @Up by @Small; } ss01;", "add");
    assert_eq!(classes, ["Up: A B C", "All: @Up d", "Up2: C B A", "Small: c b a"], "{r}");
    assert_eq!((code.as_str(), &r["sameClasses"]), ("sub @Up2 by @Small;", &json!([{"name": "Up", "onlyInFont": [], "onlyInFile": []}])));

    let text = "@Up = [A B D];\nfeature ss01 { pos @Up 5; } ss01;\nfeature cpsp { pos @Up <5 0 10 0>; } cpsp;";
    let same = json!([{"name": "Up", "onlyInFont": ["C"], "onlyInFile": ["D"]}]);
    let (r, classes, _) = import(text, "ask");
    assert_eq!((classes, &r["sameClasses"], r.get("counts")), (own.map(String::from).to_vec(), &same, None), "{r}");
    let (r, classes, code) = import(text, "replace");
    assert_eq!((classes, code.as_str()), (vec!["Up: A B D".to_string(), "All: @Up d".into()], "pos @Up 5;"), "{r}");
    assert_eq!((&r["classesReplaced"], &r["alreadyThere"]["features"]), (&json!(["Up"]), &json!(["cpsp"])));
    let (r, classes, code) = import(text, "leaveOut");
    assert_eq!((classes, code.as_str()), (own.map(String::from).to_vec(), "pos @Up 5;"), "{r}");
    assert_eq!(r["classesLeftOut"], json!(["Up"]));

    // The font's list of All names Up, so it would lose C with it.
    let (r, classes, _) = import("@Up = [A B D];\n@All = [A B C d];\nfeature ss01 { pos @All 5; } ss01;", "replace");
    assert_eq!(classes, ["Up: A B D", "All: A B C d"], "{r}");
    // A class of the feature's own stands between the rule and the list.
    let text = "@Up = [C B A];\n@Small = [c b a];\nfeature ss01 { @L = [@Up]; sub @L by @Small; } ss01;";
    let (r, classes, _) = import(text, "add");
    assert_eq!(classes, ["Up: A B C", "All: @Up d", "Up2: C B A", "Small: c b a"], "{r}");
}

/// Lines that are not feature code are named with their line in the file they are in, once each.
#[test]
fn lines_that_cant_be_read_are_listed_with_their_line() {
    let dir = temp("unread");
    let main = "@Up = [A B];\ninclude(more.fea);\nfeature smcp {\n  sub a by b;\n  sbu b by c;\n} smcp;\n";
    std::fs::write(dir.join("main.fea"), main).unwrap();
    std::fs::write(dir.join("more.fea"), "# more\n\nfeature ss01 {\n  sub a by;\n} ss01;\n").unwrap();
    let mut s = Session::with_document();
    let r = run(&mut s, "file.importFeatures", json!({"file": dir.join("main.fea").to_string_lossy()}));
    let lines: Vec<(&str, u64, &str, &str)> = r["unread"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            (one["file"].as_str().unwrap_or("main"), one["line"].as_u64().unwrap(), one["name"].as_str().unwrap(), one["text"].as_str().unwrap())
        })
        .collect();
    assert_eq!(lines, [("more.fea", 4, "ss01", "sub a by;"), ("main", 5, "smcp", "sbu b by c;")], "{r}");
    // Names that nothing defines are listed elsewhere, or show when the font is compiled.
    let good = "feature liga { sub @None by nowhere; lookup Gone; } liga;";
    assert_eq!(run(&mut s, "file.importFeatures", json!({"text": good}))["unreadCount"], 0);
}

/// An `anon` block and comments beside a block that stays out come in: only the block goes.
#[test]
fn what_stands_beside_a_known_block_comes_in() {
    let block = "feature calt useExtension {\n  sub a by b;\n} calt;";
    for how in ["add", "replace", "leaveOut"] {
        let mut f = Font::new("Features Test");
        Arc::make_mut(&mut f.features).prefixes = vec![snippet("Forms", block)];
        let mut s = session(f);
        run(&mut s, "file.importFeatures", json!({"text": format!("anon TEST {{\nx\n}} TEST;\n# a remark\n{block}\n"), "onSameTag": how}));
        let fx = features(&s);
        assert_eq!(names(&fx.prefixes), ["Forms", "Prefix"], "{how}");
        assert_eq!(fx.prefixes[1].code.trim(), "anon TEST {\nx\n} TEST;\n# a remark", "{how}");
    }
}

/// A plain feature that the font has in shared code still takes the place of the font's own entry, which would work beside it.
#[test]
fn a_feature_the_font_has_in_shared_code_replaces_its_entry() {
    let text = "feature calt {\n  sub a by b;\n} calt;";
    let mut f = Font::new("Features Test");
    let fx = Arc::make_mut(&mut f.features);
    fx.prefixes = vec![snippet("Forms", text)];
    fx.features = vec![snippet("calt", "sub c by d;"), Snippet { disabled: true, ..snippet("calt", "sub d by c;") }];
    let mut s = session(f);
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "replace"}));
    assert_eq!(r["replaced"], json!(["calt"]), "{r}");
    let fx = features(&s);
    assert_eq!(fx.features.iter().map(|entry| entry.code.as_str()).collect::<Vec<_>>(), ["sub d by c;"]);
    assert_eq!((fx.prefixes.len(), fx.prefixes[0].code.as_str()), (1, text));
}

/// A turned-off feature stays turned off in a file that is not all in the form a UFO has, and replaces nothing.
#[test]
fn a_turned_off_feature_beside_an_anon_block_replaces_nothing() {
    for end in ["\n", "\r\n"] {
        let mut f = Font::new("Features Test");
        Arc::make_mut(&mut f.features).features = vec![snippet("liga", "sub f i by fi;")];
        let mut s = session(f);
        let text = "anon TEST {\nx\n} TEST;\n\nfeature liga {\n# disabled\n#sub f l by fl;\n} liga;\n".replace('\n', end);
        run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "replace"}));
        let entries: Vec<(bool, String)> = features(&s).features.iter().map(|entry| (entry.disabled, entry.code.clone())).collect();
        assert_eq!(entries, [(false, "sub f i by fi;".to_string()), (true, "sub f l by fl;".to_string())], "{end:?}");
    }
}

/// What stands beside the language systems of a file comes in once, whatever language systems the font has.
#[test]
fn what_stands_beside_language_systems_comes_in_once() {
    let systems = |list: &[&str]| list.iter().map(|system| format!("languagesystem {system};\n")).collect::<String>();
    let lookup = "lookup L {\n  sub a by b;\n} L;";
    let fonts: [&[&str]; 4] = [&[], &["latn dflt"], &["DFLT dflt", "latn dflt"], &["DFLT dflt", "latn dflt", "cyrl dflt"]];
    let files: [&[&str]; 3] = [&["DFLT dflt"], &["DFLT dflt", "latn dflt"], &["DFLT dflt", "grek dflt"]];
    for have in fonts {
        for file in files {
            for (before, after) in [("# My font\n", ""), ("", lookup), ("# My font\n", lookup), ("", "")] {
                for how in ["add", "replace", "leaveOut"] {
                    let mut f = Font::new("Features Test");
                    if !have.is_empty() {
                        Arc::make_mut(&mut f.features).prefixes = vec![snippet("Languagesystems", &systems(have))];
                    }
                    let mut s = session(f);
                    let text = format!("{before}{}{after}\nfeature liga {{\n  sub f i by fi;\n}} liga;\n", systems(file));
                    let mut import = || {
                        run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": how}));
                        features(&s)
                    };
                    let (once, twice) = (import(), import());
                    let at = format!("{how}: {have:?} and {file:?}, {before:?} {after:?}");
                    assert_eq!(once, twice, "{at}");
                    let shared = once.prefixes.iter().map(|entry| entry.code.as_str()).collect::<String>();
                    for part in [before, after].into_iter().filter(|part| !part.is_empty()) {
                        assert_eq!(shared.matches(part.trim()).count(), 1, "{at}: {shared}");
                    }
                    for system in have.iter().chain(file).filter(|system| have.is_empty() || **system != "DFLT dflt") {
                        assert_eq!(shared.matches(&format!("languagesystem {system};")).count(), 1, "{at}: {shared}");
                    }
                }
            }
        }
    }
}

/// The names of a stylistic set are part of it, also where they do not stand in its code.
#[test]
fn a_stylistic_set_with_another_name_is_another_one() {
    let text = "feature ss01 {\nfeatureNames {\n  name \"Alt\";\n};\n# automatic\nsub a by b;\n} ss01;\n";
    let mut s = session(Font::new("Features Test"));
    run(&mut s, "file.importFeatures", json!({"text": text}));
    let labels = features(&s).features[0].labels.clone();
    assert_eq!(labels.len(), 1, "the name stands beside the code");
    let r = run(&mut s, "file.importFeatures", json!({"text": text, "onSameTag": "ask"}));
    assert_eq!((&r["sameTags"], &r["alreadyThere"]["features"]), (&json!([]), &json!(["ss01"])));
    let r = run(&mut s, "file.importFeatures", json!({"text": text.replace("Alt", "Other"), "onSameTag": "replace"}));
    assert_eq!(r["replaced"], json!(["ss01"]), "{r}");
    let fx = features(&s);
    assert_eq!((fx.features.len(), fx.features[0].labels[0].value.as_str()), (1, "Other"));
}

#[test]
fn import_features_refuses_hostile_files_with_messages() {
    let mut s = session(Font::new("Features Test"));
    for (text, expected) in [
        ("feature liga {\n  sub a by b;\n", "never closed"),
        ("} liga;", "closes no block"),
        ("feature liga { sub a by \"b; } liga;", "never closed"),
        ("anon TEST {\n stuff\n", "never closed"),
        ("", "no feature code"),
        (" \n\t\n", "no feature code"),
        ("include(a.fea", "no closing parenthesis"),
    ] {
        let e = refused(&mut s, "file.importFeatures", json!({"text": text}));
        assert!(e.contains(expected), "{text:?}: {e}");
    }
    let deep = format!("table X {}{} X;", "{".repeat(65), "}".repeat(65));
    let e = refused(&mut s, "file.importFeatures", json!({"text": deep}));
    assert!(e.contains("nested more than 64"), "{e}");
    let big = "#".repeat((16 << 20) + 1);
    let e = refused(&mut s, "file.importFeatures", json!({"text": big}));
    assert!(e.contains("at most"), "{e}");
    let e = refused(&mut s, "file.importFeatures", json!({"text": "x;", "file": "x.fea"}));
    assert!(e.contains("not both"), "{e}");
    let e = refused(&mut s, "file.importFeatures", json!({}));
    assert!(e.contains("give `file` or `text`"), "{e}");

    let dir = temp("hostile");
    std::fs::write(dir.join("a.fea"), "include(b.fea);\n").unwrap();
    std::fs::write(dir.join("b.fea"), "include(a.fea);\n").unwrap();
    std::fs::write(dir.join("missing.fea"), "include(nowhere.fea);\n").unwrap();
    std::fs::write(dir.join("binary.fea"), [0xff_u8, 0xfe, 0x00, 0x80]).unwrap();
    for (file, expected) in
        [("a.fea", "nested more than 50"), ("missing.fea", "does not exist"), ("binary.fea", "not UTF-8"), ("absent.fea", "cannot open")]
    {
        let e = refused(&mut s, "file.importFeatures", json!({"file": dir.join(file)}));
        assert!(e.contains(expected), "{file}: {e}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Groups: right T (T, Tcaron), left o (o, oacute). Master m01's pairs, left to right in stored
/// order: @T–@o −60, T–o −20.4, A–@o −15, A–V −80.5, A–missing 10; right to left: beh-ar–alef-ar
/// −30.
fn kerned_font() -> Font {
    let mut f = Font::new("Features Test");
    for name in ["T", "Tcaron", "o", "oacute", "A", "V", "alef-ar", "beh-ar"] {
        if f.glyph(name).is_none() {
            f.add_glyph(name, vec![], 600.0).unwrap();
        }
    }
    for (glyph, right, left) in [("T", Some("T"), None), ("Tcaron", Some("T"), None), ("o", None, Some("o")), ("oacute", None, Some("o"))] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
    }
    let master = f.masters[0].id.clone();
    let k = Arc::make_mut(&mut f.kerning);
    k.ltr.set(&master, "@MMK_L_T", "@MMK_R_o", -60.0);
    k.ltr.set(&master, "T", "o", -20.4);
    k.ltr.set(&master, "A", "@MMK_R_o", -15.0);
    k.ltr.set(&master, "A", "V", -80.5);
    k.ltr.set(&master, "A", "missing", 10.0);
    k.rtl.set(&master, "beh-ar", "alef-ar", -30.0);
    f
}

#[test]
fn export_features_writes_kerning_as_a_kern_feature() {
    let mut s = session(kerned_font());
    let r = run(&mut s, "file.exportFeatures", json!({"format": "fea-kern"}));
    let expected = "@MMK_L_T = [T Tcaron];\n@MMK_R_o = [o oacute];\n\nfeature kern {\nlookup kern_ltr {\n    pos T o -20;\n    pos A V -80;\n    enum pos A @MMK_R_o -15;\n    pos @MMK_L_T @MMK_R_o -60;\n} kern_ltr;\n\nlookup kern_rtl {\n    pos beh-ar alef-ar <-30 0 -30 0>;\n} kern_rtl;\n} kern;\n";
    assert_eq!(r["text"], expected);
    assert_eq!(r["pairs"], 5);
    assert_eq!(r["classes"], 2);
    assert_eq!(r["warnings"], json!(["1 kerning pair was left out: it names a glyph the font does not have"]));

    let dir = temp("kern");
    let r = run(&mut s, "file.exportFeatures", json!({"format": "fea-kern", "destination": dir}));
    let path = PathBuf::from(r["path"].as_str().unwrap());
    assert!(path.file_name().unwrap().to_string_lossy().ends_with("-kern.fea"), "{path:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected, "the file holds what the text gives");
    let _ = std::fs::remove_dir_all(&dir);

    let mut bare = session(Font::new("Features Test"));
    let e = bare.execute("file.exportFeatures", &json!({"format": "fea-kern"})).unwrap_err().to_string();
    assert!(e.contains("no kerning pairs"), "{e}");
    let e = bare.execute("file.exportFeatures", &json!({"format": "afm"})).unwrap_err().to_string();
    assert!(e.contains("fea or fea-kern"), "{e}");
}

/// Where a glyph–group and a group–glyph pair cover the same two glyphs, the glyph–group one applies in the font. A
/// feature file applies the rule written first, so the rules go out in that order, not in the stored one.
#[test]
fn exported_exceptions_stand_in_the_order_they_apply() {
    let mut f = Font::new("Features Test");
    for (glyph, right, left, bottom, top) in [("H", Some("H"), None, Some("H"), None), ("K", None, Some("K"), None, Some("K"))] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
        g.kern_groups.bottom = bottom.map(str::to_string);
        g.kern_groups.top = top.map(str::to_string);
    }
    let master = f.masters[0].id.clone();
    let k = Arc::make_mut(&mut f.kerning);
    k.ltr.set(&master, "@MMK_L_H", "K", -5.0);
    k.ltr.set(&master, "H", "@MMK_R_K", -7.0);
    k.vertical.set(&master, "@MMK_T_H", "K", -5.0);
    k.vertical.set(&master, "H", "@MMK_B_K", -7.0);
    let mut s = session(f);
    for direction in ["ltr", "vertical"] {
        let applied = run(&mut s, "kerning.groupsEditor", json!({"direction": direction, "pair": {"left": "H", "right": "K"}}));
        assert_eq!(applied["combinations"]["rows"][0]["value"], json!(-7.0), "{direction}");
    }
    let r = run(&mut s, "file.exportFeatures", json!({"format": "fea-kern"}));
    let text = r["text"].as_str().unwrap();
    for (applies, covered) in
        [("enum pos H @MMK_R_K -7;", "enum pos @MMK_L_H K -5;"), ("enum pos H @MMK_B_K <0 0 0 -7>;", "enum pos @MMK_T_H K <0 0 0 -5>;")]
    {
        let at = |rule: &str| text.find(rule).unwrap_or_else(|| panic!("{rule}: {text}"));
        assert!(at(applies) < at(covered), "{text}");
    }
}

/// The font of `kerned_font` with its kerning and groups taken away.
fn unkerned_font() -> Font {
    let mut f = kerned_font();
    f.kerning = Arc::default();
    for name in ["T", "Tcaron", "o", "oacute"] {
        f.glyph_mut(name).unwrap().kern_groups = Default::default();
    }
    f
}

#[test]
fn import_kerning_reads_back_what_export_writes() {
    let text = run(&mut session(kerned_font()), "file.exportFeatures", json!({"format": "fea-kern"}))["text"].as_str().unwrap().to_string();
    let mut s = session(unkerned_font());
    let r = run(&mut s, "metrics.importKerning", json!({"text": text}));
    assert_eq!(r["kerning"]["pairs"], 5, "the pair naming a missing glyph was not exported");
    assert_eq!(r["kerning"]["directions"], json!(["ltr", "rtl"]));
    assert_eq!(r["skipped"], json!([]));
    let font = s.doc().unwrap().font.clone();
    assert_eq!(font.glyph("Tcaron").unwrap().kern_groups.right.as_deref(), Some("T"));
    assert_eq!(font.glyph("oacute").unwrap().kern_groups.left.as_deref(), Some("o"));
    assert_eq!(font.glyph("o").unwrap().kern_groups.right, None);
    // The same table: it exports to the same rules (the class lines may come in another order).
    let again = run(&mut s, "file.exportFeatures", json!({"format": "fea-kern"}));
    let sorted = |t: &str| {
        let mut lines: Vec<String> = t.lines().map(str::to_string).collect();
        lines.sort();
        lines
    };
    assert_eq!(sorted(again["text"].as_str().unwrap()), sorted(&text));
    assert_eq!(again["warnings"], json!([]));
    // One undo step puts the empty table back.
    run(&mut s, "edit.undo", json!({}));
    let font = s.doc().unwrap().font.clone();
    assert!(font.glyph("Tcaron").unwrap().kern_groups.right.is_none());
}

/// Vertical pairs alone: bottom group `flat` (A, H), top groups `bar` (T, V) and `flat` (O); no
/// horizontal kerning. A–T has a value of its own, A–@bar another than the groups'.
fn vertical_font() -> Font {
    let mut f = Font::new("Features Test");
    for (glyph, top, bottom) in
        [("A", None, Some("flat")), ("H", None, Some("flat")), ("T", Some("bar"), None), ("V", Some("bar"), None), ("O", Some("flat"), None)]
    {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.top = top.map(str::to_string);
        g.kern_groups.bottom = bottom.map(str::to_string);
    }
    let master = f.masters[0].id.clone();
    let k = &mut Arc::make_mut(&mut f.kerning).vertical;
    k.set(&master, "@MMK_T_flat", "@MMK_B_bar", -30.5);
    k.set(&master, "@MMK_T_flat", "@MMK_B_flat", 8.0);
    k.set(&master, "A", "T", 12.0);
    k.set(&master, "A", "@MMK_B_bar", 3.0);
    k.set(&master, "@MMK_T_flat", "X", 40.0);
    f
}

const VERTICAL_FEA: &str = "@MMK_T_flat = [A H];\n@MMK_B_bar = [T V];\n@MMK_B_flat = [O];\n\nfeature vkrn {\nlookup kern_vertical {\n    pos A T <0 0 0 12>;\n    enum pos A @MMK_B_bar <0 0 0 3>;\n    enum pos @MMK_T_flat X <0 0 0 40>;\n    pos @MMK_T_flat @MMK_B_bar <0 0 0 -30>;\n    pos @MMK_T_flat @MMK_B_flat <0 0 0 8>;\n} kern_vertical;\n} vkrn;\n";

#[test]
fn vertical_kerning_goes_out_as_vkrn_and_comes_back() {
    let sorted = |t: &str| {
        let mut lines: Vec<String> = t.lines().map(str::to_string).collect();
        lines.sort();
        lines
    };
    let mut s = session(vertical_font());
    let r = run(&mut s, "file.exportFeatures", json!({"format": "fea-kern"}));
    assert_eq!(sorted(r["text"].as_str().unwrap()), sorted(VERTICAL_FEA), "{}", r["text"]);
    assert_eq!((&r["pairs"], &r["classes"], &r["warnings"]), (&json!(5), &json!(3), &json!([])));

    // Beside horizontal kerning it is a second feature.
    let mut both = kerned_font();
    let master = both.masters[0].id.clone();
    Arc::make_mut(&mut both.kerning).vertical.set(&master, "A", "V", 25.0);
    let text = run(&mut session(both), "file.exportFeatures", json!({"format": "fea-kern"}))["text"].as_str().unwrap().to_string();
    assert!(text.ends_with("} kern;\n\nfeature vkrn {\nlookup kern_vertical {\n    pos A V <0 0 0 25>;\n} kern_vertical;\n} vkrn;\n"), "{text}");

    let mut plain = vertical_font();
    plain.kerning = Arc::default();
    for name in ["A", "H", "T", "V", "O"] {
        plain.glyph_mut(name).unwrap().kern_groups = Default::default();
    }
    let mut s = session(plain);
    let r = run(&mut s, "metrics.importKerning", json!({"text": VERTICAL_FEA}));
    assert_eq!((&r["kerning"]["directions"], &r["kerning"]["pairs"], &r["skipped"]), (&json!(["vertical"]), &json!(5), &json!([])));
    let font = s.font().unwrap();
    let want = vertical_font();
    for g in want.glyphs.iter() {
        assert_eq!(font.glyph(&g.name).unwrap().kern_groups, g.kern_groups, "{}", g.name);
    }
    let again = run(&mut s, "file.exportFeatures", json!({"format": "fea-kern"}));
    assert_eq!(sorted(again["text"].as_str().unwrap()), sorted(VERTICAL_FEA));
}

/// The y advance the `vkrn` feature of `font` gives each pair of `letters`: per lookup the first
/// subtable that applies.
fn vkrn_values(bytes: &[u8], letters: &str) -> Vec<(char, char, i32)> {
    use skrifa::MetadataProvider;
    use skrifa::raw::TableProvider;
    use skrifa::raw::tables::gpos::{PairPos, PositionSubtables};
    use skrifa::raw::types::GlyphId16;
    let font = skrifa::FontRef::new(bytes).unwrap();
    let gpos = font.gpos().unwrap();
    let features = gpos.feature_list().unwrap();
    let record = features.feature_records().iter().find(|r| r.feature_tag() == "vkrn").expect("a vkrn feature");
    let lookups: Vec<u16> = record.feature(features.offset_data()).unwrap().lookup_list_indices().iter().map(|i| i.get()).collect();
    let list = gpos.lookup_list().unwrap();
    let value = |g1: GlyphId16, g2: GlyphId16| {
        let mut total = 0;
        for li in &lookups {
            let PositionSubtables::Pair(subtables) = list.lookups().get(usize::from(*li)).unwrap().subtables().unwrap() else {
                panic!("a pair lookup")
            };
            for sub in subtables.iter() {
                match sub.unwrap() {
                    PairPos::Format1(t) => {
                        let Some(i) = t.coverage().unwrap().get(g1) else { continue };
                        if let Some(r) = t.pair_sets().get(usize::from(i)).unwrap().find_pair_value_record(g2) {
                            assert_eq!(r.value_record1().x_advance().unwrap_or(0), 0);
                            total += r.value_record1().y_advance().map_or(0, i32::from);
                            break;
                        }
                    }
                    PairPos::Format2(t) => {
                        if t.coverage().unwrap().get(g1).is_none() {
                            continue;
                        }
                        let (c1, c2) = (t.class_def1().unwrap().get(g1), t.class_def2().unwrap().get(g2));
                        if let Some([v, _]) = t.value_record_refs(c1, c2) {
                            total += v.y_advance().map_or(0, i32::from);
                        }
                        break;
                    }
                }
            }
        }
        total
    };
    let gid = |c: char| GlyphId16::try_from(font.charmap().map(c).unwrap()).unwrap();
    letters.chars().flat_map(|a| letters.chars().map(move |b| (a, b))).map(|(a, b)| (a, b, value(gid(a), gid(b)))).collect()
}

#[test]
fn exported_vertical_kerning_compiles_to_the_values_of_the_generated_vkrn() {
    let dir = temp("vkrn");
    let build = |font: Font, name: &str| {
        let out = dir.join(name);
        run(&mut session(font), "font.compile", json!({"formats": ["ttf"], "destination": out, "timestamp": 0}));
        std::fs::read(&out).unwrap()
    };
    let generated = vkrn_values(&build(vertical_font(), "Generated.ttf"), "AHTVOX");
    let text = run(&mut session(vertical_font()), "file.exportFeatures", json!({"format": "fea-kern"}))["text"].clone();
    let mut plain = vertical_font();
    plain.kerning = Arc::default();
    let mut s = session(plain);
    run(&mut s, "file.importFeatures", json!({"text": text}));
    let written = vkrn_values(&build(s.font().unwrap().clone(), "Written.ttf"), "AHTVOX");
    assert_eq!(written, generated);
    let kerned: Vec<_> = generated.into_iter().filter(|(_, _, v)| *v != 0).collect();
    assert_eq!(
        kerned,
        [('A', 'T', 12), ('A', 'V', 3), ('A', 'O', 8), ('A', 'X', 40), ('H', 'T', -30), ('H', 'V', -30), ('H', 'O', 8), ('H', 'X', 40)]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_kerning_reads_hand_written_rules_and_refuses_hostile_input() {
    let mut s = session(unkerned_font());
    let text = "@a = [A];\n@b = [V];\nfeature kern {\n  lookupflag RightToLeft;\n  pos alef-ar beh-ar -7;\n  lookupflag 0;\n  enum pos @a V -5;\n  pos @a @b -9;\n  pos A 4;\n} kern;\nfeature liga { sub A by V; } liga;\n";
    let r = run(&mut s, "metrics.importKerning", json!({"text": text}));
    assert_eq!(r["kerning"]["pairs"], 3);
    assert_eq!(r["skipped"].as_array().unwrap().len(), 2, "{r}");
    let font = s.doc().unwrap().font.clone();
    // An enum rule is a glyph-group pair and a class pair is a group pair, in command spelling.
    let master = font.masters[0].id.clone();
    let pairs = font.kerning.ltr.0.iter().find(|m| m.master == master).unwrap();
    assert_eq!(pairs.firsts.len(), 1);
    assert!(font.kerning.rtl.0.iter().any(|m| m.master == master && !m.firsts.is_empty()));

    let many: String = (0..262_200).map(|i| format!("@c{i} = [A];\n")).collect();
    let e = refused(&mut s, "metrics.importKerning", json!({"text": many}));
    assert!(e.contains("more than 262144 classes"), "{e}");
    let e = refused(&mut s, "metrics.importKerning", json!({"text": "feature kern { pos A V 99999; } kern;"}));
    assert!(e.contains("outside -32768 to 32767"), "{e}");
    let e = refused(&mut s, "metrics.importKerning", json!({"text": "feature kern { pos A V -5;"}));
    assert!(e.contains("not closed"), "{e}");
    let e = refused(&mut s, "metrics.importKerning", json!({"text": "feature liga { sub A by V; } liga;"}));
    assert!(e.contains("no kerning rules"), "{e}");
    let e = refused(&mut s, "metrics.importKerning", json!({}));
    assert!(e.contains("give `path` or `text`"), "{e}");
}

/// A file of one class name repeated is named in one pass, not by counting from 2 for each.
#[test]
fn import_features_numbers_many_equal_names_quickly() {
    let mut s = session(Font::new("Features Test"));
    let count = 50_000;
    let started = std::time::Instant::now();
    run(&mut s, "file.importFeatures", json!({"text": "@A = [a];\n".repeat(count)}));
    assert!(started.elapsed() < std::time::Duration::from_secs(60), "took {:?}", started.elapsed());
    let f = features(&s);
    assert_eq!((names(&f.classes)[..3].to_vec(), f.classes[count - 1].name.clone()), (vec!["A", "A2", "A3"], format!("A{count}")));
}
