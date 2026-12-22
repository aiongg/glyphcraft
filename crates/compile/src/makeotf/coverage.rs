//! The `OS/2` Unicode range and code page bits of a project compile (rows
//! `compile.makeotfMetrics`, `compile.os2UnicodeRanges`, `compile.os2CodePageRanges`).
//!
//! Ported from AFDKO 5.0.1 (Apache-2.0, see `NOTICE`): `c/addfeatures/hotconv/map.cpp`
//! (`setOS_2Fields`, `setCodePages`) with its tables `uniblock.h`, `codepage.h` and
//! `schinese.h`. That compiler reads no range bits from a source; unless the feature code's
//! `table OS/2` block gives them, it works them out from the code points the font maps:
//!
//! - A Unicode range bit is set when the font has more than a third of the characters of one of
//!   the bit's blocks, or any character of a block that is not counted (CJK, Hangul and the
//!   Private Use blocks); bit 57 when it maps a character beyond the Basic Multilingual Plane.
//! - A code page bit is set by one of the page's one or two [`MARKERS`]; Latin 1 also by the
//!   markers of the Macintosh and OEM character sets, and when the font has no marker at all.
//!   The markers of encodings without a bit count there, so a font whose only marker is
//!   `dcroat` has no code page bit.
//! - The CJK pages follow the blocks the font supports by the first rule.
//!
//! The source also has a rule for the symbol character set bit (31). It never applies: the
//! character set is decided after the bits are set, and a font named `Symbol` gets no bit 31
//! from makeotf 5.0.1.

use std::collections::BTreeSet;

/// A Unicode block as the reference counts it.
struct Block {
    first: u32,
    last: u32,
    /// Characters the reference counts in the block; 1 for a block any character of which is
    /// enough.
    defined: usize,
    /// Its `ulUnicodeRange` bit.
    bit: u32,
}

const fn block(first: u32, last: u32, defined: usize, bit: u32) -> Block {
    Block { first, last, defined, bit }
}

impl Block {
    /// Whether the font has enough of the block's characters.
    fn is_supported(&self, code_points: &BTreeSet<u32>) -> bool {
        code_points.range(self.first..=self.last).count() > self.defined / 3
    }
}

