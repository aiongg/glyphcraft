//! Opening and saving source files through the commands, on disk.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const V3: &str = "{
.appVersion = \"3343\";
.formatVersion = 3;
familyName = \"Test Sans\";
fontMaster = (
{
id = m01;
metricValues = (
{
over = 16;
pos = 800;
}
);
name = Regular;
}
);
glyphs = (
{
glyphname = A;
layers = (
{
layerId = m01;
width = 600;
}
);
unicode = 65;
},
{
glyphname = B;
layers = (
{
layerId = m01;
width = 600;
}
);
unicode = 66;
}
);
metrics = (
{
type = ascender;
}
);
unitsPerEm = 1000;
versionMajor = 1;
versionMinor = 0;
}
";

#[test]
fn a_glyphs_file_opens_edits_and_saves_in_its_own_format() {
    let dir = temp("single");
    let path = dir.join("Test.glyphs");
    std::fs::write(&path, V3).unwrap();
    let mut s = Session::new();
    let opened = run(&mut s, "file.open", json!({ "path": path }));
    assert_eq!((opened["format"].as_str(), opened["version"].as_u64(), opened["glyphs"].as_u64()), (Some("glyphs"), Some(3), Some(2)));
    // Saving an unedited document gives back the same bytes.
    run(&mut s, "file.save", json!({}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), V3);
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["B"], "value": 640 }));
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!(saved["format"], "glyphs");
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, V3.replacen("width = 600;\n}\n);\nunicode = 66;", "width = 640;\n}\n);\nunicode = 66;", 1));
    assert!(!s.doc().unwrap().modified());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_changed_on_disk_is_not_overwritten_without_force() {
    let dir = temp("stamp");
    let path = dir.join("Test.glyphs");
    std::fs::write(&path, V3).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    // Another program rewrites the file (one more byte, so the change shows even within one
    // modification-time tick).
    std::fs::write(&path, format!("{V3}\n")).unwrap();
    let err = s.execute("file.save", &json!({})).unwrap_err().to_string();
    assert!(err.contains("changed on disk"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{V3}\n"), "the other program's version is untouched");
    run(&mut s, "file.save", json!({ "force": true }));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), V3);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The document's own file under another spelling is still its own file.
#[test]
fn a_save_under_another_spelling_of_the_file_sees_that_it_changed_on_disk() {
    let dir = temp("stamp-spelling");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let path = dir.join("Test.glyphs");
    std::fs::write(&path, V3).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let theirs = format!("{V3}\n");
    std::fs::write(&path, &theirs).unwrap();
    let spelled = dir.join("sub").join("..").join("Test.glyphs");
    for id in ["file.save", "file.saveAs"] {
        let err = s.execute(id, &json!({ "path": spelled })).unwrap_err().to_string();
        assert!(err.contains("changed on disk"), "{id}: {err}");
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs, "the other program's version is untouched");
    run(&mut s, "file.save", json!({ "path": spelled, "force": true }));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), V3);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_package_rewrites_only_what_changed() {
    let dir = temp("package");
    let single = dir.join("Test.glyphs");
    std::fs::write(&single, V3).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    let pkg = dir.join("Test.glyphspackage");
    let first = run(&mut s, "file.saveAs", json!({ "path": pkg }));
    assert_eq!(first["format"], "glyphspackage");
    assert_eq!(first["filesWritten"], 4, "fontinfo.plist, order.plist and two glyph files");
    assert!(pkg.join("glyphs/A_.glyph").is_file() && pkg.join("glyphs/B_.glyph").is_file());

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": pkg }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 650 }));
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!((saved["filesWritten"].as_u64(), saved["filesRemoved"].as_u64()), (Some(1), Some(0)), "{saved}");
    run(&mut s, "glyph.removeGlyph", json!({ "glyphs": ["B"] }));
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!(saved["filesRemoved"], 1);
    assert!(!pkg.join("glyphs/B_.glyph").exists());
    // Display strings are model data in either form; a file the model has no place for is kept
    // in the package and reported when saving to a single file.
    std::fs::write(pkg.join("UIState.plist"), "{\ndisplayStrings = (\nA\n);\n}\n").unwrap();
    std::fs::write(pkg.join("README.txt"), "notes for the team\n").unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": pkg }));
    assert_eq!(s.font().unwrap().display_strings.as_slice(), ["A"]);
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Flat.glyphs") }));
    assert_eq!(saved["losses"][0]["files"], json!(["README.txt"]));
    assert!(std::fs::read_to_string(dir.join("Flat.glyphs")).unwrap().contains("DisplayStrings = (\nA\n);"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_reports_what_the_format_cannot_hold() {
    let dir = temp("losses");
    // A version 1 native file whose unknown key is kept as a native-family extra entry.
    let v1 = r#"{"format":"glyphcraft","version":1,"font":{"family_name":"Old","units_per_em":1000,"fromTheFuture":1,
        "masters":[{"id":"m01","name":"Regular","ascender":800,"cap_height":700,"x_height":500,"descender":-200}],
        "glyphs":[{"name":"A","layers":[{"master":"m01","width":600}]}]}}"#;
    let path = dir.join("Old.glyphcraft");
    std::fs::write(&path, v1).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Old.glyphs") }));
    assert_eq!(
        saved["losses"],
        json!([{ "family": "glyphcraft", "entries": 1, "what": "keys read from that format, which this one has no place for" }])
    );
    // The native format keeps everything.
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Again.glyphcraft") }));
    assert_eq!(saved["losses"], json!([]));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn bad_targets_are_refused() {
    let dir = temp("bad");
    let mut s = Session::with_document();
    assert!(s.execute("file.saveAs", &json!({ "path": dir.join("x.unknown") })).is_err());
    assert!(s.execute("file.saveAs", &json!({ "path": dir.join("x"), "format": "nope" })).is_err());
    assert!(s.execute("file.open", &json!({ "path": dir })).is_err(), "a folder that is not a source");
    std::fs::write(dir.join("x.ttf"), b"\0\x01\0\0rest").unwrap();
    assert!(s.execute("file.open", &json!({ "path": dir.join("x.ttf") })).is_err(), "a damaged compiled font");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_real_family_saves_back_unchanged() {
    let oswald = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/oswald/sources/Oswald.glyphs");
    if !oswald.is_file() {
        eprintln!("corpus/ absent: skipped (cargo xtask corpus --fetch)");
        return;
    }
    let dir = temp("oswald");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": oswald }));
    let copy = dir.join("Oswald.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": copy }));
    assert!(std::fs::read(&copy).unwrap() == std::fs::read(&oswald).unwrap(), "Oswald.glyphs came back different");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_compiled_font_opens_view_only_and_saves_as_a_source() {
    let dir = temp("binary");
    let mut s = Session::with_document();
    let ttf = dir.join("Untitled.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    let opened = run(&mut s, "file.open", json!({ "path": ttf }));
    assert_eq!((opened["format"].as_str(), opened["viewOnly"].as_bool()), (Some("binary"), Some(true)));
    assert!(opened["warnings"].is_array());
    let err = s.execute("file.save", &json!({})).unwrap_err().to_string();
    assert!(err.contains("Save As"), "{err}");
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("FromBinary.glyphs") }));
    assert_eq!(saved["format"], "glyphs");
    let text = std::fs::read_to_string(dir.join("FromBinary.glyphs")).unwrap();
    assert!(text.contains("name = glyphOrder;"), "the glyph order is recorded");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_are_inspected_without_being_opened() {
    let dir = temp("inspect");
    let mut s = Session::with_document();
    let ttf = dir.join("Untitled.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    let docs = s.documents().len();
    let info = run(&mut s, "font.inspect", json!({ "input": ttf, "sections": ["format", "names", "metrics", "masters"] }));
    assert_eq!(info["format"]["kind"], "TrueType");
    assert_eq!(info["names"]["family"], "Untitled");
    assert_eq!(info["metrics"]["unitsPerEm"], 1000);
    assert!(info["masters"]["error"].is_string(), "a section that does not apply reports an error, not a failure");
    assert!(info.get("cmap").is_none(), "only the sections asked for");
    let tables = run(&mut s, "tables.list", json!({ "font": ttf, "sort": "tag" }));
    let tags: Vec<&str> = tables["faces"][0]["tables"].as_array().unwrap().iter().map(|t| t["tag"].as_str().unwrap()).collect();
    let mut sorted = tags.clone();
    sorted.sort();
    assert_eq!(tags, sorted);
    assert!(tags.contains(&"glyf") && tags.contains(&"OS/2"));
    let glyphs = run(&mut s, "font.listGlyphs", json!({ "font": ttf }));
    assert_eq!(glyphs["glyphs"][0]["name"], ".notdef");
    // A source is summarised too.
    let src = dir.join("Untitled.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": src }));
    let info = run(&mut s, "font.inspect", json!({ "input": src, "sections": ["format", "masters"] }));
    assert_eq!((info["format"]["kind"].as_str(), info["masters"][0]["ascender"].as_f64()), (Some("glyphs"), Some(800.0)));
    assert_eq!(s.documents().len(), docs, "nothing was opened");
    assert!(s.execute("font.inspect", &json!({ "input": ttf, "sections": ["nope"] })).is_err());
    assert!(s.execute("tables.list", &json!({ "font": src })).is_err(), "a source has no table directory");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_face_is_named_by_number_or_postscript_name_and_one_the_file_lacks_is_refused() {
    let dir = temp("inspect-face");
    let mut s = Session::with_document();
    let mut fonts = Vec::new();
    for family in ["One", "Two"] {
        run(&mut s, "font.info.set", json!({ "scope": "font", "values": { "familyName": family } }));
        let ttf = dir.join(format!("{family}.ttf"));
        run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
        fonts.push(ttf);
    }
    let Some(two) = fonts.last() else { panic!("two fonts were exported") };
    let name = run(&mut s, "font.inspect", json!({ "input": two }))["names"]["postscript"].clone();
    // A file of one font has face 0 and its own name, no other.
    assert_eq!(run(&mut s, "font.inspect", json!({ "input": two, "face": name }))["names"]["family"], "Two");
    for (id, key) in [("font.inspect", "input"), ("tables.list", "font")] {
        for face in [json!(3), json!("One-Nothing")] {
            assert!(s.execute(id, &json!({ key: two, "face": face })).is_err(), "{id} {face}");
        }
        assert!(s.execute(id, &json!({ key: two, "face": 0 })).is_ok(), "{id}");
    }

    for container in ["ttc", "woff2"] {
        let path = dir.join(format!("Both.{container}"));
        let mut params = json!({ "fonts": fonts, "output": path });
        if container == "woff2" {
            params["container"] = json!("woff2");
        }
        run(&mut s, "collection.pack", params);
        let picked = run(&mut s, "font.inspect", json!({ "input": path, "face": name }));
        assert_eq!((picked["names"]["family"].as_str(), picked["faces"]["selected"].as_u64()), (Some("Two"), Some(1)), "{container}");
        assert!(s.execute("font.inspect", &json!({ "input": path, "face": 2 })).is_err(), "{container}");

        let all = run(&mut s, "tables.list", json!({ "font": path, "sort": "tag" }));
        assert_eq!(all["faces"].as_array().unwrap().len(), 2, "{container}: one list per member");
        // One member alone still says which tables the others share.
        let one = run(&mut s, "tables.list", json!({ "font": path, "sort": "tag", "face": name }));
        assert_eq!(one["faces"], json!([all["faces"][1]]), "{container}");
        let shared: Vec<String> = one["faces"][0]["tables"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["shared"] == true)
            .map(|t| t["tag"].as_str().unwrap().to_string())
            .collect();
        assert!(shared.iter().any(|t| t == "cmap") && !shared.iter().any(|t| t == "name"), "{container}: {shared:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_compressed_native_file_stays_compressed() {
    let dir = temp("gzip");
    let mut s = Session::with_document();
    let path = dir.join("Small.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": path, "compress": true }));
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..2], &[0x1f, 0x8b]);
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 610 }));
    run(&mut s, "file.save", json!({}));
    assert_eq!(&std::fs::read(&path).unwrap()[..2], &[0x1f, 0x8b], "saved compressed again");
    assert!(s.execute("file.saveAs", &json!({ "path": dir.join("x.glyphs"), "compress": true })).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every file under `dir`, relative, with its bytes.
fn tree(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(p.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

#[test]
fn a_ufo_opens_and_saves_only_what_changed() {
    let dir = temp("ufo");
    let single = dir.join("Test.glyphs");
    std::fs::write(&single, V3).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    let ufo = dir.join("Test.ufo");
    let first = run(&mut s, "file.saveAs", json!({ "path": ufo }));
    assert_eq!((first["format"].as_str(), first["version"].as_u64()), (Some("ufo"), Some(3)), "{first}");
    for f in ["metainfo.plist", "fontinfo.plist", "lib.plist", "layercontents.plist", "glyphs/contents.plist", "glyphs/A_.glif", "glyphs/B_.glif"] {
        assert!(ufo.join(f).is_file(), "{f} missing");
    }

    let mut s = Session::new();
    let opened = run(&mut s, "file.open", json!({ "path": ufo }));
    assert_eq!((opened["format"].as_str(), opened["version"].as_u64()), (Some("ufo"), Some(3)));
    let before = tree(&ufo);
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!((saved["filesWritten"].as_u64(), saved["filesRemoved"].as_u64()), (Some(0), Some(0)), "{saved}");
    assert_eq!(tree(&ufo), before, "an unchanged UFO is not touched");
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 650 }));
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!(saved["filesWritten"], 1, "{saved}");
    assert!(std::fs::read_to_string(ufo.join("glyphs/A_.glif")).unwrap().contains("<advance width=\"650\"/>"));
    run(&mut s, "glyph.removeGlyph", json!({ "glyphs": ["B"] }));
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!(
        (saved["filesWritten"].as_u64(), saved["filesRemoved"].as_u64()),
        (Some(1), Some(1)),
        "contents.plist rewritten, B_.glif removed: {saved}"
    );
    assert!(!ufo.join("glyphs/B_.glif").exists());
    // A two-master document does not fit one UFO.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn font_information_reaches_fontinfo_and_comes_back() {
    let dir = temp("fontinfo");
    let source = dir.join("Info.glyphs");
    let text = V3.replacen(
        "familyName = \"Test Sans\";",
        "customParameters = (\n{\nname = typoAscender;\nvalue = 820;\n},\n{\nname = \"Variable Font Origin\";\nvalue = m01;\n}\n);\n\
         date = \"2026-10-08 12:00:00 +0000\";\nfamilyName = \"Test Sans\";\nproperties = (\n{\nkey = designers;\nvalues = (\n{\nlanguage = dflt;\n\
         value = \"A. Designer\";\n},\n{\nlanguage = DEU;\nvalue = \"A. Gestalterin\";\n}\n);\n}\n);",
        1,
    );
    std::fs::write(&source, text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": source }));
    let ufo = dir.join("Info.ufo");
    let saved = run(&mut s, "file.saveAs", json!({ "path": ufo }));
    let info = saved["losses"].as_array().unwrap().iter().find(|l| l["what"] == "font information a UFO has no place for yet").cloned();
    assert_eq!(info, None, "{saved}");
    // A parameter with no font-info key goes to glyphsLib's lib key.
    let lib = std::fs::read_to_string(ufo.join("lib.plist")).unwrap();
    assert!(lib.contains("<key>com.schriftgestaltung.customParameter.GSFont.Variable Font Origin</key>\n    <string>m01</string>"), "{lib}");
    let fontinfo = std::fs::read_to_string(ufo.join("fontinfo.plist")).unwrap();
    for expected in [
        "<key>openTypeOS2TypoAscender</key>\n  <integer>820</integer>",
        "<key>openTypeNameDesigner</key>\n  <string>A. Designer</string>",
        "<key>openTypeHeadCreated</key>\n  <string>2026/10/08 12:00:00</string>",
        "<key>openTypeOS2Type</key>\n  <array>\n    <integer>3</integer>",
        "<integer>1031</integer>",
    ] {
        assert!(fontinfo.contains(&expected.replace("\n  ", "\n    ")), "{expected} in {fontinfo}");
    }
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo }));
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Back.glyphs") }));
    assert_eq!(saved["losses"], json!([]), "the UFO's records of its files are not losses: {saved}");
    let back = std::fs::read_to_string(dir.join("Back.glyphs")).unwrap();
    assert!(back.contains("name = typoAscender;\nvalue = 820;"), "{back}");
    assert!(back.contains("language = DEU;\nvalue = \"A. Gestalterin\";"), "{back}");
    assert!(back.contains("date = \"2026-10-08 12:00:00 +0000\";"), "{back}");
    assert!(back.contains("name = \"Variable Font Origin\";\nvalue = m01;"), "{back}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn zones_stems_and_guides_reach_fontinfo_and_come_back() {
    let dir = temp("design");
    let source = dir.join("Design.glyphs");
    let text = V3
        .replacen(
            "id = m01;\nmetricValues = (\n{\nover = 16;\npos = 800;\n}\n);\nname = Regular;\n",
            "guides = (\n{\nlocked = 1;\nname = \"top [#g1]\";\npos = (0,600);\n},\n{\nangle = 90;\npos = (250,0);\n}\n);\nid = m01;\n\
             metricValues = (\n{\nover = 16;\npos = 800;\n},\n{\nover = -12;\n}\n);\nname = Regular;\nstemValues = (\n80,\n30\n);\n",
            1,
        )
        .replacen(
            "metrics = (\n{\ntype = ascender;\n}\n);",
            "metrics = (\n{\ntype = ascender;\n},\n{\ntype = baseline;\n}\n);\nstems = (\n{\nname = stem;\n},\n{\nhorizontal = 1;\nname = bar;\n}\n);",
            1,
        );
    std::fs::write(&source, &text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": source }));
    let ufo = dir.join("Design.ufo");
    let saved = run(&mut s, "file.saveAs", json!({ "path": ufo }));
    let info = saved["losses"].as_array().unwrap().iter().find(|l| l["what"] == "font information a UFO has no place for yet").cloned();
    assert_eq!(info, None, "GlyphCraft's own lib key holds the stems' names: {saved}");
    let fontinfo = std::fs::read_to_string(ufo.join("fontinfo.plist")).unwrap();
    let list = |key: &str, items: &[i64]| {
        let body: String = items.iter().map(|i| format!("\n      <integer>{i}</integer>")).collect();
        format!("<key>{key}</key>\n    <array>{body}\n    </array>")
    };
    for expected in [
        list("postscriptBlueValues", &[-12, 0, 800, 816]),
        list("postscriptStemSnapH", &[30]),
        list("postscriptStemSnapV", &[80]),
        "<key>identifier</key>\n        <string>g1</string>\n        <key>name</key>\n        <string>top [locked]</string>\n        <key>y</key>\n        <integer>600</integer>".into(),
        "<dict>\n        <key>x</key>\n        <integer>250</integer>\n      </dict>".into(),
    ] {
        assert!(fontinfo.contains(&expected), "{expected} in {fontinfo}");
    }
    assert!(!fontinfo.contains("postscriptOtherBlues"), "{fontinfo}");

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo }));
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Back.glyphs") }));
    assert_eq!(saved["losses"], json!([]), "the UFO's records of its files are not losses: {saved}");
    let back = std::fs::read_to_string(dir.join("Back.glyphs")).unwrap();
    for expected in [
        "{\nlocked = 1;\nname = \"top [#g1]\";\npos = (0,600);\n}",
        "{\nangle = 90;\npos = (250,0);\n}",
        "{\nover = -12;\n}",
        "stemValues = (\n80,\n30\n);",
        "stems = (\n{\nname = stem;\n},\n{\nhorizontal = 1;\nname = bar;\n}\n);",
    ] {
        assert!(back.contains(expected), "{expected} in {back}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_ufo_zone_at_no_metric_is_reported_when_saved_as_version_3() {
    let dir = temp("zones");
    std::fs::write(dir.join("Z.glyphs"), V3).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("Z.glyphs") }));
    let ufo = dir.join("Z.ufo");
    run(&mut s, "file.saveAs", json!({ "path": ufo }));
    // A zone from 400 to 408, where the document has no metric.
    let info = std::fs::read_to_string(ufo.join("fontinfo.plist")).unwrap();
    let blues = "<key>postscriptBlueValues</key>\n    <array>\n      <integer>400</integer>\n      <integer>408</integer>\n";
    let edited = info.replacen("<key>postscriptBlueValues</key>\n    <array>\n", blues, 1);
    assert_ne!(edited, info, "{info}");
    std::fs::write(ufo.join("fontinfo.plist"), edited).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo }));
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Back.glyphs") }));
    let lost = saved["losses"].as_array().unwrap().iter().find(|l| l["what"] == "font information this .glyphs version has no place for").cloned();
    assert_eq!(lost.map(|l| l["items"].clone()), Some(json!(["master `Regular`: alignment zones other than overshoots (1)"])), "{saved}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The fields a designspace's attributes or a UFO have no place for travel in GlyphCraft's own lib keys.
#[test]
fn instance_fields_travel_in_a_designspace_and_in_a_ufo() {
    let dir = temp("instances");
    let text = V3.replacen(
        "familyName = \"Test Sans\";",
        "familyName = \"Test Sans\";\ninstances = (\n{\nisBold = 1;\nname = Bold;\nvisible = 0;\nweightClass = 700;\n}\n);",
        1,
    );
    std::fs::write(dir.join("I.glyphs"), text).unwrap();
    for file in ["I.designspace", "I.ufo"] {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": dir.join("I.glyphs") }));
        let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join(file) }));
        assert_eq!(saved["losses"], json!([]), "{saved}");
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": dir.join(file) }));
        let instances = &s.doc().unwrap().font.instances;
        assert_eq!(instances.len(), 1, "{file}");
        let back = &instances[0];
        assert_eq!(
            (back.name.as_str(), back.is_bold, back.visible, back.weight_class.clone()),
            ("Bold", true, false, Some(glyphcraft_model::StyleClass::Number(700.0))),
            "{file}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The test document with a second master, Bold, whose glyphs are wider.
fn two_masters() -> String {
    V3.replacen(
        "name = Regular;\n}\n);",
        "name = Regular;\n},\n{\nid = m02;\nmetricValues = (\n{\nover = 16;\npos = 800;\n}\n);\nname = Bold;\n}\n);",
        1,
    )
    .replace("layerId = m01;\nwidth = 600;\n}\n);", "layerId = m01;\nwidth = 600;\n},\n{\nlayerId = m02;\nwidth = 700;\n}\n);")
}

#[test]
fn a_designspace_saves_its_ufos_and_comes_back() {
    let dir = temp("designspace");
    let single = dir.join("Duo.glyphs");
    std::fs::write(&single, two_masters()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    assert!(s.execute("file.saveAs", &json!({ "path": dir.join("One.ufo") })).is_err(), "two masters do not fit one UFO");
    let ds = dir.join("Duo.designspace");
    let saved = run(&mut s, "file.saveAs", json!({ "path": ds }));
    assert_eq!(saved["format"], "designspace");
    assert!(dir.join("TestSans-Regular.ufo/glyphs/A_.glif").is_file() && dir.join("TestSans-Bold.ufo/glyphs/A_.glif").is_file(), "{saved}");

    let mut s = Session::new();
    let opened = run(&mut s, "file.open", json!({ "path": ds }));
    assert_eq!((opened["format"].as_str(), opened["masters"].as_u64()), (Some("designspace"), Some(2)));
    let before = tree(&dir);
    assert_eq!(run(&mut s, "file.save", json!({}))["filesWritten"], 0);
    assert_eq!(tree(&dir), before);
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["B"], "value": 610, "layer": "m02" }));
    let saved = run(&mut s, "file.save", json!({}));
    assert_eq!(saved["filesWritten"], 1, "{saved}");
    let changed: Vec<String> = tree(&dir).into_iter().filter(|(k, v)| before.get(k) != Some(v)).map(|(k, _)| k).collect();
    assert_eq!(changed, ["TestSans-Bold.ufo/glyphs/B_.glif"]);

    // A UFO edited elsewhere since opening is not overwritten.
    std::fs::write(dir.join("TestSans-Regular.ufo/glyphs/A_.glif"), "changed").unwrap();
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 611 }));
    assert!(s.execute("file.save", &json!({})).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A copied master shares its original's UFO until one of them changes; the UFO the save then gives
/// it is watched like the others. A save that fails after it wrote that UFO takes it back.
#[test]
fn a_ufo_of_its_own_for_a_master_that_shared_one_is_not_saved_over() {
    let dir = temp("own-ufo");
    let single = dir.join("Duo.glyphs");
    std::fs::write(&single, two_masters()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    let ds = dir.join("Duo.designspace");
    run(&mut s, "file.saveAs", json!({ "path": ds }));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ds }));
    let copied = run(&mut s, "font.master.duplicate", json!({ "masters": ["m02"] }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["B"], "value": 555, "layer": copied["masters"][0]["id"] }));
    let own = dir.join("TestSans-Bold-2.ufo");
    assert!(!own.exists());
    let refused = |s: &mut Session, why: &str| {
        let before = tree(&dir);
        let e = s.execute("file.save", &json!({})).unwrap_err().to_string();
        assert!(e.contains("changed on disk"), "{why}: {e}");
        assert_eq!(tree(&dir), before, "{why}");
    };

    // The copy's UFO is written before the save fails at Regular's.
    let before = tree(&dir);
    let (glyphs, aside) = (dir.join("TestSans-Regular.ufo/glyphs"), dir.join("aside"));
    std::fs::rename(&glyphs, &aside).unwrap();
    std::fs::write(&glyphs, "a file").unwrap();
    assert!(s.execute("file.save", &json!({ "force": true })).is_err());
    std::fs::remove_file(&glyphs).unwrap();
    std::fs::rename(&aside, &glyphs).unwrap();
    assert!(!own.exists() && tree(&dir) == before);
    // Nothing is changed on the disk, so the next try needs no force.
    run(&mut s, "file.save", json!({}));
    assert!(own.join("glyphs/B_.glif").is_file());
    assert_eq!(run(&mut s, "file.save", json!({}))["filesWritten"], 0);

    let info = own.join("fontinfo.plist");
    let mut changed = std::fs::read(&info).unwrap();
    changed.extend_from_slice(b"<!-- changed elsewhere -->\n");
    std::fs::write(&info, &changed).unwrap();
    refused(&mut s, "changed by another program");
    std::fs::remove_dir_all(&own).unwrap();
    refused(&mut s, "deleted by another program");
    run(&mut s, "file.save", json!({ "force": true }));
    assert!(info.is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A UFO of someone else's at `path`.
fn foreign_ufo(path: &Path) {
    std::fs::create_dir_all(path.join("glyphs")).unwrap();
    std::fs::write(path.join("metainfo.plist"), "someone else's").unwrap();
    std::fs::write(path.join("glyphs/A_.glif"), "someone else's A").unwrap();
}

/// `id` with `p` fails, names `path` and leaves the files under `dir` and the document as they were.
fn refused_for(s: &mut Session, dir: &Path, id: &str, p: Value, path: &Path) {
    let state = |s: &Session| {
        let doc = s.doc().unwrap();
        (doc.path.clone(), doc.title.clone(), doc.modified(), doc.revision, doc.file_format())
    };
    let (files, doc) = (tree(dir), state(s));
    let e = s.execute(id, &p).expect_err(&format!("{id} {p}")).to_string();
    assert!(e.contains(&*path.to_string_lossy()) && e.contains("already there"), "{id} {p}: {e}");
    assert_eq!(tree(dir), files, "{id} {p}");
    assert_eq!(state(s), doc, "{id} {p}");
}

/// The test document with two masters, opened from a `.glyphs` file in a folder of its own.
fn duo(dir: &Path) -> Session {
    let single = dir.join("source/Duo.glyphs");
    std::fs::create_dir_all(dir.join("source")).unwrap();
    std::fs::write(&single, two_masters()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    s
}

/// The first save after masters that shared a UFO came to differ, or after a master was added, gives a master a UFO
/// of its own: one already there under that name is not replaced unless the save is forced.
#[test]
fn a_ufo_the_document_never_read_stops_the_save_that_would_replace_it() {
    let dir = temp("foreign-ufo");
    let (ds, versions) = (dir.join("Duo.designspace"), dir.join("versions"));
    run(&mut duo(&dir), "file.saveAs", json!({ "path": ds }));
    for (what, taken) in [("diverged", "TestSans-Bold-2.ufo"), ("added", "TestSans-Black.ufo")] {
        let mut s = Session::new();
        s.set_versions_dir(Some(versions.clone()));
        run(&mut s, "settings.set", json!({ "id": "user.useVersions", "value": true }));
        run(&mut s, "file.open", json!({ "path": ds }));
        if what == "diverged" {
            let copied = run(&mut s, "font.master.duplicate", json!({ "masters": ["m02"] }));
            run(&mut s, "spacing.setWidth", json!({ "glyphs": ["B"], "value": 555, "layer": copied["masters"][0]["id"] }));
        } else {
            run(&mut s, "font.master.add", json!({ "name": "Black" }));
        }
        let taken = dir.join(taken);
        foreign_ufo(&taken);
        for p in [json!({}), json!({ "force": false }), json!({ "force": "path" })] {
            refused_for(&mut s, &dir, "file.save", p, &taken);
        }
        assert!(s.doc().unwrap().modified() && !versions.exists(), "{what}: no version is kept of a file that was not replaced");
        // An empty folder holds nothing to lose.
        std::fs::remove_dir_all(&taken).unwrap();
        std::fs::create_dir_all(&taken).unwrap();
        run(&mut s, "file.save", json!({}));
        assert!(taken.join("glyphs/contents.plist").is_file(), "{what}");
        // Now the UFO is the document's own.
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 612 }));
        run(&mut s, "file.save", json!({}));
        // Back to two masters for the next round.
        std::fs::remove_dir_all(&dir).unwrap();
        run(&mut duo(&dir), "file.saveAs", json!({ "path": ds }));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Save As to a designspace replaces what the caller says, and nothing else that is there.
#[test]
fn save_as_a_designspace_replaces_only_what_force_names() {
    let dir = temp("save-as-foreign");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (ds, bold) = (out.join("Duo.designspace"), out.join("TestSans-Bold.ufo"));

    // A UFO beside the new file.
    foreign_ufo(&bold);
    let mut s = duo(&dir);
    for p in [json!({ "path": ds }), json!({ "path": ds, "force": "path" })] {
        refused_for(&mut s, &dir, "file.saveAs", p, &bold);
    }
    refused_for(&mut s, &dir, "file.save", json!({ "path": ds }), &bold);
    assert!(s.execute("file.saveAs", &json!({ "path": ds, "force": "all" })).is_err());
    run(&mut s, "file.saveAs", json!({ "path": ds, "force": true }));
    assert!(std::fs::read_to_string(bold.join("glyphs/A_.glif")).unwrap().contains("width=\"700\""));

    // Another document over that .designspace: "path" replaces it with the UFOs it names.
    let mut s = duo(&dir);
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 613, "layer": "m02" }));
    refused_for(&mut s, &dir, "file.saveAs", json!({ "path": ds }), &ds);
    let other = out.join("Other.designspace");
    refused_for(&mut s, &dir, "file.saveAs", json!({ "path": other, "force": "path" }), &bold);
    run(&mut s, "file.saveAs", json!({ "path": ds, "force": "path" }));
    assert!(std::fs::read_to_string(bold.join("glyphs/A_.glif")).unwrap().contains("width=\"613\""));

    // A copy beside the document's own UFOs, unless another program changed them.
    run(&mut s, "file.saveAs", json!({ "path": out.join("Copy.designspace") }));
    std::fs::write(bold.join("glyphs/A_.glif"), "changed elsewhere, and longer or shorter than it was").unwrap();
    let again = out.join("Again.designspace");
    refused_for(&mut s, &dir, "file.saveAs", json!({ "path": again }), &bold);

    // A folder of that name stops the save before the UFOs are written.
    let folder = dir.join("new/Folder.designspace");
    std::fs::create_dir_all(&folder).unwrap();
    let before = tree(&dir);
    assert!(s.execute("file.saveAs", &json!({ "path": folder, "force": true })).is_err());
    assert_eq!(tree(&dir), before);
    assert!(!dir.join("new/TestSans-Bold.ufo").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A UFO export replaces what this document exported, while nothing else changed it.
#[test]
fn a_ufo_export_replaces_only_its_own_ufos() {
    let dir = temp("export-foreign");
    let out = dir.join("out");
    let (regular, bold) = (out.join("TestSans-Regular.ufo"), out.join("TestSans-Bold.ufo"));
    foreign_ufo(&bold);
    let mut s = duo(&dir);
    refused_for(&mut s, &dir, "file.exportUfo", json!({ "destination": out }), &bold);
    assert!(!regular.exists());
    run(&mut s, "file.exportUfo", json!({ "destination": out, "force": true }));
    // The second export keeps the first one's Bold in mind.
    run(&mut s, "file.exportUfo", json!({ "destination": out, "masters": ["m01"] }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 614 }));
    run(&mut s, "file.exportUfo", json!({ "destination": out }));
    assert!(std::fs::read_to_string(regular.join("glyphs/A_.glif")).unwrap().contains("width=\"614\""));
    // Another document, and a UFO changed since.
    refused_for(&mut duo(&dir), &dir, "file.exportUfo", json!({ "destination": out, "masters": ["m01"] }), &regular);
    std::fs::write(regular.join("glyphs/A_.glif"), "changed elsewhere, and longer or shorter than it was").unwrap();
    refused_for(&mut s, &dir, "file.exportUfo", json!({ "destination": out }), &regular);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A master that is deleted or renamed leaves its UFO behind: undo and the old name give it that UFO back, while
/// nothing else changed it.
#[test]
fn a_master_that_comes_back_gets_its_ufo_back() {
    let dir = temp("master-back");
    let ds = dir.join("Duo.designspace");
    run(&mut duo(&dir), "file.saveAs", json!({ "path": ds }));
    let bold = dir.join("TestSans-Bold.ufo");
    let deleted_and_saved = || {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": ds }));
        run(&mut s, "font.master.remove", json!({ "masters": ["m02"] }));
        run(&mut s, "file.save", json!({}));
        assert!(!std::fs::read_to_string(&ds).unwrap().contains("TestSans-Bold.ufo") && bold.exists());
        run(&mut s, "edit.undo", json!({}));
        s
    };
    let mut s = deleted_and_saved();
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 615, "layer": "m02" }));
    run(&mut s, "file.save", json!({}));
    assert!(std::fs::read_to_string(bold.join("glyphs/A_.glif")).unwrap().contains("width=\"615\""));

    let mut s = deleted_and_saved();
    std::fs::write(bold.join("glyphs/A_.glif"), "changed elsewhere, and longer or shorter than it was").unwrap();
    refused_for(&mut s, &dir, "file.save", json!({}), &bold);
    // An export leaves things out: it does not go over what a save wrote.
    let mut s = duo(&dir);
    let out = dir.join("saved");
    std::fs::create_dir_all(&out).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": out.join("Duo.designspace") }));
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Elsewhere.glyphs") }));
    refused_for(&mut s, &dir, "file.exportUfo", json!({ "destination": out, "masters": ["m01"] }), &out.join("TestSans-Regular.ufo"));
    // The document's own earlier file, as it left it.
    run(&mut s, "file.saveAs", json!({ "path": out.join("Duo.designspace") }));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Replace, the answer to a file changed on disk, is about the document's files and not about another UFO in the way.
