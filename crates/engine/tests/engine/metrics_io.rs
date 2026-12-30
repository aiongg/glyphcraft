//! Metrics export and import (`file.exportMetrics`, `file.importMetrics`): kerning-text restores
//! a master exactly, in every direction and with its vertical metrics; AFM its expanded pairs and
//! widths; the four import modes; Selected Glyphs;
//! font sources and open documents; hostile files. The AFM measure of `docs/plans/M5.md` § 5 is
//! the ignored test at the end.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as Plist;
use glyphcraft_engine::model::{Alignment, Component, ComponentInfo, ComponentInfoBox, Font, Glyph, Layer, Param, Path, Shape, SourceFormat};
use glyphcraft_spacing::Field;
use glyphcraft_spacing::afm;
use glyphcraft_spacing::kerning::Direction;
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
    let dir = std::env::temp_dir().join(format!("glyphcraft-metrics-io-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Masters `m01` Regular and `m02` Bold. Outlines on both masters: H 60–540, n 50–550, o and
/// oacute 40–460 (width 500; o in m02 50–470, width 510), T and Tcaron 20–580, A 10–590, V 15–585; Aacute is a component of
/// A. Groups: right T (T, Tcaron), left o (o, oacute), right A (A, Aacute), left V. Keys: o's
/// left `=n` (glyph-level), n's right `==H` (local to m01). Pairs of m01 in stored order:
/// @T–@o −60, T–o −20, A–V −80.5, @A–@V −50; m02: T–o −10.
fn font() -> Font {
    let mut f = Font::new("Metrics Test");
    for name in ["Tcaron", "oacute", "Aacute"] {
        f.add_glyph(name, vec![], 600.0).unwrap();
    }
    let mut bold = f.masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    Arc::make_mut(&mut f.masters).push(bold);
    for i in 0..f.glyphs.len() {
        let mut g = f.glyphs.get_mut_at(i).unwrap();
        let width = g.layers[0].width;
        g.layers.push(Layer::new("m02", width));
    }
    for (name, x0, x1, width) in [
        ("H", 60.0, 540.0, 600.0),
        ("n", 50.0, 550.0, 600.0),
        ("o", 40.0, 460.0, 500.0),
        ("oacute", 40.0, 460.0, 500.0),
        ("T", 20.0, 580.0, 600.0),
        ("Tcaron", 20.0, 580.0, 600.0),
        ("A", 10.0, 590.0, 600.0),
        ("V", 15.0, 585.0, 600.0),
    ] {
        let mut g = f.glyph_mut(name).unwrap();
        for l in &mut g.layers {
            l.shapes = vec![Shape::Path(Path::rect(x0, 0.0, x1, 700.0))];
            l.width = width;
        }
    }
    {
        let mut g = f.glyph_mut("Aacute").unwrap();
        for l in &mut g.layers {
            l.shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0))];
        }
    }
    for (glyph, right, left) in [
        ("T", Some("T"), None),
        ("Tcaron", Some("T"), None),
        ("o", None, Some("o")),
        ("oacute", None, Some("o")),
        ("A", Some("A"), None),
        ("Aacute", Some("A"), None),
        ("V", None, Some("V")),
    ] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
    }
    {
        // In m02 it stands where the link puts it; an import into m01 that sets the link leaves it there.
        let mut o = f.glyph_mut("o").unwrap();
        o.info.metrics_keys.left = Some("=n".into());
        o.layers[1].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 470.0, 700.0))];
        o.layers[1].width = 510.0;
    }
    f.glyph_mut("n").unwrap().layers[0].info.metrics_keys.right = Some("=H".into());
    let k = &mut Arc::make_mut(&mut f.kerning).ltr;
    k.set("m01", "@MMK_L_T", "@MMK_R_o", -60.0);
    k.set("m01", "T", "o", -20.0);
    k.set("m01", "A", "V", -80.5);
    k.set("m01", "@MMK_L_A", "@MMK_R_V", -50.0);
    k.set("m02", "T", "o", -10.0);
    f
}

fn session() -> Session {
    let mut s = Session::new();
    s.add_document(font(), None).unwrap();
    s
}

/// The glyph without the ids of its shapes and nodes, which every document gives anew.
fn drawn(glyph: &Arc<Glyph>) -> Glyph {
    let mut glyph = Glyph::clone(glyph);
    glyph.layers.iter_mut().for_each(Layer::forget_ids);
    glyph
}

/// `font` with master m01's spacing and kerning disturbed: other pairs, no groups, o moved and
/// wider, n wider, the keys gone and one added to H.
fn disturbed(font: &Font) -> Font {
    let mut f = font.clone();
    let k = &mut Arc::make_mut(&mut f.kerning).ltr;
    for m in &mut k.0 {
        if m.master == "m01" {
            m.firsts.clear();
        }
    }
    k.set("m01", "H", "n", 5.0);
    for i in 0..f.glyphs.len() {
        let mut g = f.glyphs.get_mut_at(i).unwrap();
        g.kern_groups = Default::default();
    }
    {
        let mut o = f.glyph_mut("o").unwrap();
        o.info.metrics_keys.left = None;
        let l = &mut o.layers[0];
        let Shape::Path(p) = &mut l.shapes[0] else { panic!() };
        p.nodes.iter_mut().for_each(|n| n.x += 30.0);
        l.width += 17.0;
    }
    {
        let mut n = f.glyph_mut("n").unwrap();
        n.layers[0].info.metrics_keys.right = None;
        n.layers[0].width = 640.0;
    }
    f.glyph_mut("H").unwrap().info.metrics_keys.left = Some("=n".into());
    f
}

fn metric(font: &Font, glyph: &str, master: &str, field: Field) -> f64 {
    let l = font.glyph(glyph).unwrap().layers.iter().find(|l| l.id == master).unwrap();
    glyphcraft_spacing::metric(font, l, field).unwrap().unwrap()
}

