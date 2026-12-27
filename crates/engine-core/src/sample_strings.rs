//! Sample strings: the groups of strings Edit View offers (Select Sample Text, Settings › Sample Strings).
//!
//! The groups live in the user settings as `sampleStrings.groups`, a list of `{name, strings}`
//! ([`Reserved::SampleStrings`]). While nothing is stored, or what is stored cannot be read, the built-in
//! groups ([`default_groups`]) stand in. A string is written as the settings write it: `/name ` names a glyph,
//! `/Placeholder` is a placeholder, and the two characters `\n` are a line break.

use serde_json::Value;

use crate::settings::{Reserved, UserSettings};

/// Most groups read from or written to the settings.
pub const MAX_GROUPS: usize = 256;
/// Most strings read or written, over all groups.
pub const MAX_STRINGS: usize = 10_000;
/// Longest sample string, in bytes; longer ones are left out on reading and refused on writing.
pub const MAX_STRING_BYTES: usize = 4096;
/// Longest group name, in characters.
pub const MAX_NAME_CHARS: usize = 128;
/// The name of a group added without one.
pub const NEW_GROUP: &str = "New Group";

/// One group of sample strings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub strings: Vec<String>,
}

/// The built-in groups, used while the settings hold none.
pub fn default_groups() -> Vec<Group> {
    let group = |name: &str, strings: &[&str]| Group { name: name.into(), strings: strings.iter().map(|s| (*s).to_string()).collect() };
    vec![
        group(
            "Spacing",
            &[
                "nnnnnnnn",
                "oooooooo",
                "nnonnoonno",
                "nn/Placeholder nn oo/Placeholder oo",
                "HHOHHOOHHO",
                "HH/Placeholder HH OO/Placeholder OO",
                "HnHoHnHo\\nnHnoHonHo",
            ],
        ),
        group("Figures", &["0123456789", "H0H1H2H3H4H5H6H7H8H9H", "n0n1n2n3n4n5n6n7n8n9n"]),
        group(
            "Punctuation",
            &[
                "n.n,n:n;n!n?n",
                "H.H,H:H;H!H?H",
                "(n) [n] {n} (H) [H] {H}",
                "“n” ‘n’ „n“ «n» ‹n› \"n\" 'n'",
                "n-n n–n n—n H-H H–H H—H",
                "¿n? ¡n! n… n’n n*n n&n",
            ],
        ),
        group(
            "Latin",
            &[
                "Hamburgefonstiv\\nHAMBURGEFONSTIV",
                "Five quacking zephyrs jolt my wax bed.",
                "Jackdaws love my big sphinx of quartz.",
                "Pack my box with five dozen liquor jugs.",
            ],
        ),
        group("Greek", &["Ξεσκεπάζω την ψυχοφθόρα βδελυγμία.", "ΞΕΣΚΕΠΑΖΩ ΤΗΝ ΨΥΧΟΦΘΟΡΑ ΒΔΕΛΥΓΜΙΑ"]),
        group("Cyrillic", &["Съешь же ещё этих мягких французских булок, да выпей чаю.", "СЪЕШЬ ЖЕ ЕЩЁ ЭТИХ МЯГКИХ ФРАНЦУЗСКИХ БУЛОК"]),
    ]
}

/// The groups the settings hold, within the limits; the built-in ones while the settings hold none or something
/// unreadable. An entry without a name or a list of strings is left out.
pub fn groups(settings: &UserSettings) -> Vec<Group> {
    let Ok(Some(Value::Array(stored))) = settings.reserved::<Value>(Reserved::SampleStrings) else { return default_groups() };
    let mut left = MAX_STRINGS;
    stored
        .iter()
        .take(MAX_GROUPS)
        .filter_map(|g| {
            let name = g.get("name").and_then(Value::as_str)?;
            let list = g.get("strings").and_then(Value::as_array)?;
            let strings: Vec<String> =
                list.iter().filter_map(Value::as_str).filter(|s| s.len() <= MAX_STRING_BYTES).take(left).map(str::to_string).collect();
            left = left.saturating_sub(strings.len());
            Some(Group { name: name.chars().take(MAX_NAME_CHARS).collect(), strings })
        })
        .collect()
}

/// A sample string as text: the two characters `\n` become a line break.
pub fn as_text(sample: &str) -> String {
    sample.replace("\\n", "\n")
}
