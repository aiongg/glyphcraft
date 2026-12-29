//! How the original of a copy opens: every kind of base glyph and every kind of place.

use glyphcraft_geom::{Affine, Point, Vec2};
use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::attach::{Attachment, CapHint, SegmentHint, fit_layer};
use glyphcraft_model::corner::{CornerAlignment, CornerHint, CornerTarget};
use glyphcraft_model::{Anchor, Component, Font, Hint, Layer, Node, NodeKind, Path, Shape, Transform};

use crate::placed::{At, Opens, attached_copies, copy_at, has_inverse, opens, stands_alone};

const MASTER: &str = "m01";

/// The starter font with a glyph `name`, and a layer that has it as its second shape, placed by `by`.
fn copied(name: &str, unicodes: &[u32], by: [f64; 6]) -> (Font, Layer) {
    let mut font = Font::new("Placed");
    if font.glyph(name).is_none() {
        font.add_glyph(name, unicodes.to_vec(), 200.0).unwrap();
    }
    let mut layer = Layer::new(MASTER, 600.0);
    let mut component = Component::new(name, 0.0, 0.0);
    component.transform = Transform::Matrix(by);
    layer.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)), Shape::Component(component)];
    (font, layer)
}

/// A base glyph: its name, characters, stored category and subcategory, whether it is exported, and how it opens.
type Row = (&'static str, &'static [u32], Option<&'static str>, Option<&'static str>, bool, Opens);

const MOVED: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 120.0, 30.0];

#[test]
fn the_base_glyph_says_whether_its_original_opens_in_place() {
    use Opens::{InLine, InPlace};
    let data = GlyphData::new().unwrap();
    let rows: [Row; 13] = [
        ("acutecomb", &[0x301], None, None, true, InPlace),
        ("accent.old", &[], Some("Mark"), Some("Nonspacing"), true, InPlace),
        ("acute", &[0xB4], Some("Mark"), Some("Spacing"), true, InPlace),
        ("ring.around", &[], Some("Mark"), Some("Enclosing"), true, InPlace),
        ("sign.beside", &[], Some("Mark"), Some("Spacing Combining"), true, InLine),
        ("acutecomb", &[0x301], None, Some("Spacing Combining"), true, InLine),
        ("e", &[0x65], None, None, true, InLine),
        ("e", &[0x65], Some("Mark"), Some("Nonspacing"), true, InPlace),
        ("acutecomb", &[0x301], Some("Letter"), None, true, InLine),
        ("_part.bowl", &[], None, None, false, InPlace),
        ("stem", &[], Some("Letter"), None, false, InPlace),
        ("adieresis", &[0xE4], None, None, false, InLine),
        ("e.alt", &[], None, None, true, InLine),
    ];
    for (name, unicodes, category, sub_category, export, expected) in rows {
        let (mut font, layer) = copied(name, unicodes, MOVED);
        let mut glyph = font.glyph_mut(name).unwrap();
        glyph.export = export;
        glyph.info.category = category.map(str::to_string);
        glyph.info.sub_category = sub_category.map(str::to_string);
        drop(glyph);
        let found = opens(&font, &data, &layer, At::Shape(1));
        assert_eq!(found, expected, "{name}, stored {category:?} {sub_category:?}, exported {export}");
    }
}

#[test]
fn a_mark_opens_in_place_wherever_its_place_can_be_undone() {
    let data = GlyphData::new().unwrap();
    let turned = Affine::rotate(0.5).as_coeffs();
    let rows = [
        (MOVED, Opens::InPlace),
        ([-1.0, 0.0, 0.0, 1.0, 300.0, 0.0], Opens::InPlace),
        (turned, Opens::InPlace),
        ([0.5, 0.0, 0.2, 0.5, 0.0, 0.0], Opens::InPlace),
        ([0.0, 0.0, 0.0, 0.0, 120.0, 30.0], Opens::Alone),
        ([1.0, 0.0, 0.0, 0.0, 0.0, 0.0], Opens::Alone),
        ([f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0], Opens::Alone),
        ([1.0, 0.0, 0.0, 1.0, f64::INFINITY, 0.0], Opens::Alone),
    ];
    for (by, expected) in rows {
        let (font, layer) = copied("acutecomb", &[0x301], by);
        assert_eq!(opens(&font, &data, &layer, At::Shape(1)), expected, "{by:?}");
        assert_eq!(has_inverse(Affine::new(by)), expected == Opens::InPlace, "{by:?}");
    }
    let (font, layer) = copied("e", &[0x65], [0.0; 6]);
    assert_eq!(opens(&font, &data, &layer, At::Shape(1)), Opens::InLine, "a letter goes into the line whatever its place");
}

