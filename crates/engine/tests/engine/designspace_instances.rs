//! Static instances of a designspace source: the names, classes and font information fontmake's
//! instancer gives them. The expected values are those fontmake 3.12.1 writes for the same
//! designspace and UFOs (`fontmake -m Slice.designspace -i -o ttf`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_interp::doc_rules::document_rules;
use glyphcraft_io_ufo::Files;
use glyphcraft_io_ufo::designspace;
use glyphcraft_model::Target;
use serde_json::{Value, json};
use skrifa::FontRef;
use skrifa::raw::TableProvider;

fn plist(body: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n{body}\n</plist>\n"
    )
    .into_bytes()
}

fn glif(name: &str, unicode: Option<&str>, right: u32) -> Vec<u8> {
    let unicode = unicode.map(|u| format!("<unicode hex=\"{u}\"/>")).unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"2\">\n<advance width=\"600\"/>{unicode}\n<outline><contour>\
<point x=\"50\" y=\"0\" type=\"line\"/><point x=\"{right}\" y=\"0\" type=\"line\"/><point x=\"{right}\" y=\"700\" type=\"line\"/><point x=\"50\" y=\"700\" type=\"line\"/>\
</contour></outline>\n</glyph>\n"
    )
    .into_bytes()
}

/// A UFO of family Slice with glyphs `A` (a box `stem` wide) and `A.alt` (twice as wide), and
/// `info` added to its font information.
fn ufo(style: &str, stem: u32, info: &str) -> Files {
    let fontinfo = format!(
        "<dict><key>familyName</key><string>Slice</string><key>styleName</key><string>{style}</string>\
<key>unitsPerEm</key><integer>1000</integer><key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer>\
<key>xHeight</key><integer>500</integer><key>capHeight</key><integer>700</integer>{info}</dict>"
    );
    BTreeMap::from([
        ("metainfo.plist".to_string(), plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
        ("fontinfo.plist".to_string(), plist(&fontinfo)),
        ("layercontents.plist".to_string(), plist("<array><array><string>public.default</string><string>glyphs</string></array></array>")),
        ("glyphs/contents.plist".to_string(), plist("<dict><key>A</key><string>A_.glif</string><key>A.alt</key><string>A_.alt.glif</string></dict>")),
        ("glyphs/A_.glif".to_string(), glif("A", Some("0041"), 50 + stem)),
        ("glyphs/A_.alt.glif".to_string(), glif("A.alt", None, 50 + 2 * stem)),
    ])
}

const DOC: &str = r#"<?xml version='1.0' encoding='UTF-8'?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="300" maximum="700" default="300">
      <map input="300" output="300"/>
      <map input="400" output="450"/>
      <map input="700" output="700"/>
    </axis>
  </axes>
  <rules>
    <rule name="heavy">
      <conditionset>
        <condition name="Weight" minimum="600" maximum="700"/>
      </conditionset>
      <sub name="A" with="A.alt"/>
    </rule>
  </rules>
  <sources>
    <source filename="Slice-Light.ufo" name="Slice Light">
      <location><dimension name="Weight" xvalue="300"/></location>
    </source>
    <source filename="Slice-Bold.ufo" name="Slice Bold">
      <location><dimension name="Weight" xvalue="700"/></location>
    </source>
  </sources>
  <instances>
    <instance familyname="Slice" stylename="Medium" filename="out/Slice-Medium.ufo">
      <location><dimension name="Weight" xvalue="500"/></location>
    </instance>
    <instance familyname="Slice Display" stylename="Bold" postscriptfontname="SliceDisplay-Bd" filename="out/SliceDisplay-Bold.ufo">
      <location><dimension name="Weight" xvalue="700"/></location>
    </instance>
    <instance familyname="Slice" stylename="Italic" filename="out/Slice-Italic.ufo">
      <location><dimension name="Weight" xvalue="400"/></location>
    </instance>
    <instance familyname="Slice" stylename="Book" stylemapfamilyname="Slice Book" stylemapstylename="regular" filename="out/Slice-Book.ufo">
      <location><dimension name="Weight" xvalue="350.6"/></location>
    </instance>
  </instances>
</designspace>
"#;

/// The two masters state names of their own style and weight classes (100 and 900) that no
/// instance takes.
fn sources() -> BTreeMap<String, Files> {
    let light = "<key>styleMapFamilyName</key><string>Slice Light</string><key>styleMapStyleName</key><string>regular</string>\
<key>postscriptFontName</key><string>Slice-Light</string><key>postscriptFullName</key><string>Slice Light</string>\
<key>openTypeNamePreferredSubfamilyName</key><string>Light</string><key>openTypeNameUniqueID</key><string>uid-light</string>\
<key>openTypeNameDesigner</key><string>Ann Example</string><key>openTypeOS2VendorID</key><string>TEST</string>\
<key>openTypeOS2WeightClass</key><integer>100</integer>";
    let bold = "<key>styleMapFamilyName</key><string>Slice</string><key>styleMapStyleName</key><string>bold</string>\
<key>postscriptFontName</key><string>Slice-Bold</string><key>openTypeOS2WeightClass</key><integer>900</integer>";
    BTreeMap::from([("Slice-Light.ufo".to_string(), ufo("Light", 100, light)), ("Slice-Bold.ufo".to_string(), ufo("Bold", 300, bold))])
}

struct Expected {
    style: &'static str,
    names: &'static [(u16, &'static str)],
    weight: u16,
    /// `fsSelection` bits 0, 5 and 6, and `head.macStyle`.
    selection: u16,
    mac_style: u16,
}

