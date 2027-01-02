//! What a repair makes of a glyph: the drawing as it is and as it will be, with marks where they differ, and all the glyphs
//! it is done in below, to look at one after the other.

use std::sync::Arc;

use egui::{Align2, Color32, FontId, Key, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::tongue::{own, t};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Look, gap, size};

use super::whole::unclipped;
use super::{onward, stop};

const HIGH: f32 = 176.0;
const ARROW: f32 = 28.0;
const MARK: f32 = 8.0;
const CHOICE: [f32; 2] = [38.0, 36.0];
/// How many lines of glyphs are seen; the rest scrolls.
const LINES: usize = 3;

#[derive(Clone, Debug, Default)]
pub struct MarkedDrawing {
    pub path: Arc<BezPath>,
    /// The places to mark, in font units.
    pub marks: Vec<[f64; 2]>,
    /// The advance width, where the repair changes the spacing: its two lines and the side bearings are shown.
    pub width: Option<f64>,
}

/// The two drawings side by side, both at the same size.
pub fn marked_pair(ui: &mut Ui, before: &MarkedDrawing, after: &MarkedDrawing) {
    let look = Look::of(ui);
    let (whole, response) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, t("Before and after")));
    let wide = (whole.width() - ARROW) / 2.0;
    let left = Rect::from_min_size(whole.min, vec2(wide, HIGH));
    let right = left.translate(vec2(wide + ARROW, 0.0));
    let way = Way::of(whole);
    let between = way.rect(Rect::from_min_max(left.right_top(), right.left_bottom()));
    words_in(ui, between, onward(), FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER);
    let mut bounds = bounds_of(&before.path);
    bounds = bounds.union(bounds_of(&after.path));
    for width in [before.width, after.width].into_iter().flatten().filter(|width| width.is_finite()) {
        // The same room in both, so that a move shows.
        bounds.extend_with(pos2(0.0, bounds.center().y));
        bounds.extend_with(pos2(width as f32, bounds.center().y));
    }
    for (place, drawing, mark) in [(way.rect(left), before, look.bad), (way.rect(right), after, look.good)] {
        ui.painter().rect(place, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        let mut room = place.shrink(2.0 * gap::l());
        if drawing.width.is_some() {
            room.max.y -= size::SMALL + gap::l();
        }
        draw(ui, room, bounds, drawing, mark);
        if let Some(width) = drawing.width {
            spacing(ui, place, &drawing.path, width);
        }
    }
}

fn bounds_of(path: &BezPath) -> Rect {
    let mut bounds = Rect::NOTHING;
    let mut take = |x: f64, y: f64| {
        if x.is_finite() && y.is_finite() {
            bounds.extend_with(pos2(x as f32, y as f32));
        }
    };
    // The handles count too: a little more room than the outline takes.
    for element in path.elements() {
        element.end_point().into_iter().for_each(|point| take(point.x, point.y));
    }
    bounds
}

/// The left side bearing, the width and the right one, along the foot of a drawing.
fn spacing(ui: &Ui, place: Rect, path: &BezPath, width: f64) {
    let look = Look::of(ui);
    let ink = bounds_of(path);
    let sides = ink.is_positive().then(|| (f64::from(ink.left()), width - f64::from(ink.right())));
    let line = place.shrink2(vec2(2.0 * gap::l(), gap::s()));
    let say = |align: Align2, text: String, color: Color32| {
        let at = align.pos_in_rect(&line);
        ui.painter().text(at, align, text, FontId::proportional(size::SMALL), color);
    };
    if let Some((left, right)) = sides {
        say(Align2::LEFT_BOTTOM, format!("{left:.0}"), look.text);
        say(Align2::RIGHT_BOTTOM, format!("{right:.0}"), look.text);
    }
    say(Align2::CENTER_BOTTOM, format!("↔ {width:.0}"), look.quiet);
}

