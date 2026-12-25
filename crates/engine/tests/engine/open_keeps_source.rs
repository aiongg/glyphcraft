//! Opening a font changes no drawing, width or name, and a save writes only what was edited
//! (`open.alignsCompositeMetrics`, `open.appliesNamingScheme`, `source.ufoPerFileImportOptions`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Glyph, Instance, Layer, Path as Outline, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two masters with `longs` (width 500), `longs_longs` of two of them closer together than alignment
/// would set them, `uni0410`, whose nice name is A-cy, `uni04D2`, which is where alignment puts it,
/// `uni1E9B`, whose dot stands 40 higher than its anchor gives, and `equal` of one `minus` over the
/// other: symbols, which alignment leaves in their place.
fn font() -> Font {
    let mut f = Font::new("Kept");
    let mut m = f.masters[0].clone();
    m.id = "m02".into();
    m.name = "Heavy".into();
    Arc::make_mut(&mut f.masters).push(m);
    for g in f.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
        f.glyph_mut(&g).unwrap().layers.push(Layer::new("m02", 700.0));
    }
    let part = |glyph: &str, x: f64, y: f64| Shape::Component(Component::new(glyph, x, y));
    let bar = || Shape::Path(Outline::rect(50.0, 200.0, 450.0, 260.0));
    let glyphs: [(&str, Option<u32>, f64, Vec<Shape>); 7] = [
        ("longs", Some(0x17F), 500.0, vec![bar()]),
        ("longs_longs", None, 900.0, vec![part("longs", 0.0, 0.0), part("longs", 410.0, 0.0)]),
        ("uni0410", Some(0x410), 600.0, vec![Shape::Path(Outline::rect(50.0, 0.0, 550.0, 700.0))]),
        ("uni04D2", Some(0x4D2), 600.0, vec![part("uni0410", 0.0, 0.0)]),
        ("uni1E9B", Some(0x1E9B), 500.0, vec![part("longs", 0.0, 0.0), part("dotaccentcomb", 250.0, 40.0)]),
        ("minus", Some(0x2212), 500.0, vec![bar()]),
        ("equal", Some(0x3D), 500.0, vec![part("minus", 0.0, -90.0), part("minus", 0.0, 90.0)]),
    ];
    for (name, code, width, shapes) in glyphs {
        let mut g = Glyph::new(name);
        g.unicodes.extend(code);
        for id in ["m01", "m02"] {
            let mut l = Layer::new(id, width);
            l.shapes = shapes.clone();
            if name == "longs" {
                // A compiled font has mark attachment by it.
                l.anchors.push(Anchor::new("top", 250.0, 300.0));
            }
            g.layers.push(l);
        }
        f.glyphs.push(g);
    }
    let mut mark = Glyph::new("dotaccentcomb");
    mark.unicodes.push(0x307);
    for id in ["m01", "m02"] {
        let mut l = Layer::new(id, 0.0);
        l.shapes.push(Shape::Path(Outline::rect(-40.0, 300.0, 40.0, 380.0)));
        l.anchors.push(Anchor::new("_top", 0.0, 300.0));
        mark.layers.push(l);
    }
    f.glyphs.push(mark);
    f
}

