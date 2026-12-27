//! Glyph property commands: renaming with references, Find and Replace, Update Glyph Info, the
//! property setters, Copy Glyph Names and the glyph-name and glyph-data queries.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::compile::{Options, compile_ttf};
use glyphcraft_engine::model::plist::{Array, Str, Value as Plist};
use glyphcraft_engine::model::{
    Alignment, ColorLabel, Component, ComponentInfo, ComponentInfoBox, Features, GLYPH_ORDER_PARAM, Glyph, Shape, Snippet,
};
use glyphcraft_testkit::{check_session, rect};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Runs a command that must fail, checks that the font is the same object as before, and
/// returns the message.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let e = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: a refused command changed the font");
    e
}

fn names(s: &Session) -> Vec<String> {
    s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect()
}

fn info(s: &mut Session, glyph: &str) -> Value {
    run(s, "glyph.getInfo", json!({"glyphs": [glyph]}))["glyphs"][0].clone()
}

/// A font where `part` is drawn, used as a component and as the left metrics key of `B`, kerned
/// on both sides against `V`, a member of a UFO group, and named in the glyphOrder parameter.
fn built(part: &str) -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": part}));
    run(&mut s, "path.addPath", json!({"glyph": part, "nodes": rect(50.0, 0.0, 300.0, 200.0)}));
    s.edit("references", |f| {
        {
            let mut b = f.glyph_mut("B")?;
            // Alignment off keeps the component where it is drawn: re-alignment after the rename
            // would otherwise move it, and this test is about references only.
            let mut c = Component::new(part, 100.0, 0.0);
            c.info = ComponentInfoBox::new(ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
            b.layers[0].shapes.push(Shape::Component(c));
            b.info.metrics_keys.left = Some(format!("=={part}+10"));
        }
        let k = Arc::make_mut(&mut f.kerning);
        k.ltr.set("m01", part, "V", -40.0);
        k.ltr.set("m01", "V", part, -30.0);
        Arc::make_mut(&mut f.groups).push(glyphcraft_engine::model::Group { name: "parts".into(), members: vec![part.into(), "B".into()] });
        let mut order: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).filter(|n| n != part).collect();
        order.insert(2, part.to_string());
        let items = order.iter().map(|n| Plist::String(Str::new(n.as_str()))).collect();
        Arc::make_mut(&mut f.info).params.set(GLYPH_ORDER_PARAM, Plist::Array(Array { items, ..Default::default() }));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn rename_follows_references_like_a_font_built_under_the_new_name() {
    let mut renamed = built("part");
    let r = run(&mut renamed, "glyph.rename", json!({"glyph": "part", "newName": "piece"}));
    assert_eq!(r["glyph"], "piece");
    assert_eq!(r["stillUsed"], json!([]));
    assert_eq!(r["updated"].as_array().unwrap().len(), 6, "{}", r["updated"]);
    let expected = built("piece");
    assert_eq!(*renamed.font().unwrap(), *expected.font().unwrap(), "the model equals the font built with the new name");

    let a = compile_ttf(renamed.font().unwrap(), &Options::default()).unwrap();
    let b = compile_ttf(expected.font().unwrap(), &Options::default()).unwrap();
    assert!(a.glyph_order.iter().any(|n| n == "piece"));
    assert_eq!(a.bytes, b.bytes, "the compiled fonts are byte-identical");

    // One undo step brings every reference back.
    run(&mut renamed, "edit.undo", json!({}));
    assert_eq!(*renamed.font().unwrap(), *built("part").font().unwrap());

    // Find and Replace renames through the same path.
    let mut replaced = built("part");
    let r = run(&mut replaced, "edit.findAndReplace", json!({"glyphs": ["part", "B"], "find": "part", "replace": "piece"}));
    assert_eq!(r["renamed"], json!([{"from": "part", "to": "piece"}]), "{r}");
    assert_eq!(*replaced.font().unwrap(), *expected.font().unwrap());
    let c = compile_ttf(replaced.font().unwrap(), &Options::default()).unwrap();
    assert_eq!(c.bytes, b.bytes, "Find and Replace exports the font built with the new name");
}

#[test]
fn rename_converts_names_follows_the_data_and_refuses_clashes() {
    let mut s = Session::with_document();
    let r = run(&mut s, "glyph.rename", json!({"glyph": "A", "newName": "plus"}));
    assert_eq!(r["unicodes"], json!(["002B"]), "a new base name takes the data's code point");
    let r = run(&mut s, "glyph.rename", json!({"glyph": "plus", "newName": "plus.sc"}));
    assert_eq!(r["unicodes"], json!(["002B"]), "a suffix change keeps the code points");
    let r = run(&mut s, "glyph.rename", json!({"glyph": "Z", "newName": "zzzz"}));
    assert_eq!(r["unicodes"], json!(["005A"]), "a name the data does not know keeps them");
    let r = run(&mut s, "glyph.rename", json!({"glyph": "Y", "newName": "uni0416"}));
    assert_eq!((&r["glyph"], &r["unicodes"]), (&json!("Zhe-cy"), &json!(["0416"])), "a production name becomes the nice name");
    let r = run(&mut s, "glyph.rename", json!({"glyph": "W", "newName": "uni0416", "updateInfo": false}));
    assert_eq!((&r["glyph"], &r["unicodes"]), (&json!("uni0416"), &json!(["0057"])), "updateInfo off renames as given");

    s.edit("custom naming", |f| {
        Arc::make_mut(&mut f.info).settings.disables_nice_names = Some(true);
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "glyph.rename", json!({"glyph": "X", "newName": "uni0417"}));
    assert_eq!((&r["glyph"], &r["unicodes"]), (&json!("uni0417"), &json!(["0417"])), "custom naming keeps the typed name");

    assert!(refused(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "C"})).contains("already a glyph `C`"));
    assert!(refused(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "a b"})).contains("illegal character"));
    assert!(refused(&mut s, "glyph.rename", json!({"glyph": "nope", "newName": "x"})).contains("no glyph"));
    check_session(&s).unwrap();
}

