//! The nine points of a box: corners, middles of the sides and the center. One of them is what numbers and turns are about.

use egui::{Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, vec2};
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::tongue::t;
use glyphcraft_kit::{Look, size};

/// Their words in the engine and their names, row by row.
const POINTS: [(&str, &str); 9] = [
    ("topLeft", "Top Left"),
    ("top", "Top"),
    ("topRight", "Top Right"),
    ("left", "Left"),
    ("center", "Center"),
    ("right", "Right"),
    ("bottomLeft", "Bottom Left"),
    ("bottom", "Bottom"),
    ("bottomRight", "Bottom Right"),
];
/// The side of the box, of a point and of the chosen one, and how far apart the points are.
pub const NINE: f32 = 43.0;
const POINT: f32 = 5.0;
const CHOSEN: f32 = 9.0;
const APART: f32 = 11.0;

/// The box with its points, `now` the chosen one; gives the one that was clicked. Left is the left of the drawing in every language.
pub fn nine_points(ui: &mut Ui, now: Option<&str>, enabled: bool) -> Option<&'static str> {
    let (square, _) = ui.allocate_exact_size(vec2(NINE, NINE), Sense::hover());
    let look = Look::of(ui);
    ui.painter().rect(square, size::RADIUS + 1.0, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let mut clicked = None;
    for (at, (point, name)) in POINTS.iter().enumerate() {
        let middle = square.center() + vec2((at % 3) as f32 - 1.0, (at / 3) as f32 - 1.0) * APART;
        let place = Rect::from_center_size(middle, vec2(APART, APART));
        let response = ui.interact(place, ui.scope_id().with(("nine", point)), if enabled { Sense::click() } else { Sense::hover() });
        let on = enabled && now == Some(*point);
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, on, t(name)));
        let colour = match (on, enabled, response.hovered()) {
            (true, ..) => look.hold,
            (_, false, _) => look.edge,
            (_, _, true) => look.text,
            _ => look.quiet,
        };
        let side = if on { CHOSEN } else { POINT };
        ui.painter().rect_filled(Rect::from_center_size(middle, vec2(side, side)), if on { 2.0 } else { 1.0 }, colour);
        if response.clicked() && fresh(ui) {
            clicked = Some(*point);
        }
        response.on_hover_text(t(name));
    }
    clicked
}
