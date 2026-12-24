//! The usual names of weights and the numbers that go with them.

use glyphcraft_model::{Font, axes};

/// The standard weights.
pub const USUAL: [(f64, &str); 9] = [
    (100.0, "Thin"),
    (200.0, "ExtraLight"),
    (300.0, "Light"),
    (400.0, "Regular"),
    (500.0, "Medium"),
    (600.0, "SemiBold"),
    (700.0, "Bold"),
    (800.0, "ExtraBold"),
    (900.0, "Black"),
];

/// The number that goes with a usual name.
pub fn class_of(name: &str) -> Option<f64> {
    USUAL.iter().find(|(_, usual)| usual.eq_ignore_ascii_case(name)).map(|(class, _)| *class)
}

/// The width class, 1 to 9, nearest to a width in percent of the normal one.
pub fn width_class(percent: f64) -> u8 {
    let far = |class: u8| axes::width_class_value(f64::from(class)).map_or(f64::INFINITY, |v| (v - percent).abs());
    (1..=9).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(5)
}

/// Whether a style or a drawing of the font is called `name`.
fn taken(font: &Font, name: &str) -> bool {
    font.instances.iter().any(|i| i.name.eq_ignore_ascii_case(name)) || font.masters.iter().any(|m| font.master_name(m).eq_ignore_ascii_case(name))
}

/// A name for a style of the weight `class` that no other style has.
pub fn suggest(font: &Font, class: f64) -> String {
    let usual = USUAL.iter().find(|(c, _)| (c - class).abs() <= 25.0).map(|(_, name)| *name);
    if let Some(name) = usual.filter(|n| !taken(font, n)) {
        return name.to_string();
    }
    let plain = format!("W{class:.0}");
    let more = (2..=font.instances.len() + font.masters.len() + 2).map(|n| format!("{plain} {n}"));
    std::iter::once(plain.clone()).chain(more).find(|n| !taken(font, n)).unwrap_or(plain)
}
