//! The ideographs by how they are read: Mandarin (`yong`), Cantonese (`wing`), Japanese (`ei`, `nagai`) and Korean (`영`),
//! as the Unihan database lists them (`data/han-readings.bin`, made by `cargo run -p glyphcraft-han-data -- han-readings`).
//!
//! The data has one entry per reading, in no order a reader may count on: its length in bytes (one byte), the reading in
//! small letters without tones, the number of characters, and the characters in rising order, each as the difference from the
//! one before. Numbers have seven bits to a byte, the lowest first; the high bit says that another byte follows.

const READINGS: &[u8] = include_bytes!("../data/han-readings.bin");

/// Longest reading looked up, in bytes.
const MAX_READING_BYTES: usize = 64;

/// The ideographs read as `typed` in one of the languages, those in common use first; none when it is no reading.
/// Tone marks don't count, `ü` may be typed as `v`, and kana stand for their Latin letters.
pub fn read_as(typed: &str) -> Vec<u32> {
    let wanted = folded(typed);
    if wanted.is_empty() || typed.len() > MAX_READING_BYTES {
        return Vec::new();
    }
    let mut codes = find(READINGS, wanted.as_bytes()).unwrap_or_default();
    crate::han::common_first(&mut codes);
    codes
}

/// The characters of the entry `wanted`. `None` when there is none, or the data ends too early.
fn find(data: &[u8], wanted: &[u8]) -> Option<Vec<u32>> {
    let mut at = 0;
    loop {
        let length = usize::from(*data.get(at)?);
        at += 1;
        let reading = data.get(at..at + length)?;
        at += length;
        let count = number(data, &mut at)?;
        let mut code = 0u32;
        let mut codes = Vec::new();
        for _ in 0..count {
            code = code.checked_add(number(data, &mut at)?)?;
            if reading == wanted {
                codes.push(code);
            }
        }
        if reading == wanted {
            return Some(codes);
        }
    }
}

fn number(data: &[u8], at: &mut usize) -> Option<u32> {
    let mut out = 0u32;
    for shift in [0, 7, 14, 21] {
        let byte = *data.get(*at)?;
        *at += 1;
        out |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(out);
        }
    }
    None
}

/// A reading as the data has it: small letters, no tones, `v` for `ü`, Latin letters for kana.
pub fn folded(reading: &str) -> String {
    let mut out = String::with_capacity(reading.len());
    let mut double = false;
    for c in reading.chars().flat_map(char::to_lowercase) {
        // Katakana stand 0x60 above Hiragana.
        let c = if ('ァ'..='ヶ').contains(&c) { char::from_u32(u32::from(c) - 0x60).unwrap_or(c) } else { c };
        match c {
            'っ' => {
                double = true;
                continue;
            }
            // A long vowel.
            'ー' => {
                out.extend(out.chars().next_back());
                continue;
            }
            // `ki` and a small `ya` are `kya`, `shi` and a small `ya` are `sha`.
            'ゃ' | 'ゅ' | 'ょ' => {
                if out.ends_with('i') {
                    out.pop();
                }
                if !(out.ends_with("sh") || out.ends_with("ch") || out.ends_with('j')) {
                    out.push('y');
                }
                out.push(match c {
                    'ゃ' => 'a',
                    'ゅ' => 'u',
                    _ => 'o',
                });
                continue;
            }
            _ => {}
        }
        let sound = KANA.iter().find(|(kana, _)| *kana == c).map(|(_, latin)| *latin);
        if std::mem::take(&mut double) {
            out.extend(sound.and_then(|latin| latin.chars().next()));
        }
        match sound {
            Some(latin) => out.push_str(latin),
            None => out.extend(plain(c)),
        }
    }
    out
}

