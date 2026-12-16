use std::sync::Arc;

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{DEFAULT_LANGUAGE, Extra, Font, Localized, Path, Property, PropertyValue, Shape};
use skrifa::raw::types::NameId;
use skrifa::raw::{FontRef, TableProvider};
use write_fonts::FontBuilder;
use write_fonts::tables::name::{Name, NameRecord};

use super::*;

fn localized(key: &str, values: &[(&str, &str)]) -> Property {
    let values = values.iter().map(|(l, v)| Localized { language: (*l).into(), value: (*v).into(), extra: Extra::new() }).collect();
    Property { key: key.into(), value: PropertyValue::Localized(values), extra: Extra::new() }
}

fn single(key: &str, value: &str) -> Property {
    Property { key: key.into(), value: PropertyValue::Single(value.into()), extra: Extra::new() }
}

fn source() -> Font {
    let mut f = Font::new("Info Sans");
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(60.0, 0.0, 560.0, 700.0)));
    let info = Arc::make_mut(&mut f.info);
    info.properties.0.push(localized("copyrights", &[(DEFAULT_LANGUAGE, "Copyright 2026 Info Type")]));
    info.properties.0.push(localized("designers", &[(DEFAULT_LANGUAGE, "Ada Designer"), ("DEU", "Ada Gestalterin")]));
    info.properties.0.push(localized("licenses", &[(DEFAULT_LANGUAGE, "Open licence")]));
    info.properties.0.push(single("designerURL", "https://example.test/ada"));
    info.properties.0.push(single("licenseURL", "https://example.test/licence"));
    info.properties.0.push(localized("sampleTexts", &[(DEFAULT_LANGUAGE, "Sphinx of black quartz")]));
    f
}

fn value<'a>(f: &'a Font, key: &str, language: &str) -> Option<&'a str> {
    match &f.info.properties.get(key)?.value {
        PropertyValue::Single(s) => Some(s),
        PropertyValue::Localized(v) => v.iter().find(|l| l.language == language).map(|l| l.value.as_str()),
    }
}

/// The text of the record `(platform, language, id)` of the `name` table in `bytes`.
fn record(bytes: &[u8], language: u16, id: u16) -> Option<String> {
    let font = FontRef::new(bytes).ok()?;
    let name = font.name().ok()?;
    let r = name.name_record().iter().find(|r| r.platform_id() == 3 && r.language_id() == language && r.name_id().to_u16() == id)?;
    Some(r.string(name.string_data()).ok()?.chars().collect())
}

#[test]
fn names_come_back_as_localized_properties_and_write_back() {
    let bytes = compile_ttf(&source(), &Options::default()).unwrap().bytes;
    let opened = decompile(&bytes, None).unwrap().font;
    assert_eq!(value(&opened, "copyrights", DEFAULT_LANGUAGE), Some("Copyright 2026 Info Type"));
    assert_eq!(value(&opened, "designers", DEFAULT_LANGUAGE), Some("Ada Designer"));
    assert_eq!(value(&opened, "designers", "DEU"), Some("Ada Gestalterin"));
    assert_eq!(value(&opened, "licenses", DEFAULT_LANGUAGE), Some("Open licence"));
    assert_eq!(value(&opened, "designerURL", ""), Some("https://example.test/ada"));
    assert_eq!(value(&opened, "sampleTexts", DEFAULT_LANGUAGE), Some("Sphinx of black quartz"));
    // The compiler's own defaults are not recorded as stated values.
    for key in ["versionString", "postscriptFontName", "uniqueID"] {
        assert!(opened.info.properties.get(key).is_none(), "{key} is a default");
    }

    let again = compile_ttf(&opened, &Options::default()).unwrap().bytes;
    for (language, id) in [(0x409, 0), (0x409, 9), (0x407, 9), (0x409, 13), (0x409, 12), (0x409, 14), (0x409, 19), (0x409, 5), (0x409, 6), (0x409, 3)]
    {
        let (before, after) = (record(&bytes, language, id), record(&again, language, id));
        assert!(before.is_some(), "the first font has record {id} in {language:#x}");
        assert_eq!(before, after, "record {id} in {language:#x}");
    }
}

#[test]
fn a_stated_version_and_ids_are_kept() {
    let mut f = source();
    let info = Arc::make_mut(&mut f.info);
    info.properties.0.push(single("versionString", "Version 1.5; release"));
    info.properties.0.push(single("postscriptFontName", "InfoSans-Custom"));
    info.properties.0.push(single("uniqueID", "unique-1234"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let opened = decompile(&bytes, None).unwrap().font;
    assert_eq!(value(&opened, "versionString", ""), Some("Version 1.5; release"));
    assert_eq!(value(&opened, "postscriptFontName", ""), Some("InfoSans-Custom"));
    assert_eq!(value(&opened, "uniqueID", ""), Some("unique-1234"));
}

/// `bytes` with a `name` table of `records`: (platform, language, id, text).
fn with_names(bytes: &[u8], records: &[(u16, u16, u16, String)]) -> Vec<u8> {
    let mut list: Vec<NameRecord> =
        records.iter().map(|(p, l, id, text)| NameRecord::new(*p, if *p == 3 { 1 } else { 0 }, *l, NameId::new(*id), text.clone().into())).collect();
    list.sort_by_key(|r| (r.platform_id, r.encoding_id, r.language_id, r.name_id));
    let mut builder = FontBuilder::new();
    builder.add_table(&Name::new(list)).unwrap();
    builder.copy_missing_tables(FontRef::new(bytes).unwrap());
    builder.build()
}

#[test]
fn a_huge_name_table_is_capped() {
    let base = compile_ttf(&source(), &Options::default()).unwrap().bytes;
    // 5,000 records (a name table directory holds about 5,400), and a string of 20,000 characters (the table's 16-bit string offsets leave no room for more).
    let mut records = vec![(3, 0x409, 1, "Info Sans".to_string()), (3, 0x409, 2, "Regular".to_string())];
    records.push((3, 0x409, 10, "x".repeat(20_000)));
    records.extend((0..5_000u16).map(|i| (3, 0x409, 256 + i, "x".to_string())));
    let big = with_names(&base, &records);
    let d = decompile(&big, None).unwrap();
    let text = value(&d.font, "descriptions", DEFAULT_LANGUAGE).unwrap();
    assert_eq!(text.chars().count(), info::MAX_NAME_TEXT);
    assert!(d.warnings.iter().any(|w| w.contains("name table has 5003 records")), "{:?}", d.warnings);
    assert!(d.warnings.iter().any(|w| w.contains("cut at")), "{:?}", d.warnings);
}

#[test]
fn records_without_a_language_tag_or_platform_are_skipped() {
    let base = compile_ttf(&source(), &Options::default()).unwrap().bytes;
    let records = vec![
        (3, 0x409, 1, "Info Sans".to_string()),
        (3, 0x409, 2, "Regular".to_string()),
        (3, 0x1234, 9, "Nobody".to_string()),
        (1, 0, 0, "Mac copyright".to_string()),
        (3, 0x409, 9, "Ada".to_string()),
    ];
    let d = decompile(&with_names(&base, &records), None).unwrap();
    assert_eq!(value(&d.font, "designers", DEFAULT_LANGUAGE), Some("Ada"));
    // A Macintosh English record fills the default when Windows has none.
    assert_eq!(value(&d.font, "copyrights", DEFAULT_LANGUAGE), Some("Mac copyright"));
    assert!(d.warnings.iter().any(|w| w.contains("1 Windows languages")), "{:?}", d.warnings);
}
