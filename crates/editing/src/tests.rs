use glyphcraft_engine::CommandSpec;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::LayerSide;
use glyphcraft_engine::params::TargetKind;
use glyphcraft_tools::Selection;
use glyphcraft_tools::extra_nodes::{MAX_CROSSING_POINT_WORK, extra_nodes_within};
use serde_json::{Value, json};

use crate::selection::{KeptSelection, LayerParam, layer_param, selected_paths, selected_segments, selection_targets};
use crate::target::{EditTarget, SceneOptions, active_layer, active_master, edited_glyph, resolve, scene};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Glyph `A` with a closed square (shape 0, nodes 0–3) and an open two-node line (shape 1).
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 600, "y": 100}, {"x": 700, "y": 100}]}));
    s
}

fn edit_a() -> EditTarget {
    EditTarget { glyph: Some("A".into()), ..EditTarget::default() }
}

fn points(list: &[(usize, usize)]) -> Selection {
    let mut sel = Selection::new();
    sel.points.extend(list.iter().copied());
    sel
}

fn spec(id: &'static str, params: &'static str, targets: &'static [TargetKind]) -> CommandSpec {
    CommandSpec {
        id,
        label: "",
        menu: &[],
        shortcut: None,
        params,
        enabled: |_| Ok(()),
        run: |_, _| Ok(Value::Null),
        journal: false,
        targets,
        when: None,
        context: &[],
        files: &[],
        writes_files: false,
        showing_tab: None,
        own_text: &[],
    }
}

#[test]
fn a_target_falls_back_to_the_first_glyph_and_the_current_masters_layer() {
    let s = session();
    let font = s.font().unwrap();
    let first = font.glyphs.first().unwrap().name.clone();
    let missing = EditTarget { glyph: Some("no such glyph".into()), master: Some("no such master".into()), ..EditTarget::default() };
    assert_eq!(edited_glyph(font, &missing), Some(first.as_str()));
    assert_eq!(active_master(font, &missing).map(|m| m.id.as_str()), font.masters.first().map(|m| m.id.as_str()));

    let master = font.masters.first().unwrap().id.clone();
    let layer = font.glyph("A").unwrap().layer(&master).unwrap().id.clone();
    let stale = EditTarget { layer: Some("no such layer".into()), side: LayerSide::Background, ..edit_a() };
    let resolved = resolve(font, &stale).unwrap();
    assert_eq!((resolved.glyph.as_str(), resolved.layer.as_str(), resolved.side), ("A", layer.as_str(), LayerSide::Background));
}

#[test]
fn a_target_edits_the_backup_layer_it_names() {
    let mut s = session();
    let made = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"]}));
    let backup = made["layer"].as_str().unwrap().to_string();
    let font = s.font().unwrap();
    let edit = EditTarget { layer: Some(backup.clone()), ..edit_a() };
    let layer = active_layer(font, &edit).unwrap();
    assert_eq!(layer.id, backup);
    // A backup layer's metrics are its master's.
    assert_eq!(active_master(font, &edit).map(|m| m.id.as_str()), Some(layer.master.as_str()));
    assert_eq!(resolve(font, &edit).unwrap().layer_in(font).map(|l| l.id.as_str()), Some(backup.as_str()));
}

