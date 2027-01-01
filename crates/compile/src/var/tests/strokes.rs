//! Stroked glyphs in variable and interpolatable exports (`stroke.variableFonts`).

use glyphcraft_geom::{BezPath, ParamCurve, Point};
use glyphcraft_model::Dimension;
use glyphcraft_model::PerAxis;
use glyphcraft_model::nib;

use super::*;

/// What a stroke is drawn with besides its path.
#[derive(Clone, Copy, Default)]
struct Pen {
    width: Option<f64>,
    join: u8,
    cap: u8,
    fill: bool,
    reverse: bool,
    mask: bool,
}

fn pen(width: f64) -> Pen {
    Pen { width: Some(width), ..Pen::default() }
}

fn stroked(closed: bool, nodes: Vec<Node>, pen: Pen) -> Shape {
    let mut path = Path::new(closed, nodes);
    path.info.attrs.stroke_width = pen.width.map(Dimension::Number);
    path.info.attrs.line_join = Some(pen.join);
    path.info.attrs.line_cap_start = Some(pen.cap);
    path.info.attrs.line_cap_end = Some(pen.cap);
    path.info.attrs.fill = pen.fill;
    path.info.attrs.reverse_paths = pen.reverse;
    path.info.attrs.mask = pen.mask.then_some(1);
    Shape::Path(path)
}

fn n(x: f64, y: f64, kind: NodeKind) -> Node {
    Node::new(x, y, kind)
}

fn curve() -> Vec<Node> {
    vec![n(100.0, 100.0, NodeKind::Line), n(100.0, 450.0, NodeKind::OffCurve), n(350.0, 650.0, NodeKind::OffCurve), n(700.0, 600.0, NodeKind::Curve)]
}

fn corner(middle: (f64, f64), end: (f64, f64)) -> Vec<Node> {
    vec![n(100.0, 100.0, NodeKind::Line), n(middle.0, middle.1, NodeKind::Line), n(end.0, end.1, NodeKind::Line)]
}

fn triangle() -> Vec<Node> {
    vec![n(100.0, 100.0, NodeKind::Line), n(600.0, 150.0, NodeKind::Line), n(300.0, 600.0, NodeKind::Line)]
}

/// [`two_masters`] with a glyph `s` of these shapes in Thin and Black.
fn with_s(thin: Vec<Shape>, black: Vec<Shape>) -> Font {
    let mut f = two_masters();
    f.glyphs.push(glyph("s", 0x73, vec![layer("thin", 800.0, thin), layer("black", 800.0, black)]));
    f
}

/// `s` as one path stroked 20 wide in Thin and 80 wide in Black.
fn light_and_heavy(closed: bool, nodes: Vec<Node>, shared: Pen) -> Font {
    let at = |width| stroked(closed, nodes.clone(), Pen { width: Some(width), ..shared });
    with_s(vec![at(20.0)], vec![at(80.0)])
}

/// `font` with every layer of `s` drawn ten times as large. A font's points are on whole units,
/// which moves the edges of a stroke 20 wide by up to 2.5 % of its width: more than the shares of
/// the area [`covers`] is asked for on curves.
fn tenfold(mut font: Font) -> Font {
    let mut g = font.glyph_mut("s").unwrap();
    for layer in g.layers.iter_mut() {
        layer.width *= 10.0;
        for shape in &mut layer.shapes {
            let Shape::Path(path) = shape else { continue };
            for node in &mut path.nodes {
                (node.x, node.y) = (node.x * 10.0, node.y * 10.0);
            }
            if let Some(Dimension::Number(width)) = &mut path.info.attrs.stroke_width {
                *width *= 10.0;
            }
        }
    }
    drop(g);
    font
}

#[derive(Default)]
struct Drawing(BezPath);

impl OutlinePen for Drawing {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(a), f64::from(b)), (f64::from(x), f64::from(y)));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to((f64::from(a), f64::from(b)), (f64::from(c), f64::from(d)), (f64::from(x), f64::from(y)));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