const EXPECTED: &[Expected] = &[
    Expected {
        style: "Medium",
        names: &[(1, "Slice Medium"), (2, "Regular"), (4, "Slice Medium"), (6, "Slice-Medium"), (9, "Ann Example"), (16, "Slice"), (17, "Medium")],
        weight: 460,
        selection: 0x40,
        mac_style: 0,
    },
    Expected {
        style: "Bold",
        names: &[(1, "Slice Display"), (2, "Bold"), (4, "Slice Display Bold"), (6, "SliceDisplay-Bd"), (9, "Ann Example")],
        weight: 700,
        selection: 0x20,
        mac_style: 1,
    },
    Expected {
        style: "Italic",
        names: &[(1, "Slice"), (2, "Italic"), (4, "Slice Italic"), (6, "Slice-Italic"), (9, "Ann Example")],
        weight: 366,
        selection: 0x01,
        mac_style: 2,
    },
    Expected {
        style: "Book",
        names: &[(1, "Slice Book"), (2, "Regular"), (4, "Slice Book"), (6, "Slice-Book"), (9, "Ann Example"), (16, "Slice"), (17, "Book")],
        weight: 333,
        selection: 0x40,
        mac_style: 0,
    },
];

#[test]
fn designspace_instances_take_names_and_classes_from_their_element_as_fontmake_does() {
    let font = designspace::read(DOC, &sources()).unwrap();
    let options = Options { skip_features: true, remove_overlap: false, ..Options::default() };
    for (index, case) in EXPECTED.iter().enumerate() {
        assert_eq!(font.instances[index].name, case.style);
        let out = compile(&font, &Target::Instance(index), Flavour::TrueType, &options).unwrap();
        let built = FontRef::new(&out.bytes).unwrap();
        let table = built.name().unwrap();
        let data = table.string_data();
        let records: Vec<(u16, String)> = table
            .name_record()
            .iter()
            .filter(|r| r.platform_id() == 3 && r.language_id() == 0x409 && matches!(r.name_id().to_u16(), 1 | 2 | 4 | 6 | 9 | 16 | 17))
            .map(|r| (r.name_id().to_u16(), r.string(data).unwrap().chars().collect()))
            .collect();
        let expected: Vec<(u16, String)> = case.names.iter().map(|(id, t)| (*id, (*t).to_string())).collect();
        assert_eq!(records, expected, "{}", case.style);
        let os2 = built.os2().unwrap();
        assert_eq!(os2.us_weight_class(), case.weight, "{}: the location gives the class, not the masters' classes", case.style);
        assert_eq!(os2.fs_selection().bits() & 0x61, case.selection, "{}", case.style);
        assert_eq!(built.head().unwrap().mac_style().bits(), case.mac_style, "{}", case.style);
        assert_eq!(os2.ach_vend_id().to_string(), "TEST", "{}: the default source's vendor is copied", case.style);
    }
}

