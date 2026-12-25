//! The code pages, the selection bits and the name records of a master ([`glyphcraft_model::master_lists`]): in a UFO and a
//! designspace a list that a master states takes the place of the font's, one it does not state is the font's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_compile::drawing::resolve;
use glyphcraft_compile::info::derive;
use glyphcraft_engine::Session;
use glyphcraft_io_ufo::{designspace, ufo};
use glyphcraft_model::master_lists::{NAME_ENTRY, NAME_RECORDS, into_glyphs, into_ufo, is_list_part};
use glyphcraft_model::plist::{Number, Str, Value as Plist};
use glyphcraft_model::{Axis, Family, Font, Instance, Localized, Param, PerAxis, Property, PropertyValue, SourceFormat, Target};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

type Files = BTreeMap<String, Vec<u8>>;

const DOCUMENT: &str = "<?xml version='1.0' encoding='UTF-8'?>
<designspace format=\"5.0\">
  <axes>
    <axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\"/>
  </axes>
  <sources>
    <source filename=\"Duo-Light.ufo\" name=\"light\" stylename=\"Light\">
      <location>
        <dimension name=\"Weight\" xvalue=\"300\"/>
      </location>
    </source>
    <source filename=\"Duo-Bold.ufo\" name=\"bold\" stylename=\"Bold\">
      <location>
        <dimension name=\"Weight\" xvalue=\"700\"/>
      </location>
    </source>
  </sources>
</designspace>
";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn num(n: i64) -> Plist {
    Plist::Number(Number::int(n))
}

/// The lists an export writes: the code page bits, the selection bits 7 to 9, and the name records that no field gives.
#[derive(Debug, PartialEq, Clone, Default)]
struct Lists {
    pages: Vec<u32>,
    selection: Vec<u32>,
    names: Vec<String>,
}

fn exported(font: &Font, target: &Target) -> Lists {
    let info = derive(&resolve(font, target).unwrap(), "", &mut Vec::new());
    let mut names: Vec<String> =
        info.names.iter().filter(|r| r.id >= 256 || [1, 9].contains(&r.id) && r.language != 0x409).map(|r| format!("{} {}", r.id, r.text)).collect();
    names.sort();
    Lists {
        pages: info.code_pages.iter().flatten().copied().collect(),
        selection: (7..10).filter(|bit| info.selection.bits() & (1 << bit) != 0).collect(),
        names,
    }
}

fn master(name: &str) -> Target {
    Target::Master(name.into())
}

/// One kind of list: its key, what Light and Bold state, and what an export of each writes.
struct Kind {
    key: &'static str,
    light: (String, Lists),
    bold: (String, Lists),
}

fn kinds() -> Vec<Kind> {
    let ints = |list: &[u32]| list.iter().map(|n| format!("<integer>{n}</integer>")).collect::<String>();
    let record = |(id, language, text): &(u32, u32, &str)| {
        let numbers = [("encodingID", 1), ("languageID", *language), ("nameID", *id), ("platformID", 3)];
        let numbers: String = numbers.map(|(key, n)| format!("<key>{key}</key><integer>{n}</integer>")).concat();
        format!("<dict>{numbers}<key>string</key><string>{text}</string></dict>")
    };
    let pages = |list: &[u32]| (ints(list), Lists { pages: list.to_vec(), ..Lists::default() });
    let selection = |list: &[u32]| (ints(list), Lists { selection: list.to_vec(), ..Lists::default() });
    let names = |list: &[(u32, u32, &str)]| {
        let mut names: Vec<String> = list.iter().map(|(id, _, text)| format!("{id} {text}")).collect();
        names.sort();
        (list.iter().map(record).collect::<String>(), Lists { names, ..Lists::default() })
    };
    let kind = |key, light, bold| Kind { key, light, bold };
    let (code_pages, bits, records) = ("openTypeOS2CodePageRanges", "openTypeOS2Selection", "openTypeNameRecords");
    vec![
        kind(code_pages, pages(&[0, 1, 29]), pages(&[0, 1, 2])),
        kind(code_pages, pages(&[0, 1]), pages(&[0, 29])),
        // A part of the other's list.
        kind(code_pages, pages(&[0, 1, 29]), pages(&[0, 1])),
        kind(bits, selection(&[7]), selection(&[8])),
        kind(bits, selection(&[7, 9]), selection(&[8])),
        kind(bits, selection(&[7, 8, 9]), selection(&[7])),
        // Records are rows of their own (300, 301) or a language of the family name (1) or of the designer (9), whom both files
        // name alike.
        kind(records, names(&[(300, 1033, "Light")]), names(&[(301, 1033, "Bold")])),
        kind(records, names(&[(300, 1033, "Light"), (1, 1036, "Famille")]), names(&[(301, 1033, "Bold")])),
        kind(records, names(&[(300, 1033, "Light")]), names(&[(1, 1036, "Famille")])),
        kind(records, names(&[(300, 1033, "Light"), (301, 1033, "Both")]), names(&[(301, 1033, "Both")])),
        kind(records, names(&[(9, 1036, "Dessin"), (300, 1033, "Light")]), names(&[(301, 1033, "Bold")])),
        kind(records, names(&[(300, 1033, "Light")]), names(&[(9, 1036, "Dessin")])),
        kind(records, names(&[(9, 1036, "Dessin"), (9, 1031, "Entwurf")]), names(&[(9, 1036, "Dessin")])),
    ]
}

