//! Font information the format allows and does not, one table of every key.
//!
//! The values follow fontTools' `ufoLib` tests at 9d3adb44ed3ce295dd2f3ef78a2d4acb8f567efd (MIT;
//! see `NOTICE`): `Tests/ufoLib/UFO3_test.py` and `UFO2_test.py`, with `testSupport.py`'s values
//! as the good ones. ufoLib refuses a UFO with a bad value; here it is kept as the file has it,
//! named and not used ([`crate::valid`], which lists where it allows more).
// Tests may unwrap and index, unlike shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_plist::xmlplist;

use super::*;
use crate::Files;
use crate::ufo::{info_losses, read_reporting, write as write_ufo};

const INFO: &str = "fontinfo.plist";

/// `v` laid out as fontTools writes it.
fn laid_out(v: &Value) -> Value {
    match v {
        Value::Dict(d) => {
            let mut out = Dict::new();
            d.entries.iter().for_each(|(k, v)| out.insert(k.as_str(), laid_out(v)));
            Value::Dict(out)
        }
        Value::Array(a) => Value::Array(Array { items: a.items.iter().map(laid_out).collect(), ..Default::default() }),
        v => v.without_spellings(),
    }
}

fn dict(xml: &str) -> Dict {
    let doc = xmlplist::parse(&format!("<plist version=\"1.0\"><dict>{xml}</dict></plist>")).unwrap();
    let Value::Dict(d) = laid_out(&doc.root) else { panic!() };
    d
}

/// A UFO whose `fontinfo.plist` has a few names and these entries, and that file's text.
fn ufo(entries: &str) -> (Files, String) {
    let mut info =
        dict("<key>familyName</key><string>Info</string><key>styleName</key><string>Regular</string><key>unitsPerEm</key><integer>1000</integer>");
    for (k, v) in dict(entries).entries {
        info.insert(k, v);
    }
    let text = xmlplist::write(&xmlplist::Document::new(Value::Dict(info)));
    let mut files = write_ufo(&Font::new("Info")).unwrap();
    files.insert(INFO.into(), text.clone().into_bytes());
    (files, text)
}

fn info_of(font: &Font) -> String {
    String::from_utf8(write_ufo(font).unwrap()[INFO].clone()).unwrap()
}

/// Whether the model holds a value for `key` that a compile may use, other than the default of a
/// key the file does not have.
fn uses(font: &Font, key: &str) -> bool {
    let names: &[&str] = match key {
        SELECTION => &[TYPO_METRICS, WWS_NAMES, SELECTION_REST],
        CODE_PAGES => &[CODE_PAGE_PARAM, CODE_PAGE_REST],
        RECORDS => &[NAME_ENTRY],
        _ => &[],
    };
    let default = defaults(key, 1000.0).map(|(_, ufo2ft)| ufo2ft);
    let m = &font.masters[0];
    let mut params = font.info.params.0.iter().chain(&m.params.0).filter(|p| !p.disabled);
    params.any(|p| (ufo_key_of(&p.name) == key || names.contains(&p.name.as_str())) && Some(&p.value) != default.as_ref())
        || NAMES.iter().any(|(ufo, property, ..)| *ufo == key && font.info.properties.get(property).is_some())
        || match key {
            CREATED => font.info.date.is_some(),
            design::BLUES | design::OTHER_BLUES => !m.zones.is_empty(),
            design::STEMS_H | design::STEMS_V => !m.stem_values.is_empty(),
            design::GUIDELINES => !m.guides.is_empty(),
            "familyName" => !font.family_name.is_empty(),
            "styleName" => !m.name.is_empty(),
            "note" => !font.note.is_empty(),
            "versionMajor" => font.version_major != 0,
            "versionMinor" => font.version_minor != 0,
            "ascender" | "capHeight" | "xHeight" | "descender" | "italicAngle" => m.metric_values.values().any(|v| v.pos != 0.0),
            _ => false,
        }
}

fn int_items(list: &[i64]) -> String {
    let items: String = list.iter().map(|i| format!("<integer>{i}</integer>")).collect();
    format!("<array>{items}</array>")
}

