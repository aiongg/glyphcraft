//! The words that go with a number in a message.

use std::fmt::Display;

/// `one` when `n` is written `1`, else `many`: `format!("{n} {}", noun(n, "shape", "shapes"))`. The words may be more than
/// a noun, such as "path was" and "paths were". `cargo xtask i18n-report` reads both sentences from a call with literals.
pub fn noun(n: impl Display, one: &'static str, many: &'static str) -> &'static str {
    if n.to_string() == "1" { one } else { many }
}

#[cfg(test)]
mod tests {
    use super::noun;

    /// The number decides as it is shown, whatever type it has.
    #[test]
    fn only_a_number_shown_as_1_has_the_singular() {
        for (n, word) in [(0, "paths"), (1, "path"), (2, "paths"), (11, "paths")] {
            assert_eq!(noun(n, "path", "paths"), word, "{n}");
        }
        assert_eq!([noun(1.0, "unit", "units"), noun(1.5, "unit", "units"), noun("1", "unit", "units")], ["unit", "units", "unit"]);
    }
}
