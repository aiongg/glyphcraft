use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::{
    AlignmentZone, Axis, AxisLabel, AxisRange, Features, KernContext, Localized, NumberDef, PropertyValue, Snippet, StyleClass, metric,
};
use glyphcraft_plist::openstep;

use super::*;
use crate::Files;

fn s(files: &Files, path: &str) -> String {
    String::from_utf8(files[path].clone()).unwrap()
}

fn replaced(files: &Files, path: &str, from: &str, to: &str) -> Files {
    let before = s(files, path);
    assert!(before.contains(from), "{from} in {before}");
    let mut out = files.clone();
    out.insert(path.into(), before.replacen(from, to, 1).into_bytes());
    out
}

fn plist(t: &str) -> Value {
    openstep::parse(t).unwrap().root
}

fn param(name: &str, value: &str) -> Param {
    Param::new(name, plist(value))
}

fn off(p: Param) -> Param {
    Param { disabled: true, ..p }
}

fn stem(name: &str, horizontal: bool, filter: Option<&str>) -> StemDef {
    StemDef { name: name.into(), horizontal, filter: filter.map(str::to_string), ..Default::default() }
}

/// Font data of every kind a UFO's own files and glyphsLib's keys do not hold.
fn full() -> Font {
    let mut f = Font::new("Own Keys");
    f.source.glyphs_version = Some(3);
    {
        let info = Arc::make_mut(&mut f.info);
        info.date = Some("2026-10-08 12:00:00 +0200".into());
        let set = &mut info.settings;
        set.disables_automatic_alignment = Some(false);
        set.grid_length = Some(4.0);
        set.grid_sub_division = Some(10.0);
        set.keyboard_increment = Some(1.0);
        set.keyboard_increment_big = Some(12.5);
        set.keyboard_increment_huge = Some(150.0);
        set.keep_alternates_together = Some(true);
        set.preview_remove_overlap = Some(false);
        set.snap_to_objects = Some(true);
        set.font_type = Some("variable".into());
        set.extra.push(Family::Glyphs, "future", plist("(1, two)"));
        info.params.0 = vec![
            param("Filter", "\"RemoveOverlap\""),
            off(param("typoAscender", "820")),
            param("typoAscender", "810"),
            param("Filter", "\"Offset Curve;10\""),
            param("glyphOrder", "(B, A)"),
            param("Name Table Entry", "\"25 3; Own\""),
            off(param("typoAscender", "830")),
            param("Own Dictionary", "{a = (x); b = 1;}"),
        ];
        let own = PropertyValue::Localized(vec![
            Localized { language: "XYZ".into(), value: "no id".into(), extra: Default::default() },
            Localized { language: "dflt".into(), value: "plain".into(), extra: Default::default() },
        ]);
        info.properties.0.push(Property { key: "ownNames".into(), value: own, extra: Default::default() });
    }
    let mut filtered = MetricDef::new(metric::X_HEIGHT);
    filtered.filter = Some("case == 3".into());
    filtered.extra.push(Family::Glyphs, "future", text("kept"));
    let named = MetricDef { name: Some("small".into()), ..MetricDef::new(metric::CAP_HEIGHT) };
    let metrics = Arc::make_mut(&mut f.metrics);
    metrics.insert(1, filtered);
    metrics.extend([named, MetricDef::new("depth"), MetricDef::new(metric::ITALIC_ANGLE)]);
    f.stems = Arc::new(vec![stem("bar", false, None), stem("cross", true, Some("script == \"latin\"")), stem("", false, None)]);
    f.numbers = Arc::new(vec![NumberDef { name: "gap".into(), ..Default::default() }, NumberDef { name: "rise".into(), ..Default::default() }]);
    {
        let m = &mut Arc::make_mut(&mut f.masters)[0];
        let value = |pos: f64, over: f64| MetricValue { pos, over };
        m.metric_values.insert(1, value(510.0, 9.0));
        m.metric_values.extend([value(560.0, 11.0), value(-90.0, -7.0), value(6.5, 2.0)]);
        m.zones = vec![AlignmentZone { pos: 300.0, size: 6.0 }, AlignmentZone { pos: 700.0, size: 3.0 }];
        m.stem_values = vec![82.0, 64.5, 90.0];
        m.number_values = vec![12.25, -3.0];
        m.visible = true;
        m.icon = Some(String::new());
        m.name_parts.weight = Some("Regular".into());
        // The default source's own value of a parameter the font states too.
        m.params.0 = vec![off(param("winAscent", "990")), param("typoAscender", "790"), param("Filter", "\"Roughen;1;1;1\"")];
    }
    {
        let k = Arc::make_mut(&mut f.kerning);
        k.ltr.set("m01", "public.kern1.round", "T", -40.0);
        k.ltr.set("m01", "A", "public.kern2.round", -20.0);
        k.rtl.set("m01", "@MMK_R_beh", "@MMK_L_reh", -15.5);
        k.rtl.set("m01", "@MMK_R_beh", "x", 7.0);
        k.rtl.set("m01", "y", "z", -5.0);
        k.vertical.set("m01", "@MMK_B_low", "A", 30.0);
        k.vertical.set("m01", "B", "A", 10.5);
        k.context.push(KernContext { context: "A' B".into(), values: vec![("m01".into(), -20.0)] });
    }
    for (name, left, right) in [("O", Some("round"), Some("round")), ("b", Some("beh"), Some("behEnd")), ("r", None, Some("reh"))] {
        let mut g = f.glyph_mut(name).unwrap();
        g.kern_groups.left = left.map(str::to_string);
        g.kern_groups.right = right.map(str::to_string);
    }
    f.glyph_mut("A").unwrap().kern_groups.top = Some("peak".into());
    f.glyph_mut("B").unwrap().kern_groups.bottom = Some("low".into());
    f.features = Arc::new(Features {
        prefixes: vec![Snippet { name: "Setup".into(), code: "languagesystem DFLT dflt;".into(), notes: "first".into(), ..Default::default() }],
        classes: vec![Snippet { name: "Caps".into(), code: "A B".into(), notes: "of\nmine".into(), ..Default::default() }],
        ..Default::default()
    });
    f
}

