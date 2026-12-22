//! `name`: the records in file order, each decoded as fontTools decodes it (with its repairs of
//! badly encoded UTF-16), or written as escaped bytes when it cannot be decoded.

use crate::Result;

use super::super::{XmlWriter, py_hex};
use super::Rd;
use super::east_asian::{self, EastAsian};

/// The legacy Macintosh Roman characters for bytes 0x80 to 0xFF, as Python's `mac_roman` codec
/// maps them.
const MAC_ROMAN_HIGH: &str =
    "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

// The other single-byte Macintosh encodings, as Python's codecs of those names map bytes 0x80 to 0xFF.

/// Macintosh Central European (`mac_latin2`).
const MAC_LATIN2_HIGH: &str =
    "ÄĀāÉĄÖÜáąČäčĆćéŹźĎíďĒēĖóėôöõúĚěü†°Ę£§•¶ß®©™ę¨≠ģĮįĪ≤≥īĶ∂∑łĻļĽľĹĺŅņŃ¬√ńŇ∆«»…\u{a0}ňŐÕőŌ–—“”‘’÷◊ōŔŕŘ‹›řŖŗŠ‚„šŚśÁŤťÍŽžŪÓÔūŮÚůŰűŲųÝýķŻŁżĢˇ";
/// Macintosh Icelandic (`mac_iceland`).
const MAC_ICELAND_HIGH: &str =
    "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûüÝ°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€ÐðÞþý·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
/// Macintosh Turkish (`mac_turkish`).
const MAC_TURKISH_HIGH: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸĞğİıŞş‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙ\u{f8a0}ˆ˜¯˘˙˚¸˝˛ˇ";
/// Macintosh Croatian (`mac_croatian`).
const MAC_CROATIAN_HIGH: &str =
    "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®Š™´¨≠ŽØ∞±≤≥∆µ∂∑∏š∫ªºΩžø¿¡¬√ƒ≈Ć«Č…\u{a0}ÀÃÕŒœĐ—“”‘’÷◊\u{f8ff}©⁄€‹›Æ»–·‚„‰ÂćÁčÈÍÎÏÌÓÔđÒÚÛÙıˆ˜¯πË˚¸Êæˇ";
/// Macintosh Romanian (`mac_romanian`).
const MAC_ROMANIAN_HIGH: &str =
    "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ĂȘ∞±≤≥¥µ∂∑∏π∫ªºΩăș¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›Țț‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
/// Macintosh Greek (`mac_greek`).
const MAC_GREEK_HIGH: &str =
    "Ä¹²É³ÖÜ΅àâä΄¨çéèêë£™îï•½‰ôö¦€ùûü†ΓΔΘΛΞΠß®©ΣΪ§≠°·Α±≤≥¥ΒΕΖΗΙΚΜΦΫΨΩάΝ¬ΟΡ≈Τ«»…\u{a0}ΥΧΆΈœ–―“”‘’÷ΉΊΌΎέήίόΏύαβψδεφγηιξκλμνοπώρστθωςχυζϊϋΐΰ\u{ad}";
/// Macintosh Cyrillic (`mac_cyrillic`).
const MAC_CYRILLIC_HIGH: &str =
    "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ†°Ґ£§•¶І®©™Ђђ≠Ѓѓ∞±≤≥іµґЈЄєЇїЉљЊњјЅ¬√ƒ≈∆«»…\u{a0}ЋћЌќѕ–—“”‘’÷„ЎўЏџ№Ёёяабвгдежзийклмнопрстуфхцчшщъыьэю€";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    Utf16,
    Ascii,
    Latin1,
    /// A single-byte Macintosh encoding: ASCII, then these 128 characters.
    Mac(&'static str),
    EastAsian(EastAsian),
}

/// fontTools' `getEncoding` for a record; `None` where it knows no encoding.
pub(crate) fn encoding(platform: u16, encoding: u16, language: u16) -> Option<Encoding> {
    use Encoding::*;
    match (platform, encoding) {
        (0, 0..=6) => Some(Utf16),
        (1, 0) => Some(Mac(match language {
            15 => MAC_ICELAND_HIGH,
            17 => MAC_TURKISH_HIGH,
            18 => MAC_CROATIAN_HIGH,
            24..=28 | 36 | 38..=40 => MAC_LATIN2_HIGH,
            37 => MAC_ROMANIAN_HIGH,
            _ => MAC_ROMAN_HIGH,
        })),
        (1, 6) => Some(Mac(MAC_GREEK_HIGH)),
        (1, 7) => Some(Mac(MAC_CYRILLIC_HIGH)),
        (1, 29) => Some(Mac(MAC_LATIN2_HIGH)),
        (1, 35) => Some(Mac(MAC_TURKISH_HIGH)),
        (1, 37) => Some(Mac(MAC_ICELAND_HIGH)),
        (1, 1) => Some(EastAsian(east_asian::MAC_JAPANESE)),
        (1, 2) => Some(EastAsian(east_asian::MAC_TRADITIONAL_CHINESE)),
        (1, 3) => Some(EastAsian(east_asian::MAC_KOREAN)),
        (1, 25) => Some(EastAsian(east_asian::MAC_SIMPLIFIED_CHINESE)),
        (2, 0) => Some(Ascii),
        (2, 1) => Some(Utf16),
        (2, 2) => Some(Latin1),
        (3, 0 | 1 | 10) => Some(Utf16),
        (3, 2) => Some(EastAsian(east_asian::SHIFT_JIS)),
        (3, 3) => Some(EastAsian(east_asian::GB2312)),
        (3, 4) => Some(EastAsian(east_asian::BIG5)),
        (3, 5) => Some(EastAsian(east_asian::EUC_KR)),
        (3, 6) => Some(EastAsian(east_asian::JOHAB)),
        _ => None,
    }
}