/// A designspace whose UFOs state `key` with the items `light` and `bold`; `None` leaves the key out.
fn files(key: &str, light: Option<&str>, bold: Option<&str>) -> BTreeMap<String, Files> {
    let mut font = Font::new("Duo");
    let one = |font: &mut Font, style: &str, items: Option<&str>| {
        Arc::make_mut(&mut font.masters)[0].name = style.into();
        let mut files = ufo::write(font).unwrap();
        let stated = items.map(|items| format!("<key>{key}</key><array>{items}</array>")).unwrap_or_default();
        let info = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>familyName</key><string>Duo</string>\
             <key>styleName</key><string>{style}</string><key>unitsPerEm</key><integer>1000</integer>\
             <key>openTypeNameDesigner</key><string>Bo</string>{stated}</dict></plist>"
        );
        files.insert("fontinfo.plist".into(), info.into_bytes());
        (format!("Duo-{style}.ufo"), files)
    };
    [one(&mut font, "Light", light), one(&mut font, "Bold", bold)].into()
}

fn read(ufos: &BTreeMap<String, Files>) -> Font {
    let mut font = designspace::read(DOCUMENT, ufos).unwrap();
    let entry = |(name, at): (&str, f64)| Instance { name: name.into(), location: PerAxis::as_read(vec![at]), ..Instance::default() };
    font.instances = Arc::new([("At Bold", 700.0), ("Between", 500.0)].map(entry).to_vec());
    font
}

/// The items of the list `key` in the `fontinfo.plist` of Light and of Bold, without white space; `None` where the key is not there.
fn stated(ufos: &BTreeMap<String, Files>, key: &str) -> [Option<String>; 2] {
    ["Duo-Light.ufo", "Duo-Bold.ufo"].map(|ufo| {
        let text: String = String::from_utf8(ufos[ufo]["fontinfo.plist"].clone()).unwrap().split_whitespace().collect();
        let list = text.split_once(&format!("<key>{key}</key>"))?.1;
        if list.starts_with("<array/>") {
            return Some(String::new());
        }
        Some(list.strip_prefix("<array>").unwrap().split_once("</array>").unwrap().0.to_string())
    })
}

fn reread(font: &Font) -> Font {
    let mut font = font.clone();
    font.instances = Arc::default();
    let out = designspace::write(&font).unwrap();
    designspace::read(&out.document, &out.ufos).unwrap()
}

fn between(font: &Font) -> Lists {
    let made = glyphcraft_interp::instance::instance_font(font, 1, &Default::default()).unwrap();
    let id = made.masters[0].id.clone();
    exported(&made, &Target::Master(id))
}

