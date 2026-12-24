//! The row of weights: the held letter at every weight, what the place says of it there, and the axis below.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Galley, Id, Painter, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};

use super::{FrameWords, Places};
use crate::app::GlyphCraftApp;
use crate::places::kit::{lay, press_on};
use crate::places::shared::line::{Line, Stage};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{Place, PlaceCx};

/// The least room of a weight; more weights than fit scroll with the held one.
const COLUMN: f32 = 74.0;
/// The row's parts from its top: a margin, the letters with their names, the axis.
const TOP: f32 = 4.0;
const LETTERS: f32 = 84.0;
const AXIS: f32 = 18.0;

/// The least room between the labels of two weights.
const ROOM: f32 = 6.0;

/// The room between the name of a weight and what the place says of it.
fn between(note: &Galley) -> f32 {
    if note.size().x > 0.0 { 7.0 } else { 0.0 }
}

/// The name of the weight of `view`, and what the place says of the held letter there.
fn labels(on: &Painter, made: &dyn Place, view: &View, cx: &PlaceCx<'_>, name: &str, look: &Look, held: bool) -> (Arc<Galley>, Arc<Galley>) {
    let note = made.weight_note(view, cx);
    let (face, colour) =
        if made.weight_off(view, cx) { (bold(size::SMALL), look.warn) } else { (font(size::SMALL), if held { look.hold } else { look.text }) };
    (lay(on, name, font(size::SMALL), if held { look.hold } else { look.quiet }), lay(on, &note, face, colour))
}

pub fn show(ui: &mut Ui, row: Rect, places: &mut Places, app: &mut GlyphCraftApp, second: bool) {
    let look = Look::of(ui);
    let words = Env::of(ui).words::<FrameWords>();
    let picked = places.with(app, second, |made, cx| {
        let count = cx.view.doc.weights.len();
        let inside = row.shrink2(vec2(gap::S, 0.0));
        let fit = ((inside.width() / COLUMN).floor() as usize).clamp(1, count.max(1));
        let first = cx.focus.weight.saturating_sub(fit / 2).min(count.saturating_sub(fit));
        let column = inside.width() / fit as f32;
        let mut picked = None;
        // One name that has no room beside what the place says puts every one above it.
        let beside = cx.view.doc.weights.iter().enumerate().skip(first).take(fit).all(|(i, weight)| {
            let view = cx.view.at(i);
            let (name, note) = labels(ui.painter(), &*made, &view, cx, &weight.name, &look, i == cx.focus.weight);
            name.size().x + between(&note) + note.size().x <= column - ROOM
        });
        for (i, weight) in cx.view.doc.weights.iter().enumerate().skip(first).take(fit) {
            let view = cx.view.at(i);
            let on = i == cx.focus.weight;
            let left = inside.left() + (i - first) as f32 * column;
            let rect = Rect::from_min_size(pos2(left, row.top() + TOP), vec2(column, LETTERS - 1.0));
            let response = press_on(ui, rect, cx.slot.with(("weight", i)), &weight.name, true, on);
            if on {
                ui.painter().rect(rect, look.radius + 2.0, look.paper, Stroke::new(1.5, look.hold), egui::StrokeKind::Inside);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, look.radius + 2.0, look.hover);
            }
            let cluster = made.weight_cluster(&view, cx);
            let letters = if cluster.is_some() { Line::default() } else { Line::of(&view, &made.weight_letters(cx)) };
            let width = cluster.as_ref().map_or(letters.width, |c| c.width);
            let mut scale = size::WEIGHT_LETTER / (view.em() as f32 * 1.14);
            if letters.letters.len() > 1 || cluster.is_some() {
                scale = scale.min((column - 10.0).max(10.0) / width.max(1.0) as f32);
            }
            let wide = width as f32 * scale;
            let ink = if on || weight.drawn.is_some() { look.ink } else { look.between };
            let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let stage = Stage { origin: pos2(rect.center().x - wide / 2.0, rect.top() + 46.0), scale };
            stage.draw(&clip, cx.ink, &letters, |_| ink);
            for (name, x, y) in cluster.iter().flat_map(|c| &c.glyphs) {
                cx.ink.letter(&clip, &view.get(name), stage.point(*x, *y), scale, ink);
            }
            // The name, and what the place says, as one line in the middle.
            let (name, note) = labels(&clip, &*made, &view, cx, &weight.name, &look, on);
            let space = between(&note);
            let y = rect.top() + 71.0;
            let both = name.size().x + space + note.size().x;
            if beside {
                let x = rect.center().x - both / 2.0;
                let end = x + name.size().x + space;
                clip.galley(Align2::LEFT_CENTER.anchor_size(pos2(x, y), name.size()).min, name, look.quiet);
                clip.galley(Align2::LEFT_CENTER.anchor_size(pos2(end, y), note.size()).min, note, look.text);
            } else {
                clip.galley(Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, y - 7.0), name.size()).min, name, look.quiet);
                clip.galley(Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, y + 5.0), note.size()).min, note, look.text);
            }
            if response.clicked() {
                picked = Some(i);
            }
        }
        // The axis runs from the middle of the first column to the middle of the last.
        let line = (inside.left() + column / 2.0, inside.right() - column / 2.0);
        let y = row.top() + TOP + LETTERS + AXIS / 2.0 + 2.0;
        let at = |along: f32| line.0 + (line.1 - line.0) * along;
        // A weight's dot stands under its letter.
        let spread = |i: usize| i.saturating_sub(first) as f32 / (fit.max(2) - 1) as f32;
        ui.painter().line_segment([pos2(line.0, y), pos2(line.1, y)], Stroke::new(3.0, look.track));
        let area = Rect::from_x_y_ranges(line.0 - 8.0..=line.1 + 8.0, y - AXIS / 2.0..=y + AXIS / 2.0);
        let axis =
            ui.interact(area, Id::unique(("places.axis", cx.slot)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        axis.widget_info(|| {
            let mut info = WidgetInfo::slider(true, cx.focus.weight as f64, words.axis.as_str());
            info.role = Role::Slider;
            info
        });
        for i in first..first + fit {
            let drawn = cx.view.doc.weights.get(i).is_some_and(|w| w.drawn.is_some());
            let (radius, colour) = if drawn { (4.5, look.dot_drawn) } else { (2.5, look.dot) };
            if i != cx.focus.weight {
                ui.painter().circle_filled(pos2(at(spread(i)), y), radius, colour);
            }
        }
        ui.painter().circle(pos2(at(spread(cx.focus.weight)), y), 7.0, look.paper, Stroke::new(2.0, look.hold));
        if let Some(p) = axis.interact_pointer_pos()
            && (axis.dragged() || axis.clicked())
        {
            let near = |i: &usize| (at(spread(*i)) - p.x).abs();
            picked = (first..first + fit).min_by(|a, b| near(a).total_cmp(&near(b)));
        }
        picked
    });
    if let Some(Some(weight)) = picked {
        places.with(app, second, |_, cx| cx.hold_weight(weight));
    }
}
