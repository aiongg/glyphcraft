//! Values a file writes another way than the reference app, or leaves out where the format
//! documents allow it: they reach the model, and saving loses none of them.

use super::*;

pub(super) fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "{from}");
    text.replacen(from, to, 1)
}

/// [`V3`] with one instance of the given entries.
pub(super) fn v3_instance(entries: &str) -> String {
    replaced(V3, "metrics = (", &format!("instances = (\n{{\n{entries}\n}}\n);\nmetrics = ("))
}

const V4_INSTANCES: &str = "{\n.appVersion = \"4108\";\n.formatVersion = 4;\nfontMaster = (\n{\nid = m01;\n},\n);\nglyphs = (\n);\ninstances = (\n{\nid = i1;\nproperties = (\n{\nkey = familyNames;\nvalues = (\n{\nlanguage = dflt;\nvalue = Duo;\n},\n);\n},\n{\nkey = styleNames;\nvalues = (\n{\nlanguage = dflt;\nvalue = Bold;\n},\n);\n},\n{\nkey = vendorID;\nvalue = ABCD;\n},\n);\n},\n{\nid = i2;\nproperties = (\n{\nkey = styleNames;\nvalues = (\n{\nlanguage = dflt;\nvalue = Black;\n},\n{\nlanguage = DEU;\nvalue = Fett;\n},\n);\n},\n);\n},\n);\nunitsPerEm = 1000;\nversionMajor = 1;\nversionMinor = 0;\n}\n";

