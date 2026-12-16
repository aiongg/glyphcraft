//! The normalised dump hides what differs between two builds of the same font: the glyph order
//! of `post` names.

use super::*;

#[test]
fn post_extra_names_are_sorted() {
    let lines: Vec<String> = [
        "  <post>",
        "    <formatType value=\"2.0\"/>",
        "    <extraNames>",
        "      <!-- following are the name that are not taken from the standard Mac glyph order -->",
        "      <psName name=\"b.alt\"/>",
        "      <psName name=\"a.alt\"/>",
        "      <psName name=\"a\"/>",
        "    </extraNames>",
        "  </post>",
    ]
    .iter()
    .map(|l| l.to_string())
    .collect();
    let sorted = ttxn::post_lines(lines.clone());
    assert_eq!(sorted.get(4).map(String::as_str), Some("      <psName name=\"a\"/>"), "{sorted:?}");
    assert_eq!(sorted.get(5).map(String::as_str), Some("      <psName name=\"a.alt\"/>"));
    assert_eq!(sorted.get(6).map(String::as_str), Some("      <psName name=\"b.alt\"/>"));
    assert_eq!(sorted.len(), lines.len());
    assert_eq!(sorted.get(3), lines.get(3), "the comment stays first");
    assert_eq!(sorted.last(), lines.last());
}