/// Every kind of list, stated by the font (its default master Light), by the master Bold, by both or by neither, as items or
/// empty.
#[test]
fn a_list_a_master_states_takes_the_place_of_the_fonts() {
    for kind in kinds() {
        let none = (String::new(), Lists::default());
        for light in [None, Some(&kind.light), Some(&none)] {
            for bold in [None, Some(&kind.bold), Some(&none)] {
                let of = format!("{}: Light {light:?}, Bold {bold:?}", kind.key);
                let ufos = files(kind.key, light.map(|l| l.0.as_str()), bold.map(|b| b.0.as_str()));
                let mut font = read(&ufos);
                let fonts = light.map(|l| l.1.clone()).unwrap_or_default();
                let bolds = bold.map_or_else(|| fonts.clone(), |b| b.1.clone());

                // Exports: each master; an instance has the list of the default source, wherever it stands.
                let lists = |font: &Font| (exported(font, &master("light")), exported(font, &master("bold")));
                assert_eq!(lists(&font), (fonts.clone(), bolds.clone()), "{of}");
                assert_eq!((exported(&font, &Target::Instance(0)), between(&font)), (fonts.clone(), fonts.clone()), "an instance, {of}");

                // An unedited document is written as it was read, and an edit elsewhere leaves both lists.
                font.instances = Arc::default();
                let out = designspace::write(&font).unwrap();
                assert_eq!((out.document.as_str(), stated(&out.ufos, kind.key)), (DOCUMENT, stated(&ufos, kind.key)), "{of}");
                let mut other = font.clone();
                Arc::make_mut(&mut other.info).params.set("winAscent", num(901));
                assert_eq!(lists(&reread(&other)), (fonts.clone(), bolds.clone()), "saved after an edit, {of}");

                // The native file.
                let native = glyphcraft_format::load(&glyphcraft_format::save(&font).unwrap()).unwrap();
                assert_eq!(lists(&native), (fonts.clone(), bolds.clone()), "native, {of}");
                assert_eq!(stated(&designspace::write(&native).unwrap().ufos, kind.key), stated(&ufos, kind.key), "native, {of}");

                // A copy of Bold.
                let mut copied = font.clone();
                let mut copy = copied.masters[1].clone();
                (copy.id, copy.location) = ("copy".into(), PerAxis::as_read(vec![600.0]));
                Arc::make_mut(&mut copied.masters).push(copy);
                assert_eq!(exported(&copied, &master("copy")), bolds, "a copy, {of}");

                // The font's list taken out: Bold keeps its own.
                let is_part = |p: &Param| is_list_part(&p.name) || p.name == NAME_RECORDS;
                let mut without = font.clone();
                let info = Arc::make_mut(&mut without.info);
                info.params.0.retain(|p| !is_part(p));
                for key in ["familyNames", "designers"] {
                    info.properties.remove(key);
                }
                let left = if bold.is_some() { bolds.clone() } else { Lists::default() };
                // A list that says the same as the font's is not stated twice.
                if bold.map(|b| &b.1) != light.map(|l| &l.1) {
                    assert_eq!(lists(&without), (Lists::default(), left.clone()), "without the font's, {of}");
                    assert_eq!(lists(&reread(&without)), (Lists::default(), left), "without the font's, saved, {of}");
                }

                // Bold's taken out: it has the font's.
                let mut without = font.clone();
                let own = &mut Arc::make_mut(&mut without.masters)[1];
                own.params.0.retain(|p| !is_part(p));
                for key in ["familyNames", "designers"] {
                    own.properties.remove(key);
                }
                assert_eq!(lists(&without), (fonts.clone(), fonts.clone()), "without Bold's, {of}");
                assert_eq!(lists(&reread(&without)), (fonts.clone(), fonts.clone()), "without Bold's, saved, {of}");
            }
        }
    }
}

/// A flag that is switched off in Bold, where Light has no other bit, is off in Bold's file too.
#[test]
fn a_flag_turned_off_in_a_master_stays_off_in_its_file() {
    let ufos = files("openTypeOS2Selection", Some("<integer>7</integer>"), None);
    let mut font = read(&ufos);
    Arc::make_mut(&mut font.masters)[1].params.0.push(Param::new("Use Typo Metrics", num(0)));
    let selection = |font: &Font| [master("light"), master("bold")].map(|of| exported(font, &of).selection);
    assert_eq!(selection(&font), [vec![7], vec![]]);
    assert_eq!(selection(&reread(&font)), [vec![7], vec![]]);
}

