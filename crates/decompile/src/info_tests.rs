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
    assert!(d.warnings.iter().any(|w| w.contains("1 Windows language with")), "{:?}", d.warnings);
}

fn set_param(f: &mut Font, name: &str, value: glyphcraft_model::plist::Value) {
    Arc::make_mut(&mut f.info).params.set(name, value);
}

fn number(v: i64) -> glyphcraft_model::plist::Value {
    glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(v))
}

/// The table values the opened-font parameters carry, read from compiled bytes.
fn table_values(bytes: &[u8]) -> Vec<i64> {
    let font = FontRef::new(bytes).unwrap();
    let (os2, hhea, post, head) = (font.os2().unwrap(), font.hhea().unwrap(), font.post().unwrap(), font.head().unwrap());
    let mut v: Vec<i64> = [
        os2.us_weight_class(),
        os2.us_width_class(),
        os2.fs_type(),
        os2.us_win_ascent(),
        os2.us_win_descent(),
        head.lowest_rec_ppem(),
        head.flags().bits(),
    ]
    .iter()
    .map(|x| i64::from(*x))
    .collect();
    v.extend([os2.s_typo_line_gap(), hhea.line_gap().to_i16(), hhea.ascender().to_i16(), hhea.descender().to_i16()].map(i64::from));
    v.extend([post.underline_position().to_i16(), post.underline_thickness().to_i16(), os2.fs_selection().bits() as i16].map(i64::from));
    v.extend(os2.panose_10().iter().map(|b| i64::from(*b)));
    v.extend([i64::from(os2.ul_unicode_range_1()), os2.ul_code_page_range_1().map_or(-1, i64::from), head.created().as_secs()]);
    v.extend(os2.ach_vend_id().to_be_bytes().iter().map(|b| i64::from(*b)));
    v
}

#[test]
fn table_values_come_back_as_parameters_and_write_back() {
    use glyphcraft_model::plist::{Array, Value};
    let mut f = source();
    set_param(&mut f, "weightClass", number(300));
    set_param(&mut f, "widthClass", number(3));
    set_param(&mut f, "fsType", Value::Array(Array::default()));
    set_param(&mut f, "winAscent", number(950));
    set_param(&mut f, "winDescent", number(260));
    set_param(&mut f, "typoLineGap", number(90));
    set_param(&mut f, "hheaLineGap", number(30));
    set_param(&mut f, "underlinePosition", number(-150));
    set_param(&mut f, "underlineThickness", number(70));
    set_param(&mut f, "openTypeHeadLowestRecPPEM", number(9));
    set_param(&mut f, "Use Typo Metrics", number(1));
    set_param(&mut f, "panose", Value::Array(Array { items: [2, 11, 5, 3, 3, 4, 3, 2, 2, 4].map(number).to_vec(), ..Default::default() }));
    let info = Arc::make_mut(&mut f.info);
    info.properties.set("vendorID", "ABCD", false);
    info.date = Some("2020-02-03 04:05:06 +0000".into());
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;

    let opened = decompile(&bytes, None).unwrap().font;
    let param = |name: &str| opened.info.params.get(name).and_then(|v| v.as_num()).map(|n| n.as_f64() as i64);
    assert_eq!((param("weightClass"), param("widthClass")), (Some(300), Some(3)));
    assert_eq!((param("winAscent"), param("winDescent"), param("typoLineGap"), param("hheaLineGap")), (Some(950), Some(260), Some(90), Some(30)));
    assert_eq!((param("underlinePosition"), param("underlineThickness"), param("openTypeHeadLowestRecPPEM")), (Some(-150), Some(70), Some(9)));
    assert_eq!(opened.info.properties.value("vendorID"), Some("ABCD"));
    assert_eq!(opened.info.date.as_deref(), Some("2020-02-03 04:05:06 +0000"));
    assert!(opened.info.params.get("fsType").is_some_and(|v| v.as_array().is_some_and(|a| a.items.is_empty())));
    // The values the export would compute anyway stay unset.
    for name in ["typoAscender", "hheaAscender", "hheaDescender", "openTypeHeadFlags", "unicodeRanges", "codePageRanges", "postscriptIsFixedPitch"] {
        assert!(opened.info.params.get(name).is_none(), "{name} is a default");
    }

    let again = compile_ttf(&opened, &Options::default()).unwrap().bytes;
    assert_eq!(table_values(&bytes), table_values(&again));
}

