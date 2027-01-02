//! The ends of joined letters. Where a letter was cut from its neighbour its stroke ends at the height the writer happened
//! to be at. Letters set side by side meet only when all ends lie at one height: attached at different ones, each letter
//! would lift or lower those after it, and a word would leave its line.
//!
//! | Step | Function |
//! |---|---|
//! | The common height, from the letters taken | [`height`] |
//! | A drawing with its ends bent to that height | [`meet`] |
//!
//! The picture is bent, not the outline, so that both stay the same. An end further away than [`MOST_BENT`], such as that
//! of an `o` or `v` at the top, stays as written: the next letter begins beside it, on the line.

use glyphcraft_geom::{Affine, Point, Vec2};

use crate::drawn::{Choice, Drawn};
use crate::raster::Field;
use crate::reading::{Reading, TYPE_PER_X};
use crate::{Error, Picture};

/// The furthest an end is moved, in x-heights.
const MOST_BENT: f64 = 0.25;
/// How far from the end the stroke is bent, in x-heights; a part of the way to the other end at the most, so that one end
/// stays when the other is moved. Smaller bends more sharply; less than 1.5 times [`MOST_BENT`] would fold the ink.
const REACH: f64 = 0.6;
const MOST_OF_WIDTH: f64 = 0.8;
/// How far each letter runs over the place where it was cut, in x-heights: cut ends are traced round, and round ends that
/// only touch leave a notch.
const OVERLAP: f64 = 0.03;

/// The height at which letters meet is a whole number of these shares of the x-height, so that one more example doesn't change every letter.
const HEIGHT_STEPS: f64 = 50.0;

/// The height at which the letters taken meet, over the baseline in x-heights: the middle one of all cuts.
pub fn height(reading: &Reading, choices: &[Choice], cancel: &dyn Fn() -> bool) -> Result<Option<f64>, Error> {
    let mut all = Vec::new();
    for place in choices.iter().flat_map(|choice| &choice.examples) {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let Ok(cut) = reading.cut(*place, reading.x_height()) else { continue };
        let x_height = cut.type_px / TYPE_PER_X;
        all.extend([cut.left_cut, cut.right_cut].into_iter().flatten().map(|at| (at.y - cut.anchor.y) / x_height));
    }
    all.retain(|height: &f64| height.is_finite());
    all.sort_by(f64::total_cmp);
    Ok(all.get(all.len() / 2).map(|height| (height * HEIGHT_STEPS).round() / HEIGHT_STEPS))
}

/// `drawn` with both cuts at `height` (in x-heights) and the ink near them bent there.
pub fn meet(drawn: Drawn, height: f64) -> Result<Drawn, Error> {
    let x_height = drawn.type_px / TYPE_PER_X;
    let (cuts, goal) = ([drawn.left_cut, drawn.right_cut], drawn.anchor.y + height * x_height);
    if !(goal.is_finite() && x_height > 0.0) || cuts == [None, None] {
        return Ok(drawn);
    }
    let pad = (MOST_BENT * x_height).ceil() as usize + 1;
    let up = |p: Point| Point::new(p.x + pad as f64, p.y + pad as f64);
    let mut ink = Field::of(&drawn.picture).padded(pad);
    let goal = goal + pad as f64;
    let reach = match cuts {
        [Some(left), Some(right)] => (REACH * x_height).min(MOST_OF_WIDTH * (right.x - left.x).abs()),
        _ => REACH * x_height,
    };
    for (cut, inward) in cuts.into_iter().zip([1.0, -1.0]) {
        let Some(cut) = cut.map(up) else { continue };
        let by = goal - cut.y;
        if by.abs() <= MOST_BENT * x_height && reach > 1.0 {
            ink = bent(&ink, Point::new(cut.x, goal), by, inward, (reach, REACH * x_height));
        }
    }
    let [left, right] = cuts;
    let to = |cut: Option<Point>, inward: f64| cut.map(|cut| Point::new(cut.x + pad as f64 + inward * OVERLAP * x_height, goal));
    let levels = ink.v.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
    Drawn {
        picture: Picture::new(ink.w as u32, ink.h as u32, levels)?,
        anchor: up(drawn.anchor),
        type_px: drawn.type_px,
        left_cut: to(left, 1.0),
        right_cut: to(right, -1.0),
        behind: drawn.behind.map(|behind| behind.moved(Affine::translate(Vec2::new(pad as f64, pad as f64)))),
    }
    .trimmed()
}

/// The ink moved up by `by` at `end` and less and less up to `reach` from it, sideways toward `inward` and up and down.
fn bent(ink: &Field, end: Point, by: f64, inward: f64, reach: (f64, f64)) -> Field {
    let mut out = Field::new(ink.w, ink.h, 0.0);
    for row in 0..ink.h {
        let y = ink.h as f64 - 0.5 - row as f64;
        for column in 0..ink.w {
            let x = column as f64 + 0.5;
            let away = (((x - end.x) * inward).max(0.0) / reach.0).hypot((y - end.y) / reach.1).min(1.0);
            let share = 1.0 - away * away * (3.0 - 2.0 * away);
            // Rows are counted from the top.
            out.set(column, row, ink.sample(column as f64, row as f64 + by * share));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The middle of the ink over the foot of the picture, `x` pixels from the anchor.
    fn stroke_at(drawn: &Drawn, x: f64) -> f64 {
        let ink = Field::of(&drawn.picture);
        let column = (drawn.anchor.x + x) as isize;
        let (sum, all) = (0..ink.h as isize)
            .map(|row| (ink.get(column, row), ink.h as f64 - 0.5 - row as f64))
            .fold((0.0, 0.0), |(sum, all), (v, y)| (sum + f64::from(v) * y, all + f64::from(v)));
        sum / all - drawn.anchor.y
    }

    /// If this breaks, the letters of joined handwriting climb or fall along each word.
    #[test]
    fn strokes_cut_at_different_heights_meet_at_one() {
        // A level stroke 120 pixels long and 6 thick; the x-height is 100 pixels.
        for foot in [15usize, 32] {
            let ink =
                (0..160 * 80).map(|i| if (20..140).contains(&(i % 160)) && (foot..foot + 6).contains(&(79 - i / 160)) { 255 } else { 0 }).collect();
            let at = |x: f64| Some(Point::new(x, foot as f64 + 3.0));
            let picture = Picture::new(160, 80, ink).unwrap();
            let drawn = Drawn {
                picture,
                anchor: Point::new(80.0, 10.0),
                type_px: 100.0 * TYPE_PER_X,
                left_cut: at(20.0),
                right_cut: at(140.0),
                behind: None,
            };
            let met = meet(drawn, 0.18).unwrap();
            for (cut, x) in [(met.left_cut.unwrap(), -58.0), (met.right_cut.unwrap(), 57.0)] {
                assert!((cut.y - met.anchor.y - 18.0).abs() < 1e-6);
                assert!((stroke_at(&met, x) - 18.0).abs() < 1.0, "the stroke ends {} high", stroke_at(&met, x));
            }
            assert!((stroke_at(&met, 0.0) - (foot as f64 - 7.0)).abs() < 1.0, "the middle of the letter stays");
        }
    }
}
