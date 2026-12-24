//! The audit runner (M12.44): `audit.run` on compiled fonts, families and sources compiled in
//! memory, the ignore list, and the three shortcut commands. Fixtures are built in code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-audit-runner-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A document with one glyph exported to `dir/name`.
fn exported(dir: &std::path::Path, name: &str) -> (Session, PathBuf) {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let ttf = dir.join(name);
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    (s, ttf)
}

fn results(r: &Value) -> &Vec<Value> {
    r["results"].as_array().unwrap()
}

fn check<'a>(r: &'a Value, id: &str) -> Option<&'a Value> {
    r["checks"].as_array().unwrap().iter().find(|c| c["id"] == id)
}

#[test]
fn a_compiled_font_by_path_runs_binary_and_outline_checks() {
    let dir = scratch("binary");
    let (mut s, ttf) = exported(&dir, "Font.ttf");
    let r = run(&mut s, "audit.run", json!({"target": ttf, "includePassed": true}));
    assert_eq!(r["target"]["kind"], "binary");
    assert_eq!(r["target"]["fonts"].as_array().unwrap().len(), 1);
    assert_eq!(r["target"]["fonts"][0]["path"], json!(ttf.to_string_lossy()));
    assert!(r.get("document").is_none(), "a file target is not the open document");
    assert!(results(&r).iter().all(|x| x["location"]["font"] == "f0"));
    assert!(results(&r).iter().any(|x| x["location"]["table"] == "name"), "binary checks ran: {}", r["summary"]);
    // The outline checks read the decoded file; checks that need source data are skipped.
    assert_eq!(check(&r, "check.outlines.overlap").unwrap()["status"], "pass");
    let strict = run(&mut s, "audit.run", json!({"target": ttf, "profile": "strict", "checks": ["check.hinting.stemsUndefined"]}));
    assert_eq!(check(&strict, "check.hinting.stemsUndefined").unwrap()["reason"], "the check needs data only a source keeps");
    // Family checks need two fonts.
    let fam = run(&mut s, "audit.run", json!({"target": ttf, "scope": ["family"]}));
    let skipped = fam["checks"].as_array().unwrap();
    assert!(!skipped.is_empty() && skipped.iter().all(|c| c["status"] == "skipped"));
    assert!(s.execute("audit.run", &json!({"target": dir.join("missing.ttf")})).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn path_direction_follows_the_truetype_convention_on_a_compiled_glyf_font() {
    let dir = scratch("direction");
    let (mut s, ttf) = exported(&dir, "Font.ttf");
    let id = "check.outlines.pathDirection";
    let source = run(&mut s, "audit.run", json!({"checks": [id], "includePassed": true}));
    assert_eq!(check(&source, id).unwrap()["status"], "pass", "the source winds its outer contour counter-clockwise");
    // The compiler reverses the contour for glyf, where outer contours run clockwise.
    let compiled = run(&mut s, "audit.run", json!({"target": ttf, "checks": [id], "includePassed": true}));
    assert_eq!(check(&compiled, id).unwrap()["status"], "pass", "{}", compiled["results"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_of_fonts_is_one_family() {
    let dir = scratch("family");
    let (mut s, _) = exported(&dir, "One.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": dir.join("Two.ttf"), "timestamp": 0}));
    std::fs::write(dir.join("notes.txt"), "not a font").unwrap();
    let r = run(&mut s, "audit.run", json!({"target": dir, "scope": ["family"]}));
    assert_eq!(r["target"]["kind"], "family");
    assert_eq!(r["target"]["fonts"].as_array().unwrap().len(), 2, "the text file is passed over");
    // Two fonts with the same names: the family checks see both.
    let both = results(&r).iter().find(|x| x["location"]["fonts"].as_array().is_some_and(|f| f.len() == 2));
    assert!(both.is_some(), "a finding names both fonts: {}", serde_json::to_string(&r["results"]).unwrap());
    let listed = run(&mut s, "audit.run", json!({"target": [dir.join("One.ttf"), dir.join("Two.ttf")], "scope": ["family"]}));
    assert_eq!(listed["summary"], r["summary"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn binary_findings_on_a_source_name_the_source_field() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let r = run(&mut s, "audit.run", json!({"scope": ["binary"]}));
    assert_eq!(r["target"]["kind"], "source");
    let fonts = r["target"]["fonts"].as_array().unwrap();
    assert_eq!((fonts[0]["format"].as_str(), fonts[1]["format"].as_str()), (Some("source"), Some("ttf")), "the instance compiled in memory");
    let licence = results(&r).iter().find(|x| x["location"]["nameId"] == 14).expect("the empty licence URL is reported");
    assert_eq!(licence["location"]["sourceField"], "font.licenseURL");
    assert_eq!(licence["location"]["instance"], fonts[1]["instance"]);
    assert_eq!(licence["location"]["font"], "f1");
}

#[test]
fn project_values_reach_the_compiled_font_checks() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let select = json!({"profile": "strict", "checks": ["check.tables.fsType"], "scope": ["binary"]});
    let before = run(&mut s, "audit.run", select.clone());
    assert_eq!(check(&before, "check.tables.fsType").unwrap()["status"], "skipped", "no fsType value yet");
    run(&mut s, "audit.config.set", json!({"values": {"fsType": 12}}));
    let after = run(&mut s, "audit.run", select);
    let found: Vec<&Value> = results(&after).iter().filter(|x| x["check"] == "check.tables.fsType").collect();
    assert_eq!(found.len(), 1, "{after}");
    assert_eq!(found[0]["code"], "unexpected-value");
}

#[test]
fn ignored_results_are_counted_apart_and_hidden() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 50.0, 150.0, 150.0)}));
    let only = json!({"checks": ["check.outlines.overlap"]});
    let before = run(&mut s, "audit.run", only.clone());
    assert_eq!(before["summary"]["warn"].as_u64().unwrap() + before["summary"]["fail"].as_u64().unwrap(), 1);
    run(&mut s, "audit.ignoreIssue", json!({"result": before["results"][0]["id"], "reason": "intended"}));
    let r = run(&mut s, "audit.run", only.clone());
    assert_eq!(r["summary"]["ignored"], 1);
    assert_eq!((r["summary"]["warn"].as_u64(), r["summary"]["fail"].as_u64()), (Some(0), Some(0)));
    assert!(results(&r).is_empty());
    let mut all = only.clone();
    all["includeIgnored"] = json!(true);
    let r = run(&mut s, "audit.run", all);
    assert_eq!(results(&r)[0]["ignored"], true);
    let kept = run(&mut s, "audit.results", json!({}));
    assert!(results(&kept).is_empty());
    assert_eq!(kept["summary"]["ignored"], 1);
    // Removing the entry brings the result back without a new run.
    run(&mut s, "audit.unignoreIssue", json!({"check": "check.outlines.overlap", "glyph": "A"}));
    let kept = run(&mut s, "audit.results", json!({}));
    assert_eq!((results(&kept).len(), &kept["summary"]["ignored"]), (1, &json!(0)));
}

