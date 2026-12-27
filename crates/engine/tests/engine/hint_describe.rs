//! `hint.describeSelection` (H4.q.5): the Info box values of selected hints and instructions, as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Instance, Path, Shape, StemDef};
use glyphcraft_hinting::{Direction, NodeRef, StemRef, TtInstruction, TtKind, TtPoint, ZoneRef, set_tt_instructions};
use serde_json::{Value, json};

fn pt(path: usize, node: usize) -> TtPoint {
    TtPoint::Node(NodeRef::new(path, node))
}

fn stem(reference: StemRef, direction: Direction) -> TtInstruction {
    let mut t = TtInstruction::new(TtKind::Stem { stem: reference, triple: None }, direction, pt(1, 1));
    t.origin = Some(pt(1, 0));
    t
}

/// Glyph `I` with two bars, four TT stems (two horizontal, two vertical), an instance `Bold`, and the
/// instructions `tt` on `m01`.
fn session(tt: &[TtInstruction]) -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let def = |name: &str, horizontal: bool| StemDef { name: name.into(), horizontal, ..StemDef::default() };
        font.stems = vec![def("lc bar", true), def("uc bar", true), def("lc stem", false), def("uc stem", false)].into();
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            m.stem_values = glyphcraft_model::Keyed::as_read(vec![60.0, 70.0, 80.0, 90.0]);
        }
        Arc::make_mut(&mut font.instances).push(Instance { name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Instance::default() });
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 700.0))];
        set_tt_instructions(layer, tt).unwrap();
        Ok(())
    })
    .unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn describe(s: &mut Session, p: Value) -> Value {
    let before = s.doc().unwrap().font.clone();
    let r = run(s, "hint.describeSelection", p);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a query changes nothing");
    r
}
