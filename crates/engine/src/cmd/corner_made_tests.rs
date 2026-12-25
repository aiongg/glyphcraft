//! Corners that were cut, changed later.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::{NodeKind, Shape};
use serde_json::{Value, json};

use super::*;
use crate::Session;

fn on(x: f64, y: f64, kind: NodeKind) -> Node {
    Node::new(x, y, kind)
}

fn lines(corners: &[(f64, f64)]) -> Path {
    Path::new(true, corners.iter().map(|(x, y)| on(*x, *y, NodeKind::Line)).collect())
}

/// A bowl with corners between a line and a curve: 0, 3, 4 and 7.
fn drawn() -> Path {
    let off = |x: f64, y: f64| Node::new(x, y, NodeKind::OffCurve);
    let curve = |x: f64, y: f64| on(x, y, NodeKind::Curve);
    Path::new(
        true,
        vec![
            on(0.0, 0.0, NodeKind::Line),
            off(160.0, 10.0),
            off(240.0, 200.0),
            curve(320.0, 300.0),
            on(320.0, 600.0, NodeKind::Line),
            off(180.0, 560.0),
            off(120.0, 400.0),
            curve(0.0, 320.0),
        ],
    )
}

fn session(path: Path) -> Session {
    let mut s = Session::with_document();
    s.edit("draw", |font| {
        for layer in &mut font.glyph_mut("n")?.layers {
            layer.shapes = vec![Shape::Path(path.clone())];
        }
        Ok(())
    })
    .unwrap();
    s
}

fn path(s: &Session) -> Path {
    let font = s.font().unwrap();
    font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap().path(0).unwrap().clone()
}

fn places(path: &Path) -> Vec<(f64, f64, NodeKind)> {
    path.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect()
}

fn run(s: &mut Session, command: &str, mut params: Value) -> Vec<usize> {
    params["glyph"] = json!("n");
    let out = s.execute(command, &params).unwrap();
    out["selection"]["points"].as_array().map(|all| all.iter().map(|at| at[1].as_u64().unwrap() as usize).collect()).unwrap_or_default()
}

fn set(s: &mut Session, nodes: &[usize], kind: &str, size: f64) -> Vec<usize> {
    let points: Vec<[usize; 2]> = nodes.iter().map(|n| [0, *n]).collect();
    run(s, "path.setCorner", json!({"points": points, "kind": kind, "size": size}))
}

fn found(s: &Session, node: usize) -> Option<(CornerKind, Option<f64>)> {
    corner_at(s.font().unwrap(), &path(s), node).map(|corner| (corner.kind, corner.size))
}

/// Every kind of corner between lines and beside curves: known by either of its nodes, another size gives what that size gives
/// at once, and sharp gives the outline back.
#[test]
fn a_cut_corner_is_known_changed_and_taken_back() {
    let kinds = [CornerKind::Round, CornerKind::InkTrap, CornerKind::Open, CornerKind::Loop];
    for (shape, node) in [(lines(&[(0.0, 0.0), (400.0, 0.0), (520.0, 310.0), (90.0, 310.0)]), 2), (drawn(), 0), (drawn(), 3), (drawn(), 7)] {
        for kind in kinds {
            let mut at_once = session(shape.clone());
            set(&mut at_once, &[node], kind.name(), 10.0);

            let mut s = session(shape.clone());
            let ends = set(&mut s, &[node], kind.name(), 20.0);
            assert_eq!(ends.len(), 2, "{kind:?} at {node}");
            for end in &ends {
                assert_eq!(found(&s, *end), Some((kind, Some(20.0))), "{kind:?} at {node}, by {end}");
            }
            let ends = set(&mut s, &ends[1..], kind.name(), 10.0);
            assert_eq!(places(&path(&s)), places(&path(&at_once)), "{kind:?} at {node}, made smaller");
            assert_eq!(set(&mut s, &ends[..1], "sharp", 1.0), [node]);
            assert_eq!(places(&path(&s)), places(&shape), "{kind:?} at {node}, sharp again");
        }
    }
}

