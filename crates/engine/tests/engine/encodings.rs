//! Name lists (`font.renameGlyphsByNamelist`) and the font comparison table.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::encodings::{
    NameSource, PlannedRename, Slot, compare_documents, parse_encoding, parse_namelist, preview_renames, resolve_documents, slot_names,
};
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_engine::model::{Alignment, Component, ComponentInfo, ComponentInfoBox, Font, Glyph, Layer, Shape};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A name-list file in the system's temporary folder, unique to the test.
fn namelist(test: &str, text: &str) -> String {
    let path: PathBuf = std::env::temp_dir().join(format!("glyphcraft-namelist-{}-{test}.nam", std::process::id()));
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

/// The default font with `A` drawn, used as a component in `B`, kerned against `V`, and an
/// unencoded `A.sc`.
fn built() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 0.0, 300.0, 200.0)}));
    s.edit("references", |f| {
        let mut sc = Glyph::new("A.sc");
        sc.layers.push(Layer::new("m01", 500.0));
        f.glyphs.push(sc);
        {
            let mut b = f.glyph_mut("B")?;
            let mut c = Component::new("A", 100.0, 0.0);
            c.info = ComponentInfoBox::new(ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
            b.layers[0].shapes.push(Shape::Component(c));
        }
        Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -40.0);
        Ok(())
    })
    .unwrap();
    s
}

fn component_of_b(s: &Session) -> String {
    match s.font().unwrap().glyph("B").unwrap().layers[0].shapes.last() {
        Some(Shape::Component(c)) => c.glyph.clone(),
        other => panic!("B has no component: {other:?}"),
    }
}

#[test]
fn renaming_by_name_list_updates_components_and_kerning() {
    let file = namelist("refs", "%%FONTLAB NAMETABLE: Test\n0x0041 Alpha\n# a comment\nU+0042 B\n");
    let mut s = built();
    let r = run(&mut s, "font.renameGlyphsByNamelist", json!({"namelist": file}));
    assert_eq!(r["renamed"], json!([{"from": "A", "to": "Alpha"}, {"from": "A.sc", "to": "Alpha.sc"}]), "{r}");
    let font = s.font().unwrap();
    assert!(font.glyph("A").is_none());
    assert_eq!(font.glyph("Alpha").unwrap().unicodes, vec![0x41], "code points stay");
    assert!(font.glyph("Alpha.sc").is_some(), "a suffixed variant follows its base");
    assert_eq!(component_of_b(&s), "Alpha");
    let k = &s.font().unwrap().kerning.ltr;
    assert_eq!(k.get("m01", "Alpha", "V"), Some(-40.0));
    assert_eq!(k.get("m01", "A", "V"), None);

    // One undo step puts every name back.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), *built().font().unwrap());

    // Without updateReferences only the glyphs are renamed.
    let mut plain = built();
    let r = run(&mut plain, "font.renameGlyphsByNamelist", json!({"namelist": file, "glyphs": ["A"], "updateReferences": false}));
    assert!(plain.font().unwrap().glyph("Alpha").is_some());
    assert!(plain.font().unwrap().glyph("A.sc").is_some(), "only the glyphs asked for are renamed");
    assert_eq!(component_of_b(&plain), "A");
    assert_eq!(r["updated"], json!([]));
    let still = r["stillUsed"].as_array().unwrap();
    assert!(still.contains(&json!({"name": "A", "place": "component in `B`, layer `m01`"})), "the reply lists what keeps the old name: {r}");
    assert!(still.contains(&json!({"name": "A", "place": "kerning (left to right), master `m01`"})), "{r}");
    let _ = std::fs::remove_file(&file);
}