#[test]
fn a_version_4_instance_has_its_name_in_a_property() {
    let mut font = read(V4_INSTANCES).unwrap();
    assert_eq!(font.instances.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Bold", "Black"]);
    assert_eq!(write(&font).unwrap(), V4_INSTANCES);
    assert!(info_losses(&font).is_empty());
    Arc::make_mut(&mut font.instances)[0].name = "Heavy".into();
    let v4 = write(&font).unwrap();
    assert_eq!(v4, V4_INSTANCES.replace("value = Bold;", "value = Heavy;"), "a new name is written where the file had it");
    // Version 3 has a key for it.
    font.source.glyphs_version = Some(3);
    let v3 = write(&font).unwrap();
    assert!(v3.contains("name = Heavy;") && !v3.contains("value = Heavy;"), "{v3}");
    let back = read(&v3).unwrap();
    assert_eq!(back.instances[0].name, "Heavy");
    // And a name read from version 3 gets the property in version 4, without the key.
    let mut font = read(&v3_instance("name = Bold;")).unwrap();
    font.source.glyphs_version = Some(4);
    let v4 = write(&font).unwrap();
    assert!(v4.contains("key = styleNames;") && !v4.contains("name = Bold;"), "{v4}");
    assert_eq!(read(&v4).unwrap().instances[0].name, "Bold");
    // A styleNames field with a default-language text of its own replaces the name: reported.
    Arc::make_mut(&mut font.instances)[0].properties.set("styleNames", "Fat", true);
    assert!(info_losses(&font).iter().any(|l| l.contains("instance `Bold`: its name")), "{:?}", info_losses(&font));
}

/// `GlyphsFileFormatv2.md` allows `"0"` and `"1"` for every flag.
#[test]
fn version_2_flags_may_be_strings() {
    let mut text = replaced(V2, "glyphname = Aacute;", "export = \"0\";\nglyphname = Aacute;");
    text = replaced(&text, "closed = 1;", "closed = \"1\";");
    text = replaced(&text, "{\nname = A;\n}", "{\nlocked = \"1\";\nname = A;\npiece = {\nWidth = \"1\";\n};\n}");
    text = replaced(
        &text,
        "fontMaster = (",
        "disablesNiceNames = \"1\";\nfeatures = (\n{\nautomatic = \"1\";\ncode = \"sub A by A;\";\ndisabled = \"0\";\nname = liga;\n}\n);\nfontMaster = (",
    );
    text = replaced(&text, "unitsPerEm", "instances = (\n{\nexports = \"0\";\nisBold = \"1\";\nname = Bold;\n}\n);\nunitsPerEm");
    let font = read(&text).unwrap();
    assert!(!font.glyph("Aacute").unwrap().export);
    assert!(matches!(font.glyph("A").unwrap().layers[0].shapes[0], Shape::Path(_)), "the contour is drawn");
    let Shape::Component(c) = &font.glyph("Aacute").unwrap().layers[0].shapes[0] else { panic!() };
    assert!(c.info.locked && c.info.smart_values[0].value == 1.0);
    assert!(font.features.features[0].automatic && !font.features.features[0].disabled);
    assert_eq!(font.info.settings.disables_nice_names, Some(true));
    assert!(!font.instances[0].exports && font.instances[0].is_bold);
    let out = write(&font).unwrap();
    for kept in ["disablesNiceNames = \"1\";", "exports = \"0\";", "isBold = \"1\";", "locked = \"1\";"] {
        assert!(out.contains(kept), "{kept} in {out}");
    }
    let back = read(&out).unwrap();
    assert_eq!((back.features, back.instances, back.info), (font.features, font.instances, font.info));
}

#[test]
fn names_with_quotes_they_do_not_need_reach_the_model() {
    let text = replaced(
        V3,
        "familyName",
        "customParameters = (\n{\nname = \"glyphOrder\";\nvalue = (\nB,\nA\n);\n},\n{\nname = fsType;\nvalue = (\n);\n}\n);\nfamilyName",
    );
    let text = replaced(
        &text,
        "unitsPerEm",
        "properties = (\n{\nkey = \"copyrights\";\nvalues = (\n{\nlanguage = \"dflt\";\nvalue = C;\n}\n);\n},\n{\nkey = vendorID;\nvalue = 1234;\n}\n);\nunitsPerEm",
    );
    let text = replaced(&text, "unicode = 65;", "production = \"uni0041\";\nunicode = 65;");
    let mut font = read(&text).unwrap();
    assert!(font.info.params.get("glyphOrder").is_some() && font.info.params.get("fsType").is_some());
    assert_eq!((font.info.properties.value("copyrights"), font.info.properties.value("vendorID")), (Some("C"), Some("1234")));
    assert_eq!(font.glyph("A").unwrap().info.production.as_deref(), Some("uni0041"));
    assert_eq!(write(&font).unwrap(), text, "the quotes stay");
    font.glyph_mut("A").unwrap().info.production = Some("A.x".into());
    assert!(write(&font).unwrap().contains("production = A.x;"));
}

#[test]
fn dictionary_keys_in_another_order_are_read() {
    let text =
        replaced(V3, "associatedMasterId = m01;\n", "associatedMasterId = m01;\nattr = {\naxisRules = (\n{\nmin = 500;\nmax = 700;\n}\n);\n};\n");
    let mut font = read(&text).unwrap();
    let rule = |f: &Font| f.glyph("A").unwrap().layers[1].info.attrs.axis_rules.values().copied().collect::<Vec<_>>();
    assert_eq!(rule(&font), [glyphcraft_model::AxisRule { min: Some(500.0), max: Some(700.0) }]);
    assert_eq!(write(&font).unwrap(), text);
    font.glyph_mut("A").unwrap().layers[1].info.attrs.axis_rules =
        PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: Some(550.0), max: Some(700.0) }]);
    assert_eq!(rule(&read(&write(&font).unwrap()).unwrap())[0].min, Some(550.0));
}

#[test]
fn version_2_names_with_line_breaks_are_names() {
    let text = replaced(V2, "familyName = Old;", "copyright = \"One\\012Two\";\ndesigner = \"Someone\";\nfamilyName = Old;");
    let mut font = read(&text).unwrap();
    assert_eq!(font.info.properties.value("copyrights"), Some("One\nTwo"));
    assert_eq!(font.info.properties.value("designers"), Some("Someone"));
    assert_eq!(write(&font).unwrap(), text);
    Arc::make_mut(&mut font.info).properties.set("designers", "Else", true);
    assert!(write(&font).unwrap().contains("designer = Else;"));
}