/// A native file of an older version holds for Bold only the parts of its list that differ from the font's.
#[test]
fn an_older_native_file_reads_as_its_masters_state_and_names_what_gives_way() {
    let older = |key: &str, light: &str, bold: &str| {
        let ufos = files(key, Some(light), Some(bold));
        let mut font = read(&ufos);
        font.instances = Arc::default();
        Arc::make_mut(&mut font.extra).remove(Family::Designspace, "listsStatedWhole");
        let fonts = font.info.params.clone();
        let same_as_fonts = |p: &Param| fonts.all(&p.name).eq([&p.value]);
        let says_none = |p: &Param| p.value == num(0) || p.value.as_array().is_some_and(|a| a.items.is_empty());
        Arc::make_mut(&mut font.masters)[1].params.0.retain(|p| !is_list_part(&p.name) || !same_as_fonts(p) && !says_none(p));
        (font, ufos)
    };
    let integers = |list: &[u32]| list.iter().map(|n| format!("<integer>{n}</integer>")).collect::<String>();
    let (font, ufos) = older("openTypeOS2CodePageRanges", &integers(&[0, 1, 29]), &integers(&[0, 1, 2]));
    let bold = resolve(&font, &master("bold")).unwrap();
    assert_eq!(exported(&font, &master("bold")).pages, [0, 1, 2]);
    assert!(bold.notes.iter().any(|note| note.contains("`Bold` take the place")), "{:?}", bold.notes);
    let written = |font: &Font, key: &str| {
        let out = designspace::write(font).unwrap();
        for ufo in out.ufos.values() {
            let lib = ufo.get("lib.plist").map(|lib| String::from_utf8_lossy(lib)).unwrap_or_default();
            assert!(!lib.contains("com.glyphcraft.master."), "an unedited master needs no record of ours: {lib}");
        }
        stated(&out.ufos, key)
    };
    assert_eq!(written(&font, "openTypeOS2CodePageRanges"), stated(&ufos, "openTypeOS2CodePageRanges"));
    // A bit that both lists have and no code page stands for is not in Bold's part of the file: the list lacks it, which a
    // note says, and the unedited file keeps it.
    let (font, ufos) = older("openTypeOS2CodePageRanges", &integers(&[0, 1, 29]), &integers(&[0, 1, 2, 29]));
    assert_eq!(exported(&font, &master("bold")).pages, [0, 1, 2]);
    let bold = resolve(&font, &master("bold")).unwrap();
    assert!(bold.notes.iter().any(|note| note.contains("`Bold` take the place")), "{:?}", bold.notes);
    assert_eq!(written(&font, "openTypeOS2CodePageRanges"), stated(&ufos, "openTypeOS2CodePageRanges"));
    // What a file of that version cannot tell reads as it did.
    let (font, ufos) = older("openTypeOS2Selection", &integers(&[7]), &integers(&[8]));
    assert_eq!(exported(&font, &master("bold")).selection, [7, 8]);
    assert_eq!(written(&font, "openTypeOS2Selection"), stated(&ufos, "openTypeOS2Selection"), "the file of an unedited Bold stays");
}

