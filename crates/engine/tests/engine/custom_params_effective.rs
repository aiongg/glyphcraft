//! What the custom parameters do in one export (`font.customParameters.effective`), the warnings
//! `file.exportCheck` gives for the ones without effect, and the order of the rows
//! (`font.customParameters.move`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::model::plist::{Number, Value as PValue};
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Instance, Layer, Master, Param, Params, Path as Contour, Shape, SourceFormat};
use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn num(v: i64) -> PValue {
    PValue::Number(Number::int(v))
}

fn text(v: &str) -> PValue {
    PValue::String(v.into())
}

fn params(rows: Vec<(&str, PValue)>) -> Params {
    Params(rows.into_iter().map(|(k, v)| Param::new(k, v)).collect())
}

/// The rows of each level of [`family`].
#[derive(Default)]
struct Rows {
    font: Vec<(&'static str, PValue)>,
    thin: Vec<(&'static str, PValue)>,
    black: Vec<(&'static str, PValue)>,
    medium: Vec<(&'static str, PValue)>,
    setting: Vec<(&'static str, PValue)>,
}

/// Thin (100, the origin) and Black (900), one rectangle as `H`; the instances Thin and Medium
/// (500, halfway) and the variable font setting VF.
fn family(rows: Rows, format: SourceFormat) -> Session {
    let layer = |master: &str, width: f64, x1: f64| {
        let mut l = Layer::new(master, width);
        l.id = master.into();
        l.shapes = vec![Shape::Path(Contour::rect(0.0, 0.0, x1, 700.0))];
        l
    };
    let mut f = Font::new("Effective");
    f.source.format = format;
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    let master = |id: &str, name: &str, at: f64, rows| Master {
        id: id.into(),
        name: name.into(),
        location: PerAxis::as_read(vec![at]),
        params: params(rows),
        ..template.clone()
    };
    f.masters = Arc::new(vec![master("thin", "Thin", 100.0, rows.thin), master("black", "Black", 900.0, rows.black)]);
    Arc::make_mut(&mut f.info).params = params(rows.font);
    let instance = |name: &str, at: f64, rows| Instance {
        name: name.into(),
        location: PerAxis::as_read(vec![at]),
        params: params(rows),
        exports: true,
        ..Instance::default()
    };
    f.instances = Arc::new(vec![
        instance("Thin", 100.0, Vec::new()),
        instance("Medium", 500.0, rows.medium),
        Instance { name: "VF".into(), kind: Some("variable".into()), params: params(rows.setting), exports: true, ..Instance::default() },
    ]);
    let mut h = Glyph::new("H");
    h.unicodes = vec![0x48];
    h.layers = vec![layer("thin", 500.0, 100.0), layer("black", 700.0, 300.0)];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(h)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn effective(s: &mut Session, scope: &str, target: &str) -> Value {
    let p = if scope == "font" { json!({"scope": scope}) } else { json!({"scope": scope, "target": target}) };
    run(s, "font.customParameters.effective", p)
}

/// The entries of the parameter `name`.
fn named<'v>(out: &'v Value, name: &str) -> Vec<&'v Value> {
    out["parameters"].as_array().unwrap().iter().filter(|p| p["name"] == name).collect()
}

fn only<'v>(out: &'v Value, name: &str) -> &'v Value {
    match named(out, name).as_slice() {
        [one] => one,
        many => panic!("{} entries of {name}: {many:?}", many.len()),
    }
}

fn effects(out: &Value, name: &str) -> Vec<String> {
    named(out, name).iter().map(|p| p["effect"].as_str().unwrap().to_string()).collect()
}

/// The font file `command` builds for one export.
fn build(s: &mut Session, command: &str, p: Value) -> Vec<u8> {
    let out = run(s, command, p);
    let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap_or_else(|| panic!("{command}: {out}"));
    base64::engine::general_purpose::STANDARD.decode(data).unwrap()
}

fn typo_ascender(bytes: &[u8]) -> i64 {
    i64::from(skrifa::FontRef::new(bytes).unwrap().os2().unwrap().s_typo_ascender())
}

#[test]
fn the_export_wins_over_the_master_and_the_master_over_the_font() {
    let mut font = Font::new("Levels");
    Arc::make_mut(&mut font.info).params =
        params(vec![("openTypeOS2TypoAscender", num(700)), ("winAscent", num(910)), ("Name Table Entry", text("300; Font"))]);
    let master = &mut Arc::make_mut(&mut font.masters)[0];
    master.params = params(vec![("typoAscender", num(750)), ("winAscent", num(920)), ("Name Table Entry", text("301; Master"))]);
    let rows = params(vec![
        ("typoAscender", num(790)),
        ("typoAscender", num(795)),
        ("winAscent", num(930)),
        ("Master Name", text("Display")),
        ("Export AAT", PValue::Bool(true)),
        ("Use Typo Metrics", PValue::Bool(false)),
    ]);
    Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), params: rows, exports: true, ..Instance::default() });
    Arc::make_mut(&mut font.instances)[0].params.0[2].disabled = true;
    Arc::make_mut(&mut font.info).params.0.push(Param::new("Use Typo Metrics", PValue::Bool(true)));
    let mut s = Session::new();
    s.add_document(font, None).unwrap();

    let out = effective(&mut s, "instance", "Regular");
    assert_eq!((&out["export"], &out["interpolated"], &out["master"]["index"]), (&json!("static"), &json!(false), &json!(0)), "{out}");
    // One entry per row that is not replaced: the first of the export's rows counts.
    let rows = named(&out, "typoAscender");
    assert_eq!(effects(&out, "typoAscender"), ["applies", "repeated"], "{out}");
    assert_eq!((&rows[0]["value"], &rows[0]["from"], &rows[0]["row"]), (&json!(790), &json!("instance"), &json!(0)));
    let replaced = json!([{"from": "font", "row": 0, "value": 700}, {"from": "master", "row": 0, "value": 750}]);
    assert_eq!(rows[0]["replaces"], replaced, "{out}");
    // A switched-off row leaves the master's in force.
    assert_eq!(effects(&out, "winAscent"), ["applies", "switchedOff"], "{out}");
    let win = named(&out, "winAscent")[0];
    assert_eq!((&win["value"], &win["from"], &win["replaces"][0]["value"]), (&json!(920), &json!("master"), &json!(910)), "{out}");
    // Name records of every level are written.
    assert_eq!(effects(&out, "Name Table Entry"), ["applies", "applies"], "{out}");
    // An off value does not turn the font's bit off.
    assert_eq!(effects(&out, "Use Typo Metrics"), ["applies", "noEffect"], "{out}");
    assert_eq!(only(&out, "Master Name")["effect"], "unknown");
    assert_eq!(only(&out, "Export AAT")["effect"], "unsupported");
    assert_eq!(typo_ascender(&build(&mut s, "file.exportStatic", json!({"timestamp": 0}))), 790);

    // The master's own export has two levels, and the font's long spelling is replaced there too.
    let out = effective(&mut s, "master", "Regular");
    let entry = only(&out, "typoAscender");
    assert_eq!((&entry["value"], &entry["replaces"][0]["value"]), (&json!(750), &json!(700)), "{out}");
    assert_eq!(out["export"], "master");
}

