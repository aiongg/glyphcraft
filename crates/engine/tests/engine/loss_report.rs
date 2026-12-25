//! The loss report before a save (M1.20, `roundtrip.lossReport`), `strict`, the members of a font
//! collection (`ttc.open`) and the view-only mark of a compiled font (`open.compiledIsViewOnly`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_model::{Font, Node, NodeKind, Path, PerAxis, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// A new document whose `I` has a corner component.
fn with_corner() -> Session {
    let mut font = Font::new("Losses");
    font.add_glyph("_corner.one", Vec::new(), 600.0).unwrap();
    font.glyph_mut("_corner.one").unwrap().layer_mut("m01").unwrap().shapes =
        vec![lines(false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)])];
    font.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes = vec![lines(true, &[(100.0, 0.0), (400.0, 0.0), (400.0, 500.0), (100.0, 500.0)])];
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one"}));
    s
}

/// The report names the kind and its glyphs, the native format loses nothing, and a document already saved as a UFO is
/// not asked about the same data again.
#[test]
fn the_report_names_what_a_ufo_keeps_to_itself_and_only_once() {
    let dir = glyphcraft_testkit::temp_dir("loss-report");
    let mut s = with_corner();
    let r = run(&mut s, "file.lossReport", json!({"format": "ufo"}));
    let corner = |list: &Value| list.as_array().unwrap().iter().find(|e| e["what"].as_str().unwrap().starts_with("corner components")).cloned();
    assert_eq!(corner(&r["fresh"]).unwrap()["glyphs"], json!(["I"]), "{r}");
    assert_eq!(corner(&r["privateData"]).unwrap()["entries"], 1, "{r}");
    let native = run(&mut s, "file.lossReport", json!({"format": "glyphcraft"}));
    assert_eq!((&native["losses"], &native["fresh"]), (&json!([]), &json!([])));

    let saved = run(&mut s, "file.saveAs", json!({"path": dir.join("Font.ufo")}));
    assert_eq!(saved["losses"], r["losses"], "the report says what the save says");
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["I"], "value": 610}));
    let again = run(&mut s, "file.lossReport", json!({}));
    assert_eq!((again["format"].as_str(), &again["fresh"]), (Some("ufo"), &json!([])), "{again}");
    assert!(corner(&again["privateData"]).is_some());
    // A corner component the saved file does not have yet is new, though the file holds others.
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 2]], "corner": "_corner.one"}));
    let more = run(&mut s, "file.lossReport", json!({}));
    assert_eq!(corner(&more["fresh"]).unwrap()["entries"], 2, "{more}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// How a `.glyphs` file spells a value is no data: a gray color, a metric without a value and a line cap written as text
/// are saved again as they were, and nothing is asked, in the version of the file and in the other that spells them so.
#[test]
fn the_spelling_of_a_file_is_not_reported_as_lost() {
    let dir = glyphcraft_testkit::temp_dir("loss-spelling");
    let text = "{\n.appVersion = \"3343\";\n.formatVersion = 3;\nfamilyName = Gray;\nfontMaster = (\n{\nid = m01;\nmetricValues = (\n{\npos = \
                9223372036854775808;\n}\n);\nname = Regular;\n}\n);\nglyphs = (\n{\nglyphname = A;\nlayers = (\n{\nlayerId = m01;\nshapes = (\n{\nattr = \
                {\nfillColor = (128,255);\nlineCapEnd = \"4\";\n};\nclosed = 0;\nnodes = (\n(0,0,l),\n(100,0,l)\n);\n}\n);\nwidth = 600;\n}\n);\nunicode = \
                65;\n}\n);\nmetrics = (\n{\ntype = ascender;\n}\n);\nunitsPerEm = 1000;\nversionMajor = 1;\nversionMinor = 0;\n}\n";
    let path = dir.join("Gray.glyphs");
    std::fs::write(&path, text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    let Some(Shape::Path(p)) = s.font().unwrap().glyph("A").unwrap().layers[0].shapes.first().cloned() else { panic!() };
    assert_eq!(p.info.attrs.line_cap_end, Some(4));
    for (format, version) in [("glyphs", 3), ("glyphspackage", 3), ("glyphs", 4)] {
        let r = run(&mut s, "file.lossReport", json!({"format": format, "version": version}));
        assert_eq!((&r["losses"], &r["fresh"]), (&json!([]), &json!([])), "{format} {version}");
    }
    run(&mut s, "file.saveAs", json!({"path": dir.join("Again.glyphs")}));
    assert_eq!(std::fs::read_to_string(dir.join("Again.glyphs")).unwrap(), text);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `strict` refuses a save that leaves data out, and writes nothing.
#[test]
fn strict_refuses_a_lossy_save() {
    let dir = glyphcraft_testkit::temp_dir("loss-strict");
    let v1 = r#"{"format":"glyphcraft","version":1,"font":{"family_name":"Old","units_per_em":1000,"fromTheFuture":1,
        "masters":[{"id":"m01","name":"Regular","ascender":800,"cap_height":700,"x_height":500,"descender":-200}],
        "glyphs":[{"name":"A","layers":[{"master":"m01","width":600}]}]}}"#;
    std::fs::write(dir.join("Old.glyphcraft"), v1).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": dir.join("Old.glyphcraft")}));
    let target = dir.join("Old.glyphs");
    let err = s.execute("file.saveAs", &json!({"path": target, "strict": true})).unwrap_err().to_string();
    assert!(err.contains("strict") && err.contains("keys read from that format"), "{err}");
    assert!(!target.exists());
    run(&mut s, "file.saveAs", json!({"path": target, "strict": false}));
    assert!(target.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A compiled font saved as a native file is an ordinary document: Save writes the native file, and it opens editable.
/// Each member of a collection opens as its own document.
#[test]
fn a_compiled_font_becomes_editable_and_collection_members_open_apart() {
    let dir = glyphcraft_testkit::temp_dir("loss-compiled");
    let mut s = Session::with_document();
    let (ttf, ttc) = (dir.join("One.ttf"), dir.join("Two.ttc"));
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    run(&mut s, "collection.pack", json!({"fonts": [ttf, ttf], "output": ttc}));
    let members = run(&mut s, "collection.list", json!({"file": ttc}));
    assert_eq!(members["members"].as_array().unwrap().len(), 2);
    assert_eq!(members["members"][1]["family"], "Untitled", "{members}");
    assert!(members["members"][1]["glyphs"].as_u64().unwrap() > 0);

    let err = s.execute("file.open", &json!({"path": ttc})).unwrap_err().to_string();
    assert!(err.contains("collection of 2"), "{err}");
    let before = s.documents().len();
    let second = run(&mut s, "file.open", json!({"path": ttc, "face": 1}));
    assert_eq!((second["face"].as_u64(), second["viewOnly"].as_bool()), (Some(1), Some(true)), "{second}");
    assert!(second["title"].as_str().unwrap().starts_with("Untitled"), "{second}");
    run(&mut s, "file.open", json!({"path": ttc, "face": 0}));
    assert_eq!(s.documents().len(), before + 2, "a second member is not the document already open");
    let shown = run(&mut s, "file.open", json!({"path": ttc, "face": 1}));
    run(&mut s, "file.reviewExternalChanges", json!({}));
    assert_eq!((shown["alreadyOpen"].as_bool(), s.documents().len()), (Some(true), before + 2));

    let native = dir.join("Two.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": native}));
    assert!(!s.active().unwrap().view_only());
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 610}));
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!(saved["format"], "glyphcraft");
    let mut s = Session::new();
    let opened = run(&mut s, "file.open", json!({"path": native}));
    assert_eq!((opened["format"].as_str(), opened["viewOnly"].as_bool()), (Some("glyphcraft"), Some(false)), "{opened}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Save As from a package to a UFO leaves the package's other files out and says so, and they are not written by the
/// next save either.
#[test]
fn a_packages_files_stay_out_of_a_ufo() {
    let dir = glyphcraft_testkit::temp_dir("package-to-ufo");
    let (pkg, ufo) = (dir.join("Font.glyphspackage"), dir.join("Font.ufo"));
    let mut s = Session::with_document();
    s.execute("file.saveAs", &json!({ "path": pkg })).unwrap();
    std::fs::write(pkg.join("notes.txt"), b"kept beside the glyphs").unwrap();
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": pkg })).unwrap();
    let side = |losses: &Value| losses.as_array().unwrap().iter().any(|l| l["files"].to_string().contains("notes.txt"));
    let report = s.execute("file.lossReport", &json!({ "format": "ufo" })).unwrap();
    assert!(side(&report["losses"]) && side(&report["fresh"]), "{report}");
    let refused = s.execute("file.saveAs", &json!({ "path": ufo, "strict": true })).unwrap_err().to_string();
    assert!(refused.contains("beside the glyphs") && !ufo.exists(), "{refused}");
    let saved = s.execute("file.saveAs", &json!({ "path": ufo })).unwrap();
    assert!(side(&saved["losses"]) && !ufo.join("notes.txt").exists(), "{saved}");
    let again = s.execute("file.save", &json!({})).unwrap();
    assert!(!side(&again["losses"]) && !ufo.join("notes.txt").exists(), "{again}");
    // The document still has them: another file says it leaves them out, a package gets them back.
    let native = run(&mut s, "file.lossReport", json!({ "format": "glyphcraft" }));
    assert!(side(&native["losses"]) && side(&native["fresh"]), "{native}");
    let back = dir.join("Back.glyphspackage");
    let saved = run(&mut s, "file.saveAs", json!({ "path": back }));
    assert!(!side(&saved["losses"]), "{saved}");
    assert_eq!(std::fs::read(back.join("notes.txt")).unwrap(), b"kept beside the glyphs");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A UFO saved in `dir` with a file in its `data/`, opened again.
fn ufo_with_data(dir: &std::path::Path) -> Session {
    let ufo = dir.join("Font.ufo");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({ "path": ufo }));
    std::fs::create_dir_all(ufo.join("data")).unwrap();
    std::fs::write(ufo.join("data/org.example.txt"), b"ours").unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo }));
    s
}

