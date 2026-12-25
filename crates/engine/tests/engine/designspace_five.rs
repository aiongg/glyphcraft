//! Designspace 5 variable fonts: axis subsets and discrete axes, as fontTools' `designspaceLib`
//! splits them (`split.py`, `getVFUserRegion`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable, variable_targets, with_subspace_settings};
use glyphcraft_interp::Designspace;
use glyphcraft_io_ufo::Files;
use glyphcraft_io_ufo::designspace;
use glyphcraft_model::Font;
use glyphcraft_model::PerAxis;
use skrifa::FontRef;
use skrifa::raw::TableProvider;
use skrifa::raw::types::GlyphId;

fn plist(body: &str) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n{body}\n</plist>\n").into_bytes()
}

/// A UFO with one glyph `A` of advance `width`: a box, or a triangle for an italic.
fn ufo(style: &str, width: u32, italic: bool) -> Files {
    let fontinfo = format!(
        "<dict><key>familyName</key><string>Split</string><key>styleName</key><string>{style}</string>\
<key>unitsPerEm</key><integer>1000</integer><key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer></dict>"
    );
    let corner = if italic { "" } else { "<point x=\"50\" y=\"700\" type=\"line\"/>" };
    let glif = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"A\" format=\"2\">\n<advance width=\"{width}\"/><unicode hex=\"0041\"/>\n<outline><contour>\
<point x=\"50\" y=\"0\" type=\"line\"/><point x=\"300\" y=\"0\" type=\"line\"/><point x=\"300\" y=\"700\" type=\"line\"/>{corner}\
</contour></outline>\n</glyph>\n"
    );
    BTreeMap::from([
        ("metainfo.plist".to_string(), plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
        ("fontinfo.plist".to_string(), plist(&fontinfo)),
        ("layercontents.plist".to_string(), plist("<array><array><string>public.default</string><string>glyphs</string></array></array>")),
        ("glyphs/contents.plist".to_string(), plist("<dict><key>A</key><string>A_.glif</string></dict>")),
        ("glyphs/A_.glif".to_string(), glif.into_bytes()),
    ])
}

/// The sources: `(file, weight, width, italic, advance of A)`.
const SOURCES: &[(&str, u32, u32, u32, u32)] = &[
    ("Light", 300, 75, 0, 400),
    ("Regular", 500, 75, 0, 500),
    ("Bold", 700, 75, 0, 600),
    ("LightWide", 300, 100, 0, 900),
    ("BoldWide", 700, 100, 0, 1100),
    ("LightItalic", 300, 75, 1, 410),
    ("BoldItalic", 700, 75, 1, 610),
    ("LightWideItalic", 300, 100, 1, 910),
];

fn location(weight: u32, width: u32, italic: u32) -> String {
    format!(
        "<location><dimension name=\"Weight\" xvalue=\"{weight}\"/><dimension name=\"Width\" xvalue=\"{width}\"/>\
<dimension name=\"Italic\" xvalue=\"{italic}\"/></location>"
    )
}

fn document(variable_fonts: &str) -> String {
    let sources: String = SOURCES
        .iter()
        .map(|(file, w, d, i, _)| format!("<source filename=\"{file}.ufo\" name=\"{file}\">{}</source>\n", location(*w, *d, *i)))
        .collect();
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n<axes>\n\
<axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\"/>\n\
<axis tag=\"wdth\" name=\"Width\" minimum=\"75\" maximum=\"100\" default=\"75\"/>\n\
<axis tag=\"ital\" name=\"Italic\" values=\"0 1\" default=\"0\"/>\n</axes>\n\
<sources>\n{sources}</sources>\n{variable_fonts}\n<instances>\n\
<instance familyname=\"Split\" stylename=\"Medium\">{}</instance>\n\
<instance familyname=\"Split\" stylename=\"Medium Italic\">{}</instance>\n\
</instances>\n</designspace>\n",
        location(400, 75, 0),
        location(400, 75, 1)
    )
}