#[test]
fn the_selection_fills_points_segments_and_whole_paths() {
    let s = session();
    let font = s.font().unwrap();
    let sc = scene(font, None, &edit_a(), SceneOptions::default()).unwrap();
    // Every node of the square, and one end of the line.
    let sel = points(&[(0, 0), (0, 1), (0, 2), (0, 3), (1, 0)]);
    assert_eq!(selected_paths(&sc, &sel), vec![0]);

    let with_points = spec("test.points", "{glyph: name, layer?: id, side?, points: [[shape, node]]}", &[TargetKind::Layer, TargetKind::Points]);
    let m = selection_targets(&sc, &sel, &with_points);
    assert_eq!(m["glyph"], json!("A"));
    assert_eq!(m["points"], json!([[0, 0], [0, 1], [0, 2], [0, 3], [1, 0]]));
    assert!(!m.contains_key("side"), "the foreground needs no side");

    let with_segments = spec("test.segments", "{glyph: name, segments: [[shape, node]]}", &[TargetKind::Layer, TargetKind::Segments]);
    let m = selection_targets(&sc, &sel, &with_segments);
    assert_eq!(m["segments"], json!(selected_segments(&sc, &sel).iter().map(|&(s, n)| json!([s, n])).collect::<Vec<_>>()));
    assert!(m["segments"].as_array().unwrap().iter().all(|seg| seg[0] == 0), "the line has one selected end only");

    let with_shapes = spec("test.shapes", "{glyph: name, shapes?: [index]}", &[TargetKind::Layer, TargetKind::Shapes]);
    assert_eq!(selection_targets(&sc, &sel, &with_shapes)["shapes"], json!([0]));
}

#[test]
fn the_background_side_is_given_to_commands_that_take_it() {
    let mut s = session();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "side": "background", "x": 0, "y": 0, "width": 50, "height": 50}));
    let font = s.font().unwrap();
    let edit = EditTarget { side: LayerSide::Background, ..edit_a() };
    let sc = scene(font, None, &edit, SceneOptions::default()).unwrap();
    let sel = points(&[(0, 0)]);
    let takes_side = spec("test.side", "{glyph: name, layer?: id, side?, points}", &[TargetKind::Layer, TargetKind::Points]);
    assert_eq!(selection_targets(&sc, &sel, &takes_side)["side"], json!("background"));
    let no_side = spec("test.noSide", "{glyph: name, layer?: id, points}", &[TargetKind::Layer, TargetKind::Points]);
    assert!(!selection_targets(&sc, &sel, &no_side).contains_key("side"));
}

#[test]
fn a_glyphs_command_gets_the_edited_glyph_and_the_shown_layer() {
    let s = session();
    let font = s.font().unwrap();
    let sc = scene(font, None, &edit_a(), SceneOptions::default()).unwrap();
    let layer_id = spec("test.layer", "{glyphs: [names], layer?: id}", &[TargetKind::Glyphs]);
    let layers = spec("test.layers", "{glyphs: [names], layers?: [ids] (default: the first master)}", &[TargetKind::Glyphs]);
    let master = spec("test.master", "{glyphs: [names], master?: id (default: the first master)}", &[TargetKind::Glyphs]);
    let layer_master = spec("test.layerMaster", "{glyphs: [names], layer?: master id}", &[TargetKind::Glyphs]);
    let every = spec("test.every", "{glyphs: [names], layer?: id (default: every master)}", &[TargetKind::Glyphs]);
    assert_eq!(layer_param(&layer_id), Some(LayerParam::Layer));
    assert_eq!(layer_param(&layers), Some(LayerParam::Layers));
    assert_eq!(layer_param(&master), Some(LayerParam::Master));
    assert_eq!(layer_param(&layer_master), Some(LayerParam::LayerMaster));
    assert_eq!(layer_param(&every), None);

    let m = selection_targets(&sc, &Selection::new(), &layers);
    assert_eq!(m["glyphs"], json!(["A"]));
    assert_eq!(m["layers"], json!([sc.layer_id]));
    let m = selection_targets(&sc, &Selection::new(), &master);
    assert_eq!(m["master"], json!(sc.layer.master));
    assert!(!selection_targets(&sc, &Selection::new(), &every).contains_key("layer"));
}

#[test]
fn reversing_with_only_components_selected_takes_every_path() {
    let s = session();
    let font = s.font().unwrap();
    let sc = scene(font, None, &edit_a(), SceneOptions::default()).unwrap();
    let reverse = spec("path.reverseContours", "{glyph: name, shapes?: [index]}", &[TargetKind::Layer, TargetKind::Shapes]);
    let mut sel = Selection::new();
    sel.shapes.insert(7);
    assert!(!selection_targets(&sc, &sel, &reverse).contains_key("shapes"));
}