/// Expanded pairs of a master, rounded half up as AFM writes them.
fn expanded(font: &Font, master: &str) -> Vec<(String, String, f64)> {
    afm::covered_pairs(font, Direction::Ltr, master)
        .unwrap()
        .into_iter()
        .map(|p| (p.left, p.right, glyphcraft_spacing::round_half_up(p.value)))
        .collect()
}

#[test]
fn kerning_text_export_then_import_restores_the_master_exactly_as_one_undo_step() {
    let original = font();
    let mut s = session();
    let dir = temp("restore");
    let out = run(&mut s, "file.exportMetrics", json!({"format": "metrics", "links": true, "destination": dir, "fileName": ""}));
    let path = PathBuf::from(out["path"].as_str().unwrap());
    assert_eq!(path, dir.join("Metrics Test-Regular.tsv"), "the default name is Family-Master");
    assert_eq!((out["master"].clone(), out["direction"].clone(), out["pairs"].clone()), (json!("m01"), json!("ltr"), json!(4)));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("kerning-text\t1\nmaster\tRegular\ndirection\tltr\n"), "{text}");
    assert!(text.contains("\nmetrics\to\t40\t40\t500\t=n\t\t\n"), "{text}");
    assert!(text.contains("\nmetrics\tn\t50\t50\t600\t\t==H\t\n"), "{text}");
    assert!(text.contains("\nA\tV\t-80.5\n"), "file values keep their fractions: {text}");
    let returned = run(&mut s, "file.exportMetrics", json!({"format": "metrics", "links": true}));
    assert_eq!(returned["text"], json!(text), "without a path the text is returned");

    s.add_document(disturbed(&original), None).unwrap();
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "file.importMetrics", json!({"file": path, "importMetrics": "lsbAndWidth"}));
    assert_eq!(r["source"], "kerning-text");
    assert_eq!(r["kerning"]["pairs"], 4);
    assert_eq!(r["metrics"]["badKeys"], json!([]));
    let after = s.font().unwrap();
    assert_eq!(after.kerning, original.kerning, "the pairs, their order and spelling, in place");
    for g in original.glyphs.iter() {
        assert_eq!(after.glyph(&g.name).map(drawn), Some(drawn(g)), "glyph {}", g.name);
    }

    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "the import is one undo step");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_key_that_cannot_be_read_is_exported_as_get_metrics_shows_it() {
    let mut s = session();
    // As a UFO can hold it: no command stores a key it could not read.
    s.edit("key", |f| {
        f.glyph_mut("n")?.layers[0].info.metrics_keys.left = Some("==+".into());
        Ok(())
    })
    .unwrap();
    let shown = run(&mut s, "spacing.getMetrics", json!({"glyph": "n", "layer": "m01"}))["keys"]["left"]["key"].clone();
    assert_eq!(shown, json!("==+"));
    let text = run(&mut s, "file.exportMetrics", json!({"format": "metrics", "links": true}))["text"].as_str().unwrap().to_string();
    let line = text.lines().find(|l| l.starts_with("metrics\tn\t")).unwrap();
    assert!(line.contains("\t==+\t"), "{line}");
}

#[test]
fn afm_export_expands_groups_and_imports_back_as_glyph_pairs() {
    let original = font();
    let mut s = session();
    let text = run(&mut s, "file.exportMetrics", json!({"format": "afm"}))["text"].as_str().unwrap().to_string();
    assert!(text.starts_with("StartFontMetrics 4.1\nFontName MetricsTest-Regular\n"), "{text}");
    assert!(text.contains("\nC 65 ; WX 600 ; N A ; B 10 0 590 700 ;\n"), "{text}");
    assert!(text.contains("\nC -1 ; WX 600 ; N Aacute ; B 10 0 590 700 ;\n"), "{text}");
    assert!(text.contains("\nC 32 ; WX 250 ; N space ; B 0 0 0 0 ;\n"), "{text}");
    for kpx in ["KPX T o -20", "KPX T oacute -60", "KPX Tcaron o -60", "KPX Tcaron oacute -60", "KPX A V -80", "KPX Aacute V -50"] {
        assert!(text.contains(&format!("\n{kpx}\n")), "{kpx}: {text}");
    }
    assert!(!text.contains('@'), "AFM has no groups");

    s.add_document(disturbed(&original), None).unwrap();
    let r = run(&mut s, "file.importMetrics", json!({"text": text, "importMetrics": true}));
    assert_eq!(r["source"], "afm");
    assert_eq!(r["groups"]["glyphs"], 0, "AFM holds no groups");
    let after = s.font().unwrap();
    assert_eq!(expanded(after, "m01"), expanded(&original, "m01"));
    for g in original.glyphs.iter() {
        let a = after.glyph(&g.name).unwrap();
        assert_eq!(a.layers[0].width, g.layers[0].width, "{}", g.name);
        assert_eq!(a.layers[0].shapes, g.layers[0].shapes, "{}", g.name);
    }
    assert_eq!(after.glyph("H").unwrap().info.metrics_keys.left.as_deref(), Some("=n"), "AFM leaves the keys alone");
}

/// An AFM without a kerning section says nothing about kerning; one with an empty section says there
/// is none.
#[test]
fn an_afm_of_metrics_alone_leaves_the_kerning() {
    let metrics = "StartFontMetrics 4.1\nStartCharMetrics 1\nC 65 ; WX 610 ; N A ;\nEndCharMetrics\n";
    let mut s = session();
    let before = expanded(s.font().unwrap(), "m01");
    let r = run(&mut s, "file.importMetrics", json!({"text": format!("{metrics}EndFontMetrics\n"), "importMetrics": true}));
    assert_eq!(r["kerning"]["directions"], json!([]), "{r}");
    assert_eq!(expanded(s.font().unwrap(), "m01"), before);
    let empty = format!("{metrics}StartKernData\nStartKernPairs 0\nEndKernPairs\nEndKernData\nEndFontMetrics\n");
    run(&mut s, "file.importMetrics", json!({"text": empty}));
    assert_ne!(expanded(s.font().unwrap(), "m01"), before);
}

