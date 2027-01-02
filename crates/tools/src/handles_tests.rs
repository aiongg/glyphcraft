//! Image and gradient-knob gestures before the toolbox ([`crate::handles`]).

use glyphcraft_geom::Point;
use glyphcraft_model::plist::openstep::parse_value;
use glyphcraft_model::{Family, Font, Gradient, GradientKind, Hint, Ids, Image, Layer, Path, Shape, ShapeId, Transform};
use serde_json::json;

use crate::event::PointerKind::{Down, Drag, Up};
use crate::handles::{CompatEnd, Handles, SceneImage, TtBadge};
use crate::image::ImageGeom;
use crate::*;

const NONE: Modifiers = Modifiers::NONE;

/// A square path (0,0)-(100,100) with a linear gradient from its bottom-left to its top-right corner, on a
/// full-colour layer, and a 200 × 100 image placed at (300, 0) unless `image_at` says otherwise.
fn layer() -> Layer {
    let mut layer = Layer::new("m01", 600.0);
    layer.info.attrs.full_color = true;
    let mut square = Path::rect(0.0, 0.0, 100.0, 100.0);
    square.info.attrs.gradient = Some(Gradient {
        kind: GradientKind::Linear { start: Point::new(0.0, 0.0), end: Point::new(1.0, 1.0) },
        stops: Vec::new(),
        extend: Default::default(),
    });
    layer.shapes.push(Shape::Path(square));
    layer
}

struct Shell {
    layer: Layer,
    image: Option<SceneImage>,
    compat_ends: Vec<CompatEnd>,
    tt_badges: Vec<TtBadge>,
    selection: Selection,
    settings: ToolSettings,
    handles: Handles,
    actions: Vec<Action>,
}

impl Shell {
    fn new(image_at: (f64, f64)) -> Self {
        let image = Image { path: Some("a.png".into()), transform: Transform::translate(image_at.0, image_at.1), ..Default::default() };
        let geom = ImageGeom::new(&image, Some((200.0, 100.0)));
        Self {
            layer: layer(),
            image: Some(SceneImage { geom, shown: true }),
            compat_ends: Vec::new(),
            tt_badges: Vec::new(),
            selection: Selection::new(),
            settings: ToolSettings::default(),
            handles: Handles::default(),
            actions: Vec::new(),
        }
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut Handles, &Context<'_>) -> R) -> R {
        let mut scene = Scene::new("A", "m01", &self.layer);
        scene.image = self.image.clone();
        scene.compat_ends = self.compat_ends.clone();
        scene.tt_badges = self.tt_badges.clone();
        let cx = Context { scene: &scene, view: View::default(), selection: &self.selection, settings: self.settings };
        f(&mut self.handles, &cx)
    }

    fn pointer(&mut self, tool: &str, kind: PointerKind, x: f64, y: f64, mods: Modifiers) -> Option<Output> {
        let out = self.with(|h, cx| h.pointer(cx, tool, &PointerEvent::new(kind, x, y, mods), false));
        for a in out.iter().flat_map(|o| o.actions.iter()) {
            if let Action::Select { selection } = a {
                self.selection = selection.clone();
            }
            self.actions.push(a.clone());
        }
        out
    }

