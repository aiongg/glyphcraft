use glyphcraft_model::{
    Anchor, Background, Color, ColorStop, Component, Family, Font, Gradient, GradientKind, Image, Node, NodeKind, Orientation, Path, Shape, UserData,
};
use glyphcraft_plist::Dict;

use super::*;
use crate::{Files, ufo};

const GLIF: &str = "glyphs/A_.glif";
const BACKGROUND: &str = "glyphs.public.background/A_.glif";

fn text(files: &Files, path: &str) -> String {
    String::from_utf8(files[path].clone()).unwrap()
}

fn image(path: &str) -> Shape {
    Shape::Image(Box::new(Image { path: Some(path.into()), ..Default::default() }))
}

fn component() -> Component {
    let mut c = Component::new("B", 0.0, 0.0);
    // As a UFO holds a placement: a matrix.
    c.transform = glyphcraft_model::Transform::Matrix([1.0, 0.0, 0.0, 1.0, 10.0, 0.0]);
    c
}

/// Every kind of shape data, with values that differ from each other.
fn font() -> Font {
    let mut font = Font::new("Shape data");
    {
        let mut a = font.glyph_mut("A").unwrap();
        let l = a.layers.get_mut(0).unwrap();

        let mut closed = Path::rect(0.0, 0.0, 100.0, 100.0);
        closed.nodes[1].locked = true;
        closed.nodes[2].orientation = Orientation::Center;
        closed.nodes[3].smooth = true;
        closed.nodes[3].tangent = true;
        closed.info.attrs.gradient = Some(Gradient {
            kind: GradientKind::Linear { start: Default::default(), end: Default::default() },
            stops: vec![ColorStop { offset: 0.25, color: Color::Rgba([1.0, 0.0, 0.0, 1.0]) }],
            extend: Default::default(),
        });
        closed.extra.insert(Family::Native, CONTOUR_NAME, string("bowl"));

        let mut open = Path::new(false, vec![Node::new(0.0, 200.0, NodeKind::Line), Node::new(50.0, 200.0, NodeKind::Line)]);
        open.nodes[0].smooth = true;

        let mut c = component();
        c.info.orientation = Orientation::Right;
        c.info.master_id = Some("other".into());
        c.info.attrs.opacity = Some(0.5);
        let mut data = Dict::new();
        data.insert("k", string("v"));
        c.info.user_data = UserData(data);

        l.shapes = vec![image("back.png"), Shape::Component(c), Shape::Path(closed), image("middle.png"), Shape::Path(open)];

        let mut top = Anchor::new("top", 50.0, 700.0);
        top.info.locked = true;
        let mut bottom = Anchor::new("bottom", 50.0, 0.0);
        bottom.info.orientation = Orientation::Right;
        let mut data = Dict::new();
        data.insert("anchor", string("data"));
        bottom.info.user_data = UserData(data);
        l.anchors = vec![top, bottom];

        let mut behind = component();
        behind.info.alignment = Alignment::Disabled;
        behind.info.anchor = Some("top".into());
        behind.info.locked = true;
        behind.info.smart_values = vec![SmartValue { property: "Width".into(), value: 2.5 }, SmartValue { property: "Height".into(), value: 1.0 }];
        let mut node_locked = Path::rect(0.0, 0.0, 10.0, 10.0);
        node_locked.nodes[0].locked = true;
        l.info.background = Some(Background { shapes: vec![Shape::Component(behind), Shape::Path(node_locked)], ..Default::default() });
    }
    font
}

fn shapes_back(files: &Files) -> (glyphcraft_model::Layer, Vec<String>) {
    let (font, warnings) = ufo::read_reporting(files).unwrap();
    (font.glyph("A").unwrap().layers[0].clone(), warnings)
}

