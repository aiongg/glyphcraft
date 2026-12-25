use std::sync::Arc;

use glyphcraft_model::{Anchor, Background, Component, Extra, Family, Font, Node, NodeKind, Path, Shape, UserData};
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

/// The user data of each node, component and anchor of a layer and of its background.
fn of_shapes(l: &glyphcraft_model::Layer) -> Vec<UserData> {
    let b = l.info.background.as_ref().unwrap();
    let mut out = Vec::new();
    for (shapes, anchors) in [(&l.shapes, &l.anchors), (&b.shapes, &b.anchors)] {
        for s in shapes {
            match s {
                Shape::Path(p) => out.extend(p.nodes.iter().map(|n| n.info.user_data.clone())),
                Shape::Component(c) => out.push(c.info.user_data.clone()),
                other => panic!("{other:?}"),
            }
        }
        out.extend(anchors.iter().map(|a| a.info.user_data.clone()));
    }
    out
}

/// The same for the objects of a drawing, each with values of its own; one without such types gets no records.
#[test]
fn the_user_data_of_nodes_components_and_anchors_keeps_its_types() {
    let user = |n: i64| {
        let mut d = Dict::new();
        d.insert("a.list", xmlplist::parse_fragment("<array><false/><date>2026-10-08T12:00:00Z</date><string>a \"b\"</string></array>").unwrap());
        d.insert("b.on", Value::Bool(n % 2 == 0));
        d.insert("c.number", Value::Number(glyphcraft_plist::Number::int(n)));
        UserData(d)
    };
    let drawing = |first: i64| {
        let node = |x: f64, y: f64, n: Option<i64>| {
            let mut node = Node::new(x, y, NodeKind::Line);
            if let Some(n) = n {
                node.info.user_data = user(n);
            }
            node
        };
        let nodes = vec![node(0.0, 0.0, Some(first)), node(100.0, 0.0, None), node(50.0, 80.0, Some(first + 1))];
        let mut c = Component::new("B", 10.0, 0.0);
        c.info.user_data = user(first + 2);
        let mut a = Anchor::new("top", 50.0, 700.0);
        a.info.user_data = user(first + 3);
        (
            vec![
                Shape::Path(Path { id: Default::default(), closed: true, nodes, info: Default::default(), extra: Extra::new() }),
                Shape::Component(c),
            ],
            vec![a],
        )
    };
    for version in [2, 3, 4] {
        let mut font = Font::new("Shapes");
        font.source.glyphs_version = Some(version);
        let lost = info_losses(&font);
        {
            let mut a = font.glyph_mut("A").unwrap();
            let l = &mut a.layers[0];
            (l.shapes, l.anchors) = drawing(10);
            let (shapes, anchors) = drawing(20);
            l.info.background = Some(Background { shapes, anchors, ..Default::default() });
        }
        assert_eq!(info_losses(&font), lost, "{version}");
        let written = write(&font).unwrap();
        assert_eq!(written.matches(KEY).count(), 8, "{version}: {written}");
        let (back, warnings) = read_reporting(&written).unwrap();
        assert!(warnings.is_empty(), "{version}: {warnings:?}");
        let (was, now) = (of_shapes(&font.glyph("A").unwrap().layers[0]), of_shapes(&back.glyph("A").unwrap().layers[0]));
        assert_eq!(now, was, "{version}");
        assert_eq!(write(&back).unwrap(), written, "{version}");
    }
}

/// A node whose text another program laid out in its own way keeps that text, types in its user data or not.
#[test]
fn a_node_with_types_in_its_user_data_keeps_the_layout_of_the_file() {
    for (version, ours, theirs) in [(2, " LINE {", " LINE  {"), (3, "name = foo;", "name = \"foo\";"), (4, "name = foo;", "name = \"foo\";")] {
        let mut font = Font::new("Layout");
        font.source.glyphs_version = Some(version);
        let mut user = Dict::new();
        user.insert("a.date", xmlplist::parse_fragment("<date>2026-10-08T12:00:00Z</date>").unwrap());
        user.insert("b.on", Value::Bool(true));
        let mut nodes = vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line), Node::new(50.0, 80.0, NodeKind::Line)];
        nodes[1].info.name = Some("foo".into());
        nodes[1].info.user_data = UserData(user.clone());
        font.glyph_mut("A").unwrap().layers[0].shapes =
            vec![Shape::Path(Path { id: Default::default(), closed: true, nodes, info: Default::default(), extra: Extra::new() })];
        let written = write(&font).unwrap();
        assert_eq!(written.matches(ours).count(), 1, "{version}: {written}");
        let file = written.replace(ours, theirs);
        let back = read_reporting(&file).unwrap().0;
        let Shape::Path(p) = &back.glyph("A").unwrap().layers[0].shapes[0] else { panic!() };
        assert_eq!(p.nodes[1].info.user_data.0, user, "{version}");
        assert_eq!(write(&back).unwrap(), file, "{version}");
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
