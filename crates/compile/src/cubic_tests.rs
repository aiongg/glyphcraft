#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_model::{Font, Node, NodeKind, Path, Shape};
use skrifa::FontRef;
use skrifa::raw::TableProvider;

use super::*;
use crate::outline::CurveMode;
use crate::{Compiled, Options, compile_ttf};

/// The points of a `glyf` entry as (x, y, flag bits 0, 6 and 7), with the bytes it takes.
fn decode(bytes: &[u8]) -> (Vec<(i32, i32, u8)>, usize) {
    let contours = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
    let ends = 10 + 2 * contours;
    let count = usize::from(u16::from_be_bytes([bytes[ends - 2], bytes[ends - 1]])) + 1;
    let mut at = ends + 2 + usize::from(u16::from_be_bytes([bytes[ends], bytes[ends + 1]]));
    let mut flags = Vec::new();
    while flags.len() < count {
        let flag = bytes[at];
        at += 1;
        let mut times = 1;
        if flag & REPEAT != 0 {
            times += usize::from(bytes[at]);
            at += 1;
        }
        flags.extend(std::iter::repeat_n(flag, times));
    }
    assert_eq!(flags.len(), count, "a repeat runs past the last point");
    let mut read = |short: u8, same: u8| -> Vec<i32> {
        let mut v = 0;
        flags
            .iter()
            .map(|f| {
                v += match (f & short != 0, f & same != 0) {
                    (true, positive) => {
                        at += 1;
                        let size = i32::from(bytes[at - 1]);
                        if positive { size } else { -size }
                    }
                    (false, true) => 0,
                    (false, false) => {
                        at += 2;
                        i32::from(i16::from_be_bytes([bytes[at - 2], bytes[at - 1]]))
                    }
                };
                v
            })
            .collect()
    };
    let (xs, ys) = (read(X_SHORT, X_SAME_OR_POSITIVE), read(Y_SHORT, Y_SAME_OR_POSITIVE));
    (xs.into_iter().zip(ys).zip(&flags).map(|((x, y), f)| (x, y, f & (ON_CURVE | OVERLAP | CUBIC))).collect(), at)
}

/// The points of glyph `name`, as [`decode`] gives them.
fn points(out: &Compiled, name: &str) -> Vec<(i32, i32, u8)> {
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = out.glyph_order.iter().position(|g| g == name).unwrap();
    let loca = font.loca(None).unwrap();
    let at = |i: usize| loca.get_raw(i).unwrap() as usize;
    decode(&font.table_data(skrifa::Tag::new(b"glyf")).unwrap().as_bytes()[at(gid)..at(gid + 1)]).0
}

fn data_format(out: &Compiled) -> i16 {
    FontRef::new(&out.bytes).unwrap().head().unwrap().glyph_data_format()
}

fn options(curves: CurveMode) -> Options {
    Options { remove_overlap: false, skip_features: true, keep_direction: true, curves, ..Options::default() }
}

fn font(nodes: &[(f64, f64, NodeKind)]) -> Font {
    let mut f = Font::new("Cubic Sans");
    let nodes = nodes.iter().map(|&(x, y, kind)| Node::new(x, y, kind)).collect();
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::new(true, nodes)));
    f
}

use NodeKind::{Curve, Line, OffCurve};

/// Two arcs that meet at (600, 0), halfway between their handles.
const ARCS: [(f64, f64, NodeKind); 7] = [
    (0.0, 0.0, Line),
    (200.0, 200.0, OffCurve),
    (400.0, 200.0, OffCurve),
    (600.0, 0.0, Curve),
    (800.0, -200.0, OffCurve),
    (1000.0, -200.0, OffCurve),
    (1200.0, 0.0, Curve),
];

#[test]
fn an_entry_holds_every_kind_of_step_between_points() {
    // Steps of 0, up to 255, past 255 and negative ones; three equal flags in a row; one cubic
    // pair; an odd number of coordinate bytes.
    let places =
        [(0, 0, true), (10, 0, true), (20, 0, true), (30, 0, true), (30, 255, false), (30, 600, false), (-500, 600, true), (-501, 345, false)];
    let glyph = SimpleGlyph {
        contours: vec![
            places[..4].iter().map(|&(x, y, on)| CurvePoint::new(x, y, on)).collect::<Vec<_>>().into(),
            places[4..].iter().map(|&(x, y, on)| CurvePoint::new(x, y, on)).collect::<Vec<_>>().into(),
        ],
        overlaps: true,
        instructions: vec![0x4F, 0x4F, 0x4F],
        ..SimpleGlyph::default()
    };
    let cubic = vec![false, false, false, false, true, true, false, false];
    let Encoded(bytes) = CubicGlyph { glyph: glyph.clone(), cubic: cubic.clone() }.encode().unwrap();
    let (read, used) = decode(&bytes);
    let want: Vec<(i32, i32, u8)> = places
        .iter()
        .zip(&cubic)
        .enumerate()
        .map(|(i, (&(x, y, on), &c))| {
            let flag = (u8::from(on) * ON_CURVE) | (u8::from(c) * CUBIC) | (u8::from(i == 0) * OVERLAP);
            (i32::from(x), i32::from(y), flag)
        })
        .collect();
    assert_eq!(read, want);
    assert!(bytes.len().is_multiple_of(2) && bytes.len() - used <= 1, "{} bytes, {used} used", bytes.len());

    let far = SimpleGlyph { contours: vec![vec![CurvePoint::new(-20_000, 0, true), CurvePoint::new(20_000, 0, true)].into()], ..glyph };
    assert!(CubicGlyph { glyph: far, cubic: vec![false, false] }.encode().unwrap_err().contains("too far apart"));
}