#[test]
fn selected_extra_nodes_go_to_corner_component_add() {
    let mut s = session();
    // A vertical line across the square's bottom and top edges.
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 200, "y": 0}, {"x": 200, "y": 400}]}));
    let font = s.font().unwrap();
    let options = SceneOptions { extra_nodes: true, ..SceneOptions::default() };
    let sc = scene(font, None, &edit_a(), options).unwrap();
    let crossings = extra_nodes_within(&sc.layer, MAX_CROSSING_POINT_WORK);
    assert_eq!(sc.extra_nodes.len(), crossings.len());
    let first = crossings.first().expect("the line crosses the square");
    let mut sel = Selection::new();
    sel.intersections.insert(first.key());
    let add = spec("cornerComponent.add", "{glyph: name, points: [[shape, node]]}", &[TargetKind::Points]);
    assert_eq!(selection_targets(&sc, &sel, &add)["extraNodes"], json!([[first.at.x, first.at.y]]));
}

#[test]
fn a_selected_corner_is_deleted_as_a_hint_and_mirrored_alone() {
    let mut s = session();
    run(&mut s, "glyph.newGlyph", json!({"name": "_corner.one"}));
    let nodes = json!([{"x": 0, "y": 50}, {"x": -50, "y": 50}, {"x": -50, "y": 0}, {"x": 25, "y": 0}]);
    run(&mut s, "path.addPath", json!({"glyph": "_corner.one", "closed": false, "nodes": nodes}));
    run(&mut s, "cornerComponent.add", json!({"glyph": "A", "points": [[0, 0], [0, 1]], "corner": "_corner.one"}));
    let font = s.font().unwrap();
    let sc = scene(font, None, &edit_a(), SceneOptions::default()).unwrap();
    let mut sel = points(&[(0, 2)]);
    sel.hints.insert(0);

    let delete = spec("edit.delete", "{glyph: name, points?, hints?}", &[TargetKind::Layer, TargetKind::Points]);
    let m = selection_targets(&sc, &sel, &delete);
    assert_eq!(m["hints"], json!([0]));
    assert_eq!(m["points"], json!([[0, 2]]));

    let mirror = spec("transform.mirrorHorizontal", "{glyph: name, side?, points?, corners?}", &[TargetKind::Layer, TargetKind::Points]);
    let m = selection_targets(&sc, &sel, &mirror);
    assert_eq!(m["corners"], json!([0]));
    assert!(!m.contains_key("points"), "the corner flips alone: {m:?}");
}

#[test]
fn the_kept_selection_drops_what_a_delete_and_an_undo_removed() {
    let mut s = session();
    let mut edit = EditTarget { focus: Some(vec![0, 1]), ..edit_a() };
    let mut kept = KeptSelection::default();
    let left = kept.sync(&s, &mut edit, SceneOptions::default()).unwrap();
    assert_eq!(left.target, None, "the first sync takes the target");
    assert_eq!(kept.target().map(|t| t.glyph.as_str()), Some("A"));
    // The focus belongs to the target the selection had before; a new target starts without it.
    assert_eq!(edit.focus, None);

    edit.focus = Some(vec![0, 1]);
    kept.selection = points(&[(0, 0), (1, 0), (1, 1)]);
    assert!(kept.sync(&s, &mut edit, SceneOptions::default()).is_none(), "nothing changed");
    assert_eq!(kept.selection.points.len(), 3);

    run(&mut s, "edit.delete", json!({"glyph": "A", "shapes": [1]}));
    assert!(kept.sync(&s, &mut edit, SceneOptions::default()).is_none());
    assert_eq!(kept.selection, points(&[(0, 0)]));
    assert_eq!(edit.focus, Some(vec![0]));

    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 10, "y": 0}]}));
    kept.sync(&s, &mut edit, SceneOptions::default());
    kept.selection = points(&[(0, 0), (1, 0)]);
    run(&mut s, "edit.undo", json!({}));
    assert!(kept.sync(&s, &mut edit, SceneOptions::default()).is_none());
    assert_eq!(kept.selection, points(&[(0, 0)]));
}