#[test]
fn check_outlines_takes_the_reference_options() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 50.0, 150.0, 150.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 3.0, 3.0)}));
    let r = run(&mut s, "audit.checkOutlines", json!({"includePassed": true}));
    let ids: Vec<&str> = r["checks"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
    for id in ["check.outlines.overlap", "check.outlines.tinyContour"] {
        assert!(results(&r).iter().any(|x| x["check"] == id), "{id} in {ids:?}");
    }
    assert_eq!(r["config"]["check.outlines.tinyContour"]["minArea"], 25.0);
    let r = run(&mut s, "audit.checkOutlines", json!({"overlapChecks": false, "minArea": 4, "tolerance": 1, "glyphs": ["B"]}));
    assert!(results(&r).iter().all(|x| x["check"] != "check.outlines.overlap" && x["location"]["glyph"] == "B"));
    assert_eq!(r["config"]["check.outlines.flatCurve"]["tolerance"], 1.0);
    let r = run(&mut s, "audit.checkOutlines", json!({"basicChecks": false, "glyphs": "A", "fix": true, "keepOriginal": "none"}));
    assert!(r["fix"]["applied"].as_array().is_some_and(|a| !a.is_empty()), "{}", r["fix"]);
    let after = run(&mut s, "audit.checkOutlines", json!({"glyphs": ["A"]}));
    assert!(results(&after).iter().all(|x| x["check"] != "check.outlines.overlap"));
    for bad in [json!({"minArea": -1}), json!({"keepOriginal": "keep"}), json!({"fix": true, "target": "/no/such.ufo"}), json!({"decimal": 3})] {
        assert!(s.execute("audit.checkOutlines", &bad).is_err(), "{bad}");
    }
}

