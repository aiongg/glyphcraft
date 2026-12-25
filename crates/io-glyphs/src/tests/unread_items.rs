//! What the reader cannot read inside a list or table is named on opening and written back, also
//! after an edit of what stands beside it.

use super::as_read::replaced;
use super::*;

/// A list with one item the reader cannot read between two it can.
struct Case {
    text: &'static str,
    /// The text the list goes before, so that the keys are sorted.
    before: &'static str,
    key: &'static str,
    items: [&'static str; 3],
    /// Adds an item with `Added` in it, or for guides one at 77.
    add: fn(&mut Font),
}

fn snippet() -> Snippet {
    Snippet { name: "Added".into(), code: "X".into(), ..Default::default() }
}

fn param() -> glyphcraft_model::Param {
    glyphcraft_model::Param::new("Added", int(9))
}

fn add_guide(font: &mut Font) {
    let guide = glyphcraft_model::Guide { x: 77.0, ..Default::default() };
    font.glyph_mut("A").unwrap().layers[0].info.guides.push(guide);
}

const CLASSES: [&str; 3] = ["{\ncode = A;\nname = One;\n}", "{\ncode = B;\n}", "{\ncode = C;\nname = Three;\n}"];
const FEATURES: [&str; 3] = ["{\ncode = A;\ntag = aaaa;\n}", "{\ncode = B;\n}", "{\ncode = C;\ntag = cccc;\n}"];
const PARAMS: [&str; 3] = ["{\nname = One;\nvalue = 1;\n}", "{\nname = Two;\n}", "{\nname = Three;\nvalue = 3;\n}"];

fn cases() -> Vec<Case> {
    let add_class = |f: &mut Font| Arc::make_mut(&mut f.features).classes.push(snippet());
    let add_prefix = |f: &mut Font| Arc::make_mut(&mut f.features).prefixes.push(snippet());
    let add_feature = |f: &mut Font| Arc::make_mut(&mut f.features).features.push(snippet());
    let add_param = |f: &mut Font| Arc::make_mut(&mut f.info).params.0.push(param());
    let add_string = |f: &mut Font| Arc::make_mut(&mut f.display_strings).push("Added".into());
    let add_instance = |f: &mut Font| Arc::make_mut(&mut f.instances).push(Instance { name: "Added".into(), exports: true, ..Default::default() });
    let strings = ["one", "5", "three"];
    let mut out = vec![
        Case {
            text: V3,
            before: "metrics = (",
            key: "instances",
            items: ["{\nname = Light;\n}", "{\nexports = 2;\nname = Odd;\n}", "{\nname = Black;\n}"],
            add: add_instance,
        },
        Case { text: V2, before: "unitsPerEm", key: "instances", items: ["{\nname = Light;\n}", "Odd", "{\nname = Black;\n}"], add: add_instance },
        Case { text: V3, before: "fontMaster", key: "features", items: FEATURES, add: add_feature },
        Case { text: V2, before: "fontMaster", key: "features", items: CLASSES, add: add_feature },
        Case { text: V3, before: "axes = (", key: "DisplayStrings", items: strings, add: add_string },
        Case { text: V2, before: "familyName", key: "DisplayStrings", items: strings, add: add_string },
        Case {
            text: V3,
            before: "unitsPerEm",
            key: "properties",
            items: ["{\nkey = vendorID;\nvalue = ABCD;\n}", "{\nkey = designers;\n}", "{\nkey = licenseURL;\nvalue = x;\n}"],
            add: |f| Arc::make_mut(&mut f.info).properties.set("Added", "x", false),
        },
        Case {
            text: V3,
            before: "id = m01;",
            key: "customParameters",
            items: PARAMS,
            add: |f| Arc::make_mut(&mut f.masters)[0].params.0.push(param()),
        },
        Case {
            text: V3,
            before: "layerId = m01;",
            key: "guides",
            items: ["{\npos = (10,0);\n}", "{\npos = 5;\n}", "{\npos = (30,0);\n}"],
            add: add_guide,
        },
        Case {
            text: V2,
            before: "layerId = ",
            key: "guideLines",
            items: ["{\nposition = \"{10, 0}\";\n}", "{\nposition = 5;\n}", "{\nposition = \"{30, 0}\";\n}"],
            add: add_guide,
        },
        Case { text: V3, before: "unicode = 65;", key: "tags", items: strings, add: |f| f.glyph_mut("A").unwrap().info.tags.push("Added".into()) },
    ];
    for text in [V2, V3] {
        out.push(Case { text, before: "familyName", key: "classes", items: CLASSES, add: add_class });
        out.push(Case { text, before: "familyName", key: "customParameters", items: PARAMS, add: add_param });
        out.push(Case { text, before: "fontMaster", key: "featurePrefixes", items: CLASSES, add: add_prefix });
    }
    out
}

#[test]
fn an_item_that_cannot_be_read_stays_in_its_list_when_the_list_is_edited() {
    for Case { text, before, key, items, add } in cases() {
        let case = format!("{key} in {}", if text == V2 { "version 2" } else { "version 3" });
        let list = items.join(",\n");
        let text = replaced(text, before, &format!("{key} = (\n{list}\n);\n{before}"));
        let (mut font, warnings) = read_reporting(&text).unwrap();
        assert!(warnings.len() == 1 && warnings[0].contains(&format!("`{key}`")) && warnings[0].contains("number 2"), "{case}: {warnings:?}");
        assert_eq!(write(&font).unwrap(), text, "{case}: nothing was edited");

        add(&mut font);
        assert!(!info_losses(&font).iter().any(|l| l.contains(key)), "{case}: {:?}", info_losses(&font));
        let out = write(&font).unwrap();
        assert!(out.contains(&format!("{key} = (\n{list},\n")), "{case}: {out}");
        assert!(out.contains("Added") || out.contains("77"), "{case}: {out}");
        assert!(!out.contains("glyphsUnread"), "{case}: {out}");
        assert_eq!(write(&read(&out).unwrap()).unwrap(), out, "{case}: a second save");
    }
}

#[test]
fn an_unread_item_outlives_the_items_beside_it_and_a_save_in_another_version() {
    let text =
        replaced(V3, "metrics = (", "instances = (\n{\nname = Light;\n},\n{\nname = Black;\n},\n{\nexports = 2;\nname = Odd;\n}\n);\nmetrics = (");
    let mut font = read(&text).unwrap();
    assert_eq!(font.instances.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Light", "Black"]);
    Arc::make_mut(&mut font.instances).remove(0);
    assert!(write(&font).unwrap().contains("instances = (\n{\nname = Black;\n},\n{\nexports = 2;\nname = Odd;\n}\n);"));
    font.source.glyphs_version = Some(2);
    assert!(write(&font).unwrap().contains("{\nexports = 2;\nname = Odd;\n}"));
    font.source.glyphs_version = Some(3);
    Arc::make_mut(&mut font.instances).clear();
    assert!(write(&font).unwrap().contains("instances = (\n{\nexports = 2;\nname = Odd;\n}\n);"));
}

#[test]
fn kerning_that_cannot_be_read_stays_beside_the_pairs() {
    let table = "kerningLTR = {\nm01 = {\nA = {\nT = -30;\nV = odd;\n};\nB = 5;\n};\nm02 = none;\n};\n";
    let text = replaced(V3, "metrics = (", &format!("{table}metrics = ("));
    let (mut font, warnings) = read_reporting(&text).unwrap();
    assert!(warnings.len() == 1 && warnings[0].contains("`kerningLTR`"), "{warnings:?}");
    assert_eq!(font.kerning.ltr.get("m01", "A", "T"), Some(-30.0));
    assert_eq!(write(&font).unwrap(), text);
    Arc::make_mut(&mut font.kerning).ltr.set("m01", "A", "Y", -7.0);
    let out = write(&font).unwrap();
    for kept in ["T = -30;", "Y = -7;", "V = odd;", "B = 5;", "m02 = none;"] {
        assert!(out.contains(kept), "{kept}: {out}");
    }
    let mut back = read(&out).unwrap();
    assert_eq!(write(&back).unwrap(), out);
    // A pair set in place of the value replaces that value alone.
    Arc::make_mut(&mut back.kerning).ltr.set("m01", "A", "V", -8.0);
    let out = write(&back).unwrap();
    assert!(out.contains("V = -8;") && !out.contains("odd") && out.contains("B = 5;"), "{out}");
    assert!(info_losses(&back).iter().any(|l| l.contains("values of `kerningLTR`") && l.contains("(1)")), "{:?}", info_losses(&back));
}

#[test]
fn unread_kerning_and_guides_go_to_version_2_and_back_or_are_named() {
    let tables = "kerningLTR = {\nm01 = {\nA = {\nT = -30;\nV = odd;\n};\n};\n};\nkerningRTL = {\nm01 = {\nA = {\nV = five;\n};\n};\n};\n\
                  kerningVertical = {\nm01 = {\nA = {\nB = six;\n};\n};\n};\n";
    let text = replaced(V3, "metrics = (", &format!("{tables}metrics = ("));
    let text = replaced(&text, "layerId = m01;", "guides = (\n{\npos = (10,0);\n},\n{\npos = 5;\n}\n);\nlayerId = m01;");
    let mut font = read(&text).unwrap();
    assert!(font.kerning.rtl.is_empty() && font.kerning.vertical.is_empty());
    assert_eq!(write(&font).unwrap(), text);
    font.source.glyphs_version = Some(2);
    let lost: Vec<String> = info_losses(&font).into_iter().filter(|l| l.contains("could not be read")).collect();
    assert!(lost.len() == 2 && lost[0].contains("the font") && lost[0].contains("`kerningRTL`"), "{lost:?}");
    assert!(lost[1].contains("glyph `A`, layer `m01`") && lost[1].contains("`guides`"), "{lost:?}");
    let v2 = write(&font).unwrap();
    assert!(
        v2.contains("\nkerning = {\nm01 = {\nA = {\nT = -30;\nV = odd;\n};") && v2.contains("\nvertKerning = {\nm01 = {\nA = {\nB = six;"),
        "{v2}"
    );
    assert!(v2.contains("position = \"{10, 0}\";"), "{v2}");
    for gone in ["kerningLTR", "kerningRTL", "kerningVertical", "guides", "pos = 5;"] {
        assert!(!v2.contains(gone), "{gone}: {v2}");
    }
    let mut back = read(&v2).unwrap();
    assert_eq!(back.kerning.ltr.get("m01", "A", "T"), Some(-30.0));
    back.source.glyphs_version = Some(3);
    assert!(!info_losses(&back).iter().any(|l| l.contains("could not be read")), "{:?}", info_losses(&back));
    let v3 = write(&back).unwrap();
    assert!(
        v3.contains("kerningLTR = {\nm01 = {\nA = {\nT = -30;\nV = odd;") && v3.contains("kerningVertical = {\nm01 = {\nA = {\nB = six;"),
        "{v3}"
    );
    assert!(!v3.contains("\nkerning = {") && !v3.contains("vertKerning"), "{v3}");
}

#[test]
fn contextual_kerning_that_cannot_be_read_stays_beside_new_contexts() {
    let mut font = read(&replaced(V4_CONTEXT, "m02 = -8;", "m02 = odd;")).unwrap();
    let new = KernContext { context: "B".into(), values: vec![("m01".into(), 4.0)] };
    Arc::make_mut(&mut font.kerning).context.push(new);
    let out = write(&font).unwrap();
    for kept in ["m01 = -20;", "m02 = odd;", "B = {\nm01 = 4;\n};"] {
        assert!(out.contains(kept), "{kept}: {out}");
    }
    // Where no dictionary stands, new contexts replace it.
    let whole = "kerningContext = {\n\"A V | T\" = {\nm01 = -20;\nm02 = 12.5;\n};\nT = {\nm02 = -8;\n};\n};";
    let (mut font, warnings) = read_reporting(&replaced(V4_CONTEXT, whole, "kerningContext = odd;")).unwrap();
    assert!(warnings.iter().any(|w| w.contains("`kerningContext`")), "{warnings:?}");
    assert!(info_losses(&font).is_empty(), "{:?}", info_losses(&font));
    Arc::make_mut(&mut font.kerning).context.push(KernContext { context: "B".into(), values: vec![("m01".into(), 4.0)] });
    assert!(info_losses(&font).iter().any(|l| l.contains("`kerningContext`")), "{:?}", info_losses(&font));
}

#[test]
fn an_axis_or_stem_that_cannot_be_read_keeps_its_place() {
    let axes = "{\nname = Weight;\ntag = wght;\n}";
    let text = replaced(V3, axes, &format!("{axes},\nOdd,\n{{\nhidden = 2;\nname = Slant;\n}}"));
    let text = replaced(&text, "400\n);", "400,\n50,\n7\n);");
    let text = replaced(&text, "name = Regular;\n", "name = Regular;\nstemValues = (\n10,\n20\n);\n");
    let text = replaced(&text, "unitsPerEm", "stems = (\n{\nhorizontal = 1;\n},\n{\nname = stem;\n}\n);\nunitsPerEm");
    let (mut font, warnings) = read_reporting(&text).unwrap();
    assert!(warnings.iter().any(|w| w.contains("number 2") && w.contains("`axes`")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("number 1") && w.contains("`stems`")), "{warnings:?}");
    assert_eq!(font.axes.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Weight", "", "Slant"]);
    assert_eq!(font.stems.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["", "stem"]);
    assert_eq!(write(&font).unwrap(), text);

    Arc::make_mut(&mut font.axes).push(Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() });
    Arc::make_mut(&mut font.stems)[1].name = "renamed".into();
    assert!(!info_losses(&font).iter().any(|l| l.contains("could not be read")), "{:?}", info_losses(&font));
    let out = write(&font).unwrap();
    assert!(out.contains("},\nOdd,\n{\nhidden = 2;\nname = Slant;\n},\n{\nname = Width;"), "{out}");
    assert!(out.contains("stems = (\n{\nhorizontal = 1;\n},\n{\nname = renamed;"), "{out}");
    let back = read(&out).unwrap();
    assert_eq!((back.axes.len(), back.stems.len()), (4, 2));

    // A name in place of the item replaces it, and the save says so.
    Arc::make_mut(&mut font.stems)[0].name = "new".into();
    assert!(info_losses(&font).iter().any(|l| l.contains("number 1 in the list `stems`")), "{:?}", info_losses(&font));
}

#[test]
fn a_value_list_that_cannot_be_read_is_named_before_values_replace_it() {
    let text = replaced(V3, "name = Regular;\n", "name = Regular;\nstemValues = (\n10,\nodd\n);\n");
    let (mut font, warnings) = read_reporting(&text).unwrap();
    assert!(warnings.len() == 1 && warnings[0].contains("master `Regular`: `stemValues`"), "{warnings:?}");
    assert!(!info_losses(&font).iter().any(|l| l.contains("could not be read")), "{:?}", info_losses(&font));
    assert_eq!(write(&font).unwrap(), text);
    Arc::make_mut(&mut font.masters)[0].stem_values = vec![1.0, 2.0];
    assert!(info_losses(&font).iter().any(|l| l.contains("master `Regular`: `stemValues`")), "{:?}", info_losses(&font));
}

#[test]
fn a_change_of_version_names_every_value_left_unread() {
    const LAYER3: &str = "layerId = m01;\nshapes";
    const LAYER2: &str = "layerId = \"3FB85DAF-C7EF\";\npaths";
    // (the file's version, text of its fixture, what stands there instead, the name the report gives)
    let cases = [
        (3, "metrics = (", "instances = (\n{\nexports = 2;\nname = Odd;\n}\n);\nmetrics = (", "instances"),
        (3, "metrics = (", "kerningLTR = {\nm01 = {\nA = {\nV = odd;\n};\n};\n};\nmetrics = (", "kerningLTR"),
        (3, "metrics = (", "kerningRTL = {\nm01 = {\nA = {\nV = odd;\n};\n};\n};\nmetrics = (", "kerningRTL"),
        (3, "unitsPerEm", "stems = (\nOdd\n);\nunitsPerEm", "stems"),
        (3, "name = Regular;\n", "name = Regular;\nstemValues = (\n10,\nodd\n);\n", "stemValues"),
        (3, LAYER3, "attr = {\nsbixSize = odd;\n};\nlayerId = m01;\nshapes", "attr"),
        (3, LAYER3, "background = odd;\nlayerId = m01;\nshapes", "background"),
        (3, LAYER3, "backgroundImage = {\nimagePath = a.png;\npos = (10,odd);\n};\nlayerId = m01;\nshapes", "backgroundImage"),
        (3, "unitsPerEm", "foo = 1;\nunitsPerEm", "foo"),
        (3, "id = m01;\n", "id = m01;\nfoo = 1;\n", "foo"),
        (3, "glyphname = A;\n", "glyphname = A;\nfoo = 1;\n", "foo"),
        (3, "name = top;\n", "name = top;\nfoo = 1;\n", "foo"),
        (3, "ref = B;\n", "ref = B;\nfoo = 1;\n", "foo"),
        (2, LAYER2, "guideLines = (\n{\nposition = 5;\n}\n);\nlayerId = \"3FB85DAF-C7EF\";\npaths", "guideLines"),
        (2, LAYER2, "background = odd;\nlayerId = \"3FB85DAF-C7EF\";\npaths", "background"),
        (2, LAYER2, "backgroundImage = {\nimagePath = a.png;\ntransform = odd;\n};\nlayerId = \"3FB85DAF-C7EF\";\npaths", "backgroundImage"),
        (2, "\"{810, 12}\",\n", "\"{810, 12}\",\nodd,\n", "alignmentZones"),
        (2, "weightValue = 180;\n", "weightValue = odd;\n", "weightValue"),
        (2, "familyName = Old;\n", "customParameters = (\n{\nname = Axes;\nvalue = odd;\n}\n);\nfamilyName = Old;\n", "Axes"),
        (2, "glyphname = A;\n", "glyphname = A;\nfoo = 1;\n", "foo"),
    ];
    for (from, find, instead, name) in cases {
        let text = replaced(if from == 2 { V2 } else { V3 }, find, instead);
        for to in [2, 3] {
            let mut font = read(&text).unwrap();
            font.source.glyphs_version = Some(to);
            let mut report = convert(&mut font, from);
            report.extend(info_losses(&font));
            let named = report.iter().filter(|l| l.contains(&format!("`{name}`"))).count();
            assert_eq!(named, usize::from(from != to), "{instead} from {from} to {to}: {report:?}");
        }
    }
    // A file the app read whole has nothing to name, however it spells its values.
    for (from, to, text) in [(2, 3, V2), (3, 2, V3)] {
        let mut font = read(text).unwrap();
        font.source.glyphs_version = Some(to);
        let report = convert(&mut font, from);
        assert!(report.is_empty(), "from {from} to {to}: {report:?}");
    }
}

#[test]
fn a_value_list_that_cannot_be_read_is_named_once_a_definition_is_removed() {
    let text = replaced(V3, "name = Regular;\n", "name = Regular;\nstemValues = (\n10,\nodd\n);\n");
    let text = replaced(&text, "unitsPerEm", "stems = (\n{\nname = a;\n},\n{\nname = b;\n}\n);\nunitsPerEm");
    let mut font = read(&text).unwrap();
    assert_eq!(write(&font).unwrap(), text);
    let named = |f: &Font| info_losses(f).iter().filter(|l| l.contains("which value of `stemValues`")).count();
    assert_eq!(named(&font), 0);
    Arc::make_mut(&mut font.stems).remove(0);
    assert_eq!(named(&font), 1, "{:?}", info_losses(&font));
}

#[test]
fn a_file_with_the_keys_of_the_records_is_read_without_them() {
    let record = "com.glyphcraft.glyphsUnread.glyphs = {\n0 = odd;\n};\n";
    let font = read(&replaced(V3, "familyName", &format!("{record}familyName"))).unwrap();
    assert_eq!(write(&font).unwrap(), V3);
}

#[test]
fn what_stands_where_no_list_belongs_is_named_on_opening() {
    let text = replaced(V3, "layerId = m01;", "attr = {\nsbixSize = odd;\n};\nlayerId = m01;");
    let text = replaced(&text, "metrics = (", "instances = {\na = 1;\n};\nkerning = {\nm01 = none;\n};\nmetrics = (");
    let (font, warnings) = read_reporting(&text).unwrap();
    assert_eq!(write(&font).unwrap(), text);
    for key in ["`attr`", "`instances`", "`kerning`"] {
        assert_eq!(warnings.iter().filter(|w| w.contains(key)).count(), 1, "{key}: {warnings:?}");
    }
}

#[test]
fn a_package_gives_each_feature_file_to_its_own_feature() {
    let features = "features = (\n{\ncode = \"sub a by b;\";\ntag = aaaa;\n},\n{\ncode = \"sub b by c;\";\n},\n{\ncode = \"sub c by d;\";\ntag = cccc;\n},\n);\n";
    let font = read(&replaced(V4_CONTEXT, "fontMaster", &format!("{features}fontMaster"))).unwrap();
    let files = write_package(&font).unwrap();
    let file = |path: &str| std::str::from_utf8(&files[path]).unwrap();
    assert_eq!((file("features/aaaa.fea"), file("features/cccc.fea")), ("sub a by b;", "sub c by d;"));
    assert!(file("fontinfo.plist").contains("sub b by c;"));
    let back = read_package(&files).unwrap();
    assert_eq!(back.features, font.features);
    assert_eq!(write_package(&back).unwrap(), files);
}

#[test]
fn a_version_2_axis_left_at_its_defaults_is_there_when_the_file_is_read_again() {
    let axes = |f: &Font| f.axes.iter().map(|a| format!("{} {}", a.name, a.tag)).collect::<Vec<_>>();
    let add = |f: &mut Font, name: &str, tag: &str, value: f64| {
        Arc::make_mut(&mut f.axes).push(Axis { name: name.into(), tag: tag.into(), ..Default::default() });
        Arc::make_mut(&mut f.masters)[0].location.push(value);
    };
    let two = replaced(V2, "weightValue = 180;\n", "weightValue = 180;\nwidthValue = 120;\n");
    // (the file, the axis added, its default value)
    for (text, name, tag, value) in [(two.as_str(), "Custom", "XXXX", 0.0), (V2, "Width", "wdth", 100.0)] {
        let mut font = read(text).unwrap();
        assert!(!write(&font).unwrap().contains("name = Axes;"));
        add(&mut font, name, tag, value);
        let out = write(&font).unwrap();
        let back = read(&out).unwrap();
        assert_eq!(axes(&back), axes(&font), "{out}");
        assert_eq!(back.masters[0].location, font.masters[0].location);
        assert_eq!(write(&back).unwrap(), out, "a second save");
        // A value of its own names the axis without the parameter.
        Arc::make_mut(&mut font.masters)[0].location.pop();
        Arc::make_mut(&mut font.masters)[0].location.push(value + 12.0);
        let out = write(&font).unwrap();
        assert!(!out.contains("name = Axes;"), "{out}");
        assert_eq!(axes(&read(&out).unwrap()), axes(&font));
    }
}

#[test]
fn a_version_2_axes_parameter_keeps_an_item_that_cannot_be_read() {
    let param = "customParameters = (\n{\nname = Axes;\nvalue = (\n{\nName = Optical;\nTag = opsz;\n},\nOdd\n);\n}\n);\n";
    let mut font = read(&replaced(V2, "familyName", &format!("{param}familyName"))).unwrap();
    assert_eq!(font.axes.len(), 2);
    Arc::make_mut(&mut font.axes)[0].tag = "OPTI".into();
    let out = write(&font).unwrap();
    assert!(out.contains("Name = Optical;\nTag = OPTI;\n},\nOdd\n"), "{out}");
}