/// A letter without its tone mark; nothing for a tone mark that stands by itself.
fn plain(c: char) -> Option<char> {
    Some(match c {
        'ā' | 'á' | 'ǎ' | 'à' => 'a',
        'ē' | 'é' | 'ě' | 'è' | 'ê' | 'ế' | 'ề' => 'e',
        'ī' | 'í' | 'ǐ' | 'ì' => 'i',
        'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
        'ū' | 'ú' | 'ǔ' | 'ù' => 'u',
        'ü' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => 'v',
        'ḿ' => 'm',
        'ń' | 'ň' | 'ǹ' => 'n',
        '\u{300}'..='\u{36F}' => return None,
        c => c,
    })
}

/// Hiragana and the letters the Unihan database writes them with.
const KANA: &[(char, &str)] = &[
    ('あ', "a"),
    ('い', "i"),
    ('う', "u"),
    ('え', "e"),
    ('お', "o"),
    ('か', "ka"),
    ('き', "ki"),
    ('く', "ku"),
    ('け', "ke"),
    ('こ', "ko"),
    ('が', "ga"),
    ('ぎ', "gi"),
    ('ぐ', "gu"),
    ('げ', "ge"),
    ('ご', "go"),
    ('さ', "sa"),
    ('し', "shi"),
    ('す', "su"),
    ('せ', "se"),
    ('そ', "so"),
    ('ざ', "za"),
    ('じ', "ji"),
    ('ず', "zu"),
    ('ぜ', "ze"),
    ('ぞ', "zo"),
    ('た', "ta"),
    ('ち', "chi"),
    ('つ', "tsu"),
    ('て', "te"),
    ('と', "to"),
    ('だ', "da"),
    ('ぢ', "ji"),
    ('づ', "zu"),
    ('で', "de"),
    ('ど', "do"),
    ('な', "na"),
    ('に', "ni"),
    ('ぬ', "nu"),
    ('ね', "ne"),
    ('の', "no"),
    ('は', "ha"),
    ('ひ', "hi"),
    ('ふ', "fu"),
    ('へ', "he"),
    ('ほ', "ho"),
    ('ば', "ba"),
    ('び', "bi"),
    ('ぶ', "bu"),
    ('べ', "be"),
    ('ぼ', "bo"),
    ('ぱ', "pa"),
    ('ぴ', "pi"),
    ('ぷ', "pu"),
    ('ぺ', "pe"),
    ('ぽ', "po"),
    ('ま', "ma"),
    ('み', "mi"),
    ('む', "mu"),
    ('め', "me"),
    ('も', "mo"),
    ('や', "ya"),
    ('ゆ', "yu"),
    ('よ', "yo"),
    ('ら', "ra"),
    ('り', "ri"),
    ('る', "ru"),
    ('れ', "re"),
    ('ろ', "ro"),
    ('わ', "wa"),
    ('を', "wo"),
    ('ん', "n"),
];

#[cfg(test)]
mod tests {
    use super::{find, folded, read_as};

    #[test]
    fn an_ideograph_is_found_by_its_readings() {
        for typed in ["yong", "yǒng", "Yong", "wing", "ei", "nagai", "ながい", "エイ", "영"] {
            assert!(read_as(typed).contains(&0x6C38), "{typed}");
        }
        assert!(read_as("hang").contains(&0x884C) && read_as("xing").contains(&0x884C), "both Mandarin readings");
        assert!(read_as("nv").contains(&0x5973) && read_as("nǚ").contains(&0x5973));
        let yong = read_as("yong");
        let place = |code: u32| yong.iter().position(|c| *c == code);
        assert!(place(0x6C38) < place(0x342F), "a rare one stands after those in use");
        assert!(read_as("yon g").is_empty() && read_as("").is_empty() && read_as("xyz").is_empty());
        assert_eq!((folded("ギョウ"), folded("しょう"), folded("もっとも")), ("gyou".into(), "shou".into(), "mottomo".into()));
    }

    #[test]
    fn data_that_ends_early_finds_nothing() {
        // `ab`: two characters, of which the second is missing.
        assert_eq!(find(&[2, b'a', b'b', 2, 5], b"ab"), None);
        assert_eq!(find(&[9, b'a'], b"a"), None);
        assert_eq!(find(&[1, b'a', 1, 0xFF, 0xFF, 0xFF, 0xFF, 1], b"a"), None);
    }
}
