//! Every direction between the format versions with every kind of value: it is there when the file is
//! opened, or a line names it.

use glyphcraft_model::{MetricValue, Path, Properties, SmartPole, UserData};

use super::as_read::{replaced, v3_instance};
use super::other_version::v2_instance;
use super::read_back::{one_more, v4};
use super::*;

/// What an export in version `to` writes, made ready as the engine does it, with every line it gives.
fn prepared(font: &Font, to: u32) -> (Font, Vec<String>) {
    let mut font = font.clone();
    let mut lines = crate::set_format_version(&mut font, to);
    let (converted, kept) = crate::in_written_version(&font);
    lines.extend(kept);
    let same = matches!(converted, std::borrow::Cow::Borrowed(_));
    let mut font = converted.into_owned();
    if to < 4 {
        lines.extend(crate::images_to_layer_images(&mut font));
    }
    if !same {
        lines.extend(crate::read_back_losses(&font, &|| false).unwrap());
        lines.extend(info_losses(&font));
    }
    (font, lines)
}

struct Kind {
    what: &'static str,
    from: u32,
    text: String,
    edit: fn(&mut Font),
    /// The value as the file read again has it.
    seen: fn(&Font) -> String,
    /// For each of the other two versions, the lower one first: the value there, and a part of each
    /// line.
    to: [(&'static str, &'static [&'static str]); 2],
}

fn path(f: &Font) -> &Path {
    let paths = f.glyph("A").unwrap().layers[0].shapes.iter();
    paths.filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).next().unwrap()
}

fn component(f: &Font) -> &glyphcraft_model::Component {
    let shapes = f.glyph("A").unwrap().layers[0].shapes.iter();
    shapes.filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None }).next().unwrap()
}

fn anchor(f: &Font) -> &Anchor {
    &f.glyph("A").unwrap().layers[0].anchors[0]
}

fn no_edit(_: &mut Font) {}

/// A value without its layout: `(1,'text',{key=2})`.
fn plain(v: &Value) -> String {
    match v {
        Value::Array(a) => format!("({})", a.items.iter().map(plain).collect::<Vec<_>>().join(",")),
        Value::Dict(d) => format!("{{{}}}", d.entries.iter().map(|(k, v)| format!("{}={}", k.as_str(), plain(v))).collect::<Vec<_>>().join(",")),
        Value::String(s) => format!("'{}'", s.as_str()),
        v => v.as_num().map_or_else(|| format!("{v:?}"), |n| n.as_f64().to_string()),
    }
}

/// The axes with the first master's values.
fn axes(f: &Font) -> String {
    assert_eq!(f.axes.len(), f.masters[0].location.len());
    f.axes.iter().zip(&*f.masters[0].location.in_order(&f.axes)).map(|(a, v)| format!("{} {v}", a.name)).collect::<Vec<_>>().join(", ")
}

fn poles(f: &Font) -> String {
    let pole = |p: &SmartPole| format!("{} {}", p.property, if p.top { "top" } else { "bottom" });
    f.glyph("A").unwrap().layers[0].info.attrs.smart_poles.iter().map(pole).collect::<Vec<_>>().join(", ")
}

fn palettes(f: &Font) -> String {
    plain(f.info.params.get("Color Palettes").unwrap())
}

fn first_instance(f: &Font) -> String {
    let i = &f.instances[0];
    format!("exports {} visible {} kind {}", i.exports, i.visible, i.kind.as_deref().unwrap_or("-"))
}

fn attrs(f: &Font) -> String {
    let a = &path(f).info.attrs;
    format!("hidden {} opacity {:?} mask {:?}", a.hidden, a.opacity, a.mask)
}

/// `properties` with one entry: `key` with its values as `(language, text)`.
fn property(key: &str, values: &[(&str, &str)]) -> String {
    let values: Vec<String> = values.iter().map(|(language, text)| format!("{{\nlanguage = {language};\nvalue = {text};\n}}")).collect();
    format!("properties = (\n{{\nkey = {key};\nvalues = (\n{}\n);\n}}\n);", values.join(",\n"))
}

