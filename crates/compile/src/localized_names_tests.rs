#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
//! Translated axis, instance and `STAT` names, the elided fallback name, and `public.fontInfo`.

use std::sync::Arc;

use glyphcraft_model::plist::{Dict, Value};
use glyphcraft_model::ufo_instance::PUBLIC_FONT_INFO;
use glyphcraft_model::{
    Axis, AxisLabel, Family, Font, Glyph, GlyphTable, Instance, LangName, Layer, Localized, Master, Path, Property, PropertyValue, Shape, Target,
    UserData,
};
use skrifa::FontRef;
use skrifa::raw::TableProvider;

use super::*;
use crate::exported::ExportedNames;
use crate::var::{VariableOptions, compile_variable};

const GERMAN: u16 = 0x407;

/// Thin (wght 100) and Black (900), the axis called Gewicht in German, with the named instances
/// Thin (German Dünn), Bold at 700 (German Fett), Bold at 900 (no translation) and a setting.
fn font() -> Font {
    let mut f = Font::new("Lang Test");
    f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), label_names: vec![german("Gewicht")], ..Axis::default() }]);
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: vec![100.0], ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: vec![900.0], ..Master::default() },
    ]);
    let mut a = Glyph::new("a");
    a.unicodes = vec![0x61];
    a.layers = [("thin", 100.0), ("black", 300.0)]
        .into_iter()
        .map(|(master, w)| {
            let mut l = Layer::new(master, w + 100.0);
            l.id = master.into();
            l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
            l
        })
        .collect();
    f.glyphs = GlyphTable::from_glyphs([a].into_iter().map(Arc::new).collect());
    f.instances = Arc::new(vec![
        instance("Thin", 100.0, Some("Dünn")),
        instance("Bold", 700.0, Some("Fett")),
        instance("Bold", 900.0, None),
        Instance { name: "VF".into(), kind: Some("variable".into()), ..Instance::default() },
    ]);
    f
}

fn german(name: &str) -> LangName {
    LangName { language: "de".into(), name: name.into() }
}

fn instance(name: &str, weight: f64, deu: Option<&str>) -> Instance {
    let mut out = Instance { name: name.into(), location: vec![weight], exports: true, ..Instance::default() };
    if let Some(deu) = deu {
        out.properties.0.push(Property {
            key: "styleNames".into(),
            value: PropertyValue::Localized(vec![Localized { language: "DEU".into(), value: deu.into(), extra: Default::default() }]),
            extra: Default::default(),
        });
    }
    out
}

/// `(language, id, text)` of every Windows record.
fn records(bytes: &[u8]) -> Vec<(u16, u16, String)> {
    let font = FontRef::new(bytes).unwrap();
    let name = font.name().unwrap();
    let data = name.string_data();
    name.name_record()
        .iter()
        .filter(|r| r.platform_id() == 3)
        .map(|r| (r.language_id(), r.name_id().to_u16(), r.string(data).unwrap().chars().collect()))
        .collect()
}

fn text_of(records: &[(u16, u16, String)], language: u16, id: u16) -> Option<&str> {
    records.iter().find(|r| r.0 == language && r.1 == id).map(|r| r.2.as_str())
}

fn instance_ids(bytes: &[u8]) -> Vec<u16> {
    let font = FontRef::new(bytes).unwrap();
    let fvar = font.fvar().unwrap();
    fvar.instances().unwrap().iter().map(|i| i.unwrap().subfamily_name_id.to_u16()).collect()
}

fn build(f: &Font) -> crate::var::VariableFont {
    compile_variable(f, Some(3), &Options::default(), &VariableOptions::default()).unwrap()
}

#[test]
fn a_translated_name_is_one_id_with_a_record_per_language() {
    let out = build(&font());
    let names = records(&out.compiled.bytes);
    let fvar_axis = FontRef::new(&out.compiled.bytes).unwrap().fvar().unwrap().axes().unwrap()[0].axis_name_id().to_u16();
    assert_eq!(text_of(&names, 0x409, fvar_axis), Some("Weight"));
    assert_eq!(text_of(&names, GERMAN, fvar_axis), Some("Gewicht"));
    let ids = instance_ids(&out.compiled.bytes);
    assert_eq!(ids.len(), 3);
    assert_eq!(text_of(&names, GERMAN, ids[0]), Some("Dünn"));
    assert_eq!(text_of(&names, GERMAN, ids[1]), Some("Fett"));
    // The two Bolds differ in German, so they are two names.
    assert_ne!(ids[1], ids[2]);
    assert_eq!((text_of(&names, 0x409, ids[2]), text_of(&names, GERMAN, ids[2])), (Some("Bold"), None));
}