#[test]
fn a_copy_has_the_place_of_its_component_and_the_anchors_it_hangs_by() {
    let (mut font, mut layer) = copied("acutecomb", &[0x301], MOVED);
    let mut glyph = font.glyph_mut("acutecomb").unwrap();
    glyph.layer_mut(MASTER).unwrap().anchors = vec![Anchor::new("_top", 100.0, 500.0), Anchor::new("top", 100.0, 700.0)];
    drop(glyph);
    let copy = copy_at(&font, &layer, At::Shape(1)).unwrap();
    assert_eq!((copy.glyph.as_str(), copy.by, copy.off), ("acutecomb", Affine::new(MOVED), 0.0));
    assert_eq!(copy.hangs, ["_top"]);
    // A path, what is past the end, an attachment, and a component of a glyph the font lacks.
    layer.shapes.push(Shape::Component(Component::new("missing", 0.0, 0.0)));
    let data = GlyphData::new().unwrap();
    for at in [At::Shape(0), At::Shape(9), At::Hint(0), At::Shape(2)] {
        assert_eq!(copy_at(&font, &layer, at), None, "{at:?}");
        assert_eq!(opens(&font, &data, &layer, at), Opens::InLine, "{at:?}");
    }
}

/// A path of straight lines.
fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

fn curves(closed: bool, nodes: &[(f64, f64, NodeKind)]) -> Shape {
    Shape::Path(Path::new(closed, nodes.iter().map(|&(x, y, kind)| Node::new(x, y, kind)).collect()))
}

fn draw(font: &mut Font, name: &str, shape: Shape, anchors: &[(&str, f64, f64)]) {
    font.add_glyph(name, Vec::new(), 100.0).unwrap();
    let mut glyph = font.glyph_mut(name).unwrap();
    let layer = glyph.layer_mut(MASTER).unwrap();
    layer.shapes = vec![shape];
    layer.anchors = anchors.iter().map(|&(name, x, y)| Anchor::new(name, x, y)).collect();
}

/// A font with the glyphs that the attachments below use.
fn parts() -> Font {
    let mut font = Font::new("Parts");
    let serif = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)];
    draw(&mut font, "_corner.one", lines(false, &serif), &[]);
    draw(&mut font, "_corner.wide", lines(false, &serif), &[]);
    let mut wide = Layer::new(MASTER, 100.0);
    wide.id = "wide".into();
    wide.info.name = Some("Width 150 Height 100".into());
    wide.shapes = vec![lines(false, &[(0.0, 50.0), (-100.0, 50.0), (-100.0, 0.0), (25.0, 0.0)])];
    font.glyph_mut("_corner.wide").unwrap().layers.push(wide);
    // For a corner that turns inwards: it reaches back along the stroke that comes in.
    draw(&mut font, "_corner.inner", lines(false, &[(0.0, -50.0), (20.0, -20.0), (25.0, 0.0)]), &[]);
    let origin = [("origin", 0.0, 0.0)];
    draw(&mut font, "_cap.flag", lines(false, &[(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)]), &origin);
    draw(&mut font, "_cap.wide", lines(false, &[(0.0, 20.0), (0.0, -30.0), (160.0, -30.0), (160.0, 20.0)]), &origin);
    let ends = |x: f64| [("start", 0.0, 0.0), ("end", x, 0.0)];
    draw(&mut font, "_segment.wave", lines(false, &[(0.0, 0.0), (100.0, 30.0), (200.0, 0.0)]), &ends(200.0));
    draw(&mut font, "_brush.bar", lines(true, &[(0.0, -10.0), (100.0, -10.0), (100.0, 10.0), (0.0, 10.0)]), &ends(100.0));
    let arrow = [(0.0, -10.0), (100.0, -10.0), (100.0, -30.0), (140.0, 0.0), (100.0, 30.0), (100.0, 10.0), (0.0, 10.0)];
    draw(&mut font, "_brush.arrow", lines(true, &arrow), &ends(100.0));
    font
}