/// [`full`] with axes and instances, as one UFO holds a family of one master.
fn family() -> Font {
    let mut f = full();
    let label = AxisLabel { name: "Bold".into(), user_value: 700.0, user_minimum: Some(650.0), elidable: true, ..Default::default() };
    f.axes = Arc::new(vec![
        Axis {
            name: "Weight".into(),
            tag: "wght".into(),
            range: Some(AxisRange { minimum: 100.0, default: 400.0, maximum: 900.0 }),
            labels: vec![label],
            ordering: Some(1),
            ..Default::default()
        },
        Axis { name: "Italic".into(), tag: "ital".into(), hidden: true, values: vec![0.0, 1.0], ..Default::default() },
    ]);
    Arc::make_mut(&mut f.masters)[0].location = vec![90.0, 0.0];
    f.instances = Arc::new(instances());
    f
}

fn instances() -> Vec<Instance> {
    let mut data = Dict::new();
    data.insert("org.example", number(3.0));
    vec![
        Instance { name: "VF".into(), kind: Some("variable".into()), id: Some("I-3".into()), ..Default::default() },
        Instance {
            name: "Bold".into(),
            location: vec![700.0, 0.0],
            id: Some("I-1".into()),
            visible: false,
            exports: false,
            is_bold: true,
            weight_class: Some(StyleClass::Name("Bold".into())),
            width_class: Some(StyleClass::Number(4.0)),
            params: glyphcraft_model::Params(vec![
                off(param("winAscent", "900")),
                param("Filter", "\"RemoveOverlap\""),
                param("familyName", "\"Other\""),
                param("Filter", "\"Roughen;1;1;1\""),
            ]),
            user_data: glyphcraft_model::UserData(data),
            ..Default::default()
        },
        Instance { name: "Icons".into(), location: vec![400.0, 1.0], kind: Some("iconSet".into()), ..Default::default() },
    ]
}

