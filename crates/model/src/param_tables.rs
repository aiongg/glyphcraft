//! The value tables of the custom parameters whose editor lists named values: the OS/2 code page and Unicode range
//! bits, the fsType embedding bits and the PANOSE digits. `font.customParameters.editor` and `.encode` read them.
//!
//! The code page, Unicode range and PANOSE value names are the names the OpenType OS/2 table and the PANOSE
//! classification give each value, kept as data like glyph names.

/// Windows code pages: (page, its `ulCodePageRange` bit, name). A stored value below 64 that is a page's bit reads as
/// that page.
pub const CODE_PAGES: &[(i64, i64, &str)] = &[
    (1252, 0, "Latin 1"),
    (1250, 1, "Latin 2: Eastern Europe"),
    (1251, 2, "Cyrillic"),
    (1253, 3, "Greek"),
    (1254, 4, "Turkish"),
    (1255, 5, "Hebrew"),
    (1256, 6, "Arabic"),
    (1257, 7, "Windows Baltic"),
    (1258, 8, "Vietnamese"),
    (874, 16, "Thai"),
    (932, 17, "JIS/Japan"),
    (936, 18, "Chinese Simplified"),
    (949, 19, "Korean Wansung"),
    (950, 20, "Chinese Traditional"),
    (1361, 21, "Korean Johab"),
    (869, 48, "IBM Greek"),
    (866, 49, "MS-DOS Russian"),
    (865, 50, "MS-DOS Nordic"),
    (864, 51, "Arabic"),
    (863, 52, "MS-DOS Canadian French"),
    (862, 53, "Hebrew"),
    (861, 54, "MS-DOS Icelandic"),
    (860, 55, "MS-DOS Portuguese"),
    (857, 56, "IBM Turkish"),
    (855, 57, "IBM Cyrillic"),
    (852, 58, "Latin 2"),
    (775, 59, "MS-DOS Baltic"),
    (737, 60, "Greek (437 G)"),
    (708, 61, "Arabic (ASMO 708)"),
    (850, 62, "WE/Latin 1"),
    (437, 63, "US"),
];

/// The Unicode range of each `ulUnicodeRange` bit, by bit number (its first block).
pub const UNICODE_RANGES: [&str; 123] = [
    "Basic Latin",
    "Latin-1 Supplement",
    "Latin Extended-A",
    "Latin Extended-B",
    "IPA Extensions",
    "Spacing Modifier Letters",
    "Combining Diacritical Marks",
    "Greek and Coptic",
    "Coptic",
    "Cyrillic",
    "Armenian",
    "Hebrew",
    "Vai",
    "Arabic",
    "NKo",
    "Devanagari",
    "Bengali",
    "Gurmukhi",
    "Gujarati",
    "Oriya",
    "Tamil",
    "Telugu",
    "Kannada",
    "Malayalam",
    "Thai",
    "Lao",
    "Georgian",
    "Balinese",
    "Hangul Jamo",
    "Latin Extended Additional",
    "Greek Extended",
    "General Punctuation",
    "Superscripts And Subscripts",
    "Currency Symbols",
    "Combining Diacritical Marks For Symbols",
    "Letterlike Symbols",
    "Number Forms",
    "Arrows",
    "Mathematical Operators",
    "Miscellaneous Technical",
    "Control Pictures",
    "Optical Character Recognition",
    "Enclosed Alphanumerics",
    "Box Drawing",
    "Block Elements",
    "Geometric Shapes",
    "Miscellaneous Symbols",
    "Dingbats",
    "CJK Symbols And Punctuation",
    "Hiragana",
    "Katakana",
    "Bopomofo",
    "Hangul Compatibility Jamo",
    "Phags-pa",
    "Enclosed CJK Letters And Months",
    "CJK Compatibility",
    "Hangul Syllables",
    "Non-Plane 0",
    "Phoenician",
    "CJK Radicals Supplement",
    "Private Use Area (plane 0)",
    "CJK Strokes",
    "Alphabetic Presentation Forms",
    "Arabic Presentation Forms-A",
    "Combining Half Marks",
    "Vertical Forms",
    "Small Form Variants",
    "Arabic Presentation Forms-B",
    "Halfwidth And Fullwidth Forms",
    "Specials",
    "Tibetan",
    "Syriac",
    "Thaana",
    "Sinhala",
    "Myanmar",
    "Ethiopic",
    "Cherokee",
    "Unified Canadian Aboriginal Syllabics",
    "Ogham",
    "Runic",
    "Khmer",
    "Mongolian",
    "Braille Patterns",
    "Yi Syllables",
    "Tagalog",
    "Old Italic",
    "Gothic",
    "Deseret",
    "Byzantine Musical Symbols",
    "Mathematical Alphanumeric Symbols",
    "Private Use (plane 15)",
    "Variation Selectors",
    "Tags",
    "Limbu",
    "Tai Le",
    "New Tai Lue",
    "Buginese",
    "Glagolitic",
    "Tifinagh",
    "Yijing Hexagram Symbols",
    "Syloti Nagri",
    "Linear B Syllabary",
    "Ancient Greek Numbers",
    "Ugaritic",
    "Old Persian",
    "Shavian",
    "Osmanya",
    "Cypriot Syllabary",
    "Kharoshthi",
    "Tai Xuan Jing Symbols",
    "Cuneiform",
    "Counting Rod Numerals",
    "Sundanese",
    "Lepcha",
    "Ol Chiki",
    "Saurashtra",
    "Kayah Li",
    "Rejang",
    "Cham",
    "Ancient Symbols",
    "Phaistos Disc",
    "Lycian",
    "Mahjong Tiles",
];

