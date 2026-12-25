#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
//! Translated axis, instance and `STAT` names, the elided fallback name, and `public.fontInfo`.

use std::sync::Arc;

use glyphcraft_model::plist::{Array, Dict, Number, Value};
use glyphcraft_model::ufo_instance::PUBLIC_FONT_INFO;
use glyphcraft_model::{
    Axis, AxisLabel, Family, Font, Glyph, GlyphTable, Instance, LangName, Layer, Localized, Master, Param, Path, PerAxis, Property, PropertyValue,
    Shape, SourceFormat, Target, UserData,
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
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), label_names: vec![german("Gewicht")], ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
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
    let mut out = Instance { name: name.into(), location: PerAxis::as_read(vec![weight]), exports: true, ..Instance::default() };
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
    f.axes.edit()[0].labels = vec![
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
    f.axes.edit()[0].label_names = vec![LangName { language: "tlh".into(), name: "ugh".into() }, german("Gewicht")];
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

/// ufo2ft lays the overrides over the merged font: the metrics keep varying by what the masters
/// differ, and do not start to where the masters agree.
#[test]
fn public_font_info_of_a_variable_font_leaves_its_variations_alone() {
    let mut f = font();
    let number = |v: i64| Value::Number(Number::int(v));
    for (m, (ascender, descender)) in Arc::make_mut(&mut f.masters).iter_mut().zip([(800, -200), (820, -200)]) {
        m.params.set("typoAscender", number(ascender));
        m.params.set("typoDescender", number(descender));
    }
    let mut info = Dict::new();
    info.insert("openTypeOS2TypoAscender", number(900));
    info.insert("openTypeOS2TypoDescender", number(-300));
    info.insert("unitsPerEm", number(2000));
    Arc::make_mut(&mut f.info).user_data.0.insert(PUBLIC_FONT_INFO, Value::Dict(info));

    let out = build(&f);
    let read = FontRef::new(&out.compiled.bytes).unwrap();
    let os2 = read.os2().unwrap();
    assert_eq!((os2.s_typo_ascender(), os2.s_typo_descender()), (900, -300));
    let black = [skrifa::raw::types::F2Dot14::from_f32(1.0)];
    let delta = |tag: &[u8; 4]| read.mvar().unwrap().metric_delta(skrifa::raw::types::Tag::new(tag), &black).map_or(0, |d| d.to_i32());
    assert_eq!((delta(b"hasc"), delta(b"hdsc")), (20, 0));
    let skipped = out.compiled.warnings.iter().find(|w| w.starts_with("public.fontInfo keys")).unwrap();
    assert!(skipped.ends_with(": unitsPerEm"), "{skipped}");
}

#[test]
fn an_axis_name_does_not_take_the_id_of_a_name_table_entry() {
    let mut f = font();
    Arc::make_mut(&mut f.info).params.0.push(Param::new("Name Table Entry", Value::String("256; Mine".into())));
    let out = build(&f);
    let names = records(&out.compiled.bytes);
    assert_eq!(names.iter().filter(|r| r.1 == 256).map(|r| r.2.as_str()).collect::<Vec<_>>(), ["Mine"]);
    let axis = FontRef::new(&out.compiled.bytes).unwrap().fvar().unwrap().axes().unwrap()[0].axis_name_id().to_u16();
    assert_eq!(text_of(&names, 0x409, axis), Some("Weight"));
}

/// The variable font's classes are its axes' defaults, and its unique identifier has its PostScript name.
#[test]
fn a_setting_s_axis_map_and_postscript_name_reach_the_classes_and_the_unique_identifier() {
    let mut f = font();
    let setting = &mut Arc::make_mut(&mut f.instances)[3];
    setting.params = glyphcraft_interp::params::set_axis_mappings(&setting.params, "wght", &[(250.0, 100.0), (800.0, 900.0)]).unwrap();
    setting.properties.set("variablePostscriptFontName", "LangVF", false);
    let mut ufo = f.clone();
    ufo.source.format = SourceFormat::Designspace;
    Arc::make_mut(&mut ufo.info).params.set("weightClass", Value::Number(Number::int(500)));
    for f in [f, ufo] {
        let out = build(&f);
        let built = FontRef::new(&out.compiled.bytes).unwrap();
        assert_eq!(built.fvar().unwrap().axes().unwrap()[0].default_value().to_f64(), 250.0);
        assert_eq!(built.os2().unwrap().us_weight_class(), 250, "{:?}", f.source.format);
        let names = records(&out.compiled.bytes);
        assert_eq!(text_of(&names, 0x409, 6), Some("LangVF"));
        let unique = text_of(&names, 0x409, 3).unwrap();
        assert!(unique.ends_with(";LangVF"), "{unique}");
        let exported = ExportedNames::new(&f).variable_setting(3, &Options::default()).unwrap();
        assert_eq!((exported.info.weight_class, exported.info.name(3).as_deref()), (250, Some(unique)));
    }
}

/// A master read from its own UFO names a stylistic set in its own feature file.
#[test]
fn names_in_a_master_s_own_feature_file_are_listed() {
    use glyphcraft_model::feature_text::UFO_FEATURES;
    let (shared, own) = ("languagesystem DFLT dflt;\n", "feature ss01 { featureNames { name \"Black Alternate\"; }; sub a by b; } ss01;\n");
    let mut f = font();
    let a = f.glyph("a").unwrap().clone();
    let mut b = (*a).clone();
    b.name = "b".into();
    b.unicodes = vec![0x62];
    f.glyphs = GlyphTable::from_glyphs(vec![a, Arc::new(b)]);
    f.features = Arc::new(glyphcraft_features::per_master::features_of(shared));
    let files = Value::Array(Array { items: vec![Value::String(shared.into()), Value::String(own.into())], ..Default::default() });
    Arc::make_mut(&mut f.masters)[1].extra.push(Family::Ufo, UFO_FEATURES, files);
    // The instance at the Black master.
    let built = records(&compile(&f, &Target::Instance(2), Flavour::TrueType, &Options::default()).unwrap().bytes);
    let id = built.iter().find(|r| r.2 == "Black Alternate").unwrap().1;
    let listed = ExportedNames::new(&f).static_instance(2, &Options::default()).unwrap();
    assert_eq!(listed.info.name(id).as_deref(), Some("Black Alternate"), "{:?}", listed.warnings);
}