/// Other names of the letter a glyph is: the glyph takes the one that is typed, with the letter's code. A name whose
/// usual name another glyph has is refused with both names.
#[test]
fn a_glyph_with_the_usual_name_takes_another_name_of_its_letter() {
    for (usual, typed, code) in
        [("peh-ar", "uni067E", "067E"), ("Zhe-cy", "uni0416", "0416"), ("Zhe-cy", "afii10024", "0416"), ("A", "uni0041", "0041")]
    {
        let mut s = Session::with_document();
        run(&mut s, "glyph.addGlyphs", json!({"text": usual, "onExisting": "keep"}));
        let dry = run(&mut s, "glyph.rename", json!({"glyph": usual, "newName": typed, "dryRun": true}));
        let r = run(&mut s, "glyph.rename", json!({"glyph": usual, "newName": typed}));
        assert_eq!((&r["glyph"], &r["typed"], &r["unicodes"]), (&json!(typed), &json!(typed), &json!([code])), "{usual}");
        assert_eq!(dry, r, "{usual}");
        assert!(s.font().unwrap().glyph(usual).is_none() && s.font().unwrap().glyph(typed).is_some());
        // The usual name comes back by typing it.
        assert_eq!(run(&mut s, "glyph.rename", json!({"glyph": typed, "newName": usual}))["glyph"], usual);
    }
    // It stays the same letter, so it keeps every code it has, however it is renamed; without any it gets the data's.
    for (from, to, has, then) in [
        ("Zhe-cy", "afii10024", &["0416", "E000"][..], &["0416", "E000"][..]),
        ("Zhe-cy", "afii10024.alt", &["0416"][..], &["0416"][..]),
        ("A", "uni0041", &["0041", "0391"][..], &["0041", "0391"][..]),
        ("A", "uni0041", &[][..], &["0041"][..]),
        ("A", "Zhe-cy", &["0041", "0391"][..], &["0416"][..]),
    ] {
        for replaces in [false, true] {
            let mut s = Session::with_document();
            run(&mut s, "glyph.addGlyphs", json!({"text": from, "onExisting": "keep"}));
            run(&mut s, "glyph.setUnicodes", json!({"glyphs": [from], "unicodes": has}));
            // Rename Glyph makes `Zhe-cy.alt` of the second name; Find and Replace takes names as they are.
            let now = if replaces {
                run(&mut s, "edit.findAndReplace", json!({"glyphs": [from], "find": from, "replace": to}))["renamed"][0]["to"].clone()
            } else {
                run(&mut s, "glyph.rename", json!({"glyph": from, "newName": to}))["glyph"].clone()
            };
            let codes: Vec<String> = s.font().unwrap().glyph(now.as_str().unwrap()).unwrap().unicodes.iter().map(|c| format!("{c:04X}")).collect();
            assert_eq!(codes, then, "{from} to {to}, by Find and Replace: {replaces}");
        }
    }
    let mut s = Session::with_document();
    let e = refused(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "uni0043"}));
    assert!(e.contains("already a glyph `C`, the usual name of `uni0043`"), "{e}");
}

/// The component and the metrics key of a locked glyph name the same glyph after a rename; nothing else of it changes.
#[test]
fn a_locked_glyph_follows_the_glyphs_it_uses() {
    let renames = [
        ("glyph.rename", json!({"glyph": "part", "newName": "piece", "dryRun": true}), "B"),
        ("glyph.rename", json!({"glyph": "part", "newName": "piece"}), "B"),
        ("edit.findAndReplace", json!({"glyphs": ["part"], "find": "part", "replace": "piece"}), "B"),
        // The locked glyph and its base in one edit.
        ("font.renameGlyphsByNamelist", json!({"text": "0xE000 piece\n0x0042 B.new\n", "glyphs": ["part", "B"]}), "B.new"),
    ];
    let encoded = || {
        let mut s = built("part");
        run(&mut s, "glyph.setUnicodes", json!({"glyphs": ["part"], "unicodes": ["E000"]}));
        run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B"], "locked": true}));
        s
    };
    for (id, p, name) in renames {
        let mut s = encoded();
        let was = s.font().unwrap().glyph("B").unwrap().clone();
        run(&mut s, id, p.clone());
        if p["dryRun"] == true {
            assert_eq!(**s.font().unwrap().glyph("B").unwrap(), *was, "{id}: nothing is done yet");
            continue;
        }
        let mut wanted = Glyph::clone(&was);
        wanted.name = name.into();
        for shape in &mut wanted.layers[0].shapes {
            if let Shape::Component(c) = shape {
                c.glyph = "piece".into();
            }
        }
        wanted.info.metrics_keys.left = Some("==piece+10".into());
        assert_eq!(**s.font().unwrap().glyph(name).unwrap(), wanted, "{id}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(**s.font().unwrap().glyph("B").unwrap(), *was, "{id}: undone");
    }
    // Renamed without its references, the locked glyph would lose what it draws.
    let names_only = json!({"text": "0xE000 piece\n", "glyphs": ["part"], "updateReferences": false});
    let e = refused(&mut encoded(), "font.renameGlyphsByNamelist", names_only);
    assert!(e.contains("glyph `B` is locked"), "{e}");

    let mut s = built("part");
    // A locked glyph itself may be renamed.
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["C"], "locked": true}));
    run(&mut s, "glyph.rename", json!({"glyph": "C", "newName": "C.alt"}));
    assert!(s.font().unwrap().glyph("C.alt").is_some());
}

#[test]
fn find_and_replace_renames_all_or_nothing() {
    let mut s = built("part");
    let r = run(&mut s, "edit.findAndReplace", json!({"glyphs": ["a", "b", "part"], "find": "", "replace": ".ss01"}));
    assert_eq!(r["renamed"].as_array().unwrap().len(), 3);
    let font = s.font().unwrap();
    assert!(font.glyph("a.ss01").is_some() && font.glyph("a").is_none());
    assert_eq!(font.glyph("a.ss01").unwrap().unicodes, [0x61], "a suffix change keeps the code points");
    let b = font.glyph("B").unwrap();
    assert!(matches!(&b.layers[0].shapes[0], Shape::Component(c) if c.glyph == "part.ss01"), "references follow");

    let r = run(&mut s, "edit.findAndReplace", json!({"glyphs": ["a.ss01", "b.ss01"], "find": "ss01", "replace": "ss02"}));
    assert_eq!(r["renamed"], json!([{"from": "a.ss01", "to": "a.ss02"}, {"from": "b.ss01", "to": "b.ss02"}]));

    // A clash anywhere refuses the whole batch.
    let e = refused(&mut s, "edit.findAndReplace", json!({"glyphs": ["a.ss02", "b.ss02", "c"], "find": "c", "replace": "d"}));
    assert!(e.contains("`c` to `d`: the name is taken"), "{e}");
    let e = refused(&mut s, "edit.findAndReplace", json!({"glyphs": ["a.ss02", "b.ss02"], "find": "a", "replace": "b"}));
    assert!(e.contains("taken"), "{e}");
    let e = refused(&mut s, "edit.findAndReplace", json!({"glyphs": ["a.ss02", "b.ss02"], "find": ".", "replace": " "}));
    assert!(e.contains("nothing was renamed"), "{e}");

    // One undo step per batch.
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("a.ss01").is_some() && s.font().unwrap().glyph("b.ss01").is_some());
    check_session(&s).unwrap();
}

