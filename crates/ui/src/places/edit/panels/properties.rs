//! The panel Properties in Edit: what is selected here. The forms are those of every place ([`crate::places::properties`]).

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use egui::Ui;
use glyphcraft_engine::color::layers::kind;
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_model::{Layer, LayerSide, NodeKind, Path, Shape};
use glyphcraft_tools::{Selection, attachment};

use super::super::Edit;
use super::super::frame::bodies;
use super::super::frame::panels::{Body, PanelDef, Stands};
use super::super::outline::is_between;
use super::stored::Stored;
use crate::canvas::color::knobs::selected_paths;
use crate::places::PlaceCx;
use crate::places::kit::panel::{MenuRow, features, fold_of, fold_rows};
use crate::places::properties::{Of, Properties, Thing};
use crate::shell::dock::PanelId;
use crate::shell::{every_weight, masters};

pub const DEF: PanelDef =
    PanelDef::new("edit.properties", |w| &w.edit_properties, |w| &w.edit_properties_for, "settings", Stands::Right, Body::Own(show))
        .replaces(&[
            PanelId::GlyphMetrics,
            PanelId::InfoBox,
            PanelId::Stroke,
            PanelId::Attributes,
            PanelId::SmartComponent,
            PanelId::AnchorContext,
            PanelId::Selections,
            PanelId::Measurements,
        ])
        .menu(rows, picked);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    forms: Properties,
    /// What showed last, which the rows behind the three dots are for.
    shown: Option<Thing>,
    stored: Stored,
    /// Whether chips of features show codes, for the menu.
    codes: bool,
    /// The menu asked for every section to be folded or opened in the next pass.
    folding: Option<bool>,
}

impl State {
    /// Another font is in front: a form keeps what is typed and chosen in it by names and numbers.
    pub fn another_font(&mut self) {
        (self.forms, self.shown) = (Properties::default(), None);
    }

    pub fn carry(&mut self, change: &FontChange) {
        self.forms.carry(change);
    }
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let State { forms, shown, stored, codes, .. } = &edit.panels.properties;
    let mut rows = Vec::from(fold_rows(ui));
    let own = shown.as_ref().map(|thing| forms.menu(thing, ui)).unwrap_or_default();
    if !own.is_empty() {
        rows.push(MenuRow::Line);
    }
    rows.extend(own);
    // The form of a line has chips of features.
    if matches!(shown, Some(Thing::Line(_))) {
        rows.push(features::codes_row(ui, *codes));
    }
    let stored = stored.rows(ui);
    if !(rows.is_empty() || stored.is_empty()) {
        rows.push(MenuRow::Line);
    }
    rows.extend(stored);
    rows
}

fn picked(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    let sent = cx.old_window().sent.len();
    picked_row(edit, id, cx);
    every_weight::on_its_own(cx.old_window(), sent);
}

fn picked_row(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    let Edit { panels, canvas, tools, .. } = edit;
    if let Some(fold) = fold_of(id) {
        panels.properties.folding = Some(fold);
        return;
    }
    if id == features::CODES_ROW {
        return features::switch_codes(cx);
    }
    if panels.properties.stored.picked(id, cx) {
        return;
    }
    if let Some(thing) = &panels.properties.shown {
        Properties::picked(id, &Of { thing, canvas: Some(canvas), kern: bodies::kern(tools), to: None }, cx);
    }
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let sent = cx.old_window().sent.len();
    show_form(edit, ui, cx);
    every_weight::on_its_own(cx.old_window(), sent);
}

fn show_form(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    edit.panels.properties.forms.tend(ui, &edit.canvas, cx);
    let thing = selected(edit, cx);
    let Edit { panels, canvas, tools, .. } = edit;
    panels.properties.stored.read(canvas, cx);
    panels.properties.codes = features::codes(cx);
    cx.folding = panels.properties.folding.take();
    if !panels.properties.forms.show(ui, &mut Of { thing: &thing, canvas: Some(canvas), kern: bodies::kern(tools), to: None }, cx) {
        bodies::properties(edit, ui, cx);
    }
    cx.folding = None;
    edit.panels.properties.shown = Some(thing);
}

