//! The predicate language on a font built in code: the handbook's examples, the attributes
//! read from layers and outlines, `class(…)` over the font's feature classes, the Apple
//! predicate forms (`like`, `in {…}`, `between`, `=>`) and hostile input.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Anchor, Component, Font, Glyph, Hint, Layer, Node, NodeKind, Path, Shape, Snippet};
use glyphcraft_plist::{Dict, Value};

use crate::predicate::{evaluate, parse, predicate_len, predicate_len_within};
use crate::*;

fn hint(kind: &str) -> Hint {
    let mut d = Dict::new();
    d.insert("type", Value::String(kind.into()));
    Hint { family: glyphcraft_model::Family::Glyphs, value: Value::Dict(d) }
}

fn extra_layer(id: &str, master: &str) -> Layer {
    let mut l = Layer::new(master, 600.0);
    l.id = id.into();
    l
}

fn class(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

/// `Font::new` (`.notdef`, `space`, A–Z, a–z) plus:
/// - A: a closed curve from (0,0) bulging to y 75 with off-curve points at y 100, width 600,
///   anchor `top` at (100, 700).
/// - Aacute: components A and acutecomb (anchor `_top`), aligned by the usual rule; B: a component and a path.
/// - C: a TrueType stem hint; D: a corner component; E: a colour palette layer; F: an SVG layer.
/// - a: three layers; b: tag `ipa`; c: tag `lang`; d: tag `todo`; e: note "done".
/// - alef-ar with the stored direction RTL.
/// - Feature classes Round (`o O @Bowls`), Bowls (`b d p q`), Tall (`b d l $[case == upper]`)
///   and a disabled class Off.
fn font() -> Font {
    let mut font = Font::new("Test");
    for (name, u) in [("acutecomb", 0x301), ("Aacute", 0xC1), ("alef-ar", 0x627)] {
        font.add_glyph(name, vec![u], 600.0).unwrap();
    }
    let edit = |font: &mut Font, name: &str, f: &dyn Fn(&mut Glyph)| {
        let mut g = font.glyph_mut(name).unwrap();
        f(&mut g);
    };
    edit(&mut font, "A", &|g| {
        let nodes = vec![
            Node::new(0.0, 0.0, NodeKind::Line),
            Node::new(0.0, 100.0, NodeKind::OffCurve),
            Node::new(200.0, 100.0, NodeKind::OffCurve),
            Node::new(200.0, 0.0, NodeKind::Curve),
        ];
        g.layers[0].shapes = vec![Shape::Path(Path::new(true, nodes))];
        g.layers[0].anchors.push(Anchor::new("top", 100.0, 700.0));
    });
    edit(&mut font, "acutecomb", &|g| g.layers[0].anchors.push(Anchor::new("_top", 100.0, 700.0)));
    edit(&mut font, "Aacute", &|g| {
        g.layers[0].shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(Component::new("acutecomb", 0.0, 0.0))];
    });
    edit(&mut font, "B", &|g| {
        g.layers[0].shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0))];
    });
    edit(&mut font, "C", &|g| {
        let mut stem = hint("TTStem");
        if let Value::Dict(d) = &mut stem.value {
            d.insert("origin", Value::String("{0, 0}".into()));
            d.insert("target", Value::String("{0, 1}".into()));
        }
        g.layers[0].info.hints.push(stem);
    });
    edit(&mut font, "D", &|g| g.layers[0].info.hints.push(hint("Corner")));
    edit(&mut font, "E", &|g| {
        let mut l = extra_layer("colour0", "m01");
        l.info.attrs.color_palette = Some(glyphcraft_model::PaletteEntry::Index(0));
        g.layers.push(l);
    });
    edit(&mut font, "F", &|g| {
        let mut l = extra_layer("svg", "m01");
        l.info.attrs.svg = true;
        g.layers.push(l);
    });
    edit(&mut font, "a", &|g| {
        g.layers.push(extra_layer("backup1", "m01"));
        g.layers.push(extra_layer("backup2", "m01"));
    });
    edit(&mut font, "b", &|g| g.info.tags.push("ipa".into()));
    edit(&mut font, "c", &|g| g.info.tags.push("lang".into()));
    edit(&mut font, "d", &|g| g.info.tags.push("todo".into()));
    edit(&mut font, "e", &|g| g.info.note = "done".into());
    edit(&mut font, "alef-ar", &|g| g.info.direction = Some("RTL".into()));
    let features = Arc::make_mut(&mut font.features);
    features.classes = vec![
        class("Round", "o O @Bowls # the round letters"),
        class("Bowls", "b d p q"),
        class("Tall", "b d l $[case == upper]"),
        Snippet { disabled: true, ..class("Off", "a") },
    ];
    font
}