/// A dictionary of these entries: (key, value XML).
fn d(entries: &[(&str, &str)]) -> String {
    let entries: String = entries.iter().map(|(k, v)| format!("<key>{k}</key>{v}")).collect();
    format!("<dict>{entries}</dict>")
}

fn a(items: &[&str]) -> String {
    format!("<array>{}</array>", items.concat())
}

const FOO: &str = "<string>foo</string>";
const ONE: &str = "<integer>1</integer>";

/// The bad forms of one WOFF text, and of a list of them.
fn bad_texts() -> Vec<String> {
    let mut out: Vec<String> = vec![FOO.into(), a(&[FOO])];
    for text in [
        d(&[("language", FOO)]),
        d(&[("text", ONE)]),
        d(&[("text", FOO), ("language", ONE)]),
        d(&[("text", FOO), ("class", ONE)]),
        d(&[("text", FOO), ("dir", "<string>utd</string>")]),
        d(&[("text", FOO), ("notTheRightKey", ONE)]),
    ] {
        out.push(a(&[&text]));
    }
    out
}

/// (key, values the format allows, values it does not).
fn table() -> Vec<(String, Vec<String>, Vec<String>)> {
    let ok_text =
        a(&[&d(&[("text", FOO)]), &d(&[("text", "<string></string>"), ("language", FOO), ("dir", "<string>rtl</string>"), ("class", FOO)])]);
    let mut out: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
    let mut add = |key: &str, good: Vec<String>, bad: Vec<String>| out.push((key.to_string(), good, bad));
    let own = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<String>>();

    for (key, kind) in UFO_KEYS {
        match kind {
            // Its values outside the four styles go to the lib.
            Kind::Str if *key == "styleMapStyleName" => add(key, own(&["<string>bold italic</string>"]), vec![]),
            Kind::Str if *key != CREATED => add(key, own(&[FOO]), own(&[ONE, "<array/>"])),
            Kind::Bool => add(key, own(&["<true/>"]), own(&["<integer>2</integer>", FOO])),
            Kind::Num if *key == "unitsPerEm" => add(key, own(&["<real>1000.0</real>"]), own(&["<string>abc</string>"])),
            Kind::Num => add(key, own(&["<integer>25</integer>", "<real>-12.5</real>"]), own(&["<string>abc</string>", "<string>12</string>"])),
            _ => {}
        }
    }
    let whole = ["<string>abc</string>", "<string>1</string>", "<real>1.5</real>"];
    for key in [
        "openTypeHheaAscender",
        "openTypeHheaDescender",
        "openTypeHheaLineGap",
        "openTypeHheaCaretSlopeRise",
        "openTypeHheaCaretSlopeRun",
        "openTypeHheaCaretOffset",
        "openTypeOS2TypoAscender",
        "openTypeOS2TypoDescender",
        "openTypeOS2TypoLineGap",
        "openTypeOS2SubscriptXSize",
        "openTypeOS2SubscriptYSize",
        "openTypeOS2SubscriptXOffset",
        "openTypeOS2SubscriptYOffset",
        "openTypeOS2SuperscriptXSize",
        "openTypeOS2SuperscriptYSize",
        "openTypeOS2SuperscriptXOffset",
        "openTypeOS2SuperscriptYOffset",
        "openTypeOS2StrikeoutSize",
        "openTypeOS2StrikeoutPosition",
        "openTypeVheaVertTypoAscender",
        "openTypeVheaVertTypoDescender",
        "openTypeVheaVertTypoLineGap",
        "openTypeVheaCaretSlopeRise",
        "openTypeVheaCaretSlopeRun",
        "openTypeVheaCaretOffset",
        "year",
        "postscriptUniqueID",
        "macintoshFONDFamilyID",
    ] {
        add(key, own(&["<integer>-250</integer>", "<integer>750</integer>", "<real>750.0</real>"]), own(&whole));
    }
    for (key, good, below, above) in [
        ("openTypeHeadLowestRecPPEM", 10, -1, None),
        ("openTypeOS2WeightClass", 500, -50, None),
        ("openTypeOS2WidthClass", 5, 0, Some(15)),
        ("openTypeOS2WinAscent", 750, -1, None),
        ("openTypeOS2WinDescent", 250, -1, None),
        ("postscriptWindowsCharacterSet", 1, -1, Some(21)),
        ("woffMajorVersion", 1, -1, None),
        ("woffMinorVersion", 2, -1, None),
    ] {
        let mut bad = own(&whole);
        bad.extend([Some(below), above].into_iter().flatten().map(|i| format!("<integer>{i}</integer>")));
        add(key, vec![format!("<integer>{good}</integer>")], bad);
    }
    add("versionMajor", own(&[ONE]), own(&["<string>1</string>"]));
    add("versionMinor", own(&[ONE]), own(&["<string>1</string>", "<integer>-1</integer>"]));
    add(
        CREATED,
        own(&["<string>2000/01/01 00:00:00</string>"]),
        own(&[
            ONE,
            "<string>2000-Jan-01 00:00:00</string>",
            "<string>2000/13/01 00:00:00</string>",
            "<string>2001/02/29 00:00:00</string>",
            "<string>2000/01/01 24:00:00</string>",
        ]),
    );
    // Lists of bits: an order other than the writer's still says the same bits.
    let not_bits = [int_items(&[-1]), a(&["<string>0</string>"]), a(&["<real>0.5</real>"]), FOO.to_string()];
    for (key, good, beyond) in [
        ("openTypeHeadFlags", [vec![0, 1], vec![11, 3]], 15),
        (SELECTION, [vec![3], vec![8, 7, 1]], 0),
        ("openTypeOS2UnicodeRanges", [vec![0, 1], vec![127, 5]], 128),
        (CODE_PAGES, [vec![0, 1], vec![29, 1, 0]], 64),
        ("openTypeOS2Type", [vec![0, 1], vec![9, 2]], 4),
    ] {
        let mut bad = not_bits.to_vec();
        bad.push(int_items(&[1, beyond]));
        add(key, good.iter().map(|g| int_items(g)).collect(), bad);
    }
    add(
        "openTypeOS2Panose",
        vec![int_items(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9])],
        vec![int_items(&[0, 1, 2, 3]), int_items(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]), int_items(&[0, 1, 2, 3, 4, 5, 6, 7, 8, -9]), FOO.into()],
    );
    add(
        "openTypeOS2FamilyClass",
        vec![int_items(&[1, 1]), int_items(&[14, 15])],
        vec![int_items(&[1]), int_items(&[1, 1, 1]), int_items(&[1, 201]), int_items(&[15, 1]), a(&[ONE, "<string>1</string>"])],
    );
    // Zones and stems.
    let run = |n: i64| (0..n).map(|i| 100 + i * 10).collect::<Vec<i64>>();
    for (key, most) in [(design::BLUES, 14), ("postscriptFamilyBlues", 14), ("postscriptFamilyOtherBlues", 10)] {
        add(key, vec![int_items(&[500, 510]), int_items(&run(most))], vec![int_items(&[500]), int_items(&run(most + 2)), FOO.into(), a(&[FOO, FOO])]);
    }
    add(design::OTHER_BLUES, vec![int_items(&[-260, -250])], vec![int_items(&[500]), int_items(&run(12)), FOO.into(), a(&[FOO, FOO])]);
    for key in [design::STEMS_H, design::STEMS_V] {
        add(key, vec![int_items(&[100, 120]), int_items(&run(12))], vec![int_items(&run(13)), FOO.into(), a(&[FOO])]);
    }
    // Records.
    let range = |ppem: &str, behaviour: &str| d(&[("rangeGaspBehavior", behaviour), ("rangeMaxPPEM", ppem)]);
    let (ten, twenty) = ("<integer>10</integer>", "<integer>20</integer>");
    add(
        GASP,
        vec![a(&[&range(ten, &int_items(&[0])), &range(twenty, &int_items(&[0, 1, 2, 3]))])],
        vec![
            FOO.into(),
            a(&[FOO]),
            a(&[&range(twenty, &int_items(&[0])), &range(ten, &int_items(&[0]))]),
            a(&[&range("<integer>-1</integer>", &int_items(&[0]))]),
            a(&[&range(FOO, &int_items(&[0]))]),
            a(&[&range(ten, &int_items(&[4]))]),
            a(&[&range(ten, &int_items(&[-1]))]),
            a(&[&range(ten, FOO)]),
            a(&[&d(&[("rangeMaxPPEM", ten)])]),
            a(&[&d(&[("rangeGaspBehavior", &int_items(&[0]))])]),
            a(&[&d(&[("rangeGaspBehavior", &int_items(&[0])), ("rangeMaxPPEM", ten), ("notTheRightKey", ONE)])]),
        ],
    );
    let record = |skip: &str, wrong: &str| {
        let entries: Vec<(&str, &str)> = [("encodingID", ONE), ("languageID", ONE), ("nameID", ONE), ("platformID", ONE), ("string", FOO)]
            .into_iter()
            .filter(|(k, _)| *k != skip)
            .map(|(k, v)| {
                (
                    k,
                    if k != wrong {
                        v
                    } else if k == "string" {
                        ONE
                    } else {
                        FOO
                    },
                )
            })
            .collect();
        a(&[&d(&entries)])
    };
    let mut bad = own(&[FOO]);
    bad.push(a(&[FOO]));
    for key in ["encodingID", "languageID", "nameID", "platformID", "string"] {
        bad.push(record(key, ""));
        bad.push(record("", key));
    }
    add(RECORDS, vec![record("", "")], bad);
    add(
        design::GUIDELINES,
        vec![a(&[&d(&[("x", ONE)]), &d(&[("angle", ONE), ("x", ONE), ("y", ONE)])]), "<array/>".into()],
        vec![
            FOO.into(),
            a(&[FOO]),
            a(&[&d(&[("x", FOO)])]),
            a(&[&d(&[("y", FOO)])]),
            a(&[&d(&[("name", ONE), ("x", ONE)])]),
            a(&[&d(&[("odd", ONE)])]),
        ],
    );
    // WOFF metadata.
    add("woffMetadataUniqueID", vec![d(&[("id", FOO)])], vec![ONE.into(), d(&[]), d(&[("id", ONE)]), d(&[("id", FOO), ("notTheRightKey", ONE)])]);
    add(
        "woffMetadataVendor",
        vec![d(&[("name", FOO)]), d(&[("class", FOO), ("dir", "<string>ltr</string>"), ("name", FOO), ("url", FOO)])],
        vec![
            d(&[("url", FOO)]),
            d(&[("name", ONE)]),
            d(&[("name", FOO), ("url", ONE)]),
            d(&[("dir", ONE), ("name", FOO)]),
            d(&[("dir", "<string>utd</string>"), ("name", FOO)]),
            d(&[("class", ONE), ("name", FOO)]),
        ],
    );
    add(
        "woffMetadataLicensee",
        vec![d(&[("name", FOO)])],
        vec![d(&[]), d(&[("name", ONE)]), d(&[("dir", "<string>utd</string>"), ("name", FOO)]), d(&[("name", FOO), ("notTheRightKey", ONE)])],
    );
    let credits = |list: &str| d(&[("credits", list)]);
    add(
        "woffMetadataCredits",
        vec![credits(&a(&[&d(&[("name", FOO), ("role", FOO)])]))],
        vec![
            d(&[]),
            credits(FOO),
            credits("<array/>"),
            credits(&a(&[FOO])),
            credits(&a(&[&d(&[("url", FOO)])])),
            credits(&a(&[&d(&[("name", ONE)])])),
            credits(&a(&[&d(&[("name", FOO), ("role", ONE)])])),
            credits(&a(&[&d(&[("dir", "<string>utd</string>"), ("name", FOO)])])),
        ],
    );
    let text = |t: &str| d(&[("text", t)]);
    for (key, needs_text) in
        [("woffMetadataDescription", true), ("woffMetadataLicense", false), ("woffMetadataCopyright", true), ("woffMetadataTrademark", true)]
    {
        let mut bad: Vec<String> = bad_texts().iter().map(|t| text(t)).collect();
        bad.push(d(&[("notTheRightKey", ONE), ("text", &ok_text)]));
        if needs_text {
            bad.push(d(&[]));
        }
        add(key, vec![text(&ok_text)], bad);
    }
    let item = |names: &str, values: &str| d(&[("names", names), ("values", values)]);
    let extension = |items: &str| a(&[&d(&[("items", items)])]);
    let mut bad = vec![FOO.to_string(), "<array/>".into(), a(&[FOO]), a(&[&d(&[("names", &ok_text)])]), extension(&a(&[&d(&[("names", &ok_text)])]))];
    for t in bad_texts() {
        bad.push(extension(&a(&[&item(&t, &ok_text)])));
        bad.push(extension(&a(&[&item(&ok_text, &t)])));
    }
    add("woffMetadataExtensions", vec![extension(&a(&[&item(&ok_text, &ok_text)]))], bad);
    out
}

