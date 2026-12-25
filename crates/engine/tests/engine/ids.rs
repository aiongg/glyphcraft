//! The numbers of the axes and styles of an open document (`glyphcraft_model::ids`): what a command, undo and a preview do
//! to them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, AxisId, Font, Instance, StyleId};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font with the axes Weight and Width and the styles Light and Bold.
fn opened() -> Session {
    let mut f = Font::new("Test Sans");
    let axis = |name: &str, tag: &str| Axis { name: name.into(), tag: tag.into(), ..Axis::default() };
    let style = |name: &str, at: f64| Instance { name: name.into(), location: vec![at, 100.0], ..Instance::default() };
    f.axes = Arc::new(vec![axis("Weight", "wght"), axis("Width", "wdth")]);
    for m in Arc::make_mut(&mut f.masters) {
        m.location = vec![400.0, 100.0];
    }
    f.instances = Arc::new(vec![style("Light", 300.0), style("Bold", 700.0)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn axes(s: &Session) -> Vec<AxisId> {
    s.font().unwrap().axes.iter().map(|axis| axis.id).collect()
}

fn styles(s: &Session) -> Vec<StyleId> {
    s.font().unwrap().instances.iter().map(|style| style.style_id).collect()
}

/// The place of each of `now` in `before`; `None` for one that is new.
fn which<T: PartialEq>(before: &[T], now: &[T]) -> Vec<Option<usize>> {
    now.iter().map(|one| before.iter().position(|was| was == one)).collect()
}

#[test]
fn an_axis_and_a_style_stay_the_same_ones_through_every_command() {
    // The command, and which of the axes and styles from before it leaves where.
    let cases = [
        ("font.axes.reorder", json!({"order": [1, 0]}), vec![Some(1), Some(0)], vec![Some(0), Some(1)]),
        ("font.axes.set", json!({"axis": 0, "name": "Boldness", "tag": "BOLD"}), vec![Some(0), Some(1)], vec![Some(0), Some(1)]),
        ("font.axes.add", json!({"tag": "opsz"}), vec![Some(0), Some(1), None], vec![Some(0), Some(1)]),
        ("font.axes.remove", json!({"axis": 0}), vec![Some(1)], vec![Some(0), Some(1)]),
        ("font.instance.set", json!({"instances": [0], "styleName": "Thin"}), vec![Some(0), Some(1)], vec![Some(0), Some(1)]),
        ("font.instance.duplicate", json!({"instances": [1], "to": 0}), vec![Some(0), Some(1)], vec![None, Some(0), Some(1)]),
        ("font.instance.remove", json!({"instances": [0]}), vec![Some(0), Some(1)], vec![Some(1)]),
    ];
    for (id, params, of_axes, of_styles) in cases {
        let mut s = opened();
        let before = (axes(&s), styles(&s));
        run(&mut s, id, params);
        let after = (axes(&s), styles(&s));
        assert_eq!((which(&before.0, &after.0), which(&before.1, &after.1)), (of_axes, of_styles), "{id}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!((axes(&s), styles(&s)), before, "{id}, undone");
        run(&mut s, "edit.redo", json!({}));
        assert_eq!((axes(&s), styles(&s)), after, "{id}, done again");
    }
}

#[test]
fn a_new_axis_is_one_axis_in_all_previews_and_never_one_that_was_there() {
    let mut s = opened();
    let mut seen = axes(&s);
    let new = |s: &Session| *axes(s).last().unwrap();
    run(&mut s, "font.axes.add", json!({"tag": "opsz"}));
    seen.push(new(&s));
    run(&mut s, "edit.undo", json!({}));

    // A change that is taken back uses its numbers up, as one that is kept.
    for keep in [false, true] {
        s.begin("Add Axis").unwrap();
        s.preview("font.axes.add", &json!({"tag": "GRAD"})).unwrap();
        let first = new(&s);
        s.preview("font.axes.add", &json!({"tag": "XHGT"})).unwrap();
        assert_eq!(new(&s), first, "the same new axis in every preview");
        assert!(!seen.contains(&first), "keep {keep}: {first:?} was given before, {seen:?}");
        seen.push(first);
        if keep {
            assert!(s.commit().unwrap());
            assert_eq!(new(&s), first);
        } else {
            s.cancel().unwrap();
        }
    }
    run(&mut s, "font.axes.add", json!({"tag": "opsz"}));
    assert!(!seen.contains(&new(&s)));
}
