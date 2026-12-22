//! PostScript autohinting of a UFO in the form otfautohint reads and writes: hint sets by point
//! in the GLIF, on the default or the processed layer, and glyphs hinted before left alone.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path as FsPath, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

const KEY: &str = "com.adobe.type.autohint.v2";
const GLYPHSLIB_KEY: &str = "com.schriftgestaltung.hints";

/// The dictionary otfautohint 5.0.1 writes for `S` of [`source`].
const S_HINTS: &str = "<key>com.adobe.type.autohint.v2</key><dict><key>hintSetList</key><array>\
<dict><key>pointTag</key><string>hintRef0000</string><key>stems</key><array>\
<string>hstem 21 -21</string><string>hstem 700 -20</string><string>vstem 60 90</string><string>vstem 300 90</string></array></dict>\
<dict><key>pointTag</key><string>hintRef0001</string><key>stems</key><array>\
<string>hstem 21 -21</string><string>hstem 700 -20</string><string>vstem 100 90</string><string>vstem 300 90</string></array></dict>\
<dict><key>pointTag</key><string>hintRef0002</string><key>stems</key><array>\
<string>hstem 0 240</string><string>hstem 700 -20</string><string>vstem 100 90</string><string>vstem 300 90</string></array></dict>\
</array><key>id</key><string>w450.5l600l1500l150330l60330l100370l190370l190700l100700l3000l3900l390240l300240</string></dict>";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-autohint-ufo-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A UFO written as text: `I` is one bar, `S` three bars whose stems overlap, so that its hints
/// change twice, and `C` a component of `I`.
fn source(dir: &FsPath) -> PathBuf {
    let ufo = dir.join("T.ufo");
    std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
    let plist = |name: &str, body: &str| {
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n{body}\n</plist>\n"
        );
        std::fs::write(ufo.join(name), text).unwrap();
    };
    let ints = |v: &[i32]| v.iter().map(|i| format!("<integer>{i}</integer>")).collect::<String>();
    plist("metainfo.plist", "<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>");
    plist("layercontents.plist", "<array><array><string>public.default</string><string>glyphs</string></array></array>");
    plist(
        "fontinfo.plist",
        &format!(
            "<dict><key>familyName</key><string>T</string><key>styleName</key><string>R</string><key>unitsPerEm</key><integer>1000</integer>\
             <key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer><key>xHeight</key><integer>500</integer>\
             <key>capHeight</key><integer>700</integer><key>postscriptBlueValues</key><array>{}</array>\
             <key>postscriptStemSnapH</key><array>{}</array><key>postscriptStemSnapV</key><array>{}</array></dict>",
            ints(&[-10, 0, 500, 510, 700, 710]),
            ints(&[80]),
            ints(&[90])
        ),
    );
    plist(
        "glyphs/contents.plist",
        "<dict><key>C</key><string>C_.glif</string><key>I</key><string>I_.glif</string><key>S</key><string>S_.glif</string></dict>",
    );
    let bar = |x0: i32, y0: i32, x1: i32, y1: i32| {
        let points: String =
            [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|(x, y)| format!("      <point x=\"{x}\" y=\"{y}\" type=\"line\"/>\n")).collect();
        format!("    <contour>\n{points}    </contour>\n")
    };
    let glif = |name: &str, width: &str, outline: String| {
        let text = format!(
            "<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"{name}\" format=\"2\">\n  <advance width=\"{width}\"/>\n  <outline>\n{outline}  </outline>\n</glyph>\n"
        );
        std::fs::write(ufo.join(format!("glyphs/{name}_.glif")), text).unwrap();
    };
    glif("I", "210", bar(60, 0, 150, 700));
    glif("S", "450.5", bar(60, 0, 150, 330) + &bar(100, 370, 190, 700) + &bar(300, 0, 390, 240));
    glif("C", "210", "    <component base=\"I\"/>\n".into());
    ufo
}