#[test]
fn afm_export_then_import_leaves_an_italic_master_unchanged() {
    let mut original = font();
    original.set_metric_pos("m01", glyphcraft_engine::model::metric::ITALIC_ANGLE, 12.0).unwrap();
    let mut s = Session::new();
    s.add_document(original.clone(), None).unwrap();
    let text = run(&mut s, "file.exportMetrics", json!({"format": "afm"}))["text"].as_str().unwrap().to_string();
    assert!(text.contains("\nC 65 ; WX 600 ; N A ; B 10 0 590 700 ;\n"), "the upright box: {text}");
    let r = run(&mut s, "file.importMetrics", json!({"text": text, "importKerning": false, "importMetrics": true}));
    assert_eq!(r["metrics"]["skipped"], json!([]), "{r}");
    let after = s.font().unwrap();
    for g in original.glyphs.iter() {
        assert_eq!(after.glyph(&g.name).map(drawn), Some(drawn(g)), "glyph {}", g.name);
    }
}

#[test]
fn a_composite_of_a_composite_takes_its_metrics_after_the_composite_it_shows() {
    let mut f = Font::new("Nested");
    for name in ["Ecircumflexacute", "Ecircumflex"] {
        f.add_glyph(name, vec![], 600.0).unwrap();
    }
    let mut e = f.glyph_mut("E").unwrap();
    e.layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 550.0, 700.0))];
    e.layers[0].width = 600.0;
    drop(e);
    // Alignment off: an aligned composite takes its metrics from its components, and this test
    // is about the order in which the composites are spaced.
    let unaligned = |base: &str| {
        let mut c = Component::new(base, 0.0, 0.0);
        c.info = ComponentInfoBox::new(ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
        vec![Shape::Component(c)]
    };
    f.glyph_mut("Ecircumflex").unwrap().layers[0].shapes = unaligned("E");
    f.glyph_mut("Ecircumflexacute").unwrap().layers[0].shapes = unaligned("Ecircumflex");
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    // The nested composite's line comes first, in the file as in the glyph order.
    let text = "metrics\tEcircumflexacute\t110\t50\t660\t\t\t\nmetrics\tEcircumflex\t90\t50\t640\t\t\t\nmetrics\tE\t70\t30\t600\t\t\t\n";
    run(&mut s, "file.importMetrics", json!({"text": text, "importKerning": false, "importKerningGroups": false, "importMetrics": "lsbAndWidth"}));
    let f = s.font().unwrap();
    let lsbs: Vec<f64> = ["E", "Ecircumflex", "Ecircumflexacute"].iter().map(|g| metric(f, g, "m01", Field::Left)).collect();
    assert_eq!(lsbs, [70.0, 90.0, 110.0]);
}

#[test]
fn each_import_mode_takes_the_metrics_it_names() {
    let line = "metrics\tn\t30\t70\t700\t\t\t\n";
    for (mode, lsb, rsb, width) in [
        (json!("lsbAndWidth"), 30.0, 170.0, 700.0),
        (json!(true), 30.0, 170.0, 700.0),
        (json!("rsbAndWidth"), 130.0, 70.0, 700.0),
        (json!("bothSidebearings"), 30.0, 70.0, 600.0),
        (json!("widthCentered"), 100.0, 100.0, 700.0),
    ] {
        let mut s = session();
        let r = run(&mut s, "file.importMetrics", json!({"text": line, "importKerning": false, "importKerningGroups": false, "importMetrics": mode}));
        assert_eq!(r["metrics"]["glyphs"], 1, "{mode}");
        assert!(r.get("kerning").is_none() && r.get("groups").is_none(), "{r}");
        let f = s.font().unwrap();
        let got = (metric(f, "n", "m01", Field::Left), metric(f, "n", "m01", Field::Right), f.glyph("n").unwrap().layers[0].width);
        assert_eq!(got, (lsb, rsb, width), "{mode}");
        assert_eq!(metric(f, "n", "m02", Field::Left), 50.0, "{mode}: the other master stays");
        assert_eq!(f.glyph("n").unwrap().layers[0].info.metrics_keys.right, None, "{mode}: an empty key field removes the key");
        assert!(f.kerning == font().kerning, "{mode}");
    }
    // AFM gives the left sidebearing from the bounding box and keeps the keys.
    let mut s = session();
    let text = "StartFontMetrics 2.0\nC 110 ; WX 700 ; N n ; B 30 0 530 700 ;\nC -1 ; WX 9 ; N missing ; B 0 0 0 0 ;\n";
    let r = run(&mut s, "file.importMetrics", json!({"text": text, "master": "m02", "importKerning": false, "importMetrics": "bothSidebearings"}));
    assert_eq!(r["metrics"]["unknownGlyphs"], json!(["missing"]));
    let f = s.font().unwrap();
    assert_eq!((metric(f, "n", "m02", Field::Left), metric(f, "n", "m02", Field::Right)), (30.0, 170.0));
    assert_eq!(f.glyph("n").unwrap().layers[0].info.metrics_keys.right.as_deref(), Some("=H"));

    // A text of metrics alone leaves the kerning; one that names a direction without pairs empties it.
    let mut s = session();
    let r = run(&mut s, "file.importMetrics", json!({"text": line, "importMetrics": true}));
    assert_eq!((r["metrics"]["glyphs"].clone(), r["kerning"]["directions"].clone()), (json!(1), json!([])));
    assert!(s.font().unwrap().kerning == font().kerning, "the pairs stay");
    let r = run(&mut s, "file.importMetrics", json!({"text": format!("direction\tltr\n{line}")}));
    assert_eq!(r["kerning"]["directions"], json!(["ltr"]));
    assert!(s.font().unwrap().kerning.ltr.0.iter().all(|m| m.master != "m01"), "no pair of m01 is left");

    // A file of pairs alone replaces the pairs and leaves the groups.
    let mut s = session();
    let r = run(&mut s, "file.importMetrics", json!({"text": "T\tV\t-5\n"}));
    assert_eq!((r["groups"]["glyphs"].clone(), r["kerning"]["pairs"].clone()), (json!(0), json!(1)));
    assert_eq!(s.font().unwrap().glyph("T").unwrap().kern_groups.right.as_deref(), Some("T"));
}