#[test]
fn find_and_replace_with_a_regular_expression_uses_numbered_groups() {
    let mut s = built("x.cv03");
    run(&mut s, "glyph.newGlyph", json!({"name": "y.cv12"}));
    let r = run(
        &mut s,
        "edit.findAndReplace",
        json!({"glyphs": ["x.cv03", "y.cv12", "a"], "find": "\\.cv(\\d)(\\d)", "replace": ".ss\\2\\1", "regex": true}),
    );
    assert_eq!(r["renamed"], json!([{"from": "x.cv03", "to": "x.ss30"}, {"from": "y.cv12", "to": "y.ss21"}]));
    let b = s.font().unwrap().glyph("B").unwrap().clone();
    assert!(matches!(&b.layers[0].shapes[0], Shape::Component(c) if c.glyph == "x.ss30"), "references follow");
    // Every match in a name is replaced; `\0` is the whole match.
    let r = run(&mut s, "edit.findAndReplace", json!({"glyphs": ["x.ss30"], "find": "[0-9]", "replace": "\\0\\0", "regex": true}));
    assert_eq!(r["renamed"], json!([{"from": "x.ss30", "to": "x.ss3300"}]));

    for (find, replace, needle) in
        [("(", "x", "`(`"), ("a(b)", "\\2", "group \\2"), ("(?:a{1000}){1000}", "x", "cannot be used"), ("^", ".", "nothing was renamed")]
    {
        let e = refused(&mut s, "edit.findAndReplace", json!({"glyphs": ["a", "b"], "find": find, "replace": replace, "regex": true}));
        assert!(e.contains(needle), "{find} → {replace}: {e}");
    }
    check_session(&s).unwrap();
}

#[test]
fn find_and_replace_without_match_case_ignores_case() {
    let mut s = built("A.Alt");
    run(&mut s, "glyph.newGlyph", json!({"name": "b.alt"}));
    let names = json!(["A.Alt", "b.alt"]);
    // Case-sensitive by default: only `b.alt` has `.alt`.
    let r = run(&mut s, "edit.findAndReplace", json!({"glyphs": names, "find": ".alt", "replace": ".ss01"}));
    assert_eq!(r["renamed"], json!([{"from": "b.alt", "to": "b.ss01"}]));
    // Match Case off: plain find matches regardless of case, and regex syntax in it is plain text.
    let r = run(&mut s, "edit.findAndReplace", json!({"glyphs": ["A.Alt", "b.ss01"], "find": ".ALT", "replace": ".ss02", "matchCase": false}));
    assert_eq!(r["renamed"], json!([{"from": "A.Alt", "to": "A.ss02"}]));
    let r = run(&mut s, "edit.findAndReplace", json!({"glyphs": ["b.ss01"], "find": "s+0", "replace": "_", "matchCase": false}));
    assert_eq!(r["renamed"], json!([]), "plain find escapes regex syntax");
    let r = run(
        &mut s,
        "edit.findAndReplace",
        json!({"glyphs": ["A.ss02", "b.ss01"], "find": "^(.)\\.SS", "replace": "\\1.alt", "regex": true, "matchCase": false}),
    );
    assert_eq!(r["renamed"], json!([{"from": "A.ss02", "to": "A.alt02"}, {"from": "b.ss01", "to": "b.alt01"}]));
    check_session(&s).unwrap();
}

#[test]
fn update_glyph_info_renames_resyncs_and_drops_overrides() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "uni0416"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "uni0042"}));
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["A"], "category": "Symbol"}));
    run(&mut s, "glyph.setNote", json!({"glyphs": ["A"], "note": "keep me"}));
    let r = run(&mut s, "glyph.updateGlyphInfo", json!({"glyphs": ["uni0416", "uni0042", "A"]}));
    assert_eq!(r["glyphs"], json!(["Zhe-cy", "uni0042", "A"]));
    assert_eq!(r["renamed"], json!([{"from": "uni0416", "to": "Zhe-cy"}]));
    assert_eq!(r["kept"][0]["glyph"], "uni0042");
    assert_eq!(r["kept"][0]["name"], "B");
    let a = info(&mut s, "A");
    assert_eq!(a["properties"]["category"], json!({"value": "Letter", "source": "database"}));
    assert_eq!(a["note"], "keep me");
    assert_eq!(info(&mut s, "Zhe-cy")["unicodes"], json!(["0416"]));

    // Under custom naming the names stay.
    run(&mut s, "glyph.newGlyph", json!({"name": "uni0417"}));
    s.edit("custom naming", |f| {
        Arc::make_mut(&mut f.info).settings.disables_nice_names = Some(true);
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "glyph.updateGlyphInfo", json!({"glyphs": ["uni0417"]}));
    assert_eq!(r["renamed"], json!([]));
    assert!(s.font().unwrap().glyph("uni0417").is_some());
}