/// A name that only Light's file has is the font's: Bold follows an edit of it, whatever records its own file states, and
/// its file does not get a copy.
#[test]
fn a_name_a_master_does_not_state_follows_the_fonts() {
    let record = |id: u32, language: u32, text: &str| {
        format!(
            "<dict><key>encodingID</key><integer>1</integer><key>languageID</key><integer>{language}</integer><key>nameID</key>\
             <integer>{id}</integer><key>platformID</key><integer>3</integer><key>string</key><string>{text}</string></dict>"
        )
    };
    let mut ufos = files("openTypeNameRecords", Some(&record(0, 1036, "Droits")), Some(&record(300, 1033, "Bold")));
    let light = ufos.get_mut("Duo-Light.ufo").unwrap().get_mut("fontinfo.plist").unwrap();
    let text = String::from_utf8(light.clone()).unwrap();
    *light = text.replace("<dict><key>familyName</key>", "<dict><key>copyright</key><string>Old</string><key>familyName</key>").into_bytes();
    let copyrights = |font: &Font, of: &str| -> Vec<(u16, String)> {
        let info = derive(&resolve(font, &master(of)).unwrap(), "", &mut Vec::new());
        info.names.iter().filter(|r| r.id == 0).map(|r| (r.language, r.text.clone())).collect()
    };
    let mut font = read(&ufos);
    font.instances = Arc::default();
    assert_eq!(copyrights(&font, "bold"), [(0x409, "Old".to_string())]);
    Arc::make_mut(&mut font.info).properties.set("copyrights", "New", true);
    let out = designspace::write(&font).unwrap();
    let bold = String::from_utf8(out.ufos["Duo-Bold.ufo"]["fontinfo.plist"].clone()).unwrap();
    assert!(!bold.contains("<key>copyright</key>"), "{bold}");
    for font in [font, designspace::read(&out.document, &out.ufos).unwrap()] {
        assert_eq!(copyrights(&font, "bold"), [(0x409, "New".to_string())]);
        assert!(copyrights(&font, "light").contains(&(0x40c, "Droits".to_string())));
    }
}

/// What a master exports of its names in all languages and of the font's records is the same after every change of format,
/// there and back, and after an instance's own information was laid over it, whether the levels added up or the master's list
/// stands by itself.
#[test]
fn the_records_of_a_master_stay_through_changes_of_format_and_what_is_laid_over_it() {
    let text = |key: &str, values: &[(&str, &str)]| Property {
        key: key.into(),
        value: PropertyValue::Localized(
            values
                .iter()
                .map(|(language, value)| Localized { language: (*language).into(), value: (*value).into(), extra: Default::default() })
                .collect(),
        ),
        extra: Default::default(),
    };
    let row = |text: &str| Param::new(NAME_ENTRY, Plist::String(Str::new(text)));
    let none = Param::new(NAME_RECORDS, Plist::Array(Default::default()));
    let names = |font: &Font, of: &Target| -> Vec<(u16, u16, String)> {
        let info = derive(&resolve(font, of).unwrap(), "", &mut Vec::new());
        let mut names: Vec<_> =
            info.names.iter().filter(|r| [0, 9].contains(&r.id) || r.id >= 256).map(|r| (r.id, r.language, r.text.clone())).collect();
        names.sort();
        names
    };
    let designers = text("designers", &[("dflt", "Bo"), ("FRA", "Dessin")]);
    let copyrights = text("copyrights", &[("dflt", "C"), ("FRA", "Droits")]);
    let fonts = [
        (vec![designers.clone()], vec![]),
        (vec![designers.clone()], vec![row("300; Font")]),
        (vec![designers.clone(), copyrights.clone()], vec![]),
        (vec![designers, copyrights], vec![row("300; Font")]),
    ];
    let owns = [
        None,
        Some(text("designers", &[("dflt", "A2")])),
        Some(text("designers", &[("dflt", "A2"), ("FRA", "Dessin")])),
        Some(text("designers", &[("dflt", "A2"), ("FRA", "Autre")])),
    ];
    let laid = |font: &Font, key: &str, value: &str| {
        let mut font = font.clone();
        let mut info = glyphcraft_model::plist::Dict::new();
        info.insert(key, Plist::String(Str::new(value)));
        for i in Arc::make_mut(&mut font.instances) {
            i.user_data.0.insert(glyphcraft_io_ufo::public_info::KEY, Plist::Dict(info.clone()));
        }
        let mut made = glyphcraft_interp::instance::instance_font(&font, 1, &Default::default()).unwrap();
        glyphcraft_io_ufo::public_info::apply(&font, 1, &mut made, None, &mut Vec::new());
        let id = made.masters[0].id.clone();
        names(&made, &Target::Master(id))
    };
    let base = read(&files("openTypeNameRecords", None, None));
    for (properties, params) in &fonts {
        for own in &owns {
            for rows in [vec![], vec![row("301; Own")], vec![none.clone()]] {
                let of = format!("the font {properties:?} {params:?}, the master {own:?} {rows:?}");
                let mut font = base.clone();
                let info = Arc::make_mut(&mut font.info);
                info.properties.0.retain(|p| p.key != "designers");
                info.properties.0.extend(properties.iter().cloned());
                info.params.0.extend(params.iter().cloned());
                let state = |font: &mut Font, i: usize| {
                    let m = &mut Arc::make_mut(&mut font.masters)[i];
                    m.properties.0.extend(own.clone());
                    m.params.0.extend(rows.iter().cloned());
                };

                // In a `.glyphs` font the levels add up; a list of none is a UFO's.
                if !rows.contains(&none) {
                    let mut turned = font.clone();
                    state(&mut turned, 1);
                    turned.instances = Arc::default();
                    turned.source.format = SourceFormat::Glyphs;
                    let both = |font: &Font| [names(font, &master("light")), names(font, &master("bold"))];
                    let want = both(&turned);
                    for turn in 0..2 {
                        into_ufo(&mut turned);
                        turned.source.format = SourceFormat::Designspace;
                        assert_eq!(both(&turned), want, "to a UFO, {turn}: {of}");
                        assert_eq!(both(&reread(&turned)), want, "saved, {turn}: {of}");
                        into_glyphs(&mut turned);
                        turned.source.format = SourceFormat::Glyphs;
                        assert_eq!(both(&turned), want, "to a `.glyphs`, {turn}: {of}");
                    }
                }

                // In a UFO the master's list stands by itself, and an instance has what the default source exports.
                state(&mut font, 0);
                let want = names(&font, &master("light"));
                assert_eq!(laid(&font, "openTypeOS2VendorID", "INST"), want, "another key laid over: {of}");
                let designed: Vec<_> = want
                    .into_iter()
                    .map(|(id, language, text)| (id, language, if (id, language) == (9, 0x409) { "X".to_string() } else { text }))
                    .collect();
                assert_eq!(laid(&font, "openTypeNameDesigner", "X"), designed, "a designer laid over: {of}");
            }
        }
    }
}

