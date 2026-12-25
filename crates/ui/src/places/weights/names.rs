//! The usual names of weights and the numbers that go with them.

use craft::ui::runtime::commands::CommandRef;
pub use glyphcraft_engine::cmd::variation_tools::width_class;
use glyphcraft_model::{Font, MAX_NAME_LEN};
use serde_json::Value;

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

/// Ends the name of a new style that the font has already: the person says what it is called before the command runs
/// ([`open_in`]). No text has this character.
const OPEN: char = '\u{ffff}';

/// Whether a person can call a style `name`.
pub fn fits(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name.len() <= MAX_NAME_LEN && !name.chars().any(|c| c.is_control() || c == OPEN)
}

/// `name`, left open where another style or a drawing has it.
pub fn free(font: &Font, name: &str) -> String {
    if taken(font, name) { format!("{name}{OPEN}") } else { name.to_string() }
}

/// The name of a drawing, for the style it becomes: left open where a style has it.
pub fn of_drawing(font: &Font, name: &str) -> String {
    let has = font.instances.iter().any(|i| i.kind.is_none() && i.name.eq_ignore_ascii_case(name));
    if has { format!("{name}{OPEN}") } else { name.to_string() }
}

/// The usual name for a style at the value `value`, left open where the font has it. A style is never called after its number.
pub fn suggest(font: &Font, value: f64) -> String {
    free(font, nearest(value).1)
}

/// The row that adds the style `name`, whose words `say` gives. It ends in dots where the name is open.
pub fn row(name: &str, say: impl FnOnce(&str) -> String) -> String {
    match name.strip_suffix(OPEN) {
        Some(usual) => format!("{}\u{2026}", say(usual)),
        None => say(name),
    }
}

/// The open name of a style that `command` adds, alone or as one of its steps.
pub fn open_in(command: &CommandRef) -> Option<&str> {
    let steps = command.params.get("steps").and_then(Value::as_array).into_iter().flatten();
    let all = std::iter::once(&command.params).chain(steps.filter_map(|step| step.get("params")));
    all.filter_map(|params| params.get("styleName")?.as_str()).find(|name| name.ends_with(OPEN))
}

/// `command` with `name` wherever it says `open`, the name of its undo step among them.
pub fn filled(command: &CommandRef, open: &str, name: &str) -> CommandRef {
    fn put(value: &mut Value, open: &str, name: &str) {
        match value {
            Value::String(text) if text.contains(open) => *text = text.replace(open, name),
            Value::Array(all) => all.iter_mut().for_each(|value| put(value, open, name)),
            Value::Object(all) => all.values_mut().for_each(|value| put(value, open, name)),
            _ => {}
        }
    }
    let mut filled = command.clone();
    put(&mut filled.params, open, name);
    filled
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
        assert_eq!(suggest(&font, 612.0), "SemiBold");
        // The one it has is open, and is no name yet.
        let open = suggest(&font, 494.0);
        assert_eq!(row(&open, |name| format!("In between: {name}")), "In between: Medium\u{2026}");
        let step = |name: &str| serde_json::json!({"command": "font.instance.add", "params": {"styleName": name, "weightClass": 500}});
        let batch = |name: &str| CommandRef::with_params("command.batch", serde_json::json!({"label": format!("Add {name}"), "steps": [step(name)]}));
        assert_eq!(open_in(&batch(&open)), Some(open.as_str()));
        assert_eq!(open_in(&batch("Medium")), None);
        assert_eq!(filled(&batch(&open), &open, "Book"), batch("Book"));
        let long = "a".repeat(MAX_NAME_LEN + 1);
        assert!(fits(" Book "));
        for name in [" ", "a\tb", open.as_str(), long.as_str()] {
            assert!(!fits(name), "{name:?}");
        }
    }
}