/// The data of the two fonts is the same: what a UFO's reader keeps of the files is left out, and
/// a property list's dictionaries have no order.
#[track_caller]
fn assert_same(back: &Font, font: &Font) {
    fn params(p: &glyphcraft_model::Params) -> Vec<Value> {
        p.0.iter().map(|p| p.encode(false)).collect()
    }
    assert_eq!(params(&back.info.params), params(&font.info.params));
    assert_eq!(back.info.properties, font.info.properties);
    assert_eq!(settings_fields(&back.info.settings).0, settings_fields(&font.info.settings).0);
    assert_eq!((&back.info.date, &back.info.user_data), (&font.info.date, &font.info.user_data));
    assert_eq!((&back.metrics, &back.stems, &back.numbers, &back.axes), (&font.metrics, &font.stems, &font.numbers, &font.axes));
    assert_eq!(back.masters.len(), font.masters.len());
    for (b, m) in back.masters.iter().zip(font.masters.iter()) {
        assert_eq!((&b.id, &b.name, &b.location), (&m.id, &m.name, &m.location));
        assert_eq!((&b.metric_values, &b.zones, &b.stem_values, &b.number_values), (&m.metric_values, &m.zones, &m.stem_values, &m.number_values));
        assert_eq!((&b.icon, &b.name_parts, b.visible), (&m.icon, &m.name_parts, m.visible));
        assert_eq!((params(&b.params), &b.properties, &b.user_data), (params(&m.params), &m.properties, &m.user_data), "master `{}`", m.name);
    }
    assert_eq!(back.instances.len(), font.instances.len());
    for (b, i) in back.instances.iter().zip(font.instances.iter()) {
        assert_eq!(instance_fields(b, font.axes.len()).0, instance_fields(i, font.axes.len()).0, "instance `{}`", i.name);
        assert_eq!((params(&b.params), &b.properties), (params(&i.params), &i.properties), "instance `{}`", i.name);
    }
    assert_eq!(back.kerning, font.kerning);
    assert_eq!(back.features, font.features);
    for (b, g) in back.glyphs.iter().zip(font.glyphs.iter()) {
        assert_eq!((&b.name, &b.kern_groups), (&g.name, &g.kern_groups));
        assert!(b.layers.iter().all(|l| l.info.user_data.is_empty()), "glyph `{}`", b.name);
    }
}

#[test]
fn a_ufo_saved_and_opened_again_is_the_document() {
    let font = family();
    let files = ufo::write(&font).unwrap();
    let (back, warnings) = ufo::read_reporting(&files).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_same(&back, &font);
    assert_eq!(ufo::write(&back).unwrap(), files, "saved again unedited, it is the same");
    assert_eq!(ufo::info_losses(&font), Vec::<String>::new());
    // Other tools see what they can: the right-to-left pairs have changed sides, and their glyphs' groups too.
    let kerning = s(&files, "kerning.plist");
    assert!(kerning.contains("<key>public.kern1.beh</key>") && kerning.contains("<key>public.kern2.reh</key>"), "{kerning}");
    let groups = s(&files, "groups.plist");
    assert!(groups.contains("<key>public.kern1.beh</key>\n    <array>\n      <string>b</string>"), "{groups}");
    assert!(groups.contains("<key>public.kern2.behEnd</key>") && groups.contains("<key>public.kern2.reh</key>"), "{groups}");
}

/// Two masters with different values, one of them the other source of a designspace.
fn two_masters() -> Font {
    let mut f = full();
    f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }]);
    f.instances = Arc::new(instances());
    for i in Arc::make_mut(&mut f.instances) {
        i.location.truncate(1);
    }
    Arc::make_mut(&mut f.masters)[0].location = vec![400.0];
    let mut bold = f.masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Dark".into();
    // A designspace writes six decimals.
    bold.location = vec![700.123_456_789];
    bold.visible = false;
    bold.metric_values[1].pos = 530.0;
    bold.metric_values.truncate(7);
    bold.zones = vec![AlignmentZone { pos: 310.0, size: 5.0 }];
    bold.stem_values = vec![140.0, 100.0, 150.0];
    bold.number_values = vec![8.0];
    bold.params.0 = vec![param("typoAscender", "801"), off(param("typoAscender", "802"))];
    Arc::make_mut(&mut f.masters).push(bold);
    for name in f.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
        let mut g = f.glyph_mut(&name).unwrap();
        let mut l = g.layers[0].clone();
        (l.id, l.master) = ("m02".into(), "m02".into());
        g.layers.push(l);
    }
    let k = Arc::make_mut(&mut f.kerning);
    k.ltr.set("m02", "public.kern1.round", "T", -60.0);
    k.rtl.set("m02", "@MMK_R_beh", "@MMK_L_reh", -25.0);
    k.vertical.set("m02", "B", "A", 11.0);
    k.context[0].values.push(("m02".into(), -30.0));
    f
}