/// Two squares, one in the other, both the same way round: the hole fills in. It is reported as a direction and turned,
/// and the overlap switch covers it.
#[test]
fn check_outlines_reports_a_hole_that_fills_in_and_opens_it() {
    let mut s = Session::with_document();
    for nodes in [rect(0.0, 0.0, 500.0, 500.0), rect(100.0, 100.0, 400.0, 400.0)] {
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
    }
    let dir = scratch("hole");
    let ttf = dir.join("Hole.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "removeOverlap": false, "timestamp": 0}));
    let of = |r: &Value| -> Vec<String> {
        let list = results(r).iter().filter(|x| x["location"]["glyph"] == "A");
        list.map(|x| x["check"].as_str().unwrap().to_string()).collect()
    };
    const DIRECTION: &str = "check.outlines.pathDirection";
    let off = run(&mut s, "audit.checkOutlines", json!({"glyphs": ["A"], "overlapChecks": false}));
    assert_eq!(of(&off), [""; 0]);
    let r = run(&mut s, "audit.checkOutlines", json!({"glyphs": ["A"], "fix": true, "keepOriginal": "none"}));
    assert_eq!(of(&r), [DIRECTION]);
    assert_eq!(of(&r["remaining"]), [""; 0], "{}", r["fix"]);
    let paths = s.font().unwrap().glyph("A").unwrap().layers[0].shapes.len();
    assert_eq!(paths, 2, "the hole is still there");

    // A union in the file would close it for good.
    let fixed = dir.join("Fixed.ttf");
    let r = run(&mut s, "audit.checkOutlines", json!({"target": ttf, "glyphs": ["A"], "fix": true, "output": fixed}));
    assert_eq!(of(&r), [DIRECTION]);
    assert_eq!(r["fix"]["changed"], json!([]), "{r}");
    assert_eq!(of(&r["remaining"]), [DIRECTION]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// As the reference checker: at tolerance 0 only exactly collinear lines, and every one of them.
#[test]
fn check_outlines_lists_every_exactly_collinear_line() {
    let mut s = Session::with_document();
    let point = |x: f64, y: f64| json!({"x": x, "y": y});
    let nearly = [(0.0, 0.0), (200.0, 1.0), (400.0, 0.0), (400.0, 300.0), (0.0, 300.0)].map(|(x, y)| point(x, y));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nearly}));
    let mut comb: Vec<Value> = (0..=110).map(|i| point(f64::from(i) * 10.0, 0.0)).collect();
    comb.extend([point(1100.0, 300.0), point(0.0, 300.0)]);
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": comb}));
    let r = run(&mut s, "audit.checkOutlines", json!({"overlapChecks": false}));
    let of = |glyph: &str| results(&r).iter().filter(|x| x["check"] == "check.outlines.collinearLines" && x["location"]["glyph"] == glyph).count();
    assert_eq!((of("A"), of("B")), (0, 109));
}

/// After a fix, each changed layer is rounded half to even (three decimals with `decimal`) and
/// its contours go back in the reference's order: AFDKO 5.0.1's checkoutlinesufo -e on the same
/// outline gives the low square, the top square, then the union of the two rectangles.
#[test]
fn check_outlines_fix_rounds_and_restores_the_contour_order() {
    for decimal in [false, true] {
        let mut s = Session::with_document();
        // path.addPath rounds to the grid; the fix must see the fractional coordinates.
        s.edit("grid", |font| {
            std::sync::Arc::make_mut(&mut font.info).settings.grid_length = Some(0.0);
            Ok(())
        })
        .unwrap();
        for nodes in
            [rect(400.2, 600.0, 500.4, 700.6), rect(100.3, 100.0, 300.5, 300.25), rect(200.7, 200.0, 350.5, 400.5), rect(10.0, 10.0, 60.0, 60.5)]
        {
            run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
        }
        let r = run(&mut s, "audit.checkOutlines", json!({"glyphs": ["A"], "fix": true, "keepOriginal": "none", "decimal": decimal}));
        assert_eq!(r["cleanup"][0]["glyph"], "A", "{}", r["cleanup"]);
        let font = s.font().unwrap();
        let master = font.default_master().unwrap().id.clone();
        let layer = font.glyph("A").unwrap().layer(&master).unwrap();
        let paths: Vec<Vec<(f64, f64)>> = layer
            .shapes
            .iter()
            .filter_map(|x| match x {
                glyphcraft_model::Shape::Path(p) => Some(p.nodes.iter().map(|n| (n.x, n.y)).collect()),
                _ => None,
            })
            .collect();
        let (low, top) = if decimal { ((60.0, 60.5), (500.4, 700.6)) } else { ((60.0, 60.0), (500.0, 701.0)) };
        assert_eq!(paths.len(), 3, "{paths:?}");
        assert!(paths[0].contains(&low) && paths[0].len() == 4, "decimal {decimal}: {paths:?}");
        assert!(paths[1].contains(&top) && paths[1].len() == 4, "decimal {decimal}: {paths:?}");
        assert_eq!(paths[2].len(), 8, "{paths:?}");
        let fractional = paths.iter().flatten().any(|(x, y)| x.fract() != 0.0 || y.fract() != 0.0);
        assert_eq!(fractional, decimal, "{paths:?}");
        assert_eq!(run(&mut s, "edit.undo", json!({}))["undone"], "Check Outlines");
        let back = s.font().unwrap().glyph("A").unwrap().layer(&master).unwrap().shapes.len();
        assert_eq!(back, 4, "the fix and the clean-up are one undo step");
    }
}