/// The blocks, in code point order.
#[rustfmt::skip]
static BLOCKS: [Block; 168] = [
    block(0x0000, 0x007F, 128, 0), // Basic Latin
    block(0x0080, 0x00FF, 128, 1), // Latin-1 Supplement
    block(0x0100, 0x017F, 128, 2), // Latin Extended-A
    block(0x0180, 0x024F, 208, 3), // Latin Extended-B
    block(0x0250, 0x02AF, 96, 4), // IPA Extensions
    block(0x02B0, 0x02FF, 80, 5), // Spacing Modifier Letters
    block(0x0300, 0x036F, 112, 6), // Combining Diacritical Marks
    block(0x0370, 0x03FF, 135, 7), // Greek and Coptic
    block(0x0400, 0x04FF, 256, 9), // Cyrillic
    block(0x0500, 0x052F, 48, 9), // Cyrillic Supplement
    block(0x0530, 0x058F, 91, 10), // Armenian
    block(0x0590, 0x05FF, 88, 11), // Hebrew
    block(0x0600, 0x06FF, 255, 13), // Arabic
    block(0x0700, 0x074F, 77, 71), // Syriac
    block(0x0750, 0x077F, 48, 13), // Arabic Supplement
    block(0x0780, 0x07BF, 50, 72), // Thaana
    block(0x07C0, 0x07FF, 62, 14), // NKo
    block(0x0900, 0x097F, 128, 15), // Devanagari
    block(0x0980, 0x09FF, 96, 16), // Bengali
    block(0x0A00, 0x0A7F, 80, 17), // Gurmukhi
    block(0x0A80, 0x0AFF, 91, 18), // Gujarati
    block(0x0B00, 0x0B7F, 90, 19), // Oriya
    block(0x0B80, 0x0BFF, 72, 20), // Tamil
    block(0x0C00, 0x0C7F, 98, 21), // Telugu
    block(0x0C80, 0x0CFF, 89, 22), // Kannada
    block(0x0D00, 0x0D7F, 117, 23), // Malayalam
    block(0x0D80, 0x0DFF, 90, 73), // Sinhala
    block(0x0E00, 0x0E7F, 87, 24), // Thai
    block(0x0E80, 0x0EFF, 82, 25), // Lao
    block(0x0F00, 0x0FFF, 211, 70), // Tibetan
    block(0x1000, 0x109F, 160, 74), // Myanmar
    block(0x10A0, 0x10FF, 88, 26), // Georgian
    block(0x1100, 0x11FF, 1, 28), // Hangul Jamo
    block(0x1200, 0x137F, 358, 75), // Ethiopic
    block(0x1380, 0x139F, 26, 75), // Ethiopic Supplement
    block(0x13A0, 0x13FF, 92, 76), // Cherokee
    block(0x1400, 0x167F, 640, 77), // Unified Canadian Aboriginal Syllabics
    block(0x1680, 0x169F, 29, 78), // Ogham
    block(0x16A0, 0x16FF, 89, 79), // Runic
    block(0x1700, 0x171F, 20, 84), // Tagalog
    block(0x1720, 0x173F, 23, 84), // Hanunoo
    block(0x1740, 0x175F, 20, 84), // Buhid
    block(0x1760, 0x177F, 18, 84), // Tagbanwa
    block(0x1780, 0x17FF, 114, 80), // Khmer
    block(0x1800, 0x18AF, 157, 81), // Mongolian
    block(0x1900, 0x194F, 68, 93), // Limbu
    block(0x1950, 0x197F, 35, 94), // Tai Le
    block(0x1980, 0x19DF, 83, 95), // New Tai Lue
    block(0x19E0, 0x19FF, 32, 80), // Khmer Symbols
    block(0x1A00, 0x1A1F, 30, 96), // Buginese
    block(0x1B00, 0x1B7F, 121, 27), // Balinese
    block(0x1B80, 0x1BBF, 64, 112), // Sundanese
    block(0x1C00, 0x1C4F, 74, 113), // Lepcha
    block(0x1C50, 0x1C7F, 48, 114), // Ol Chiki
    block(0x1D00, 0x1D7F, 128, 4), // Phonetic Extensions
    block(0x1D80, 0x1DBF, 64, 4), // Phonetic Extensions Supplement
    block(0x1DC0, 0x1DFF, 63, 6), // Combining Diacritical Marks Supplement
    block(0x1E00, 0x1EFF, 256, 29), // Latin Extended Additional
    block(0x1F00, 0x1FFF, 233, 30), // Greek Extended
    block(0x2000, 0x206F, 111, 31), // General Punctuation
    block(0x2070, 0x209F, 42, 32), // Superscripts and Subscripts
    block(0x20A0, 0x20CF, 32, 33), // Currency Symbols
    block(0x20D0, 0x20FF, 33, 34), // Combining Diacritical Marks for Symbols
    block(0x2100, 0x214F, 80, 35), // Letterlike Symbols
    block(0x2150, 0x218F, 60, 36), // Number Forms
    block(0x2190, 0x21FF, 112, 37), // Arrows
    block(0x2200, 0x22FF, 256, 38), // Mathematical Operators
    block(0x2300, 0x23FF, 256, 39), // Miscellaneous Technical
    block(0x2400, 0x243F, 39, 40), // Control Pictures
    block(0x2440, 0x245F, 11, 41), // Optical Character Recognition
    block(0x2460, 0x24FF, 160, 42), // Enclosed Alphanumerics
    block(0x2500, 0x257F, 128, 43), // Box Drawing
    block(0x2580, 0x259F, 32, 44), // Block Elements
    block(0x25A0, 0x25FF, 96, 45), // Geometric Shapes
    block(0x2600, 0x26FF, 256, 46), // Miscellaneous Symbols
    block(0x2700, 0x27BF, 192, 47), // Dingbats
    block(0x27C0, 0x27EF, 48, 38), // Miscellaneous Mathematical Symbols-A
    block(0x27F0, 0x27FF, 16, 37), // Supplemental Arrows-A
    block(0x2800, 0x28FF, 256, 82), // Braille Patterns
    block(0x2900, 0x297F, 128, 37), // Supplemental Arrows-B
    block(0x2980, 0x29FF, 128, 38), // Miscellaneous Mathematical Symbols-B
    block(0x2A00, 0x2AFF, 256, 38), // Supplemental Mathematical Operators
    block(0x2B00, 0x2BFF, 252, 37), // Miscellaneous Symbols and Arrows
    block(0x2C00, 0x2C5F, 94, 97), // Glagolitic
    block(0x2C60, 0x2C7F, 32, 29), // Latin Extended-C
    block(0x2C80, 0x2CFF, 123, 8), // Coptic
    block(0x2D00, 0x2D2F, 40, 26), // Georgian Supplement
    block(0x2D30, 0x2D7F, 59, 98), // Tifinagh
    block(0x2D80, 0x2DDF, 79, 75), // Ethiopic Extended
    block(0x2DE0, 0x2DFF, 32, 9), // Cyrillic Extended-A
    block(0x2E00, 0x2E7F, 80, 31), // Supplemental Punctuation
    block(0x2E80, 0x2EFF, 1, 59), // CJK Radicals Supplement
    block(0x2F00, 0x2FDF, 1, 59), // Kangxi Radicals
    block(0x2FF0, 0x2FFF, 1, 59), // Ideographic Description Characters
    block(0x3000, 0x303F, 1, 48), // CJK Symbols and Punctuation
    block(0x3040, 0x309F, 93, 49), // Hiragana
    block(0x30A0, 0x30FF, 96, 50), // Katakana
    block(0x3100, 0x312F, 43, 51), // Bopomofo
    block(0x3130, 0x318F, 1, 52), // Hangul Compatibility Jamo
    block(0x3190, 0x319F, 1, 59), // Kanbun
    block(0x31A0, 0x31BF, 27, 51), // Bopomofo Extended
    block(0x31C0, 0x31EF, 1, 61), // CJK Strokes
    block(0x31F0, 0x31FF, 16, 50), // Katakana Phonetic Extensions
    block(0x3200, 0x32FF, 1, 54), // Enclosed CJK Letters and Months
    block(0x3300, 0x33FF, 1, 55), // CJK Compatibility
    block(0x3400, 0x4DBF, 1, 59), // CJK Unified Ideographs Extension A
    block(0x4DC0, 0x4DFF, 64, 99), // Yijing Hexagram Symbols
    block(0x4E00, 0x9FFF, 1, 59), // CJK Unified Ideographs
    block(0xA000, 0xA48F, 1165, 83), // Yi Syllables
    block(0xA490, 0xA4CF, 55, 83), // Yi Radicals
    block(0xA500, 0xA63F, 300, 12), // Vai
    block(0xA640, 0xA69F, 96, 9), // Cyrillic Extended-B
    block(0xA700, 0xA71F, 32, 5), // Modifier Tone Letters
    block(0xA720, 0xA7FF, 174, 29), // Latin Extended-D
    block(0xA800, 0xA82F, 44, 100), // Syloti Nagri
    block(0xA840, 0xA87F, 56, 53), // Phags-pa
    block(0xA880, 0xA8DF, 82, 115), // Saurashtra
    block(0xA900, 0xA92F, 48, 116), // Kayah Li
    block(0xA930, 0xA95F, 37, 117), // Rejang
    block(0xAA00, 0xAA5F, 83, 118), // Cham
    block(0xAC00, 0xD7AF, 1, 56), // Hangul Syllables
    block(0xE000, 0xF8FF, 1, 60), // Private Use Area (plane 0)
    block(0xF900, 0xFAFF, 1, 61), // CJK Compatibility Ideographs
    block(0xFB00, 0xFB4F, 58, 62), // Alphabetic Presentation Forms
    block(0xFB50, 0xFDFF, 611, 63), // Arabic Presentation Forms-A
    block(0xFE00, 0xFE0F, 16, 91), // Variation Selectors
    block(0xFE10, 0xFE1F, 1, 65), // Vertical Forms
    block(0xFE20, 0xFE2F, 16, 64), // Combining Half Marks
    block(0xFE30, 0xFE4F, 1, 65), // CJK Compatibility Forms
    block(0xFE50, 0xFE6F, 26, 66), // Small Form Variants
    block(0xFE70, 0xFEFF, 141, 67), // Arabic Presentation Forms-B
    block(0xFF00, 0xFFEF, 225, 68), // Halfwidth and Fullwidth Forms
    block(0xFFF0, 0xFFFF, 5, 69), // Specials
    block(0x10000, 0x1007F, 88, 101), // Linear B Syllabary
    block(0x10080, 0x100FF, 123, 101), // Linear B Ideograms
    block(0x10100, 0x1013F, 57, 101), // Aegean Numbers
    block(0x10140, 0x1018F, 79, 102), // Ancient Greek Numbers
    block(0x10190, 0x101CF, 13, 119), // Ancient Symbols
    block(0x101D0, 0x101FF, 46, 120), // Phaistos Disc
    block(0x10280, 0x1029F, 29, 121), // Lycian
    block(0x102A0, 0x102DF, 49, 121), // Carian
    block(0x10300, 0x1032F, 39, 85), // Old Italic
    block(0x10330, 0x1034F, 27, 86), // Gothic
    block(0x10380, 0x1039F, 31, 103), // Ugaritic
    block(0x103A0, 0x103DF, 50, 104), // Old Persian
    block(0x10400, 0x1044F, 80, 87), // Deseret
    block(0x10450, 0x1047F, 48, 105), // Shavian
    block(0x10480, 0x104AF, 40, 106), // Osmanya
    block(0x10800, 0x1083F, 55, 107), // Cypriot Syllabary
    block(0x10900, 0x1091F, 29, 58), // Phoenician
    block(0x10920, 0x1093F, 27, 121), // Lydian
    block(0x10A00, 0x10A5F, 68, 108), // Kharoshthi
    block(0x12000, 0x123FF, 922, 110), // Cuneiform
    block(0x12400, 0x1247F, 116, 110), // Cuneiform Numbers and Punctuation
    block(0x1D000, 0x1D0FF, 246, 88), // Byzantine Musical Symbols
    block(0x1D100, 0x1D1FF, 231, 88), // Musical Symbols
    block(0x1D200, 0x1D24F, 70, 88), // Ancient Greek Musical Notation
    block(0x1D300, 0x1D35F, 87, 109), // Tai Xuan Jing Symbols
    block(0x1D360, 0x1D37F, 25, 111), // Counting Rod Numerals
    block(0x1D400, 0x1D7FF, 996, 89), // Mathematical Alphanumeric Symbols
    block(0x1F000, 0x1F02F, 44, 122), // Mahjong Tiles
    block(0x1F030, 0x1F09F, 100, 122), // Domino Tiles
    block(0x20000, 0x2A6DF, 1, 59), // CJK Unified Ideographs Extension B
    block(0x2F800, 0x2FA1F, 1, 61), // CJK Compatibility Ideographs Supplement
    block(0xE0000, 0xE007F, 97, 92), // Tags
    block(0xE0100, 0xE01EF, 240, 91), // Variation Selectors Supplement
    block(0xF0000, 0xFFFFD, 1, 90), // Private Use (plane 15)
    block(0x100000, 0x10FFFD, 1, 90), // Private Use (plane 16)
];

