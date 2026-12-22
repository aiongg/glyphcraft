use glyphcraft_geom::Point;
use glyphcraft_model::{Anchor, Guide, Layer, LayerSide, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use super::{ID, in_all_layers};
use crate::*;

/// An open curve (0,0) to (300,300), an open line (600,0) to (700,0), an anchor at (50,650) and a guide along y = 900.
fn layer(id: &str) -> Layer {
    let mut layer = Layer::new("m01", 800.0);
    layer.id = id.into();
    let node = Node::new;
    let (on, off, curve) = (NodeKind::Line, NodeKind::OffCurve, NodeKind::Curve);
    let bend = vec![node(0.0, 0.0, on), node(0.0, 100.0, off), node(200.0, 300.0, off), node(300.0, 300.0, curve)];
    layer.shapes.push(Shape::Path(Path::new(false, bend)));
    layer.shapes.push(Shape::Path(Path::new(false, vec![node(600.0, 0.0, on), node(700.0, 0.0, on)])));
    layer.anchors.push(Anchor::new("top", 50.0, 650.0));
    layer.info.guides.push(Guide { x: 0.0, y: 900.0, ..Default::default() });
    layer
}

/// No modifier at the press, and no snapping after it.
const FREE: (Modifiers, Modifiers) = (Modifiers::NONE, Modifiers::CTRL);

/// The commands a drag from `a` to `b` with the Select All Layers tool asks for, in order. `mods` are the modifiers at
/// the press and those held after it (Ctrl there suspends snapping).
fn drag(layer: &Layer, side: LayerSide, a: (f64, f64), b: (f64, f64), mods: (Modifiers, Modifiers)) -> Vec<Invocation> {
    let mut scene = Scene::new("A", layer.id.clone(), layer);
    scene.side = side;
    let mut tool = make_tool(ID).unwrap();
    let mut selection = Selection::new();
    let mut asked = Vec::new();
    for (kind, (x, y)) in [(PointerKind::Down, a), (PointerKind::Drag, b), (PointerKind::Up, b)] {
        let mods = if kind == PointerKind::Down { mods.0 } else { mods.1 };
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        for action in tool.pointer(&cx, &PointerEvent { kind, pos: Point::new(x, y), mods }).actions {
            match action {
                Action::Select { selection: s } => selection = s,
                Action::Preview { invocation } | Action::Run { invocation } => asked.push(invocation),
                _ => {}
            }
        }
    }
    asked
}

#[test]
fn a_drag_asks_for_the_move_on_every_matching_layer() {
    let master = layer("m01");
    let asked = drag(&master, LayerSide::Foreground, (0.0, 0.0), (30.0, -20.0), FREE);
    let last = asked.last().unwrap();
    let expected = json!({"glyph": "A", "layer": "m01", "points": [[0, 0]], "dx": 30.0, "dy": -20.0, "matchLayers": true});
    assert_eq!((last.id.as_str(), &last.params), ("selection.move", &expected));

    // A backup layer and the background are edited on their own.
    let backup = drag(&layer("backup"), LayerSide::Foreground, (0.0, 0.0), (30.0, -20.0), FREE);
    let background = drag(&master, LayerSide::Background, (0.0, 0.0), (30.0, -20.0), FREE);
    for asked in [backup, background] {
        assert!(!asked.is_empty() && asked.iter().all(|i| i.params.get("matchLayers").is_none()), "{asked:?}");
    }
}

#[test]
fn an_open_end_dropped_on_another_moves_and_joins_nothing() {
    let asked = drag(&layer("m01"), LayerSide::Foreground, (300.0, 300.0), (600.0, 0.0), (Modifiers::NONE, Modifiers::NONE));
    assert!(!asked.is_empty() && asked.iter().all(|i| i.id == "selection.move"), "{asked:?}");
}

#[test]
fn an_alt_drag_on_a_curve_reshapes_it_on_every_matching_layer() {
    let master = layer("m01");
    let on_curve = master.path(0).and_then(|p| p.segment_ending_at(3)).and_then(|s| s.eval(0.5)).unwrap();
    let asked =
        drag(&master, LayerSide::Foreground, (on_curve.x, on_curve.y), (on_curve.x - 40.0, on_curve.y + 40.0), (Modifiers::ALT, Modifiers::ALT));
    let last = asked.last().unwrap();
    assert_eq!((last.id.as_str(), &last.params["matchLayers"], &last.params["segment"]), ("path.reshapeSegment", &json!(true), &json!([0, 3])));
}

#[test]
fn the_edit_view_keys_act_on_every_matching_layer_and_do_not_slide() {
    let master = layer("m01");
    let scene = Scene::new("A", "m01", &master);
    let selection = Selection::from_items([Item::Point(0, 3)]);
    let settings = ToolSettings { slide: true, ..ToolSettings::default() };
    let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings };
    let mut tools = Toolbox::new();
    tools.select(ID).unwrap();
    let mut ran = |key, mods| match tools.key(&cx, &KeyEvent::press(key, mods)).actions.as_slice() {
        [Action::Run { invocation }] => invocation.clone(),
        other => panic!("{key:?}: {other:?}"),
    };
    let moved = ran(Key::Right, Modifiers::SHIFT);
    assert_eq!((moved.id.as_str(), &moved.params["dx"], &moved.params["matchLayers"]), ("selection.move", &json!(10.0), &json!(true)));
    let deleted = ran(Key::Delete, Modifiers::NONE);
    assert_eq!((deleted.id.as_str(), &deleted.params["matchLayers"]), ("edit.delete", &json!(true)));
    assert_eq!(ran(Key::Delete, Modifiers::SHIFT).id, "path.deleteAndBreakInAllMasters");
    let toggled = ran(Key::Return, Modifiers::ALT);
    assert_eq!((toggled.id.as_str(), &toggled.params["keepOutline"]), ("path.toggleNodeTypeInAllMasters", &json!(true)));
    assert_eq!(ran(Key::Tab, Modifiers::NONE).id, "selection.selectNext", "the selection is one for all layers");
}