/// What is selected: what the tool that is on works on, else a line as a whole, else a row of Layers, else what is selected
/// in the drawing, else the glyph.
fn selected(edit: &Edit, cx: &mut PlaceCx<'_>) -> Thing {
    if let Some(thing) = edit.tool_on().and_then(|tool| tool.thing(&edit.canvas)) {
        return thing;
    }
    let Some((_, letter)) = edit.canvas.held() else { return edit.canvas.whole_line().map_or(Thing::Master, Thing::Line) };
    if let Some(lacks) = letter.missing {
        return Thing::Missing(lacks.to_string().into());
    }
    let name = Arc::clone(edit.canvas.open_name().unwrap_or(&letter.name));
    // Paths selected on a full-color layer have their own forms, also while the row of the layer is selected.
    if let Some(row) = &edit.canvas.layers.selected
        && !on_color_path(row, &name, cx)
    {
        return row.clone();
    }
    let doc = Rc::clone(&cx.view.doc);
    let Some(glyph) = doc.font.glyph(&name) else { return Thing::Missing(name) };
    // No drawing is open between two of them. What is selected stays so for the weight it is in.
    if is_between(cx) {
        return Thing::of_glyph(glyph);
    }
    let app = cx.old_window();
    let every = every_weight::on(app);
    // The instructions of the tool Hint for TrueType are no part of the selection.
    if app.models.palette.info_box.tt.is_some() {
        return Thing::Hint;
    }
    let side = if app.view.edits_background() { LayerSide::Background } else { LayerSide::Foreground };
    let smart = !app.models.palette.smart.components.is_empty();
    let layer = masters::shown_layer(&doc.font, app.view.tab(), glyph);
    // Nor is the picture under the drawing. The one of a color layer shows with the glyph.
    if app.view.selected().image && layer.is_some_and(|layer| kind(layer).is_none()) {
        return Thing::Picture;
    }
    // A version, a color layer and the background are changed on their own.
    let every = every && side == LayerSide::Foreground && doc.font.masters.len() > 1 && layer.is_some_and(Layer::is_master_layer);
    layer.and_then(|layer| in_drawing(layer, side, &app.view.selected().selection, every, smart)).unwrap_or_else(|| Thing::of_glyph(glyph))
}

/// Whether `row` is the full-color layer the canvas draws on, with a path of it selected.
fn on_color_path(row: &Thing, glyph: &str, cx: &mut PlaceCx<'_>) -> bool {
    let Thing::Color(id) = row else { return false };
    let doc = Rc::clone(&cx.view.doc);
    let app = cx.old_window();
    let Some(glyph) = doc.font.glyph(glyph) else { return false };
    let Some(layer) = masters::shown_layer(&doc.font, app.view.tab(), glyph).filter(|l| l.id == *id && l.info.attrs.full_color) else {
        return false;
    };
    selected_paths(&app.view.selected().selection).iter().any(|nth| matches!(layer.shapes.get(*nth), Some(Shape::Path(_))))
}

