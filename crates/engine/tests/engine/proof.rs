//! `font.proof` on a font built in code: page count, glyphs per page and glyph order of the SVG
//! sheets, the single file of a PDF proof, and the structure of the HTML specimen.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font with `A`, `O` and `B` drawn, exported as TrueType into a fresh folder.
fn font(tag: &str) -> (PathBuf, PathBuf) {
    exported(tag, false)
}

/// As [`font`], with only `.notdef` and the three drawn glyphs: a new font's empty starter glyphs left out.
fn drawn_font(tag: &str) -> (PathBuf, PathBuf) {
    exported(tag, true)
}

fn exported(tag: &str, drawn_only: bool) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-proof-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "O", "nodes": rect(80.0, 0.0, 500.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(70.0, 0.0, 520.0, 700.0)}));
    if drawn_only {
        s.edit("drawn only", |font| {
            font.glyphs.retain(|g| [".notdef", "A", "B", "O"].contains(&g.name.as_str()));
            Ok(())
        })
        .unwrap();
    }
    let ttf = dir.join("Proof.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    for source in ["Proof.glyphcraft", "Proof.ufo"] {
        run(&mut s, "file.saveAs", json!({ "path": dir.join(source) }));
    }
    (dir, ttf)
}

fn files(result: &Value) -> Vec<PathBuf> {
    result["proofs"][0]["files"].as_array().unwrap().iter().map(|f| PathBuf::from(f.as_str().unwrap())).collect()
}

/// The `data-glyph` names of a page, in document order.
fn shown(svg: &str) -> Vec<String> {
    svg.split("data-glyph=\"").skip(1).map(|rest| rest.split('"').next().unwrap().to_string()).collect()
}

fn glyph_order(s: &mut Session, ttf: &Path) -> Vec<String> {
    let mut order = Vec::new();
    for page in files(&run(
        s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "outline", "format": "svg", "outputDir": ttf.parent().unwrap().join("order") }),
    )) {
        order.extend(shown(&std::fs::read_to_string(page).unwrap()));
    }
    order
}