fn outline(v: &VariableFont, name: &str, wght: f32) -> BezPath {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let location = font.axes().location([("wght", wght)].iter().copied());
    let mut pen = Drawing::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    pen.0
}

/// The outline of the static instance of `name` at `wght`.
fn static_outline(font: &Font, name: &str, wght: f64) -> BezPath {
    let mut probe = font.clone();
    std::sync::Arc::make_mut(&mut probe.instances).push(Instance {
        name: "at".into(),
        location: PerAxis::as_read(vec![wght]),
        ..Instance::default()
    });
    let index = probe.instances.len() - 1;
    let options = glyphcraft_interp::instance::options_for(&probe, index).unwrap();
    let at = glyphcraft_interp::instance::instance_font(&probe, index, &options).unwrap();
    let Target::Master(master) = at.default_target().unwrap() else { panic!("no master") };
    let contours = crate::drawing::layer_outline(&at, at.glyph(name).unwrap().layer(&master).unwrap()).unwrap();
    let mut out = BezPath::new();
    contours.into_iter().for_each(|c| out.extend(c));
    out
}

/// A bar stroked 40 wide in Thin and 80 in Black, in a component twice as wide: the stroke is as thick as the component's
/// share says, in the drawing, a static and a variable font.
#[test]
fn a_scaled_component_takes_its_share_of_the_scale_for_its_strokes() {
    let bar = |width| stroked(false, vec![n(200.0, 0.0, NodeKind::Line), n(200.0, 500.0, NodeKind::Line)], pen(width));
    let part = |scale: (f64, f64), slant: f64, share: f64| {
        let mut c = Component::new("s", 0.0, 0.0);
        c.transform = Transform::Decomposed { pos: (0.0, 0.0), scale, angle: 0.0, slant: (slant, 0.0) };
        c.set_scale_strokes(share);
        Shape::Component(c)
    };
    for (share, thin, black) in [(0.0, 40.0, 80.0), (50.0, 60.0, 120.0), (100.0, 80.0, 160.0)] {
        let mut f = with_s(vec![bar(40.0)], vec![bar(80.0)]);
        let layers = ["thin", "black"].map(|m| layer(m, 800.0, vec![part((2.0, 1.0), 0.0, share)]));
        f.glyphs.push(glyph("t", 0x74, layers.into()));
        let v = build(&f, None);
        for (wght, width) in [(100.0, thin), (500.0, f32::midpoint(thin, black)), (900.0, black)] {
            let ((left, low, right, high), _) = at(&v, "t", &[("wght", wght)]);
            assert_eq!((left, low, right, high), (400.0 - width / 2.0, 0.0, 400.0 + width / 2.0, 500.0), "{share} % at {wght}");
        }
        let one = crate::compile_ttf(&f, &Options::default()).unwrap();
        let v = VariableFont { compiled: one, ..v };
        assert_eq!(at(&v, "t", &[]).0, (400.0 - thin / 2.0, 0.0, 400.0 + thin / 2.0, 500.0), "{share} % in a static font");
        let t = f.glyph("t").unwrap();
        let drawn = crate::drawing::shown_outline(&f, t, "thin").unwrap();
        assert!((area(&drawn) - f64::from(thin) * 500.0).abs() < 1.0, "{share} % as drawn");
    }

    // Under a slant the pen is no upright ellipse. Just below 100 % it is nearly the whole scale.
    let f = with_s(vec![stroked(false, curve(), pen(60.0))], vec![stroked(false, curve(), pen(60.0))]);
    let drawn = |share: f64| {
        let shapes = [part((2.0, 1.0), 30.0, share)];
        area(&crate::drawing::shapes_outline(&f, &shapes, "thin").unwrap().into_iter().fold(BezPath::new(), |mut all, p| {
            all.extend(p);
            all
        }))
    };
    let (almost, whole) = (drawn(99.99), drawn(100.0));
    assert!((almost - whole).abs() < whole * 0.002, "{almost} {whole}");
}

