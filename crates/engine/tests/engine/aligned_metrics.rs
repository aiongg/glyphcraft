//! Metrics of composites under automatic alignment (M6.15): the setters take only offset keys on
//! an aligned glyph, offsets survive Update Metrics and base edits, the nudges leave aligned
//! glyphs alone, Import Metrics switches alignment off or keeps it (Keep Aligned Components), and
//! opening an imported file leaves its composites where it puts them.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Glyph, Layer, Path, Shape};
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
    let dir = std::env::temp_dir().join(format!("glyphcraft-aligned-metrics-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `A` (outline 20–580, width 600, `top` at (300, 700)), a wide `acutecomb` (outline −400 to 400,
/// `_top` at (0, 500)) and `Aacute` built from both. With `aligned`, `Aacute` is stored as
/// alignment places it (width 600, the acute at (300, 200), so the mark reaches 100 units past
/// each side); without, it is stale (width 1, the acute at the origin).
fn font_with(f: &mut Font, aligned: bool) {
    {
        let mut a = f.glyph_mut("A").unwrap();
        let l = &mut a.layers[0];
        l.shapes = vec![Shape::Path(Path::rect(20.0, 0.0, 580.0, 700.0))];
        l.width = 600.0;
        l.anchors.push(Anchor::new("top", 300.0, 700.0));
    }
    let master = f.masters[0].id.clone();
    let mut acute = Glyph::new("acutecomb");
    let mut l = Layer::new(&master, 0.0);
    l.shapes.push(Shape::Path(Path::rect(-400.0, 720.0, 400.0, 800.0)));
    l.anchors.push(Anchor::new("_top", 0.0, 500.0));
    acute.layers.push(l);
    f.glyphs.push(acute);
    let mut aacute = Glyph::new("Aacute");
    let (width, at) = if aligned { (600.0, (300.0, 200.0)) } else { (1.0, (0.0, 0.0)) };
    let mut l = Layer::new(&master, width);
    l.shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
    l.shapes.push(Shape::Component(Component::new("acutecomb", at.0, at.1)));
    aacute.layers.push(l);
    f.glyphs.push(aacute);
}

fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        font_with(f, true);
        Ok(())
    })
    .unwrap();
    s
}

/// `Aacute`'s width, and the x of its two components.
fn aacute(s: &Session) -> (f64, f64, f64) {
    let l = &s.font().unwrap().glyph("Aacute").unwrap().layers[0];
    let x = |i: usize| match &l.shapes[i] {
        Shape::Component(c) => c.affine().as_coeffs()[4],
        _ => panic!("not a component"),
    };
    (l.width, x(0), x(1))
}

fn alignments(s: &Session) -> Vec<Alignment> {
    let l = &s.font().unwrap().glyph("Aacute").unwrap().layers[0];
    l.shapes
        .iter()
        .map(|sh| match sh {
            Shape::Component(c) => c.info.alignment,
            _ => panic!("not a component"),
        })
        .collect()
}

