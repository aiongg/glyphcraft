//! What a drag of the guide under the pointer would do: the pointer says that it moves, and a turning arrow beside it
//! that it turns. And the handles that the panel Curves holds: they look as they do under the pointer and in a drag of their own.

use std::borrow::Cow;

use egui::{CursorIcon, Ui, vec2};
use glyphcraft_editing::target::EditTarget;
use glyphcraft_geom::Point;
use glyphcraft_kit::engine::model::guide_data::keeps_angle;
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::{Look, Tool, icons};
use glyphcraft_tools::guide_drag::{editable, guide, lies};
use glyphcraft_tools::hit::{Hit, hit_test_with_corners};
use glyphcraft_tools::output::offset_badge;
use glyphcraft_tools::{Overlay, OverlayKind, Selection};
use glyphcraft_widgets::gripped::{self, Handle};

use crate::Page;
use crate::hand::NEAR;
use crate::menu::seen;
use crate::open::Open;

#[derive(Clone, Copy)]
pub(crate) enum Grip {
    Turn,
    Move(CursorIcon),
}

/// The grip of the guide under the pointer. While a button is down it stays what it was at the press.
pub(crate) fn show(ui: &Ui, page: &Page<'_>, over: bool, held: &mut Option<Grip>) {
    let (down, pointer) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
    if !down {
        *held = pointer.filter(|at| over && page.room.contains(*at)).and_then(|at| under(page, at));
    }
    match *held {
        Some(Grip::Move(cursor)) => ui.ctx().set_cursor_icon(cursor),
        Some(Grip::Turn) => {
            let Some(at) = pointer else { return };
            let look = Look::of(ui);
            let centre = at + vec2(16.0, 14.0);
            ui.painter().circle(centre, 9.0, look.paper, egui::Stroke::new(1.0, look.line));
            icons::paint(ui.painter(), centre, "rotate-clockwise", 13.0, look.text);
        }
        None => {}
    }
}

fn under(page: &Page<'_>, at: egui::Pos2) -> Option<Grip> {
    if page.cx.tool() != Tool::Select {
        return None;
    }
    let open = Open::of(page)?;
    let view = glyphcraft_tools::View::new(open.scale, Point::new(f64::from(open.origin.x), f64::from(open.origin.y)));
    let at = view.to_font(Point::new(f64::from(at.x), f64::from(at.y)));
    let edited = EditTarget {
        glyph: Some(open.glyph.name.to_string()),
        layer: Some(open.layer.id.clone()),
        master: Some(open.master.id.clone()),
        side: open.side,
        focus: None,
    };
    let data = crate::behind::data();
    let scene = seen(&open.doc.font, data, &edited, page.cx.stand)?;
    let Hit::Guide { guide: found } = hit_test_with_corners(&scene, &view, at, NEAR)?.hit else { return None };
    let own = guide(&scene, found).filter(|own| editable(&scene, found, own))?;
    let knob = view.to_screen(scene.knob(found.scope, own));
    let here = view.to_screen(at);
    if (knob.x - here.x).hypot(knob.y - here.y) <= NEAR {
        Some(Grip::Move(CursorIcon::Move))
    } else if keeps_angle(own) {
        let upright = !lies(own.angle);
        let straight = own.angle.rem_euclid(90.0) == 0.0;
        Some(Grip::Move(match (straight, upright) {
            (true, true) => CursorIcon::ResizeHorizontal,
            (true, false) => CursorIcon::ResizeVertical,
            _ => CursorIcon::Move,
        }))
    } else {
        Some(Grip::Turn)
    }
}

/// How the open letter is drawn while the panel Curves has some of its handles under the pointer or holds them.
pub(crate) struct Gripped<'a> {
    /// What is drawn as selected: what is, and the handles that are held.
    pub selection: Cow<'a, Selection>,
    /// The same and the handles under the pointer: they are seen in a small letter too.
    pub shown: Cow<'a, Selection>,
    /// What the tool in hand draws, and what Select would draw at these handles: a ring, or how far they were moved.
    pub overlays: Cow<'a, [Overlay]>,
}

impl<'a> Gripped<'a> {
    pub fn of(ui: &Ui, open: &Open<'_>, selection: &'a Selection, overlays: &'a [Overlay]) -> Gripped<'a> {
        let Some(gripped) = gripped::in_panel(ui) else {
            return Gripped { selection: Cow::Borrowed(selection), shown: Cow::Borrowed(selection), overlays: Cow::Borrowed(overlays) };
        };
        let mut shown = selection.clone();
        shown.points.extend(gripped.handles.iter().map(|(handle, _)| *handle));
        // The ring of what the pointer was on last in the letter: it is in the panel now.
        let mut marks: Vec<Overlay> = overlays.iter().filter(|overlay| !is_hover(overlay)).cloned().collect();
        for (handle, [x, y]) in &gripped.handles {
            let Some(at) = place(&open.layer, *handle) else { continue };
            if !gripped.held {
                marks.push(Overlay::Marker { kind: OverlayKind::Hover, at });
            } else if gripped.moved {
                marks.push(offset_badge(at, at.x - x, at.y - y));
            }
        }
        Gripped {
            selection: if gripped.held { Cow::Owned(shown.clone()) } else { Cow::Borrowed(selection) },
            shown: Cow::Owned(shown),
            overlays: Cow::Owned(marks),
        }
    }
}

fn is_hover(overlay: &Overlay) -> bool {
    matches!(overlay, Overlay::Marker { kind: OverlayKind::Hover | OverlayKind::HoverLocked, .. })
}

fn place(layer: &Layer, (shape, node): Handle) -> Option<Point> {
    let Shape::Path(path) = layer.shapes.get(shape)? else { return None };
    path.nodes.get(node).map(|node| node.point())
}

/// Tells the panel Curves which handle the pointer is on: the one the tool has its ring around. While a button is down it stays the
/// one of the press.
pub(crate) fn tell(ui: &Ui, page: &Page<'_>, over: bool, overlays: &[Overlay], held: &mut Option<Handle>) {
    if !ui.input(|input| input.pointer.primary_down()) {
        *held = overlays.iter().find(|overlay| over && is_hover(overlay)).and_then(|ring| {
            let Overlay::Marker { at, .. } = ring else { return None };
            let open = Open::of(page)?;
            let paths = open.layer.shapes.iter().enumerate().filter_map(|(number, shape)| match shape {
                Shape::Path(path) => Some((number, path)),
                _ => None,
            });
            let mut handles = paths.flat_map(|(shape, path)| {
                let nodes = path.nodes.iter().enumerate().filter(|(_, node)| !node.on_curve());
                nodes.map(move |(number, node)| ((shape, number), node.point()))
            });
            handles.find(|(_, own)| own == at).map(|(handle, _)| handle)
        });
    }
    gripped::tell_panel(ui, *held);
}