/// The fsType bits a font may set: (bit, label). Bits 1, 2 and 3 are the usage levels, of which one at most is set.
pub const FS_TYPE_BITS: [(i64, &str); 5] = [
    (1, "Restricted license embedding"),
    (2, "Preview and print embedding"),
    (3, "Editable embedding"),
    (8, "No subsetting"),
    (9, "Bitmap embedding only"),
];

/// The fsType usage levels, which exclude each other.
pub const FS_TYPE_LEVELS: [i64; 3] = [1, 2, 3];

/// Digits in a PANOSE value.
pub const PANOSE_DIGITS: usize = 10;

/// Values one PANOSE digit takes: 0 to 15.
pub const PANOSE_VALUES: i64 = 16;

/// The family kind whose digits [`PANOSE_LATIN_TEXT_NAMES`] names.
pub const PANOSE_LATIN_TEXT: i64 = 2;

/// The names of values 0 and 1 of every digit.
pub const PANOSE_ANY: [&str; 2] = ["Any", "No Fit"];

/// What each digit of family kind 2 (Latin Text) classifies.
pub const PANOSE_LATIN_TEXT_CATEGORIES: [&str; PANOSE_DIGITS] =
    ["Family Kind", "Serif Style", "Weight", "Proportion", "Contrast", "Stroke Variation", "Arm Style", "Letterform", "Midline", "X-height"];

/// The value names of each digit of family kind 2 (Latin Text), from value 2 on.
pub const PANOSE_LATIN_TEXT_NAMES: [&[&str]; PANOSE_DIGITS] = [
    &["Latin Text", "Latin Hand Written", "Latin Decorative", "Latin Symbol"],
    &[
        "Cove",
        "Obtuse Cove",
        "Square Cove",
        "Obtuse Square Cove",
        "Square",
        "Thin",
        "Oval",
        "Exaggerated",
        "Triangle",
        "Normal Sans",
        "Obtuse Sans",
        "Perpendicular Sans",
        "Flared",
        "Rounded",
    ],
    &["Very Light", "Light", "Thin", "Book", "Medium", "Demi", "Bold", "Heavy", "Black", "Extra Black"],
    &["Old Style", "Modern", "Even Width", "Extended", "Condensed", "Very Extended", "Very Condensed", "Monospaced"],
    &["None", "Very Low", "Low", "Medium Low", "Medium", "Medium High", "High", "Very High"],
    &[
        "No Variation",
        "Gradual/Diagonal",
        "Gradual/Transitional",
        "Gradual/Vertical",
        "Gradual/Horizontal",
        "Rapid/Vertical",
        "Rapid/Horizontal",
        "Instant/Vertical",
        "Instant/Horizontal",
    ],
    &[
        "Straight Arms/Horizontal",
        "Straight Arms/Wedge",
        "Straight Arms/Vertical",
        "Straight Arms/Single Serif",
        "Straight Arms/Double Serif",
        "Non-Straight/Horizontal",
        "Non-Straight/Wedge",
        "Non-Straight/Vertical",
        "Non-Straight/Single Serif",
        "Non-Straight/Double Serif",
    ],
    &[
        "Normal/Contact",
        "Normal/Weighted",
        "Normal/Boxed",
        "Normal/Flattened",
        "Normal/Rounded",
        "Normal/Off Center",
        "Normal/Square",
        "Oblique/Contact",
        "Oblique/Weighted",
        "Oblique/Boxed",
        "Oblique/Flattened",
        "Oblique/Rounded",
        "Oblique/Off Center",
        "Oblique/Square",
    ],
    &[
        "Standard/Trimmed",
        "Standard/Pointed",
        "Standard/Serifed",
        "High/Trimmed",
        "High/Pointed",
        "High/Serifed",
        "Constant/Trimmed",
        "Constant/Pointed",
        "Constant/Serifed",
        "Low/Trimmed",
        "Low/Pointed",
        "Low/Serifed",
    ],
    &["Constant/Small", "Constant/Standard", "Constant/Large", "Ducking/Small", "Ducking/Standard", "Ducking/Large"],
];

/// The name of value `value` of PANOSE digit `at` under family kind `kind`: named for the family kind digit and for
/// family kind 2, a plain number otherwise.
pub fn panose_value_name(at: usize, kind: i64, value: i64) -> Option<&'static str> {
    if at != 0 && kind != PANOSE_LATIN_TEXT {
        return None;
    }
    match value {
        0 | 1 => usize::try_from(value).ok().and_then(|i| PANOSE_ANY.get(i)).copied(),
        _ => {
            let names = PANOSE_LATIN_TEXT_NAMES.get(at)?;
            usize::try_from(value.checked_sub(2)?).ok().and_then(|i| names.get(i)).copied()
        }
    }
}

/// The code page a stored `ulCodePageRange` value stands for: a page's bit reads as the page.
pub fn code_page_of(value: i64) -> i64 {
    CODE_PAGES.iter().find(|(_, bit, _)| *bit == value).map_or(value, |(page, _, _)| *page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_read_as_pages_and_panose_names_follow_the_family_kind() {
        assert_eq!(code_page_of(0), 1252);
        assert_eq!(code_page_of(1252), 1252);
        assert_eq!(panose_value_name(0, 0, 2), Some("Latin Text"));
        assert_eq!(panose_value_name(2, 2, 8), Some("Bold"));
        assert_eq!(panose_value_name(2, 3, 8), None);
        assert_eq!(panose_value_name(2, 2, 1), Some("No Fit"));
        assert_eq!(UNICODE_RANGES.len(), 123);
    }
}