#[test]
fn what_the_view_hides_leaves_the_kept_selection_with_no_edit_in_between() {
    let s = session();
    let mut edit = edit_a();
    let mut kept = KeptSelection::default();
    let all = SceneOptions { guides: true, ..SceneOptions::default() };
    kept.sync(&s, &mut edit, all);
    kept.selection = points(&[(0, 0)]);
    kept.sync(&s, &mut edit, SceneOptions { anchors: false, ..all });
    assert_eq!(kept.selection, points(&[(0, 0)]), "other things were hidden");
    let hidden = SceneOptions { nodes: false, ..all };
    kept.sync(&s, &mut edit, hidden.for_tool("draw"));
    assert_eq!(kept.selection, points(&[(0, 0)]), "the pen works on nodes that do not show");
    kept.sync(&s, &mut edit, hidden.for_tool("select"));
    assert!(kept.selection.is_empty());
}

#[test]
fn a_global_guide_whose_filter_leaves_the_glyph_out_is_hidden_in_the_scene() {
    let mut s = session();
    let guide = |filter: Option<&str>| glyphcraft_engine::model::Guide { filter: filter.map(str::to_string), ..Default::default() };
    s.edit("guides", |font| {
        for master in std::sync::Arc::make_mut(&mut font.masters) {
            master.guides = vec![guide(None), guide(Some("name == \"B\"")), guide(Some("name == \"A\""))];
        }
        Ok(())
    })
    .unwrap();
    let data = s.glyph_data().unwrap();
    let options = SceneOptions { guides: true, ..SceneOptions::default() };
    let sc = scene(s.font().unwrap(), Some(&data), &edit_a(), options).unwrap();
    assert_eq!(sc.hidden_global_guides, vec![1]);
}

#[test]
fn the_kept_selection_empties_when_the_glyph_or_side_changes() {
    let s = session();
    let mut edit = edit_a();
    let mut kept = KeptSelection::default();
    kept.sync(&s, &mut edit, SceneOptions::default());
    kept.selection = points(&[(0, 0)]);
    edit.focus = Some(vec![0]);

    edit.side = LayerSide::Background;
    let left = kept.sync(&s, &mut edit, SceneOptions::default()).unwrap();
    assert_eq!(left.selection, points(&[(0, 0)]));
    assert_eq!(left.target.map(|t| t.side), Some(LayerSide::Foreground));
    assert!(kept.selection.points.is_empty());
    assert_eq!(edit.focus, None);

    edit.glyph = Some("B".into());
    let left = kept.sync(&s, &mut edit, SceneOptions::default()).unwrap();
    assert_eq!(left.target.map(|t| t.glyph), Some("A".into()));
    assert_eq!(kept.target().map(|t| t.glyph.as_str()), Some("B"));
}

#[test]
fn the_kept_selection_empties_when_another_font_with_the_same_glyph_and_layer_becomes_active() {
    let mut s = session();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 50, "height": 50}));
    run(&mut s, "document.activate", json!({"index": 0}));
    let (mut edit, mut kept) = (edit_a(), KeptSelection::default());
    kept.sync(&s, &mut edit, SceneOptions::default());
    kept.selection = points(&[(0, 0)]);
    let first = kept.target().cloned().unwrap();

    run(&mut s, "document.activate", json!({"index": 1}));
    let left = kept.sync(&s, &mut edit, SceneOptions::default()).expect("the target is of another font");
    assert_eq!((left.target.as_ref(), left.selection), (Some(&first), points(&[(0, 0)])));
    let second = kept.target().unwrap();
    assert_eq!((&second.glyph, &second.layer, second.side), (&first.glyph, &first.layer, first.side), "only the font tells them apart");
    assert!(kept.selection.is_empty());
}

