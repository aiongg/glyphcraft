//! `font.instance.names` (M7.32): what the exports write, against the fonts they build.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::cmd::instance_names::names_of;
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Instance, Snippet, Target};
use glyphcraft_engine::{EngineError, Session, work};
use serde_json::{Value, json};
use skrifa::FontRef;
use skrifa::raw::TableProvider;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two masters on a weight axis, three instances and a variable font setting.
fn family() -> Font {
    let mut f = Font::new("Slice Sans");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let mut masters = (*f.masters).clone();
    masters[0].location = PerAxis::as_read(vec![400.0]);
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    bold.location = PerAxis::as_read(vec![700.0]);
    masters.push(bold);
    f.masters = Arc::new(masters);
    let glyphs = f
        .glyphs
        .iter()
        .map(|g| {
            let mut g = Glyph::clone(g);
            let mut layer = g.layers[0].clone();
            layer.id = "m02".into();
            layer.master = "m02".into();
            layer.width += 100.0;
            g.layers.push(layer);
            Arc::new(g)
        })
        .collect();
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    let instance = |name: &str, at: f64, bold: bool| Instance {
        name: name.into(),
        exports: true,
        location: PerAxis::as_read(vec![at]),
        is_bold: bold,
        ..Default::default()
    };
    let mut medium = instance("Medium", 550.0, false);
    medium.properties.set("descriptions", "{{{A:width}}} {{{nothing}}}", true);
    f.instances = Arc::new(vec![
        instance("Regular", 400.0, false),
        medium,
        instance("Bold", 700.0, true),
        Instance { name: "Roman".into(), exports: true, kind: Some("variable".into()), ..Default::default() },
    ]);
    f
}

fn records(bytes: &[u8]) -> Vec<(u16, u16, u16, String)> {
    let font = FontRef::new(bytes).unwrap();
    let table = font.name().unwrap();
    let data = table.string_data();
    let mut out: Vec<_> = table
        .name_record()
        .iter()
        .map(|r| (r.platform_id(), r.language_id(), r.name_id().to_u16(), r.string(data).unwrap().chars().collect()))
        .collect();
    out.sort();
    out
}

