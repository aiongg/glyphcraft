//! Lines at heights of a word, each joined to a row at the start that states its height, with the overshoot as a band.

use egui::{Color32, Pos2, Rect, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::{Look, Way};

/// The room in which the lines bend from their rows to their heights.
const LEAD: f32 = 48.0;
const FIRST: f32 = 14.0;
/// Room above the highest and below the lowest line.
const EDGE: f32 = 8.0;

/// One line, in units of the font.
pub struct Height {
    pub at: f64,
    /// The height of the band, negative below the line.
    pub zone: f64,
    /// The middle of its row on the screen; none where no row stands beside the drawing.
    pub row: Option<f32>,
    /// The pointer is at its row: the line stands out.
    pub hot: bool,
}

/// How heights lie in the drawing: the points for one unit, and the height at its top edge.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub scale: f32,
    pub high: f64,
}

/// Where the lines were drawn, for a drag on them.
pub struct Placed {
    pub fit: Fit,
    /// From where to where each line runs level.
    pub across: egui::Rangef,
    /// The height on the screen of each of `lines`.
    pub at: Vec<f32>,
}

/// `held` keeps the fit of the frame a drag began in, so that the drawing stands still under the pointer.
///
/// `word` fills the word, given where its baseline begins and the points for one unit; `reach` is how far up and down it
/// goes, and `width` how wide it is, in units. The rows stand at the left of `place`, or at its right in a window that reads from the
/// right; the word runs from the left in both.
pub fn height_lines(ui: &Ui, place: Rect, lines: &[Height], reach: (f64, f64), width: f64, held: Option<Fit>, word: &dyn Fn(Pos2, f32)) -> Placed {
    let finite = |value: f64| value.is_finite().then_some(value);
    let ends = lines.iter().flat_map(|line| [Some(line.at), Some(line.at + line.zone)]).flatten().chain([reach.0, reach.1, 0.0]);
    let (low, high) = ends.filter_map(finite).fold((0.0_f64, 0.0_f64), |(low, high), value| (low.min(value), high.max(value)));
    let lead = if lines.iter().any(|line| line.row.is_some()) { LEAD } else { 0.0 };
    let room = (place.width() - lead - FIRST).max(1.0);
    let tall = (place.height() - 2.0 * EDGE).max(1.0);
    let span = (high - low).max(1.0) as f32;
    let mut scale = tall / span;
    if width > 0.0 {
        scale = scale.min(room / width as f32);
    }
    let Fit { scale, high } = held.unwrap_or(Fit { scale, high });
    let y = |value: f64| place.top() + EDGE + (high - value) as f32 * scale;
    let look = Look::of(ui);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(place));
    let start = place.left() + lead;
    let end = place.right();
    let way = Way::of(place);
    let level = way.rect(Rect::from_min_max(pos2(start, place.top()), pos2(end, place.bottom()))).x_range();
    for line in lines.iter().filter(|line| line.at.is_finite() && line.zone.is_finite() && line.zone != 0.0) {
        let band = Rect::from_two_pos(pos2(level.min, y(line.at)), pos2(level.max, y(line.at + line.zone)));
        painter.rect_filled(band, 0.0, fade(look.hand, if line.hot { 0.4 } else { 0.22 }));
    }
    let any_hot = lines.iter().any(|line| line.hot);
    if width > 0.0 {
        let room = Rect::from_min_size(pos2(start + FIRST, y(0.0)), vec2(width as f32 * scale, 0.0));
        word(way.rect(room).min, scale);
    }
    for line in lines.iter().filter(|line| line.at.is_finite()) {
        let ink = match (line.hot, any_hot) {
            (true, _) => look.hand,
            (false, true) => fade(look.hand, 0.3),
            (false, false) => fade(look.hand, 0.55),
        };
        let stroke = Stroke::new(if line.hot { 2.0 } else { 1.0 }, ink);
        let at = y(line.at);
        if let Some(row) = line.row {
            let points = [pos2(place.left(), row), pos2(place.left() + 12.0, row), pos2(start, at), pos2(end, at)];
            painter.add(egui::Shape::line(points.map(|point| way.pos(point)).to_vec(), stroke));
        } else {
            painter.hline(level, at, stroke);
        }
    }
    Placed { fit: Fit { scale, high }, across: level, at: lines.iter().map(|line| y(line.at)).collect() }
}

fn fade(colour: Color32, part: f32) -> Color32 {
    colour.gamma_multiply(part)
}