#[test]
fn long_runs_of_one_flag_are_split() {
    let points: Vec<CurvePoint> = (0..600).map(|i| CurvePoint::new(i, 0, true)).collect();
    let glyph = SimpleGlyph { contours: vec![points.into()], ..SimpleGlyph::default() };
    let Encoded(bytes) = CubicGlyph { glyph, cubic: vec![false; 600] }.encode().unwrap();
    let (read, _) = decode(&bytes);
    assert_eq!((read.len(), read[599]), (600, (599, 0, ON_CURVE)));
}

#[test]
fn keep_cubic_writes_the_source_curves_and_says_so() {
    let f = font(&ARCS);
    let out = compile_ttf(&f, &options(CurveMode::KeepCubic)).unwrap();
    // The node at (600, 0) is implied by the handles around it.
    let want = [(0, 0, 1), (200, 200, CUBIC), (400, 200, CUBIC), (800, -200, CUBIC), (1000, -200, CUBIC), (1200, 0, 1)];
    assert_eq!(points(&out, "A"), want);
    assert_eq!(data_format(&out), 1);
    let warned = |out: &Compiled| out.warnings.iter().filter(|w| w.contains("glyphDataFormat 1")).count();
    assert_eq!(warned(&out), 1, "{:?}", out.warnings);

    let nodes = compile_ttf(&f, &Options { drop_implied_on_curves: false, ..options(CurveMode::KeepCubic) }).unwrap();
    assert_eq!(points(&nodes, "A").len(), 7, "every node is kept when asked");
    let reversed = compile_ttf(&f, &Options { keep_direction: false, ..options(CurveMode::KeepCubic) }).unwrap();
    let place = |p: (i32, i32, u8)| points(&reversed, "A").iter().position(|q| *q == p).unwrap();
    assert!(place((1000, -200, CUBIC)) < place((200, 200, CUBIC)), "TrueType direction");

    let converted = compile_ttf(&f, &options(CurveMode::Cu2Qu)).unwrap();
    assert!(points(&converted, "A").iter().all(|p| p.2 & CUBIC == 0));
    assert_eq!((data_format(&converted), warned(&converted)), (0, 0));
}

#[test]
fn mixed_keeps_only_the_curves_that_need_more_than_one_quadratic() {
    // A bump one quadratic curve fits exactly (its handles are two thirds of the way to (300, 30)),
    // then an S curve none fits.
    let f = font(&[
        (0.0, 0.0, Line),
        (200.0, 20.0, OffCurve),
        (400.0, 20.0, OffCurve),
        (600.0, 0.0, Curve),
        (600.0, 700.0, Line),
        (400.0, 900.0, OffCurve),
        (200.0, 100.0, OffCurve),
        (0.0, 700.0, Curve),
    ]);
    let out = compile_ttf(&f, &options(CurveMode::Mixed)).unwrap();
    let want = [(0, 0, 1), (300, 30, 0), (600, 0, 1), (600, 700, 1), (400, 900, CUBIC), (200, 100, CUBIC), (0, 700, 1)];
    assert_eq!(points(&out, "A"), want);
    assert_eq!(data_format(&out), 1);

    // Without a curve that stays cubic the font is an ordinary one.
    let quadratic =
        compile_ttf(&font(&[(0.0, 0.0, Line), (200.0, 20.0, OffCurve), (400.0, 20.0, OffCurve), (600.0, 0.0, Curve)]), &options(CurveMode::Mixed));
    let quadratic = quadratic.unwrap();
    assert_eq!((points(&quadratic, "A").len(), data_format(&quadratic)), (3, 0));
}

/// Every node of the ring is implied by its handles; the first stays, since no reader takes a
/// contour that starts with a cubic control point.
#[test]
fn a_contour_never_starts_with_a_cubic_control_point() {
    let mut ring = BezPath::new();
    ring.move_to((100.0, 0.0));
    ring.curve_to((160.0, 0.0), (200.0, 40.0), (200.0, 100.0));
    ring.curve_to((200.0, 160.0), (160.0, 200.0), (100.0, 200.0));
    ring.curve_to((40.0, 200.0), (0.0, 160.0), (0.0, 100.0));
    ring.curve_to((0.0, 40.0), (40.0, 0.0), (100.0, 0.0));
    ring.close_path();
    let glyph = cubic_glyphs(std::slice::from_ref(&ring), &[]).unwrap().pop().unwrap();
    assert_eq!(glyph.cubic, [vec![false], vec![true; 8]].concat());

    // A node implied in one source only stays in both.
    let mut other = BezPath::new();
    other.extend(ring.elements().iter().map(|el| match *el {
        PathEl::CurveTo(a, b, p) if p == Point::new(200.0, 100.0) => PathEl::CurveTo(a, Point::new(b.x, 10.0), p),
        el => el,
    }));
    let both = cubic_glyphs(&[ring.clone(), other], &[]).unwrap();
    assert_eq!(both.iter().map(|g| g.cubic.len()).collect::<Vec<_>>(), [10, 10]);
    assert!(cubic_glyphs(&[ring, BezPath::new()], &[]).is_none(), "sources with other segments");
}