fn data() -> GlyphData {
    GlyphData::new().unwrap()
}

fn run(font: &Font, data: &GlyphData, text: &str) -> Vec<String> {
    let env = Env::new(font, data, None).unwrap();
    evaluate(&parse(text).unwrap_or_else(|e| panic!("{text}: {e}")), &env).unwrap()
}

#[test]
fn a_key_path_names_contextual_and_cursive_anchors() {
    let (mut font, data) = (font(), data());
    for (name, y) in [("#exit", 10.0), ("*origin", 20.0)] {
        font.glyph_mut("a").unwrap().layers[0].anchors.push(glyphcraft_model::Anchor::new(name, 5.0, y));
    }
    assert_eq!(run(&font, &data, "layer.anchors.#exit.y == 10"), ["a"]);
    assert_eq!(run(&font, &data, "layer.anchors.*origin.x == 5 AND layer.anchors.*origin.y > 15"), ["a"]);
    for text in ["#exit == 1", "name == a #comment", "layer*2 == 4"] {
        assert!(parse(text).is_err(), "{text}");
    }
}

#[test]
fn a_curve_extreme_on_a_whole_unit_equals_that_number() {
    let mut font = Font::new("Test");
    let nodes = [
        (648.0, -188.0, NodeKind::Line),
        (650.0, -186.0, NodeKind::OffCurve),
        (649.0, -185.0, NodeKind::OffCurve),
        (645.0, -186.0, NodeKind::Curve),
        (600.0, -188.0, NodeKind::Line),
    ];
    let nodes = nodes.into_iter().map(|(x, y, kind)| Node::new(x, y, kind)).collect();
    font.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(Path::new(true, nodes))];
    assert_eq!(run(&font, &data(), "layer.maxX == 649"), ["A"]);
    assert!(run(&font, &data(), "name == \"A\" AND layer.maxX > 649").is_empty());
}

#[test]
fn the_handbooks_examples_select_their_glyphs() {
    let (font, data) = (font(), data());
    let cases: &[(&str, &[&str])] = &[
        // Components are resolved: B and Aacute draw A.
        ("layer.maxY == 75", &["A", "B", "Aacute"]),
        ("name beginswith \"A\" AND layer.maxX == 200 AND layer.minX == 0 AND layer.minY == 0", &["A", "Aacute"]),
        ("layer.RSB == 400 AND layer.LSB == 0", &["A", "B", "Aacute"]),
        ("layer.anchors.top.y > 600", &["A"]),
        ("isAligned == true", &["Aacute"]),
        ("layer.isAligned", &["Aacute"]),
        ("hasHints == true", &["C"]),
        ("hasTrueTypeHints", &["C"]),
        ("hasPostScriptHints", &[]),
        ("hasCorners", &["D"]),
        ("isColorGlyph == true", &["E"]),
        ("isAnyColorGlyph == true", &["E", "F"]),
        ("hasSpecialLayers", &["E", "F"]),
        ("countOfLayers == 3", &["a"]),
        ("direction == RTL", &["alef-ar"]),
        ("\"ipa\" in tags OR (\"lang\" in tags AND case == lower)", &["b", "c"]),
        ("name in class(Round) AND name in class(Tall)", &["O", "b", "d"]),
        ("name in class(Bowls) AND case == lower", &["b", "d", "p", "q"]),
        ("name in class(Off)", &[]),
        ("script == \"greek\" AND case == upper", &[]),
        ("name endswith \".sc\"", &[]),
    ];
    for (text, want) in cases {
        assert_eq!(run(&font, &data, text), *want, "{text}");
    }
    let not_done = run(&font, &data, "\"todo\" in tags OR NOT note contains \"done\"");
    assert!(not_done.contains(&"d".to_string()) && !not_done.contains(&"e".to_string()));
    assert_eq!(not_done.len(), font.glyphs.len() - 1);
    // Font View has no classes of its own: the font's are read when a predicate asks.
    let hidden = Catalog::new(Env::new(&font, &data, None).unwrap())
        .select(&Selection { rules: Some(parse("name in class(Tall)").unwrap()), ..Selection::default() })
        .unwrap();
    assert!(hidden.contains(&"l".to_string()) && hidden.contains(&"Q".to_string()) && !hidden.contains(&"a".to_string()));
}

