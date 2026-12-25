use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::{
    AlignmentZone, Axis, AxisLabel, AxisRange, Features, KernContext, Localized, NumberDef, Params, PerAxis, PropertyValue, Snippet, StyleClass,
    blue_values, metric,
};
use glyphcraft_plist::{openstep, xmlplist};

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
    f.metrics.edit().insert(1, filtered);
    f.metrics.edit().extend([named, MetricDef::new("depth"), MetricDef::new(metric::ITALIC_ANGLE)]);
    f.stems = vec![stem("bar", false, None), stem("cross", true, Some("script == \"latin\"")), stem("", false, None)].into();
    f.numbers = vec![NumberDef { name: "gap".into(), ..Default::default() }, NumberDef { name: "rise".into(), ..Default::default() }].into();
    {
        let m = &mut Arc::make_mut(&mut f.masters)[0];
        for (place, pos, over) in [(1, 510.0, 9.0), (6, 560.0, 11.0), (7, -90.0, -7.0), (8, 6.5, 2.0)] {
            m.metric_values.set(f.metrics[place].id, MetricValue { pos, over });
        }
        m.zones = vec![AlignmentZone { pos: 300.0, size: 6.0 }, AlignmentZone { pos: 700.0, size: 3.0 }];
        m.stem_values = glyphcraft_model::Keyed::as_read(vec![82.0, 64.5, 90.0]);
        m.number_values = glyphcraft_model::Keyed::as_read(vec![12.25, -3.0]);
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
    // Numbered as a file read again is, for the fonts to be compared.
    f.as_file().into_owned()
}

/// [`full`] with axes and instances, as one UFO holds a family of one master.
fn family() -> Font {
    let mut f = full();
    let label = AxisLabel { name: "Bold".into(), user_value: 700.0, user_minimum: Some(650.0), elidable: true, ..Default::default() };
    f.axes = vec![
        Axis {
            name: "Weight".into(),
            tag: "wght".into(),
            range: Some(AxisRange { minimum: 100.0, default: 400.0, maximum: 900.0 }),
            labels: vec![label],
            ordering: Some(1),
            ..Default::default()
        },
        Axis { name: "Italic".into(), tag: "ital".into(), hidden: true, values: vec![0.0, 1.0], ..Default::default() },
    ]
    .into();
    Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![90.0, 0.0]);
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
            location: PerAxis::as_read(vec![700.0, 0.0]),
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
        Instance { name: "Icons".into(), location: PerAxis::as_read(vec![400.0, 1.0]), kind: Some("iconSet".into()), ..Default::default() },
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
        assert_eq!(instance_fields(b, &font.axes, true).0, instance_fields(i, &font.axes, true).0, "instance `{}`", i.name);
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
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    f.instances = Arc::new(instances());
    for i in Arc::make_mut(&mut f.instances) {
        // The variable font has no location.
        i.location = PerAxis::as_read(i.location.in_order(&f.axes).iter().take(1).copied().collect());
    }
    Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![400.0]);
    let mut bold = f.masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Dark".into();
    // A designspace writes six decimals.
    bold.location = PerAxis::as_read(vec![700.123_456_789]);
    bold.visible = false;
    bold.metric_values.on_mut(f.metrics[1].id).unwrap().pos = 530.0;
    for def in &f.metrics[7..] {
        bold.metric_values.take(def.id);
    }
    bold.zones = vec![AlignmentZone { pos: 310.0, size: 5.0 }];
    bold.stem_values = glyphcraft_model::Keyed::as_read(vec![140.0, 100.0, 150.0]);
    bold.number_values = glyphcraft_model::Keyed::as_read(vec![8.0]);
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

/// What a `.glyphs` file has on its axes beyond the model's fields, an item it could not read too.
#[test]
fn the_axes_extra_data_comes_back_from_a_designspace() {
    let mut font = two_masters();
    let mut odd = Axis::default();
    odd.extra.push(Family::Glyphs, "com.glyphcraft.glyphsUnreadItem", text("Odd"));
    font.axes.edit()[0].extra.push(Family::Glyphs, "hidden", plist("2"));
    font.axes.edit().push(odd);
    let odd = font.axes.last().unwrap().id;
    for m in Arc::make_mut(&mut font.masters) {
        m.location.set(odd, 50.0);
    }
    let extras = |f: &Font| f.axes.iter().map(|a| (a.name.clone(), a.extra.clone())).collect::<Vec<_>>();
    let out = designspace::write(&font).unwrap();
    let (back, warnings) = designspace::read_reporting(&out.document, &out.ufos).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(extras(&back), extras(&font));
    assert_eq!(designspace::info_losses(&font), Vec::<String>::new());
    let again = designspace::write(&back).unwrap();
    assert_eq!((again.document, again.ufos), (out.document, out.ufos), "saved again unedited, it is the same");
}

/// The older origin parameter has no element and no glyphsLib key in a designspace: our own key
/// brings it back, so it is no loss.
#[test]
fn the_older_origin_parameter_comes_back_from_a_designspace_and_is_no_loss() {
    const OLDER: &str = glyphcraft_model::axes::ORIGIN_BY_NAME;
    let mut font = two_masters();
    let first = font.masters[0].name.clone();
    Arc::make_mut(&mut font.info).params.0.push(param(OLDER, &format!("\"{first}\"")));
    let out = designspace::write(&font).unwrap();
    let back = designspace::read(&out.document, &out.ufos).unwrap();
    assert_eq!(back.info.params.get(OLDER).and_then(Value::as_str), Some(first.as_str()));
    assert_eq!(designspace::info_losses(&font), Vec::<String>::new());
}

/// Two masters, Regular at 400 and Dark at 700, and the older origin parameter naming `origin`.
fn with_older_origin_at(origin: &str) -> Font {
    let mut f = Font::new("Duo");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let masters = Arc::make_mut(&mut f.masters);
    masters.push(Master { id: "m02".into(), ..masters[0].clone() });
    for (m, (name, at)) in masters.iter_mut().zip([("Regular", 400.0), ("Dark", 700.0)]) {
        m.name = name.into();
        m.location = PerAxis::as_read(vec![at]);
    }
    for i in 0..f.glyphs.len() {
        f.glyphs.get_mut_at(i).unwrap().layers.push(glyphcraft_model::Layer::new("m02", 500.0));
    }
    Arc::make_mut(&mut f.info).params.0.push(param(glyphcraft_model::axes::ORIGIN_BY_NAME, origin));
    f
}

/// The older origin parameter names the default source, so it follows what another tool does to
/// that: here the font's lib is copied to the source that becomes the default, or the default
/// source's style is renamed.
#[test]
fn the_older_origin_parameter_follows_the_default_source_of_an_edited_designspace() {
    let older = |f: &Font| f.info.params.get(glyphcraft_model::axes::ORIGIN_BY_NAME).and_then(Value::as_str).map(str::to_string);
    let origin = |f: &Font| glyphcraft_model::axes::origin(f).map(|m| m.name.clone());

    let out = designspace::write(&with_older_origin_at("Dark")).unwrap();
    let back = designspace::read(&out.document, &out.ufos).unwrap();
    assert_eq!((older(&back).as_deref(), origin(&back).as_deref()), (Some("Dark"), Some("Dark")));
    let document = out.document.replacen(" default=\"700\"", " default=\"400\"", 1);
    assert_ne!(document, out.document);
    let mut ufos = out.ufos.clone();
    let lib = ufos[&back_file(&ufos, "Dark")]["lib.plist"].clone();
    ufos.get_mut(&back_file(&out.ufos, "Regular")).unwrap().insert("lib.plist".into(), lib);
    let back = designspace::read(&document, &ufos).unwrap();
    assert!(back.info.params.get(ORIGIN).is_none(), "the names give the new default");
    assert_eq!((older(&back).as_deref(), origin(&back).as_deref()), (Some("Regular"), Some("Regular")));

    let out = designspace::write(&with_older_origin_at("Regular")).unwrap();
    let mut ufos = out.ufos.clone();
    let file = back_file(&ufos, "Regular");
    let renamed = replaced(&ufos[&file], "fontinfo.plist", "<string>Regular</string>", "<string>Book</string>");
    ufos.insert(file, renamed);
    let back = designspace::read(&out.document, &ufos).unwrap();
    assert_eq!((older(&back).as_deref(), back.masters[0].name.as_str()), (Some("Book"), "Book"));
}

