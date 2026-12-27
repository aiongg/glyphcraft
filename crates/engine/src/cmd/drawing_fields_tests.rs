//! Every measure a layer holds, under every command that changes a whole drawing: what each one
//! takes along ([`glyphcraft_model::drawing`]).

use std::sync::Arc;

use glyphcraft_model::plist::openstep::parse_value;
use glyphcraft_model::{
    Alignment, Anchor, Annotation, Background, Color, Component, Dimension, Family, Font, Guide, Hint, Hoi, HoiAxis, HoiCenter, HoiCurve,
    HoiDirection, HoiTiming, Image, Layer, LayerInfo, Path, Rare, Shadow, Shape, ShapeAttrs, Transform, hint_place, node_width,
};
use serde_json::{Value, json};

use glyphcraft_engine_base::Session;

fn hint(text: &str) -> Hint {
    Hint::new(Family::Glyphs, parse_value(text).unwrap())
}

fn image(x: f64, y: f64) -> Image {
    Image { transform: Transform::translate(x, y), ..Default::default() }
}

fn placed(x: f64, y: f64) -> Shape {
    let mut c = Component::new("B", x, y);
    c.info.alignment = Alignment::Disabled;
    c.info.attrs.stroke_width = Some(Dimension::Number(14.0));
    Shape::Component(c)
}

/// A rectangle from (`x`, `y`) whose first node has a curve of each kind and stroke widths of its own.
fn path(x: f64, y: f64) -> Path {
    let mut path = Path::rect(x, y, x + 200.0, y + 400.0);
    let node = &mut path.nodes[0];
    let curves = [
        ("wght", HoiCurve::Point { x: 40.0, y: 60.0 }),
        ("wdth", HoiCurve::Rotation { center: Some(HoiCenter::At { x: 30.0, y: 50.0 }), direction: Some(HoiDirection::Clockwise) }),
        ("opsz", HoiCurve::Timing(HoiTiming { lower_time: Some(0.5), lower_amplitude: Some(10.0), ..Default::default() })),
    ];
    node.info.hoi = Hoi(curves.map(|(axis, curve)| HoiAxis { axis: axis.into(), curve }).into());
    node_width::set(node, Some([12.0, 30.0])).unwrap();
    path
}

/// `A` with a value of its own in every field, `B` empty.
fn everything() -> Font {
    let mut font = Font::new("Everything");
    {
        let mut g = font.glyph_mut("A").unwrap();
        let l = &mut g.layers[0];
        let mut front = path(100.0, 20.0);
        front.info.attrs = ShapeAttrs {
            stroke_width: Some(Dimension::Number(10.0)),
            stroke_height: Some(Dimension::Expression("8".into())),
            shadow: Some(Shadow { blur: 4.0, color: Color::Rgba([0.0, 0.0, 0.0, 1.0]), offset: [6.0, -2.0] }),
            ..Default::default()
        };
        l.width = 600.0;
        l.shapes = vec![Shape::Path(front), placed(24.0, 40.0), Shape::Image(Box::new(image(22.0, 44.0)))];
        l.anchors = vec![Anchor::new("top", 150.0, 700.0)];
        let note = |x: f64, y: f64| Annotation {
            id: Default::default(),
            kind: "Text".into(),
            x,
            y,
            angle: 30.0,
            text: None,
            width: 36.0,
            extra: Default::default(),
        };
        l.info = Rare::new(LayerInfo {
            vert_width: Some(1000.0),
            vert_origin: Some(120.0),
            guides: vec![Guide { x: 50.0, y: 70.0, ..Default::default() }],
            hints: vec![hint("{place = (100, 80); type = Stem;}"), hint("{horizontal = 1; place = (20, 90); type = Stem;}")],
            annotations: vec![note(16.0, 26.0)],
            image: Some(image(28.0, 48.0)),
            background: Some(Background {
                shapes: vec![Shape::Path(path(6.0, 8.0)), placed(32.0, 34.0)],
                anchors: vec![Anchor::new("top", 10.0, 12.0)],
                guides: vec![Guide { x: 14.0, y: 18.0, ..Default::default() }],
                hints: vec![hint("{place = (102, 82); type = Stem;}")],
                annotations: vec![note(38.0, 42.0)],
                image: Some(image(46.0, 52.0)),
                ..Default::default()
            }),
            ..Default::default()
        });
    }
    font
}