#[test]
fn check_interpolation_keeps_the_problem_order() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        std::sync::Arc::make_mut(&mut font.masters).push(m);
        for i in 0..font.glyphs.len() {
            if let Some(mut g) = font.glyphs.get_mut_at(i) {
                g.layers.push(glyphcraft_model::Layer::new("m02", 600.0));
            }
        }
        font.glyph_mut("A")?.layers[0].shapes.push(glyphcraft_model::Shape::Path(glyphcraft_model::Path::rect(0.0, 0.0, 10.0, 10.0)));
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "audit.checkInterpolation", json!({"tolerance": 90, "kinkiness": 0.4, "showAll": true}));
    assert_eq!(r["config"]["check.variations.contourOrder"]["tolerance"], 0.9, "90 is read as a percentage");
    assert_eq!(r["config"]["check.variations.kink"]["kinkiness"], 0.4);
    let found: Vec<&str> = results(&r).iter().filter_map(|x| x["check"].as_str()).collect();
    assert!(found.contains(&"check.variations.pathCount"), "{found:?}");
    assert!(r["glyphsWithoutProblems"].as_array().unwrap().iter().all(|g| g != "A"));
    let order =
        ["check.variations.glyphMissingInMaster", "check.variations.openPathInMaster", "check.variations.pathCount", "check.variations.nodeCount"];
    let ranks: Vec<usize> = found.iter().map(|c| order.iter().position(|o| o == c).unwrap_or(order.len())).collect();
    assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{found:?}");
    for bad in [json!({"tolerance": 5}), json!({"kinkiness": 0}), json!({"target": ["a.ttf", "b.ttf"]})] {
        assert!(s.execute("audit.checkInterpolation", &bad).is_err(), "{bad}");
    }
}

/// The check itself reports its progress, glyph by glyph, and a cancel stops it; with `graphOnly` it
/// gives the tree of masters and runs nothing.
#[test]
fn check_interpolation_reports_its_glyphs_and_gives_the_tree_alone() {
    use glyphcraft_engine::{EngineError, work};
    use std::cell::RefCell;
    use std::rc::Rc;

    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        std::sync::Arc::make_mut(&mut font.masters).push(m);
        Ok(())
    })
    .unwrap();
    let glyphs = s.font().unwrap().glyphs.len();
    let mut check = |params: Value, stop_at: Option<usize>| {
        let token = work::Token::new();
        let seen: Rc<RefCell<Vec<(u64, u64)>>> = Rc::default();
        let (to, stop) = (Rc::clone(&seen), token.clone());
        let report: work::Report = Rc::new(move |done, total, _: &str| {
            to.borrow_mut().push((done, total));
            if Some(to.borrow().len()) == stop_at {
                stop.cancel();
            }
        });
        let result = work::with(token, Some(report), || s.execute("audit.checkInterpolation", &params));
        let seen = seen.borrow().clone();
        (result, seen)
    };
    let (result, seen) = check(json!({}), None);
    result.unwrap();
    assert!(seen.len() >= glyphs, "{glyphs} glyphs: {seen:?}");
    assert!(seen.last().is_some_and(|(done, total)| done == total && *total >= glyphs as u64), "{seen:?}");
    let (result, seen) = check(json!({}), Some(5));
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
    assert_eq!(seen.len(), 5);

    let (result, seen) = check(json!({"graphOnly": true}), None);
    let graph = result.unwrap();
    assert!(seen.is_empty() && graph.get("results").is_none());
    let names: Vec<&str> = graph["masterGraph"].as_array().unwrap().iter().filter_map(|m| m["name"].as_str()).collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"Bold"));
    for bad in [json!({"graphOnly": true, "glyphs": ["A"]}), json!({"graphOnly": true, "tolerance": 0.9}), json!({"graphOnly": 1})] {
        assert!(check(bad.clone(), None).0.is_err(), "{bad}");
    }
}