/// A UFO's other files stay out of a `.glyphs` file and a package, which say so, and come back in the next UFO.
#[test]
fn a_ufos_files_stay_out_of_other_sources_and_come_back() {
    let dir = glyphcraft_testkit::temp_dir("ufo-to-glyphs");
    let mut s = ufo_with_data(&dir);
    let data = |losses: &Value| losses.as_array().unwrap().iter().any(|l| l["family"] == "ufo" && l["files"].to_string().contains("org.example"));
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Font.glyphs") }));
    assert!(data(&saved["losses"]), "{saved}");
    let again = run(&mut s, "file.lossReport", json!({}));
    assert!(!data(&again["fresh"]), "{again}");
    let exported = run(&mut s, "file.exportUfo", json!({ "destination": dir.join("out") }));
    assert!(data(&exported["losses"]), "{exported}");

    let pkg = dir.join("Font.glyphspackage");
    let saved = run(&mut s, "file.saveAs", json!({ "path": pkg }));
    assert!(data(&saved["losses"]) && !pkg.join("data").exists(), "{saved}");
    let native = run(&mut s, "file.saveAs", json!({ "path": dir.join("Font.glyphcraft") }));
    assert!(data(&native["losses"]), "{native}");
    let again = run(&mut s, "file.lossReport", json!({}));
    assert!(!data(&again["fresh"]), "{again}");

    let back = dir.join("Back.ufo");
    let saved = run(&mut s, "file.saveAs", json!({ "path": back }));
    assert!(!data(&saved["losses"]), "{saved}");
    assert_eq!(std::fs::read(back.join("data/org.example.txt")).unwrap(), b"ours");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A UFO's other files follow it into a designspace, through a `.glyphs` file too, and back into a UFO.
#[test]
fn a_ufos_files_follow_it_into_a_designspace_and_back() {
    let dir = glyphcraft_testkit::temp_dir("ufo-to-designspace");
    let data = "data/org.example.txt";
    let mut s = ufo_with_data(&dir);
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 610 }));
    let ds = dir.join("ds/Font.designspace");
    std::fs::create_dir_all(dir.join("ds")).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": ds }));
    assert_eq!(std::fs::read(dir.join("ds/Untitled-Regular.ufo").join(data)).unwrap(), b"ours");
    // The font undo brings back was a UFO's; it saves as the designspace all the same.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "file.save", json!({}));

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ds }));
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Between.glyphs") }));
    let back = dir.join("Back.ufo");
    run(&mut s, "file.saveAs", json!({ "path": back }));
    assert_eq!(std::fs::read(back.join(data)).unwrap(), b"ours");
    assert!(!back.join("Untitled-Regular.ufo").exists());
    run(&mut s, "file.exportUfo", json!({ "destination": dir.join("out") }));
    assert_eq!(std::fs::read(dir.join("out/Untitled-Regular.ufo").join(data)).unwrap(), b"ours");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A compiled font or a `.glyphs` source named `.glyphcraft` is what it holds: Save does not write a native file over it.
