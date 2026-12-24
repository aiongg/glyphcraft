//! The rulers at the top and the left of the paper, and pulling a guide out of them.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{CursorIcon, Rect, Response, Sense, Stroke, Ui, pos2};
use serde_json::json;

use super::numbers::Edited;
use super::{Draw, DrawWords};
use crate::canvas::camera::Camera;
use crate::places::PlaceCx;
use crate::places::tokens::{Look, gap};

/// How wide a ruler is.
pub(super) const BAND: f32 = gap::M;
/// The least room between two long ticks, in points, the short ticks from one long one to the next, and the most ticks.
const LONG: f64 = 80.0;
const SHORT: i64 = 5;
const MAX_TICKS: i64 = 600;

/// The step of the long ticks in font units: 1, 2 or 5 times a power of ten, at least [`LONG`] points apart.
fn long_step(scale: f64) -> Option<f64> {
    let least = LONG / scale;
    if !(least.is_finite() && least > 0.0) {
        return None;
    }
    let ten = 10f64.powf(least.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * ten).find(|step| *step >= least).filter(|step| step.is_finite())
}

/// The values of the ticks between `from` and `to`, and whether each is a long one.
fn ticks(from: f64, to: f64, step: f64) -> Vec<(f64, bool)> {
    let short = step / SHORT as f64;
    let (first, last) = ((from / short).ceil(), (to / short).floor());
    if !(first.is_finite() && last.is_finite()) || last < first || last - first > MAX_TICKS as f64 {
        return Vec::new();
    }
    (first as i64..=last as i64).map(|i| (i as f64 * short, i % SHORT == 0)).collect()
}

impl Draw {
    /// Draws both rulers; a drag that begins on one pulls a guide onto the letter. Returns whether the pointer is theirs.
    pub(super) fn rulers(&mut self, ui: &Ui, room: Rect, cx: &mut PlaceCx<'_>, edited: &Edited, camera: &Camera) -> bool {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<DrawWords>();
        let top = Rect::from_min_max(room.min, pos2(room.right(), room.top() + BAND));
        let left = Rect::from_min_max(pos2(room.left(), room.top() + BAND), pos2(room.left() + BAND, room.bottom()));
        let painter = ui.painter().with_clip_rect(room);
        for band in [top, left] {
            painter.rect_filled(band, 0.0, look.pane);
        }
        let (low, high) = (camera.to_font(left.left_bottom()), camera.to_font(top.right_top()));
        if let Some(step) = long_step(camera.scale()) {
            let length = |long: bool| if long { BAND - 3.0 } else { 4.0 };
            let stroke = Stroke::new(1.0, look.pale);
            for (x, long) in ticks(low.x, high.x, step) {
                let at = camera.to_screen((x, 0.0).into()).x.round() + 0.5;
                if at > left.right() {
                    painter.vline(at, top.bottom() - length(long)..=top.bottom(), stroke);
                }
            }
            for (y, long) in ticks(low.y, high.y, step) {
                let at = camera.to_screen((0.0, y).into()).y.round() + 0.5;
                if at > top.bottom() {
                    painter.hline(left.right() - length(long)..=left.right(), at, stroke);
                }
            }
        }
        let across = ui.interact(top, cx.slot.with("ruler top"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeVertical);
        let down = ui.interact(left, cx.slot.with("ruler left"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
        let mut on = false;
        for (response, angle) in [(&across, 0.0), (&down, 90.0)] {
            on |= response.hovered() || response.dragged() || response.drag_stopped();
            if response.drag_started() {
                cx.begin(words.add_guide.as_str());
                self.guide = Some(None);
            }
            self.pull(response, angle, (top, left), cx, edited, camera);
        }
        on
    }

    /// One pass of pulling a guide: it follows the pointer, and is gone when it is let go on a ruler.
    fn pull(&mut self, response: &Response, angle: f64, bands: (Rect, Rect), cx: &mut PlaceCx<'_>, edited: &Edited, camera: &Camera) {
        let Some(was) = self.guide.filter(|_| response.dragged() || response.drag_stopped()) else { return };
        if let Some(at) = response.interact_pointer_pos() {
            let p = camera.to_font(at);
            let back = bands.0.contains(at) || bands.1.contains(at);
            let to = (!back && p.x.is_finite() && p.y.is_finite()).then(|| [p.x.round(), p.y.round()]);
            if let Some([x, y]) = to
                && to != was
            {
                let held = Arc::clone(&cx.focus.glyph);
                let params = json!({ "glyph": &*held, "layer": edited.layer, "x": x, "y": y, "angle": angle });
                cx.preview(CommandRef::with_params("guide.add", params));
            }
            self.guide = Some(to);
        }
        if response.drag_stopped() {
            match self.guide.take().flatten() {
                Some(_) => cx.commit(),
                None => cx.cancel(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{long_step, ticks};

    #[test]
    fn long_ticks_are_round_numbers_with_room_between_them() {
        assert_eq!(long_step(1.0), Some(100.0));
        assert_eq!(long_step(0.25), Some(500.0));
        assert_eq!(long_step(0.0), None);
        assert_eq!(long_step(f64::NAN), None);
        assert_eq!(ticks(-30.0, 45.0, 100.0), [(-20.0, false), (0.0, true), (20.0, false), (40.0, false)]);
        assert!(ticks(0.0, 1e12, 100.0).is_empty());
    }
}
