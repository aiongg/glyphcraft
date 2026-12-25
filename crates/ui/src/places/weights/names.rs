//! The usual names of weights and the numbers that go with them.

pub use glyphcraft_engine::cmd::variation_tools::width_class;
use glyphcraft_model::Font;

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

/// Whether a style or a drawing of the font is called `name`.
pub fn taken(font: &Font, name: &str) -> bool {
    font.instances.iter().any(|i| i.name.eq_ignore_ascii_case(name)) || font.masters.iter().any(|m| font.master_name(m).eq_ignore_ascii_case(name))
}

/// The usual weight nearest to the value `value`: Medium from 450 up to 549.
pub fn nearest(value: f64) -> (f64, &'static str) {
    let mut best = (400.0, "Regular");
    for (class, name) in USUAL {
        // Halfway between two the heavier one.
        if (value - class).abs() <= (value - best.0).abs() {
            best = (class, name);
        }
    }
    best
}

/// `name`, or `name 2` and so on where another style has it.
pub fn free(font: &Font, name: &str) -> String {
    let more = (2..=font.instances.len() + font.masters.len() + 2).map(|n| format!("{name} {n}"));
    std::iter::once(name.to_string()).chain(more).find(|n| !taken(font, n)).unwrap_or_else(|| name.to_string())
}

/// A name for a style at the value `value` that no other style has. A style is never called after its number.
pub fn suggest(font: &Font, value: f64) -> String {
    free(font, nearest(value).1)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::Instance;

    use super::*;

    #[test]
    fn a_style_is_called_after_the_nearest_usual_weight_and_never_after_its_number() {
        let cases = [(20.0, "Thin"), (149.0, "Thin"), (150.0, "ExtraLight"), (449.0, "Regular"), (450.0, "Medium"), (494.0, "Medium")];
        let heavy = [(749.0, "Bold"), (850.0, "Black"), (1000.0, "Black")];
        for (value, name) in cases.into_iter().chain(heavy) {
            assert_eq!(nearest(value).1, name, "{value}");
        }
        let mut font = Font::new("Names");
        font.instances = Arc::new(vec![Instance { name: "Medium".into(), ..Instance::default() }]);
        assert_eq!(suggest(&font, 494.0), "Medium 2");
        assert_eq!(suggest(&font, 612.0), "SemiBold");
    }
}