#[test]
fn a_plain_font_opens_without_table_parameters() {
    let bytes = compile_ttf(&source(), &Options::default()).unwrap().bytes;
    let opened = decompile(&bytes, None).unwrap().font;
    assert!(opened.info.params.is_empty(), "{:?}", opened.info.params);
    assert!(opened.info.properties.get("vendorID").is_none());
}

/// The marks of a monospaced font are no fixed values once it is opened: they go when a letter gets another width. A font
/// of equal widths that says it is not monospaced keeps saying so.
#[test]
fn the_monospace_marks_of_an_opened_font_follow_its_widths() {
    let export = |f: &Font| compile_ttf(f, &Options::default()).unwrap().bytes;
    let marks = |bytes: &[u8]| {
        let font = FontRef::new(bytes).unwrap();
        (font.post().unwrap().is_fixed_pitch(), font.os2().unwrap().panose_10()[3])
    };
    let bytes = export(&source());
    assert_eq!(marks(&bytes), (1, 9));
    let mut opened = decompile(&bytes, None).unwrap().font;
    assert_eq!(marks(&export(&opened)), (1, 9));
    opened.glyph_mut("i").unwrap().layers[0].width = 300.0;
    assert_eq!(marks(&export(&opened)), (0, 0));

    let mut off = source();
    set_param(&mut off, "postscriptIsFixedPitch", number(0));
    let bytes = export(&off);
    assert_eq!(marks(&bytes), (0, 0));
    assert_eq!(marks(&export(&decompile(&bytes, None).unwrap().font)), (0, 0));
}

#[test]
fn a_truncated_os2_table_reads_without_error() {
    let bytes = compile_ttf(&source(), &Options::default()).unwrap().bytes;
    let font = FontRef::new(&bytes).unwrap();
    let os2 = font.table_data(skrifa::raw::types::Tag::new(b"OS/2")).unwrap();
    let mut builder = FontBuilder::new();
    builder.add_raw(skrifa::raw::types::Tag::new(b"OS/2"), os2.as_bytes().get(..40).unwrap().to_vec());
    builder.copy_missing_tables(font);
    let d = decompile(&builder.build(), None).unwrap();
    assert!(d.font.info.params.get("winAscent").is_none());
    assert!(d.font.info.properties.get("vendorID").is_none());
}

#[test]
fn an_italic_font_keeps_its_angle_and_its_stated_metrics() {
    use glyphcraft_model::metric;
    let mut f = source();
    f.metrics.edit().push(glyphcraft_model::MetricDef::new(metric::ITALIC_ANGLE));
    f.set_metric_pos("m01", metric::ITALIC_ANGLE, 9.5).unwrap();
    // Values other than the defaults, each different.
    let stated = [
        ("subscriptXSize", 610),
        ("subscriptYSize", 590),
        ("subscriptXOffset", -21),
        ("subscriptYOffset", 81),
        ("superscriptXSize", 620),
        ("superscriptYSize", 580),
        ("superscriptXOffset", 41),
        ("superscriptYOffset", 341),
        ("strikeoutSize", 61),
        ("strikeoutPosition", 291),
        ("openTypeHheaCaretSlopeRise", 999),
        ("openTypeHheaCaretSlopeRun", 171),
        ("openTypeHheaCaretOffset", -7),
    ];
    for (name, v) in stated {
        set_param(&mut f, name, number(v));
    }
    set_param(&mut f, "openTypeOS2FamilyClass", bit_values(&[8, 2]));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = decompile(&bytes, None).unwrap();
    let m = d.font.default_master().unwrap();
    assert_eq!(d.font.metric(m, metric::ITALIC_ANGLE).map(|v| v.pos), Some(9.5), "positive to the right, as the source has it");
    for (name, v) in stated {
        assert_eq!(d.font.info.params.get(name).and_then(|v| v.as_num()).map(|n| n.as_f64()), Some(v as f64), "{name}");
    }

    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    let (a, b) = (FontRef::new(&bytes).unwrap(), FontRef::new(&again).unwrap());
    assert_eq!(b.post().unwrap().italic_angle().to_f64(), -9.5);
    assert_eq!(a.os2().unwrap().s_family_class(), 0x0802);
    assert_eq!(b.os2().unwrap().s_family_class(), 0x0802);
    let values = |f: &FontRef| super::info::measures(f).into_iter().map(|m| (m.param, m.value)).collect::<Vec<_>>();
    assert_eq!(values(&a), values(&b));
}

fn bit_values(v: &[i64]) -> glyphcraft_model::plist::Value {
    glyphcraft_model::plist::Value::Array(glyphcraft_model::plist::Array { items: v.iter().map(|n| number(*n)).collect(), ..Default::default() })
}

