#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{CubicBez, ParamCurve as _};

use super::*;
use crate::{Background, Component, Family, GlyphTable, NodeKind, plist};

fn line(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Line)
}

/// A square `A`, a triangle `B` and a component `K` before a square `C` in the background, all of `size`.
fn drawing(id: &str, size: f64) -> Layer {
    let mut layer = Layer::new(id, 500.0);
    let square = Path::rect(0.0, 0.0, size, size);
    let triangle = Path::new(true, vec![line(2.0 * size, 0.0), line(3.0 * size, 0.0), line(2.5 * size, size)]);
    layer.shapes = vec![Shape::Path(square), Shape::Path(triangle), Shape::Component(Component::new("dot", size, 0.0))];
    let behind = Path::rect(size + 1.0, size + 1.0, size + 9.0, size + 9.0);
    layer.info.background = Some(Background { shapes: vec![Shape::Path(behind)], ..Background::default() });
    layer
}

/// A font that has no other glyph than this one.
fn font_of(glyph: Glyph) -> Font {
    Font { glyphs: GlyphTable::from_glyphs(vec![Arc::new(glyph)]), ..Font::new("Ids") }
}

/// A letter with two layers, whose ids are in different orders.
fn opened() -> (Font, Ids) {
    let mut second = drawing("m2", 70.0);
    second.shapes.swap(0, 1);
    let mut glyph = Glyph::new("Q");
    glyph.layers = vec![drawing("m1", 100.0), second];
    let mut font = font_of(glyph);
    let mut ids = Ids::of_opened(&mut font, false);
    let before = font.clone();
    font.glyphs.get_mut("Q").unwrap().layers[1].shapes.swap(0, 1);
    ids.number(&mut font, &before, &[]);
    (font, ids)
}

fn layer(font: &Font, nth: usize) -> &Layer {
    &font.glyphs.get("Q").unwrap().layers[nth]
}

fn path(layer: &mut Layer, nth: usize) -> &mut Path {
    match &mut layer.shapes[nth] {
        Shape::Path(path) => path,
        other => panic!("{other:?} is no path"),
    }
}

/// The shapes of `now` by the letters of those of `was` they are, with the numbers of their nodes there; `*` for new ones.
fn told(now: &Layer, was: &Layer) -> String {
    let mut shapes = HashMap::new();
    let mut nodes = HashMap::new();
    let there = sides(was);
    for (shape, letter) in there[0].shapes.iter().chain(there[1].shapes).zip(["A", "B", "K", "C"]) {
        shapes.insert(shape.id(), letter);
        if let Shape::Path(path) = shape {
            nodes.extend(path.nodes.iter().enumerate().map(|(i, node)| (node.id, format!("{letter}{i}"))));
        }
    }
    let one = |shape: &Shape| {
        let letter = shapes.get(&shape.id()).copied().unwrap_or("*");
        let Shape::Path(path) = shape else { return letter.to_string() };
        let list: Vec<&str> = path.nodes.iter().map(|node| nodes.get(&node.id).map_or("*", String::as_str)).collect();
        format!("{letter}({})", list.join(" "))
    };
    let side = |side: &Side<'_>| side.shapes.iter().map(one).collect::<Vec<_>>().join(" ");
    let [front, back, ..] = sides(now);
    format!("{} / {}", side(&front), side(&back))
}

const AS_IT_WAS: &str = "A(A0 A1 A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)";