#[test]
fn compare_family_maps_the_reference_test_numbers() {
    let dir = scratch("compare");
    let (mut s, one) = exported(&dir, "One.ttf");
    let two = dir.join("Two.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": two, "timestamp": 0}));
    let r = run(&mut s, "audit.compareFamily", json!({"fonts": [one, two], "familyTests": [3], "singleTests": [5], "includePassed": true}));
    let ids: Vec<&str> = r["checks"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
    assert!(ids.iter().all(|id| ["check.family.consistentFamilyName", "check.names.postScriptNameConsistency"].contains(id)), "{ids:?}");
    let all = run(&mut s, "audit.compareFamily", json!({"directory": dir, "noHints": true}));
    assert_eq!(all["target"]["fonts"].as_array().unwrap().len(), 2);
    assert!(all["checks"].as_array().unwrap().iter().all(|c| c["id"] != "check.hinting.missingStemHints"));
    for bad in [json!({}), json!({"directory": dir, "singleTests": [35]}), json!({"directory": dir, "singleTests": [29], "familyTests": []})] {
        assert!(s.execute("audit.compareFamily", &bad).is_err(), "{bad}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Tests named of one kind run alone; an empty list names none, so it leaves the other kind whole.
#[test]
fn compare_family_with_tests_of_one_kind_runs_only_those() {
    let dir = scratch("compare-one-kind");
    let (mut s, one) = exported(&dir, "One.ttf");
    let two = dir.join("Two.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": two, "timestamp": 0}));
    // The checks that passed are only counted; the report lists the others.
    let mut selected = |mut params: Value| -> u64 {
        params["fonts"] = json!([one, two]);
        let r = run(&mut s, "audit.compareFamily", params);
        r["summary"]["passed"].as_u64().unwrap() + r["checks"].as_array().unwrap().len() as u64
    };
    assert_eq!(selected(json!({"singleTests": [13]})), 1);
    assert_eq!(selected(json!({"familyTests": [9]})), 1);
    assert_eq!(selected(json!({"singleTests": [13], "familyTests": [9]})), 2);
    let (all, families) = (selected(json!({})), selected(json!({"singleTests": []})));
    assert_eq!(families, selected(json!({"singleTests": [], "familyTests": (1..=21).collect::<Vec<u8>>()})));
    assert!(families > 2 && families < all, "{families} of {all}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn audit_folder_and_glyph_limits_refuse_the_run() {
    let dir = scratch("limits");
    let (mut s, ttf) = exported(&dir, "Font.ttf");
    // A face whose maxp claims 65,535 glyphs, listed nine times: past the run's 524,288
    // decoded glyphs before any of them is decoded.
    let mut font = glyphcraft_tables::read(&std::fs::read(&ttf).unwrap(), 0).unwrap();
    let mut maxp = font.get(*b"maxp").unwrap().to_vec();
    maxp[4..6].copy_from_slice(&u16::MAX.to_be_bytes());
    font.insert(*b"maxp", maxp);
    let big = dir.join("Big.ttf");
    std::fs::write(&big, glyphcraft_tables::write(&font, &glyphcraft_tables::WriteOptions::default()).unwrap()).unwrap();
    let e = s.execute("audit.run", &json!({"target": vec![&big; 9]})).unwrap_err().to_string();
    assert!(e.contains("glyphs; audit fewer fonts"), "{e}");

    // A folder with more than 4,096 entries is refused before any file is read.
    let many = dir.join("many");
    std::fs::create_dir_all(&many).unwrap();
    for i in 0..4097 {
        std::fs::write(many.join(format!("{i}.txt")), "").unwrap();
    }
    let e = s.execute("audit.run", &json!({"target": many})).unwrap_err().to_string();
    assert!(e.contains("more than 4096 entries"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_outlines_all_examines_every_glyph_again() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 50.0, 150.0, 150.0)}));
    let select = json!({"glyphs": ["A"]});
    let first = run(&mut s, "audit.checkOutlines", select.clone());
    let at = glyphcraft_audit::layers_examined();
    let again = run(&mut s, "audit.checkOutlines", select);
    assert_eq!(glyphcraft_audit::layers_examined(), at, "an unchanged glyph keeps its results");
    assert_eq!(results(&again).len(), results(&first).len());
    let at = glyphcraft_audit::layers_examined();
    let all = run(&mut s, "audit.checkOutlines", json!({"glyphs": ["A"], "all": true}));
    assert!(glyphcraft_audit::layers_examined() > at, "`all` examines the glyph again");
    assert_eq!(results(&all).len(), results(&first).len());
}

#[test]
fn check_outlines_quiet_keeps_the_counts_only() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 50.0, 150.0, 150.0)}));
    let loud = run(&mut s, "audit.checkOutlines", json!({}));
    let quiet = run(&mut s, "audit.checkOutlines", json!({"quiet": true}));
    assert!(!results(&loud).is_empty());
    assert!(quiet.get("results").is_none(), "{quiet}");
    assert_eq!(quiet["summary"], loud["summary"]);
}