#[test]
fn a_number_on_every_master_is_interpolated_as_the_export_does() {
    let rows = Rows {
        font: vec![("winDescent", num(230))],
        thin: vec![("typoAscender", num(800)), ("hheaAscender", num(820)), ("vendorID", text("THIN"))],
        black: vec![("openTypeOS2TypoAscender", num(911)), ("winDescent", num(260))],
        ..Rows::default()
    };
    let mut s = family(rows, SourceFormat::Glyphs);
    let out = effective(&mut s, "instance", "Medium");
    assert_eq!((&out["interpolated"], &out["master"]["name"]), (&json!(true), &json!("Thin")), "{out}");
    let entry = only(&out, "typoAscender");
    assert_eq!((&entry["value"], &entry["from"], &entry["interpolated"]), (&json!(856), &json!("master"), &json!(true)), "{out}");
    // On one master only: that master's when it is the origin, else left out.
    let entry = only(&out, "hheaAscender");
    assert_eq!((&entry["value"], entry.get("interpolated")), (&json!(820), None), "{out}");
    assert_eq!(only(&out, "winDescent")["value"], 230, "{out}");

    let bytes = build(&mut s, "file.exportStatic", json!({"instances": ["Medium"], "timestamp": 0}));
    assert_eq!(typo_ascender(&bytes), 856, "the export writes the same value");
    let font = skrifa::FontRef::new(&bytes).unwrap();
    assert_eq!((font.os2().unwrap().us_win_descent(), font.hhea().unwrap().ascender().to_i16()), (230, 820));

    // At a master nothing is interpolated.
    let out = effective(&mut s, "instance", "Thin");
    assert_eq!((&out["interpolated"], &only(&out, "typoAscender")["value"]), (&json!(false), &json!(800)), "{out}");
}

