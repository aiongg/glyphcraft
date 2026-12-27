//! Clicks and keys on the canvas: moving and zooming, opening a letter, the text cursor.

use egui::{Key, PointerButton, Response, Ui};
use glyphcraft_kit::{Caret, Tool, View};

use crate::{Page, camera};

/// Whether Space is held: the open letter is black like its neighbours then.
pub(crate) fn space(ui: &Ui) -> bool {
    !ui.ctx().egui_wants_keyboard_input() && ui.input(|input| input.key_down(Key::Space))
}

pub(crate) fn take(ui: &Ui, response: &Response, page: &Page<'_>) {
    let cx = page.cx;
    moved(ui, response, page);
    let Some(at) = response.interact_pointer_pos().map(|at| page.canvas(at)) else {
        keys(ui, page);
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
        _ if response.double_clicked() => {
            if let Some(place) = page.plan.letter_at(at.0, at.1) {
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
        _ => {}
    }
    keys(ui, page);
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
fn keys(ui: &Ui, page: &Page<'_>) {
    if !ui.ctx().egui_wants_keyboard_input() && ui.input(|input| input.key_pressed(Key::Escape)) {
        page.cx.change_tab(|tab| {
            tab.go_back();
        });
    }
}