/// What happens to a designspace: the user edits the open font, saves it or opens the files; another
/// tool edits the files.
#[derive(Clone, Copy, Debug)]
enum Step {
    Set(&'static str, &'static str),
    Clear(&'static str),
    Save,
    Open,
    /// Another tool puts the axis's default at this value.
    ToolDefault(&'static str),
    /// Another tool adds a source, Medium at 550, with none of our keys.
    ToolAdds,
    /// Another tool takes out the source with this name.
    ToolRemoves(&'static str),
}

/// The place in `document` of the value of the only axis's `default`.
fn default_at(document: &str) -> std::ops::Range<usize> {
    let start = document.find(" default=\"").unwrap() + " default=\"".len();
    start..start + document[start..].find('"').unwrap()
}

/// The names of the UFOs with an entry of the font's own data.
fn holders(ufos: &BTreeMap<String, Files>) -> Vec<String> {
    let holds = |f: &Files| f.contains_key("lib.plist") && FONT_KEYS.iter().any(|k| s(f, "lib.plist").contains(&format!("<key>{k}</key>")));
    ufos.iter().filter(|(_, f)| holds(f)).map(|(name, _)| name.clone()).collect()
}

/// [`with_older_origin_at`] without that parameter, with font data only our own keys hold.
fn with_font_data() -> Font {
    let mut f = with_older_origin_at("Regular");
    let info = Arc::make_mut(&mut f.info);
    info.params.0 = vec![param("Filter", "\"RemoveOverlap\"")];
    info.settings.grid_length = Some(4.0);
    info.date = Some("2026-10-08 12:00:00 +0200".into());
    let own = PropertyValue::Localized(vec![Localized { language: "XYZ".into(), value: "no id".into(), extra: Default::default() }]);
    info.properties.0.push(Property { key: "ownNames".into(), value: own, extra: Default::default() });
    f
}

/// The origin parameter the user set last, or the default source another tool chose since, is what
/// the saved file says and what the next opening shows; the font's data is found in whichever
/// source holds it, and a save leaves it in the default source alone.
#[test]
fn the_default_source_and_the_font_data_survive_edits_here_and_in_other_tools() {
    use Step::*;
    const OLDER: &str = ORIGIN_BY_NAME;
    // The name, the steps before the last save and opening, and then the origin parameter, the older
    // one and the axis's default. Regular (m01) is at 400, Dark (m02) at 700; the names give Regular.
    type Case = (&'static str, &'static [Step], Option<&'static str>, Option<&'static str>, &'static str);
    let cases: [Case; 17] = [
        ("nothing set", &[], None, None, "400"),
        ("new, set", &[Set(ORIGIN, "m02")], Some("m02"), None, "700"),
        ("new, set to what the names give", &[Set(ORIGIN, "m01")], Some("m01"), None, "400"),
        ("new, set by name", &[Set(ORIGIN, "Dark")], Some("Dark"), None, "700"),
        ("new, set to no master", &[Set(ORIGIN, "gone")], Some("gone"), None, "400"),
        ("opened, set", &[Save, Open, Set(ORIGIN, "m02")], Some("m02"), None, "700"),
        ("opened, changed", &[Set(ORIGIN, "m02"), Save, Open, Set(ORIGIN, "m01")], Some("m01"), None, "400"),
        ("opened, cleared", &[Set(ORIGIN, "m02"), Save, Open, Clear(ORIGIN)], None, None, "400"),
        ("changed after a save", &[Save, Open, Set(ORIGIN, "m02"), Save, Set(ORIGIN, "m01")], Some("m01"), None, "400"),
        ("opened, older one set", &[Save, Open, Set(OLDER, "Dark")], None, Some("Dark"), "700"),
        ("opened, older one cleared", &[Set(OLDER, "Dark"), Save, Open, Clear(OLDER)], None, None, "400"),
        ("moved by a tool", &[Save, ToolDefault("700"), Open], Some("m02"), None, "700"),
        ("set, moved by a tool", &[Set(ORIGIN, "m02"), Save, ToolDefault("400"), Open], Some("m01"), None, "400"),
        ("moved by a tool, set", &[Save, ToolDefault("700"), Open, Set(ORIGIN, "m01")], Some("m01"), None, "400"),
        ("moved to an added source", &[Save, ToolAdds, ToolDefault("550"), Open], Some("m03"), None, "550"),
        ("source removed", &[Set(ORIGIN, "m01"), Save, ToolRemoves("m02"), Open], Some("m01"), None, "400"),
        (
            "moved, added, saved, the first holder removed",
            &[Set(ORIGIN, "m02"), Save, ToolDefault("400"), ToolAdds, Open, Save, ToolRemoves("m02"), Open],
            Some("m01"),
            None,
            "400",
        ),
    ];
    let data = |f: &Font| {
        let filter = f.info.params.get("Filter").and_then(Value::as_str).map(str::to_string);
        (filter, f.info.settings.grid_length, f.info.date.clone(), f.info.properties.clone())
    };
    let set = |f: &Font, name: &str| f.info.params.get(name).and_then(Value::as_str).map(str::to_string);
    for (name, steps, origin, older, default) in cases {
        let mut font = with_font_data();
        let want = data(&font);
        let (mut document, mut ufos) = (String::new(), BTreeMap::new());
        for step in steps.iter().copied().chain([Save, Open]) {
            match step {
                Set(p, v) => Arc::make_mut(&mut font.info).params.set(p, text(v)),
                Clear(p) => assert_eq!(Arc::make_mut(&mut font.info).params.remove(p), 1, "{name}"),
                Save => {
                    let out = designspace::write(&font).unwrap();
                    (document, ufos) = (out.document, out.ufos);
                    let style = match &document[default_at(&document)] {
                        "400" => "Regular",
                        "550" => "Medium",
                        "700" => "Dark",
                        other => panic!("{name}: the default {other}"),
                    };
                    assert_eq!(holders(&ufos), [back_file(&ufos, style)], "{name}: one copy, in the default source");
                }
                Open => font = designspace::read(&document, &ufos).unwrap(),
                ToolDefault(v) => document.replace_range(default_at(&document), v),
                ToolAdds => {
                    let mut medium = Font::new("Duo");
                    Arc::make_mut(&mut medium.masters)[0].name = "Medium".into();
                    ufos.insert("Medium.ufo".into(), ufo::write(&medium).unwrap());
                    let source = "<source filename=\"Medium.ufo\" name=\"m03\" stylename=\"Medium\"><location>\
                                  <dimension name=\"Weight\" xvalue=\"550\"/></location></source></sources>";
                    document = document.replacen("</sources>", source, 1);
                }
                ToolRemoves(id) => {
                    let at = document.find(&format!(" name=\"{id}\"")).unwrap();
                    let (start, end) = (document[..at].rfind("<source ").unwrap(), at + document[at..].find("</source>").unwrap());
                    document.replace_range(start..end + "</source>".len(), "");
                }
            }
        }
        assert_eq!((set(&font, ORIGIN).as_deref(), set(&font, OLDER).as_deref()), (origin, older), "{name}");
        assert_eq!(&document[default_at(&document)], default, "{name}: {document}");
        assert_eq!(data(&font), want, "{name}");
        let losses = designspace::info_losses(&font);
        assert!(!losses.iter().any(|l| l.contains("Font Origin")), "{name}: {losses:?}");
        let again = designspace::write(&font).unwrap();
        assert_eq!((again.document, again.ufos), (document, ufos), "{name}: saved again unedited, it is the same");
    }
}

/// Sources that each hold font data, as UFOs exported one by one do: the default source's is the
/// font's, and what the others say otherwise is reported.
#[test]
fn of_several_copies_of_the_font_data_the_default_sources_is_used() {
    let out = designspace::write(&with_font_data()).unwrap();
    let (regular, dark) = (back_file(&out.ufos, "Regular"), back_file(&out.ufos, "Dark"));
    for (grid, warned) in [("4", false), ("9", true)] {
        let mut ufos = out.ufos.clone();
        let from = "<key>gridLength</key>\n      <integer>4</integer>";
        let copy = replaced(&ufos[&regular], "lib.plist", from, &from.replace('4', grid));
        ufos.get_mut(&dark).unwrap().insert("lib.plist".into(), copy["lib.plist"].clone());
        assert_eq!(holders(&ufos).len(), 2);
        let (font, warnings) = designspace::read_reporting(&out.document, &ufos).unwrap();
        assert_eq!(font.info.settings.grid_length, Some(4.0));
        assert_eq!(warnings.iter().any(|w| w.contains("`Dark`")), warned, "{warnings:?}");
        assert_eq!(holders(&designspace::write(&font).unwrap().ufos), std::slice::from_ref(&regular));
    }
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
    assert_eq!(m.metric_values.on(back.metrics[1].id), Some(&MetricValue { pos: 510.0, over: 9.0 }));
    assert_eq!(*m.stem_values.in_order(&back.stems), [82.0, 65.0, 90.0]);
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
    assert_eq!(*back.masters[0].stem_values.in_order(&back.stems), [64.5, 82.0, 90.0], "the file's own stems, horizontal ones first");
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

/// The text from `from` to the end of the next `to`.
fn part<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let rest = text.find(from).and_then(|start| text.get(start..)).unwrap_or_else(|| panic!("{from} in {text}"));
    rest.get(..rest.find(to).unwrap() + to.len()).unwrap()
}

#[test]
fn a_metric_another_tool_took_out_does_not_come_back() {
    let font = full();
    let files = ufo::write(&font).unwrap();
    let line = part(&s(&files, "fontinfo.plist"), "    <key>capHeight</key>", "</integer>\n").to_string();
    let edited = replaced(&files, "fontinfo.plist", &line, "");
    let (back, warnings) = ufo::read_reporting(&edited).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    // Only the metric the file held goes: the cap height with a name is in our key alone.
    let mut want = font.clone();
    let at = want.metrics.iter().position(|d| d.is_plain(metric::CAP_HEIGHT)).unwrap();
    let gone = want.metrics.edit().remove(at).id;
    want.forget(gone);
    let (want, read) = (want.as_file(), back.as_file());
    assert_eq!((&read.metrics, &read.masters[0].metric_values), (&want.metrics, &want.masters[0].metric_values));
    assert!(!s(&ufo::write(&back).unwrap(), "fontinfo.plist").contains("capHeight"));
}

/// `files` with this cap height (none: without the key) and these blue values.
fn with_blues(files: &Files, cap: Option<f64>, blues: &[f64], other: &[f64]) -> Files {
    let mut info = s(files, "fontinfo.plist");
    for (key, end) in [("capHeight", "</integer>\n"), ("postscriptBlueValues", "</array>\n"), ("postscriptOtherBlues", "</array>\n")] {
        let start = format!("    <key>{key}</key>");
        if info.contains(&start) {
            info = info.replacen(part(&info.clone(), &start, end), "", 1);
        }
    }
    let mut set: String = cap.map(|c| format!("    <key>capHeight</key>\n    <integer>{c}</integer>\n")).unwrap_or_default();
    for (key, list) in [("postscriptBlueValues", blues), ("postscriptOtherBlues", other)] {
        if !list.is_empty() {
            let items: String = list.iter().map(|v| format!("      <integer>{v}</integer>\n")).collect();
            set += &format!("    <key>{key}</key>\n    <array>\n{items}    </array>\n");
        }
    }
    let mut out = files.clone();
    out.insert("fontinfo.plist".into(), info.replacen("<dict>\n", &format!("<dict>\n{set}"), 1).into_bytes());
    out
}

/// The blue values and the other blues of a UFO.
fn blues_of(files: &Files) -> (Vec<f64>, Vec<f64>) {
    let root = xmlplist::parse(&s(files, "fontinfo.plist")).unwrap().root;
    let list = |key: &str| {
        let items = root.as_dict().unwrap().get(key).and_then(Value::as_array).map(|a| a.items.clone()).unwrap_or_default();
        items.iter().map(|v| v.as_num().unwrap().as_f64()).collect::<Vec<f64>>()
    };
    (list("postscriptBlueValues"), list("postscriptOtherBlues"))
}

/// Zones at one position, in which our keys and the reader of the files choose different ones as the
/// overshoot, under every change to the metric and to the list.
#[test]
fn a_master_has_the_files_zones_whatever_another_tool_did_to_its_metrics() {
    let z = |pos: f64, size: f64| AlignmentZone { pos, size };
    // The cap height's overshoot at 700, the other zones, and a named cap height.
    type Start = (f64, Vec<AlignmentZone>, Option<(f64, f64)>);
    let starts: [Start; 7] = [
        (16.0, vec![z(700.0, 10.0)], None),
        (10.0, vec![z(700.0, 16.0)], None),
        (16.0, vec![z(700.0, 16.0)], None),
        (16.0, vec![z(700.0, 10.0), z(700.0, 16.0), z(700.0, 10.0)], None),
        (16.0, vec![z(700.0, 10.0)], Some((700.0, 12.0))),
        (16.0, vec![z(500.0, 6.0), z(0.0, -12.0)], Some((560.0, 16.0))),
        (0.0, vec![z(700.0, 10.0), z(-10.0, 10.0), z(300.0, -6.0)], None),
    ];
    for (over, zones, named) in starts {
        let mut font = Font::new("Zones");
        if named.is_some() {
            font.metrics.edit().push(MetricDef { name: Some("small".into()), ..MetricDef::new(metric::CAP_HEIGHT) });
        }
        {
            let m = &mut Arc::make_mut(&mut font.masters)[0];
            // Below the format's limit of seven zones.
            m.metric_values.on_mut(font.metrics[0].id).unwrap().over = 0.0;
            m.metric_values.on_mut(font.metrics[1].id).unwrap().over = over;
            m.zones = zones.clone();
            if let Some((pos, over)) = named {
                m.metric_values.set(font.metrics.last().unwrap().id, MetricValue { pos, over });
            }
        }
        let files = ufo::write(&font).unwrap();
        let (blues, other) = blues_of(&files);
        let held = crate::design::zones_of(&blues, &other).unwrap();
        // The lists in the reader's order.
        let sorted = |(blues, other): (Vec<f64>, Vec<f64>)| blue_values(&crate::design::zones_of(&blues, &other).unwrap());
        let same = ufo::read(&files).unwrap();
        assert_eq!((&same.masters[0].metric_values, &same.masters[0].zones), (&font.masters[0].metric_values, &font.masters[0].zones));
        for cap in [Some(700.0), None, Some(560.0), Some(500.0), Some(0.0), Some(710.0)] {
            let mut lists = vec![held.clone(), Vec::new()];
            for (k, one) in held.iter().enumerate() {
                let mut less = held.clone();
                less.remove(k);
                lists.push(less);
                lists.push(held.iter().copied().chain([*one]).collect());
            }
            lists.push(held.iter().copied().chain([z(cap.unwrap_or(700.0), 14.0)]).collect());
            for list in lists {
                let at = format!("cap height {over} and {zones:?}, named {named:?}, then cap height at {cap:?} and {list:?}");
                let want = blue_values(&list);
                let (mut back, warnings) = ufo::read_reporting(&with_blues(&files, cap, &want.0, &want.1)).unwrap();
                assert_eq!(warnings, Vec::<String>::new(), "{at}");
                let m = &back.masters[0];
                assert_eq!(sorted(blue_values(&back.alignment_zones(m))), want, "{at}: {:?} {:?}", m.metric_values, m.zones);
                assert_eq!(back.metric(m, metric::CAP_HEIGHT).map(|v| v.pos), cap, "{at}");
                if cap == Some(700.0) && list == held {
                    assert_eq!((&m.metric_values, &m.zones), (&font.masters[0].metric_values, &font.masters[0].zones), "{at}");
                }
                if let Some((pos, _)) = named {
                    let i = back.metrics.iter().position(|d| d.name.is_some()).unwrap();
                    assert_eq!(m.metric_values.on(back.metrics[i].id).unwrap().pos, pos, "{at}");
                }
                // An edit elsewhere leaves them alone.
                Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
                assert_eq!(sorted(blues_of(&ufo::write(&back).unwrap())), want, "{at}");
            }
        }
    }
}

/// The file holds seven of the eight zones; lists out of order are kept as written, and the eighth zone
/// does not stay to replace them.
#[test]
fn lists_another_tool_wrote_out_of_order_take_the_place_of_zones_beyond_the_formats_limit_too() {
    let mut font = Font::new("Many");
    {
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.metric_values.values_mut().for_each(|v| v.over = 0.0);
        m.zones = (1..=8).map(|i| AlignmentZone { pos: 100.0 * f64::from(i) + 5.0, size: 10.0 }).collect();
    }
    let files = ufo::write(&font).unwrap();
    assert_eq!(blues_of(&files).0.len(), 14);
    let blues = [500.0, 512.0, -12.0, 0.0];
    let mut back = ufo::read(&with_blues(&files, Some(700.0), &blues, &[])).unwrap();
    let m = &back.masters[0];
    assert!(back.alignment_zones(m).is_empty());
    assert!(m.params.0.iter().any(|p| p.name == "postscriptBlueValues" && p.is_as_written() && !p.disabled), "{:?}", m.params);
    Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
    assert_eq!(blues_of(&ufo::write(&back).unwrap()), (blues.to_vec(), Vec::new()));
}

#[test]
fn a_metric_another_tool_moved_moves_with_its_overshoot_and_in_the_layers_of_the_ufo() {
    let mut font = two_masters();
    {
        let mut a = font.glyph_mut("A").unwrap();
        let mut l = glyphcraft_model::Layer::new("m01", 610.0);
        l.id = "brace-a".into();
        l.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
        a.layers.push(l);
    }
    let out = designspace::write(&font).unwrap();
    assert!(out.document.contains(" name=\"m01 {550}\""), "{}", out.document);
    // A layer source of its own is a master.
    let document = out.document.replace(" name=\"m01 {550}\"", " name=\"mid\"");
    let main = out.document.split("<source filename=\"").nth(1).and_then(|t| t.split('"').next()).unwrap().to_string();
    let mut ufos = out.ufos.clone();
    // The zone of 16 moves along, the one of 3 at the old height stays.
    let (mut blues, other) = blues_of(&ufos[&main]);
    let top = blues.iter().position(|v| *v == 716.0).unwrap();
    (blues[top - 1], blues[top]) = (710.0, 726.0);
    let edited = with_blues(&ufos[&main], Some(710.0), &blues, &other);
    ufos.insert(main, edited);
    let back = designspace::read(&document, &ufos).unwrap();
    let values = |id: &str| back.masters.iter().find(|m| m.id == id).unwrap().metric_values.clone();
    let cap = back.metrics.iter().position(|d| d.is_plain(metric::CAP_HEIGHT)).unwrap();
    assert_eq!(values("m01").on(back.metrics[cap].id), Some(&MetricValue { pos: 710.0, over: 16.0 }));
    assert!(back.masters.iter().any(|m| m.id == "m01" && m.zones.contains(&AlignmentZone { pos: 700.0, size: 3.0 })));
    assert_eq!(values("mid"), values("m01"));
    assert_eq!(values("m02").on(back.metrics[cap].id), font.masters[1].metric_values.on(font.metrics[cap].id));
}

#[test]
fn stems_another_tool_took_out_of_one_source_or_gave_it_are_taken() {
    let font = two_masters();
    let out = designspace::write(&font).unwrap();
    let file = back_file(&out.ufos, "Dark");
    let info = s(&out.ufos[&file], "fontinfo.plist");
    let mut bare = info.clone();
    for key in ["postscriptStemSnapH", "postscriptStemSnapV"] {
        bare = bare.replacen(part(&info, &format!("    <key>{key}</key>"), "</array>\n"), "", 1);
    }
    let with = |info: &str| {
        let mut ufos = out.ufos.clone();
        ufos.get_mut(&file).unwrap().insert("fontinfo.plist".into(), info.as_bytes().to_vec());
        ufos
    };
    let back = designspace::read(&out.document, &with(&bare)).unwrap();
    assert!(back.masters[1].stem_values.is_empty(), "{:?}", back.masters[1].stem_values);
    assert_eq!((&back.stems, &back.masters[0].stem_values), (&font.stems, &font.masters[0].stem_values), "the other source keeps its own");

    // Saved without them, and another tool adds them.
    let mut none = font.clone();
    Arc::make_mut(&mut none.masters)[1].stem_values.clear();
    let out = designspace::write(&none).unwrap();
    let mut ufos = out.ufos.clone();
    ufos.get_mut(&file).unwrap().insert("fontinfo.plist".into(), info.into_bytes());
    let back = designspace::read(&out.document, &ufos).unwrap();
    assert_eq!(back.masters[1].stem_values, font.masters[1].stem_values);
}

/// The name of the UFO whose style is `style`.
fn back_file(ufos: &BTreeMap<String, Files>, style: &str) -> String {
    let named = |f: &Files| s(f, "fontinfo.plist").contains(&format!("<string>{style}</string>"));
    ufos.iter().find(|(_, f)| named(f)).map(|(name, _)| name.clone()).unwrap()
}

#[test]
fn a_source_opened_by_itself_keeps_its_contextual_kerning() {
    let out = designspace::write(&two_masters()).unwrap();
    let family = designspace::read(&out.document, &out.ufos).unwrap();
    let alone = ufo::read(&ufo::write_one(&family, "m02").unwrap()).unwrap();
    let id = alone.masters[0].id.clone();
    assert_ne!(id, "m02", "a designspace names its masters in the document, not in the UFOs");
    assert_eq!(alone.kerning.context[0].values, [(id, -30.0)]);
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

/// A right-to-left pair joins the file under the names its groups have there: a UFO's, or the
/// reference's where the file has the group under that name.
#[test]
fn right_to_left_pairs_use_the_group_names_of_the_file() {
    let pair = |first: &str, second: &str| KernFirst { first: first.into(), seconds: vec![(second.into(), 4.0)] };
    let mut groups = Dict::new();
    groups.insert("@MMK_L_x", list(vec![text("a")]));
    let merged = |groups: &Dict| {
        let mut ltr = Vec::new();
        merge_pairs(&mut ltr, &named_as_in_file(&[pair("@MMK_R_x", "@MMK_L_y")], groups));
        ltr
    };
    assert_eq!(merged(&groups), [pair("@MMK_L_x", "public.kern2.y")]);
    assert_eq!(merged(&Dict::new()), [pair("public.kern1.x", "public.kern2.y")]);
}

/// The format allows 7 pairs of blue values, 5 of other blues and 12 stems a direction: a file gets
/// the first ones, and our keys the whole lists.
#[test]
fn zones_and_stems_beyond_what_the_format_allows_come_back() {
    let mut font = Font::new("Many");
    font.stems = (0..13).map(|_| stem("", false, None)).collect();
    {
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.zones = (0..6)
            .flat_map(|i| [(510.0 + 20.0 * f64::from(i), 5.0), (-90.0 + 20.0 * f64::from(i), -5.0)])
            .map(|(pos, size)| AlignmentZone { pos, size })
            .collect();
        m.stem_values = glyphcraft_model::Keyed::as_read((0..13).map(|i| 80.0 + f64::from(i)).collect());
    }
    let files = ufo::write(&font).unwrap();
    let info = s(&files, "fontinfo.plist");
    let count = |key: &str| part(&info, &format!("<key>{key}</key>"), "</array>").matches("<integer>").count();
    assert_eq!((count("postscriptBlueValues"), count("postscriptOtherBlues"), count("postscriptStemSnapV")), (14, 10, 12), "{info}");
    let (back, warnings) = ufo::read_reporting(&files).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    let (b, m) = (&back.masters[0], &font.masters[0]);
    assert_eq!((&b.metric_values, &b.zones, &b.stem_values), (&m.metric_values, &m.zones, &m.stem_values));
    assert_eq!(ufo::info_losses(&font), Vec::<String>::new());
    assert_eq!(ufo::write(&back).unwrap(), files);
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

/// A font whose glyph `A` has data of every kind a GLIF and glyphsLib's keys do not hold, on the
/// glyph, its master layer, its background and further layers.
fn drawn() -> Font {
    use glyphcraft_model::{Annotation, AxisRule, Background, ColorLabel, Guide, Hint, Image, Layer, PartProperty, Path, Shape, SmartPole};
    let mut f = Font::new("Layers");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![400.0]);
    let mut future = glyphcraft_model::Extra::new();
    future.push(Family::Glyphs, "future", plist("(1, two)"));
    let guide = |x: f64| Guide { x, angle: 90.0, ..Default::default() };
    let right = Guide { orientation: Some("right".into()), filter: Some("case == 3".into()), show_measurement: true, ..guide(-74.0) };
    let locked = Guide { angle_locked: true, extra: future.clone(), ..guide(20.0) };
    Arc::make_mut(&mut f.masters)[0].guides = vec![guide(5.0), right.clone()];
    let hint = Hint::new(Family::Glyphs, plist("{origin = (0, 1); settings = {a = 1;}; type = Corner; name = _corner.x;}"));
    let note = |width: f64| Annotation {
        id: Default::default(),
        kind: "Text".into(),
        x: 3.0,
        y: 4.5,
        angle: 0.0,
        text: Some("look".into()),
        width,
        extra: future.clone(),
    };
    let rect = |w: f64| Shape::Path(Path::rect(0.0, 0.0, w, 100.0));
    let mut a = f.glyph_mut("A").unwrap();
    {
        let i = &mut *a.info;
        i.case = Some("upper".into());
        i.direction = Some("RTL".into());
        i.tags = vec!["one".into(), "two".into()];
        i.locked = true;
        i.last_change = Some("2026-10-08 12:00:00 +0200".into());
        i.sort_name = Some("a01".into());
        i.sort_name_keep = Some("a02".into());
        i.color = Some(ColorLabel::Index(77));
        i.note = "  indented\n\nlast ".into();
        i.metrics_keys.top = Some("=H".into());
        i.metrics_keys.vert_width = Some("=B+4".into());
        i.parts = vec![PartProperty {
            name: "Height".into(),
            bottom_value: 0.0,
            top_value: 100.5,
            bottom_name: Some(String::new()),
            top_name: Some("Tall".into()),
            extra: future.clone(),
        }];
    }
    a.extra = future.clone();
    {
        let l = a.layer_mut("m01").unwrap();
        l.extra = future.clone();
        l.shapes.push(rect(300.0));
        let i = &mut *l.info;
        i.name = Some("Main".into());
        i.color = Some(ColorLabel::Rgba([0.5, 0.25, 0.0, 1.0]));
        i.visible = true;
        i.vert_width = Some(0.0);
        i.metrics_keys.vert_origin = Some("=A".into());
        i.guides = vec![guide(10.0), right.clone(), locked.clone()];
        i.hints = vec![hint.clone()];
        i.annotations = vec![note(100.0), note(0.0)];
        i.attrs.smart_poles = vec![SmartPole { property: "Height".into(), top: true }];
        i.image = Some(Image { path: Some("a.png".into()), alpha: Some(50.0), crop: Some([0.0; 4]), extra: future.clone(), ..Default::default() });
        i.background = Some(Background {
            shapes: vec![rect(50.0)],
            guides: vec![right, locked],
            hints: vec![hint],
            annotations: vec![note(12.0)],
            ..Default::default()
        });
    }
    let other = |id: &str, name: Option<&str>, w: f64| {
        let mut l = Layer::new("m01", 600.0);
        l.id = id.into();
        l.info.name = name.map(str::to_string);
        l.shapes.push(rect(w));
        l
    };
    let mut brace = other("L3", Some("Apr 1 24"), 3.0);
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
    let mut bracket = other("L4", Some("Backup"), 4.0);
    bracket.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(500.0), max: None }]);
    let mut picture = other("L6", Some("Picture"), 6.0);
    picture.info.attrs.svg = true;
    picture.info.attrs.sbix_size = Some(128);
    a.layers.extend([other("L1", Some("Backup"), 1.0), other("L2", Some("Backup"), 2.0), brace, bracket, other("L5", None, 5.0), picture]);
    drop(a);
    f
}

/// What the two glyphs hold, without what the reader keeps of the files.
#[track_caller]
fn assert_same_glyph(back: &Glyph, glyph: &Glyph) {
    fn bare(g: &Glyph) -> Vec<glyphcraft_model::Layer> {
        let file = |x: &mut glyphcraft_model::Extra| x.retain(|e| e.family == Family::Glyphs);
        let mut layers = g.layers.clone();
        for l in &mut layers {
            file(&mut l.extra);
            l.shapes.clear();
            l.info.hints.iter_mut().for_each(|h| h.value = codec::canon(&h.value));
            // A GLIF holds an image's transform as a matrix.
            l.info.image.iter_mut().for_each(|i| {
                file(&mut i.extra);
                i.transform = glyphcraft_model::Transform::Matrix(i.transform.affine().as_coeffs());
            });
            l.info.guides.iter_mut().for_each(|g| file(&mut g.extra));
            if let Some(b) = &mut l.info.background {
                file(&mut b.extra);
                b.shapes.clear();
                b.hints.iter_mut().for_each(|h| h.value = codec::canon(&h.value));
                b.guides.iter_mut().for_each(|g| file(&mut g.extra));
            }
        }
        layers
    }
    assert_eq!(back.info, glyph.info);
    assert_eq!(codec::extra_value(&back.extra), codec::extra_value(&glyph.extra));
    let (b, g) = (bare(back), bare(glyph));
    assert_eq!(b.iter().map(|l| &l.id).collect::<Vec<_>>(), g.iter().map(|l| &l.id).collect::<Vec<_>>());
    for (b, g) in b.iter().zip(&g) {
        assert_eq!(b, g, "layer `{}`", g.id);
    }
}

#[test]
fn glyph_and_layer_data_come_back_from_a_ufo() {
    let font = drawn();
    let files = ufo::write(&font).unwrap();
    let (back, warnings) = ufo::read_reporting(&files).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_same_glyph(back.glyph("A").unwrap(), font.glyph("A").unwrap());
    let (g, w) = (&back.masters[0].guides[1], &font.masters[0].guides[1]);
    assert_eq!((g.x, &g.orientation, &g.filter, g.show_measurement), (w.x, &w.orientation, &w.filter, true));
    assert_eq!(ufo::write(&back).unwrap(), files, "saved again unedited, it is the same");
    assert_eq!(ufo::layers_left_out(&font, false), 0);
    let losses = ufo::info_losses(&font);
    assert!(losses.iter().all(|l| l.starts_with(ufo::LAYER_LOSSES[2])), "only the image file, which the font does not hold: {losses:?}");
    // A glyph without such data gets no key.
    assert!(!s(&files, "glyphs/B_.glif").contains("com.glyphcraft"));
}

#[test]
fn an_edit_of_a_glif_wins_over_the_stored_data() {
    let files = ufo::write(&drawn()).unwrap();
    let glif = "glyphs/A_.glif";
    let edited = replaced(&files, glif, "indented", "changed");
    // The guide that counts from the right edge, at 600 - 74.
    let edited = replaced(&edited, glif, "<guideline x=\"526\"/>", "<guideline x=\"500\"/>");
    // glyphsLib's key comes after ours, so the last text is the last annotation's there.
    let text = s(&edited, glif);
    let (before, after) = text.rsplit_once("<string>look</string>").unwrap();
    let mut edited = edited.clone();
    edited.insert(glif.into(), format!("{before}<string>seen</string>{after}").into_bytes());
    let back = ufo::read(&edited).unwrap();
    let a = back.glyph("A").unwrap();
    let l = a.layer("m01").unwrap();
    assert_eq!((a.info.note.as_str(), a.info.locked), ("changed\nlast", true));
    assert_eq!((l.info.guides[1].x, l.info.guides[1].orientation.as_deref()), (-100.0, Some("right")));
    assert_eq!(l.info.annotations[1].text.as_deref(), Some("seen"));
    assert!(l.info.annotations[0].extra.is_empty() && l.info.visible);
    assert_eq!(ufo::write(&back).unwrap()["glyphs/B_.glif"], edited["glyphs/B_.glif"]);
}

#[test]
fn damaged_layer_entries_are_reported_and_the_sound_parts_read() {
    let files = ufo::write(&drawn()).unwrap();
    let glif = "glyphs/A_.glif";
    let damaged = replaced(&files, glif, "<key>vertWidth</key>\n        <integer>0</integer>", "<key>vertWidth</key>\n        <string>x</string>");
    let damaged = replaced(&damaged, glif, "<key>sortName</key>", "<key>sortNameOfTheFuture</key>");
    let (back, warnings) = ufo::read_reporting(&damaged).unwrap();
    let said = warnings.join("\n");
    assert!(said.contains("`com.glyphcraft.layer` › `vertWidth` of glyph `A`") && said.contains("› `sortNameOfTheFuture`"), "{said}");
    let a = back.glyph("A").unwrap();
    assert_eq!((a.info.sort_name_keep.as_deref(), a.layer("m01").unwrap().info.visible), (Some("a02"), true));
    // A master's id, or another layer's, is not taken.
    let backup = files.iter().find(|(_, v)| String::from_utf8_lossy(v).contains("<key>nameInFile</key>\n        <string>Backup #1</string>"));
    let backup = backup.map(|(k, _)| k.clone()).unwrap();
    let clash = replaced(&files, &backup, "<key>name</key>", "<key>id</key>\n        <string>m01</string>\n        <key>name</key>");
    let (back, warnings) = ufo::read_reporting(&clash).unwrap();
    assert!(warnings.join("\n").contains("`com.glyphcraft.layer` › `id`"), "{warnings:?}");
    assert_eq!(back.glyph("A").unwrap().layers.iter().filter(|l| l.id == "m01").count(), 1);
}

/// A designspace may make a UFO layer a source. What its entry says of the layer's id, name and place
/// is then the source's to say: it stays in the lib without a warning, and names no master layer.
#[test]
fn the_entry_of_a_ufo_layer_that_is_a_source_stays_without_a_warning() {
    for (entry, reported) in [
        ("{id = L7;}", None),
        ("{id = L7; name = Backup;}", None),
        ("{id = L7; name = Backup; nameInFile = \"Backup #1\";}", None),
        ("{id = L7; coordinates = (550);}", None),
        ("{id = L7; ofTheFuture = x;}", Some("ofTheFuture")),
        ("{id = (L7);}", Some("id")),
        ("{coordinates = (550);}", Some("coordinates")),
    ] {
        let mut font = two_masters();
        let mut a = font.glyph_mut("A").unwrap();
        let l = a.layer_mut("m02").unwrap();
        l.info.name = None;
        l.info.user_data.0.insert(layers::LAYER, plist(entry));
        drop(a);
        let mut bad = Vec::new();
        layers::unstow(&mut font, &mut bad);
        let want: Vec<String> = reported.iter().map(|part| format!("`com.glyphcraft.layer` › `{part}` of glyph `A`")).collect();
        assert_eq!(bad, want, "{entry}");
        let l = font.glyph("A").unwrap().layer("m02").unwrap();
        let keys = |v: &Value| v.as_dict().unwrap().entries.iter().map(|(k, _)| k.as_str().to_string()).collect::<Vec<_>>();
        assert_eq!(l.info.name, None, "{entry}");
        assert_eq!(l.info.user_data.get(layers::LAYER).map(keys), Some(keys(&plist(entry))), "{entry}: the entry stays");
    }
}

/// The numbers of shapes in the fills of a master layer come from a file. The colour layer list is
/// read before the entries are, so here a sound list only goes.
#[test]
fn only_whole_numbers_above_0_count_the_shapes_of_a_fill() {
    let many = format!("({})", vec!["1"; 1025].join(", "));
    for (runs, master, sound) in [
        ("(2, 1)", true, true),
        ("(2, 1)", false, false),
        ("(0)", true, false),
        ("(2, -1)", true, false),
        ("(1.5)", true, false),
        ("(x)", true, false),
        ("()", true, false),
        ("(1000000000000000000)", true, false),
        ("3", true, false),
        (many.as_str(), true, false),
    ] {
        let mut font = two_masters();
        let mut a = font.glyph_mut("A").unwrap();
        let mut l = a.layers[0].clone();
        if !master {
            l.id = "other".into();
        }
        l.info.user_data.0.insert(layers::LAYER, plist(&format!("{{fullColorRuns = {runs};}}")));
        a.layers = vec![l];
        drop(a);
        let mut bad = Vec::new();
        layers::unstow(&mut font, &mut bad);
        let what = format!("{} on a master layer: {master}", runs.get(..20).unwrap_or(runs));
        let want: Vec<String> = if sound { Vec::new() } else { vec!["`com.glyphcraft.layer` › `fullColorRuns` of glyph `A`".into()] };
        assert_eq!(bad, want, "{what}");
        assert_eq!(font.glyph("A").unwrap().layers[0].info.user_data.get(layers::LAYER).is_none(), sound, "{what}");
    }
}

/// A UFO whose blue values the reader keeps as written, with a zone set since, and `list` the user
/// gave the blue values.
fn with_user_blues(list: &str) -> Font {
    let odd = with_blues(&ufo::write(&Font::new("Lists")).unwrap(), Some(700.0), &[500.0, 512.0, -12.0, 0.0], &[-200.0, -216.0]);
    let mut font = ufo::read(&odd).unwrap();
    let m = &mut Arc::make_mut(&mut font.masters)[0];
    m.zones = vec![AlignmentZone { pos: 650.0, size: 12.0 }, AlignmentZone { pos: -300.0, size: -9.0 }];
    let p = m.params.0.iter_mut().find(|p| p.name == "postscriptBlueValues").unwrap();
    assert!(p.is_as_written() && !p.is_set_by_user());
    p.set_value(plist(list).without_spellings());
    font
}

/// The user's list is the file's, the zones give the other one, and both come back.
#[test]
fn a_kept_list_the_user_set_is_saved_and_comes_back_with_the_zones() {
    let zones = (vec![650.0, 662.0], vec![-309.0, -300.0]);
    let long: Vec<f64> = (0..16).map(|i| f64::from(i) * 10.0).collect();
    let cases = [
        ("(-20, 0, 480, 495)", vec![-20.0, 0.0, 480.0, 495.0]),
        // Not in the order the reader makes zones of.
        ("(480, 495, -20, 0)", vec![480.0, 495.0, -20.0, 0.0]),
        ("(\"-20\", \"0\")", vec![-20.0, 0.0]),
        ("(0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150)", long[..14].to_vec()),
        // The format holds pairs of numbers only.
        ("(-20, 0, 480)", zones.0.clone()),
        ("(low, high)", zones.0.clone()),
        ("()", Vec::new()),
    ];
    for (list, want) in cases {
        let font = with_user_blues(list);
        let files = ufo::write(&font).unwrap();
        assert_eq!(blues_of(&files), (want, zones.1.clone()), "{list}");
        let (back, warnings) = ufo::read_reporting(&files).unwrap();
        assert_eq!(warnings, Vec::<String>::new(), "{list}");
        let (b, m) = (&back.masters[0], &font.masters[0]);
        assert_eq!((&b.params, &b.zones, &b.metric_values), (&m.params, &m.zones, &m.metric_values), "{list}");
        assert_eq!(ufo::write(&back).unwrap(), files, "{list}");
    }
}

/// Lists another tool changed are what the document then exports: neither the user's list nor the
/// zones it stood before come back.
#[test]
fn blue_values_another_tool_changed_replace_the_users_list_and_the_zones() {
    let files = ufo::write(&with_user_blues("(-20, 0, 480, 495)")).unwrap();
    let (user, zones) = blues_of(&files);
    let edits: [(Vec<f64>, Vec<f64>); 5] = [
        (vec![-20.0, 0.0, 470.0, 485.0], zones.clone()),
        (user.clone(), vec![-250.0, -240.0]),
        (user.clone(), Vec::new()),
        (vec![480.0, 495.0, -20.0, 0.0], zones),
        (Vec::new(), Vec::new()),
    ];
    for edit in edits {
        let mut back = ufo::read(&with_blues(&files, Some(700.0), &edit.0, &edit.1)).unwrap();
        assert!(!back.masters[0].params.0.iter().any(glyphcraft_model::Param::is_set_by_user), "{edit:?}");
        Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
        assert_eq!(blues_of(&ufo::write(&back).unwrap()), edit);
    }
}

/// One list of numbers of a UFO's font information.
fn file_list(files: &Files, key: &str) -> Vec<f64> {
    let root = xmlplist::parse(&s(files, "fontinfo.plist")).unwrap().root;
    let list = root.as_dict().unwrap().get(key).and_then(Value::as_array).unwrap_or_else(|| panic!("no {key}"));
    list.items.iter().map(|v| v.as_num().unwrap().as_f64()).collect()
}

/// The UFO with another list for `key`, as another tool would write it.
fn with_file_list(files: &Files, key: &str, list: &[f64]) -> Files {
    let info = s(files, "fontinfo.plist");
    let old = part(&info, &format!("    <key>{key}</key>"), "</array>\n");
    let items: String = list.iter().map(|v| format!("      <integer>{v}</integer>\n")).collect();
    replaced(files, "fontinfo.plist", old, &format!("    <key>{key}</key>\n    <array>\n{items}    </array>\n"))
}

/// A list the user gave a master.
fn users(name: &str, list: &str) -> Param {
    let mut p = Param::new(name, plist(list).without_spellings());
    p.mark_hint_list();
    p
}

/// A list of stem widths the user set stands before the master's stems and comes back with them, until
/// another tool changes either stem list: the document then has both of the file's.
#[test]
fn stem_lists_another_tool_changed_replace_the_users_list_and_the_stems() {
    let mut font = Font::new("Lists");
    font.stems = vec![stem("", true, None), stem("", false, None)].into();
    let m = &mut Arc::make_mut(&mut font.masters)[0];
    m.stem_values = glyphcraft_model::Keyed::as_read(vec![52.0, 91.0]);
    m.params.0.push(users("postscriptStemSnapH", "(35, 46)"));
    let files = ufo::write(&font).unwrap();
    let keys = ["postscriptStemSnapH", "postscriptStemSnapV"];
    let lists = |files: &Files| keys.map(|k| file_list(files, k));
    assert_eq!(lists(&files), [vec![35.0, 46.0], vec![91.0]]);
    let back = ufo::read(&files).unwrap();
    let (b, m) = (&back.masters[0], &font.masters[0]);
    assert_eq!((&back.stems, &b.stem_values, &b.params), (&font.stems, &m.stem_values, &m.params));
    assert_eq!(ufo::write(&back).unwrap(), files);
    for (key, edit) in [(keys[0], vec![35.0, 47.0]), (keys[0], vec![40.0]), (keys[1], vec![95.0]), (keys[1], vec![91.0, 99.0])] {
        let edited = with_file_list(&files, key, &edit);
        let mut back = ufo::read(&edited).unwrap();
        assert!(!back.masters[0].params.0.iter().any(Param::is_set_by_user), "{key} {edit:?}");
        Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
        assert_eq!(lists(&ufo::write(&back).unwrap()), lists(&edited), "{key} {edit:?}");
    }
}

/// In a designspace, lists the user set on one master leave the other sources as they are, come back,
/// and never cost a source a list when another tool edits one of the UFOs.
#[test]
fn lists_the_user_set_on_one_source_of_a_designspace_come_back_and_survive_edits() {
    let mut font = two_masters();
    let lists = [users("postscriptBlueValues", "(-20, 0, 480, 495)"), users("postscriptStemSnapH", "(60, 70)")];
    Arc::make_mut(&mut font.masters)[0].params.0.extend(lists);
    let out = designspace::write(&font).unwrap();
    let keys = ["postscriptBlueValues", "postscriptOtherBlues", "postscriptStemSnapH", "postscriptStemSnapV"];
    let lists = |ufos: &BTreeMap<String, Files>, file: &str| keys.map(|k| file_list(&ufos[file], k));
    let dark = back_file(&out.ufos, "Dark");
    let regular = out.ufos.keys().find(|f| **f != dark).unwrap().clone();
    let of_regular = lists(&out.ufos, &regular);
    assert_eq!((&of_regular[0], &of_regular[2], &of_regular[3]), (&vec![-20.0, 0.0, 480.0, 495.0], &vec![60.0, 70.0], &vec![82.0, 90.0]));
    assert_eq!(lists(&out.ufos, &dark)[2..], [vec![100.0], vec![140.0, 150.0]]);

    let (back, warnings) = designspace::read_reporting(&out.document, &out.ufos).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(back.stems, font.stems);
    for (b, m) in back.masters.iter().zip(font.masters.iter()) {
        let shown = |m: &Master| m.params.0.iter().map(|p| p.encode(false)).collect::<Vec<_>>();
        assert_eq!((shown(b), &b.zones, &b.stem_values, &b.metric_values), (shown(m), &m.zones, &m.stem_values, &m.metric_values), "{}", m.name);
    }
    let again = designspace::write(&back).unwrap();
    assert_eq!((again.document, again.ufos), (out.document.clone(), out.ufos.clone()));

    // The file another tool edits, the list, and which of the user's lists stay.
    let bottom: Vec<f64> = [-400.0, -390.0].into_iter().chain(file_list(&out.ufos[&dark], keys[1])).collect();
    let edits = [
        (&dark, keys[3], vec![141.0, 150.0], vec![keys[0]]),
        (&dark, keys[2], vec![101.0], vec![keys[0]]),
        (&regular, keys[3], vec![83.0, 90.0], vec![keys[0]]),
        (&regular, keys[0], vec![-20.0, 0.0, 470.0, 485.0], vec![keys[2]]),
        (&dark, keys[1], bottom, vec![keys[0], keys[2]]),
    ];
    for (file, key, list, stay) in edits {
        let mut ufos = out.ufos.clone();
        ufos.insert(file.clone(), with_file_list(&ufos[file], key, &list));
        let mut back = designspace::read(&out.document, &ufos).unwrap();
        let kept: Vec<&str> = back.masters[0].params.0.iter().filter(|p| p.is_set_by_user()).map(|p| p.name.as_str()).collect();
        assert_eq!(kept, stay, "{file} {key}");
        Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
        let saved = designspace::write(&back).unwrap().ufos;
        for f in [&regular, &dark] {
            assert_eq!(lists(&saved, f), lists(&ufos, f), "{f} after an edit of {key} in {file}");
        }
    }
}

/// Lists without a mark, on the font itself or on a master as a `.glyphs` file has them, are in the UFO, come back,
/// and give way to what another tool writes in their place.
#[test]
fn lists_of_the_font_and_unmarked_ones_reach_a_ufo_and_give_way_to_edits() {
    let list = |name: &str, value: &str| Param::new(name, plist(value).without_spellings());
    let mut font = Font::new("Lists");
    font.stems = vec![stem("", true, None), stem("", false, None)].into();
    Arc::make_mut(&mut font.info).params.0.push(list("postscriptBlueValues", "(-20, 0, 480, 495)"));
    let m = &mut Arc::make_mut(&mut font.masters)[0];
    m.stem_values = glyphcraft_model::Keyed::as_read(vec![52.0, 91.0]);
    m.zones = vec![AlignmentZone { pos: 650.0, size: 12.0 }, AlignmentZone { pos: -300.0, size: -9.0 }];
    m.params.0.push(list("postscriptStemSnapH", "(35, 46)"));
    let files = ufo::write(&font).unwrap();
    // The other blues are the master's zone and the overshoot of its descender.
    let blues = (vec![-20.0, 0.0, 480.0, 495.0], vec![-309.0, -300.0, -216.0, -200.0]);
    let keys = ["postscriptStemSnapH", "postscriptStemSnapV"];
    let stems = |files: &Files| keys.map(|k| file_list(files, k));
    assert_eq!((blues_of(&files), stems(&files)), (blues.clone(), [vec![35.0, 46.0], vec![91.0]]));

    let (back, warnings) = ufo::read_reporting(&files).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    let stated = |params: &Params| params.0.iter().filter(|p| p.states_hint_list()).map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!((stated(&back.info.params), stated(&back.masters[0].params)), (stated(&font.info.params), stated(&font.masters[0].params)));
    assert_eq!((&back.masters[0].zones, &back.masters[0].stem_values), (&font.masters[0].zones, &font.masters[0].stem_values));
    assert_eq!(ufo::write(&back).unwrap(), files);

    // An edit of the blue values takes the font's list with it, and leaves the stems alone.
    for edit in [(vec![-20.0, 0.0, 470.0, 485.0], blues.1.clone()), (blues.0.clone(), vec![-250.0, -240.0])] {
        let edited = with_blues(&files, Some(700.0), &edit.0, &edit.1);
        let mut back = ufo::read(&edited).unwrap();
        assert_eq!((stated(&back.info.params), stated(&back.masters[0].params)), (Vec::new(), vec![keys[0].to_string()]), "{edit:?}");
        Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
        let saved = ufo::write(&back).unwrap();
        assert_eq!((blues_of(&saved), stems(&saved)), (edit, stems(&files)));
    }
    // And the other way round.
    let edited = with_file_list(&files, keys[1], &[95.0]);
    let mut back = ufo::read(&edited).unwrap();
    assert_eq!((stated(&back.info.params), stated(&back.masters[0].params)), (vec!["postscriptBlueValues".to_string()], Vec::new()));
    Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
    let saved = ufo::write(&back).unwrap();
    assert_eq!((blues_of(&saved), stems(&saved)), (blues, [vec![35.0, 46.0], vec![95.0]]));
}

/// In a designspace the font's list is in every source without one of its own; another tool's edit of one source
/// leaves the others what they had.
#[test]
fn lists_of_the_font_reach_every_source_of_a_designspace_and_survive_edits_of_one() {
    let list = |name: &str, value: &str| Param::new(name, plist(value).without_spellings());
    let mut font = two_masters();
    let of_font = [list("postscriptBlueValues", "(-20, 0, 480, 495)"), list("postscriptStemSnapH", "(60, 70)")];
    Arc::make_mut(&mut font.info).params.0.extend(of_font);
    Arc::make_mut(&mut font.masters)[1].params.0.push(list("postscriptStemSnapH", "(100, 110)"));
    let out = designspace::write(&font).unwrap();
    let keys = ["postscriptBlueValues", "postscriptOtherBlues", "postscriptStemSnapH", "postscriptStemSnapV"];
    let lists = |ufos: &BTreeMap<String, Files>, file: &str| keys.map(|k| file_list(&ufos[file], k));
    let dark = back_file(&out.ufos, "Dark");
    let regular = out.ufos.keys().find(|f| **f != dark).unwrap().clone();
    for (file, stems) in [(&regular, vec![60.0, 70.0]), (&dark, vec![100.0, 110.0])] {
        let found = lists(&out.ufos, file);
        assert_eq!((&found[0], &found[2]), (&vec![-20.0, 0.0, 480.0, 495.0], &stems), "{file}");
    }
    let (back, warnings) = designspace::read_reporting(&out.document, &out.ufos).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    let again = designspace::write(&back).unwrap();
    assert_eq!((again.document, again.ufos), (out.document.clone(), out.ufos.clone()));

    let edits = [
        (&regular, keys[0], vec![-20.0, 0.0, 470.0, 485.0]),
        (&dark, keys[0], vec![-20.0, 0.0, 510.0, 525.0]),
        (&regular, keys[2], vec![61.0, 70.0]),
        (&dark, keys[3], vec![141.0, 150.0]),
    ];
    for (file, key, list) in edits {
        let mut ufos = out.ufos.clone();
        ufos.insert(file.clone(), with_file_list(&ufos[file], key, &list));
        let mut back = designspace::read(&out.document, &ufos).unwrap();
        Arc::make_mut(&mut back.info).settings.grid_length = Some(5.0);
        let saved = designspace::write(&back).unwrap().ufos;
        for f in [&regular, &dark] {
            assert_eq!(lists(&saved, f), lists(&ufos, f), "{f} after an edit of {key} in {file}");
        }
    }
}

/// What our keys bring back is the same whatever the glyphs and the kerning are, so two fonts that
/// differ only there are compared without working it out.
#[test]
fn fonts_that_differ_in_glyphs_and_kerning_are_compared_without_a_trial_save() {
    use ufo::{FilesFrom, info_losses_for, info_losses_may_differ};
    let calls = || CARRIED_CALLS.with(std::cell::Cell::get);
    let note = |f: &mut Font, note: &str| f.glyph_mut("A").unwrap().info.note = note.into();
    let before = full();
    let mut plain = before.clone();
    note(&mut plain, "a note");
    Arc::make_mut(&mut plain.kerning).ltr.set("m01", "A", "A", -20.0);
    let mut lossy = before.clone();
    note(&mut lossy, "\u{1}");
    for files in [FilesFrom::Single, FilesFrom::PerMaster, FilesFrom::Designspace] {
        let whole = |f: &Font| if files == FilesFrom::Designspace { designspace::info_losses(f) } else { info_losses_for(f, files) };
        assert_eq!(carried(&before, files), carried(&plain, files), "{files:?}");
        assert_eq!(whole(&before), whole(&plain), "{files:?}");
        assert_ne!(whole(&before), whole(&lossy), "{files:?}");
        let start = calls();
        assert!(!info_losses_may_differ(&before, &plain, files), "{files:?}");
        assert!(info_losses_may_differ(&before, &lossy, files), "{files:?}");
        assert_eq!(calls(), start, "{files:?}");
    }
}