/// The languages and values of a property: `dflt Bar, DEU Schrift`.
fn names(properties: &Properties, key: &str) -> String {
    match properties.get(key).map(|p| &p.value) {
        Some(PropertyValue::Localized(values)) => values.iter().map(|l| format!("{} {}", l.language, l.value)).collect::<Vec<_>>().join(", "),
        Some(PropertyValue::Single(value)) => value.clone(),
        None => "-".into(),
    }
}

fn family_names(f: &Font) -> String {
    format!("{} | {}", f.family_name, names(&f.info.properties, "familyNames"))
}

fn style_names(f: &Font) -> String {
    let i = &f.instances[0];
    format!("{} | {}", i.name, names(&i.properties, "styleNames"))
}

fn user_data(u: &UserData) -> String {
    plain(&Value::Dict(u.0.clone()))
}

const AXES_PARAM: &str = "customParameters = (\n{\nname = Axes;\nvalue = (\n{\nName = Optical;\nTag = opsz;\n}\n);\n}\n);\nfamilyName";

fn from_2() -> Vec<Kind> {
    let surplus = replaced(&replaced(V2, "familyName", AXES_PARAM), "weightValue = 180;", "weightValue = 180;\nwidthValue = 120;");
    let stated = replaced(V2, "weightValue = 180;", "weightValue = 180;\nwidthValue = 100;");
    let palette = |colors: &str| {
        replaced(
            V2,
            "familyName",
            &format!("customParameters = (\n{{\nname = \"Color Palettes\";\nvalue = (\n(\n{colors}\n)\n);\n}}\n);\nfamilyName"),
        )
    };
    let pole = |v: &str| {
        let data = format!("userData = {{\nPartSelection = {{\nWidth = {v};\n}};\n}};\nlayerId = \"3FB85DAF-C7EF\";\npaths");
        replaced(V2, "layerId = \"3FB85DAF-C7EF\";\npaths", &data)
    };
    let defaults = replaced(&v2_instance("active = 1;\nisBold = 0;\nname = Bold;"), "name = top;", "locked = 0;\nname = top;");
    vec![
        Kind {
            what: "an axis value beyond the axes of the parameter",
            from: 2,
            text: surplus.clone(),
            edit: no_edit,
            seen: axes,
            to: [("Optical 180", &["`widthValue`"]), ("Optical 180", &["`widthValue`"])],
        },
        Kind {
            what: "the same after an axis was added in its place",
            from: 2,
            text: surplus,
            edit: |f| {
                f.axes.edit().push(Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() });
                one_more!(Arc::make_mut(&mut f.masters)[0].location, 105.0);
            },
            seen: axes,
            to: [("Optical 180, Width 105", &["`widthValue`"]), ("Optical 180, Width 105", &["`widthValue`"])],
        },
        Kind {
            what: "a stated axis default after its axis was deleted",
            from: 2,
            text: stated,
            edit: |f| {
                let gone = f.axes.last().unwrap().id;
                f.forget_axis(gone);
                f.axes.edit().pop();
            },
            seen: |f| format!("{} {}", axes(f), f.masters[0].extra.get(Family::Glyphs, "widthValue").is_some()),
            to: [("Weight 180 false", &[]), ("Weight 180 false", &[])],
        },
        Kind {
            what: "stated defaults",
            from: 2,
            text: defaults,
            edit: no_edit,
            seen: |f| format!("{} {}", first_instance(f), anchor(f).info.locked),
            to: [("exports true visible true kind - false", &[]), ("exports true visible true kind - false", &[])],
        },
        Kind {
            what: "an `active` nobody can read",
            from: 2,
            text: v2_instance("active = odd;\nname = Bold;"),
            edit: no_edit,
            seen: first_instance,
            to: [
                ("exports true visible true kind -", &["`active` of the version 2 file, which could not be read and is left out"]),
                ("exports true visible true kind -", &["`active` of the version 2 file, which could not be read and is left out"]),
            ],
        },
        Kind { what: "smart poles", from: 2, text: pole("2"), edit: no_edit, seen: poles, to: [("Width top", &[]), ("Width top", &[])] },
        Kind {
            what: "smart poles in another spelling",
            from: 2,
            text: pole("\"1\""),
            edit: no_edit,
            seen: poles,
            to: [("Width bottom", &[]), ("Width bottom", &[])],
        },
        Kind {
            what: "smart poles nobody can read",
            from: 2,
            text: pole("3"),
            edit: no_edit,
            seen: poles,
            to: [("", &["smart-glyph layers whose place"]), ("", &["smart-glyph layers whose place"])],
        },
        Kind {
            what: "palettes",
            from: 2,
            text: palette("\"255,0,0,255\",\n\"51,255\""),
            edit: no_edit,
            seen: palettes,
            to: [("(((255,0,0,255),(51,255)))", &[]), ("{palettes=({colors=((1,0,0,1),(0.2,1))})}", &[])],
        },
        Kind {
            what: "a palette nobody can read",
            from: 2,
            text: palette("red"),
            edit: no_edit,
            seen: palettes,
            to: [("(('red'))", &["a color that could not be read"]), ("(('red'))", &["a color that could not be read"])],
        },
        Kind {
            what: "a key the app does not know",
            from: 2,
            text: replaced(V2, "glyphname = A;", "glyphname = A;\nodd = 1;"),
            edit: no_edit,
            seen: |f| f.glyphs.len().to_string(),
            to: [("3", &["`odd` of the version 2 file"]), ("3", &["`odd` of the version 2 file"])],
        },
    ]
}