#[test]
fn database_property_setters_override_and_null_returns_to_the_data() {
    let mut s = Session::with_document();
    let glyphs = json!(["A", "B"]);
    run(&mut s, "glyph.setProductionName", json!({"glyphs": glyphs, "productionName": "uniF000"}));
    run(&mut s, "glyph.setScript", json!({"glyphs": glyphs, "script": "cyrillic"}));
    run(&mut s, "glyph.setCategory", json!({"glyphs": glyphs, "category": "Symbol", "subCategory": "Math"}));
    run(&mut s, "glyph.setCase", json!({"glyphs": glyphs, "case": "noCase"}));
    run(&mut s, "glyph.setDirection", json!({"glyphs": glyphs, "direction": "RTL"}));
    let b = info(&mut s, "B");
    let p = &b["properties"];
    assert_eq!(p["productionName"], json!({"value": "uniF000", "source": "stored"}));
    assert_eq!(p["script"], json!({"value": "cyrillic", "source": "stored"}));
    assert_eq!(p["category"], json!({"value": "Symbol", "source": "stored"}));
    assert_eq!(p["subCategory"], json!({"value": "Math", "source": "stored"}));
    assert_eq!(p["case"], json!({"value": null, "source": "stored"}));
    assert_eq!(p["direction"], json!({"value": "RTL", "source": "stored"}));
    assert_eq!(b["hasCustomInfo"], true);
    assert_eq!(
        run(&mut s, "glyphData.productionName", json!({"glyphs": ["B", "C"]}))["glyphs"],
        json!([{"glyph": "B", "productionName": "uniF000", "source": "stored"}, {"glyph": "C", "productionName": "C", "source": "default"}])
    );

    run(&mut s, "glyph.setProductionName", json!({"glyphs": glyphs, "productionName": null}));
    run(&mut s, "glyph.setScript", json!({"glyphs": glyphs, "script": ""}));
    run(&mut s, "glyph.setCategory", json!({"glyphs": glyphs, "category": null, "subCategory": null}));
    run(&mut s, "glyph.setCase", json!({"glyphs": glyphs, "case": null}));
    run(&mut s, "glyph.setDirection", json!({"glyphs": glyphs, "direction": null}));
    let b = info(&mut s, "B");
    assert_eq!(b["properties"]["category"], json!({"value": "Letter", "source": "database"}));
    assert_eq!(b["properties"]["case"], json!({"value": "upper", "source": "database"}));
    assert_eq!(b["hasCustomInfo"], false);
    assert!(s.font().unwrap().glyph("B").unwrap().info.is_default(), "nothing stored is left");

    for (id, p) in [
        ("glyph.setCategory", json!({"glyphs": glyphs, "category": "Letters"})),
        ("glyph.setCategory", json!({"glyphs": glyphs})),
        ("glyph.setCase", json!({"glyphs": glyphs, "case": "title"})),
        ("glyph.setCase", json!({"glyphs": glyphs})),
        ("glyph.setDirection", json!({"glyphs": glyphs, "direction": "up"})),
        ("glyph.setScript", json!({"glyphs": glyphs, "script": "Latin"})),
        ("glyph.setProductionName", json!({"glyphs": glyphs, "productionName": "a b"})),
        ("glyph.setProductionName", json!({"glyphs": [], "productionName": "x"})),
    ] {
        refused(&mut s, id, p);
    }
}

#[test]
fn export_colour_labels_tags_notes_and_sort_names() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.setExport", json!({"glyphs": ["A", "B"], "export": false}));
    assert!(!s.font().unwrap().glyph("B").unwrap().export);

    run(&mut s, "glyph.setColorLabel", json!({"glyphs": ["A", "B"], "color": "Light Green"}));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().info.color, Some(ColorLabel::Index(4)));
    run(&mut s, "glyph.setColorLabel", json!({"glyphs": ["A"], "color": null}));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().info.color, None);
    refused(&mut s, "glyph.setColorLabel", json!({"glyphs": ["A"], "color": 12}));

    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["C"], "locked": true}));
    let r = run(&mut s, "glyph.setLayerColorLabel", json!({"glyphs": ["A", "C"], "color": 3}));
    assert_eq!(r["glyphs"], json!(["A"]));
    assert_eq!(r["skipped"][0]["glyph"], "C");
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layers[0].info.color, Some(ColorLabel::Index(3)));

    run(&mut s, "glyph.setTags", json!({"glyphs": ["A", "B"], "tags": ["round", " Top ", "round"]}));
    assert_eq!(s.font().unwrap().glyph("B").unwrap().info.tags, ["Top", "round"]);
    run(&mut s, "glyph.addTag", json!({"glyphs": ["A", "D"], "tag": "accent"}));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().info.tags, ["Top", "accent", "round"]);
    run(&mut s, "glyph.removeTag", json!({"glyphs": ["A", "B", "D"], "tag": "round"}));
    assert_eq!(s.font().unwrap().glyph("B").unwrap().info.tags, ["Top"]);
    assert_eq!(s.font().unwrap().glyph("D").unwrap().info.tags, ["accent"]);
    refused(&mut s, "glyph.addTag", json!({"glyphs": ["A"], "tag": "a,b"}));
    // Several tags at once are one undo step; a bad one refuses them all.
    let before = s.font().unwrap().glyph("E").unwrap().info.tags.clone();
    refused(&mut s, "glyph.addTag", json!({"glyphs": ["E"], "tags": ["ok", " "]}));
    run(&mut s, "glyph.addTag", json!({"glyphs": ["E"], "tags": ["b", "a", "b"]}));
    assert_eq!(s.font().unwrap().glyph("E").unwrap().info.tags, ["a", "b"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyph("E").unwrap().info.tags, before);
    refused(&mut s, "glyph.setTags", json!({"glyphs": ["A"], "tags": [" "]}));

    run(&mut s, "glyph.setNote", json!({"glyphs": ["E"], "note": "check the bowl"}));
    assert_eq!(info(&mut s, "E")["note"], "check the bowl");

    run(&mut s, "glyph.setSortName", json!({"glyphs": ["F"], "sortName": "zzz"}));
    assert_eq!(names(&s).last().map(String::as_str), Some("F"), "a sort name places the glyph after the others of its category");
    assert_eq!(info(&mut s, "F")["properties"]["sortName"], json!({"value": "zzz", "source": "stored"}));
    run(&mut s, "glyph.setSortName", json!({"glyphs": ["F"], "sortName": null}));
    assert_eq!(s.font().unwrap().glyph("F").unwrap().info.sort_name, None);

    // One batch is one undo step.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyph("F").unwrap().info.sort_name.as_deref(), Some("zzz"));
    check_session(&s).unwrap();
}