#[test]
fn family_names_in_other_languages_come_back_and_lost_names_are_reported() {
    let base = compile_ttf(&source(), &Options::default()).unwrap().bytes;
    let records = vec![
        (3, 0x409, 1, "Info Sans".to_string()),
        (3, 0x409, 2, "Regular".to_string()),
        (3, 0x409, 4, "InfoSans full".to_string()),
        (3, 0x409, 20, "InfoSans-CID".to_string()),
        (3, 0x409, 21, "Info Sans WWS".to_string()),
        (3, 0x411, 1, "インフォ; Sans".to_string()),
        (3, 0x411, 16, "インフォ".to_string()),
        (1, 0, 1, "Info Sans".to_string()),
    ];
    let d = decompile(&with_names(&base, &records), None).unwrap();
    assert_eq!(d.font.family_name, "Info Sans", "the English name, not the typographic one only Japanese has");
    assert!(d.warnings.iter().any(|w| w.ends_with("name IDs 4, 20")), "{:?}", d.warnings);
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(record(&again, 0x411, 1).as_deref(), Some("インフォ; Sans"));
    assert_eq!(record(&again, 0x411, 16).as_deref(), Some("インフォ"));
    assert_eq!(record(&again, 0x409, 21).as_deref(), Some("Info Sans WWS"));
    let font = FontRef::new(&again).unwrap();
    assert!(font.name().unwrap().name_record().iter().any(|r| r.platform_id() == 1 && r.name_id().to_u16() == 1), "Macintosh names stay");
}

/// Style bits the style name does not give come back on the master and are written again, with the
/// linked names that go with them; bits it does give are not stated.
#[test]
fn style_bits_the_name_does_not_give_come_back_on_the_master() {
    use glyphcraft_model::param_names::STYLE_FLAGS;
    let seen = |bytes: &[u8]| {
        let font = FontRef::new(bytes).unwrap();
        let bits = font.os2().unwrap().fs_selection().bits();
        (bits, font.head().unwrap().mac_style().bits(), record(bytes, 0x409, 1), record(bytes, 0x409, 2))
    };
    // The style name, the bits the font states, `fsSelection`, `macStyle` and names 1 and 2.
    type Case<'a> = (&'a str, &'a [i64], u16, u16, &'a str, &'a str);
    let stated: [Case<'_>; 5] = [
        ("Condensed Bold", &[5], 0x20, 1, "Info Sans Condensed", "Bold"),
        ("Light Oblique", &[0, 9], 0x201, 2, "Info Sans Light", "Italic"),
        ("Regular", &[], 0, 0, "Info Sans", "Regular"),
        ("Bold", &[6], 0x40, 0, "Info Sans Bold", "Regular"),
        ("Black", &[2, 5, 6], 0x64, 1, "Info Sans Black", "Bold"),
    ];
    for (style, bits, selection, mac, family, linked) in stated {
        let mut f = source();
        let master = &mut Arc::make_mut(&mut f.masters)[0];
        master.name = style.into();
        master.params.set(STYLE_FLAGS, bit_values(bits));
        // A bit with a parameter of its own stays with that parameter.
        set_param(&mut f, "Use Typo Metrics", number(1));
        let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        assert_eq!(seen(&bytes), (selection | 0x80, mac, Some(family.to_string()), Some(linked.to_string())), "{style}");

        let d = decompile(&bytes, None).unwrap();
        assert_eq!(d.font.masters[0].params.get(STYLE_FLAGS), Some(&bit_values(bits)), "{style}");
        assert!(!d.warnings.iter().any(|w| w.contains("name IDs")), "{style}: {:?}", d.warnings);
        assert_eq!(seen(&compile_ttf(&d.font, &Options::default()).unwrap().bytes), seen(&bytes), "{style}");
    }
    for style in ["Regular", "Bold", "Italic", "Bold Italic", "Bold Oblique", "Condensed Bold", "Light Italic", "Oblique", "bold"] {
        let mut f = source();
        Arc::make_mut(&mut f.masters)[0].name = style.into();
        let d = decompile(&compile_ttf(&f, &Options::default()).unwrap().bytes, None).unwrap();
        assert!(d.font.masters[0].params.is_empty(), "{style}: {:?}", d.font.masters[0].params);
        assert!(!d.warnings.iter().any(|w| w.contains("name IDs")), "{style}: {:?}", d.warnings);
    }
}
