//! The instancer against fontTools' own instancer tests (MIT, Copyright (c) 2019 Google LLC and
//! the fontTools authors): `Tests/varLib/instancer/{instancer,names}_test.py`,
//! `Tests/varLib/mutator_test.py` and their data files, at commit
//! 9d3adb44ed3ce295dd2f3ef78a2d4acb8f567efd. The `.ttx` and `.ttf` files are read from
//! `corpus/fonttools`; the tests that need them are skipped without it. The cases of
//! `solver_test.py` are in `solver.rs`, those of `InstantiateFeatureVariationsTest` in
//! `partial_tests.rs`.
//!
//! Left out: overlap removal (`OverlapMode.REMOVE`, a separate step here), `Mutator.ttx` and
//! `InterpolateTestCFF2VF.ttx` (the first needs a variable font built from masters, the second
//! holds side bearings the old mutator left stale), and `test_unknown_axis_value_format`'s
//! warning (nothing here logs).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::type_complexity)]

use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};

use read_fonts::tables::avar::Avar as ReadAvar;
use read_fonts::tables::hvar::Hvar as ReadHvar;
use write_fonts::tables::avar::{Avar, AxisValueMap, SegmentMaps};
use write_fonts::tables::fvar::{AxisInstanceArrays, Fvar as WriteFvar, VariationAxisRecord};
use write_fonts::types::{F2Dot14, Fixed, NameId, Tag as WTag};

use super::ivs::StoreDeltas;
use super::static_tables::u16_at;
use super::*;
use crate::normalize::{NormalizeOptions, normalize};
use crate::sfnt::Flavour;
use crate::ttx::{DumpOptions, ImportOptions, dump, import};

const WGHT: Tag = *b"wght";
const WDTH: Tag = *b"wdth";

/// fontTools' `Tests` folder in the corpus.
fn suite() -> Option<PathBuf> {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let dir = corpus.join("fonttools/Tests");
    if dir.join("varLib/instancer/data").is_dir() {
        return Some(dir);
    }
    eprintln!("skipped: no fontTools tests at {}", dir.display());
    None
}

fn text_of(root: &FsPath, path: &str) -> String {
    std::fs::read_to_string(root.join("varLib").join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn font_from(text: &str) -> SfntFont {
    import(SfntFont::new(Flavour::TrueType), text, &ImportOptions::default()).unwrap()
}

/// The font of `instancer/data/<name>.ttx` after each `(from, to)` of `edits` in its text.
fn edited(root: &FsPath, name: &str, edits: &[(&str, &str)]) -> SfntFont {
    let mut text = text_of(root, &format!("instancer/data/{name}.ttx"));
    for (from, to) in edits {
        assert!(text.contains(from), "{name} does not hold {from:?}");
        text = text.replace(from, to);
    }
    font_from(&text)
}

fn open(root: &FsPath, name: &str) -> SfntFont {
    edited(root, name, &[])
}

/// The elements right under the root of a TTX text, by name, as lines. Comments, blank lines and
/// what changes with every save (checksum and dates) are left out.
fn sections(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        plain.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, after)| after);
    }
    plain.push_str(rest);
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in plain.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        if current.is_none()
            && let Some(rest) = line.strip_prefix("  <")
            && rest.starts_with(|c: char| c.is_ascii_alphanumeric())
        {
            current = Some(rest.split([' ', '>', '/']).next().unwrap_or_default().to_string());
        }
        let Some(name) = &current else { continue };
        if !["<checkSumAdjustment ", "<modified ", "<created "].iter().any(|t| line.trim_start().starts_with(t)) {
            out.entry(name.clone()).or_default().push(line.to_string());
        }
        if line == format!("  </{name}>") || (line.starts_with(&format!("  <{name}")) && line.ends_with("/>")) {
            current = None;
        }
    }
    out
}

fn dumped(font: &SfntFont) -> BTreeMap<String, Vec<String>> {
    sections(&dump(font, &DumpOptions::default()).unwrap())
}

/// Table `name` of `font` as TTX text.
fn table(font: &SfntFont, name: &str) -> String {
    dumped(font).get(name).map(|lines| lines.join("\n")).unwrap_or_else(|| panic!("no {name} table"))
}

/// The tables that differ, each with the first lines that do. Tables only one side has count
/// when `whole`; without it only those of `theirs` are compared.
fn differences(theirs: &BTreeMap<String, Vec<String>>, ours: &BTreeMap<String, Vec<String>>, whole: bool) -> Vec<(String, String)> {
    let extra = ours.keys().filter(|name| whole && !theirs.contains_key(*name));
    let mut out = Vec::new();
    for name in theirs.keys().chain(extra) {
        let detail = match (theirs.get(name), ours.get(name)) {
            (a, b) if a == b => continue,
            (Some(a), Some(b)) => {
                let at = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
                format!("line {at}: expected {:?}, got {:?} ({} and {} lines)", a.get(at), b.get(at), a.len(), b.len())
            }
            (Some(_), None) => "missing".to_string(),
            _ => "not in the reference's result".to_string(),
        };
        out.push((name.clone(), detail));
    }
    out
}

fn options(limits: &[(Tag, AxisLimit)]) -> InstanceOptions {
    InstanceOptions { limits: limits.to_vec(), ..InstanceOptions::default() }
}

fn pins(location: &[(Tag, f64)]) -> InstanceOptions {
    options(&location.iter().map(|(t, v)| (*t, AxisLimit::Pin(*v))).collect::<Vec<_>>())
}

fn span(min: f64, max: f64) -> AxisLimit {
    AxisLimit::Range { min, default: None, max }
}

/// The user value the font maps to `v`, a coordinate after `avar`.
fn user_value(font: &SfntFont, tag: Tag, v: f64) -> f64 {
    let mapped = variations::map_coordinates(font, &[vec![(tag, v)]], Space::Mapped).unwrap();
    mapped[0].user.iter().find(|(t, _)| *t == tag).unwrap().1
}

