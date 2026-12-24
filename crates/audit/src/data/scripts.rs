//! The OpenType script tags the text of a character is read by, from the Unicode Script_Extensions
//! data of icu_properties and the tags of fontTools' `unicodedata/OTTags.py` (MIT), in the order
//! HarfBuzz looks for them.

use icu_properties::props::Script;
use icu_properties::script::ScriptWithExtensions;
use icu_properties::{PropertyNamesLong, PropertyNamesShort};

/// The scripts whose tag is not their ISO 15924 code in lower case.
const OTHER_TAGS: [(&str, [u8; 4]); 5] = [("Hira", *b"kana"), ("Laoo", *b"lao "), ("Nkoo", *b"nko "), ("Vaii", *b"vai "), ("Yiii", *b"yi  ")];

/// The scripts with a newer shaping model, and its tag.
const NEWER_TAGS: [(&str, [u8; 4]); 10] = [
    ("Beng", *b"bng2"),
    ("Deva", *b"dev2"),
    ("Gujr", *b"gjr2"),
    ("Guru", *b"gur2"),
    ("Knda", *b"knd2"),
    ("Mlym", *b"mlm2"),
    ("Mymr", *b"mym2"),
    ("Orya", *b"ory2"),
    ("Taml", *b"tml2"),
    ("Telu", *b"tel2"),
];

/// The script `cp` belongs to alone; `None` for a character that several scripts or all share.
fn script(cp: u32) -> Option<Script> {
    let set = ScriptWithExtensions::new().get_script_extensions_val(char::from_u32(cp)?);
    let mut scripts = set.iter();
    match (scripts.next(), scripts.next()) {
        (Some(only), None) if !matches!(only, Script::Common | Script::Inherited | Script::Unknown) => Some(only),
        _ => None,
    }
}

/// The tags of the script `cp` belongs to alone: a font's first of them is the one read. Empty for a
/// character that several scripts or all share.
pub fn script_tags(cp: u32) -> Vec<[u8; 4]> {
    let Some(code) = script(cp).and_then(|s| PropertyNamesShort::<Script>::new().get(s)) else { return Vec::new() };
    let mut out = Vec::new();
    if let Some((_, newer)) = NEWER_TAGS.iter().find(|(known, _)| *known == code) {
        // The Indic scripts have a third model (`dev3`); Myanmar has none.
        if code != "Mymr" {
            let [a, b, c, _] = *newer;
            out.push([a, b, c, b'3']);
        }
        out.push(*newer);
    }
    match OTHER_TAGS.iter().find(|(known, _)| *known == code) {
        Some((_, tag)) => out.push(*tag),
        None => out.extend(<[u8; 4]>::try_from(code.to_ascii_lowercase().as_bytes())),
    }
    out
}

/// The name of the script `cp` belongs to alone (`Latin`, `Old Uyghur`).
pub fn script_name(cp: u32) -> Option<String> {
    script(cp).and_then(|s| PropertyNamesLong::<Script>::new().get(s)).map(|name| name.replace('_', " "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_of_one_script_has_the_tags_a_shaper_looks_for() {
        let tags = |cp| script_tags(cp).iter().map(|t| String::from_utf8_lossy(t).into_owned()).collect::<Vec<_>>();
        assert_eq!(tags(0x41), ["latn"]);
        assert_eq!(tags(0x05D0), ["hebr"]);
        assert_eq!(tags(0x0915), ["dev3", "dev2", "deva"]);
        assert_eq!(tags(0x1000), ["mym2", "mymr"]);
        assert_eq!(tags(0x07CA), ["nko "]);
        assert_eq!(tags(0x3042), tags(0x30A2), "both kana have one tag");
        // The digit, the acute accent and the danda belong to several scripts.
        assert!([0x31, 0x0301, 0x0964].into_iter().all(|cp| script_tags(cp).is_empty()));
        assert_eq!((script_name(0x41).as_deref(), script_name(0x10F70).as_deref()), (Some("Latin"), Some("Old Uyghur")));
    }
}