type Measure = (&'static str, [f64; 2]);

/// The measures of the first node of the first path in `shapes`, and of the component after it.
fn drawn(names: [&'static str; 6], shapes: &[Shape]) -> Vec<Measure> {
    let (Shape::Path(p), Shape::Component(c)) = (&shapes[0], &shapes[1]) else { panic!("a path and a component") };
    let n = &p.nodes[0];
    let mut curves = n.info.hoi.0.clone();
    let mut at = |i: usize| curves[i].curve.position_mut().map(|(x, y)| [*x, *y]).unwrap();
    let (point, center) = (at(0), at(1));
    let HoiCurve::Timing(t) = &n.info.hoi.0[2].curve else { panic!("a timing") };
    let [.., dx, dy] = c.affine().as_coeffs();
    let values = [[n.x, n.y], point, center, [t.lower_amplitude.unwrap(), t.lower_time.unwrap()], node_width::get(n).unwrap(), [dx, dy]];
    names.into_iter().zip(values).collect()
}

fn measures(l: &Layer) -> Vec<Measure> {
    let (Shape::Path(p), Shape::Component(c), Shape::Image(shown)) = (&l.shapes[0], &l.shapes[1], &l.shapes[2]) else { panic!("three shapes") };
    let origin = |image: &Image| {
        let [.., dx, dy] = image.transform.affine().as_coeffs();
        [dx, dy]
    };
    let size = |d: &Option<Dimension>| d.as_ref().and_then(Dimension::number).unwrap();
    let stem = |h: &Hint| hint_place::get(h).map(|(position, width)| [position, width]).unwrap();
    let (a, i) = (&p.info.attrs, &l.info);
    let (shadow, b) = (a.shadow.unwrap(), i.background.as_ref().unwrap());
    let mut out =
        vec![("advance width", [l.width, 0.0]), ("advance height", [0.0, i.vert_width.unwrap()]), ("origin", [0.0, i.vert_origin.unwrap()])];
    out.extend(drawn(["node", "intermediate point", "rotation centre", "timing", "node widths", "component"], &l.shapes));
    out.extend([
        ("image among the shapes", origin(shown)),
        ("placed image", origin(i.image.as_ref().unwrap())),
        ("stroke", [size(&a.stroke_width), size(&a.stroke_height)]),
        ("component's stroke", [size(&c.info.attrs.stroke_width), 0.0]),
        ("shadow blur", [shadow.blur, 0.0]),
        ("shadow offset", shadow.offset),
        ("anchor", [l.anchors[0].x, l.anchors[0].y]),
        ("guide", [i.guides[0].x, i.guides[0].y]),
        ("upright stem", stem(&i.hints[0])),
        ("level stem", stem(&i.hints[1])),
        ("annotation", [i.annotations[0].x, i.annotations[0].y]),
        ("annotation width", [i.annotations[0].width, 0.0]),
        ("annotation angle", [i.annotations[0].angle, 0.0]),
    ]);
    let behind = ["back node", "back intermediate point", "back rotation centre", "back timing", "back node widths", "back component"];
    out.extend(drawn(behind, &b.shapes));
    out.extend([
        ("back anchor", [b.anchors[0].x, b.anchors[0].y]),
        ("back guide", [b.guides[0].x, b.guides[0].y]),
        ("back stem", stem(&b.hints[0])),
        ("back annotation", [b.annotations[0].x, b.annotations[0].y]),
        ("back image", origin(b.image.as_ref().unwrap())),
    ]);
    out
}

fn session(font: &Font) -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |f| {
        *f = font.clone();
        Ok(())
    })
    .unwrap();
    s
}

/// `font` after `command`.
fn after(font: &Font, command: &str, params: Value) -> Font {
    let mut s = session(font);
    s.execute(command, &params).unwrap_or_else(|e| panic!("{command}: {e}"));
    s.font().unwrap().clone()
}

/// `font` with the `transformations` filter of a UFO's filter list applied to `A`, as an export does.
fn filtered(font: &Font) -> Font {
    let mut font = font.clone();
    let list = parse_value("({name = transformations; kwargs = {ScaleX = 50; ScaleY = 50;}; include = (A);})").unwrap();
    Arc::make_mut(&mut font.info).user_data.0.insert("com.github.googlei18n.ufo2ft.filters", list);
    glyphcraft_compile::source_filters::apply(&font, &mut Vec::new()).unwrap().into_owned()
}

