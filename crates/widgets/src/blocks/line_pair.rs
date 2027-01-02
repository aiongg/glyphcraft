//! Two lines of text one under the other, as the line spacing of a font sets them; each on the ground of its own height.

use egui::{Pos2, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::{Look, gap, size, t};

const WIDE: f32 = 150.0;
const PADDING: f32 = 8.0;
/// The most points for the two lines.
const TALL: f32 = 100.0;

/// Where the two lines stand above and below their baselines, in units of the font; `below` is negative.
#[derive(Clone, Copy, Debug)]
pub struct Spacing {
    pub above: f64,
    pub below: f64,
    pub gap: f64,
}

/// `line` fills the text of the line 0 or 1, given where its baseline begins and the points for one unit; `widest` is the
/// width of the wider one in units.
pub fn line_pair(ui: &mut Ui, spacing: Spacing, widest: f64, line: &dyn Fn(usize, Pos2, f32)) {
    let height = spacing.above - spacing.below;
    let step = height + spacing.gap;
    let all = height + step.max(0.0);
    let usable = all.is_finite() && all > 0.0 && height > 0.0;
    let mut scale = if usable { TALL / all as f32 } else { 0.0 };
    if widest > 0.0 {
        scale = scale.min((WIDE - 2.0 * PADDING - gap::xs()) / widest as f32);
    }
    let shown = if usable { all as f32 * scale } else { TALL };
    let (whole, response) = ui.allocate_exact_size(vec2(WIDE, shown + 2.0 * PADDING), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, t("Two lines with this line spacing")));
    let look = Look::of(ui);
    ui.painter().rect(whole, size::RADIUS_MENU, look.paper, look.rule(), egui::StrokeKind::Inside);
    if !usable {
        return;
    }
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(whole));
    let inside = whole.shrink(PADDING);
    for (at, part) in [0.10, 0.18].into_iter().enumerate() {
        let top = inside.top() + at as f32 * step as f32 * scale;
        let ground = Rect::from_min_max(pos2(inside.left(), top), pos2(inside.right(), top + height as f32 * scale));
        painter.rect_filled(ground, 0.0, look.hand.gamma_multiply(part));
    }
    for at in 0..2 {
        let top = inside.top() + at as f32 * step as f32 * scale;
        line(at, pos2(inside.left() + gap::xs(), top + spacing.above as f32 * scale), scale);
    }
}
