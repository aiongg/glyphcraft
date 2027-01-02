//! What a number field shows for several things: the number they share, or the smallest and the largest in gray and in
//! parentheses, `(480–620)`. Every such field writes them by the one rule here.

use egui::{Color32, FontId, Ui};
use glyphcraft_geom::Several;
use serde_json::Value;

use crate::look::size;
use crate::tongue::Label;

/// The most decimals a number shows while it is edited and in its tooltip.
pub const EXACT: usize = 4;

/// `number` with at most so many decimals and no zeros at the end.
pub fn trimmed(number: f64, decimals: usize) -> String {
    if !number.is_finite() {
        return String::new();
    }
    let text = format!("{number:.decimals$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &*text };
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// What a field stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Now {
    /// All have this number, or all have none.
    One(Option<f64>),
    Several(Several),
}

impl Now {
    /// The numbers of the things a field is about, `None` for one without a number.
    pub fn of(numbers: impl IntoIterator<Item = Option<f64>>) -> Now {
        let mut numbers = numbers.into_iter().peekable();
        let first = numbers.peek().copied().flatten();
        Several::differing(numbers).map_or(Now::One(first), Now::Several)
    }

    /// The same from an answer of the engine, which gives the `range` of numbers that differ beside them.
    pub fn told(number: Option<f64>, range: &Value) -> Now {
        let read = || {
            let end = |key: &str| range.get(key).and_then(Value::as_f64).filter(|end| end.is_finite());
            Some(Several { least: end("least")?, most: end("most")?, none: range.get("none").and_then(Value::as_bool) == Some(true) })
        };
        read().map_or(Now::One(number), Now::Several)
    }

    /// The number all of them have.
    pub fn one(self) -> Option<f64> {
        match self {
            Now::One(number) => number,
            Now::Several(_) => None,
        }
    }

    pub fn several(self) -> Option<Several> {
        match self {
            Now::One(_) => None,
            Now::Several(several) => Some(several),
        }
    }
}

/// The two ends, with more decimals than asked for where they would look the same; the second is `None` where they still do.
fn ends(several: Several, decimals: usize) -> (String, Option<String>) {
    for decimals in decimals..=EXACT.max(decimals) {
        let (least, most) = (trimmed(several.least, decimals), trimmed(several.most, decimals));
        if least != most {
            return (least, Some(most));
        }
    }
    (trimmed(several.least, decimals), None)
}

/// `480–620` with the unit at the end. Beside a minus the dash stands apart.
fn whole(several: Several, decimals: usize, unit: &str) -> String {
    match ends(several, decimals) {
        (least, Some(most)) if several.least < 0.0 => format!("{least} \u{2013} {most}{unit}"),
        (least, Some(most)) => format!("{least}\u{2013}{most}{unit}"),
        (one, None) => format!("{one}{unit}"),
    }
}

/// `(40–60%)`, or `(40–60)` where that doesn't fit, or `(40–…)`, or `(…)`. No number is cut.
fn fitted(several: Several, decimals: usize, unit: &str, fits: impl Fn(&str) -> bool) -> String {
    for unit in [unit, ""] {
        let all = format!("({})", whole(several, decimals, unit));
        if fits(&all) {
            return all;
        }
    }
    let (least, most) = ends(several, decimals);
    let apart = if several.least < 0.0 { " " } else { "" };
    let short = format!("({least}{apart}\u{2013}{apart}\u{2026})");
    if most.is_some() && fits(&short) { short } else { "(\u{2026})".to_owned() }
}

/// What a field with `room` points for its text shows in gray.
pub fn in_field(ui: &Ui, several: Several, decimals: usize, unit: &str, room: f32) -> String {
    let wide = |text: &str| ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), FontId::proportional(size::WORDS), Color32::BLACK)).size().x;
    fitted(several, decimals, unit, |text| wide(text) <= room)
}

/// What the pointer finds out over the field: `Width: 480–620`, or `Width: 480–620 or none`.
pub fn hint<'l>(name: impl Into<Label<'l>>, several: Several, decimals: usize, unit: &str) -> String {
    let (name, numbers) = (name.into(), whole(several, decimals, unit));
    let hint = if several.none { crate::fill!("{name}: {numbers} or none", name, numbers) } else { crate::fill!("{name}: {numbers}", name, numbers) };
    hint.shown().to_owned()
}

#[cfg(test)]
mod tests {
    use glyphcraft_engine_core::field_text::parse_number;
    use glyphcraft_geom::Several;

    use super::{Now, fitted, hint};

    fn shown(numbers: &[f64], decimals: usize, unit: &str, letters: usize) -> String {
        let several = Several::of(numbers.iter().copied().map(Some)).unwrap();
        fitted(several, decimals, unit, |text| text.chars().count() <= letters)
    }

    /// The text of a range: rounding, minus, numbers that look the same once rounded, a field that is too short, and things
    /// without a number. A range is never read as a number that was typed.
    #[test]
    fn a_range_is_written_by_one_rule() {
        let cases: [(&[f64], usize, &str, usize, &str); 13] = [
            (&[620.0, 480.0, 500.0], 1, "", 99, "(480–620)"),
            (&[33.333, 66.666], 1, "", 99, "(33.3–66.7)"),
            (&[40.0, 60.0], 0, "%", 99, "(40–60%)"),
            (&[40.0, 60.0], 0, "%", 7, "(40–60)"),
            (&[40.0, 60.0], 0, "%", 6, "(40–…)"),
            (&[-20.0, 40.0], 1, "", 99, "(-20 – 40)"),
            (&[-20.0, -5.5], 1, "°", 99, "(-20 – -5.5°)"),
            (&[80.01, 80.04], 1, "", 99, "(80.01–80.04)"),
            (&[80.000_01, 80.000_02], 1, "", 99, "(80)"),
            (&[1480.0, 1620.0], 0, "", 11, "(1480–1620)"),
            (&[1480.0, 1620.0], 0, "", 10, "(1480–…)"),
            (&[-20.0, 1620.0], 0, "", 9, "(-20 – …)"),
            (&[1480.0, 1620.0], 0, "", 7, "(…)"),
        ];
        for (numbers, decimals, unit, letters, expected) in cases {
            let text = shown(numbers, decimals, unit, letters);
            assert_eq!(text, expected);
            if text.contains(['–', '…']) {
                assert!(parse_number(&text).is_err(), "{text}");
            }
        }
        let some = Now::of([Some(480.0), None, Some(620.0)]).several().unwrap();
        assert_eq!(hint("Width", some, 1, ""), "Width: 480–620 or none");
        assert_eq!(Now::of([Some(20.0), None]).several().map(|several| hint("Width", several, 1, "")), Some("Width: 20 or none".to_owned()));
        assert_eq!(Now::of([Some(20.0), Some(20.0)]), Now::One(Some(20.0)));
        assert_eq!(Now::of([None, None]), Now::One(None));
    }
}