/// The marks of the interpolation tool name a node as the commands take it, on the edited layer, though the layer below
/// keeps the curve and may list the path from another node on.
#[test]
fn a_mark_names_its_node_on_the_edited_layer() {
    use glyphcraft_engine::model::NodeKind::{Curve, Line, OffCurve};
    use glyphcraft_engine::model::{Node, Path, Shape};
    use glyphcraft_tools::hoi::Toward;

    let path = |wide: f64, turn: usize| {
        let places = [(0.0, Curve), (100.0, Line), (200.0, Line), (300.0, Line), (400.0, OffCurve), (500.0, OffCurve)];
        let mut nodes: Vec<Node> = places.iter().map(|&(x, kind)| Node::new(x + wide, wide, kind)).collect();
        nodes.rotate_right(turn);
        Shape::Path(Path::new(true, nodes))
    };
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    run(&mut s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 700}}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    s.edit("paths", |font| {
        let mut g = font.glyph_mut("A")?;
        for (id, wide, turn) in [(&ids[0], 0.0, 2), (&ids[1], 40.0, 0)] {
            g.layer_mut(id).unwrap().shapes = vec![path(wide, turn)];
        }
        Ok(())
    })
    .unwrap();
    for (layer, toward, begins) in [(&ids[0], Toward::Up, 2), (&ids[1], Toward::Down, 0)] {
        let edit = EditTarget { layer: Some(layer.clone()), ..edit_a() };
        let marks = crate::marks::hoi_marks(s.font().unwrap(), &edit, None).unwrap();
        // The nodes in the order of the path, by where they are on the lighter layer.
        let named: Vec<(usize, f64, f64)> = marks.spans.iter().map(|m| (m.node, m.lower.x, m.upper.x)).collect();
        let wanted: Vec<(usize, f64, f64)> = (0..6).map(|k| ((k + begins) % 6, 100.0 * k as f64, 100.0 * k as f64 + 40.0)).collect();
        assert_eq!(named, wanted, "{toward:?}");
        assert!(marks.spans.iter().all(|m| m.toward == toward));
    }
}

/// Runs `change` on the first master's layer of `A` as one step.
fn change(s: &mut Session, change: impl Fn(&mut glyphcraft_engine::model::Layer)) {
    s.edit("change", |font| {
        let first = font.masters.first().unwrap().id.clone();
        change(font.glyph_mut("A")?.layer_mut(&first).unwrap());
        Ok(())
    })
    .unwrap();
}

/// A stored hint that is neither a PostScript hint nor an attachment.
fn other_hint() -> glyphcraft_engine::model::Hint {
    let value = glyphcraft_engine::model::plist::Value::Dict(Default::default());
    glyphcraft_engine::model::Hint::new(glyphcraft_engine::model::Family::Glyphs, value)
}

