//! What a `.glyphs` source means in the font: names, style bits, embedding, metrics and alternate
//! layers, case by case against the values fontc's own tests expect.
//!
//! The first two tests read the sources those tests read, from `corpus/fontc/resources/testdata`,
//! and hold the expected values of `glyphs-reader/src/font.rs` and `glyphs2fontir/src/source.rs`
//! (<https://github.com/googlefonts/fontc> at 4504578, Apache-2.0). They are skipped when the corpus
//! is not fetched (`cargo xtask corpus --fetch`); `GLYPHCRAFT_CORPUS` names another corpus folder.
//! The alternate-layer cases follow `tests/builder/designspace_gen_test.py` of glyphsLib
//! (<https://github.com/googlefonts/glyphsLib> at a8ceb23, Apache-2.0) on a source of our own.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_compile::info::{self, Info};
use glyphcraft_io_ufo::designspace;
use glyphcraft_model::{Font, Target, axes};

/// The folder of fontc's test sources; `None`, with a note, when it is not there.
fn sources() -> Option<PathBuf> {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let dir = corpus.join("fontc/resources/testdata");
    if !dir.is_dir() {
        println!("skipped: {} is not there", dir.display());
        return None;
    }
    Some(dir)
}

fn read(dir: &Path, file: &str) -> Font {
    let text = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    glyphcraft_io_glyphs::read(&text).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// What the tables say about `font` at its default master, or at the master called `master`.
fn info_at(font: &Font, master: Option<&str>) -> Info {
    let id = match master {
        Some(name) => font.masters.iter().find(|m| m.name == name).map(|m| m.id.clone()),
        None => axes::origin(font).map(|m| m.id.clone()),
    };
    info::derive(&font.resolve(&Target::Master(id.unwrap())).unwrap(), "", &mut Vec::new())
}

/// The Windows text of name `id` in `language`.
fn name(info: &Info, id: u16, language: u16) -> String {
    info.names.iter().find(|r| (r.platform, r.id, r.language) == (3, id, language)).map(|r| r.text.clone()).unwrap_or_default()
}

/// The style bits of `fsSelection`: italic, bold, regular.
fn style(info: &Info) -> String {
    let bits = info.selection.bits();
    let set: Vec<&str> = [(0u16, "italic"), (5, "bold"), (6, "regular")].iter().filter(|(b, _)| bits & (1u16 << *b) != 0).map(|(_, n)| *n).collect();
    set.join(" ")
}

/// Fails with every difference that is not in `accepted` (case, reason), and with every accepted
/// one that is no longer there.
fn finish(differences: &[(String, String)], accepted: &[(&str, &str)]) {
    let mut lines: Vec<String> =
        differences.iter().filter(|(case, _)| !accepted.iter().any(|(a, _)| a == case)).map(|(case, what)| format!("{case}: {what}")).collect();
    let gone = accepted.iter().filter(|(a, _)| !differences.iter().any(|(case, _)| case == a));
    lines.extend(gone.map(|(a, _)| format!("{a}: accepted as a difference, but there is none")));
    assert!(lines.is_empty(), "{} cases:\n{}", lines.len(), lines.join("\n"));
}

/// Windows names by id and language; an empty text: no such record.
type Names = &'static [(u16, u16, &'static str)];

const EN: u16 = 0x409;

/// Differences from fontc's names, each with its reason.
const ACCEPTED_NAMES: &[(&str, &str)] = &[
    (
        "glyphs3/LightOriginNames.glyphs, name 3",
        "a font without a vendor has the vendor id NONE, as in fontc 1.0.0 (docs/spec/40-compile.md, vendor id default)",
    ),
    ("glyphs3/An-Italic.glyphs, name 3", "the same"),
    // fontc merges the names of the variable font setting into the font's; here a static master has
    // the font's own (docs/spec/40-compile.md § 4a).
    ("glyphs3/PreferableNames.glyphs, name 4", "names of the variable font setting"),
    ("glyphs3/PreferableNames.glyphs, name 16", "names of the variable font setting"),
    ("glyphs3/PreferableNames.glyphs, name 17", "names of the variable font setting"),
    ("glyphs3/PreferableNames.glyphs, name 25", "names of the variable font setting"),
];