fn answered(entry: &Value) -> Vec<(u16, u16, u16, String)> {
    let n = |r: &Value, key: &str| u16::try_from(r[key].as_u64().unwrap()).unwrap();
    let mut out: Vec<_> = entry["names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (n(r, "platform"), n(r, "language"), n(r, "id"), r["text"].as_str().unwrap().to_string()))
        .collect();
    out.sort();
    out
}

fn options() -> Options {
    Options { version_stamp: true, skip_features: true, remove_overlap: false, ..Options::default() }
}

/// The options of the query: the feature code is compiled.
fn with_features() -> Options {
    Options { skip_features: false, ..options() }
}

/// The names and classes `font.instance.names` gives for `index` are those of the font built from it.
fn assert_same(font: &Font, entry: &Value, index: usize, what: &str) {
    let built = compile(font, &Target::Instance(index), Flavour::TrueType, &options()).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(answered(entry), records(&built.bytes), "{what}");
    let os2 = FontRef::new(&built.bytes).unwrap().os2().unwrap();
    assert_eq!(entry["weightClass"], json!(os2.us_weight_class()), "{what}");
    assert_eq!(entry["widthClass"], json!(os2.us_width_class()), "{what}");
}

#[test]
fn the_names_are_those_of_the_exported_fonts() {
    let font = family();
    let mut s = Session::new();
    s.add_document(font.clone(), None).unwrap();
    let out = run(&mut s, "font.instance.names", json!({}));
    let entries = out["instances"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    for (index, entry) in entries.iter().enumerate().take(3) {
        assert_eq!(entry["error"], Value::Null, "{entry}");
        assert_same(&font, entry, index, entry["name"].as_str().unwrap());
    }
    // The bold is the Bold of the Regular's family; the medium is a family of its own.
    assert_eq!(entries[2]["styleGroup"], json!({"family": "Slice Sans", "style": "Bold", "entries": [0, 2]}));
    assert_eq!(entries[2]["fsSelection"], json!(["bold"]));
    assert_eq!(entries[1]["styleGroup"]["family"], "Slice Sans Medium");
    // A glyph token reads the interpolated glyph; a token that names nothing is listed with its row.
    let text = entries[1]["names"].as_array().unwrap().iter().find(|r| r["id"] == 10).unwrap()["text"].as_str().unwrap().to_string();
    let widths: Vec<f64> = font.glyph("A").unwrap().layers.iter().map(|l| l.width).collect();
    assert_eq!(text, format!("{} {{{{{{nothing}}}}}}", (widths[0] + widths[1]) / 2.0));
    assert_eq!(
        entries[1]["tokens"],
        json!([{"scope": "instance", "param": false, "key": "descriptions", "index": 0, "tokens": ["nothing"],
            "place": "Medium", "message": "nothing is named {{{nothing}}}; it is written as it stands"}])
    );

    // The variable font's, with its named instances and axis values.
    let built = compile_variable(&font, Some(3), &options(), &VariableOptions::default()).unwrap();
    let entry = &entries[3];
    assert_eq!(answered(entry), records(&built.compiled.bytes));
    assert_eq!(entry["fileName"], json!(built.file_stem));
    let named: Vec<&str> = entry["namedInstances"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect();
    let compiled = FontRef::new(&built.compiled.bytes).unwrap();
    assert_eq!(named.len(), usize::from(compiled.fvar().unwrap().instance_count()));
    let values: usize = entry["stat"]["axes"].as_array().unwrap().iter().map(|a| a["values"].as_array().unwrap().len()).sum();
    assert_eq!(values, usize::from(compiled.stat().unwrap().axis_value_count()));
}

/// The variable font names its instances' styles, with a variable font setting and without one.
#[test]
fn the_check_that_stat_covers_the_instances_passes_on_our_variable_fonts() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-stat-covers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut without = family();
    Arc::make_mut(&mut without.instances).truncate(3);
    for (name, font, setting) in [("with.ttf", family(), Some(3)), ("without.ttf", without, None)] {
        let built = compile_variable(&font, setting, &options(), &VariableOptions::default()).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, &built.compiled.bytes).unwrap();
        let mut s = Session::new();
        let report = run(&mut s, "audit.run", json!({"target": path, "checks": ["check.variations.statCoversInstances"]}));
        assert_eq!(report["results"], json!([]), "{name}");
        assert_eq!(FontRef::new(&built.compiled.bytes).unwrap().fvar().unwrap().instance_count(), 3, "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_cancelled_query_gives_nothing() {
    let token = work::Token::new();
    assert!(token.cancel());
    let found = work::with(token, None, || names_of(&family(), "Slice Sans", &json!({})));
    assert!(matches!(found, Err(EngineError::Cancelled)), "{found:?}");
}

#[test]
fn two_exports_of_one_name_are_marked() {
    let mut s = Session::new();
    let mut font = family();
    let mut twin = font.instances[0].clone();
    twin.exports = false;
    Arc::make_mut(&mut font.instances).push(twin);
    s.add_document(font, None).unwrap();
    let first = run(&mut s, "font.instance.names", json!({"instances": [0]}));
    assert_eq!(first["instances"][0]["conflicts"], json!([]), "an inactive entry takes nothing");
    run(&mut s, "font.instance.setActive", json!({"instances": [4], "active": true}));
    let both = run(&mut s, "font.instance.names", json!({"instances": [0, 4]}));
    let fields = |e: &Value| e["conflicts"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    for (at, other) in [(0, 4), (1, 0)] {
        let entry = &both["instances"][at];
        assert_eq!(fields(entry), ["fileName", "postscriptName", "styleLinking"]);
        assert_eq!(entry["conflicts"][1]["entries"], json!([other]));
        assert_eq!(entry["conflicts"][1]["value"], "SliceSans-Regular");
    }
}

#[test]
fn two_bolds_clash_and_an_unknown_token_in_a_style_name_is_listed_under_its_row() {
    let mut s = Session::new();
    let mut font = family();
    let instances = Arc::make_mut(&mut font.instances);
    let twin = instances[2].clone();
    instances.push(twin);
    instances[1].name = "Medium {{{bogus}}}".into();
    s.add_document(font, None).unwrap();
    let out = run(&mut s, "font.instance.names", json!({}));
    let clashes: Vec<(&str, Value)> =
        out["clashes"].as_array().unwrap().iter().map(|c| (c["field"].as_str().unwrap(), c["entries"].clone())).collect();
    assert_eq!(clashes, [("fileName", json!([2, 4])), ("postscriptName", json!([2, 4])), ("styleLinking", json!([2, 4]))], "{out}");
    assert_eq!(out["instances"][4]["conflicts"][0]["entries"], json!([2]));

    let tokens = &out["instances"][1]["tokens"];
    let row = tokens.as_array().unwrap().iter().find(|t| t["key"] == "styleName").unwrap_or_else(|| panic!("{tokens}"));
    assert_eq!((row["scope"].as_str(), row["index"].as_u64()), (Some("instance"), Some(0)), "{row}");
    assert_eq!(row["tokens"], json!(["bogus"]));
    assert_eq!(row["place"], "Medium {{{bogus}}}");
    assert_eq!(row["message"], "nothing is named {{{bogus}}}; it is written as it stands");
}

/// Every static instance of these corpus sources, at most four of each: the query against the compiled tables. Skipped
/// when the corpus is not fetched.
#[test]
fn corpus_instances_have_the_names_of_their_fonts() {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    for source in [
        "fontc/resources/testdata/glyphs3/InstancePostscript.glyphs",
        "fontc/resources/testdata/glyphs3/WghtVar_Avar.glyphs",
        "fontc/resources/testdata/glyphs3/InstanceNames.glyphs",
        "fontc/resources/testdata/glyphs2/BracketTestFontKerning.glyphs",
        "fontc/resources/testdata/glyphs3/InstanceClasses.glyphs",
        "fontc/resources/testdata/glyphs3/StaticWithInstance.glyphs",
    ] {
        let path = root.join(source);
        if !path.exists() {
            eprintln!("skipped: {source} is not in the corpus");
            continue;
        }
        let (font, _) = glyphcraft_engine::io::open(&path, None).unwrap();
        let out = names_of(&font, "source", &json!({})).unwrap();
        let statics = out["instances"].as_array().unwrap().iter().filter(|e| e["type"] == "static" && e["error"].is_null());
        for entry in statics.take(4) {
            let index = usize::try_from(entry["index"].as_u64().unwrap()).unwrap();
            assert_same(&font, entry, index, source);
        }
    }
}

/// Stylistic set names written by feature code are in the answer, with the IDs the compiler gives them.
#[test]
fn feature_code_names_are_in_the_answer() {
    let mut font = family();
    let code = "featureNames { name \"Alternate B\"; name 1 0 0 \"Alt B (Mac)\"; };\nsub A by B;";
    Arc::make_mut(&mut font.features).features.push(Snippet { name: "ss01".into(), code: code.into(), ..Default::default() });
    let mut s = Session::new();
    s.add_document(font.clone(), None).unwrap();
    let out = run(&mut s, "font.instance.names", json!({"instances": [0, 2]}));
    for (at, index) in [(0, 0), (1, 2)] {
        let entry = &out["instances"][at];
        assert_eq!(entry["error"], Value::Null, "{entry}");
        let names = answered(entry);
        let set = names.iter().find(|r| r.3 == "Alternate B").unwrap_or_else(|| panic!("{names:?}"));
        assert!(set.2 >= 256, "{names:?}");
        let built = compile(&font, &Target::Instance(index), Flavour::TrueType, &with_features()).unwrap();
        assert_eq!(names, records(&built.bytes));
    }
    // The variable font keeps the label too, above its axis and instance names.
    let out = run(&mut s, "font.instance.names", json!({"instances": [3]}));
    let entry = &out["instances"][0];
    assert_eq!(entry["error"], Value::Null, "{entry}");
    let names = answered(entry);
    let built = compile_variable(&font, Some(3), &with_features(), &VariableOptions::default()).unwrap();
    assert_eq!(names, records(&built.compiled.bytes));
    let id_of = |text: &str| names.iter().find(|r| r.0 == 3 && r.3 == text).map(|r| r.2).unwrap_or_else(|| panic!("{text}: {names:?}"));
    assert!(id_of("Alternate B") > id_of("Weight").max(id_of("Medium")), "{names:?}");
}

/// M7.32: on every `.glyphs` source of the corpus, the query equals the `name` table `font.compile` writes for each
/// static instance, and 60 instances take under 50 ms. Run in release:
/// `cargo test --release -p glyphcraft-engine --test engine corpus_names_query_equals_compile -- --ignored --nocapture`.
#[test]
#[ignore = "needs the corpus and a release build"]
fn corpus_names_query_equals_compile() {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let mut checked = 0;
    let mut wrong = Vec::new();
    for dir in ["fontc/resources/testdata/glyphs3", "fontc/resources/testdata/glyphs2"] {
        let Ok(listing) = std::fs::read_dir(root.join(dir)) else { continue };
        let mut paths: Vec<PathBuf> =
            listing.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "glyphs")).collect();
        paths.sort();
        for path in paths {
            let Ok((font, _)) = glyphcraft_engine::io::open(&path, None) else { continue };
            let started = std::time::Instant::now();
            let Ok(out) = names_of(&font, "source", &json!({})) else { continue };
            let elapsed = started.elapsed();
            let statics: Vec<&Value> =
                out["instances"].as_array().unwrap().iter().filter(|e| e["type"] == "static" && e["error"].is_null()).collect();
            if statics.len() >= 60 && elapsed.as_millis() > 50 {
                wrong.push(format!("{}: {} instances took {elapsed:?}", path.display(), statics.len()));
            }
            for entry in statics {
                let index = usize::try_from(entry["index"].as_u64().unwrap()).unwrap();
                let Ok(built) = compile(&font, &Target::Instance(index), Flavour::TrueType, &with_features()) else { continue };
                checked += 1;
                if answered(entry) != records(&built.bytes) {
                    wrong.push(format!("{} instance {index}: names differ", path.display()));
                }
            }
        }
    }
    eprintln!("{checked} instances compared");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Names in other languages from a designspace's `<instance>` elements reach the name records
/// of the instance, in their own language, and `font.instance.names` lists the same ones.
#[test]
fn designspace_instance_names_in_other_languages_are_exported() {
    let written = glyphcraft_io_ufo::designspace::write(&family()).unwrap();
    let doc = written.document.replace(
        "<location>",
        "<familyname xml:lang=\"ja\">\u{30c7}\u{30e5}\u{30aa}</familyname><stylename xml:lang=\"de\">Fett</stylename><location>",
    );
    let font = glyphcraft_io_ufo::designspace::read(&doc, &written.ufos).unwrap();
    let bold = font.instances.iter().position(|i| i.name == "Bold").unwrap();
    let mut s = Session::new();
    s.add_document(font.clone(), None).unwrap();
    let out = run(&mut s, "font.instance.names", json!({}));
    let entry = &out["instances"].as_array().unwrap()[bold];
    assert_same(&font, entry, bold, "Bold");
    let names = answered(entry);
    assert!(names.iter().any(|r| r.0 == 3 && r.1 == 0x411 && r.2 == 1 && r.3 == "\u{30c7}\u{30e5}\u{30aa}"), "{names:?}");
    assert!(names.iter().any(|r| r.0 == 3 && r.1 == 0x407 && r.2 == 2 && r.3 == "Fett"), "{names:?}");
}

/// The names an autohinted entry has are the compiled font's: with the family suffix of the autohinter, and with neither
/// suffix nor note where its font programs cannot be built or it may not run.
#[test]
fn the_names_have_what_the_autohinter_adds_to_them_only_where_it_runs() {
    use glyphcraft_engine::model::plist::Value as PlistValue;
    let hinted = |spoil: &dyn Fn(&mut Font)| {
        let mut font = family();
        let first = &mut Arc::make_mut(&mut font.instances)[0];
        first.params.set("Autohint", PlistValue::Bool(true));
        first.params.set("TTFAutohint options", PlistValue::String("--detailed-info --family-suffix=-ah".into()));
        spoil(&mut font);
        font
    };
    let changed = |font: &Font, what: &str| {
        let out = names_of(font, "Slice", &json!({})).unwrap();
        let entry = &out["instances"][0];
        assert_same(font, entry, 0, what);
        let names = entry["names"].to_string();
        (names.contains("-ah"), names.contains("TrueType autohinter"))
    };
    assert_eq!(changed(&hinted(&|_| {}), "hinted"), (true, true));
    // Family TT zones that cannot be read leave a font without programs.
    let unread = hinted(&|f| Arc::make_mut(&mut f.info).params.set("TTFZones", PlistValue::Bool(true)));
    assert_eq!(changed(&unread, "no programs"), (false, false));
    let restricted = hinted(&|f| {
        let bits = glyphcraft_engine::model::plist::Array {
            items: vec![PlistValue::Number(glyphcraft_engine::model::plist::Number::int(1))],
            ..Default::default()
        };
        Arc::make_mut(&mut f.info).params.set("fsType", PlistValue::Array(bits));
    });
    assert_eq!(changed(&restricted, "restricted"), (false, false));
}

/// An entry exported with the TrueType autohinter's Detailed info gives the version string the compiled font has,
/// with the autohinter's suffix; an entry without autohinting keeps it as it was.
#[test]
fn the_version_string_ends_with_the_autohinters_detailed_info() {
    use glyphcraft_engine::model::plist::Value as PlistValue;
    let mut font = family();
    let mut instances = (*font.instances).clone();
    instances[0].params.set("Autohint", PlistValue::Bool(true));
    instances[0].params.set("TTFAutohint options", PlistValue::String("--detailed-info".into()));
    font.instances = Arc::new(instances);
    let out = names_of(&font, "Slice", &json!({})).unwrap();
    let entries = out["instances"].as_array().unwrap();
    let version =
        |entry: &Value| -> String { entry["names"].as_array().unwrap().iter().find(|r| r["id"] == 5).unwrap()["text"].as_str().unwrap().to_string() };
    let hinted = version(&entries[0]);
    assert!(hinted.contains("; GlyphCraft TrueType autohinter (") && hinted.ends_with(')'), "{hinted}");
    assert_same(&font, &entries[0], 0, "Regular, autohinted");
    let plain = version(&entries[1]);
    assert!(!plain.contains("autohinter"), "{plain}");
    assert_same(&font, &entries[1], 1, "Medium");
}
