//! The `raw` text view of `OS/2`: what AFDKO `spot -t OS/2` prints at its default level 4, with
//! the class, Panose, range and style descriptions. Ported from AFDKO `c/spot/OS_2.c`
//! (Apache-2.0, Copyright 2014 Adobe Systems Incorporated). The name tables below are generated
//! from the arrays of that file.

use super::Out;
use super::spot_fields::{Cur, c_str, ch};
use crate::Result;

/// Panose variation names for family kinds 0-2 (shared), 3, 4 and 5: the heading, then one name per value.
pub(super) const PANOSE: [[&[&str]; 10]; 4] = [
    [
        &["Family Kind", "No Fit", "Text & Display", "Script", "Decorative", "Pictorial"],
        &[
            "Serif Style",
            "No Fit",
            "Cove",
            "Obtuse Cove",
            "Square Cove",
            "Obtuse Square Cove",
            "Square",
            "Thin",
            "Bone",
            "Exaggerated",
            "Triangle",
            "Normal Sans",
            "Obtuse Sans",
            "Perp Sans",
            "Flared",
            "Rounded",
        ],
        &["Weight", "No Fit", "Very Light", "Light", "Thin", "Book", "Medium", "Demi", "Bold", "Heavy", "Black", "Nord"],
        &["Proportion", "No Fit", "Old Style", "Modern", "Even Width", "Expanded", "Condensed", "Very Expanded", "Very Condensed", "Monospaced"],
        &["Contrast", "No Fit", "None", "Very Low", "Low", "Medium Low", "Medium", "Medium High", "High", "Very High"],
        &[
            "Stroke Variation",
            "No Fit",
            "Gradual/Diagonal",
            "Gradual/Transitional",
            "Gradual/Vertical",
            "Gradual/Horizontal",
            "Rapid/Vertical",
            "Rapid/Horizontal",
            "Instant/Vertical",
        ],
        &[
            "Arm Style",
            "No Fit",
            "Straight Arms/Horizontal",
            "Straight Arms/Wedge",
            "Straight Arms/Vertical",
            "Straight Arms/Single Serif",
            "Straight Arms/Double Serif",
            "Non-Straight Arms/Horizontal",
            "Non-Straight Arms/Wedge",
            "Non-Straight Arms/Vertical",
            "Non-Straight Arms/Single Serif",
            "Non-Straight Arms/Double Serif",
        ],
        &[
            "Letterform",
            "No Fit",
            "Normal/Contact",
            "Normal/Weighted",
            "Normal/Boxed",
            "Normal/Flattened",
            "Normal/Rounded",
            "Normal/OffCenter",
            "Normal/Square",
            "Oblique/Contact",
            "Oblique/Weighted",
            "Oblique/Boxed",
            "Oblique/Flattened",
            "Oblique/Rounded",
            "Oblique/OffCenter",
            "Oblique/Square",
        ],
        &[
            "Midline",
            "No Fit",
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
        &["X-height", "No Fit", "Constant/Small", "Constant/Standard", "Constant/Large", "Ducking/Small", "Ducking/Standard", "Ducking/Large"],
    ],
    [
        &["Family Kind", "No Fit", "Text & Display", "Script", "Decorative", "Pictorial"],
        &[
            "Tool Kind",
            "No Fit",
            "Flat Nib",
            "Pressure Point",
            "Engraved",
            "Ball (Round Cap)",
            "Brush",
            "Rough",
            "Felt Pen/Brush Tip",
            "Wild Brush - Drips a lot",
        ],
        &["Weight", "No Fit", "Very Light", "Light", "Thin", "Book", "Medium", "Demi", "Bold", "Heavy", "Black", "Nord"],
        &["Spacing", "No Fit", "Proportional Spaced", "Monospaced"],
        &["Aspect Ratio", "No Fit", "Very Condensed", "Condensed", "Normal", "Expanded", "Very Expanded"],
        &["Contrast", "No Fit", "None", "Very Low", "Low", "Medium Low", "Medium", "Medium High", "High", "Very High"],
        &[
            "Topology",
            "No Fit",
            "Roman Disconnected",
            "Roman Trailing",
            "Roman Connected",
            "Cursive Disconnected",
            "Cursive Trailing",
            "Cursive Connected",
            "Blackletter Disconnected",
            "Blackletter Trailing",
            "Blackletter Connected",
        ],
        &[
            "Form",
            "No Fit",
            "Upright / No Wrapping",
            "Upright / Some Wrapping",
            "Upright / More Wrapping",
            "Upright / Extreme Wrapping",
            "Oblique / No Wrapping",
            "Oblique / Some Wrapping",
            "Oblique / More Wrapping",
            "Oblique / Extreme Wrapping",
            "Exaggerated / No Wrapping",
            "Exaggerated / Some Wrapping",
            "Exaggerated / More Wrapping",
            "Exaggerated / Extreme Wrapping",
        ],
        &[
            "Finial",
            "No Fit",
            "None / No loops",
            "None / Closed loops",
            "None / Open loops",
            "Sharp / No loops",
            "Sharp / Closed loops",
            "Sharp / Open loops",
            "Tapered / No loops",
            "Tapered / Closed loops",
            "Tapered / Open loops",
            "Round / No loops",
            "Round / Closed loops",
            "Round / Open loops",
        ],
        &["X-ascent", "No Fit", "Very low", "Low", "Medium", "High", "Very High"],
    ],
    [
        &["Family Kind", "No Fit", "Text & Display", "Script", "Decorative", "Pictorial"],
        &[
            "Class",
            "Derivative",
            "Non-standard Topology",
            "Non-standard Elements",
            "Non-standard Aspect",
            "Initials",
            "Cartoon",
            "Picture Stems",
            "Ornamented",
            "Text and Background",
            "Collage ",
            "Montage",
        ],
        &["Weight", "No Fit", "Very Light", "Light", "Thin", "Book", "Medium", "Demi", "Bold", "Heavy", "Black", "Nord"],
        &["Aspect", "No Fit", "Super Condensed", "Very Condensed", "Condensed", "Normal", "Extended", "Very Extended", "Super Extended"],
        &[
            "Contrast",
            "No Fit",
            "None",
            "Very Low",
            "Low",
            "Medium Low",
            "Medium",
            "Medium High",
            "High",
            "Very High",
            "Horizontal Low",
            "Horizontal Medium",
            "Horizontal High",
            "Broken",
        ],
        &[
            "Serif Variant",
            "No Fit",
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
            "Script",
        ],
        &[
            "Treatment",
            "No Fit",
            "None - Standard Solid Fill",
            "White / No Fill",
            "Patterned Fill",
            "Complex Fill",
            "Shaped Fill",
            "Drawn / Distressed",
        ],
        &["Lining", "No Fit", "None", "Inline", "Outline", "Engraved (Multiple Lines) ", "Shadow", "Relief", "Backdrop"],
        &[
            "Topology",
            "No Fit",
            "Standard",
            "Square",
            "Multiple Segment",
            "Deco (E,M,S) Waco midlines",
            "Uneven Weighting",
            "Diverse Arms",
            "Diverse Forms",
            "Lombardic Forms",
            "Upper Case in Lower Case",
            "Implied Topology",
            "Horseshoe E and A",
            "Cursive",
            "Blackletter",
            "Swash Variance",
        ],
        &["Range of characters", "No Fit", "Extended Collection", "Literals", "No Lower Case", "Small Caps"],
    ],
    [
        &["Family Kind", "No Fit", "Text & Display", "Script", "Decorative", "Pictorial"],
        &[
            "Kind",
            "No Fit",
            "Montages",
            "Pictures",
            "Shapes",
            "Scientific",
            "Music",
            "Expert",
            "Patterns",
            "Boarders",
            "Icons",
            "Logos",
            "Industry specific",
        ],
        &["Weight", "No Fit"],
        &["Spacing", "No Fit", "Proportional Spaced", "Monospaced"],
        &["Aspect Ratio", "No Fit"],
        &[
            "Aspect ratio of character 94",
            "No Fit",
            "No Width",
            "Exceptionally Wide",
            "Super Wide",
            "Very Wide",
            "Wide",
            "Normal",
            "Narrow",
            "Very Narrow",
        ],
        &[
            "Aspect ratio of character 119",
            "No Fit",
            "No Width",
            "Exceptionally Wide",
            "Super Wide",
            "Very Wide",
            "Wide",
            "Normal",
            "Narrow",
            "Very Narrow",
        ],
        &[
            "Aspect ratio of character 157",
            "No Fit",
            "No Width",
            "Exceptionally Wide",
            "Super Wide",
            "Very Wide",
            "Wide",
            "Normal",
            "Narrow",
            "Very Narrow",
        ],
        &[
            "Aspect ratio of character 163",
            "No Fit",
            "No Width",
            "Exceptionally Wide",
            "Super Wide",
            "Very Wide",
            "Wide",
            "Normal",
            "Narrow",
            "Very Narrow",
        ],
        &[
            "Aspect ratio of character 211",
            "No Fit",
            "No Width",
            "Exceptionally Wide",
            "Super Wide",
            "Very Wide",
            "Wide",
            "Normal",
            "Narrow",
            "Very Narrow",
        ],
    ],
];
pub(super) const UNICODE_RANGES: [&str; 128] = [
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
    "Superscripts and Subscripts",
    "Currency Symbols",
    "Combining Diacritical Marks for Symbols",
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
    "CJK Symbols and Punctuation",
    "Hiragana",
    "Katakana",
    "Bopomofo",
    "Hangul Compatibility Jamo",
    "Phags-pa",
    "Enclosed CJK Letters and Months",
    "CJK Compatibility",
    "Hangul Syllables",
    "Non-Plane 0",
    "Phoenician",
    "CJK Unified Ideographs",
    "Private Use Area (plane 0)",
    "CJK Strokes",
    "Alphabetic Presentation Forms",
    "Arabic Presentation Forms-A",
    "Combining Half Marks",
    "Vertical Forms",
    "Small Form Variants",
    "Arabic Presentation Forms-B",
    "Halfwidth and Fullwidth Forms",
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
    "Carian",
    "Domino Tiles",
    "Reserved 123",
    "Reserved 124",
    "Reserved 125",
    "Reserved 126",
    "Reserved 127",
];
pub(super) const CODE_PAGE_RANGES: [&str; 64] = [
    "Latin 1 (1252)",
    "Latin 2: Eastern Europe (1250)",
    "Cyrillic (1251)",
    "Greek (1253)",
    "Turkish (1254)",
    "Hebrew (1255)",
    "Arabic (1256)",
    "Windows Baltic (1257)",
    "Vietnamese",
    "Reserved 9",
    "Reserved 10",
    "Reserved 11",
    "Reserved 12",
    "Reserved 13",
    "Reserved 14",
    "Reserved 15",
    "Thai (874)",
    "JIS/Japan (932)",
    "Chinese: Simplified (936)",
    "Korean Wansung (949)",
    "Chinese: Traditional (950)",
    "Korean Johab (1361)",
    "Reserved 22",
    "Reserved 23",
    "Reserved 24",
    "Reserved 25",
    "Reserved 26",
    "Reserved 27",
    "Reserved 29",
    "Macintosh Character Set (US Roman)",
    "OEM Character Set",
    "Symbol Character Set",
    "Reserved OEM 32",
    "Reserved OEM 33",
    "Reserved OEM 34",
    "Reserved OEM 35",
    "Reserved OEM 36",
    "Reserved OEM 37",
    "Reserved OEM 38",
    "Reserved OEM 39",
    "Reserved OEM 40",
    "Reserved OEM 41",
    "Reserved OEM 42",
    "Reserved OEM 43",
    "Reserved OEM 44",
    "Reserved OEM 45",
    "Reserved OEM 46",
    "Reserved OEM 47",
    "IBM Greek (869)",
    "MS-DOS Russian (866)",
    "MS-DOS Nordic (865)",
    "Arabic (864)",
    "MS-DOS Canadian French (863)",
    "Hebrew (862)",
    "MS-DOS Icelandic (861)",
    "MS-DOS Portuguese (860)",
    "IBM Turkish (857)",
    "IBM Cyrillic; primarily Russian (855)",
    "Latin 2 (852)",
    "MS-DOS Baltic (775)",
    "Greek; former 437 G (737)",
    "Arabic; ASMO 708 (708)",
    "WE/Latin 1 (850)",
    "US (437)",
];
/// Family class names; the flag is true where spot prints no subclass.
pub(super) fn class_name(class: u16) -> (&'static str, bool) {
    match class {
        0 => ("No Classification", false),
        1 => ("Oldstyle Serifs", false),
        2 => ("Transitional Serifs", false),
        3 => ("Modern Serifs", false),
        4 => ("Clarendon Serifs", false),
        5 => ("Slab Serifs", false),
        6 => ("Reserved", true),
        7 => ("Freeform Serifs", false),
        8 => ("Sans Serif", false),
        9 => ("Ornamentals", false),
        10 => ("Scripts", false),
        11 => ("Reserved", true),
        12 => ("Symbolic", false),
        13 => ("Reserved", true),
        14 => ("Reserved", true),
        _ => ("Unknown", true),
    }
}
/// Family subclass names ("Reserved" where the class lists no such subclass).
pub(super) fn subclass_name(class: u16, sub: u16) -> &'static str {
    match (class, sub) {
        (1, 0) => "No Classification",
        (1, 1) => "IBM Rounded Legibility (e.g., IBM Sonoran Serif)",
        (1, 2) => "Garalde (e.g., ITC Garamond)",
        (1, 3) => "Venetian (e.g., Goudy)",
        (1, 4) => "Modified Venetian (e.g., Palatino)",
        (1, 5) => "Dutch Modern (e.g., Times New Roman)",
        (1, 6) => "Dutch Traditional (e.g., IBM Press Roman)",
        (1, 7) => "Contemporary (e.g., University)",
        (1, 8) => "Calligraphic",
        (1, 15) => "Miscellaneous",
        (2, 0) => "No Classification",
        (2, 1) => "Direct Line (e.g., MT Baskerville)",
        (2, 2) => "Script (e.g., IBM Nasseem)",
        (2, 15) => "Miscellaneous",
        (3, 0) => "No Classification",
        (3, 1) => "Italian (e.g., MT Bodoni)",
        (3, 2) => "Script (e.g., IBM Narkissim)",
        (3, 15) => "Miscellaneous",
        (4, 0) => "No Classification",
        (4, 1) => "Clarendon (e.g., Clarendon)",
        (4, 2) => "Modern (e.g., MT Century Schoolbook)",
        (4, 3) => "Traditional (e.g., MT Century)",
        (4, 4) => "Newspaper (e.g., Excelsior)",
        (4, 5) => "Stub Serif (e.g., Cheltenham)",
        (4, 6) => "Monotone (e.g., ITC Korinna)",
        (4, 7) => "Typewrite (e.g., Prestige Elite)",
        (4, 15) => "Miscellaneous",
        (5, 0) => "No Classification",
        (5, 1) => "Monotone (e.g., ITC Lubalin)",
        (5, 2) => "Humanist (e.g., Candida)",
        (5, 3) => "Geometric (e.g., MT Rockwell)",
        (5, 4) => "Swiss (e.g., Serifa)",
        (5, 5) => "Typewriter (e.g., Courier)",
        (5, 15) => "Miscellaneous",
        (7, 0) => "No Classification",
        (7, 1) => "Modern (e.g., ITC Souvenir)",
        (7, 15) => "Miscellaneous",
        (8, 0) => "No Classification",
        (8, 1) => "IBM Neo-grotesque Gothic (e.g., IBM Sonoran Sans)",
        (8, 2) => "Humanist (e.g., Optima)",
        (8, 3) => "Low-x Round Geometric (e.g., Futura)",
        (8, 4) => "High-x Round Geometric (e.g., ITC Avant Garde Gothic)",
        (8, 5) => "Neo-grotesque Gothic (e.g., Helvetica)",
        (8, 6) => "Modified Neo-grotesque Gothic (e.g., Univers)",
        (8, 9) => "Typewriter Gothic (e.g., IBM Letter Gothic)",
        (8, 10) => "Matrix (e.g., IBM Matrix Gothic)",
        (8, 15) => "Miscellaneous",
        (9, 0) => "No Classification",
        (9, 1) => "Engraver (e.g., Copperplate)",
        (9, 2) => "Black letter (e.g., Old English)",
        (9, 3) => "Decorative (e.g., Saphire)",
        (9, 4) => "Three Dimensional (e.g., Thorne Shaded)",
        (9, 15) => "Miscellaneous",
        (10, 0) => "No Classification",
        (10, 1) => "Uncial (e.g., Libra)",
        (10, 2) => "Brush Joined (e.g., Mistral)",
        (10, 3) => "Formal Joined (e.g., Coronet)",
        (10, 4) => "Monotone Joined (e.g., Kaufmann)",
        (10, 5) => "Calligraphic (e.g., Thompson Quillscript)",
        (10, 6) => "Brush Unjoined (e.g., Saltino)",
        (10, 7) => "Formal Unjoined (e.g., Virtuosa)",
        (10, 8) => "Monotone Unjoined (e.g., Gilles Gothic)",
        (10, 15) => "Miscellaneous",
        (12, 0) => "No Classification",
        (12, 3) => "Mixed Serif (e.g., IBM Symbol)",
        (12, 6) => "Oldstyle Serif (e.g., IBM Sonoran Pi Serif)",
        (12, 7) => "Neo-grotesque Sans Serif (e.g., IBM Sonoran Pi Sans)",
        (12, 15) => "Miscellaneous",
        _ => "Reserved",
    }
}

