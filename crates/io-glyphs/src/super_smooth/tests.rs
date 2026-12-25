use std::borrow::Cow;

use glyphcraft_model::super_smooth_entry::KEY;
use glyphcraft_model::{Background, Font, Hoi, HoiAxis, HoiCurve, Layer, Node, NodeKind, Path, Shape, UserData};
use glyphcraft_plist::Dict;

use super::with_entries;
use crate::{read_reporting, string, write};

const VERSIONS: [u32; 3] = [2, 3, 4];

/// An open path of two curves that meet at the super-smooth node 3, drawn at (`x`, 0). With `far` =
/// 0 the second curve is straight there, and the node has no effective place.
fn bowl(x: f64, far: f64) -> Path {
    let points = [(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, far), (400.0, 400.0)];
    let kind = |i: usize| {
        if i == 0 {
            NodeKind::Line
        } else if i.is_multiple_of(3) {
            NodeKind::Curve
        } else {
            NodeKind::OffCurve
        }
    };
    let mut nodes: Vec<Node> = points.iter().enumerate().map(|(i, p)| Node::new(p.0 + x, p.1, kind(i))).collect();
    nodes[3].smooth = true;
    nodes[3].set_super_smooth(true);
    Path::new(false, nodes)
}

/// A closed path that starts at its super-smooth node, which the format writes last.
fn ring() -> Path {
    let points = [
        (200.0, 0.0),
        (330.0, 0.0),
        (400.0, 90.0),
        (400.0, 200.0),
        (400.0, 260.0),
        (310.0, 380.0),
        (200.0, 380.0),
        (60.0, 380.0),
        (0.0, 300.0),
        (0.0, 200.0),
        (0.0, 120.0),
        (90.0, 0.0),
    ];
    let kind = |i: usize| if i.is_multiple_of(3) { NodeKind::Curve } else { NodeKind::OffCurve };
    let mut nodes: Vec<Node> = points.iter().enumerate().map(|(i, p)| Node::new(p.0, p.1, kind(i))).collect();
    nodes[0].smooth = true;
    nodes[0].set_super_smooth(true);
    Path::new(true, nodes)
}

fn own_data() -> UserData {
    let mut d = Dict::new();
    d.insert("com.example.a", string("before our key"));
    d.insert("com.example.b", string("the other"));
    UserData(d)
}

/// Every kind of super-smooth node, in the drawing, its background and another layer.
fn font(version: u32) -> Font {
    let mut font = Font::new("Super");
    font.source.glyphs_version = Some(version);
    {
        let mut a = font.glyph_mut("A").unwrap();
        let mut corner = bowl(2000.0, 150.0);
        corner.nodes[3].smooth = false;
        corner.nodes[3].info.user_data = own_data();
        if version == 4 {
            corner.nodes[3].info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 2012.3, y: -7.0 } }]);
        }
        let mut other = Layer::new(a.layers[0].master.clone(), 500.0);
        other.id = "backup".into();
        other.info.name = Some("Backup".into());
        other.shapes = vec![Shape::Path(bowl(3000.0, 200.0))];
        let l = &mut a.layers[0];
        l.shapes = vec![Shape::Path(bowl(0.0, 150.0)), Shape::Path(bowl(1000.0, 0.0)), Shape::Path(corner)];
        l.info.background = Some(Background { shapes: vec![Shape::Path(ring())], ..Default::default() });
        a.layers.push(other);
    }
    font
}

/// The paths of the drawing, its background and the other layer.
fn paths(font: &Font) -> Vec<Path> {
    let a = font.glyph("A").unwrap();
    super::paths(&a.layers[0]).chain(super::paths(&a.layers[1])).cloned().collect()
}

fn places(p: &Path) -> Vec<(f64, f64, NodeKind, bool)> {
    p.nodes.iter().map(|n| (n.x, n.y, n.kind, n.smooth)).collect()
}

#[test]
fn super_smooth_nodes_come_back_and_other_programs_see_ordinary_ones() {
    for version in VERSIONS {
        let original = font(version);
        let written = write(&original).unwrap();
        assert_eq!(written.matches(KEY).count(), 5, "{version}: {written}");
        let (back, warnings) = read_reporting(&written).unwrap();
        assert!(warnings.is_empty(), "{version}: {warnings:?}");
        assert_eq!(paths(&back), paths(&original), "{version}");
        assert_eq!(write(&back).unwrap(), written, "{version}");

        // A program that does not know the key.
        let (other, _) = read_reporting(&written.replace(KEY, "com.example.c")).unwrap();
        for (seen, drawn) in paths(&other).iter().zip(paths(&original)) {
            assert!(!seen.has_super_smooth(), "{version}");
            assert_eq!(places(seen), places(&drawn.resolved()), "{version}");
            assert!(seen.nodes.iter().any(|n| n.on_curve() && n.smooth), "{version}: an ordinary smooth node");
        }
        let corner = &paths(&other)[2].nodes[3];
        assert!(corner.x > 2060.0, "{version}: at its effective place, {}", corner.x);
    }
}

