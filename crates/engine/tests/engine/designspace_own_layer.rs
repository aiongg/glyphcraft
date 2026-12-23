//! Designspace sources that name a layer of a UFO no source uses through its default layer. Which data
//! such a source gives is what ufo2ft's instantiator reads (MIT): the default source's glyphs from its
//! layer and the rest from its UFO, and from any other such source the glyphs alone.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{self, xmlplist};
use glyphcraft_engine::model::{Font, Param, Target, ufo_kept};
use glyphcraft_io_ufo::Files;
use glyphcraft_io_ufo::designspace::{read, ufo_paths, write};
use glyphcraft_io_ufo::ufo::{kept_data_losses, write as write_ufo};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider};

type Ufos = BTreeMap<String, Files>;
/// A layer: its name, its directory, and the glyphs it has with their widths.
type LayerOf<'a> = (&'a str, &'a str, &'a [(&'a str, u32)]);
/// A source: its file name, name, layer and weight.
type SourceOf<'a> = (&'a str, &'a str, Option<&'a str>, u32);

fn plist(body: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n{body}\n</plist>\n"
    )
    .into_bytes()
}

/// A glyph with a one-letter name: a box 100 units narrower than its width.
fn glif(name: &str, width: u32) -> Vec<u8> {
    let (code, right) = (u32::from(name.chars().next().unwrap()), width - 50);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"2\">\n<advance width=\"{width}\"/>\n<unicode hex=\"{code:04X}\"/>\n\
<outline><contour><point x=\"50\" y=\"0\" type=\"line\"/><point x=\"{right}\" y=\"0\" type=\"line\"/><point x=\"{right}\" y=\"700\" type=\"line\"/>\
<point x=\"50\" y=\"700\" type=\"line\"/></contour></outline>\n</glyph>\n"
    )
    .into_bytes()
}

