//! A shared shape made of what is drawn (`cornerComponent.fromSelection`, `capComponent.fromSelection`): the shape, where it
//! hangs, and that the glyph looks as before in every layer. The two masters have other stems and other serifs, so that a value
//! taken from the wrong one shows.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_hinting::{Edge, ps_hints};
use glyphcraft_model::attach::{cap_hint, fit_layer};
use glyphcraft_model::corner::{CornerHint, corner_hint};
use glyphcraft_model::{Component, Font, Glyph, Hoi, HoiAxis, HoiCurve, Layer, MAX_LAYER_HINTS, Master, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_testkit::{snapshot, temp_dir};
use serde_json::{Value, json};

const CORNER: &str = "cornerComponent.fromSelection";
const CAP: &str = "capComponent.fromSelection";
/// What a drawing would become.
pub(super) const ASK: &str = "glyph.shapeFromSelection";

/// The measures of a master: the width of a stem, and how far a serif reaches and how high it is.
#[derive(Clone, Copy)]
pub(super) struct M {
    pub(super) w: f64,
    pub(super) reach: f64,
    pub(super) high: f64,
}

pub(super) const MASTERS: [(&str, M); 2] = [("light", M { w: 80.0, reach: 40.0, high: 60.0 }), ("bold", M { w: 160.0, reach: 55.0, high: 85.0 })];

pub(super) type Drawn = fn(M) -> Vec<Shape>;

pub(super) fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

pub(super) fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

pub(super) fn lines(points: &[(f64, f64)]) -> Vec<Shape> {
    vec![Shape::Path(Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))]
}

/// Points, with an `o` for a handle and a `c` for the end of a curve.
fn curved(points: &[(f64, f64, char)]) -> Vec<Shape> {
    let kind = |c| match c {
        'o' => NodeKind::OffCurve,
        'c' => NodeKind::Curve,
        'q' => NodeKind::QCurve,
        _ => NodeKind::Line,
    };
    vec![Shape::Path(Path::new(true, points.iter().map(|&(x, y, c)| Node::new(x, y, kind(c))).collect()))]
}

/// A stem with both serifs at its foot. The left one is nodes 6, 7, 0 and the right one 1, 2, 3.
fn foot(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    lines(&[(l - m.reach, 0.0), (r + m.reach, 0.0), (r + m.reach, m.high), (r, m.high), (r, 700.0), (l, 700.0), (l, m.high), (l - m.reach, m.high)])
}

/// The same with serifs at its head too: 1 to 3 and 10, 11, 0 below, 4 to 6 and 7 to 9 above.
fn both_ends(m: M) -> Vec<Shape> {
    let (l, r, t) = (100.0, 100.0 + m.w, 700.0);
    let (a, b) = (l - m.reach, r + m.reach);
    lines(&[
        (a, 0.0),
        (b, 0.0),
        (b, m.high),
        (r, m.high),
        (r, t - m.high),
        (b, t - m.high),
        (b, t),
        (a, t),
        (a, t - m.high),
        (l, t - m.high),
        (l, m.high),
        (a, m.high),
    ])
}

/// Two stems under a bar, each with two serifs. The left one of the left foot is nodes 14, 15, 0.
fn n(m: M) -> Vec<Shape> {
    let (a, b, c, d) = (100.0, 100.0 + m.w, 500.0, 500.0 + m.w);
    let (h, r) = (m.high, m.reach);
    lines(&[
        (a - r, 0.0),
        (b + r, 0.0),
        (b + r, h),
        (b, h),
        (b, 380.0),
        (c, 380.0),
        (c, h),
        (c - r, h),
        (c - r, 0.0),
        (d + r, 0.0),
        (d + r, h),
        (d, h),
        (d, 500.0),
        (a, 500.0),
        (a, h),
        (a - r, h),
    ])
}

/// A serif joined to the stem by a curve: nodes 4 to 8 and 0.
fn bracket(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    let (a, h) = (l - m.reach, m.high);
    curved(&[
        (a, 0.0, 'l'),
        (r, 0.0, 'l'),
        (r, 700.0, 'l'),
        (l, 700.0, 'l'),
        (l, h + 40.0, 'l'),
        (l, h, 'o'),
        (l - 5.0, 20.0, 'o'),
        (a + 10.0, 20.0, 'c'),
        (a, 20.0, 'l'),
    ])
}

/// A serif on a stem that leans: nodes 4, 5, 0. Its right corner is plain.
fn slanted(m: M) -> Vec<Shape> {
    let lean = |y: f64| (y * 0.2).round();
    let (l, r) = (100.0, 100.0 + m.w);
    let h = m.high;
    lines(&[(l - m.reach, 0.0), (r, 0.0), (r + lean(700.0), 700.0), (l + lean(700.0), 700.0), (l + lean(h), h), (l - m.reach, h)])
}

/// A notch at the corner that ends ahead of the stem's side: nodes 4, 5, 0.
fn notch(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    lines(&[(l + 25.0, 0.0), (r, 0.0), (r, 700.0), (l, 700.0), (l, m.high), (l + 10.0, 30.0)])
}