/// Each case: a label, the input, the expected dump, the location, whether the overlap flags are
/// set, and whether the expected file holds the whole font.
type Case = (&'static str, &'static str, &'static str, &'static [(Tag, f64)], bool, bool);

const STATIC: [Case; 12] = [
    ("two axes 100,100", "PartialInstancerTest2-VF", "PartialInstancerTest2-VF-instance-100,100", &[(WGHT, 100.0), (WDTH, 100.0)], true, true),
    ("two axes 100,62.5", "PartialInstancerTest2-VF", "PartialInstancerTest2-VF-instance-100,62.5", &[(WGHT, 100.0), (WDTH, 62.5)], true, true),
    ("two axes 400,100", "PartialInstancerTest2-VF", "PartialInstancerTest2-VF-instance-400,100", &[(WGHT, 400.0), (WDTH, 100.0)], true, true),
    ("two axes 400,62.5", "PartialInstancerTest2-VF", "PartialInstancerTest2-VF-instance-400,62.5", &[(WGHT, 400.0), (WDTH, 62.5)], true, true),
    ("two axes 900,100", "PartialInstancerTest2-VF", "PartialInstancerTest2-VF-instance-900,100", &[(WGHT, 900.0), (WDTH, 100.0)], true, true),
    ("two axes 900,62.5", "PartialInstancerTest2-VF", "PartialInstancerTest2-VF-instance-900,62.5", &[(WGHT, 900.0), (WDTH, 62.5)], true, true),
    ("overlap flags kept", "PartialInstancerTest3-VF", "PartialInstancerTest3-VF-instance-400-no-overlap-flags", &[(WGHT, 400.0)], false, true),
    ("single adjustment", "SinglePos", "SinglePos-VF-instance-280,18", &[(WGHT, 280.0), (*b"opsz", 18.0)], true, true),
    ("CFF2 1", "CFF2Instancer-VF-1", "CFF2Instancer-VF-1-instance-400", &[(WGHT, 400.0)], true, true),
    ("CFF2 3", "CFF2Instancer-VF-3", "CFF2Instancer-VF-3-instance-400", &[(WGHT, 400.0)], true, true),
    ("mutator, inferred deltas", "Mutator_IUP", "Mutator_IUP-instance", &[(WDTH, 80.0), (*b"ASCN", 628.0)], true, false),
    ("mutator, GETVARIATION", "Mutator_Getvar", "Mutator_Getvar-instance", &[(WDTH, 80.0), (*b"ASCN", 628.0)], true, false),
];

const NEWER_ROUNDING: &str = "the port follows fontTools 4.69, which rounds the coordinates blends lead to and not each delta";
const MUTATOR_WIDTH: &str = "the old mutator leaves xAvgCharWidth; the instancer recalculates it";
const MUTATOR_FPGM: &str = "the old mutator adds an instruction definition that answers GETVARIATION; the instancer does not";
/// Accepted only where the layout rules are the same by value.
const PAIR_CLASSES: &str = "the reference aligns pair classes again, so the first class with glyphs becomes class 0; the classes stay as they were";

/// Differences from the expected dumps we keep: case, table, why.
const ACCEPTED: [(&str, &str, &str); 16] = [
    ("two axes 100,100", "GPOS", PAIR_CLASSES),
    ("two axes 100,62.5", "GPOS", PAIR_CLASSES),
    ("two axes 400,100", "GPOS", PAIR_CLASSES),
    ("two axes 400,62.5", "GPOS", PAIR_CLASSES),
    ("two axes 900,100", "GPOS", PAIR_CLASSES),
    ("two axes 900,62.5", "GPOS", PAIR_CLASSES),
    ("CFF2 1", "CFF2", NEWER_ROUNDING),
    ("CFF2 1", "head", NEWER_ROUNDING),
    ("CFF2 1", "hhea", NEWER_ROUNDING),
    ("CFF2 3", "CFF2", NEWER_ROUNDING),
    ("CFF2 3", "head", NEWER_ROUNDING),
    ("CFF2 3", "vhea", NEWER_ROUNDING),
    ("mutator, inferred deltas", "OS_2", MUTATOR_WIDTH),
    ("mutator, GETVARIATION", "OS_2", MUTATOR_WIDTH),
    ("mutator, GETVARIATION", "fpgm", MUTATOR_FPGM),
    ("mutator, GETVARIATION", "maxp", MUTATOR_FPGM),
];

#[test]
fn static_instances_match_the_expected_dumps_of_the_reference() {
    let Some(root) = suite() else { return };
    let mut found: Vec<(&str, String, String)> = Vec::new();
    for (label, input, expected, location, overlap_flags, whole) in STATIC {
        let (source, result) = match input {
            "Mutator_IUP" => (format!("data/master_ttx_varfont_ttf/{input}.ttx"), format!("data/test_results/{expected}.ttx")),
            "Mutator_Getvar" => (format!("data/master_ttx_getvar_ttf/{input}.ttx"), format!("data/test_results/{expected}.ttx")),
            _ => (format!("instancer/data/{input}.ttx"), format!("instancer/data/test_results/{expected}.ttx")),
        };
        let font = font_from(&text_of(&root, &source));
        let expected_text = text_of(&root, &result);
        let theirs = sections(&expected_text);
        assert!(!theirs.is_empty(), "{label}: nothing to compare");
        let mut record = |made: Result<SfntFont>, how: &str| match made.and_then(|f| Ok((dump(&f, &DumpOptions::default())?, f))) {
            Ok((text, made)) => {
                for (name, detail) in differences(&theirs, &sections(&text), whole) {
                    if name == "GPOS" {
                        let rules = |f: &SfntFont| normalize(f, &NormalizeOptions::default()).unwrap();
                        let (wanted, got) = (rules(&font_from(&expected_text)), rules(&made));
                        assert!(wanted.lines().count() > 2, "{label}: no rules to compare: {wanted}");
                        assert_eq!(got, wanted, "{label}, GPOS rules, {how}");
                    }
                    found.push((label, name, format!("{how}: {detail}")));
                }
            }
            Err(e) => found.push((label, "all".into(), format!("{how}: {e}"))),
        };
        record(instantiate(&font, &InstanceOptions { overlap_flags, ..pins(location) }), "at once");
        if let [first, second] = location {
            let one_left = instantiate(&font, &InstanceOptions { overlap_flags, ..pins(&[*first]) });
            record(one_left.and_then(|f| instantiate(&f, &InstanceOptions { overlap_flags, ..pins(&[*second]) })), "axis by axis");
        }
    }
    let accepted = |case: &str, table: &str| ACCEPTED.iter().any(|(c, t, _)| *c == case && *t == table);
    let new: Vec<String> = found.iter().filter(|(c, t, _)| !accepted(c, t)).map(|(c, t, d)| format!("{c}, {t}, {d}")).collect();
    let gone: Vec<&(&str, &str, &str)> = ACCEPTED.iter().filter(|(c, t, _)| !found.iter().any(|(fc, ft, _)| fc == c && ft == t)).collect();
    assert!(new.is_empty(), "{} differences:\n{}", new.len(), new.join("\n"));
    assert!(gone.is_empty(), "accepted differences that are gone: {gone:?}");
}