#[test]
fn shape_data_comes_back_and_nothing_is_reported_lost() {
    let font = font();
    let files = ufo::write(&font).unwrap();
    let glif = text(&files, GLIF);
    for key in [NODE, PATH, COMPONENT, ANCHOR, IMAGE_SHAPES] {
        assert!(glif.contains(&format!("<key>{key}</key>")), "{key} in {glif}");
    }
    assert!(glif.contains("<image fileName=\"back.png\""), "other tools see the first image: {glif}");

    let (l, warnings) = shapes_back(&files);
    let was = &font.glyph("A").unwrap().layers[0];
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(l.shapes, was.shapes, "the data, the images' places, and no identifiers left");
    assert_eq!(l.anchors, was.anchors);
    assert_eq!(l.info.image, None);
    let (b, was_b) = (l.info.background.as_ref().unwrap(), was.info.background.as_ref().unwrap());
    assert_eq!(b.shapes, was_b.shapes);
    assert!(l.info.user_data.is_empty(), "{:?}", l.info.user_data);
    assert_eq!(ufo::write(&ufo::read(&files).unwrap()).unwrap(), files, "it comes back unchanged");
    let lost = ufo::shape_losses(&font, false);
    assert!(lost.is_empty(), "{lost:?}");

    let mut two = font.clone();
    two.source.ufo_version = Some(2);
    let lost = ufo::shape_losses(&two, false);
    for k in [1, 2, 3, 4, 5, 6, 10] {
        assert!(lost.iter().any(|x| x.starts_with(ufo::SHAPE_LOSSES[k])), "{k}: {lost:?}");
    }
}

/// `glif` without the `<point>` that has the identifier `id`, or with a new point before it.
fn edit_point(glif: &str, id: &str, remove: bool) -> String {
    let at = glif.find(&format!("identifier=\"{id}\"")).unwrap();
    let (before, after) = glif.split_at(at);
    let start = before.rfind("<point").unwrap();
    let end = at + after.find("/>").unwrap() + 2;
    let new = if remove { "" } else { "<point x=\"1\" y=\"2\" type=\"line\"/>\n      " };
    let keep = glif.get(if remove { end } else { start }..).unwrap();
    format!("{}{new}{keep}", glif.get(..start).unwrap())
}

#[test]
fn data_follows_its_node_and_goes_when_the_node_does() {
    let files = ufo::write(&font()).unwrap();
    // Node 1 of the closed path, the second contour-bearing shape's locked node.
    let id = node_id("A", 0, 1);
    let glif = text(&files, GLIF);

    let mut added = files.clone();
    added.insert(GLIF.into(), edit_point(&glif, &id, false).into_bytes());
    let (l, warnings) = shapes_back(&added);
    assert!(warnings.is_empty(), "{warnings:?}");
    let Shape::Path(p) = &l.shapes[2] else { panic!("{:?}", l.shapes) };
    assert_eq!(p.nodes.len(), 5);
    assert_eq!(p.nodes.iter().map(|n| n.locked).collect::<Vec<_>>(), [false, false, true, false, false]);
    assert_eq!(p.nodes[2].info.identifier.as_deref(), Some(id.as_str()), "an identifier that moved stays");

    let mut removed = files.clone();
    removed.insert(GLIF.into(), edit_point(&glif, &id, true).into_bytes());
    let (l, warnings) = shapes_back(&removed);
    assert!(warnings.len() == 1 && warnings[0].contains("dropped") && warnings[0].contains('A'), "{warnings:?}");
    let Shape::Path(p) = &l.shapes[2] else { panic!("{:?}", l.shapes) };
    assert!(p.nodes.iter().all(|n| !n.locked), "no other node takes the lock");
    assert_eq!(p.nodes[1].orientation, Orientation::Center, "the other nodes keep theirs");
    assert!(l.info.user_data.is_empty(), "the orphaned entry is gone: {:?}", l.info.user_data);
}

