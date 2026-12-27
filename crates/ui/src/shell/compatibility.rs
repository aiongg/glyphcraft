//! What two of the engine's switches do in the window: Edit › Keep Layer Selection in Sync carries the canvas selection
//! to another master of a compatible glyph ([`carried`]), and Edit › Match When Editing makes the window's edits on
//! every compatible layer ([`super::every_weight`]).

use std::collections::HashMap;

use glyphcraft_engine::interp::{Designspace, GlyphSources, Source};
use glyphcraft_engine::model::{Layer, Shape};
use glyphcraft_engine::prelude::*;
use glyphcraft_tools::Selection;

use crate::app::GlyphCraftApp;
use crate::shell::tabs::Was;

/// What stays selected when the canvas has moved from the drawing of `was` to another, while Keep Layer Selection
/// in Sync is on: the same glyph and side, two layers that interpolate with each other (both among the master and
/// intermediate layers, or both of one alternate set), and a glyph whose layers interpolate. Items the new layer does
/// not have are dropped; guides, annotations, hints and intersections are not carried. `None`: the selection starts
/// empty.
pub(crate) fn carried(app: &mut GlyphCraftApp, was: &Was) -> Option<Selection> {
    let (old, new) = (was.target()?, app.view.selected().target()?.clone());
    let selected = &was.selected().selection;
    if !app.view.display.keep_layer_selection_in_sync
        || old.glyph != new.glyph
        || old.side != new.side
        || old.layer == new.layer
        || selected.is_empty()
    {
        return None;
    }
    let font = app.session.font().ok()?;
    let glyph = font.glyph(&new.glyph)?;
    let layer = glyph.layers.iter().find(|l| l.id == new.layer)?.clone();
    let from = glyph.layers.iter().find(|l| l.id == old.layer).cloned();
    let designspace = Designspace::new(font).ok()?;
    let sources = GlyphSources::of(font, &designspace, &new.glyph).ok()?;
    let together = |group: &[Source]| [&old.layer, &new.layer].iter().all(|id| group.iter().any(|s| s.layer_id == **id));
    if !together(&sources.main) && !sources.alternates.iter().any(|set| together(&set.sources)) {
        return None;
    }
    if !app.session.glyph_compat(&new.glyph).is_some_and(|c| c.ok) {
        return None;
    }
    let mut selection = selected.clone();
    if let Some(from) = from {
        // The same nodes, wherever each layer's lists begin.
        let mut by_shape = HashMap::new();
        let there = |&(s, n): &(usize, usize)| match (from.shapes.get(s), layer.shapes.get(s)) {
            (Some(Shape::Path(a)), Some(Shape::Path(b))) => {
                let there = &*by_shape.entry(s).or_insert_with(|| a.counterparts(b));
                there(n).map(|n| (s, n))
            }
            _ => Some((s, n)),
        };
        selection.points = selection.points.iter().filter_map(there).collect();
    }
    Some(carried_selection(&selection, &layer))
}

