//! The stated names of a font, its masters and its export entries after a new style name: one that an export would have
//! built itself is the one it builds now, every other name stays and is named in the reply. A copy gets full names, PostScript
//! names and file names of its own instead.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_compile::drawing::resolve;
use glyphcraft_compile::info::derive;
use glyphcraft_engine::Session;
use glyphcraft_model::plist::{Dict, Str, Value as Plist};
use glyphcraft_model::{Axis, Font, Instance, Localized, Param, Params, PerAxis, Properties, Property, PropertyValue, SourceFormat, Target};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

const ENTRY: &str = "Name Table Entry";
const STAYS: &str = "not made from the old style name";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn text(value: &str) -> Plist {
    Plist::String(Str::new(value))
}

fn warnings(out: &Value) -> Vec<String> {
    out["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect()
}

/// The English names an export writes. 16 and 17 are left out of it where they repeat 1 and 2.
fn english(font: &Font, target: &Target) -> BTreeMap<u16, String> {
    let info = derive(&resolve(font, target).unwrap(), "", &mut Vec::new());
    let mut names: BTreeMap<u16, String> = [1, 2, 3, 4, 6, 16, 17].into_iter().filter_map(|id| Some((id, info.name(id)?))).collect();
    for (whole, linked) in [(16, 1), (17, 2)] {
        let repeated = names[&linked].clone();
        names.entry(whole).or_insert(repeated);
    }
    names
}

fn flagged(style: &str) -> Instance {
    let has = |word: &str| style.split(' ').any(|w| w == word);
    Instance { name: style.into(), is_bold: has("Bold"), is_italic: has("Italic"), ..Instance::default() }
}

/// "Test Sans" with one master and one export entry, both called `style`.
fn one(style: &str, format: SourceFormat) -> Font {
    let mut font = Font::new("Test Sans");
    font.source.format = format;
    Arc::make_mut(&mut font.masters)[0].name = style.into();
    font.instances = Arc::new(vec![flagged(style)]);
    font
}

/// "Test Sans" with two masters and an export entry at each, called `styles`. The first master is the default.
fn two(styles: [&str; 2]) -> Font {
    let mut font = one(styles[0], SourceFormat::Glyphs);
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let masters = Arc::make_mut(&mut font.masters);
    let mut second = masters[0].clone();
    (second.id, second.name) = ("m02".into(), styles[1].into());
    masters.push(second);
    for (master, at) in masters.iter_mut().zip([400.0, 700.0]) {
        master.location = PerAxis::as_read(vec![at]);
    }
    let entry = |(style, at): (&str, f64)| Instance { location: PerAxis::as_read(vec![at]), ..flagged(style) };
    font.instances = Arc::new(styles.into_iter().zip([400.0, 700.0]).map(entry).collect::<Vec<_>>());
    font
}

fn opened(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn font(s: &Session) -> &Font {
    s.font().unwrap()
}

/// Renames the only master or the only export entry.
fn rename(s: &mut Session, entry: bool, to: &str) -> Vec<String> {
    let out = if entry {
        run(s, "font.instance.set", json!({"instances": [0], "styleName": to}))
    } else {
        run(s, "font.master.set", json!({"masters": [0], "name": to}))
    };
    warnings(&out)
}

/// A font that states the names it would export anyway exports after a new style name what one that states none does.
#[test]
fn stated_names_are_the_ones_an_export_builds_after_a_new_style_name() {
    type State = fn(&BTreeMap<u16, String>, &mut Properties, &mut Params);
    let fields: State = |names, properties, _| {
        for (id, key, localized) in [
            (2, "styleMapStyleNames", true),
            (3, "uniqueID", false),
            (4, "postscriptFullNames", true),
            (6, "postscriptFontName", false),
            (16, "preferredFamilyNames", true),
            (17, "preferredSubfamilyNames", true),
        ] {
            properties.set(key, &names[&id], localized);
        }
    };
    // As the reader of a UFO keeps its font information.
    let ufo: State = |names, _, params| {
        for (id, key) in [
            (1, "styleMapFamilyName"),
            (3, "openTypeNameUniqueID"),
            (4, "postscriptFullName"),
            (6, "postscriptFontName"),
            (16, "openTypeNamePreferredFamilyName"),
            (17, "openTypeNamePreferredSubfamilyName"),
        ] {
            params.set(key, text(&names[&id]));
        }
        params.set("styleMapStyleName", text(&names[&2].to_lowercase()));
    };
    let entries: State = |names, _, params| {
        params.0.extend(names.iter().map(|(id, name)| Param::new(ENTRY, text(&format!("{id} 3 1 1033; {name}")))));
    };
    let renames = [
        ("Bold", "Heavy"),
        ("Bold", "Bold Italic"),
        ("Bold", "Regular"),
        ("Regular", "Book"),
        ("Regular", "Bold"),
        ("Regular", "Italic"),
        ("Italic", "Book Italic"),
        ("Light", "Regular"),
        ("Light", "Extra Condensed Light"),
        ("Medium Italic", "Medium"),
    ];
    for (from, to) in renames {
        for (way, state, format, places) in [
            ("fields", fields, SourceFormat::Glyphs, &["entry", "master", "font"][..]),
            ("table entries", entries, SourceFormat::Glyphs, &["entry", "master", "font"][..]),
            ("UFO keys", ufo, SourceFormat::Ufo, &["master", "font"][..]),
        ] {
            // Renames the entry, then the master, whose names are not the entry's to change.
            for (&place, entry) in
                places.iter().flat_map(|place| [(place, true), (place, false)]).filter(|(place, entry)| *entry || **place != "entry")
            {
                let what = format!("{from} to {to} of {}, {way} of the {place}", if entry { "the entry" } else { "the master" });
                let plain = one(from, format);
                let (mut target, mut other) = (Target::Instance(0), Target::Master(plain.masters[0].id.clone()));
                if !entry {
                    std::mem::swap(&mut target, &mut other);
                }
                let names = english(&plain, &target);
                let mut stated = plain.clone();
                match place {
                    "entry" => {
                        let i = &mut Arc::make_mut(&mut stated.instances)[0];
                        state(&names, &mut i.properties, &mut i.params);
                    }
                    "master" => {
                        let m = &mut Arc::make_mut(&mut stated.masters)[0];
                        state(&names, &mut m.properties, &mut m.params);
                    }
                    _ => {
                        let info = Arc::make_mut(&mut stated.info);
                        state(&names, &mut info.properties, &mut info.params);
                    }
                }
                assert_eq!(english(&stated, &target), names, "{what}: before");

                let (mut built, mut s) = (opened(plain), opened(stated));
                let before = font(&s).clone();
                rename(&mut built, entry, to);
                let said = rename(&mut s, entry, to);
                let after = font(&s).clone();
                assert_eq!(english(&after, &target), english(font(&built), &target), "{what}");
                assert_eq!(english(&after, &other), english(&before, &other), "{what}: the other one");
                assert!(!said.iter().any(|w| w.contains(STAYS)), "{what}: {said:?}");
                run(&mut s, "edit.undo", json!({}));
                assert_eq!(font(&s), &before, "{what}: one step");
                run(&mut s, "edit.redo", json!({}));
                assert_eq!(font(&s), &after, "{what}: redo");
            }
        }
    }
}

/// One name of an export entry under one key: what follows in another form than an export writes it, what stays, and
/// whether the reply names it.
#[test]
fn a_chosen_name_stays_and_is_named() {
    let (long, longest) = (format!("B{}", "x".repeat(55)), format!("B{}", "x".repeat(62)));
    let cut = format!("TestSa-{long}");
    let (long, longest, cut) = (long.as_str(), longest.as_str(), cut.as_str());
    let whole = format!("TestSans-{longest}");
    let (full, ps) = ("postscriptFullNames", "postscriptFontName");
    let table: &[(&str, &str, &str, &str, &str, bool)] = &[
        // Without `Regular`, and a full name in the PostScript form.
        (full, "Test Sans", "Regular", "Book", "Test Sans Book", false),
        (ps, "TestSans", "Regular", "Book", "TestSans-Book", false),
        (full, "TestSans-Bold", "Bold", "Heavy", "TestSans-Heavy", false),
        // The other places of the same names.
        ("compatibleFullNames", "Test Sans Bold", "Bold", "Heavy", "Test Sans Heavy", false),
        ("styleNames", "Bold", "Bold", "Heavy", "Heavy", false),
        ("WWSSubfamilyName", "Bold", "Bold", "Heavy", "Heavy", false),
        ("uniqueID", "Test Sans Bold;2020", "Bold", "Heavy", "Test Sans Heavy;2020", false),
        (ENTRY, "18; Test Sans Bold", "Bold", "Heavy", "18; Test Sans Heavy", false),
        // Chosen on their own.
        (full, "Fat One", "Bold", "Heavy", "Fat One", true),
        (ps, "TestSans-Bd", "Bold", "Heavy", "TestSans-Bd", true),
        (ENTRY, "4; Test Sans Display Bold", "Bold", "Heavy", "4; Test Sans Display Bold", true),
        // Right already, or not about the style.
        (full, "Test Sans Heavy", "Bold", "Heavy", "Test Sans Heavy", false),
        (full, "{{{familyName}}} Bold", "Bold", "Heavy", "{{{familyName}}} Bold", false),
        ("preferredFamilyNames", "Other", "Bold", "Heavy", "Other", false),
        ("uniqueID", "2020", "Bold", "Heavy", "2020", false),
        (ENTRY, "9; Bold", "Bold", "Heavy", "9; Bold", false),
        // A style with nothing a PostScript name can hold.
        (full, "Test Sans 粗", "粗", "Medium", "Test Sans Medium", false),
        (full, "Test Sans Bold", "Bold", "粗", "Test Sans 粗", false),
        (ps, "TestSans-Bold", "Bold", "粗", "TestSans-Bold", true),
        // The family gives way to the greatest length, and is whole again afterwards.
        (ps, "TestSans-Bold", "Bold", long, cut, false),
        (ps, cut, long, "Bold", "TestSans-Bold", false),
        (ps, "TestSans-Bold", "Bold", longest, "TestSans-Bold", true),
        (ps, whole.as_str(), longest, "Bold", "TestSans-Bold", false),
    ];
    for (key, name, from, to, expected, named) in table {
        let what = format!("{key} `{name}`, {from} to {to}");
        let mut before = one(from, SourceFormat::Glyphs);
        let entry = &mut Arc::make_mut(&mut before.instances)[0];
        if *key == ENTRY {
            entry.params.0.push(Param::new(ENTRY, text(name)));
        } else {
            entry.properties.set(key, name, key.ends_with("Names"));
        }
        let mut s = opened(before);
        let said = rename(&mut s, true, to);
        let entry = &font(&s).instances[0];
        let now = if *key == ENTRY { entry.params.get(ENTRY).and_then(Plist::as_str) } else { entry.properties.value(key) };
        assert_eq!(now, Some(*expected), "{what}");
        let own = expected.split_once("; ").map_or(*expected, |(_, name)| name);
        let is_named = |w: &String| w.contains(STAYS) && w.contains(&format!("{key} `{own}` of the instance"));
        assert_eq!(said.iter().any(is_named), *named, "{what}: {said:?}");
        assert_eq!(said.iter().any(|w| w.contains("at most 63 characters")), *expected == cut, "{what}: {said:?}");
    }
}

/// Every language is judged by its own text, a switched-off parameter follows without a word, the font information of a
/// designspace follows too, and what the edit writes itself stands.
#[test]
fn languages_switched_off_parameters_and_the_words_of_the_edit() {
    let localized = |language: &str, value: &str| Localized { language: language.into(), value: value.into(), extra: Default::default() };
    let mut before = one("Bold", SourceFormat::Designspace);
    let entry = &mut Arc::make_mut(&mut before.instances)[0];
    let values = vec![localized("dflt", "Test Sans Bold"), localized("DEU", "Test Sans Fett"), localized("FRA", "Test Sans Bold")];
    entry.properties.0.push(Property { key: "postscriptFullNames".into(), value: PropertyValue::Localized(values), extra: Default::default() });
    for off in ["4; Test Sans Bold", "4; Fat One"] {
        entry.params.0.push(Param { disabled: true, ..Param::new(ENTRY, text(off)) });
    }
    let mut info = Dict::new();
    info.insert("postscriptFontName", text("TestSans-Bold"));
    entry.user_data.0.insert("public.fontInfo", Plist::Dict(info));
    let mut s = opened(before.clone());
    let said = rename(&mut s, true, "Heavy");
    let entry = &font(&s).instances[0];
    let Some(PropertyValue::Localized(values)) = entry.properties.get("postscriptFullNames").map(|p| &p.value) else { panic!() };
    assert_eq!(values.iter().map(|l| l.value.as_str()).collect::<Vec<_>>(), ["Test Sans Heavy", "Test Sans Fett", "Test Sans Heavy"]);
    let off: Vec<&str> = entry.params.0.iter().filter(|p| p.disabled).filter_map(|p| p.value.as_str()).collect();
    assert_eq!(off, ["4; Test Sans Heavy", "4; Fat One"]);
    let info = entry.user_data.get("public.fontInfo").and_then(Plist::as_dict).unwrap();
    assert_eq!(info.get("postscriptFontName").and_then(Plist::as_str), Some("TestSans-Heavy"));
    let stay: Vec<&String> = said.iter().filter(|w| w.contains(STAYS)).collect();
    assert!(matches!(&stay[..], [one] if one.contains("in DEU `Test Sans Fett`") && !one.contains("Fat One")), "{said:?}");

    // Names that one edit gives together.
    let mut before = one("Bold", SourceFormat::Glyphs);
    Arc::make_mut(&mut before.instances)[0].properties.set("postscriptFontName", "TestSans-Bold", false);
    let mut s = opened(before);
    let values = json!({"name": "Heavy", "postscriptFontName": "TestSans-Hv"});
    let out = run(&mut s, "font.info.set", json!({"scope": "instance", "targets": [0], "values": values}));
    assert_eq!(font(&s).instances[0].properties.value("postscriptFontName"), Some("TestSans-Hv"));
    assert!(!warnings(&out).iter().any(|w| w.contains(STAYS)), "{out}");
}

/// The style-linked names of the name table say what Link Style keeps: Heavy is still the bold of Regular.
#[test]
fn a_renamed_bold_keeps_the_style_linked_names_of_its_family() {
    let mut before = one("Regular", SourceFormat::Glyphs);
    let mut bold = flagged("Bold");
    let mut spelled = bold.clone();
    for entry in ["1; Test Sans", "2; Bold", "17; Bold"] {
        bold.params.0.push(Param::new(ENTRY, text(entry)));
    }
    Arc::make_mut(&mut before.instances).push(bold);
    let mut s = opened(before);
    let out = run(&mut s, "font.instance.set", json!({"instances": [1], "styleName": "Heavy"}));
    let entries: Vec<&str> = font(&s).instances[1].params.all(ENTRY).filter_map(Plist::as_str).collect();
    assert_eq!(entries, ["1; Test Sans", "2; Bold", "17; Heavy"]);
    assert!(!warnings(&out).iter().any(|w| w.contains(STAYS)), "{out}");

    // Without the entries the export builds the same, also where another field spells the style.
    spelled.properties.set("styleNames", "Bold", true);
    let mut before = one("Regular", SourceFormat::Glyphs);
    Arc::make_mut(&mut before.instances).push(spelled);
    let mut s = opened(before);
    run(&mut s, "font.instance.set", json!({"instances": [1], "styleName": "Heavy"}));
    let names = english(font(&s), &Target::Instance(1));
    assert_eq!([1, 2, 16, 17].map(|id| names[&id].as_str()), ["Test Sans", "Bold", "Test Sans", "Heavy"]);
}

/// Masters add their entries of the name table to the font's, each hiding the one with its numbers alone.
#[test]
fn a_master_keeps_the_table_entry_that_is_right_for_it() {
    let mut before = one("Regular", SourceFormat::Glyphs);
    let mut bold = before.masters[0].clone();
    (bold.id, bold.name) = ("m02".into(), "Bold".into());
    bold.params.0.push(Param::new(ENTRY, text("9; Ada")));
    Arc::make_mut(&mut before.masters).push(bold);
    for entry in ["1; Test Sans", "9; Ben"] {
        Arc::make_mut(&mut before.info).params.0.push(Param::new(ENTRY, text(entry)));
    }
    let mut s = opened(before);
    rename(&mut s, false, "Book");
    let entries = |params: &Params| params.all(ENTRY).filter_map(Plist::as_str).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(entries(&font(&s).info.params), ["1; Test Sans Book", "9; Ben"]);
    assert_eq!(entries(&font(&s).masters[1].params), ["9; Ada", "1; Test Sans"]);
    assert_eq!(entries(&font(&s).instances[0].params), ["1; Test Sans"], "the export called Regular");
}

/// A name of the font that is right for two masters and the export entries at them, after a new name of either master.
#[test]
fn a_renamed_master_leaves_the_names_of_the_entries_and_of_the_other_master() {
    for (styles, key, value, to) in [
        (["Regular", "Bold"], ENTRY, "1; Test Sans", "Heavy"),
        (["Regular", "Bold"], "styleMapFamilyNames", "Test Sans", "Heavy"),
        (["Light", "Medium"], ENTRY, "2; Regular", "Italic"),
        (["Light", "Medium"], "styleMapStyleNames", "Regular", "Italic"),
    ] {
        for renamed in [0, 1] {
            let what = format!("{key} `{value}`, {} to {to}", styles[renamed]);
            let plain = two(styles);
            let mut stated = plain.clone();
            let info = Arc::make_mut(&mut stated.info);
            if key == ENTRY {
                info.params.0.push(Param::new(key, text(value)));
            } else {
                info.properties.set(key, value, true);
            }
            let targets = [0, 1].map(Target::Instance).into_iter().chain(plain.masters.iter().map(|m| Target::Master(m.id.clone())));
            let targets: Vec<Target> = targets.collect();
            let names = |s: &Session| targets.iter().map(|target| english(font(s), target)).collect::<Vec<_>>();
            let (mut built, mut s) = (opened(plain.clone()), opened(stated));
            let before = names(&s);
            assert_eq!(before, names(&built), "{what}: before");
            for s in [&mut built, &mut s] {
                let out = run(s, "font.master.set", json!({"masters": [renamed], "name": to}));
                assert!(!warnings(&out).iter().any(|w| w.contains(STAYS)), "{what}: {out}");
            }
            let after = names(&s);
            assert_eq!(after, names(&built), "{what}");
            assert_eq!(after[..2], before[..2], "{what}: the entries");
            assert_eq!(after[3 - renamed], before[3 - renamed], "{what}: the other master");
        }
    }
}

/// What an export entry takes from above goes with its new name too: the reply says where it cannot or was cut, and Link
/// Style reads a style name that the master spells.
#[test]
fn names_from_above_that_an_entry_outgrows() {
    let long = format!("B{}", "x".repeat(55));
    let cut = format!("TestSa-{long}");
    for (to, own, says) in
        [("Heavy", Some("TestSans-Heavy"), None), ("粗", None, Some(STAYS)), (long.as_str(), Some(cut.as_str()), Some("at most 63 characters"))]
    {
        let mut before = one("Bold", SourceFormat::Glyphs);
        Arc::make_mut(&mut before.info).properties.set("postscriptFontName", "TestSans-Bold", false);
        let mut s = opened(before);
        let said = rename(&mut s, true, to);
        assert_eq!(font(&s).instances[0].properties.value("postscriptFontName"), own, "{to}");
        for words in [STAYS, "at most 63 characters"] {
            let named = said.iter().any(|w| w.contains(words) && w.contains("of the instance"));
            assert_eq!(named, says == Some(words), "{to}: {said:?}");
        }
    }

    let mut before = two(["Regular", "Bold"]);
    Arc::make_mut(&mut before.masters)[1].properties.set("styleNames", "Bold", true);
    let mut s = opened(before);
    run(&mut s, "font.instance.set", json!({"instances": [1], "styleName": "Heavy"}));
    let names = english(font(&s), &Target::Instance(1));
    assert_eq!([1, 2, 16, 17].map(|id| names[&id].as_str()), ["Test Sans", "Bold", "Test Sans", "Heavy"]);
}

/// Another family for one export entry alone reaches the names that entry states, and no other's.
#[test]
fn a_family_of_one_export_entry_reaches_its_stated_names() {
    let mut before = one("Light", SourceFormat::Glyphs);
    Arc::make_mut(&mut before.instances).push(flagged("Light"));
    for entry in Arc::make_mut(&mut before.instances) {
        entry.properties.set("postscriptFullNames", "Test Sans Light", true);
        entry.properties.set("postscriptFontName", "TestSans-Light", false);
    }
    let mut s = opened(before);
    run(&mut s, "font.info.addField", json!({"scope": "instance", "targets": [0], "key": "familyNames", "value": "Port Text"}));
    let names = |i: usize| ["postscriptFullNames", "postscriptFontName"].map(|key| font(&s).instances[i].properties.value(key).unwrap());
    assert_eq!(names(0), ["Port Text Light", "PortText-Light"]);
    assert_eq!(names(1), ["Test Sans Light", "TestSans-Light"]);
}

fn duplicated(s: &mut Session, p: Value) -> Vec<String> {
    warnings(&run(s, "font.instance.duplicate", p))
}

/// A copy of an export entry that states the names it would export anyway, or has them from its master or the font, exports
/// what a copy of one without them does.
#[test]
fn a_copy_of_an_export_entry_gets_the_names_an_export_builds() {
    const FIELDS: [(u16, &str, bool); 7] = [
        (1, "styleMapFamilyNames", true),
        (2, "styleMapStyleNames", true),
        (3, "uniqueID", false),
        (4, "postscriptFullNames", true),
        (6, "postscriptFontName", false),
        (16, "preferredFamilyNames", true),
        (17, "preferredSubfamilyNames", true),
    ];
    for style in ["Light", "Regular", "Bold", "Medium Italic"] {
        for (way, place) in ["fields", "table entries"].into_iter().flat_map(|way| ["entry", "master", "font"].map(|place| (way, place))) {
            let what = format!("{style}, {way} of the {place}");
            let plain = one(style, SourceFormat::Glyphs);
            let names = english(&plain, &Target::Instance(0));
            let state = |properties: &mut Properties, params: &mut Params| {
                if way == "fields" {
                    FIELDS.iter().for_each(|(id, key, localized)| properties.set(key, &names[id], *localized));
                } else {
                    params.0.extend(names.iter().map(|(id, name)| Param::new(ENTRY, text(&format!("{id} 3 1 1033; {name}")))));
                }
            };
            let mut stated = plain.clone();
            match place {
                "entry" => {
                    let entry = &mut Arc::make_mut(&mut stated.instances)[0];
                    state(&mut entry.properties, &mut entry.params);
                }
                "master" => {
                    let master = &mut Arc::make_mut(&mut stated.masters)[0];
                    state(&mut master.properties, &mut master.params);
                }
                _ => {
                    let info = Arc::make_mut(&mut stated.info);
                    state(&mut info.properties, &mut info.params);
                }
            }
            let (mut built, mut s) = (opened(plain), opened(stated));
            let before = font(&s).clone();
            duplicated(&mut built, json!({"instances": [0]}));
            let said = duplicated(&mut s, json!({"instances": [0]}));
            assert_eq!(english(font(&s), &Target::Instance(1)), english(font(&built), &Target::Instance(1)), "{what}");
            assert_eq!(english(font(&s), &Target::Instance(0)), names, "{what}: the original");
            assert!(!said.iter().any(|w| w.contains(STAYS) || w.contains("PostScript name")), "{what}: {said:?}");
            run(&mut s, "edit.undo", json!({}));
            assert_eq!(font(&s), &before, "{what}: one step");
        }
    }
}

/// A chosen name that has to tell one font from another gets the ending of the copy's name. A chosen style name stays and is
/// named. A name with text tokens stays. Where both then export one PostScript name, the reply says so.
#[test]
fn a_copy_of_an_export_entry_gets_chosen_names_of_its_own() {
    let (field, param) = (false, true);
    let (long, cut) = ("A".repeat(63), format!("{}copy", "A".repeat(59)));
    for (is_param, key, name, expected, stays, shared) in [
        (field, "postscriptFontName", "TestSans-Light", "TestSans-Lightcopy", false, false),
        (field, "postscriptFontName", "Chosen-Light", "Chosen-Lightcopy", false, false),
        (field, "postscriptFontName", long.as_str(), cut.as_str(), false, false),
        (param, "postscriptFontName", "TestSans-Light", "TestSans-Lightcopy", false, false),
        (param, "postscriptFontName", "Chosen-Light", "Chosen-Lightcopy", false, false),
        (param, "fileName", "Chosen", "Chosencopy", false, false),
        (param, "fileName", "{{{familyName}}}", "{{{familyName}}}copy", false, false),
        (field, "postscriptFontName", "{{{familyName}}}PS-{{{name}}}", "{{{familyName}}}PS-{{{name}}}", false, false),
        (field, "postscriptFontName", "{{{familyName}}}", "{{{familyName}}}", false, true),
        (field, "postscriptFullNames", "Fat One", "Fat One copy", false, false),
        (field, "uniqueID", "Mine;1", "Mine;1 copy", false, false),
        (field, "preferredSubfamilyNames", "Fat", "Fat", true, true),
        (param, ENTRY, "6; TestSans-Light", "6; TestSans-Lightcopy", false, false),
        (param, ENTRY, "6; Chosen-Light", "6; Chosen-Lightcopy", false, false),
        (param, ENTRY, "4; Fat One", "4; Fat One copy", false, false),
    ] {
        let what = format!("{key} `{name}`, a parameter: {is_param}");
        let mut before = one("Light", SourceFormat::Glyphs);
        let entry = &mut Arc::make_mut(&mut before.instances)[0];
        if is_param {
            entry.params.0.push(Param::new(key, text(name)));
        } else {
            entry.properties.set(key, name, key.ends_with("Names"));
        }
        let mut s = opened(before);
        let said = duplicated(&mut s, json!({"instances": [0]}));
        let copy = &font(&s).instances[1];
        let now = if is_param { copy.params.get(key).and_then(Plist::as_str) } else { copy.properties.value(key) };
        assert_eq!(now, Some(expected), "{what}");
        assert_eq!(said.iter().any(|w| w.contains(STAYS) && w.contains("of the instance `Light copy`")), stays, "{what}: {said:?}");
        assert_eq!(said.iter().any(|w| w.contains("`Light copy` and `Light` have the same PostScript name")), shared, "{what}: {said:?}");
    }
}

/// A PostScript name or a file name that the master or the font gives an entry is its copy's too, and the reply says so.
#[test]
fn a_copy_that_shares_a_name_from_above_is_announced() {
    for key in ["postscriptFontName", "fileName"] {
        for of_master in [true, false] {
            let mut before = one("Light", SourceFormat::Glyphs);
            let params = if of_master { &mut Arc::make_mut(&mut before.masters)[0].params } else { &mut Arc::make_mut(&mut before.info).params };
            params.0.push(Param::new(key, text("Chosen")));
            let said = duplicated(&mut opened(before), json!({"instances": [0]}));
            assert!(said.iter().any(|w| w.contains("have the same PostScript name")), "{key}, of the master: {of_master}: {said:?}");
        }
        // Between masters an export takes the names of the default master: the first, also where another is called Regular.
        for (stated_by, shared) in [(0, true), (1, false)] {
            let mut before = two(["Light", "Regular"]);
            Arc::make_mut(&mut before.masters)[stated_by].params.0.push(Param::new(key, text("Chosen")));
            Arc::make_mut(&mut before.instances).push(Instance { location: PerAxis::as_read(vec![550.0]), ..flagged("Book") });
            let said = duplicated(&mut opened(before), json!({"instances": [2]}));
            assert_eq!(said.iter().any(|w| w.contains("have the same PostScript name")), shared, "{key}, of master {stated_by}: {said:?}");
        }
    }
}

/// Copies of copies, and a name that another entry has already: each entry ends with a PostScript name and a file name of its
/// own, and one text in two places stays one.
#[test]
fn copies_never_take_a_chosen_name_that_is_in_use() {
    let key = "postscriptFontName";
    let mut before = two(["Regular", "Bold"]);
    let entries = Arc::make_mut(&mut before.instances);
    entries[0].properties.set(key, "Chosen", false);
    entries[0].params.0.push(Param::new(key, text("Chosen")));
    entries[0].params.0.push(Param::new("fileName", text("Chosen")));
    entries[1].properties.set(key, "Chosencopy", false);
    let mut s = opened(before);
    for _ in 0..3 {
        let said = duplicated(&mut s, json!({"instances": [0]}));
        assert_eq!(said, Vec::<String>::new());
    }
    let entries = &font(&s).instances;
    assert_eq!(entries.len(), 5);
    let postscript: BTreeSet<&str> = entries.iter().filter_map(|i| i.properties.value(key)).collect();
    assert_eq!(postscript.len(), 5, "{postscript:?}");
    let files: BTreeSet<&str> = entries.iter().filter_map(|i| i.params.get("fileName").and_then(Plist::as_str)).collect();
    assert_eq!(files.len(), 4, "{files:?}");
    for entry in entries.iter().filter(|i| i.params.get(key).is_some()) {
        assert_eq!(entry.params.get(key).and_then(Plist::as_str), entry.properties.value(key), "{}", entry.name);
    }
}

/// Several copies at another place of the list each get their own names, the one between masters too. A copy of a master
/// has the name of its original and the names made from it, which follow the name it gets.
#[test]
fn several_copies_and_a_copy_of_a_master_get_names_of_their_own() {
    let key = "postscriptFontName";
    let mut before = two(["Regular", "Bold"]);
    Arc::make_mut(&mut before.instances).push(Instance { location: PerAxis::as_read(vec![550.0]), ..flagged("Medium") });
    for entry in Arc::make_mut(&mut before.instances) {
        let name = format!("TestSans-{}", entry.name);
        entry.properties.set(key, &name, false);
    }
    Arc::make_mut(&mut before.masters)[1].properties.set(key, "TestSans-Bold", false);
    let mut s = opened(before);
    let said = duplicated(&mut s, json!({"instances": [2, 0], "to": 1}));
    assert!(!said.iter().any(|w| w.contains("PostScript name")), "{said:?}");
    let entries: Vec<&str> = font(&s).instances.iter().filter_map(|i| i.properties.value(key)).collect();
    assert_eq!(entries, ["TestSans-Regular", "TestSans-Regularcopy", "TestSans-Mediumcopy", "TestSans-Bold", "TestSans-Medium"]);

    run(&mut s, "font.master.duplicate", json!({"masters": [1], "axes": {"wght": 800}}));
    run(&mut s, "font.master.set", json!({"masters": [2], "name": "Heavy"}));
    let masters: Vec<Option<&str>> = font(&s).masters.iter().map(|m| m.properties.value(key)).collect();
    assert_eq!(masters, [None, Some("TestSans-Bold"), Some("TestSans-Heavy")]);
}

/// A designspace of two masters, `styles`, whose UFOs state `names` beside their style names.
fn designspace(dir: &Path, styles: [&str; 2], names: Option<&[BTreeMap<u16, String>]>) -> Session {
    let _ = std::fs::remove_dir_all(dir);
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let write = |path: &str, text: String| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let plist = |body: &str| format!("{head}<plist version=\"1.0\">\n{body}\n</plist>\n");
    let mut sources = String::new();
    for (i, style) in styles.into_iter().enumerate() {
        let stated: String = names
            .and_then(|names| names.get(i))
            .map(|names| {
                let keys = [
                    (1, "styleMapFamilyName"),
                    (2, "styleMapStyleName"),
                    (3, "openTypeNameUniqueID"),
                    (4, "postscriptFullName"),
                    (6, "postscriptFontName"),
                    (16, "openTypeNamePreferredFamilyName"),
                    (17, "openTypeNamePreferredSubfamilyName"),
                ];
                let said = |id: u16| if id == 2 { names[&id].to_lowercase() } else { names[&id].clone() };
                keys.map(|(id, key)| format!("<key>{key}</key><string>{}</string>", said(id))).concat()
            })
            .unwrap_or_default();
        write(
            &format!("M{i}.ufo/metainfo.plist"),
            plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>"),
        );
        write(
            &format!("M{i}.ufo/fontinfo.plist"),
            plist(&format!(
                "<dict><key>familyName</key><string>Slice</string><key>styleName</key><string>{style}</string><key>unitsPerEm</key><integer>1000</integer>{stated}</dict>"
            )),
        );
        write(
            &format!("M{i}.ufo/layercontents.plist"),
            plist("<array><array><string>public.default</string><string>glyphs</string></array></array>"),
        );
        write(&format!("M{i}.ufo/glyphs/contents.plist"), plist("<dict><key>A</key><string>A_.glif</string></dict>"));
        write(
            &format!("M{i}.ufo/glyphs/A_.glif"),
            format!("{head}<glyph name=\"A\" format=\"2\"><advance width=\"600\"/><unicode hex=\"0041\"/><outline/></glyph>\n"),
        );
        let at = 300 + 400 * i;
        sources.push_str(&format!(
            "<source filename=\"M{i}.ufo\" name=\"master.{i}\"><location><dimension name=\"Weight\" xvalue=\"{at}\"/></location></source>"
        ));
    }
    write(
        "Slice.designspace",
        format!(
            "{head}<designspace format=\"4.1\"><axes><axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\"/></axes>\
<sources>{sources}</sources></designspace>\n"
        ),
    );
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": dir.join("Slice.designspace")}));
    s
}

fn of_masters(font: &Font) -> Vec<BTreeMap<u16, String>> {
    font.masters.iter().map(|m| english(font, &Target::Master(m.id.clone()))).collect()
}

/// Two UFOs that state the names they would export anyway. The reader keeps what both say once, for the font, so a name
/// that is right for the renamed one alone must leave the other master's as it was, in the document and in its file.
#[test]
fn a_renamed_master_takes_its_names_along_and_the_other_keeps_its_own() {
    let dir = temp_dir("made-names-masters");
    for (n, (styles, renamed, to)) in [
        (["Light", "Bold"], 1, "Heavy"),
        (["Light", "Bold"], 0, "Regular"),
        // Bold had the style-linked family `Slice` in common with the Regular.
        (["Regular", "Bold"], 0, "Book"),
        // Medium had the style-linked style `regular` in common with the Light.
        (["Light", "Medium"], 0, "Bold"),
        (["Light", "Medium"], 1, "Italic"),
        // Both have one name afterwards.
        (["Light", "Medium"], 1, "Light"),
    ]
    .into_iter()
    .enumerate()
    {
        let what = format!("{styles:?}, {renamed} to {to}");
        let (plain, stated) = (dir.join(format!("{n}-plain")), dir.join(format!("{n}-stated")));
        let mut built = designspace(&plain, styles, None);
        let names = of_masters(font(&built));
        let mut s = designspace(&stated, styles, Some(&names));
        assert_eq!(of_masters(font(&s)), names, "{what}: before");
        for s in [&mut built, &mut s] {
            let out = run(s, "font.master.set", json!({"masters": [renamed], "name": to}));
            assert!(!warnings(&out).iter().any(|w| w.contains(STAYS)), "{what}: {out}");
        }
        let expected = of_masters(font(&built));
        assert_eq!(of_masters(font(&s)), expected, "{what}");
        run(&mut s, "file.save", json!({}));
        let mut again = Session::new();
        run(&mut again, "file.open", json!({"path": stated.join("Slice.designspace")}));
        assert_eq!(of_masters(font(&again)), expected, "{what}: read again");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(of_masters(font(&s)), names, "{what}: one step");
    }
    // A chosen name of a master.
    let mut s = designspace(&dir.join("chosen"), ["Light", "Bold"], None);
    s.edit("State", |font| {
        Arc::make_mut(&mut font.masters)[1].properties.set("postscriptFullName", "Fat One", false);
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "font.info.set", json!({"scope": "master", "targets": [1], "values": {"name": "Heavy"}}));
    assert_eq!(font(&s).masters[1].properties.value("postscriptFullName"), Some("Fat One"));
    assert!(warnings(&out).iter().any(|w| w.contains(STAYS) && w.contains("`Fat One` of the master `Heavy`")), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}