#[test]
fn renaming_by_name_list_refuses_a_taken_name_and_changes_nothing() {
    let file = namelist("taken", "0x0041 B\n");
    let mut s = built();
    let before = s.doc().unwrap().font.clone();
    let e = s.execute("font.renameGlyphsByNamelist", &json!({"namelist": file})).unwrap_err().to_string();
    assert!(e.contains("taken"), "{e}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
    let e = s.execute("font.renameGlyphsByNamelist", &json!({"namelist": namelist("bad", "0x0041 A B\n")})).unwrap_err().to_string();
    assert!(e.contains("line 1"), "{e}");
    let _ = std::fs::remove_file(&file);
}

/// A pasted name list (`text`) renames as the same lines in a file do, and the preview lists the same renames,
/// marking the one that clashes, without changing the font.
#[test]
fn a_pasted_name_list_renames_and_previews_as_a_file_does() {
    let mut s = built();
    let data = s.glyph_data().unwrap();
    let before = s.doc().unwrap().font.clone();
    let clash = preview_renames(s.font().unwrap(), &data, NameSource::Text("0x0041 B\n"), None).unwrap().unwrap();
    assert_eq!(
        clash,
        vec![
            PlannedRename { from: "A".into(), to: "B".into(), problem: Some("the name is taken".into()) },
            PlannedRename { from: "A.sc".into(), to: "B.sc".into(), problem: None },
        ]
    );
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a preview changes nothing");
    let bad = preview_renames(s.font().unwrap(), &data, NameSource::Text("0x0041 A B\n"), None).unwrap();
    assert!(bad.is_err_and(|e| e.contains("line 1")));

    let r = run(&mut s, "font.renameGlyphsByNamelist", json!({"text": "0x0041 Alpha\n"}));
    assert_eq!(r["renamed"], json!([{"from": "A", "to": "Alpha"}, {"from": "A.sc", "to": "Alpha.sc"}]), "{r}");
    let both = s.execute("font.renameGlyphsByNamelist", &json!({"text": "0x0041 A\n", "namelist": "nice"}));
    assert!(both.is_err(), "namelist and text together are refused");
    assert!(s.execute("font.renameGlyphsByNamelist", &json!({})).is_err(), "one of them is required");
}

#[test]
fn renaming_by_the_glyph_data_turns_code_point_names_into_nice_names() {
    let mut s = Session::with_document();
    s.edit("add", |f| {
        let mut g = Glyph::new("uni00C4");
        g.unicodes.push(0xC4);
        g.layers.push(Layer::new("m01", 600.0));
        f.glyphs.push(g);
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.renameGlyphsByNamelist", json!({"namelist": "nice"}));
    assert_eq!(r["renamed"], json!([{"from": "uni00C4", "to": "Adieresis"}]), "{r}");
}

#[test]
fn the_comparison_table_has_a_width_column_per_font() {
    let mut s = Session::with_document();
    let mut other = Font::new("Other");
    {
        let mut a = other.glyph_mut("A").unwrap();
        a.layers[0].width = 650.0;
    }
    other.glyphs.push({
        let mut g = Glyph::new("extra");
        g.layers.push(Layer::new("m01", 100.0));
        g
    });
    s.add_document(other, None).unwrap();
    let ids = resolve_documents(&s, None).unwrap();
    assert_eq!(ids.len(), 2);
    let table = compare_documents(&s, &ids, "width").unwrap();
    assert_eq!(table["fonts"].as_array().unwrap().len(), 2);
    let row = |name: &str| table["rows"].as_array().unwrap().iter().find(|r| r["glyph"] == name).cloned().unwrap();
    assert_eq!(row("A")["values"], json!([600.0, 650.0]));
    assert_eq!(row("A")["differ"], true);
    assert_eq!(row("B")["differ"], false);
    assert_eq!(row("extra")["values"], json!([null, 100.0]), "a glyph one font lacks is empty there");

    assert_eq!(resolve_documents(&s, Some(&json!([1, 0]))).unwrap(), vec![ids[1], ids[0]]);
    assert!(resolve_documents(&s, Some(&json!([0, 0]))).is_err());
    assert!(resolve_documents(&s, Some(&json!([5]))).is_err());
    assert!(compare_documents(&s, &ids, "colour").is_err());
}

#[test]
fn renaming_by_name_list_follows_the_first_code_point_only() {
    let file = namelist("first", "0xE002 Beta\n0xE003 Gamma\n");
    let mut s = Session::with_document();
    s.edit("add", |f| {
        for (name, unicodes) in [("twin", vec![0xE000, 0xE002]), ("second", vec![0xE003, 0xE001])] {
            let mut g = Glyph::new(name);
            g.unicodes = unicodes;
            g.layers.push(Layer::new("m01", 500.0));
            f.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.renameGlyphsByNamelist", json!({"namelist": file, "glyphs": ["twin", "second"]}));
    assert_eq!(r["renamed"], json!([{"from": "second", "to": "Gamma"}]), "{r}");
    let _ = std::fs::remove_file(&file);
}

/// A path in the system's temporary folder, unique to the test; the file does not exist yet.
fn temp_file(test: &str, ext: &str) -> PathBuf {
    std::env::temp_dir().join(format!("glyphcraft-encodings-{}-{test}.{ext}", std::process::id()))
}

#[test]
fn an_exported_encoding_file_reads_back_as_the_same_slots() {
    let path = temp_file("enc-roundtrip", "enc");
    let mut s = built();
    let r = run(&mut s, "file.exportEncodingFile", json!({"path": path, "name": "My; Set"}));
    let count = s.font().unwrap().glyphs.len();
    assert_eq!(r["slots"], json!(count), "{r}");
    assert_eq!(r["skippedCount"], json!(0), "{r}");
    let enc = parse_encoding(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(enc.title.as_deref(), Some("My  Set"), "a `;` in the title is blanked");
    let data = s.glyph_data().unwrap();
    let names: Vec<String> = s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect();
    let slots: Vec<String> = slot_names(s.font().unwrap(), &data, &enc).into_iter().map(Option::unwrap).collect();
    assert_eq!(slots, names, "slots follow the font's glyph order");
    assert!(enc.slots.iter().all(|slot| matches!(slot, Some(Slot::Name(_)))));

    // A selection gives the slots in the order asked for.
    run(&mut s, "file.exportEncodingFile", json!({"path": path, "glyphs": ["B", "A.sc", "A"]}));
    let enc = parse_encoding(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(enc.title.as_deref(), Some("Untitled"), "the family name is the default title");
    assert_eq!(enc.slots, vec![Some(Slot::Name("B".into())), Some(Slot::Name("A.sc".into())), Some(Slot::Name("A".into()))]);
    assert!(s.execute("file.exportEncodingFile", &json!({"path": path, "glyphs": ["nothing"]})).is_err());
    assert!(s.execute("file.exportEncodingFile", &json!({"path": path, "glyphs": []})).is_err(), "no slot to write");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_encoding_file_leaves_out_names_its_reader_would_take_for_numbers() {
    let path = temp_file("enc-skipped", "enc");
    let mut s = Session::with_document();
    s.edit("add", |f| {
        for name in ["123", "0x41", "fine"] {
            let mut g = Glyph::new(name);
            g.layers.push(Layer::new("m01", 500.0));
            f.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let total = s.font().unwrap().glyphs.len();
    let r = run(&mut s, "file.exportEncodingFile", json!({"path": path}));
    assert_eq!(r["skipped"], json!(["123", "0x41"]), "{r}");
    assert_eq!(r["slots"], json!(total - 2), "{r}");
    let enc = parse_encoding(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(enc.filled(), total - 2, "slots stay consecutive");
    assert!(enc.slots.contains(&Some(Slot::Name("fine".into()))));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_exported_name_list_reads_back_as_the_fonts_code_point_names() {
    let path = temp_file("namelist-roundtrip", "nam");
    let mut s = built();
    s.edit("add", |f| {
        // A later glyph with U+0041 as its second code point does not take the name; its other code points are named.
        let mut dup = Glyph::new("A.alt");
        dup.unicodes = vec![0xE100, 0x41, 0xE101];
        dup.layers.push(Layer::new("m01", 500.0));
        f.glyphs.push(dup);
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.exportNamelist", json!({"path": path}));
    let list = parse_namelist(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(list.title.as_deref(), Some("Untitled"));
    let mut expected = std::collections::BTreeMap::new();
    for g in s.font().unwrap().glyphs.iter() {
        for cp in &g.unicodes {
            expected.entry(*cp).or_insert_with(|| g.name.clone());
        }
    }
    assert!(expected.len() > 26, "the default font encodes its letters");
    assert_eq!(list.names, expected);
    assert_eq!(list.names.get(&0x41).map(String::as_str), Some("A"));
    assert_eq!(list.names.get(&0xE100).map(String::as_str), Some("A.alt"));
    assert_eq!(r["names"], json!(expected.len()), "{r}");
    assert!(list.bare.is_empty(), "unencoded glyphs are written only on request");

    run(&mut s, "font.exportNamelist", json!({"path": path, "unencoded": true}));
    let list = parse_namelist(&std::fs::read(&path).unwrap()).unwrap();
    assert!(list.bare.contains(&"A.sc".to_string()), "{:?}", list.bare);
    assert_eq!(list.names, expected);

    // The exported list renames nothing in the font it came from.
    let before = s.font().unwrap().clone();
    let r = run(&mut s, "font.renameGlyphsByNamelist", json!({"namelist": path}));
    assert_eq!(r["renamed"], json!([]), "{r}");
    assert_eq!(*s.font().unwrap(), before);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn exports_are_refused_outside_the_write_root() {
    let base = temp_file("write-root", "d");
    let inside = base.join("in");
    std::fs::create_dir_all(&inside).unwrap();
    let roots = AutomationRoots::new(Some(&inside), Some(&inside)).unwrap().unwrap();
    let mut s = built();
    for (command, name) in [("file.exportEncodingFile", "set.enc"), ("font.exportNamelist", "set.nam")] {
        let outside = base.join(name);
        let e = confine(Some(&roots), || s.execute(command, &json!({"path": outside}))).unwrap_err().to_string();
        assert!(e.contains("outside the write root"), "{command}: {e}");
        assert!(!outside.exists(), "{command} wrote outside the root");
        let inner = inside.join(name);
        confine(Some(&roots), || s.execute(command, &json!({"path": inner}))).unwrap();
        assert!(inner.exists(), "{command} writes inside the root");
    }
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn bare_names_create_empty_unencoded_glyphs_in_one_undo_step() {
    let mut s = built();
    let before = s.font().unwrap().clone();
    let masters = before.masters.len();

    // Without createMissing a list of bare names is no name list.
    let e = s.execute("font.renameGlyphsByNamelist", &json!({"text": "Zeta\n"})).unwrap_err().to_string();
    assert!(e.contains("names no code points"), "{e}");

    let r = run(&mut s, "font.renameGlyphsByNamelist", json!({"text": "Zeta\nA\n# a comment\nEta.alt\nZeta\n", "createMissing": true}));
    assert_eq!(r["created"], json!(["Zeta", "Eta.alt"]), "an existing or repeated name is not created: {r}");
    assert_eq!(r["renamed"], json!([]), "{r}");
    let font = s.font().unwrap();
    for name in ["Zeta", "Eta.alt"] {
        let g = font.glyph(name).unwrap();
        assert!(g.unicodes.is_empty(), "{name} has no code point");
        assert_eq!(g.layers.len(), masters, "{name} has a layer for every master");
        assert!(g.layers.iter().all(|l| l.shapes.is_empty()), "{name} is empty");
    }
    assert_eq!(font.glyphs.len(), before.glyphs.len() + 2);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), before, "one undo removes both glyphs");

    // Renames and new glyphs are one step; a bare name that a rename produces is not created twice.
    let r = run(&mut s, "font.renameGlyphsByNamelist", json!({"text": "0x0041 Alpha\nAlpha\nOmega\n", "createMissing": true}));
    assert_eq!(r["created"], json!(["Omega"]), "{r}");
    assert_eq!(r["renamed"].as_array().unwrap().len(), 2, "A and A.sc: {r}");
    assert!(s.font().unwrap().glyph("Omega").is_some() && s.font().unwrap().glyph("Alpha").is_some());
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), before);
}

#[test]
fn a_bare_name_that_cannot_name_a_glyph_refuses_the_whole_list() {
    let mut s = built();
    let before = s.font().unwrap().clone();
    let e = s.execute("font.renameGlyphsByNamelist", &json!({"text": "0x0041 Alpha\n1digit\n", "createMissing": true})).unwrap_err().to_string();
    assert!(e.contains("1digit") && e.contains("nothing was done"), "{e}");
    assert_eq!(*s.font().unwrap(), before, "the rename did not happen either");
}

/// The list filter stored at the top of the Filters section under `name`.
fn list_filter(s: &Session, name: &str) -> Vec<Value> {
    let filters = s.settings().get("fontView.filters").unwrap();
    filters.as_array().unwrap().iter().filter(|f| f["name"] == name).cloned().collect()
}

#[test]
fn an_encoding_becomes_a_list_filter_and_keeps_its_empty_slots_in_the_query() {
    let path = temp_file("filter", "enc");
    // Slot 1 and 3 are empty, `zz` is not in the font, `A` is named twice (by name and by code).
    std::fs::write(&path, "B 0\nzz 2\n0x04 0x0041\nA 5\n").unwrap();
    let mut s = Session::with_document();

    let r = run(&mut s, "font.encodingSlots", json!({"path": path}));
    assert_eq!(r, json!({"title": null, "slots": ["B", null, "zz", null, "A", "A"], "missing": ["zz"]}));

    let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
    let r = run(&mut s, "fontView.addEncodingFilter", json!({"path": path}));
    assert_eq!(r, json!({"filter": [stem.clone()], "slots": 6, "empty": [1, 3]}));
    assert_eq!(list_filter(&s, &stem)[0]["glyphs"], json!(["B", "zz", "A"]));

    std::fs::write(&path, "C 0\n").unwrap();
    run(&mut s, "fontView.addEncodingFilter", json!({"path": path}));
    let stored = list_filter(&s, &stem);
    assert_eq!(stored.len(), 1, "a list filter of the same name is replaced");
    assert_eq!(stored[0]["glyphs"], json!(["C"]));

    // A folder holds the name: it stays, and the filter is numbered.
    run(&mut s, "fontView.addFilterFolder", json!({"name": "Set"}));
    let r = run(&mut s, "fontView.addEncodingFilter", json!({"path": path, "name": " Set "}));
    assert_eq!(r["filter"], json!(["Set 2"]));
    assert_eq!(list_filter(&s, "Set")[0]["kind"], "folder");

    let before = s.settings().get("fontView.filters").unwrap();
    let empty = temp_file("filter-empty", "enc");
    std::fs::write(&empty, "% nothing\n").unwrap();
    for bad in [
        json!({}),
        json!({"path": path, "builtin": "ascii"}),
        json!({"builtin": "klingon"}),
        json!({"path": empty}),
        json!({"path": path, "name": "a\u{7}b"}),
    ] {
        assert!(s.execute("fontView.addEncodingFilter", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.settings().get("fontView.filters").unwrap(), before, "a refused run changes nothing");

    let r = run(&mut s, "font.encodingSlots", json!({"builtin": "windows1252"}));
    assert_eq!(r["slots"].as_array().unwrap().len(), 256);
    assert_eq!(r["slots"][0x81], Value::Null);
    assert_eq!(r["slots"][0x41], "A");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&empty);
}

#[test]
fn an_encoding_outside_the_read_root_is_refused() {
    let base = temp_file("enc-roots", "d");
    for d in ["in", "outside"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
        std::fs::write(base.join(d).join("set.enc"), "A 0\n").unwrap();
    }
    let roots = AutomationRoots::new(Some(&base.join("in")), Some(&base.join("in"))).unwrap().unwrap();
    let mut s = Session::with_document();
    confine(Some(&roots), || {
        for id in ["font.encodingSlots", "fontView.addEncodingFilter"] {
            let e = s.execute(id, &json!({"path": base.join("outside/set.enc")})).unwrap_err().to_string();
            assert!(e.contains("outside the read root"), "{id}: {e}");
            assert!(s.execute(id, &json!({"path": base.join("in/set.enc")})).is_ok(), "{id}");
        }
    });
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_compare_query_reads_masters_by_name_and_pages_the_rows() {
    let mut s = Session::with_document();
    let first = s.font().unwrap().masters[0].name.clone();
    let mut other = Font::new("Other");
    let mut bold = other.masters[0].clone();
    bold.id = "bold".into();
    bold.name = "Bold".into();
    std::sync::Arc::make_mut(&mut other.masters).push(bold);
    {
        let mut a = other.glyph_mut("A").unwrap();
        let mut layer = Layer::new("bold", 700.0);
        layer.master = "bold".into();
        a.layers.push(layer);
    }
    other.glyphs.push({
        let mut g = Glyph::new("extra");
        g.layers.push(Layer::new("m01", 100.0));
        g
    });
    s.add_document(other, None).unwrap();
    let glyphs = s.documents()[0].font.glyphs.len();

    let r = run(&mut s, "font.compareTable", json!({"property": "width", "master": "Bold", "onlyDifferences": true}));
    assert_eq!(r["masters"], json!([{"name": first, "fallback": true}, {"name": "Bold", "fallback": false}]));
    let rows = r["rows"].as_array().unwrap();
    let a = rows.iter().find(|row| row["glyph"] == "A").unwrap();
    assert_eq!(a["values"], json!([600.0, 700.0]));
    assert_eq!(r["total"], json!(rows.len()));

    let r = run(&mut s, "font.compareTable", json!({"property": "width"}));
    assert_eq!(r["total"], json!(glyphs + 1));
    assert_eq!(r["masters"][1]["fallback"], false);
    let last = run(&mut s, "font.compareTable", json!({"property": "width", "from": glyphs, "count": 5}));
    assert_eq!(last["rows"], json!([{"glyph": "extra", "values": [null, 100.0], "differ": true}]));
    let past = run(&mut s, "font.compareTable", json!({"property": "width", "from": glyphs + 9, "onlyDifferences": true}));
    assert_eq!(past["rows"], json!([]));
    let none = run(&mut s, "font.compareTable", json!({"property": "width", "count": 0}));
    assert_eq!((none["rows"].clone(), none["total"].clone()), (json!([]), json!(glyphs + 1)));

    for bad in [
        json!({}),
        json!({"property": "colour"}),
        json!({"property": "width", "fonts": []}),
        json!({"property": "width", "fonts": [7]}),
        json!({"property": "width", "count": 10_001}),
        json!({"property": "width", "from": -1}),
    ] {
        assert!(s.execute("font.compareTable", &bad).is_err(), "{bad}");
    }
}

#[test]
fn glyph_related_lists_alternates_and_both_directions() {
    let mut s = built();
    let r = run(&mut s, "glyph.related", json!({"glyph": "A"}));
    assert_eq!(r["alternates"], json!(["A.sc"]), "{r}");
    assert_eq!(r["usedBy"], json!(["B"]), "{r}");
    assert_eq!(r["components"], json!([]));
    assert_eq!(r["decomposesInto"], json!([]));
    assert!(r["decomposedFrom"].as_array().unwrap().contains(&json!({"codePoint": 0xC1, "glyph": null})), "{r}");
    assert_eq!(run(&mut s, "glyph.related", json!({"glyph": "B"}))["components"], json!(["A"]));
    assert!(s.execute("glyph.related", &json!({"glyph": "nosuchglyph"})).is_err());
    assert!(s.execute("glyph.related", &json!({})).is_err());
}
