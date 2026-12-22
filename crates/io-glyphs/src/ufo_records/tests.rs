use std::sync::Arc;

use glyphcraft_model::{Background, Extra, Family, Font, UserData};
use glyphcraft_plist::{Dict, Value, xmlplist};

use super::{BACKGROUND_KEY, KEY, MAX_RECORD_BYTES};
use crate::{info_losses, read_reporting, string, write};

/// Records at every level, with types `.glyphs` has none of.
fn font(version: u32) -> Font {
    let typed = xmlplist::parse_fragment("<dict><key>a</key><true/><key>b</key><real>1.0</real><key>c</key><data>AAEC</data></dict>").unwrap();
    let mut font = Font::new("Records");
    font.source.glyphs_version = Some(version);
    Arc::make_mut(&mut font.extra).push(Family::Designspace, "document", string("<designspace format=\"5.0\"/>\n"));
    Arc::make_mut(&mut font.masters)[0].extra.push(Family::Ufo, "lib.plist", typed.clone());
    {
        let mut a = font.glyph_mut("A").unwrap();
        a.extra.push(Family::Ufo, "source", string("glyph"));
        let l = a.layers.get_mut(0).unwrap();
        l.extra.push(Family::Ufo, "note", string("layer"));
        let mut b = Background::default();
        b.extra.push(Family::Ufo, "lib", typed);
        l.info.background = Some(b);
    }
    font
}

fn records(x: &Extra) -> Vec<(Family, String, Value)> {
    x.iter()
        .filter(|e| matches!(e.family, Family::Ufo | Family::Designspace))
        .map(|e| (e.family, e.key.as_str().to_string(), e.value.clone()))
        .collect()
}

fn all(font: &Font) -> Vec<Vec<(Family, String, Value)>> {
    let a = font.glyph("A").unwrap();
    let l = &a.layers[0];
    vec![
        records(&font.extra),
        records(&font.masters[0].extra),
        records(&a.extra),
        records(&l.extra),
        records(&l.info.background.as_ref().unwrap().extra),
    ]
}

fn kept_as_user_data(u: &UserData) -> bool {
    u.get(KEY).is_some() || u.get(BACKGROUND_KEY).is_some()
}

#[test]
fn records_of_every_level_come_back_in_every_version() {
    for version in [2, 3, 4] {
        let original = font(version);
        let written = write(&original).unwrap();
        let (back, warnings) = read_reporting(&written).unwrap();
        assert!(warnings.is_empty(), "{version}: {warnings:?}");
        assert_eq!(all(&back), all(&original), "{version}");
        let a = back.glyph("A").unwrap();
        for u in [&back.info.user_data, &back.masters[0].user_data, &a.info.user_data, &a.layers[0].info.user_data] {
            assert!(!kept_as_user_data(u), "{version}");
        }
        assert_eq!(write(&back).unwrap(), written, "{version}");
    }
}

/// Booleans and dates in user data come back as they were, and an entry changed in the file since keeps the file's value.
#[test]
fn user_data_keeps_its_types() {
    let typed = "<dict><key>on</key><true/><key>list</key><array><false/><date>2026-10-08T12:00:00Z</date><integer>1</integer></array></dict>";
    let one = Value::Number(glyphcraft_plist::Number::int(1));
    let mut user = Dict::new();
    user.insert("a.typed", xmlplist::parse_fragment(typed).unwrap());
    user.insert("b.on", Value::Bool(true));
    user.insert("c.number", one.clone());
    let user = UserData(user);
    for version in [3, 4] {
        let mut font = Font::new("Types");
        font.source.glyphs_version = Some(version);
        Arc::make_mut(&mut font.info).user_data = user.clone();
        Arc::make_mut(&mut font.masters)[0].user_data = user.clone();
        Arc::make_mut(&mut font.instances).push(glyphcraft_model::Instance { name: "Bold".into(), user_data: user.clone(), ..Default::default() });
        {
            let mut a = font.glyph_mut("A").unwrap();
            a.info.user_data = user.clone();
            a.layers[0].info.user_data = user.clone();
        }
        assert_eq!(info_losses(&font), Vec::<String>::new());
        let written = write(&font).unwrap();
        let all = |f: &Font| {
            let a = f.glyph("A").unwrap();
            [&f.info.user_data, &f.masters[0].user_data, &f.instances[0].user_data, &a.info.user_data, &a.layers[0].info.user_data]
                .map(UserData::clone)
        };
        assert_eq!(all(&read_reporting(&written).unwrap().0), all(&font), "{version}");
        let edited = written.replace("b.on = 1;", "b.on = 0;");
        assert_ne!(edited, written, "{written}");
        for u in all(&read_reporting(&edited).unwrap().0) {
            assert_eq!(u.get("a.typed"), user.get("a.typed"), "{version}");
            assert_eq!(u.get("b.on"), Some(&Value::Number(glyphcraft_plist::Number::int(0))), "{version}");
            assert_eq!(u.get("c.number"), Some(&one), "{version}");
        }
    }
}

#[test]
fn a_record_past_the_size_cap_is_left_out_and_reported() {
    let mut big = Font::new("Big");
    Arc::make_mut(&mut big.extra).push(Family::Designspace, "document", string(&"x".repeat(MAX_RECORD_BYTES)));
    Arc::make_mut(&mut big.masters)[0].extra.push(Family::Ufo, "note", string("small"));
    let lost = info_losses(&big);
    assert!(lost.iter().any(|l| l.contains("longer than 16 MB (1 objects)")), "{lost:?}");
    let (back, _) = read_reporting(&write(&big).unwrap()).unwrap();
    assert!(records(&back.extra).is_empty());
    assert_eq!(records(&back.masters[0].extra).len(), 1);
    assert!(!info_losses(&Font::new("Small")).iter().any(|l| l.contains("records")));
}

#[test]
fn a_key_that_holds_something_else_stays_user_data() {
    // Not a string, not JSON, and an entry of a family these keys do not carry.
    for bad in [Value::Dict(Dict::new()), string("x"), string(r#"[{"family":"native","key":"a","value":"1"}]"#)] {
        let mut font = Font::new("Bad");
        let mut u = Dict::new();
        u.insert(KEY, bad);
        Arc::make_mut(&mut font.info).user_data = UserData(u);
        let (back, warnings) = read_reporting(&write(&font).unwrap()).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(back.info.user_data.get(KEY).is_some());
        assert!(back.extra.is_empty() || records(&back.extra).is_empty());
    }
}