fn read(variable_fonts: &str) -> Font {
    let ufos: BTreeMap<String, Files> = SOURCES.iter().map(|(file, _, _, i, width)| (format!("{file}.ufo"), ufo(file, *width, *i == 1))).collect();
    designspace::read(&document(variable_fonts), &ufos).unwrap()
}

fn variable_font(name: &str, subsets: &str) -> String {
    format!("<variable-font name=\"{name}\"><axis-subsets>{subsets}</axis-subsets></variable-font>")
}

fn setting(font: &Font, name: &str) -> usize {
    font.instances.iter().position(|i| i.name == name && i.kind.as_deref() == Some("variable")).unwrap()
}

/// An `fvar` axis: tag, minimum, default, maximum.
type AxisRange = (String, f64, f64, f64);

/// `fvar`'s axes, the default advance of `A` and the
/// number of named instances.
fn built(font: &Font, setting: usize) -> (Vec<AxisRange>, u16, usize) {
    let var = compile_variable(font, Some(setting), &Options::default(), &VariableOptions::default()).unwrap();
    let parsed = FontRef::new(&var.compiled.bytes).unwrap();
    let fvar = parsed.fvar().unwrap();
    let axes = fvar
        .axes()
        .unwrap()
        .iter()
        .map(|a| (a.axis_tag().to_string(), a.min_value().to_f64(), a.default_value().to_f64(), a.max_value().to_f64()))
        .collect();
    let gid = var.compiled.glyph_order.iter().position(|n| n == "A").unwrap();
    let advance = parsed.hmtx().unwrap().advance(GlyphId::new(gid as u32)).unwrap();
    (axes, advance, fvar.instances().unwrap().iter().count())
}

fn axis(tag: &str, min: f64, default: f64, max: f64) -> (String, f64, f64, f64) {
    (tag.to_string(), min, default, max)
}

#[test]
fn a_subset_pins_drops_and_narrows_axes() {
    let fonts = [
        variable_font("Weight", "<axis-subset name=\"Weight\"/>"),
        variable_font("Wide", "<axis-subset name=\"Weight\"/><axis-subset name=\"Width\" uservalue=\"100\"/>"),
        variable_font("Heavy", "<axis-subset name=\"Weight\" userminimum=\"500\" userdefault=\"500\"/>"),
        variable_font("Cut", "<axis-subset name=\"Weight\" userminimum=\"400\"/>"),
        variable_font("Range", "<axis-subset name=\"Italic\" userminimum=\"0\"/>"),
    ];
    let font = read(&format!("<variable-fonts>{}</variable-fonts>", fonts.concat()));

    // Width is not listed: pinned at its default and dropped; the italic stays out of it.
    let (axes, advance, instances) = built(&font, setting(&font, "Weight"));
    assert_eq!(axes, vec![axis("wght", 300.0, 300.0, 700.0)]);
    assert_eq!((advance, instances), (400, 1));

    // Pinned at the other width: its outlines.
    let (axes, advance, instances) = built(&font, setting(&font, "Wide"));
    assert_eq!(axes, vec![axis("wght", 300.0, 300.0, 700.0)]);
    assert_eq!((advance, instances), (900, 0));

    let (axes, advance, _) = built(&font, setting(&font, "Heavy"));
    assert_eq!(axes, vec![axis("wght", 500.0, 500.0, 700.0)]);
    assert_eq!(advance, 500);

    // 400 has no master and the light one would be cut off.
    let cut = Designspace::for_setting(&font, setting(&font, "Cut")).unwrap_err().to_string();
    assert!(cut.contains("Weight") && cut.contains("400"), "{cut}");
    let range = Designspace::for_setting(&font, setting(&font, "Range")).unwrap_err().to_string();
    assert!(range.contains("Italic") && range.contains("discrete"), "{range}");

    // The subsets stay in the saved document.
    let saved = designspace::write(&font).unwrap().document;
    assert!(saved.contains("uservalue=\"100\"") && saved.contains("userminimum=\"500\""), "{saved}");
}