/// `font` after `font.transform` halved `A` in a file.
fn transformed_file(font: &Font) -> Font {
    let dir = std::env::temp_dir().join(format!("glyphcraft-drawing-fields-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (input, output) = (dir.join("in.glyphcraft"), dir.join("out.glyphcraft"));
    crate::io::save(font, &input, crate::io::SaveFormat::Native).unwrap();
    Session::new().execute("font.transform", &json!({"font": input, "output": output, "scale": 0.5, "glyphs": ["A"]})).unwrap();
    let (out, _) = crate::io::open(&output, None).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn every_command_takes_along_what_belongs_to_the_drawing() {
    let font = everything();
    // `h` halved, `s` moved sideways, `-` kept.
    let commands = [
        after(&font, "transform.scale", json!({"glyph": "A", "x": 50, "origin": [0, 0]})),
        after(&font, "path.transformations", json!({"glyphs": ["A"], "string": "Transformations;ScaleX:50;ScaleY:50;Origin:4;"})),
        filtered(&font),
        transformed_file(&font),
        after(&font, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 500})),
        after(&font, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 150})),
    ];
    let expected = [
        ("advance width", "-hhhhs"),
        ("advance height", "-hh-h-"),
        ("origin", "----h-"),
        ("node", "hhhhhs"),
        ("intermediate point", "hhhhhs"),
        ("rotation centre", "hhhhhs"),
        ("timing", "------"),
        ("node widths", "----h-"),
        ("component", "hhhhhs"),
        ("image among the shapes", "hh--hs"),
        ("placed image", "----hs"),
        ("stroke", "----h-"),
        ("component's stroke", "----h-"),
        ("shadow blur", "----h-"),
        ("shadow offset", "----h-"),
        ("anchor", "hhhhhs"),
        ("guide", "---hhs"),
        ("upright stem", "hhhhhs"),
        ("level stem", "hhhhh-"),
        ("annotation", "---hhs"),
        ("annotation width", "----h-"),
        ("annotation angle", "------"),
        ("back node", "---hhs"),
        ("back intermediate point", "---hhs"),
        ("back rotation centre", "---hhs"),
        ("back timing", "------"),
        ("back node widths", "----h-"),
        ("back component", "---hhs"),
        ("back anchor", "---hhs"),
        ("back guide", "---hhs"),
        ("back stem", "---hhs"),
        ("back annotation", "---hhs"),
        ("back image", "----hs"),
    ];
    let before = measures(&font.glyph("A").unwrap().layers[0]);
    assert_eq!(before.iter().map(|(name, _)| *name).collect::<Vec<_>>(), expected.map(|(name, _)| name));
    for (column, changed) in commands.iter().enumerate() {
        let layer = &changed.glyph("A").unwrap().layers[0];
        let moved = layer.width - 600.0;
        for (((name, old), (_, new)), (_, how)) in before.iter().zip(measures(layer)).zip(&expected) {
            let want = match how.as_bytes()[column] {
                b'h' => old.map(|v| v / 2.0),
                b's' => [old[0] + moved, old[1]],
                _ => *old,
            };
            assert!(
                (new[0] - want[0]).abs() < 1e-6 && (new[1] - want[1]).abs() < 1e-6,
                "command {column}, {name}: {old:?} became {new:?}, not {want:?}"
            );
        }
        assert!(column != 5 || moved != 0.0, "the sidebearing changed");
    }
    // Text stays text.
    let Shape::Path(p) = &commands[4].glyph("A").unwrap().layers[0].shapes[0] else { panic!("a path") };
    assert_eq!(p.info.attrs.stroke_height, Some(Dimension::Expression("4".into())));
}

/// The curves and the hints of `A`.
fn kept(font: &Font) -> (Vec<HoiCurve>, Vec<Option<(f64, f64)>>) {
    let l = &font.glyph("A").unwrap().layers[0];
    let Shape::Path(p) = &l.shapes[0] else { panic!("a path") };
    (p.nodes[0].info.hoi.0.iter().map(|a| a.curve.clone()).collect(), l.info.hints.iter().map(hint_place::get).collect())
}

#[test]
fn a_mirror_and_a_slant_change_what_a_drawing_says_about_its_sides() {
    let font = everything();
    let (curves, hints) = kept(&after(&font, "transform.mirrorHorizontal", json!({"glyph": "A", "origin": [300, 0]})));
    assert_eq!(curves[0], HoiCurve::Point { x: 560.0, y: 60.0 });
    let center = Some(HoiCenter::At { x: 570.0, y: 50.0 });
    assert_eq!(curves[1], HoiCurve::Rotation { center, direction: Some(HoiDirection::CounterClockwise) });
    assert!(matches!(&curves[2], HoiCurve::Timing(t) if t.lower_amplitude == Some(-10.0) && t.lower_time == Some(0.5)));
    assert_eq!(hints, [Some((420.0, 80.0)), Some((20.0, 90.0))]);
    // A slanted stem is no longer upright.
    let (_, hints) = kept(&after(&font, "transform.slantRight", json!({"glyph": "A", "angle": 10, "origin": [0, 0]})));
    assert_eq!(hints, [Some((20.0, 90.0))]);
}

#[test]
fn part_of_a_drawing_takes_its_own_curves_and_no_stored_hint() {
    let font = everything();
    let one = |node: usize| kept(&after(&font, "transform.scale", json!({"glyph": "A", "points": [[0, node]], "x": 50, "origin": [0, 0]})));
    let whole = kept(&font);
    let (curves, hints) = one(0);
    assert_eq!((&curves[0], &hints), (&HoiCurve::Point { x: 20.0, y: 30.0 }, &whole.1));
    assert_eq!(one(2), whole, "another node");
}

#[test]
fn a_dragged_drawing_takes_its_curves_and_stored_hints_along() {
    let font = everything();
    let moved = |what: Value| {
        let mut params = json!({"glyph": "A", "dx": 10, "dy": 4});
        params.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
        kept(&after(&font, "selection.move", params))
    };
    let point = HoiCurve::Point { x: 50.0, y: 64.0 };
    let (curves, hints) = moved(json!({"shapes": [0]}));
    assert_eq!((&curves[0], hints), (&point, vec![Some((110.0, 80.0)), Some((24.0, 90.0))]));
    let (curves, hints) = moved(json!({"points": [[0, 0]]}));
    assert_eq!((&curves[0], hints), (&point, kept(&font).1), "one node of it");
}