/// What a version 3 file and the same as version 4 hold, with the lines of a save as version 2.
fn from_3_and_4() -> Vec<Kind> {
    let shape = |find: &str, instead: &str| replaced(V3, find, instead);
    let stems = replaced(
        &replaced(V3, "name = Regular;\n", "name = Regular;\nstemValues = (\n10,\n20\n);\n"),
        "unitsPerEm",
        "stems = (\n{\nname = stem;\n}\n);\nunitsPerEm",
    );
    let defaults = v3_instance("isBold = 0;\nname = Bold;\ntype = single;\nvisible = 1;");
    let defaults = replaced(&defaults, "closed = 1;", "closed = 1;\nlocked = 0;");
    let defaults = replaced(&defaults, "pos = (10,0);", "locked = 0;\npos = (10,0);");
    let defaults = replaced(&defaults, "name = top;", "locked = 0;\nname = top;\norientation = left;");
    let mut out = Vec::new();
    type In2 = (&'static str, &'static [&'static str]);
    let mut add = |what: &'static str, text: String, edit: fn(&mut Font), seen: fn(&Font) -> String, in_2: In2, later: &'static str| {
        out.push(Kind { what, from: 3, text: text.clone(), edit, seen, to: [in_2, (later, &[])] });
        out.push(Kind { what, from: 4, text: v4(&text), edit, seen, to: [in_2, (later, &[])] });
    };
    add(
        "stated defaults",
        defaults,
        no_edit,
        |f| format!("{} {} {}", first_instance(f), path(f).info.locked, component(f).info.locked),
        ("exports true visible true kind single false false", &[]),
        "exports true visible true kind single false false",
    );
    add(
        "a locked path",
        shape("closed = 1;", "closed = 1;\nlocked = 1;"),
        no_edit,
        |f| path(f).info.locked.to_string(),
        ("true", &["locked paths: version 2 files have no place for this, so other apps may not read it (glyph `A`)"]),
        "true",
    );
    add(
        "a component's orientation",
        shape("pos = (10,0);", "orientation = 1;\npos = (10,0);"),
        no_edit,
        |f| format!("{:?}", component(f).info.orientation),
        ("Right", &["the side components are measured from: version 2 files have no place"]),
        "Right",
    );
    add(
        "an anchor's lock and orientation",
        shape("name = top;", "locked = 1;\nname = top;\norientation = center;"),
        no_edit,
        |f| format!("{} {:?}", anchor(f).info.locked, anchor(f).info.orientation),
        ("true Center", &["locked anchors: version 2", "the side anchors are measured from: version 2"]),
        "true Center",
    );
    add(
        "a locked node",
        shape("(500,0,l)", "(500,0,lX)"),
        no_edit,
        |f| path(f).nodes.iter().any(|n| n.locked).to_string(),
        ("false", &["node locks and orientations (1)"]),
        "true",
    );
    add(
        "a note",
        shape("unitsPerEm", "note = \"a note\";\nunitsPerEm"),
        no_edit,
        |f| f.note.clone(),
        ("a note", &["the font's note: version 2 files have no place"]),
        "a note",
    );
    add(
        "an instance that is off, hidden and of a kind",
        v3_instance("exports = 0;\nname = Bold;\ntype = variable;\nvisible = 0;"),
        no_edit,
        first_instance,
        (
            "exports false visible false kind variable",
            &["which instances are hidden: version 2", "the kind of instance, such as a variable font: version 2"],
        ),
        "exports false visible false kind variable",
    );
    add(
        "smart poles",
        shape("layerId = m01;\nshapes", "layerId = m01;\npartSelection = {\nWidth = 2;\n};\nshapes"),
        no_edit,
        poles,
        ("Width top", &[]),
        "Width top",
    );
    add(
        "a component before a path",
        V3.to_string(),
        |f| f.glyph_mut("A").unwrap().layers[0].shapes.reverse(),
        |f| f.glyph("A").unwrap().layers[0].shapes.iter().map(|s| if matches!(s, Shape::Path(_)) { 'P' } else { 'C' }).collect(),
        ("PC", &["the order of paths and components: different when the version 2 file is opened (glyph `A`)"]),
        "CP",
    );
    add(
        "a stem value without a stem",
        stems,
        no_edit,
        |f| format!("{:?}", f.masters[0].stem_values.in_order(&f.stems)),
        ("[10.0]", &["the stems' names and filters (1 stem)", "stems: different when the version 2 file is opened (master `Regular`)"]),
        "[10.0, 20.0]",
    );
    add(
        "a name of the font in one language that is not the default",
        shape("unitsPerEm", &format!("{}\nunitsPerEm", property("designers", &[("DEU", "Anna")]))),
        no_edit,
        |f| names(&f.info.properties, "designers"),
        ("dflt Anna", &["property `designers`: values other than the default one (1)"]),
        "DEU Anna",
    );
    add(
        "a name of the font stated twice for the default language",
        shape("unitsPerEm", &format!("{}\nunitsPerEm", property("designers", &[("dflt", "Anna"), ("dflt", "Berta")]))),
        no_edit,
        |f| names(&f.info.properties, "designers"),
        ("dflt Berta", &["property `designers`: values other than the default one (1)"]),
        "dflt Anna, dflt Berta",
    );
    add(
        "a name of an instance in one language that is not the default",
        v3_instance(&format!("name = Bold;\n{}", property("familyNames", &[("DEU", "Schrift")]))),
        no_edit,
        |f| {
            let i = &f.instances[0];
            format!("{} {}", names(&i.properties, "familyNames"), i.params.get("familyName").map(plain).unwrap_or_default())
        },
        ("DEU Schrift ", &["instance `Bold`: property `familyNames` (no parameter in format version 2)"]),
        "DEU Schrift ",
    );
    add(
        "a metric value without a metric",
        V3.to_string(),
        |f| one_more!(Arc::make_mut(&mut f.masters)[0].metric_values, MetricValue { pos: 7.0, over: 0.0 }),
        |f| f.masters[0].metric_values.values().any(|v| v.pos == 7.0).to_string(),
        ("false", &["metrics: different when the version 2 file is opened (master `Regular`)"]),
        "true",
    );
    out
}

fn from_3() -> Vec<Kind> {
    let glyph = |instead: &str| replaced(V3, "unicode = 65;", instead);
    let palette = "customParameters = (\n{\nname = \"Color Palettes\";\nvalue = (\n(\n(255,0,0,255),\n(51,255)\n)\n);\n}\n);\nfamilyName";
    let family = |values: &[(&str, &str)]| replaced(V3, "unitsPerEm", &format!("{}\nunitsPerEm", property("familyNames", values)));
    let part = "partsSettings = (\n{\nbottomName = Low;\nbottomValue = 0;\nname = Width;\ntopValue = 100;\n}\n);\nunicode = 65;";
    vec![
        Kind {
            what: "opacity and hidden",
            from: 3,
            text: replaced(V3, "closed = 1;", "attr = {\nhidden = 1;\nopacity = 0.5;\n};\nclosed = 1;"),
            edit: no_edit,
            seen: attrs,
            to: [("hidden false opacity None mask None", &["the paths' drawing attributes (1)"]), ("hidden true opacity Some(0.5) mask None", &[])],
        },
        Kind {
            what: "a shape the model cannot hold",
            from: 3,
            text: replaced(V3, "(500,0,l),", "(500,0,u),"),
            edit: no_edit,
            seen: |f| f.glyph("A").unwrap().layers[0].shapes.len().to_string(),
            to: [
                ("1", &["shapes kept as the version 3 file wrote them, which version 2 cannot read (1)"]),
                ("2", &["shapes kept as the version 3 file wrote them, which version 4 may read as something else (1)"]),
            ],
        },
        Kind {
            what: "palettes",
            from: 3,
            text: replaced(V3, "familyName", palette),
            edit: no_edit,
            seen: palettes,
            to: [("(('255,0,0,255','51,255'))", &[]), ("{palettes=({colors=((1,0,0,1),(0.2,1))})}", &[])],
        },
        Kind {
            what: "the name of a smart glyph's lowest value",
            from: 3,
            text: glyph(part),
            edit: no_edit,
            seen: |f| f.glyph("A").unwrap().info.parts[0].bottom_name.clone().unwrap_or_default(),
            to: [("Low", &[]), ("Low", &["the names of a smart glyph's lowest and highest values: version 4 files have no place"])],
        },
        Kind {
            what: "a family name the font information replaces",
            from: 3,
            text: family(&[("dflt", "Bar"), ("DEU", "Schrift")]),
            edit: no_edit,
            seen: family_names,
            to: [
                (
                    "Bar | -",
                    &[
                        "the family name `Test Sans` is replaced by `Bar` from Family Names",
                        "property `familyNames`: values other than the default one (1)",
                    ],
                ),
                ("Bar | dflt Bar, DEU Schrift", &["the family name `Test Sans` is replaced by `Bar` from Family Names"]),
            ],
        },
        Kind {
            what: "a family name replaced in English, after another language",
            from: 3,
            text: family(&[("DEU", "Schrift"), ("ENG", "Bar")]),
            edit: no_edit,
            seen: family_names,
            to: [
                (
                    "Bar | -",
                    &[
                        "the family name `Test Sans` is replaced by `Bar` from Family Names",
                        "property `familyNames`: values other than the default one (1)",
                    ],
                ),
                ("Bar | DEU Schrift, ENG Bar", &["the family name `Test Sans` is replaced by `Bar` from Family Names"]),
            ],
        },
        Kind {
            what: "a family name in one other language",
            from: 3,
            text: family(&[("DEU", "Schrift")]),
            edit: no_edit,
            seen: family_names,
            to: [("Test Sans | -", &["property `familyNames` (no key in format version 2)"]), ("Test Sans | dflt Test Sans, DEU Schrift", &[])],
        },
        Kind {
            what: "no family name but one in another language",
            from: 3,
            text: replaced(&family(&[("DEU", "Schrift")]), "familyName = \"Test Sans\";\n", ""),
            edit: no_edit,
            seen: family_names,
            to: [
                (" | -", &["property `familyNames` (no key in format version 2)"]),
                ("Schrift | DEU Schrift", &["the family name was empty and is `Schrift` in version 4, from another language in Family Names"]),
            ],
        },
        Kind {
            what: "a value in Family Names no family can have",
            from: 3,
            text: family(&[("dflt", "\"Bar\nTwo\"")]),
            edit: no_edit,
            seen: family_names,
            to: [
                ("Test Sans | -", &["property `familyNames` (no key in format version 2)"]),
                ("Test Sans | dflt Test Sans", &["the family name `Test Sans` replaces `Bar\nTwo` in Family Names"]),
            ],
        },
        Kind {
            what: "an instance name Style Names replaces",
            from: 3,
            text: v3_instance(&format!("name = Bold;\n{}", property("styleNames", &[("dflt", "Heavy"), ("DEU", "Fett")]))),
            edit: no_edit,
            seen: style_names,
            to: [
                (
                    "Heavy | dflt Heavy, DEU Fett",
                    &[
                        "instance `Bold`: the name `Bold` is replaced by `Heavy` from Style Names",
                        "instance `Heavy`: property `styleNames` (no parameter in format version 2)",
                    ],
                ),
                // The default value is the name, and the writer puts it back.
                ("Heavy | DEU Fett", &["instance `Bold`: the name `Bold` is replaced by `Heavy` from Style Names"]),
            ],
        },
        Kind {
            what: "an instance without a name but with one in another language",
            from: 3,
            text: v3_instance(&format!("isBold = 1;\n{}", property("styleNames", &[("DEU", "Fett")]))),
            edit: no_edit,
            seen: style_names,
            to: [
                (" | DEU Fett", &["property `styleNames` (no parameter in format version 2)"]),
                ("Fett | DEU Fett", &["instance `#1`: the name was empty and is `Fett` in version 4, from another language in Style Names"]),
            ],
        },
        Kind {
            what: "an anchor's user data",
            from: 3,
            text: replaced(V3, "pos = (300,700);\n}", "pos = (300,700);\nuserData = {\nk = 1;\n};\n}"),
            edit: no_edit,
            seen: |f| user_data(&anchor(f).info.user_data),
            to: [("{k=1}", &["the user data of anchors: version 2"]), ("{k=1}", &[])],
        },
        Kind {
            what: "a key the app does not know",
            from: 3,
            text: glyph("odd = 1;\nunicode = 65;"),
            edit: no_edit,
            seen: |f| f.glyphs.len().to_string(),
            to: [("2", &["`odd` of the version 3 file"]), ("2", &["`odd` of the version 3 file"])],
        },
    ]
}

fn from_4() -> Vec<Kind> {
    let base = v4(V3);
    let palette = |green: &str| {
        let value = format!("{{\npalettes = (\n{{\ncolors = (\n(1,0,0,1),\n(0,{green},0,1)\n);\n}}\n);\n}}");
        replaced(&base, "fontMaster", &format!("customParameters = (\n{{\nname = \"Color Palettes\";\nvalue = {value};\n}}\n);\nfontMaster"))
    };
    let names = "properties = (\n{\nkey = familyNames;\nvalues = (\n{\nlanguage = dflt;\nvalue = Markow;\n}\n);\n}\n);\nunitsPerEm";
    vec![
        Kind {
            what: "opacity and hidden",
            from: 4,
            text: replaced(&base, "closed = 1;", "attr = {\nhidden = 1;\nopacity = 0.5;\n};\nclosed = 1;"),
            edit: no_edit,
            seen: attrs,
            to: [
                ("hidden false opacity None mask None", &["the paths' drawing attributes (1)"]),
                ("hidden true opacity Some(0.5) mask None", &["hidden shapes: version 3 files", "the opacity of shapes: version 3 files"]),
            ],
        },
        Kind {
            what: "a mask that intersects",
            from: 4,
            text: replaced(&base, "closed = 1;", "attr = {\nmask = 2;\n};\nclosed = 1;"),
            edit: no_edit,
            seen: attrs,
            to: [
                ("hidden false opacity None mask None", &["the paths' drawing attributes (1)", "intersecting masks, left out"]),
                ("hidden false opacity None mask Some(2)", &[]),
            ],
        },
        Kind {
            what: "a tangent node",
            from: 4,
            text: replaced(&base, "(300,700,l)", "(300,700,lt)"),
            edit: no_edit,
            seen: |f| {
                path(f)
                    .nodes
                    .iter()
                    .map(|n| {
                        if n.tangent {
                            't'
                        } else if n.smooth {
                            's'
                        } else {
                            '-'
                        }
                    })
                    .collect()
            },
            to: [("--s", &["tangent nodes, written as smooth (1)"]), ("--s", &["tangent nodes, written as smooth (1)"])],
        },
        Kind {
            what: "palettes the lists hold",
            from: 4,
            text: palette("0.502"),
            edit: no_edit,
            seen: palettes,
            to: [("(('255,0,0,255','0,128,0,255'))", &[]), ("(((255,0,0,255),(0,128,0,255)))", &[])],
        },
        Kind {
            what: "a colour finer than the lists hold",
            from: 4,
            text: palette("0.5"),
            edit: no_edit,
            seen: palettes,
            to: [
                ("(('255,0,0,255','0,128,0,255'))", &["`Color Palettes`: colors finer than 8 bits, rounded (1)"]),
                ("(((255,0,0,255),(0,128,0,255)))", &["`Color Palettes`: colors finer than 8 bits, rounded (1)"]),
            ],
        },
        Kind {
            what: "an image among the shapes",
            from: 4,
            text: base.clone(),
            edit: |f| {
                let image = glyphcraft_model::Image { path: Some("a.png".into()), ..Default::default() };
                f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Image(Box::new(image)));
            },
            seen: |f| f.glyph("A").unwrap().layers[0].info.image.as_ref().and_then(|i| i.path.clone()).unwrap_or_default(),
            to: [
                ("a.png", &["images among the shapes, written as the layer image"]),
                ("a.png", &["images among the shapes, written as the layer image"]),
            ],
        },
        Kind {
            what: "contextual kerning",
            from: 4,
            text: replaced(&base, "metrics = (", "kerningContext = {\nT = {\nm01 = -8;\n};\n};\nmetrics = ("),
            edit: no_edit,
            seen: |f| f.kerning.context.len().to_string(),
            to: [("1", &[]), ("1", &[])],
        },
        Kind {
            what: "the family name among the properties",
            from: 4,
            text: replaced(&base, "unitsPerEm", names),
            edit: no_edit,
            seen: |f| f.family_name.clone(),
            to: [("Markow", &[]), ("Markow", &[])],
        },
        Kind {
            what: "an instance with another name under the key of the older versions",
            from: 4,
            text: v4(&v3_instance(&format!("name = Bold;\n{}", property("styleNames", &[("dflt", "Heavy")])))),
            edit: no_edit,
            seen: style_names,
            to: [
                (
                    "Heavy | dflt Heavy",
                    &[
                        "instance `Heavy`: another name the version 4 file had for it, `Bold`",
                        "instance `Heavy`: property `styleNames` (no parameter in format version 2)",
                    ],
                ),
                ("Heavy | dflt Heavy", &["instance `Heavy`: another name the version 4 file had for it, `Bold`"]),
            ],
        },
        Kind {
            what: "an instance with its one name under the key of the older versions",
            from: 4,
            text: v4(&v3_instance(&format!("name = Bold;\n{}", property("styleNames", &[("DEU", "Fett")])))),
            edit: no_edit,
            seen: style_names,
            to: [("Bold | DEU Fett", &["instance `Bold`: property `styleNames` (no parameter in format version 2)"]), ("Bold | DEU Fett", &[])],
        },
    ]
}

#[test]
fn every_kind_of_value_is_kept_or_named_in_every_direction() {
    for Kind { what, from, text, edit, seen, to } in from_2().into_iter().chain(from_3_and_4()).chain(from_3()).chain(from_4()) {
        let mut font = read(&text).unwrap_or_else(|e| panic!("{what} in {from}: {e}"));
        assert_eq!(font.source.glyphs_version, Some(from), "{what}");
        edit(&mut font);
        // In its own version nothing is checked and nothing said.
        let (same, lines) = prepared(&font, from);
        assert_eq!((lines, same.source.kept_version()), (Vec::<String>::new(), from), "{what} in {from}");
        assert_eq!(same, font, "{what} in {from}");

        let others = [2, 3, 4].into_iter().filter(|v| *v != from);
        for (version, (value, expected)) in others.zip(to) {
            let case = format!("{what}, from {from} to {version}");
            let (written, lines) = prepared(&font, version);
            assert_eq!(lines.len(), expected.len(), "{case}: {lines:?}");
            for part in expected {
                assert!(lines.iter().any(|l| l.contains(part)), "{case}: {part} in {lines:?}");
            }
            let out = write(&written).unwrap();
            let file = read(&out).unwrap_or_else(|e| panic!("{case}: {e} in {out}"));
            assert_eq!(seen(&file), value, "{case}: {out}");
            // A package is the same file in parts.
            let package = read_package(&write_package(&written).unwrap()).unwrap_or_else(|e| panic!("{case}, a package: {e}"));
            assert_eq!(package.source.glyphs_version, Some(version), "{case}, a package");
            assert_eq!(seen(&package), value, "{case}, a package");
        }
    }
}

#[test]
fn a_file_that_could_not_be_opened_again_is_refused_and_names_the_glyphs() {
    // A key of version 3 in a version 2 file, with something else than that version has there.
    let layer = "layerId = \"3FB85DAF-C7EF\";\nwidth = 1000;";
    let font = read(&replaced(V2, layer, "layerId = \"3FB85DAF-C7EF\";\nshapes = odd;\nwidth = 1000;")).unwrap();
    for to in [3, 4] {
        let mut font = font.clone();
        font.source.set_glyphs_version(to);
        let (font, lines) = crate::in_written_version(&font);
        assert!(lines.iter().any(|l| l.contains("`shapes` of the version 2 file")), "{lines:?}");
        assert!(read(&write(&font).unwrap()).is_err(), "version {to} opens after all: the case tests nothing");
        let Err(crate::NoComparison::Unreadable(why)) = crate::read_back_losses(&font, &|| false) else { panic!("version {to}") };
        assert!(why.starts_with(&format!("a version {to} file")) && why.contains("because of glyph `uni2000`, so it is not saved"), "{why}");
    }
}

/// The ascender, cap height, x-height and descender an export of each master has.
fn heights(f: &Font) -> Vec<[f64; 4]> {
    let of = |m: &glyphcraft_model::Master| {
        let m = f.resolve(&glyphcraft_model::Target::Master(m.id.clone())).unwrap().metrics;
        [m.ascender, m.cap_height, m.x_height, m.descender]
    };
    f.masters.iter().map(of).collect()
}

/// A height that one master states and another leaves out has the format's value there, in every version.
#[test]
fn a_height_a_master_leaves_out_keeps_its_value_in_every_version() {
    let font = |version: u32| {
        let mut font = Font::new("R");
        font.source.set_glyphs_version(version);
        font.source.glyphs_kept_version = None;
        font.metrics.edit().push(glyphcraft_model::MetricDef::new(glyphcraft_model::metric::ASCENDER));
        font.metrics.edit().push(glyphcraft_model::MetricDef::new(glyphcraft_model::metric::X_HEIGHT));
        let bold = glyphcraft_model::Master { id: "bold".into(), name: "Bold".into(), ..font.masters[0].clone() };
        let (asc, x) = (font.metrics[0].id, font.metrics[1].id);
        let masters = std::sync::Arc::make_mut(&mut font.masters);
        masters.push(bold);
        masters[0].metric_values = Default::default();
        masters[1].metric_values = Default::default();
        masters[0].metric_values.set(x, MetricValue { pos: 450.0, over: 0.0 });
        masters[1].metric_values.set(asc, MetricValue { pos: 716.0, over: 0.0 });
        masters[1].metric_values.set(x, MetricValue { pos: 510.0, over: 0.0 });
        font
    };
    let expected = [[800.0, 700.0, 450.0, -200.0], [716.0, 700.0, 510.0, -200.0]];
    let old = read(&write(&font(2)).unwrap()).unwrap();
    assert_eq!(heights(&old), expected);
    assert!(!write(&old).unwrap().contains("ascender = 0"));
    for (font, to) in [(old, 3), (font(3), 2)] {
        assert_eq!(heights(&font), expected);
        let (written, lines) = prepared(&font, to);
        assert!(lines.is_empty(), "{lines:?}");
        assert_eq!(heights(&read(&write(&written).unwrap()).unwrap()), expected, "version {to}");
    }
}