#[test]
fn a_discrete_axis_gives_a_variable_font_per_value() {
    let font = read("");
    assert_eq!(variable_targets(&font), vec![None]);
    let split = with_subspace_settings(&font).unwrap().unwrap();
    let names: Vec<&str> = split.instances.iter().filter(|i| i.kind.as_deref() == Some("variable")).map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["VF-ital0", "VF-ital1"]);

    // The italics lack a point the uprights have: they never interpolate with each other.
    let (axes, advance, instances) = built(&split, setting(&split, "VF-ital0"));
    assert_eq!(axes, vec![axis("wght", 300.0, 300.0, 700.0), axis("wdth", 75.0, 75.0, 100.0)]);
    assert_eq!((advance, instances), (400, 1));
    let (axes, advance, instances) = built(&split, setting(&split, "VF-ital1"));
    assert_eq!(axes, vec![axis("wght", 300.0, 300.0, 700.0), axis("wdth", 75.0, 75.0, 100.0)]);
    assert_eq!((advance, instances), (410, 1));

    // Without a setting the default sub-space is built.
    let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    assert!(FontRef::new(&var.compiled.bytes).is_ok());
}

#[test]
fn the_hint_preview_builds_the_variable_font_export_writes_first() {
    let mut session = glyphcraft_engine::Session::with_document();
    session.add_document(read(""), None).unwrap();
    let p = serde_json::json!({ "variable": true, "glyphs": ["A"], "ppem": 20 });
    assert_eq!(session.execute("hint.tt.renderPreview", &p).unwrap()["instance"], "VF-ital0");
}

#[test]
fn font_compile_writes_one_variable_font_per_discrete_value() {
    let mut session = glyphcraft_engine::Session::with_document();
    session.add_document(read(""), None).unwrap();
    let out = session.execute("font.compile", &serde_json::json!({ "formats": ["variable"] })).unwrap();
    let names: Vec<&str> = out["fonts"].as_array().unwrap().iter().map(|f| f["fileName"].as_str().unwrap()).collect();
    assert_eq!(names, ["Split-VF-ital0", "Split-VF-ital1"]);
}

#[test]
fn one_master_and_a_virtual_master_make_a_variable_font() {
    let text = r#"{
.formatVersion = 3;
axes = ({name = Weight; tag = wght;});
customParameters = ({name = "Virtual Master"; value = ({Axis = Weight; Location = 900;});});
familyName = Probe;
fontMaster = ({axesValues = (400); id = m01; name = Regular;});
glyphs = (
{glyphname = A;
layers = (
{layerId = m01; shapes = ({closed = 1; nodes = ((50,0,l),(150,0,l),(150,700,l),(50,700,l));}); width = 600;},
{associatedMasterId = m01; attr = {coordinates = (900);}; layerId = b1; name = "{900}"; shapes = ({closed = 1; nodes = ((50,0,l),(350,0,l),(350,700,l),(50,700,l));}); width = 800;}
);
unicode = 65;}
);
unitsPerEm = 1000;
versionMajor = 1;
versionMinor = 0;
}"#;
    let font = glyphcraft_io_glyphs::read(text).unwrap();
    let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    let parsed = FontRef::new(&var.compiled.bytes).unwrap();
    let fvar = parsed.fvar().unwrap();
    let ranges: Vec<(f64, f64, f64)> =
        fvar.axes().unwrap().iter().map(|a| (a.min_value().to_f64(), a.default_value().to_f64(), a.max_value().to_f64())).collect();
    assert_eq!(ranges, vec![(400.0, 400.0, 900.0)]);
    assert!(parsed.gvar().is_ok());
}