/// A record of `public.fontInfo` takes the place of the same language of a name, also where the master states the name.
#[test]
fn a_record_laid_over_a_name_leaves_one_of_its_language() {
    let record = |text: &str| {
        let numbers = [("nameID", 9), ("platformID", 3), ("encodingID", 1), ("languageID", 1036)];
        let mut record = glyphcraft_model::plist::Dict::new();
        numbers.into_iter().for_each(|(key, n)| record.insert(key, num(n)));
        record.insert("string", Plist::String(Str::new(text)));
        Plist::Array(glyphcraft_model::plist::Array { items: vec![Plist::Dict(record)], ..Default::default() })
    };
    let french = "<dict><key>encodingID</key><integer>1</integer><key>languageID</key><integer>1036</integer><key>nameID</key><integer>9</integer>\
                  <key>platformID</key><integer>3</integer><key>string</key><string>Dessin</string></dict>";
    for own in [false, true] {
        let mut font = read(&files("openTypeNameRecords", Some(french), None));
        if own {
            Arc::make_mut(&mut font.masters)[0].properties.set("designers", "A2", true);
        }
        let mut info = glyphcraft_model::plist::Dict::new();
        info.insert("openTypeNameRecords", record("Neuf"));
        Arc::make_mut(&mut font.instances)[1].user_data.0.insert(glyphcraft_io_ufo::public_info::KEY, Plist::Dict(info));
        let mut made = glyphcraft_interp::instance::instance_font(&font, 1, &Default::default()).unwrap();
        glyphcraft_io_ufo::public_info::apply(&font, 1, &mut made, None, &mut Vec::new());
        let id = made.masters[0].id.clone();
        let written = String::from_utf8(ufo::write_built(&made, &id).unwrap()["fontinfo.plist"].clone()).unwrap();
        assert!(written.contains("Neuf") && !written.contains("Dessin"), "own name {own}: {written}");
    }
}