/// The area `path` fills under the nonzero rule, by lines one unit apart.
fn area(path: &BezPath) -> f64 {
    let mut flat = BezPath::new();
    glyphcraft_geom::flatten(path, 0.02, |el| flat.push(el));
    let edges: Vec<(Point, Point)> = flat.segments().map(|s| (s.start(), s.end())).collect();
    let low = edges.iter().map(|e| e.0.y).fold(f64::INFINITY, f64::min).floor();
    let high = edges.iter().map(|e| e.0.y).fold(f64::NEG_INFINITY, f64::max);
    let mut total = 0.0;
    let mut y = low + 0.5;
    while y < high {
        let mut crossings: Vec<(f64, i32)> = edges
            .iter()
            .filter(|(a, b)| (a.y <= y) != (b.y <= y))
            .map(|(a, b)| (a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y), if b.y > a.y { 1 } else { -1 }))
            .collect();
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut winding, mut from) = (0, 0.0);
        for (x, direction) in crossings {
            if winding != 0 {
                total += x - from;
            }
            winding += direction;
            from = x;
        }
        y += 1.0;
    }
    total
}

#[track_caller]
fn covers(v: &VariableFont, font: &Font, name: &str, wght: f32, within: f64) {
    let (got, want) = (area(&outline(v, name, wght)), area(&static_outline(font, name, f64::from(wght))));
    assert!(want > 1000.0 && (got - want).abs() <= want * within, "{name} at {wght}: {got} against {want}");
}

fn contours(v: &VariableFont, name: &str) -> usize {
    outline(v, name, 100.0).elements().iter().filter(|e| matches!(e, glyphcraft_geom::PathEl::MoveTo(_))).count()
}

fn refusal(font: &Font) -> String {
    let e = compile_variable(font, None, &Options::default(), &VariableOptions::default()).unwrap_err();
    assert!(matches!(&e, CompileError::Glyph { glyph, .. } if glyph == "s"), "{e}");
    e.to_string()
}

#[test]
fn a_curved_stroke_covers_the_static_instances_at_the_masters_and_between() {
    let font = tenfold(light_and_heavy(false, curve(), pen(0.0)));
    for flavour in [VarFlavour::TrueType, VarFlavour::Cff2] {
        let v = compile_variable(&font, None, &Options::default(), &VariableOptions { flavour, ..VariableOptions::default() }).unwrap();
        for wght in [100.0, 500.0, 900.0] {
            covers(&v, &font, "s", wght, 0.005);
        }
    }
}

#[test]
fn every_join_and_cap_and_a_reversed_path_build_and_cover_their_instances() {
    let mut nodes = curve();
    nodes.push(n(650.0, 200.0, NodeKind::Line));
    let pens = (0..4).map(|join| Pen { join, ..Pen::default() }).chain((0..5).map(|cap| Pen { cap, ..Pen::default() })).chain([Pen {
        cap: 1,
        reverse: true,
        ..Pen::default()
    }]);
    for shared in pens {
        let font = tenfold(light_and_heavy(false, nodes.clone(), shared));
        let v = build(&font, None);
        for wght in [100.0, 500.0, 900.0] {
            covers(&v, &font, "s", wght, 0.01);
        }
    }
}

#[test]
fn a_corner_that_turns_the_other_way_and_a_filled_closed_path_vary() {
    let flips = with_s(
        vec![stroked(false, corner((400.0, 500.0), (700.0, 300.0)), pen(20.0))],
        vec![stroked(false, corner((400.0, 100.0), (700.0, 500.0)), pen(80.0))],
    );
    let v = build(&flips, None);
    covers(&v, &flips, "s", 100.0, 0.01);
    covers(&v, &flips, "s", 900.0, 0.01);
    for fill in [false, true] {
        let font = light_and_heavy(true, triangle(), Pen { fill, ..Pen::default() });
        let v = build(&font, None);
        for wght in [100.0, 500.0, 900.0] {
            covers(&v, &font, "s", wght, 0.01);
        }
    }
}