#[test]
fn apple_predicate_forms_read_back_from_their_text() {
    let (font, data) = (font(), data());
    for (text, want) in [
        ("name like \"?acute\"", vec!["Aacute"]),
        ("name LIKE 'alef*'", vec!["alef-ar"]),
        ("name in {\"b\", \"c\", \"zz\"}", vec!["b", "c"]),
        ("case in {upper, smallCaps} AND name beginswith \"A\"", vec!["A", "Aacute"]),
        ("\"todo\" in tags OR tags in {\"ipa\"}", vec!["b", "d"]),
        ("countOfLayers between {2, 3}", vec!["E", "F", "a"]),
        ("countOfLayers => 3", vec!["a"]),
        ("countOfLayers =< 1 AND name == \"b\"", vec!["b"]),
        ("isAligned in {yes}", vec!["Aacute"]),
    ] {
        assert_eq!(run(&font, &data, text), want, "{text}");
        let expr = parse(text).unwrap();
        let printed = expr.to_string();
        assert_eq!(parse(&printed).unwrap_or_else(|e| panic!("{printed}: {e}")), expr, "{text}");
    }
}

#[test]
fn hostile_predicates_and_classes_fail_with_a_message() {
    for (text, needle) in [
        ("name in {", "not closed"),
        ("name in {\"a\" \"b\"}", "`,`"),
        ("name in {}", "value"),
        ("countOfLayers between {1}", "two numbers"),
        ("countOfLayers between 1", "braces"),
        ("name between {1, 2}", "text attributes"),
        ("case in {huge}", "one of"),
        ("name like 3", "text"),
        ("changeCount > 1", "not supported"),
        ("outlineHasChanges", "not supported"),
        ("lastChange > 3", "dates take"),
        ("lastChange > \"yesterday\"", "a date is written"),
        ("lastChange > \"2024-13-01\"", "a date is written"),
        ("lastChange contains \"2024\"", "dates take"),
    ] {
        let e = parse(text).unwrap_err();
        assert!(e.0.contains(needle), "{text}: {e}");
    }
    assert!(parse(&format!("name like \"{}\"", "*".repeat(MAX_PATTERN_BYTES + 1))).is_err());
    assert_eq!(predicate_len("name matches \"[a-z]\"] rest"), Some(20));
    assert_eq!(predicate_len("name == 'a]b'"), None);
    assert_eq!(predicate_len("name == \"\\\"]\"]"), Some(13));
    // The scan stops after the longest predicate allowed.
    assert_eq!(predicate_len_within("ab]", 2), Some(2));
    assert_eq!(predicate_len_within("abc]", 2), None);
    assert_eq!(predicate_len(&format!("{}]", "a".repeat(MAX_PREDICATE_BYTES))), Some(MAX_PREDICATE_BYTES));
    assert_eq!(predicate_len(&format!("{}]", "a".repeat(MAX_PREDICATE_BYTES + 1))), None);

    let data = data();
    let mut font = Font::new("Test");
    let classes = &mut Arc::make_mut(&mut font.features).classes;
    classes.push(class("X", "@Y"));
    classes.push(class("Y", "a @X"));
    for i in 0..20 {
        classes.push(class(&format!("C{i}"), &format!("@C{}", i + 1)));
    }
    classes.push(class("C20", "a"));
    classes.push(class("Open", "a $[name == \"b\""));
    classes.push(class("Many", &"@Wide ".repeat(100)));
    classes.push(class("Wide", "$[true]"));
    for (name, needle) in [("X", "refers to itself"), ("C0", "levels deep"), ("Open", "not closed"), ("Nope", "no class")] {
        let e = feature_classes(&font, &data, None, Some([name].as_slice())).unwrap_err();
        assert!(e.0.contains(needle), "{name}: {e}");
    }
    assert_eq!(feature_classes(&font, &data, None, Some(["Many"].as_slice())).unwrap().get("Many").map(|m| m.len()), Some(font.glyphs.len()));
    // In Font View a broken class has no members; the font's other classes keep theirs.
    assert_eq!(run(&font, &data, "name in class(X) OR name in class(Open)"), Vec::<String>::new());
    assert_eq!(run(&font, &data, "name in class(C20)"), vec!["a"]);
    assert_eq!(run(&font, &data, "name in class(Many)").len(), font.glyphs.len());
}