#[test]
fn compare_family_adds_the_reports_asked_for() {
    let dir = scratch("compare-reports");
    let (mut s, one) = exported(&dir, "One.ttf");
    let two = dir.join("Two.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": two, "timestamp": 0}));
    let r = run(&mut s, "audit.compareFamily", json!({"directory": dir, "familyTests": [3], "singleTests": [], "reports": ["menuNames", "panose"]}));
    let names = run(&mut s, "audit.report.menuNames", json!({"directory": dir}));
    assert_eq!(r["reports"]["menuNames"], names, "the same table as the report command");
    assert!(r["reports"]["panose"]["families"].is_array(), "{r}");
    assert!(r["reports"].get("metrics").is_none());
    let plain = run(&mut s, "audit.compareFamily", json!({"fonts": [one, two], "familyTests": [3], "singleTests": []}));
    assert!(plain.get("reports").is_none());
    assert!(s.execute("audit.compareFamily", &json!({"directory": dir, "reports": ["glyphs"]})).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The source fields of the results of `checks` at `table` in an audit of the binary scope, with
/// the compiled instance of each.
fn fields_at(s: &mut Session, checks: &[&str], table: &str) -> Vec<(Value, Value)> {
    let r = run(s, "audit.run", json!({"profile": "strict", "checks": checks, "scope": ["binary"]}));
    let found: Vec<(Value, Value)> = results(&r)
        .iter()
        .filter(|x| x["location"]["table"] == table)
        .map(|x| (x["location"]["sourceField"].clone(), x["location"]["instance"].clone()))
        .collect();
    assert!(!found.is_empty(), "no result at {table}: {r}");
    found
}

/// The two-master export fixture opened from a file, with `edit` applied to its text.
fn two_masters_edited(tag: &str, edit: impl Fn(&str) -> String) -> (Session, PathBuf) {
    let dir = scratch(tag);
    let path = dir.join("TestSans.glyphs");
    std::fs::write(&path, edit(crate::export::TWO_MASTERS)).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    (s, dir)
}

#[test]
fn table_findings_on_a_source_name_the_custom_parameter_or_feature_code() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "gasp Table", "value": {"8": 2}}));
    for (check, table, field) in [
        ("check.hinting.gasp", "gasp", "font.customParameters.gasp Table"),
        ("check.tables.metaScriptLangTags", "meta", "font.customParameters.meta Table"),
        ("check.tables.baseTable", "BASE", "font.featurePrefixes"),
    ] {
        for (source_field, _) in fields_at(&mut s, &[check], table) {
            assert_eq!(source_field, field, "{check}");
        }
    }
}