#[test]
fn spacing_set_on_an_aligned_composite_takes_offsets_only_and_get_derived_metrics_shows_them() {
    let mut s = session();
    let d = run(&mut s, "spacing.getDerivedMetrics", json!({"glyph": "Aacute"}));
    assert_eq!(
        (&d["aligned"], &d["width"], &d["left"], &d["right"], &d["offsets"]),
        (&json!(true), &json!(600.0), &json!(20.0), &json!(20.0), &json!({"left": null, "right": null}))
    );
    let m = run(&mut s, "spacing.getMetrics", json!({"glyph": "Aacute"}));
    assert_eq!((&m["left"], &m["right"]), (&json!(-100.0), &json!(-100.0)), "the outline's sidebearings include the mark");
    assert_eq!(m["derived"], json!(["left", "right", "width"]), "{m}");
    assert_eq!(run(&mut s, "spacing.getMetrics", json!({"glyph": "A"}))["derived"], json!([]));
    let d = run(&mut s, "spacing.getDerivedMetrics", json!({"glyph": "A"}));
    assert_eq!((&d["aligned"], &d["left"]), (&json!(false), &Value::Null), "a glyph with a path is not aligned");

    // Numbers and ordinary keys are refused with a message.
    let e = refused(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["Aacute"], "value": 50}));
    assert!(e.contains("aligned automatically") && e.contains("=+N"), "{e}");
    refused(&mut s, "spacing.setRightSidebearing", json!({"glyphs": ["Aacute"], "value": "=A"}));
    let e = refused(&mut s, "spacing.setWidth", json!({"glyphs": ["Aacute"], "value": "=+10"}));
    assert!(e.contains("width"), "{e}");
    // One aligned glyph among others fails the whole command.
    refused(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A", "Aacute"], "value": 40}));

    // An offset is stored and alignment adds it: the bases move right and the width grows.
    let r = run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["Aacute"], "value": "=+30"}));
    assert_eq!((&r["values"]["Aacute"], &r["key"]), (&json!(50.0), &json!("=+30")));
    assert_eq!(aacute(&s), (630.0, 30.0, 330.0));
    assert_eq!(s.font().unwrap().glyph("Aacute").unwrap().info.metrics_keys.left.as_deref(), Some("=+30"));
    let r = run(&mut s, "spacing.setRightSidebearing", json!({"glyphs": ["Aacute"], "value": "==-5"}));
    assert_eq!(r["values"]["Aacute"], json!(15.0));
    assert_eq!(aacute(&s).0, 625.0);
    assert_eq!(s.font().unwrap().glyph("Aacute").unwrap().layers[0].info.metrics_keys.right.as_deref(), Some("=-5"));
    let d = run(&mut s, "spacing.getDerivedMetrics", json!({"glyph": "Aacute"}));
    assert_eq!(d["offsets"], json!({"left": "=+30", "right": "==-5"}));
    assert_eq!(d["width"], json!(625.0));
    let m = run(&mut s, "spacing.getMetrics", json!({"glyph": "Aacute"}));
    assert_eq!((&m["keys"]["left"]["inSync"], &m["keys"]["right"]["inSync"]), (&json!(true), &json!(true)), "{m}");

    // The offsets are in sync by construction, and Update Metrics keeps them and the glyph.
    let found = run(&mut s, "spacing.listOutOfSyncMetrics", json!({"glyphs": ["Aacute"]}));
    assert_eq!(found["findings"], json!([]), "{found}");
    let before = s.font().unwrap().glyph("Aacute").unwrap().clone();
    let r = run(&mut s, "glyph.updateMetrics", json!({"glyphs": ["Aacute"]}));
    assert_eq!(r["updated"], json!([]), "{r}");
    assert_eq!(s.font().unwrap().glyph("Aacute").unwrap(), &before);

    // A base edit keeps the offsets; =+0 removes one.
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 70}));
    assert_eq!(aacute(&s), (675.0, 30.0, 380.0));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["Aacute"], "value": "=+0"}));
    assert_eq!(s.font().unwrap().glyph("Aacute").unwrap().info.metrics_keys.left, None);
    assert_eq!(aacute(&s), (645.0, 0.0, 350.0));
}

#[test]
fn spacing_nudges_skip_aligned_composites() {
    let mut s = session();
    let r = run(&mut s, "spacing.increaseLeftSidebearing", json!({"glyphs": ["A", "Aacute"], "amount": 10}));
    assert_eq!((&r["glyphs"], &r["skipped"]), (&json!(["A"]), &json!(["Aacute"])));
    // A moved; Aacute follows it through alignment, not through the nudge.
    assert_eq!(aacute(&s), (610.0, 0.0, 310.0));
    let r = run(&mut s, "spacing.shiftOutlineRight", json!({"glyphs": ["Aacute"]}));
    assert_eq!((&r["glyphs"], &r["skipped"]), (&json!([]), &json!(["Aacute"])));
    assert_eq!(aacute(&s), (610.0, 0.0, 310.0));
}

/// The master's metrics as kerning-text, with the metrics line of each `(glyph, lsb, rsb, width)`
/// in `lines` put in place of the exported one.
fn metrics_text(s: &mut Session, lines: &[(&str, f64, f64, f64)]) -> String {
    let out = run(s, "file.exportMetrics", json!({"format": "metrics", "links": true}));
    let mut text: Vec<String> = out["text"].as_str().unwrap().lines().map(str::to_string).collect();
    for (glyph, lsb, rsb, width) in lines {
        let at = text.iter().position(|l| l.starts_with(&format!("metrics\t{glyph}\t"))).unwrap_or_else(|| panic!("no line for {glyph}"));
        text[at] = format!("metrics\t{glyph}\t{lsb}\t{rsb}\t{width}\t\t\t");
    }
    text.join("\n") + "\n"
}