/// The font saved as `file` in an empty folder.
fn saved(name: &str, file: &str) -> PathBuf {
    let path = glyphcraft_testkit::temp_dir(name).join(file);
    let mut font = font();
    if !file.ends_with(".designspace") {
        Arc::make_mut(&mut font.masters).pop();
        for g in font.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
            font.glyph_mut(&g).unwrap().layers.retain(|l| l.master == "m01");
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    path
}

/// Every file beside `path`, with its contents.
fn files(path: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.insert(p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap());
            }
        }
    }
    let root = path.parent().unwrap();
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// The file names (without folders) that differ, are new or are gone; sorted, each once.
fn changed(before: &BTreeMap<String, Vec<u8>>, after: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut out: Vec<String> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .map(|k| k.rsplit(['/', '\\']).next().unwrap().to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The width and the components' places and alignments of `glyph`'s first layer.
fn placed(s: &Session, glyph: &str) -> (f64, Vec<(f64, f64, Alignment)>) {
    let l = &s.font().unwrap().glyph(glyph).unwrap().layers[0];
    let part = |s: &Shape| match s {
        Shape::Component(c) => {
            let [.., x, y] = c.affine().as_coeffs();
            (x, y, c.info.alignment)
        }
        other => panic!("{other:?}"),
    };
    (l.width, l.shapes.iter().map(part).collect())
}

/// `uni1E9B` as opened and as it follows a `longs` of `width`.
fn raised(width: f64) -> (f64, Vec<(f64, f64, Alignment)>) {
    (width, vec![(0.0, 0.0, Alignment::Horizontal), (250.0, 40.0, Alignment::Horizontal)])
}

/// The parts of `longs_longs` as opened.
const CLOSE: [(f64, f64, Alignment); 2] = [(0.0, 0.0, Alignment::Disabled), (410.0, 0.0, Alignment::Disabled)];

/// The parts of `equal`, always.
const STACKED: [(f64, f64, Alignment); 2] = [(0.0, -90.0, Alignment::Default), (0.0, 90.0, Alignment::Default)];

#[test]
fn a_save_writes_only_the_glyphs_that_were_edited() {
    for file in ["Kept.ufo", "Kept.designspace"] {
        let path = saved("open-keeps-edits", file);
        let as_read = files(&path);
        let mut s = Session::new();
        let r = run(&mut s, "file.open", json!({ "path": path }));
        assert_eq!((&r["renamed"], &r["unaligned"]), (&json!(0), &json!(2)), "{file}: {r}");
        assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()), "{file}");
        assert_eq!(placed(&s, "uni1E9B"), raised(500.0), "{file}");
        assert_eq!(placed(&s, "equal"), (500.0, STACKED.to_vec()), "{file}: alignment agrees with it");
        assert!(!s.doc().unwrap().modified());
        run(&mut s, "file.save", json!({}));
        assert_eq!(changed(&as_read, &files(&path)), [""; 0], "{file}: nothing was edited");

        // The composite that is not aligned stays when its base changes; the one with a raised dot
        // follows its width, and its file says nothing of alignment.
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["longs"], "value": 520 }));
        run(&mut s, "file.save", json!({}));
        let first = files(&path);
        assert_eq!(changed(&as_read, &first), ["longs.glif", "uni1E_9B_.glif"], "{file}");
        assert_eq!(placed(&s, "uni1E9B"), raised(520.0), "{file}");
        assert!(!first.values().any(|v| String::from_utf8_lossy(v).contains("ComponentInfo")), "{file}");
        assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()), "{file}");

        // Symbols follow nothing.
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["minus"], "value": 520 }));
        run(&mut s, "file.save", json!({}));
        let symbols = files(&path);
        assert_eq!(changed(&first, &symbols), ["minus.glif"], "{file}");
        assert_eq!(placed(&s, "equal"), (500.0, STACKED.to_vec()), "{file}");

        // The aligned one follows.
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["uni0410"], "value": 620 }));
        run(&mut s, "file.save", json!({}));
        let second = files(&path);
        assert_eq!(changed(&symbols, &second), ["uni0410.glif", "uni04D_2.glif"], "{file}");
        assert_eq!(placed(&s, "uni04D2").0, 620.0, "{file}");

        let r = run(&mut s, "file.reviewExternalChanges", json!({}));
        assert_eq!(r["glyphs"].as_array().unwrap().iter().filter(|g| g["glyph"] == "longs_longs").count(), 0, "{file}: {r}");

        // Edited itself, it still disagrees, which the file shows without saying so.
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["longs_longs"], "value": 940 }));
        run(&mut s, "file.save", json!({}));
        let third = files(&path);
        assert_eq!(changed(&second, &third), ["longs_longs.glif"], "{file}");
        assert!(!third.values().any(|v| String::from_utf8_lossy(v).contains("ComponentInfo")), "{file}");
        // The file as we wrote it holds no change of another program's.
        let r = run(&mut s, "file.reviewExternalChanges", json!({}));
        assert!(!r["glyphs"].as_array().unwrap().iter().any(|g| g["glyph"] == "longs_longs"), "{file}: {r}");
        let mut again = Session::new();
        run(&mut again, "file.open", json!({ "path": path }));
        assert_eq!(placed(&again, "longs_longs"), (940.0, CLOSE.to_vec()), "{file}");
        assert_eq!(placed(&again, "uni1E9B"), raised(520.0), "{file}");

        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "file.save", json!({}));
        assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()), "{file}");
        assert_eq!(changed(&second, &files(&path)), [""; 0], "{file}: undone");
    }
}

