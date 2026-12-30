//! Clicks and keys on the canvas: moving and zooming, opening a letter, the text cursor.

use egui::{CursorIcon, Event, Key, PointerButton, Pos2, Rect, Response, Ui};
use glyphcraft_kit::controls::{escape, fresh};
use glyphcraft_kit::state::Drawing;
use glyphcraft_kit::{Caret, Fit, Front, Place, Tool, json};

use crate::hand::{self, Held};
use crate::{Page, camera, editing, sided, typing};

/// How far the wheel turns, in points, until the zoom is e times as large.
const WHEEL: f64 = 200.0;

/// The frame that is dragged with the Zoom tool, on the screen.
pub(crate) fn zoom_frame(ui: &Ui, page: &Page<'_>) -> Option<Rect> {
    if page.cx.tool() == Tool::Zoom { frame_in(ui, page.room) } else { None }
}

/// The frame a drag that began in `room` draws.
pub(crate) fn frame_in(ui: &Ui, room: Rect) -> Option<Rect> {
    // Where the button went down is gone in the frame it is released in.
    let kept = egui::Id::unique("zoom-frame");
    let (from, to, released) = ui.input(|input| (input.pointer.press_origin(), input.pointer.latest_pos(), input.pointer.primary_released()));
    let from = from.or_else(|| ui.data(|data| data.get_temp::<Pos2>(kept)).filter(|_| released));
    if let Some(from) = from {
        ui.data_mut(|data| data.insert_temp(kept, from));
    }
    let frame = Rect::from_two_pos(from.filter(|from| room.contains(*from))?, to?);
    (frame.width().max(frame.height()) > 6.0).then_some(frame)
}

/// Whether the open letter is black like its neighbours: while Space is held, and while it moves the page. Space pressed
/// during a drag belongs to the tool.
pub(crate) fn space(ui: &Ui, tool: Tool, pans: bool) -> bool {
    let held = || !ui.ctx().egui_wants_keyboard_input() && ui.input(|input| input.key_down(Key::Space) && !input.pointer.any_down());
    tool != Tool::Text && (pans || held())
}

/// Whether a drag that begins now moves the page: Space is held, with the Text tool ⌥, as Space is a letter there.
fn grips(ui: &Ui, tool: Tool) -> bool {
    let held = |input: &egui::InputState| match tool {
        Tool::Text => input.modifiers.alt && !input.modifiers.command && !input.modifiers.ctrl,
        _ => input.key_down(Key::Space) && !input.modifiers.command,
    };
    !ui.ctx().egui_wants_keyboard_input() && ui.input(held)
}

/// Whether the press that is down, or is let go in this frame, moves the page. What was held when it began decides; the tool
/// hears nothing of it. `before` is the answer of the last frame.
pub(crate) fn pans(ui: &Ui, response: &Response, tool: Tool, before: bool) -> bool {
    let (pressed, held) = ui.input(|input| (input.pointer.primary_pressed(), input.pointer.primary_down() || input.pointer.primary_released()));
    if pressed {
        let own = response.is_pointer_button_down_on() || response.clicked() || response.drag_stopped();
        return own && grips(ui, tool);
    }
    before && held
}