#[test]
fn file_import_metrics_switches_alignment_off_where_values_differ_unless_keep_aligned_components() {
    let mut s = session();
    let import = |s: &mut Session, text: &str, keep: bool| {
        run(
            s,
            "file.importMetrics",
            json!({"text": text, "importKerning": false, "importKerningGroups": false, "importMetrics": "lsbAndWidth", "keepAlignedComponents": keep}),
        )
    };

    // The font's own values: the composite stays aligned.
    let same = metrics_text(&mut s, &[]);
    let r = import(&mut s, &same, false);
    assert_eq!((&r["metrics"]["unaligned"], &r["metrics"]["skipped"]), (&json!([]), &json!([])), "{r}");
    assert_eq!(alignments(&s), [Alignment::Default, Alignment::Default]);

    // A new base whose composite line matches what alignment gives with it: still aligned. The
    // base goes first, so the composite is compared with the moved base.
    let follows = metrics_text(&mut s, &[("A", 70.0, 0.0, 650.0), ("Aacute", -50.0, 0.0, 650.0)]);
    let r = import(&mut s, &follows, false);
    assert_eq!(r["metrics"]["unaligned"], json!([]), "{r}");
    assert_eq!(aacute(&s), (650.0, 0.0, 350.0));
    run(&mut s, "edit.undo", json!({}));

    // Other values: alignment is switched off for the composite's components and the values hold.
    let differs = metrics_text(&mut s, &[("Aacute", -80.0, 0.0, 640.0)]);
    let before = s.doc().unwrap().font.clone();
    let r = import(&mut s, &differs, false);
    assert_eq!(r["metrics"]["unaligned"], json!(["Aacute"]), "{r}");
    assert_eq!(alignments(&s), [Alignment::Disabled, Alignment::Disabled]);
    assert_eq!(aacute(&s), (640.0, 20.0, 320.0));
    let m = run(&mut s, "spacing.getMetrics", json!({"glyph": "Aacute"}));
    assert_eq!(m["left"], json!(-80.0));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "the import is one undo step");

    // Keep Aligned Components: the composite keeps its derived metrics and is listed.
    let r = import(&mut s, &differs, true);
    assert_eq!(r["metrics"]["unaligned"], json!([]));
    let skipped = r["metrics"]["skipped"].as_array().unwrap();
    assert!(skipped.iter().any(|x| x["glyph"] == "Aacute" && x["reason"].as_str().unwrap().contains("Keep Aligned Components")), "{r}");
    assert_eq!(alignments(&s), [Alignment::Default, Alignment::Default]);
    assert_eq!(aacute(&s), (600.0, 0.0, 300.0));
}

/// Opening takes the alignment of both letters off, the forced one's too, and a save states what the file had stated.
#[test]
fn a_forced_letter_of_an_opened_ufo_is_saved_as_forced() {
    let dir = temp("forced");
    let mut s = session();
    s.edit("pair", |f| {
        let mut g = f.glyph_mut("Aacute")?;
        let l = &mut g.layers[0];
        let mut first = Component::new("A", 0.0, 0.0);
        first.info.alignment = Alignment::Forced;
        l.shapes = vec![Shape::Component(first), Shape::Component(Component::new("A", 580.0, 0.0))];
        l.width = 1180.0;
        Ok(())
    })
    .unwrap();
    let stated = |path: &std::path::Path| {
        let files = std::fs::read_dir(path.join("glyphs")).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap());
        let glif = files.into_iter().find(|text| text.contains("<glyph name=\"Aacute\"")).unwrap();
        (glif.matches("<key>alignment</key>").count(), glif.contains("placedByFile"))
    };
    let (first, again) = (dir.join("Pair.ufo"), dir.join("Again.ufo"));
    run(&mut s, "file.saveAs", json!({ "path": first }));
    assert_eq!(stated(&first), (1, false), "only the forced letter has an entry");

    for path in [&first, &again] {
        let mut opened = Session::new();
        run(&mut opened, "file.open", json!({ "path": path }));
        assert_eq!(aacute(&opened), (1180.0, 0.0, 580.0));
        assert_eq!(alignments(&opened), [Alignment::Disabled, Alignment::Disabled]);
        run(&mut opened, "file.saveAs", json!({ "path": again }));
        assert_eq!(stated(&again), (1, false), "the file states the forced letter alone");
    }
}

