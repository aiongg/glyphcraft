//! A small picture of how a window is arranged: the tools, the columns with their panels, and the page between them.

use egui::{Align2, FontId, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Label, Look, size};

use super::{drawn_word, drawn_word_width};

const SIZE: egui::Vec2 = vec2(150.0, 96.0);
const TITLE: f32 = 12.0;
const TOOLS: f32 = 9.0;
const ICONS: f32 = 9.0;
const START: f32 = 26.0;
const END: f32 = 37.0;
const LETTERS: f32 = 34.0;
/// The most columns on a side and panels in a column that are drawn.
const MOST_COLUMNS: usize = 3;
const MOST_PANELS: usize = 5;

#[derive(Clone, Copy, Debug)]
pub struct PictureColumn {
    /// Its panels, one under the other.
    pub panels: usize,
    /// Only their icons.
    pub iconic: bool,
}

#[derive(Debug, Default)]
pub struct Arranged {
    /// The columns at each side, from the edge of the window inwards.
    pub start: Vec<PictureColumn>,
    pub end: Vec<PictureColumn>,
    /// The control bar is below the canvas.
    pub bar_below: bool,
    /// The control bar floats over the foot of the page.
    pub bar_over: bool,
    /// Panels in windows of their own.
    pub floating: usize,
}

/// `letters` with the units per em of their font are set on the page; without them they are pale letters of the app. The tools
/// are at the left in every language.
pub fn arrangement<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, arranged: &Arranged, letters: Option<(&[(&BezPath, f64)], u16)>) {
    let name = name.into();
    let look = Look::of(ui);
    let (whole, response) = ui.allocate_exact_size(SIZE, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name.shown()));
    let painter = ui.painter();
    let line = Stroke::new(1.0, look.split);
    painter.rect_filled(whole, size::RADIUS, look.paper);
    let body = whole.shrink(1.0).with_min_y(whole.top() + TITLE);
    painter.hline(whole.x_range(), body.top(), line);
    let tools = body.with_max_x(body.left() + TOOLS);
    painter.rect_filled(tools, 0.0, look.shade);
    let (mut left, mut right) = (tools.right(), body.right());
    let column = |place: Rect, panels: usize| {
        painter.rect(place, 0.0, look.band, line, StrokeKind::Inside);
        let panels = panels.clamp(1, MOST_PANELS);
        for at in 1..panels {
            painter.hline(place.x_range(), place.top() + place.height() * at as f32 / panels as f32, line);
        }
    };
    for side in arranged.start.iter().take(MOST_COLUMNS) {
        let wide = if side.iconic { ICONS } else { START };
        column(Rect::from_min_max(pos2(left, body.top()), pos2(left + wide, body.bottom())), side.panels);
        left += wide;
    }
    for side in arranged.end.iter().take(MOST_COLUMNS) {
        let wide = if side.iconic { ICONS } else { END };
        column(Rect::from_min_max(pos2(right - wide, body.top()), pos2(right, body.bottom())), side.panels);
        right -= wide;
    }
    let mut page = Rect::from_min_max(pos2(left, body.top()), pos2(right.max(left), body.bottom()));
    if arranged.bar_below {
        painter.hline(page.x_range(), page.bottom() - TITLE * 0.75, line);
        page.max.y -= TITLE * 0.75;
    }
    match letters {
        Some((letters, em)) => {
            let wide = drawn_word_width(LETTERS, em, letters).min(page.width() - 4.0).max(1.0);
            drawn_word(painter, Rect::from_center_size(page.center(), vec2(wide, LETTERS)), em, letters, look.ink);
        }
        None => {
            painter.text(page.center(), Align2::CENTER_CENTER, "AV", FontId::proportional(size::LETTER_LARGE), look.pale);
        }
    }
    if arranged.bar_over {
        let bar = Rect::from_min_max(pos2(page.left() + 5.0, page.bottom() - TITLE), pos2(page.right() - 5.0, page.bottom() - 3.0));
        painter.rect(bar, 2.0, look.band, line, StrokeKind::Inside);
    }
    for at in 0..arranged.floating.min(MOST_COLUMNS) {
        let step = at as f32 * 6.0;
        let corner: Pos2 = pos2(page.left() + 4.0 + step, page.top() + 4.0 + step);
        painter.rect(Rect::from_min_size(corner, vec2(22.0, 18.0)), 2.0, look.band, line, StrokeKind::Inside);
    }
    painter.rect_stroke(whole, size::RADIUS, line, StrokeKind::Inside);
}
