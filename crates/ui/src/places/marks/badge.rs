//! States in short: an icon with a number at the thing it is about. `link` and a count is how many letters move along,
//! `link-broken` is one that stands alone, `warning` is something that is missing.

use std::sync::Arc;

use egui::{Align2, Color32, Id, Pos2, Rect, Response, Ui, pos2, vec2};

use crate::places::PlaceCx;
use crate::places::kit::{Icon, icon, lay, lay_line, press, say};
use crate::places::tokens::{Look, bold, font, gap, size};

/// The height of a badge, and the room between its icon and its number.
const HIGH: f32 = 22.0;
const APART: f32 = 4.0;

/// A badge: its icon and its number, which may be empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    pub icon: Icon,
    pub number: String,
}

impl Badge {
    /// So many letters move along; `None` when there are none.
    pub fn linked(count: usize) -> Option<Badge> {
        (count > 0).then(|| Badge { icon: Icon::Chain, number: count.to_string() })
    }

    /// This one alone moves.
    pub fn alone() -> Badge {
        Badge { icon: Icon::Broken, number: "1".to_string() }
    }

    /// Something is missing.
    pub fn missing() -> Badge {
        Badge { icon: Icon::Warning, number: String::new() }
    }

    fn colour(&self, look: &Look) -> Color32 {
        if self.icon == Icon::Chain { look.hold } else { look.warn }
    }

    fn width(&self, ui: &Ui) -> f32 {
        let number = lay(ui.painter(), &self.number, bold(size::TEXT), Look::of(ui).quiet).size().x;
        size::icon() + 2.0 * gap::S + if self.number.is_empty() { 0.0 } else { APART + number }
    }

    /// Paints the badge in the middle of `rect`; one that is not `on` is quiet.
    pub fn paint(&self, ui: &Ui, rect: Rect, on: bool) {
        let look = Look::of(ui);
        let colour = if on { self.colour(look) } else { look.quiet };
        let left = rect.center().x - self.width(ui) / 2.0 + gap::S;
        let place = Rect::from_center_size(pos2(left + size::icon() / 2.0, rect.center().y), vec2(size::icon(), size::icon()));
        icon::paint(ui.painter(), place, self.icon, size::icon(), colour);
        if !self.number.is_empty() {
            say(ui, pos2(place.right() + APART, rect.center().y), Align2::LEFT_CENTER, &self.number, bold(size::TEXT), colour);
        }
    }

    /// The badge as a button with its left end at `at`. `name` says what a press does.
    pub fn button(&self, ui: &Ui, at: Pos2, id: Id, name: &str, enabled: bool) -> Response {
        let look = Look::of(ui);
        let high = size::line(HIGH);
        let rect = Rect::from_min_size(at - vec2(0.0, high / 2.0), vec2(self.width(ui), high));
        let response = press(ui, rect, id, name, enabled);
        ui.painter().rect_filled(rect, look.radius_chip, if enabled && response.hovered() { look.hover } else { look.soft });
        self.paint(ui, rect, true);
        response.on_hover_text(name)
    }
}

/// The width of a mark drawn beside a name.
pub const SIGN: f32 = 22.0;

/// The mark `mark` small in the middle of `rect`.
pub fn sign(ui: &Ui, cx: &PlaceCx<'_>, rect: Rect, mark: &str) {
    let drawn = cx.view.get(mark);
    let Some(b) = drawn.bounds else { return };
    let room = rect.shrink(3.0);
    // As large as beside a letter of 40 points, or as fits.
    let fits = (room.width() / b.width().max(1.0) as f32).min(room.height() / b.height().max(1.0) as f32);
    let (scale, middle) = (fits.min(40.0 / cx.view.em() as f32), b.center());
    let origin = pos2(rect.center().x - middle.x as f32 * scale, rect.center().y + middle.y as f32 * scale);
    cx.ink.letter(ui.painter(), &drawn, origin, scale, Look::of(ui).ink);
}

/// [`fact`] for an anchor: a mark that sits there stands beside a name that says nothing (`m13`).
pub fn anchor(ui: &mut Ui, cx: &PlaceCx<'_>, icon: Icon, words: &str, mark: Option<&Arc<str>>, end: &str) {
    let top = ui.cursor().min;
    fact(ui, icon, words, end);
    if let Some(mark) = mark {
        let wide = lay(ui.painter(), words, font(size::TEXT), Look::of(ui).text).size().x;
        let left = top.x + size::icon() + gap::S + wide + gap::XS;
        sign(ui, cx, Rect::from_min_size(pos2(left, top.y), vec2(SIGN, size::control())), mark);
    }
}

/// A line of a pane: an icon, a short word, and a number at the end.
pub fn fact(ui: &mut Ui, icon: Icon, words: &str, end: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let place = Rect::from_center_size(pos2(rect.left() + size::icon() / 2.0, rect.center().y), vec2(size::icon(), size::icon()));
    icon::paint(ui.painter(), place, icon, size::icon(), if icon == Icon::Warning { look.warn } else { look.quiet });
    let end = say(ui, rect.right_center(), Align2::RIGHT_CENTER, end, font(size::SMALL), look.quiet);
    let from = pos2(place.right() + gap::S, rect.center().y);
    lay_line(ui, from, words, font(size::TEXT), look.text, end.left() - from.x - gap::S);
}
