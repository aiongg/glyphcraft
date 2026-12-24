//! The row of weights: the held letter at every weight, what the place says of it there, the axis below, and the scales
//! of the other axes at the left ([`super::scales`]).

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Galley, Id, Painter, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};

use super::{FrameWords, Places, blend, scales};
use crate::app::GlyphCraftApp;
use crate::places::kit::text::lay_in;
use crate::places::kit::{lay, press_on};
use crate::places::shared::line::{Line, Stage};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{Place, PlaceCx};

/// The least room of a weight at the usual size of words; more weights than fit scroll with the held one.
const COLUMN: f32 = 53.0;
/// What a name keeps at least, in sizes of its words: enough to tell ExtraLight from ExtraBold.
const SHORT: f32 = 3.9;
/// The row's parts from its top: a margin, the letters with their names, the axis.
const TOP: f32 = 4.0;
const LETTERS: f32 = 84.0;
const AXIS: f32 = 18.0;

/// The least room between the labels of two weights, and under them.
const ROOM: f32 = 6.0;
const FOOT: f32 = 4.0;
/// Where the letters stand in a room of this height over the labels; in a lower one they are smaller.
const FULL: f32 = 64.0;
const BASELINE: f32 = 46.0;

/// The room between the name of a weight and what the place says of it.
fn between(note: f32) -> f32 {
    if note > 0.0 { 7.0 } else { 0.0 }
}

/// How the weights share the row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shares {
    /// How many show, and the room of each.
    fit: usize,
    column: f32,
    /// What the place says stands beside the name, else under it. All weights are alike.
    beside: bool,
}