#[test]
fn proof_svg_pages_follow_glyph_order_and_glyphs_per_page() {
    let (dir, ttf) = font("svg");
    let mut s = Session::new();
    let order = glyph_order(&mut s, &ttf);
    assert!(order.len() >= 4, "notdef and the three drawn glyphs: {order:?}");
    for name in ["A", "B", "O"] {
        assert!(order.iter().any(|n| n == name), "{name} in {order:?}");
    }

    // Two glyphs per page: ceil(n / 2) pages, every glyph once, in glyph order.
    let out = dir.join("palette");
    let result = run(&mut s, "font.proof", json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "glyphsPerPage": 2, "outputDir": out }));
    let pages = files(&result);
    assert_eq!(result["proofs"][0]["pages"], pages.len());
    let mut seen = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        assert!(page.file_name().unwrap().to_string_lossy().starts_with("Proof.proof-"), "{}", page.display());
        let svg = std::fs::read_to_string(page).unwrap();
        assert!(svg.starts_with("<?xml") && svg.trim_end().ends_with("</svg>"));
        let names = shown(&svg);
        assert!(!names.is_empty() && names.len() <= 4, "page {i} shows {names:?}");
        seen.extend(names);
    }
    assert_eq!(seen, order, "the palette shows every glyph once, in glyph order");

    // A selection with a range, an exclusion and a name sort.
    let result = run(
        &mut s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "glyphs": "A,B,O", "excludeGlyphs": ["B"], "sort": "name", "glyphsPerPage": 156, "outputDir": dir.join("picked") }),
    );
    let pages = files(&result);
    assert_eq!(pages.len(), 1);
    assert_eq!(shown(&std::fs::read_to_string(&pages[0]).unwrap()), vec!["A", "O"]);

    // The waterfall embeds the font and sets text in it.
    let result = run(
        &mut s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "waterfall", "format": "svg", "text": "AOB", "outputDir": dir.join("waterfall") }),
    );
    let svg = std::fs::read_to_string(&files(&result)[0]).unwrap();
    assert!(svg.contains("@font-face") && svg.contains("data:font/ttf;base64,"));
    assert_eq!(svg.matches("class=\"s\"").count(), 12, "one line per default waterfall size");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_pdf_is_one_file_holding_every_page() {
    let (dir, ttf) = font("pdf");
    let mut s = Session::new();
    let order = glyph_order(&mut s, &ttf);
    // PDF is the default format.
    let result = run(&mut s, "font.proof", json!({ "fonts": [ttf], "layout": "outline", "outputDir": dir.join("pdf") }));
    assert_eq!(result["proofs"][0]["format"], "pdf");
    assert_eq!(result["proofs"][0]["pages"], order.len(), "one outline page per glyph");
    let written = files(&result);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].file_name().unwrap().to_string_lossy(), "Proof.proof.pdf");
    let pdf = std::fs::read(&written[0]).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    let pages = pdf.windows(12).filter(|w| w.starts_with(b"/Type /Page") && w[11] != b's').count();
    assert_eq!(pages, order.len());
    for name in &order {
        assert!(pdf.windows(name.len() + 8).any(|w| w == format!("/Name ({name})").as_bytes()), "{name} is marked in the file");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_html_embeds_woff2_with_sample_charset_and_controls() {
    let (dir, ttf) = font("html");
    let mut s = Session::new();
    let out = dir.join("Proof.html");
    let result = run(&mut s, "font.proof", json!({ "fonts": [ttf], "layout": "palette", "format": "html", "output": out, "text": "AOB" }));
    assert_eq!(result["proofs"][0]["pages"], 1);
    let html = std::fs::read_to_string(&out).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("src:url(data:font/woff2;base64,d09GMg"), "the font is embedded as WOFF2 (`wOF2` in Base64)");
    assert!(html.contains("id=\"sample\"") && html.contains(">AOB</div>"));
    for cp in ["U+0041", "U+0042", "U+004F"] {
        assert!(html.contains(&format!("data-codepoint=\"{cp}\"")), "{cp} in the character set");
    }
    assert!(html.contains("id=\"sizes\"") && html.contains("id=\"waterfall\""));
    assert!(!html.contains("<script"), "the page carries no script");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_refusals_write_nothing() {
    let (dir, ttf) = font("refuse");
    let mut s = Session::new();
    let out = dir.join("out");
    for bad in [
        json!({ "fonts": [ttf], "layout": "features", "format": "svg", "features": ["smcp"], "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "features": ["kern"], "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "sort": "lookup", "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "synopsis", "format": "svg", "hide": ["sparkles"], "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "glyphs": ["nope"], "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "show": ["em-box"], "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "baseline": -120, "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "hints", "format": "svg", "settings": { "noSuchSetting": 1 }, "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "digi", "format": "svg", "panels": [{ "index": 1, "show": ["sparkles"] }], "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "html", "header": false, "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "inPlace": true }),
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "size": 1.0e9, "outputDir": out }),
        json!({ "fonts": [ttf], "layout": "outline", "format": "svg", "location": { "wght": 400 }, "outputDir": out }),
    ] {
        assert!(s.execute("font.proof", &bad).is_err(), "{bad}");
    }
    assert!(!out.exists(), "a refused proof writes nothing");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_proof_whose_log_or_output_cannot_be_kept_writes_nothing() {
    let (dir, ttf) = font("log");
    let second = dir.join("Second.ttf");
    std::fs::copy(&ttf, &second).unwrap();
    let mut s = Session::new();
    let (out, log) = (dir.join("out"), dir.join("errors.log"));
    std::fs::write(&log, "kept").unwrap();
    let kept = [std::fs::read(&ttf).unwrap(), std::fs::read(&second).unwrap()];
    for bad in [
        json!({ "fonts": [ttf], "layout": "palette", "errorLog": log, "noClobber": true, "outputDir": out }),
        // The log is not written over a font, nor the proof of a set over its second font.
        json!({ "fonts": [ttf], "layout": "palette", "errorLog": ttf, "outputDir": out }),
        json!({ "fonts": [ttf, second], "layout": "compare", "output": second }),
        json!({ "fonts": [ttf], "layout": "palette", "output": dir.join("one.pdf"), "errorLog": dir.join("one.pdf") }),
    ] {
        assert!(s.execute("font.proof", &bad).is_err(), "{bad}");
        assert!(!out.exists() && !dir.join("one.pdf").exists(), "{bad} wrote a file");
    }
    assert_eq!(std::fs::read(&log).unwrap(), b"kept");
    assert_eq!([std::fs::read(&ttf).unwrap(), std::fs::read(&second).unwrap()], kept);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_document_proof_without_an_output_writes_its_error_log() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-proof-doclog-{}", std::process::id()));
    let log = dir.join("logs").join("errors.log");
    let mut s = Session::with_document();
    let r = run(&mut s, "font.proof", json!({ "document": true, "layout": "palette", "glyphs": ["A", "Zzz"], "errorLog": log }));
    assert!(r["proofs"][0]["dataBase64"].is_string(), "{r}");
    assert_eq!(r["skipped"].as_array().unwrap().len(), 1, "{r}");
    assert!(std::fs::read_to_string(&log).unwrap().contains("no glyph `Zzz`"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_proof_is_never_written_over_an_open_document() {
    let (dir, _) = font("over-source");
    let source = dir.join("Proof.glyphcraft");
    let before = std::fs::read(&source).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": source }));
    for key in ["output", "errorLog"] {
        let mut p = json!({ "document": true, "layout": "palette" });
        p[key] = json!(source);
        let e = s.execute("font.proof", &p).unwrap_err().to_string();
        assert!(e.contains("open document"), "{key}: {e}");
        assert_eq!(std::fs::read(&source).unwrap(), before, "{key}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_document_proof_takes_ranges_of_the_documents_names() {
    let mut s = Session::with_document();
    // Compiled under other names than the document's.
    for name in ["a-cy", "be-cy"] {
        run(&mut s, "glyph.newGlyph", json!({ "name": name }));
    }
    let r = run(&mut s, "font.proof", json!({ "document": true, "layout": "outline", "glyphs": ["a-cy..be-cy"] }));
    assert!(r["proofs"][0]["pages"].as_u64().unwrap() >= 2, "{r}");
}

#[test]
fn a_cid_layout_counts_the_glyphs_of_its_ranges() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-proof-cidrange-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let layout = dir.join("pages.txt");
    // 200,000 names from five short lines; the file is read before the fonts are.
    std::fs::write(&layout, "0-39999\n".repeat(5)).unwrap();
    let mut s = Session::new();
    let e = s.execute("font.proof", &json!({ "fonts": [dir.join("none.ttf")], "layout": "palette", "cidLayout": layout })).unwrap_err().to_string();
    assert!(e.contains("names more than"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_compare_writes_one_file_for_the_font_set_and_settings_are_listed() {
    let (dir, ttf) = font("compare");
    let mut s = Session::new();
    let out = dir.join("set.pdf");
    let result = run(&mut s, "font.proof", json!({ "fonts": [ttf, ttf], "layout": "compare", "output": out, "black": true }));
    assert_eq!(result["proofs"].as_array().unwrap().len(), 1, "one proof for the whole set");
    assert_eq!(result["proofs"][0]["pages"], 1);
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF-"));

    let digi = run(
        &mut s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "digi", "format": "svg", "metrics": "both", "baseline": -100,
                "settings": { "emboxColorRGB": [1, 0, 0] }, "panels": [{ "index": 1, "settings": { "drawPoint_PointLabels": false } }],
                "outputDir": dir.join("digi") }),
    );
    let pages = files(&digi);
    assert_eq!(pages.len(), glyph_order(&mut s, &ttf).len(), "one page per glyph");
    let page = std::fs::read_to_string(&pages[1]).unwrap();
    assert!(page.contains("stroke=\"#ff0000\""), "the em box takes the colour setting");
    assert!(page.contains("T = ") && page.contains("L = "), "both metrics are printed");

    let listed = run(&mut s, "font.proof", json!({ "listSettings": true }));
    let names: Vec<&str> = listed["settings"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"hintColorRGB") && names.contains(&"drawGlyph_EMBox"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_spot_layouts_take_show_hide_and_header() {
    let (dir, ttf) = font("spot");
    let mut s = Session::new();
    let synopsis = run(
        &mut s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "synopsis", "format": "svg", "show": ["em-box"], "hide": "name,numeric-labels", "header": false,
                "outputDir": dir.join("synopsis") }),
    );
    let pages = files(&synopsis);
    assert_eq!(pages.len(), 1);
    let page = std::fs::read_to_string(&pages[0]).unwrap();
    assert_eq!(shown(&page), glyph_order(&mut s, &ttf), "every glyph in glyph order");
    // The SVG's <title> metadata still names the page; no drawn line does.
    assert!(!page.lines().any(|l| l.contains("page 1 of") && !l.starts_with("<title>")), "no title line");

    let cmap = run(
        &mut s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "cmap", "format": "svg", "glyphs": ["O", "B", "A"], "outputDir": dir.join("cmap") }),
    );
    let page = std::fs::read_to_string(&files(&cmap)[0]).unwrap();
    assert_eq!(shown(&page), ["A", "B", "O"], "code-point order");

    let digi = run(
        &mut s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "digi", "format": "svg", "glyphs": ["A"], "panels": [{ "index": 1, "hide": ["points", "handles", "point-labels"] }],
                "outputDir": dir.join("digi") }),
    );
    assert_eq!(files(&digi).len(), 1);

    // A font without layout features has nothing for the features layout.
    assert!(s.execute("font.proof", &json!({ "fonts": [ttf], "layout": "features", "format": "svg", "outputDir": dir.join("features") })).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_layout_options_change_the_pages_and_wrong_layouts_refuse() {
    let (dir, ttf) = drawn_font("options");
    let mut s = Session::new();
    let pages = |s: &mut Session, extra: Value, name: &str| -> usize {
        let mut p = json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "size": 200, "outputDir": dir.join(name) });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        run(s, "font.proof", p)["proofs"][0]["pages"].as_u64().unwrap() as usize
    };
    let plain = pages(&mut s, json!({}), "plain");
    assert!(pages(&mut s, json!({ "margins": [36, 200, 36, 200] }), "margins") > plain, "wide margins leave room for fewer glyphs");

    // A page per line of a layout file: names, and a CID range written as numbers.
    let layout = dir.join("pages.txt");
    std::fs::write(&layout, "A B # first page\n\nO\n").unwrap();
    let grouped =
        run(&mut s, "font.proof", json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "cidLayout": layout, "outputDir": dir.join("cid") }));
    assert_eq!(grouped["proofs"][0]["pages"], 2);
    assert_eq!(shown(&std::fs::read_to_string(&files(&grouped)[0]).unwrap()), ["A", "B"]);

    // errorLog turns a missing glyph into a line of the log.
    let log = dir.join("errors.log");
    let lenient = run(
        &mut s,
        "font.proof",
        json!({ "fonts": [ttf], "layout": "palette", "format": "svg", "glyphs": ["A", "Zzz"], "errorLog": log, "outputDir": dir.join("lenient") }),
    );
    assert_eq!(shown(&std::fs::read_to_string(&files(&lenient)[0]).unwrap()), ["A"]);
    assert_eq!(lenient["skipped"].as_array().unwrap().len(), 1);
    assert!(std::fs::read_to_string(&log).unwrap().contains("no glyph `Zzz`"));

    // Each option is refused on a layout that cannot use it, and writes nothing.
    let out = dir.join("refused");
    for bad in [
        json!({ "layout": "palette", "vertical": true }),
        json!({ "layout": "palette", "units": 1000 }),
        json!({ "layout": "palette", "fitBbox": [0, 0, 1000, 1000] }),
        json!({ "layout": "outline", "fitBbox": [0, 0, 0, 1000] }),
        json!({ "layout": "waterfall", "scale": { "x": 2 } }),
        json!({ "layout": "palette", "format": "html", "margins": [10, 10, 10, 10] }),
        json!({ "layout": "palette", "margins": [10, 10, 10] }),
        json!({ "layout": "boxes", "baseline": "BASE" }),
        json!({ "layout": "palette", "pointLabels": ["colour"] }),
        json!({ "layout": "palette", "cidLayout": layout, "glyphs": ["A"] }),
        json!({ "layout": "waterfall", "precision": 2 }),
        json!({ "layout": "outline", "format": "pdf", "precision": 2 }),
        json!({ "layout": "outline", "precision": 7 }),
    ] {
        let mut p = json!({ "fonts": [ttf], "format": "svg", "outputDir": out });
        let (p_obj, bad_obj) = (p.as_object_mut().unwrap(), bad.as_object().unwrap());
        for (k, v) in bad_obj {
            p_obj.insert(k.clone(), v.clone());
        }
        assert!(s.execute("font.proof", &p).is_err(), "{bad}");
    }
    assert!(!out.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_text_features_and_language_apply_to_the_text_layouts_only() {
    let (dir, ttf) = font("textfeatures");
    let mut s = Session::new();
    let out = dir.join("text");
    let ok = json!({ "fonts": [ttf], "layout": "text", "text": "AB", "format": "pdf", "outputDir": out, "textFeatures": ["liga", "-kern", "salt=2"], "language": "tr" });
    run(&mut s, "font.proof", ok);
    for bad in [
        json!({"textFeatures": ["toolong"]}),
        json!({"textFeatures": ["-liga=1"]}),
        json!({"language": "not a tag!"}),
        json!({"layout": "synopsis", "language": "tr"}),
    ] {
        let mut p = json!({ "fonts": [ttf], "layout": "text", "format": "pdf", "outputDir": out });
        for (k, v) in bad.as_object().unwrap() {
            p[k] = v.clone();
        }
        assert!(s.execute("font.proof", &p).is_err(), "{p}");
    }
}

#[test]
fn proof_text_runs_set_each_run_at_its_own_size_and_refuse_text_with_runs() {
    let (dir, ttf) = font("runs");
    let mut s = Session::new();
    let base = |extra: Value| {
        let mut p = json!({ "fonts": [ttf], "layout": "text", "format": "svg", "outputDir": dir.join("runs") });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p
    };
    let runs = json!({ "runs": [{"text": "AB", "size": 24}, {"text": "OA", "size": 72, "features": ["-liga"], "language": "tr"}] });
    let result = run(&mut s, "font.proof", base(runs.clone()));
    let svg = std::fs::read_to_string(&files(&result)[0]).unwrap();
    assert_eq!(shown(&svg), ["A", "B", "O", "A"]);
    let mut both = runs;
    both["text"] = json!("AB");
    for bad in [both, json!({"runs": [{"size": 12}]}), json!({"runs": [{"text": "A", "size": 0}]}), json!({"runs": [{"text": "A", "extra": 1}]})] {
        assert!(s.execute("font.proof", &base(bad.clone())).is_err(), "{bad}");
    }
}

/// The `d` attribute of each glyph outline a page defines, in definition order.
fn path_defs(svg: &str) -> Vec<String> {
    svg.split("<path id=\"g").skip(1).filter_map(|rest| rest.split("d=\"").nth(1)).map(|d| d.split('"').next().unwrap().to_string()).collect()
}

#[test]
fn proof_text_runs_draw_with_their_own_font_from_an_open_document_or_a_file() {
    let (dir, ttf) = font("runfont");
    // The open document draws an A of its own; the file is a second font with another A.
    let mut s = Session::with_document();
    let rect = |x1: f64| json!([{"x": 10.0, "y": 0.0}, {"x": x1, "y": 0.0}, {"x": x1, "y": 500.0}, {"x": 10.0, "y": 500.0}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(90.0)}));
    let second = dir.join("Second.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": second, "timestamp": 0 }));
    let set = |font: &str| {
        let runs = json!([{"text": "A", "size": 40}, {"text": "A", "size": 40, "font": font}]);
        json!({ "fonts": [ttf], "layout": "text", "format": "svg", "outputDir": dir.join(format!("out-{}", font.len())), "runs": runs })
    };
    for font in ["Untitled".to_string(), second.display().to_string()] {
        let result = run(&mut s, "font.proof", set(&font));
        let svg = std::fs::read_to_string(&files(&result)[0]).unwrap();
        let defs = path_defs(&svg);
        assert_eq!(defs.len(), 2, "the proof's A and the run font's A are two outlines: {font}");
        assert_ne!(defs[0], defs[1], "{font}");
    }
    let err = s.execute("font.proof", &set("No Such Font")).unwrap_err().to_string();
    assert!(err.contains("No Such Font"), "{err}");
}