#[test]
fn replacing_a_changed_file_stops_at_a_ufo_that_is_not_the_documents() {
    let dir = temp("force-changed");
    let ds = dir.join("Duo.designspace");
    run(&mut duo(&dir), "file.saveAs", json!({ "path": ds }));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ds }));
    run(&mut s, "font.master.add", json!({ "name": "Black" }));
    let (regular, black) = (dir.join("TestSans-Regular.ufo/glyphs/A_.glif"), dir.join("TestSans-Black.ufo"));
    std::fs::write(&regular, "changed elsewhere, and longer or shorter than it was").unwrap();
    foreign_ufo(&black);
    assert!(s.execute("file.save", &json!({ "force": "path" })).unwrap_err().to_string().contains("changed on disk"));
    let asked = s.query("file.questions", &json!({ "command": "file.save", "params": {} })).unwrap();
    let answer = asked["questions"][0]["answers"][0]["params"].clone();
    assert_eq!(answer["force"], "changed", "{asked}");
    refused_for(&mut s, &dir, "file.save", answer.clone(), &black);
    std::fs::remove_dir_all(&black).unwrap();
    run(&mut s, "file.save", answer);
    assert!(std::fs::read_to_string(&regular).unwrap().contains("<glyph") && black.join("metainfo.plist").is_file());

    // The .designspace is gone, and one of its UFOs is not as the document left it.
    std::fs::remove_file(&ds).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options().write(true).open(&regular).unwrap().set_modified(later).unwrap();
    refused_for(&mut s, &dir, "file.save", json!({}), &dir.join("TestSans-Regular.ufo"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A save that fails at its last file leaves none of the others.
#[test]
fn a_designspace_that_cannot_be_written_leaves_no_ufos() {
    let dir = temp("retry");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut s = duo(&dir);
    // No file system here takes a name this long, and the .designspace is written last.
    let long = out.join(format!("{}.designspace", "x".repeat(300)));
    let e = s.execute("file.saveAs", &json!({ "path": long })).unwrap_err().to_string();
    assert!(e.contains("put back as they were"), "{e}");
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    run(&mut s, "file.saveAs", json!({ "path": out.join("Duo.designspace") }));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A UFO a save failed before it got to is not the document's: when another program makes one there, only `true`
/// replaces it.
#[test]
fn a_ufo_a_failed_save_did_not_get_to_is_not_the_documents() {
    let dir = temp("not-reached");
    let ds = dir.join("Duo.designspace");
    let mut s = duo(&dir);
    run(&mut s, "file.saveAs", json!({ "path": ds }));
    let copied = run(&mut s, "font.master.duplicate", json!({ "masters": ["m02"] }));
    run(&mut s, "font.master.set", json!({ "masters": [copied["masters"][0]["id"]], "name": "Zed" }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 715, "layer": "m02" }));

    // Bold is written, the save fails at Regular, and Zed comes after it. Bold is put back.
    let bold = std::fs::read(dir.join("TestSans-Bold.ufo/glyphs/A_.glif")).unwrap();
    let (glyphs, aside) = (dir.join("TestSans-Regular.ufo/glyphs"), dir.join("aside"));
    std::fs::rename(&glyphs, &aside).unwrap();
    std::fs::write(&glyphs, "a file").unwrap();
    assert!(s.execute("file.save", &json!({ "force": true })).is_err());
    std::fs::remove_file(&glyphs).unwrap();
    std::fs::rename(&aside, &glyphs).unwrap();
    assert_eq!(std::fs::read(dir.join("TestSans-Bold.ufo/glyphs/A_.glif")).unwrap(), bold);
    let zed = dir.join("TestSans-Zed.ufo");
    assert!(!zed.exists());

    foreign_ufo(&zed);
    refused_for(&mut s, &dir, "file.save", json!({ "force": "changed" }), &zed);
    std::fs::remove_dir_all(&zed).unwrap();
    run(&mut s, "file.save", json!({ "force": "changed" }));
    assert!(zed.join("metainfo.plist").is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The font info of a package says how its glyph files are read: a save in another version that stops anywhere leaves
/// every file as it was, takes back the new ones, and the package opens as before. The next try needs no force.
#[test]
fn a_package_save_that_fails_halfway_puts_every_file_back() {
    let dir = temp("half-package");
    let pkg = dir.join("Test.glyphspackage");
    let single = dir.join("Test.glyphs");
    std::fs::write(&single, V3).unwrap();
    let mut first = Session::new();
    run(&mut first, "file.open", json!({ "path": single }));
    run(&mut first, "file.saveAs", json!({ "path": pkg }));
    let whole = tree(&dir);
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": pkg }));
    run(&mut s, "glyph.newGlyph", json!({ "name": "A.alt" }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 640 }));

    let failed = |s: &mut Session, what: &str| {
        let before = tree(&dir);
        let e = s.execute("file.saveAs", &json!({ "path": pkg, "version": 2, "force": true })).unwrap_err().to_string();
        assert!(e.contains("put back as they were"), "{what}: {e}");
        assert_eq!(tree(&dir), before, "{what}");
        assert_eq!(s.font().unwrap().source.glyphs_version, Some(3), "{what}");
    };
    // The font info, the new glyph and A are written before the save comes to B, where a folder is in the way.
    let (b, aside) = (pkg.join("glyphs/B_.glyph"), dir.join("aside"));
    std::fs::rename(&b, &aside).unwrap();
    std::fs::create_dir(&b).unwrap();
    std::fs::write(b.join("in the way"), "x").unwrap();
    failed(&mut s, "in the middle");
    std::fs::remove_dir_all(&b).unwrap();
    std::fs::rename(&aside, &b).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let glyphs = pkg.join("glyphs");
        let mode = |mode| std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o555);
        // Root may write any folder.
        if std::fs::write(glyphs.join("probe"), b"").is_err() {
            failed(&mut s, "a folder that takes nothing");
        } else {
            std::fs::remove_file(glyphs.join("probe")).unwrap();
        }
        mode(0o755);
    }
    assert_eq!(tree(&dir), whole);
    let mut again = Session::new();
    run(&mut again, "file.open", json!({ "path": pkg }));
    assert_eq!(again.font().unwrap().source.glyphs_version, Some(3));
    assert_eq!(again.font().unwrap().glyph("A").unwrap().layers.first().unwrap().width, 600.0);

    run(&mut s, "file.saveAs", json!({ "path": pkg, "version": 2 }));
    let mut again = Session::new();
    run(&mut again, "file.open", json!({ "path": pkg }));
    assert_eq!(again.font().unwrap().source.glyphs_version, Some(2));
    assert_eq!(again.font().unwrap().glyph("A").unwrap().layers.first().unwrap().width, 640.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An export over an earlier one that fails at the second master puts the first back.
#[test]
fn a_ufo_export_that_fails_halfway_puts_the_first_master_back() {
    let dir = temp("half-export");
    let mut s = duo(&dir);
    let out = dir.join("ufo");
    run(&mut s, "file.exportUfo", json!({ "destination": out }));
    for layer in ["m01", "m02"] {
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 715, "layer": layer }));
    }
    // Whichever master comes first, the other stops the export.
    for blocked in ["TestSans-Regular.ufo", "TestSans-Bold.ufo"] {
        let (glyphs, aside) = (out.join(blocked).join("glyphs"), dir.join("aside"));
        std::fs::rename(&glyphs, &aside).unwrap();
        std::fs::write(&glyphs, "a file").unwrap();
        let before = tree(&dir);
        assert!(s.execute("file.exportUfo", &json!({ "destination": out, "force": true })).is_err(), "{blocked}");
        assert_eq!(tree(&dir), before, "{blocked}");
        std::fs::remove_file(&glyphs).unwrap();
        std::fs::rename(&aside, &glyphs).unwrap();
    }
    run(&mut s, "file.exportUfo", json!({ "destination": out }));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A Save As that fails inside a new UFO leaves nothing in its place, so the next one there needs no force.
#[test]
fn a_ufo_that_could_not_be_written_whole_does_not_stop_the_next_try() {
    let dir = temp("half-ufo");
    let plain = dir.join("Plain.ufo");
    run(&mut Session::with_document(), "file.saveAs", json!({ "path": plain }));
    // An archive can hold a file whose name no file system here takes.
    let mut files = tree(&plain);
    files.insert(format!("data/{}", "x".repeat(300)), b"kept".to_vec());
    let archive = dir.join("Long.ufoz");
    std::fs::write(&archive, glyphcraft_io_ufo::zip::write_ufoz(&files, "Long.ufo").unwrap()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": archive }));
    let before = tree(&dir);
    let out = dir.join("Out.ufo");
    assert!(s.execute("file.saveAs", &json!({ "path": out })).is_err());
    assert!(!out.exists() && tree(&dir) == before);
    assert_eq!(s.doc().unwrap().path.as_deref(), Some(archive.as_path()));
    run(&mut Session::with_document(), "file.saveAs", json!({ "path": out }));
    assert!(out.join("metainfo.plist").is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Two sources that reach one UFO by two spellings are saved while both have the same data for it, and refused, with
/// every file as it was, once they differ.
#[test]
fn two_spellings_of_one_ufo_with_different_data_are_refused() {
    let mut spellings = vec!["sub/../TestSans-Bold.ufo", "./TestSans-Bold.ufo", "sub/.././TestSans-Bold.ufo"];
    if cfg!(unix) {
        spellings.push("Linked.ufo");
    }
    for spelling in spellings {
        let dir = temp("one-place");
        let ds = dir.join("Duo.designspace");
        run(&mut duo(&dir), "file.saveAs", json!({ "path": ds }));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("TestSans-Bold.ufo"), dir.join("Linked.ufo")).unwrap();
        std::fs::remove_dir_all(dir.join("TestSans-Regular.ufo")).unwrap();
        let text = std::fs::read_to_string(&ds).unwrap();
        assert!(text.contains("\"TestSans-Regular.ufo\""), "{text}");
        std::fs::write(&ds, text.replace("\"TestSans-Regular.ufo\"", &format!("\"{spelling}\""))).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": ds }));
        let before = tree(&dir);
        run(&mut s, "file.save", json!({}));
        assert_eq!(tree(&dir), before, "{spelling}: nothing changed");
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 616, "layer": "m01" }));
        for p in [json!({}), json!({ "force": true })] {
            let e = s.execute("file.save", &p).unwrap_err().to_string();
            assert!(e.contains(spelling) && e.contains("same place"), "{e}");
            assert_eq!(tree(&dir), before, "{spelling} {p}");
        }
        assert!(s.doc().unwrap().modified(), "{spelling}: the edit is still there");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// A source named `./A.ufo` is saved into `A.ufo` and keeps its spelling, and a new master is not given that UFO.
#[test]
fn a_source_named_with_a_dot_folder_saves_and_keeps_its_spelling() {
    let dir = temp("dot-folder");
    let ds = dir.join("Duo.designspace");
    run(&mut duo(&dir), "file.saveAs", json!({ "path": ds }));
    std::fs::create_dir_all(dir.join("masters")).unwrap();
    std::fs::rename(dir.join("TestSans-Bold.ufo"), dir.join("TestSans-Black.ufo")).unwrap();
    std::fs::rename(dir.join("TestSans-Regular.ufo"), dir.join("masters/Regular.ufo")).unwrap();
    let text = std::fs::read_to_string(&ds).unwrap();
    let text = text.replace("\"TestSans-Bold.ufo\"", "\"./TestSans-Black.ufo\"").replace("\"TestSans-Regular.ufo\"", "\"masters/./Regular.ufo\"");
    std::fs::write(&ds, &text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ds }));
    for (layer, value) in [("m01", 611), ("m02", 622)] {
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": value, "layer": layer }));
    }
    run(&mut s, "file.save", json!({}));
    let saved = std::fs::read_to_string(&ds).unwrap();
    assert!(saved.contains("\"./TestSans-Black.ufo\"") && saved.contains("\"masters/./Regular.ufo\""), "{saved}");
    let width =
        |ufo: &str, value: u32| std::fs::read_to_string(dir.join(ufo).join("glyphs/A_.glif")).unwrap().contains(&format!("width=\"{value}\""));
    assert!(width("masters/Regular.ufo", 611) && width("TestSans-Black.ufo", 622));
    assert!(!dir.join("TestSans-Regular.ufo").exists() && !dir.join("TestSans-Bold.ufo").exists());

    run(&mut s, "font.master.add", json!({ "name": "Black" }));
    run(&mut s, "file.save", json!({}));
    assert!(dir.join("TestSans-Black-2.ufo/metainfo.plist").is_file());
    assert!(width("TestSans-Black.ufo", 622), "the UFO the file names is as it was");

    // A name that is no UFO in a folder is refused.
    for bad in [".", "masters/.", "masters//Regular.ufo"] {
        s.edit("name", |font| {
            use glyphcraft_engine::model::{Family, plist::Value};
            let master = std::sync::Arc::make_mut(&mut font.masters).last_mut().unwrap();
            master.extra.insert(Family::Designspace, "filename", Value::String(bad.into()));
            Ok(())
        })
        .unwrap();
        let before = tree(&dir);
        let e = s.execute("file.save", &json!({ "force": true })).unwrap_err().to_string();
        assert!(e.contains("not a relative path"), "{bad}: {e}");
        assert_eq!(tree(&dir), before, "{bad}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Two masters exported into a folder where the names of both lead to one UFO are refused.
#[cfg(unix)]
#[test]
fn a_ufo_export_through_links_to_one_folder_is_refused() {
    let dir = temp("export-one-place");
    let out = dir.join("out");
    std::fs::create_dir_all(dir.join("one")).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    for name in ["TestSans-Regular.ufo", "TestSans-Bold.ufo"] {
        std::os::unix::fs::symlink(dir.join("one"), out.join(name)).unwrap();
    }
    let e = duo(&dir).execute("file.exportUfo", &json!({ "destination": out, "force": true })).unwrap_err().to_string();
    assert!(e.contains("same place"), "{e}");
    assert_eq!(std::fs::read_dir(dir.join("one")).unwrap().count(), 0, "nothing was written");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The reply of a save into another UFO layer counts glyphs, not the layers of their masters.
#[test]
fn a_save_into_another_layer_counts_glyphs() {
    let dir = temp("layer-count");
    let single = dir.join("Duo.glyphs");
    std::fs::write(&single, two_masters()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    let ds = dir.join("Duo.designspace");
    run(&mut s, "file.saveAs", json!({ "path": ds }));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ds }));
    let glyphs = s.font().unwrap().glyphs.len();
    let saved = run(&mut s, "file.save", json!({ "layer": "drafts" }));
    assert_eq!(saved["layer"], json!({ "name": "drafts", "glyphs": glyphs, "skipped": 0 }), "{saved}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A save into another layer writes only that layer, so what else changed stays in the document,
/// unsaved, and the next save writes it and keeps the layer.
#[test]
fn a_save_into_another_layer_keeps_the_documents_other_edits() {
    let dir = temp("layer-edits");
    let mut s = Session::with_document();
    let ufo = dir.join("One.ufo");
    run(&mut s, "file.saveAs", json!({ "path": ufo }));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 640 }));
    run(&mut s, "kerning.setPair", json!({ "left": "A", "right": "V", "value": -40 }));
    let width = |s: &Session| s.font().unwrap().glyph("A").unwrap().layer("m01").unwrap().width;

    let saved = run(&mut s, "file.save", json!({ "layer": "drafts" }));
    assert_eq!(saved["unsaved"], true, "{saved}");
    assert!(s.doc().unwrap().modified());
    assert_eq!(width(&s), 640.0);
    assert_eq!(s.font().unwrap().kerning.ltr.get("m01", "A", "V"), Some(-40.0));
    let on_disk = |folder: &str| std::fs::read_to_string(ufo.join(folder).join("A_.glif")).unwrap_or_default();
    assert!(!on_disk("glyphs").contains("width=\"640\""), "the default layer is as it was");

    let saved = run(&mut s, "file.save", json!({}));
    assert!(saved["filesWritten"].as_u64().unwrap() > 0, "{saved}");
    assert!(on_disk("glyphs").contains("width=\"640\""));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo }));
    assert!(
        s.font().unwrap().glyph("A").unwrap().layers.iter().any(|l| l.info.name.as_deref() == Some("drafts") && l.width == 640.0),
        "the layer is still there"
    );
    // Nothing else changed: the document is what the file holds.
    let saved = run(&mut s, "file.save", json!({ "layer": "drafts" }));
    assert_eq!(saved["unsaved"], false, "{saved}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_ufo_export_does_not_replace_the_documents_own_ufos() {
    let dir = temp("export-own");
    let single = dir.join("Duo.glyphs");
    std::fs::write(&single, two_masters()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    let ds = dir.join("Duo.designspace");
    run(&mut s, "file.saveAs", json!({ "path": ds }));
    let before = tree(&dir);
    for destination in [dir.clone(), dir.join("elsewhere/..")] {
        let e = s.execute("file.exportUfo", &json!({ "destination": destination })).unwrap_err().to_string();
        assert!(e.contains("own file"), "{e}");
        assert_eq!(tree(&dir), before);
    }
    // A change another program makes in one of them is not saved over.
    let info = dir.join("TestSans-Bold.ufo/fontinfo.plist");
    let mut changed = std::fs::read(&info).unwrap();
    changed.extend_from_slice(b"<!-- changed elsewhere -->\n");
    std::fs::write(&info, &changed).unwrap();
    let e = s.execute("file.save", &json!({})).unwrap_err().to_string();
    assert!(e.contains("changed on disk"), "{e}");
    assert_eq!(std::fs::read(&info).unwrap(), changed);
    // One that cannot be written stops the export before the first is.
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("TestSans-Bold.ufo"), "a file").unwrap();
    assert!(s.execute("file.exportUfo", &json!({ "destination": other })).is_err());
    assert!(!other.join("TestSans-Regular.ufo").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn masters_export_as_ufos() {
    let dir = temp("export-ufo");
    let single = dir.join("Duo.glyphs");
    std::fs::write(&single, two_masters()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    let out = run(&mut s, "file.exportUfo", json!({ "destination": dir.join("ufo") }));
    assert_eq!(out["files"].as_array().unwrap().len(), 2, "{out}");
    assert!(dir.join("ufo/TestSans-Bold.ufo/glyphs/A_.glif").is_file());
    assert!(std::fs::read_to_string(dir.join("ufo/TestSans-Bold.ufo/glyphs/A_.glif")).unwrap().contains("width=\"700\""));
    let one = run(&mut s, "file.exportUfo", json!({ "destination": dir.join("one"), "masters": ["m01"] }));
    assert_eq!(one["files"].as_array().unwrap().len(), 1);
    let twice = run(&mut s, "file.exportUfo", json!({ "destination": dir.join("twice"), "masters": ["m01", "m01"] }));
    assert_eq!(twice["files"].as_array().unwrap().len(), 1, "a master named twice is written once: {twice}");
    assert!(s.execute("file.exportUfo", &json!({ "destination": dir.join("x"), "masters": ["nope"] })).is_err());
    // The document keeps its own file and format.
    assert_eq!(s.doc().unwrap().path.as_deref(), Some(single.as_path()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_ufo_is_not_written_into_a_folder_that_is_not_one() {
    let dir = temp("ufo-refuse");
    let target = dir.join("Folder.ufo");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("notes.txt"), "mine").unwrap();
    let mut s = Session::new();
    run(&mut s, "file.new", json!({ "familyName": "New" }));
    assert!(s.execute("file.saveAs", &json!({ "path": target })).is_err());
    assert_eq!(std::fs::read_to_string(target.join("notes.txt")).unwrap(), "mine");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A smart glyph `_part.box` with two properties (Width and Height, 0 to 100, default at the
/// bottom of both) and three pole layers in master m01: the default 100 by 100, Width at its top
/// 300 wide, Height at its top 300 high. `boxes` uses it twice at Width 50, Height 25 (a 200 by
/// 150 box): moved by (10, 20), and mirrored around x = 250.
fn smart_font() -> glyphcraft_engine::model::Font {
    use glyphcraft_engine::model::*;
    let mut font = Font::new("Smart Test");
    let pole = |id: &str, top_w: bool, top_h: bool, path: Path| {
        let mut l = Layer::new("m01", 100.0);
        if id != "m01" {
            l.id = id.into();
        }
        l.shapes.push(Shape::Path(path));
        let poles = vec![SmartPole { property: "Width".into(), top: top_w }, SmartPole { property: "Height".into(), top: top_h }];
        l.info = LayerInfoBox::new(LayerInfo {
            name: (id != "m01").then(|| id.to_string()),
            attrs: LayerAttrs { smart_poles: poles, ..Default::default() },
            ..Default::default()
        });
        l
    };
    let mut part = Glyph::new("_part.box");
    let prop =
        |name: &str| PartProperty { name: name.into(), bottom_value: 0.0, top_value: 100.0, bottom_name: None, top_name: None, extra: Extra::new() };
    part.info = GlyphInfoBox::new(GlyphInfo { parts: vec![prop("Width"), prop("Height")], ..Default::default() });
    part.layers.push(pole("m01", false, false, Path::rect(0.0, 0.0, 100.0, 100.0)));
    part.layers.push(pole("wide", true, false, Path::rect(0.0, 0.0, 300.0, 100.0)));
    part.layers.push(pole("tall", false, true, Path::rect(0.0, 0.0, 100.0, 300.0)));
    font.glyphs.push(part);
    let values = ComponentInfoBox::new(ComponentInfo {
        smart_values: vec![SmartValue { property: "Width".into(), value: 50.0 }, SmartValue { property: "Height".into(), value: 25.0 }],
        ..Default::default()
    });
    let mut boxes = Glyph::new("boxes");
    let mut layer = Layer::new("m01", 600.0);
    let mut moved = Component::new("_part.box", 10.0, 20.0);
    moved.info = values.clone();
    let mut mirrored = Component::new("_part.box", 0.0, 0.0);
    mirrored.transform = Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 500.0, 0.0]);
    mirrored.info = values;
    layer.shapes.extend([Shape::Component(moved), Shape::Component(mirrored)]);
    boxes.layers.push(layer);
    font.glyphs.push(boxes);
    font
}

/// The GLIF text of `glyph` in a UFO folder.
fn glif(ufo: &Path, glyph: &str) -> String {
    let dir = ufo.join("glyphs");
    std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .find(|t| t.contains(&format!("<glyph name=\"{glyph}\"")))
        .unwrap_or_else(|| panic!("no {glyph} in {}", dir.display()))
}

/// Each contour of a GLIF as its points, turned to start at its lowest-leftmost point so that
/// contours compare without regard to their start.
#[allow(clippy::indexing_slicing, clippy::string_slice)]
fn contours(glif: &str) -> Vec<Vec<(f64, f64)>> {
    let attr = |el: &str, name: &str| -> f64 {
        let rest = el.split(&format!(" {name}=\"")).nth(1).unwrap();
        rest[..rest.find('"').unwrap()].parse().unwrap()
    };
    glif.split("<contour>")
        .skip(1)
        .map(|c| {
            let body = &c[..c.find("</contour>").unwrap()];
            let mut pts: Vec<(f64, f64)> = body.split("<point").skip(1).map(|p| (attr(p, "x"), attr(p, "y"))).collect();
            let start = (0..pts.len()).min_by(|&a, &b| pts[a].partial_cmp(&pts[b]).unwrap()).unwrap();
            pts.rotate_left(start);
            pts
        })
        .collect()
}

#[test]
#[allow(clippy::indexing_slicing)]
fn smart_components_are_written_as_outlines_when_asked() {
    let dir = temp("smart");
    let mut s = Session::new();
    s.add_document(smart_font(), None).unwrap();

    // Default: the components stay, with their values in the glyph lib.
    let kept = dir.join("Kept.ufo");
    run(&mut s, "file.saveAs", json!({"path": kept, "format": "ufo"}));
    let text = glif(&kept, "boxes");
    assert_eq!(text.matches("<component base=\"_part.box\"").count(), 2, "{text}");
    assert!(text.contains("com.schriftgestaltung.componentsSmartComponentValues"), "{text}");

    // Outlines: Width 50 and Height 25 are halfway and a quarter up their ranges, so the box is
    // 100 + 200 / 2 wide and 100 + 200 / 4 high, then moved; the mirrored copy keeps its
    // counter-clockwise direction.
    let drawn = dir.join("Drawn.ufo");
    let out = run(&mut s, "file.saveAs", json!({"path": drawn, "format": "ufo", "smartComponents": "outlines"}));
    assert!(out["losses"].to_string().contains("smart components written as outlines"), "{out}");
    let text = glif(&drawn, "boxes");
    assert!(!text.contains("<component"), "{text}");
    assert_eq!(
        contours(&text),
        [vec![(10.0, 20.0), (210.0, 20.0), (210.0, 170.0), (10.0, 170.0)], vec![(300.0, 0.0), (500.0, 0.0), (500.0, 150.0), (300.0, 150.0)],]
    );
    // The document keeps its components.
    let layer = &s.font().unwrap().glyphs.get("boxes").unwrap().layers[0];
    assert!(layer.shapes.iter().all(|x| matches!(x, glyphcraft_engine::model::Shape::Component(_))));

    // Export UFO draws them by default, as the reference's Decompose Smart Stuff does.
    let export = dir.join("export");
    run(&mut s, "file.exportUfo", json!({"destination": export}));
    let ufo = std::fs::read_dir(&export).unwrap().flatten().next().unwrap().path();
    assert!(!glif(&ufo, "boxes").contains("<component"));

    let err = s.execute("file.saveAs", &json!({"path": dir.join("x.glyphs"), "smartComponents": "outlines"})).unwrap_err();
    assert!(err.to_string().contains("smartComponents"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The document id the app passes to Save is this session's only, so the log line, which can be
/// copied and run again elsewhere, leaves it out.
#[test]
fn save_logs_its_parameters_without_the_session_document_id() {
    let dir = temp("save-log");
    let mut s = Session::with_document();
    let path = dir.join("Logged.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path.to_string_lossy()}));
    let id = s.doc().unwrap().id;
    run(&mut s, "file.save", json!({"document": id, "force": true}));
    let log = &s.extensions().log;
    let last = log.get(log.len() - 1).unwrap();
    let glyphcraft_engine::log::LogKind::Command { command, params, error: None, .. } = &last.kind else { panic!("{last:?}") };
    assert_eq!((command.as_str(), params), ("file.save", &json!({"force": true})));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `V3` with a stem hint on `A` and a background on `B`.
fn v3_with_hint_and_background() -> String {
    let hint =
        "hints = (\n{\nhorizontal = 1;\norigin = (0,1);\ntarget = (0,2);\ntype = Stem;\n}\n);\nlayerId = m01;\nwidth = 600;\n}\n);\nunicode = 65;";
    let background = "background = {\nshapes = (\n{\nclosed = 1;\nnodes = (\n(0,0,l),\n(100,0,l),\n(100,100,l)\n);\n}\n);\n};\nlayerId = m01;\nwidth = 600;\n}\n);\nunicode = 66;";
    V3.replacen("layerId = m01;\nwidth = 600;\n}\n);\nunicode = 65;", hint, 1).replacen(
        "layerId = m01;\nwidth = 600;\n}\n);\nunicode = 66;",
        background,
        1,
    )
}

/// A glyph's name, code points, layer widths and hints.
type Print = (String, Vec<u32>, Vec<f64>, Vec<String>);

/// What a round trip must keep: each glyph's code points, widths and hints, in a version-free form.
fn fingerprint(s: &Session) -> Vec<Print> {
    let font = &s.doc().unwrap().font;
    let hint = |v: &glyphcraft_model::plist::Value| {
        let d = v.as_dict().unwrap();
        let text = |k: &str| match d.get(k) {
            Some(glyphcraft_model::plist::Value::String(t)) => t.as_str().replace(['{', '}', ' '], ""),
            Some(glyphcraft_model::plist::Value::Array(a)) => {
                a.items.iter().filter_map(|i| i.as_num()).map(|n| n.as_f64().to_string()).collect::<Vec<_>>().join(",")
            }
            _ => String::new(),
        };
        format!("{} {} {}", d.get("type").and_then(|t| t.as_str()).unwrap_or(""), text("origin"), text("target"))
    };
    font.glyphs
        .iter()
        .map(|g| {
            let widths = g.layers.iter().map(|l| l.width).collect();
            let hints = g.layers.iter().flat_map(|l| l.info.hints.iter()).map(|h| hint(&h.value)).collect();
            (g.name.clone(), g.unicodes.clone(), widths, hints)
        })
        .collect()
}

#[test]
fn save_as_converts_a_glyphs_file_between_format_versions() {
    let dir = temp("versions");
    let path = dir.join("Test.glyphs");
    std::fs::write(&path, v3_with_hint_and_background()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let original = fingerprint(&s);
    assert_eq!(original[0].3, ["Stem 0,1 0,2"], "{original:?}");

    let v2 = dir.join("Two.glyphs");
    let report = run(&mut s, "file.lossReport", json!({ "format": "glyphs", "version": 2 }));
    let saved = run(&mut s, "file.saveAs", json!({ "path": v2, "version": 2 }));
    assert_eq!((saved["version"].as_u64(), &saved["losses"]), (Some(2), &report["losses"]), "{saved}");
    let text = std::fs::read_to_string(&v2).unwrap();
    assert!(!text.contains(".formatVersion") && text.contains("origin = \"{0, 1}\";"), "{text}");
    assert_eq!(s.doc().unwrap().font.source.glyphs_version, Some(2), "the document takes the version it was saved in");

    let mut two = Session::new();
    let opened = run(&mut two, "file.open", json!({ "path": v2 }));
    assert_eq!(opened["version"], 2);
    assert_eq!(fingerprint(&two), original, "version 2 keeps the glyphs, widths and hints");
    let v3 = dir.join("Three.glyphs");
    let saved = run(&mut two, "file.saveAs", json!({ "path": v3, "version": 3 }));
    assert_eq!(saved["version"], 3);
    let mut three = Session::new();
    assert_eq!(run(&mut three, "file.open", json!({ "path": v3 }))["version"], 3);
    assert_eq!(fingerprint(&three), original, "and back in version 3");
    assert!(std::fs::read_to_string(&v3).unwrap().contains("origin = (0,1);"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_version_set_in_the_font_settings_converts_after_a_native_save_too() {
    let dir = temp("set-version");
    let path = dir.join("Test.glyphs");
    std::fs::write(&path, v3_with_hint_and_background()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let original = fingerprint(&s);
    run(&mut s, "font.settings.set", json!({ "fileFormatVersion": 2 }));
    let native = dir.join("Test.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": native }));
    let mut again = Session::new();
    run(&mut again, "file.open", json!({ "path": native }));
    let source = &again.font().unwrap().source;
    assert_eq!((source.glyphs_version, source.kept_version()), (Some(2), 3));
    let v2 = dir.join("Two.glyphs");
    run(&mut again, "file.saveAs", json!({ "path": v2 }));
    assert!(std::fs::read_to_string(&v2).unwrap().contains("origin = \"{0, 1}\";"));
    assert_eq!(fingerprint(&again), original);
    assert_eq!(again.font().unwrap().source.kept_version(), 2, "the document goes on in the form of the file");
    // Set back, nothing is left to convert.
    run(&mut s, "font.settings.set", json!({ "fileFormatVersion": 3 }));
    assert_eq!(s.font().unwrap().source.glyphs_kept_version, None);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The save in another version that does not come to its end: cancelled while the new file is checked, or refused by
/// the disk after that.
#[test]
fn a_save_in_another_version_that_stops_leaves_the_file_and_the_document_as_they_were() {
    use glyphcraft_engine::{EngineError, io, work};
    let dir = temp("version-stops");
    let path = dir.join("Test.glyphs");
    let text = v3_with_hint_and_background();
    std::fs::write(&path, &text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let before = s.font().unwrap().clone();

    let mut font = before.clone();
    font.source.set_glyphs_version(2);
    let token = work::Token::new();
    token.cancel();
    let cancelled = work::with(token, None, || io::save(&font, &path, io::SaveFormat::Glyphs).map(|_| ()));
    assert!(matches!(cancelled, Err(EngineError::Cancelled)), "{cancelled:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    // No file system here takes a name this long.
    let long = dir.join(format!("{}.glyphs", "x".repeat(300)));
    assert!(s.execute("file.saveAs", &json!({ "path": long, "version": 2 })).is_err());
    assert_eq!(*s.font().unwrap(), before);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing is left beside the file");
    run(&mut s, "file.save", json!({}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "the document is still a version 3 file");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_save_in_another_version_nobody_could_open_again_is_refused() {
    let dir = temp("version-unreadable");
    let path = dir.join("Test.glyphs");
    // A key of version 3, which version 2 does not know, with something no version 3 file has there.
    let text = "{\n.appVersion = \"1192\";\nfamilyName = Old;\nfontMaster = (\n{\nid = m01;\n}\n);\nglyphs = (\n{\nglyphname = A;\nlayers = (\n{\nlayerId = m01;\nshapes = odd;\nwidth = 600;\n}\n);\n}\n);\nunitsPerEm = 1000;\nversionMajor = 1;\nversionMinor = 0;\n}\n";
    std::fs::write(&path, text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let before = s.font().unwrap().clone();
    for (path, format) in [(path.clone(), "glyphs"), (dir.join("New.glyphs"), "glyphs"), (dir.join("New.glyphspackage"), "glyphspackage")] {
        let p = json!({ "path": path, "format": format, "version": 3, "force": true });
        let why = s.execute("file.saveAs", &p).unwrap_err().to_string();
        assert!(why.contains("could not be opened again, because of glyph `A`"), "{why}");
        assert_eq!(*s.font().unwrap(), before);
    }
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["Test.glyphs"], "nothing new is written");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn contextual_kerning_is_reported_going_from_version_4_to_3() {
    let dir = temp("version4");
    let mut font = glyphcraft_model::Font::new("Context");
    font.source.glyphs_version = Some(4);
    let master = font.masters[0].id.clone();
    std::sync::Arc::make_mut(&mut font.kerning).context.push(glyphcraft_model::KernContext { context: "A' B".into(), values: vec![(master, -20.0)] });
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let report = run(&mut s, "file.lossReport", json!({ "format": "glyphs", "version": 3 }));
    let items = |r: &Value| -> Vec<String> {
        r["losses"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|e| e["items"].as_array().cloned().unwrap_or_default())
            .filter_map(|i| i.as_str().map(str::to_string))
            .collect()
    };
    assert!(items(&report).iter().any(|i| i == "contextual kerning (1 context)"), "{report}");
    assert!(!items(&run(&mut s, "file.lossReport", json!({ "format": "glyphs", "version": 4 }))).iter().any(|i| i.starts_with("contextual")));
    let saved = run(&mut s, "file.saveAs", json!({ "path": dir.join("Three.glyphs"), "version": 3 }));
    assert_eq!(saved["losses"], report["losses"]);
    assert!(s.execute("file.saveAs", &json!({ "path": dir.join("x.glyphs"), "version": 4, "strict": true })).is_ok(), "version 4 loses nothing");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn save_as_writes_a_ufo_3_as_a_ufo_2() {
    let dir = temp("ufo2");
    let single = dir.join("Test.glyphs");
    std::fs::write(&single, v3_with_hint_and_background()).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": single }));
    let ufo3 = dir.join("Test.ufo");
    run(&mut s, "file.saveAs", json!({ "path": ufo3 }));
    assert!(ufo3.join("glyphs.public.background").is_dir(), "a UFO 3 holds the background as a layer");

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo3 }));
    let report = run(&mut s, "file.lossReport", json!({ "format": "ufo", "version": 2 }));
    let ufo2 = dir.join("Two.ufo");
    let saved = run(&mut s, "file.saveAs", json!({ "path": ufo2, "version": 2 }));
    assert_eq!((saved["version"].as_u64(), &saved["losses"]), (Some(2), &report["losses"]), "{saved}");
    let layers = saved["losses"].as_array().unwrap().iter().find(|e| e["what"].as_str().is_some_and(|w| w.contains("UFO 2"))).cloned();
    assert_eq!(layers.map(|l| l["glyphs"].clone()), Some(json!(["B"])), "{saved}");
    assert!(std::fs::read_to_string(ufo2.join("metainfo.plist")).unwrap().contains("<integer>2</integer>"));
    assert!(!ufo2.join("layercontents.plist").exists() && !ufo2.join("glyphs.public.background").exists());
    assert!(std::fs::read_to_string(ufo2.join("glyphs/A_.glif")).unwrap().contains("format=\"1\""));

    let mut two = Session::new();
    let opened = run(&mut two, "file.open", json!({ "path": ufo2 }));
    assert_eq!((opened["format"].as_str(), opened["version"].as_u64(), opened["glyphs"].as_u64()), (Some("ufo"), Some(2), Some(2)));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// H6.fmt.1: an image among the shapes (version 4) is saved as the layer image where the format
/// has no image shapes, and the loss report says so. A UFO keeps the shapes and their places.
#[test]
fn image_shapes_are_the_layer_image_in_version_3_and_stay_shapes_in_a_ufo() {
    use glyphcraft_engine::imagery::{Rgba8, to_png};
    use glyphcraft_engine::model::{Image, Shape};
    let dir = temp("image-shapes");
    let names = ["a.png", "b.png"];
    for (name, red) in names.into_iter().zip([10, 20]) {
        let png = to_png(&Rgba8 { width: 1, height: 1, pixels: vec![red, 0, 0, 255] }).unwrap();
        std::fs::write(dir.join(name), png).unwrap();
    }
    for (path, version) in [(dir.join("Img.glyphs"), 3), (dir.join("Img.ufo"), 3)] {
        // A fresh document for each format: a save leaves the document as it was written.
        let mut s = Session::with_document();
        s.edit("images", |f| {
            let mut g = f.glyph_mut("A")?;
            let layer = g.layers.first_mut().unwrap();
            for name in names {
                // Absolute, as a document never saved stores the files placed in it.
                let file = dir.join(name).to_str().unwrap().to_string();
                layer.shapes.push(Shape::Image(Box::new(Image { path: Some(file), ..Default::default() })));
            }
            Ok(())
        })
        .unwrap();
        let saved = run(&mut s, "file.saveAs", json!({"path": path, "version": version}));
        let text = saved.to_string();
        let ufo = path.extension().is_some_and(|e| e == "ufo");
        assert_eq!(text.contains("images among the shapes"), !ufo, "{path:?}: {text}");
        let mut back = Session::new();
        run(&mut back, "file.open", json!({"path": path}));
        let font = back.font().unwrap();
        let layer = font.glyph("A").unwrap().layers.first().unwrap();
        let among: Vec<&str> = layer.shapes.iter().filter_map(|s| if let Shape::Image(i) = s { i.path.as_deref() } else { None }).collect();
        let shown = layer.info.image.as_ref().and_then(|i| i.path.as_deref());
        if ufo {
            assert_eq!((among, shown), (vec!["a.png", "b.png"], None), "{path:?}");
        } else {
            assert_eq!((among, shown), (Vec::new(), Some("a.png")), "{path:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A native file of format version 99 with a key beside `font` and one in it.
fn newer_file(path: &Path) -> Vec<u8> {
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let text = std::fs::read_to_string(path).unwrap().replacen("\"version\": 3", "\"version\": 99", 1).replacen(
        "\"font\": {",
        "\"later\": 7,\n  \"font\": {\n    \"fromTheFuture\": [1],",
        1,
    );
    std::fs::write(path, &text).unwrap();
    text.into_bytes()
}

#[test]
fn a_newer_native_file_opens_view_only_and_is_never_written_over() {
    let dir = temp("newer");
    let path = dir.join("Newer.glyphcraft");
    let bytes = newer_file(&path);
    let mut s = Session::new();
    let reply = run(&mut s, "file.open", json!({ "path": path }));
    assert_eq!((&reply["viewOnly"], &reply["newerVersion"], &reply["format"]), (&json!(true), &json!(99), &json!("glyphcraft")), "{reply}");
    let warning = reply["warnings"][0].as_str().unwrap();
    assert!(warning.contains("version 99") && warning.contains("up to 3"), "{warning}");
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 610 }));
    for (id, p) in [("file.save", json!({})), ("file.save", json!({ "path": path, "force": true, "dropNewer": true }))] {
        let e = s.execute(id, &p).unwrap_err().to_string();
        assert!(e.contains("version 99"), "{e}");
    }
    let other = dir.join("Older.glyphcraft");
    let e = s.execute("file.saveAs", &json!({ "path": other })).unwrap_err().to_string();
    assert!(e.contains("dropNewer") && e.contains("2 keys"), "{e}");
    assert!(!other.exists());
    let e = s.execute("file.saveAs", &json!({ "path": other, "dropNewer": true, "strict": true })).unwrap_err().to_string();
    assert!(!other.exists(), "{e}");
    let saved = run(&mut s, "file.saveAs", json!({ "path": other, "dropNewer": true }));
    assert_eq!(saved["losses"][0]["entries"], 2, "{saved}");
    let text = std::fs::read_to_string(&other).unwrap();
    assert!(text.contains("\"version\": 3") && !text.contains("later") && !text.contains("fromTheFuture"), "{text}");
    // Accepted once: the document now saves as any other, and undo does not bring the keys into a file.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "file.save", json!({}));
    assert!(!std::fs::read_to_string(&other).unwrap().contains("fromTheFuture"));
    assert!(s.execute("file.saveAs", &json!({ "path": path, "force": true })).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    // Recovered work on it stays view-only, whether this build or the newer one left the copy.
    let copy = dir.join("copy.glyphcraft");
    let own = String::from_utf8(bytes.clone()).unwrap().replacen("\"version\": 99", "\"version\": 3", 1).into_bytes();
    for left in [&own, &bytes] {
        std::fs::write(&copy, left).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.openRecovered", json!({ "path": copy, "original": path }));
        assert!(s.execute("file.save", &json!({ "force": true })).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    // A copy the newer build left of work that had no file is view-only too.
    let mut s = Session::new();
    let r = run(&mut s, "file.openRecovered", json!({ "path": copy }));
    assert!(r["warnings"][0].as_str().unwrap().contains("version 99"), "{r}");
    let e = s.execute("file.saveAs", &json!({ "path": dir.join("kept.glyphcraft") })).unwrap_err().to_string();
    assert!(e.contains("dropNewer"), "{e}");

    // A known key of another shape keeps the refusal.
    let changed = String::from_utf8(bytes).unwrap().replacen("\"units_per_em\": 1000", "\"units_per_em\": {\"x\": 1000}", 1);
    std::fs::write(&path, changed).unwrap();
    let e = Session::new().execute("file.open", &json!({ "path": path })).unwrap_err().to_string();
    assert!(e.contains("version 99"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_native_file_over_the_set_size_is_compressed() {
    let dir = temp("threshold");
    let compressed = |p: &Path| std::fs::read(p).unwrap().starts_with(&[0x1f, 0x8b]);
    let mut s = Session::new();
    for (name, limit, want) in [("under", 10_000_000, false), ("over", 100, true), ("off", 0, false)] {
        run(&mut s, "settings.set", json!({ "id": "files.compressNativeAbove", "value": limit }));
        run(&mut s, "file.new", json!({}));
        let path = dir.join(format!("{name}.glyphcraft"));
        run(&mut s, "file.saveAs", json!({ "path": path }));
        assert_eq!(compressed(&path), want, "{name}");
    }
    // A file keeps the state it had, whatever the setting says later.
    run(&mut s, "settings.set", json!({ "id": "files.compressNativeAbove", "value": 100 }));
    run(&mut s, "file.save", json!({}));
    assert!(!compressed(&dir.join("off.glyphcraft")));
    run(&mut s, "file.new", json!({}));
    let path = dir.join("asked.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": path, "compress": false }));
    assert!(!compressed(&path), "`compress` decides over the setting");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A master renamed only in case keeps its UFO where the disk takes both names for one: the save is not stopped by the
/// UFO the document wrote itself, under either spelling.
#[cfg(target_os = "macos")]
#[test]
fn a_master_renamed_only_in_case_saves_into_its_own_ufo() {
    let dir = temp("case");
    let ds = dir.join("Duo.designspace");
    let mut s = duo(&dir);
    run(&mut s, "file.saveAs", json!({ "path": ds }));
    let bold = dir.join("TestSans-Bold.ufo");
    assert!(bold.is_dir());
    if !dir.join("TestSans-BOLD.ufo").exists() {
        // A disk that tells the two apart.
        std::fs::remove_dir_all(&dir).unwrap();
        return;
    }
    run(&mut s, "font.master.set", json!({ "masters": ["m02"], "name": "BOLD" }));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 715, "layer": "m02" }));
    run(&mut s, "file.save", json!({}));
    let text = std::fs::read_to_string(&ds).unwrap();
    assert!(text.contains("\"TestSans-BOLD.ufo\""), "the save goes by the new name: {text}");
    assert!(std::fs::read_to_string(bold.join("glyphs/A_.glif")).unwrap().contains("width=\"715\""));
    let ufos = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "ufo")).count();
    assert_eq!(ufos, 2);
    // Opened again, the two masters are still two.
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ds }));
    assert_eq!(s.font().unwrap().masters.len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}