#[test]
fn a_font_without_super_smooth_nodes_is_not_copied() {
    let mut plain = font(3);
    assert!(matches!(with_entries(Cow::Borrowed(&plain)), Cow::Owned(_)));
    for l in &mut plain.glyph_mut("A").unwrap().layers {
        super::change_paths(l, Path::has_super_smooth, &mut |p| p.nodes.iter_mut().for_each(|n| n.set_super_smooth(false)));
    }
    assert!(matches!(with_entries(Cow::Borrowed(&plain)), Cow::Borrowed(_)));
}

/// A node as a version writes it, up to its attributes.
fn node_text(version: u32, x: f64, y: f64, kind: NodeKind, smooth: bool) -> String {
    match (version, kind) {
        (2, NodeKind::OffCurve) => format!("\"{x} {y} OFFCURVE"),
        (2, _) => format!("\"{x} {y} CURVE{}", if smooth { " SMOOTH" } else { "" }),
        (_, NodeKind::OffCurve) => format!("({x},{y},o"),
        _ => format!("({x},{y},c{}", if smooth { "s" } else { "" }),
    }
}

/// What another program did to the file, and whether the node is still the super-smooth one.
#[test]
fn a_node_that_another_program_changed_is_the_ordinary_node_of_the_file() {
    let drawn = bowl(0.0, 150.0);
    let place = drawn.effective_place(3).unwrap().x;
    let rounded = (place * 1e3).round() / 1e3;
    assert_ne!(place, rounded);
    for version in VERSIONS {
        let mut font = Font::new("Changed");
        font.source.glyphs_version = Some(version);
        font.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(drawn.clone())];
        let written = write(&font).unwrap();
        let on = |x: f64, y: f64| node_text(version, x, y, NodeKind::Curve, true);
        let off = |x: f64, y: f64| node_text(version, x, y, NodeKind::OffCurve, false);
        let table = [
            ("the node moved", on(place, 0.0), on(80.0, 0.0), 3, (80.0, 0.0), false),
            ("the node back at the drawn place", on(place, 0.0), on(0.0, 0.0), 3, (0.0, 0.0), false),
            ("a handle moved", off(250.0, 0.0), off(280.0, 0.0), 4, (280.0, 0.0), false),
            ("a far handle moved", off(400.0, 150.0), off(400.0, 170.0), 5, (400.0, 170.0), false),
            ("three decimals", on(place, 0.0), on(rounded, 0.0), 3, (0.0, 0.0), true),
        ];
        for (what, from, to, at, now, stays) in table {
            assert_eq!(written.matches(&from).count(), 1, "{version}, {what}: {from} in {written}");
            let (back, warnings) = read_reporting(&written.replace(&from, &to)).unwrap();
            let a = back.glyph("A").unwrap();
            let Shape::Path(p) = &a.layers[0].shapes[0] else { panic!("{:?}", a.layers[0].shapes) };
            assert_eq!(p.has_super_smooth(), stays, "{version}, {what}");
            assert_eq!((p.nodes[at].x, p.nodes[at].y), now, "{version}, {what}");
            assert!(p.nodes[3].smooth, "{version}, {what}");
            assert!(p.nodes[3].info.user_data.is_empty(), "{version}, {what}: {:?}", p.nodes[3].info.user_data);
            assert_eq!(warnings.iter().filter(|w| w.contains("super-smooth") && w.contains("`A` (1)")).count(), usize::from(!stays), "{warnings:?}");
        }
    }
}

#[test]
fn a_value_that_is_not_an_entry_stays_user_data() {
    for version in VERSIONS {
        let mut font = Font::new("Malformed");
        font.source.glyphs_version = Some(version);
        font.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(bowl(0.0, 150.0))];
        let written = write(&font).unwrap();
        let file = written.replace("drawn", "drown");
        assert_ne!(file, written);
        let (back, warnings) = read_reporting(&file).unwrap();
        assert!(warnings.len() == 1 && warnings[0].contains(KEY), "{version}: {warnings:?}");
        let a = back.glyph("A").unwrap();
        let Shape::Path(p) = &a.layers[0].shapes[0] else { panic!("{:?}", a.layers[0].shapes) };
        assert!(!p.has_super_smooth(), "{version}");
        assert!(p.nodes[3].info.user_data.get(KEY).is_some(), "{version}");
        assert_eq!(write(&back).unwrap(), file, "{version}: the file is written as it was");
    }
}
