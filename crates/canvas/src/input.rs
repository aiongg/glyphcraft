//! Clicks and keys on the canvas: moving and zooming, opening a letter, the text cursor.

use egui::{Key, PointerButton, Response, Ui};
use glyphcraft_kit::controls::{escape, fresh};
use glyphcraft_kit::{Caret, Tool, View};

use crate::hand::{self, Held};
use crate::{Page, camera, typing};

/// Whether Space is held: the open letter is black like its neighbours then.
pub(crate) fn space(ui: &Ui, tool: Tool) -> bool {
    tool != Tool::Text && !ui.ctx().egui_wants_keyboard_input() && ui.input(|input| input.key_down(Key::Space))
}

pub(crate) fn take(ui: &Ui, response: &Response, page: &Page<'_>, held: &Held) {
    let cx = page.cx;
    if !fresh(ui) {
        return;
    }
    moved(ui, response, page);
    if cx.tool() == Tool::Text {
        typing::take(ui, page);
    }
    // Two clicks with Select open the letter under them; two on the letter that stands large already belong to the tool.
    let selects = matches!(cx.tool(), Tool::Select | Tool::Lasso);
    // The press is over when the click is counted, so the pointer's own place is asked.
    let pointed = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let under = pointed.map(|at| page.canvas(at)).and_then(|(x, y)| page.plan.letter_at(x, y));
    let opens = under.filter(|place| {
        selects && response.double_clicked() && cx.tab().is_some_and(|tab| tab.view() != View::Letter || tab.open_place() != Some(*place))
    });
    hand::take(ui, response, page, held, opens.is_none());
    let busy = held.borrow().busy;
    let Some(at) = pointed.map(|at| page.canvas(at)) else {
        keys(ui, page, busy);
        return;
    };
    match cx.tool() {
        Tool::Text if response.clicked() || response.drag_started() => {
            if let Some((line, at)) = page.plan.gap_at(at.0, at.1) {
                cx.change_tab(move |tab| tab.set_caret(Caret { line, at }));
            }
        }
        Tool::Zoom if response.clicked() => {
            let by = if ui.input(|input| input.modifiers.alt) { 0.5 } else { 2.0 };
            let zoomed = camera::zoomed(page.camera, by, at);
            cx.change_tab(move |tab| tab.camera = Some(zoomed));
        }
        Tool::Text | Tool::Zoom | Tool::Hand => {}
        _ => {
            if let Some(place) = opens {
                cx.change_tab(move |tab| {
                    let other = tab.open_place() != Some(place);
                    tab.open_at(place);
                    if tab.view() == View::Letter && other {
                        // The neighbour stands large in the place of the one before.
                        tab.camera = None;
                    }
                    tab.go(View::Letter);
                });
            }
        }
    }
    keys(ui, page, busy);
}

/// The wheel and the hand move, a pinch and the wheel with ⌘ zoom at the pointer.
fn moved(ui: &Ui, response: &Response, page: &Page<'_>) {
    let mut camera = page.camera;
    if let Some(at) = response.hover_pos() {
        let (scroll, zoom) = ui.input(|input| (input.smooth_scroll_delta(), f64::from(input.zoom_delta())));
        if zoom != 1.0 && zoom.is_finite() && zoom > 0.0 {
            camera = camera::zoomed(camera, zoom, page.canvas(at));
        } else {
            camera.x -= f64::from(scroll.x) / camera.scale;
            camera.y -= f64::from(scroll.y) / camera.scale;
        }
    }
    let hand = page.cx.tool() == Tool::Hand && response.dragged_by(PointerButton::Primary);
    if hand || response.dragged_by(PointerButton::Middle) {
        let by = response.drag_delta();
        camera.x -= f64::from(by.x) / camera.scale;
        camera.y -= f64::from(by.y) / camera.scale;
    }
    if camera != page.camera {
        page.cx.change_tab(move |tab| tab.camera = Some(camera));
    }
}

/// Esc goes one step back on the way.
fn keys(ui: &Ui, page: &Page<'_>, busy: bool) {
    if !busy && escape(ui) {
        page.cx.change_tab(|tab| {
            tab.go_back();
        });
    }
}
