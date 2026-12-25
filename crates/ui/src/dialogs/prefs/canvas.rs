//! The colours of the canvas: a field for light and one for dark, Reset where one was chosen, and a drawing of a glyph in
//! both looks, beside the fields where there is room and below them where not.

use craft::behavior::Mixed;
use craft::behavior::overlay::{Align, Side};
use craft::color_ui::ui::{ColorPicker, ColorPickerLayout, PickedColor};
use craft::theme::Srgba;
use craft::ui::choice::Swatch;
use craft::ui::contract::overlay::{Anchor, Place};
use craft::ui::contract::{Bind, Props as _, Remember as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::layout_components::Stack;
use craft::ui::popover::Popover;
use craft::ui::runtime::env::Label;
use egui::{Align2, Color32, Layout, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use super::model::Model;
use super::rows::{self, ROW, SLOT};
use super::table::{COLOR_ITEMS, color_chosen, color_name, reset_color, write_color};
use super::words::PrefsWords;
use crate::app::Msg;
use crate::panels::attributes::{rgba8, srgba};
use crate::places::kit::{self, Way};
use crate::places::tokens::{Look, font, part};

/// The most the names of the colours take, the width of the column of one set, and of a field in it.
const NAMES: f32 = 141.0;
const COLUMN: f32 = 60.0;
const FIELD: f32 = 52.0;
/// Where the drawings stand from the start of the section when they are beside the fields.
const BESIDE: f32 = 306.0;
/// The most width of one drawing, its least beside the fields, its height and the room between the two.
const PREVIEW: [f32; 2] = [230.0, 123.0];
const PREVIEW_LEAST: f32 = 160.0;
const PREVIEW_GAP: f32 = 9.0;

pub fn colors(ui: &mut Ui, model: &Model, w: &PrefsWords, sent: &mut Vec<Msg>) {
    let look = Look::of(ui);
    let head = rows::cells(ui, ROW * 0.75).row;
    let way = Way::of(head);
    let names = NAMES.min(head.width() * 0.4);
    let column = |nth: f32| head.left() + names + nth * COLUMN;
    for (nth, name) in [(0.0, w.light.as_str()), (1.0, w.dark.as_str())] {
        let at = way.pos(pos2(column(nth), head.center().y));
        kit::say(ui, at, way.anchor(Align2::LEFT_CENTER), name, font(part::TEXT), look.quiet);
    }
    for item in COLOR_ITEMS {
        let cells = rows::cells(ui, ROW);
        let row = cells.row;
        let way = Way::of(row);
        let name = color_name(w, item);
        let before = Rect::from_min_size(row.min, vec2((names - part::S).max(0.0), ROW));
        rows::label(ui, way.rect(before), name, None);
        for (nth, dark, set_name) in [(0.0, false, w.light.as_str()), (1.0, true, w.dark.as_str())] {
            let color = model.colors.get(item, dark);
            // The whole height of the row: craft's swatch is taller than a field.
            let at = Rect::from_min_size(pos2(column(nth), row.top()), vec2(FIELD, ROW));
            let well = w.in_set.fill(&[("color", name), ("set", set_name)]);
            let picked = kit::part(ui, way.rect(at), ("prefs.color", item, dark), Layout::left_to_right(egui::Align::Center), |ui| {
                color_well(ui, well, color)
            });
            if let Some(picked) = picked.filter(|picked| Some(*picked) != color) {
                sent.extend(write_color(&model.state, item, dark, picked, model.colors.get(item, !dark)));
            }
        }
        if color_chosen(&model.state, item) {
            let slot = Rect::from_center_size(pos2(column(2.0) + SLOT / 2.0, row.top() + ROW / 2.0), vec2(SLOT, SLOT));
            if rows::reset_button(ui, way.rect(slot), &format!("{}: {name}", w.reset.as_str())) {
                sent.extend(reset_color(item));
            }
        }
    }
    preview(ui, model, head);
}

/// Whether the picker of a swatch is open.
#[derive(Clone, Default)]
struct Picking {
    open: bool,
}

/// The least room beside a swatch in which the picker stands there.
const PICKER_BESIDE: f32 = 280.0;

/// A swatch named `name` with craft's picker, as craft's `ColorPopover` but for where the picker opens: beside the
/// swatch, where it can move up and down until all of it is in the window. Under or over a swatch high up it is cut.
fn color_well(ui: &mut Ui, name: String, color: Option<[u8; 4]>) -> Option<[u8; 4]> {
    let label = Label::from(name);
    let shown = Stack::new().fill_width().show(ui, |ui, cx| {
        let shade = color.map_or(Srgba::rgb(0.0, 0.0, 0.0), srgba);
        let well = Swatch::new(label.clone(), shade).sizing(Sizing::FillWidth).show(ui);
        let state = cx.memory::<Picking>();
        if well.clicked {
            state.open = !state.open;
        }
        let at = well.response.rect;
        let window = ui.ctx().content_rect();
        let beside = if Way::of(at).turns() { at.left() - window.left() } else { window.right() - at.right() };
        let mut popover = Popover::new(label.clone(), Bind::bound(&mut state.open)).opened_by(&well.response);
        if beside >= PICKER_BESIDE {
            popover = popover.overlay(|overlay| overlay.place(Place::anchored(Anchor::Response, Side::End, Align::Start)));
        }
        let picker = popover.show(ui, |ui, _| {
            let now = color.map_or(Mixed::Mixed, |c| Mixed::Same(PickedColor::rgb(srgba(c))));
            ColorPicker::new(label.clone(), Bind::given(now)).layout(ColorPickerLayout::Compact).alpha(true).show(ui)
        });
        picker.inner.and_then(|picker| picker.events.committed().map(|p| rgba8(p.color)))
    });
    shown.inner.flatten()
}

/// A piece of a glyph as the canvas draws it, in light and in dark, for the table whose first row is `head`.
fn preview(ui: &mut Ui, model: &Model, head: Rect) {
    let beside = head.width() - BESIDE >= PREVIEW_LEAST;
    let wide = PREVIEW[0].min(if beside { head.width() - BESIDE } else { head.width() }).max(1.0);
    let [high, gap] = [PREVIEW[1], PREVIEW_GAP];
    let both = 2.0 * high + gap;
    let (left, top) = if beside {
        // The room that the drawings reach below the fields.
        let under = head.top() + both - ui.cursor().top();
        if under > 0.0 {
            ui.allocate_space(vec2(ui.available_width(), under));
        }
        (head.left() + BESIDE, head.top())
    } else {
        let row = ui.allocate_space(vec2(ui.available_width(), both + part::M)).1;
        (row.left(), row.top() + part::M)
    };
    let way = Way::of(head);
    for (nth, dark) in [(0.0_f32, false), (1.0, true)] {
        let at = Rect::from_min_size(pos2(left, top + nth * (high + gap)), vec2(wide, high));
        drawing(ui, model, way.rect(at), dark);
    }
}

fn drawing(ui: &Ui, model: &Model, at: Rect, dark: bool) {
    let look = Look::of(ui);
    let color = |item: &str| {
        let [r, g, b, a] = model.colors.get(item, dark).unwrap_or([128, 128, 128, 255]);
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
