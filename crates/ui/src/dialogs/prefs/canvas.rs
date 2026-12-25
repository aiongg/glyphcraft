//! The colours of the canvas: a field for light and one for dark, Reset where one was chosen, and a drawing of a glyph in
//! both looks.

use craft::behavior::Mixed;
use craft::color_ui::ui::{ColorPopover, PickedColor};
use craft::ui::contract::{Bind, Show as _};
use craft::ui::runtime::env::Label;
use egui::{Align2, Color32, Layout, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;

use super::model::Model;
use super::rows::{self, LABEL, ROW, SLOT};
use super::table::{COLOR_ITEMS, color_chosen, color_name, reset_color};
use super::words::PrefsWords;
use crate::app::Msg;
use crate::app::models::color::{Rgba8, hex};
use crate::canvas::tokens::color_id;
use crate::panels::attributes::{rgba8, srgba};
use crate::places::kit::{self, Way};
use crate::places::tokens::{Look, font, part};

/// The width of the column of one set, and of a field in it.
const COLUMN: f32 = 72.0;
const FIELD: f32 = 52.0;
/// The size of one drawing.
const PREVIEW: [f32; 2] = [152.0, 112.0];

/// The colour `item` draws with in one set.
fn shown(model: &Model, item: &str, dark: bool) -> Option<Rgba8> {
    let row = model.colors.colors.iter().find(|row| row.item == item)?;
    if dark { row.dark } else { row.light }
}

pub fn colors(ui: &mut Ui, model: &Model, w: &PrefsWords, sent: &mut Vec<Msg>) {
    let look = Look::of(ui);
    let head = rows::cells(ui, ROW * 0.75).row;
    let way = Way::of(head);
    let label_wide = LABEL.min(head.width() * 0.4);
    let column = |nth: f32| head.left() + label_wide + part::M + nth * COLUMN;
    for (nth, name) in [(0.0, w.light.as_str()), (1.0, w.dark.as_str())] {
        let at = way.pos(pos2(column(nth), head.center().y));
        kit::say(ui, at, way.anchor(Align2::LEFT_CENTER), name, font(part::TEXT), look.quiet);
    }
    for item in COLOR_ITEMS {
        let cells = rows::cells(ui, ROW);
        let row = cells.row;
        let way = Way::of(row);
        let name = color_name(w, item);
        rows::label(ui, cells.label, name, None);
        for (nth, dark, set_name) in [(0.0, false, w.light.as_str()), (1.0, true, w.dark.as_str())] {
            let color = shown(model, item, dark);
            let at = Rect::from_min_size(pos2(column(nth), row.top() + (ROW - part::field()) / 2.0), vec2(FIELD, part::field()));
            let well = w.in_set.fill(&[("color", name), ("set", set_name)]);
            let picked = kit::part(ui, way.rect(at), ("prefs.color", item, dark), Layout::left_to_right(egui::Align::Center), |ui| {
                let now = color.map_or(Mixed::Mixed, |c| Mixed::Same(PickedColor::rgb(srgba(c))));
                let popover = ColorPopover::new(Label::from(well), Bind::given(now)).picker(|p| p.alpha(true)).show(ui);
                popover.events.committed().map(|p| rgba8(p.color))
            });
            if let Some(picked) = picked.filter(|picked| Some(*picked) != color) {
                sent.push(Msg::run("settings.set", json!({ "id": color_id(item, dark), "value": hex(picked) })));
            }
        }
        if color_chosen(&model.state, item) {
            let slot = Rect::from_center_size(pos2(column(2.0) + SLOT / 2.0, row.top() + ROW / 2.0), vec2(SLOT, SLOT));
            if rows::reset_button(ui, way.rect(slot), &format!("{}: {name}", w.reset.as_str())) {
                sent.extend(reset_color(item));
            }
        }
    }
    preview(ui, model);
}

/// A piece of a glyph as the canvas draws it, light beside dark.
fn preview(ui: &mut Ui, model: &Model) {
    let row = ui.allocate_space(vec2(ui.available_width(), PREVIEW[1] + part::M)).1;
    let way = Way::of(row);
    let look = Look::of(ui);
    let label_wide = LABEL.min(row.width() * 0.4);
    let left = row.left() + label_wide + part::M;
    let wide = PREVIEW[0].min((row.right() - left - part::M) / 2.0).max(1.0);
    for (nth, dark) in [(0.0_f32, false), (1.0, true)] {
        let at = Rect::from_min_size(pos2(left + nth * (wide + part::M), row.top() + part::S), vec2(wide, PREVIEW[1]));
        let at = way.rect(at);
        let color = |item: &str| {
            let [r, g, b, a] = shown(model, item, dark).unwrap_or([128, 128, 128, 255]);
            Color32::from_rgba_unmultiplied(r, g, b, a)
        };
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(at));
        painter.rect_filled(at, look.radius, color("canvas"));
        // Places in the drawing are shares of its width and height.
        let p = |x: f32, y: f32| pos2(at.left() + x * at.width(), at.top() + y * at.height());
        for y in [0.2, 0.82] {
            painter.hline(at.x_range(), p(0.0, y).y, Stroke::new(1.0, color("metricLines")));
        }
        let shape = |dx: f32, dy: f32| -> Vec<Pos2> {
            [(0.28, 0.82), (0.28, 0.42), (0.36, 0.25), (0.52, 0.2), (0.68, 0.28), (0.72, 0.45), (0.72, 0.82)].map(|(x, y)| p(x + dx, y + dy)).to_vec()
        };
        painter.add(egui::Shape::closed_line(shape(-0.09, 0.0), Stroke::new(1.0, color("otherLayersStroke"))));
        painter.add(egui::Shape::closed_line(shape(0.08, -0.03), Stroke::new(1.0, color("backgroundStroke"))));
        let outline = shape(0.0, 0.0);
        painter.add(egui::Shape::closed_line(outline.clone(), Stroke::new(1.5, color("foregroundStroke"))));
        for (nth, node) in outline.into_iter().enumerate() {
            // The top of the arch is smooth, the rest are corners.
            if (2..=4).contains(&nth) {
                painter.circle_filled(node, 3.5, color("smoothNodes"));
            } else {
                painter.rect_filled(Rect::from_center_size(node, vec2(6.0, 6.0)), 0.0, color("cornerNodes"));
            }
        }
        painter.rect_stroke(at, look.radius, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    }
}