/// The rules go by glyph names: they follow a renaming in the font and in the file, and Undo takes them back.
#[test]
fn the_rules_follow_renamed_glyphs_into_the_file() {
    let dir = glyphcraft_testkit::temp_dir("rules-rename");
    let _ = std::fs::remove_dir_all(&dir);
    for (ufo, files) in sources() {
        for (path, bytes) in files {
            let path = dir.join(&ufo).join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }
    std::fs::write(dir.join("Slice.designspace"), DOC).unwrap();
    let file = dir.join("saved").join("Slice.designspace");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();

    let run = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"));
    let subs = |s: &Session| document_rules(s.font().unwrap()).unwrap().rules[0].subs.clone();
    let pair = |a: &str, b: &str| vec![(a.to_string(), b.to_string())];
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": dir.join("Slice.designspace")}));
    run(&mut s, "file.saveAs", json!({"path": file}));
    let plain = std::fs::read_to_string(&file).unwrap();
    assert!(plain.contains(r#"<sub name="A" with="A.alt"/>"#), "{plain}");

    let r = run(&mut s, "edit.findAndReplace", json!({"glyphs": ["A", "A.alt"], "find": "A", "replace": "Z"}));
    assert_eq!(subs(&s), pair("Z", "Z.alt"));
    for name in ["A", "A.alt"] {
        assert!(r["updated"].as_array().unwrap().contains(&json!({"name": name, "place": "designspace rule `heavy`"})), "{r}");
    }
    run(&mut s, "file.save", json!({}));
    let renamed = plain.replace(r#"<sub name="A" with="A.alt"/>"#, r#"<sub name="Z" with="Z.alt"/>"#);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), renamed);

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(subs(&s), pair("A", "A.alt"));
    run(&mut s, "file.save", json!({}));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), plain);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A list of glyph names in the document's `<lib>` follows a renaming into the file.
#[test]
fn a_list_in_the_lib_follows_a_renamed_glyph_into_the_file() {
    let dir = glyphcraft_testkit::temp_dir("lib-rename");
    let _ = std::fs::remove_dir_all(&dir);
    for (ufo, files) in sources() {
        for (path, bytes) in files {
            let path = dir.join(&ufo).join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }
    let list = |name: &str| {
        format!(
            "  <lib>\n    <dict>\n      <key>public.skipExportGlyphs</key>\n      <array>\n        <string>{name}</string>\n      </array>\n    </dict>\n  </lib>\n"
        )
    };
    let file = dir.join("Slice.designspace");
    std::fs::write(&file, DOC.replace("</designspace>", &format!("{}</designspace>", list("A.alt")))).unwrap();

    let mut s = Session::new();
    s.execute("file.open", &json!({"path": file})).unwrap();
    let r = s.execute("glyph.rename", &json!({"glyph": "A.alt", "newName": "A.heavy", "updateInfo": false})).unwrap();
    let place = json!({"name": "A.alt", "place": "`public.skipExportGlyphs` of the font"});
    assert!(r["updated"].as_array().unwrap().contains(&place), "{r}");
    s.execute("file.save", &json!({})).unwrap();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("<string>A.heavy</string>") && !saved.contains("A.alt"), "{saved}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn style_map_names_the_element_leaves_out_are_ufo2ft_s_and_read_back_unchanged() {
    let font = designspace::read(DOC, &sources()).unwrap();
    let flags: Vec<(bool, bool, Option<&str>)> = font.instances.iter().map(|i| (i.is_bold, i.is_italic, i.link_style.as_deref())).collect();
    assert_eq!(flags, [(false, false, None), (true, false, None), (false, true, None), (false, false, None)]);
    let written = designspace::write(&font).unwrap();
    assert_eq!(written.document, DOC, "the kept document comes back as read");
}

/// The right edge of glyph `name`'s outline in a compiled font.
fn x_max(bytes: &[u8], order: &[String], name: &str) -> i16 {
    let font = FontRef::new(bytes).unwrap();
    let gid = order.iter().position(|n| n == name).unwrap();
    let glyf = font.glyf().unwrap();
    let loca = font.loca(None).unwrap();
    loca.get_glyf(skrifa::GlyphId::new(gid as u32), &glyf).unwrap().unwrap().x_max()
}

#[test]
fn designspace_rules_swap_glyphs_in_static_instances_and_vary_the_variable_font() {
    let font = designspace::read(DOC, &sources()).unwrap();
    let options = Options { skip_features: true, remove_overlap: false, ..Options::default() };
    // fontmake: Medium (design 500) keeps A; Bold (700, at a master) has A.alt's outline in A.
    let medium = compile(&font, &Target::Instance(0), Flavour::TrueType, &options).unwrap();
    assert_eq!((x_max(&medium.bytes, &medium.glyph_order, "A"), x_max(&medium.bytes, &medium.glyph_order, "A.alt")), (250, 450));
    let bold = compile(&font, &Target::Instance(1), Flavour::TrueType, &options).unwrap();
    assert_eq!((x_max(&bold.bytes, &bold.glyph_order, "A"), x_max(&bold.bytes, &bold.glyph_order, "A.alt")), (650, 350));

    // fontmake's variable font: `rvrn` substitutes A.alt for A from normalized 0.75 (design 600).
    let vf = glyphcraft_compile::var::compile_variable(
        &font,
        None,
        &Options { remove_overlap: false, ..Options::default() },
        &glyphcraft_compile::var::VariableOptions::default(),
    )
    .unwrap();
    let built = FontRef::new(&vf.compiled.bytes).unwrap();
    let gsub = built.gsub().unwrap();
    let tags: Vec<String> = gsub.feature_list().unwrap().feature_records().iter().map(|r| r.feature_tag().to_string()).collect();
    assert_eq!(tags, ["rvrn"]);
    let fv = gsub.feature_variations().unwrap().unwrap();
    let records = fv.feature_variation_records();
    assert_eq!(records.len(), 1);
    let set = records[0].condition_set(fv.offset_data()).transpose().unwrap().unwrap();
    let ranges: Vec<(u16, f32, f32)> = set
        .conditions()
        .iter()
        .map(|c| match c.unwrap() {
            skrifa::raw::tables::layout::Condition::Format1AxisRange(r) => {
                (r.axis_index(), r.filter_range_min_value().to_f32(), r.filter_range_max_value().to_f32())
            }
            _ => panic!("an axis range"),
        })
        .collect();
    assert_eq!(ranges, [(0, 0.75, 1.0)]);
}

/// `DOC` with `lib` on the instance at `at` (the text of its location's value) and `root` as the
/// designspace's own `public.fontInfo`.
fn with_public_info(at: &str, lib: &str, root: &str) -> String {
    let location = format!("<location><dimension name=\"Weight\" xvalue=\"{at}\"/></location>\n    </instance>");
    let own = format!(
        "<location><dimension name=\"Weight\" xvalue=\"{at}\"/></location>\n      <lib><dict><key>public.fontInfo</key><dict>{lib}</dict></dict></lib>\n    </instance>"
    );
    assert!(DOC.contains(&location));
    DOC.replace(&location, &own)
        .replace("  </instances>\n", &format!("  </instances>\n  <lib><dict><key>public.fontInfo</key><dict>{root}</dict></dict></lib>\n"))
}

const ROOT_INFO: &str = "<key>openTypeOS2VendorID</key><string>ROOT</string><key>openTypeHheaAscender</key><integer>880</integer>";

#[test]
fn public_font_info_goes_over_the_interpolated_values_and_the_location_classes() {
    let own = "<key>openTypeOS2WeightClass</key><integer>650</integer><key>openTypeOS2VendorID</key><string>INST</string>\
<key>openTypeNameDesigner</key><string>Bo Example</string><key>noSuchKey</key><integer>1</integer>\
<key>openTypeHheaLineGap</key><string>wide</string>";
    // Medium lies between the masters; the Italic instance takes the designspace's values only.
    let font = designspace::read(&with_public_info("500", own, ROOT_INFO), &sources()).unwrap();
    let options = Options { skip_features: true, remove_overlap: false, ..Options::default() };
    let medium = compile(&font, &Target::Instance(0), Flavour::TrueType, &options).unwrap();
    let built = FontRef::new(&medium.bytes).unwrap();
    assert_eq!(built.os2().unwrap().us_weight_class(), 650, "the instance's class wins over the location's");
    assert_eq!(built.os2().unwrap().ach_vend_id().to_string(), "INST", "over the designspace's");
    assert_eq!(built.hhea().unwrap().ascender().to_i16(), 880, "the designspace's value stays where the instance states none");
    let table = built.name().unwrap();
    let designer: Vec<String> = table
        .name_record()
        .iter()
        .filter(|r| r.platform_id() == 3 && r.name_id().to_u16() == 9)
        .map(|r| r.string(table.string_data()).unwrap().chars().collect())
        .collect();
    assert_eq!(designer, ["Bo Example"]);
    for key in ["noSuchKey", "openTypeHheaLineGap"] {
        assert!(medium.warnings.iter().any(|w| w.contains(key)), "{key}: {:?}", medium.warnings);
    }

    let italic = compile(&font, &Target::Instance(2), Flavour::TrueType, &options).unwrap();
    let built = FontRef::new(&italic.bytes).unwrap();
    assert_eq!(built.os2().unwrap().us_weight_class(), 366);
    assert_eq!(built.os2().unwrap().ach_vend_id().to_string(), "ROOT");
}

/// Writes `files` under `dir`.
fn put(dir: &std::path::Path, files: &Files) {
    for (name, bytes) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

#[test]
fn ufo_instances_rename_kerning_under_rules_and_take_their_source_s_classes() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-designspace-instances-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut all = sources();
    for (name, pair, alternate, class) in [("Slice-Light.ufo", -10, -20, "base"), ("Slice-Bold.ufo", -30, -40, "ligature")] {
        let ufo = all.get_mut(name).unwrap();
        ufo.insert(
            "kerning.plist".into(),
            plist(&format!(
                "<dict><key>A</key><dict><key>A</key><integer>{pair}</integer></dict><key>A.alt</key><dict><key>A.alt</key><integer>{alternate}</integer></dict></dict>"
            )),
        );
        ufo.insert("groups.plist".into(), plist("<dict><key>seen</key><array><string>A</string></array></dict>"));
        ufo.insert(
            "lib.plist".into(),
            plist(&format!("<dict><key>public.openTypeCategories</key><dict><key>A</key><string>{class}</string></dict></dict>")),
        );
    }
    for (name, files) in &all {
        put(&dir.join(name), files);
    }
    let own = "<key>openTypeOS2WeightClass</key><integer>650</integer>";
    let input = dir.join("Slice.designspace");
    std::fs::write(&input, with_public_info("700", own, ROOT_INFO)).unwrap();
    let params = serde_json::json!({"input": input, "all": true, "outputDir": dir.join("out"), "autohint": false});
    glyphcraft_engine::Session::new().execute("font.instantiate", &params).unwrap();

    let read = |ufo: &str, file: &str| -> String {
        let text = std::fs::read_to_string(dir.join("out").join(ufo).join(file)).unwrap();
        text.split_whitespace().collect()
    };
    // Bold holds the rule: `A` and `A.alt` trade their pairs and their places in groups.
    let kerning = read("SliceDisplay-Bold.ufo", "kerning.plist");
    assert!(kerning.contains("<key>A</key><dict><key>A</key><integer>-40</integer></dict>"), "{kerning}");
    assert!(kerning.contains("<key>A.alt</key><dict><key>A.alt</key><integer>-30</integer></dict>"), "{kerning}");
    let groups = read("SliceDisplay-Bold.ufo", "groups.plist");
    assert!(groups.contains("<key>seen</key><array><string>A.alt</string></array>"), "{groups}");
    // It sits on the Bold source, whose classes it takes; Medium keeps the default source's.
    let lib = read("SliceDisplay-Bold.ufo", "lib.plist");
    assert!(lib.contains("<key>public.openTypeCategories</key><dict><key>A</key><string>ligature</string></dict>"), "{lib}");
    let lib = read("Slice-Medium.ufo", "lib.plist");
    assert!(lib.contains("<key>public.openTypeCategories</key><dict><key>A</key><string>base</string></dict>"), "{lib}");
    let info = read("SliceDisplay-Bold.ufo", "fontinfo.plist");
    assert!(info.contains("<key>openTypeOS2WeightClass</key><integer>650</integer>"), "{info}");
    assert!(info.contains("<key>openTypeOS2VendorID</key><string>ROOT</string>"), "{info}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The UFOs include a file that stands beside the designspace, as many families share their feature code. Every way to
/// compile the font reads it, at a master and between two.
#[test]
fn feature_code_beside_a_designspace_is_read_by_checks_and_exports() {
    use glyphcraft_engine::Session;
    use serde_json::{Value, json};

    let dir = std::env::temp_dir().join(format!("glyphcraft-shared-features-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("features")).unwrap();
    std::fs::write(dir.join("features/rules.fea"), "feature ss01 { sub A by A.alt; } ss01;\n").unwrap();
    for (style, stem) in [("Light", 100), ("Bold", 200)] {
        let mut files = ufo(style, stem, "");
        files.insert("features.fea".into(), b"include(features/rules.fea);\n".to_vec());
        for (name, bytes) in files {
            let file = dir.join(format!("Slice-{style}.ufo")).join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
    }
    let path = dir.join("Slice.designspace");
    std::fs::write(&path, DOC).unwrap();
    let run = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));

    let r = run(&mut s, "audit.run", json!({ "scope": ["binary"], "includeIgnored": true }));
    assert!(!r.to_string().contains("could not be compiled"), "{}", r["warnings"]);
    // The four instances and the variable font, beside the source.
    let compiled = |r: &Value| r["target"]["fonts"].as_array().unwrap().iter().filter(|f| f["format"] == "ttf").count();
    assert_eq!(compiled(&r), 5, "{}", r["target"]);
    // The same when the run works on a copy on another thread, as a window's does.
    let mut away = glyphcraft_engine::Session::from(s.detached().unwrap().session());
    let r = run(&mut away, "audit.run", json!({ "scope": ["binary"], "includeIgnored": true }));
    assert_eq!(compiled(&r), 5, "{}", r["target"]);

    let r = run(&mut s, "glyph.listDependencies", json!({ "glyph": "A", "kind": "substitutions" }));
    assert_eq!(r["substitutions"][0]["glyph"], "A.alt", "{r}");

    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let r = run(&mut s, "font.compile", json!({ "formats": ["ttf"], "destination": out }));
    assert_eq!(r["skipped"], json!([]), "{r}");
    let r = run(&mut s, "font.compile", json!({ "formats": ["variable"], "destination": out }));
    assert_eq!(r["skipped"], json!([]), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The English names of a compiled font, by name ID.
fn english_names(bytes: &[u8]) -> BTreeMap<u16, String> {
    let font = FontRef::new(bytes).unwrap();
    let table = font.name().unwrap();
    let data = table.string_data();
    let english = table.name_record().iter().filter(|r| r.platform_id() == 3 && r.language_id() == 0x409);
    english.map(|r| (r.name_id().to_u16(), r.string(data).unwrap().chars().collect())).collect()
}

/// A variable font takes the names its default master states, so a new family name has to reach them: in every font
/// made afterwards, in the saved UFOs, and in one undo step.
#[test]
fn a_new_family_name_reaches_the_names_the_masters_state() {
    use glyphcraft_engine::Session;
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("glyphcraft-family-of-masters-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (style, stem, full) in [("Light", 100, "Slice Light"), ("Bold", 300, "Fat One")] {
        // The Bold states no unique identifier.
        let unique = if style == "Light" { "<key>openTypeNameUniqueID</key><string>1.0;TEST;Slice-Light</string>" } else { "" };
        let info = format!(
            "<key>openTypeNamePreferredFamilyName</key><string>Slice</string><key>openTypeNamePreferredSubfamilyName</key><string>{style}</string>\
<key>styleMapFamilyName</key><string>Slice {style}</string><key>styleMapStyleName</key><string>regular</string>\
<key>postscriptFontName</key><string>Slice-{style}</string><key>postscriptFullName</key><string>{full}</string>{unique}"
        );
        put(&dir.join(format!("Slice-{style}.ufo")), &ufo(style, stem, &info));
    }
    let path = dir.join("Slice.designspace");
    std::fs::write(&path, DOC).unwrap();
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": path })).unwrap();

    let variable = |s: &Session| {
        let options = Options { skip_features: true, remove_overlap: false, ..Options::default() };
        let var = glyphcraft_compile::var::VariableOptions::default();
        english_names(&glyphcraft_compile::var::compile_variable(s.font().unwrap(), None, &options, &var).unwrap().compiled.bytes)
    };
    let before = variable(&s);
    for id in [1, 3, 4, 6, 16] {
        assert!(before.get(&id).is_some_and(|name| name.contains("Slice")), "name {id} of {before:?}");
    }

    let r = s.execute("font.info.set", &json!({ "values": { "familyName": "Lector Pro" } })).unwrap();
    let after = variable(&s);
    // The unique identifier here holds the PostScript name, and one instance states a PostScript name.
    let new = |id: u16, name: &str| {
        let postscript = matches!(id, 3 | 6 | 25) || name == "SliceDisplay-Bd";
        name.replace("Slice", if postscript { "LectorPro" } else { "Lector Pro" })
    };
    let expected: BTreeMap<u16, String> = before.iter().map(|(id, name)| (*id, new(*id, name))).collect();
    assert_eq!(after, expected);
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains("postscriptFullName `Fat One` of the master `Bold`"), "{warnings}");
    assert!(!warnings.contains("`Slice"), "{warnings}");

    let options = Options { skip_features: true, remove_overlap: false, ..Options::default() };
    let medium = compile(s.font().unwrap(), &Target::Instance(0), Flavour::TrueType, &options).unwrap();
    assert_eq!(english_names(&medium.bytes).get(&1).map(String::as_str), Some("Lector Pro Medium"));

    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(variable(&s), before, "one step takes all names back");
    s.execute("edit.redo", &json!({})).unwrap();
    s.execute("file.save", &json!({})).unwrap();
    for style in ["Light", "Bold"] {
        let info = std::fs::read_to_string(dir.join(format!("Slice-{style}.ufo/fontinfo.plist"))).unwrap();
        assert!(!info.contains("Slice") && info.contains(&format!("LectorPro-{style}")), "{info}");
        assert_eq!(info.contains("openTypeNameUniqueID"), style == "Light", "a name only the default master states stays there: {info}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What only the default master's file states stays there after a change, unless leaving it out of another master's file
/// would say another value: the format's default, or not what the user gave that master.
#[test]
fn a_value_the_default_master_alone_stated_is_written_where_leaving_it_out_says_another() {
    use std::sync::Arc;

    use glyphcraft_engine::Session;
    use glyphcraft_model::plist::{Number, Value};
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("glyphcraft-stated-by-the-default-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (style, stem) in [("Light", 100), ("Bold", 300)] {
        let info = "<key>postscriptUnderlinePosition</key><integer>-75</integer><key>openTypeOS2TypoAscender</key><integer>750</integer>\
<key>openTypeOS2TypoDescender</key><integer>-250</integer>";
        put(&dir.join(format!("Slice-{style}.ufo")), &ufo(style, stem, if style == "Light" { info } else { "" }));
    }
    let path = dir.join("Slice.designspace");
    std::fs::write(&path, DOC).unwrap();
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": path })).unwrap();
    let number = |v: i64| Value::Number(Number::int(v));
    s.edit("Values", |font| {
        let info = Arc::make_mut(&mut font.info);
        info.params.set("underlinePosition", number(-120));
        info.params.set("typoDescender", number(-260));
        for m in Arc::make_mut(&mut font.masters) {
            m.params.remove("underlinePosition");
            m.params.remove("typoDescender");
            m.params.set("typoAscender", number(800));
        }
        Ok(())
    })
    .unwrap();
    s.execute("file.save", &json!({})).unwrap();
    for style in ["Light", "Bold"] {
        let info = std::fs::read_to_string(dir.join(format!("Slice-{style}.ufo/fontinfo.plist"))).unwrap();
        let info: String = info.split_whitespace().collect();
        assert!(info.contains("<key>postscriptUnderlinePosition</key><integer>-120</integer>"), "{style}: {info}");
        assert!(info.contains("<key>openTypeOS2TypoAscender</key><integer>800</integer>"), "{style}: {info}");
        assert_eq!(info.contains("<key>openTypeOS2TypoDescender</key><integer>-260</integer>"), style == "Light", "{style}: {info}");
        assert_eq!(info.contains("openTypeOS2TypoDescender"), style == "Light", "{style}: {info}");
    }
    let mut again = Session::new();
    again.execute("file.open", &json!({ "path": path })).unwrap();
    let font = again.font().unwrap();
    for m in font.masters.iter() {
        let value = |name: &str| m.params.get(name).or_else(|| font.info.params.get(name)).and_then(Value::as_num).map(|v| v.as_f64());
        assert_eq!((value("underlinePosition"), value("typoAscender")), (Some(-120.0), Some(800.0)), "{}", m.name);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save that writes the font's family name over one a UFO had of its own is asked about once: after it the file has
/// lost its name, and the line about it is no news.
#[test]
fn a_ufos_own_family_name_is_news_until_the_file_has_lost_it() {
    use glyphcraft_engine::Session;
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("glyphcraft-own-family-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    put(&dir.join("Slice-Light.ufo"), &ufo("Light", 100, ""));
    let mut bold = ufo("Bold", 300, "");
    let info = String::from_utf8(bold["fontinfo.plist"].clone()).unwrap().replace("<string>Slice</string>", "<string>Heavy</string>");
    bold.insert("fontinfo.plist".to_string(), info.into_bytes());
    put(&dir.join("Slice-Bold.ufo"), &bold);
    let path = dir.join("Slice.designspace");
    std::fs::write(&path, DOC).unwrap();
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": path })).unwrap();

    for (family, news) in [("Trio", true), ("Quad", false)] {
        s.execute("font.info.set", &json!({ "values": { "familyName": family } })).unwrap();
        let report = s.execute("file.lossReport", &json!({})).unwrap();
        let line = format!("family name in `Slice-Bold.ufo`: `Heavy`, its own when opened, replaced by `{family}`");
        assert!(report["losses"].to_string().contains(&line), "{report}");
        assert_eq!(report["fresh"].to_string().contains(&line), news, "{report}");
        s.execute("file.save", &json!({})).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}