#[test]
fn copy_glyph_names_in_every_format() {
    let mut s = Session::with_document();
    for name in ["five", "six", "seven", "five.alt"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    let copy = |s: &mut Session, glyphs: Value, format: &str| -> String {
        run(s, "glyph.copyGlyphNames", json!({"glyphs": glyphs, "format": format}))["text"].as_str().unwrap().to_string()
    };
    let three = json!(["seven", "five", "six"]);
    assert_eq!(copy(&mut s, three.clone(), "spaceSeparated"), "five six seven ");
    assert_eq!(copy(&mut s, three.clone(), "onePerLine"), "five\nsix\nseven");
    assert_eq!(copy(&mut s, three.clone(), "commaSeparated"), "five, six, seven, ");
    assert_eq!(copy(&mut s, three.clone(), "slashed"), "/five/six/seven");
    assert_eq!(copy(&mut s, three.clone(), "pythonList"), "\"five\",\n\"six\",\n\"seven\",");
    assert_eq!(copy(&mut s, json!(["five.alt", "five"]), "unicodes"), "0035\n- # five.alt");
    run(&mut s, "glyph.setUnicodes", json!({"glyphs": ["six"], "unicodes": ["0036", "1F600"]}));
    assert_eq!(copy(&mut s, json!(["six"]), "unicodes"), "0036, 1F600");
    // Production names: the glyph's own, else the glyph data's, else the glyph's name.
    run(&mut s, "glyph.setProductionName", json!({"glyphs": ["five"], "productionName": "uniF005"}));
    assert_eq!(copy(&mut s, json!(["five", "six", "seven"]), "productionNames"), "uniF005 six seven ");
    refused(&mut s, "glyph.copyGlyphNames", json!({"glyphs": three, "format": "tabbed"}));
}

#[test]
fn rename_dry_run_gives_the_reply_of_the_real_rename_and_changes_nothing() {
    let mut s = built("part");
    let before = s.font().unwrap().clone();
    let params = json!({"glyph": "part", "newName": "piece"});
    let dry = run(&mut s, "glyph.rename", json!({"glyph": "part", "newName": "piece", "dryRun": true}));
    assert_eq!(s.font().unwrap(), &before, "the font is unchanged");
    let real = run(&mut s, "glyph.rename", params);
    assert_eq!(dry, real);
    assert!(!dry["updated"].as_array().unwrap().is_empty());
    // A refused rename is refused as a dry run too.
    refused(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "A", "dryRun": true}));
}

/// A font whose code names `a`, `b` and `uni0416`, in a comment and an automatic entry too.
fn with_code(last: &str) -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "a.sc"}));
    s.edit("code", |f| {
        let entry = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Snippet::default() };
        f.features = Arc::new(Features {
            prefixes: Vec::new(),
            classes: vec![entry("a", "a a.sc b")],
            features: vec![
                entry("smcp", "# a to a.sc\nsub a by a.sc;"),
                Snippet { automatic: true, ..entry("aalt", "sub a by a.sc;") },
                entry("ss01", last),
            ],
        });
        Ok(())
    })
    .unwrap();
    s
}

fn codes(s: &Session) -> Vec<String> {
    let f = &s.font().unwrap().features;
    f.classes.iter().chain(&f.features).map(|e| e.code.clone()).collect()
}

#[test]
fn glyph_renames_follow_into_hand_written_feature_code_when_asked() {
    let mut s = with_code("sub @a by b;");
    let written = codes(&s);
    let before = Arc::clone(&s.doc().unwrap().font);
    let mut ask = json!({"glyph": "a", "newName": "a.alt", "updateFeatureCode": true, "dryRun": true});
    let dry = run(&mut s, "glyph.rename", ask.clone());
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
    ask["dryRun"] = json!(false);
    let r = run(&mut s, "glyph.rename", ask);
    assert_eq!(r, dry);
    assert_eq!(codes(&s), ["a.alt a.sc b", "# a to a.sc\nsub a.alt by a.sc;", "sub a by a.sc;", "sub @a by b;"]);
    assert_eq!(r["updated"], json!([{"name": "a", "place": "class `a`, line 1"}, {"name": "a", "place": "feature `smcp`, line 2"}]));
    assert_eq!(r["stillUsed"], json!([{"name": "a", "place": "feature `aalt`, line 1"}]));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "the glyph and the code are one undo step");

    // Without the option no code changes.
    run(&mut s, "glyph.rename", json!({"glyph": "a", "newName": "a.alt"}));
    assert_eq!(codes(&s), written);

    // Find and Replace, and a name list that swaps two names without touching other references.
    let mut s = with_code("sub a by b;");
    let swap = json!({"glyphs": ["a", "b"], "find": "^(a|b)$", "replace": "\\1.x", "regex": true, "updateFeatureCode": true});
    run(&mut s, "edit.findAndReplace", swap);
    assert_eq!(codes(&s)[3], "sub a.x by b.x;");
    let mut s = with_code("sub a by b;");
    let list = json!({"text": "0x0061 b\n0x0062 a\n", "glyphs": ["a", "b"], "updateReferences": false, "updateFeatureCode": true});
    run(&mut s, "font.renameGlyphsByNamelist", list);
    assert_eq!(codes(&s)[3], "sub b by a;");
}

#[test]
fn update_glyph_info_follows_into_feature_code_and_an_oversize_entry_refuses_a_rename() {
    let mut s = with_code("sub uni0416 by b;");
    run(&mut s, "glyph.newGlyph", json!({"name": "zz"}));
    run(&mut s, "glyph.rename", json!({"glyph": "zz", "newName": "uni0416", "updateInfo": false}));
    let r = run(&mut s, "glyph.updateGlyphInfo", json!({"glyphs": ["uni0416"], "updateFeatureCode": true}));
    let nice = r["renamed"][0]["to"].as_str().unwrap().to_string();
    assert_eq!(codes(&s)[3], format!("sub {nice} by b;"));

    // A file may hold an entry larger than the commands write.
    let mut s = with_code(&format!("sub a by b;{}", " ".repeat(4 << 20)));
    let e = refused(&mut s, "glyph.rename", json!({"glyph": "a", "newName": "a.alt", "updateFeatureCode": true}));
    assert!(e.contains("feature `ss01`"), "{e}");
    run(&mut s, "glyph.rename", json!({"glyph": "a", "newName": "a.alt"}));
}