const INDENT: &str = "                               ";

fn weight_class(v: u16) -> &'static str {
    match v {
        100 => "Thin",
        200 => "Extra-Light/Ultra-Light",
        300 => "Light",
        400 => "Normal/Regular",
        500 => "Medium",
        600 => "Semi-Bold/Demi-Bold",
        700 => "Bold",
        800 => "Extra-Bold/Ultra-Bold",
        900 => "Black/Heavy",
        _ => "Non-Standard value",
    }
}

fn width_class(v: u16) -> &'static str {
    match v {
        1 => "Ultra-Condensed (50% of normal)",
        2 => "Extra-Condensed (62.5% of normal)",
        3 => "Condensed (75% of normal)",
        4 => "Semi-Condensed (87.5% of normal)",
        5 => "Medium/Normal (100% of normal)",
        6 => "Semi-Expanded (112.5% of normal)",
        7 => "Expanded (125% of normal)",
        8 => "Extra-Expanded (150% of normal)",
        9 => "Ultra-Expanded (200% of normal)",
        _ => "Non-Standard value",
    }
}

fn family_class(v: u16) -> String {
    let class = v >> 8;
    let sub = v & 0xff;
    let (name, reserved) = class_name(class);
    let mut s = format!("familyClass       ={v:04x}       (class   ={name}");
    if !reserved {
        let sub_name = if class == 0 { "No Classification" } else { subclass_name(class, sub) };
        s.push_str(&format!("\n{INDENT}subclass={sub_name}"));
    }
    s.push_str(")\n");
    s
}