/// Letters that a UFO has in a row without their kerning stay there, also through a save, until that kerning is edited.
#[test]
fn a_row_of_an_opened_ufo_keeps_its_places_until_its_kerning_is_edited() {
    let dir = temp("unkerned");
    let mut s = session();
    s.edit("pair", |f| {
        let mut g = f.glyph_mut("Aacute")?;
        let l = &mut g.layers[0];
        l.shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(Component::new("A", 600.0, 0.0))];
        l.width = 1200.0;
        Ok(())
    })
    .unwrap();
    let glifs = |path: &std::path::Path| {
        let mut all: Vec<(String, String)> = std::fs::read_dir(path.join("glyphs"))
            .unwrap()
            .map(|f| f.unwrap().path())
            .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(p).unwrap()))
            .collect();
        all.sort();
        all
    };
    let (first, again) = (dir.join("Row.ufo"), dir.join("Again.ufo"));
    run(&mut s, "file.saveAs", json!({ "path": first }));
    // Another app kerned the pair and left the row alone.
    let kerning = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>A</key><dict><key>A</key><integer>-40</integer></dict></dict></plist>\n";
    std::fs::write(first.join("kerning.plist"), kerning).unwrap();

    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({ "path": first }));
    assert_eq!(opened.font().unwrap().kerning.ltr.0[0].firsts[0].seconds[0].1, -40.0);
    let stated = aacute(&opened);
    assert_eq!(alignments(&opened), [Alignment::Default, Alignment::Default]);
    run(&mut opened, "file.saveAs", json!({ "path": again }));
    assert_eq!(glifs(&again), glifs(&first));
    assert_eq!((aacute(&opened), stated), ((1200.0, 0.0, 600.0), (1200.0, 0.0, 600.0)));
    run(&mut opened, "kerning.setPair", json!({"left": "A", "right": "A", "value": -50}));
    assert_eq!(aacute(&opened), (1150.0, 0.0, 550.0));
}

#[test]
fn file_open_leaves_the_composites_of_an_imported_font_where_the_file_puts_them() {
    let dir = temp("open");
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        font_with(f, false);
        Ok(())
    })
    .unwrap();
    let ufo = dir.join("Stale.ufo");
    run(&mut s, "file.saveAs", json!({ "path": ufo }));

    let mut opened = Session::new();
    let r = run(&mut opened, "file.open", json!({ "path": ufo }));
    assert_eq!(r["unaligned"], json!(1), "{r}");
    assert_eq!(aacute(&opened), (1.0, 0.0, 0.0), "a stale composite stays as it is");
    assert_eq!(alignments(&opened), [Alignment::Disabled, Alignment::Disabled]);

    let mut kept = Session::new();
    run(&mut kept, "settings.set", json!({"id": "user.disableAutomaticAlignmentForImportedFiles", "value": true}));
    let r = run(&mut kept, "file.open", json!({ "path": ufo }));
    assert_eq!(r["unaligned"], json!(1), "{r}");
    assert_eq!(aacute(&kept), (1.0, 0.0, 0.0), "the components stay where the file puts them");
    assert_eq!(kept.font().unwrap().info.settings.disables_automatic_alignment, Some(true));

    // A native file made of it keeps the positions, read again for a review too.
    let native = dir.join("Stale.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": native }));
    let mut opened = Session::new();
    let r = run(&mut opened, "file.open", json!({ "path": native }));
    assert_eq!((&r["unaligned"], aacute(&opened)), (&json!(0), (1.0, 0.0, 0.0)), "{r}");
    assert_eq!(run(&mut opened, "file.reviewExternalChanges", json!({}))["glyphs"], json!([]));

    // So does a compiled font, which opens view-only, with anchors read from its mark attachment.
    let ttf = dir.join("Stale.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf }));
    let mut compiled = Session::new();
    let r = run(&mut compiled, "file.open", json!({ "path": ttf }));
    assert_eq!((&r["viewOnly"], &r["unaligned"]), (&json!(true), &json!(1)), "{r}");
    assert_eq!(aacute(&compiled), (1.0, 0.0, 0.0));
    assert_eq!(compiled.font().unwrap().info.settings.disables_automatic_alignment, None);

    // And one without mark attachment. No anchor holds the accent, so alignment leaves the whole letter alone and nothing
    // is switched off.
    s.edit("no anchors", |f| {
        for g in f.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
            for l in &mut f.glyph_mut(&g).unwrap().layers {
                l.anchors.clear();
            }
        }
        Ok(())
    })
    .unwrap();
    let bare = dir.join("Bare.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": bare }));
    let mut compiled = Session::new();
    let r = run(&mut compiled, "file.open", json!({ "path": bare }));
    assert_eq!(r["unaligned"], json!(0), "{r}");
    assert_eq!(aacute(&compiled), (1.0, 0.0, 0.0), "the components stay where the font puts them");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `x` reads the width of `Aacute`, which alignment takes from `A`, and `y` that of `xbar`, which it takes from `x`.