/// With the user setting on, the option is on in the document and in no `lib.plist`, until the
/// user sets it.
#[test]
fn the_setting_that_disables_alignment_is_not_written_into_the_source() {
    let path = saved("open-keeps-setting", "Kept.designspace");
    let as_read = files(&path);
    let mut s = Session::new();
    run(&mut s, "settings.set", json!({"id": "user.disableAutomaticAlignmentForImportedFiles", "value": true}));
    run(&mut s, "file.open", json!({ "path": path }));
    assert_eq!(s.font().unwrap().info.settings.disables_automatic_alignment, Some(true));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["uni0410"], "value": 620 }));
    run(&mut s, "file.save", json!({}));
    let edited = files(&path);
    assert_eq!(changed(&as_read, &edited), ["uni0410.glif"]);
    assert_eq!(placed(&s, "uni04D2").0, 600.0, "nothing is aligned");

    run(&mut s, "font.settings.set", json!({ "disableAutomaticAlignment": true }));
    run(&mut s, "file.save", json!({}));
    assert_eq!(changed(&edited, &files(&path)), ["lib.plist"]);
    let mut again = Session::new();
    run(&mut again, "file.open", json!({ "path": path }));
    assert_eq!(again.font().unwrap().info.settings.disables_automatic_alignment, Some(true));
}

/// Switched off again, the option leaves the composites that disagreed as drawn; a file that
/// states the option keeps its own.
#[test]
fn switching_the_option_off_moves_no_composite_that_disagreed() {
    let path = saved("open-keeps-option-off", "Kept.ufo");
    let open = || {
        let mut s = Session::new();
        run(&mut s, "settings.set", json!({"id": "user.disableAutomaticAlignmentForImportedFiles", "value": true}));
        run(&mut s, "file.open", json!({ "path": path }));
        s
    };
    let mut s = open();
    run(&mut s, "font.settings.set", json!({ "disableAutomaticAlignment": false }));
    assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["uni0410"], "value": 620 }));
    assert_eq!(placed(&s, "uni04D2").0, 620.0, "the others are aligned");
    run(&mut s, "file.save", json!({}));
    let as_saved = files(&path);
    let mut again = open();
    assert_ne!(again.font().unwrap().info.settings.disables_automatic_alignment, Some(true));
    run(&mut again, "file.save", json!({}));
    assert_eq!(changed(&as_saved, &files(&path)), [""; 0]);
}

/// The option saved as on and switched off in the next session moves nothing that disagreed; and a
/// composite that agrees with its edited base by the time of the save is not aligned in full then.
#[test]
fn what_opening_worked_out_survives_a_save_and_another_opening() {
    let path = saved("open-keeps-reopened", "Kept.ufo");
    let open = || {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        s
    };
    let mut s = open();
    run(&mut s, "font.settings.set", json!({ "disableAutomaticAlignment": true }));
    run(&mut s, "file.save", json!({}));
    let mut s = open();
    let as_opened = files(&path);
    run(&mut s, "file.save", json!({}));
    assert_eq!(changed(&as_opened, &files(&path)), [""; 0]);
    run(&mut s, "font.settings.set", json!({ "disableAutomaticAlignment": false }));
    assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()));
    assert_eq!(placed(&s, "uni1E9B"), raised(500.0));

    // The dot is where the moved anchor gives, and keeps its height when the anchor moves back.
    run(&mut s, "anchor.setPosition", json!({ "glyph": "longs", "anchor": "top", "x": 250, "y": 340 }));
    assert_eq!(placed(&s, "uni1E9B"), raised(500.0));
    run(&mut s, "file.save", json!({}));
    let mut s = open();
    run(&mut s, "anchor.setPosition", json!({ "glyph": "longs", "anchor": "top", "x": 250, "y": 300 }));
    assert_eq!(placed(&s, "uni1E9B"), raised(500.0));
}