/// Copied objects have the identifiers of the ones they were copied from, and a `.glyphs` file may
/// hold any text as one: the file has neither, so the data is under another identifier.
#[test]
fn data_of_objects_whose_identifiers_the_file_cannot_have_stays_with_them() {
    let mut font = Font::new("Copies");
    let locked = |id: &str, node: usize, x: f64| {
        let mut p = Path::rect(x, 0.0, x + 10.0, 10.0);
        p.nodes[node].locked = true;
        p.nodes[node].info.identifier = Some(id.into());
        p.nodes[0].info.identifier = Some(id.into());
        p
    };
    {
        let mut a = font.glyph_mut("A").unwrap();
        let l = a.layers.get_mut(0).unwrap();
        // The first node has the identifier without being locked; the copy has it on both nodes.
        l.shapes = vec![Shape::Path(locked("same", 2, 0.0)), Shape::Path(locked("same", 1, 50.0)), Shape::Path(locked("caf\u{e9}", 3, 100.0))];
        let anchor = |name: &str| {
            let mut a = Anchor::new(name, 0.0, 0.0);
            a.info.identifier = Some("same".into());
            let mut data = Dict::new();
            data.insert("of", string(name));
            a.info.user_data = UserData(data);
            a.info.locked = name == "top";
            a
        };
        l.anchors = vec![anchor("top"), anchor("bottom")];
    }
    let files = ufo::write(&font).unwrap();
    let (l, warnings) = shapes_back(&files);
    assert!(warnings.is_empty(), "{warnings:?}");
    let nodes: Vec<Vec<bool>> =
        l.shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.iter().map(|n| n.locked).collect() } else { vec![] }).collect();
    assert_eq!(nodes, [[false, false, true, false], [false, true, false, false], [false, false, false, true]]);
    let anchors: Vec<_> = l.anchors.iter().map(|a| (a.info.locked, a.info.user_data.get("of").and_then(Value::as_str))).collect();
    assert_eq!(anchors, [(true, Some("top")), (false, Some("bottom"))]);
    let Shape::Path(first) = &l.shapes[0] else { panic!("{:?}", l.shapes) };
    assert_eq!(first.nodes[0].info.identifier.as_deref(), Some("same"), "the first to have it keeps it");
    assert!(first.nodes[2].info.identifier.is_none() && l.anchors.iter().all(|a| a.info.identifier.is_none()), "{:?}", l.anchors);
}

/// A derived identifier that another tool moved with its node is not given to the node now there.
#[test]
fn a_derived_identifier_that_moved_is_not_made_again() {
    let mut font = Font::new("Moved");
    {
        let mut a = font.glyph_mut("A").unwrap();
        let mut p = Path::rect(0.0, 0.0, 10.0, 10.0);
        p.nodes[1].locked = true;
        p.nodes[2].locked = true;
        p.nodes[2].orientation = Orientation::Right;
        // Node 2 was node 1 when its identifier was made.
        p.nodes[2].info.identifier = Some(node_id("A", 0, 1));
        a.layers.get_mut(0).unwrap().shapes = vec![Shape::Path(p)];
    }
    let (l, warnings) = shapes_back(&ufo::write(&font).unwrap());
    assert!(warnings.is_empty(), "{warnings:?}");
    let Shape::Path(p) = &l.shapes[0] else { panic!("{:?}", l.shapes) };
    let data: Vec<_> = p.nodes.iter().map(|n| (n.locked, n.orientation)).collect();
    assert_eq!(data[1..3], [(true, Orientation::Left), (true, Orientation::Right)]);
}