/// A designspace's instance interpolates over every master, also a number the origin leaves out,
/// and takes defaults where no source states a value.
#[test]
fn a_designspace_instance_shows_values_no_row_holds() {
    let rows = Rows {
        font: vec![("typoLineGap", num(40))],
        thin: vec![("typoAscender", num(800))],
        black: vec![("typoAscender", num(900)), ("typoLineGap", num(60)), ("hheaLineGap", num(100))],
        ..Rows::default()
    };
    let mut s = family(rows, SourceFormat::Designspace);
    let out = effective(&mut s, "instance", "Medium");
    for (name, value, replaces) in [
        ("typoAscender", 850, json!([{"from": "master", "row": 0, "value": 800}])),
        ("typoLineGap", 50, json!([{"from": "font", "row": 0, "value": 40}])),
        ("hheaLineGap", 50, Value::Null),
    ] {
        let entry = only(&out, name);
        assert_eq!((&entry["value"], &entry["from"], &entry["interpolated"]), (&json!(value), &json!("masters"), &json!(true)), "{out}");
        assert!(entry.get("row").is_none(), "{out}");
        assert_eq!(entry["replaces"], replaces, "{name}: {out}");
    }
    assert_eq!((&only(&out, "underlinePosition")["value"], &only(&out, "underlinePosition")["from"]), (&json!(-100), &json!("default")), "{out}");
}

