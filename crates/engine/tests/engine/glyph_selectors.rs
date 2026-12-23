//! The shared glyph selector's `/CID` and `re:` items, the `cid` and `fd` columns of
//! `font.listGlyphs`, `font.reportMetrics` on a source (H.cli.10), and one table of glyph lists read
//! by every whole-font command (P12.cli.10).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-selectors-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn listed(r: &Value, key: &str) -> Vec<Value> {
    r["glyphs"].as_array().unwrap().iter().map(|g| g[key].clone()).collect()
}

#[test]
fn list_glyphs_reads_cids_font_dicts_and_name_patterns() {
    let dir = temp("cid");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({ "familyName": "Cid Sans" }));
    run(&mut s, "cid.convertToCid", json!({ "registry": "Test", "ordering": "Identity", "supplement": 0 }));
    let path = dir.join("Cid.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": path, "version": 3 }));

    let params = json!({ "columns": ["gid", "name", "cid", "fd"], "glyphs": ["/2-3", "re:[ab]"] });
    for p in [params.clone(), {
        let mut p = params.clone();
        p["font"] = json!(path);
        p
    }] {
        let r = run(&mut s, "font.listGlyphs", p);
        assert_eq!(listed(&r, "name"), [json!("A"), json!("B"), json!("a"), json!("b")], "{r}");
        assert_eq!(listed(&r, "cid")[..2], [json!(2), json!(3)]);
        assert!(listed(&r, "fd").iter().all(|fd| fd == &json!(0)), "{r}");
    }
    let one = run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "glyphs": "cid2", "excludeGlyphs": "re:.*" }));
    assert!(listed(&one, "name").is_empty(), "every glyph but .notdef is excluded, and .notdef was not chosen");
    let overlapping = run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "glyphs": "/3-4,/2-5,cid3,/2-3,B" }));
    assert_eq!(listed(&overlapping, "name"), [json!("A"), json!("B"), json!("C"), json!("D")], "each glyph once: {overlapping}");
    let backwards = run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "glyphs": "/3-2" }));
    assert_eq!(listed(&backwards, "name"), [json!("A"), json!("B")], "a range reads the same from either end");
    for bad in ["/x", "/9999", "re:("] {
        assert!(s.execute("font.listGlyphs", &json!({ "glyphs": bad })).is_err(), "{bad}");
    }

    // An ordinary font has no CIDs: the column is null and CID items are refused.
    let mut plain = Session::with_document();
    let r = run(&mut plain, "font.listGlyphs", json!({ "columns": ["cid", "fd"], "glyphs": "re:[A-C]" }));
    assert_eq!(listed(&r, "cid"), [Value::Null, Value::Null, Value::Null]);
    let e = plain.execute("font.listGlyphs", &json!({ "glyphs": "/1" })).unwrap_err().to_string();
    assert!(e.contains("CID-keyed"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn report_metrics_compiles_a_source_in_memory() {
    let dir = temp("source");
    let mut s = Session::with_document();
    let path = dir.join("Untitled.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let r = run(&mut s, "font.reportMetrics", json!({ "font": path, "format": "json", "glyphs": "re:A|B" }));
    assert_eq!(listed(&r, "name"), [json!("A"), json!("B")], "{r}");
    assert_eq!(r["glyphs"][0]["advance"], json!(600.0));
    assert!(s.execute("font.reportMetrics", &json!({ "font": path, "face": 1 })).is_err(), "a source has no faces");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Only .notdef cannot be excluded: the first glyph of a font without one can.
#[test]
fn the_first_glyph_of_a_font_without_notdef_can_be_excluded() {
    let mut s = Session::with_document();
    let kept = run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "excludeGlyphs": "*" }));
    assert_eq!(listed(&kept, "name"), [json!(".notdef")]);
    s.edit("fixture", |f| {
        f.glyphs.retain(|g| g.name != ".notdef");
        Ok(())
    })
    .unwrap();
    let all = listed(&run(&mut s, "font.listGlyphs", json!({ "columns": ["name"] })), "name");
    let rest = listed(&run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "excludeGlyphs": [all[0]] })), "name");
    assert_eq!(rest, all[1..]);
}