#[test]
fn an_edit_of_another_tool_wins_over_the_images() {
    let files = ufo::write(&font()).unwrap();
    let glif = text(&files, GLIF);
    let mut changed = files.clone();
    changed.insert(GLIF.into(), glif.replace("fileName=\"back.png\"", "fileName=\"new.png\"").into_bytes());
    let (l, warnings) = shapes_back(&changed);
    assert!(warnings.iter().any(|w| w.contains("dropped")), "{warnings:?}");
    assert_eq!(l.info.image.as_ref().and_then(|i| i.path.as_deref()), Some("new.png"));
    let among: Vec<_> = l.shapes.iter().filter_map(|s| if let Shape::Image(i) = s { i.path.as_deref() } else { None }).collect();
    assert_eq!(among, ["middle.png"]);

    // A contour more: the places no longer say where the images were.
    let mut more = files.clone();
    let contour = "<contour>\n      <point x=\"0\" y=\"0\" type=\"line\"/>\n    </contour>\n  </outline>";
    more.insert(GLIF.into(), glif.replace("</outline>", contour).into_bytes());
    let (l, warnings) = shapes_back(&more);
    assert!(warnings.iter().any(|w| w.contains("dropped")), "{warnings:?}");
    assert!(!l.shapes.iter().any(|s| matches!(s, Shape::Image(_))));
    assert_eq!(l.info.image.as_ref().and_then(|i| i.path.as_deref()), Some("back.png"), "the layer image stays");
}

#[test]
fn an_entry_that_does_not_read_stays() {
    let files = ufo::write(&font()).unwrap();
    let bg = text(&files, BACKGROUND);
    let glif = text(&files, GLIF).replace("<string>center</string>", "<string>middle</string>");
    let mut odd = files.clone();
    odd.insert(GLIF.into(), glif.into_bytes());
    let (l, warnings) = shapes_back(&odd);
    assert!(warnings.len() == 1 && warnings[0].contains("could not be read"), "{warnings:?}");
    assert!(l.info.user_data.get(OBJECT_LIBS).is_some());
    assert!(bg.contains(NODE), "{bg}");
}

#[test]
fn a_ufo_without_shape_data_gains_no_identifiers_and_a_deleted_object_no_entry() {
    let mut plain = Font::new("Plain");
    plain.glyph_mut("A").unwrap().layers.get_mut(0).unwrap().shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0))];
    let glif = text(&ufo::write(&plain).unwrap(), GLIF);
    assert!(!glif.contains("identifier") && !glif.contains("com.glyphcraft"), "{glif}");

    let mut font = font();
    {
        let mut a = font.glyph_mut("A").unwrap();
        let l = a.layers.get_mut(0).unwrap();
        l.shapes.retain(|s| !matches!(s, Shape::Component(_) | Shape::Image(_)));
        l.anchors.clear();
    }
    let glif = text(&ufo::write(&font).unwrap(), GLIF);
    assert!(!glif.contains(COMPONENT) && !glif.contains(ANCHOR) && !glif.contains(IMAGE_SHAPES), "{glif}");
}

#[test]
fn images_past_the_limit_are_left_out_and_reported() {
    let mut font = Font::new("Many images");
    {
        let mut a = font.glyph_mut("A").unwrap();
        let l = a.layers.get_mut(0).unwrap();
        l.shapes = vec![image("a.png"); MAX_IMAGES + 2];
        // One more, whose JSON is too long to keep.
        l.info.background = Some(Background { shapes: vec![image("b.png"), image(&"a".repeat(MAX_JSON))], ..Default::default() });
    }
    let lost = |font: &Font| ufo::shape_losses(font, false).into_iter().find(|l| l.starts_with("images among the shapes"));
    assert_eq!(lost(&font).as_deref(), Some("images among the shapes (3)"));

    let back = ufo::read(&ufo::write(&font).unwrap()).unwrap();
    let l = back.glyph("A").unwrap().layers[0].clone();
    let images = |shapes: &[Shape]| shapes.iter().filter(|s| matches!(s, Shape::Image(_))).count();
    assert_eq!((images(&l.shapes), images(&l.info.background.as_ref().unwrap().shapes)), (MAX_IMAGES, 1));
    assert_eq!(lost(&back), None, "nothing more is lost on the next save");
}