#[test]
fn selected_glyphs_limit_metrics_and_groups_and_an_empty_selection_means_all() {
    let original = font();
    let text = run(&mut session(), "file.exportMetrics", json!({"format": "metrics", "links": true}))["text"].as_str().unwrap().to_string();
    let mut s = Session::new();
    s.add_document(disturbed(&original), None).unwrap();
    let r = run(&mut s, "file.importMetrics", json!({"text": text, "importKerning": false, "importMetrics": "lsbAndWidth", "glyphs": ["o"]}));
    assert_eq!((r["metrics"]["glyphs"].clone(), r["groups"]["glyphs"].clone()), (json!(1), json!(1)));
    let f = s.font().unwrap();
    assert_eq!(f.glyph("o").map(drawn), original.glyph("o").map(drawn));
    assert_eq!(f.glyph("n").unwrap().layers[0].width, 640.0, "n is not selected");
    assert_eq!(f.glyph("T").unwrap().kern_groups.right, None, "T is not selected");

    run(&mut s, "file.importMetrics", json!({"text": text, "importKerning": false, "importMetrics": "lsbAndWidth", "glyphs": []}));
    let f = s.font().unwrap();
    for g in original.glyphs.iter() {
        assert_eq!(f.glyph(&g.name).map(drawn), Some(drawn(g)), "{}", g.name);
    }
}

#[test]
fn fonts_and_open_documents_give_kerning_and_groups_but_a_glyphs_file_no_kerning_values() {
    let mut source = font();
    for i in 0..source.glyphs.len() {
        source.glyphs.get_mut_at(i).unwrap().kern_groups = Default::default();
    }
    source.glyph_mut("H").unwrap().kern_groups.right = Some("H".into());
    let k = &mut Arc::make_mut(&mut source.kerning).ltr;
    k.0.retain(|m| m.master != "m01");
    k.set("m01", "@MMK_L_H", "n", -33.0);
    let mut s = session();
    s.add_document(source.clone(), None).unwrap();
    run(&mut s, "document.activate", json!({"index": 0}));

    let r = run(&mut s, "file.importMetrics", json!({"sourceDocument": 1}));
    assert_eq!(r["source"], "font");
    let f = s.font().unwrap();
    assert_eq!(f.kerning.ltr.0.iter().find(|m| m.master == "m01").unwrap().firsts.len(), 1);
    assert_eq!(f.glyph("H").unwrap().kern_groups.right.as_deref(), Some("H"));
    assert_eq!(f.glyph("T").unwrap().kern_groups.right, None, "the groups are copied, removals included");
    let r = run(&mut s, "file.importMetrics", json!({"sourceDocument": 1, "sourceMaster": "Bold", "importKerningGroups": false}));
    assert_eq!(r["kerning"]["pairs"], 1);
    let pair = run(&mut s, "kerning.getPair", json!({"left": "T", "right": "o"}));
    assert_eq!(pair["value"], -10.0, "Bold's pair is now Regular's: {pair}");
    let r = run(&mut s, "file.importMetrics", json!({"sourceDocument": 1, "importMetrics": "lsbAndWidth"}));
    assert_eq!(r["metrics"]["mode"], "lsbAndWidth", "a font gives metrics too");

    // A .glyphs file: groups only, and kerning values are refused.
    let dir = temp("glyphs");
    let file = dir.join("Source.glyphs");
    run(&mut s, "document.activate", json!({"index": 1}));
    run(&mut s, "file.saveAs", json!({"path": file}));
    run(&mut s, "document.activate", json!({"index": 0}));
    let mut fresh = Session::new();
    fresh.add_document(font(), None).unwrap();
    let r = run(&mut fresh, "file.importMetrics", json!({"file": file}));
    assert!(r.get("kerning").is_none(), "{r}");
    assert_eq!(fresh.font().unwrap().glyph("H").unwrap().kern_groups.right.as_deref(), Some("H"));
    assert_eq!(fresh.font().unwrap().kerning, font().kerning);
    let e = refused(&mut fresh, "file.importMetrics", json!({"file": file, "importKerning": true}));
    assert!(e.contains(".glyphs file"), "{e}");
    let mut glyphs = source;
    glyphs.source.format = SourceFormat::Glyphs;
    fresh.add_document(glyphs, None).unwrap();
    run(&mut fresh, "document.activate", json!({"index": 0}));
    refused(&mut fresh, "file.importMetrics", json!({"sourceDocument": 1, "importKerning": true}));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oversized_files_and_linked_masters_are_refused() {
    let mut s = session();
    let huge = "a\tb\t1\n".repeat(glyphcraft_spacing::kerning_text::MAX_TEXT_BYTES / 6 + 1);
    assert!(refused(&mut s, "file.importMetrics", json!({"text": huge})).contains("bytes long"));
    assert!(refused(&mut s, "file.importMetrics", json!({"text": "x".repeat(5000)})).contains("line 1"));
    let many = format!("StartFontMetrics 2.0\n{}", "KPX a b 1\n".repeat(glyphcraft_spacing::afm::MAX_PAIRS + 1));
    assert!(refused(&mut s, "file.importMetrics", json!({"text": many})).contains("pairs"));
    let long_line = format!("StartFontMetrics 2.0\nC 1 ; WX 1 ; N {} ;\n", "a".repeat(5000));
    assert!(refused(&mut s, "file.importMetrics", json!({"text": long_line})).contains("line 2"));
    let huge_width = json!({"text": "StartFontMetrics\nC 1 ; WX 1e999 ; N a ;"});
    assert!(refused(&mut s, "file.importMetrics", huge_width).contains("too large"));

    // A master that takes its metrics from another is refused.
    let mut f = font();
    Arc::make_mut(&mut f.masters)[1].params.0.push(Param::new("Link Metrics With First Master", Plist::Bool(true)));
    s.add_document(f, None).unwrap();
    let e = refused(&mut s, "file.importMetrics", json!({"text": "A\tV\t-50", "master": "m02"}));
    assert!(e.contains("m01"), "{e}");
    let linked =
        run(&mut s, "file.exportMetrics", json!({"format": "metrics", "links": true, "master": "m02"}))["text"].as_str().unwrap().to_string();
    assert!(linked.contains("master\tBold\n") && linked.contains("\nA\tV\t-80.5\n"), "a linked master exports what it shows: {linked}");
}

#[test]
fn a_kerning_text_of_many_unknown_glyphs_and_groups_lists_a_thousand_and_undoes_in_one_step() {
    let mut s = session();
    let before = s.font().unwrap().clone();
    let mut text = String::new();
    for i in 0..30_000 {
        text.push_str(&format!("nope{i}\tnada{i}\t-10\n@G{i}\t@H{i}\t5\n"));
    }
    let r = run(&mut s, "file.importMetrics", json!({"text": text, "importKerningGroups": false}));
    assert_eq!(r["kerning"]["unknownGlyphs"].as_array().unwrap().len(), 1000, "the list is cut, not the import");
    assert_eq!(r["kerning"]["unknownGroups"].as_array().unwrap().len(), 1000);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), before);
}