#[test]
fn a_stroke_that_is_the_same_in_every_master_keeps_its_united_outline() {
    let nodes = corner((400.0, 500.0), (700.0, 300.0));
    let same = with_s(vec![stroked(false, nodes.clone(), pen(40.0))], vec![stroked(false, nodes.clone(), pen(40.0))]);
    assert_eq!(contours(&build(&same, None), "s"), 1);
    assert!(contours(&build(&light_and_heavy(false, nodes, pen(0.0)), None), "s") > 1, "pieces that are not united");
}

#[test]
fn an_intermediate_layer_and_a_composite_of_a_stroked_glyph_vary() {
    let mut font = light_and_heavy(false, curve(), pen(0.0));
    {
        let mut g = font.glyph_mut("s").unwrap();
        let mut brace = layer("thin", 800.0, vec![stroked(false, curve(), pen(30.0))]);
        brace.id = "brace".into();
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        g.layers.push(brace);
    }
    let mut font = tenfold(font);
    let moved = || vec![Shape::Component(Component::new("s", 50.0, 0.0))];
    font.glyphs.push(glyph("t", 0x74, vec![layer("thin", 800.0, moved()), layer("black", 800.0, moved())]));
    let v = build(&font, None);
    covers(&v, &font, "s", 500.0, 0.005);
    covers(&v, &font, "s", 900.0, 0.005);
    let (s, t) = (area(&outline(&v, "s", 500.0)), area(&outline(&v, "t", 500.0)));
    assert!((s - t).abs() <= s * 0.001, "{s} {t}");
}

#[test]
fn strokes_that_cannot_be_built_together_are_refused_with_the_reason() {
    let line = |shared: Pen| stroked(false, corner((400.0, 500.0), (700.0, 300.0)), shared);
    let joins = with_s(vec![line(Pen { join: 1, ..pen(20.0) })], vec![line(Pen { join: 2, ..pen(80.0) })]);
    let e = refusal(&joins);
    assert!(e.contains("joins differ"), "{e}");

    let one = with_s(vec![line(pen(20.0))], vec![line(Pen::default())]);
    let e = refusal(&one);
    assert!(e.contains("with a stroke: Thin; without: Black"), "{e}");

    // The mask is a hole in Thin and a notch in Black.
    let square = || Shape::Path(Path::rect(0.0, 0.0, 600.0, 600.0));
    let cut = |from: f64, width| {
        stroked(false, vec![n(from, 300.0, NodeKind::Line), n(300.0, 300.0, NodeKind::Line)], Pen { mask: true, cap: 1, ..pen(width) })
    };
    let masked = with_s(vec![square(), cut(200.0, 20.0)], vec![square(), cut(-100.0, 80.0)]);
    let e = refusal(&masked);
    assert!(e.contains("the mask (shape 1)"), "{e}");
}

/// `s` would be refused, but only a backup layer draws it.
#[test]
fn a_component_in_a_backup_layer_brings_no_stroked_glyph_into_the_build() {
    let line = |shared: Pen| stroked(false, corner((400.0, 500.0), (700.0, 300.0)), shared);
    let mut font = with_s(vec![line(pen(20.0))], vec![line(Pen::default())]);
    font.glyph_mut("s").unwrap().export = false;
    let without = build(&font, None).compiled.bytes;
    let mut backup = layer("thin", 300.0, vec![Shape::Component(Component::new("s", 0.0, 0.0))]);
    backup.id = "backup".into();
    font.glyph_mut("a").unwrap().layers.push(backup);
    assert!(build(&font, None).compiled.bytes == without);
}

