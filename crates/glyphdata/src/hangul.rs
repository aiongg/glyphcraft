//! What Korean syllables are made of: the split of a syllable into its letters by the formula of the Unicode standard (core
//! specification, 3.12), the letters that are made of two others, and the 24 all of them come from. A letter is named by its
//! code point in the block Hangul Compatibility Jamo.

use crate::sets::{GlyphSet, SetGlyph, Sets};

/// The first and the last syllable.
pub const FIRST: u32 = 0xAC00;
pub const LAST: u32 = 0xD7A3;
pub const SYLLABLES: u32 = LAST - FIRST + 1;

/// The letters that begin a syllable, in the order of the formula.
const INITIALS: [u32; 19] = [
    0x3131, 0x3132, 0x3134, 0x3137, 0x3138, 0x3139, 0x3141, 0x3142, 0x3143, 0x3145, 0x3146, 0x3147, 0x3148, 0x3149, 0x314A, 0x314B, 0x314C, 0x314D,
    0x314E,
];
const FIRST_VOWEL: u32 = 0x314F;
const VOWELS: u32 = 21;
/// The letters that end one.
const FINALS: [u32; 27] = [
    0x3131, 0x3132, 0x3133, 0x3134, 0x3135, 0x3136, 0x3137, 0x3139, 0x313A, 0x313B, 0x313C, 0x313D, 0x313E, 0x313F, 0x3140, 0x3141, 0x3142, 0x3144,
    0x3145, 0x3146, 0x3147, 0x3148, 0x314A, 0x314B, 0x314C, 0x314D, 0x314E,
];

/// The 24 letters: ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ ㅏㅑㅓㅕㅗㅛㅜㅠㅡㅣ.
pub const BASIC: [u32; 24] = [
    0x3131, 0x3134, 0x3137, 0x3139, 0x3141, 0x3142, 0x3145, 0x3147, 0x3148, 0x314A, 0x314B, 0x314C, 0x314D, 0x314E, 0x314F, 0x3151, 0x3153, 0x3155,
    0x3157, 0x315B, 0x315C, 0x3160, 0x3161, 0x3163,
];

/// Each letter made of two, and the two. ㅙ and ㅞ hold ㅐ and ㅔ, which are made of two themselves.
const MADE: [(char, [char; 2]); 27] = [
    ('ㄲ', ['ㄱ', 'ㄱ']),
    ('ㄳ', ['ㄱ', 'ㅅ']),
    ('ㄵ', ['ㄴ', 'ㅈ']),
    ('ㄶ', ['ㄴ', 'ㅎ']),
    ('ㄸ', ['ㄷ', 'ㄷ']),
    ('ㄺ', ['ㄹ', 'ㄱ']),
    ('ㄻ', ['ㄹ', 'ㅁ']),
    ('ㄼ', ['ㄹ', 'ㅂ']),
    ('ㄽ', ['ㄹ', 'ㅅ']),
    ('ㄾ', ['ㄹ', 'ㅌ']),
    ('ㄿ', ['ㄹ', 'ㅍ']),
    ('ㅀ', ['ㄹ', 'ㅎ']),
    ('ㅃ', ['ㅂ', 'ㅂ']),
    ('ㅄ', ['ㅂ', 'ㅅ']),
    ('ㅆ', ['ㅅ', 'ㅅ']),
    ('ㅉ', ['ㅈ', 'ㅈ']),
    ('ㅐ', ['ㅏ', 'ㅣ']),
    ('ㅒ', ['ㅑ', 'ㅣ']),
    ('ㅔ', ['ㅓ', 'ㅣ']),
    ('ㅖ', ['ㅕ', 'ㅣ']),
    ('ㅘ', ['ㅗ', 'ㅏ']),
    ('ㅙ', ['ㅗ', 'ㅐ']),
    ('ㅚ', ['ㅗ', 'ㅣ']),
    ('ㅝ', ['ㅜ', 'ㅓ']),
    ('ㅞ', ['ㅜ', 'ㅔ']),
    ('ㅟ', ['ㅜ', 'ㅣ']),
    ('ㅢ', ['ㅡ', 'ㅣ']),
];

