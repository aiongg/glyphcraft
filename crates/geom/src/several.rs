//! How far apart the numbers of several things are.

use serde::Serialize;

/// The smallest and the largest number of things that don't share one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Several {
    pub least: f64,
    pub most: f64,
    /// Some of the things have no number.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub none: bool,
}

impl Several {
    /// `None` when none of the things has a number. One that is not finite counts as none.
    pub fn of(numbers: impl IntoIterator<Item = Option<f64>>) -> Option<Several> {
        let mut none = false;
        let mut ends: Option<(f64, f64)> = None;
        for number in numbers {
            match number.filter(|number| number.is_finite()) {
                Some(number) => ends = Some(ends.map_or((number, number), |(least, most)| (least.min(number), most.max(number)))),
                None => none = true,
            }
        }
        ends.map(|(least, most)| Several { least, most, none })
    }

    /// The same, but `None` also when all of them have the same number.
    pub fn differing(numbers: impl IntoIterator<Item = Option<f64>>) -> Option<Several> {
        Several::of(numbers).filter(|several| several.none || several.least != several.most)
    }
}