/// The bit of characters beyond the Basic Multilingual Plane.
const SUPPLEMENTARY_BIT: u32 = 57;
const FIRST_SUPPLEMENTARY: u32 = 0x1_0000;

/// First characters of the blocks that decide the CJK code pages.
const HIRAGANA: u32 = 0x3040;
const KATAKANA: u32 = 0x30A0;
const BOPOMOFO: u32 = 0x3100;
const CJK_IDEOGRAPHS: u32 = 0x4E00;
const HANGUL_SYLLABLES: u32 = 0xAC00;

/// `ulCodePageRange` bits.
const LATIN: u32 = 0;
const JAPANESE: u32 = 17;
const CHINESE_SIMPLIFIED: u32 = 18;
const KOREAN_WANSUNG: u32 = 19;
const CHINESE_TRADITIONAL: u32 = 20;
const KOREAN_JOHAB: u32 = 21;
const MACINTOSH: u32 = 29;
const OEM: u32 = 30;

/// Macintosh script ids of Chinese.
const MAC_TRADITIONAL: u16 = 2;
const MAC_SIMPLIFIED: u16 = 25;

/// The characters that stand for a code page or a Macintosh encoding, any one of them enough,
/// and the page's bit; `None` for a Macintosh encoding without one.
const MARKERS: [(Option<u32>, &[u32]); 19] = [
    (Some(LATIN), &[0x00EA]),
    (Some(1), &[0x0148, 0x010C]), // Latin 2
    (Some(2), &[0x0451, 0x042F]), // Cyrillic
    (Some(3), &[0x03CB]),         // Greek
    (Some(4), &[0x0130]),         // Turkish
    (Some(5), &[0x05D0]),         // Hebrew
    (Some(6), &[0x0622]),         // Arabic
    (Some(7), &[0x0173]),         // Baltic
    (Some(8), &[0x20AB, 0x01B0]), // Vietnamese
    (Some(16), &[0x0E01]),        // Thai
    (Some(MACINTOSH), &[0xFB02, 0x0131]),
    (Some(OEM), &[0x2592]),
    (None, &[0x0111]), // Croatian
    (None, &[0x00F0]), // Icelandic
    (None, &[0x0103]), // Romanian
    (None, &[0x06F4]), // Farsi
    (None, &[0x0915]), // Devanagari
    (None, &[0x0A95]), // Gujarati
    (None, &[0x0A15]), // Gurmukhi
];