/// Alignment the user turns off by command is written, though the composite is where alignment
/// puts it by now; an export of an unedited source states nothing opening worked out.
#[test]
fn alignment_the_user_chooses_is_written_and_what_opening_worked_out_is_not_exported() {
    let path = saved("open-keeps-chosen", "Kept.ufo");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let out = path.parent().unwrap().join("export");
    run(&mut s, "file.exportUfo", json!({ "destination": out }));
    let stated = |dir: &Path| files(dir).iter().any(|(k, v)| k.ends_with("longs_longs.glif") && String::from_utf8_lossy(v).contains("ComponentInfo"));
    assert!(!stated(&out.join("any")), "the export");

    run(&mut s, "component.disableAutomaticAlignment", json!({ "glyph": "longs_longs" }));
    run(&mut s, "file.save", json!({}));
    assert!(stated(&path), "the choice");
    assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()));
}

/// Save As in the formats that state alignment writes what opening worked out.
#[test]
fn a_native_file_and_another_ufo_made_of_the_source_keep_the_placement() {
    let path = saved("open-keeps-save-as", "Kept.ufo");
    for other in ["Other.glyphcraft", "Other.glyphs", "Other.ufo", "Other.designspace"] {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        let to = path.with_file_name(other);
        run(&mut s, "file.saveAs", json!({ "path": to }));
        let mut again = Session::new();
        run(&mut again, "file.open", json!({ "path": to }));
        assert_eq!(placed(&again, "longs_longs"), (900.0, CLOSE.to_vec()), "{other}");
        run(&mut again, "spacing.setWidth", json!({ "glyphs": ["longs"], "value": 520 }));
        assert_eq!(placed(&again, "longs_longs"), (900.0, CLOSE.to_vec()), "{other}");
    }
}

/// `longs_longs` and `equal` keep their parts where they are in a compiled font too, with mark attachment (which
/// opens as anchors) and without.
#[test]
fn a_compiled_font_keeps_its_composites_as_drawn() {
    let dir = glyphcraft_testkit::temp_dir("open-keeps-compiled");
    for anchors in [true, false] {
        let mut font = font();
        if !anchors {
            for g in font.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
                for l in &mut font.glyph_mut(&g).unwrap().layers {
                    l.anchors.clear();
                }
            }
        }
        // The layers place `longs_longs` as drawn while the source compiles.
        for l in &mut font.glyph_mut("longs_longs").unwrap().layers {
            for s in &mut l.shapes {
                if let Shape::Component(c) = s {
                    c.info.alignment = Alignment::Disabled;
                }
            }
        }
        let mut source = Session::new();
        source.add_document(font, None).unwrap();
        let ttf = dir.join(format!("Kept-{anchors}.ttf"));
        run(&mut source, "file.exportStatic", json!({ "destination": ttf }));
        let mut s = Session::new();
        let r = run(&mut s, "file.open", json!({ "path": ttf }));
        // The raised dot, under the glyph's nice name, attaches to `longs` only by the anchors. Without them it is a mark
        // that alignment leaves in its place, with the letter beside it.
        let (unaligned, width, alignment) = if anchors { (2, 520.0, Alignment::Horizontal) } else { (1, 500.0, Alignment::Default) };
        assert_eq!(r["unaligned"], json!(unaligned), "anchors {anchors}: {r}");
        let dot = [(0.0, 0.0, alignment), (250.0, 40.0, alignment)];
        assert_eq!(placed(&s, "longsdotaccent"), (500.0, dot.to_vec()), "anchors {anchors}");
        assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()), "anchors {anchors}");
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["longs", "minus"], "value": 520 }));
        assert_eq!(placed(&s, "longs_longs"), (900.0, CLOSE.to_vec()), "anchors {anchors}");
        assert_eq!(placed(&s, "longsdotaccent"), (width, dot.to_vec()), "anchors {anchors}");
        assert_eq!(placed(&s, "equal"), (500.0, STACKED.to_vec()), "anchors {anchors}");
    }
}

