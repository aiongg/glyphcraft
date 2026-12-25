#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::{Node, NodeKind};

use super::*;
use crate::instance::{InterpOptions, interpolate_layer};
use crate::sources::tests::{glyph, layer, two_masters};
use crate::{Designspace, GlyphSources, Location};

type Points = [(f64, f64); 7];

const BOWL: Points = [(-300.0, 300.0), (-300.0, 250.0), (-40.0, 0.0), (0.0, 0.0), (300.0, 0.0), (400.0, 60.0), (400.0, 400.0)];
/// `BOWL` 1.2 times as wide: between the two the node is balanced where it is interpolated.
const WIDER: Points = [(-360.0, 300.0), (-360.0, 250.0), (-48.0, 0.0), (0.0, 0.0), (360.0, 0.0), (480.0, 60.0), (480.0, 400.0)];
/// The far handles the other way round, so between the two the place is not halfway.
const TURNED: Points = [(-400.0, 400.0), (-400.0, 60.0), (-300.0, 0.0), (0.0, 0.0), (240.0, 0.0), (300.0, 250.0), (300.0, 300.0)];
const FALLS: Points = [(-300.0, 300.0), (-300.0, 250.0), (-40.0, 0.0), (0.0, 0.0), (300.0, 0.0), (400.0, -60.0), (400.0, -400.0)];

fn drawn(id: &str, points: Points, marked: bool) -> Layer {
    let kind = |i: usize| if i == 0 { NodeKind::Line } else { NodeKind::Curve };
    let mut nodes: Vec<Node> =
        points.iter().enumerate().map(|(i, &(x, y))| Node::new(x, y, if i % 3 == 0 { kind(i) } else { NodeKind::OffCurve })).collect();
    nodes[3].set_super_smooth(marked);
    layer(id, id, vec![Shape::Path(Path::new(false, nodes))])
}

fn node(layer: &Layer) -> &Node {
    let Shape::Path(p) = &layer.shapes[0] else { panic!("a path") };
    &p.nodes[3]
}

/// A layer interpolated at 500 is made of ordinary nodes at effective places. The mark comes back where it
/// moves nothing by more than half a unit.
#[test]
fn a_mark_comes_back_on_an_interpolated_layer_where_the_outline_stays() {
    // The layer of Thin and of Black, whether each is marked, and whether the mark comes back.
    let table = [
        ("the same shape, wider", (BOWL, true), (WIDER, true), true),
        ("marked in one master", (BOWL, false), (WIDER, true), false),
        ("another shape", (BOWL, true), (TURNED, true), false),
        ("no place in either master", (FALLS, true), (FALLS, true), true),
        ("not marked", (BOWL, false), (WIDER, false), false),
    ];
    for (what, (thin, thin_marked), (black, black_marked), comes_back) in table {
        let font = two_masters(vec![glyph("a", vec![drawn("thin", thin, thin_marked), drawn("black", black, black_marked)])]);
        let sources = GlyphSources::of(&font, &Designspace::new(&font).unwrap(), "a").unwrap();
        let mut made = interpolate_layer(&font, &sources, &Location(vec![500.0]), &InterpOptions::default()).unwrap();
        assert!(!node(&made).is_super_smooth(), "{what}: what is interpolated is ordinary");
        let shown = node(&made).point();
        let layers: Vec<&Layer> = font.glyph("a").unwrap().layers.iter().collect();
        let ordinary = put_back(&mut made, &layers);
        assert_eq!(node(&made).is_super_smooth(), comes_back, "{what}");
        assert_eq!(ordinary, usize::from(!comes_back && (thin_marked || black_marked)), "{what}");
        assert_eq!(node(&made).point(), shown, "{what}: the node stays");
        let resolved = made.resolved();
        assert!((node(&resolved).point() - shown).hypot() <= MAX_SHIFT, "{what}: and so does the outline");
    }
    // Another structure has no say.
    let mut made = drawn("thin", BOWL, false);
    let mut other = drawn("black", WIDER, true);
    let Shape::Path(p) = &mut other.shapes[0] else { panic!("a path") };
    p.nodes.push(Node::new(500.0, 500.0, NodeKind::Line));
    assert_eq!((put_back(&mut made, &[&other]), node(&made).is_super_smooth()), (0, false));
}