/// A document with a rectangle in A, B, C and D, each of its own width.
fn drawn() -> Session {
    let mut s = Session::with_document();
    for (glyph, x) in [("A", 100), ("B", 150), ("C", 200), ("D", 250)] {
        let nodes = json!([{"x": 0, "y": 0}, {"x": x, "y": 0}, {"x": x, "y": 700}, {"x": 0, "y": 700}]);
        run(&mut s, "path.addPath", json!({ "glyph": glyph, "nodes": nodes }));
    }
    s
}

fn names(v: &Value) -> Vec<String> {
    v.as_array().unwrap_or_else(|| panic!("a list: {v}")).iter().map(|n| n.as_str().unwrap().to_string()).collect()
}

/// The names of the glyphs of the compiled font or source at `path`, `.notdef` left out.
fn glyphs_in(path: &std::path::Path) -> Vec<String> {
    let r = run(&mut Session::new(), "font.listGlyphs", json!({ "font": path, "columns": ["name"] }));
    listed(&r, "name").iter().map(|n| n.as_str().unwrap().to_string()).filter(|n| n != ".notdef").collect()
}

/// The first glyph ids of a new font are .notdef and space, then A.
const LISTS: [&str; 12] = [
    "A,C",
    "A C",
    "2 gid4",
    "U+0041,U+0043",
    "re:[AC]",
    "re:A re:C",
    "A..C -B",
    "2-4 -B",
    "4-2 -3",
    "U+0041-0043 -U+0042",
    "gid2..C -re:B",
    "* -B -D..z -space",
];

/// The parameters of one entry of [`LISTS`]: the words with a hyphen before them are excluded.
fn lists(entry: &str) -> (Vec<&str>, Vec<&str>) {
    let (exclude, include): (Vec<&str>, Vec<&str>) = entry.split(' ').partition(|w| w.starts_with('-'));
    (include, exclude.into_iter().map(|w| w.get(1..).unwrap()).collect())
}

