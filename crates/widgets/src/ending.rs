//! What a name field says about the endings of a new name, so that no feature reaches the glyph.

use glyphcraft_kit::Value;

/// The words for one row of `glyph.nameAdvice`: the likely name or a few words, and in full.
pub fn ending_words(advice: &Value) -> Option<(String, String)> {
    let said = |key: &str| advice.get(key).and_then(Value::as_str);
    let full = said("message")?;
    let why = match said("kind") {
        Some("order") => "Wrong order",
        Some("language") => "No such language",
        _ => "No feature uses it",
    };
    Some(match said("likely") {
        Some(likely) => (format!("{likely}?"), format!("{why}. Did you mean {likely}?\n{full}")),
        None => (why.to_owned(), full.to_owned()),
    })
}

/// The one sentence under the field a name is typed into, from the answer of `glyph.nameAdvice` for that name.
pub fn ending_note(answer: &Value) -> Option<String> {
    let advice = answer.get("names")?.get(0)?;
    let (_, full) = ending_words(advice)?;
    full.lines().next().map(str::to_owned)
}