/// Commands about a master leave every part where the file puts it, in a UFO, which says nothing of alignment, and in a
/// .glyphs file whose parts stand elsewhere than alignment would put them.
#[test]
fn commands_about_a_master_move_no_part() {
    for file in ["Kept.designspace", "Kept.glyphs"] {
        let path = saved("open-keeps-masters", file);
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        let first = s.font().unwrap().masters[0].id.clone();
        let parts = |s: &Session| -> Vec<Layer> {
            let layer = |name: &str| s.font().unwrap().glyph(name).unwrap().layers.iter().find(|l| l.id == first).unwrap().clone();
            ["longs_longs", "uni04D2", "uni1E9B"].map(layer).to_vec()
        };
        let before = parts(&s);
        let copy = run(&mut s, "font.master.duplicate", json!({"masters": [0]}))["masters"][0]["id"].clone();
        assert_eq!(parts(&s), before, "{file}: duplicated");
        for (command, params) in [
            ("font.master.set", json!({"masters": [first], "name": "Other"})),
            ("font.master.set", json!({"masters": [first], "metrics": {"x-height": {"position": 512}}})),
            ("font.master.reorder", json!({"masters": [copy], "toIndex": 0})),
            ("font.master.remove", json!({"masters": [copy]})),
        ] {
            run(&mut s, command, params.clone());
            assert_eq!(parts(&s), before, "{file}: {command} {params}");
        }
    }
}

/// Letters of parts: one that stands elsewhere than alignment would put it, one that follows alignment, and one whose
/// dot stands at a height of its own.
const OF_PARTS: [&str; 3] = ["longs_longs", "uni04D2", "uni1E9B"];

/// The width of a layer and the places of its parts.
fn look(s: &Session, glyph: &str, layer: &str) -> (f64, Vec<(f64, f64)>) {
    let g = s.font().unwrap().glyph(glyph).unwrap();
    let l = g.layers.iter().find(|l| l.id == layer).unwrap_or_else(|| panic!("{glyph} has no layer {layer}"));
    let part = |s: &Shape| match s {
        Shape::Component(c) => {
            let [.., x, y] = c.affine().as_coeffs();
            (x, y)
        }
        other => panic!("{other:?}"),
    };
    (l.width, l.shapes.iter().map(part).collect())
}

