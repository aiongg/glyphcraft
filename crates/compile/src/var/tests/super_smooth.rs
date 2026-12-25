//! Super-smooth nodes ([`glyphcraft_model::super_smooth`]) from the canvas to every export.

use glyphcraft_geom::{BezPath, ParamCurve, ParamCurveNearest, Point};
use glyphcraft_hinting::{Edge, NodeOrder, NodeRef, PsHint};
use glyphcraft_model::corner::CornerHint;
use glyphcraft_model::{Anchor, Family};

use super::*;
use crate::Flavour;

/// The first curve, the marked node 3 and the second curve in Thin and in Black.
type Points = [(f64, f64); 7];

struct Joint {
    what: &'static str,
    thin: Points,
    black: Points,
    /// The outline passes the node elsewhere in a master.
    slides: bool,
    /// The first segment is a line.
    straight: bool,
    /// A corner component sits on the node.
    corner: bool,
}

const BOWL: Points = [(-300.0, 300.0), (-300.0, 250.0), (-40.0, 0.0), (0.0, 0.0), (300.0, 0.0), (400.0, 60.0), (400.0, 400.0)];
const WIDE: Points = [(-380.0, 350.0), (-380.0, 90.0), (-200.0, 0.0), (0.0, 0.0), (60.0, 0.0), (480.0, 220.0), (480.0, 420.0)];
const FALLS: Points = [(-300.0, 300.0), (-300.0, 250.0), (-40.0, 0.0), (0.0, 0.0), (300.0, 0.0), (400.0, -60.0), (400.0, -300.0)];

fn joints() -> Vec<Joint> {
    let joint = |what, thin, black, slides| Joint { what, thin, black, slides, straight: false, corner: false };
    let s_curve = |mut p: Points| {
        p[0].1 = -150.0;
        p
    };
    let unequal = |mut p: Points| {
        p[2].0 = -1.0;
        p[4].0 = 380.0;
        p[5].1 = 8.0;
        p
    };
    let no_handle = |mut p: Points| {
        p[2] = p[3];
        p
    };
    vec![
        joint("a bowl", BOWL, WIDE, true),
        joint("S-curves that bend to one side at the node", s_curve(BOWL), s_curve(WIDE), true),
        joint("very unequal handles", unequal(BOWL), unequal(WIDE), true),
        joint("an inflection", FALLS, FALLS, false),
        joint("an inflection in one master", BOWL, FALLS, true),
        joint("a handle without length", no_handle(BOWL), no_handle(WIDE), false),
        Joint { straight: true, ..joint("a line beside it", BOWL, WIDE, false) },
        Joint { corner: true, ..joint("a corner component on it", BOWL, WIDE, true) },
    ]
}