fn bent(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    let (a, h) = (l - m.reach, m.high);
    curved(&[
        (a, 0.0, 'l'),
        (r, 0.0, 'l'),
        (r, 700.0, 'l'),
        (l, 700.0, 'l'),
        (l + 20.0, 500.0, 'o'),
        (l + 20.0, 200.0, 'o'),
        (l, h, 'c'),
        (a, h, 'l'),
    ])
}

/// A foot that is hollow below, around the start of the path: nodes 9, 10 and 0 to 5.
fn hollow(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    let (a, b, h) = (l - m.reach, r + m.reach, m.high);
    let mid = (l + r) / 2.0;
    curved(&[
        (a, 0.0, 'l'),
        (a + 20.0, 12.0, 'o'),
        (b - 20.0, 12.0, 'o'),
        (b, 0.0, 'c'),
        (b, h, 'l'),
        (r, h, 'l'),
        (r, 700.0, 'l'),
        (mid, 730.0, 'l'),
        (l, 700.0, 'l'),
        (l, h, 'l'),
        (a, h, 'l'),
    ])
}

/// A round end below: nodes 0 to 6.
fn round_end(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    let (mid, d) = ((l + r) / 2.0, m.w / 2.0);
    let k = (d * 0.55).round();
    curved(&[
        (l, d, 'l'),
        (l, d - k, 'o'),
        (mid - k, 0.0, 'o'),
        (mid, 0.0, 'c'),
        (mid + k, 0.0, 'o'),
        (r, d - k, 'o'),
        (r, d, 'c'),
        (r, 700.0, 'l'),
        (l, 700.0, 'l'),
    ])
}

/// A round end of quadratic curves: nodes 0 to 4.
fn quadratic(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    let (mid, d) = ((l + r) / 2.0, m.w / 2.0);
    curved(&[(l, d, 'l'), (l, 0.0, 'o'), (mid, 0.0, 'q'), (r, 0.0, 'o'), (r, d, 'q'), (r, 700.0, 'l'), (l, 700.0, 'l')])
}

/// Both serifs joined to the stem by quadratic curves, 10 units large: nodes 9 to 13 and 0 on the left, 1 to 6 on the right.
fn quadratic_feet(m: M) -> Vec<Shape> {
    let (l, r) = (100.0, 100.0 + m.w);
    let (a, b, h) = (l - m.reach, r + m.reach, m.high);
    curved(&[
        (a, 0.0, 'l'),
        (b, 0.0, 'l'),
        (b, h, 'l'),
        (r + 10.0, h, 'l'),
        (r + 5.0, h, 'o'),
        (r, h + 5.0, 'o'),
        (r, h + 10.0, 'q'),
        (r, 700.0, 'l'),
        (l, 700.0, 'l'),
        (l, h + 10.0, 'l'),
        (l, h + 5.0, 'o'),
        (l - 5.0, h, 'o'),
        (l - 10.0, h, 'q'),
        (a, h, 'l'),
    ])
}

/// The foot with a node that divides its level edge 10 units from the left corner: the left serif is nodes 7, 8, 0.
fn divided(m: M) -> Vec<Shape> {
    let mut shapes = foot(m);
    if let Some(Shape::Path(p)) = shapes.first_mut() {
        p.nodes.insert(1, Node::new(110.0, 0.0, NodeKind::Line));
    }
    shapes
}

/// The foot, drawn clockwise: the left serif is nodes 1, 0, 7.
fn clockwise(m: M) -> Vec<Shape> {
    let mut shapes = foot(m);
    if let Some(Shape::Path(p)) = shapes.first_mut() {
        p.nodes.reverse();
    }
    shapes
}

/// A box with a hole in it; the hole has a corner cut off, nodes 3 and 4 of shape 1.
fn hole(m: M) -> Vec<Shape> {
    let mut shapes = lines(&[(0.0, 0.0), (600.0, 0.0), (600.0, 700.0), (0.0, 700.0)]);
    shapes.extend(lines(&[(100.0, 100.0), (100.0, 600.0), (500.0, 600.0), (500.0, 100.0 + m.high), (500.0 - m.reach, 100.0)]));
    shapes
}

/// Cut at an angle: nodes 0 and 1.
fn cut(m: M) -> Vec<Shape> {
    lines(&[(100.0, 0.0), (100.0 + m.w, 40.0), (100.0 + m.w, 700.0), (100.0, 700.0)])
}

/// One foot with a thin serif on the right: not the mirror image of the left one.
fn uneven(m: M) -> Vec<Shape> {
    let mut shapes = foot(m);
    if let Some(Shape::Path(p)) = shapes.first_mut() {
        p.nodes[2].y -= 20.0;
        p.nodes[3].y -= 20.0;
    }
    shapes
}