#[test]
fn validate_glyph_names_reports_position_and_duplicates() {
    let mut s = Session::with_document();
    assert_eq!(run(&mut s, "font.validateGlyphNames", json!({}))["invalid"], json!([]));
    s.edit("bad names", |f| {
        f.add_glyph("bad name", Vec::new(), 500.0)?;
        f.add_glyph("1abc", Vec::new(), 500.0)?;
        f.add_glyph("_part", Vec::new(), 500.0)?;
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.validateGlyphNames", json!({}));
    let invalid = r["invalid"].as_array().unwrap();
    assert_eq!(invalid.len(), 2, "{invalid:?}");
    let bad = invalid.iter().find(|i| i["glyph"] == "bad name").unwrap();
    assert_eq!((&bad["problem"], &bad["position"], &bad["character"]), (&json!("character"), &json!(4), &json!(" ")));
    let digit = invalid.iter().find(|i| i["glyph"] == "1abc").unwrap();
    assert_eq!(digit["problem"], "firstCharacter");
    assert_eq!(run(&mut s, "font.validateGlyphNames", json!({"glyphs": ["A"]}))["checked"], 1);
}

#[test]
fn glyph_data_lookup_and_search() {
    let mut s = Session::with_document();
    let zhe = run(&mut s, "glyphData.lookup", json!({"name": "Zhe-cy"}));
    assert_eq!(zhe["unicode"], json!({"value": "0416", "source": "database"}));
    assert_eq!(zhe["category"]["value"], "Letter");
    assert_eq!(zhe["found"]["via"], "name");
    assert_eq!(run(&mut s, "glyphData.lookup", json!({"unicode": "0416"}))["name"], "Zhe-cy");
    assert_eq!(run(&mut s, "glyphData.lookup", json!({"char": "Ж"}))["name"], "Zhe-cy");
    let by_production = run(&mut s, "glyphData.lookup", json!({"name": "uni0416"}));
    assert_eq!(by_production["found"], json!({"name": "Zhe-cy", "via": "productionName", "custom": false}));
    let sc = run(&mut s, "glyphData.lookup", json!({"name": "A-cy.sc"}));
    assert_eq!(sc["productionName"], json!({"value": "uni0410.sc", "source": "synthesised"}));
    refused(&mut s, "glyphData.lookup", json!({"name": "A", "char": "A"}));

    let r = run(&mut s, "glyphData.search", json!({"query": "zhe-cy", "limit": 50}));
    assert!(r["results"].as_array().unwrap().iter().any(|x| x["name"] == "Zhe-cy" && x["unicode"] == "0416"));
    assert!(r["count"].as_u64().unwrap() <= 50);
    refused(&mut s, "glyphData.search", json!({"query": "a", "sortBy": "size"}));
    // An empty query lists the whole database from the start of the sort order.
    let all = run(&mut s, "glyphData.search", json!({"query": "", "limit": 5}));
    assert_eq!(all["count"], 5);
    let by_code = run(&mut s, "glyphData.search", json!({"query": " ", "sortBy": "unicode", "limit": 3}));
    let codes: Vec<&str> = by_code["results"].as_array().unwrap().iter().map(|r| r["unicode"].as_str().unwrap()).collect();
    assert_eq!(codes.len(), 3);
    assert!(codes.windows(2).all(|w| u32::from_str_radix(w[0], 16).unwrap() < u32::from_str_radix(w[1], 16).unwrap()), "{codes:?}");
    let names: Vec<&str> = all["results"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert!(names.windows(2).all(|w| w[0] <= w[1]), "sorted by name: {names:?}");

    // Both work without a document too.
    let mut empty = Session::new();
    assert_eq!(run(&mut empty, "glyphData.lookup", json!({"name": "A"}))["unicode"]["value"], "0041");
}

/// Resolve Production Name names where each name comes from: a stored name, the glyph data's record, a name built by
/// the suffix rule, or the glyph's own name; in glyph order, for the named glyphs or every glyph.
#[test]
fn production_name_query_resolves_each_glyph_and_says_from_where() {
    let mut s = Session::with_document();
    for name in ["A-cy", "A-cy.sc", "myGlyph"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    run(&mut s, "glyph.setProductionName", json!({"glyphs": ["A"], "productionName": "uniF000"}));
    let before = s.doc().unwrap().font.clone();

    let r = run(&mut s, "glyphData.productionName", json!({"glyphs": ["myGlyph", "A-cy.sc", "A-cy", "A"]}));
    assert_eq!(
        r["glyphs"],
        json!([
            {"glyph": "A", "productionName": "uniF000", "source": "stored"},
            {"glyph": "A-cy", "productionName": "uni0410", "source": "database"},
            {"glyph": "A-cy.sc", "productionName": "uni0410.sc", "source": "synthesised"},
            {"glyph": "myGlyph", "productionName": "myGlyph", "source": "default"},
        ]),
        "glyph order, not the order asked"
    );

    let all = run(&mut s, "glyphData.productionName", json!({}));
    let all = all["glyphs"].as_array().unwrap();
    assert_eq!(all.len(), names(&s).len(), "every glyph");
    assert_eq!(all.iter().map(|g| g["glyph"].as_str().unwrap().to_string()).collect::<Vec<_>>(), names(&s));
    assert!(all.contains(&json!({"glyph": "A-cy.sc", "productionName": "uni0410.sc", "source": "synthesised"})));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a query changes nothing");

    assert!(s.query("glyphData.productionName", &json!({"glyphs": ["nosuchglyph"]})).is_err(), "an unknown glyph is refused");
}

#[test]
fn glyph_data_records_give_composition_anchors_and_marks() {
    let mut s = Session::with_document();
    // The font lacks the accent: its default name is given.
    assert_eq!(run(&mut s, "glyphData.lookup", json!({"name": "Aacute"}))["composition"], json!(["A", "acutecomb"]));
    assert_eq!(run(&mut s, "glyphData.lookup", json!({"name": "A"}))["composition"], Value::Null);
    // With the capital accent in the font, the composition is what Create Composite would use.
    run(&mut s, "glyph.addGlyphs", json!({"text": "acutecomb.case"}));
    assert_eq!(run(&mut s, "glyphData.lookup", json!({"name": "Aacute"}))["composition"], json!(["A", "acutecomb.case"]));

    let custom = br#"<glyphData><glyph name="Aacute" unicode="00C1" category="Letter" decompose="A, gravecomb" anchors="top, bottom" marks="_top"/></glyphData>"#;
    assert!(s.set_source_glyph_data(&[("GlyphData.xml", custom)]).unwrap().is_empty());
    let r = run(&mut s, "glyphData.search", json!({"query": "Aacute", "limit": 100}));
    let hit = r["results"].as_array().unwrap().iter().find(|r| r["name"] == "Aacute").unwrap();
    assert_eq!((&hit["composition"], &hit["anchors"], &hit["marks"]), (&json!(["A", "gravecomb"]), &json!("top, bottom"), &json!("_top")));

    let sorted = run(&mut s, "glyphData.search", json!({"query": "acute", "sortBy": "composition"}));
    let keys: Vec<Option<String>> = sorted["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["composition"].as_array().map(|c| c.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")))
        .collect();
    assert!(keys.windows(2).all(|w| match (&w[0], &w[1]) {
        (Some(a), Some(b)) => a <= b,
        (None, Some(_)) => false,
        _ => true,
    }));
    assert!(keys.first().unwrap().is_some() && keys.last().unwrap().is_none(), "records without a composition come last");
}

#[test]
fn glyph_data_character_info_describes_one_character() {
    let mut s = Session::with_document();
    let a = run(&mut s, "glyphData.characterInfo", json!({"char": "Á"}));
    assert_eq!((&a["codePoint"], &a["name"]), (&json!("00C1"), &json!("LATIN CAPITAL LETTER A WITH ACUTE")));
    assert_eq!((&a["block"], &a["generalCategory"], &a["script"]), (&json!("Latin-1 Supplement"), &json!("Lu"), &json!("Latin")));
    assert_eq!(a["decompositions"], json!({"canonical": ["0041", "0301"], "full": ["0041", "0301"]}));
    assert_eq!(a["glyphs"], json!([]));

    assert_eq!((&a["assigned"], &a["link"]), (&json!(true), &json!("https://util.unicode.org/UnicodeJsps/character.jsp?a=00C1")));
    let g_acute = run(&mut s, "glyphData.characterInfo", json!({"unicode": "01F4"}));
    assert_eq!(g_acute["decompositions"]["canonical"], json!(["0047", "0301"]));
    let beyond_the_bmp = run(&mut s, "glyphData.characterInfo", json!({"unicode": "1F600"}));
    assert_eq!(beyond_the_bmp["link"], json!("https://util.unicode.org/UnicodeJsps/character.jsp?a=1F600"));
    let unassigned = run(&mut s, "glyphData.characterInfo", json!({"unicode": "0378"}));
    assert_eq!(unassigned["assigned"], json!(false));
    assert_eq!((&unassigned["name"], &unassigned["generalCategory"]), (&Value::Null, &json!("Cn")));
    assert_eq!(unassigned["decompositions"], json!({"canonical": null, "full": null}));
    let private = run(&mut s, "glyphData.characterInfo", json!({"unicode": "E000"}));
    assert_eq!((&private["block"], &private["generalCategory"]), (&json!("Private Use Area"), &json!("Co")));

    // A glyph with two code points is described by the first; both find it.
    s.edit("two code points", |f| {
        f.glyph_mut("A").unwrap().unicodes = vec![0x41, 0x391];
        Ok(())
    })
    .unwrap();
    let both = run(&mut s, "glyphData.characterInfo", json!({"glyph": "A"}));
    assert_eq!((&both["codePoint"], &both["codePoints"], &both["glyphs"]), (&json!("0041"), &json!(["0041", "0391"]), &json!(["A"])));
    assert_eq!(run(&mut s, "glyphData.characterInfo", json!({"unicode": "0391"}))["glyphs"], json!(["A"]));

    for bad in [
        json!({}),
        json!({"char": "ab"}),
        json!({"unicode": "D800"}),
        json!({"glyph": "nothing"}),
        json!({"glyph": ".notdef"}),
        json!({"char": "A", "glyph": "A"}),
    ] {
        refused(&mut s, "glyphData.characterInfo", bad);
    }
    // Without a document a character is still described.
    assert_eq!(run(&mut Session::new(), "glyphData.characterInfo", json!({"char": "A"}))["glyphs"], json!([]));
}

#[test]
fn a_swap_gives_the_other_glyph_the_code_points_that_are_given_up() {
    let mut s = Session::with_document();
    let codes = |s: &Session, name: &str| s.font().unwrap().glyph(name).unwrap().unicodes.clone();
    let before = s.font().unwrap().clone();
    let out = run(&mut s, "glyph.swapUnicodes", json!({"glyph": "k", "unicodes": ["0061", "212A"]}));
    assert_eq!((codes(&s, "k"), codes(&s, "a")), (vec![0x61, 0x212A], vec![0x6B]), "{out}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &before, "one step");

    // A glyph without a code point has none to give, and one that keeps another code point keeps it.
    run(&mut s, "glyph.setUnicodes", json!({"glyphs": ["k"], "unicodes": []}));
    run(&mut s, "glyph.setUnicodes", json!({"glyphs": ["a"], "unicodes": ["0061", "0430"]}));
    run(&mut s, "glyph.swapUnicodes", json!({"glyph": "k", "unicodes": ["0061"]}));
    assert_eq!((codes(&s, "k"), codes(&s, "a")), (vec![0x61], vec![0x430]));

    let now = s.font().unwrap().clone();
    assert_eq!(run(&mut s, "glyph.swapUnicodes", json!({"glyph": "k", "unicodes": ["0061"]}))["glyphs"], json!([]));
    assert_eq!(s.font().unwrap(), &now);
    refused(&mut s, "glyph.swapUnicodes", json!({"glyph": "nothing", "unicodes": ["0061"]}));
    refused(&mut s, "glyph.swapUnicodes", json!({"glyph": "k"}));
}

/// The glyphs of the exported font in their order, without `.notdef`, which must be the first.
fn exported(s: &Session) -> String {
    let order = compile_ttf(s.font().unwrap(), &Options::default()).unwrap().glyph_order;
    assert_eq!(order.first().map(String::as_str), Some(".notdef"));
    order[1..].join(" ")
}

/// `.notdef`, `A`, `B`, `C`, `D` and `E`, with this value of the glyphOrder parameter.
fn five(order: Option<Plist>) -> Session {
    let mut s = Session::with_document();
    s.edit("five glyphs", |f| {
        f.glyphs.retain(|g| [".notdef", "A", "B", "C", "D", "E"].contains(&g.name.as_str()));
        if let Some(order) = order {
            Arc::make_mut(&mut f.info).params.set(GLYPH_ORDER_PARAM, order);
        }
        Ok(())
    })
    .unwrap();
    s
}

fn plist_lines(lines: &[&str]) -> Plist {
    Plist::Array(Array { items: lines.iter().map(|n| Plist::String(Str::new(*n))).collect(), ..Default::default() })
}

fn order_param(s: &Session) -> Option<Plist> {
    s.font().unwrap().info.params.get(GLYPH_ORDER_PARAM).cloned()
}

#[test]
fn glyphs_move_beside_another_one_in_the_list_and_in_the_export() {
    let mut s = five(None);
    assert_eq!(exported(&s), "A B C D E");
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "glyph.reorder", json!({"glyphs": ["D", "B"], "after": "E"}));
    assert_eq!(r["glyphs"], json!(["B", "D"]), "in the order they have");
    assert_eq!((exported(&s).as_str(), order_param(&s)), ("A C E B D", None));
    assert_eq!(s.doc().unwrap().history.undo.last().unwrap().label.to_string(), "Move Glyphs");
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one step");
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(exported(&s), "A C E B D");

    // Nothing goes before .notdef, and .notdef does not move.
    run(&mut s, "glyph.reorder", json!({"glyphs": ["B"], "before": ".notdef"}));
    assert_eq!(names(&s).first().map(String::as_str), Some(".notdef"));
    let params = json!({"glyphs": [".notdef", "D"], "after": "B"});
    run(&mut s, "glyph.reorder", params.clone());
    assert_eq!(s.doc().unwrap().history.undo.last().unwrap().label.to_string(), "Move Glyph");
    assert_eq!(glyphcraft_engine::step_names::label("glyph.reorder", &params), Some("Move Glyph"));
    assert_eq!(exported(&s), "B D A C E");
    assert_eq!(names(&s).first().map(String::as_str), Some(".notdef"));

    let steps = s.doc().unwrap().history.undo.len();
    run(&mut s, "glyph.reorder", json!({"glyphs": ["D"], "before": "A"}));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps, "a glyph put where it stands is no step");
    for bad in [
        json!({"glyphs": ["A"]}),
        json!({"glyphs": ["A"], "before": "B", "after": "C"}),
        json!({"glyphs": ["A", "B"], "before": "B"}),
        json!({"glyphs": ["A"], "before": "nothing"}),
        json!({"glyphs": ["nothing"], "before": "A"}),
        json!({"glyphs": [], "before": "A"}),
        json!({"glyphs": [".notdef"], "after": "A"}),
    ] {
        refused(&mut s, "glyph.reorder", bad);
    }
}

#[test]
fn glyphs_move_in_a_glyph_order_parameter_and_out_of_it() {
    let first = plist_lines(&["**Upper**", "B", "gone", "A", "**Rest**"]);
    let mut s = five(Some(first.clone()));
    assert_eq!(exported(&s), "B A C D E");
    let steps = [
        // Beside a glyph the parameter names, a glyph is written into it.
        (json!({"glyphs": ["D"], "before": "A"}), vec!["**Upper**", "B", "gone", "D", "A", "**Rest**"], "B D A C E"),
        // Beside one it does not name, a glyph leaves it.
        (json!({"glyphs": ["B"], "after": "C"}), vec!["**Upper**", "gone", "D", "A", "**Rest**"], "D A C B E"),
        (json!({"glyphs": ["E"], "after": ".notdef"}), vec!["**Upper**", "gone", "E", "D", "A", "**Rest**"], "E D A C B"),
    ];
    for (params, lines, order) in &steps {
        run(&mut s, "glyph.reorder", params.clone());
        assert_eq!((order_param(&s), exported(&s).as_str()), (Some(plist_lines(lines)), *order), "{params}");
    }
    for _ in &steps {
        run(&mut s, "edit.undo", json!({}));
    }
    assert_eq!((order_param(&s), exported(&s).as_str()), (Some(first), "B A C D E"));

    // The parameter as a text with a name in each line.
    for (end, last) in [("\n", ""), ("\n", "\n"), ("\r\n", "\r\n")] {
        let text = |lines: &[&str]| Plist::String(Str::new(lines.join(end) + last));
        let mut s = five(Some(text(&["B", "**Rest**", "A"])));
        let steps = s.doc().unwrap().history.undo.len();
        run(&mut s, "glyph.reorder", json!({"glyphs": ["D"], "after": "C"}));
        assert_eq!(s.doc().unwrap().history.undo.len(), steps, "a glyph put where it stands is no step");
        run(&mut s, "glyph.reorder", json!({"glyphs": ["C"], "after": "B"}));
        assert_eq!(order_param(&s), Some(text(&["B", "C", "**Rest**", "A"])));
        assert_eq!(exported(&s), "B C A D E");
        // Also beside a glyph the parameter names.
        run(&mut s, "glyph.reorder", json!({"glyphs": ["C"], "before": "A"}));
        assert_eq!((order_param(&s), s.doc().unwrap().history.undo.len()), (Some(text(&["B", "**Rest**", "C", "A"])), steps + 2));
        run(&mut s, "glyph.reorder", json!({"glyphs": ["C"], "before": "A"}));
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 2);
    }
}