/// Every way a drawing is copied or put back gives one that looks like the original, parts included, and only the parts
/// that follow alignment follow their letters afterwards.
#[test]
fn a_copied_drawing_looks_like_the_original() {
    /// Makes copies of the drawings of [`OF_PARTS`] on the layer given; the glyph and the layer of each.
    type Way = fn(&mut Session, &str) -> Vec<(String, String)>;
    fn text(v: &Value) -> String {
        v.as_str().unwrap_or_else(|| panic!("{v} is no text")).to_string()
    }
    fn on(layer: &Value) -> Vec<(String, String)> {
        OF_PARTS.map(|g| (g.to_string(), text(layer))).to_vec()
    }
    fn weight(s: &mut Session) -> Value {
        run(s, "font.addVariation", json!({"axis": {"tag": "wght", "name": "Weight"}, "start": 400, "location": 700}))["master"]["id"].clone()
    }
    fn spoil(s: &mut Session, layer: &Value) {
        s.edit("Spoil", |f| {
            for name in OF_PARTS {
                let mut g = f.glyph_mut(name)?;
                let l = g.layers.iter_mut().find(|l| *layer == l.id.as_str()).unwrap();
                l.shapes.clear();
            }
            Ok(())
        })
        .unwrap();
    }
    let ways: [(&str, Way); 13] = [
        ("duplicate a master", |s, _| on(&run(s, "font.master.duplicate", json!({"masters": [0]}))["masters"][0]["id"])),
        ("add a weight", |s, _| on(&weight(s))),
        ("begin again", |s, _| {
            let id = weight(s);
            spoil(s, &id);
            run(s, "layers.reInterpolate", json!({"glyphs": OF_PARTS, "layer": id}));
            on(&id)
        }),
        ("copy layer to layer", |s, first| {
            let id = weight(s);
            spoil(s, &id);
            run(s, "edit.copyLayerToLayer", json!({"glyphs": OF_PARTS, "from": first, "to": id}));
            on(&id)
        }),
        ("a drawing between", |s, _| {
            weight(s);
            let add = |g: &str| text(&run(s, "layers.addIntermediate", json!({"glyph": g, "location": {"wght": 550}}))["layer"]);
            OF_PARTS.map(str::to_string).into_iter().zip(OF_PARTS.map(add)).collect()
        }),
        ("a style as a master", |s, _| {
            weight(s);
            s.edit("Style", |f| {
                Arc::make_mut(&mut f.instances).push(Instance {
                    name: "Middle".into(),
                    location: PerAxis::as_read(vec![550.0]),
                    ..Instance::default()
                });
                Ok(())
            })
            .unwrap();
            on(&run(s, "font.instance.toMaster", json!({"instance": "Middle"}))["master"]["id"])
        }),
        ("alternate drawings", |s, _| {
            weight(s);
            let made = run(s, "layers.setAlternate", json!({"glyphs": OF_PARTS, "allMasters": true, "ranges": {"wght": {"min": 500}}}));
            let made = made["layers"].as_array().unwrap().iter().map(|l| (text(&l["glyph"]), text(&l["layer"]))).collect::<Vec<_>>();
            assert_eq!(made.len(), 6, "one on each master");
            made
        }),
        ("keep a version", |s, _| on(&run(s, "layers.addBackupLayer", json!({"glyphs": OF_PARTS}))["layer"])),
        ("go back to a version", |s, first| {
            let kept = run(s, "layers.addBackupLayer", json!({"glyphs": OF_PARTS}))["layer"].clone();
            let other = run(s, "layers.useAsMaster", json!({"glyphs": OF_PARTS, "layer": kept}))["backup"].clone();
            [on(&json!(first)), on(&other)].concat()
        }),
        ("a color layer", |s, first| {
            let mut add = |g: &str| text(&run(s, "layer.convertToColorPalette", json!({"glyph": g, "layer": first, "add": true}))["layer"]);
            OF_PARTS.iter().map(|g| (g.to_string(), add(g))).collect()
        }),
        ("a master of another font", |s, _| {
            let mut other = Font::clone(s.font().unwrap());
            for name in OF_PARTS {
                other.glyph_mut(name).unwrap().layers.iter_mut().for_each(|l| l.shapes.clear());
            }
            s.add_document(other, None).unwrap();
            on(&run(s, "font.master.addFromOtherFont", json!({"sources": [{"font": 0, "master": 0}]}))["masters"][0]["id"])
        }),
        ("revert letters", |s, first| {
            spoil(s, &json!(first));
            run(s, "file.revertGlyph", json!({"glyphs": OF_PARTS}));
            assert_eq!(run(s, "file.revertGlyph", json!({"glyphs": OF_PARTS}))["reverted"], json!([]), "they are as saved");
            on(&json!(first))
        }),
        ("revert the font", |s, first| {
            spoil(s, &json!(first));
            run(s, "file.revertToSaved", json!({}));
            on(&json!(first))
        }),
    ];
    for file in ["Kept.glyphs", "Kept.ufo"] {
        let path = saved("open-keeps-copies", file);
        for (what, copy) in ways {
            let mut s = Session::new();
            run(&mut s, "file.open", json!({ "path": path }));
            let first = s.font().unwrap().masters[0].id.clone();
            let before = OF_PARTS.map(|g| look(&s, g, &first));
            assert_eq!(before[0], (900.0, vec![(0.0, 0.0), (410.0, 0.0)]), "{file}: as the file has it");
            let copies = copy(&mut s, &first);
            for (glyph, layer) in &copies {
                let at = OF_PARTS.iter().position(|g| g == glyph).unwrap();
                assert_eq!(look(&s, glyph, layer), before[at], "{file}, {what}: {glyph}");
            }
            // That way copies into a second font, whose letters are empty.
            if what != "a master of another font" {
                assert_eq!(OF_PARTS.map(|g| look(&s, g, &first)), before, "{file}, {what}: the original itself");
            }
            let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
            for id in masters {
                run(&mut s, "spacing.setWidth", json!({"glyphs": ["uni0410"], "layer": id, "value": 620}));
            }
            for (_, layer) in copies.iter().filter(|(g, _)| g == "uni04D2") {
                assert_eq!(look(&s, "uni04D2", layer).0, 620.0, "{file}, {what}: a letter that follows its parts goes on following");
            }
        }
    }
}