fn open(path: &FsPath, layer: Option<&str>) -> (Session, Value) {
    let mut s = Session::new();
    let mut params = json!({"path": path, "keepGlyphNames": true});
    if let Some(layer) = layer {
        params["layer"] = json!(layer);
    }
    let r = s.execute("file.open", &params).unwrap();
    (s, r)
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The glyphs a run hinted.
fn hinted(r: &Value) -> Vec<String> {
    r["hinted"].as_array().unwrap().iter().map(|h| h["glyph"].as_str().unwrap().to_string()).collect()
}

/// The GLIF of glyph `name` in the folder of a UFO layer, without white space between elements.
fn glif(folder: &FsPath, name: &str) -> String {
    std::fs::read_to_string(folder.join(format!("{name}_.glif"))).unwrap().lines().map(str::trim).collect()
}

/// The folder of the UFO's one layer besides the default one.
fn other_layer(ufo: &FsPath) -> PathBuf {
    let mut found = std::fs::read_dir(ufo).unwrap().map(|e| e.unwrap().path()).filter(|p| {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        name.starts_with("glyphs.")
    });
    let one = found.next().unwrap();
    assert!(found.next().is_none());
    one
}

#[test]
fn a_hinted_ufo_holds_what_otfautohint_writes_and_a_second_run_hints_nothing() {
    let dir = scratch("default");
    let ufo = source(&dir);
    let (mut s, _) = open(&ufo, None);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": ["I", "S", "C"]}));
    assert_eq!(hinted(&r), ["I", "S", "C"], "{r}");
    let warned = r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("without the hint sets")).count();
    assert_eq!(warned, 1, "the component glyph has no hint sets: {r}");
    run(&mut s, "file.save", json!({}));

    let text = glif(&ufo.join("glyphs"), "S");
    assert!(text.contains(S_HINTS), "{text}");
    assert!(!text.contains(GLYPHSLIB_KEY) && !text.contains("com.glyphcraft"), "{text}");
    for point in ["x=\"60\" y=\"0\" type=\"line\" name=\"hintRef0000\"", "x=\"390\" y=\"240\" type=\"line\" name=\"hintRef0002\""] {
        assert!(text.contains(point), "{point}: {text}");
    }
    let composite = glif(&ufo.join("glyphs"), "C");
    assert!(composite.contains(GLYPHSLIB_KEY) && !composite.contains(KEY), "{composite}");

    let (mut s, opened) = open(&ufo, None);
    assert!(!opened["warnings"].to_string().contains("PostScript hints"), "{opened}");
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": ["I", "S", "C"]}));
    assert!(hinted(&r).is_empty(), "{r}");

    // An outline another program changed is hinted again, alone.
    let file = ufo.join("glyphs/S_.glif");
    let changed = std::fs::read_to_string(&file).unwrap().replace("y=\"240\"", "y=\"260\"");
    std::fs::write(&file, changed).unwrap();
    let (mut s, opened) = open(&ufo, None);
    assert!(opened["warnings"].to_string().contains("not the one that was hinted"), "{opened}");
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": ["I", "S", "C"]}));
    assert_eq!(hinted(&r), ["S"], "{r}");
    run(&mut s, "file.save", json!({}));
    let text = glif(&ufo.join("glyphs"), "S");
    assert!(text.contains("hstem 0 260") && !text.contains("hstem 0 240"), "{text}");
    assert_eq!(text.matches(KEY).count(), 1, "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hints_written_on_the_processed_layer_are_found_there_by_the_next_run() {
    let dir = scratch("processed");
    let ufo = source(&dir);
    let before = glif(&ufo.join("glyphs"), "S");
    let glyphs = json!(["I", "S"]);
    let (mut s, _) = open(&ufo, None);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": glyphs, "writeLayer": "processed"}));
    assert_eq!(hinted(&r), ["I", "S"], "{r}");
    run(&mut s, "file.save", json!({"layer": "processed"}));
    assert_eq!(glif(&ufo.join("glyphs"), "S"), before, "the default layer is as it was");
    assert!(glif(&other_layer(&ufo), "S").contains(S_HINTS));

    // Nothing to do, and a save leaves the hints there.
    let (mut s, _) = open(&ufo, None);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": glyphs, "writeLayer": "processed"}));
    assert!(hinted(&r).is_empty() && r["skipped"].as_array().unwrap().len() == 2, "{r}");
    run(&mut s, "file.save", json!({"layer": "processed"}));
    assert!(glif(&other_layer(&ufo), "S").contains(S_HINTS));

    // Without the layer, or with hintAll, the default layer's outline is hinted.
    let (mut s, _) = open(&ufo, None);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": glyphs, "writeLayer": "processed", "hintAll": true}));
    assert_eq!(hinted(&r), ["I", "S"], "{r}");
    let (mut s, _) = open(&ufo, None);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": glyphs}));
    assert_eq!(hinted(&r), ["I", "S"], "{r}");

    // Read in place of the default one, the layer brings its hints.
    let (mut s, _) = open(&ufo, Some("processed"));
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": glyphs}));
    assert!(hinted(&r).is_empty(), "{r}");

    // A changed default outline is hinted again.
    let file = ufo.join("glyphs/S_.glif");
    let changed = std::fs::read_to_string(&file).unwrap().replace("y=\"240\"", "y=\"260\"");
    std::fs::write(&file, changed).unwrap();
    let (mut s, _) = open(&ufo, None);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": glyphs, "writeLayer": "processed"}));
    assert_eq!(hinted(&r), ["S"], "{r}");
    run(&mut s, "file.save", json!({"layer": "processed"}));
    let folder = other_layer(&ufo);
    assert!(glif(&folder, "S").contains("hstem 0 260") && glif(&folder, "I").contains(KEY));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn removed_hints_and_undo_leave_no_hint_sets_behind() {
    let dir = scratch("remove");
    let ufo = source(&dir);
    let (mut s, _) = open(&ufo, None);
    let before = s.font().unwrap().clone();
    run(&mut s, "autohint.ps.run", json!({"glyphs": ["S"]}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), before, "one undo step takes the point names back too");
    run(&mut s, "autohint.ps.run", json!({"glyphs": ["S"]}));
    run(&mut s, "file.save", json!({}));
    let (mut s, _) = open(&ufo, None);
    run(&mut s, "hint.ps.clearGlyphHints", json!({"glyphs": ["S"]}));
    run(&mut s, "file.save", json!({}));
    let text = glif(&ufo.join("glyphs"), "S");
    assert!(!text.contains(KEY) && !text.contains(GLYPHSLIB_KEY), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reference_run_skips_a_glyph_only_when_every_font_has_its_hints_on_the_layer() {
    let dir = scratch("reference");
    let ufo = source(&dir);
    let other = source(&dir.join("other"));
    let params = json!({"reference": ufo, "fonts": [other], "glyphs": ["I", "S"], "inPlace": true, "writeLayer": "processed"});
    let hinted_in = |r: &Value, i: usize| hinted(&r["files"][i]);
    let r = run(&mut Session::new(), "autohint.ps.referenceFont", params.clone());
    assert_eq!((hinted_in(&r, 0), hinted_in(&r, 1)), (vec!["I".to_string(), "S".into()], vec!["I".to_string(), "S".into()]), "{r}");
    assert!(glif(&other_layer(&other), "S").contains(KEY));
    let r = run(&mut Session::new(), "autohint.ps.referenceFont", params.clone());
    assert!(hinted_in(&r, 0).is_empty() && hinted_in(&r, 1).is_empty(), "{r}");
    let file = other.join("glyphs/S_.glif");
    let changed = std::fs::read_to_string(&file).unwrap().replace("y=\"240\"", "y=\"260\"");
    std::fs::write(&file, changed).unwrap();
    let r = run(&mut Session::new(), "autohint.ps.referenceFont", params);
    assert_eq!((hinted_in(&r, 0), hinted_in(&r, 1)), (vec!["S".to_string()], vec!["S".to_string()]), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_layer_with_another_outline_and_no_hints_opens_without_the_default_layers_hints() {
    let dir = scratch("other-outline");
    let ufo = source(&dir);
    let (mut s, _) = open(&ufo, None);
    run(&mut s, "file.save", json!({"layer": "drafts"}));
    run(&mut s, "autohint.ps.run", json!({"glyphs": ["I", "S"]}));
    run(&mut s, "file.save", json!({}));
    // `I` is the same on both layers; `S` has another width of its last bar on `drafts`.
    let file = other_layer(&ufo).join("S_.glif");
    let changed = std::fs::read_to_string(&file).unwrap().replace("x=\"390\"", "x=\"380\"");
    std::fs::write(&file, changed).unwrap();

    let hints = |s: &Session, name: &str| s.font().unwrap().glyph(name).unwrap().layers[0].info.hints.len();
    let (default, opened) = open(&ufo, None);
    assert!(!opened["warnings"].to_string().contains("hints were left out"), "{opened}");
    let (mut s, opened) = open(&ufo, Some("drafts"));
    assert!(opened["warnings"].to_string().contains("hints were left out of 1 glyphs"), "{opened}");
    assert_eq!((hints(&s, "I"), hints(&s, "S")), (hints(&default, "I"), 0));
    assert!(hints(&default, "I") > 0 && hints(&default, "S") > 0);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": ["I", "S"]}));
    assert_eq!(hinted(&r), ["S"], "the new outline is hinted: {r}");
    let _ = std::fs::remove_dir_all(&dir);
}