fn corner(name: &str, node: usize, scale: (f64, f64)) -> Hint {
    CornerHint { scale: Vec2::new(scale.0, scale.1), ..CornerHint::new(name, 0, node) }.to_hint()
}

fn cap(name: &str, node: usize, scale: (f64, f64), alignment: CornerAlignment, fit: bool) -> Hint {
    CapHint { scale: Vec2::new(scale.0, scale.1), alignment, fit, ..CapHint::new(name, 0, node) }.to_hint()
}

fn segment(node: usize) -> Hint {
    Attachment::Segment(SegmentHint::new("_segment.wave", 0, node)).to_hint()
}

fn brush(name: &str, node: usize) -> Hint {
    Attachment::Brush(SegmentHint::new(name, 0, node)).to_hint()
}

/// Every node as drawn, taken through the place, has a node of the fitted layer within a unit of it.
fn assert_drawn_on(font: &Font, layer: &Layer, at: At, what: &str) {
    let copy = copy_at(font, layer, at).unwrap();
    let nodes = |shapes: &[Shape]| -> Vec<Point> {
        shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p.nodes.iter().map(Node::point)) } else { None }).flatten().collect()
    };
    let fitted = nodes(&fit_layer(font, layer).unwrap().unwrap().shapes);
    for drawn in nodes(&font.glyph(&copy.glyph).unwrap().layer(MASTER).unwrap().shapes) {
        let wanted = copy.by * drawn;
        let near = fitted.iter().map(|p| (*p - wanted).hypot()).fold(f64::INFINITY, f64::min);
        assert!(near <= 1.0, "{what}: {drawn:?} goes to {wanted:?}, {near} from the nearest node");
    }
    assert!(attached_copies(font, layer).contains(&(at, copy)), "{what}");
}