/// `a` with the joint as its lower edge, an anchor where the node is drawn and a stem that starts at the
/// node, `c` made of it, and the instance Half at 500.
fn font(j: &Joint) -> Font {
    let drawn = |points: Points| {
        let kind = |i: usize| if i == 0 { NodeKind::Line } else { NodeKind::Curve };
        let node = |(i, &(x, y)): (usize, &(f64, f64))| Node::new(x, y, if i % 3 == 0 { kind(i) } else { NodeKind::OffCurve });
        let mut nodes: Vec<Node> = points.iter().enumerate().map(node).collect();
        nodes[3].set_super_smooth(true);
        nodes[3].smooth = true;
        if j.straight {
            nodes[3].kind = NodeKind::Line;
            nodes.drain(1..3);
        }
        nodes.extend([(600.0, 600.0), (-500.0, 600.0), (-500.0, -200.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line)));
        Shape::Path(Path::new(true, nodes))
    };
    let host = |master: &str, points: Points| {
        let mut l = layer(master, 700.0, vec![drawn(points)]);
        l.anchors = vec![Anchor::new("top", points[3].0, points[3].1)];
        let hint = if j.corner {
            // A closed path's start node is last in a hint's count.
            CornerHint::new("_corner.nick", 0, 2).to_hint()
        } else {
            let node = Edge::Node(NodeRef::new(0, if j.straight { 1 } else { 3 }));
            PsHint::stem(false, node, Edge::Value(600.0)).to_hint(Family::Glyphs, &NodeOrder::of(&l))
        };
        l.info.hints = vec![hint];
        l
    };
    let nick = |master: &str| {
        let nodes = [(0.0, 40.0), (-30.0, 40.0), (-30.0, 0.0), (40.0, 0.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        layer(master, 100.0, vec![Shape::Path(Path::new(false, nodes.to_vec()))])
    };
    let composite = |master: &str| layer(master, 700.0, vec![Shape::Component(Component::new("a", 30.0, 0.0))]);
    let mut corner = Glyph::new("_corner.nick");
    corner.export = false;
    corner.layers = vec![nick("thin"), nick("black")];
    let mut f = two_masters();
    Arc::make_mut(&mut f.instances).push(Instance { name: "Half".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() });
    let glyphs = vec![
        glyph("a", 0x61, vec![host("thin", j.thin), host("black", j.black)]),
        glyph("c", 0x63, vec![composite("thin"), composite("black")]),
        corner,
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

fn each_layer(f: &Font, change: impl Fn(&Layer) -> Layer) -> Font {
    let changed = |g: &Arc<Glyph>| {
        let mut g = Glyph::clone(g);
        g.layers = g.layers.iter().map(&change).collect();
        Arc::new(g)
    };
    let mut out = f.clone();
    out.glyphs = GlyphTable::from_glyphs(f.glyphs.iter().map(changed).collect());
    out
}

fn unmarked(layer: &Layer) -> Layer {
    let mut out = layer.clone();
    for shape in &mut out.shapes {
        if let Shape::Path(p) = shape {
            p.nodes.iter_mut().for_each(|n| n.set_super_smooth(false));
        }
    }
    out
}

fn targets() -> [(f32, Target); 3] {
    [(100.0, Target::Master("thin".into())), (500.0, Target::Instance(0)), (900.0, Target::Master("black".into()))]
}

/// The outline tables of every kind of font made of `f`.
fn tables(f: &Font) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (_, target) in targets() {
        for (flavour, tag) in [(Flavour::TrueType, b"glyf"), (Flavour::Cff, b"CFF ")] {
            out.push(table(&crate::compile(f, &target, flavour, &Options::default()).unwrap().bytes, tag));
        }
    }
    let variable = build(f, None).compiled.bytes;
    out.extend([table(&variable, b"glyf"), table(&variable, b"gvar"), table(&build_cff2(f, None).compiled.bytes, b"CFF2")]);
    out
}

#[derive(Default)]
struct Pen(BezPath);

fn at(x: f32, y: f32) -> Point {
    Point::new(x.into(), y.into())
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(at(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(at(x, y));
    }
    fn quad_to(&mut self, ax: f32, ay: f32, x: f32, y: f32) {
        self.0.quad_to(at(ax, ay), at(x, y));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.curve_to(at(ax, ay), at(bx, by), at(x, y));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

fn exported(out: &crate::Compiled, wght: Option<f32>) -> BezPath {
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = GlyphId::new(out.glyph_order.iter().position(|g| g == "a").unwrap() as u32);
    let location = font.axes().location(wght.map(|w| ("wght", w)));
    let mut pen = Pen::default();
    // At one pixel per unit rather than unscaled, which truncates CFF coordinates to whole units.
    let size = Size::new(f32::from(font.head().unwrap().units_per_em()));
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(size, &location), &mut pen).unwrap();
    pen.0
}

/// `a` as the canvas draws it at `wght`, and where its anchor is.
fn canvas(f: &Font, wght: f32) -> (BezPath, (f64, f64)) {
    let space = glyphcraft_interp::Designspace::new(f).unwrap();
    let sources = glyphcraft_interp::GlyphSources::of(f, &space, "a").unwrap();
    let at = glyphcraft_interp::Location(vec![f64::from(wght)]);
    let options = glyphcraft_interp::InterpOptions::default();
    let layer = glyphcraft_interp::instance::interpolate_layer(f, &sources, &at, &options).unwrap();
    let anchor = &layer.anchors[0];
    (f.layer_outline_of(f.glyph("a").unwrap(), &layer).unwrap(), (anchor.x, anchor.y))
}

/// Nine points of every segment.
fn points(path: &BezPath) -> Vec<Point> {
    path.segments().flat_map(|s| (0..=8).map(move |i| s.eval(f64::from(i) / 8.0))).collect()
}

/// The furthest a point of one outline is from the other. `nearest` finds the place on a curve only to a thousandth of
/// its length, so two equal outlines are up to a unit apart: for those, compare their [`points`].
fn apart(a: &BezPath, b: &BezPath) -> f64 {
    let off = |p: Point, from: &BezPath| from.segments().map(|s| s.nearest(p, 1e-3).distance_sq).fold(f64::MAX, f64::min).sqrt();
    let one = |a: &BezPath, b: &BezPath| points(a).into_iter().map(|p| off(p, b)).fold(0.0, f64::max);
    one(a, b).max(one(b, a))
}

/// A marked node is exported as the ordinary node at its effective place is, in a component too, and the
/// canvas, the static fonts and the variable fonts agree at the masters and between them.
#[test]
fn the_canvas_and_every_font_pass_a_super_smooth_node_at_one_place() {
    for j in joints() {
        let (what, f) = (j.what, font(&j));
        let made = tables(&f);
        assert!(made == tables(&each_layer(&f, |l| l.resolved().into_owned())), "{what}: a node placed by hand");
        assert_eq!(made != tables(&each_layer(&f, unmarked)), j.slides, "{what}: against the drawn place");

        let (tt, cff2) = (build(&f, None), build_cff2(&f, None));
        for (wght, target) in targets() {
            // A corner is fitted into each master of a font, and into what the canvas has interpolated.
            if j.corner && wght == 500.0 {
                continue;
            }
            let (shown, anchor) = canvas(&f, wght);
            assert_eq!(anchor, (0.0, 0.0), "{what} at {wght}: an anchor stays where it was put");
            let fixed = |flavour| exported(&crate::compile(&f, &target, flavour, &Options::default()).unwrap(), None);
            // Rounded points, and for TrueType a unit for the curves made quadratic.
            for (kind, drawn, most) in [
                ("static TrueType", fixed(Flavour::TrueType), 2.5),
                ("static CFF", fixed(Flavour::Cff), 1.5),
                ("variable TrueType", exported(&tt.compiled, Some(wght)), 2.5),
                ("CFF2", exported(&cff2.compiled, Some(wght)), 1.5),
            ] {
                let off = apart(&shown, &drawn);
                assert!(off <= most, "{what}: {kind} at {wght} is {off} from the canvas");
            }
        }
    }
}

/// A super-smooth node that moves on a curve between its masters: the curve starts and ends where the outline
/// passes the node, on the canvas and in the variable fonts.
#[test]
fn an_interpolation_curve_goes_from_one_effective_place_to_the_next() {
    let j = Joint { what: "a bowl", thin: BOWL, black: WIDE, slides: true, straight: false, corner: false };
    let mut f = font(&j);
    let mut glyph = f.glyph_mut("a").unwrap();
    let Shape::Path(p) = &mut glyph.layers[0].shapes[0] else { panic!("a path") };
    p.nodes[3].info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 0.0, y: -80.0 } }]);
    drop(glyph);
    let (tt, cff2) = (build(&f, None), build_cff2(&f, None));
    for wght in [100.0, 300.0, 500.0, 700.0, 900.0] {
        let shown = canvas(&f, wght).0;
        let resolved = canvas(&each_layer(&f, |l| l.resolved().into_owned()), wght).0;
        let (one, other) = (points(&shown), points(&resolved));
        assert_eq!(one.len(), other.len(), "at {wght}");
        assert!(one.iter().zip(&other).all(|(p, q)| p.distance(*q) < 1e-9), "at {wght}");
        for (kind, v) in [("TrueType", &tt), ("CFF2", &cff2)] {
            let off = apart(&shown, &exported(&v.compiled, Some(wght)));
            assert!(off <= 3.5, "{kind} at {wght} is {off} from the canvas");
        }
    }
}