#[test]
fn a_designspace_saved_and_opened_again_is_the_document() {
    let font = two_masters();
    let out = designspace::write(&font).unwrap();
    let (back, warnings) = designspace::read_reporting(&out.document, &out.ufos).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    let mut want = font.clone();
    // The document's elements give the axes a range, and may give their maps and the default source
    // as parameters.
    assert_eq!(back.axes.iter().map(|a| (a.name.as_str(), a.tag.as_str())).collect::<Vec<_>>(), [("Weight", "wght")]);
    want.axes = back.axes.clone();
    let made: Vec<Param> = back.info.params.0.iter().filter(|p| IN_DOCUMENT.contains(&p.name.as_str())).cloned().collect();
    Arc::make_mut(&mut want.info).params.0.extend(made);
    assert_same(&back, &want);
    let again = designspace::write(&back).unwrap();
    assert_eq!((again.document, again.ufos), (out.document, out.ufos), "saved again unedited, it is the same");
    assert_eq!(designspace::info_losses(&font), Vec::<String>::new());
}

#[test]
fn what_another_tool_changed_wins_and_the_rest_stays() {
    let font = full();
    let files = ufo::write(&font).unwrap();
    // A right-to-left pair, a left-to-right one, and one taken out.
    let edited = replaced(&files, "kerning.plist", "<real>-15.5</real>", "<integer>-99</integer>");
    let edited = replaced(&edited, "kerning.plist", "<integer>-40</integer>", "<integer>-41</integer>");
    let edited =
        replaced(&edited, "kerning.plist", "\n    <key>y</key>\n    <dict>\n      <key>z</key>\n      <integer>-5</integer>\n    </dict>", "");
    // The parameter the default source states itself, a metric, a stem and a zone.
    let edited = replaced(
        &edited,
        "fontinfo.plist",
        "<key>openTypeOS2TypoAscender</key>\n    <integer>790</integer>",
        "<key>openTypeOS2TypoAscender</key>\n    <integer>777</integer>",
    );
    let edited =
        replaced(&edited, "fontinfo.plist", "<key>descender</key>\n    <integer>-200</integer>", "<key>descender</key>\n    <integer>-210</integer>");
    let edited = replaced(&edited, "fontinfo.plist", "<real>64.5</real>", "<integer>65</integer>");
    let edited = replaced(&edited, "fontinfo.plist", "<integer>306</integer>", "<integer>308</integer>");
    let (back, warnings) = ufo::read_reporting(&edited).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    let k = &back.kerning;
    assert_eq!(k.rtl.get("m01", "@MMK_R_beh", "@MMK_L_reh"), Some(-99.0));
    assert_eq!((k.rtl.get("m01", "@MMK_R_beh", "x"), k.rtl.get("m01", "y", "z")), (Some(7.0), None));
    assert_eq!((k.ltr.get("m01", "public.kern1.round", "T"), k.ltr.pair_count()), (Some(-41.0), 2));
    let m = &back.masters[0];
    assert_eq!(m.params.get("typoAscender"), Some(&number(777.0)), "in the master, whose value the file shows");
    assert_eq!(m.params.0.len(), 3);
    assert_eq!(back.info.params.get("typoAscender"), Some(&number(810.0)));
    assert_eq!(back.metric_pos(m, metric::DESCENDER, 0.0), -210.0);
    assert_eq!(back.metrics, font.metrics, "the names and filters stay");
    assert_eq!(m.metric_values[1], MetricValue { pos: 510.0, over: 9.0 });
    assert_eq!(m.stem_values, [82.0, 65.0, 90.0]);
    assert!(
        m.zones.contains(&AlignmentZone { pos: 300.0, size: 8.0 }) && !m.zones.contains(&AlignmentZone { pos: 300.0, size: 6.0 }),
        "{:?}",
        m.zones
    );
    assert_eq!(back.numbers, font.numbers);
    assert_eq!(ufo::write(&back).unwrap(), edited, "an unedited save leaves the other tool's file as it is");
}