pub(super) fn session(glyphs: &[(&str, Drawn)]) -> Session {
    let mut f = Font::new("Make");
    let first = f.masters[0].clone();
    f.masters = Arc::new(MASTERS.map(|(id, _)| Master { id: id.into(), name: id.to_uppercase(), ..first.clone() }).to_vec());
    let drawn = glyphs.iter().map(|(name, drawn)| {
        let mut g = Glyph::new(*name);
        for (id, m) in MASTERS {
            let mut l = Layer::new(id, 600.0);
            l.shapes = drawn(m);
            g.layers.push(l);
        }
        Arc::new(g)
    });
    f.glyphs = glyphcraft_model::GlyphTable::from_glyphs(drawn.collect());
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// A session whose font is changed before it is opened.
pub(super) fn changed(glyphs: &[(&str, Drawn)], change: impl FnOnce(&mut Font)) -> Session {
    let mut font = session(glyphs).font().unwrap().clone();
    change(&mut font);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn points(nodes: &[usize]) -> Value {
    json!(nodes.iter().map(|n| [0, *n]).collect::<Vec<_>>())
}

/// The nodes of each path of a layer.
type Outline = Vec<Vec<(f64, f64, NodeKind)>>;

/// Every layer of a glyph as it is drawn: the points on the lines and curves of each path, without the nodes that only divide
/// a line, from the least one on.
fn outlines(s: &Session, glyph: &str) -> Vec<(String, Outline)> {
    let font = s.font().unwrap();
    let of_layer = |l: &Layer| {
        let shapes = match fit_layer(font, l).unwrap() {
            Some(fit) => {
                assert!(fit.failed.is_empty(), "{glyph}, {}: {:?}", l.id, fit.failed);
                fit.shapes
            }
            None => l.shapes.clone(),
        };
        let path = |s: &Shape| {
            let Shape::Path(p) = s else { panic!("a shape that is no path") };
            let len = p.nodes.len();
            let at = |i: usize| &p.nodes[i % len];
            let divides = |i: usize| {
                let (a, b, c) = (at(i + len - 1), at(i), at(i + 1));
                let straight = [b, c].iter().all(|n| n.kind == NodeKind::Line) && a.on_curve();
                straight
                    && (b.point() - a.point()).cross(c.point() - b.point()).abs() < 1e-9
                    && (b.point() - a.point()).dot(c.point() - b.point()) > 0.0
            };
            let mut out: Vec<_> = (0..len).filter(|&i| !divides(i)).map(|i| (at(i).x, at(i).y, at(i).kind)).collect();
            let least = (0..out.len()).min_by(|&a, &b| (out[a].0, out[a].1).partial_cmp(&(out[b].0, out[b].1)).unwrap()).unwrap_or(0);
            out.rotate_left(least);
            out
        };
        (l.id.clone(), shapes.iter().map(path).collect())
    };
    font.glyph(glyph).unwrap().layers.iter().map(of_layer).collect()
}

/// The nodes of the shape in a master.
fn stored(s: &Session, name: &str, master: &str) -> Vec<(f64, f64)> {
    let Shape::Path(p) = &s.font().unwrap().glyph(name).unwrap().layer(master).unwrap().shapes[0] else { panic!("no path") };
    assert!(!p.closed);
    p.nodes.iter().map(|n| (n.x, n.y)).collect()
}

/// The shapes that hang on a glyph in a master: the name, the node in the model's order, and whether it is mirrored.
fn hanging(s: &Session, glyph: &str, master: &str) -> Vec<(String, usize, bool)> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == master).unwrap().clone();
    let Shape::Path(p) = &layer.shapes[0] else { panic!("no path") };
    let node = |n: usize| if p.closed { (n + 1) % p.nodes.len() } else { n };
    let mut out: Vec<_> = layer
        .info
        .hints
        .iter()
        .filter_map(|h| {
            if let Ok(Some(c)) = corner_hint(h) {
                let glyphcraft_model::corner::CornerTarget::Node { node: at, .. } = c.target else { panic!("an extra node") };
                return Some((c.name, node(at), c.scale.x < 0.0));
            }
            cap_hint(h).unwrap().map(|c| (c.name, node(c.node), false))
        })
        .collect();
    out.sort();
    out
}

/// What [`ASK`] answers, which changes nothing.
pub(super) fn asked(s: &mut Session, p: Value) -> Value {
    let before = snapshot(s);
    let told = run(s, ASK, p.clone());
    assert_eq!(snapshot(s), before, "{p}");
    told
}

/// The reply of the command says what [`ASK`] had said.
pub(super) fn as_told(told: &Value, reply: &Value, what: &str) {
    for key in ["name", "created", "linked", "notLinked", "skipped"] {
        assert_eq!(told[key], reply[key], "{what}: {key}");
    }
}