fn ufo(ascender: u32, kerning: i32, layers: &[LayerOf<'_>]) -> Files {
    let info = format!(
        "<dict><key>ascender</key><integer>{ascender}</integer><key>capHeight</key><integer>700</integer><key>descender</key><integer>-200</integer>\
<key>familyName</key><string>Own</string><key>unitsPerEm</key><integer>1000</integer><key>xHeight</key><integer>500</integer></dict>"
    );
    let kerning = format!("<dict><key>A</key><dict><key>V</key><integer>{kerning}</integer></dict></dict>");
    let list: String = layers.iter().map(|(name, dir, _)| format!("<array><string>{name}</string><string>{dir}</string></array>")).collect();
    let mut out = Files::from([
        ("metainfo.plist".to_string(), plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
        ("fontinfo.plist".to_string(), plist(&info)),
        ("kerning.plist".to_string(), plist(&kerning)),
        ("layercontents.plist".to_string(), plist(&format!("<array>{list}</array>"))),
    ]);
    for (_, dir, glyphs) in layers {
        let contents: String = glyphs.iter().map(|(g, _)| format!("<key>{g}</key><string>{g}_.glif</string>")).collect();
        out.insert(format!("{dir}/contents.plist"), plist(&format!("<dict>{contents}</dict>")));
        for (g, width) in *glyphs {
            out.insert(format!("{dir}/{g}_.glif"), glif(g, *width));
        }
    }
    out
}

fn document(sources: &[SourceOf<'_>]) -> String {
    let mut out = String::from(
        "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n  <axes>\n    \
         <axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\"/>\n  </axes>\n  <sources>\n",
    );
    for (file, name, layer, weight) in sources {
        let layer = layer.map(|l| format!(" layer=\"{l}\"")).unwrap_or_default();
        out.push_str(&format!(
            "    <source filename=\"{file}\" name=\"{name}\"{layer}>\n      <location>\n        \
             <dimension name=\"Weight\" xvalue=\"{weight}\"/>\n      </location>\n    </source>\n"
        ));
    }
    out.push_str("  </sources>\n</designspace>\n");
    out
}

/// `files` as this program writes them, read through their default layer.
fn as_written(files: Files) -> Files {
    let doc = document(&[("Own.ufo", "own", None, 300)]);
    let font = read(&doc, &Ufos::from([("Own.ufo".to_string(), files)])).unwrap();
    write(&font).unwrap().ufos.remove("Own.ufo").unwrap()
}

/// `Own.ufo` with the default layer named `default`, which has a glyph the layers `light` and `bold`
/// lack, and a background layer each for the default layer and for `light`.
fn own(default: &str) -> Files {
    as_written(ufo(
        800,
        -40,
        &[
            (default, "glyphs", &[("A", 500), ("B", 510), ("V", 520)]),
            ("light", "glyphs.light", &[("A", 600), ("V", 620)]),
            ("bold", "glyphs.bold", &[("A", 800), ("V", 840)]),
            ("public.background", "glyphs.public.background", &[("A", 530)]),
            ("light.background", "glyphs.light.background", &[("A", 630)]),
        ],
    ))
}

const LIGHT: SourceOf<'_> = ("Own.ufo", "light", Some("light"), 300);
const BOLD: SourceOf<'_> = ("Own.ufo", "bold", Some("bold"), 700);

fn two_layers(default: &str) -> (String, Ufos) {
    (document(&[LIGHT, BOLD]), Ufos::from([("Own.ufo".to_string(), own(default))]))
}

/// A UFO of its own for the light source, and the layer `bold` of another for the bold one.
fn other_master() -> (String, Ufos) {
    let light = as_written(ufo(800, -40, &[("public.default", "glyphs", &[("A", 600), ("V", 620)])]));
    let bold =
        as_written(ufo(900, -200, &[("public.default", "glyphs", &[("A", 500), ("B", 510)]), ("bold", "glyphs.bold", &[("A", 800), ("V", 840)])]));
    (document(&[("Light.ufo", "light", None, 300), BOLD]), Ufos::from([("Light.ufo".to_string(), light), ("Own.ufo".to_string(), bold)]))
}

fn width(font: &Font, glyph: &str, master: &str) -> Option<f64> {
    font.glyph(glyph).and_then(|g| g.layer(master)).map(|l| l.width)
}

fn changed(before: &Files, after: &Files) -> Vec<String> {
    let mut names: Vec<String> = before.keys().chain(after.keys()).filter(|k| before.get(*k) != after.get(*k)).cloned().collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn a_ufo_used_only_through_layers_is_read_and_written_as_it_was() {
    // A default layer may have any name, `foreground` being the one the reader gives it otherwise.
    for default in ["public.default", "foreground", "Drawing"] {
        let (doc, ufos) = two_layers(default);
        assert_eq!(ufo_paths(&doc).unwrap(), ["Own.ufo"], "{default}");
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(font.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["light", "bold"], "{default}");
        let widths = |g: &str| (width(&font, g, "light"), width(&font, g, "bold"));
        assert_eq!((widths("A"), widths("V"), widths("B")), ((Some(600.0), Some(800.0)), (Some(620.0), Some(840.0)), (None, None)), "{default}");
        assert_eq!(font.kerning.ltr.0.iter().map(|k| k.master.as_str()).collect::<Vec<_>>(), ["light"], "{default}");
        let out = write(&font).unwrap();
        assert_eq!(out.document, doc, "{default}");
        assert_eq!(out.ufos.keys().collect::<Vec<_>>(), ["Own.ufo"], "{default}");
        assert_eq!(changed(&ufos["Own.ufo"], &out.ufos["Own.ufo"]), Vec::<String>::new(), "{default}");
    }
}

#[test]
fn a_named_layer_is_edited_in_its_own_directory() {
    let (doc, ufos) = two_layers("public.default");
    let (doc_other, ufos_other) = other_master();
    for (doc, ufos, master, file) in [
        (&doc, &ufos, "light", "glyphs.light/A_.glif"),
        (&doc, &ufos, "bold", "glyphs.bold/A_.glif"),
        (&doc_other, &ufos_other, "bold", "glyphs.bold/A_.glif"),
    ] {
        let mut font = read(doc, ufos).unwrap();
        font.glyph_mut("A").unwrap().layer_mut(master).unwrap().width = 777.0;
        let out = write(&font).unwrap();
        assert_eq!(&out.document, doc, "{file}");
        assert_eq!(changed(&ufos["Own.ufo"], &out.ufos["Own.ufo"]), [file]);
        assert_eq!(width(&read(&out.document, &out.ufos).unwrap(), "A", master), Some(777.0), "{file}");
    }
}

#[test]
fn a_source_may_name_the_default_layer() {
    let doc = document(&[("Own.ufo", "light", Some("public.default"), 300), BOLD]);
    let ufos = Ufos::from([("Own.ufo".to_string(), own("public.default"))]);
    let font = read(&doc, &ufos).unwrap();
    assert_eq!((width(&font, "B", "light"), width(&font, "A", "bold")), (Some(510.0), Some(800.0)));
    let out = write(&font).unwrap();
    assert_eq!((out.document, changed(&ufos["Own.ufo"], &out.ufos["Own.ufo"])), (doc, Vec::new()));
}

#[test]
fn a_layer_the_ufo_lacks_and_a_layer_named_twice_are_refused() {
    let ufos = Ufos::from([("Own.ufo".to_string(), own("public.default"))]);
    let refused = |sources: &[SourceOf<'_>]| read(&document(sources), &ufos).unwrap_err().to_string();
    for sources in [&[("Own.ufo", "thin", Some("nowhere"), 300), BOLD], &[LIGHT, ("Own.ufo", "thin", Some("nowhere"), 700)]] {
        let message = refused(sources);
        assert!(message.contains("Own.ufo") && message.contains("`thin`") && message.contains("`nowhere`"), "{message}");
    }
    // `./Own.ufo` is the same UFO.
    for file in ["Own.ufo", "./Own.ufo"] {
        let message = refused(&[LIGHT, (file, "again", Some("light"), 700)]);
        assert!(message.contains("`light` and `again`"), "{message}");
    }
}

#[test]
fn copied_and_orphaned_layer_sources_get_a_place_of_their_own() {
    let (doc, ufos) = two_layers("public.default");
    let dir = temp_dir("own-layer-masters");
    let open = || {
        save(&dir, &doc, &ufos);
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path(&dir.join("Own.designspace"))}));
        s
    };
    let reopened = |s: &mut Session, name: &str| {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        run(s, "file.saveAs", json!({"path": path(&folder.join("Own.designspace"))}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path(&folder.join("Own.designspace"))}));
        s.doc().unwrap().font.clone()
    };

    // A copy of either source is a source with the same glyphs.
    for (master, a) in [("light", 600.0), ("bold", 800.0)] {
        let mut s = open();
        let copy = run(&mut s, "font.master.duplicate", json!({"masters": [master]}))["masters"][0]["id"].as_str().unwrap().to_string();
        let at = s.doc().unwrap().font.masters.iter().position(|m| m.id == copy).unwrap();
        let font = reopened(&mut s, &format!("copied-{master}"));
        assert_eq!(font.masters.len(), 3, "{master}");
        assert_eq!(width(&font, "A", &font.masters[at].id), Some(a), "{master}");
        assert_eq!((width(&font, "A", "light"), width(&font, "A", "bold")), (Some(600.0), Some(800.0)), "{master}");
    }

    // Without the source the UFO was read for, the other one has it.
    let mut s = open();
    run(&mut s, "font.master.remove", json!({"masters": ["light"]}));
    let font = reopened(&mut s, "removed");
    assert_eq!(font.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["bold"]);
    assert_eq!((width(&font, "A", "bold"), width(&font, "V", "bold")), (Some(800.0), Some(840.0)));
    assert_eq!(font.masters[0].own_layer(), Some("bold"));
}

/// [`own`] with something in every file a UFO can have.
fn full() -> Files {
    let mut files = own("public.default");
    let info = String::from_utf8(files["fontinfo.plist"].clone()).unwrap();
    let more = "<key>openTypeOS2VendorID</key><string>OWN </string><key>postscriptBlueValues</key><array><integer>-10</integer><integer>0</integer></array>\
<key>postscriptStemSnapH</key><array><integer>40</integer></array><key>guidelines</key><array><dict><key>x</key><integer>12</integer></dict></array></dict>";
    files.insert("fontinfo.plist".into(), info.replacen("</dict>", more, 1).into_bytes());
    let lists = |body: &str| plist(&format!("<dict>{body}</dict>"));
    files.insert(
        "groups.plist".into(),
        lists("<key>caps</key><array><string>A</string></array><key>public.kern1.A</key><array><string>A</string><string>V</string></array>"),
    );
    files.insert(
        "lib.plist".into(),
        lists("<key>org.example.kept</key><string>yes</string><key>public.glyphOrder</key><array><string>V</string><string>A</string><string>B</string></array>"),
    );
    files.insert("features.fea".into(), b"feature liga { sub A by V; } liga;\n".to_vec());
    files.insert("data/org.example.txt".into(), b"kept".to_vec());
    for (dir, color) in [("glyphs", "1,0,0,1"), ("glyphs.bold", "0,1,0,1")] {
        let lib = format!("<key>color</key><string>{color}</string><key>lib</key><dict><key>org.example.of</key><string>{dir}</string></dict>");
        files.insert(format!("{dir}/layerinfo.plist"), lists(&lib));
    }
    as_written(files)
}

/// The value a property list of a UFO holds, by its text.
fn value(bytes: &[u8]) -> plist::Value {
    xmlplist::parse(std::str::from_utf8(bytes).unwrap()).unwrap().root.without_spellings()
}

#[test]
fn a_removed_source_leaves_the_ufo_to_the_other_sources_of_it() {
    let regular = ("Own.ufo", "regular", Some("public.default"), 500);
    let main = ("Own.ufo", "main", None, 300);
    // The sources, the first being removed, and the layers that go: the removed one's and its background.
    let light: &[&str] = &["glyphs.light/", "glyphs.light.background/"];
    let table: [(&[SourceOf<'_>], &[&str]); 5] = [
        (&[LIGHT, BOLD], light),
        (&[LIGHT, BOLD, regular], light),
        (&[LIGHT, regular], light),
        (&[regular, BOLD], &["glyphs/", "glyphs.public.background/"]),
        (&[main, BOLD], &["glyphs/", "glyphs.public.background/"]),
    ];
    let ufos = Ufos::from([("Own.ufo".to_string(), full())]);
    for (sources, removed) in table {
        let what = format!("{sources:?}");
        let doc = document(sources);
        let font = read(&doc, &ufos).unwrap();
        assert_eq!(changed(&ufos["Own.ufo"], &write(&font).unwrap().ufos["Own.ufo"]), Vec::<String>::new(), "{what}: as read");
        let before: Vec<Option<f64>> = sources.iter().map(|(_, id, ..)| width(&font, "A", id)).collect();
        let mut s = session(font);
        run(&mut s, "font.master.remove", json!({"masters": [sources[0].1]}));
        let out = write(s.font().unwrap()).unwrap();
        let left: Vec<SourceOf<'_>> = sources[1..].to_vec();
        // The axis starts at the source that is the default one now.
        let sources_of = |doc: &str| doc.split_once("<sources>").unwrap().1.to_string();
        assert_eq!(sources_of(&out.document), sources_of(&document(&left)), "{what}");

        let mut expected = ufos["Own.ufo"].clone();
        expected.retain(|path, _| !removed.iter().any(|dir| path.starts_with(dir)));
        // A UFO has a default layer, with glyphs or without.
        expected.entry("glyphs/contents.plist".into()).or_insert_with(|| plist("<dict></dict>"));
        let after = &out.ufos["Own.ufo"];
        assert_eq!(after.keys().collect::<Vec<_>>(), expected.keys().collect::<Vec<_>>(), "{what}");
        for (path, bytes) in &expected {
            let (is, was) = (&after[path], bytes);
            if path == "layercontents.plist" {
                let (list, all) = (value(is), value(was));
                let gone = |dir: &str| dir != "glyphs" && removed.contains(&format!("{dir}/").as_str());
                let left: Vec<_> =
                    all.as_array().unwrap().items.iter().filter(|p| !gone(p.as_array().unwrap().items[1].as_str().unwrap())).cloned().collect();
                assert_eq!(list.as_array().unwrap().items, left, "{what}");
            } else if path == "fontinfo.plist" {
                // The font information names the source that has the UFO.
                let (plist::Value::Dict(mut is), plist::Value::Dict(mut was)) = (value(is), value(was)) else { panic!("{what}") };
                let style = |d: &plist::Dict| d.get("styleName").and_then(plist::Value::as_str).map(str::to_string);
                let named = if left[0].1 == "bold" { Some("bold".to_string()) } else { style(&was) };
                assert_eq!(style(&is), named, "{what}");
                is.retain(|k, _| k != "styleName");
                was.retain(|k, _| k != "styleName");
                assert_eq!(is.lookup(), was.lookup(), "{what}");
            } else if path.ends_with(".plist") {
                assert_eq!(value(is), value(was), "{what}: {path}");
            } else {
                assert_eq!(String::from_utf8_lossy(is), String::from_utf8_lossy(was), "{what}: {path}");
            }
        }
        // Every source left has its glyphs again.
        let back = read(&out.document, &out.ufos).unwrap();
        assert_eq!(left.iter().map(|(_, id, ..)| width(&back, "A", id)).collect::<Vec<_>>(), before[1..], "{what}");
    }
}

#[test]
fn a_layer_source_whose_ufo_nobody_has_is_not_written() {
    let mut font = read(&document(&[LIGHT, BOLD]), &Ufos::from([("Own.ufo".to_string(), full())])).unwrap();
    Arc::make_mut(&mut font.masters).remove(0);
    let message = write(&font).err().unwrap().to_string();
    assert!(message.contains("Own.ufo") && message.contains("`bold`") && message.contains("undo"), "{message}");
}

#[test]
fn a_copy_of_a_layer_of_another_sources_ufo_gets_a_layer_of_its_own() {
    let main = ("Own.ufo", "main", None, 300);
    let ufos = Ufos::from([("Own.ufo".to_string(), full())]);
    // Two sources the document has with one layer stay as they are: the second is read without glyphs.
    let doubled = document(&[main, BOLD, ("Own.ufo", "again", Some("bold"), 500)]);
    let out = write(&read(&doubled, &ufos).unwrap()).unwrap();
    assert_eq!((out.document, changed(&ufos["Own.ufo"], &out.ufos["Own.ufo"])), (doubled, Vec::new()));

    let mut s = session(read(&document(&[main, BOLD]), &ufos).unwrap());
    let copy = run(&mut s, "font.master.duplicate", json!({"masters": ["bold"]}))["masters"][0]["id"].as_str().unwrap().to_string();
    s.edit("edit the copy", |f| {
        f.glyph_mut("A")?.layer_mut(&copy).unwrap().width = 777.0;
        Ok(())
    })
    .unwrap();
    let out = write(s.font().unwrap()).unwrap();
    assert!(out.document.contains("layer=\"bold #2\""), "{}", out.document);
    let back = read(&out.document, &out.ufos).unwrap();
    let widths = |g: &str| ["main", "bold", &copy].map(|m| width(&back, g, m));
    assert_eq!((widths("A"), widths("V")), ([Some(500.0), Some(800.0), Some(777.0)], [Some(520.0), Some(840.0), Some(840.0)]));
}

/// A session with `font` open.
fn session(font: Font) -> Session {
    let mut s = Session::with_document();
    s.edit("load", |f| {
        *f = font;
        Ok(())
    })
    .unwrap();
    s
}

/// The groups of a UFO, then its glyph order, export list and production names, in one line.
fn lists(files: &Files) -> String {
    let dict = |path: &str| match files.get(path).map(|b| value(b)) {
        Some(plist::Value::Dict(d)) => d,
        _ => plist::Dict::new(),
    };
    let text = |v: &plist::Value| match v {
        plist::Value::Array(a) => a.items.iter().filter_map(plist::Value::as_str).collect::<Vec<_>>().join(" "),
        plist::Value::Dict(d) => d.entries.iter().map(|(k, v)| format!("{}:{}", k.as_str(), v.as_str().unwrap())).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    };
    let groups: BTreeMap<String, String> =
        dict("groups.plist").entries.iter().map(|(k, v)| (k.as_str().replace("public.kern", ""), text(v))).collect();
    let lib = ["public.glyphOrder", "public.skipExportGlyphs", "public.postscriptNames", "public.openTypeCategories"];
    let of_lib = lib.map(|k| dict("lib.plist").get(k).map(text).unwrap_or_default());
    format!("{} | {}", groups.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "), of_lib.join(" | "))
}

/// Three sources, each with lists of its own. The default one lacks `z`, which the others group in
/// another way each.
fn three_listings() -> (String, Ufos) {
    let list = |names: &str| names.split_whitespace().map(|n| format!("<string>{n}</string>")).collect::<String>();
    let source = |glyphs: &[(&str, u32)], groups: &[(&str, &str)], order: &str, skip: &str, names: &str, classes: &str| {
        let mut files = ufo(800, -40, &[("public.default", "glyphs", glyphs)]);
        let groups: String = groups.iter().map(|(k, v)| format!("<key>{k}</key><array>{}</array>", list(v))).collect();
        files.insert("groups.plist".into(), plist(&format!("<dict>{groups}</dict>")));
        let map = |pairs: &str| {
            let entry = |p: &str| p.split_once(':').map(|(k, v)| format!("<key>{k}</key><string>{v}</string>")).unwrap();
            pairs.split_whitespace().map(entry).collect::<String>()
        };
        let lib = format!(
            "<dict><key>public.glyphOrder</key><array>{}</array><key>public.openTypeCategories</key><dict>{}</dict>\
<key>public.postscriptNames</key><dict>{}</dict><key>public.skipExportGlyphs</key><array>{}</array></dict>",
            list(order),
            map(classes),
            map(names),
            list(skip)
        );
        files.insert("lib.plist".into(), plist(&lib));
        files
    };
    let (some, all) = ([("A", 500), ("H", 510), ("N", 520), ("O", 530)], [("A", 600), ("H", 610), ("N", 620), ("O", 630), ("z", 640)]);
    let light = source(&some, &[("caps", "A H"), ("public.kern1.H", "H A")], "A H N O", "N", "A:lightA", "A:base");
    let bold = source(
        &all,
        &[("boldcaps", "A O"), ("caps", "H"), ("public.kern1.H", "H N"), ("public.kern1.z", "z"), ("public.kern2.boldonly", "O")],
        "O N H A z",
        "N O",
        "A:boldA",
        "A:ligature",
    );
    let mid = source(&all, &[("public.kern1.H", "H"), ("public.kern1.zed", "z")], "H A N O z", "z", "A:midA z:midz", "A:base z:base");
    let doc = document(&[("Light.ufo", "light", None, 300), ("Bold.ufo", "bold", None, 700), ("Mid.ufo", "mid", None, 500)]);
    (doc, Ufos::from([("Light.ufo".to_string(), light), ("Bold.ufo".to_string(), bold), ("Mid.ufo".to_string(), mid)]))
}

#[test]
fn a_change_of_the_sources_leaves_each_one_its_own_lists() {
    fn origin(s: &mut Session, id: &str) {
        s.edit("origin", |f| {
            let params = &mut Arc::make_mut(&mut f.info).params;
            params.remove("Variable Font Origin");
            params.0.push(Param::new("Variable Font Origin", plist::Value::String(id.into())));
            Ok(())
        })
        .unwrap();
    }
    fn remove(s: &mut Session, ids: &[&str]) {
        run(s, "font.master.remove", json!({"masters": ids}));
    }
    fn mid_first(s: &mut Session) {
        run(s, "font.master.reorder", json!({"masters": ["mid"], "toIndex": 0}));
    }
    type Change = fn(&mut Session);
    let table: [(&str, Change); 11] = [
        ("nothing", |_| {}),
        ("remove the default source", |s| remove(s, &["light"])),
        ("remove another source", |s| remove(s, &["bold"])),
        ("remove the default source, then the next one", |s| {
            remove(s, &["light"]);
            remove(s, &["bold"]);
        }),
        ("remove both at once", |s| remove(s, &["light", "bold"])),
        ("reorder", mid_first),
        ("another default source", |s| origin(s, "bold")),
        ("another default source, and the first one removed", |s| {
            origin(s, "mid");
            remove(s, &["light"]);
        }),
        ("a copy of the default source, which is removed", |s| {
            run(s, "font.master.duplicate", json!({"masters": ["light"]}));
            remove(s, &["light"]);
        }),
        ("reorder and remove", |s| {
            mid_first(s);
            remove(s, &["light"]);
        }),
        ("remove, and undo", |s| {
            remove(s, &["light"]);
            run(s, "edit.undo", json!({}));
        }),
    ];
    let (doc, ufos) = three_listings();
    let font = read(&doc, &ufos).unwrap();
    let was: BTreeMap<&str, String> = ufos.iter().map(|(name, files)| (name.as_str(), lists(files))).collect();
    let written =
        |font: &Font| -> BTreeMap<String, String> { write(font).unwrap().ufos.iter().map(|(name, files)| (name.clone(), lists(files))).collect() };
    for (what, change) in table {
        let mut s = session(font.clone());
        change(&mut s);
        let changed = s.font().unwrap().clone();
        let own = |name: &str| was.get(name).unwrap_or(&was["Light.ufo"]).clone();
        for (name, lists) in written(&changed) {
            assert_eq!(lists, own(&name), "{what}: {name}");
        }

        // Names and groups are changed in what each source keeps, and an edited value reaches every source.
        let mut edited = changed.clone();
        ufo_rename(&mut edited, "O", "Omega");
        for (name, lists) in written(&edited) {
            assert_eq!(lists, own(&name).replace('O', "Omega"), "{what}: {name}, a glyph renamed");
        }
        run(&mut s, "kerning.renameGroup", json!({"side": "left", "from": "H", "to": "stem", "scope": "font"}));
        for (name, lists) in written(s.font().unwrap()) {
            assert_eq!(lists, own(&name).replace("1.H=", "1.stem="), "{what}: {name}, a group renamed");
        }
        let mut edited = changed;
        {
            let mut g = edited.glyph_mut("A").unwrap();
            g.kern_groups.right = Some("new".into());
            g.info.production = Some("edited".into());
            g.export = false;
        }
        for (name, lists) in written(&edited) {
            assert!(lists.contains("1.new=A") && lists.contains("A:edited") && !lists.contains("H A;"), "{what}: {name} has {lists}");
            assert!(lists.split(" | ").nth(2).unwrap().split(' ').any(|n| n == "A"), "{what}: {name} has {lists}");
            assert!(name != "Bold.ufo" || lists.contains("2.boldonly=O; boldcaps=A O"), "{what}: {name} has {lists}");
        }
    }

    // A build kerns with the groups that are saved, and the native format keeps what a removed source said.
    let mut s = session(font.clone());
    remove(&mut s, &["light"]);
    let groups = glyphcraft_interp::kern_groups::own_kern_groups(s.font().unwrap(), "bold").unwrap();
    assert_eq!((groups.first.get("A"), groups.first.get("N").map(String::as_str)), (None, Some("H")));
    let native = path(&temp_dir("own-lists").join("Own.glyphcraft"));
    let saved = written(s.font().unwrap());
    run(&mut s, "file.saveAs", json!({"path": native}));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": native}));
    assert_eq!(written(s.font().unwrap()), saved);

    // A font that an older version saved has no record: its masters are asked. The bold source has no
    // groups here, and not the glyph that the third one groups.
    let mut ungrouped = ufos.clone();
    let bold = ungrouped.get_mut("Bold.ufo").unwrap();
    bold.remove("groups.plist").unwrap();
    bold.remove("glyphs/z_.glif").unwrap();
    let glyphs: String = ["A", "H", "N", "O"].map(|g| format!("<key>{g}</key><string>{g}_.glif</string>")).concat();
    bold.insert("glyphs/contents.plist".into(), plist(&format!("<dict>{glyphs}</dict>")));
    for ufos in [&ufos, &ungrouped] {
        let mut font = read(&doc, ufos).unwrap();
        for recorded in [true, false] {
            for (name, files) in write(&font).unwrap().ufos {
                assert_eq!(lists(&files), lists(&ufos[&name]), "{name}, with a record: {recorded}");
            }
            ufo_kept::forget_sources(&mut font);
        }
    }
}

#[test]
fn a_change_of_the_sources_leaves_each_one_its_own_glyph_classes() {
    use glyphcraft_engine::model::{Instance, glyphdata::GlyphData, ufo_classes};
    use glyphcraft_interp::instance::{InterpOptions, instance_font};
    // The class a build at `id` gives the glyph.
    let built = |font: &Font, id: &str| {
        let rules = ufo_classes::rule_classes(font, id, &GlyphData::new().unwrap());
        ufo_classes::stated(font, id, &rules).remove("A").unwrap_or_default()
    };
    let sources = [("Light.ufo", "light", None, 300), ("Bold.ufo", "bold", None, 700), ("Mid.ufo", "mid", None, 500)];
    // The class of the first one is what its anchor gives; the last one has no anchor.
    let ufos: Ufos = [("Light.ufo", true, "base"), ("Bold.ufo", true, "ligature"), ("Mid.ufo", false, "mark")]
        .into_iter()
        .map(|(name, anchor, class)| {
            let mut files = ufo(800, -40, &[("public.default", "glyphs", &[("A", 500), ("V", 520)])]);
            if anchor {
                let glif = String::from_utf8(files["glyphs/A_.glif"].clone()).unwrap();
                files.insert("glyphs/A_.glif".into(), glif.replace("<outline>", "<anchor x=\"5\" y=\"7\" name=\"top\"/>\n<outline>").into_bytes());
            }
            let lib = format!("<dict><key>public.openTypeCategories</key><dict><key>A</key><string>{class}</string></dict></dict>");
            files.insert("lib.plist".into(), plist(&lib));
            (name.to_string(), files)
        })
        .collect();
    let font = read(&document(&sources), &ufos).unwrap();
    let table: [(&str, &[&str], &[&str]); 6] = [
        ("nothing", &[], &["light", "bold", "mid"]),
        ("another order", &[], &["mid", "light", "bold"]),
        ("the default source removed", &["light"], &["bold", "mid"]),
        ("the default source removed, and another order", &["light"], &["mid", "bold"]),
        ("another source removed", &["bold"], &["light", "mid"]),
        ("two sources removed", &["light", "bold"], &["mid"]),
    ];
    let mut wrong: Vec<String> = Vec::new();
    for (what, gone, order) in table {
        let mut s = session(font.clone());
        if !gone.is_empty() {
            run(&mut s, "font.master.remove", json!({"masters": gone}));
        }
        run(&mut s, "font.master.reorder", json!({"masters": [order[0]], "toIndex": 0}));
        for edited in [None, Some("component")] {
            if let Some(class) = edited {
                s.edit("class", |f| {
                    f.glyph_mut("A")?.info.opentype_category = Some(class.into());
                    Ok(())
                })
                .unwrap();
            }
            let font = s.font().unwrap();
            assert_eq!(font.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), order, "{what}");
            let written = write(font).unwrap().ufos;
            for (file, id, ..) in sources.iter().filter(|(_, id, ..)| order.contains(id)) {
                let expected = edited.map_or_else(|| lists(&ufos[*file]), |class| format!(" |  |  |  | A:{class}"));
                let mut check = |where_: &str, found: String| {
                    if found != expected {
                        wrong.push(format!("{what}, {edited:?}: {id} {where_}: {found}, not {expected}"));
                    }
                };
                check("saved", lists(&written[*file]));
                check("built", format!(" |  |  |  | A:{}", built(font, id)));
                let mut font = font.clone();
                let location = font.master(id).unwrap().location.clone();
                font.instances = Arc::new(vec![Instance { name: "At".into(), location, ..Default::default() }]);
                let instance = instance_font(&font, 0, &InterpOptions::default()).unwrap();
                check("as an instance", format!(" |  |  |  | A:{}", built(&instance, &instance.masters[0].id)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn ufo_rename(font: &mut Font, from: &str, to: &str) {
    glyphcraft_engine::model::rename_glyphs(font, &[(from.to_string(), to.to_string())]).unwrap();
}

#[test]
fn a_renamed_glyph_is_renamed_in_the_groups_of_a_ufo_used_only_through_a_layer() {
    let (doc, mut ufos) = other_master();
    for (name, groups) in [
        ("Light.ufo", "<key>public.kern1.A</key><array><string>A</string></array>"),
        (
            "Own.ufo",
            "<key>public.kern1.A</key><array><string>A</string><string>V</string></array><key>public.kern2.own</key><array><string>V</string></array>",
        ),
    ] {
        ufos.get_mut(name).unwrap().insert("groups.plist".into(), plist(&format!("<dict>{groups}</dict>")));
    }
    let mut font = read(&doc, &ufos).unwrap();
    let own =
        |font: &Font| write(font).unwrap().ufos.iter().map(|(_, files)| lists(files).split(" | ").next().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(own(&font), ["1.A=A", "1.A=A V; 2.own=V"]);
    ufo_rename(&mut font, "V", "W");
    assert_eq!(own(&font), ["1.A=A", "1.A=A W; 2.own=W"]);
    let out = write(&font).unwrap();
    let back = read(&out.document, &out.ufos).unwrap();
    assert_eq!((width(&back, "W", "bold"), width(&back, "V", "bold"), width(&back, "W", "light")), (Some(840.0), None, Some(620.0)));
    ufo_rename(&mut font, "W", "V");
    assert_eq!(changed(&ufos["Own.ufo"], &write(&font).unwrap().ufos["Own.ufo"]), Vec::<String>::new());
}

#[test]
fn a_named_layer_is_saved_elsewhere_and_comes_back_from_other_formats() {
    let (doc, ufos) = two_layers("Drawing");
    let dir = temp_dir("own-layer-formats");
    save(&dir, &doc, &ufos);
    for middle in [None, Some("Own.glyphs"), Some("Own.glyphcraft")] {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path(&dir.join("Own.designspace"))}));
        if let Some(middle) = middle {
            let saved = run(&mut s, "file.saveAs", json!({"path": path(&dir.join(middle))}));
            assert!(!saved["losses"].to_string().contains("only the UFO or designspace files held"), "{saved}");
            s = Session::new();
            run(&mut s, "file.open", json!({"path": path(&dir.join(middle))}));
        }
        let folder = dir.join(format!("to-{}", middle.unwrap_or("designspace")));
        std::fs::create_dir_all(&folder).unwrap();
        run(&mut s, "file.saveAs", json!({"path": path(&folder.join("Own.designspace"))}));
        assert_eq!(std::fs::read_to_string(folder.join("Own.designspace")).unwrap(), doc, "{middle:?}");
        for (name, bytes) in ufos["Own.ufo"].iter().filter(|(name, _)| name.starts_with("glyphs") || *name == "layercontents.plist") {
            let copied = std::fs::read(folder.join("Own.ufo").join(name)).unwrap_or_default();
            assert_eq!(String::from_utf8_lossy(&copied), String::from_utf8_lossy(bytes), "{middle:?}: {name}");
        }
    }
}

#[test]
fn a_ufo_saved_on_its_own_has_the_named_layer_as_its_default() {
    let ufos = Ufos::from([("Own.ufo".to_string(), own("public.default"))]);
    let font = read(&document(&[LIGHT]), &ufos).unwrap();
    let lost = "which UFO layer is the default one, where a source names another layer (1)";
    assert_eq!(kept_data_losses(&font, true), [lost]);
    let alone = Ufos::from([("Own.ufo".to_string(), write_ufo(&font).unwrap())]);
    let back = read(&document(&[("Own.ufo", "own", None, 300)]), &alone).unwrap();
    assert_eq!((width(&back, "A", "own"), width(&back, "B", "own")), (Some(600.0), None));
    assert_eq!(kept_data_losses(&back, true), Vec::<String>::new());
}

#[test]
fn a_ufo_2_has_no_place_for_a_named_layer() {
    let (doc, ufos) = two_layers("public.default");
    let mut font = read(&doc, &ufos).unwrap();
    font.source.ufo_version = Some(2);
    assert!(write(&font).is_err());
    // Its default layer is all that a UFO 2 has.
    let doc = document(&[("Own.ufo", "light", Some("public.default"), 300)]);
    let plain = as_written(ufo(800, -40, &[("public.default", "glyphs", &[("A", 600), ("V", 620)])]));
    let mut font = read(&doc, &Ufos::from([("Own.ufo".to_string(), plain)])).unwrap();
    font.source.ufo_version = Some(2);
    assert_eq!(write(&font).unwrap().document, doc);
}

/// The characters a font maps, and the advance of `A`.
fn mapped(bytes: &[u8]) -> (Vec<char>, f32) {
    let font = FontRef::new(bytes).unwrap();
    let chars = font.charmap().mappings().filter_map(|(c, _)| char::from_u32(c)).collect();
    let a = font.charmap().map('A').unwrap();
    let advance = font.glyph_metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default()).advance_width(a);
    (chars, advance.unwrap())
}

#[test]
fn a_build_has_the_glyphs_of_the_default_sources_layer() {
    let (doc, ufos) = two_layers("public.default");
    let font = read(&doc, &ufos).unwrap();
    let options = Options { remove_overlap: false, ..Options::default() };
    for (master, a) in [("light", 600.0), ("bold", 800.0)] {
        let out = compile(&font, &Target::Master(master.into()), Flavour::TrueType, &options).unwrap();
        assert_eq!(mapped(&out.bytes), (vec!['A', 'V'], a), "{master}");
        assert_eq!(out.glyph_order, [".notdef", "A", "V"], "{master}");
    }
    let variable = compile_variable(&font, None, &options, &VariableOptions::default()).unwrap().compiled;
    assert_eq!(variable.glyph_order, [".notdef", "A", "V"]);
    assert_eq!(mapped(&variable.bytes), (vec!['A', 'V'], 600.0));
    assert!(!variable.warnings.iter().any(|w| w.contains("`B`")), "{:?}", variable.warnings);
    assert!(FontRef::new(&variable.bytes).unwrap().gpos().is_ok(), "the UFO's kerning is the default source's");
}

#[test]
fn another_source_that_names_a_layer_gives_its_glyphs_alone() {
    let (doc, ufos) = other_master();
    let font = read(&doc, &ufos).unwrap();
    let bold = font.masters.iter().find(|m| m.id == "bold").unwrap();
    let light = font.masters.iter().find(|m| m.id == "light").unwrap();
    assert!(font.gives_only_glyphs(bold) && !font.gives_only_glyphs(light));
    let options = Options { remove_overlap: false, ..Options::default() };
    let variable = compile_variable(&font, None, &options, &VariableOptions::default()).unwrap().compiled;
    let built = FontRef::new(&variable.bytes).unwrap();
    assert!(built.gvar().is_ok(), "the glyphs vary");
    assert!(built.mvar().is_err(), "the ascender of the layer's UFO does not count");

    // The same two UFOs, each used through its default layer: the ascender varies.
    let own_ufos = Ufos::from([
        ("Light.ufo".to_string(), ufos["Light.ufo"].clone()),
        ("Own.ufo".to_string(), as_written(ufo(900, -200, &[("public.default", "glyphs", &[("A", 800), ("V", 840)])]))),
    ]);
    let font = read(&document(&[("Light.ufo", "light", None, 300), ("Own.ufo", "bold", None, 700)]), &own_ufos).unwrap();
    let variable = compile_variable(&font, None, &options, &VariableOptions::default()).unwrap().compiled;
    assert!(FontRef::new(&variable.bytes).unwrap().mvar().is_ok());
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn path(p: &Path) -> String {
    p.to_str().unwrap().to_string()
}

/// Writes `Own.designspace` and its UFOs into `dir`.
fn save(dir: &Path, doc: &str, ufos: &Ufos) {
    std::fs::write(dir.join("Own.designspace"), doc).unwrap();
    for (ufo, files) in ufos {
        for (name, bytes) in files {
            let at = dir.join(ufo).join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, bytes).unwrap();
        }
    }
}