#[test]
fn a_misnamed_file_keeps_its_own_format() {
    let dir = glyphcraft_testkit::temp_dir("misnamed");
    let mut s = Session::with_document();
    let (ttf, named) = (dir.join("One.ttf"), dir.join("One.glyphcraft"));
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    std::fs::copy(&ttf, &named).unwrap();
    let mut opened = Session::new();
    let r = run(&mut opened, "file.open", json!({ "path": named }));
    assert_eq!((r["format"].as_str(), r["viewOnly"].as_bool()), (Some("binary"), Some(true)), "{r}");
    assert!(opened.execute("file.save", &json!({})).is_err());
    assert_eq!(std::fs::read(&named).unwrap(), std::fs::read(&ttf).unwrap());

    let (glyphs, named) = (dir.join("Two.glyphs"), dir.join("Two.glyphcraft"));
    run(&mut s, "file.saveAs", json!({ "path": glyphs }));
    std::fs::copy(&glyphs, &named).unwrap();
    let mut opened = Session::new();
    let r = run(&mut opened, "file.open", json!({ "path": named }));
    assert_eq!(r["format"], "glyphs", "{r}");
    run(&mut opened, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 611 }));
    run(&mut opened, "file.save", json!({}));
    let mut opened = Session::new();
    assert_eq!(run(&mut opened, "file.open", json!({ "path": named }))["format"], "glyphs");

    // A native file under another name is a native file.
    let (native, named) = (dir.join("Three.glyphcraft"), dir.join("Three.json"));
    run(&mut s, "file.saveAs", json!({ "path": native }));
    std::fs::copy(&native, &named).unwrap();
    let mut opened = Session::new();
    let r = run(&mut opened, "file.open", json!({ "path": named }));
    assert_eq!((r["format"].as_str(), run(&mut opened, "file.save", json!({}))["format"].as_str()), (Some("glyphcraft"), Some("glyphcraft")), "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Repairing one glyph and adding the same loss to another is asked about, though the count is the same.
#[test]
fn a_loss_that_moves_to_another_glyph_is_new() {
    let dir = glyphcraft_testkit::temp_dir("loss-moves");
    let mut s = Session::with_document();
    // A key of another format on an anchor, which a UFO has no place for.
    let keyed = |s: &mut Session, on: &str, off: Option<&str>| {
        s.edit("fixture", |f| {
            let mut anchor = glyphcraft_model::Anchor::new("top", 300.0, 700.0);
            anchor.extra.push(glyphcraft_model::Family::Glyphs, "key", glyphcraft_model::plist::Value::String("value".into()));
            f.glyph_mut(on).unwrap().layer_mut("m01").unwrap().anchors.push(anchor);
            if let Some(off) = off {
                f.glyph_mut(off).unwrap().layer_mut("m01").unwrap().anchors.clear();
            }
            Ok(())
        })
        .unwrap();
    };
    keyed(&mut s, "A", None);
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Font.ufo") }));
    assert!(saved["losses"].as_array().unwrap().iter().any(|l| l["glyphs"] == json!(["A"])), "{saved}");
    assert_eq!(run(&mut s, "file.lossReport", json!({}))["fresh"], json!([]));
    keyed(&mut s, "B", Some("A"));
    let r = run(&mut s, "file.lossReport", json!({}));
    assert!(r["fresh"].as_array().unwrap().iter().any(|l| l["glyphs"] == json!(["B"])), "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A collection's members open as masters of one document only when they can be placed and interpolate.
#[test]
fn collection_members_that_share_a_place_are_refused_as_masters() {
    let dir = glyphcraft_testkit::temp_dir("loss-faces");
    let mut s = Session::with_document();
    let (ttf, ttc) = (dir.join("One.ttf"), dir.join("Two.ttc"));
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    run(&mut s, "collection.pack", json!({"fonts": [ttf, ttf], "output": ttc}));
    let before = s.documents().len();
    let err = s.execute("file.open", &json!({"path": ttc, "faces": [0, 1]})).unwrap_err().to_string();
    assert!(err.contains("share a place"), "{err}");
    let err = s.execute("file.open", &json!({"path": ttc, "faces": [0, 0]})).unwrap_err().to_string();
    assert!(err.contains("once"), "{err}");
    assert_eq!(s.documents().len(), before, "a refused open changes nothing");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The production-name losses of a UFO export are known before it runs, and are what the export reports.
#[test]
fn the_report_lists_production_name_losses_before_the_export() {
    use glyphcraft_engine::model::{Glyph, Layer, Path as Outline, Shape as S, Snippet};
    let dir = glyphcraft_testkit::temp_dir("loss-production");
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        let master = f.masters[0].id.clone();
        for (name, cp) in [("A-cy", 0x410), ("Be-cy", 0x411)] {
            let mut g = Glyph::new(name);
            g.unicodes.push(cp);
            let mut l = Layer::new(&master, 600.0);
            l.shapes.push(S::Path(Outline::rect(50.0, 0.0, 550.0, 700.0)));
            g.layers.push(l);
            f.glyphs.push(g);
        }
        let code = "sub space by Be-cy;".to_string();
        std::sync::Arc::make_mut(&mut f.features).features.push(Snippet { name: "ss01".into(), code, ..Default::default() });
        Ok(())
    })
    .unwrap();
    let held = |r: &Value| r["losses"].as_array().unwrap().iter().find(|l| l["what"].as_str().unwrap().contains("feature code")).cloned();
    let plain = run(&mut s, "file.lossReport", json!({"exportUfo": true}));
    assert!(held(&plain).is_none(), "{plain}");
    let report = run(&mut s, "file.lossReport", json!({"exportUfo": true, "productionNames": true}));
    assert_eq!(held(&report).unwrap()["items"], json!(["Be-cy"]), "{report}");
    assert!(report["fresh"].as_array().unwrap().iter().any(|l| l["items"] == json!(["Be-cy"])), "{report}");
    let out = run(&mut s, "file.exportUfo", json!({"destination": dir.join("out"), "productionNames": true}));
    assert_eq!(held(&out).unwrap()["items"], json!(["Be-cy"]), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A designspace's STAT labels, localized axis names and axis order come back through a `.glyphs` file, which
/// reports nothing lost about them.
#[test]
fn designspace_axis_labels_survive_a_glyphs_file() {
    use glyphcraft_model::{Axis, AxisLabel, LangName};
    let dir = glyphcraft_testkit::temp_dir("ds-axis-labels");
    let mut font = Font::new("Labels");
    font.axes.edit().push(Axis {
        name: "Width".into(),
        tag: "wdth".into(),
        label_names: vec![LangName { language: "de".into(), name: "Breite".into() }],
        labels: vec![AxisLabel { name: "Normal".into(), user_value: 100.0, elidable: true, ..Default::default() }],
        ordering: Some(0),
        ..Default::default()
    });
    for m in std::sync::Arc::make_mut(&mut font.masters).iter_mut() {
        m.location = PerAxis::as_read(vec![100.0]);
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    std::fs::create_dir_all(dir.join("ds")).unwrap();
    let ds = dir.join("ds/Labels.designspace");
    run(&mut s, "file.saveAs", json!({ "path": ds }));

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ds }));
    let opened = s.font().unwrap().axes[0].clone();
    assert_eq!((opened.labels.len(), opened.label_names.len()), (1, 1), "{opened:?}");
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Labels.glyphs") }));
    let axis_loss = saved["losses"].as_array().unwrap().iter().find(|l| l.to_string().contains("axis `Width`")).cloned();
    assert_eq!(axis_loss, None, "{saved}");

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("Labels.glyphs") }));
    let back = &s.font().unwrap().axes[0];
    assert_eq!((&back.labels, &back.label_names, back.ordering), (&opened.labels, &opened.label_names, opened.ordering));
    std::fs::remove_dir_all(&dir).unwrap();
}
