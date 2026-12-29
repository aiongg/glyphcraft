//! What a drag of the guide under the pointer would do: the pointer says that it moves, and a turning arrow beside it
//! that it turns.

use egui::{CursorIcon, Ui, vec2};
use glyphcraft_editing::target::EditTarget;
use glyphcraft_geom::Point;
use glyphcraft_kit::{Look, Tool, icons};
use glyphcraft_tools::guide_drag::{editable, guide, lies};
use glyphcraft_tools::hit::{Hit, hit_test_with_corners};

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
    } else if own.angle_locked {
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
