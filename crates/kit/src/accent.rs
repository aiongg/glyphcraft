//! The accent of the window (12.2.11): one color a person chose, and what light, dark and more contrast make of it, so that
//! words in it and on it stay readable.

use craft::theme::{Rgba, contrast_ratio};
use egui::Color32;

use crate::look::{DARK, DARK_HIGH, LIGHT, LIGHT_HIGH, Look};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The accents ready to choose. The first is that of [`LIGHT`] and [`DARK`], the one the app starts with.
pub const READY: [(&str, Color32); 4] =
    [("Wine", LIGHT.fill), ("Blue", rgb(0x1a, 0x5f, 0xd6)), ("Green", rgb(0x1f, 0x6b, 0x45)), ("Gray", rgb(0x4a, 0x50, 0x57))];

/// The least contrast of words, and of words for people who asked for more.
const WORDS: f64 = 4.5;
const WORDS_HIGH: f64 = 7.0;
/// The least contrast of a button in the accent with the dark panel it lies on.
pub(crate) const APART: f64 = 2.0;

pub(crate) fn contrast(a: Color32, b: Color32) -> f64 {
    let color = |c: Color32| Rgba([c.r(), c.g(), c.b(), u8::MAX]);
    contrast_ratio(color(a), color(b))
}

/// `part` of `over`, the rest `under`.
pub(crate) fn mix(under: Color32, over: Color32, part: f32) -> Color32 {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
    rgb(channel(under.r(), over.r()), channel(under.g(), over.g()), channel(under.b(), over.b()))
}

/// `color`, moved toward `end` only as far as it takes until it is `good`.
fn toward(color: Color32, end: Color32, good: impl Fn(Color32) -> bool) -> Color32 {
    const STEPS: u8 = 100;
    (0..=STEPS).map(|step| mix(color, end, f32::from(step) / f32::from(STEPS))).find(|color| good(*color)).unwrap_or(end)
}

fn light(own: Look, chosen: Color32, least: f64) -> Look {
    let soft = |hold: Color32| mix(Color32::WHITE, hold, 0.13);
    let hold = toward(chosen, Color32::BLACK, |hold| contrast(hold, own.chosen) >= least && contrast(hold, soft(hold)) >= least);
    Look { hold, soft: soft(hold), fill: hold, on_hold: Color32::WHITE, ..own }
}

fn dark(own: Look, chosen: Color32, least: f64) -> Look {
    let apart = toward(chosen, Color32::WHITE, |fill| contrast(fill, own.pane) >= APART);
    let fill = toward(apart, Color32::BLACK, |fill| contrast(fill, Color32::WHITE) >= least);
    let soft = mix(own.paper, fill, 0.4);
    let hold = toward(chosen, Color32::WHITE, |hold| contrast(hold, own.pane) >= least && contrast(hold, soft) >= least);
    Look { hold, soft, fill, on_hold: Color32::WHITE, ..own }
}

/// The fill and the words of a button in the accent of `look`, apart from its pane and readable.
pub(crate) fn button(look: Look) -> (Color32, Color32) {
    let end = if look.is_dark() { Color32::WHITE } else { Color32::BLACK };
    let fill = toward(look.fill, end, |fill| contrast(fill, look.pane) >= APART);
    let other = if contrast(Color32::WHITE, fill) >= contrast(Color32::BLACK, fill) { Color32::WHITE } else { Color32::BLACK };
    (fill, if contrast(look.on_hold, fill) >= WORDS { look.on_hold } else { other })
}

/// `own` with the accent `chosen`, for people who asked for more contrast when `high`.
pub(crate) fn on(own: Look, chosen: Color32, high: bool) -> Look {
    let least = if high { WORDS_HIGH } else { WORDS };
    if own.is_dark() { dark(own, chosen, least) } else { light(own, chosen, least) }
}

/// The looks of the window with the accent `chosen`: light, dark, and both for people who asked for more contrast.
pub(crate) fn looks(chosen: Color32) -> [Look; 4] {
    if chosen == LIGHT.fill {
        return [LIGHT, DARK, LIGHT_HIGH, DARK_HIGH];
    }
    [light(LIGHT, chosen, WORDS), dark(DARK, chosen, WORDS), light(LIGHT_HIGH, chosen, WORDS_HIGH), dark(DARK_HIGH, chosen, WORDS_HIGH)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever color somebody chooses, the words of the window stay readable.
    #[test]
    fn words_stay_readable_in_any_accent() {
        let steps = &[0_u8, 51, 102, 153, 204, 255];
        let any = steps.iter().flat_map(|r| steps.iter().flat_map(move |g| steps.iter().map(move |b| rgb(*r, *g, *b))));
        for chosen in any.chain(READY.map(|ready| ready.1)) {
            for (at, look) in looks(chosen).iter().enumerate() {
                let least = if at < 2 { WORDS } else { WORDS_HIGH };
                for (words, ground) in [(look.hold, look.pane), (look.hold, look.soft), (look.on_hold, look.fill)] {
                    assert!(contrast(words, ground) >= least, "{chosen:?}, look {at}: {words:?} on {ground:?}");
                }
            }
        }
    }
}
