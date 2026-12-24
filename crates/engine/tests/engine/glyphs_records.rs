//! A designspace saved as `.glyphs`, opened and saved as a designspace again: what its files held
//! that the model has no field for comes back.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::Path;

use glyphcraft_engine::Session;
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn plist(body: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n{body}\n</plist>\n")
}

fn glif(name: &str, code: &str, more: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"2\">\n<advance width=\"500\"/>\n<unicode hex=\"{code}\"/>\n{more}\
<outline><contour><point x=\"50\" y=\"0\" type=\"line\"/><point x=\"300\" y=\"0\" type=\"line\"/><point x=\"300\" y=\"700\" type=\"line\"/></contour></outline>\n</glyph>\n"
    )
}

/// A UFO whose code point, note, mark colour, group order, feature code and layer colour are
/// `bold`'s or not.
fn write_ufo(dir: &Path, bold: bool) {
    let style = if bold { "Bold" } else { "Regular" };
    let code = if bold { "0391" } else { "0041" };
    let note = format!("<note>{style} note</note>\n");
    let members = if bold { "<string>B</string><string>A</string>" } else { "<string>A</string><string>B</string><string>gone</string>" };
    let color = if bold { "1,0,0,1" } else { "0,1,0,1" };
    let files = [
        ("metainfo.plist", plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
        (
            "fontinfo.plist",
            plist(&format!(
                "<dict><key>familyName</key><string>Kept</string><key>styleName</key><string>{style}</string><key>unitsPerEm</key><integer>1000</integer>\
<key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer><key>xHeight</key><integer>500</integer><key>capHeight</key><integer>700</integer></dict>"
            )),
        ),
        ("layercontents.plist", plist("<array><array><string>public.default</string><string>glyphs</string></array></array>")),
        ("glyphs/contents.plist", plist("<dict><key>A</key><string>A_.glif</string><key>B</key><string>B_.glif</string></dict>")),
        ("glyphs/layerinfo.plist", plist(&format!("<dict><key>color</key><string>{color}</string></dict>"))),
        ("glyphs/A_.glif", glif("A", code, &note)),
        ("glyphs/B_.glif", glif("B", "0042", "")),
        ("groups.plist", plist(&format!("<dict><key>figures</key><array>{members}</array><key>empty</key><array/></dict>"))),
        ("lib.plist", plist(&format!("<dict><key>com.example.flag</key><true/><key>com.example.style</key><string>{style}</string></dict>"))),
        ("features.fea", format!("# {style}\n")),
    ];
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// Two masters, a location label, a rule that swaps unrelated glyphs and a variable-font subset.
const DOCUMENT: &str = "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n\
<axes>\n<axis tag=\"wght\" name=\"Weight\" minimum=\"400\" maximum=\"700\" default=\"400\"/>\n</axes>\n\
<labels>\n<label name=\"Book\"><location><dimension name=\"Weight\" uservalue=\"400\"/></location></label>\n</labels>\n\
<rules>\n<rule name=\"swap\"><conditionset><condition name=\"Weight\" minimum=\"600\" maximum=\"700\"/></conditionset><sub name=\"A\" with=\"B\"/></rule>\n</rules>\n\
<sources>\n\
<source filename=\"Regular.ufo\" name=\"regular\"><location><dimension name=\"Weight\" xvalue=\"400\"/></location></source>\n\
<source filename=\"Bold.ufo\" name=\"bold\"><location><dimension name=\"Weight\" xvalue=\"700\"/></location></source>\n\
</sources>\n\
<variable-fonts>\n<variable-font name=\"Kept-Upright\"><axis-subsets><axis-subset name=\"Weight\"/></axis-subsets></variable-font>\n</variable-fonts>\n\
</designspace>\n";

/// Every file below `dir` outside the UFOs' `data` folders.
fn files(dir: &Path, prefix: &str, out: &mut BTreeMap<String, String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let name = format!("{prefix}{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            if e.file_name() != "data" {
                files(&e.path(), &format!("{name}/"), out);
            }
        } else {
            out.insert(name, String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()).into_owned());
        }
    }
}

#[test]
fn a_designspace_comes_back_from_a_glyphs_file() {
    let dir = temp_dir("glyphs-records");
    let source = dir.join("source");
    write_ufo(&source.join("Regular.ufo"), false);
    write_ufo(&source.join("Bold.ufo"), true);
    std::fs::write(source.join("Kept.designspace"), DOCUMENT).unwrap();
    let path = |p: &Path| p.to_str().unwrap().to_string();
    for folder in ["direct", "back", "middle"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }

    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path(&source.join("Kept.designspace"))}));
    run(&mut s, "file.saveAs", json!({"path": path(&dir.join("direct/Kept.designspace"))}));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path(&source.join("Kept.designspace"))}));
    let saved = run(&mut s, "file.saveAs", json!({"path": path(&dir.join("middle/Kept.glyphs"))}));
    assert!(!saved["losses"].to_string().contains("only the UFO or designspace files held"), "{saved}");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path(&dir.join("middle/Kept.glyphs"))}));
    run(&mut s, "file.saveAs", json!({"path": path(&dir.join("back/Kept.designspace"))}));

    let (mut direct, mut back) = (BTreeMap::new(), BTreeMap::new());
    files(&dir.join("direct"), "", &mut direct);
    files(&dir.join("back"), "", &mut back);
    assert_eq!(back.keys().collect::<Vec<_>>(), direct.keys().collect::<Vec<_>>());
    for (name, text) in &direct {
        let Some(found) = back.get(name) else { panic!("no {name}") };
        // The .glyphs file passed the anchors of parts on by itself; a UFO made of it says so in its filter list.
        let found = if name.ends_with(".ufo/lib.plist") { without_filters(found) } else { found.clone() };
        assert_eq!(&found, text, "{name}");
    }
}

/// `lib` without its filter list, which holds `propagateAnchors` alone.
fn without_filters(lib: &str) -> String {
    let (before, rest) = lib.split_once("<key>com.github.googlei18n.ufo2ft.filters</key>").unwrap();
    let (list, after) = rest.split_once("</array>").unwrap();
    assert_eq!((list.matches("<dict>").count(), list.contains("<string>propagateAnchors</string>")), (1, true), "{lib}");
    format!("{}{}", before.trim_end_matches([' ', '\t']), after.trim_start_matches('\n'))
}
