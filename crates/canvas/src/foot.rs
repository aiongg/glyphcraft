//! 19.1.6 Foot of a tab: the preview, the features, the direction and the zoom.

use egui::{Align, Layout, Rect, UiBuilder, vec2};
use glyphcraft_kit::controls::{icon_toggle, pick};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::state::Camera;
use glyphcraft_kit::{Cx, Direction, Ui, gap};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::pixels;
use glyphcraft_widgets::styled::Styled;

use crate::features::Shaped;
use crate::{PREVIEW, Page, camera, strip};

/// The window that the preview opens in by itself.
pub(crate) const WINDOW: &str = "22.2.17";

/// What a preview shows, and the ways to look at it: the same below the canvas and in the window of its own.
pub(crate) fn preview_controls(row: &mut Ui, cx: &Cx<'_>, doc: &DocState, styled: &mut Styled) {
    styled.choose(row, doc, true, 160.0);
    styled.choose_size(row, cx, 72.0);
    styled.looks(row, cx);
    styled.choose_palette(row, cx, 110.0);
}

pub(crate) fn show(ui: &mut Ui, rect: Rect, page: &Page<'_>, features: &mut Shaped, styled: &mut Styled) {
    let (cx, look) = (page.cx, &page.look);
    ui.painter().rect_filled(rect, 0.0, look.frame);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
    let inner = rect.shrink2(vec2(gap::S, 0.0));
    let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)).id_salt("foot"));
    if icon_toggle(&mut row, "eye", "Show Preview", cx.is_on(PREVIEW)) {
        cx.row(PREVIEW);
    }
    if let Some(doc) = cx.doc().filter(|_| cx.is_on(PREVIEW) && !cx.stand.preview_out) {
        preview_controls(&mut row, cx, doc, styled);
        if icon_toggle(&mut row, "pop-out", "Preview in Its Own Window", false) {
            strip::hand(&row, doc, styled.choices());
            cx.open(WINDOW);
        }
    } else if cx.is_on(pixels::SWITCH) && !cx.stand.preview_out {
        styled.grid.choose(&mut row);
        pixels::toggle(&mut row, cx);
    }
    features.show(&mut row, cx);
    let ways = [Direction::Automatic, Direction::LeftToRight, Direction::RightToLeft, Direction::TopToBottom];
    let now = cx.tab().and_then(|tab| ways.iter().position(|way| *way == tab.direction)).unwrap_or(0);
    let names = ["Automatic", "Left to Right", "Right to Left", "Top to Bottom"].map(str::to_owned);
    if let Some(way) = pick(&mut row, "Direction", now, &names, 120.0).and_then(|at| ways.get(at)).copied() {
        cx.change_tab(move |tab| tab.direction = way);
    }
    let mut end = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)).id_salt("foot.end"));
    glyphcraft_kit::controls::caption(&mut end, "%");
    let sign = end.min_rect();
    let zoom = Num::new("Zoom", page.camera.scale * 100.0).decimals(0).held(sign).between(camera::LEAST * 100.0, camera::MOST * 100.0).grows();
    if let Some(percent) = zoom.show(&mut end, 64.0).filter(|percent| *percent > 0.0) {
        let zoomed = typed(page, percent / 100.0 / page.camera.scale);
        cx.change_tab(move |tab| tab.camera = Some(zoomed));
    }
}

/// The view after a zoom was typed: around the middle, unless the cursor or the open letter would then be out of
/// sight. It stands in the middle then.
fn typed(page: &Page<'_>, by: f64) -> Camera {
    let middle = page.spot(page.free().center());
    let zoomed = camera::zoomed(page.camera, by, middle);
    let tab = page.cx.tab();
    let kept = if page.cx.types_line() {
        tab.map(|tab| tab.caret()).and_then(|caret| page.plan.caret(caret.line, caret.at)).map(|(x, row)| (x, (row.top + row.baseline) / 2.0))
    } else {
        let open = tab.and_then(|tab| tab.open_place()).and_then(|place| page.plan.letter(place));
        open.map(|(row, letter)| (letter.left() + letter.advance / 2.0, (row.top + row.baseline) / 2.0))
    };
    let Some((x, y)) = kept else { return zoomed };
    let flow = page.plan.flow;
    let seen = flow.plan_camera(zoomed.beside_panels());
    let [width, height] = seen.room;
    let (across, down) = ((x - seen.x) * seen.scale, (y - seen.y) * seen.scale);
    if (0.0..=width).contains(&across) && (0.0..=height).contains(&down) {
        return zoomed;
    }
    flow.canvas_camera(camera::at_start(Camera { x: x - width / seen.scale / 2.0, y: y - height / seen.scale / 2.0, ..seen }, x))
        .with_covered(zoomed.covered)
}