/// The SVG of one outline-layout proof of `font` with `extra` parameters, every page joined.
fn outline_svg(s: &mut Session, font: &Path, extra: Value, out: PathBuf) -> String {
    let mut p = json!({ "fonts": [font], "layout": "outline", "format": "svg", "outputDir": out });
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    files(&run(s, "font.proof", p)).iter().map(|f| std::fs::read_to_string(f).unwrap()).collect()
}

#[test]
fn proof_of_a_source_has_the_glyphs_of_its_compiled_fonts_proof() {
    let (dir, ttf) = drawn_font("source");
    let mut s = Session::new();
    let compiled = outline_svg(&mut s, &ttf, json!({}), dir.join("compiled"));
    for (i, source) in ["Proof.glyphcraft", "Proof.ufo"].iter().enumerate() {
        let made = outline_svg(&mut s, &dir.join(source), json!({}), dir.join(format!("source-{i}")));
        assert_eq!(shown(&made), shown(&compiled), "{source}");
        assert_eq!(path_defs(&made), path_defs(&compiled), "{source}");
    }
    let picked = outline_svg(&mut s, &dir.join("Proof.ufo"), json!({ "glyphs": ["O"] }), dir.join("picked"));
    assert_eq!(shown(&picked), ["O"]);

    let out = dir.join("refused");
    for (font, extra, why) in [
        (&ttf, json!({ "master": "Regular" }), "applies to `document` and to sources"),
        (&dir.join("Proof.ufo"), json!({ "face": 0 }), "collection"),
        (&dir.join("Proof.glyphcraft"), json!({ "location": { "wght": 500 } }), "no axes"),
        (&dir.join("Proof.glyphcraft"), json!({ "master": "Nope" }), "no master"),
    ] {
        let mut p = json!({ "fonts": [font], "layout": "outline", "format": "svg", "outputDir": out });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let e = s.execute("font.proof", &p).unwrap_err().to_string();
        assert!(e.contains(why), "{extra}: {e}");
    }
    assert!(!out.exists(), "a refused proof writes nothing");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn precision_rounds_the_path_data_of_an_svg_proof() {
    let (dir, _, cff2) = weight_fonts("precision");
    let mut s = Session::new();
    // Scaled, the stem of `I` from 100 to 200 ends at fractions of a unit.
    let mut decimals = |extra: Value, name: &str| {
        let mut p = json!({ "glyphs": ["I"], "scale": { "x": 0.123456 } });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let paths = path_defs(&outline_svg(&mut s, &cff2, p, dir.join(name))).concat();
        let numbers = paths.split(|c: char| !c.is_ascii_digit() && c != '.');
        numbers.filter_map(|n| n.split_once('.')).map(|(_, fraction)| fraction.len()).max().unwrap_or(0)
    };
    assert_eq!(decimals(json!({}), "default"), 3);
    assert_eq!(decimals(json!({ "precision": 0 }), "whole"), 0);
    assert_eq!(decimals(json!({ "precision": 1 }), "one"), 1);
    assert!(decimals(json!({ "precision": 6 }), "six") > 3);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A two-master source (the stem of `I` 100 units in Regular, 200 in Bold) and its hinted
/// variable CFF2 font.
fn weight_fonts(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-proof-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::new();
    s.add_document(crate::variation_tools::two_masters(400.0, 900.0), None).unwrap();
    let source = dir.join("Vary.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": source }));
    let made = run(&mut s, "font.compile", json!({ "formats": ["variable-cff2"], "autohint": true, "destination": dir.join("out"), "timestamp": 0 }));
    let cff2 = PathBuf::from(made["fonts"][0]["files"][0]["path"].as_str().unwrap());
    (dir, source, cff2)
}