/// `nil` means no value on every kind of attribute, alone, negated and in a list.
#[test]
fn nil_and_lists_of_values_work_on_every_kind_of_attribute() {
    let (mut font, data) = (font(), data());
    font.glyph_mut("a").unwrap().info.last_change = Some("2024-02-01 00:00:00 +0000".into());
    font.glyph_mut("b").unwrap().info.last_change = Some("2024-02-01 09:00:00 +0000".into());
    font.glyph_mut("a").unwrap().info.color = Some(glyphcraft_model::ColorLabel::Index(3));
    font.glyph_mut("b").unwrap().info.color = Some(glyphcraft_model::ColorLabel::Index(4));
    let all = font.glyphs.len();
    for (attr, with_value) in [("tags", vec!["b", "c", "d"]), ("lastChange", vec!["a", "b"]), ("colorIndex", vec!["a", "b"]), ("note", vec!["e"])] {
        assert_eq!(run(&font, &data, &format!("{attr} != nil")), with_value, "{attr}");
        assert_eq!(run(&font, &data, &format!("{attr} == nil")).len(), all - with_value.len(), "{attr}");
        assert_eq!(run(&font, &data, &format!("NOT {attr} in {{nil}}")), with_value, "{attr}");
    }
    assert_eq!(run(&font, &data, "NOT tags in {nil, \"ipa\"}"), ["c", "d"]);
    assert_eq!(run(&font, &data, "NOT colorIndex in {nil, 3}"), ["b"]);
    assert_eq!(run(&font, &data, "lastChange in {\"2024-02-01\", \"2020-01-01\"}"), ["a"]);
    assert_eq!(run(&font, &data, "lastChange in {\"2024-02-01 09:00\"}"), ["b"]);
}

/// Each predicate token naming a large class shares its resolved set instead of copying it.
#[test]
fn predicate_tokens_inside_classes_share_a_large_class() {
    let data = data();
    let mut font = Font::new("Test");
    let names: Vec<String> = (0..100_000).map(|i| format!("n{i}")).collect();
    let classes = &mut Arc::make_mut(&mut font.features).classes;
    classes.push(class("Big", &names.join(" ")));
    classes.push(class("Hits", &"$[name in class(Big)] ".repeat(5_000)));
    let found = feature_classes(&font, &data, None, Some(["Hits"].as_slice())).unwrap();
    assert_eq!(found.get("Hits").map(|m| m.len()), Some(0));
}

#[test]
fn alignment_follows_the_font_setting_and_the_component_rule() {
    let (mut font, data) = (font(), data());
    {
        let mut b = font.glyph_mut("B").unwrap();
        if let Some(Shape::Component(c)) = b.layers[0].shapes.get_mut(0) {
            c.info.alignment = Alignment::Forced;
        }
    }
    assert_eq!(run(&font, &data, "layer.isAligned"), vec!["B", "Aacute"]);
    Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = Some(true);
    assert_eq!(run(&font, &data, "layer.isAligned OR isAligned"), Vec::<String>::new());
}