#[test]
fn update_metrics_settles_keys_that_read_aligned_composites_in_one_run() {
    let mut s = session();
    s.edit("keys", |f| {
        let master = f.masters[0].id.clone();
        let mut xbar = Glyph::new("xbar");
        let mut l = Layer::new(&master, 500.0);
        l.shapes.push(Shape::Component(Component::new("x", 0.0, 0.0)));
        xbar.layers.push(l);
        f.glyphs.push(xbar);
        for (glyph, key) in [("A", "=640"), ("x", "=Aacute"), ("y", "=xbar+10")] {
            let mut g = f.glyph_mut(glyph).unwrap();
            g.layers[0].shapes = vec![Shape::Path(Path::rect(20.0, 0.0, 480.0, 500.0))];
            g.info.metrics_keys.width = Some(key.into());
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "glyph.updateMetrics", json!({}));
    let width = |s: &Session, name: &str| s.font().unwrap().glyph(name).unwrap().layers[0].width;
    let got = ["A", "Aacute", "x", "xbar", "y"].map(|g| width(&s, g));
    assert_eq!(got, [640.0, 640.0, 640.0, 640.0, 650.0], "{r}");
    assert_eq!(run(&mut s, "spacing.listOutOfSyncMetrics", json!({}))["findings"], json!([]));
    assert_eq!(run(&mut s, "glyph.updateMetrics", json!({}))["updated"], json!([]), "nothing is left for a second run");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width(&s, "Aacute"), 600.0, "one undo step");
}

#[test]
fn get_metrics_calls_a_key_in_sync_where_the_scan_lists_nothing() {
    let mut s = session();
    for (width, in_sync) in [("=601", true), ("=603", false)] {
        s.edit("keys", |f| {
            let mut a = f.glyph_mut("A").unwrap();
            a.info.metrics_keys.left = Some("=20".into());
            a.info.metrics_keys.width = Some(width.into());
            Ok(())
        })
        .unwrap();
        let m = run(&mut s, "spacing.getMetrics", json!({"glyph": "A"}));
        assert_eq!(m["keys"]["width"]["inSync"], json!(in_sync), "{width}: a width key beside a left key may be a unit off");
        let found = run(&mut s, "spacing.listOutOfSyncMetrics", json!({"glyphs": ["A"]}));
        assert_eq!(found["findings"].as_array().unwrap().is_empty(), in_sync, "{found}");
    }
}

/// Composites that only follow a changed glyph are counted and not listed, against the last save and against another font. A
/// glyph linked to it stays as it was.
#[test]
fn glyphs_that_only_follow_are_not_listed_as_changed() {
    let dir = temp("changed-glyphs");
    let mut s = session();
    s.edit("link", |f| {
        let mut o = f.glyph_mut("o")?;
        o.info.metrics_keys.left = Some("=A".into());
        o.layers[0].shapes = vec![Shape::Path(Path::rect(20.0, 0.0, 400.0, 500.0))];
        o.layers[0].width = 420.0;
        Ok(())
    })
    .unwrap();
    let file = dir.join("Font.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": file}));
    let changes = |s: &mut Session, p: Value| run(s, "file.listChangedGlyphs", p);
    assert_eq!(changes(&mut s, json!({})), json!({"changed": [], "deleted": [], "following": 0}));

    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 50}));
    assert_eq!(changes(&mut s, json!({})), json!({"changed": ["A"], "deleted": [], "following": 1}));
    s.edit("code", |f| {
        f.glyph_mut("Aacute")?.unicodes = vec![0xC1];
        Ok(())
    })
    .unwrap();
    assert_eq!(changes(&mut s, json!({})), json!({"changed": ["A", "Aacute"], "deleted": [], "following": 0}));

    let edited = s.doc().unwrap().id;
    let copy = dir.join("Copy.glyphcraft");
    std::fs::copy(&file, &copy).unwrap();
    run(&mut s, "file.open", json!({"path": copy}));
    assert_eq!(changes(&mut s, json!({"document": edited})), json!({"changed": ["A", "Aacute"], "deleted": [], "following": 0}));
    let _ = std::fs::remove_dir_all(&dir);
}