#[test]
fn names_and_style_bits() {
    let Some(dir) = sources() else { return };
    let cases: &[(&str, &str, Names)] = &[
        (
            "glyphs3/TheBestNames.glyphs",
            "bold",
            &[
                (0, EN, "Copy!"),
                (1, EN, "FamilyName"),
                (2, EN, "Bold"),
                (3, EN, "We are all unique"),
                (4, EN, "FamilyName Bold"),
                (5, EN, "New Value"),
                (6, EN, "Postscript Name"),
                (7, EN, "A trade in marks"),
                (8, EN, "Who made you?!"),
                (9, EN, "Designed by me!"),
                (10, EN, "The greatest weight var"),
                (11, EN, "https://example.com/manufacturer"),
                (12, EN, "https://example.com/designer"),
                (13, EN, "Licensed to thrill"),
                (14, EN, "https://example.com/my/font/license"),
                (16, EN, ""),
                (17, EN, ""),
                (19, EN, "Sam pull text"),
                (21, EN, "We Will Slant you"),
            ],
        ),
        // The same names under the keys of format 2, in a format 2 and in a format 3 file.
        ("glyphs2/TheBestNames.glyphs", "regular", &[(0, EN, "Copy!"), (9, EN, "Designed by me!"), (11, EN, "https://example.com/manufacturer")]),
        (
            "glyphs3/TheBestV2NamesInAV3File.glyphs",
            "regular",
            &[(0, EN, "Copy!"), (9, EN, "Designed by me!"), (11, EN, "https://example.com/manufacturer")],
        ),
        (
            "glyphs2/LongParamNames.glyphs",
            "regular",
            &[
                (3, EN, "legacy unique id"),
                (10, EN, "legacy description"),
                (13, EN, "legacy license"),
                (14, EN, "www.example.com/legacy"),
                (19, EN, "legacy sample text"),
            ],
        ),
        (
            "glyphs3/LightOriginNames.glyphs",
            "regular",
            &[
                (1, EN, "FamilyName Light"),
                (2, EN, "Regular"),
                (3, EN, "42.042;    ;FamilyName-Light"),
                (4, EN, "FamilyName Light"),
                (5, EN, "Version 42.042"),
                (6, EN, "FamilyName-Light"),
                (16, EN, "FamilyName"),
                (17, EN, "Light"),
            ],
        ),
        (
            "glyphs3/PreferableNames.glyphs",
            "bold",
            &[
                (1, EN, "FamilyName"),
                (4, EN, "Pref Family Name Pref Regular"),
                (16, EN, "Pref Family Name"),
                (17, EN, "Pref Regular"),
                (25, EN, "Name 25?!"),
            ],
        ),
        ("glyphs3/StaticBoldItalic.glyphs", "italic bold", &[(1, EN, "WghtVar"), (2, EN, "Bold Italic"), (16, EN, "")]),
        ("glyphs3/StaticThinItalic.glyphs", "italic", &[(1, EN, "Family Thin"), (2, EN, "Italic"), (17, EN, "Thin Italic")]),
        ("glyphs3/StaticBoldOblique.glyphs", "italic bold", &[(1, EN, "Family"), (2, EN, "Bold Italic")]),
        (
            "glyphs3/An-Italic.glyphs",
            "italic",
            &[
                (1, EN, "An Light"),
                (2, EN, "Italic"),
                (3, EN, "1.000;    ;An-LightItalic"),
                (4, EN, "An Light Italic"),
                (6, EN, "An-LightItalic"),
                (16, EN, "An"),
                (17, EN, "Light Italic"),
            ],
        ),
        ("glyphs3/VersionMajorMinor.glyphs", "regular", &[(5, EN, "Version 42.043")]),
        ("glyphs3/infinity.glyphs", "regular", &[(5, EN, "Version 0.000")]),
        ("glyphs3/EmptyName.glyphs", "regular", &[(1, EN, "EmptyName"), (7, EN, "")]),
        ("glyphs3/CustomParamRedefinition.glyphs", "regular", &[(9, EN, "Third Definition")]),
        ("glyphs3/NameTableEntry.glyphs", "regular", &[(16, EN, "Derp"), (16, 0x404, "粉圓")]),
        // No English value: the first one is also the font's own, and every language has its record.
        (
            "glyphs3/NoEnglishNames.glyphs",
            "regular",
            &[
                (0, EN, "Droit d'auteur français"),
                (0, 0x40C, "Droit d'auteur français"),
                (0, 0x407, "Deutsches Urheberrecht"),
                (0, 0x411, "日本の著作権"),
                (8, EN, "Produttore italiano"),
                (9, EN, "Concepteur français"),
            ],
        ),
        (
            "glyphs3/LocalizedNames.glyphs",
            "regular",
            &[
                (0, EN, "Copyright Default"),
                (0, 0x40C, "Droit d'auteur"),
                (0, 0x407, "Urheberrecht"),
                (1, EN, "LocalizedFont"),
                (1, 0x40C, "PoliceLocalisée"),
                (1, 0x407, "LokalisierteSchrift"),
                (1, 0x411, "ローカライズフォント"),
                (7, 0x40C, "LocalizedFont est une marque déposée"),
                (8, EN, "Manufacturer Name"),
                // Given twice: the last one counts.
                (8, 0x40C, "Fabricant"),
                (9, 0x411, "デザイナー名"),
                (13, 0x407, "Lizenziert unter der SIL Open Font License"),
                (19, 0x40C, "Portez ce vieux whisky"),
            ],
        ),
    ];
    let mut differences = Vec::new();
    for (file, bits, names) in cases {
        let info = info_at(&read(&dir, file), None);
        if style(&info) != *bits {
            differences.push((format!("{file}, style bits"), format!("{:?}, expected {bits:?}", style(&info))));
        }
        for (id, language, want) in *names {
            let got = name(&info, *id, *language);
            if got != *want {
                let case = if *language == EN { format!("{file}, name {id}") } else { format!("{file}, name {id} in {language:#x}") };
                differences.push((case, format!("{got:?}, expected {want:?}")));
            }
        }
    }
    finish(&differences, ACCEPTED_NAMES);
}

