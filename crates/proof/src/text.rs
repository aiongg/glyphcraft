//! Small text helpers the writers share: number formatting, XML escaping and Base64.

use std::fmt::Write as _;

/// Decimal places of a coordinate, unless the caller asks for others.
pub(crate) const DECIMALS: u8 = 3;

/// A coordinate as short text: at most three decimals, no trailing zeros, no `-0`. A value that
/// is not finite prints as `0` (the layout never makes one; this keeps the output well-formed).
pub(crate) fn num(v: f64) -> String {
    num_to(v, DECIMALS)
}

/// [`num`] with at most `decimals` decimals.
pub(crate) fn num_to(v: f64, decimals: u8) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let unit = 10f64.powi(i32::from(decimals));
    let rounded = (v * unit).round() / unit;
    if rounded == 0.0 {
        return "0".into();
    }
    let mut s = format!("{rounded:.*}", usize::from(decimals));
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    s
}

/// A scale factor as short text: nine decimals, so that one point of a glyph on a 16384-unit em
/// keeps its size, no trailing zeros. A value that is not finite prints as `0`.
pub(crate) fn factor(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v:.9}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// Text made safe for XML and HTML content and attribute values.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            // Control characters other than tab and line feed are not allowed in XML 1.0.
            // Neither are the two noncharacters that end the basic plane.
            c if ((c as u32) < 0x20 && c != '\t' && c != '\n') || matches!(c, '\u{FFFE}' | '\u{FFFF}') => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

/// `U+0041` style code point.
pub(crate) fn code_point(cp: u32) -> String {
    format!("U+{cp:04X}")
}

/// Standard Base64 with padding (RFC 4648 § 4), for `data:` URLs.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let symbol = |i: u32| ALPHABET.get((i & 63) as usize).copied().map(char::from).unwrap_or('A');
    let mut out = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk.first().copied().unwrap_or(0));
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(symbol(n >> 18));
        out.push(symbol(n >> 12));
        out.push(if chunk.len() > 1 { symbol(n >> 6) } else { '=' });
        out.push(if chunk.len() > 2 { symbol(n) } else { '=' });
    }
    out
}

/// Appends formatted text; writing to a `String` cannot fail.
pub(crate) fn push(out: &mut String, args: std::fmt::Arguments<'_>) {
    let _ = out.write_fmt(args);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_escaping_and_base64() {
        assert_eq!(num(12.0), "12");
        assert_eq!(num(-0.0004), "0");
        assert_eq!(num(1.25), "1.25");
        assert_eq!(num(f64::NAN), "0");
        let rounded = [0, 1, 2, 6].map(|n| num_to(-120.123_456_7, n));
        assert_eq!(rounded, ["-120", "-120.1", "-120.12", "-120.123457"], "no digit before the point is lost");
        assert_eq!((num_to(-0.4, 0), num_to(0.5, 0)), ("0".into(), "1".into()));
        assert_eq!(factor(24.0 / 2048.0), "0.01171875");
        assert_eq!(factor(-1.0 / 16384.0), "-0.000061035");
        assert_eq!((factor(0.5), factor(2.0), factor(-0.0), factor(f64::NAN)), ("0.5".into(), "2".into(), "0".into(), "0".into()));
        assert_eq!(escape("\u{1}\u{FFFE}\u{FFFF}a"), "\u{FFFD}\u{FFFD}\u{FFFD}a");
        assert_eq!(escape("a<b & \"c\""), "a&lt;b &amp; &quot;c&quot;");
        // RFC 4648 § 10 test vectors.
        for (input, expected) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
    }
}