/// The delta `HVAR` gives every advance at a normalised location.
fn advance_deltas(font: &SfntFont, coords: &[f64]) -> Vec<f64> {
    let data = font.get(*b"HVAR").unwrap();
    let hvar = ReadHvar::read(FontData::new(data)).unwrap();
    let offset = (usize::from(u16_at(data, 4).unwrap()) << 16) | usize::from(u16_at(data, 6).unwrap());
    let deltas = StoreDeltas::read(data, offset, coords).unwrap();
    let mapping = hvar.advance_width_mapping().map(|m| m.unwrap());
    let glyphs = u16_at(font.get(*b"maxp").unwrap(), 4).unwrap();
    (0..glyphs)
        .map(|g| match &mapping {
            Some(m) => {
                let i = m.get(u32::from(g)).unwrap();
                deltas.get(i.outer, i.inner)
            }
            None => deltas.get(0, g),
        })
        .collect()
}

#[test]
fn partial_instances_match_the_expected_dumps_of_the_reference() {
    let Some(root) = suite() else { return };
    let expected = |name: &str| text_of(&root, &format!("instancer/data/test_results/{name}.ttx"));
    // The variation stores keep their layout here, so they are compared by value.
    let compare = |name: &str, partial: &SfntFont, by_value: &[&str]| {
        let mut theirs = sections(&expected(name));
        let mut ours = dumped(partial);
        for t in by_value {
            assert_eq!(theirs.remove(*t).is_some(), ours.remove(*t).is_some(), "{name}: {t}");
        }
        let wrong = differences(&theirs, &ours, true);
        assert!(wrong.is_empty(), "{name}: {wrong:#?}");
    };

    // Deltas rounded before the inferred ones are left out (fontTools issue 3634).
    let limits = [(WGHT, AxisLimit::Range { min: 401.0, default: Some(401.0), max: 900.0 })];
    let partial = instantiate(&open(&root, "3634-VF"), &options(&limits)).unwrap();
    compare("3634-VF-partial", &partial, &["HVAR"]);
    let reference = font_from(&expected("3634-VF-partial"));
    for at in [0.0, 0.5, 1.0] {
        assert_eq!(advance_deltas(&partial, &[at]), advance_deltas(&reference, &[at]), "at {at}");
    }

    // CFF2 with a width axis left. The blends differ from the file by the rounding of
    // [`NEWER_ROUNDING`].
    let partial = instantiate(&open(&root, "CFF2Instancer-VF-2"), &pins(&[(WGHT, 400.0)])).unwrap();
    compare("CFF2Instancer-VF-2-instance-400", &partial, &["HVAR", "CFF2"]);
    let reference = font_from(&expected("CFF2Instancer-VF-2-instance-400"));
    for at in [0.0, 0.5, 1.0] {
        assert_eq!(advance_deltas(&partial, &[at]), advance_deltas(&reference, &[at]), "at {at}");
    }
}

#[test]
fn what_an_axis_leaves_in_hvar_matches_the_reference_tests() {
    let Some(root) = suite() else { return };
    let font = open(&root, "PartialInstancerTest-VF");
    // The pinned axis and value; the other axis's coordinate; the hyphen's delta there.
    for (axis, value, at, expected) in [
        (WGHT, 100.0, -1.0, -59.0),
        (WGHT, 400.0, -1.0, -48.0),
        (WGHT, 900.0, -1.0, 7.0),
        (WDTH, 70.0, -1.0, -11.0),
        (WDTH, 70.0, 0.6099854, 31.0),
        (WDTH, 70.0, 1.0, 51.0),
        (WDTH, 100.0, 1.0, -4.0),
        (WDTH, 100.0, 0.6099854, 0.0),
    ] {
        let partial = instantiate(&font, &pins(&[(axis, value)])).unwrap();
        let deltas = advance_deltas(&partial, &[quantize(at)]);
        assert_eq!(deltas, [0.0, expected, 0.0, deltas[3]], "{} {value} at {at}", tag_str(axis));
    }
}

fn i16s(font: &SfntFont, tag: &[u8; 4], at: &[usize]) -> Vec<i16> {
    at.iter().map(|a| u16_at(font.get(*tag).unwrap(), *a).unwrap() as i16).collect()
}