#[test]
fn every_key_takes_its_good_values_and_keeps_the_bad_ones_unused() {
    let table = table();
    let mut wrong: Vec<String> = Vec::new();
    for (key, _) in UFO_KEYS {
        if !table.iter().any(|(k, ..)| k == key) {
            wrong.push(format!("{key}: no case"));
        }
    }
    for (key, good, bad) in &table {
        for (value, allowed) in good.iter().map(|v| (v, true)).chain(bad.iter().map(|v| (v, false))) {
            let case = format!("{key} {} {value}", if allowed { "good" } else { "bad" });
            let (files, text) = ufo(&format!("<key>{key}</key>{value}"));
            let (font, warnings) = match read_reporting(&files) {
                Ok(r) => r,
                Err(e) => {
                    wrong.push(format!("{case}: refused: {e}"));
                    continue;
                }
            };
            let named = warnings.iter().any(|w| w.starts_with(INFO) && w.contains("does not allow") && w.ends_with(&format!(": {key}")));
            if named == allowed {
                wrong.push(format!("{case}: warnings {warnings:?}"));
            }
            // An empty list and the units per em have no sign of their own in the model.
            if key != "unitsPerEm" && value != "<array/>" && uses(&font, key) != allowed {
                wrong.push(format!("{case}: {}", if allowed { "not in the model" } else { "used" }));
            }
            if key == "unitsPerEm" && font.units_per_em != 1000 {
                wrong.push(format!("{case}: {} units per em", font.units_per_em));
            }
            let out = info_of(&font);
            if out != text {
                wrong.push(format!("{case}: written as\n{out}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} mismatches:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn units_per_em_of_0_or_less_refuse_the_file() {
    for value in ["-1", "0", "70000"] {
        assert!(read_reporting(&ufo(&format!("<key>unitsPerEm</key><integer>{value}</integer>")).0).is_err(), "{value}");
    }
}

/// ufoLib takes fractions and signs in a UFO 2 that a UFO 3 may not have.
#[test]
fn a_ufo_2_allows_fractions_and_a_descent_below_zero() {
    let value = |xml: &str| dict(&format!("<key>v</key>{xml}")).get("v").unwrap().clone();
    let mut wrong: Vec<String> = Vec::new();
    for (key, xml, two, three) in [
        ("openTypeHheaAscender", "<real>750.5</real>", true, false),
        ("openTypeOS2TypoAscender", "<real>750.5</real>", true, false),
        ("openTypeOS2WinDescent", "<integer>-250</integer>", true, false),
        ("openTypeHeadLowestRecPPEM", "<integer>-1</integer>", true, false),
        ("versionMinor", "<integer>-1</integer>", true, false),
        (
            "openTypeOS2Panose",
            "<array><integer>-1</integer><integer>1</integer><integer>1</integer><integer>1</integer><integer>1</integer><integer>1</integer><integer>1</integer><integer>1</integer><integer>1</integer><integer>1</integer></array>",
            true,
            false,
        ),
        ("openTypeOS2WeightClass", "<integer>-1</integer>", false, false),
        ("openTypeOS2TypoAscender", "<string>750</string>", false, false),
        ("aKeyOfNoFormat", "<string>750</string>", true, true),
    ] {
        let v = value(xml);
        let got = (crate::valid::font_info(key, &v, 2), crate::valid::font_info(key, &v, 3));
        if got != (two, three) {
            wrong.push(format!("{key} {xml}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The sign is the file's; the model has the size.
    let info = dict("<key>openTypeOS2WinDescent</key><integer>-250</integer>");
    let read = read_checked(&info, 1000.0, &crate::valid::bad_keys(&info, 2));
    assert_eq!(read.params.get("winDescent").and_then(int_of), Some(250));
    assert_eq!(write(&read, 1000.0, Some(&info)).0.get("openTypeOS2WinDescent").and_then(int_of), Some(-250));
}

/// A value set in the model takes the place of the unusable one in `fontinfo.plist`, which the writer
/// names; our lib key keeps the unusable one, so saving loses nothing.
#[test]
fn a_value_set_since_replaces_the_unusable_one() {
    let entries = "<key>openTypeOS2TypoAscender</key><string>tall</string><key>openTypeOS2Type</key><array><integer>4</integer></array>";
    let (files, _) = ufo(entries);
    let (mut font, _) = read_reporting(&files).unwrap();
    let set = |params: &mut Params| {
        params.set("typoAscender", Value::Number(Number::int(810)));
        params.set("fsType", int_list(&[1]));
    };
    set(&mut Arc::make_mut(&mut font.info).params);
    let out = info_of(&font);
    assert!(out.contains("<key>openTypeOS2TypoAscender</key>\n    <integer>810</integer>"), "{out}");
    assert!(out.contains("<key>openTypeOS2Type</key>\n    <array>\n      <integer>1</integer>\n    </array>"), "{out}");
    assert_eq!(info_losses(&font), Vec::<String>::new());
    let (back, _) = read_reporting(&write_ufo(&font).unwrap()).unwrap();
    assert_eq!(back.info.params, font.info.params);
    let file = dict(entries);
    let mut info = read(&file, 1000.0);
    let named = |info: &Info, key: &str| write(info, 1000.0, Some(&file)).1.iter().any(|l| l.contains(&format!("`{key}` as the file had it")));
    for (replaced, set) in [(false, None), (true, Some(set))] {
        set.into_iter().for_each(|set| set(&mut info.params));
        for key in ["openTypeOS2TypoAscender", "openTypeOS2Type"] {
            assert_eq!(named(&info, key), replaced, "{key}");
        }
    }
}

/// A guideline's identifier, colour and angle do not cost the guide: what is not allowed is no
/// field, and goes when the guide is moved.
#[test]
fn guidelines_with_values_the_format_does_not_allow_are_guides() {
    let guide = |rest: &[(&str, &str)], x: &str| {
        let mut entries = rest.to_vec();
        entries.push(("x", x));
        d(&entries)
    };
    let id = |i: &str| format!("<string>{i}</string>");
    let (long, tab) = (id(&"x".repeat(101)), id("a\tb"));
    let list = a(&[
        &guide(&[("color", "<string>1,0,0,1</string>"), ("identifier", &id("one"))], "<integer>1</integer>"),
        &guide(&[("identifier", &id("one"))], "<integer>2</integer>"),
        &guide(&[("color", "<string>1,0,0</string>"), ("identifier", &long)], "<integer>3</integer>"),
        &guide(&[("identifier", &tab)], "<integer>4</integer>"),
        &d(&[("angle", "<integer>361</integer>"), ("x", "<integer>5</integer>"), ("y", "<integer>5</integer>")]),
    ]);
    let (files, text) = ufo(&format!("<key>guidelines</key>{list}"));
    let (mut font, warnings) = read_reporting(&files).unwrap();
    for part in ["identifiers that are repeated", "colours that are not", "angles that are not"] {
        assert!(warnings.iter().any(|w| w.starts_with("fontinfo.plist has guidelines") && w.contains(part)), "{part}: {warnings:?}");
    }
    let guides = &font.masters[0].guides;
    assert_eq!(guides.iter().map(|g| g.x).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 4.0, 5.0]);
    assert_eq!(guides.iter().map(|g| g.identifier.as_deref()).collect::<Vec<_>>(), [Some("one"), None, None, None, None]);
    assert_eq!(guides.iter().map(|g| g.color.as_deref()).collect::<Vec<_>>(), [Some("1,0,0,1"), None, None, None, None]);
    assert_eq!(info_of(&font), text);
    let guides = &mut Arc::make_mut(&mut font.masters)[0].guides;
    guides.iter_mut().for_each(|g| g.x += 10.0);
    // A copy takes no identifier along.
    let copy = guides[0].clone();
    guides.push(copy);
    let out = info_of(&font);
    assert_eq!((out.matches("<key>identifier</key>").count(), out.matches("<key>color</key>").count()), (1, 2), "{out}");
}