/// What it is, the paths, the hints, the hint that is asked about, how it opens.
type Attached = (&'static str, Vec<Shape>, Vec<Hint>, usize, Opens);

/// The nodes of the hosts are in the model's order, those of the hints in the file's: a closed path's start node is its last.
#[test]
fn an_attachment_opens_in_place_where_its_place_alone_puts_it_there() {
    use CornerAlignment::{Both, Left};
    use NodeKind::{Curve as C, Line as L, OffCurve as O};
    use Opens::{Alone, InPlace};
    let stem = || vec![lines(true, &[(100.0, 0.0), (180.0, 0.0), (180.0, 700.0), (100.0, 700.0)])];
    let leaning = || vec![lines(true, &[(38.0, 86.0), (302.0, 86.0), (412.0, 500.0), (148.0, 500.0)])];
    let hardly_leaning = || vec![lines(true, &[(100.0, 0.0), (180.0, 0.0), (184.0, 700.0), (104.0, 700.0)])];
    let turned = || vec![lines(true, &[(-12.0, 83.0), (248.0, -67.0), (498.0, 367.0), (238.0, 517.0)])];
    let wedge = || vec![curves(true, &[(100.0, 400.0, L), (162.0, 279.0, O), (150.0, 200.0, O), (100.0, 100.0, C), (500.0, 400.0, L)])];
    let bulging = || {
        let side = [(100.0, 0.0, C), (180.0, 0.0, L), (180.0, 700.0, L), (100.0, 700.0, L), (80.0, 500.0, O), (80.0, 200.0, O)];
        vec![curves(true, &side)]
    };
    let no_width = || vec![lines(true, &[(100.0, 0.0), (100.0, 0.0), (180.0, 700.0), (100.0, 700.0)])];
    let arch = || vec![curves(false, &[(0.0, 0.0, L), (0.0, 100.0, O), (200.0, 100.0, O), (200.0, 0.0, C)])];
    let level = || vec![curves(false, &[(0.0, 0.0, L), (50.0, 0.0, O), (150.0, 0.0, O), (200.0, 0.0, C)])];
    let line = |x: f64| vec![lines(false, &[(0.0, 0.0), (x, 0.0)])];
    let cross = || {
        let bar = lines(true, &[(0.0, 500.0), (0.0, 400.0), (500.0, 400.0), (500.0, 500.0)]);
        vec![bar, lines(true, &[(200.0, 600.0), (200.0, 0.0), (300.0, 0.0), (300.0, 600.0)])]
    };
    let crossing = |name: &str| {
        let target = CornerTarget::Intersection { shape: 0, node: 1, other_shape: 1, other_node: 0 };
        CornerHint { target, ..CornerHint::new(name, 0, 1) }.to_hint()
    };
    let (one, plain) = ("_corner.one", (1.0, 1.0));
    let rows: Vec<Attached> = vec![
        ("corner, upright", stem(), vec![corner(one, 3, plain)], 0, InPlace),
        ("corner, turned", turned(), vec![corner(one, 3, plain)], 0, InPlace),
        ("corner, mirrored", stem(), vec![corner(one, 3, (-1.0, 1.0))], 0, InPlace),
        ("corner, scaled", stem(), vec![corner(one, 3, (1.2, 1.5))], 0, InPlace),
        ("corner, scaled to nothing", stem(), vec![corner(one, 3, (0.0, 1.0))], 0, Alone),
        ("corner, stem leans by less than a unit", hardly_leaning(), vec![corner(one, 3, plain)], 0, InPlace),
        ("corner, stem leans", leaning(), vec![corner(one, 3, plain)], 0, Alone),
        ("corner, curved host", wedge(), vec![corner(one, 2, plain)], 0, Alone),
        ("corner with sizes, at its own", stem(), vec![corner("_corner.wide", 3, plain)], 0, InPlace),
        ("corner with sizes, at another", stem(), vec![corner("_corner.wide", 3, (1.5, 1.0))], 0, Alone),
        ("corner, on a crossing", cross(), vec![crossing("_corner.inner")], 0, InPlace),
        ("corner, on a crossing where it is mirrored to fit", cross(), vec![crossing(one)], 0, InPlace),
        ("corner, beside a cap", stem(), vec![cap("_cap.wide", 1, plain, Both, true), corner(one, 3, plain)], 1, InPlace),
        ("corner, beside a cap that pulls the stem", stem(), vec![cap("_cap.wide", 1, plain, Both, false), corner(one, 3, plain)], 1, Alone),
        ("corner, on no node", stem(), vec![CornerHint::new(one, 7, 0).to_hint()], 0, Alone),
        ("corner that names no node", stem(), vec![CornerHint::new(one, 0, usize::MAX).to_hint()], 0, Alone),
        ("cap, upright", stem(), vec![cap("_cap.flag", 3, plain, Both, false)], 0, InPlace),
        ("cap, turned", stem(), vec![cap("_cap.flag", 1, plain, Both, false)], 0, InPlace),
        ("cap, mirrored", stem(), vec![cap("_cap.flag", 3, (-1.0, 1.0), Both, false)], 0, InPlace),
        ("cap, scaled", stem(), vec![cap("_cap.flag", 3, (0.5, 2.0), Both, false)], 0, InPlace),
        ("cap, sized to the stem", stem(), vec![cap("_cap.flag", 1, plain, Both, true)], 0, InPlace),
        ("cap, scaled to nothing", stem(), vec![cap("_cap.flag", 3, (0.0, 1.0), Both, false)], 0, Alone),
        ("cap, stem leans", leaning(), vec![cap("_cap.flag", 1, plain, Left, false)], 0, InPlace),
        ("cap, curved host", bulging(), vec![cap("_cap.flag", 5, plain, Left, false)], 0, InPlace),
        ("cap, beside a corner", stem(), vec![corner(one, 3, plain), cap("_cap.wide", 1, plain, Both, false)], 1, InPlace),
        ("cap, on a stem without width", no_width(), vec![cap("_cap.flag", 3, plain, Both, false)], 0, Alone),
        ("segment, upright and stretched", stem(), vec![segment(0)], 0, InPlace),
        ("segment, turned", stem(), vec![segment(1)], 0, InPlace),
        ("segment, stem leans", leaning(), vec![segment(1)], 0, InPlace),
        ("segment, curved host", arch(), vec![segment(3)], 0, Alone),
        ("segment, straight host with handles", level(), vec![segment(3)], 0, InPlace),
        ("segment, beside a cap", stem(), vec![cap("_cap.wide", 1, plain, Both, false), segment(3)], 1, InPlace),
        ("segment, host without length", line(0.0), vec![segment(1)], 0, Alone),
        ("brush, stretched", line(400.0), vec![brush("_brush.bar", 1)], 0, InPlace),
        ("brush, turned", leaning(), vec![brush("_brush.bar", 1)], 0, InPlace),
        ("brush, curved host", arch(), vec![brush("_brush.bar", 3)], 0, Alone),
        ("brush with a head, at its own length", line(100.0), vec![brush("_brush.arrow", 1)], 0, InPlace),
        // The head keeps its length where the rest is stretched.
        ("brush with a head, stretched", line(400.0), vec![brush("_brush.arrow", 1)], 0, Alone),
        ("an attachment whose glyph is gone", stem(), vec![corner("_corner.none", 3, plain)], 0, Opens::InLine),
    ];
    let (font, data) = (parts(), GlyphData::new().unwrap());
    for (what, shapes, hints, at, expected) in rows {
        let mut layer = Layer::new(MASTER, 600.0);
        layer.shapes = shapes;
        layer.info.hints = hints;
        let at = At::Hint(at);
        assert_eq!(opens(&font, &data, &layer, at), expected, "{what}: {:?}", copy_at(&font, &layer, at));
        if expected == InPlace {
            assert_drawn_on(&font, &layer, at, what);
        }
    }
}

/// A cap moves the end of the side beside it, so a segment on that side starts at the cap. A corner on the segment's end cuts the
/// segment, which keeps its place.
#[test]
fn the_place_of_an_attachment_counts_what_is_fitted_before_it() {
    let (font, data) = (parts(), GlyphData::new().unwrap());
    let mut layer = Layer::new(MASTER, 600.0);
    layer.shapes = vec![lines(true, &[(100.0, 0.0), (180.0, 0.0), (180.0, 700.0), (100.0, 700.0)])];
    let near = |by: Affine, drawn: (f64, f64), wanted: (f64, f64)| (by * Point::from(drawn) - Point::from(wanted)).hypot() < 1e-6;
    layer.info.hints = vec![cap("_cap.wide", 1, (1.0, 1.0), CornerAlignment::Both, false), segment(3)];
    let by = copy_at(&font, &layer, At::Hint(1)).unwrap().by;
    assert!(near(by, (0.0, 0.0), (20.0, 680.0)) && near(by, (200.0, 0.0), (100.0, 0.0)), "{by:?}");
    layer.info.hints = vec![segment(3), corner("_corner.one", 3, (1.0, 1.0))];
    let by = copy_at(&font, &layer, At::Hint(0)).unwrap().by;
    assert!(near(by, (0.0, 0.0), (100.0, 700.0)) && near(by, (200.0, 0.0), (100.0, 0.0)), "{by:?}");
    assert_eq!(opens(&font, &data, &layer, At::Hint(0)), Opens::InPlace);
    assert_eq!(opens(&font, &data, &layer, At::Hint(1)), Opens::Alone, "the segment leans where the corner stands");
}

#[test]
fn an_attachment_hangs_by_the_anchors_of_its_kind() {
    let mut font = parts();
    let kinds = [
        (corner("_corner.one", 3, (1.0, 1.0)), vec!["origin", "left", "right"]),
        (cap("_cap.flag", 3, (1.0, 1.0), CornerAlignment::Both, false), vec!["origin", "node1", "node2"]),
        (segment(3), vec!["start", "end"]),
        (brush("_brush.bar", 3), vec!["start", "end"]),
    ];
    let mut layer = Layer::new(MASTER, 600.0);
    layer.shapes = vec![lines(true, &[(100.0, 0.0), (400.0, 0.0), (500.0, 500.0), (200.0, 500.0)])];
    for (hint, expected) in kinds {
        layer.info.hints = vec![hint];
        let name = copy_at(&font, &layer, At::Hint(0)).unwrap().glyph;
        let first = ["origin", "left", "node1", "start", "top"].map(|name| Anchor::new(name, 0.0, 0.0));
        let second = ["right", "node2", "end"].map(|name| Anchor::new(name, 25.0, 0.0));
        let mut glyph = font.glyph_mut(&name).unwrap();
        glyph.layer_mut(MASTER).unwrap().anchors = first.into_iter().chain(second).collect();
        drop(glyph);
        assert_eq!(copy_at(&font, &layer, At::Hint(0)).unwrap().hangs, expected, "{name}");
    }
    // The corner stands with its `origin` on the node, and slides along its baseline until `left` is on the stem.
    let mut glyph = font.glyph_mut("_corner.one").unwrap();
    glyph.layer_mut(MASTER).unwrap().anchors = vec![Anchor::new("origin", 10.0, 0.0), Anchor::new("left", 10.0, 100.0)];
    drop(glyph);
    layer.info.hints = vec![corner("_corner.one", 3, (1.0, 1.0))];
    let by = copy_at(&font, &layer, At::Hint(0)).unwrap().by;
    assert!((by * Point::new(10.0, 0.0) - Point::new(120.0, 0.0)).hypot() < 1e-6, "{by:?}");
}

/// The point of the letter comes from the hint: also where the fitting has none, and none where the hint names no node.
#[test]
fn what_shows_alone_stands_on_the_node_its_hint_names() {
    use NodeKind::{Curve as C, Line as L, OffCurve as O};
    let stem = || vec![lines(true, &[(100.0, 0.0), (180.0, 0.0), (180.0, 700.0), (100.0, 700.0)])];
    let leaning = || vec![lines(true, &[(38.0, 86.0), (302.0, 86.0), (412.0, 500.0), (148.0, 500.0)])];
    let arch = || vec![curves(false, &[(10.0, 20.0, L), (10.0, 100.0, O), (200.0, 100.0, O), (200.0, 0.0, C)])];
    let bar = || lines(true, &[(0.0, 500.0), (0.0, 400.0), (500.0, 400.0), (500.0, 500.0)]);
    let cross = || vec![bar(), lines(true, &[(200.0, 600.0), (200.0, 0.0), (300.0, 0.0), (300.0, 600.0)])];
    let apart = || vec![bar(), lines(true, &[(900.0, 600.0), (900.0, 0.0), (950.0, 0.0), (950.0, 600.0)])];
    let crossing = || {
        let target = CornerTarget::Intersection { shape: 0, node: 1, other_shape: 1, other_node: 0 };
        CornerHint { target, ..CornerHint::new("_corner.one", 0, 1) }.to_hint()
    };
    let (one, plain) = ("_corner.one", (1.0, 1.0));
    type Row = (&'static str, Vec<Shape>, Hint, Option<(f64, f64)>);
    let rows: Vec<Row> = vec![
        ("corner on a leaning stem", leaning(), corner(one, 0, plain), Some((302.0, 86.0))),
        ("corner on the start node", leaning(), corner(one, 3, plain), Some((38.0, 86.0))),
        ("corner scaled to nothing", stem(), corner(one, 1, (0.0, 1.0)), Some((180.0, 700.0))),
        ("corner on a crossing", cross(), crossing(), Some((200.0, 400.0))),
        ("corner on paths that cross no more", apart(), crossing(), Some((500.0, 400.0))),
        ("cap", stem(), cap("_cap.flag", 1, plain, CornerAlignment::Both, false), Some((180.0, 700.0))),
        ("segment on a curve", arch(), segment(3), Some((10.0, 20.0))),
        ("segment where none ends", arch(), segment(0), Some((10.0, 20.0))),
        ("brush", stem(), brush("_brush.bar", 0), Some((100.0, 0.0))),
        ("no such path", stem(), CornerHint::new(one, 7, 0).to_hint(), None),
        ("no such node", stem(), corner(one, 4, plain), None),
        ("a node beyond all numbers", stem(), corner(one, usize::MAX, plain), None),
        ("no such glyph", stem(), corner("_corner.none", 3, plain), None),
    ];
    let font = parts();
    for (what, shapes, hint, expected) in rows {
        let mut layer = Layer::new(MASTER, 600.0);
        (layer.shapes, layer.info.hints) = (shapes, vec![hint]);
        let found = stands_alone(&font, &layer, At::Hint(0)).map(|copy| copy.node);
        assert!(found.map(|at| (at.x.round(), at.y.round())) == expected, "{what}: {found:?}");
    }
    for (by, expected) in [([0.0, 0.0, 0.0, 0.0, 120.0, 30.0], Some(Point::new(120.0, 30.0))), ([f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0], None)] {
        let (font, layer) = copied("acutecomb", &[0x301], by);
        assert_eq!(stands_alone(&font, &layer, At::Shape(1)).map(|copy| copy.node), expected, "{by:?}");
    }
}

#[test]
fn what_shows_alone_is_only_moved_by_the_anchor_it_is_attached_by() {
    let mut font = parts();
    let mut layer = Layer::new(MASTER, 600.0);
    layer.shapes = vec![lines(true, &[(100.0, 0.0), (400.0, 0.0), (500.0, 500.0), (200.0, 500.0)])];
    let host = Affine::translate((30.0, 40.0)) * Affine::rotate(0.3) * Affine::scale_non_uniform(-0.5, 2.0);
    let kinds = [
        (corner("_corner.one", 3, (0.0, 1.0)), vec!["origin", "left"], "origin"),
        (cap("_cap.flag", 3, (1.0, 1.0), CornerAlignment::Both, false), vec!["origin", "node1", "node2"], "node1"),
        (cap("_cap.wide", 3, (1.0, 1.0), CornerAlignment::Both, false), vec!["node1", "origin"], "origin"),
        (segment(0), vec!["end", "start"], "start"),
        (brush("_brush.bar", 0), vec!["start", "end"], "start"),
    ];
    for (hint, names, by) in kinds {
        layer.info.hints = vec![hint];
        let glyph = stands_alone(&font, &layer, At::Hint(0)).unwrap().glyph;
        let anchors: Vec<Anchor> = names.iter().enumerate().map(|(nth, name)| Anchor::new(*name, 7.0 + 20.0 * nth as f64, 3.0)).collect();
        let at = anchors.iter().find(|anchor| anchor.name == by).map(|anchor| Point::new(anchor.x, anchor.y)).unwrap();
        font.glyph_mut(&glyph).unwrap().layer_mut(MASTER).unwrap().anchors = anchors;
        let copy = stands_alone(&font, &layer, At::Hint(0)).unwrap();
        assert_eq!((copy.origin, copy.node), (at, Point::new(100.0, 0.0)), "{glyph}");
        assert_eq!(copy.hangs, names, "{glyph}");
        let placed = copy.by(host);
        assert_eq!(placed.as_coeffs()[..4], [1.0, 0.0, 0.0, 1.0], "{glyph}: neither turned nor scaled");
        assert!((placed * at - host * Point::new(100.0, 0.0)).hypot() < 1e-9, "{glyph}");
    }
}