fn run(session: &mut glyphcraft_engine::Session, id: &str, params: serde_json::Value) -> serde_json::Value {
    session.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn instances_and_checks_stay_inside_a_sub_space() {
    let font = read("");
    // The italic instance interpolates the italic masters, though the uprights differ from them.
    let italic = font.instances.iter().position(|i| i.name == "Medium Italic").unwrap();
    let options = glyphcraft_interp::instance::options_for(&font, italic).unwrap();
    let cut = glyphcraft_interp::instance::instance_font(&font, italic, &options).unwrap();
    let a = cut.glyph("A").unwrap().layer(&cut.masters[0].id).unwrap();
    // Weight 400 between the italics at 300 (advance 410) and 700 (advance 610).
    assert!((a.width - 460.0).abs() < 1e-6, "{}", a.width);

    let mut session = glyphcraft_engine::Session::new();
    session.add_document(font.clone(), None).unwrap();
    let check = run(&mut session, "interpolation.checkCompatibility", serde_json::json!({}));
    assert_eq!(check["incompatible"], serde_json::json!([]), "{check}");
    let described = run(&mut session, "interpolation.describeDesignspace", serde_json::json!({}));
    let spaces = described["subSpaces"].as_array().unwrap();
    assert_eq!(spaces.len(), 2);
    assert_eq!(spaces[1]["values"]["ital"], 1.0);
    assert_eq!(spaces[1]["masters"].as_array().unwrap().len(), 3);

    // Half italic is no value of the axis.
    let mut half = font.clone();
    let at = std::sync::Arc::make_mut(&mut half.instances).get_mut(italic).unwrap();
    at.location.set(half.axes[2].id, 0.5);
    let refused = glyphcraft_interp::instance::instance_font(&half, italic, &options).unwrap_err().to_string();
    assert!(refused.contains("0.5") && refused.contains("0, 1"), "{refused}");
}

/// The value of the pair `A A` in the font's `kern` feature.
fn pair(compiled: &glyphcraft_compile::Compiled) -> i32 {
    let gid = compiled.glyph_order.iter().position(|n| n == "A").unwrap() as u16;
    let pairs = glyphcraft_features::evaluate::PairEvaluator::new(&compiled.bytes).unwrap();
    pairs.value(skrifa::raw::types::Tag::new(b"DFLT"), gid, gid)
}

/// The italics share a feature file that says more than other numbers: it is the code of their
/// variable font and of the instances between them, as their default source has it.
#[test]
fn a_sub_space_compiles_its_default_sources_feature_file() {
    let upright = "feature kern { pos A A -10; } kern;\n";
    let slanted = "feature kern { lookup it { pos A A -50; } it; } kern;\n";
    let ufos: BTreeMap<String, Files> = SOURCES
        .iter()
        .map(|(file, _, _, i, width)| {
            let mut files = ufo(file, *width, *i == 1);
            files.insert("features.fea".into(), if *i == 1 { slanted } else { upright }.as_bytes().to_vec());
            (format!("{file}.ufo"), files)
        })
        .collect();
    let font = designspace::read(&document(""), &ufos).unwrap();

    let split = with_subspace_settings(&font).unwrap().unwrap();
    for (name, want) in [("VF-ital0", -10), ("VF-ital1", -50)] {
        let made = compile_variable(&split, Some(setting(&split, name)), &Options::default(), &VariableOptions::default()).unwrap().compiled;
        assert_eq!(pair(&made), want, "{name}");
        assert!(!made.warnings.iter().any(|w| w.contains("features.fea")), "{:?}", made.warnings);
    }
    for (name, want) in [("Medium", -10), ("Medium Italic", -50)] {
        let index = font.instances.iter().position(|i| i.name == name).unwrap();
        let target = glyphcraft_model::Target::Instance(index);
        let made = glyphcraft_compile::compile(&font, &target, glyphcraft_compile::Flavour::TrueType, &Options::default()).unwrap();
        assert_eq!(pair(&made), want, "{name}");
    }
}

/// The variable font, the static masters and the instances of the italics have the glyph classes the
/// italics' UFOs state, whether the glyph stores the uprights' class or the rules give it.
#[test]
fn a_sub_space_takes_its_default_sources_glyph_classes() {
    use glyphcraft_compile::{Compiled, Flavour, compile};
    use glyphcraft_model::Target;
    let class = |made: &Compiled| {
        let gid = made.glyph_order.iter().position(|n| n == "A").unwrap() as u16;
        let classes = FontRef::new(&made.bytes).unwrap().gdef().unwrap().glyph_class_def().unwrap().unwrap();
        classes.get(skrifa::raw::types::GlyphId16::new(gid))
    };
    // With an attaching anchor the rules class `A` a base, so the glyph does not store it.
    for anchor in ["", "<anchor name=\"top\" x=\"175\" y=\"700\"/>\n"] {
        let ufos: BTreeMap<String, Files> = SOURCES
            .iter()
            .map(|(file, _, _, i, width)| {
                let mut files = ufo(file, *width, *i == 1);
                let states = if *i == 1 { "ligature" } else { "base" };
                files.insert(
                    "lib.plist".into(),
                    plist(&format!("<dict><key>public.openTypeCategories</key><dict><key>A</key><string>{states}</string></dict></dict>")),
                );
                let glif = String::from_utf8(files["glyphs/A_.glif"].clone()).unwrap();
                files.insert("glyphs/A_.glif".into(), glif.replace("<outline>", &format!("{anchor}<outline>")).into_bytes());
                (format!("{file}.ufo"), files)
            })
            .collect();
        let font = designspace::read(&document(""), &ufos).unwrap();
        let stored = font.glyph("A").unwrap().info.opentype_category.is_some();
        assert_eq!(stored, anchor.is_empty());

        let split = with_subspace_settings(&font).unwrap().unwrap();
        for (name, want) in [("VF-ital0", 1), ("VF-ital1", 2)] {
            let made = compile_variable(&split, Some(setting(&split, name)), &Options::default(), &VariableOptions::default()).unwrap();
            assert_eq!(class(&made.compiled), want, "{name}, {anchor}");
        }
        let instance = |name: &str| Target::Instance(font.instances.iter().position(|i| i.name == name).unwrap());
        let master = |at: [f64; 3]| Target::Master(font.masters.iter().find(|m| *m.location.in_order(&font.axes) == at).unwrap().id.clone());
        for (target, want) in
            [(instance("Medium"), 1), (instance("Medium Italic"), 2), (master([700.0, 75.0, 0.0]), 1), (master([700.0, 75.0, 1.0]), 2)]
        {
            assert_eq!(class(&compile(&font, &target, Flavour::TrueType, &Options::default()).unwrap()), want, "{target:?}, {anchor}");
        }
    }
}

/// An axis the font got after its designspace was read is in every variable font, as it is once the
/// document is saved, which adds it to the subsets.
#[test]
fn an_added_axis_is_not_pinned_by_the_documents_subsets() {
    let weight = variable_font("Weight", "<axis-subset name=\"Weight\"/>");
    let mut font = read(&format!("<variable-fonts>{weight}</variable-fonts>"));
    let index = setting(&font, "Weight");
    font.axes.edit().push(glyphcraft_model::Axis { name: "Grade".into(), tag: "GRAD".into(), ..Default::default() });
    for m in std::sync::Arc::make_mut(&mut font.masters) {
        // Regular becomes the light master at another grade.
        let place = m.location.in_order(&font.axes).into_owned();
        let graded = place == [500.0, 75.0, 0.0];
        m.location = PerAxis::as_read(if graded { vec![300.0, 75.0, 0.0, 20.0] } else { place.into_iter().chain([0.0]).collect() });
    }
    let ds = Designspace::for_setting(&font, index).unwrap();
    let tags: Vec<&str> = ds.axes().iter().map(|a| a.tag.as_str()).collect();
    assert_eq!(tags, ["wght", "GRAD"]);
    let saved = designspace::write(&font).unwrap().document;
    assert!(saved.contains("<axis-subset name=\"Grade\""), "{saved}");
}