/// spot's Panose digit: `0` to `9`, then `a` upward; large values wrap as a C `char` does.
fn panose_digit(v: u8) -> char {
    ch(if v < 10 { b'0'.wrapping_add(v) } else { (u32::from(v) + u32::from(b'a') - 10) as u8 })
}

fn panose(p: &[u8; 10]) -> String {
    let digits: String = p.iter().map(|&v| panose_digit(v)).collect();
    let family = match digits.chars().next() {
        Some('0'..='2') => 0,
        Some('3') => 1,
        Some('4') => 2,
        Some('5') => 3,
        other => {
            return format!("OTFProof [WARNING]: unknown Family Kind in Panose[0]:{}.\n", other.unwrap_or('\0'));
        }
    };
    let mut s = format!("panose            ={digits} (");
    for (i, &value) in p.iter().enumerate() {
        let names = PANOSE.get(family).and_then(|f| f.get(i)).copied().unwrap_or_default();
        let heading = names.first().copied().unwrap_or("");
        if i != 0 {
            s.push_str(INDENT);
        }
        s.push_str(&format!("{heading:<16} ({value:x})="));
        let v = usize::from(value);
        if v == 0 {
            s.push_str("Any");
        } else if v > names.len().saturating_sub(1) {
            s.push_str("Unknown");
        } else {
            s.push_str(names.get(v).copied().unwrap_or(""));
        }
        s.push_str(if i == 9 { ")\n" } else { "\n" });
    }
    s
}