#[test]
fn version_2_nodes_and_zones_with_other_spacing_and_decimals_are_read() {
    let text = replaced(V2, "\"400 810 LINE\"", "\"400.0  810 LINE  {name = top; }\"");
    let mut font = read(&text).unwrap();
    let Shape::Path(p) = &font.glyph("A").unwrap().layers[0].shapes[0] else { panic!("the contour is drawn") };
    let n = p.nodes.iter().find(|n| n.y == 810.0 && n.x == 400.0).unwrap();
    assert_eq!(n.info.name.as_deref(), Some("top"));
    assert_eq!(write(&font).unwrap(), text);
    assert!(without_stale_layouts(&font).is_none());
    let mut g = font.glyph_mut("A").unwrap();
    let Shape::Path(p) = &mut g.layers[0].shapes[0] else { panic!() };
    p.nodes.iter_mut().find(|n| n.x == 400.0).unwrap().x = 410.0;
    drop(g);
    assert!(write(&font).unwrap().contains("\"410 810 LINE {name = top;}\""));
    // The overshoot of the ascender, written without a space.
    let font = read(&replaced(V2, "{810, 12}", "{810,12}")).unwrap();
    assert_eq!(font.metric(&font.masters[0], glyphcraft_model::metric::ASCENDER).unwrap().over, 12.0);
    assert_eq!(write(&font).unwrap(), V2);
}

#[test]
fn keys_the_format_lets_out_do_not_take_the_list_with_them() {
    let text = replaced(V3, "familyName", "classes = (\n{\nname = Empty;\n},\n{\ncode = A;\nname = Upper;\n}\n);\nfamilyName");
    let text = replaced(&text, "name = Weight;\ntag = wght;\n}", "name = Weight;\ntag = wght;\n},\n{\nname = Other;\n}");
    let font = read(&text).unwrap();
    assert_eq!(font.features.classes.iter().map(|c| (c.name.as_str(), c.code.as_str())).collect::<Vec<_>>(), [("Empty", ""), ("Upper", "A")]);
    assert_eq!(font.axes.iter().map(|a| (a.name.as_str(), a.tag.as_str())).collect::<Vec<_>>(), [("Weight", "wght"), ("Other", "")]);
    let out = write(&font).unwrap();
    assert!(!out.contains("tag = \"\";"), "{out}");
    let back = read(&out).unwrap();
    assert_eq!((back.features, back.axes), (font.features, font.axes));
}

/// What the model refuses is no reason to refuse the file.
#[test]
fn values_beyond_the_models_limits_do_not_close_the_file() {
    // A date in a layer's name is no coordinate and no rule.
    for name in ["Backup [20240131]", "{20240131}", "]99999999999]"] {
        let layer = format!("{{\nassociatedMasterId = \"3FB85DAF-C7EF\";\nlayerId = L2;\nname = \"{name}\";\nwidth = 1;\n}}");
        let text = replaced(V2, "width = 568;\n}\n);\nunicode = 0041;", &format!("width = 568;\n}},\n{layer}\n);\nunicode = 0041;"));
        let font = read(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let info = &font.glyph("A").unwrap().layers[1].info;
        assert!(info.name.as_deref() == Some(name) && info.attrs.is_empty(), "{info:?}");
        assert_eq!(write(&font).unwrap(), text);
    }
    let text = replaced(V3, "name = Regular;", "name = \"Regular\nTwo\";");
    let text = replaced(&text, "familyName = \"Test Sans\";", "familyName = \"Test\nSans\";");
    let mut font = read(&text).unwrap();
    assert!(font.masters[0].name.is_empty() && font.family_name.is_empty());
    assert_eq!(write(&font).unwrap(), text);
    Arc::make_mut(&mut font.masters)[0].name = "Light".into();
    assert!(write(&font).unwrap().contains("name = Light;"));
    let far = "annotations = (\n{\npos = (9000000,0);\ntype = Plus;\n}\n);\n";
    let text = replaced(V3, "associatedMasterId = m01;\n", &format!("{far}associatedMasterId = m01;\n"));
    assert_eq!(write(&read(&text).unwrap()).unwrap(), text);
    let far = "partsSettings = (\n{\nbottomValue = 0;\nname = Width;\ntopValue = 9000000;\n}\n);\n";
    let text = replaced(V3, "unicode = 65;", &format!("{far}unicode = 65;"));
    assert_eq!(write(&read(&text).unwrap()).unwrap(), text);
}