/// The colour tokens (`color.export.glyphFilterTokens`): `isColorGlyph` for palette layers,
/// `isAnyColorGlyph` for every kind, `isAppleColorGlyph` for iColor layers; `colorIndex` in a
/// predicate is the glyph's colour label, as the feature-code tokens document it.
#[test]
fn colour_tokens_select_glyphs_by_their_colour_layers() {
    let mut font = Font::new("Colour");
    let master = font.masters[0].id.clone();
    let with_layer = |font: &mut Font, name: &str, set: &dyn Fn(&mut Layer)| {
        let mut l = extra_layer(&format!("{name}-colour"), &master);
        set(&mut l);
        font.glyph_mut(name).unwrap().layers.push(l);
    };
    with_layer(&mut font, "E", &|l| l.info.attrs.color_palette = Some(glyphcraft_model::PaletteEntry::Index(2)));
    with_layer(&mut font, "G", &|l| l.info.attrs.sbix_size = Some(64));
    with_layer(&mut font, "H", &|l| l.info.attrs.full_color = true);
    with_layer(&mut font, "S", &|l| l.info.attrs.svg = true);
    font.glyph_mut("K").unwrap().info.color = Some(glyphcraft_model::ColorLabel::Index(3));
    let data = data();
    let cases: &[(&str, &[&str])] = &[
        ("isColorGlyph", &["E"]),
        ("isColorGlyph == false AND name == \"E\"", &[]),
        ("isAnyColorGlyph", &["E", "G", "H", "S"]),
        ("isAppleColorGlyph == true", &["G"]),
        ("isAppleColorGlyph AND isAnyColorGlyph", &["G"]),
        ("colorIndex == 3", &["K"]),
    ];
    for (text, want) in cases {
        assert_eq!(run(&font, &data, text), *want, "{text}");
    }
}

/// The glyph attributes that read the compatibility check, the last change date, alignment, the
/// corner-component prefix and the glyph data.
#[test]
fn compatibility_dates_alignment_corners_and_glyph_data_attributes() {
    let (mut font, data) = (font(), data());
    font.add_glyph("_corner.serif", vec![], 600.0).unwrap();
    font.add_glyph("f_i.alt", vec![], 600.0).unwrap();
    font.add_glyph("lam_alef-ar.fina", vec![], 600.0).unwrap();
    font.add_glyph("comma_alef-ar", vec![], 600.0).unwrap();
    font.glyph_mut("a").unwrap().info.last_change = Some("2023-07-06 13:12:48 +0000".into());
    font.glyph_mut("b").unwrap().info.last_change = Some("2024-02-01 09:00:00 +0000".into());
    font.glyph_mut("c").unwrap().info.last_change = Some("2024-02-01".into());

    // `mastersCompatible` reads the same set as `masterCompatible`.
    let incompatible: HashSet<String> = ["B".to_string()].into_iter().collect();
    let env = Env::new(&font, &data, None).unwrap().with_incompatible(&incompatible);
    assert_eq!(evaluate(&parse("mastersCompatible == false").unwrap(), &env).unwrap(), ["B"]);
    assert!(!evaluate(&parse("mastersCompatible").unwrap(), &env).unwrap().contains(&"B".to_string()));
    assert!(parse("mastersCompatible == false").unwrap().reads(&Attr::MasterCompatible));
    assert!(!parse("name == \"B\"").unwrap().reads(&Attr::MasterCompatible));

    // Dates compare in time order; a date without a time is midnight; a glyph never changed has
    // no date.
    assert_eq!(run(&font, &data, "lastChange > \"2024-01-01\""), ["b", "c"]);
    assert_eq!(run(&font, &data, "lastChange >= \"2024-02-01 09:00\""), ["b"]);
    assert_eq!(run(&font, &data, "lastChange < \"2024-01-01\""), ["a"]);
    assert_eq!(run(&font, &data, "lastChange == \"2024-02-01\""), ["c"]);
    assert_eq!(run(&font, &data, "lastChange != nil"), ["a", "b", "c"]);
    let dated = parse("lastChange > \"2024-01-01\"").unwrap();
    assert!(dated.to_string().contains("\"2024-01-01 00:00:00\""), "{dated}");
    assert_eq!(parse(&dated.to_string()).unwrap(), dated);

    assert_eq!(run(&font, &data, "isCornerGlyph"), ["_corner.serif"]);

    // Aacute holds only components, aligned by default; B holds a path beside its component.
    assert_eq!(run(&font, &data, "hasAlignedWidth"), ["Aacute"]);
    Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = Some(true);
    assert!(run(&font, &data, "hasAlignedWidth").is_empty());

    assert_eq!(run(&font, &data, "baseString == \"fi\""), ["f_i.alt"]);
    // The script suffix at the end counts for every part: the comma is the Arabic one.
    assert_eq!(run(&font, &data, "baseString == \"\u{0644}\u{0627}\""), ["lam_alef-ar.fina"]);
    assert_eq!(run(&font, &data, "baseString == \"\u{060C}\u{0627}\""), ["comma_alef-ar"]);
    assert_eq!(run(&font, &data, "baseString == \"Á\""), ["Aacute"]);
    assert!(run(&font, &data, "baseString == nil").contains(&"_corner.serif".to_string()));
    assert_eq!(run(&font, &data, "glyphDataEntryString contains \"name=\\\"A\\\"\""), ["A"]);
    assert_eq!(run(&font, &data, "glyphDataEntryString beginswith \"<glyph unicode=\\\"0041\\\" name=\\\"A\\\" category=\\\"Letter\\\"\""), ["A"]);
}

