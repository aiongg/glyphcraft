//! Drag badges: the numbers each drag shows beside the pointer while it runs.

use glyphcraft_geom::Point;
use glyphcraft_model::{Layer, Path, Shape};

use crate::event::PointerKind::{Down, Drag};
use crate::output::{badge_number, badge_percent};
use crate::primitives::PrimitiveTool;
use crate::rotate::RotateTool;
use crate::scale::ScaleTool;
use crate::select::SelectTool;
use crate::*;

const NONE: Modifiers = Modifiers::NONE;

/// Shape 0: the closed square (0,0) (100,0) (100,100) (0,100).
fn square_layer() -> Layer {
    let mut layer = Layer::new("m01", 600.0);
    layer.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
    layer
}

fn square() -> Selection {
    Selection::from_items((0..4).map(|n| Item::Point(0, n)))
}

/// Presses at `from` and drags to `to` with `tool` (no release), applying selections, and returns
/// the badges the tool shows then. The view has one screen point per unit; the box is on.
fn badges_during(tool: &mut dyn Tool, selection: Selection, from: (f64, f64), to: (f64, f64), mods: Modifiers) -> Vec<(Point, String)> {
    let layer = square_layer();
    let scene = Scene::new("A", "m01", &layer);
    let settings = ToolSettings { bounding_box: true, ..ToolSettings::default() };
    let mut selection = selection;
    for (kind, (x, y)) in [(Down, from), (Drag, to)] {
        let out = {
            let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings };
            tool.pointer(&cx, &PointerEvent::new(kind, x, y, mods))
        };
        for a in out.actions {
            if let Action::Select { selection: s } = a {
                selection = s;
            }
        }
    }
    tool.overlays()
        .into_iter()
        .filter_map(|o| match o {
            Overlay::Badge { at, text } => Some((at, text)),
            _ => None,
        })
        .collect()
}

fn texts(badges: &[(Point, String)]) -> Vec<&str> {
    badges.iter().map(|(_, t)| t.as_str()).collect()
}