#[test]
fn a_shape_and_a_node_keep_their_ids_wherever_an_edit_puts_them() {
    type Edit = fn(&mut Layer);
    let cases: [(&str, Edit, &str); 25] = [
        ("moved", |l| path(l, 0).nodes.iter_mut().for_each(|n| n.x += 5.0), AS_IT_WAS),
        ("a node inserted", |l| path(l, 0).nodes.insert(1, line(50.0, 0.0)), "A(A0 * A1 A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)"),
        (
            "a node made of its neighbour",
            |l| {
                let node = Node { x: 50.0, ..path(l, 0).nodes[0].clone() };
                path(l, 0).nodes.insert(0, node);
            },
            "A(* A0 A1 A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        ("a node removed", |l| drop(path(l, 0).nodes.remove(1)), "A(A0 A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)"),
        ("reversed", |l| path(l, 0).reverse(), "A(A0 A3 A2 A1) B(B0 B1 B2) K / C(C0 C1 C2 C3)"),
        ("a new start", |l| path(l, 0).nodes.rotate_left(1), "A(A1 A2 A3 A0) B(B0 B1 B2) K / C(C0 C1 C2 C3)"),
        ("reordered", |l| l.shapes.rotate_left(1), "B(B0 B1 B2) K A(A0 A1 A2 A3) / C(C0 C1 C2 C3)"),
        ("a path removed", |l| drop(l.shapes.remove(0)), "B(B0 B1 B2) K / C(C0 C1 C2 C3)"),
        (
            "duplicated",
            |l| {
                let copy = l.shapes[0].clone();
                l.shapes.push(copy);
            },
            "A(A0 A1 A2 A3) B(B0 B1 B2) K *(* * * *) / C(C0 C1 C2 C3)",
        ),
        (
            "a moved copy below its original",
            |l| {
                let copy = l.shapes[0].clone();
                l.shapes.insert(0, copy);
                path(l, 0).nodes.iter_mut().for_each(|n| n.x += 5.0);
            },
            "*(* * * *) A(A0 A1 A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        (
            "joined",
            |l| {
                let mut nodes = std::mem::take(&mut path(l, 1).nodes);
                path(l, 0).nodes.append(&mut nodes);
                l.shapes.remove(1);
            },
            "A(A0 A1 A2 A3 B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        (
            "split, with a node of the cut in both halves",
            |l| {
                let mut half = path(l, 0).clone();
                half.nodes.drain(..2);
                path(l, 0).nodes.truncate(3);
                l.shapes.push(Shape::Path(half));
            },
            "A(A0 A1 A2) B(B0 B1 B2) K *(* A3) / C(C0 C1 C2 C3)",
        ),
        (
            "drawn anew from another node on",
            |l| {
                let mut nodes: Vec<Node> = path(l, 0).nodes.iter().map(|n| line(n.x, n.y)).collect();
                nodes.rotate_left(1);
                l.shapes[0] = Shape::Path(Path::new(true, nodes));
            },
            "A(A1 A2 A3 A0) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        (
            "drawn anew and moved",
            |l| {
                let nodes = path(l, 0).nodes.iter().map(|n| line(n.x + 7.0, n.y)).collect();
                l.shapes[0] = Shape::Path(Path::new(true, nodes));
            },
            AS_IT_WAS,
        ),
        (
            "drawn anew and moved by its own width",
            |l| {
                let width = path(l, 0).nodes[1].x;
                let nodes = path(l, 0).nodes.iter().map(|n| line(n.x + width, n.y)).collect();
                l.shapes[0] = Shape::Path(Path::new(true, nodes));
            },
            AS_IT_WAS,
        ),
        (
            "drawn anew and twice as wide",
            |l| {
                let nodes = path(l, 0).nodes.iter().map(|n| line(2.0 * n.x, n.y)).collect();
                l.shapes[0] = Shape::Path(Path::new(true, nodes));
            },
            AS_IT_WAS,
        ),
        (
            "nodes made anew, one of them gone and another one there",
            |l| {
                let mut nodes: Vec<Node> = path(l, 0).nodes.iter().map(|n| line(n.x, n.y)).collect();
                nodes.remove(1);
                nodes.push(line(-5.0, 5.0));
                path(l, 0).nodes = nodes;
            },
            "A(A0 A2 A3 *) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        (
            "one node gone and another one at its index",
            |l| {
                path(l, 0).nodes.pop();
                path(l, 0).nodes.push(line(-5.0, 5.0));
            },
            "A(A0 A1 A2 *) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        (
            "nodes made anew in a path that stays, one more than before",
            |l| {
                let mut nodes: Vec<Node> = path(l, 0).nodes.iter().map(|n| line(n.x, n.y)).collect();
                nodes.insert(2, line(33.0, 44.0));
                path(l, 0).nodes = nodes;
            },
            "A(A0 A1 * A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        (
            "one removed, the others drawn anew in their places",
            |l| {
                let nodes = path(l, 1).nodes.iter().map(|n| line(n.x, n.y)).collect();
                l.shapes[1] = Shape::Path(Path::new(true, nodes));
                l.shapes.remove(0);
            },
            "B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        ("a component that stands elsewhere", |l| l.shapes[2] = Shape::Component(Component::new("dot", 1.0, 2.0)), AS_IT_WAS),
        (
            "swapped with the background",
            |l| {
                let back = l.info.background.as_mut().unwrap();
                std::mem::swap(&mut l.shapes, &mut back.shapes);
            },
            "C(C0 C1 C2 C3) / A(A0 A1 A2 A3) B(B0 B1 B2) K",
        ),
        ("the background copied to the front", |l| l.shapes = l.info.background.as_ref().unwrap().shapes.clone(), "*(* * * *) / C(C0 C1 C2 C3)"),
        (
            "the front copied to the background and changed",
            |l| {
                l.info.background.as_mut().unwrap().shapes = l.shapes.clone();
                path(l, 0).nodes.iter_mut().for_each(|n| n.x += 5.0);
            },
            "A(A0 A1 A2 A3) B(B0 B1 B2) K / *(* * * *) *(* * *) *",
        ),
        (
            "a node that went off the curve",
            |l| {
                path(l, 0).nodes[1].set_kind(NodeKind::OffCurve);
                path(l, 0).nodes[2].set_kind(NodeKind::QCurve);
            },
            "A(A0 * A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
    ];
    let (before, opened) = opened();
    assert_ne!(layer(&before, 0).shapes[0].id(), layer(&before, 1).shapes[0].id());
    for (name, edit, expected) in cases {
        let (mut font, mut ids) = (before.clone(), opened);
        font.glyphs.get_mut("Q").unwrap().layers.iter_mut().for_each(edit);
        let bare = font.clone();
        ids.number(&mut font, &before, &[]);
        assert_eq!(font.glyphs, bare.glyphs, "{name}: nothing else changes");
        for nth in [0, 1] {
            assert_eq!(told(layer(&font, nth), layer(&before, nth)), expected, "{name}, layer {nth}");
            assert!(is_numbered(layer(&font, nth), Some(ids.document)), "{name}: {:?}", layer(&font, nth));
        }
    }
}

#[test]
fn what_comes_from_elsewhere_takes_no_id_of_something_else() {
    let (before, opened) = opened();
    let other = self::opened().0;
    type Edit = fn(&mut Layer, &Font);
    let cases: [(&str, Edit, &str); 5] = [
        // Drawn alike, so the nodes stay what they are.
        ("the drawing of the other master", |l, f| l.shapes = layer(f, 1).shapes.clone(), AS_IT_WAS),
        ("a path of the other master", |l, f| l.shapes.push(layer(f, 1).shapes[1].clone()), "A(A0 A1 A2 A3) B(B0 B1 B2) K *(* * *) / C(C0 C1 C2 C3)"),
        (
            "a node of the other master",
            |l, f| {
                let Shape::Path(there) = &layer(f, 1).shapes[1] else { panic!("no path") };
                path(l, 0).nodes.push(there.nodes[0].clone().anew());
            },
            "A(A0 A1 A2 A3 *) B(B0 B1 B2) K / C(C0 C1 C2 C3)",
        ),
        (
            "the paths of the other master, but one, among those there",
            |l, f| {
                l.shapes.remove(1);
                l.shapes.insert(0, layer(f, 1).shapes[0].clone());
            },
            "*(* * * *) A(A0 A1 A2 A3) K / C(C0 C1 C2 C3)",
        ),
        ("a hint for each", |l, _| l.info.hints.push(Hint::new(Family::Glyphs, plist::Value::String("stem".into()))), AS_IT_WAS),
    ];
    for (document, from) in [("the same", &before), ("another", &other)] {
        for (name, edit, expected) in cases {
            let (mut font, mut ids) = (before.clone(), opened);
            edit(&mut font.glyphs.get_mut("Q").unwrap().layers[0], from);
            ids.number(&mut font, &before, &[]);
            assert_eq!(told(layer(&font, 0), layer(&before, 0)), expected, "{name} of {document} document");
            assert!(is_numbered(layer(&font, 0), Some(ids.document)), "{name} of {document} document");
        }
    }
}

#[test]
fn a_renamed_glyph_keeps_its_ids_and_a_copy_of_it_gets_others() {
    let (before, mut ids) = opened();
    let mut font = before.clone();
    let copy = Glyph { name: "Q.alt".into(), ..Glyph::clone(font.glyphs.get("Q").unwrap()) };
    font.glyphs.push(copy);
    font.glyphs.get_mut("Q").unwrap().name = "O".into();
    ids.number(&mut font, &before, &[Renamed { from: "Q".into(), to: "O".into() }]);
    let was = &before.glyphs.get("Q").unwrap().layers[0];
    assert_eq!(told(&font.glyphs.get("O").unwrap().layers[0], was), AS_IT_WAS);
    let copy = &font.glyphs.get("Q.alt").unwrap().layers[0];
    assert_eq!(told(copy, was), "*(* * * *) *(* * *) * / *(* * * *)");
    assert!(is_numbered(copy, Some(ids.document)));
}

#[test]
fn glyphs_that_swap_their_names_keep_their_ids() {
    let (font, mut ids) = opened();
    let mut before = font.clone();
    before.glyphs.push(Glyph { name: "O".into(), ..Glyph::clone(font.glyphs.get("Q").unwrap()) });
    ids.number(&mut before, &font, &[]);
    let mut next = before.clone();
    // By way of a third name: the table finds a glyph by its name only while no other one has it.
    for (place, name) in [(0, "between"), (1, "Q"), (0, "O")] {
        next.glyphs.get_mut_at(place).unwrap().name = name.into();
    }
    for name in ["O", "Q"] {
        path(&mut next.glyphs.get_mut(name).unwrap().layers[0], 0).nodes.remove(0);
    }
    let rename = |from: &str, to: &str| Renamed { from: from.into(), to: to.into() };
    ids.number(&mut next, &before, &[rename("Q", "O"), rename("O", "Q")]);
    for (from, to) in [("Q", "O"), ("O", "Q")] {
        let (now, was) = (&next.glyphs.get(to).unwrap().layers[0], &before.glyphs.get(from).unwrap().layers[0]);
        assert_eq!(told(now, was), "A(A1 A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)", "{from} to {to}");
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "has the id of a node that is still in another path")]
fn a_node_of_another_path_that_keeps_its_id_is_reported() {
    let (before, mut ids) = opened();
    let mut font = before.clone();
    font.glyphs.get_mut("Q").unwrap().layers.iter_mut().for_each(|l| {
        let node = path(l, 1).nodes[0].clone();
        path(l, 0).nodes.push(node);
    });
    ids.number(&mut font, &before, &[]);
}

#[test]
fn hints_guides_and_notes_are_told_by_their_ids_alone() {
    let hint = |text: &str| Hint::new(Family::Glyphs, plist::Value::String(text.into()));
    let (font, mut ids) = opened();
    let mut before = font.clone();
    before.glyphs.get_mut("Q").unwrap().layers[0].info.hints = vec![hint("a"), hint("b")];
    ids.number(&mut before, &font, &[]);
    let there: Vec<ShapeId> = layer(&before, 0).info.hints.iter().map(|hint| hint.id).collect();
    // Changed, put in another order, copied, and written anew with the very same text.
    let mut next = before.clone();
    let (mut a, b) = (layer(&next, 0).info.hints[0].clone(), layer(&next, 0).info.hints[1].clone());
    a.value = plist::Value::String("c".into());
    next.glyphs.get_mut("Q").unwrap().layers[0].info.hints = vec![b.clone(), a, b, hint("a")];
    ids.number(&mut next, &before, &[]);
    let now: Vec<ShapeId> = layer(&next, 0).info.hints.iter().map(|hint| hint.id).collect();
    assert_eq!(now[..2], [there[1], there[0]]);
    assert!(now[2..].iter().all(|id| !id.is_none() && !there.contains(id)) && now[2] != now[3], "{now:?}");
}

#[test]
fn an_id_that_was_given_is_not_given_again_after_undo() {
    let (before, mut ids) = opened();
    let mut given = Vec::new();
    for _ in 0..3 {
        // One is added, and undo takes it back.
        let mut next = before.clone();
        next.glyphs.get_mut("Q").unwrap().layers.iter_mut().for_each(|l| {
            l.shapes.push(Shape::Path(Path::rect(1.0, 2.0, 3.0, 4.0)));
        });
        ids.number(&mut next, &before, &[]);
        let Shape::Path(path) = &layer(&next, 0).shapes[3] else { panic!("no path") };
        assert!(!given.contains(&(path.id, path.nodes[0].id)));
        given.push((path.id, path.nodes[0].id));
        assert!(told(layer(&next, 0), layer(&before, 0)).ends_with("K *(* * * *) / C(C0 C1 C2 C3)"));
    }
}

#[test]
fn once_the_numbers_are_used_up_a_node_gets_one_that_is_free_in_its_layer() {
    let (before, mut ids) = opened();
    ids.node = NodeId::LAST - 1;
    let mut font = before.clone();
    font.glyphs.get_mut("Q").unwrap().layers.iter_mut().for_each(|l| {
        path(l, 0).nodes.remove(0);
        path(l, 1).nodes.extend([line(1.0, 1.0), line(2.0, 1.0), line(3.0, 1.0)]);
    });
    ids.number(&mut font, &before, &[]);
    for nth in [0, 1] {
        // The number of the node that went is not given to another one in the same edit.
        let expected = "A(A1 A2 A3) B(B0 B1 B2 * * *) K / C(C0 C1 C2 C3)";
        assert_eq!(told(layer(&font, nth), layer(&before, nth)), expected);
        assert!(is_numbered(layer(&font, nth), Some(ids.document)));
    }
    assert_eq!(ids.node, NodeId::LAST);
}

#[test]
fn a_font_read_again_becomes_a_state_of_the_document() {
    let (known, mut ids) = opened();
    let mut read = known.clone();
    {
        let mut glyph = read.glyphs.get_mut("Q").unwrap();
        glyph.layers.iter_mut().for_each(Layer::forget_ids);
    }
    let mut changed = read.clone();
    path(&mut changed.glyphs.get_mut("Q").unwrap().layers[0], 0).nodes.remove(1);
    ids.number_state(&mut read, &known);
    assert!(Arc::ptr_eq(read.glyphs.get("Q").unwrap(), known.glyphs.get("Q").unwrap()), "an equal glyph is the one there");
    ids.number_state(&mut changed, &known);
    assert_eq!(told(layer(&changed, 0), layer(&known, 0)), "A(A0 A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)");
    assert_eq!(told(layer(&changed, 1), layer(&known, 1)), AS_IT_WAS);
}

#[test]
fn a_document_alone_in_its_session_shares_the_glyphs_of_another_one() {
    let (known, _) = opened();
    let shared = |font: &Font| Arc::ptr_eq(font.glyphs.get("Q").unwrap(), known.glyphs.get("Q").unwrap());
    let (mut alone, mut beside) = (known.clone(), known.clone());
    let ids = Ids::of_opened(&mut alone, true);
    assert!(shared(&alone));
    assert_eq!(ids.node, known.glyphs.get("Q").unwrap().layers.iter().map(highest_node).max().unwrap(), "new nodes get higher numbers");
    Ids::of_opened(&mut beside, false);
    assert!(!shared(&beside));
    assert_ne!(layer(&beside, 0).shapes[0].id(), layer(&known, 0).shapes[0].id());
}

#[test]
fn after_hundreds_of_edits_and_undos_every_id_is_there_once_and_none_is_given_again() {
    let (mut font, mut ids) = opened();
    let ids_of = |font: &Font, nth: usize| {
        let both = sides(layer(font, nth));
        let shapes: HashSet<ShapeId> = both.iter().flat_map(|side| side.shapes).map(Shape::id).collect();
        let nodes: HashSet<NodeId> = paths(&both).flat_map(|path| &path.nodes).map(|node| node.id).collect();
        (shapes, nodes)
    };
    let mut undo: Vec<Font> = Vec::new();
    let mut given = [ids_of(&font, 0), ids_of(&font, 1)];
    let mut dice = 7_u32;
    let mut roll = |sides: usize| {
        dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (dice >> 16) as usize % sides.max(1)
    };
    for step in 0..400 {
        if roll(5) == 0
            && let Some(last) = undo.pop()
        {
            font = last;
            continue;
        }
        let before = font.clone();
        {
            let mut glyph = font.glyphs.get_mut("Q").unwrap();
            let there = glyph.layers[1].clone();
            let l = &mut glyph.layers[roll(2)];
            let (what, which, count) = (roll(10), roll(l.shapes.len()), l.shapes.len());
            match (what, l.shapes.get_mut(which)) {
                (0, Some(Shape::Path(p))) => p.nodes.insert(roll(p.nodes.len()), line(step as f64, 1.0)),
                (1, Some(Shape::Path(p))) if p.nodes.len() > 2 => drop(p.nodes.remove(roll(p.nodes.len()))),
                (2, Some(Shape::Path(p))) => p.reverse(),
                (3, Some(shape)) if count < 12 => {
                    let copy = shape.clone();
                    l.shapes.insert(which, copy);
                }
                (4, Some(_)) if count > 1 => drop(l.shapes.remove(which)),
                (5, _) => {
                    let back = l.info.background.as_mut().unwrap();
                    std::mem::swap(&mut l.shapes, &mut back.shapes);
                }
                (6, _) => l.shapes = there.shapes,
                (7, Some(Shape::Path(p))) => *p = Path::new(p.closed, p.nodes.iter().map(|n| Node::new(n.x, n.y, n.kind)).collect()),
                (8, _) => l.shapes.push(Shape::Path(Path::rect(step as f64, 0.0, 9.0, 9.0))),
                (_, _) => l.shapes.rotate_left(which),
            }
        }
        ids.number(&mut font, &before, &[]);
        for nth in [0, 1] {
            assert!(is_numbered(layer(&font, nth), Some(ids.document)), "step {step}, layer {nth}: {:?}", layer(&font, nth));
            let ((shapes, nodes), (old_shapes, old_nodes)) = (ids_of(&font, nth), ids_of(&before, nth));
            let new = shapes.difference(&old_shapes).all(|id| given[nth].0.insert(*id));
            assert!(new && nodes.difference(&old_nodes).all(|id| given[nth].1.insert(*id)), "step {step}, layer {nth}: a number given again");
        }
        undo.push(before);
    }
}

#[test]
fn halfway_through_an_edit_a_node_is_found_where_its_id_puts_it_at_the_end() {
    use LayerSide::{Background as Back, Foreground as Front};
    type Edit = fn(&mut Layer);
    type Node = (LayerSide, usize, usize);
    // A node before the edit, and where it is after it.
    let cases: [(&str, Edit, Node, Option<Node>); 7] = [
        ("nothing changed", |_| {}, (Front, 1, 2), Some((Front, 1, 2))),
        ("a node before it", |l| path(l, 0).nodes.insert(1, line(50.0, 0.0)), (Front, 0, 2), Some((Front, 0, 3))),
        ("it went", |l| drop(path(l, 0).nodes.remove(2)), (Front, 0, 2), None),
        ("a shape before it", |l| l.shapes.insert(0, Shape::Component(Component::new("dot", 0.0, 0.0))), (Front, 1, 0), Some((Front, 2, 0))),
        (
            "the sides changed places",
            |l| std::mem::swap(&mut l.shapes, &mut l.info.background.as_mut().unwrap().shapes),
            (Front, 1, 1),
            Some((Back, 1, 1)),
        ),
        ("the same outline without ids", |l| l.forget_ids(), (Front, 1, 1), Some((Front, 1, 1))),
        ("the same outline, made anew", |l| l.shapes = l.shapes.iter().cloned().map(Shape::anew).collect(), (Front, 1, 1), None),
    ];
    for (name, edit, (side, shape, node), expected) in cases {
        let (before, mut ids) = opened();
        let mut font = before.clone();
        edit(&mut font.glyphs.get_mut("Q").unwrap().layers[1]);
        let kept = Kept::worked_out(layer(&before, 1), layer(&font, 1));
        assert_eq!(kept.node(side, shape, node), expected, "{name}, halfway");
        ids.number(&mut font, &before, &[]);
        let kept = Kept::numbered(layer(&before, 1), layer(&font, 1));
        assert_eq!(kept.node(side, shape, node), expected, "{name}, at the end");
        assert_eq!(kept.shape(side, shape), expected.map(|(side, shape, _)| (side, shape)).or(kept.shape(side, shape)), "{name}");
    }
}

#[test]
fn a_layer_put_back_in_a_batch_has_the_ids_it_had() {
    let (first, mut ids) = opened();
    let mut second = first.clone();
    path(&mut second.glyphs.get_mut("Q").unwrap().layers[1], 0).nodes.remove(2);
    ids.number(&mut second, &first, &[]);
    let mut third = second.clone();
    third.glyphs.get_mut("Q").unwrap().layers[1] = layer(&first, 1).clone();
    let id = layer(&first, 1).id.clone();
    ids.number_with(&mut third, &second, &[], &HashSet::from([("Q".to_string(), id)]));
    assert_eq!(told(layer(&third, 1), layer(&first, 1)), AS_IT_WAS);
}

/// A node that is gone is the one it became one with: one that was there before, at its place, not one that the edit put there.
#[test]
fn a_node_that_became_one_with_another_is_that_one() {
    let (font, _) = letter_of(&[(0.0, 100.0), (100.0, 300.0)].map(|(from, to)| Path::rect(from, 0.0, to, 50.0)));
    let was = layer(&font, 0);
    let front = |shape, node| Some((LayerSide::Foreground, shape, node));

    // The second node of the first box and the first one of the second box are both at (100, 0).
    let mut now = was.clone();
    now.shapes.remove(1);
    let kept = Kept::numbered(was, &now);
    assert_eq!([kept.node(LayerSide::Foreground, 1, 0), kept.node(LayerSide::Foreground, 1, 1)], [front(0, 1), None]);
    path(&mut now, 0).nodes[1].x += 0.4;
    assert_eq!(Kept::numbered(was, &now).node(LayerSide::Foreground, 1, 0), front(0, 1), "not quite there");
    path(&mut now, 0).nodes[1].x += 0.4;
    assert_eq!(Kept::numbered(was, &now).node(LayerSide::Foreground, 1, 0), None, "too far");

    let mut now = was.clone();
    let mut anew = Path::rect(200.0, 0.0, 300.0, 50.0);
    anew.id = ShapeId::ANEW;
    now.shapes[1] = Shape::Path(anew);
    let kept = Kept::worked_out(was, &now);
    assert_eq!([kept.node(LayerSide::Foreground, 1, 1), kept.node(LayerSide::Foreground, 1, 0)], [None, front(0, 1)]);
}

/// A letter with one layer that has these paths.
fn letter_of(paths: &[Path]) -> (Font, Ids) {
    let mut drawn = Layer::new("m1", 500.0);
    drawn.shapes = paths.iter().cloned().map(Shape::Path).collect();
    let mut glyph = Glyph::new("Q");
    glyph.layers = vec![drawn];
    let mut font = font_of(glyph);
    let ids = Ids::of_opened(&mut font, false);
    (font, ids)
}

/// Two curves closed by a line. The node 3 between them is super-smooth, drawn at (`x`, 0); the outline passes it further right.
fn bowl(x: f64) -> Path {
    let points = [(-300.0, 300.0), (-300.0, 250.0), (-40.0, 0.0), (0.0, 0.0), (300.0, 0.0), (400.0, 60.0), (400.0, 400.0)];
    let kinds = [NodeKind::Line, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve];
    let mut path = Path::new(true, points.iter().zip(kinds).map(|(&(dx, y), kind)| Node::new(x + dx, y, kind)).collect());
    path.nodes[3].set_super_smooth(true);
    path
}

/// A triangle with its first corner there.
fn corner_at(x: f64, y: f64) -> Path {
    Path::new(true, vec![line(x, y), line(x + 50.0, y - 500.0), line(x - 50.0, y - 500.0)])
}

/// `path` with the curve that ends at the node `end` split in the middle.
fn split(path: &Path, end: usize) -> Path {
    let at = |i: usize| path.nodes[i].point();
    let (a, b) = CubicBez::new(at(end - 3), at(end - 2), at(end - 1), at(end)).subdivide();
    let made =
        [(a.p1, NodeKind::OffCurve), (a.p2, NodeKind::OffCurve), (a.p3, NodeKind::Curve), (b.p1, NodeKind::OffCurve), (b.p2, NodeKind::OffCurve)];
    let mut out = path.clone();
    drop(out.nodes.splice(end - 2..end, made.map(|(p, kind)| Node::new(p.x, p.y, kind))));
    out
}

fn on_the_grid(mut path: Path) -> Path {
    path.nodes.iter_mut().for_each(|n| (n.x, n.y) = (n.x.round(), n.y.round()));
    path
}

/// A super-smooth node that is made anew, by a command that draws the outline or a part of it, is the one before it at either of its
/// two places.
#[test]
fn a_super_smooth_node_made_anew_is_found_at_both_its_places() {
    let drawn = bowl(0.0);
    let place = drawn.effective_place(3).unwrap();
    assert!(place.x > 100.0 && place.x.fract() != 0.0, "far from where it is drawn, and off the grid: {place:?}");
    let (settled, outline) = (drawn.settled().into_owned(), drawn.resolved().into_owned());
    let (at_drawn, passed, far) = (corner_at(0.0, 0.0), corner_at(place.x, place.y), corner_at(5000.0, 0.0));
    let with_a_node_before = |path: &Path| {
        let mut out = path.clone();
        out.nodes.insert(1, line(-300.0, 290.0));
        out
    };
    let mut reversed = outline.clone();
    reversed.reverse();
    let mut turned = outline.clone();
    turned.nodes.rotate_left(3);
    let mut elsewhere = split(&drawn, 6);
    elsewhere.nodes[3].x = 40.0;
    // The curves bend to opposite sides at the node, so that it is an ordinary one.
    let mut without_place = drawn.clone();
    without_place.nodes[5].y = -60.0;
    assert!(without_place.effective_place(3).is_err());
    let one = |path: &Path| vec![path.clone()];
    let two = |a: &Path, b: &Path| vec![a.clone(), b.clone()];
    // The paths before the edit and those it made, without any ids, and where the node 3 of the first one is in them.
    type Row = (&'static str, Vec<Path>, Vec<Path>, Option<(usize, usize)>);
    let table: Vec<Row> = vec![
        ("split beside it", one(&drawn), one(&split(&settled, 6)), Some((0, 3))),
        ("split beside it, on the grid", one(&drawn), one(&on_the_grid(split(&settled, 6))), Some((0, 3))),
        ("split on both sides, an ordinary node on the grid", one(&drawn), one(&on_the_grid(split(&split(&outline, 6), 3))), Some((0, 6))),
        ("split as it was drawn", one(&drawn), one(&split(&drawn, 3)), Some((0, 6))),
        ("the outline drawn anew", one(&drawn), one(&outline), Some((0, 3))),
        ("the outline reversed", one(&drawn), one(&reversed), Some((0, 4))),
        ("the outline from another node on", one(&drawn), one(&turned), Some((0, 0))),
        ("the outline after another path", one(&drawn), two(&far, &outline), Some((1, 3))),
        ("two outlines in another order", two(&drawn, &bowl(1000.0)), two(&bowl(1000.0).resolved(), &outline), Some((1, 3))),
        ("a new corner where it was drawn", one(&drawn), two(&at_drawn, &split(&settled, 6)), Some((1, 3))),
        ("another path's corner where it was drawn", two(&drawn, &at_drawn), two(&split(&settled, 6), &at_drawn), Some((0, 3))),
        ("as it was drawn, a corner where the outline passed", one(&drawn), two(&passed, &with_a_node_before(&drawn)), Some((1, 4))),
        ("another path's corner where the outline passed", two(&drawn, &passed), two(&split(&settled, 6), &passed), Some((0, 3))),
        ("it went, a new corner where it was drawn", one(&drawn), two(&far, &at_drawn), None),
        ("at neither place", one(&drawn), one(&elsewhere), None),
        ("the outline twice", one(&drawn), two(&outline, &outline), None),
        ("the same path twice, one split", two(&drawn, &drawn), two(&split(&settled, 6), &drawn), Some((0, 3))),
        ("a node the outline has no other place for", one(&without_place), one(&with_a_node_before(&without_place)), Some((0, 4))),
    ];
    for (name, old, made, expected) in table {
        let (before, mut ids) = letter_of(&old);
        let mut font = before.clone();
        font.glyphs.get_mut("Q").unwrap().layers[0].shapes = made.into_iter().map(Shape::Path).collect();
        let kept = Kept::worked_out(layer(&before, 0), layer(&font, 0)).node(LayerSide::Foreground, 0, 3);
        assert_eq!(kept, expected.map(|(shape, node)| (LayerSide::Foreground, shape, node)), "{name}, halfway");
        ids.number(&mut font, &before, &[]);
        let Shape::Path(path) = &layer(&before, 0).shapes[0] else { panic!("no path") };
        let id = path.nodes[3].id;
        let found = layer(&font, 0).shapes.iter().enumerate().find_map(|(shape, one)| {
            let Shape::Path(path) = one else { return None };
            Some((shape, path.nodes.iter().position(|node| node.id == id)?))
        });
        assert_eq!(found, expected, "{name}");
        assert!(is_numbered(layer(&font, 0), Some(ids.document)), "{name}");
    }
}

/// A super-smooth node that went became one with a node where the outline passed it, and not with one where it was only drawn.
#[test]
fn a_super_smooth_node_becomes_one_with_what_lies_in_the_outline() {
    let place = bowl(0.0).effective_place(3).unwrap();
    for (corner, expected) in [
        (corner_at(place.x, place.y), Some((LayerSide::Foreground, 0, 0))),
        (corner_at(place.x + 0.4, place.y), Some((LayerSide::Foreground, 0, 0))),
        (corner_at(place.x + 0.8, place.y), None),
        (corner_at(0.0, 0.0), None),
    ] {
        let (font, _) = letter_of(&[bowl(0.0), corner.clone()]);
        let mut now = layer(&font, 0).clone();
        now.shapes.remove(0);
        assert_eq!(Kept::numbered(layer(&font, 0), &now).node(LayerSide::Foreground, 0, 3), expected, "{:?}", corner.nodes[0]);
    }
}

/// Halfway through an edit a shape of another layer gets numbers of its own, which nothing on either side of this one has.
#[test]
fn a_shape_of_another_layer_is_no_other_one_halfway() {
    let (font, _) = opened();
    let was = layer(&font, 1);
    let mut halfway = was.clone();
    halfway.shapes.push(layer(&font, 0).shapes[0].clone());
    halfway.fill_ids(was);
    assert_eq!(told(&halfway, was), "A(A0 A1 A2 A3) B(B0 B1 B2) K *(* * * *) / C(C0 C1 C2 C3)");
    assert!(is_numbered(&halfway, None), "each number once");
    let ids = |layer: &Layer| paths(&sides(layer)).flat_map(|path| &path.nodes).map(|node| node.id).collect::<Vec<_>>();
    let filled = ids(&halfway);
    halfway.fill_ids(was);
    assert_eq!(ids(&halfway), filled, "filled in once");
}

#[test]
fn filled_in_ids_last_from_one_change_to_the_next_and_not_into_the_document() {
    let (before, mut ids) = opened();
    let was = layer(&before, 1).clone();
    let mut halfway = was.clone();
    path(&mut halfway, 0).nodes.insert(2, line(100.0, 0.0));
    path(&mut halfway, 0).nodes.insert(3, line(100.0, 0.0));
    halfway.fill_ids(&was);
    let mut next = halfway.clone();
    path(&mut next, 0).nodes.remove(0);
    // Two new nodes at one place: only an id tells them apart.
    let kept = Kept::worked_out(&halfway, &next);
    assert_eq!(kept.node(LayerSide::Foreground, 0, 3), Some((LayerSide::Foreground, 0, 2)));
    let mut font = before.clone();
    font.glyphs.get_mut("Q").unwrap().layers[1] = next;
    ids.number(&mut font, &before, &[]);
    assert_eq!(told(layer(&font, 1), &was), "A(A1 * * A2 A3) B(B0 B1 B2) K / C(C0 C1 C2 C3)");
}