#[test]
fn shift_v_steps_through_the_three_select_tools() {
    let master = layer("m01");
    let scene = Scene::new("A", "m01", &master);
    let selection = Selection::new();
    let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
    let mut tools = Toolbox::new();
    let mut seen = Vec::new();
    for _ in 0..3 {
        let out = tools.key(&cx, &KeyEvent::press(Key::Char('v'), Modifiers::SHIFT));
        let Some(Action::Run { invocation }) = out.actions.first() else { panic!("Shift+V: {out:?}") };
        let id = invocation.params["tool"].as_str().unwrap().to_string();
        tools.select(&id).unwrap();
        seen.push(id);
    }
    assert_eq!(seen, ["lasso", ID, "select"]);
}

#[test]
fn a_command_without_a_shared_target_or_a_form_for_all_layers_stays_as_it_is() {
    let unchanged = [
        ("selection.move", json!({"glyph": "A", "guides": [{"scope": "local", "index": 0}], "dx": 5, "dy": 0})),
        ("edit.delete", json!({"glyph": "A", "hints": [1]})),
        ("edit.delete", json!({"glyph": "A", "points": []})),
        ("anchor.editName", json!({"anchor": "top"})),
        ("smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": 3})),
        ("edit.deleteInAllMasters", json!({"glyph": "A", "points": [[0, 1]]})),
        ("selection.move", Value::Null),
    ];
    for (id, params) in unchanged {
        let inv = Invocation::new(id, params);
        assert_eq!(in_all_layers(inv.clone()), inv);
    }
    // Every step of a batch is changed on its own (the points that follow a move come first).
    let step = |points: Value, all: bool| {
        let mut params = json!({"glyph": "A", "points": points, "dx": 1.0, "dy": 0.0});
        if all {
            params["matchLayers"] = json!(true);
        }
        json!({"command": "selection.move", "params": params})
    };
    let batch = |all| json!({"label": "Move", "steps": [step(json!([[0, 2]]), all), step(json!([[0, 3]]), all)]});
    assert_eq!(in_all_layers(Invocation::new("command.batch", batch(false))).params, batch(true));
}