/// `public.fontInfo` of an instance states each list as a whole, an empty one too.
#[test]
fn public_font_info_takes_the_place_of_the_fonts_lists() {
    let list = |bits: &[i64]| Plist::Array(glyphcraft_model::plist::Array { items: bits.iter().copied().map(num).collect(), ..Default::default() });
    let cases: [(&str, &str, &[i64], Lists); 5] = [
        ("openTypeOS2Selection", "<integer>7</integer>", &[8], Lists { selection: vec![8], ..Lists::default() }),
        ("openTypeOS2Selection", "<integer>7</integer><integer>9</integer>", &[7], Lists { selection: vec![7], ..Lists::default() }),
        ("openTypeOS2Selection", "<integer>7</integer>", &[], Lists::default()),
        ("openTypeOS2CodePageRanges", "<integer>0</integer><integer>29</integer>", &[0, 1], Lists { pages: vec![0, 1], ..Lists::default() }),
        ("openTypeOS2CodePageRanges", "<integer>0</integer>", &[29], Lists { pages: vec![29], ..Lists::default() }),
    ];
    for (key, fonts, own, want) in cases {
        let mut font = read(&files(key, Some(fonts), None));
        let mut info = glyphcraft_model::plist::Dict::new();
        info.insert(key, list(own));
        for i in Arc::make_mut(&mut font.instances) {
            i.user_data.0.insert(glyphcraft_io_ufo::public_info::KEY, Plist::Dict(info.clone()));
        }
        // An entry at a master and one between two.
        for i in 0..2 {
            let mut made = glyphcraft_interp::instance::instance_font(&font, i, &Default::default()).unwrap();
            glyphcraft_io_ufo::public_info::apply(&font, i, &mut made, None, &mut Vec::new());
            let id = made.masters[0].id.clone();
            assert_eq!(exported(&made, &Target::Master(id)), want, "{key} {own:?} over {fonts}, entry {i}");
        }
    }
}