#[test]
fn damaged_and_unknown_entries_are_reported_and_stay() {
    let files = ufo::write(&full()).unwrap();
    let damaged =
        replaced(&files, "lib.plist", "<key>gridLength</key>\n      <integer>4</integer>", "<key>gridLength</key>\n      <string>four</string>");
    let damaged = replaced(&damaged, "lib.plist", "<key>gridSubDivision</key>", "<key>gridFromTheFuture</key>");
    let damaged = replaced(
        &damaged,
        "lib.plist",
        "<key>com.glyphcraft.stems</key>\n    <array>",
        "<key>com.glyphcraft.stems</key>\n    <array>\n      <true/>",
    );
    let damaged = replaced(
        &damaged,
        "glyphs/A_.glif",
        "<key>topKerningGroup</key>\n        <string>peak</string>",
        "<key>topKerningGroup</key>\n        <integer>1</integer>",
    );
    let (mut back, warnings) = ufo::read_reporting(&damaged).unwrap();
    let said = warnings.join("\n");
    for part in ["`com.glyphcraft.settings` › `gridLength`", "› `gridFromTheFuture`", "`com.glyphcraft.stems`", "› `topKerningGroup` of glyph `A`"]
    {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!((back.info.settings.grid_length, back.info.settings.keyboard_increment_big), (None, Some(12.5)), "the sound parts are read");
    assert_eq!(back.masters[0].stem_values, [64.5, 82.0, 90.0], "the file's own stems, horizontal ones first");
    assert_eq!(ufo::write(&back).unwrap(), damaged, "an unedited save leaves them as they are");
    // An edit replaces the damaged part it is about, and leaves the unknown one.
    Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
    let lib = s(&ufo::write(&back).unwrap(), "lib.plist");
    assert!(lib.contains("<key>gridLength</key>\n      <integer>5</integer>") && lib.contains("gridFromTheFuture"), "{lib}");
}

#[test]
fn entries_of_wrong_types_never_keep_a_file_from_opening() {
    let plain = ufo::write(&Font::new("Plain")).unwrap();
    let values = [
        "<string>x</string>",
        "<integer>3</integer>",
        "<array><integer>1</integer></array>",
        "<array><dict><key>name</key><integer>1</integer></dict></array>",
        "<dict><key>pairs</key><dict><key>A</key><integer>1</integer></dict></dict>",
        "<dict><key>A</key><dict><key>B</key><string>x</string></dict></dict>",
        "<dict/>",
        "<array/>",
    ];
    for key in LIB_KEYS {
        for v in values {
            let mut files = plain.clone();
            let entry = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>{key}</key>{v}</dict></plist>");
            files.insert("lib.plist".into(), entry.into_bytes());
            let font = ufo::read(&files).unwrap_or_else(|e| panic!("{key} {v}: {e}"));
            font.check().unwrap();
            assert!(!font.masters[0].metric_values.is_empty() || key == METRICS, "{key} {v}");
        }
    }
}

#[test]
fn files_that_hold_everything_get_no_key() {
    let own = |files: &Files| {
        files.iter().filter(|(_, v)| String::from_utf8_lossy(v).contains("com.glyphcraft.")).map(|(k, _)| k.clone()).collect::<Vec<_>>()
    };
    assert_eq!(own(&ufo::write(&Font::new("Plain")).unwrap()), Vec::<String>::new());
    // A UFO with values other tools wrote in ways ours does not: no key on an unedited save.
    let mut files = ufo::write(&Font::new("Plain")).unwrap();
    let info = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>ascender</key><real>750.5</real><key>postscriptStemSnapV</key><array/>\
                <key>postscriptBlueValues</key><array><integer>-10</integer><integer>0</integer><integer>500</integer><integer>500</integer></array>\
                <key>openTypeOS2Panose</key><array><integer>2</integer></array><key>openTypeNameRecords</key><array/></dict></plist>";
    files.insert("fontinfo.plist".into(), info.as_bytes().to_vec());
    let font = ufo::read(&files).unwrap();
    assert_eq!(own(&ufo::write(&font).unwrap()), Vec::<String>::new());
    // One gets the key it needs, and loses it with the data.
    let mut font = font;
    Arc::make_mut(&mut font.info).settings.grid_length = Some(2.0);
    let with = ufo::write(&font).unwrap();
    assert_eq!(own(&with), ["lib.plist"]);
    let mut font = ufo::read(&with).unwrap();
    assert_eq!(font.info.settings.grid_length, Some(2.0));
    Arc::make_mut(&mut font.info).settings.grid_length = None;
    assert_eq!(own(&ufo::write(&font).unwrap()), Vec::<String>::new());
}

#[test]
fn a_pair_of_both_directions_keeps_both_values() {
    let first = |first: &str, seconds: &[(&str, f64)]| KernFirst {
        first: first.into(),
        seconds: seconds.iter().map(|(s, v)| ((*s).to_string(), *v)).collect(),
    };
    let ltr = vec![first("A", &[("B", 1.0), ("C", 2.0)]), first("public.kern1.x", &[("public.kern2.y", 3.0)])];
    let rtl = vec![first("@MMK_R_x", &[("@MMK_L_y", 4.0), ("D", 5.0)]), first("A", &[("C", 6.0)]), first("E", &[("F", 7.0)])];
    let mut merged = ltr.clone();
    let hidden = merge_pairs(&mut merged, &rtl);
    assert_eq!(
        merged,
        [first("A", &[("B", 1.0), ("C", 6.0)]), first("public.kern1.x", &[("public.kern2.y", 4.0), ("D", 5.0)]), first("E", &[("F", 7.0)])],
        "the file has the right-to-left value"
    );
    assert_eq!(hidden, [first("public.kern1.x", &[("public.kern2.y", 3.0)]), first("A", &[("C", 2.0)])]);
    assert_eq!(split_pairs(&mut merged, rtl.clone(), &hidden), rtl);
    assert_eq!(merged, ltr);
}

#[test]
fn one_master_of_a_family_and_a_built_ufo_do_not_carry_the_family() {
    let font = two_masters();
    let part = s(&ufo::write_one(&font, "m02").unwrap(), "lib.plist");
    assert!(part.contains(NUMBERS) && !part.contains(INSTANCES) && !part.contains(AXES), "{part}");
    let losses = ufo::info_losses_for(&font, FilesFrom::PerMaster);
    assert!(losses.iter().any(|l| l.starts_with("instance `Bold`: id")), "{losses:?}");
    let built = ufo::write_built(&font, "m02").unwrap();
    assert!(!s(&built, "lib.plist").contains("com.glyphcraft."));
    assert!(s(&built, "kerning.plist").contains("<key>public.kern2.reh</key>\n      <integer>-25</integer>"));
}

#[test]
fn an_instance_changed_by_another_tool_keeps_what_the_document_cannot_say() {
    let out = designspace::write(&two_masters()).unwrap();
    let document = out.document.replacen("stylename=\"Bold\"", "stylename=\"Heavy\"", 1);
    assert_ne!(document, out.document);
    let back = designspace::read(&document, &out.ufos).unwrap();
    let names: Vec<&str> = back.instances.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["VF", "Heavy", "Icons"], "in the order they had");
    let i = &back.instances[1];
    // The file name the document states is no longer the one the names give.
    let own = i.params.0.iter().filter(|p| p.name != "UFO Filename").count();
    assert_eq!((i.id.as_deref(), i.visible, own), (Some("I-1"), false, 4));
    let ufos: BTreeMap<String, Files> = out.ufos.clone();
    let again = designspace::write(&back).unwrap();
    assert_eq!((again.document, again.ufos), (document, ufos));
}
