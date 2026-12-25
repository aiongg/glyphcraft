//! Super-smooth nodes in a UFO: ordinary smooth points at their effective places, and object libs
//! that give the nodes back ([`crate::shapedata`]).
// Tests may unwrap and index, unlike shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use glyphcraft_hinting::NodeRef;
use glyphcraft_model::super_smooth_entry::KEY;
use glyphcraft_model::{Background, Font, Hoi, HoiAxis, HoiCurve, Layer, Node, NodeKind, Path, Shape, UserData};
use glyphcraft_plist::{Dict, Str, Value};

use crate::pskeys::{HintMark, HintStems, is_current, set_autohint};
use crate::{Files, ufo};

const GLIF: &str = "glyphs/A_.glif";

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

/// A closed path that starts at its super-smooth node.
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

/// Every kind of super-smooth node, in the drawing, its background and another layer.
fn font() -> Font {
    let mut font = Font::new("Super");
    {
        let mut a = font.glyph_mut("A").unwrap();
        let mut corner = bowl(2000.0, 150.0);
        corner.nodes[3].smooth = false;
        corner.nodes[3].locked = true;
        corner.nodes[3].info.identifier = Some("ownId".into());
        let mut own = Dict::new();
        own.insert("com.example.a", Value::String(Str::new("the person's")));
        corner.nodes[3].info.user_data = UserData(own);
        corner.nodes[3].info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 2012.3, y: -7.0 } }]);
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

fn paths(font: &Font) -> Vec<Path> {
    let a = font.glyph("A").unwrap();
    let shapes = a.layers.iter().flat_map(|l| l.shapes.iter().chain(l.info.background.iter().flat_map(|b| b.shapes.iter())));
    shapes.map(|s| if let Shape::Path(p) = s { p.clone() } else { panic!("{s:?}") }).collect()
}

fn places(p: &Path) -> Vec<(f64, f64, NodeKind, bool)> {
    p.nodes.iter().map(|n| (n.x, n.y, n.kind, n.smooth)).collect()
}

fn replaced(files: &Files, from: &str, to: &str) -> Files {
    let mut out = files.clone();
    for (_, bytes) in out.iter_mut().filter(|(path, _)| path.ends_with(".glif")) {
        *bytes = String::from_utf8(bytes.clone()).unwrap().replace(from, to).into_bytes();
    }
    out
}

#[test]
fn super_smooth_nodes_come_back_and_other_tools_see_ordinary_points() {
    let original = font();
    let files = ufo::write(&original).unwrap();
    let entries: usize = files.values().map(|b| String::from_utf8_lossy(b).matches(KEY).count()).sum();
    assert_eq!(entries, 5);
    assert_eq!(ufo::shape_losses(&original, false), Vec::<String>::new());
    let (back, warnings) = ufo::read_reporting(&files).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(paths(&back), paths(&original), "with the names, data and identifiers they had");
    assert_eq!(ufo::write(&back).unwrap(), files);

    // A tool that does not know the key.
    let other = ufo::read(&replaced(&files, KEY, "com.example.unknown")).unwrap();
    for (seen, drawn) in paths(&other).iter().zip(paths(&original)) {
        assert!(!seen.has_super_smooth());
        assert_eq!(places(seen), places(&drawn.resolved()));
    }
}

/// What another tool did to the file, and whether the node is still the super-smooth one.
#[test]
fn a_node_that_another_tool_changed_is_the_ordinary_point_of_the_file() {
    let drawn = bowl(0.0, 150.0);
    let place = drawn.effective_place(3).unwrap().x;
    let rounded = (place * 1e3).round() / 1e3;
    assert_ne!(place, rounded);
    let mut font = Font::new("Changed");
    font.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(drawn)];
    let files = ufo::write(&font).unwrap();
    let at = |x: f64, y: f64| format!("<point x=\"{x}\" y=\"{y}\"");
    let table = [
        ("the node moved", at(place, 0.0), at(80.0, 0.0), 3, (80.0, 0.0), false),
        ("a handle moved", at(250.0, 0.0), at(280.0, 0.0), 4, (280.0, 0.0), false),
        ("a far handle moved", at(400.0, 150.0), at(400.0, 170.0), 5, (400.0, 170.0), false),
        ("three decimals", at(place, 0.0), at(rounded, 0.0), 3, (0.0, 0.0), true),
    ];
    for (what, from, to, node, now, stays) in table {
        let changed = replaced(&files, &from, &to);
        assert_ne!(changed, files, "{what}: {from}");
        let (back, warnings) = ufo::read_reporting(&changed).unwrap();
        let p = &paths(&back)[0];
        assert_eq!(p.has_super_smooth(), stays, "{what}");
        assert_eq!((p.nodes[node].x, p.nodes[node].y), now, "{what}");
        assert!(p.nodes[3].smooth && p.nodes[3].info.identifier.is_none(), "{what}: {:?}", p.nodes[3]);
        assert!(back.glyph("A").unwrap().layers[0].info.user_data.is_empty(), "{what}");
        assert_eq!(warnings.len(), usize::from(!stays), "{what}: {warnings:?}");
    }

    let malformed = replaced(&files, "<key>drawn</key>", "<key>drown</key>");
    let (back, warnings) = ufo::read_reporting(&malformed).unwrap();
    assert!(warnings.len() == 1 && warnings[0].contains("could not be read"), "{warnings:?}");
    assert!(!paths(&back)[0].has_super_smooth());
    assert_eq!(ufo::write(&back).unwrap(), malformed, "it stays in the lib");
}

#[test]
fn a_ufo_2_has_the_outline_and_says_that_the_nodes_are_ordinary() {
    let mut font = font();
    font.source.ufo_version = Some(2);
    let lost = ufo::shape_losses(&font, false);
    assert!(lost.iter().any(|l| l.starts_with(ufo::SHAPE_LOSSES[12])), "{lost:?}");
    let files = ufo::write(&font).unwrap();
    let glif = String::from_utf8(files[GLIF].clone()).unwrap();
    assert!(!glif.contains(KEY), "{glif}");
    let back = ufo::read(&files).unwrap();
    for (seen, drawn) in paths(&back).iter().zip(paths(&font)) {
        assert!(!seen.has_super_smooth());
        assert_eq!(places(seen), places(&drawn.resolved()));
    }
}

/// The autohinter's record names the outline by its points, which are those of the file.
#[test]
fn a_hint_record_fits_the_outline_as_written_and_as_read() {
    let mut font = Font::new("Hinted");
    {
        let mut a = font.glyph_mut("A").unwrap();
        let l = &mut a.layers[0];
        l.shapes = vec![Shape::Path(ring())];
        let stems = HintStems { h: vec![(0.0, 380.0)], ..Default::default() };
        set_autohint(l, &[HintMark { node: NodeRef::new(0, 3), stems: Some(stems), flex: false }]).unwrap();
        assert!(is_current(l));
        let mut ordinary = l.clone();
        let Shape::Path(p) = &mut ordinary.shapes[0] else { panic!() };
        p.nodes[0].set_super_smooth(false);
        assert!(!is_current(&ordinary), "another outline");
    }
    let files = ufo::write(&font).unwrap();
    assert!(String::from_utf8_lossy(&files[GLIF]).contains(crate::pskeys::AUTOHINT));
    let (back, warnings) = ufo::read_reporting(&files).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let l = &back.glyph("A").unwrap().layers[0];
    assert!(is_current(l) && paths(&back)[0].has_super_smooth());
    assert_eq!(l.info.hints, font.glyph("A").unwrap().layers[0].info.hints);
    assert_eq!(ufo::write(&back).unwrap(), files);
}
