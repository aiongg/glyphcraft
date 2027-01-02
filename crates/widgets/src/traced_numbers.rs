//! The numbers a scan is traced with, as Trace Pages and Trace Image show them: their names, icons, limits and fields.

use egui::Ui;

use crate::fields::{Cursor, Num};

/// The width of a field with its icon.
pub const FIELD: f32 = 108.0;

pub struct Number {
    /// What the engine calls it.
    pub key: &'static str,
    /// The name of the row; the second of two in one row has none.
    pub label: &'static str,
    /// The name of the field.
    pub name: &'static str,
    pub icon: &'static str,
    pub least: f64,
    pub most: f64,
    pub unit: &'static str,
    decimals: usize,
}

pub const THRESHOLD: Number =
    Number { key: "threshold", label: "Threshold", name: "Threshold", icon: "dark", least: 1.0, most: 99.0, unit: "%", decimals: 0 };
pub const SMALLEST_DOT: Number =
    Number { key: "speck", label: "Smallest dot", name: "Smallest dot", icon: "diameter", least: 0.0, most: 1000.0, unit: "px", decimals: 0 };
pub const TOLERANCE: Number =
    Number { key: "tolerance", label: "Tolerance", name: "Tolerance", icon: "node-smooth", least: 0.5, most: 200.0, unit: "", decimals: 1 };
pub const CORNERS: Number =
    Number { key: "corners", label: "Corners", name: "Corners", icon: "node-corner", least: 6.0, most: 174.0, unit: "°", decimals: 1 };
pub const OFFSET: Number =
    Number { key: "offset", label: "Offset", name: "Offset", icon: "expand", least: -200.0, most: 200.0, unit: "", decimals: 1 };
pub const UPRIGHT: Number =
    Number { key: "upright", label: "Stems", name: "Upright Stems", icon: "stem-vertical", least: 1.0, most: 1000.0, unit: "", decimals: 1 };
pub const LEVEL: Number =
    Number { key: "level", label: "", name: "Level Stems", icon: "stem-horizontal", least: 1.0, most: 1000.0, unit: "", decimals: 1 };
pub const TIDY: Number = Number { key: "tidy", label: "Tidy", name: "Tidy", icon: "similar", least: 0.0, most: 100.0, unit: "%", decimals: 0 };

/// One number for all, or the least and the largest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shared {
    None,
    One(f64),
    Range(f64, f64),
}

impl FromIterator<f64> for Shared {
    fn from_iter<I: IntoIterator<Item = f64>>(numbers: I) -> Shared {
        let mut out = Shared::None;
        for number in numbers {
            out = match out {
                Shared::None => Shared::One(number),
                Shared::One(one) if one == number => Shared::One(one),
                Shared::One(one) => Shared::Range(one.min(number), one.max(number)),
                Shared::Range(least, most) => Shared::Range(least.min(number), most.max(number)),
            };
        }
        out
    }
}

/// How a field is shown.
#[derive(Clone)]
pub struct Shows<'a> {
    pub enabled: bool,
    /// Gives the number at each key that is typed.
    pub live: bool,
    /// What the field is about: a number typed for one thing is given before another is shown.
    pub of: &'a str,
    pub width: f32,
    /// Puts the cursor into it, once.
    pub cursor: Option<Cursor>,
}

impl Number {
    /// The field. Gives what was entered; `Some(None)` when it was emptied. What has no number, such as the stems of a letter
    /// without any, has nothing to set.
    pub fn show(&self, ui: &mut Ui, now: Shared, shows: &Shows<'_>) -> Option<Option<f64>> {
        let range = if let Shared::Range(least, most) = now { format!("({}\u{2013}{})", least.round(), most.round()) } else { String::new() };
        let num = match now {
            Shared::None => Num::maybe(self.name, None).from_empty(0.0),
            Shared::One(one) => Num::maybe(self.name, Some(one)),
            Shared::Range(..) => Num::shared(self.name, None).range(glyphcraft_kit::own(&range)),
        };
        let enabled = shows.enabled && now != Shared::None;
        let num =
            num.icon(self.icon).decimals(self.decimals).between(self.least, self.most).enabled(enabled).of(shows.of).cursor(shows.cursor.clone());
        let num = if self.unit.is_empty() { num } else { num.unit(self.unit) };
        let num = if shows.live { num.at_each_key() } else { num };
        let round = |value: f64| if self.decimals == 0 { value.round() } else { value };
        num.entered(ui, shows.width).map(|value| value.map(|value| round(value).clamp(self.least, self.most)))
    }
}