impl Shares {
    /// Shares `inside` points among the weights whose names and notes are so wide. `size` is that of the words, in points.
    /// A note is never cut: first the names beside the notes get shorter, then the notes go under the names, then fewer
    /// weights show.
    fn of(widths: &[(f32, f32)], inside: f32, size: f32) -> Shares {
        let widest = widths.iter().map(|(_, note)| *note).fold(0.0, f32::max);
        let least = (COLUMN * size / size::SMALL).max(widest + ROOM);
        let fit = ((inside / least).floor() as usize).clamp(1, widths.len().max(1));
        let column = inside / fit as f32;
        let beside = widths.iter().all(|(name, note)| name.min(SHORT * size) + between(*note) + note <= column - ROOM);
        Shares { fit, column, beside }
    }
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
    let (left, row) = scales::split(row, places);
    let bad = blend::of(places, app, second);
    if let Some(left) = left {
        scales::show(ui, left, &bad, places, app, second);
    }
    let picked = places.with(app, second, |made, cx| {
        let count = cx.view.doc.weights.len();
        let inside = row.shrink2(vec2(gap::S, 0.0));
        // Measured for every weight, so that the labels stay as they are when the row scrolls.
        let said: Vec<(Arc<Galley>, Arc<Galley>)> = cx
            .view
            .doc
            .weights
            .iter()
            .enumerate()
            .map(|(i, weight)| {
                let name = cx.view.doc.names.get(i).unwrap_or(&weight.name);
                labels(ui.painter(), &*made, &cx.view.at(i), cx, name, look, i == cx.focus.weight)
            })
            .collect();
        let widths: Vec<(f32, f32)> = said.iter().map(|(name, note)| (name.size().x, note.size().x)).collect();
        let Shares { fit, column, beside } = Shares::of(&widths, inside.width(), font(size::SMALL).size);
        // While the axis is dragged the row stands still under the pointer.
        let axis_id = Id::unique(("places.axis", cx.slot));
        let still = ui.data(|d| d.get_temp::<usize>(axis_id)).filter(|first| (*first..*first + fit).contains(&cx.focus.weight));
        let first = still.unwrap_or(cx.focus.weight.saturating_sub(fit / 2)).min(count.saturating_sub(fit));
        // The letters have what the labels leave.
        let line = said.iter().map(|(name, note)| name.size().y.max(note.size().y)).fold(0.0, f32::max);
        let over = LETTERS - 1.0 - FOOT - if beside { line } else { 2.0 * line };
        let part = (over / FULL).clamp(0.2, 1.0);
        let mut picked = None;
        let weights = Rc::clone(&cx.view.doc.weights);
        for (i, weight) in weights.iter().enumerate().skip(first).take(fit) {
            let view = cx.view.at(i);
            let on = i == cx.focus.weight;
            let left = inside.left() + (i - first) as f32 * column;
            let rect = Rect::from_min_size(pos2(left, row.top() + TOP), vec2(column, LETTERS - 1.0));
            let mut response = press_on(ui, rect, cx.slot.with(("weight", i)), &weight.name, true, on);
            if on {
                ui.painter().rect(rect, look.radius + 2.0, look.paper, Stroke::new(1.5, look.hold), egui::StrokeKind::Inside);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, look.radius + 2.0, look.hover);
            }
            let cluster = made.weight_cluster(&view, cx);
            let letters = if cluster.is_some() { Line::default() } else { Line::of(&view, &made.weight_letters(cx)) };
            let width = cluster.as_ref().map_or(letters.width, |c| c.width);
            let mut scale = size::WEIGHT_LETTER * part / (view.em() as f32 * 1.14);
            if letters.letters.len() > 1 || cluster.is_some() {
                scale = scale.min((column - 10.0).max(10.0) / width.max(1.0) as f32);
            }
            let wide = width as f32 * scale;
            let ink = if on || weight.drawn.is_some() { look.ink } else { look.between };
            let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let stage = Stage { origin: pos2(rect.center().x - wide / 2.0, rect.top() + BASELINE * part), scale };
            stage.draw(&clip, cx.ink, &letters, |_| ink);
            for (name, x, y) in cluster.iter().flat_map(|c| &c.glyphs) {
                cx.ink.letter(&clip, &view.get(name), stage.point(*x, *y), scale, ink);
            }
            // The name, and what the place says: one line in the middle, or the second under the first.
            let Some((name, note)) = said.get(i).cloned() else { continue };
            let space = between(note.size().x);
            let most = column - ROOM - if beside { space + note.size().x } else { 0.0 };
            let name = if name.size().x > most {
                response = response.on_hover_text(&weight.name);
                lay_in(&clip, name.text(), font(size::SMALL), if on { look.hold } else { look.quiet }, most)
            } else {
                name
            };
            let y = rect.bottom() - FOOT - line / 2.0;
            if beside {
                let x = rect.center().x - (name.size().x + space + note.size().x) / 2.0;
                let end = x + name.size().x + space;
                clip.galley(Align2::LEFT_CENTER.anchor_size(pos2(x, y), name.size()).min, name, look.quiet);
                clip.galley(Align2::LEFT_CENTER.anchor_size(pos2(end, y), note.size()).min, note, look.text);
            } else {
                clip.galley(Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, y - line), name.size()).min, name, look.quiet);
                clip.galley(Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, y), note.size()).min, note, look.text);
            }
            if let Some(bad) = bad.iter().find(|bad| weight.drawn.as_deref() == Some(bad.master.as_str())) {
                blend::sign(ui, rect, cx.slot.with(("blend", i)), bad, &*made, cx);
            }
            if response.clicked() {
                picked = Some(i);
            }
        }
        // The axis runs from the middle of the first column to the middle of the last.
        let ends = (inside.left() + column / 2.0, inside.right() - column / 2.0);
        let y = row.top() + TOP + LETTERS + AXIS / 2.0 + 2.0;
        let at = |along: f32| ends.0 + (ends.1 - ends.0) * along;
        // A weight's dot stands under its letter.
        let spread = |i: usize| i.saturating_sub(first) as f32 / (fit.max(2) - 1) as f32;
        // It runs on to the edge of the row where there are more weights.
        let from = if first > 0 { row.left() } else { ends.0 };
        let to = if first + fit < count { row.right() } else { ends.1 };
        ui.painter().line_segment([pos2(from, y), pos2(to, y)], Stroke::new(3.0, look.track));
        let area = Rect::from_x_y_ranges(ends.0 - 8.0..=ends.1 + 8.0, y - AXIS / 2.0..=y + AXIS / 2.0);
        let axis = ui.interact(area, axis_id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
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
        ui.data_mut(|d| {
            if axis.dragged() {
                d.insert_temp(axis_id, first);
            } else {
                d.remove::<usize>(axis_id);
            }
        });
        picked
    });
    if let Some(Some(weight)) = picked {
        places.with(app, second, |_, cx| cx.hold_weight(weight));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [f32; 7] = [57.0, 28.0, 42.0, 45.0, 53.0, 25.0, 54.0];

    /// The weights of a row `inside` points wide that all say something `note` points wide.
    fn shares(names: &[f32], note: f32, inside: f32) -> Shares {
        Shares::of(&names.iter().map(|name| (*name, note)).collect::<Vec<_>>(), inside, 12.0)
    }

    #[test]
    fn a_number_is_beside_the_name_then_under_it_and_then_fewer_weights_show() {
        let look = |s: Shares| (s.fit, s.beside);
        assert_eq!(look(shares(&NAMES, 21.0, 800.0)), (7, true), "all in full");
        assert_eq!(look(shares(&NAMES, 21.0, 620.0)), (7, true), "a name is cut, not the number");
        assert_eq!(look(shares(&NAMES, 21.0, 540.0)), (7, false));
        assert_eq!(look(shares(&NAMES, 21.0, 340.0)), (6, false));
        assert_eq!(look(shares(&[57.0; 9], 21.0, 633.0)), (9, false), "nine weights in a window 1180 wide");
        assert_eq!(look(shares(&[57.0; 9], 21.0, 482.0)), (9, false), "with a scale of another axis at the left");
        assert_eq!(look(shares(&NAMES, 0.0, 540.0)), (7, true), "nothing said takes no line");
        assert_eq!(look(shares(&[180.0; 12], 40.0, 620.0)), (11, false), "long names of many weights");
    }

    /// At every width what a weight says has its room, and so has a name one can read.
    #[test]
    fn no_label_is_wider_than_its_weight() {
        for count in [1, 2, 7, 10, 40] {
            for note in [0.0, 21.0, 60.0, 130.0] {
                for size in [12.0, 13.0, 18.0] {
                    for inside in (150..1600).step_by(7) {
                        let inside = inside as f32;
                        let s = Shares::of(&vec![(180.0, note); count], inside, size);
                        assert!(s.fit >= 1 && s.fit <= count && s.fit as f32 * s.column <= inside + 0.01);
                        let taken = if s.beside { SHORT * size + between(note) + note } else { note };
                        assert!(taken + ROOM <= s.column + 0.01, "{count} {note} {size} {inside}: {s:?}");
                    }
                }
            }
        }
    }
}