/// Two stems drawn as outlines, in a component at 60 %: they keep their thickness at share 0 and take the whole scale at
/// 100 or without a share, with the same nodes; the fonts hold what is drawn.
#[test]
fn a_scaled_component_takes_its_share_of_the_scale_for_its_outlines() {
    let stem = |x: f64, width: f64| {
        let corners = [(x, 0.0), (x + width, 0.0), (x + width, 700.0), (x, 700.0)];
        Shape::Path(Path::new(true, corners.map(|(x, y)| n(x, y, NodeKind::Line)).to_vec()))
    };
    let two = |width| vec![stem(0.0, width), stem(500.0 - width, width)];
    let font = |share: Option<f64>| {
        let mut f = with_s(two(60.0), two(90.0));
        let mut c = Component::new("s", 0.0, 0.0);
        c.transform = Transform::Decomposed { pos: (0.0, 0.0), scale: (0.6, 0.6), angle: 0.0, slant: (0.0, 0.0) };
        if let Some(share) = share {
            c.state_scale_strokes(share);
        }
        let layers = ["thin", "black"].map(|m| layer(m, 800.0, vec![Shape::Component(c.clone())]));
        f.glyphs.push(glyph("t", 0x74, layers.into()));
        (f, c)
    };
    for (share, part) in [(Some(0.0), 1.0), (Some(100.0), 0.6), (None, 0.6)] {
        let (f, c) = font(share);
        for (master, wght, width) in [("thin", 100.0, 60.0), ("black", 900.0, 90.0)] {
            let drawn = f.component_outline(&c, master).unwrap();
            assert_eq!(drawn.elements().len(), f.outline("s", master).unwrap().elements().len(), "{share:?}");
            let stem = drawn.elements().iter().take_while(|e| !matches!(e, glyphcraft_geom::PathEl::ClosePath));
            let xs: Vec<f64> = stem.filter_map(|e| e.end_point()).map(|p| p.x).collect();
            let across = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max) - xs.iter().copied().fold(f64::INFINITY, f64::min);
            assert!((across - width * part).abs() <= 2.0, "{share:?} {master}: {across}");
            let exported = outline(&build(&f, None), "t", wght as f32);
            assert!((area(&exported) - area(&drawn)).abs() < 1000.0, "{share:?} {master}");
        }
    }
    let bytes = |share| crate::compile_ttf(&font(share).0, &Options::default()).unwrap().bytes;
    assert_eq!(bytes(None), bytes(Some(100.0)));
}

/// `shape` with a nib 20 thick.
fn with_nib(mut shape: Shape, angle: f64, flat: bool) -> Shape {
    if let Shape::Path(path) = &mut shape {
        path.info.attrs.stroke_height = Some(Dimension::Number(20.0));
        nib::set(&mut path.info.attrs, nib::Nib { angle, tip: if flat { nib::Tip::Flat } else { nib::Tip::Oval } });
    }
    shape
}

#[test]
fn nibs_vary_with_their_angle_and_cover_the_static_fonts_of_the_masters() {
    for flat in [false, true] {
        let at = |width, angle| vec![with_nib(stroked(false, curve(), pen(width)), angle, flat)];
        let font = tenfold(with_s(at(60.0, 20.0), at(120.0, 40.0)));
        let v = build(&font, None);
        for wght in [100.0, 900.0] {
            covers(&v, &font, "s", wght, 0.01);
        }
        // Between the masters the nodes go straight from one to the other. A nib that turns and grows at once has another
        // width there than the nib halfway: with these two, the s has about 5 % less area.
        covers(&v, &font, "s", 500.0, 0.07);
    }
}

#[test]
fn an_oval_nib_against_a_flat_one_and_a_flat_one_with_widths_of_its_own_do_not_vary() {
    let at = |width, flat| with_nib(stroked(false, curve(), pen(width)), 30.0, flat);
    refusal(&with_s(vec![at(60.0, false)], vec![at(120.0, true)]));
    let mut wide = at(120.0, true);
    if let Shape::Path(path) = &mut wide {
        glyphcraft_model::node_width::set(&mut path.nodes[0], Some([90.0, 90.0])).unwrap();
    }
    refusal(&with_s(vec![at(60.0, true)], vec![wide]));
}