#[test]
fn cvt_and_mvar_values_match_the_reference_tests() {
    let Some(root) = suite() else { return };
    let font = open(&root, "PartialInstancerTest-VF");
    let at = |location: &[(Tag, f64)]| {
        let user: Vec<(Tag, f64)> = location.iter().map(|(t, v)| (*t, user_value(&font, *t, *v))).collect();
        instantiate(&font, &pins(&user)).unwrap()
    };
    // Coordinates after `avar`, as the reference's tests give them, and the control values.
    for (location, expected) in [
        (vec![(WGHT, -1.0)], [500, -400, 150, 250]),
        (vec![(WDTH, -1.0)], [500, -400, 180, 200]),
        (vec![(WGHT, -0.5)], [500, -400, 165, 250]),
        (vec![(WDTH, -0.3)], [500, -400, 180, 235]),
        (vec![(WGHT, -0.5), (WDTH, -0.5)], [500, -400, 165, 225]),
    ] {
        let out = at(&location);
        assert_eq!(i16s(&out, b"cvt ", &[0, 2, 4, 6]), expected, "{location:?}");
        assert_eq!(out.get(*b"cvar").is_some(), location.len() == 1, "{location:?}");
    }
    // `strs`, `undo`, `unds`, `xhgt` and `hasc`.
    let metrics = |f: &SfntFont| [i16s(f, b"OS/2", &[26]), i16s(f, b"post", &[8, 10]), i16s(f, b"OS/2", &[86, 68])].concat();
    let one = |t: Tag, v: f64| vec![(t, v)];
    let two = |w: f64, d: f64| vec![(WGHT, w), (WDTH, d)];
    for (location, expected) in [
        (one(WGHT, 1.0), [100, -200, 150, 530]),
        (one(WGHT, 0.5), [75, -150, 100, 515]),
        (one(WGHT, 0.0), [50, -100, 50, 500]),
        (one(WDTH, -1.0), [20, -100, 50, 500]),
        (one(WDTH, -0.5), [35, -100, 50, 500]),
        (one(WDTH, 0.0), [50, -100, 50, 500]),
    ] {
        assert_eq!(metrics(&at(&location))[..4], expected, "{location:?}");
    }
    for (location, expected, ascender) in [
        (two(1.0, 0.0), [100, -200, 150], 1100),
        (two(0.0, -1.0), [20, -100, 50], 1000),
        (two(0.5, -0.5), [55, -145, 95], 1050),
        (two(1.0, -1.0), [50, -180, 130], 1100),
    ] {
        let out = at(&location);
        assert_eq!(metrics(&out)[..3], expected, "{location:?}");
        assert_eq!(metrics(&out)[4], ascender, "{location:?}");
        assert!(out.get(*b"MVAR").is_none());
        // `hhea` agreed with `OS/2`, so it follows.
        assert_eq!(i16s(&out, b"hhea", &[4, 6, 8]), i16s(&out, b"OS/2", &[68, 70, 72]), "{location:?}");
    }
    // Where they disagreed before, `hhea` stays.
    let apart = edited(&root, "PartialInstancerTest-VF", &[(r#"<sTypoLineGap value="0"/>"#, r#"<sTypoLineGap value="200"/>"#)]);
    let out = instantiate(&apart, &pins(&[(WGHT, 900.0), (WDTH, 100.0)])).unwrap();
    assert_eq!((i16s(&out, b"OS/2", &[68]), i16s(&out, b"hhea", &[4, 8])), (vec![1100], vec![1000, 0]));
}

#[test]
fn a_kerning_device_without_a_value_leaves_the_value_alone() {
    let Some(root) = suite() else { return };
    let font = open(&root, "PartialInstancerTest4-VF");
    let gpos = table(&instantiate(&font, &pins(&[(WGHT, 550.0)])).unwrap(), "GPOS");
    assert!(gpos.contains(r#"<ValueFormat1 value="4"/>"#) && gpos.contains(r#"<Value1 XAdvance="-25"/>"#), "{gpos}");
}

/// The name IDs of the `STAT` axis values, in table order.
fn stat_names(font: &SfntFont) -> Vec<u16> {
    let stat = table(font, "STAT");
    stat.split("<ValueNameID value=\"").skip(1).map(|t| t.split('"').next().unwrap().parse().unwrap()).collect()
}

/// `text` from the first `from` to the `to` after it, both included.
fn cut<'t>(text: &'t str, from: &str, to: &str) -> &'t str {
    let rest = text.get(text.find(from).unwrap()..).unwrap();
    rest.get(..rest.find(to).unwrap() + to.len()).unwrap()
}

#[test]
fn stat_axis_values_follow_the_limits_as_in_the_reference_tests() {
    let Some(root) = suite() else { return };
    let font = open(&root, "PartialInstancerTest-VF");
    let stat_of = |f: &SfntFont, limits: &[(Tag, AxisLimit)]| stat_names(&instantiate(f, &options(limits)).unwrap());
    assert_eq!(stat_of(&font, &[(WGHT, AxisLimit::Pin(400.0))]), [261, 279, 295, 297]);
    assert_eq!(stat_of(&font, &[(WDTH, AxisLimit::Pin(100.0))]), [258, 261, 262, 266, 295, 297]);
    let second = open(&root, "PartialInstancerTest2-VF");
    assert_eq!(stat_of(&second, &[(WGHT, span(400.0, 500.0)), (WDTH, span(75.0, 100.0))]), [261, 262, 261, 270, 279]);

    // A value of format 4 goes when either of its axes leaves its range.
    let combined = r#"<AxisValue index="13" Format="4"><Flags value="0"/><ValueNameID value="290"/>
        <AxisValueRecord index="0"><AxisIndex value="0"/><Value value="575.0"/></AxisValueRecord>
        <AxisValueRecord index="1"><AxisIndex value="1"/><Value value="90.0"/></AxisValueRecord></AxisValue></AxisValueArray>"#;
    let four = edited(&root, "PartialInstancerTest2-VF", &[("</AxisValueArray>", combined)]);
    assert!(stat_of(&four, &[(WGHT, span(100.0, 600.0))]).contains(&290));
    assert!(!stat_of(&four, &[(WDTH, span(62.5, 87.5))]).contains(&290));
    assert!(!stat_of(&four, &[(WGHT, span(100.0, 500.0))]).contains(&290));

    // A value of a format nobody knows stays.
    let mut unknown = font.clone();
    let mut stat = font.get(*b"STAT").unwrap().to_vec();
    let values = usize::from(u16_at(&stat, 16).unwrap());
    let first = values + usize::from(u16_at(&stat, values).unwrap());
    stat[first..first + 2].copy_from_slice(&5u16.to_be_bytes());
    unknown.insert(*b"STAT", stat);
    let out = instantiate(&unknown, &pins(&[(WGHT, 400.0)])).unwrap();
    assert_eq!(u16_at(out.get(*b"STAT").unwrap(), 12), Some(5), "the unknown value and the four that hold");

    // Without axis values, and without design axes, the table stays as it is.
    let text = text_of(&root, "instancer/data/PartialInstancerTest-VF.ttx");
    let no_values = text.replace(cut(&text, "<AxisValueArray>", "</AxisValueArray>"), "");
    let empty = r#"<STAT><Version value="0x00010001"/><DesignAxisRecordSize value="8"/><ElidedFallbackNameID value="2"/></STAT>"#;
    let no_axes = text.replace(cut(&text, "<STAT>", "</STAT>"), empty);
    for bare in [font_from(&no_values), font_from(&no_axes)] {
        let out = instantiate(&bare, &pins(&[(WGHT, 100.0)])).unwrap();
        assert_eq!(out.get(*b"STAT"), bare.get(*b"STAT"));
    }
}

/// The Windows name `id` in `language`.
fn name(font: &SfntFont, id: u16, language: u16) -> Option<String> {
    let table = Name::read(FontData::new(font.get(*b"name").unwrap())).unwrap();
    let found = table.name_record().iter().find(|r| r.platform_id() == 3 && r.language_id() == language && r.name_id().to_u16() == id)?;
    Some(found.string(table.string_data()).unwrap().chars().collect())
}

/// `font` with its names updated for `location`, axes left out at their default.
fn renamed(font: &SfntFont, location: &[(Tag, f64)]) -> Result<SfntFont> {
    let axes = variations::fvar_axes(font)?;
    let at: Vec<(Tag, f64)> = axes.iter().map(|a| (a.tag, location.iter().find(|(t, _)| *t == a.tag).map_or(a.default, |(_, v)| *v))).collect();
    let mut out = font.clone();
    names::update_name_table(&mut out, &at)?;
    Ok(out)
}

/// Names 1, 2, 16 and 17 of `font` in `language`.
fn style_names(font: &SfntFont, language: u16) -> [Option<String>; 4] {
    [1, 2, 16, 17].map(|id| name(font, id, language))
}

fn some(list: [&str; 4]) -> [Option<String>; 4] {
    list.map(|s| (!s.is_empty()).then(|| s.to_string()))
}

const ENGLISH: u16 = 0x409;
const FAMILY: &str = "Test Variable Font";

#[test]
fn updated_names_match_the_reference_tests() {
    let Some(root) = suite() else { return };
    let font = open(&root, "PartialInstancerTest-VF");
    for (location, family, style, typographic) in [
        (vec![(WGHT, 400.0)], FAMILY, "Regular", ""),
        (vec![(WGHT, 400.0), (WDTH, 100.0)], FAMILY, "Regular", ""),
        (vec![(WGHT, 900.0)], "Test Variable Font Black", "Black", "Black"),
        (vec![(WGHT, 100.0)], "Test Variable Font Thin", "Thin", "Thin"),
        (vec![(WGHT, 100.0), (WDTH, 79.0)], "Test Variable Font Thin Condensed", "ThinCondensed", "Thin Condensed"),
        (vec![(WGHT, 400.0), (WDTH, 79.0)], "Test Variable Font Condensed", "Condensed", "Condensed"),
        (vec![(WGHT, 500.0)], "Test Variable Font Medium", "Medium", "Medium"),
    ] {
        let out = renamed(&font, &location).unwrap();
        let parent = if typographic.is_empty() { "" } else { FAMILY };
        assert_eq!(style_names(&out, ENGLISH), some([family, "Regular", parent, typographic]), "{location:?}");
        assert_eq!(name(&out, 3, ENGLISH), Some(format!("2.001;GOOG;TestVariableFont-{style}")), "{location:?}");
        assert_eq!(name(&out, 6, ENGLISH), Some(format!("TestVariableFont-{style}")), "{location:?}");
    }
    // A limited weight range that leaves the old default out takes its new default's name.
    let limits = options(&[(WGHT, span(500.0, 900.0))]);
    let out = instantiate(&font, &InstanceOptions { update_names: true, ..limits }).unwrap();
    assert_eq!(name(&out, 17, ENGLISH).as_deref(), Some("Medium"));

    // The style of a font named Bold becomes Regular in a style outside the four.
    let regular = "platformID=\"3\" platEncID=\"1\" langID=\"0x409\">\n      Regular\n    </namerecord>\n    <namerecord nameID=\"3\"";
    let bold = edited(&root, "PartialInstancerTest-VF", &[(regular, &regular.replace("Regular", "Bold"))]);
    assert_eq!(name(&bold, 2, ENGLISH).as_deref(), Some("Bold"));
    assert_eq!(style_names(&renamed(&bold, &[(WGHT, 100.0)]).unwrap(), ENGLISH), some(["Test Variable Font Thin", "Regular", FAMILY, "Thin"]));
}

#[test]
fn updated_names_follow_languages_italics_combined_and_elided_values() {
    let Some(root) = suite() else { return };
    let first = r#"<namerecord nameID="1" platformID="3" platEncID="1" langID="0x409">"#;
    let czech: String = [(1, FAMILY), (2, "Normal"), (261, "Normal"), (266, "Negreta"), (279, "Zhuštěné")]
        .iter()
        .map(|(id, s)| format!("<namerecord nameID=\"{id}\" platformID=\"3\" platEncID=\"1\" langID=\"0x405\">\n      {s}\n    </namerecord>\n    "))
        .collect();
    let font = edited(&root, "PartialInstancerTest-VF", &[(first, &format!("{czech}{first}"))]);
    // Without a value named Regular, Italic, Bold or Bold Italic name 2 is Regular in every language. The
    // reference's test lists Normal here but skips the comparison; `updateNameTable` writes Regular.
    for (location, expected) in [
        (vec![(WGHT, 400.0)], [FAMILY, "Normal", "", ""]),
        (vec![(WGHT, 900.0)], ["Test Variable Font Negreta", "Regular", FAMILY, "Negreta"]),
        (vec![(WGHT, 900.0), (WDTH, 79.0)], ["Test Variable Font Negreta Zhuštěné", "Regular", FAMILY, "Negreta Zhuštěné"]),
    ] {
        assert_eq!(style_names(&renamed(&font, &location).unwrap(), 0x405), some(expected), "{location:?}");
    }

    // The value at ital 0 named Italic and shown.
    let upright = "<Flags value=\"2\"/>\n        <ValueNameID value=\"295\"/>";
    let italic = edited(&root, "PartialInstancerTest-VF", &[(upright, "<Flags value=\"0\"/>\n        <ValueNameID value=\"294\"/>")]);
    for (location, expected, ps) in [
        (vec![(WGHT, 400.0)], [FAMILY, "Italic", "", ""], "TestVariableFont-Italic"),
        (
            vec![(WGHT, 900.0), (WDTH, 79.0)],
            ["Test Variable Font Black Condensed", "Italic", FAMILY, "Black Condensed Italic"],
            "TestVariableFont-BlackCondensedItalic",
        ),
    ] {
        let out = renamed(&italic, &location).unwrap();
        assert_eq!(style_names(&out, ENGLISH), some(expected), "{location:?}");
        assert_eq!(name(&out, 6, ENGLISH).as_deref(), Some(ps));
    }

    // A value of format 4 on both axes wins over the ones of each.
    let combined = r#"<AxisValue index="7" Format="4"><Flags value="0"/><ValueNameID value="290"/>
        <AxisValueRecord index="0"><AxisIndex value="0"/><Value value="900.0"/></AxisValueRecord>
        <AxisValueRecord index="1"><AxisIndex value="1"/><Value value="79.0"/></AxisValueRecord></AxisValue></AxisValueArray>"#;
    let four = edited(&root, "PartialInstancerTest-VF", &[("</AxisValueArray>", combined), ("ExtraCondensed SemiBold", "Dominant Value")]);
    assert_eq!(
        style_names(&renamed(&four, &[(WGHT, 900.0), (WDTH, 79.0)]).unwrap(), ENGLISH),
        some(["Test Variable Font Dominant Value", "Regular", FAMILY, "Dominant Value"])
    );

    // Every value elided: the fallback name, here Black, is the typographic style.
    let fallback = [("<ElidedFallbackNameID value=\"2\"/>", "<ElidedFallbackNameID value=\"266\"/>")];
    let elided = renamed(&edited(&root, "PartialInstancerTest-VF", &fallback), &[(WGHT, 400.0)]).unwrap();
    assert_eq!((name(&elided, 2, ENGLISH).as_deref(), name(&elided, 17, ENGLISH).as_deref()), (Some("Regular"), Some("Black")));
}

#[test]
fn names_are_not_updated_where_stat_has_no_value() {
    let Some(root) = suite() else { return };
    let font = open(&root, "PartialInstancerTest-VF");
    let refused = |f: &SfntFont, at: &[(Tag, f64)]| match instantiate(f, &InstanceOptions { update_names: true, ..pins(at) }) {
        Err(TablesError::BadOptions(m)) => m,
        other => panic!("{other:?}"),
    };
    assert!(refused(&font, &[(WGHT, 200.0)]).contains("wght 200"));
    assert!(refused(&font, &[(WGHT, 400.0), (WDTH, 90.0)]).contains("wdth 90"));
    let mut without = font.clone();
    without.remove(*b"STAT");
    assert!(refused(&without, &[(WGHT, 400.0)]).contains("STAT"));
    // Without values on the width axis its location does not matter.
    let text = text_of(&root, "instancer/data/PartialInstancerTest-VF.ttx");
    let condensed = cut(&text, "<AxisValue index=\"4\"", "</AxisValue>").to_string();
    let normal = cut(&text, "<AxisValue index=\"6\"", "</AxisValue>").to_string();
    let weights = font_from(&text.replace(&condensed, "").replace(&normal, ""));
    let out = instantiate(&weights, &InstanceOptions { update_names: true, ..pins(&[(WGHT, 400.0), (WDTH, 90.0)]) }).unwrap();
    assert_eq!(style_names(&out, ENGLISH), some([FAMILY, "Regular", "", ""]));
}

#[test]
fn style_bits_follow_the_updated_names() {
    let Some(root) = suite() else { return };
    let plain = open(&root, "STATInstancerTest");
    // The same font with a bold default and the Condensed bit: only the two style bits move.
    let bold = edited(&root, "STATInstancerTest", &[(r#"<macStyle value="00000000 00000000"/>"#, r#"<macStyle value="00000000 00100001"/>"#)]);
    let instances = named_instances(&plain).unwrap();
    assert!(!instances.is_empty());
    for instance in instances {
        let at = |t: &Tag| instance.coordinates.iter().find(|(a, _)| a == t).unwrap().1;
        let (style, mac, selection) = match (at(b"ital") != 0.0, at(&WGHT) == 700.0) {
            (false, false) => ("Regular", 0b00, 0b100_0000),
            (false, true) => ("Bold", 0b01, 0b010_0000),
            (true, false) => ("Italic", 0b10, 0b000_0001),
            (true, true) => ("Bold Italic", 0b11, 0b010_0001),
        };
        for (font, other_bits) in [(&plain, 0), (&bold, 0b10_0000)] {
            let out = instantiate(font, &InstanceOptions { update_names: true, ..pins(&instance.coordinates) }).unwrap();
            assert_eq!(name(&out, 2, ENGLISH).as_deref(), Some(style), "{:?}", instance.coordinates);
            assert_eq!(i16s(&out, b"head", &[44]), [mac | other_bits], "{:?}", instance.coordinates);
            assert_eq!(i16s(&out, b"OS/2", &[62])[0] & 0b110_0001, selection, "{:?}", instance.coordinates);
        }
    }
}

// ---------- avar ----------

/// The two segment maps of the reference's tests, from Noto Sans.
const WGHT_MAP: [(f64, f64); 9] =
    [(-1.0, -1.0), (-0.6667, -0.7969), (-0.3333, -0.5), (0.0, 0.0), (0.2, 0.18), (0.4, 0.38), (0.6, 0.61), (0.8, 0.79), (1.0, 1.0)];
const WDTH_MAP: [(f64, f64); 5] = [(-1.0, -1.0), (-0.6667, -0.7), (-0.3333, -0.36664), (0.0, 0.0), (1.0, 1.0)];

/// A font of `fvar` (wght 100–400–900, wdth 62.5–100–100) and `avar` alone.
fn mapped_font(wght: &[(f64, f64)], wdth: &[(f64, f64)]) -> SfntFont {
    let axis = |tag: Tag, min: f64, default: f64, max: f64| {
        VariationAxisRecord::new(WTag::new(&tag), Fixed::from_f64(min), Fixed::from_f64(default), Fixed::from_f64(max), 0, NameId::new(256))
    };
    let fvar = WriteFvar::new(AxisInstanceArrays::new(vec![axis(WGHT, 100.0, 400.0, 900.0), axis(WDTH, 62.5, 100.0, 100.0)], Vec::new()));
    let maps = [wght, wdth].map(|m| SegmentMaps::new(m.iter().map(|(a, b)| AxisValueMap::new(f2(*a), f2(*b))).collect()));
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(*b"fvar", write_fonts::dump_table(&fvar).unwrap());
    font.insert(*b"avar", write_fonts::dump_table(&Avar::new(maps.to_vec())).unwrap());
    font
}

fn f2(v: f64) -> F2Dot14 {
    F2Dot14::from_bits((quantize(v) * 16384.0) as i16)
}

/// The segment maps of the font's `avar` table in F2Dot14 units, one per axis.
fn segments(font: &SfntFont) -> Vec<Vec<(i16, i16)>> {
    let avar = ReadAvar::read(FontData::new(font.get(*b"avar").unwrap())).unwrap();
    avar.axis_segment_maps()
        .iter()
        .map(|m| m.unwrap().axis_value_maps().iter().map(|p| (p.from_coordinate().to_bits(), p.to_coordinate().to_bits())).collect())
        .collect()
}

fn bits(map: &[(f64, f64)]) -> Vec<(i16, i16)> {
    map.iter().map(|(a, b)| (f2(*a).to_bits(), f2(*b).to_bits())).collect()
}

#[test]
fn limited_avar_maps_match_the_reference_tests() {
    let font = mapped_font(&WGHT_MAP, &WDTH_MAP);
    let (wght, wdth) = (WGHT_MAP.to_vec(), WDTH_MAP.to_vec());
    let ends = [(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)];
    let with = |more: &[(f64, f64)]| {
        let mut map = [ends.as_slice(), more].concat();
        map.sort_by(|a, b| a.0.total_cmp(&b.0));
        map
    };
    for (tag, min, max, map) in [
        (WGHT, 100.0, 900.0, wght.clone()),
        (WGHT, 400.0, 900.0, with(&[(0.2, 0.18), (0.4, 0.38), (0.6, 0.61), (0.8, 0.79)])),
        (WGHT, 100.0, 400.0, with(&[(-0.6667, -0.7969), (-0.3333, -0.5)])),
        (WGHT, 400.0, 800.0, with(&[(0.25, 0.22784), (0.50006, 0.48103), (0.75, 0.77214)])),
        (WGHT, 400.0, 700.0, with(&[(0.3334, 0.2951), (0.66675, 0.623)])),
        (WGHT, 400.0, 600.0, with(&[(0.5, 0.47363)])),
        (WDTH, 62.5, 100.0, wdth.clone()),
        (WDTH, 70.0, 100.0, with(&[(-0.8334, -0.85364), (-0.4166, -0.44714)])),
        (WDTH, 75.0, 100.0, with(&[(-0.49994, -0.52374)])),
        (WDTH, 77.0, 100.0, with(&[(-0.54346, -0.56696)])),
        (WDTH, 87.5, 100.0, with(&[])),
    ] {
        let expected = if tag == WGHT { [map, wdth.clone()] } else { [wght.clone(), map] };
        let out = instantiate(&font, &options(&[(tag, span(min, max))])).unwrap();
        assert_eq!(segments(&out), expected.map(|m| bits(&m)), "{} {min}:{max}", tag_str(tag));
    }
    for (pinned, value, left) in [(WGHT, 400.0, &wdth), (WDTH, 100.0, &wght)] {
        assert_eq!(segments(&instantiate(&font, &pins(&[(pinned, value)])).unwrap()), [bits(left)], "{} pinned", tag_str(pinned));
    }
}

#[test]
fn avar_maps_that_break_the_rules_count_only_as_far_as_opentype_lets_them() {
    let ends = [(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)];
    let backwards = [(-1.0, -1.0), (-0.5, -0.75), (0.0, 0.0), (0.5, 0.5), (0.6, 0.4), (1.0, 1.0)];
    // The first three are the maps the reference drops, with wght limited to 100:400; it would
    // drop the pair at −0.5 of the fourth with the backward one at 0.6.
    let cases: [(&[(f64, f64)], &[(f64, f64)]); 5] = [
        (&[(0.5, 0.5)], &[]),
        (&[(-1.0, -1.0), (1.0, 1.0)], &[]),
        (&[(-1.0, -1.0), (0.0, 0.0), (0.5, 0.5), (0.6, 0.4), (1.0, 1.0)], &ends),
        (&backwards, &[(-1.0, -1.0), (-0.5, -0.75), (0.0, 0.0), (1.0, 1.0)]),
        // 0 maps to 0.25: without 0→0 the map changes nothing, at the default either.
        (&[(-1.0, -1.0), (0.0, 0.25), (1.0, 1.0)], &[]),
    ];
    for (map, expected) in cases {
        let font = mapped_font(map, &ends);
        let limits = [(WGHT, span(100.0, 400.0))];
        let out = instantiate(&font, &options(&limits)).unwrap_or_else(|e| panic!("{map:?}: {e}"));
        assert_eq!(segments(&out), [bits(expected), bits(&ends)], "{map:?}");
        // The same user value is the same place in both fonts.
        let at = |f: &SfntFont, v: f64| pin_location(f, &[(WGHT, v)]).unwrap().normalized;
        for v in [100.0, 175.0, 250.0, 325.0, 400.0] {
            assert_eq!(at(&out, v), at(&font, v), "{map:?} at {v}");
        }
        // The axis left alone while the other is pinned.
        let other = instantiate(&font, &pins(&[(WDTH, 80.0)])).unwrap();
        assert_eq!(at(&other, 700.0)[0], at(&font, 700.0)[0], "{map:?}");
    }
    // Left out on an axis that keeps its range too.
    let other = instantiate(&mapped_font(&backwards, &ends), &pins(&[(WDTH, 80.0)])).unwrap();
    assert_eq!(segments(&other), [bits(&[(-1.0, -1.0), (-0.5, -0.75), (0.0, 0.0), (0.5, 0.5), (1.0, 1.0)])]);
}

#[test]
fn a_pinned_value_is_quantised_after_avar() {
    let font = mapped_font(&[(-1.0, -1.0), (0.0, 0.0), (0.7, 0.2), (1.0, 1.0)], &[]);
    // 650 would be 5/7 of the way to 0.2.
    assert_eq!(pin_location(&font, &[(WGHT, 650.0)]).unwrap().normalized[0], 0.14288330078125);
}

#[test]
fn avar_version_2_instances_keep_the_final_coordinates() {
    let Some(root) = suite() else { return };
    let path = root.join("ttLib/tables/data/Amstelvar-avar2.subset.ttf");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let font = crate::sfnt::read(&bytes, 0).unwrap();
    let range = |min: f64, default: f64, max: f64| AxisLimit::Range { min, default: Some(default), max };
    let [grad, xopq, xtra, yopq, ytlc, ytuc] = [*b"GRAD", *b"XOPQ", *b"XTRA", *b"YOPQ", *b"YTLC", *b"YTUC"];
    let with_grad = |x: f64, grads: &[f64]| grads.iter().map(|g| vec![(xopq, x), (grad, *g)]).collect::<Vec<_>>();
    // Axes that share an avar delta set, limited together or one of them; defaults that move,
    // seen between the ends too; and one axis of a shared pair pinned.
    let cases: Vec<(Vec<(Tag, AxisLimit)>, Vec<Vec<(Tag, f64)>>)> = vec![
        (
            vec![(grad, range(-100.0, 0.0, 300.0)), (xopq, range(50.0, 176.0, 220.0))],
            vec![vec![(grad, -100.0), (xopq, 220.0)], vec![(grad, 300.0), (xopq, 50.0)], vec![(grad, 150.0), (xopq, 176.0)]],
        ),
        (
            vec![(yopq, range(30.0, 124.0, 130.0)), (ytlc, range(450.0, 500.0, 560.0)), (ytuc, range(600.0, 750.0, 900.0))],
            vec![vec![(yopq, 30.0), (ytlc, 560.0), (ytuc, 600.0)], vec![(yopq, 130.0), (ytlc, 450.0), (ytuc, 900.0)]],
        ),
        (vec![(xopq, range(100.0, 176.0, 250.0))], with_grad(250.0, &[-300.0, 0.0, 300.0, 500.0])),
        (vec![(xopq, range(100.0, 220.0, 250.0))], with_grad(220.0, &[-300.0, 0.0, 500.0])),
        (vec![(xtra, range(421.0, 586.0, 617.0))], [450.0, 470.0, 519.0, 560.0, 600.0].map(|x| vec![(xtra, x)]).to_vec()),
        (vec![(xopq, range(100.0, 220.0, 250.0))], [130.0, 176.0, 210.0].iter().flat_map(|x| with_grad(*x, &[-200.0, 300.0])).collect()),
        (vec![(xopq, AxisLimit::Pin(200.0))], with_grad(200.0, &[-300.0, 0.0, 500.0])),
    ];
    let mut wrong = Vec::new();
    for (limits, samples) in cases {
        let partial = instantiate(&font, &options(&limits)).unwrap_or_else(|e| panic!("{limits:?}: {e}"));
        let axes = variations::fvar_axes(&partial).unwrap();
        for sample in samples {
            let left: Vec<(Tag, f64)> = sample.iter().copied().filter(|(t, _)| axes.iter().any(|a| a.tag == *t)).collect();
            let whole = pin_location(&font, &sample).unwrap();
            let ours = pin_location(&partial, &left).unwrap();
            for (axis, v) in ours.axes.iter().zip(&ours.normalized) {
                let want = whole.axes.iter().zip(&whole.normalized).find(|(a, _)| a.tag == axis.tag).unwrap().1;
                // Two units of F2Dot14, as in the reference's test.
                if (v - want).abs() > 2.0 / 16384.0 {
                    wrong.push(format!("{limits:?} at {sample:?}: {} is {v}, expected {want}", tag_str(axis.tag)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // A limited weight, then every axis pinned, is the font pinned at once.
    let limited = instantiate(&font, &options(&[(WGHT, range(300.0, 400.0, 700.0))])).unwrap();
    let at = [
        (grad, 0.0),
        (xtra, 562.0),
        (xopq, 176.0),
        (yopq, 124.0),
        (ytlc, 500.0),
        (ytuc, 750.0),
        (*b"YTAS", 767.0),
        (*b"YTDE", -240.0),
        (*b"YTFI", 760.0),
        (WGHT, 650.0),
        (WDTH, 90.0),
        (*b"opsz", 32.0),
    ];
    let staged = dumped(&instantiate(&limited, &pins(&at)).unwrap());
    let direct = dumped(&instantiate(&font, &pins(&at)).unwrap());
    let apart = differences(&direct, &staged, true);
    assert!(apart.is_empty(), "{apart:#?}");
}