/// Differences from fontc's values, each with its reason.
const ACCEPTED_VALUES: &[(&str, &str)] = &[
    ("glyphs3/InvalidVendorID.glyphs, vendor", "four spaces are no vendor id, as in fontc 1.0.0 (docs/spec/40-compile.md, vendor id default)"),
    (
        "glyphs3/master_custom_params_override.glyphs, Unicode ranges",
        "a master's parameters take the place of the font's, as glyphsLib has it (docs/spec/40-compile.md § 4a)",
    ),
];

#[test]
fn values_and_metrics() {
    let Some(dir) = sources() else { return };
    let mut differences = Vec::new();
    let mut check = |file: &str, what: &str, got: String, want: &str| {
        if got != want {
            differences.push((format!("{file}, {what}"), format!("{got}, expected {want}")));
        }
    };
    let at = |file: &str| info_at(&read(&dir, file), None);
    let bits = |set: &Option<std::collections::BTreeSet<u32>>| format!("{:?}", set.iter().flatten().collect::<Vec<_>>());

    // Embedding: no parameter is bit 3; an empty list is 0; the UFO's long name counts too.
    for (file, want) in [
        ("glyphs3/infinity.glyphs", "0x8"),
        ("glyphs3/custom_param_disable.glyphs", "0x8"),
        ("glyphs3/fstype_0x0000.glyphs", "0x0"),
        ("glyphs3/fstype_0x0000_long_name.glyphs", "0x0"),
        ("glyphs3/fstype_0x0104.glyphs", "0x104"),
    ] {
        check(file, "fsType", format!("{:#x}", at(file).fs_type), want);
    }
    for (file, want) in [
        ("glyphs3/WghtVarPanose.glyphs", "[2, 0, 5, 3, 6, 0, 0, 2, 0, 3]"),
        ("glyphs3/WghtVarPanoseLong.glyphs", "[2, 0, 5, 3, 6, 0, 0, 2, 0, 3]"),
        ("glyphs3/WghtVarPanoseBoth.glyphs", "[2, 0, 5, 3, 6, 0, 0, 2, 0, 3]"),
        // The default master's over the font's.
        ("glyphs3/MultiplePanose.glyphs", "[2, 3, 4, 5, 6, 7, 8, 9, 10, 11]"),
    ] {
        check(file, "panose", format!("{:?}", at(file).panose.unwrap_or_default()), want);
    }
    for (file, want) in [
        ("glyphs3/TheBestNames.glyphs", "RODS"),
        ("glyphs3/MultipleVendorIDs.glyphs", "RGHT"),
        ("glyphs2/LongParamNames.glyphs", "DERP"),
        ("glyphs3/InvalidVendorID.glyphs", "    "),
    ] {
        check(file, "vendor", at(file).vendor.to_string(), want);
    }
    for (file, want) in [("glyphs3/FixedPitch.glyphs", "true"), ("glyphs3/FixedPitch2.glyphs", "true"), ("glyphs3/WghtVar.glyphs", "false")] {
        check(file, "fixed pitch", at(file).fixed_pitch.to_string(), want);
    }
    let file = "glyphs2/UnicodeRanges.glyphs";
    check(file, "Unicode ranges", bits(&at(file).unicode_ranges), "[8]");
    let file = "glyphs3/master_custom_params_override.glyphs";
    check(file, "Unicode ranges", bits(&at(file).unicode_ranges), "[0, 1, 2, 3, 5, 6, 15, 16, 29, 31, 33, 35, 38, 45]");
    check(file, "Use Typo Metrics", (at(file).selection.bits() & (1 << 7) != 0).to_string(), "true");
    let file = "glyphs2/WghtVar_OS2.glyphs";
    check(file, "code pages", bits(&at(file).code_pages), "[0, 1, 19, 63]");
    let flags = |file: &str| (at(file).selection.bits() >> 7) & 0b11;
    check(file, "Use Typo Metrics and WWS", flags(file).to_string(), "0");
    check("glyphs2/WghtVar.glyphs", "Use Typo Metrics and WWS", flags("glyphs2/WghtVar.glyphs").to_string(), "3");
    let file = "glyphs3/UnusualCustomParams.glyphs";
    let unusual = at(file);
    let m = &unusual.metrics;
    check(file, "smallest size, head flags", format!("{} {:#b}", unusual.lowest_rec_ppem, unusual.head_flags.bits()), "7 0b1011");
    check(file, "caret", format!("{} {} {}", m.caret_slope_rise, m.caret_slope_run, m.caret_offset), "1 5 2");

    // Metrics: the font's parameters, a master's in their place, and the defaults of the format.
    let line = |info: &Info| {
        let m = &info.metrics;
        format!(
            "heights {} {} {} {}; typo {} {} {}; win {} {}; hhea {} {} {}; strikeout {} {}; underline {} {}",
            m.ascender,
            m.descender,
            m.cap_height,
            m.x_height,
            m.typo_ascender,
            m.typo_descender,
            m.typo_line_gap,
            m.win_ascent,
            m.win_descent,
            m.hhea_ascender,
            m.hhea_descender,
            m.hhea_line_gap,
            m.strikeout_position,
            m.strikeout_size,
            m.underline_position,
            m.underline_thickness
        )
    };
    let file = "glyphs3/WghtVar.glyphs";
    check(
        file,
        "metrics",
        line(&at(file)),
        "heights 737 -42 702 501; typo 737 -42 421; win 1158 42; hhea 1158 -42 0; strikeout 301 50; underline -100 50",
    );
    let file = "glyphs3/GlobalMetrics_font_customParameters.glyphs";
    let font = read(&dir, file);
    let default = axes::origin(&font).map(|m| m.id.clone()).unwrap();
    for m in font.masters.iter().filter(|m| m.id == default || m.name == "Black") {
        let (label, want) = if m.id == default {
            ("the default master", "heights 800 -200 660 478; typo 950 -350 0; win 1185 420; hhea 950 -350 0; strikeout 287 40; underline -300 40")
        } else {
            ("Black", "heights 800 -200 650 500; typo 1000 -400 0; win 1185 420; hhea 1000 -400 0; strikeout 300 42; underline -300 42")
        };
        check(file, label, line(&info_at(&font, Some(&m.name))), want);
    }
    let heights = |file: &str| {
        let m = at(file).metrics;
        format!("{} {} {} {}", m.ascender, m.descender, m.cap_height, m.x_height)
    };
    check("glyphs3/ZeroMetrics.glyphs", "heights", heights("glyphs3/ZeroMetrics.glyphs"), "789 -200 0 0");
    check("glyphs3/WghtVar1290upem.glyphs", "heights", heights("glyphs3/WghtVar1290upem.glyphs"), "800 -200 700 500");
    let m = at("glyphs3/WghtVar1290upem.glyphs").metrics;
    check("glyphs3/WghtVar1290upem.glyphs", "underline", format!("{} {}", m.underline_position, m.underline_thickness), "-100 50");
    check("glyphs3/MVAR.glyphs", "win descent", at("glyphs3/MVAR.glyphs").metrics.win_descent.to_string(), "200");
    let file = "glyphs2/os2_longform_params.glyphs";
    let m = at(file).metrics;
    let sub = format!("{} {} {} {}", m.subscript_x_size, m.subscript_y_size, m.subscript_x_offset, m.subscript_y_offset);
    let sup = format!("{} {} {} {}", m.superscript_x_size, m.superscript_y_size, m.superscript_x_offset, m.superscript_y_offset);
    check(file, "subscript", sub, "700 650 -80 -75");
    check(file, "superscript", sup, "600 600 50 350");
    check(file, "strikeout", format!("{} {}", m.strikeout_position, m.strikeout_size), "300 50");
    finish(&differences, ACCEPTED_VALUES);
}