/// Components, guides, notes and hints stay selected when their place in the list changes, move or not, and go with what
/// was deleted.
#[test]
fn things_without_nodes_stay_selected_too() {
    use glyphcraft_engine::model::{Component, Guide, Shape};
    use glyphcraft_tools::{GuideRef, GuideScope, Item};
    let mut s = session();
    let note = |x: f64| json!({"glyph": "A", "type": "circle", "position": [x, 0.0]});
    for x in [10.0, 20.0, 30.0] {
        run(&mut s, "annotation.add", note(x));
        run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "A", "origin": x, "size": 50}));
    }
    // An instruction before the hints: these are numbered among themselves.
    change(&mut s, |layer| {
        layer.info.hints.insert(0, other_hint());
        layer.shapes.extend([10.0, 20.0, 30.0].map(|x| Shape::Component(Component::new("B", x, 0.0))));
        layer.info.guides = [10.0, 20.0, 30.0].map(|x| Guide { x, ..Guide::default() }).to_vec();
    });
    let guide = |index| Item::Guide(GuideRef { scope: GuideScope::Local, index });
    let second = Selection::from_items([Item::Shape(3), guide(1), Item::Annotation(1), Item::Hint(1)]);
    let options = SceneOptions { guides: true, ..SceneOptions::default() };
    let (mut edit, mut kept) = (edit_a(), KeptSelection::default());
    kept.sync(&s, &mut edit, options);
    kept.selection = second.clone();
    kept.sync(&s, &mut edit, options);
    assert_eq!(kept.selection, second);

    // The first of each goes, and another instruction comes.
    change(&mut s, |layer| {
        layer.shapes.remove(2);
        layer.info.guides.remove(0);
        layer.info.annotations.remove(0);
        layer.info.hints.remove(1);
        layer.info.hints.insert(0, other_hint());
    });
    kept.sync(&s, &mut edit, options);
    let first = Selection::from_items([Item::Shape(2), guide(0), Item::Annotation(0), Item::Hint(0)]);
    assert_eq!(kept.selection, first);
    // They move.
    change(&mut s, |layer| {
        layer.shapes[2] = Shape::Component(Component::new("B", 25.0, 5.0));
        layer.info.guides[0].x = 25.0;
        layer.info.annotations[0].x = 25.0;
    });
    kept.sync(&s, &mut edit, options);
    assert_eq!(kept.selection, first);
    // They go, and others take their numbers.
    change(&mut s, |layer| {
        layer.shapes.remove(2);
        layer.info.guides.remove(0);
        layer.info.annotations.remove(0);
        layer.info.hints.remove(2);
    });
    kept.sync(&s, &mut edit, options);
    assert_eq!(kept.selection, Selection::new());

    run(&mut s, "edit.undo", json!({"steps": 3}));
    kept.sync(&s, &mut edit, options);
    assert_eq!(kept.selection, second);
}

/// The window can give a selection and a focus the numbers of the changed font before they are brought in line with it. The result is
/// the same as without that, and what was selected before the step is still what undo brings back.
#[test]
fn a_selection_with_the_new_numbers_already_is_no_other_choice() {
    use glyphcraft_engine::model::{Component, Shape};
    for already in [false, true] {
        let mut s = session();
        let (mut edit, mut kept) = (edit_a(), KeptSelection::default());
        kept.sync(&s, &mut edit, SceneOptions::default());
        kept.selection = points(&[(0, 1)]);
        edit.focus = Some(vec![0]);
        kept.sync(&s, &mut edit, SceneOptions::default());
        change(&mut s, |layer| layer.shapes.insert(0, Shape::Component(Component::new("B", 0.0, 0.0))));
        if already {
            kept.selection = points(&[(1, 1)]);
            edit.focus = Some(vec![1]);
        }
        kept.sync(&s, &mut edit, SceneOptions::default());
        assert_eq!((&kept.selection, &edit.focus), (&points(&[(1, 1)]), &Some(vec![1])), "{already}");
        run(&mut s, "edit.undo", json!({}));
        kept.sync(&s, &mut edit, SceneOptions::default());
        assert_eq!((&kept.selection, &edit.focus), (&points(&[(0, 1)]), &Some(vec![0])), "{already}, undone");
    }
}

/// Undo and redo while another side shows bring nothing back there, and the side they changed keeps what redo needs.
/// Another document starts with nothing selected.
#[test]
fn undo_brings_back_the_selection_of_its_own_document_and_side() {
    let mut s = session();
    let font = s.font().unwrap().clone();
    let (mut edit, mut kept) = (edit_a(), KeptSelection::default());
    let sync = |s: &Session, kept: &mut KeptSelection, edit: &mut EditTarget| drop(kept.sync(s, edit, SceneOptions::default()));
    sync(&s, &mut kept, &mut edit);
    kept.selection = points(&[(0, 1)]);
    sync(&s, &mut kept, &mut edit);
    change(&mut s, |layer| layer.width += 10.0);
    sync(&s, &mut kept, &mut edit);
    kept.selection = points(&[(0, 3)]);
    sync(&s, &mut kept, &mut edit);

    run(&mut s, "edit.undo", json!({}));
    sync(&s, &mut kept, &mut edit);
    assert_eq!(kept.selection, points(&[(0, 1)]));
    run(&mut s, "edit.redo", json!({}));
    sync(&s, &mut kept, &mut edit);
    assert_eq!(kept.selection, points(&[(0, 3)]));

    edit.side = LayerSide::Background;
    sync(&s, &mut kept, &mut edit);
    run(&mut s, "edit.undo", json!({}));
    sync(&s, &mut kept, &mut edit);
    assert!(kept.selection.is_empty(), "the background had nothing selected");
    edit.side = LayerSide::Foreground;
    sync(&s, &mut kept, &mut edit);
    assert!(kept.selection.is_empty(), "it did not show when the step was undone");
    run(&mut s, "edit.redo", json!({}));
    sync(&s, &mut kept, &mut edit);
    assert_eq!(kept.selection, points(&[(0, 3)]));

    // The same drawing in another document, which shares it.
    s.add_document(font, None).unwrap();
    sync(&s, &mut kept, &mut edit);
    assert!(kept.selection.is_empty(), "nothing was selected in it yet");
}