    fn drag(&mut self, tool: &str, a: (f64, f64), b: (f64, f64), mods: Modifiers) {
        self.pointer(tool, Down, a.0, a.1, mods);
        self.pointer(tool, Drag, (a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, mods);
        self.pointer(tool, Drag, b.0, b.1, mods);
        self.pointer(tool, Up, b.0, b.1, mods);
    }

    fn last_preview(&self) -> Option<&Invocation> {
        self.actions.iter().rev().find_map(|a| match a {
            Action::Preview { invocation } => Some(invocation),
            _ => None,
        })
    }
}

#[test]
fn dragging_the_image_selects_it_and_moves_it_in_one_step() {
    let mut shell = Shell::new((300.0, 0.0));
    shell.selection = Selection::from_items([Item::Point(0, 0)]);
    shell.drag("select", (350.0, 50.0), (370.0, 50.0), NONE);
    assert!(shell.handles.image_selected());
    assert!(shell.selection.is_empty(), "the image alone is selected");
    assert_eq!(shell.actions.iter().filter(|a| matches!(a, Action::Begin { .. })).count(), 1);
    assert_eq!(shell.actions.first(), Some(&Action::Select { selection: Selection::new() }));
    assert!(matches!(shell.actions.get(1), Some(Action::Begin { label }) if label == "Move Image"), "{:?}", shell.actions);
    let step = shell.last_preview().unwrap();
    assert_eq!(step.id, "image.setTransform");
    assert_eq!(step.params["x"], json!(320.0));
    assert_eq!(step.params["glyph"], "A");
    assert_eq!(shell.actions.last(), Some(&Action::Commit));
    assert!(!shell.handles.busy());
}

#[test]
fn a_node_over_the_image_wins_and_a_locked_or_hidden_image_takes_nothing() {
    let mut shell = Shell::new((0.0, 0.0));
    assert!(shell.pointer("select", Down, 100.0, 0.0, NONE).is_none(), "the square's corner lies over the image");
    assert!(!shell.handles.image_selected());
    assert!(shell.pointer("select", Down, 150.0, 50.0, NONE).is_some(), "bare image");
    shell.pointer("select", Up, 150.0, 50.0, NONE);
    for (locked, shown) in [(true, true), (false, false)] {
        let mut shell = Shell::new((300.0, 0.0));
        if let Some(image) = shell.image.as_mut() {
            image.geom.locked = locked;
            image.shown = shown;
        }
        assert!(shell.pointer("select", Down, 350.0, 50.0, NONE).is_none());
    }
}

#[test]
fn a_locked_image_that_was_selected_by_its_row_takes_no_change() {
    let mut shell = Shell::new((300.0, 0.0));
    if let Some(image) = shell.image.as_mut() {
        image.geom.locked = true;
    }
    shell.handles.select_image();
    shell.with(|handles, cx| handles.sync(cx));
    assert!(shell.handles.image_selected());
    for key in [Key::Delete, Key::Left] {
        assert!(shell.with(|handles, cx| handles.key(cx, "select", &KeyEvent::press(key, NONE), false)).is_none());
    }
    for tool in ["rotate", "scale"] {
        assert!(shell.pointer(tool, Down, 350.0, 50.0, NONE).is_some(), "the toolbox would take the whole letter");
        shell.pointer(tool, Up, 370.0, 90.0, NONE);
    }
    shell.drag("select", (500.0, 100.0), (550.0, 100.0), NONE);
    assert_eq!(shell.last_preview(), None, "{:?}", shell.actions);
    assert!(!shell.handles.image_selected(), "a click with the Select tool lets go of it");
}

#[test]
fn ctrl_alt_on_a_knob_of_the_selected_image_crops_it() {
    let mut shell = Shell::new((300.0, 0.0));
    shell.settings.bounding_box = true;
    shell.pointer("select", Down, 350.0, 50.0, NONE);
    shell.pointer("select", Up, 350.0, 50.0, NONE);
    assert!(shell.handles.image_selected());
    let ctrl_alt = Modifiers { ctrl: true, alt: true, ..NONE };
    shell.drag("select", (500.0, 100.0), (480.0, 90.0), ctrl_alt);
    assert_eq!(shell.last_preview().map(|i| i.id.as_str()), Some("image.setCrop"), "{:?}", shell.actions);
    shell.drag("select", (500.0, 100.0), (550.0, 100.0), NONE);
    assert_eq!(shell.last_preview().map(|i| i.id.as_str()), Some("image.setTransform"), "a plain knob drag scales");
}

#[test]
fn a_gradient_knob_drags_before_the_node_under_it() {
    let mut shell = Shell::new((300.0, 0.0));
    assert!(shell.pointer("select", Down, 100.0, 100.0, NONE).is_none(), "no knobs while the path is not selected");
    shell.selection = Selection::from_items([Item::Point(0, 0)]);
    shell.drag("select", (100.0, 100.0), (150.0, 120.0), NONE);
    assert!(matches!(shell.actions.first(), Some(Action::Begin { label }) if label == "Set Gradient Position"), "{:?}", shell.actions);
    let step = shell.last_preview().unwrap();
    assert_eq!(step.id, "attributes.setGradientPosition");
    assert_eq!(step.params, json!({"glyph": "A", "layer": "m01", "shapes": [0], "start": [0.0, 0.0], "end": [150.0, 120.0]}));
    assert_eq!(shell.actions.last(), Some(&Action::Commit));
    // Another tool reaches no knob.
    assert!(shell.pointer("draw", Down, 100.0, 100.0, NONE).is_none());
}

#[test]
fn arrows_and_delete_act_on_the_selected_image() {
    let mut shell = Shell::new((300.0, 0.0));
    let key = |shell: &mut Shell, key: Key, mods: Modifiers| shell.with(|h, cx| h.key(cx, "select", &KeyEvent::press(key, mods), false));
    assert!(key(&mut shell, Key::Left, NONE).is_none(), "nothing selected");
    shell.pointer("select", Down, 350.0, 50.0, NONE);
    shell.pointer("select", Up, 350.0, 50.0, NONE);
    let out = key(&mut shell, Key::Right, Modifiers::SHIFT).unwrap();
    let Some(Action::Run { invocation }) = out.actions.first() else { panic!("{out:?}") };
    assert_eq!(invocation.id, "selection.move");
    assert_eq!(invocation.params, json!({"glyph": "A", "layer": "m01", "dx": 10.0, "dy": 0.0, "image": true}));
    let out = key(&mut shell, Key::Delete, NONE).unwrap();
    let Some(Action::Run { invocation }) = out.actions.first() else { panic!("{out:?}") };
    assert_eq!(invocation.id, "edit.delete");
    assert_eq!(invocation.params["image"], true);
    assert!(key(&mut shell, Key::Char('x'), NONE).is_none());
}

fn runs_of(shell: &Shell) -> Vec<&Invocation> {
    shell
        .actions
        .iter()
        .filter_map(|a| match a {
            Action::Run { invocation } => Some(invocation),
            _ => None,
        })
        .collect()
}

/// Line ends of the shapes 0, 1 and 2 of layer `m02`.
fn compat_ends() -> Vec<CompatEnd> {
    [(500.0, 0), (520.0, 1), (800.0, 2)].into_iter().map(|(x, shape)| CompatEnd { at: Point::new(x, 0.0), layer: "m02".into(), shape }).collect()
}

#[test]
fn a_line_end_dropped_on_another_swaps_the_two_shapes_and_beyond_reach_does_nothing() {
    let mut shell = Shell::new((1000.0, 0.0));
    shell.compat_ends = compat_ends();
    shell.drag("select", (500.0, 0.0), (521.0, 0.0), NONE);
    let runs = runs_of(&shell);
    assert_eq!(runs.len(), 1, "{:?}", shell.actions);
    assert_eq!(runs[0].id, "glyph.swapShapes");
    assert_eq!(runs[0].params, json!({"glyph": "A", "layer": "m02", "a": 0, "b": 1}));

    let mut shell = Shell::new((1000.0, 0.0));
    shell.compat_ends = compat_ends();
    shell.drag("select", (500.0, 0.0), (600.0, 0.0), NONE);
    assert!(runs_of(&shell).is_empty(), "no end within three radii: {:?}", shell.actions);
    // Escape ends a drag without a swap.
    shell.pointer("select", Down, 500.0, 0.0, NONE);
    shell.pointer("select", Drag, 521.0, 0.0, NONE);
    let out = shell.with(|h, cx| h.key(cx, "select", &KeyEvent::press(Key::Escape, NONE), false));
    assert!(out.is_some_and(|o| o.handled));
    assert!(shell.pointer("select", Up, 521.0, 0.0, NONE).is_none(), "the drag is over");
    assert!(runs_of(&shell).is_empty());
    // A busy tool or another tool gets the press.
    let busy = shell.with(|h, cx| h.pointer(cx, "select", &PointerEvent::new(Down, 500.0, 0.0, NONE), true));
    assert!(busy.is_none());
    assert!(shell.pointer("draw", Down, 500.0, 0.0, NONE).is_none());
}

/// While a line end is held, a script removes its layer or a shape before it.
#[test]
fn a_line_end_whose_layer_or_shape_changed_meanwhile_swaps_nothing() {
    let end = |layer: &str, x: f64, shape: usize| CompatEnd { at: Point::new(x, 0.0), layer: layer.into(), shape };
    let cases = [("another layer", vec![end("m03", 500.0, 0), end("m03", 520.0, 1)]), ("a shape before it", vec![end("m02", 520.0, 0)])];
    for (what, now) in cases {
        let mut shell = Shell::new((1000.0, 0.0));
        shell.compat_ends = compat_ends();
        shell.pointer("select", Down, 500.0, 0.0, NONE);
        shell.compat_ends = now;
        shell.pointer("select", Drag, 521.0, 0.0, NONE);
        shell.pointer("select", Up, 521.0, 0.0, NONE);
        assert!(runs_of(&shell).is_empty(), "{what}: {:?}", shell.actions);
    }
}

#[test]
fn an_instructor_badge_selects_on_a_click_moves_on_a_drop_and_delete_removes_it() {
    let mut shell = Shell::new((300.0, 0.0));
    // A vertical instruction's badge stands 16 points left of its point (100, 0).
    shell.tt_badges = vec![TtBadge {
        index: 0,
        id: ShapeId::default(),
        anchor: Point::new(100.0, 0.0),
        horizontal: false,
        offset: true,
        slot: 0,
        target_node: Some((0, 99)),
    }];
    let tool = "trueTypeInstructor";
    shell.pointer(tool, Down, 84.0, 0.0, NONE);
    shell.pointer(tool, Up, 84.0, 0.0, NONE);
    assert_eq!(shell.handles.instructions(), &[0]);
    shell.pointer(tool, Down, 84.0, 0.0, Modifiers::SHIFT);
    shell.pointer(tool, Up, 84.0, 0.0, Modifiers::SHIFT);
    assert!(shell.handles.instructions().is_empty(), "Shift toggles");

    shell.drag(tool, (84.0, 0.0), (0.0, 0.0), NONE);
    let runs = runs_of(&shell);
    assert_eq!(runs.len(), 1, "{:?}", shell.actions);
    assert_eq!(runs[0].id, "hint.tt.moveInstruction");
    assert_eq!(runs[0].params["instruction"], 0);
    assert_eq!(runs[0].params["point"][0], 0, "the square is path 0");
    assert!(runs[0].params["point"][1].is_u64());
    // A drag another tool's choice ends moves nothing at the release.
    shell.pointer(tool, Down, 84.0, 0.0, NONE);
    shell.pointer(tool, Drag, 0.0, 0.0, NONE);
    assert!(shell.handles.busy());
    assert!(shell.with(|h, _| h.cancel()).handled);
    assert!(!shell.handles.busy());
    assert!(shell.pointer("select", Up, 0.0, 0.0, NONE).is_none());
    assert_eq!(runs_of(&shell).len(), 1);
    // Dropped on no node: nothing.
    shell.drag(tool, (84.0, 0.0), (50.0, 50.0), NONE);
    assert_eq!(runs_of(&shell).len(), 1);

    shell.pointer(tool, Down, 84.0, 0.0, NONE);
    shell.pointer(tool, Up, 84.0, 0.0, NONE);
    let out = shell.with(|h, cx| h.key(cx, tool, &KeyEvent::press(Key::Delete, NONE), false)).unwrap();
    let Some(Action::Run { invocation }) = out.actions.first() else { panic!("{out:?}") };
    assert_eq!(invocation.id, "hint.tt.deleteInstructions");
    assert_eq!(invocation.params["instructions"], json!([0]));
    assert!(shell.handles.instructions().is_empty());
    // The other direction's badges are not hit.
    shell.settings.tt_direction = crate::tt_instructor::TtDirection::Horizontal;
    assert!(shell.pointer(tool, Down, 84.0, 0.0, NONE).is_none());
}

/// The badges of `layer`'s instructions, side by side from (100, 0) on.
fn badges_of(layer: &Layer) -> Vec<TtBadge> {
    let badge = |(index, hint): (usize, &Hint)| TtBadge {
        index,
        id: hint.id,
        anchor: Point::new(100.0 + 100.0 * index as f64, 0.0),
        horizontal: false,
        offset: true,
        slot: 0,
        target_node: None,
    };
    layer.info.hints.iter().enumerate().map(badge).collect()
}

/// The selected instructions stay selected when others are deleted, and one that is gone is not replaced by the one after it.
#[test]
fn selected_instructions_are_the_same_ones_when_the_list_changes() {
    let mut font = Font::new("Test");
    let id = font.masters[0].id.clone();
    let hint = || Hint::new(Family::Glyphs, parse_value("{type = TTSnap;}").unwrap());
    font.glyph_mut("A").unwrap().layer_mut(&id).unwrap().info.hints = vec![hint(), hint(), hint()];
    let _ = Ids::of_opened(&mut font, true);
    let mut shell = Shell::new((300.0, 500.0));
    shell.layer = font.glyph("A").unwrap().layers[0].clone();
    shell.tt_badges = badges_of(&shell.layer);
    let tool = "trueTypeInstructor";
    for (x, mods) in [(284.0, NONE), (184.0, Modifiers::SHIFT)] {
        shell.pointer(tool, Down, x, 0.0, mods);
        shell.pointer(tool, Up, x, 0.0, mods);
    }
    assert_eq!(shell.handles.instructions(), [2, 1], "in the order they were picked");
    for expected in [vec![1, 0], vec![0], vec![]] {
        shell.layer.info.hints.remove(0);
        shell.tt_badges = badges_of(&shell.layer);
        shell.with(|handles, cx| handles.sync(cx));
        assert_eq!(shell.handles.instructions(), expected);
    }
}

#[test]
fn a_scale_drag_from_beside_the_centre_line_keeps_that_side() {
    let mut shell = Shell::new((300.0, 0.0));
    shell.pointer("select", Down, 320.0, 20.0, NONE);
    shell.pointer("select", Up, 320.0, 20.0, NONE);
    assert!(shell.handles.image_selected());
    // The centre is (400, 50): the press is 80 units right of it and 1 above.
    shell.drag("scale", (480.0, 51.0), (496.0, 60.0), NONE);
    let step = shell.last_preview().unwrap();
    assert_eq!((step.params["width"].as_f64(), step.params["height"].as_f64()), (Some(240.0), Some(100.0)));
}

#[test]
fn a_press_during_a_tools_gesture_goes_to_the_toolbox() {
    let mut shell = Shell::new((300.0, 0.0));
    let press = PointerEvent::new(Down, 350.0, 50.0, NONE);
    assert!(shell.with(|h, cx| h.pointer(cx, "select", &press, true)).is_none());
    assert!(!shell.handles.busy());
    assert!(shell.with(|h, cx| h.pointer(cx, "select", &press, false)).is_some());
}