/// Masters at 50 and 150 with one glyph `A`; `light` and `bold`: its layers under each, each the
/// layer's id, its rule and its width.
fn alternates(light: &[(&str, &str, u32)], bold: &[(&str, &str, u32)]) -> Font {
    let layer = |master: &str, (id, rule, width): &(&str, &str, u32)| {
        let associated = if *id == master { String::new() } else { format!("associatedMasterId = {master};\n") };
        let attr = if rule.is_empty() { String::new() } else { format!("attr = {{axisRules = ({rule});}};\n") };
        format!(
            "{{\n{associated}{attr}layerId = {id};\nshapes = ({{closed = 1; nodes = ((0,0,l),({width},0,l),({width},700,l),(0,700,l));}});\nwidth = {width};\n}}"
        )
    };
    let layers: Vec<String> = light.iter().map(|l| layer("m0", l)).chain(bold.iter().map(|l| layer("m1", l))).collect();
    let text = format!(
        "{{\n.formatVersion = 3;\naxes = ({{name = Weight; tag = wght;}});\nfamilyName = Alternates;\n\
         fontMaster = ({{axesValues = (50); id = m0; name = Light;}}, {{axesValues = (150); id = m1; name = Bold;}});\n\
         glyphs = ({{glyphname = A; layers = ({}); unicode = 65;}});\nunitsPerEm = 1000;\n}}\n",
        layers.join(",\n")
    );
    glyphcraft_io_glyphs::read(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

/// The widths of `glyph` in each source of the designspace written for `font`; empty without it.
fn widths(written: &designspace::Written, glyph: &str) -> Vec<f64> {
    let back = designspace::read_sources(&written.document, &written.ufos).unwrap();
    let Some(g) = back.glyph(glyph) else { return Vec::new() };
    back.masters.iter().filter_map(|m| g.layer(&m.id)).map(|l| l.width).collect()
}

/// glyphsLib's `test_designspace_generation_reverse_bracket_layers` and `_blank_alternate_layers`.
#[test]
fn a_blank_alternate_layer_stands_for_its_master_in_a_designspace() {
    let from_100 = "{min = 100;}";
    let blank = "{}";
    // The two forms of one glyph: alternate layers alone, and a Bold master layer with the range.
    let plain = alternates(&[("m0", "", 210), ("a0", from_100, 220)], &[("m1", "", 230), ("a1", from_100, 240)]);
    let reversed = alternates(&[("m0", "", 210), ("a0", from_100, 220)], &[("m1", from_100, 240), ("a1", blank, 230)]);
    for (form, font) in [("plain", plain), ("reversed", reversed)] {
        let written = designspace::write(&font).unwrap();
        assert_eq!(written.document.matches("<rule ").count(), 1, "{form}: {}", written.document);
        assert!(written.document.contains("minimum=\"100\" maximum=\"150\""), "{form}: {}", written.document);
        assert_eq!(widths(&written, "A"), [210.0, 230.0], "{form}");
        assert_eq!(widths(&written, "A.BRACKET.varAlt01"), [220.0, 240.0], "{form}");
        // A static build of the Bold master draws the normal form.
        let bold = font.resolve(&Target::Master("m1".into())).unwrap();
        let a = bold.glyphs.iter().find(|g| g.name == "A").unwrap();
        assert_eq!(a.width, 230.0, "{form}");
    }
    // `[]` layers beside master layers without a range are drafts: no rule, the masters' drawings.
    let drafts = alternates(&[("a0", blank, 290), ("m0", blank, 210)], &[("a1", blank, 299), ("m1", blank, 230)]);
    let written = designspace::write(&drafts).unwrap();
    assert!(!written.document.contains("<rule "), "{}", written.document);
    assert_eq!(widths(&written, "A"), [210.0, 230.0]);
    assert!(widths(&written, "A.BRACKET.varAlt01").is_empty());
}