#[test]
fn a_variable_font_reads_its_setting_and_the_check_warns_of_what_it_does_not() {
    let rows = Rows {
        font: vec![
            ("Filter", text("Transformations;OffsetX:9")),
            ("Optimize Variable Deltas", PValue::Bool(false)),
            ("CJK Grid", num(8)),
            ("Export AAT", PValue::Bool(true)),
        ],
        thin: vec![("typoAscender", num(750)), ("TTFStems", PValue::Array(Default::default()))],
        black: vec![("typoAscender", num(770))],
        medium: vec![("Disable Masters", text("Black")), ("Save as TrueType", PValue::Bool(true))],
        setting: vec![
            ("Save as TrueType", PValue::Bool(true)),
            ("typoAscender", num(790)),
            ("Filter", text("Transformations;OffsetX:10")),
            ("Filter", text("Transformations;OffsetX:20")),
            ("TTFStems", PValue::Array(Default::default())),
            ("Grid Spacing", num(0)),
        ],
    };
    let mut s = family(rows, SourceFormat::Glyphs);
    let out = effective(&mut s, "instance", "VF");
    assert_eq!((&out["export"], &out["master"]["name"]), (&json!("variable"), &json!("Thin")), "{out}");
    let save = only(&out, "Save as TrueType");
    assert_eq!(save["effect"], "noEffect");
    assert!(save["reason"].as_str().unwrap().contains("outline format"), "{out}");
    assert_eq!(effects(&out, "Filter"), ["noEffect", "applies", "applies"], "the font's own does not run: {out}");
    assert!(named(&out, "Filter")[0]["reason"].as_str().unwrap().contains("variable font setting"), "{out}");
    let entry = only(&out, "typoAscender");
    assert_eq!((&entry["value"], &entry["replaces"][0]["value"]), (&json!(790), &json!(750)), "{out}");
    assert_eq!(only(&out, "Optimize Variable Deltas")["effect"], "applies");
    // CFF2 outlines keep hundredths of a unit too.
    assert_eq!(only(&out, "Grid Spacing")["effect"], "applies", "{out}");
    // The setting's row is read from no setting, and it takes the master's away.
    assert_eq!(effects(&out, "TTFStems"), ["noEffect", "noEffect"], "{out}");
    let bytes = build(&mut s, "file.exportVariable", json!({"timestamp": 0}));
    assert_eq!(typo_ascender(&bytes), 790);

    let warnings = |s: &mut Session, tab: &str| -> Vec<String> {
        let check = run(s, "file.exportCheck", json!({"tab": tab}));
        check["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).filter(|w| w.contains("custom parameter")).collect()
    };
    let variable = warnings(&mut s, "variable");
    let about = |list: &[String], parts: [&str; 2]| list.iter().filter(|w| parts.iter().all(|p| w.contains(p))).count();
    assert_eq!(about(&variable, ["`Save as TrueType` of instance `VF`", "has no effect in this export"]), 1, "{variable:?}");
    assert_eq!(about(&variable, ["`Export AAT` of the font", "is not supported"]), 1, "{variable:?}");
    // The font's Filter is for its static fonts, and the grid for the editor.
    assert_eq!(about(&variable, ["Filter", ""]) + about(&variable, ["CJK Grid", ""]), 0, "{variable:?}");
    let fixed = warnings(&mut s, "otf");
    assert_eq!(about(&fixed, ["`Disable Masters` of instance `Medium`", "only a variable font"]), 1, "{fixed:?}");
    assert_eq!(about(&fixed, ["`Export AAT` of the font", "is not supported"]), 1, "said once for two fonts: {fixed:?}");
    assert_eq!(about(&fixed, ["Save as TrueType", ""]) + about(&fixed, ["Optimize Variable Deltas", ""]), 0, "{fixed:?}");

    // The whole designspace, and a font that has none.
    let out = effective(&mut s, "font", "");
    assert_eq!((&out["export"], &only(&out, "typoAscender")["value"]), (&json!("variable"), &json!(750)), "{out}");
    let mut plain = Session::with_document();
    assert!(plain.execute("font.customParameters.effective", &json!({"scope": "font"})).is_err());
}

/// The parameters read from one level only, and names kept as rows.
#[test]
fn a_parameter_on_a_level_its_reader_does_not_look_at_has_no_effect() {
    let rows = Rows {
        font: vec![("Autohint", PValue::Bool(true)), ("Scale to UPM", num(2000)), ("description", text("Row")), ("familyNames", text("Row"))],
        thin: vec![("glyphOrder", PValue::Array(Default::default())), ("Scale to UPM", num(500)), ("italicAngle", text("cyrillic: 9"))],
        medium: vec![("Autohint", PValue::Bool(false))],
        ..Rows::default()
    };
    let mut s = family(rows, SourceFormat::Glyphs);
    let out = effective(&mut s, "instance", "Thin");
    let autohint = only(&out, "Autohint");
    assert_eq!((&autohint["effect"], &autohint["from"]), (&json!("noEffect"), &json!("font")), "{out}");
    assert!(autohint["reason"].as_str().unwrap().contains("the instance itself only"), "{out}");
    let upm = only(&out, "Scale to UPM");
    assert_eq!((&upm["value"], &upm["replaces"][0]["value"]), (&json!(500), &json!(2000)), "{out}");
    assert_eq!(only(&out, "glyphOrder")["effect"], "noEffect", "the order is the font's: {out}");
    assert_eq!(only(&out, "italicAngle")["effect"], "noEffect", "an angle for one script: {out}");
    // A name row counts while the General field is empty, in the spellings the compiler reads.
    let description = only(&out, "descriptions");
    assert_eq!((&description["effect"], &description["spelling"]), (&json!("applies"), &json!("description")), "{out}");
    assert_eq!(only(&out, "familyNames")["effect"], "noEffect");
    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "descriptions", "value": "Field"}));
    let out = effective(&mut s, "instance", "Thin");
    assert_eq!(only(&out, "descriptions")["effect"], "noEffect", "{out}");
}