#[test]
fn font_instance_names_lists_the_records_the_font_gets() {
    let f = font();
    let exported = ExportedNames::new(&f).variable_setting(3, &Options::default()).unwrap();
    let mut listed: Vec<_> =
        exported.info.names.iter().filter(|r| r.platform == 3 && r.id >= 256).map(|r| (r.language, r.id, r.text.clone())).collect();
    let mut built: Vec<_> = records(&build(&f).compiled.bytes).into_iter().filter(|r| r.1 >= 256).collect();
    listed.sort();
    built.sort();
    assert!(built.iter().any(|r| r.0 == GERMAN));
    assert_eq!(listed, built);
}

#[test]
fn stat_labels_are_translated_and_the_elided_fallback_is_the_designspace_s() {
    let mut f = font();
    Arc::make_mut(&mut f.axes)[0].labels = vec![
        AxisLabel { name: "Thin".into(), user_value: 100.0, names: vec![german("Dünn")], ..AxisLabel::default() },
        AxisLabel { name: "Black".into(), user_value: 900.0, ..AxisLabel::default() },
    ];
    let document = "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\"><axes elidedfallbackname=\"Book\"/></designspace>";
    Arc::make_mut(&mut f.extra).insert(Family::Designspace, "document", Value::String(document.into()));

    let out = build(&f);
    let names = records(&out.compiled.bytes);
    let font = FontRef::new(&out.compiled.bytes).unwrap();
    let stat = font.stat().unwrap();
    let fallback = stat.elided_fallback_name_id().unwrap().to_u16();
    assert_eq!(text_of(&names, 0x409, fallback), Some("Book"));
    let axis = stat.design_axes().unwrap()[0].axis_name_id().to_u16();
    assert_eq!(axis, font.fvar().unwrap().axes().unwrap()[0].axis_name_id().to_u16());
    let label = names.iter().find(|r| r.0 == 0x409 && r.2 == "Thin" && r.1 >= 256).unwrap().1;
    assert_eq!(text_of(&names, GERMAN, label), Some("Dünn"));
}

#[test]
fn a_language_without_a_windows_id_is_left_out_with_a_warning() {
    let mut f = font();
    Arc::make_mut(&mut f.axes)[0].label_names = vec![LangName { language: "tlh".into(), name: "ugh".into() }, german("Gewicht")];
    let out = build(&f);
    assert!(out.compiled.warnings.iter().any(|w| w.contains("`tlh`")), "{:?}", out.compiled.warnings);
    let names = records(&out.compiled.bytes);
    assert!(names.iter().all(|r| r.2 != "ugh"));
    assert!(names.iter().any(|r| r.0 == GERMAN && r.2 == "Gewicht"));
}

fn public(entries: &[(&str, &str)]) -> Value {
    let mut info = Dict::new();
    for (k, v) in entries {
        info.insert(*k, Value::String((*v).into()));
    }
    Value::Dict(info)
}

fn lib(entries: &[(&str, &str)]) -> UserData {
    let mut out = UserData::default();
    out.0.insert(PUBLIC_FONT_INFO, public(entries));
    out
}

#[test]
fn public_font_info_of_the_designspace_then_the_instance_overrides_the_font_s() {
    let mut f = font();
    Arc::make_mut(&mut f.info).user_data =
        lib(&[("openTypeNameDesigner", "Root Designer"), ("openTypeNameManufacturer", "Root Foundry"), ("styleName", "Root Style")]);
    Arc::make_mut(&mut f.instances)[1].user_data = lib(&[("openTypeNameDesigner", "Instance Designer")]);
    Arc::make_mut(&mut f.instances)[3].user_data = lib(&[("openTypeNameDesigner", "Setting Designer"), ("familyName", "Setting Family")]);

    let bold = records(&compile(&f, &Target::Instance(1), Flavour::TrueType, &Options::default()).unwrap().bytes);
    assert_eq!(text_of(&bold, 0x409, 9), Some("Instance Designer"));
    assert_eq!(text_of(&bold, 0x409, 8), Some("Root Foundry"));
    assert!(bold.iter().all(|r| r.2 != "Root Style"), "the instance states its style name");

    let thin = records(&compile(&f, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap().bytes);
    assert_eq!(text_of(&thin, 0x409, 9), Some("Root Designer"));

    let variable = records(&build(&f).compiled.bytes);
    assert_eq!(text_of(&variable, 0x409, 9), Some("Setting Designer"));
    assert_eq!(text_of(&variable, 0x409, 8), Some("Root Foundry"));
    // The setting states no style name, so the designspace's joins the family in the legacy name.
    let families = [1, 16, 17].map(|id| text_of(&variable, 0x409, id));
    assert_eq!(families, [Some("Setting Family Root Style"), Some("Setting Family"), Some("Root Style")]);
}
