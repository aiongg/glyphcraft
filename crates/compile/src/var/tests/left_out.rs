//! A glyph with left-out drawings is drawn in a variable font as in the static ones (`glyph.setSourceActive`), also past the
//! last drawing it uses.

use glyphcraft_interp::sources::set_inactive;
use glyphcraft_model::corner::CornerHint;
use glyphcraft_model::{Alignment, Anchor, AxisRule, Family, Target};

use super::*;
use crate::var::interpolatable::{compile_masters, master_sources};

/// A master: its id and name, its place and how wide its `a` is.
type Drawn<'a> = (&'a str, &'a [f64], f64);

/// `a`, a rectangle; `c`, `a` one and a half times as large, which is decomposed; `d`, `a` moved, which stays a component.
/// The first master is the origin.
fn font(tags: &[&str], masters: &[Drawn]) -> Font {
    let mut f = Font::new("Left Out");
    f.axes = tags.iter().map(|t| Axis { name: (*t).into(), tag: (*t).into(), ..Axis::default() }).collect::<Vec<_>>().into();
    let master = |(id, at, _): &Drawn| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(at.to_vec()), ..Master::default() };
    f.masters = Arc::new(masters.iter().map(master).collect());
    let layers = |shape: &dyn Fn(f64) -> Shape| -> Vec<Layer> { masters.iter().map(|(id, _, w)| layer(id, w + 200.0, vec![shape(*w)])).collect() };
    let glyphs = vec![
        glyph("a", 0x61, layers(&rect)),
        glyph("c", 0x63, layers(&|_| scaled("a", 1.5))),
        glyph("d", 0x64, layers(&|w| Shape::Component(Component::new("a", w / 10.0, 0.0)))),
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

fn leave_out(f: &mut Font, layers: &[&str]) {
    for layer in f.glyph_mut("a").unwrap().layers.iter_mut().filter(|l| layers.contains(&l.id.as_str())) {
        set_inactive(layer, true);
    }
}

/// The right side of the outline of `name` and its advance.
fn width(compiled: &crate::Compiled, name: &str, coords: &[(&str, f32)]) -> (f32, f32) {
    let font = FontRef::new(&compiled.bytes).unwrap();
    let gid = GlyphId::new(compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let location = font.axes().location(coords.iter().copied());
    let mut pen = Bounds::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    (pen.0.unwrap().2, font.glyph_metrics(Size::unscaled(), &location).advance_width(gid).unwrap())
}

/// Compares both kinds of variable font with a static font at each of `places`. `names` are the glyph in the variable font
/// and in the static one.
fn assert_as_static(f: &Font, places: &[&[f64]], names: &[(&str, &str)], what: &str) {
    let mut with_styles = f.clone();
    let style = |at: &&[f64]| Instance { name: format!("At {at:?}"), location: PerAxis::as_read(at.to_vec()), ..Instance::default() };
    with_styles.instances = Arc::new(places.iter().map(style).collect());
    let variable = [VarFlavour::TrueType, VarFlavour::Cff2].map(|flavour| {
        let options = VariableOptions { flavour, ..VariableOptions::default() };
        compile_variable(f, None, &Options::default(), &options).unwrap().compiled
    });
    for (i, place) in places.iter().enumerate() {
        let single = crate::compile(&with_styles, &Target::Instance(i), Flavour::TrueType, &Options::default()).unwrap();
        let coords: Vec<(&str, f32)> = f.axes.iter().zip(place.iter()).map(|(a, v)| (a.tag.as_str(), *v as f32)).collect();
        for (name, static_name) in names {
            let want = width(&single, static_name, &[]);
            for (compiled, kind) in variable.iter().zip(["glyf", "CFF2"]) {
                let got = width(compiled, name, &coords);
                // A static font rounds `a` before `c` is made one and a half times as large.
                let room = if *name == "c" { 2.5 } else { 1.5 };
                let close = (got.0 - want.0).abs() <= room && (got.1 - want.1).abs() <= 1.5;
                assert!(close, "{what}: `{name}` at {place:?} in {kind} is {got:?}, the static font has {want:?}");
            }
        }
    }
}

const ALL: [(&str, &str); 3] = [("a", "a"), ("c", "c"), ("d", "d")];

#[test]
fn one_axis_goes_on_past_the_last_used_drawing_at_both_ends() {
    // The origin stands between the others.
    let masters: [Drawn; 4] = [("Book", &[400.0], 200.0), ("Thin", &[100.0], 100.0), ("Bold", &[700.0], 260.0), ("Black", &[900.0], 500.0)];
    let places: [&[f64]; 7] = [&[100.0], &[250.0], &[400.0], &[550.0], &[700.0], &[800.0], &[900.0]];
    for left_out in [&["Black"][..], &["Thin"], &["Bold"], &["Bold", "Black"], &["Thin", "Black"], &["Thin", "Bold", "Black"]] {
        let mut f = font(&["wght"], &masters);
        leave_out(&mut f, left_out);
        assert_as_static(&f, &places, &ALL, &format!("without {left_out:?}"));
    }

    // Bold goes on from Book to Black: 60 more for 300 units, so 40 more for the last 200.
    let mut f = font(&["wght"], &masters);
    leave_out(&mut f, &["Black"]);
    assert_eq!(width(&build(&f, None).compiled, "a", &[("wght", 900.0)]), (300.0, 500.0));

    // An intermediate drawing is the last used one, and one at the end is left out too.
    let brace = |id: &str, at: f64, w: f64| {
        let mut l = layer("Black", w + 200.0, vec![rect(w)]);
        l.id = id.into();
        l.info.attrs.coordinates = PerAxis::as_read(vec![Some(at)]);
        l
    };
    f.glyph_mut("a").unwrap().layers.extend([brace("used", 800.0, 350.0), brace("other", 850.0, 900.0)]);
    leave_out(&mut f, &["other"]);
    assert_as_static(&f, &places, &ALL, "an intermediate drawing before the end");
}

#[test]
fn two_axes_go_on_past_the_last_used_drawing_where_no_master_stands() {
    let masters: [Drawn; 6] = [
        ("Light", &[100.0, 100.0], 100.0),
        ("Medium", &[400.0, 100.0], 200.0),
        ("Black", &[900.0, 100.0], 700.0),
        ("Light Wide", &[100.0, 200.0], 180.0),
        ("Medium Wide", &[400.0, 200.0], 330.0),
        ("Black Wide", &[900.0, 200.0], 900.0),
    ];
    let places: [&[f64]; 7] = [&[100.0, 200.0], &[400.0, 150.0], &[650.0, 100.0], &[650.0, 150.0], &[900.0, 100.0], &[900.0, 150.0], &[900.0, 200.0]];
    // Without the last master nothing is drawn at the far corner, where Medium Wide leads.
    for (masters, left_out) in [(&masters[..], &["Black", "Black Wide"][..]), (&masters[..5], &["Black"][..]), (&masters[..], &["Black Wide"][..])] {
        let mut f = font(&["wght", "wdth"], masters);
        leave_out(&mut f, left_out);
        assert_as_static(&f, &places, &ALL, &format!("{} masters without {left_out:?}", masters.len()));
    }
}

#[test]
fn an_alternate_shape_goes_on_from_its_own_drawings() {
    let masters: [Drawn; 3] = [("Light", &[100.0], 100.0), ("Medium", &[400.0], 200.0), ("Black", &[900.0], 700.0)];
    let places: [&[f64]; 4] = [&[600.0], &[700.0], &[800.0], &[900.0]];
    // The alternate drawing at Black is left out, or was never made.
    for drawn in [true, false] {
        let mut f = font(&["wght"], &masters);
        {
            let mut a = f.glyph_mut("a").unwrap();
            for (master, w) in [("Light", 20.0), ("Medium", 60.0), ("Black", 650.0)].into_iter().filter(|(m, _)| drawn || *m != "Black") {
                let mut l = layer(master, w + 200.0, vec![rect(w)]);
                l.id = format!("{master} alternate");
                l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
                a.layers.push(l);
            }
        }
        leave_out(&mut f, &["Black", "Black alternate"]);
        assert_as_static(&f, &places, &[("a.BRACKET.varAlt01", "a")], &format!("alternate drawing at Black: {drawn}"));
        assert_as_static(&f, &[&[250.0], &[590.0]], &[("a", "a")], "below the range");
    }
}

/// A curve is kept by the drawing before a span. Past the last used drawing a static font has no span, so nothing bends.
#[test]
fn a_curve_towards_a_left_out_drawing_does_not_bend() {
    let masters: [Drawn; 3] = [("Light", &[100.0], 100.0), ("Medium", &[400.0], 200.0), ("Black", &[900.0], 700.0)];
    let mut f = font(&["wght"], &masters);
    for l in &mut f.glyph_mut("a").unwrap().layers {
        for shape in &mut l.shapes {
            let Shape::Path(p) = shape else { continue };
            for n in p.nodes.iter_mut().filter(|n| n.x > 0.0) {
                let point = HoiCurve::Point { x: n.x + 150.0, y: n.y };
                n.info =
                    Rare::new(glyphcraft_model::NodeInfo { hoi: Hoi(vec![HoiAxis { axis: "wght".into(), curve: point }]), ..Default::default() });
            }
        }
    }
    leave_out(&mut f, &["Black"]);
    assert_as_static(&f, &[&[250.0], &[400.0], &[525.0], &[650.0], &[900.0]], &[("a", "a")], "curves");
}

/// The anchors of the left-out drawing do not count: the mark positions go on with the outline.
#[test]
fn interpolatable_masters_and_anchors_go_on_too() {
    let masters: [Drawn; 5] = [
        ("Light", &[100.0, 100.0], 100.0),
        ("Medium", &[400.0, 100.0], 200.0),
        ("Black", &[900.0, 100.0], 700.0),
        ("Light Wide", &[100.0, 200.0], 180.0),
        ("Medium Wide", &[400.0, 200.0], 330.0),
    ];
    let mut f = font(&["wght", "wdth"], &masters);
    for (l, x) in f.glyph_mut("a").unwrap().layers.iter_mut().zip([50.0, 80.0, 600.0, 90.0, 130.0]) {
        l.anchors.push(Anchor::new("top", x, 700.0));
    }
    leave_out(&mut f, &["Black"]);
    let fonts = compile_masters(&f, Flavour::TrueType, &Options::default()).unwrap();
    let black = fonts.iter().find(|m| m.source.master == "Black" && m.source.intermediate.is_none()).unwrap();
    // 100 more for 300 units, so 167 more for the last 500.
    assert_eq!(width(&black.compiled, "a", &[]), (367.0, 567.0));
    // The far corner has no master, so it is a font of its own, and the list made before the build has it too.
    assert_eq!(fonts.len(), 6);
    assert_eq!(fonts.iter().map(|m| m.source.clone()).collect::<Vec<_>>(), master_sources(&f).unwrap());

    let space = glyphcraft_interp::Designspace::new(&f).unwrap();
    let options = glyphcraft_interp::InterpOptions::default();
    let drawn = glyphcraft_interp::sources::with_inactive_interpolated(&f, &space, &options).unwrap().unwrap();
    let top = drawn.glyph("a").unwrap().layer("Black").unwrap().anchors[0].x;
    assert!((top - 130.0).abs() < 1e-6, "{top}");
}

/// The warnings about drawings that are missing or not in use: of the variable font, and of a static font at `place`.
fn said(f: &Font, place: &[f64]) -> [Vec<String>; 2] {
    let mut with_style = f.clone();
    with_style.instances = Arc::new(vec![Instance { name: "Here".into(), location: PerAxis::as_read(place.to_vec()), ..Instance::default() }]);
    let variable = build(f, None).compiled.warnings;
    let single = crate::compile(&with_style, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap().warnings;
    [variable, single].map(|all| all.into_iter().filter(|w| w.contains("for master") || w.contains("origin master")).collect())
}

/// Without a drawing at a master, both kinds of font draw the same there and halfway to the others, and neither goes back to the
/// default in silence.
#[test]
fn a_glyph_without_a_drawing_at_a_master_is_drawn_alike_and_named() {
    let one: [Drawn; 3] = [("Light", &[100.0], 100.0), ("Medium", &[400.0], 200.0), ("Bold", &[700.0], 500.0)];
    let two: [Drawn; 6] = [
        ("Light", &[100.0, 100.0], 100.0),
        ("Medium", &[400.0, 100.0], 200.0),
        ("Bold", &[700.0, 100.0], 500.0),
        ("Light Cond", &[100.0, 50.0], 60.0),
        ("Medium Cond", &[400.0, 50.0], 130.0),
        ("Bold Cond", &[700.0, 50.0], 300.0),
    ];
    let corners = [two[0], two[2], two[3], two[5]];
    let led = |master: &str| format!("1 glyph has no layer for master `{master}` and is drawn from its other masters: a");
    let as_light =
        |why: &str| format!("1 glyph has no {why} for master `Bold` and is drawn there as in `Light`, since no other drawing leads there: a");
    let (gone, not_used) = (Some(as_light("layer")), Some(as_light("drawing in use")));
    // What is said of a missing layer and of a drawing left out.
    let rows: [(&str, &[Drawn], &str, Option<String>, Option<String>); 9] = [
        ("one axis, end", &one, "Bold", Some(led("Bold")), None),
        ("one axis, middle", &one, "Medium", Some(led("Medium")), None),
        ("one axis, default", &one, "Light", None, None),
        ("two masters, end", &[one[0], one[2]], "Bold", gone.clone(), not_used.clone()),
        ("two axes, end, Bold Cond leads elsewhere", &two, "Bold", gone.clone(), not_used.clone()),
        ("two axes, corners only", &corners, "Bold", gone, not_used),
        ("two axes, far corner", &corners, "Bold Cond", Some(led("Bold Cond")), None),
        ("two axes, middle", &two, "Medium", Some(led("Medium")), None),
        ("two axes, default", &two, "Light", None, None),
    ];
    for (what, masters, master, of_missing, of_left_out) in rows {
        let axes = masters[0].1.len();
        let tags = &["wght", "wdth"][..axes];
        let place = masters.iter().find(|m| m.0 == master).unwrap().1;
        // Each master, and halfway between each two of them.
        let mut halfway: Vec<Vec<f64>> =
            masters.iter().flat_map(|a| masters.iter().map(|b| a.1.iter().zip(b.1).map(|(a, b)| f64::midpoint(*a, *b)).collect())).collect();
        halfway.sort_by(|a, b| a.partial_cmp(b).unwrap());
        halfway.dedup();
        let places: Vec<&[f64]> = halfway.iter().map(Vec::as_slice).collect();

        let whole = font(tags, masters);
        assert_eq!(said(&whole, place), [Vec::<String>::new(), Vec::new()], "{what}: nothing is missing");

        let mut f = whole.clone();
        leave_out(&mut f, &[master]);
        assert_as_static(&f, &places, &ALL, &format!("{what}, left out"));
        let expected: Vec<String> = of_left_out.into_iter().collect();
        assert_eq!(said(&f, place), [expected.clone(), expected], "{what}, left out");

        let mut f = whole;
        f.glyph_mut("a").unwrap().layers.retain(|l| l.id != master);
        if let Some(expected) = of_missing {
            assert_as_static(&f, &places, &ALL, &format!("{what}, missing"));
            assert_eq!(said(&f, place), [vec![expected.clone()], vec![expected]], "{what}, missing");
        } else {
            // Nothing can be interpolated without the default: the glyph is empty there, and both fonts say so.
            f.glyphs.remove("c");
            f.glyphs.remove("d");
            for warnings in said(&f, place) {
                assert!(warnings.iter().any(|w| w.contains("written empty, without a layer for master `Light`: a")), "{what}: {warnings:?}");
            }
        }
    }

    // A font made of a master itself has the shape a style there has, and names the glyph.
    let mut f = font(&["wght"], &one);
    leave_out(&mut f, &["Bold"]);
    let style = Instance { name: "Bold".into(), location: PerAxis::as_read(one[2].1.to_vec()), ..Instance::default() };
    f.instances = Arc::new(vec![style]);
    let [of_style, of_master] =
        [Target::Instance(0), Target::Master("Bold".into())].map(|t| crate::compile(&f, &t, Flavour::TrueType, &Options::default()).unwrap());
    assert_eq!(width(&of_master, "a", &[]), width(&of_style, "a", &[]));
    let named = "1 glyph has no drawing in use for master `Bold` and is drawn from its other masters: a";
    assert!(of_master.warnings.iter().any(|w| w == named), "{:?}", of_master.warnings);

    // A style on the way to Bold goes back too, and says so.
    let mut f = font(&["wght", "wdth"], &two);
    leave_out(&mut f, &["Bold"]);
    let back = "1 glyph has no drawing in use for master `Bold` and goes back towards the default, `Light`, since no other drawing leads there: a";
    assert_eq!(said(&f, &[550.0, 100.0])[1], [back]);
    assert!(said(&f, &[250.0, 100.0])[1].is_empty(), "before Medium nothing does");
}

/// A master that is a layer of a UFO has only the glyphs that need one: none is missing between two others. At the end of the
/// axis both kinds of font draw the glyph from its other masters. A glyph with one drawing does not change, as it was meant.
#[test]
fn a_sparse_master_at_the_end_of_an_axis_counts_as_any_other() {
    let masters: [Drawn; 3] = [("Light", &[100.0], 100.0), ("Medium", &[400.0], 200.0), ("Bold", &[700.0], 500.0)];
    let without = |masters: &[Drawn], master: &str| {
        let mut f = font(&["wght"], masters);
        for m in Arc::make_mut(&mut f.masters).iter_mut().filter(|m| m.id == master) {
            m.extra.insert(Family::Designspace, "layer", glyphcraft_model::plist::Value::String("extra".into()));
        }
        f.glyph_mut("a").unwrap().layers.retain(|l| l.id != master);
        f.glyphs.remove("c");
        f.glyphs.remove("d");
        assert_as_static(&f, &[&[250.0], &[400.0], &[550.0], &[700.0]], &[("a", "a")], master);
        said(&f, &[700.0])
    };
    assert_eq!(without(&masters, "Medium"), [Vec::<String>::new(), Vec::new()]);
    let led = "1 glyph has no layer for master `Bold` and is drawn from its other masters: a".to_string();
    assert_eq!(without(&masters, "Bold"), [vec![led.clone()], vec![led]]);
    assert_eq!(without(&[masters[0], masters[2]], "Bold"), [Vec::<String>::new(), Vec::new()]);
}

/// Each master of a discrete axis is looked at among those that interpolate with it: that the upright goes on to Bold
/// says nothing about the italic.
#[test]
fn a_sparse_master_is_past_the_drawings_of_its_own_slope() {
    let masters: [Drawn; 5] = [
        ("Light", &[100.0, 0.0], 100.0),
        ("Bold", &[700.0, 0.0], 500.0),
        ("Light Italic", &[100.0, 1.0], 120.0),
        ("Medium Italic", &[400.0, 1.0], 220.0),
        ("Bold Italic", &[700.0, 1.0], 520.0),
    ];
    let mut f = font(&["wght", "ital"], &masters);
    let axes = [("wght", vec![]), ("ital", vec![0.0, 1.0])];
    f.axes = axes.into_iter().map(|(t, values)| Axis { name: t.into(), tag: t.into(), values, ..Axis::default() }).collect::<Vec<_>>().into();
    for m in Arc::make_mut(&mut f.masters).iter_mut().filter(|m| m.id == "Bold Italic") {
        m.extra.insert(Family::Designspace, "layer", glyphcraft_model::plist::Value::String("extra".into()));
    }
    f.glyph_mut("a").unwrap().layers.retain(|l| l.id != "Bold Italic");
    let led = "1 glyph has no layer for master `Bold Italic` and is drawn from its other masters: a".to_string();
    assert_eq!(said(&f, &[700.0, 1.0])[1], [led]);
}

#[derive(Default)]
struct Points(Vec<(f32, f32)>);

impl OutlinePen for Points {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn quad_to(&mut self, _: f32, _: f32, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn close(&mut self) {}
}

/// A corner is fitted into every master before a style is interpolated, so one without a drawing at Bold is drawn there first:
/// otherwise the static fonts lose it at every weight, and the variable font has it.
#[test]
fn a_corner_without_a_drawing_at_a_master_is_in_both_kinds_of_font() {
    let masters: [Drawn; 3] = [("Light", &[100.0], 300.0), ("Medium", &[400.0], 400.0), ("Bold", &[700.0], 700.0)];
    let mut whole = font(&["wght"], &masters);
    whole.glyphs.remove("c");
    whole.glyphs.remove("d");
    for l in &mut whole.glyph_mut("a").unwrap().layers {
        l.info.hints.push(CornerHint::new("_corner.cut", 0, 1).to_hint());
    }
    let cut = |(master, size): (&str, f64)| {
        let nodes = [(0.0, size), (-size, size), (-size, 0.0), (25.0, 0.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        layer(master, 100.0, vec![Shape::Path(Path::new(false, nodes.to_vec()))])
    };
    let mut corner = Glyph::new("_corner.cut");
    corner.export = false;
    corner.layers = [("Light", 50.0), ("Medium", 60.0), ("Bold", 110.0)].map(cut).to_vec();
    whole.glyphs.push(corner);

    let points = |compiled: &crate::Compiled, coords: &[(&str, f32)]| -> Vec<(f32, f32)> {
        let font = FontRef::new(&compiled.bytes).unwrap();
        let gid = GlyphId::new(compiled.glyph_order.iter().position(|g| g == "a").unwrap() as u32);
        let location = font.axes().location(coords.iter().copied());
        let mut pen = Points::default();
        font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
        pen.0
    };
    let assert_alike = |f: &Font, what: &str| {
        let mut f = f.clone();
        let places = [100.0, 250.0, 400.0, 550.0, 700.0];
        let style = |at: f64| Instance { name: format!("At {at}"), location: PerAxis::as_read(vec![at]), ..Instance::default() };
        f.instances = Arc::new(places.map(style).to_vec());
        let variable = build(&f, None).compiled;
        for (i, at) in places.into_iter().enumerate() {
            let single = points(&crate::compile(&f, &Target::Instance(i), Flavour::TrueType, &Options::default()).unwrap(), &[]);
            let varied = points(&variable, &[("wght", at as f32)]);
            let all_in =
                |a: &[(f32, f32)], b: &[(f32, f32)]| a.iter().all(|p| b.iter().any(|q| (p.0 - q.0).abs() <= 1.5 && (p.1 - q.1).abs() <= 1.5));
            assert!(single.len() > 5, "{what}: the corner is in the static font at {at}: {single:?}");
            assert!(all_in(&single, &varied) && all_in(&varied, &single), "{what} at {at}: static {single:?}, variable {varied:?}");
        }
    };
    assert_alike(&whole, "whole");

    let mut f = whole.clone();
    f.glyph_mut("_corner.cut").unwrap().layers.retain(|l| l.id != "Bold");
    assert_alike(&f, "missing");
    let led = "1 glyph has no layer for master `Bold` and is drawn from its other masters: _corner.cut".to_string();
    assert_eq!(said(&f, &[700.0]), [vec![led.clone()], vec![led]]);

    let mut f = whole;
    for l in f.glyph_mut("_corner.cut").unwrap().layers.iter_mut().filter(|l| l.id == "Bold") {
        set_inactive(l, true);
    }
    assert_alike(&f, "left out");
}

/// What one glyph of a font looks like: the left and right side of what stands below 550, the left side of what stands above,
/// and the advance.
type Seen = (f64, f64, Option<f64>, f64);

fn seen(compiled: &crate::Compiled, name: &str, coords: &[(&str, f32)]) -> Seen {
    let font = FontRef::new(&compiled.bytes).unwrap();
    let gid = GlyphId::new(compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let location = font.axes().location(coords.iter().copied());
    let mut pen = Points::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    let left = |above: bool| pen.0.iter().filter(|p| (p.1 > 550.0) == above).map(|p| f64::from(p.0)).reduce(f64::min);
    let right = pen.0.iter().filter(|p| p.1 <= 550.0).map(|p| f64::from(p.0)).reduce(f64::max);
    (left(false).unwrap(), right.unwrap(), left(true), f64::from(font.glyph_metrics(Size::unscaled(), &location).advance_width(gid).unwrap()))
}

/// Compares the glyphs of a static font and of a variable one with `expected` at each place.
fn assert_seen(f: &Font, expected: &[(&str, &[(f64, Seen)])], what: &str) {
    let variable = build(f, None).compiled;
    for (name, places) in expected {
        for (at, want) in *places {
            let mut styled = f.clone();
            styled.instances = Arc::new(vec![Instance { name: "Here".into(), location: PerAxis::as_read(vec![*at]), ..Instance::default() }]);
            let single = crate::compile(&styled, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap();
            for (got, kind) in [(seen(&single, name, &[]), "static"), (seen(&variable, name, &[("wght", *at as f32)]), "variable")] {
                let near = |a: f64, b: f64| (a - b).abs() <= 1.5;
                let above = match (got.2, want.2) {
                    (Some(a), Some(b)) => near(a, b),
                    (a, b) => a == b,
                };
                assert!(
                    near(got.0, want.0) && near(got.1, want.1) && above && near(got.3, want.3),
                    "{what}: `{name}` at {at}, {kind}: {got:?}, not {want:?}"
                );
            }
        }
    }
}

/// `n` in Light, Medium and Bold, where its drawing is far off, and what follows it, stored as that drawing gave it:
/// - `nacute`, aligned, and `nacute.on`, aligned on `nacute`;
/// - `hand`, whose parts and width were set by hand;
/// - `h`, an outline whose left side is that of `n`, and `typed`, which has the same key and another left side in Bold.
fn followers() -> Font {
    let masters: [Drawn; 3] = [("Light", &[100.0], 0.0), ("Medium", &[400.0], 0.0), ("Bold", &[700.0], 0.0)];
    let mut f = font(&["wght"], &masters);
    let block = |x: f64, y: f64, w: f64, h: f64| Shape::Path(Path::rect(x, y, x + w, y + h));
    let part = |base: &str, x: f64| Shape::Component(Component::new(base, x, 0.0));
    let by_hand = |base: &str, x: f64| {
        let mut c = Component::new(base, x, 0.0);
        c.info.alignment = Alignment::Disabled;
        Shape::Component(c)
    };
    let three = |make: &dyn Fn(usize) -> (f64, Vec<Shape>)| -> Vec<Layer> {
        ["Light", "Medium", "Bold"].iter().enumerate().map(|(i, id)| layer(id, make(i).0, make(i).1)).collect()
    };
    let anchored = |mut layers: Vec<Layer>, name: &str, at: [f64; 3]| {
        for (l, x) in layers.iter_mut().zip(at) {
            l.anchors.push(Anchor::new(name, x, 500.0));
        }
        layers
    };
    // The first two lead to a left side of 60, a right side of 440, an advance of 500 and `top` at 260 in Bold.
    let n = three(&|i| {
        [(400.0, vec![block(40.0, 0.0, 320.0, 500.0)]), (450.0, vec![block(50.0, 0.0, 350.0, 500.0)]), (900.0, vec![block(100.0, 0.0, 700.0, 500.0)])]
            [i]
            .clone()
    });
    let acute = three(&|i| (200.0, vec![block(0.0, 600.0, [100.0, 110.0, 120.0][i], 100.0)]));
    let nacute = three(&|i| ([400.0, 450.0, 900.0][i], vec![part("n", 0.0), part("acutecomb", [150.0, 175.0, 390.0][i])]));
    let on = three(&|i| ([400.0, 450.0, 900.0][i], vec![part("nacute", 0.0)]));
    let hand = three(&|i| ([500.0, 600.0, 1000.0][i], vec![by_hand("n", [30.0, 35.0, 70.0][i]), by_hand("acutecomb", [300.0, 310.0, 400.0][i])]));
    let keyed = |bold: f64| three(&|i| ([380.0, 430.0, 500.0][i], vec![block([40.0, 50.0, bold][i], 0.0, [300.0, 320.0, 300.0][i], 500.0)]));
    let mut glyphs = vec![
        glyph("n", 0x6E, anchored(n, "top", [200.0, 230.0, 450.0])),
        glyph("acutecomb", 0x301, anchored(acute, "_top", [50.0, 55.0, 60.0])),
        glyph("nacute", 0x144, nacute),
        glyph("nacute.on", 0xE001, on),
        glyph("hand", 0xE002, hand),
        glyph("h", 0x68, keyed(100.0)),
        glyph("typed", 0xE003, keyed(90.0)),
    ];
    for g in glyphs.iter_mut().filter(|g| ["h", "typed"].contains(&g.name.as_str())) {
        g.info.metrics_keys.left = Some("=n".into());
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

/// What is built on a left-out drawing, or on one that was never made, has the width and the places the finished base gives,
/// at the master and on the way to it. What was set by hand stays.
#[test]
fn what_is_built_on_a_left_out_drawing_follows_the_finished_one() {
    let built: [(f64, Seen); 4] = [
        (250.0, (45.0, 380.0, Some(162.5), 425.0)),
        (400.0, (50.0, 400.0, Some(175.0), 450.0)),
        (550.0, (55.0, 420.0, Some(187.5), 475.0)),
        (700.0, (60.0, 440.0, Some(200.0), 500.0)),
    ];
    let n = built.map(|(at, seen)| (at, (seen.0, seen.1, None, seen.3)));
    let hand: [(f64, Seen); 2] = [(550.0, (107.5, 472.5, Some(355.0), 800.0)), (700.0, (130.0, 510.0, Some(400.0), 1000.0))];
    let typed: [(f64, Seen); 2] = [(550.0, (70.0, 380.0, None, 465.0)), (700.0, (90.0, 390.0, None, 500.0))];
    let linked: [(f64, Seen); 2] = [(550.0, (55.0, 365.0, None, 445.0)), (700.0, (60.0, 360.0, None, 460.0))];
    // Without a layer of `n` the key had no value in Bold, so what stands there stays.
    let unlinked: [(f64, Seen); 2] = [(550.0, (75.0, 385.0, None, 465.0)), (700.0, (100.0, 400.0, None, 500.0))];

    for (what, h) in [("left out", &linked), ("missing", &unlinked)] {
        let mut f = followers();
        if what == "missing" {
            f.glyph_mut("n").unwrap().layers.retain(|l| l.id != "Bold");
        } else {
            set_inactive(&mut f.glyph_mut("n").unwrap().layers[2], true);
        }
        let expected: [(&str, &[(f64, Seen)]); 6] =
            [("n", &n), ("nacute", &built), ("nacute.on", &built), ("hand", &hand), ("typed", &typed), ("h", h)];
        assert_seen(&f, &expected, what);
    }
}

/// Medium of `nacute` is not as alignment places it. Nothing is left out there, so it stays.
#[test]
fn a_stale_composite_at_another_master_stays() {
    let mut f = followers();
    set_inactive(&mut f.glyph_mut("n").unwrap().layers[2], true);
    {
        let mut nacute = f.glyph_mut("nacute").unwrap();
        nacute.layers[1].width = 600.0;
        nacute.layers[1].shapes[1] = Shape::Component(Component::new("acutecomb", 300.0, 0.0));
    }
    let nacute: [(f64, Seen); 3] =
        [(400.0, (50.0, 400.0, Some(300.0), 600.0)), (550.0, (55.0, 420.0, Some(250.0), 550.0)), (700.0, (60.0, 440.0, Some(200.0), 500.0))];
    assert_seen(&f, &[("nacute", &nacute)], "stale Medium");
}

/// A key can name the master it reads. Then the side follows the drawing of that master in every other one too.
#[test]
fn a_key_that_names_a_master_follows_in_every_master() {
    let mut f = followers();
    set_inactive(&mut f.glyph_mut("n").unwrap().layers[2], true);
    {
        let mut h = f.glyph_mut("h").unwrap();
        h.info.metrics_keys.left = Some("=n@Bold".into());
        for (l, (width, advance)) in h.layers.iter_mut().zip([(300.0, 440.0), (320.0, 490.0), (300.0, 500.0)]) {
            l.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 100.0 + width, 500.0))];
            l.width = advance;
        }
    }
    let h: [(f64, Seen); 4] = [
        (100.0, (60.0, 360.0, None, 400.0)),
        (400.0, (60.0, 380.0, None, 450.0)),
        (550.0, (60.0, 370.0, None, 455.0)),
        (700.0, (60.0, 360.0, None, 460.0)),
    ];
    assert_seen(&f, &[("h", &h)], "=n@Bold");
}