fn is_ascii_text(b: u32) -> bool {
    (0x20..=0x7E).contains(&b) || matches!(b, 0x09 | 0x0A | 0x0D)
}

/// fontTools' `toUnicode`; `None` when the bytes do not decode.
pub(crate) fn decode(bytes: &[u8], enc: Option<Encoding>) -> Option<String> {
    let enc = enc.unwrap_or(Encoding::Ascii);
    let mut bytes = bytes.to_vec();
    if enc == Encoding::Utf16 && bytes.len() % 2 == 1 {
        if bytes.last() == Some(&0) {
            bytes.pop();
        } else if bytes.iter().enumerate().all(|(i, b)| if i % 2 == 1 { *b == 0 } else { is_ascii_text(u32::from(*b)) }) {
            bytes.insert(0, 0);
        } else if bytes.first() == Some(&0) && bytes.iter().skip(1).all(|b| is_ascii_text(u32::from(*b))) {
            bytes = bytes.iter().skip(1).flat_map(|b| [0, *b]).collect();
        }
    }
    let text: String = match enc {
        Encoding::Utf16 => {
            if !bytes.len().is_multiple_of(2) {
                return None;
            }
            let units = bytes.chunks(2).map(|p| u16::from_be_bytes([p.first().copied().unwrap_or(0), p.get(1).copied().unwrap_or(0)]));
            char::decode_utf16(units).collect::<std::result::Result<String, _>>().ok()?
        }
        Encoding::Latin1 => bytes.iter().map(|&b| b as char).collect(),
        Encoding::Mac(high) => {
            bytes.iter().map(|&b| if b < 0x80 { Some(b as char) } else { high.chars().nth(usize::from(b - 0x80)) }).collect::<Option<String>>()?
        }
        Encoding::EastAsian(e) => e.decode(&bytes)?,
        Encoding::Ascii => {
            if !bytes.is_ascii() {
                return None;
            }
            bytes.iter().map(|&b| b as char).collect()
        }
    };
    let looks_double = text.chars().enumerate().all(|(i, c)| if i % 2 == 0 { c == '\0' } else { is_ascii_text(c as u32) });
    if looks_double {
        return Some(text.chars().skip(1).step_by(2).collect());
    }
    Some(text)
}

/// fontTools' `escape8bit`: printable ASCII as is, everything else as a character reference.
fn escape_8bit(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &b in bytes {
        if (32..=127).contains(&b) && !matches!(b, b'<' | b'&' | b'>') {
            out.push(b as char);
        } else {
            out.push_str(&format!("&#{b};"));
        }
    }
    out
}

pub(super) fn write(data: &[u8], w: &mut XmlWriter) -> Result<()> {
    let mut r = Rd::new(data);
    let _format = r.u16()?;
    let count = r.u16()?;
    let string_offset = usize::from(r.u16()?);
    let strings = data.get(string_offset..).unwrap_or_default();
    let mut records = Rd::at(data, 6);
    for _ in 0..count {
        if records.rest().len() < 12 {
            continue;
        }
        let platform = records.u16()?;
        let enc_id = records.u16()?;
        let language = records.u16()?;
        let name_id = records.u16()?;
        let length = usize::from(records.u16()?);
        let offset = usize::from(records.u16()?);
        let Some(bytes) = strings.get(offset..offset.saturating_add(length)) else { continue };
        let enc = encoding(platform, enc_id, language);
        let text = decode(bytes, enc);
        let (name_id, platform_s, enc_s, lang) = (name_id.to_string(), platform.to_string(), enc_id.to_string(), py_hex(i64::from(language)));
        let mut attrs: Vec<(&str, &str)> = vec![("nameID", &name_id), ("platformID", &platform_s), ("platEncID", &enc_s), ("langID", &lang)];
        let compatible = matches!(enc, Some(Encoding::Utf16 | Encoding::Ascii | Encoding::Latin1));
        if text.is_none() || !compatible {
            attrs.push(("unicode", if text.is_some() { "True" } else { "False" }));
        }
        w.open("namerecord", &attrs);
        match &text {
            Some(t) => w.text(t),
            None => w.text_raw(&escape_8bit(bytes), &bytes.iter().map(|&b| b as char).collect::<String>()),
        }
        w.close("namerecord");
    }
    Ok(())
}