#[test]
fn an_afm_in_latin_1_is_read() {
    let dir = temp("latin1");
    let path = dir.join("old.afm");
    std::fs::write(&path, b"StartFontMetrics 2.0\nNotice Copyright \xA9 1990\nC 110 ; WX 700 ; N n ; B 30 0 530 700 ;\nKPX n o -12\n").unwrap();
    let mut s = session();
    let r = run(&mut s, "file.importMetrics", json!({"file": path, "importMetrics": true}));
    assert_eq!((r["source"].clone(), r["metrics"]["glyphs"].clone(), r["kerning"]["pairs"].clone()), (json!("afm"), json!(1), json!(1)));
    assert_eq!(metric(s.font().unwrap(), "n", "m01", Field::Left), 30.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_that_are_not_metrics_are_refused_and_change_nothing() {
    let dir = temp("not-metrics");
    let mut s = session();
    let cases: [(&str, Vec<u8>); 3] = [
        ("binary.bin", vec![0xFF; 4096]),
        ("nul.txt", vec![0; 4096]),
        ("cut.afm", b"StartFontMetrics 4.1\nFontName X\nStartCharMetrics 3\nC 65 ; WX 600 ; N".to_vec()),
    ];
    for (name, bytes) in cases {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let e = refused(&mut s, "file.importMetrics", json!({"file": path}));
        assert!(!e.is_empty(), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- every direction and the vertical metrics ----------

/// [`font`] with pairs in three directions, groups on four sides (`flat` is a bottom group of A
/// and Aacute and a top group of V) and, on m01, a key in each of the seven fields: o left, n
/// right, V width, H top (glyph-wide) and bottom (local), T vertical width and vertical origin.
/// o stores a vertical width and origin, n an origin, V a width.
fn vertical_font() -> Font {
    let mut f = font();
    for (glyph, top, bottom) in [("A", None, Some("flat")), ("Aacute", None, Some("flat")), ("T", Some("bar"), None), ("V", Some("flat"), None)] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.top = top.map(str::to_string);
        g.kern_groups.bottom = bottom.map(str::to_string);
    }
    let k = Arc::make_mut(&mut f.kerning);
    k.rtl.set("m01", "@MMK_R_o", "@MMK_L_T", 14.0);
    k.rtl.set("m01", "A", "V", 21.0);
    k.vertical.set("m01", "@MMK_T_flat", "@MMK_B_bar", -30.5);
    k.vertical.set("m01", "@MMK_T_flat", "@MMK_B_flat", 9.0);
    k.vertical.set("m01", "A", "V", 33.0);
    {
        let mut o = f.glyph_mut("o").unwrap();
        o.layers[0].info.vert_width = Some(900.0);
        o.layers[0].info.vert_origin = Some(-35.5);
        o.layers[1].info.vert_width = Some(1234.0);
    }
    f.glyph_mut("n").unwrap().layers[0].info.vert_origin = Some(20.0);
    {
        let mut v = f.glyph_mut("V").unwrap();
        v.info.metrics_keys.width = Some("=T".into());
        v.layers[0].info.vert_width = Some(1000.0);
    }
    {
        let mut h = f.glyph_mut("H").unwrap();
        h.info.metrics_keys.top = Some("=n".into());
        h.layers[0].info.metrics_keys.bottom = Some("=T".into());
    }
    {
        let mut t = f.glyph_mut("T").unwrap();
        t.info.metrics_keys.vert_width = Some("=H".into());
        t.info.metrics_keys.vert_origin = Some("=n".into());
    }
    f
}

/// [`disturbed`] in the other directions and the vertical metrics too.
fn vertical_disturbed(font: &Font) -> Font {
    let mut f = disturbed(font);
    let k = Arc::make_mut(&mut f.kerning);
    for table in [&mut k.rtl, &mut k.vertical] {
        table.0.iter_mut().for_each(|m| m.firsts.clear());
        table.set("m01", "V", "A", 1.0);
    }
    {
        let mut o = f.glyph_mut("o").unwrap();
        o.layers[0].info.vert_width = None;
        o.layers[0].info.vert_origin = None;
    }
    {
        let mut n = f.glyph_mut("n").unwrap();
        n.layers[0].info.vert_origin = Some(99.0);
        n.layers[0].info.vert_width = Some(500.0);
        n.layers[0].info.metrics_keys.top = Some("=H".into());
    }
    f.glyph_mut("V").unwrap().info.metrics_keys.width = None;
    f.glyph_mut("V").unwrap().layers[0].info.vert_width = Some(1.0);
    {
        let mut h = f.glyph_mut("H").unwrap();
        h.info.metrics_keys.top = None;
        h.layers[0].info.metrics_keys.bottom = Some("=n".into());
        h.layers[0].info.vert_origin = Some(7.0);
    }
    f.glyph_mut("T").unwrap().info.metrics_keys.vert_width = None;
    f.glyph_mut("T").unwrap().info.metrics_keys.vert_origin = None;
    f
}

fn session_of(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn export(s: &mut Session, p: Value) -> (Value, String) {
    let out = run(s, "file.exportMetrics", p);
    let text = out["text"].as_str().unwrap().to_string();
    (out, text)
}

#[test]
fn a_master_in_every_direction_with_its_vertical_metrics_is_restored_exactly_as_one_undo_step() {
    let original = vertical_font();
    let (out, text) = export(&mut session_of(original.clone()), json!({"format": "metrics", "links": true, "direction": "all"}));
    assert_eq!((&out["direction"], &out["directions"]), (&json!("all"), &json!(["ltr", "rtl", "vertical"])));
    assert_eq!((&out["pairs"], &out["verticalGlyphs"]), (&json!(9), &json!(5)), "{text}");
    assert!(text.starts_with("kerning-text\t2\nmaster\tRegular\ngroup\t"), "{text}");
    for line in ["group\tbottom\tflat\tA\tAacute", "group\ttop\tflat\tV", "direction\tvertical\n@flat\t@bar\t-30.5\n@flat\t@flat\t9\nA\tV\t33"] {
        assert!(text.contains(&format!("\n{line}\n")), "{line}: {text}");
    }
    let vmetrics = |glyph: &str| -> Vec<String> {
        text.lines().find_map(|l| l.strip_prefix(&format!("vmetrics\t{glyph}\t"))).unwrap().split('\t').map(str::to_string).collect()
    };
    assert_eq!(vmetrics("o")[2..], ["900", "-35.5", "", "", "", ""]);
    assert_eq!(vmetrics("H")[2..], ["", "", "=n", "==T", "", ""], "nothing of its own, and the keys as the fields show them");
    assert_eq!(vmetrics("T")[2..], ["", "", "", "", "=H", "=n"]);

    let mut s = session_of(vertical_disturbed(&original));
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "file.importMetrics", json!({"text": text, "importMetrics": "lsbAndWidth"}));
    assert_eq!((&r["kerning"]["directions"], &r["kerning"]["pairs"]), (&json!(["ltr", "rtl", "vertical"]), &json!(9)));
    assert_eq!((&r["metrics"]["verticalGlyphs"], &r["metrics"]["skipped"], &r["metrics"]["badKeys"]), (&json!(5), &json!([]), &json!([])));
    let after = s.font().unwrap();
    assert_eq!(after.kerning, original.kerning);
    for g in original.glyphs.iter() {
        assert_eq!(after.glyph(&g.name).map(drawn), Some(drawn(g)), "glyph {}", g.name);
    }
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "the import is one undo step");
}

#[test]
fn a_file_of_one_horizontal_direction_stays_version_1_and_unchanged() {
    let (_, plain) = export(&mut session(), json!({"format": "metrics", "links": true}));
    let (_, all) = export(&mut session(), json!({"format": "metrics", "links": true, "direction": "all"}));
    assert_eq!(all, plain, "nothing in the other directions: the same file");
    // Vertical data does not enter a horizontal export, but a vertical one.
    let mut s = session_of(vertical_font());
    for direction in ["ltr", "rtl"] {
        let (out, text) = export(&mut s, json!({"format": "metrics", "links": true, "direction": direction}));
        assert!(text.starts_with(&format!("kerning-text\t1\nmaster\tRegular\ndirection\t{direction}\n")) && !text.contains("vmetrics"), "{text}");
        assert!(out.get("verticalGlyphs").is_none());
    }
    let (out, text) = export(&mut s, json!({"format": "metrics", "links": true, "direction": "vertical"}));
    assert!(text.starts_with("kerning-text\t2\n") && text.contains("\nvmetrics\to\t"), "{text}");
    assert_eq!((&out["directions"], &out["pairs"]), (&json!(["vertical"]), &json!(3)));

    // A linked master writes what it shows.
    let mut f = vertical_font();
    let (_, regular) = export(&mut s, json!({"format": "metrics", "links": true, "direction": "all"}));
    Arc::make_mut(&mut f.masters)[1].params.0.push(Param::new("Link Metrics With First Master", Plist::Bool(true)));
    let (_, linked) = export(&mut session_of(f), json!({"format": "metrics", "links": true, "direction": "all", "master": "m02"}));
    assert_eq!(linked, regular.replace("master\tRegular\n", "master\tBold\n"));
}

#[test]
fn each_section_of_a_text_replaces_its_own_direction_and_no_other() {
    let value = |s: &mut Session, direction: &str, left: &str, right: &str| {
        run(s, "kerning.getPair", json!({"left": left, "right": right, "direction": direction}))["value"].clone()
    };
    let mut s = session_of(vertical_font());
    let text = "kerning-text\t2\ndirection\trtl\nA\tV\t5\ndirection\tvertical\nA\tV\t6\ndirection\trtl\nT\tV\t7\n";
    let r = run(&mut s, "file.importMetrics", json!({"text": text}));
    assert_eq!((&r["kerning"]["directions"], &r["kerning"]["pairs"]), (&json!(["rtl", "vertical"]), &json!(3)));
    assert_eq!((value(&mut s, "rtl", "A", "V"), value(&mut s, "rtl", "T", "V")), (json!(5.0), json!(7.0)), "both sections");
    assert_eq!(value(&mut s, "vertical", "A", "V"), json!(6.0));
    assert_eq!(s.font().unwrap().kerning.ltr, vertical_font().kerning.ltr, "no left-to-right section");
    // A text that names no direction and holds no pairs leaves the kerning.
    let mut s = session_of(vertical_font());
    let r = run(&mut s, "file.importMetrics", json!({"text": "metrics\tn\t30\t70\t700\t\t\t\n", "importMetrics": true}));
    assert_eq!(r["kerning"]["directions"], json!([]));
    assert_eq!(s.font().unwrap().kerning, vertical_font().kerning);
}

/// Imports the metrics of one version 2 text into master m01 of `s`; gives the `metrics` report.
fn import_vertical(s: &mut Session, lines: &str, glyphs: Value) -> Value {
    let text = format!("kerning-text\t2\n{lines}");
    run(s, "file.importMetrics", json!({"text": text, "importKerning": false, "importKerningGroups": false, "importMetrics": true, "glyphs": glyphs}))
        ["metrics"]
        .clone()
}

#[test]
fn a_vertical_line_without_a_width_or_an_origin_takes_its_sidebearings() {
    let mut s = session();
    import_vertical(&mut s, "vmetrics\tn\t30\t40\t\t\t\t\t\t\n", json!([]));
    let f = s.font().unwrap();
    assert_eq!((metric(f, "n", "m01", Field::Top), metric(f, "n", "m01", Field::Bottom)), (30.0, 40.0));
    assert_eq!(f.glyph("n").unwrap().layers[1], font().glyph("n").unwrap().layers[1], "the other master stays");
    // The width given wins over BSB, the origin given over TSB; the last line of a glyph counts.
    let lines = "vmetrics\tn\t1\t2\t3\t4\t\t\t\t\nvmetrics\tn\t55\t1\t950\t\t\t\t\t\nvmetrics\to\t1\t60\t\t12.5\t\t\t\t\n";
    let r = import_vertical(&mut s, lines, json!([]));
    assert_eq!(r["verticalGlyphs"], 2);
    let f = s.font().unwrap();
    assert_eq!((metric(f, "n", "m01", Field::Top), metric(f, "n", "m01", Field::VertWidth)), (55.0, 950.0));
    assert_eq!((metric(f, "o", "m01", Field::VertOrigin), metric(f, "o", "m01", Field::Bottom)), (12.5, 60.0));
    // An empty glyph has no sidebearings; a line of empty fields removes what the layer stores.
    import_vertical(&mut s, "vmetrics\tspace\t5\t5\t1200\t\t\t\t\t\nvmetrics\tn\t\t\t\t\t\t\t\t\n", json!([]));
    let info = |s: &Session, glyph: &str| {
        let l = &s.font().unwrap().glyph(glyph).unwrap().layers[0].info;
        (l.vert_width, l.vert_origin)
    };
    assert_eq!((info(&s, "space"), info(&s, "n")), ((Some(1200.0), None), (None, None)));
    // Only the glyphs asked for.
    import_vertical(&mut s, "vmetrics\tn\t\t\t700\t\t\t\t\t\nvmetrics\to\t\t\t700\t\t\t\t\t\n", json!(["o"]));
    assert_eq!((info(&s, "o"), info(&s, "n")), ((Some(700.0), None), (None, None)));
}

#[test]
fn vertical_lines_that_do_not_fit_are_reported_or_refused() {
    let mut s = session();
    let lines = "vmetrics\tn\t\t-20000\t\t\t\t\t\t\nvmetrics\tmissing\t\t\t1\t\t\t\t\t\nvmetrics\to\t\t\t800\t\t=\t\t=n\t\n";
    let r = import_vertical(&mut s, lines, json!([]));
    assert_eq!((r["skipped"][0]["glyph"].as_str(), &r["unknownGlyphs"]), (Some("n"), &json!(["missing"])));
    assert!(r["skipped"][0]["reason"].as_str().unwrap().contains("vertical width would be"), "{r}");
    assert_eq!((&r["badKeys"][0]["glyph"], &r["badKeys"][0]["field"]), (&json!("o"), &json!("top")), "{r}");
    let f = s.font().unwrap();
    assert_eq!(f.glyph("n").unwrap(), font().glyph("n").unwrap(), "a skipped glyph stays as it was");
    assert_eq!(f.glyph("o").unwrap().info.metrics_keys.vert_width.as_deref(), Some("=n"));
    // A line that cannot be read stops the import and names itself; a locked glyph is skipped.
    let text = "kerning-text\t2\nvmetrics\to\t\t\t800\t\t\t\t\t\nvmetrics\tn\t\t\t1e999\t\t\t\t\t\n";
    let e = refused(&mut s, "file.importMetrics", json!({"text": text, "importMetrics": true}));
    assert!(e.contains("line 3") && e.contains("too large"), "{e}");
    let mut locked = font();
    locked.glyph_mut("o").unwrap().info.locked = true;
    let mut s = session_of(locked);
    let text = "kerning-text\t2\nvmetrics\to\t\t\t800\t\t\t\t\t\nvmetrics\tn\t\t\t700\t\t\t\t\t\n";
    let r = run(&mut s, "file.importMetrics", json!({"text": text, "importMetrics": true}));
    assert_eq!(r["metrics"]["skipped"], json!([{"glyph": "o", "reason": "the glyph is locked"}]), "{r}");
    let stored = |s: &Session, glyph: &str| s.font().unwrap().glyph(glyph).unwrap().layers[0].info.vert_width;
    assert_eq!((stored(&s, "o"), stored(&s, "n")), (None, Some(700.0)));
    run(&mut s, "edit.undo", json!({}));
    // Without Import Metrics the vertical lines are left alone.
    run(&mut s, "file.importMetrics", json!({"text": text}));
    assert_eq!(s.font().unwrap().glyph("o").unwrap().layers[0].info.vert_width, None);
}

// ---------- the § 5 AFM measure ----------

fn python() -> PathBuf {
    if let Some(p) = std::env::var_os("FONTMAKE_PYTHON") {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let uv = home.join(".local/share/uv/tools/fontmake/bin/python");
    if uv.exists() { uv } else { PathBuf::from("python3") }
}

/// Reads `afm` with fontTools' afmLib, prints its widths and pairs as JSON and writes the file
/// again with afmLib to `out`. afmLib's name pattern lacks `-`, which PostScript glyph names may
/// hold (Inter has `Che-cy`), so the script widens it to take `-` too.
const AFMLIB_SCRIPT: &str = r#"
import json, re, sys
from fontTools import afmLib
for name in ("charRE", "kernRE", "compositeRE", "componentRE"):
    rx = getattr(afmLib, name)
    setattr(afmLib, name, re.compile(rx.pattern.replace("[.A-Za-z0-9_]", "[-.A-Za-z0-9_]")))
f = afmLib.AFM(sys.argv[1])
widths = {name: f[name][1] for name in f.chars()}
pairs = [[l, r, f[(l, r)]] for (l, r) in f.kernpairs()]
f.write(sys.argv[2])
print(json.dumps({"widths": widths, "pairs": pairs}))
"#;

type Pairs = std::collections::BTreeMap<(String, String), f64>;

fn afmlib(afm_path: &FsPath, out: &FsPath, dir: &FsPath) -> (std::collections::BTreeMap<String, f64>, Pairs) {
    let script = dir.join("afmlib_check.py");
    std::fs::write(&script, AFMLIB_SCRIPT).unwrap();
    let output =
        std::process::Command::new(python()).arg("-I").arg(&script).arg(afm_path).arg(out).output().expect("the fontmake tool's Python runs");
    assert!(output.status.success(), "afmLib failed: {}", String::from_utf8_lossy(&output.stderr));
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    let widths = v["widths"].as_object().unwrap().iter().map(|(k, w)| (k.clone(), w.as_f64().unwrap())).collect();
    let pairs = v["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| ((p[0].as_str().unwrap().to_string(), p[1].as_str().unwrap().to_string()), p[2].as_f64().unwrap()))
        .collect();
    (widths, pairs)
}

/// `docs/plans/M5.md` § 5, AFM: an AFM exported from Inter Roman's Regular master reads back
/// with afmLib with GlyphCraft's widths and every expanded pair; the AFM afmLib writes from it
/// imports into the master with the same values.
/// `cargo test --release -p glyphcraft-engine --test engine metrics_io:: -- --ignored --nocapture`
#[test]
#[ignore = "needs corpus/ (cargo xtask corpus --fetch) and fontTools (the fontmake tool's Python)"]
fn afm_from_inter_regular_reads_back_with_afmlib_both_ways() {
    let path = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/inter/src/Inter-Roman.glyphspackage");
    let (font, _) = glyphcraft_engine::io::open(&path, None).unwrap();
    let master = font.masters.iter().find(|m| m.name == "Regular").expect("a Regular master").id.clone();
    let dir = temp("inter");
    let ours = dir.join("Inter-Regular.afm");
    let back = dir.join("Inter-Regular-afmlib.afm");
    let mut s = Session::new();
    s.add_document(font.clone(), None).unwrap();
    let out = run(&mut s, "file.exportMetrics", json!({"master": master, "format": "afm", "path": ours}));
    eprintln!("exported {} glyphs and {} pairs, {} bytes", out["glyphs"], out["pairs"], out["bytes"]);

    let widths: std::collections::BTreeMap<String, f64> =
        font.glyphs.iter().filter_map(|g| g.layer(&master).map(|l| (g.name.clone(), glyphcraft_spacing::round_half_up(l.width)))).collect();
    let pairs: Pairs = expanded(&font, &master).into_iter().map(|(l, r, v)| ((l, r), v)).collect();
    let (lib_widths, lib_pairs) = afmlib(&ours, &back, &dir);
    assert_eq!(lib_widths.len(), widths.len(), "afmLib reads every glyph");
    let width_diffs: Vec<_> = widths.iter().filter(|(n, w)| lib_widths.get(*n) != Some(w)).take(20).collect();
    assert!(width_diffs.is_empty(), "widths afmLib reads differently: {width_diffs:?}");
    assert_eq!(lib_pairs.len(), pairs.len(), "afmLib reads every expanded pair");
    let pair_diffs: Vec<_> = pairs.iter().filter(|(k, v)| lib_pairs.get(*k) != Some(v)).take(20).collect();
    assert!(pair_diffs.is_empty(), "pairs afmLib reads differently: {pair_diffs:?}");

    // The other way: afmLib's file imports into the master, its kerning emptied first.
    let mut emptied = font.clone();
    Arc::make_mut(&mut emptied.kerning).ltr.0.retain(|m| m.master != master);
    let mut s = Session::new();
    s.add_document(emptied, None).unwrap();
    let r = run(&mut s, "file.importMetrics", json!({"file": back, "master": master, "importKerningGroups": false, "importMetrics": "lsbAndWidth"}));
    eprintln!("imported {} pairs and the metrics of {} glyphs", r["kerning"]["pairs"], r["metrics"]["glyphs"]);
    let after = s.font().unwrap();
    let imported: Pairs = expanded(after, &master).into_iter().map(|(l, r, v)| ((l, r), v)).collect();
    assert_eq!(imported, lib_pairs, "the pairs afmLib wrote");
    for (name, w) in &lib_widths {
        assert_eq!(after.glyph(name).and_then(|g| g.layer(&master)).map(|l| l.width), Some(*w), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_without_links_removes_only_those_its_values_break_and_names_them() {
    let mut s = Session::with_document();
    let bar = json!([{"x": 50.3, "y": 0}, {"x": 450.7, "y": 0}, {"x": 450.7, "y": 700}, {"x": 50.3, "y": 700}]);
    for name in ["H", "A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": name, "nodes": bar}));
    }
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["H", "A", "B"], "value": 520}));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A", "B"], "value": "=H"}));
    let left = |s: &Session, name: &str| s.font().unwrap().glyph(name).unwrap().info.metrics_keys.left.clone();
    assert!(left(&s, "A").is_some());
    let text = run(&mut s, "file.exportMetrics", json!({"format": "metrics"}))["text"].as_str().unwrap().to_string();
    assert!(!text.contains("=H"), "{text}");
    let import =
        |s: &mut Session, text: &str| run(s, "file.importMetrics", json!({"text": text, "importMetrics": true}))["metrics"]["unlinked"].clone();
    assert_eq!(import(&mut s, &text), json!([]));
    assert!(left(&s, "A").is_some() && left(&s, "B").is_some());
    let changed: Vec<String> =
        text.lines().map(|l| if l.starts_with("metrics\tA\t") { "metrics\tA\t10\t\t520\t\t\t".to_string() } else { l.to_string() }).collect();
    assert_eq!(import(&mut s, &(changed.join("\n") + "\n")), json!(["A"]));
    assert!(left(&s, "A").is_none() && left(&s, "B").is_some());
}