#[test]
fn digit_and_word_classes_are_ascii() {
    let (mut font, data) = (font(), data());
    for (name, note) in [("a", "7"), ("b", "\u{663}"), ("c", "x_9"), ("d", "\u{e9}"), ("f", "-")] {
        font.glyph_mut(name).unwrap().info.note = note.into();
    }
    // In the predicate's text a backslash is written twice.
    assert_eq!(run(&font, &data, r#"note matches "\\d""#), ["a"], "the Arabic-Indic three is no digit");
    assert_eq!(run(&font, &data, r#"note matches "[\\d]+""#), ["a"]);
    assert_eq!(run(&font, &data, r#"note matches "\\w+" AND note != "done""#), ["a", "c"]);
    assert_eq!(run(&font, &data, r#"note matches "\\D""#), ["b", "d", "f"]);
    assert_eq!(run(&font, &data, r#"note matches "\\W""#), ["b", "d", "f"]);
    for (pattern, text, matches) in [
        // Ignoring case adds no letter to a set outside brackets.
        (r"\w", "\u{212a}", false),
        (r"\w", "\u{17f}", false),
        (r"\W", "\u{212a}", true),
        (r"\w+", "Ab", true),
        // An escaped backslash before a `d`, and brackets holding a `]`.
        (r"\\d", "\\d", true),
        (r"\\d", "7", false),
        (r"[]\d]+", "]7", true),
        (r"[^]\d]", "7", false),
        (r"[^\w]", "\u{e9}", true),
    ] {
        assert_eq!(Pattern::new(pattern, true).unwrap().is_match(text), matches, "{pattern} on {text:?}");
    }
    assert_eq!(Replacement::new(r"(\d)", r"<\1>", false).unwrap().apply("a1\u{663}"), "a<1>\u{663}");
}

/// Joiners and the Arabic number sign share a general category, and only the number sign is drawn.
#[test]
fn a_glyph_is_blank_when_nothing_is_to_be_drawn_for_it() {
    let mut font = Font::new("Test");
    font.glyphs = Default::default();
    let glyphs: [(&str, &[u32]); 9] = [
        (".notdef", &[]),
        ("space", &[0x20, 0xA0]),
        ("nbspace", &[]),
        ("zwj", &[0x200D]),
        ("fe0f", &[0xFE0F]),
        ("mixed", &[0x20, 0x61]),
        ("number-ar", &[0x600]),
        ("logo", &[0xE000]),
        ("a.alt", &[]),
    ];
    for (name, codes) in glyphs {
        font.add_glyph(name, codes.to_vec(), 600.0).unwrap();
    }
    assert_eq!(run(&font, &GlyphData::new().unwrap(), "isBlank"), ["space", "nbspace", "zwj", "fe0f"]);
}