/// What each letter is called in the names of glyphs, from U+3131 on.
const STEMS: [&str; 51] = [
    "kiyeok",
    "ssangkiyeok",
    "kiyeokSios",
    "nieun",
    "nieunCieuc",
    "nieunHieuh",
    "tikeut",
    "ssangtikeut",
    "rieul",
    "rieulKiyeok",
    "rieulMieum",
    "rieulPieup",
    "rieulSios",
    "rieulThieuth",
    "rieulPhieuph",
    "rieulHieuh",
    "mieum",
    "pieup",
    "ssangpieup",
    "pieupSios",
    "sios",
    "ssangsios",
    "ieung",
    "cieuc",
    "ssangcieuc",
    "chieuch",
    "khieukh",
    "thieuth",
    "phieuph",
    "hieuh",
    "a",
    "ae",
    "ya",
    "yae",
    "eo",
    "e",
    "yeo",
    "ye",
    "o",
    "wa",
    "wae",
    "oe",
    "yo",
    "u",
    "weo",
    "we",
    "wi",
    "yu",
    "eu",
    "yi",
    "i",
];
const FIRST_LETTER: u32 = 0x3131;

/// What a letter is in a syllable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Initial,
    Vowel,
    Final,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syllable {
    pub initial: u32,
    pub vowel: u32,
    pub last: Option<u32>,
}

/// The letters of a syllable; `None` for any other character.
pub fn syllable(code: u32) -> Option<Syllable> {
    let at = code.checked_sub(FIRST).filter(|at| *at < SYLLABLES)?;
    let finals = FINALS.len() as u32 + 1;
    let letter = |list: &[u32], at: u32| usize::try_from(at).ok().and_then(|at| list.get(at)).copied();
    Some(Syllable {
        initial: letter(&INITIALS, at / (VOWELS * finals))?,
        vowel: FIRST_VOWEL + at / finals % VOWELS,
        last: (at % finals).checked_sub(1).and_then(|at| letter(&FINALS, at)),
    })
}

/// The two letters this one is made of; `None` for one of the 24.
pub fn made_of(letter: u32) -> Option<[u32; 2]> {
    MADE.iter().find(|(made, _)| *made as u32 == letter).map(|(_, two)| two.map(u32::from))
}

/// Which of the 24 the letter is made of, as places in [`BASIC`], each as often as it is in it.
pub fn basics(letter: u32) -> Vec<usize> {
    let mut out = Vec::new();
    let mut open = vec![letter];
    while let Some(letter) = open.pop() {
        match made_of(letter) {
            Some(two) => open.extend(two),
            None => out.extend(BASIC.iter().position(|basic| *basic == letter)),
        }
    }
    out
}

/// The letter a jamo of the block Hangul Jamo is, and its role there. Old letters have none.
pub fn jamo(code: u32) -> Option<(u32, Role)> {
    let of = |first: u32, list: &[u32], role: Role| {
        let at = usize::try_from(code.checked_sub(first)?).ok()?;
        list.get(at).map(|letter| (*letter, role))
    };
    let vowel = code.checked_sub(0x1161).filter(|at| *at < VOWELS).map(|at| (FIRST_VOWEL + at, Role::Vowel));
    of(0x1100, &INITIALS, Role::Initial).or(vowel).or_else(|| of(0x11A8, &FINALS, Role::Final))
}

/// What a letter is called in the names of glyphs: `yeo` for ㅕ.
pub fn stem(code: u32) -> Option<&'static str> {
    let at = code.checked_sub(FIRST_LETTER)?;
    STEMS.get(usize::try_from(at).ok()?).copied()
}

/// Whether the code point is one of today's letters.
pub fn is_letter(code: u32) -> bool {
    code.checked_sub(FIRST_LETTER).is_some_and(|at| (at as usize) < STEMS.len())
}