/// An open hand where a drag would move the page, a closed one while it does.
pub(crate) fn cursor(ui: &Ui, response: &Response, tool: Tool, pans: bool) {
    let down = ui.input(|input| input.pointer.primary_down());
    if pans && down || tool == Tool::Hand && response.is_pointer_button_down_on() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if response.hovered() && !down && (tool == Tool::Hand || grips(ui, tool)) {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
}

pub(crate) fn take(ui: &Ui, response: &Response, page: &Page<'_>, held: &Held, typing: bool, pans: bool) {
    let cx = page.cx;
    if !fresh(ui) {
        return;
    }
    moved(ui, response, page, pans);
    if cx.tool() == Tool::Text {
        if !typing {
            typing::take(ui, page);
        }
        // After the keys: a key that is also that of a row counts once.
        if let Some(row) = cx.stand.wish.filter(|wish| wish.starts_with("edit.")) {
            cx.desk(|_, stand| stand.wish = None);
            if !typing {
                typing::edit(ui.ctx(), cx, row);
            }
        }
    }
    // The press is over when the click is counted, so the pointer's own place is asked.
    let pointed = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let zooms = pointed.filter(|_| !pans && response.double_clicked()).and_then(|at| zooms_to(page, held, at));
    hand::take(ui, response, page, held, zooms.is_none(), typing, pans);
    let busy = typing || held.borrow().busy;
    let Some(at) = pointed.map(|at| page.canvas(at)) else {
        keys(ui, page, busy);
        return;
    };
    match cx.tool() {
        _ if pans => {}
        // While a background takes the letters a click leaves the line as it is.
        Tool::Text if !cx.types_line() => {}
        Tool::Text => text_pointed(ui, response, page, at),
        Tool::Zoom if response.drag_stopped() => {
            if let Some(to) = zoom_frame(ui, page).and_then(|frame| camera::framed(page, frame)) {
                cx.change_tab(move |tab| tab.camera = Some(to));
            }
        }
        Tool::Zoom if response.clicked() => {
            let by = if ui.input(|input| input.modifiers.alt) { 0.5 } else { 2.0 };
            let zoomed = camera::zoomed(page.camera, by, at);
            cx.change_tab(move |tab| tab.camera = Some(zoomed));
        }
        Tool::Zoom | Tool::Hand => {}
        _ => {
            if let Some(place) = zooms {
                if let Some(name) = lacking(page, place) {
                    cx.run("glyph.newGlyph", json!({ "name": name }));
                }
                cx.change_tab(move |tab| {
                    // The second press may have taken something of the letter.
                    tab.selection = glyphcraft_tools::Selection::new();
                    tab.fit = Some(Fit::Letter);
                });
            }
        }
    }
    keys(ui, page, busy);
}

/// The name of the letter at `place` when the font lacks it.
fn lacking<'a>(page: &'a Page<'_>, place: Place) -> Option<&'a str> {
    page.cx.tab().and_then(|tab| tab.letter(place)).filter(|name| page.cx.font().is_some_and(|font| font.glyph(name).is_none()))
}

/// The letter that two clicks with Select or Lasso bring large into the window: the one the first click opened, or the open one
/// while it is small. Two clicks on a letter that is large already belong to the tool.
fn zooms_to(page: &Page<'_>, held: &Held, at: Pos2) -> Option<Place> {
    let open = page.cx.tab().filter(|_| matches!(page.cx.tool(), Tool::Select | Tool::Lasso))?.open_place()?;
    if held.borrow().opened == Some(open) {
        return Some(open);
    }
    let (x, y) = page.canvas(at);
    let on = page.plan.letters_at(x, y).any(|letter| letter.at == open);
    (on && !editing::sets_apart(page) && (!page.large() || lacking(page, open).is_some())).then_some(open)
}

/// The Text tool: a click puts the cursor there, with ⇧ it selects up to there, as a drag does; two clicks select a word,
/// three the line. The open letter is the one at the cursor then, as after the keys.
fn text_pointed(ui: &Ui, response: &Response, page: &Page<'_>, at: (f64, f64)) {
    let cx = page.cx;
    let Some(tab) = cx.tab() else { return };
    let caret = |(x, y): (f64, f64)| page.plan.gap_at(x, y).map(|(line, at)| Caret { line, at });
    let Some(to) = caret(at) else { return };
    let select = |from: Caret, to: Caret| {
        cx.change_tab(move |tab| {
            tab.select_text(from, to);
            tab.leave_text();
        });
    };
    let shift = ui.input(|input| input.modifiers.shift);
    if response.triple_clicked() {
        select(Caret { line: to.line, at: 0 }, Caret { line: to.line, at: usize::MAX });
    } else if response.double_clicked() {
        if let Some((from, to)) = page.plan.letter_at(at.0, at.1).map(|place| typing::word(tab, place)) {
            select(from, to);
        }
    } else if response.clicked() || response.drag_started_by(PointerButton::Primary) {
        // A drag begins where the button went down.
        let pressed = ui.input(|input| input.pointer.press_origin()).filter(|_| !response.clicked()).and_then(|at| caret(page.canvas(at)));
        cx.change_tab(move |tab| {
            let from = if shift { tab.text_from() } else { pressed.unwrap_or(to) };
            tab.select_text(from, to);
            tab.leave_text();
        });
    } else if response.dragged_by(PointerButton::Primary) && to != tab.caret() {
        cx.change_tab(move |tab| {
            let from = tab.text_from();
            tab.select_text(from, to);
            tab.leave_text();
        });
    }
}

/// The wheel and the hand move, a pinch and the wheel with ⌘ zoom at the pointer.
fn moved(ui: &Ui, response: &Response, page: &Page<'_>, pans: bool) {
    let mut camera = page.camera;
    // The numbers under a gap lie on the canvas, and the wheel moves it there too.
    let over = || ui.input(|input| input.pointer.latest_pos().filter(|_| !input.pointer.any_down()));
    let over = || over().filter(|_| page.cx.tool() == Tool::Text && response.contains_pointer());
    if let Some(at) = response.hover_pos().or_else(over) {
        let (scroll, zoom, alt) = ui.input(|input| (input.smooth_scroll_delta(), f64::from(input.zoom_delta()), input.modifiers.alt));
        let wheel = f64::from(scroll.x + scroll.y);
        let zoom = if alt && wheel != 0.0 { (wheel / WHEEL).exp() } else { zoom };
        if zoom != 1.0 && zoom.is_finite() && zoom > 0.0 {
            camera = camera::zoomed(camera, zoom, page.spot(at));
        } else {
            camera.x -= f64::from(scroll.x) / camera.scale;
            camera.y -= f64::from(scroll.y) / camera.scale;
            camera = camera::in_sight(page, camera);
        }
    }
    let hand = (pans || page.cx.tool() == Tool::Hand) && response.dragged_by(PointerButton::Primary);
    if hand || response.dragged_by(PointerButton::Middle) {
        let by = response.drag_delta();
        camera.x -= f64::from(by.x) / camera.scale;
        camera.y -= f64::from(by.y) / camera.scale;
        camera = camera::in_sight(page, camera);
    }
    if camera != page.camera {
        page.cx.change_tab(move |tab| tab.camera = Some(camera));
    }
}

/// Esc leaves the text, a component or a background, and deselects when nothing is open; what is seen of the page stays. Home and End put another glyph into the place of the open one;
/// on a Mac ⌃⌥1 to ⌃⌥8 set the tension of the selected curves.
fn keys(ui: &Ui, page: &Page<'_>, busy: bool) {
    let cx = page.cx;
    if !busy && escape(ui) {
        if cx.tool() == Tool::Text {
            cx.desk(|desk, stand| {
                stand.tool = Tool::Select;
                if let Front::Tab(id) = stand.front
                    && let Some(tab) = desk.tab_mut(id)
                {
                    tab.leave_text();
                }
            });
        } else {
            // A background that is a layer of its own, too: there is no other side to turn to.
            let apart = cx.background_open();
            // The last thing Esc is for: nothing is selected and nothing is open.
            let idle = cx.tab().is_some_and(|tab| tab.selection.is_empty() && tab.inside().is_empty() && tab.alone().is_none() && !apart)
                && !cx.stand.picture
                && cx.stand.width_point.is_none()
                && glyphcraft_kit::cx::cover(ui).is_none();
            if idle {
                cx.leave_full_screen(ui);
            }
            cx.desk(move |desk, stand| {
                if let Front::Tab(id) = stand.front
                    && let Some(tab) = desk.tab_mut(id)
                    && !tab.go_out()
                    && tab.open_letter().is_some()
                {
                    if apart {
                        tab.open_drawing(Drawing::default());
                    } else {
                        // The tools let go of a picture and of a width point, too.
                        stand.wish = Some("edit.deselect-all");
                    }
                }
            });
        }
    }
    if cx.tool() == Tool::Text || ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let (other, tension) = ui.input_mut(|input| {
        let other = if input.key_pressed(Key::Home) && input.modifiers.is_none() {
            Some(false)
        } else {
            (input.key_pressed(Key::End) && input.modifiers.is_none()).then_some(true)
        };
        let held = input.modifiers.ctrl && input.modifiers.alt;
        let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8];
        // Where ⌥ makes another character of a digit, the place of the key counts.
        let pressed = input.events.iter().find_map(|event| match event {
            Event::Key { key, physical_key, pressed: true, .. } => digits.iter().position(|digit| digit == key || Some(*digit) == *physical_key),
            _ => None,
        });
        // Elsewhere ⌃⌥1 would be Ctrl+Alt+1, the key of the Glyphs view.
        (other, pressed.filter(|_| held && cfg!(target_os = "macos")))
    });
    if let Some(on) = other {
        other_glyph(page, on);
    }
    if let (Some(step), Some(tab)) = (tension, cx.tab())
        && let Some(worked) = page.worked()
        && !tab.selection.points.is_empty()
    {
        let (first, last) = TENSION;
        let tension = first + (last - first) * step as f64 / 7.0;
        let (layer, side) = page.drawing(worked.letter);
        let points: Vec<[usize; 2]> = tab.selection.points.iter().map(|(shape, node)| [*shape, *node]).collect();
        cx.run("path.setCurveTension", sided(json!({ "glyph": worked.glyph, "layer": layer, "points": points, "tension": tension.round() }), side));
    }
}

/// The first and the last of the eight steps of tension, in percent.
const TENSION: (f64, f64) = (56.0, 75.0);

/// The next or the previous glyph of the font stands in the place of the open one.
fn other_glyph(page: &Page<'_>, next: bool) {
    let (Some(font), Some(place)) = (page.cx.font(), page.cx.tab().and_then(|tab| tab.open_place())) else { return };
    let Some(name) = page.cx.tab().and_then(|tab| tab.letter(place)) else { return };
    let Some(at) = font.glyphs.iter().position(|glyph| glyph.name == name) else { return };
    let to = if next { at.checked_add(1) } else { at.checked_sub(1) };
    let Some(name) = to.and_then(|to| font.glyphs.iter().nth(to)).map(|glyph| glyph.name.to_string()) else { return };
    page.cx.change_tab(move |tab| tab.replace(place, name, false));
}