/// One code point leads to one glyph: a code that another glyph has is not taken, and the refusal names that glyph.
#[test]
fn a_code_point_of_another_glyph_is_not_taken() {
    let mut s = Session::with_document();
    let codes = |s: &Session, name: &str| s.font().unwrap().glyph(name).unwrap().unicodes.clone();
    for (command, params) in [
        ("glyph.setUnicodes", json!({"glyphs": ["B"], "unicodes": ["0042", "0041"]})),
        ("glyph.newGlyph", json!({"name": "other", "unicodes": ["0041"]})),
    ] {
        let e = s.execute(command, &params).unwrap_err().to_string();
        assert!(e.contains("U+0041") && e.contains("`A`"), "{e}");
    }
    assert_eq!(codes(&s, "B"), [0x42]);
    assert!(s.execute("glyph.setUnicodes", &json!({"glyphs": ["A", "B"], "unicodes": ["E000"]})).is_err(), "one code for two glyphs");
    // The code that a name stands for is left to the glyph that has it.
    assert_eq!(run(&mut s, "glyph.newGlyph", json!({"name": "uni0041"}))["unicodes"], json!([]));

    // A font that came with one code on two glyphs can be put in order.
    s.edit("twice", |font| {
        font.glyph_mut("B")?.unicodes = vec![0x41, 0x42];
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.setUnicodes", json!({"glyphs": ["B"], "unicodes": ["0041", "0042", "E000"]}));
    run(&mut s, "glyph.setUnicodes", json!({"glyphs": ["B"], "unicodes": ["0042"]}));
    assert_eq!((codes(&s, "A"), codes(&s, "B")), (vec![0x41], vec![0x42]));
}