/// The letter and the role that a glyph name without its ending states: `kiyeokCho-ko` is the initial ㄱ, `kiyeok-ko` the
/// letter by itself.
pub fn named(name: &str) -> Option<(u32, Option<Role>)> {
    let name = name.strip_suffix("-ko")?;
    let roles = [("Cho", Some(Role::Initial)), ("Jung", Some(Role::Vowel)), ("Jong", Some(Role::Final)), ("Compa", None)];
    let (stem, role) = roles.iter().find_map(|(end, role)| Some((name.strip_suffix(end)?, *role))).unwrap_or((name, None));
    let at = STEMS.iter().position(|known| known.eq_ignore_ascii_case(stem))?;
    Some((FIRST_LETTER + u32::try_from(at).ok()?, role))
}

/// Whether the glyph of this name and code point is a Korean letter or syllable.
pub fn is_hangul(name: &str, code_point: Option<u32>) -> bool {
    let code = code_point.or_else(|| crate::parse_code_point_name(name));
    match code {
        Some(code) => matches!(code, 0x1100..=0x11FF | 0x3131..=0x318E | 0xA960..=0xA97C | FIRST..=0xD7FB),
        None => named(name.split_once('.').map_or(name, |(base, _)| base)).is_some(),
    }
}

/// How many syllables each of the 24 is in, and how many are made of those `drawn` says of its place.
pub fn counts(drawn: impl Fn(usize) -> bool) -> ([u32; 24], u32) {
    let (mut uses, mut enough) = ([0u32; 24], 0u32);
    let have: Vec<bool> = (0..BASIC.len()).map(drawn).collect();
    for code in FIRST..=LAST {
        let Some(of) = syllable(code) else { continue };
        let mut letters: Vec<usize> = [Some(of.initial), Some(of.vowel), of.last].into_iter().flatten().flat_map(basics).collect();
        letters.sort_unstable();
        letters.dedup();
        enough = enough.saturating_add(u32::from(letters.iter().all(|at| have.get(*at) == Some(&true))));
        for at in letters {
            if let Some(count) = uses.get_mut(at) {
                *count = count.saturating_add(1);
            }
        }
    }
    (uses, enough)
}

/// The set of the 24 letters.
pub const LETTERS_SET: &str = "hangul-components";

pub(crate) fn add(sets: &mut Sets) {
    if sets.glyph_set(LETTERS_SET).is_none() {
        let glyphs = BASIC.into_iter().map(|code| SetGlyph { name: crate::code_point_name(code), code_point: Some(code) }).collect();
        let (id, name, script) = (LETTERS_SET.to_string(), "Components".to_string(), "hangul".to_string());
        sets.glyph_sets.push(GlyphSet { id, name, script, default: false, glyphs });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn syllables_split_by_the_formula_and_come_from_the_24() {
        let of = |c: char| syllable(c as u32).map(|s| (s.initial, s.vowel, s.last));
        let letters = |i: char, v: char, f: Option<char>| Some((i as u32, v as u32, f.map(u32::from)));
        assert_eq!(of('가'), letters('ㄱ', 'ㅏ', None));
        assert_eq!(of('한'), letters('ㅎ', 'ㅏ', Some('ㄴ')));
        assert_eq!(of('쳇'), letters('ㅊ', 'ㅔ', Some('ㅅ')));
        assert_eq!(of('힣'), letters('ㅎ', 'ㅣ', Some('ㅎ')));
        assert_eq!(syllable(LAST + 1), None);
        assert_eq!(jamo(0x11AB), Some(('ㄴ' as u32, Role::Final)));
        assert_eq!(named("ssangsiosJong-ko"), Some(('ㅆ' as u32, Some(Role::Final))));
        assert_eq!(counts(|_| true).1, SYLLABLES);
        // ㄱ and ㅏ make 가, 각, and with ㄲ also 까, 깍, 갂 and 깎.
        assert_eq!(counts(|at| [0, 14].contains(&at)).1, 6);
    }
}