/// Long lists on two levels, every name on both: the work grows with the rows.
#[test]
fn long_lists_are_worked_out() {
    const ROWS: usize = 20_000;
    let list = |value: i64| Params((0..ROWS).map(|i| Param::new(format!("Extra {i}"), num(value))).collect());
    let mut s = family(Rows::default(), SourceFormat::Designspace);
    s.edit("rows", |font| {
        Arc::make_mut(&mut font.info).params = list(1);
        for (m, v) in Arc::make_mut(&mut font.masters).iter_mut().zip([10, 30]) {
            m.params = list(v);
            m.params.0.push(Param::new("typoAscender", num(100 * v)));
        }
        Ok(())
    })
    .unwrap();
    let out = effective(&mut s, "instance", "Medium");
    assert_eq!(only(&out, "typoAscender")["value"], 2000);
    let unknown = out["parameters"].as_array().unwrap().iter().filter(|p| p["effect"] == "unknown").count();
    assert_eq!(unknown, 2 * ROWS);
}

fn x_min(bytes: &[u8]) -> f32 {
    let font = skrifa::FontRef::new(bytes).unwrap();
    let gid = font.charmap().map('A').unwrap();
    font.glyph_metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default()).bounds(gid).unwrap().x_min
}

#[test]
fn moving_a_filter_changes_the_exported_outline_in_one_undo_step() {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 300, "y": 0}, {"x": 300, "y": 700}, {"x": 100, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
    s.edit("instance", |font| {
        let rows = params(vec![
            ("Filter", text("Transformations;OffsetX:50")),
            ("fsType", PValue::Array(Default::default())),
            ("Filter", text("Transformations;ScaleX:200")),
        ]);
        Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), params: rows, exports: true, ..Instance::default() });
        Ok(())
    })
    .unwrap();
    let export = |s: &mut Session| x_min(&build(s, "file.exportStatic", json!({"timestamp": 0})));
    assert_eq!(export(&mut s), 300.0, "moved, then scaled");

    let out = run(&mut s, "font.customParameters.move", json!({"scope": "instance", "row": 2, "toIndex": 0}));
    assert_eq!((&out["name"], &out["row"], &out["target"]["name"]), (&json!("Filter"), &json!(0), &json!("Regular")), "{out}");
    let rows = |s: &mut Session| -> Vec<String> {
        let list = run(s, "font.customParameters.list", json!({"scope": "instance"}));
        list["parameters"].as_array().unwrap().iter().map(|p| p["value"].to_string()).collect()
    };
    assert_eq!(rows(&mut s), ["\"Transformations;ScaleX:200\"", "\"Transformations;OffsetX:50\"", "[]"]);
    assert_eq!(export(&mut s), 250.0, "scaled, then moved");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(export(&mut s), 300.0);

    // To the end, and back by one undo; a move to its own place is no step.
    run(&mut s, "font.customParameters.move", json!({"scope": "instance", "row": 0, "toIndex": 2}));
    assert_eq!(rows(&mut s)[2], "\"Transformations;OffsetX:50\"");
    run(&mut s, "font.customParameters.move", json!({"scope": "instance", "row": 1, "toIndex": 1}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(rows(&mut s)[0], "\"Transformations;OffsetX:50\"");

    let before = s.font().unwrap().clone();
    for (p, needle) in [
        (json!({"scope": "instance", "row": 3, "toIndex": 0}), "`row` 3"),
        (json!({"scope": "instance", "row": 0, "toIndex": 3}), "`toIndex` 3"),
        (json!({"scope": "font", "row": 0, "toIndex": 0}), "the font has 0"),
        (json!({"scope": "instance", "row": 0}), "`toIndex` is required"),
        (json!({"scope": "instance", "row": -1, "toIndex": 0}), "whole number"),
        (json!({"scope": "instance", "target": "Bold", "row": 0, "toIndex": 1}), "Bold"),
    ] {
        match s.execute("font.customParameters.move", &p) {
            Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{p}: {message}"),
            other => panic!("{p}: {other:?}"),
        }
    }
    assert!(Arc::ptr_eq(&before.instances, &s.font().unwrap().instances) && Arc::ptr_eq(&before.info, &s.font().unwrap().info));
}

/// An instance at Black that weights of its own have interpolated reads Black's parameters, as the
/// export does. In a designspace the export takes only numbers from Black, and its Filter and
/// Scale to UPM; the answer names the master of those rows.
#[test]
fn an_interpolated_instance_at_a_master_shows_that_master_s_rows() {
    let rows = || Rows {
        thin: vec![("Filter", text("Transformations;OffsetX:5")), ("note", text("of Thin")), ("typoAscender", num(700))],
        black: vec![
            ("typoAscender", num(800)),
            ("Scale to UPM", num(2000)),
            ("Filter", text("Transformations;OffsetX:30")),
            ("Filter", text("Transformations;OffsetY:0")),
        ],
        ..Rows::default()
    };
    let at_black = |format: SourceFormat, own: Vec<(&str, PValue)>| {
        let mut s = family(rows(), format);
        s.edit("weights", |font| {
            let medium = &mut Arc::make_mut(&mut font.instances)[1];
            medium.location = PerAxis::as_read(vec![900.0]);
            medium.manual_interpolation = true;
            medium.interpolation = vec![("black".into(), 1.0)];
            medium.params = params(own);
            Ok(())
        })
        .unwrap();
        s
    };
    let place = |e: &Value| (e["from"].clone(), e["row"].clone(), e["effect"].clone(), e["master"]["name"].clone());
    let applies = |row: i64, master: Value| (json!("master"), json!(row), json!("applies"), master);

    let mut s = at_black(SourceFormat::default(), Vec::new());
    let out = effective(&mut s, "instance", "Medium");
    assert_eq!((&out["interpolated"], &out["master"]["name"]), (&json!(true), &json!("Black")), "{out}");
    assert_eq!(place(only(&out, "typoAscender")), applies(0, Value::Null), "{out}");
    assert_eq!(place(only(&out, "Scale to UPM")), applies(1, Value::Null), "{out}");
    assert_eq!(named(&out, "Filter").into_iter().map(place).collect::<Vec<_>>(), [applies(2, Value::Null), applies(3, Value::Null)], "{out}");
    assert!(named(&out, "note").is_empty(), "{out}");
    let bytes = build(&mut s, "file.exportStatic", json!({"instances": ["Medium"], "timestamp": 0}));
    // Black's 800 in a font scaled from 1000 to 2000 units.
    assert_eq!(typo_ascender(&bytes), 1600);

    let mut s = at_black(SourceFormat::Designspace, Vec::new());
    let out = effective(&mut s, "instance", "Medium");
    assert_eq!((&out["interpolated"], &out["master"]["name"]), (&json!(true), &json!("Thin")), "{out}");
    let thins = (json!("master"), json!(0), json!("noEffect"), Value::Null);
    let filters: Vec<_> = named(&out, "Filter").into_iter().map(place).collect();
    assert_eq!(filters, [thins, applies(2, json!("Black")), applies(3, json!("Black"))], "{out}");
    assert_eq!(place(only(&out, "Scale to UPM")), applies(1, json!("Black")), "{out}");

    let mut s = at_black(SourceFormat::Designspace, vec![("Scale to UPM", num(500))]);
    let out = effective(&mut s, "instance", "Medium");
    let own = only(&out, "Scale to UPM");
    assert_eq!((&own["from"], &own["value"]), (&json!("instance"), &json!(500)), "{out}");
    let replaced = &own["replaces"][0];
    assert_eq!((&replaced["row"], &replaced["master"]["name"], &replaced["value"]), (&json!(1), &json!("Black"), &json!(2000)), "{out}");
}
