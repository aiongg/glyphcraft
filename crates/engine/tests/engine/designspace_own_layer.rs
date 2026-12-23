//! Designspace sources that name a layer of a UFO no source uses through its default layer. Which data
//! such a source gives is what ufo2ft's instantiator reads (MIT): the default source's glyphs from its
//! layer and the rest from its UFO, and from any other such source the glyphs alone.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::Path;

use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Target};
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

    // Without the source the UFO was read for, the other one's layer is the UFO's.
    let mut s = open();
    run(&mut s, "font.master.remove", json!({"masters": ["light"]}));
    let font = reopened(&mut s, "removed");
    assert_eq!(font.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["bold"]);
    assert_eq!((width(&font, "A", "bold"), width(&font, "V", "bold")), (Some(800.0), Some(840.0)));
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