/// What happens while a change with a preview runs.
enum Meanwhile {
    Preview(&'static str, Value),
    Select(Selection),
    Focus(Vec<usize>),
    Show(&'static str),
}

/// A change with a preview that ends without a step leaves the selection as it was when it began, though a preview in
/// between took away what was selected. What the person selected meanwhile stays, and so does what is selected after
/// another glyph was shown.
#[test]
fn a_change_that_ends_where_it_began_keeps_the_selection() {
    use Meanwhile::{Focus, Preview, Select, Show};
    let node = || points(&[(0, 1)]);
    let anchor = || Selection { anchors: ["top".to_string()].into(), ..Selection::default() };
    let delete = || Preview("edit.delete", json!({"glyph": "A", "points": [[0, 1]]}));
    let remove = || Preview("anchor.remove", json!({"glyph": "A", "anchors": ["top"]}));
    let nothing = || Preview("selection.move", json!({"glyph": "A", "points": [[0, 1]], "dx": 0, "dy": 0}));
    let other = || Select(points(&[(0, 2)]));
    // What was selected, what happens, whether it is committed, and what is selected and in focus then.
    let rows = [
        ("a node that comes back", node(), vec![delete(), nothing()], true, node(), None),
        ("the same, cancelled", node(), vec![delete(), nothing()], false, node(), None),
        ("cancelled without its node", node(), vec![delete()], false, node(), None),
        ("an anchor that comes back", anchor(), vec![remove(), nothing()], true, anchor(), None),
        ("cancelled without its anchor", anchor(), vec![remove()], false, anchor(), None),
        ("another node, committed", node(), vec![delete(), nothing(), other()], true, points(&[(0, 2)]), None),
        ("another node, cancelled", node(), vec![nothing(), other()], false, points(&[(0, 2)]), None),
        (
            "another node, which a preview takes away",
            node(),
            vec![other(), Preview("edit.delete", json!({"glyph": "A", "points": [[0, 2]]}))],
            false,
            points(&[(0, 2)]),
            None,
        ),
        ("a focus", node(), vec![nothing(), Focus(vec![0])], true, node(), Some(vec![0])),
        ("another glyph and back", node(), vec![nothing(), Show("B"), Show("A")], true, Selection::new(), None),
    ];
    for (row, before, meanwhile, commit, after, focus) in rows {
        let mut s = session();
        run(&mut s, "path.addRectangle", json!({"glyph": "B", "x": 0, "y": 0, "width": 50, "height": 50}));
        run(&mut s, "anchor.add", json!({"glyph": "A", "name": "top", "x": 200, "y": 400}));
        let (mut edit, mut kept) = (edit_a(), KeptSelection::default());
        kept.sync(&s, &mut edit, SceneOptions::default());
        kept.selection = before;
        kept.sync(&s, &mut edit, SceneOptions::default());
        s.begin("change").unwrap();
        for step in meanwhile {
            match step {
                Preview(id, params) => drop(s.preview(id, &params).unwrap_or_else(|e| panic!("{row}: {id}: {e}"))),
                Select(selection) => kept.selection = selection,
                Focus(paths) => edit.focus = Some(paths),
                Show(glyph) => edit.glyph = Some(glyph.into()),
            }
            kept.sync(&s, &mut edit, SceneOptions::default());
        }
        if commit {
            assert!(!s.commit().unwrap(), "{row}");
        } else {
            s.cancel().unwrap();
        }
        kept.sync(&s, &mut edit, SceneOptions::default());
        assert_eq!((kept.selection, edit.focus), (after, focus), "{row}");
    }
}

/// What a preview's reply selects is not the person's choice: a cancelled change brings back what was selected.
#[test]
fn a_previews_reply_is_not_a_choice() {
    let mut s = session();
    let (mut edit, mut kept) = (edit_a(), KeptSelection::default());
    kept.sync(&s, &mut edit, SceneOptions::default());
    kept.selection = points(&[(0, 1)]);
    kept.sync(&s, &mut edit, SceneOptions::default());
    s.begin("change").unwrap();
    s.preview("selection.move", &json!({"glyph": "A", "points": [[0, 1]], "dx": 0, "dy": 0})).unwrap();
    kept.after_command(&s, &mut edit, Some(points(&[(0, 2)])));
    kept.sync(&s, &mut edit, SceneOptions::default());
    assert_eq!(kept.selection, points(&[(0, 2)]));
    s.cancel().unwrap();
    kept.sync(&s, &mut edit, SceneOptions::default());
    assert_eq!(kept.selection, points(&[(0, 1)]));
}

/// A glyph that undo brings back, after it was removed or renamed, has its selection again.
#[test]
fn a_glyph_that_comes_back_has_its_selection_again() {
    for (id, params) in
        [("glyph.removeGlyph", json!({"glyphs": ["A"]})), ("glyph.rename", json!({"glyph": "A", "newName": "A.x", "updateInfo": false}))]
    {
        let mut s = session();
        let (mut edit, mut kept) = (edit_a(), KeptSelection::default());
        kept.sync(&s, &mut edit, SceneOptions::default());
        kept.selection = points(&[(0, 1)]);
        for step in [None, Some((id, params)), Some(("edit.undo", json!({})))] {
            if let Some((id, params)) = step {
                run(&mut s, id, params);
            }
            kept.sync(&s, &mut edit, SceneOptions::default());
        }
        assert_eq!(kept.selection, points(&[(0, 1)]), "{id}");
    }
}

/// A command that was given no layer worked on the first master's: its reply is no selection for another layer.
#[test]
fn a_reply_without_a_layer_is_of_the_first_master() {
    let s = session();
    let font = s.font().unwrap();
    let first = resolve(font, &edit_a()).unwrap();
    let other = crate::Target { layer: "another".into(), ..first.clone() };
    let returned = |layer: Option<&str>, target: &crate::Target| {
        let mut selection = json!({"glyph": "A", "points": [[0, 1]]});
        if let Some(layer) = layer {
            selection["layer"] = json!(layer);
        }
        crate::selection::returned_selection(font, &json!({ "selection": selection }), target).is_some()
    };
    assert_eq!((returned(None, &first), returned(None, &other)), (true, false));
    assert_eq!((returned(Some("another"), &first), returned(Some("another"), &other)), (false, true));
}

/// A batch selects what its one step on the open layer returned. Of several steps there each returns its own part.
#[test]
fn a_batch_selects_what_its_only_step_on_the_layer_returned() {
    let s = session();
    let font = s.font().unwrap();
    let target = resolve(font, &edit_a()).unwrap();
    let step = |glyph: &str, node: usize| json!({"selection": {"glyph": glyph, "points": [[0, node]]}});
    let returned = |steps: Value| crate::selection::returned_selection(font, &json!({ "results": steps }), &target);
    assert_eq!(returned(json!([step("B", 2), step("A", 1), {}])), Some(points(&[(0, 1)])));
    assert_eq!(returned(json!([step("A", 1), step("A", 2)])), None);
    assert_eq!(returned(json!([step("B", 1)])), None);
}