/// Each drawing becomes the shape it should, is linked where it is equal, and the glyph looks as before.
#[test]
fn every_drawing_becomes_a_shape_and_the_glyph_stays_as_it_was() {
    // The nodes chosen, how many others are linked, the nodes of the shape in the light master, and where it hangs there.
    type Case = (&'static str, Drawn, &'static str, &'static [usize], u64, &'static [(f64, f64)], &'static [(usize, bool)]);
    let serif: &[(f64, f64)] = &[(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (10.0, 0.0)];
    let cases: &[Case] = &[
        ("left foot", foot, CORNER, &[6, 7, 0], 1, serif, &[(0, false), (1, true)]),
        // Stored as for the left foot as well.
        ("right foot", foot, CORNER, &[1, 2, 3], 1, serif, &[(0, false), (1, true)]),
        ("left head", both_ends, CORNER, &[7, 8, 9], 3, serif, &[(0, false), (1, true), (2, false), (3, true)]),
        ("right head", both_ends, CORNER, &[4, 5, 6], 3, serif, &[(0, false), (1, true), (2, false), (3, true)]),
        ("four feet", n, CORNER, &[14, 15, 0], 3, serif, &[(0, false), (1, true), (4, false), (5, true)]),
        (
            "bracket",
            bracket,
            CORNER,
            &[4, 5, 6, 7, 8, 0],
            0,
            &[(0.0, 100.0), (0.0, 60.0), (-5.0, 20.0), (-30.0, 20.0), (-40.0, 20.0), (-40.0, 0.0), (10.0, 0.0)],
            &[(0, false)],
        ),
        ("leaning stem", slanted, CORNER, &[4, 5, 0], 0, &[(12.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (10.0, 0.0)], &[(0, false)]),
        ("notch", notch, CORNER, &[4, 5, 0], 0, &[(0.0, 60.0), (10.0, 30.0), (25.0, 0.0)], &[(0, false)]),
        (
            "whole foot",
            foot,
            CAP,
            &[6, 7, 0, 1, 2, 3],
            0,
            &[(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (120.0, 0.0), (120.0, 60.0), (80.0, 60.0)],
            &[(0, false)],
        ),
        (
            "both feet",
            n,
            CAP,
            &[14, 15, 0, 1, 2, 3],
            1,
            &[(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (120.0, 0.0), (120.0, 60.0), (80.0, 60.0)],
            &[(0, false), (4, false)],
        ),
        (
            "foot and head",
            both_ends,
            CAP,
            &[10, 11, 0, 1, 2, 3],
            1,
            &[(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (120.0, 0.0), (120.0, 60.0), (80.0, 60.0)],
            &[(0, false), (2, false)],
        ),
        (
            "hollow foot",
            hollow,
            CAP,
            &[9, 10, 0, 1, 2, 3, 4, 5],
            0,
            &[(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (-20.0, 12.0), (100.0, 12.0), (120.0, 0.0), (120.0, 60.0), (80.0, 60.0)],
            &[(0, false)],
        ),
        (
            "round end",
            round_end,
            CAP,
            &[0, 3, 6],
            0,
            &[(0.0, 40.0), (0.0, 18.0), (18.0, 0.0), (40.0, 0.0), (62.0, 0.0), (80.0, 18.0), (80.0, 40.0)],
            &[(0, false)],
        ),
        ("quadratic end", quadratic, CAP, &[0, 2, 4], 0, &[(0.0, 40.0), (0.0, 0.0), (40.0, 0.0), (80.0, 0.0), (80.0, 40.0)], &[(0, false)]),
        ("slanted cut", cut, CAP, &[0, 1], 0, &[(0.0, 0.0), (80.0, 40.0)], &[(0, false)]),
        ("one of two unlike serifs", uneven, CORNER, &[6, 7, 0], 0, serif, &[(0, false)]),
    ];
    for (what, drawn, id, nodes, linked, shape, hangs) in cases {
        let mut s = session(&[("l", *drawn)]);
        let (was, before) = (outlines(&s, "l"), snapshot(&s)["fonts"].clone());
        let steps = s.doc().unwrap().history.undo.len();
        let told = asked(&mut s, json!({"glyph": "l", "points": points(nodes)}));
        assert_eq!(told["command"], *id, "{what}");
        let r = s.execute(id, &told["params"]).unwrap_or_else(|e| panic!("{what}: {e}"));
        as_told(&told, &r, what);
        let list = if *id == CORNER { "corners" } else { "caps" };
        assert_eq!(r["selection"][list], json!([r[list][0]]), "{what}: the one that was drawn there");
        let name = if *id == CORNER { "_corner.l" } else { "_cap.l" };
        assert_eq!(
            (&r["name"], &r["created"], &r["linked"], &r["layers"]),
            (&json!(name), &json!(true), &json!(linked), &json!(["light", "bold"])),
            "{what}: {r}"
        );
        assert_eq!(r["notLinked"], json!([]), "{what}");
        assert_eq!(stored(&s, name, "light"), *shape, "{what}");
        for (master, _) in MASTERS {
            let hangs: Vec<_> = hangs.iter().map(|(node, mirrored)| (name.to_string(), *node, *mirrored)).collect();
            assert_eq!(hanging(&s, "l", master), hangs, "{what}, {master}");
        }
        assert!(!s.font().unwrap().glyph(name).unwrap().export);
        if *what == "leaning stem" {
            for ((id, was), (_, now)) in was.iter().zip(outlines(&s, "l")) {
                for (a, b) in was.iter().flatten().zip(now.iter().flatten()) {
                    assert!((a.0 - b.0).hypot(a.1 - b.1) <= 1.0 && a.2 == b.2, "{what}, {id}: {a:?} {b:?}");
                }
                assert_eq!(was[0].len(), now[0].len(), "{what}, {id}");
            }
        } else {
            assert_eq!(outlines(&s, "l"), was, "{what}");
        }

        // One step, which goes back and forth, and a file that keeps it.
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{what}");
        let looks = outlines(&s, "l");
        let path = temp_dir("make-shape").join(format!("{}.glyphs", what.replace(' ', "-"))).to_string_lossy().into_owned();
        run(&mut s, "file.saveAs", json!({"path": path}));
        // The font knows the format of its file from here on, so what Redo brings back is taken after saving.
        let after = snapshot(&s)["fonts"].clone();
        let mut opened = Session::new();
        run(&mut opened, "file.open", json!({"path": path}));
        assert_eq!(outlines(&opened, "l"), looks, "{what}, opened");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(snapshot(&s)["fonts"], before, "{what}");
        run(&mut s, "edit.redo", json!({}));
        assert_eq!(snapshot(&s)["fonts"], after, "{what}");
    }
}

/// What makes no shape is refused with the reason, and nothing changes.
#[test]
fn what_is_no_corner_or_end_is_refused() {
    /// The drawing, the command, the nodes, and a part of the reason.
    type Case = (Drawn, &'static str, &'static [usize], &'static str);
    let cases: &[Case] = &[
        (foot, CORNER, &[5], "at least two nodes"),
        (foot, CORNER, &[0, 1, 2, 3, 4, 5, 6, 7], "every node"),
        (foot, CORNER, &[6, 0], "follow each other"),
        (foot, CORNER, &[4, 5], "run alike"),
        (foot, CORNER, &[6, 7, 0, 1, 2, 3], "run alike"),
        (bent, CORNER, &[6, 7, 0], "straight on both sides"),
        (foot, CAP, &[6, 7, 0], "does not run alike"),
        (foot, CAP, &[4, 5], "plain already"),
        (foot, CORNER, &[], "as `points`"),
        (foot, CORNER, &[6, 7, 0, 99], "99"),
        (clockwise, CORNER, &[1, 0, 7], "wrong direction"),
        (clockwise, CAP, &[1, 0, 7, 6, 5, 4], "wrong direction"),
        // The left one can be made and the right one not.
        (quadratic_feet, CORNER, &[1, 2, 3, 6], "another kind"),
    ];
    for (drawn, id, nodes, why) in cases {
        let mut s = session(&[("l", *drawn)]);
        let e = run_err(&mut s, id, json!({"glyph": "l", "points": points(nodes)}));
        assert!(e.contains(why), "{nodes:?}: {e}");
    }
    let mut s = session(&[("l", foot), ("_corner.x", foot)]);
    let serif = points(&[6, 7, 0]);
    for (p, why) in [
        (json!({"glyph": "l", "points": [[0, 6], [1, 7]]}), "does not resolve"),
        (json!({"glyph": "l", "points": serif, "side": "background"}), "foreground"),
        (json!({"glyph": "l", "points": serif, "shapes": [0]}), "no other target list"),
        (json!({"glyph": "l", "points": serif, "name": "serif"}), "_corner."),
        (json!({"glyph": "l", "points": serif, "name": "_corner."}), "_corner."),
        (json!({"glyph": "l", "points": serif, "name": "_corner.x"}), "already a glyph"),
        (json!({"glyph": "l", "points": serif, "name": format!("_corner.{}", "x".repeat(300))}), "longer than"),
        (json!({"glyph": "_corner.x", "points": serif}), "a shape itself"),
    ] {
        let e = run_err(&mut s, CORNER, p.clone());
        assert!(e.contains(why), "{p}: {e}");
    }
}

/// Asking is refused where the command would refuse, with its reason, and where the selection is for none of them.
#[test]
fn asking_is_refused_as_the_command_is() {
    let mut s = session(&[("l", foot), ("bent", bent), ("_corner.x", foot)]);
    let serif = points(&[6, 7, 0]);
    for (p, id) in [
        (json!({"glyph": "bent", "points": serif}), CORNER),
        (json!({"glyph": "l", "points": points(&[4, 5])}), CAP),
        (json!({"glyph": "l", "points": points(&[5])}), CORNER),
        (json!({"glyph": "l", "points": points(&[6, 0])}), CORNER),
        (json!({"glyph": "_corner.x", "points": serif}), CORNER),
    ] {
        let reason = |e: String| e.split_once(": ").map_or(e.clone(), |(_, why)| why.to_string());
        let (asked, refused) = (run_err(&mut s, ASK, p.clone()), run_err(&mut s, id, p.clone()));
        assert_eq!(reason(asked), reason(refused), "{p}");
    }
    let with_segment = json!({"glyph": "l", "shapes": [0], "segments": [[0, 1]]});
    let on_back = json!({"glyph": "l", "points": serif, "side": "background"});
    for p in [json!({"glyph": "l"}), json!({"glyph": "l", "points": serif, "shapes": [0]}), on_back, with_segment] {
        run_err(&mut s, ASK, p);
    }
}

/// A lock on any layer, a layer without room for hints, and one the shape does not fit refuse the whole.
#[test]
fn a_layer_that_cannot_take_the_shape_refuses_it() {
    type Change = fn(&mut Glyph);
    fn path(g: &mut Glyph, layer: usize) -> &mut Path {
        let Shape::Path(p) = &mut g.layers[layer].shapes[0] else { panic!("no path") };
        p
    }
    let cases: &[(Change, &str)] = &[
        (|g| g.info.locked = true, "locked"),
        (|g| path(g, 1).info.locked = true, "BOLD: the path is locked"),
        (|g| path(g, 1).nodes[7].locked = true, "BOLD: a node of the drawing is locked"),
        (
            |g| {
                let hint = CornerHint::new("_corner.none", 9, 0).to_hint();
                g.layers[1].info.hints = vec![hint; MAX_LAYER_HINTS];
            },
            "BOLD: the layer has no room",
        ),
        (
            |g| {
                let curve = HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 70.0, y: 70.0 } };
                path(g, 0).nodes[7].info.hoi = Hoi(vec![curve]);
            },
            "LIGHT: a node of the drawing moves on a curve",
        ),
        // The serif is plain in one master.
        (|g| (6..8).for_each(|i| (path(g, 1).nodes[i].x, path(g, 1).nodes[0].x) = (100.0, 100.0)), "BOLD: nothing is drawn"),
    ];
    for (change, why) in cases {
        let mut s = changed(&[("l", foot)], |font| change(&mut font.glyph_mut("l").unwrap()));
        let e = s.execute(CORNER, &json!({"glyph": "l", "points": points(&[6, 7, 0])})).unwrap_err().to_string();
        assert!(e.contains(why), "{why}: {e}");
        assert_eq!(s.doc().unwrap().history.undo.len(), 0, "{why}");
        assert!(s.font().unwrap().glyph("_corner.l").is_none(), "{why}");
    }
}

/// Near the largest coordinates the model takes, everything comes out the same.
#[test]
fn a_glyph_far_out_is_taken_as_well() {
    for far in [999_000.0, -999_000.0] {
        for (id, nodes, linked) in [(CORNER, &[6, 7, 0][..], 1), (CAP, &[6, 7, 0, 1, 2, 3][..], 0)] {
            let mut s = changed(&[("l", foot)], |font| {
                font.glyph_mut("l").unwrap().layers.iter_mut().for_each(|l| {
                    let Shape::Path(p) = &mut l.shapes[0] else { panic!("no path") };
                    p.nodes.iter_mut().for_each(|n| n.x += far);
                });
            });
            let was = outlines(&s, "l");
            let r = run(&mut s, id, json!({"glyph": "l", "points": points(nodes)}));
            assert_eq!(r["linked"], json!(linked), "{far}: {r}");
            assert_eq!(outlines(&s, "l"), was, "{far}");
        }
    }
}

/// The model mirrors a shape with a quadratic curve at the stem wrongly, so only the left foot gets one.
#[test]
fn a_quadratic_drawing_keeps_its_curves() {
    let mut s = session(&[("l", quadratic_feet)]);
    let was = outlines(&s, "l");
    let r = run(&mut s, CORNER, json!({"glyph": "l", "points": points(&[9, 12, 13, 0])}));
    assert_eq!((&r["created"], &r["linked"], r["notLinked"].as_array().unwrap().len()), (&json!(true), &json!(0), 1), "{r}");
    assert!(r["notLinked"][0]["reason"].as_str().unwrap().contains("another kind"), "{r}");
    assert_eq!(outlines(&s, "l"), was);
}

/// A drawing in a hole, whose path runs clockwise as it should.
#[test]
fn a_corner_of_a_hole_is_no_path_in_the_wrong_direction() {
    let mut s = session(&[("l", hole)]);
    let was = outlines(&s, "l");
    let r = run(&mut s, CORNER, json!({"glyph": "l", "points": [[1, 3], [1, 4]]}));
    assert_eq!((&r["created"], &r["linked"], &r["layers"]), (&json!(true), &json!(0), &json!(["light", "bold"])), "{r}");
    assert_eq!(outlines(&s, "l"), was);
}

/// The same with the box in a component, which says that the path is a hole.
#[test]
fn a_hole_in_a_component_is_no_path_in_the_wrong_direction() {
    let mut s =
        session(&[("o", |m| hole(m).drain(..1).collect()), ("l", |m| vec![Shape::Component(Component::new("o", 0.0, 0.0)), hole(m).remove(1)])]);
    let path =
        |s: &Session| s.font().unwrap().glyph("l").unwrap().layers.iter().map(|l| fit_layer(s.font().unwrap(), l).unwrap()).collect::<Vec<_>>();
    assert_eq!(path(&s), [None, None]);
    let r = run(&mut s, CORNER, json!({"glyph": "l", "points": [[1, 3], [1, 4]]}));
    assert_eq!((&r["created"], &r["layers"]), (&json!(true), &json!(["light", "bold"])), "{r}");
    assert!(path(&s).iter().all(|fit| fit.as_ref().is_some_and(|fit| fit.failed.is_empty())));
}

/// A node that divides the level edge goes into the shape, unless a hint is on it. The right corner has none and is linked all the
/// same.
#[test]
fn a_node_on_the_level_edge_is_taken_along_without_a_hint() {
    for (hinted, ahead) in [(false, 10.0), (true, 2.0)] {
        let mut s = session(&[("l", divided)]);
        if hinted {
            run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "l", "layer": "bold", "nodes": [[0, 1], [0, 5]]}));
        }
        let was = outlines(&s, "l");
        let r = run(&mut s, CORNER, json!({"glyph": "l", "points": points(&[7, 8, 0])}));
        assert_eq!((&r["linked"], &r["notLinked"]), (&json!(1), &json!([])), "{r}");
        assert_eq!(outlines(&s, "l"), was);
        assert_eq!(stored(&s, "_corner.l", "light"), [(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (ahead, 0.0)], "hinted: {hinted}");
        if hinted {
            let bold = s.font().unwrap().glyph("l").unwrap().layer("bold").unwrap();
            let (_, hint) = ps_hints(bold).unwrap().remove(0);
            for (edge, at) in [(Some(hint.origin), (110.0, 0.0)), (hint.other, (260.0, 700.0))] {
                let Some(Edge::Node(r)) = edge else { panic!("the hint lost its node: {edge:?}") };
                assert_eq!(r.check(bold).map(|n| (n.x, n.y)).unwrap(), at);
            }
        }
    }
}

/// The nodes of the drawing go into the shape with all they have.
#[test]
fn the_nodes_keep_their_names_and_joins() {
    let mut s = changed(&[("l", bracket)], |font| {
        for layer in &mut font.glyph_mut("l").unwrap().layers {
            let Shape::Path(p) = &mut layer.shapes[0] else { panic!("no path") };
            p.nodes[4].smooth = true;
            p.nodes[4].info.name = Some("join".into());
            p.nodes[7].info.name = Some("tip".into());
        }
    });
    run(&mut s, CORNER, json!({"glyph": "l", "points": points(&[4, 7, 8, 0])}));
    for (master, _) in MASTERS {
        let Shape::Path(p) = &s.font().unwrap().glyph("_corner.l").unwrap().layer(master).unwrap().shapes[0] else { panic!("no path") };
        let names: Vec<_> = p.nodes.iter().map(|n| (n.info.name.as_deref(), n.smooth)).collect();
        assert_eq!(names, [(Some("join"), true), (None, false), (None, false), (Some("tip"), false), (None, false), (None, false), (None, false)]);
    }
}

/// A master that is built differently keeps its drawing and is listed; the shape is empty there. One that only begins elsewhere
/// refuses the command.
#[test]
fn a_master_built_differently_stays() {
    for (empty, why) in [(false, "shapes"), (true, "empty")] {
        let mut s = changed(&[("l", foot)], |font| {
            let bold = &mut font.glyph_mut("l").unwrap().layers[1];
            if empty {
                bold.shapes.clear();
            } else if let Shape::Path(p) = &mut bold.shapes[0] {
                p.nodes.insert(5, Node::new(200.0, 700.0, NodeKind::Line));
            }
        });
        let was = outlines(&s, "l");
        let r = run(&mut s, CORNER, json!({"glyph": "l", "points": points(&[6, 7, 0])}));
        assert_eq!((&r["layers"], &r["skipped"][0]["layer"], &r["skipped"][0]["why"]), (&json!(["light"]), &json!("bold"), &json!(why)), "{r}");
        assert_eq!(outlines(&s, "l"), was);
        assert_eq!(s.font().unwrap().glyph("_corner.l").unwrap().layer("bold").unwrap().shapes.len(), 0);
    }
    // Both begin at the end of the curve, but the bold one is listed from its handles on: it blends with the light one and would
    // no longer.
    let mut s = changed(&[("l", bracket)], |font| {
        for (layer, first) in font.glyph_mut("l").unwrap().layers.iter_mut().zip([7, 5]) {
            let Shape::Path(p) = &mut layer.shapes[0] else { panic!("no path") };
            p.nodes.rotate_left(first);
        }
    });
    let e = run_err(&mut s, CORNER, json!({"glyph": "l", "points": points(&[6, 0, 1, 2])}));
    assert!(e.contains("BOLD") && e.contains("Make Node First"), "{e}");
}

/// An intermediate layer takes the shape of its master where it is drawn the same; else the command is refused and names it.
#[test]
fn an_intermediate_layer_takes_the_shape_of_its_master() {
    let with = |reach: f64| {
        changed(&[("l", foot)], |font| {
            let mut glyph = font.glyph_mut("l").unwrap();
            let mut middle = Layer::new("light", 600.0);
            middle.id = "middle".into();
            middle.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
            middle.shapes = foot(M { w: 110.0, reach, high: 60.0 });
            glyph.layers.push(middle);
        })
    };
    let p = json!({"glyph": "l", "points": points(&[6, 7, 0])});
    let mut s = with(40.0);
    let was = outlines(&s, "l");
    let r = run(&mut s, CORNER, p.clone());
    assert_eq!((&r["layers"], &r["linked"]), (&json!(["light", "bold", "middle"]), &json!(1)), "{r}");
    assert_eq!(outlines(&s, "l"), was);
    let e = run_err(&mut with(52.0), CORNER, p);
    assert!(e.contains("12.0 units different") && e.contains("LIGHT"), "{e}");
}

/// The foot with a small shape on one of its nodes in both masters.
fn with_small_shape(node: usize) -> Session {
    let mut s = changed(&[("l", foot), ("_corner.x", foot)], |font| {
        for layer in &mut font.glyph_mut("_corner.x").unwrap().layers {
            let nodes = [(0.0, 30.0), (-30.0, 0.0), (15.0, 0.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
            layer.shapes = vec![Shape::Path(Path::new(false, nodes.to_vec()))];
        }
    });
    for (master, _) in MASTERS {
        run(&mut s, "cornerComponent.add", json!({"glyph": "l", "layer": master, "corner": "_corner.x", "points": [[0, node]], "mirrored": "auto"}));
    }
    s
}

/// What hangs elsewhere on the path stays on its node; what hangs on the drawing would go with it, so that is refused.
#[test]
fn other_shapes_stay_on_their_nodes() {
    let p = json!({"glyph": "l", "points": points(&[1, 2, 3])});
    let mut s = with_small_shape(4);
    let was = outlines(&s, "l");
    let r = run(&mut s, CORNER, p.clone());
    assert_eq!((&r["corners"], &r["linked"]), (&json!([1, 2]), &json!(1)), "{r}");
    assert_eq!(outlines(&s, "l"), was);
    for (master, _) in MASTERS {
        let hangs = [("_corner.l".to_string(), 0, false), ("_corner.l".to_string(), 1, true), ("_corner.x".to_string(), 2, false)];
        assert_eq!(hanging(&s, "l", master), hangs, "{master}");
    }
    let e = run_err(&mut with_small_shape(2), CORNER, p);
    assert!(e.contains("units different"), "{e}");
}

/// A shape of the font that draws the same is used again, the nearest one; `name` makes a new one all the same.
#[test]
fn a_shape_that_draws_the_same_is_used_again() {
    let wide: Drawn = |m| foot(M { reach: m.reach + 20.0, ..m });
    let close: Drawn = |m| foot(M { reach: m.reach + 1.0, ..m });
    let mut s = session(&[("l", foot), ("h", foot), ("k", wide), ("d", close), ("b", foot)]);
    let (left, right) = (points(&[6, 7, 0]), points(&[1, 2, 3]));
    let made = |s: &mut Session, p: Value| {
        let glyph = p["glyph"].as_str().unwrap().to_string();
        let was = outlines(s, &glyph);
        let r = run(s, CORNER, p);
        assert_eq!(outlines(s, &glyph), was, "{glyph}");
        (r["name"].as_str().unwrap().to_string(), r["created"].as_bool().unwrap(), r["linked"].as_u64().unwrap())
    };
    let is = |name: &str, created: bool| (name.to_string(), created, 1);
    assert_eq!(made(&mut s, json!({"glyph": "l", "points": left})), is("_corner.l", true));
    assert_eq!(made(&mut s, json!({"glyph": "h", "points": right})), is("_corner.l", false));
    assert_eq!(made(&mut s, json!({"glyph": "k", "points": left})), is("_corner.k", true));
    // A unit off, which is as near as a shape has to be. The nearest one is used.
    assert_eq!(made(&mut s, json!({"glyph": "d", "points": left, "name": "_corner.a"})), is("_corner.a", true));
    assert_eq!(made(&mut s, json!({"glyph": "b", "points": left})), is("_corner.l", false));
    let mut other = session(&[("d", close), ("b", foot)]);
    run(&mut other, CORNER, json!({"glyph": "d", "points": left, "name": "_corner.a"}));
    let r = run(&mut other, CORNER, json!({"glyph": "b", "points": left}));
    assert_eq!((&r["name"], &r["created"]), (&json!("_corner.a"), &json!(false)), "{r}");
    // After Decompose, which leaves a node on the level edge, the same command is the way back.
    run(&mut s, "cornerComponent.decompose", json!({"glyph": "h", "layer": "light"}));
    run(&mut s, "cornerComponent.decompose", json!({"glyph": "h", "layer": "bold"}));
    let light = &s.font().unwrap().glyph("h").unwrap().layers[0];
    let Shape::Path(p) = &light.shapes[0] else { panic!("no path") };
    let at = |x: f64, y: f64| p.nodes.iter().position(|n| (n.x, n.y) == (x, y)).unwrap();
    let serif = points(&[at(100.0, 60.0), at(60.0, 60.0), at(60.0, 0.0)]);
    assert_eq!(made(&mut s, json!({"glyph": "h", "points": serif})), is("_corner.l", false));
    // A taken name gets a number.
    let mut s = session(&[("l", foot), ("_corner.l", notch)]);
    assert_eq!(made(&mut s, json!({"glyph": "l", "points": left})), is("_corner.l.001", true));
}

/// A shape drawn by hand for the right foot stands on a right foot only.
#[test]
fn a_shape_for_the_right_foot_is_used_where_it_can_be() {
    let mut s = changed(&[("l", foot), ("_corner.r", foot)], |font| {
        for ((_, m), layer) in MASTERS.iter().zip(&mut font.glyph_mut("_corner.r").unwrap().layers) {
            let nodes = [(-10.0, 0.0), (m.reach, 0.0), (m.reach, m.high), (0.0, m.high)];
            layer.shapes = vec![Shape::Path(Path::new(false, nodes.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))];
        }
    });
    let was = outlines(&s, "l");
    let r = run(&mut s, CORNER, json!({"glyph": "l", "points": points(&[6, 7, 0])}));
    assert_eq!((&r["name"], &r["created"]), (&json!("_corner.l"), &json!(true)), "{r}");
    assert_eq!(outlines(&s, "l"), was);
    run(&mut s, "edit.undo", json!({}));
    let r = run(&mut s, CORNER, json!({"glyph": "l", "points": points(&[1, 2, 3])}));
    assert_eq!((&r["name"], &r["created"], &r["linked"]), (&json!("_corner.r"), &json!(false), &json!(0)), "{r}");
    assert!(r["notLinked"][0]["reason"].as_str().unwrap().contains("other side"), "{r}");
    assert_eq!(r["notLinked"][0]["nodes"], json!([[0, 6], [0, 0]]));
    assert_eq!(outlines(&s, "l"), was);
}
