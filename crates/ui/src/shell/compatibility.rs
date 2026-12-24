//! What two of the engine's switches do in the window: Edit › Keep Layer Selection in Sync carries the canvas selection
//! to another master of a compatible glyph ([`carried`]), and Edit › Match When Editing makes the window's structural
//! edits on every compatible layer ([`with_matching`]). In the window with places, taking a part out of a letter and
//! putting another in its place go to every weight, as adding one does ([`parts_everywhere`]).

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::interp::{Designspace, GlyphSources, Source};
use glyphcraft_engine::model::{Layer, Shape};
use glyphcraft_engine::prelude::*;
use glyphcraft_tools::Selection;
use serde_json::{Value, json};

use crate::app::GlyphCraftApp;
use crate::canvas::tools::Target;

/// The commands that take `matchLayers`.
pub const MATCHED: &[&str] = &["path.insertNode", "edit.delete", "path.makeNodeFirst", "path.reverseContours"];

/// The parameters of a command the person ran: while Match When Editing is on, the structural edits get `matchLayers`
/// unless they say. In the window with places a point that is added goes to every weight in any case: it changes no
/// outline, and a weight without it would no longer blend.
pub fn with_matching(app: &GlyphCraftApp, id: &str, mut params: Value) -> Value {
    let every = app.places.is_some() && id == "path.insertNode";
    if (every || (app.view.display.match_when_editing && MATCHED.contains(&id)))
        && let Some(map) = params.as_object_mut()
    {
        map.entry("matchLayers").or_insert(Value::Bool(true));
    }
    params
}

/// `command`, which the person ran in the window with places, for every weight when it deletes parts of a letter or takes
/// another glyph for them: a batch that does the same on each other source layer with the same part at the same place.
/// What else a deletion names goes from the edited layer alone. `None` leaves the command as it is.
pub fn parts_everywhere(app: &GlyphCraftApp, command: &CommandRef) -> Option<CommandRef> {
    let key = match command.id.as_str() {
        "edit.delete" => "shapes",
        "component.setBaseGlyph" => "components",
        _ => return None,
    };
    app.places.as_ref()?;
    let params = command.params.as_object()?;
    if params.get("side").and_then(Value::as_str) == Some("background") {
        return None;
    }
    let glyph = app.session.font().ok()?.glyph(params.get("glyph")?.as_str()?)?;
    let id = params.get("layer")?.as_str()?;
    let layer = glyph.layers.iter().find(|l| l.id == id).filter(|l| l.is_source_layer())?;
    let base = |layer: &Layer, at: usize| if let Some(Shape::Component(c)) = layer.shapes.get(at) { Some(c.glyph.clone()) } else { None };
    let listed = params.get(key)?.as_array()?;
    let at: Vec<usize> = listed.iter().filter_map(|i| i.as_u64().and_then(|i| usize::try_from(i).ok())).collect();
    let parts: Vec<(usize, String)> = at.iter().filter_map(|i| Some((*i, base(layer, *i)?))).collect();
    let mut own = params.clone();
    // Matching layers would lose the points and paths that are named too; then the command does it alone.
    if own.remove("matchLayers") == Some(Value::Bool(true)) && (parts.len() < listed.len() || params.contains_key("points")) {
        return None;
    }
    let mut steps = vec![json!({ "command": command.id, "params": own })];
    for other in glyph.layers.iter().filter(|l| l.id != layer.id && l.is_source_layer()) {
        let there: Vec<usize> = parts.iter().filter(|(i, glyph)| base(other, *i).as_ref() == Some(glyph)).map(|(i, _)| *i).collect();
        if !there.is_empty() {
            let mut params = json!({ "glyph": glyph.name, "layer": other.id, key: there });
            if let (Some(params), Some(base)) = (params.as_object_mut(), own.get("base")) {
                params.insert("base".into(), base.clone());
            }
            steps.push(json!({ "command": command.id, "params": params }));
        }
    }
    let label = glyphcraft_engine::find_command(&command.id)?.label;
    (steps.len() > 1).then(|| CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps })))
}

/// The selection the tools keep when the canvas moves from editing `old` to editing `new`, while Keep Layer Selection
/// in Sync is on: the same glyph and side, two layers that interpolate with each other (both among the master and
/// intermediate layers, or both of one alternate set), and a glyph whose layers interpolate. Items the new layer does
/// not have are dropped; guides, annotations, hints and intersections are not carried. `None`: the selection starts
/// empty.
pub fn carried(app: &mut GlyphCraftApp, old: Option<&Target>, new: Option<&Target>) -> Option<Selection> {
    let (old, new) = (old?, new?);
    if !app.view.display.keep_layer_selection_in_sync
        || old.glyph != new.glyph
        || old.side != new.side
        || old.layer == new.layer
        || app.tools.selection.is_empty()
    {
        return None;
    }
    let font = app.session.font().ok()?;
    let glyph = font.glyph(&new.glyph)?;
    let layer = glyph.layers.iter().find(|l| l.id == new.layer)?.clone();
    let designspace = Designspace::new(font).ok()?;
    let sources = GlyphSources::of(font, &designspace, &new.glyph).ok()?;
    let together = |group: &[Source]| [&old.layer, &new.layer].iter().all(|id| group.iter().any(|s| s.layer_id == **id));
    if !together(&sources.main) && !sources.alternates.iter().any(|set| together(&set.sources)) {
        return None;
    }
    if !app.session.glyph_compat(&new.glyph).is_some_and(|c| c.ok) {
        return None;
    }
    Some(carried_selection(&app.tools.selection, &layer))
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
        run("font.axes.add", json!({"name": "Weight", "tag": "wght"}));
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
        app.tools.selection = glyphcraft_tools::Selection::new();
        app.tools.selection.points.insert((0, 2));
        shell(app, "view.selectMaster", json!({"master": 1}));
        app.tools.selection.points.iter().copied().collect()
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
            app.tools.selection = glyphcraft_tools::Selection::new();
            app.tools.selection.points.insert((0, 2));
            shell(&mut app, "layers.select", json!({"layer": to}));
            app.tools.selection.points.contains(&(0, 2))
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
