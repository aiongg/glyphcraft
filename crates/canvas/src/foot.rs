//! 19.1.6 Foot of a tab: the preview, the features, the direction and the zoom.

use egui::{Align, Rect, UiBuilder, vec2};
use glyphcraft_kit::controls::{icon_toggle, longer, pick};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::state::Camera;
use glyphcraft_kit::{Cx, Direction, Label, Ui, gap, json, way};
use glyphcraft_widgets::asked;
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::pixels;
use glyphcraft_widgets::styled::Styled;

use crate::features::Shaped;
use crate::lean::Lean;
use crate::{PREVIEW, Page, SLANTED_BOX, camera, strip};

/// The window that the preview opens in by itself.
pub(crate) const WINDOW: &str = "22.2.17";

/// The widths of the menus at the foot where there is room for them.
const SHOWN: f32 = 160.0;
const HINTS: f32 = 150.0;
const PALETTE: f32 = 110.0;
const FEATURES: f32 = 150.0;
const DIRECTION: f32 = 120.0;
/// How far the menus shrink in a narrow window.
const LEAST: f32 = 0.5;

/// What a preview shows, and the ways to look at it: the same below the canvas and in the window of its own. The menus have
/// `share` of their width.
pub(crate) fn preview_controls(row: &mut Ui, cx: &Cx<'_>, doc: &DocState, styled: &mut Styled, share: f32) {
    styled.choose(row, doc, true, SHOWN * share);
    styled.choose_size(row, cx, 72.0, HINTS * share);
    styled.looks(row, cx);
    styled.choose_palette(row, cx, PALETTE * share);
}

pub(crate) fn show(ui: &mut Ui, rect: Rect, page: &Page<'_>, features: &mut Shaped, styled: &mut Styled) {
    let (cx, look) = (page.cx, &page.look);
    ui.painter().rect_filled(rect, 0.0, look.frame);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
    let inner = rect.shrink2(vec2(gap::s(), 0.0));
    let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(way::from_start(Align::Center)).id_salt("foot"));
    // What the row takes without its menus, as it was in the last frame.
    let id = row.id().with("beside the menus");
    let beside: f32 = ui.data(|data| data.get_temp(id)).unwrap_or(0.0);
    let in_pixels = cx.is_on(pixels::SWITCH) && !cx.stand.preview_out;
    let names = ["Automatic", "Left to Right", "Right to Left", "Top to Bottom"].map(Label::from);
    let direction = DIRECTION + longer(&row, &names);
    let mut menus = FEATURES + direction;
    if icon_toggle(&mut row, "eye", "Show Preview", cx.is_on(PREVIEW)) {
        cx.row(PREVIEW);
    }
    let previewed = cx.doc().filter(|_| cx.is_on(PREVIEW) && !cx.stand.preview_out);
    menus += if previewed.is_some() { SHOWN } else { 0.0 } + if in_pixels { HINTS } else { 0.0 };
    let share = ((inner.width() - beside) / menus).clamp(LEAST, 1.0);
    if let Some(doc) = previewed {
        preview_controls(&mut row, cx, doc, styled, share);
        if icon_toggle(&mut row, "pop-out", "Preview in Its Own Window", false) {
            strip::hand(&row, doc, styled.choices());
            cx.open(WINDOW);
        }
    } else if in_pixels {
        styled.grid.choose(&mut row, HINTS * share);
        pixels::toggle(&mut row, cx);
    }
    features.show(&mut row, cx, FEATURES * share);
    let ways = [Direction::Automatic, Direction::LeftToRight, Direction::RightToLeft, Direction::TopToBottom];
    let now = cx.tab().and_then(|tab| ways.iter().position(|way| *way == tab.direction)).unwrap_or(0);
    if let Some(way) = pick(&mut row, "Direction", now, &names, direction * share).and_then(|at| ways.get(at)).copied() {
        cx.change_tab(move |tab| tab.direction = way);
    }
    boxes(&mut row, page);
    let mut end = ui.new_child(UiBuilder::new().max_rect(inner).layout(way::from_end(Align::Center)).id_salt("foot.end"));
    glyphcraft_kit::controls::caption(&mut end, "%");
    let sign = end.min_rect();
    let zoom = Num::new("Zoom", page.camera.scale * 100.0).decimals(0).held(sign).between(camera::LEAST * 100.0, camera::MOST * 100.0).grows();
    if let Some(percent) = zoom.show(&mut end, 64.0).filter(|percent| *percent > 0.0) {
        let zoomed = typed(page, percent / 100.0 / page.camera.scale);
        cx.change_tab(move |tab| tab.camera = Some(zoomed));
    }
    let now = row.min_rect().width() - menus * share + gap::m() + end.min_rect().width();
    if (now - beside).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(id, now));
        ui.ctx().request_repaint();
    }
}

/// Upright Box and Slanted Box, where the letter in hand has an italic angle: the open one, else the one at the cursor.
fn boxes(row: &mut Ui, page: &Page<'_>) {
    let open = page.worked().and_then(|worked| {
        let font = page.cx.font()?;
        Lean::of(font, font.master(&worked.letter.master).ok()?, font.glyph(&worked.glyph).map(|glyph| &**glyph))
    });
    let at_cursor = || {
        let caret = page.cx.tab()?.caret();
        let (_, found) = page.plan.caret(caret.line, caret.at)?;
        Some(page.tilt_at(found, caret.at).leans())
    };
    let italic = if page.worked().is_some() { open.is_some() } else { at_cursor() == Some(true) };
    if !italic {
        return;
    }
    for (icon, name, slanted) in [("box-upright", "Upright Box", false), ("box-slanted", "Slanted Box", true)] {
        if icon_toggle(row, icon, name, page.slanted == slanted) {
            page.cx.run("settings.set", json!({ "id": SLANTED_BOX, "value": slanted }));
            asked::settings_changed();
        }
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
        .with_covered(zoomed.covers())
}
