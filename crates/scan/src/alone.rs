//! How large a letter is that belongs to no line of text: by its name, as it stands in most typefaces.

use unicode_normalization::UnicodeNormalization as _;

use crate::letters::Bits;

/// No letter is taken to be lower than this many x-heights.
const LEAST_REACH: f64 = 0.05;
/// Tops between the x-height, 0, and the capitals, 1.
const ASCENDER: f64 = 1.25;
const SHORT_ASCENDER: f64 = 0.75;
const MARK_OVER_SMALL: f64 = 1.28;
const MARK_OVER_CAPITAL: f64 = 2.0;
/// Feet over the baseline, in x-heights.
const DESCENDER: f64 = -0.42;
const SHORT_DESCENDER: f64 = -0.33;
const MARK_BELOW: f64 = -0.4;

/// Top, as above, and foot of a character without its marks. Medians of typefaces with open licences.
fn character(c: char) -> (f64, f64) {
    match c {
        'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 'i' | 'ſ' | 'ß' | 'δ' | 'θ' | 'λ' | 'б' | 'і' => (ASCENDER, 0.0),
        'j' | 'β' | 'ζ' | 'ξ' | 'ф' => (ASCENDER, DESCENDER),
        't' | 'ґ' | 'ѣ' | 'ל' => (SHORT_ASCENDER, 0.0),
        'ψ' => (SHORT_ASCENDER, DESCENDER),
        'g' | 'p' | 'q' | 'y' | 'γ' | 'η' | 'μ' | 'ρ' | 'ς' | 'φ' | 'χ' | 'р' | 'у' => (0.0, DESCENDER),
        'д' | 'ц' | 'щ' | 'ך' | 'ן' | 'ף' | 'ץ' | 'ק' => (0.0, SHORT_DESCENDER),
        'Q' | 'Д' | 'Ц' | 'Щ' => (1.0, SHORT_DESCENDER),
        'J' => (1.0, -0.15),
        '(' | ')' | '[' | ']' | '{' | '}' | '|' | '/' | '§' | '†' => (1.25, -0.25),
        c if c.is_uppercase() || c.is_numeric() => (1.0, 0.0),
        c if c.is_alphabetic() => (0.0, 0.0),
        _ => (1.0, 0.0),
    }
}

/// Top and foot of marks that stand elsewhere than letters do, in x-heights.
fn mark(c: char) -> Option<(f64, f64)> {
    Some(match c {
        '.' | '…' => (0.23, 0.0),
        ',' | '„' | '‚' => (0.23, -0.31),
        ':' => (1.0, 0.0),
        ';' => (1.0, -0.31),
        '-' | '–' | '—' => (0.6, 0.45),
        '«' | '»' | '‹' | '›' => (0.93, 0.09),
        '·' => (0.78, 0.51),
        'י' => (1.0, 0.46),
        '׳' | '״' => (1.0, 0.56),
        '־' => (1.1, 0.93),
        _ => return None,
    })
}

/// Top and foot of a letter over the baseline, in x-heights, where the capitals are `capitals` x-heights high.
fn reach(name: &str, capitals: f64) -> (f64, f64) {
    let to = |share: f64| 1.0 + share * (capitals - 1.0);
    let mut out: Option<(f64, f64)> = None;
    for c in name.chars() {
        let mut parts = c.nfd();
        let base = parts.next().unwrap_or(c);
        let (mut top, mut foot) = mark(base).unwrap_or_else(|| {
            if matches!(base, '’' | '‘' | '“' | '”' | '\'' | '"') {
                return (to(1.15), 0.89);
            }
            let (top, foot) = character(base);
            (to(top), foot)
        });
        for m in parts {
            if matches!(u32::from(m), 0x316..=0x333 | 0x345) {
                foot = foot.min(MARK_BELOW);
            } else {
                top = top.max(to(if base.is_uppercase() { MARK_OVER_CAPITAL } else { MARK_OVER_SMALL }));
            }
        }
        out = Some(out.map_or((top, foot), |o| (o.0.max(top), o.1.min(foot))));
    }
    out.unwrap_or((1.0, 0.0))
}

/// The x-height in pixels and the baseline of the ink of one letter. Without a name it is as high as an x.
pub(crate) fn size(bits: &Bits, name: Option<&str>, capitals: f64) -> (f64, f64) {
    let (top, foot) = name.map_or((1.0, 0.0), |name| reach(name, capitals));
    let x_height = bits.h as f64 / (top - foot).max(LEAST_REACH);
    (x_height, (bits.y + bits.h) as f64 + foot * x_height)
}