/// What `selection` is in `layer`; `None` when nothing is selected there. `every`: changes go to all masters. `smart`: the
/// selected component has properties.
fn in_drawing(layer: &Layer, side: LayerSide, selection: &Selection, every: bool, smart: bool) -> Option<Thing> {
    let parts = layer.parts(side);
    if let (1, Some((shape, node))) = (selection.len(), selection.points.first()) {
        let node = parts.path(*shape)?.nodes.get(*node)?;
        return Some(match (node.kind, every, node.smooth) {
            (NodeKind::OffCurve, ..) => Thing::Handle,
            (_, true, _) => Thing::EveryMaster,
            (.., true) => Thing::Smooth,
            _ => Thing::Corner,
        });
    }
    let touched: BTreeSet<usize> = selection.points.iter().map(|(shape, _)| *shape).chain(selection.shapes.iter().copied()).collect();
    if !touched.is_empty() {
        let shapes: Vec<(usize, &Shape)> = touched.iter().filter_map(|i| Some((*i, parts.shapes.get(*i)?))).collect();
        let whole = |shape: usize, path: &Path| {
            let mut nodes = path.nodes.iter().enumerate().filter(|(_, node)| node.kind != NodeKind::OffCurve);
            selection.shapes.contains(&shape) || nodes.all(|(nth, _)| selection.points.contains(&(shape, nth)))
        };
        return Some(match shapes.as_slice() {
            [] => return None,
            [(_, Shape::Image(_))] => Thing::Picture,
            [(_, Shape::Component(_))] if smart => Thing::Smart,
            [(shape, Shape::Path(path))] if whole(*shape, path) => {
                if path.closed {
                    Thing::Path
                } else {
                    Thing::OpenPath
                }
            }
            all if all.iter().all(|(_, shape)| matches!(shape, Shape::Component(_))) => Thing::Component,
            all if all.iter().all(|(nth, shape)| matches!(shape, Shape::Path(path) if whole(*nth, path))) => Thing::Paths,
            _ => Thing::Nodes,
        });
    }
    if !selection.intersections.is_empty() {
        return Some(Thing::Nodes);
    }
    if !selection.anchors.is_empty() {
        return Some(Thing::Anchor);
    }
    if !selection.guides.is_empty() {
        return Some(Thing::Guide);
    }
    // The font's own corners and caps lie in the list of the hints, and stand on a corner node.
    let hint = layer.info.hints.get(*selection.hints.first()?)?;
    Some(if attachment::kind(hint).is_some() { Thing::Corner } else { Thing::Hint })
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Component, Node};
    use glyphcraft_tools::Item;

    use super::*;

    fn node(x: f64, kind: NodeKind, smooth: bool) -> Node {
        Node { smooth, ..Node::new(x, 0.0, kind) }
    }

    /// A closed path of two nodes, an open one whose first node is smooth and has a handle after it, and a component.
    fn layer() -> Layer {
        let closed = vec![node(0.0, NodeKind::Line, false), node(1.0, NodeKind::Line, false)];
        let open = vec![node(0.0, NodeKind::Line, true), node(1.0, NodeKind::OffCurve, false), node(2.0, NodeKind::Line, false)];
        let mut layer = Layer::new("m", 600.0);
        layer.shapes =
            vec![Shape::Path(Path::new(true, closed)), Shape::Path(Path::new(false, open)), Shape::Component(Component::new("a", 0.0, 0.0))];
        layer
    }

    #[test]
    fn each_kind_of_selection_has_its_form() {
        use Item::{Anchor, Point, Shape};
        let layer = layer();
        for (items, thing) in [
            (vec![], None),
            (vec![Point(0, 0)], Some(Thing::Corner)),
            (vec![Point(1, 0)], Some(Thing::Smooth)),
            (vec![Point(1, 1)], Some(Thing::Handle)),
            (vec![Point(1, 0), Point(1, 1)], Some(Thing::Nodes)),
            (vec![Point(0, 0), Point(0, 1)], Some(Thing::Path)),
            (vec![Point(1, 0), Point(1, 2)], Some(Thing::OpenPath)),
            (vec![Shape(0), Shape(1)], Some(Thing::Paths)),
            (vec![Shape(2)], Some(Thing::Component)),
            (vec![Shape(0), Shape(2)], Some(Thing::Nodes)),
            (vec![Anchor("top".into())], Some(Thing::Anchor)),
            (vec![Point(9, 9)], None),
        ] {
            let selection = Selection::from_items(items.clone());
            assert_eq!(in_drawing(&layer, LayerSide::Foreground, &selection, false, false), thing, "{items:?}");
        }
        let one = Selection::from_items([Point(0, 0)]);
        assert_eq!(in_drawing(&layer, LayerSide::Foreground, &one, true, false), Some(Thing::EveryMaster));
    }
}