/// The set bits of a range field with their descriptions, one per line after the first.
fn range_desc(name: &str, value: u32, names: &[&str]) -> String {
    let mut s = format!("{name:<18}={value:08x}");
    let mut set = false;
    for (j, desc) in names.iter().enumerate().take(32) {
        if value & (1u32 << j) != 0 {
            if set {
                s.push_str(&format!("\n{INDENT}{desc}"));
            } else {
                s.push_str(&format!("   ({desc}"));
                set = true;
            }
        }
    }
    s.push_str(if set { ")\n" } else { "\n" });
    s
}

fn selection(v: u16) -> String {
    const STYLES: [&str; 7] = ["ITALIC", "UNDERSCORE", "NEGATIVE", "OUTLINED", "STRIKEOUT", "BOLD", "REGULAR"];
    let mut s = format!("selection         ={v:04x}");
    let mut set = false;
    for (j, style) in STYLES.iter().enumerate() {
        if v & (1 << j) != 0 {
            if set {
                s.push_str(&format!("\n{INDENT}{style}"));
            } else {
                s.push_str(&format!("       ({style}"));
                set = true;
            }
        }
    }
    s.push_str(if set { ")\n" } else { "\n" });
    s
}

/// The listing of an `OS/2` table.
pub(super) fn os2(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, 0, "OS/2");
    let version = r.u16()?;
    out.line(&super::spot::header("OS/2", offset))?;
    out.line(&format!("version           ={version}"))?;
    out.line(&format!("averageWidth      ={}", r.i16()?))?;
    let weight = r.u16()?;
    out.push(&format!("weightClass       ={weight}       ({})\n", weight_class(weight)))?;
    let width = r.u16()?;
    out.push(&format!("widthClass        ={width}         ({})\n", width_class(width)))?;
    out.line(&format!("type              ={:04x}", r.u16()?))?;
    let names = [
        "subscriptXSize    =",
        "subscriptYSize    =",
        "subscriptXOffset  =",
        "subscriptYOffset  =",
        "superscriptXSize  =",
        "superscriptYSize  =",
        "superscriptXOffset=",
        "superscriptYOffset=",
        "strikeoutSize     =",
        "strikeoutPosition =",
    ];
    for name in names {
        out.line(&format!("{name}{}", r.i16()?))?;
    }
    let family = r.u16()?;
    let pan = r.bytes::<10>()?;
    let ranges = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
    let vendor = r.bytes::<4>()?;
    let style = r.u16()?;
    let (first, last) = (r.u16()?, r.u16()?);
    let (asc, desc, gap) = (r.i16()?, r.i16()?, r.i16()?);
    let (win_asc, win_desc) = (r.u16()?, r.u16()?);
    out.push(&family_class(family))?;
    out.push(&panose(&pan))?;
    for (k, v) in ranges.iter().enumerate() {
        let from = UNICODE_RANGES.get(32 * k..32 * k + 32).unwrap_or_default();
        out.push(&range_desc(&format!("unicodeRange{}", k + 1), *v, from))?;
    }
    out.line(&format!("vendor            ={}", c_str(&vendor)))?;
    out.push(&selection(style))?;
    out.line(&format!("firstChar         =U+{first:04X}"))?;
    out.line(&format!("lastChar          =U+{last:04X}"))?;
    out.line(&format!("TypoAscender ={asc}"))?;
    out.line(&format!("TypoDescender={desc}"))?;
    out.line(&format!("TypoLineGap  ={gap}"))?;
    out.line(&format!("windowsAscent     ={win_asc}"))?;
    out.line(&format!("windowsDescent    ={win_desc}"))?;
    if version > 0 {
        for k in 0..2 {
            let v = r.u32()?;
            let from = CODE_PAGE_RANGES.get(32 * k..32 * k + 32).unwrap_or_default();
            out.push(&range_desc(&format!("codePageRange{}", k + 1), v, from))?;
        }
    }
    if version > 1 {
        out.line(&format!("xHeight           ={}", r.i16()?))?;
        out.line(&format!("capHeight         ={}", r.i16()?))?;
        out.line(&format!("defaultChar       =U+{:04X}", r.u16()?))?;
        out.line(&format!("breakChar         =U+{:04X}", r.u16()?))?;
        out.line(&format!("maxContext        ={}", r.u16()?))?;
    }
    if version > 4 {
        for name in ["usLowerOpticalPointSize", "usUpperOpticalPointSize"] {
            let v = r.u16()?;
            out.line(&format!("{name:<27}= {v} (TWIPS), {:.2} (pts)", f64::from(v) / 20.0))?;
        }
    }
    Ok(())
}