/// The part of `selection` that resolves on `layer`: nodes and shapes by index, anchors by name.
pub fn carried_selection(selection: &Selection, layer: &Layer) -> Selection {
    Selection {
        points: selection.points.iter().copied().filter(|&(s, n)| matches!(layer.shapes.get(s), Some(Shape::Path(p)) if n < p.nodes.len())).collect(),
        shapes: selection.shapes.iter().copied().filter(|&s| s < layer.shapes.len()).collect(),
        anchors: selection.anchors.iter().filter(|a| layer.anchors.iter().any(|x| x.name == **a)).cloned().collect(),
        ..Selection::default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use glyphcraft_engine::model::Shape;
    use serde_json::{Value, json};

    use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};

    fn shell(app: &mut GlyphCraftApp, id: &str, params: Value) {
        app.sent.push(Msg::Shell(CommandRef::with_params(id, params)));
        app.drain();
        assert!(app.status.is_empty(), "{id}: {}", app.status);
    }

    /// Masters Light (wght 30) and Bold (wght 120); glyph `n` with a rectangle on each, and `o` with a rectangle on
    /// Light only, so its layers do not interpolate.
    fn two_masters() -> GlyphCraftApp {
        let mut s = Session::with_document();
        let mut run = |id: &str, params: Value| {
            s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
        };
        run("font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
        run("font.master.add", json!({}));
        run("font.master.setAxisLocation", json!({"masters": [0], "location": [30]}));
        run("font.master.setAxisLocation", json!({"masters": [1], "location": [120]}));
        let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
        for (id, width) in ids.iter().zip([100, 300]) {
            s.execute("path.addRectangle", &json!({"glyph": "n", "layer": id, "x": 50, "y": 0, "width": width, "height": 500})).unwrap();
        }
        s.execute("path.addRectangle", &json!({"glyph": "o", "layer": ids[0], "x": 50, "y": 0, "width": 100, "height": 500})).unwrap();
        GlyphCraftApp::with_edit_tab(s, Arc::new(Host::builder(APP).build()))
    }

    /// Edits `glyph` on the first master, selects node 2 of path 0, and shows the second master: the selection then.
    fn select_then_switch(app: &mut GlyphCraftApp, glyph: &str) -> Vec<(usize, usize)> {
        app.sent.push(Msg::View(ViewMsg::SelectGlyph(glyph.into())));
        shell(app, "view.selectMaster", json!({"master": 0}));
        app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 2)]));
        shell(app, "view.selectMaster", json!({"master": 1}));
        app.view.selected().selection.points.iter().copied().collect()
    }

    #[test]
    fn keep_layer_selection_in_sync_carries_the_selection_to_another_master_of_a_compatible_glyph() {
        let mut app = two_masters();
        assert!(select_then_switch(&mut app, "n").is_empty(), "off: another master starts with no selection");
        shell(&mut app, "edit.keepLayerSelectionInSync", json!({}));
        assert!(app.view.display.keep_layer_selection_in_sync, "omitted: toggle");
        assert_eq!(select_then_switch(&mut app, "n"), [(0, 2)], "on: node 2 of path 0 stays selected on Bold");
        assert!(select_then_switch(&mut app, "o").is_empty(), "o cannot interpolate: nothing is carried");
        let checks = crate::app::menu_states::checks(&app);
        assert!(checks.contains(&("edit.keepLayerSelectionInSync", true)), "the Edit menu row is checked");
    }

    /// A master that is taken out and brought back has its nodes selected again, whether the window hears of each or of both at once.
    #[test]
    fn nodes_are_selected_again_when_their_master_comes_back() {
        for one_by_one in [true, false] {
            let mut app = two_masters();
            select_then_switch(&mut app, "n");
            app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 2)]));
            app.drain();
            let count = |app: &GlyphCraftApp| app.view.selected().selection.points.len();
            assert_eq!(count(&app), 1);
            app.session.execute("font.master.remove", &json!({"masters": [1]})).unwrap();
            if one_by_one {
                app.drain();
                assert_eq!(count(&app), 0);
            }
            app.session.execute("edit.undo", &json!({})).unwrap();
            app.drain();
            assert_eq!(app.view.selected().selection.points.iter().copied().collect::<Vec<_>>(), [(0, 2)], "{one_by_one}");
        }
    }

    /// The selection also moves to an intermediate layer and between the layers of one alternate set, not from a master
    /// layer to an alternate one.
    #[test]
    fn the_selection_moves_among_the_layers_that_interpolate_with_each_other() {
        let mut app = two_masters();
        let ids: Vec<String> = app.session.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
        let mut run = |id: &str, params: Value| app.session.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
        let brace = run("layers.addIntermediate", json!({"glyph": "n", "location": {"wght": 70}}))["layer"].as_str().unwrap().to_string();
        let set = run("layers.setAlternate", json!({"glyphs": ["n"], "allMasters": true, "ranges": {"wght": {"min": 100}}}));
        let brackets: Vec<String> = set["layers"].as_array().unwrap().iter().map(|r| r["layer"].as_str().unwrap().to_string()).collect();
        assert_eq!(brackets.len(), 2);
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("n".into())));
        shell(&mut app, "edit.keepLayerSelectionInSync", json!({"on": true}));
        let mut moved = |from: &str, to: &str| -> bool {
            shell(&mut app, "layers.select", json!({"layer": from}));
            app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 2)]));
            shell(&mut app, "layers.select", json!({"layer": to}));
            app.view.selected().selection.points.contains(&(0, 2))
        };
        assert!(moved(&ids[0], &brace) && moved(&brace, &ids[1]), "master layers and intermediate layers");
        assert!(moved(&brackets[0], &brackets[1]), "two layers of one alternate set");
        assert!(!moved(&ids[0], &brackets[1]), "a master layer and an alternate layer");
    }

    /// While Match When Editing is on, an edit in the window changes every compatible master in one undo step; off, and
    /// for a request of the control channel, only the edited one.
    #[test]
    fn match_when_editing_edits_every_compatible_master() {
        let mut app = two_masters();
        let nodes = |app: &GlyphCraftApp| -> Vec<usize> {
            let g = app.session.font().unwrap().glyph("n").unwrap();
            g.layers.iter().filter_map(|l| if let Some(Shape::Path(p)) = l.shapes.first() { Some(p.nodes.len()) } else { None }).collect()
        };
        let before = nodes(&app);
        assert_eq!(before.len(), 2);
        let insert = json!({"glyph": "n", "segment": [0, 1]});
        app.run_now(Msg::run("path.insertNode", insert.clone()), false).unwrap();
        assert_eq!(nodes(&app), [before[0] + 1, before[1]], "off: the edited master only");
        app.run_now(Msg::run("edit.undo", json!({})), false).unwrap();

        shell(&mut app, "edit.toggleMatchWhenEditing", json!({}));
        app.run_request(Msg::run("path.insertNode", insert.clone())).unwrap();
        assert_eq!(nodes(&app), [before[0] + 1, before[1]], "a request says itself what it edits");
        app.run_now(Msg::run("edit.undo", json!({})), false).unwrap();
        app.run_now(Msg::run("path.insertNode", insert), false).unwrap();
        assert_eq!(nodes(&app), [before[0] + 1, before[1] + 1], "on: both masters");
        app.run_now(Msg::run("edit.undo", json!({})), false).unwrap();
        assert_eq!(nodes(&app), before, "one undo step");
    }
}