/// In a `.glyphs` font the entries and flags of the font and a master add up, but for the code pages. A document that changes
/// its format keeps what each master exports.
#[test]
fn a_change_of_format_keeps_what_each_master_exports() {
    let dir = temp_dir("master-lists");
    let row = |text: &str| Param::new(NAME_ENTRY, Plist::String(Str::new(text)));
    let pages = |list: &[i64]| {
        Param::new(
            "codePageRanges",
            Plist::Array(glyphcraft_model::plist::Array { items: list.iter().copied().map(num).collect(), ..Default::default() }),
        )
    };
    let mut font = Font::new("Duo");
    font.source.format = SourceFormat::Glyphs;
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let light = &mut Arc::make_mut(&mut font.masters)[0];
    (light.name, light.location) = ("Light".into(), PerAxis::as_read(vec![300.0]));
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    run(&mut s, "font.master.duplicate", json!({"masters": ["Light"], "axes": {"wght": 700}}));
    run(&mut s, "font.master.set", json!({"masters": [1], "name": "Bold"}));
    let mut font = s.font().unwrap().clone();
    Arc::make_mut(&mut font.info).params.0.extend([row("300; Font"), Param::new("Use Typo Metrics", num(1)), pages(&[1252, 1250])]);
    Arc::make_mut(&mut font.masters)[1].params.0.extend([row("301; Bold"), Param::new("Use Typo Metrics", num(0)), pages(&[1251])]);
    let lists = |font: &Font| {
        ["Light", "Bold"].map(|name| exported(font, &Target::Master(font.masters.iter().find(|m| font.master_label(m) == name).unwrap().id.clone())))
    };
    let first = lists(&font);
    assert_eq!(first[1], Lists { pages: vec![2], selection: vec![7], names: vec!["300 Font".into(), "301 Bold".into()] });
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    // A folder each: the UFOs of the two designspaces have the same names, and a save replaces none it did not read.
    for file in ["a/A.designspace", "b/B.glyphs", "c/C.designspace"] {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        run(&mut s, "file.saveAs", json!({"path": path}));
        assert_eq!(lists(s.font().unwrap()), first, "saved as {file}");
        s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        assert_eq!(lists(s.font().unwrap()), first, "{file} opened");
    }

    // The other way: lists of which Bold has less than Light.
    for (i, kind) in kinds().into_iter().filter(|kind| kind.key != "openTypeOS2Selection").enumerate() {
        let ufos = files(kind.key, Some(&kind.light.0), Some(&kind.bold.0));
        let mut font = read(&ufos);
        font.instances = Arc::default();
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        let path = dir.join(format!("D{i}.glyphs"));
        run(&mut s, "file.saveAs", json!({"path": path}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        assert_eq!(lists(s.font().unwrap()), [kind.light.1, kind.bold.1], "{} {i}", kind.key);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The first entry of a master hides the font's, which the reply says; the listing names the entry that counts, and Undo
/// brings the font's back.
#[test]
fn the_first_record_of_a_master_is_announced() {
    let record = "<dict><key>encodingID</key><integer>1</integer><key>languageID</key><integer>1033</integer><key>nameID</key><integer>300</integer>\
                  <key>platformID</key><integer>3</integer><key>string</key><string>Font</string></dict>";
    let mut s = Session::new();
    s.add_document(read(&files("openTypeNameRecords", Some(record), None)), None).unwrap();
    let names = |s: &Session| exported(s.font().unwrap(), &master("bold")).names;
    assert_eq!(names(&s), ["300 Font"]);
    let add = |s: &mut Session, text: &str| {
        run(s, "font.customParameters.add", json!({"scope": "master", "targets": "bold", "name": NAME_ENTRY, "value": text}))
    };
    let out = add(&mut s, "301; Bold");
    assert!(out["warnings"][0].as_str().unwrap().contains("`Bold` now uses its own name records instead of the font's."), "{out}");
    assert_eq!(names(&s), ["301 Bold"]);
    let listed = run(&mut s, "font.customParameters.effective", json!({"scope": "master", "target": "bold"}));
    let entry = listed["parameters"].as_array().unwrap().iter().find(|p| p["name"] == NAME_ENTRY).unwrap();
    assert_eq!((&entry["from"], &entry["value"]), (&json!("master"), &json!("301; Bold")), "{listed}");
    assert_eq!(add(&mut s, "302; More")["warnings"], Value::Null, "the second hides nothing more");
    for _ in 0..2 {
        run(&mut s, "edit.undo", json!({}));
    }
    assert_eq!(names(&s), ["300 Font"]);

    // The checkbox of a row says the same.
    run(&mut s, "edit.redo", json!({}));
    let mut check =
        |on: bool| run(&mut s, "font.customParameters.set", json!({"scope": "master", "targets": "bold", "name": NAME_ENTRY, "enabled": on}));
    assert_eq!(check(false)["warnings"], Value::Null);
    assert!(check(true)["warnings"][0].as_str().unwrap().contains("`Bold` now uses its own name records instead of the font's."));

    // So does another language of a name, from each of the commands that write one.
    let french = json!([{"language": "dflt", "value": "Duo"}, {"language": "FRA", "value": "Famille"}]);
    let row = json!([{"kind": "field", "key": "familyNames", "value": french}]);
    for (id, mut params) in [
        ("font.info.addField", json!({"key": "familyNames", "language": "FRA", "value": "Famille"})),
        ("font.info.setLocalizedValue", json!({"key": "familyNames", "language": "FRA", "value": "Famille"})),
        ("font.info.set", json!({"values": {"familyNames": french}})),
        ("font.info.pasteRows", json!({"rows": row})),
    ] {
        let mut s = Session::new();
        s.add_document(read(&files("openTypeNameRecords", Some(record), None)), None).unwrap();
        (params["scope"], params["targets"]) = (json!("master"), json!(["bold"]));
        let out = run(&mut s, id, params);
        assert!(out["warnings"].to_string().contains("`Bold` now uses its own name records instead of the font's."), "{id}: {out}");
        assert_eq!(names(&s), ["1 Famille"], "{id}");
    }
}