#[test]
fn every_whole_font_command_reads_the_same_glyph_lists() {
    let dir = temp("table");
    let mut s = drawn();
    let (ttf, otf, ufo) = (dir.join("T.ttf"), dir.join("T.otf"), dir.join("T.ufo"));
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    run(&mut s, "file.exportStatic", json!({ "destination": otf, "outlines": "cff", "timestamp": 0 }));
    run(&mut s, "file.saveAs", json!({ "path": ufo }));
    for font in [&ttf, &otf, &ufo] {
        let order = run(&mut s, "font.listGlyphs", json!({ "font": font, "columns": ["name"] }));
        assert_eq!(listed(&order, "name")[..6], [".notdef", "space", "A", "B", "C", "D"].map(Value::from), "{}", font.display());
    }
    let want = ["A".to_string(), "C".to_string()];
    let kept = |mut names: Vec<String>| {
        names.retain(|n| n != ".notdef");
        names
    };
    for entry in LISTS {
        let (include, exclude) = lists(entry);
        let with = |mut p: Value| {
            p["glyphs"] = json!(include);
            if !exclude.is_empty() {
                p["excludeGlyphs"] = json!(exclude);
            }
            p
        };
        for font in [&ttf, &otf, &ufo] {
            let what = format!("`{entry}` in {}", font.display());
            for id in ["font.listGlyphs", "font.reportMetrics"] {
                let r = run(&mut s, id, with(json!({ "font": font })));
                assert_eq!(kept(names(&json!(listed(&r, "name")))), want, "{id} {what}");
            }
            // The rectangles are turned round, so the commands that change glyphs name them.
            let extension = font.extension().unwrap().to_str().unwrap();
            let out = dir.join(format!("Out.{extension}"));
            let r = run(&mut s, "outlines.correctDirection", with(json!({ "input": font, "flavour": "reverse", "output": out })));
            assert_eq!(kept(names(&r["changed"])), want, "outlines.correctDirection {what}");
            run(&mut s, "font.transform", with(json!({ "font": font, "scale": 2, "output": out })));
            let moved = run(&mut s, "font.listGlyphs", json!({ "font": out, "columns": ["name", "bbox"], "glyphs": "A..D" }));
            let right: Vec<f64> = moved["glyphs"].as_array().unwrap().iter().map(|g| g["bounds"][2].as_f64().unwrap()).collect();
            assert_eq!(right, [200.0, 150.0, 400.0, 250.0], "font.transform {what}");
            run(&mut s, "hints.remove", with(json!({ "input": font, "output": out })));
        }
        for font in [&ttf, &otf] {
            let what = format!("`{entry}` in {}", font.display());
            let out = dir.join("Kept.ttf");
            run(&mut s, "font.convert", with(json!({ "input": font, "to": "ttf", "output": out })));
            assert_eq!(glyphs_in(&out), want, "font.convert {what}");
            let out = dir.join("Merged").with_extension(font.extension().unwrap());
            // One of the fonts has to give `.notdef`.
            let notdef = json!({ "path": font, "glyphs": ".notdef" });
            run(&mut s, "font.merge", json!({ "fonts": [with(json!({ "path": font })), notdef], "output": out }));
            assert_eq!(glyphs_in(&out), want, "font.merge {what}");
        }
        let hinted = run(&mut s, "autohint.ps.runFont", with(json!({ "font": otf, "dryRun": true })));
        let mut touched: Vec<String> = Vec::new();
        for list in ["hinted", "skipped"] {
            touched.extend(hinted[list].as_array().unwrap().iter().map(|h| h["glyph"].as_str().unwrap().to_string()));
        }
        touched.sort();
        assert_eq!(kept(touched), want, "autohint.ps.runFont `{entry}`: {hinted}");
        for font in [&ttf, &ufo] {
            let proof =
                run(&mut s, "font.proof", with(json!({ "fonts": [font], "layout": "palette", "format": "svg", "outputDir": dir.join("proof") })));
            let page = proof["proofs"][0]["files"][0].as_str().unwrap();
            let svg = std::fs::read_to_string(page).unwrap();
            let shown = svg.split("data-glyph=\"").skip(1).map(|rest| rest.split('"').next().unwrap().to_string()).collect();
            assert_eq!(kept(shown), want, "font.proof `{entry}` in {}", font.display());
        }
    }
    // The subsetter's exclusion reads the same items, on both kinds of file.
    for (font, out) in [(&ttf, dir.join("S.ttf")), (&ufo, dir.join("S.ufo"))] {
        let keep = json!({ "glyphs": ["A", "B", "C", "D"], "excludeGlyphs": "U+0042-0042 gid5" });
        run(&mut s, "font.subset", json!({ "font": font, "keep": keep, "glyphNames": true, "output": out }));
        assert_eq!(glyphs_in(&out), want, "font.subset {}", font.display());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unknown_items_follow_the_rule_of_the_command() {
    let dir = temp("unknown");
    let mut s = drawn();
    let (ttf, otf, ufo) = (dir.join("T.ttf"), dir.join("T.otf"), dir.join("T.ufo"));
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    run(&mut s, "file.exportStatic", json!({ "destination": otf, "outlines": "cff", "timestamp": 0 }));
    run(&mut s, "file.saveAs", json!({ "path": ufo }));
    let out = dir.join("Out.ttf");
    let source_out = dir.join("Out.ufo");
    for list in ["A nosuch", "A,99999", "A,U+4E00", "A,/7", "A..nosuch", "A-C", "re:("] {
        for (id, p) in [
            ("font.listGlyphs", json!({ "font": ttf })),
            ("font.reportMetrics", json!({ "font": ttf })),
            ("hints.remove", json!({ "input": ttf, "output": out })),
            ("font.convert", json!({ "input": ttf, "to": "ttf", "output": out })),
            ("font.transform", json!({ "font": ttf, "scale": 2, "output": out })),
            ("font.transform", json!({ "font": ufo, "scale": 2, "output": source_out })),
            ("outlines.roundCoordinates", json!({ "input": ttf, "output": out })),
            ("outlines.roundCoordinates", json!({ "input": ufo, "output": source_out })),
            ("autohint.ps.runFont", json!({ "font": otf, "output": out })),
        ] {
            let mut p = p;
            p["glyphs"] = json!(list);
            let e = s.execute(id, &p).map(|r| r.to_string()).expect_err(&format!("{id} {p}")).to_string();
            assert!(e.contains("`glyphs`"), "{id} {p}: the message names the parameter: {e}");
            assert!(!out.exists() && !source_out.exists(), "{id} {p}: nothing is written");
        }
    }
    // The proof reads A-C as a range of names; the others are refused, or listed in the error log.
    let proof = |list: &str| json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "glyphs": list, "outputDir": dir.join("proof") });
    run(&mut s, "font.proof", proof("A-C"));
    assert!(s.execute("font.proof", &proof("A nosuch")).is_err());
    let mut logged = proof("A nosuch 99999");
    logged["errorLog"] = json!(dir.join("proof.log"));
    let r = run(&mut s, "font.proof", logged);
    assert_eq!(r["skipped"].as_array().unwrap().len(), 2, "{r}");
    // Leaving out a glyph the font lacks is a warning to the autohinter.
    let r = run(&mut s, "autohint.ps.runFont", json!({ "font": otf, "dryRun": true, "excludeGlyphs": ["nosuch"] }));
    assert!(names(&r["warnings"]).iter().any(|w| w.contains("nosuch")), "{r}");
    // A pattern that matches nothing picks no glyph; it does not stand for every glyph.
    let r = run(&mut s, "outlines.correctDirection", json!({ "input": ttf, "flavour": "reverse", "glyphs": "re:nosuch.*", "output": out }));
    assert_eq!(r["changed"], json!([]), "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_cid_keyed_font_is_selected_by_cid_in_every_command() {
    let dir = temp("cidfont");
    let mut s = drawn();
    run(&mut s, "cid.convertToCid", json!({ "registry": "Test", "ordering": "Identity", "supplement": 0 }));
    let otf = dir.join("Cid.otf");
    run(&mut s, "font.compile", json!({ "formats": ["otf"], "destination": otf }));
    // The CIDs of A and C, as the listing gives them.
    let all = run(&mut s, "font.listGlyphs", json!({ "font": otf, "columns": ["gid", "cid", "unicodes"], "glyphs": "U+0041,U+0043" }));
    let cids = listed(&all, "cid");
    let list = format!("/{},cid{}", cids[0], cids[1]);
    let gids = listed(&all, "gid");
    for p in [json!({ "glyphs": list }), json!({ "glyphs": format!("/{}-/{}", cids[0], cids[1]), "excludeGlyphs": "U+0042" })] {
        let with = |mut base: Value| {
            for (k, v) in p.as_object().unwrap() {
                base[k] = v.clone();
            }
            base
        };
        for id in ["font.listGlyphs", "font.reportMetrics"] {
            let r = run(&mut s, id, with(json!({ "font": otf })));
            assert_eq!(listed(&r, "gid"), gids, "{id} {p}");
        }
        let out = dir.join("Out.otf");
        let r = run(&mut s, "outlines.correctDirection", with(json!({ "input": otf, "flavour": "reverse", "output": out })));
        assert_eq!(r["changed"].as_array().unwrap().len(), 2, "outlines.correctDirection {p}: {r}");
        let r = run(&mut s, "font.transform", with(json!({ "font": otf, "translate": [10, 0], "output": out })));
        assert_eq!(r["glyphsChanged"], json!(2), "font.transform {p}: {r}");
        run(&mut s, "font.convert", with(json!({ "input": otf, "to": "otf", "output": out })));
        let made = run(&mut s, "font.listGlyphs", json!({ "font": out, "columns": ["gid"] }));
        assert_eq!(listed(&made, "gid").len(), 3, "font.convert {p}: .notdef and the two");
        run(&mut s, "hints.remove", with(json!({ "input": otf, "output": out })));
        let r = run(&mut s, "autohint.ps.runFont", with(json!({ "font": otf, "dryRun": true })));
        let touched = r["hinted"].as_array().unwrap().len() + r["skipped"].as_array().unwrap().len();
        assert_eq!(touched, 2, "autohint.ps.runFont {p}: {r}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