/// The accented letters of Pinyin: a Chinese font with at least half of them is Simplified.
const PINYIN: [u32; 26] = [
    0x00E0, 0x00E1, 0x00E8, 0x00E9, 0x00EA, 0x00EC, 0x00ED, 0x00F2, 0x00F3, 0x00F9, 0x00FA, 0x00FC, 0x0101, 0x0113, 0x011B, 0x012B, 0x014D, 0x016B,
    0x01CE, 0x01D0, 0x01D2, 0x01D4, 0x01D6, 0x01D8, 0x01DA, 0x01DC,
];

/// The `ulUnicodeRange` bits the reference sets for a font that maps `code_points`.
pub(crate) fn unicode_ranges(code_points: &BTreeSet<u32>) -> BTreeSet<u32> {
    let mut bits: BTreeSet<u32> = BLOCKS.iter().filter(|b| b.is_supported(code_points)).map(|b| b.bit).collect();
    if code_points.range(FIRST_SUPPLEMENTARY..).next().is_some() {
        bits.insert(SUPPLEMENTARY_BIT);
    }
    bits
}

/// The `ulCodePageRange` bits the reference sets for a font that maps `code_points`.
/// `mac_script`: the script id of its Macintosh `cmap` subtable when it is known beforehand,
/// which tells Simplified from Traditional Chinese.
pub(crate) fn code_pages(code_points: &BTreeSet<u32>, mac_script: Option<u16>) -> BTreeSet<u32> {
    let mut bits = BTreeSet::new();
    let mut marked = false;
    for (bit, _) in MARKERS.iter().filter(|(_, markers)| markers.iter().any(|c| code_points.contains(c))) {
        marked = true;
        bits.extend(*bit);
    }
    if !marked || bits.contains(&OEM) || bits.contains(&MACINTOSH) {
        bits.insert(LATIN);
    }
    let supports = |first: u32| BLOCKS.iter().any(|b| b.first == first && b.is_supported(code_points));
    if supports(CJK_IDEOGRAPHS) && supports(BOPOMOFO) {
        bits.insert(match mac_script {
            Some(MAC_SIMPLIFIED) => CHINESE_SIMPLIFIED,
            Some(MAC_TRADITIONAL) => CHINESE_TRADITIONAL,
            _ if PINYIN.iter().filter(|c| code_points.contains(*c)).count() >= PINYIN.len() / 2 => CHINESE_SIMPLIFIED,
            _ => CHINESE_TRADITIONAL,
        });
    }
    if supports(HANGUL_SYLLABLES) {
        bits.extend([KOREAN_WANSUNG, KOREAN_JOHAB]);
    }
    if supports(HIRAGANA) || supports(KATAKANA) {
        bits.insert(JAPANESE);
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of the ranges and code pages of a font with these characters.
    fn words(code_points: impl IntoIterator<Item = u32>, script: Option<u16>) -> ([u32; 4], [u32; 2]) {
        let set: BTreeSet<u32> = code_points.into_iter().collect();
        (glyphcraft_model::ranges::words(&unicode_ranges(&set)), glyphcraft_model::ranges::words(&code_pages(&set, script)))
    }

    /// Bopomofo letters enough for the block's bit, one ideograph, and `n` letters of Pinyin.
    fn chinese(n: usize) -> impl Iterator<Item = u32> {
        (0x3105..0x3105 + 15).chain([0x20, 0x4E00]).chain(PINYIN.into_iter().take(n))
    }

    #[test]
    fn the_blocks_are_sorted_and_the_cjk_ones_are_there() {
        assert!(BLOCKS.windows(2).all(|w| w[0].first <= w[0].last && w[0].last < w[1].first));
        for (first, bit) in [(HIRAGANA, 49), (KATAKANA, 50), (BOPOMOFO, 51), (CJK_IDEOGRAPHS, 59), (HANGUL_SYLLABLES, 56)] {
            assert!(BLOCKS.iter().any(|b| b.first == first && b.bit == bit), "U+{first:04X}");
        }
    }

    /// Every value was read from a font makeotf 5.0.1 built from a UFO with these characters.
    #[test]
    fn the_bits_are_those_makeotf_writes() {
        let letters: Vec<u32> = (0x41..=0x5A).chain(0x61..=0x7A).collect();
        // 43 of Basic Latin's 128 characters are more than a third, 42 are not.
        assert_eq!(words(letters.iter().copied().take(43), None), ([1, 0, 0, 0], [1, 0]));
        assert_eq!(words(letters.iter().copied().take(42), None), ([0; 4], [1, 0]));
        let latin = letters.iter().copied().chain([0x20, 0xEA, 0x131, 0x10C, 0x20AB, 0xE01, 0x2592, 0xE000]);
        assert_eq!(words(latin, None), ([1, 0x1000_0000, 0, 0], [0x6001_0103, 0]));
        assert_eq!(words([], None), ([0; 4], [1, 0]));
        assert_eq!(words([0x111], None), ([0; 4], [0, 0]), "a marker of an encoding without a bit");
        assert_eq!(words([0x20, 0x41, 0x1F000, 0x1_0000], None), ([0, 0x0200_0000, 0, 0], [1, 0]));
        assert_eq!(words((0x3041..0x3061).chain([0x20]), None), ([0, 0x0002_0000, 0, 0], [0x0002_0001, 0]));
        assert_eq!(words([0x20, 0xAC00], None), ([0, 0x0100_0000, 0, 0], [0x0028_0001, 0]));
    }

    #[test]
    fn chinese_is_told_apart_by_the_script_and_then_by_pinyin() {
        let ranges = [0, 0x0808_0000, 0, 0];
        assert_eq!(words(chinese(0), None), (ranges, [0x0010_0001, 0]));
        assert_eq!(words(chinese(0), Some(MAC_TRADITIONAL)), (ranges, [0x0010_0001, 0]));
        assert_eq!(words(chinese(0), Some(MAC_SIMPLIFIED)), (ranges, [0x0004_0001, 0]));
        // 12 of the 26 letters are fewer than half, 13 are half. U+00EA is Latin 1's marker.
        assert_eq!(words(chinese(12), None), (ranges, [0x0010_0001, 0]));
        assert_eq!(words(chinese(13), None), (ranges, [0x0004_0001, 0]));
        assert_eq!(words(chinese(26), Some(MAC_TRADITIONAL)), (ranges, [0x0010_0001, 0]));
        // An ideograph without Bopomofo, and Bopomofo without an ideograph, name no page.
        assert_eq!(words([0x4E00], None), ([0, 0x0800_0000, 0, 0], [1, 0]));
        assert_eq!(words(0x3105..0x3105 + 15, None), ([0, 0x0008_0000, 0, 0], [1, 0]));
    }
}