/// The labels of the vertical stems of an SVG page.
fn vertical_stems(svg: &str) -> Vec<String> {
    svg.split(">v(").skip(1).map(|rest| rest.split(')').next().unwrap().to_string()).collect()
}

#[test]
fn proof_hints_of_a_cff2_font_are_those_of_the_location() {
    let (dir, _, cff2) = weight_fonts("cff2");
    let mut s = Session::new();
    let stems = |s: &mut Session, extra: Value, name: &str| {
        let mut p = json!({ "fonts": [cff2], "layout": "hints", "format": "svg", "glyphs": ["I"], "outputDir": dir.join(name) });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        vertical_stems(&std::fs::read_to_string(&files(&run(s, "font.proof", p))[0]).unwrap())
    };
    let default = stems(&mut s, json!({}), "default");
    let bold = stems(&mut s, json!({ "location": { "wght": 900 } }), "bold");
    assert!(!default.is_empty() && !bold.is_empty(), "{default:?} {bold:?}");
    assert_ne!(default, bold);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_of_a_source_takes_a_master_or_a_location() {
    let (dir, source, _) = weight_fonts("location");
    let mut s = Session::new();
    let drawn = |s: &mut Session, extra: Value, name: &str| {
        let mut p = json!({ "glyphs": ["I"] });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        path_defs(&outline_svg(s, &source, p, dir.join(name)))
    };
    let default = drawn(&mut s, json!({}), "default");
    let bold = drawn(&mut s, json!({ "master": "Bold" }), "bold");
    assert_ne!(default, bold);
    assert_eq!(drawn(&mut s, json!({ "location": { "wght": 900 } }), "at-bold"), bold);
    assert_eq!(drawn(&mut s, json!({ "location": { "wght": 2000 } }), "clamped"), bold);
    let half = drawn(&mut s, json!({ "location": { "wght": 650 } }), "half");
    assert!(half != default && half != bold, "{half:?}");
    let p = json!({ "fonts": [source], "layout": "palette", "location": { "wdth": 100 } });
    assert!(s.execute("font.proof", &p).unwrap_err().to_string().contains("no axis `wdth`"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn proof_of_a_type_1_font_shows_its_glyphs() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-proof-type1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let font = dir.join("Beside.pfa");
    std::fs::write(&font, crate::metrics_files::type1_text()).unwrap();
    let mut s = Session::new();
    let svg = outline_svg(&mut s, &font, json!({}), dir.join("out"));
    assert_eq!(shown(&svg), [".notdef", "A", "V"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_placed_page_does_not_fill_an_open_path() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}]}));
    let page = |s: &mut Session| {
        let line = json!({"size": 100, "at": [50, 200], "glyphs": ["A"], "offsets": [0]});
        let placed = json!({"styles": [{"master": "Regular"}], "sheets": [{"lines": [line]}]});
        let r = run(s, "font.proof", json!({"document": true, "layout": "placed", "placed": placed}));
        r["proofs"][0]["dataBase64"].as_str().unwrap().to_string()
    };
    let closed_only = page(&mut s);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 100, "y": 100}, {"x": 400, "y": 100}, {"x": 250, "y": 600}]}));
    assert_eq!(page(&mut s), closed_only);
}

#[test]
fn proofs_whose_names_differ_only_in_case_are_refused() {
    let (dir, ttf) = font("case");
    let (other, out) = (dir.join("other").join("PROOF.ttf"), dir.join("out"));
    std::fs::create_dir_all(dir.join("other")).unwrap();
    std::fs::copy(&ttf, &other).unwrap();
    let p = json!({ "fonts": [ttf, other], "layout": "outline", "outputDir": out });
    let error = Session::new().execute("font.proof", &p).unwrap_err().to_string();
    assert!(error.contains("two files would both be written to"), "{error}");
    assert!(!out.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