fn draw(ui: &Ui, room: Rect, bounds: Rect, drawing: &MarkedDrawing, mark: Color32) {
    if !bounds.is_positive() {
        return;
    }
    let scale = (room.width() / bounds.width()).min(room.height() / bounds.height());
    let at = pos2(room.center().x - bounds.center().x * scale, room.center().y + bounds.center().y * scale);
    let look = Look::of(ui);
    if let Some(width) = drawing.width {
        for x in [0.0, width as f32] {
            let x = at.x + x * scale;
            ui.painter().line_segment([pos2(x, room.top()), pos2(x, room.bottom())], Stroke::new(1.0, look.hold));
        }
    }
    fill(ui.painter(), &drawing.path, at, scale, look.edge);
    for [x, y] in &drawing.marks {
        let middle = pos2(at.x + *x as f32 * scale, at.y - *y as f32 * scale);
        ui.painter().rect_filled(Rect::from_center_size(middle, vec2(MARK, MARK)), 0.0, mark);
    }
}

#[derive(Clone, Debug, Default)]
pub struct PickedGlyph {
    pub name: String,
    /// Its drawing and width; without them its name stands there.
    pub drawing: Option<(Arc<BezPath>, f64)>,
}

/// The glyphs in lines, one of them in hand. Gives the one that is taken: by a click, or with the arrows.
pub fn glyph_choice(ui: &mut Ui, glyphs: &[PickedGlyph], now: usize, em: f64) -> Option<usize> {
    let look = Look::of(ui);
    let [wide, high] = CHOICE;
    let columns = (ui.available_width() / wide).floor().max(1.0) as usize;
    let rows = glyphs.len().div_ceil(columns);
    let height = rows.min(LINES) as f32 * high;
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let keys = stop(ui, ui.scope_id().with("glyphs to see"), whole);
    let mut taken = None;
    if keys.has && fresh(ui) {
        let (next, last) = (way::key(Key::ArrowRight), way::key(Key::ArrowLeft));
        let by = ui.input(|input| {
            let pressed = |key: Key| input.num_presses(key) as isize;
            pressed(next) - pressed(last) + (pressed(Key::ArrowDown) - pressed(Key::ArrowUp)) * columns as isize
        });
        if by != 0 {
            taken = Some(now.saturating_add_signed(by).min(glyphs.len().saturating_sub(1)));
        }
    }
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(whole).id_salt("glyphs"));
    inner.spacing_mut().item_spacing.y = 0.0;
    let mut area = ScrollArea::vertical().id_salt("glyphs").auto_shrink(false).min_scrolled_height(0.0).max_height(height);
    if let Some(at) = taken {
        area = area.vertical_scroll_offset(((at / columns) as f32 * high - height + high).max(0.0));
    }
    area.show_rows(&mut inner, high, rows, |ui, seen| {
        for row in seen {
            let (line, _) = ui.allocate_exact_size(vec2(whole.width(), high), Sense::hover());
            for (column, (at, glyph)) in glyphs.iter().enumerate().skip(row.saturating_mul(columns)).take(columns).enumerate() {
                let cell = Way::of(line).rect(Rect::from_min_size(pos2(line.left() + column as f32 * wide, line.top()), vec2(wide, high)));
                let response = ui.interact(cell, ui.scope_id().with(("glyph", at)), Sense::click());
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, at == now, &glyph.name));
                if at == now {
                    ui.painter().rect_filled(cell, size::RADIUS, look.chosen);
                    if keys.ring {
                        ui.painter().rect_stroke(cell, size::RADIUS, Stroke::new(1.0, look.hold), StrokeKind::Inside);
                    }
                }
                match glyph.drawing.as_ref().filter(|(path, _)| !path.elements().is_empty()) {
                    Some((path, advance)) => {
                        let scale = (f64::from(high) * 0.72 / em.max(1.0)).min(f64::from(wide) / advance.max(1.0)) as f32;
                        let (scale, line) = unclipped(path, cell, scale, cell.top() + high * 0.72);
                        let at = pos2(cell.center().x - *advance as f32 * scale / 2.0, line);
                        fill(&ui.painter().with_clip_rect(cell.intersect(ui.clip_rect())), path, at, scale, look.ink);
                    }
                    None => words_in(ui, cell, own(&glyph.name), FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER),
                }
                if response.on_hover_text(&glyph.name).clicked() {
                    keys.take(ui, false);
                    taken = Some(at);
                }
            }
        }
    });
    taken
}
