//! WOFF and WOFF2 metadata and private data through opens and exports.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::container::{self, Extras, woff, woff2};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-woff-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn plist(body: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n{body}\n</plist>\n")
}

/// A UFO with one glyph whose font information also holds `info`.
fn ufo(dir: &Path, info: &str) -> PathBuf {
    let ufo = dir.join("Web.ufo");
    std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
    let write = |path: &str, text: String| std::fs::write(ufo.join(path), text).unwrap();
    write("metainfo.plist", plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>"));
    write(
        "fontinfo.plist",
        plist(&format!(
            "<dict><key>familyName</key><string>Web</string><key>styleName</key><string>Regular</string>\
             <key>unitsPerEm</key><integer>1000</integer><key>ascender</key><integer>800</integer>\
             <key>descender</key><integer>-200</integer>{info}</dict>"
        )),
    );
    write("layercontents.plist", plist("<array><array><string>public.default</string><string>glyphs</string></array></array>"));
    write("glyphs/contents.plist", plist("<dict><key>A</key><string>A_.glif</string></dict>"));
    write(
        "glyphs/A_.glif",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"A\" format=\"2\"><advance width=\"600\"/><unicode hex=\"0041\"/>\
         <outline><contour><point x=\"60\" y=\"0\" type=\"line\"/><point x=\"560\" y=\"0\" type=\"line\"/>\
         <point x=\"300\" y=\"700\" type=\"line\"/></contour></outline></glyph>\n"
            .into(),
    );
    ufo
}

/// The version, metadata and private data of a web font.
type Blocks = ((u16, u16), Option<Vec<u8>>, Option<Vec<u8>>);

/// The blocks of the one file in `dir` with the extension `ext`.
fn blocks(dir: &Path, ext: &str) -> Blocks {
    let path = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == ext)).unwrap();
    let bytes = std::fs::read(path).unwrap();
    let u = if ext == "woff" { woff::decode(&bytes) } else { woff2::decode(&bytes) }.unwrap();
    (u.version, u.metadata, u.private)
}

fn export(s: &mut Session, dir: &Path) -> Value {
    run(s, "file.exportStatic", json!({"containers": ["plain", "woff", "woff2"], "destination": dir, "timestamp": 0}))
}

#[test]
fn ufo_woff_keys_become_the_metadata_of_both_web_files() {
    let dir = temp("ufo");
    let source = ufo(
        &dir,
        "<key>woffMajorVersion</key><integer>3</integer><key>woffMinorVersion</key><integer>7</integer>\
         <key>woffMetadataVendor</key><dict><key>name</key><string>Ada &amp; Sons</string><key>url</key><string>https://example.org/?a=1&amp;b=2</string></dict>\
         <key>woffMetadataCredits</key><dict><key>credits</key><array><dict><key>name</key><string>Bo</string><key>role</key><string>Design</string></dict>\
         <dict><key>name</key><string>Cy</string></dict></array></dict>\
         <key>woffMetadataDescription</key><dict><key>text</key><array><dict><key>text</key><string>A &lt;test&gt; face</string></dict>\
         <dict><key>text</key><string>Une police</string><key>language</key><string>fr</string></dict></array></dict>",
    );
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": source}));
    let out = dir.join("out");
    export(&mut s, &out);
    let expected = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<metadata version=\"1.0\">\n\
        \x20 <vendor name=\"Ada &amp; Sons\" url=\"https://example.org/?a=1&amp;b=2\"/>\n\
        \x20 <credits>\n    <credit name=\"Bo\" role=\"Design\"/>\n    <credit name=\"Cy\"/>\n  </credits>\n\
        \x20 <description>\n    <text>A &lt;test&gt; face</text>\n    <text xml:lang=\"fr\">Une police</text>\n  </description>\n\
        </metadata>\n";
    for ext in ["woff", "woff2"] {
        let (version, metadata, private) = blocks(&out, ext);
        assert_eq!(version, (3, 7), "{ext}");
        assert_eq!(String::from_utf8(metadata.unwrap()).unwrap(), expected, "{ext}");
        assert_eq!(private, None, "{ext}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_opened_web_font_writes_its_blocks_back_and_a_plain_one_gains_none() {
    let dir = temp("open");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": ufo(&dir, "")}));
    let first = dir.join("first");
    export(&mut s, &first);
    for ext in ["woff", "woff2"] {
        assert_eq!(blocks(&first, ext).1, None, "{ext}");
        assert_eq!(blocks(&first, ext).2, None, "{ext}");
    }
    let ttf = std::fs::read_dir(&first).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "ttf")).unwrap();
    let sfnt = std::fs::read(ttf).unwrap();

    let metadata = b"<?xml version=\"1.0\"?><metadata version=\"1.0\"><!-- kept \xc3\xa9 --></metadata>".to_vec();
    let private = vec![0, 255, 1, 2, 3];
    let extras = Extras { version: None, metadata: Some(metadata.clone()), private: Some(private.clone()) };
    for ext in ["woff", "woff2"] {
        let web = dir.join(format!("In.{ext}"));
        let bytes = if ext == "woff" {
            woff::encode(&sfnt, &extras)
        } else {
            woff2::encode(&sfnt, &woff2::Options { extras: extras.clone(), ..woff2::Options::default() })
        };
        std::fs::write(&web, bytes.unwrap()).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": web}));
        // The blocks travel with the document.
        let saved = dir.join(format!("{ext}.glyphcraft"));
        run(&mut s, "file.saveAs", json!({"path": saved}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": saved}));
        let out = dir.join(format!("from-{ext}"));
        export(&mut s, &out);
        for written in ["woff", "woff2"] {
            let (_, m, p) = blocks(&out, written);
            assert_eq!((m.as_ref(), p.as_ref()), (Some(&metadata), Some(&private)), "{ext} to {written}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_variable_web_font_gets_the_metadata() {
    let source = super::export::TWO_MASTERS.replace(
        "familyName = \"Test Sans\";",
        "customParameters = (\n{\nname = woffMetadataLicensee;\nvalue = {\nname = Acme;\n};\n}\n);\nfamilyName = \"Test Sans\";",
    );
    let dir = temp("variable");
    let path = dir.join("Two.glyphs");
    std::fs::write(&path, source).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    let out = run(&mut s, "file.exportVariable", json!({"containers": ["woff2"], "timestamp": 0}));
    let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
    assert_eq!(container::sniff(&bytes), Some(container::Kind::Woff2));
    let metadata = woff2::decode(&bytes).unwrap().metadata.unwrap();
    assert!(String::from_utf8(metadata).unwrap().contains("<licensee name=\"Acme\"/>"));
    std::fs::remove_dir_all(&dir).unwrap();
}