/// The commands that cut corners make them so too, and a letter that is moved keeps them; one that is bent has none.
#[test]
fn a_corner_counts_while_its_points_stand_as_they_were_cut() {
    for (command, size, kind) in [
        ("filter.roundCorners", json!({"radius": 30}), CornerKind::Round),
        ("path.makeInkTrap", json!({"width": 30}), CornerKind::InkTrap),
        ("path.openCorner", json!({"overlap": 30}), CornerKind::Open),
        ("path.loopCorner", json!({"size": 30}), CornerKind::Loop),
    ] {
        let mut s = session(drawn());
        let mut params = size;
        params["points"] = json!([[0, 3]]);
        run(&mut s, command, params);
        assert_eq!(found(&s, 3), Some((kind, Some(30.0))), "{command}");
        let moved = |s: &mut Session, only: Option<usize>| {
            s.edit("move", |font| {
                let id = font.masters[0].id.clone();
                let mut glyph = font.glyph_mut("n")?;
                let layer = glyph.layers.iter_mut().find(|l| l.id == id).map(|l| &mut l.shapes[0]);
                let Some(Shape::Path(path)) = layer else { panic!("no path") };
                for (_, node) in path.nodes.iter_mut().enumerate().filter(|(n, _)| only.is_none_or(|only| *n == only)) {
                    node.x += 7.0;
                }
                Ok(())
            })
            .unwrap();
        };
        moved(&mut s, None);
        assert_eq!(found(&s, 3), Some((kind, Some(30.0))), "{command}, moved");
        moved(&mut s, Some(3));
        assert_ne!(found(&s, 3), Some((kind, Some(30.0))), "{command}, bent");
    }
}

/// What is noted comes through a file.
#[test]
fn a_corner_is_known_after_saving_and_opening() {
    for name in ["n.glyphcraft", "n.glyphs", "n.ufo"] {
        let mut s = session(drawn());
        let ends = set(&mut s, &[3], "inkTrap", 24.0);
        let dir = std::env::temp_dir().join(format!("glyphcraft-corners-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        s.execute("file.saveAs", &json!({"path": file.to_str().unwrap()})).unwrap();
        let mut again = Session::new();
        again.execute("file.open", &json!({"path": file.to_str().unwrap()})).unwrap();
        assert_eq!(found(&again, ends[0]), Some((CornerKind::InkTrap, Some(24.0))), "{name}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// In a font of others nothing is noted: a rounding between lines or beside a curve is found by its shape, a bowl is none.
#[test]
fn a_rounding_without_a_record_is_found_by_its_shape() {
    for (shape, node) in [(lines(&[(0.0, 0.0), (400.0, 0.0), (520.0, 310.0), (90.0, 310.0)]), 2), (drawn(), 3), (drawn(), 7)] {
        let mut s = session(shape);
        let ends = set(&mut s, &[node], "round", 40.0);
        s.edit("forget", |font| {
            for layer in &mut font.glyph_mut("n")?.layers {
                if let Shape::Path(path) = &mut layer.shapes[0] {
                    path.nodes.iter_mut().for_each(forget);
                }
            }
            Ok(())
        })
        .unwrap();
        for end in &ends {
            let (kind, size) = found(&s, *end).unwrap_or_else(|| panic!("no corner at {node}, by {end}"));
            assert!(kind == CornerKind::Round && (size.unwrap() - 40.0).abs() <= 5.0, "{size:?} at {node}");
        }
    }
    let k = 55.0;
    let mut circle = Path::new(true, Vec::new());
    for (x, y, dx, dy) in [(100.0, 0.0, 0.0, k), (0.0, 100.0, -k, 0.0), (-100.0, 0.0, 0.0, -k), (0.0, -100.0, k, 0.0)] {
        circle.nodes.push(Node { smooth: true, ..on(x, y, NodeKind::Curve) });
        circle.nodes.push(Node::new(x + dx, y + dy, NodeKind::OffCurve));
        let (nx, ny) = (-y, x);
        let (ndx, ndy) = (-dy, dx);
        circle.nodes.push(Node::new(nx - ndx, ny - ndy, NodeKind::OffCurve));
    }
    let s = session(circle);
    assert_eq!([0, 3, 6, 9].map(|n| found(&s, n)), [None; 4]);
}

/// Several corners of one path at once, by nodes of cut and of sharp corners together.
#[test]
fn several_corners_take_one_size() {
    let shape = lines(&[(0.0, 0.0), (400.0, 0.0), (400.0, 300.0), (0.0, 300.0)]);
    let mut s = session(shape.clone());
    let first = set(&mut s, &[0], "round", 20.0);
    let ends = set(&mut s, &[first[0], 4], "round", 50.0);
    assert_eq!(ends.len(), 4);
    assert!(ends.iter().all(|end| found(&s, *end) == Some((CornerKind::Round, Some(50.0)))), "{ends:?}");
    assert_eq!(set(&mut s, &ends, "sharp", 1.0), [0, 1]);
    assert_eq!(places(&path(&s)), places(&shape));
}