#[test]
fn a_parameter_an_instance_sets_itself_is_named_on_the_instance() {
    let (mut s, dir) = two_masters_edited("instance-param", str::to_string);
    run(&mut s, "font.customParameters.add", json!({"scope": "instance", "targets": "Regular", "name": "gasp Table", "value": {"8": 2}}));
    let found = fields_at(&mut s, &["check.hinting.gasp"], "gasp");
    let of = |instance: &str| found.iter().filter(|(_, i)| i == instance).map(|(f, _)| f.clone()).collect::<Vec<_>>();
    assert!(!of("Regular").is_empty() && of("Regular").iter().all(|f| f == "instance.customParameters.gasp Table"), "{found:?}");
    assert!(!of("Bold").is_empty() && of("Bold").iter().all(|f| f == "font.customParameters.gasp Table"), "{found:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn variable_font_findings_on_a_source_name_the_axes_and_instances() {
    let (mut s, dir) = two_masters_edited("fvar-axis", |text| text.replace("tag = wght;", "tag = WGHT;"));
    let axis = fields_at(&mut s, &["check.variations.foundryAxisTags"], "fvar");
    assert!(axis.iter().all(|(f, _)| f == "font.axes"), "{axis:?}");
    std::fs::remove_dir_all(&dir).unwrap();

    let (mut s, dir) = two_masters_edited("fvar-instance", |text| text.replace("name = Medium;", "name = Regular;"));
    let r = run(&mut s, "audit.run", json!({"checks": ["check.variations.duplicateInstanceNames"], "scope": ["binary"]}));
    let duplicate = results(&r).iter().find(|x| x["code"] == "duplicate-instance-names").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(duplicate["location"]["instance"], "Regular", "the named instance, not the compiled one");
    assert_eq!(duplicate["location"]["sourceField"], "instance.name");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A second master `m02` whose layers copy the default master's.
fn two_masters(s: &mut Session) {
    s.edit("setup", |font| {
        let default = font.default_master()?.id.clone();
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        std::sync::Arc::make_mut(&mut font.masters).push(m);
        for i in 0..font.glyphs.len() {
            if let Some(mut g) = font.glyphs.get_mut_at(i) {
                let mut copy = g.layer(&default).cloned().unwrap_or_else(|| glyphcraft_model::Layer::new("m02", 600.0));
                copy.id = "m02".into();
                copy.master = "m02".into();
                g.layers.push(copy);
            }
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn interpolation_report_has_a_page_per_glyph_with_problems() {
    use base64::Engine as _;
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    two_masters(&mut s);
    let clean = run(&mut s, "audit.interpolationReport", json!({}));
    assert_eq!(clean["pages"], 0, "{clean}");
    assert!(clean["glyphs"].as_array().unwrap().is_empty());
    let pdf = base64::engine::general_purpose::STANDARD.decode(clean["dataBase64"].as_str().unwrap()).unwrap();
    assert!(pdf.starts_with(b"%PDF"), "a clean font still gives a report");

    // Two glyphs whose Bold layer has one path more than the Regular one.
    s.edit("break", |font| {
        for name in ["B", "A"] {
            let mut g = font.glyph_mut(name)?;
            if let Some(l) = g.layers.iter_mut().find(|l| l.id == "m02") {
                l.shapes.push(glyphcraft_model::Shape::Path(glyphcraft_model::Path::rect(0.0, 0.0, 10.0, 10.0)));
            }
        }
        Ok(())
    })
    .unwrap();
    let dir = scratch("interp-report");
    let (pdf, html) = (dir.join("report.pdf"), dir.join("report.html"));
    let r = run(&mut s, "audit.interpolationReport", json!({"pdf": pdf, "html": html}));
    let glyphs: Vec<&str> = r["glyphs"].as_array().unwrap().iter().filter_map(|g| g["glyph"].as_str()).collect();
    assert_eq!(glyphs, ["A", "B"], "font order: {r}");
    assert_eq!(r["pages"], 2);
    assert_eq!(r["files"].as_array().unwrap().len(), 2);
    assert!(r["report"]["results"].as_array().unwrap().iter().any(|x| x["check"] == "check.variations.pathCount"), "the check's findings come back");
    let text = std::fs::read_to_string(&html).unwrap();
    assert_eq!(text.matches("<section").count(), 2);
    assert!(text.contains("Bold") && text.contains("do not interpolate"), "the halfway drawing explains why it is missing");
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));
    let refused = s.execute("audit.interpolationReport", &json!({"pdf": pdf, "noClobber": true}));
    assert!(refused.is_err(), "noClobber keeps the earlier report");
    assert!(s.execute("audit.interpolationReport", &json!({"format": "svg"})).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `masters` narrows the glyph checks too, and their results name the master of their layer.
#[test]
fn a_master_filter_narrows_the_results_of_glyph_checks() {
    let mut s = Session::with_document();
    two_masters(&mut s);
    let default = s.font().unwrap().default_master().unwrap().id.clone();
    s.edit("width", |font| {
        let mut g = font.glyph_mut("A")?;
        if let Some(l) = g.layers.iter_mut().find(|l| l.id == "m02") {
            l.width = -10.0;
        }
        Ok(())
    })
    .unwrap();
    let mut of = |master: &str| {
        run(&mut s, "audit.run", json!({"profile": "strict", "checks": ["check.metrics.negativeAdvance"], "masters": [master]}))["results"].clone()
    };
    assert_eq!(of(&default), json!([]));
    assert_eq!(of("m02")[0]["location"]["master"], "m02");
}

/// A result of a run on several files names the files its fix repairs, never the open document.
#[test]
fn a_result_on_a_family_of_files_names_its_files() {
    use glyphcraft_tables::patch::{PatchOptions, PatchValue, patch_table};
    let dir = scratch("family-fix");
    let (mut s, one) = exported(&dir, "One.ttf");
    let font = glyphcraft_tables::read(&std::fs::read(&one).unwrap(), 0).unwrap();
    let fields = vec![("underlinePosition".to_string(), PatchValue::Number(-333.0))];
    let other = patch_table(&font, &PatchOptions { table: *b"post", fields }).unwrap();
    let two = dir.join("Two.ttf");
    std::fs::write(&two, glyphcraft_tables::write(&other, &glyphcraft_tables::WriteOptions::default()).unwrap()).unwrap();
    let check = "check.family.underlineConsistency";
    let r = run(&mut s, "audit.run", json!({"target": [one, two], "profile": "strict", "checks": [check]}));
    let fix = &results(&r)[0]["fix"];
    assert_eq!(fix["params"], json!({"target": [one, two], "profile": "strict", "checks": [check]}), "{fix}");
    // The call does what it says.
    let mut p = fix["params"].clone();
    p["safeOnly"] = json!(false);
    p["inPlace"] = json!(true);
    let fixed = run(&mut s, "audit.fix", p);
    assert!(results(&fixed["remaining"]).is_empty(), "{fixed}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The fix of a compiled instance's result on a source file names no layer, since the result does
/// not, and can be run as given.
#[test]
fn the_fix_of_a_compiled_result_on_a_source_file_can_be_run() {
    let dir = scratch("source-fix");
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb", "unicodes": [0x301], "width": 300}));
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["acutecomb"], "category": "Mark", "subCategory": "Spacing Combining"}));
    let path = dir.join("Marks.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let r = run(&mut s, "audit.run", json!({"target": path, "profile": "strict", "checks": ["check.metrics.markWidths"], "glyphs": ["acutecomb"]}));
    let found = results(&r).iter().find(|x| x["location"]["glyph"] == "acutecomb").unwrap_or_else(|| panic!("{r}"));
    let mut p = found["fix"]["params"].clone();
    assert!(p.get("layers").is_none(), "{p}");
    p["dryRun"] = json!(true);
    let plan = run(&mut s, "audit.fix", p);
    assert_eq!(plan["planned"][0]["command"], "spacing.setWidth", "{plan}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_outlines_names_the_glyphs_examined_in_files() {
    let dir = scratch("examined");
    let (_, one) = exported(&dir, "One.ttf");
    let two = dir.join("Two.ttf");
    std::fs::copy(&one, &two).unwrap();
    // No document is open, and only the glyphs selected are examined.
    let mut s = Session::new();
    for target in [json!([one, two]), json!(one), json!(dir)] {
        let r = run(&mut s, "audit.checkOutlines", json!({"target": target, "glyphs": ["A", "B"], "skipGlyphs": ["B"]}));
        assert_eq!((&r["examined"], &r["skipped"]), (&json!(["A"]), &json!(["B"])), "{target}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every problem is listed, however many glyphs have it, and the glyphs without problems are those
/// of the selection.
#[test]
fn check_interpolation_lists_every_problem_and_the_other_glyphs_selected() {
    use glyphcraft_model::{Glyph, Layer, Path, Shape};
    let mut s = Session::with_document();
    two_masters(&mut s);
    let small = || Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0));
    let big = |grow: f64| Shape::Path(Path::rect(200.0, 0.0, 500.0 + grow, 300.0 + grow));
    s.edit("setup", |font| {
        let first = font.default_master()?.id.clone();
        for i in 0..101 {
            let mut g = Glyph::new(format!("turned.{i}"));
            let mut a = Layer::new(&first, 600.0);
            a.shapes = vec![small(), big(0.0)];
            let mut b = Layer::new("m02", 600.0);
            b.shapes = vec![big(20.0), small()];
            g.layers = vec![a, b];
            font.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "audit.checkInterpolation", json!({"showAll": true}));
    assert_eq!(results(&r).iter().filter(|x| x["check"] == "check.variations.contourOrder").count(), 101, "{}", r["summary"]);
    let clean = r["glyphsWithoutProblems"].as_array().unwrap();
    assert!(clean.contains(&json!("A")) && !clean.contains(&json!("turned.0")), "{clean:?}");
    let r = run(&mut s, "audit.checkInterpolation", json!({"showAll": true, "glyphs": ["A", "turned.0"]}));
    assert_eq!(r["glyphsWithoutProblems"], json!(["A"]));
}

/// The `format` of every font a run on the open document read.
fn formats(r: &Value) -> Vec<&str> {
    r["target"]["fonts"].as_array().unwrap().iter().map(|f| f["format"].as_str().unwrap()).collect()
}

/// A source is compiled in the formats the selected checks read, and each check reads one of them.
#[test]
fn a_source_is_compiled_as_cff_only_for_the_checks_that_need_it() {
    const CFF: &str = "check.hinting.forceBold";
    const TRUETYPE: &str = "check.hinting.gasp";
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let mut audit = |checks: &[&str]| run(&mut s, "audit.run", json!({"profile": "strict", "checks": checks, "includePassed": true}));

    let r = audit(&[TRUETYPE]);
    assert_eq!(formats(&r), ["source", "ttf"], "no CFF compile without a check that needs it");
    let r = audit(&[CFF]);
    assert_eq!(formats(&r), ["source", "otf"], "no TrueType compile without a check that reads it");
    assert_eq!(check(&r, CFF).unwrap()["status"], "pass", "{r}");

    let r = audit(&[TRUETYPE, CFF]);
    assert_eq!(formats(&r), ["source", "ttf", "otf"]);
    for id in [TRUETYPE, CFF] {
        let c = check(&r, id).unwrap();
        assert!(c["status"] != "skipped" && c.get("skippedLayers").is_none(), "each check reads its own format only: {c}");
    }
}

/// The family checks of CFF values compare the instances compiled as CFF, the others each instance once.
#[test]
fn family_checks_that_need_cff_run_on_the_instances_of_a_source() {
    const CFF: &str = "check.family.blueScaleAndShift";
    const ANY: &str = "check.family.codepointCoverage";
    let (mut s, dir) = two_masters_edited("family-cff", str::to_string);
    let mut audit = |checks: &[&str]| run(&mut s, "audit.run", json!({"profile": "strict", "checks": checks, "includePassed": true}));
    let r = audit(&[CFF]);
    let read = formats(&r);
    assert!(read.len() > 2 && read.iter().skip(1).all(|f| *f == "otf"), "{read:?}");
    assert_eq!(check(&r, CFF).unwrap()["status"], "pass", "{r}");
    let r = audit(&[CFF, ANY]);
    for id in [CFF, ANY] {
        assert_ne!(check(&r, id).unwrap()["status"], "skipped", "{r}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A check the selection leaves nothing to read is skipped, not passed.
#[test]
fn a_check_with_nothing_to_read_is_not_counted_as_passed() {
    const OVERLAP: &str = "check.outlines.overlap";
    let mut s = Session::with_document();
    let r = run(&mut s, "audit.run", json!({"checks": [OVERLAP], "glyphs": ["no-such-glyph"]}));
    assert_eq!((&r["summary"]["passed"], &r["summary"]["skipped"]), (&json!(0), &json!(1)), "{r}");
    let c = check(&r, OVERLAP).unwrap();
    assert!(c["status"] == "skipped" && c["reason"].is_string(), "{c}");
}
