//! The text of the Add Glyphs dialog (05-font-view.md § 3.1): items separated by spaces, line
//! breaks or tabs, each a glyph name, a single character, a code-point name (`uni00E4`,
//! `u1F600`), a range of two such items joined by a colon, a letter typed with its marks, or a glyph recipe.
//!
//! A recipe is a sum of parts, with the name of the new glyph after `=` or without it: `x+acutecomb=xacute`,
//! `a+acutecomb`, `=a+030D`. Each part is a glyph name, a typed character or a code point (`030D`, `uni030D`, in either case; not
//! `U+030D`, whose plus would be read as one of the sum). A sum
//! without a name gets the name of what it adds up to: `aacute` where the letter and its marks have a character of
//! their own, else the names of the parts joined with underscores (`a_verticallineabovecomb`, `f_b`). A letter typed
//! with its marks is read as such a sum.
//!
//! [`parse`] splits the text into [`Item`]s; [`resolve`] turns them into the glyphs to add, with
//! their names and code points from the database. The text is untrusted: its size, the number
//! of items, the width of one range and the number of glyphs it asks for are all capped, and
//! going over a cap is an [`Error::TooLarge`], never a long wait.

use std::collections::HashSet;

use unicode_normalization::UnicodeNormalization as _;

use crate::names::{code_point_name, parse_code_point_name, typed_code_point, validate};
use crate::{Error, GlyphData};

/// Longest Add Glyphs text, in bytes.
pub const MAX_TEXT_BYTES: usize = 512 * 1024;
/// Most items one text may hold.
pub const MAX_ITEMS: usize = 65_535;
/// Most code points one range may span, from its first endpoint to its last, both included.
pub const MAX_RANGE_CODE_POINTS: u32 = 65_536;
/// Most glyphs one text may ask for, ranges expanded (a font holds at most 65,535 glyphs).
pub const MAX_WANTED: usize = 65_535;
/// Longest glyph name an item may give, in bytes (the font model's limit).
pub const MAX_ITEM_NAME_BYTES: usize = 255;
/// Most parts one recipe, or one letter with its marks, may have.
pub const MAX_PARTS: usize = 64;

/// One item of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item<'t> {
    /// A glyph name, possibly a legacy or production name (`Ccedilla`, `dotlessi`).
    Name(&'t str),
    /// `uniXXXX` or `uXXXXX`, with the code point it stands for.
    CodePointName(&'t str, u32),
    /// A single character typed or pasted as it is.
    Character(char),
    /// A letter typed or pasted with its combining marks, as it is.
    Marked(&'t str),
    /// `first:last`, both endpoints included.
    Range(&'t str, &'t str),
    /// A glyph recipe (`x+acutecomb=xacute`, `Eth=Dtail`, `a+030D`).
    Recipe(&'t str),
}

impl Item<'_> {
    /// The item as it was written.
    pub fn text(&self) -> String {
        match self {
            Item::Name(t) | Item::CodePointName(t, _) | Item::Marked(t) | Item::Recipe(t) => (*t).to_string(),
            Item::Character(c) => c.to_string(),
            Item::Range(a, b) => format!("{a}:{b}"),
        }
    }
}

/// Splits the Add Glyphs text into items.
pub fn parse(text: &str) -> Result<Vec<Item<'_>>, Error> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(Error::TooLarge { what: "Add Glyphs text (bytes)", size: text.len(), limit: MAX_TEXT_BYTES });
    }
    let mut items = Vec::new();
    for word in text.split_whitespace() {
        if items.len() == MAX_ITEMS {
            let count = text.split_whitespace().count();
            return Err(Error::TooLarge { what: "Add Glyphs items", size: count, limit: MAX_ITEMS });
        }
        if let Some(typed) = typed_letters(word) {
            for one in typed {
                if items.len() == MAX_ITEMS {
                    return Err(Error::TooLarge { what: "Add Glyphs items", size: MAX_ITEMS + 1, limit: MAX_ITEMS });
                }
                items.push(one);
            }
            continue;
        }
        items.push(item(word));
    }
    Ok(items)
}

/// The letters of a word that is text and no glyph name, because it holds a character beyond ASCII, each with its marks:
/// `la\u{30D}h` is `l`, `a\u{30D}` and `h`. `None` for every other word, and for one with a sign that belongs to a name, a
/// recipe or a range.
fn typed_letters(word: &str) -> Option<Vec<Item<'_>>> {
    if word.is_ascii() || word.contains(['+', '=', ':', '.', '_', '-']) {
        return None;
    }
    Some(clusters(word).map(|one| if one.chars().nth(1).is_some() { Item::Marked(one) } else { item(one) }).collect())
}

/// Whether `c` goes on the letter before it and makes one glyph with it: the combining marks that belong to no script of
/// their own, and the two of kana. The marks of Arabic, Hebrew or Devanagari are glyphs of their own in a font.
fn goes_on_letter(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}' | '\u{3099}' | '\u{309A}' | '\u{FE20}'..='\u{FE2F}')
}

/// The characters of `text`, each with the marks that go on it.
fn clusters(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let end = rest.char_indices().skip(1).find(|(_, c)| !goes_on_letter(*c)).map_or(rest.len(), |(at, _)| at);
        let (one, after) = rest.split_at_checked(end)?;
        rest = after;
        (!one.is_empty()).then_some(one)
    })
}

fn item(word: &str) -> Item<'_> {
    let mut chars = word.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Item::Character(c);
    }
    // Before the recipes: `U+1E55` has a plus of its own.
    if let Some(code) = typed_code_point(word) {
        return Item::CodePointName(word, code);
    }
    if word.contains(['+', '=']) {
        return Item::Recipe(word);
    }
    if let Some((first, last)) = word.split_once(':') {
        return Item::Range(first, last);
    }
    Item::Name(word)
}

/// A glyph the text asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub name: String,
    /// The code points the new glyph gets (none for a name the database gives none).
    pub code_points: Vec<u32>,
}

/// An item that gives no glyph, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub item: String,
    pub reason: String,
}

/// What a text asks for: the glyphs in the order the items name them (each name once), and the
/// items that give none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    pub glyphs: Vec<Wanted>,
    pub skipped: Vec<Skipped>,
}

/// Turns items into glyphs. A name item keeps its spelling unless the database knows it under
/// another nice name (`dotlessi` → `idotless`, `uni00E4` → `adieresis`); a character and every
/// code point of a range become the nice name of their code point. With `keep_names` (the
/// font's Use Custom Naming), typed names are kept as typed and code points become code-point
/// names. A recipe with a name of its own is skipped: its parts are glyphs of the font ([`sum`]). Ranges skip code points Unicode does not assign and surrogates.
pub fn resolve(data: &GlyphData, items: &[Item<'_>], keep_names: bool) -> Result<Resolved, Error> {
    let mut out = Resolved::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |out: &mut Resolved, w: Wanted| -> Result<(), Error> {
        if seen.contains(&w.name) {
            return Ok(());
        }
        if out.glyphs.len() == MAX_WANTED {
            return Err(Error::TooLarge { what: "glyphs asked for", size: MAX_WANTED + 1, limit: MAX_WANTED });
        }
        seen.insert(w.name.clone());
        out.glyphs.push(w);
        Ok(())
    };
    for item in items {
        let skip = |out: &mut Resolved, reason: String| out.skipped.push(Skipped { item: item.text(), reason });
        match item {
            Item::Character(c) => push(&mut out, for_code_point(data, u32::from(*c), keep_names, true))?,
            Item::CodePointName(text, cp) => {
                // A name stays as typed; any other spelling of the code gives the name of the code.
                let typed = || if parse_code_point_name(text).is_some() { (*text).to_string() } else { code_point_name(*cp) };
                let w = if keep_names { Wanted { name: typed(), code_points: vec![*cp] } } else { for_code_point(data, *cp, false, false) };
                push(&mut out, w)?;
            }
            Item::Name(text) => match for_name(data, text, keep_names) {
                Ok(w) => push(&mut out, w)?,
                Err(reason) => skip(&mut out, reason),
            },
            Item::Marked(text) => match for_characters(data, text, keep_names) {
                Ok(w) => push(&mut out, w)?,
                Err(reason) => skip(&mut out, reason),
            },
            Item::Recipe(text) => match sum(data, text) {
                Ok(Sum { target: Some(target), .. }) => skip(&mut out, format!("`{target}` is built from other glyphs of the font")),
                Ok(Sum { parts, .. }) => match for_parts(data, &parts, keep_names) {
                    Ok(w) => push(&mut out, w)?,
                    Err(reason) => skip(&mut out, reason),
                },
                Err(reason) => skip(&mut out, reason),
            },
            Item::Range(first, last) => {
                let (a, b) = match (endpoint(data, first), endpoint(data, last)) {
                    (Ok(a), Ok(b)) => (a, b),
                    (Err(reason), _) | (_, Err(reason)) => {
                        skip(&mut out, reason);
                        continue;
                    }
                };
                if a > b {
                    skip(&mut out, format!("the range runs backwards, from U+{a:04X} down to U+{b:04X}"));
                    continue;
                }
                let span = b - a + 1;
                if span > MAX_RANGE_CODE_POINTS {
                    return Err(Error::TooLarge { what: "code points in one range", size: span as usize, limit: MAX_RANGE_CODE_POINTS as usize });
                }
                for cp in a..=b {
                    if char::from_u32(cp).is_some() && data.is_assigned(cp) {
                        push(&mut out, for_code_point(data, cp, keep_names, false))?;
                    }
                }
            }
        }
    }
    Ok(out)
}

/// The glyph for a code point: the record's nice name, else the code-point name. A typed
/// character that is only a record's legacy code point (U+FB04) gives that record's glyph, with
/// the record's own code point or none.
fn for_code_point(data: &GlyphData, cp: u32, keep_names: bool, typed: bool) -> Wanted {
    if keep_names {
        return Wanted { name: code_point_name(cp), code_points: vec![cp] };
    }
    if let Some(r) = data.by_code_point(cp) {
        return Wanted { name: r.name, code_points: vec![cp] };
    }
    if typed && let Some(r) = data.by_legacy_code_point(cp) {
        return Wanted { name: r.name, code_points: r.unicode.into_iter().collect() };
    }
    Wanted { name: code_point_name(cp), code_points: vec![cp] }
}

/// The glyph for a name item, or why it gives none.
fn for_name(data: &GlyphData, text: &str, keep_names: bool) -> Result<Wanted, String> {
    if text.len() > MAX_ITEM_NAME_BYTES {
        return Err(format!("the name is longer than {MAX_ITEM_NAME_BYTES} bytes"));
    }
    let name = if keep_names { text.to_string() } else { data.canonical_name(text).unwrap_or_else(|| text.to_string()) };
    validate(&name, true).map_err(|e| format!("`{name}` is not a valid glyph name: {e}"))?;
    let code_points = data.lookup(&name, &[]).unicode.map(|u| u.value).into_iter().collect();
    Ok(Wanted { name, code_points })
}

/// A recipe taken apart ([`sum`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sum {
    /// The glyph names of the parts, in the order written.
    pub parts: Vec<String>,
    /// The name after `=`; `None` for a sum without one.
    pub target: Option<String>,
}

/// Reads a recipe; the module doc has its grammar. The error names the part at fault.
pub fn sum(data: &GlyphData, text: &str) -> Result<Sum, String> {
    let (left, right) = match text.split_once('=') {
        Some(("", right)) => (right, None),
        Some((left, right)) => (left, Some(right)),
        None => (text, None),
    };
    if right.unwrap_or(left).contains('=') {
        return Err("a recipe has one `=`".into());
    }
    let target = match right {
        None => None,
        Some("") => return Err("the name after `=` is missing".into()),
        Some(name) if name.contains('+') => return Err("the name of the new glyph stands after `=`, its parts before it".into()),
        Some(name) => Some(name.to_string()),
    };
    let mut parts = Vec::new();
    let words: Vec<&str> = left.split('+').take(MAX_PARTS + 1).collect();
    for (at, word) in words.iter().enumerate() {
        // `U+030D` could be a code or the letter U with a mark. Only four digits and more: `u+be` are two letters.
        let digits = |next: &&&str| (4..=6).contains(&next.len()) && next.bytes().all(|b| b.is_ascii_hexdigit());
        if matches!(*word, "U" | "u")
            && let Some(digits) = words.get(at + 1).filter(digits)
        {
            let clear = match words.get(..at) {
                Some(before) if !before.is_empty() => format!("{}+{digits}", before.join("+")),
                _ => format!("uni{digits}"),
            };
            return Err(format!("`{word}+{digits}` can be read in two ways here: write `{clear}`"));
        }
        part_names(data, word, &mut parts)?;
        if parts.len() > MAX_PARTS {
            return Err(format!("a recipe has at most {MAX_PARTS} parts"));
        }
    }
    Ok(Sum { parts, target })
}

/// The glyph names one part of a recipe stands for: more than one for a letter typed with its marks.
fn part_names(data: &GlyphData, word: &str, parts: &mut Vec<String>) -> Result<(), String> {
    if word.is_empty() {
        return Err("a part is missing beside `+`".into());
    }
    if word.chars().nth(1).is_none() || (!word.is_ascii() && clusters(word).nth(1).is_none()) {
        parts.extend(without_circle(word).chars().take(MAX_PARTS + 1).map(|c| data.nice_name(u32::from(c))));
        return Ok(());
    }
    if let Some(code) = typed_code_point(word) {
        parts.push(data.nice_name(code));
        return Ok(());
    }
    if word.len() > MAX_ITEM_NAME_BYTES {
        return Err(format!("a part's name is longer than {MAX_ITEM_NAME_BYTES} bytes"));
    }
    validate(word, false).map_err(|e| format!("the part `{word}` is no glyph name: {e}"))?;
    parts.push(word.to_string());
    Ok(())
}

/// A mark written on a dotted circle, without the circle.
fn without_circle(text: &str) -> &str {
    text.strip_prefix('\u{25CC}').filter(|marks| !marks.is_empty()).unwrap_or(text)
}

/// The glyph for a typed letter with its marks: that of the one character they are, else a glyph named after its parts.
fn for_characters(data: &GlyphData, text: &str, keep_names: bool) -> Result<Wanted, String> {
    let composed: Vec<char> = without_circle(text).nfc().take(MAX_PARTS + 1).collect();
    if composed.len() > MAX_PARTS {
        return Err(format!("a letter has at most {} marks", MAX_PARTS - 1));
    }
    if let [c] = composed.as_slice() {
        return Ok(for_code_point(data, u32::from(*c), keep_names, true));
    }
    let names: Vec<String> = composed.iter().map(|c| for_code_point(data, u32::from(*c), keep_names, false).name).collect();
    joined(data, &names, keep_names)
}

/// The glyph a sum without a name adds up to.
fn for_parts(data: &GlyphData, parts: &[String], keep_names: bool) -> Result<Wanted, String> {
    let split: Vec<(&str, Option<&str>)> = parts.iter().map(|part| data.split_suffix(part)).collect();
    let characters: Option<String> = split.iter().map(|(base, _)| data.lookup(base, &[]).unicode.and_then(|u| char::from_u32(u.value))).collect();
    let is_mark = |at: usize| data.lookup(split.get(at).map_or("", |one| one.0), &[]).category.is_some_and(|c| c.value == crate::Category::Mark);
    // The ending of the letters goes to the end of the name. A mark may be without it.
    let ending = split.first().and_then(|one| one.1);
    if split.iter().enumerate().any(|(at, one)| one.1 != ending && !(one.1.is_none() && is_mark(at))) {
        return Err(format!("the parts have different endings, so the new glyph needs a name: `{}=…`", parts.join("+")));
    }
    if let [_] = parts {
        return Err("one part alone needs a name for the new glyph after `=`".into());
    }
    let marked = !is_mark(0) && (1..parts.len()).all(is_mark);
    let whole = match characters.filter(|_| marked) {
        Some(text) => for_characters(data, &text, keep_names)?,
        None => joined(data, &split.iter().map(|one| one.0.to_string()).collect::<Vec<_>>(), keep_names)?,
    };
    let Some(ending) = ending else { return Ok(whole) };
    let name = format!("{}.{ending}", whole.name);
    validate(&name, true).map_err(|e| format!("`{name}` is not a valid glyph name: {e}"))?;
    Ok(Wanted { name, code_points: Vec::new() })
}

/// A glyph named after its parts, as ligatures are: with underscores, and a script that all of them have once at the end.
fn joined(data: &GlyphData, parts: &[String], keep_names: bool) -> Result<Wanted, String> {
    let plain = parts.join("_");
    if plain.len() > MAX_ITEM_NAME_BYTES {
        return Err(format!("the name is longer than {MAX_ITEM_NAME_BYTES} bytes"));
    }
    let name = if keep_names { plain } else { data.canonical_name(&plain).unwrap_or(plain) };
    validate(&name, true).map_err(|e| format!("`{name}` is not a valid glyph name: {e}"))?;
    Ok(Wanted { name, code_points: Vec::new() })
}

/// The code point a range endpoint stands for.
fn endpoint(data: &GlyphData, text: &str) -> Result<u32, String> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (None, _) => return Err("a range needs an item on both sides of the colon".into()),
        (Some(c), None) => return Ok(u32::from(c)),
        _ => {}
    }
    if let Some(cp) = typed_code_point(text) {
        return Ok(cp);
    }
    if text.len() > MAX_ITEM_NAME_BYTES {
        return Err(format!("a range endpoint is longer than {MAX_ITEM_NAME_BYTES} bytes"));
    }
    let name = data.canonical_name(text).unwrap_or_else(|| text.to_string());
    data.lookup(&name, &[]).unicode.map(|u| u.value).ok_or_else(|| format!("`{text}` has no code point, so it cannot end a range"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> GlyphData {
        GlyphData::new().unwrap()
    }

    fn names(r: &Resolved) -> Vec<&str> {
        r.glyphs.iter().map(|w| w.name.as_str()).collect()
    }

    #[test]
    fn items_split_at_spaces_tabs_and_line_breaks() {
        let items = parse("A  ä\tuni00E4\nu1F600 a:z x+acutecomb=xacute beh-ar.medi").unwrap();
        assert_eq!(
            items,
            [
                Item::Character('A'),
                Item::Character('ä'),
                Item::CodePointName("uni00E4", 0xE4),
                Item::CodePointName("u1F600", 0x1F600),
                Item::Range("a", "z"),
                Item::Recipe("x+acutecomb=xacute"),
                Item::Name("beh-ar.medi"),
            ]
        );
        assert!(parse("").unwrap().is_empty());
    }

    #[test]
    fn every_item_kind_resolves() {
        let d = data();
        let r = resolve(&d, &parse("Ccedilla ä uni00E4 dotlessi uni0218:uni021B myGlyph x+y=z 1abc 1xyz").unwrap(), false).unwrap();
        let found =
            ["Ccedilla", "adieresis", "idotless", "Scommaaccent", "scommaaccent", "Tcommaaccent", "tcommaaccent", "myGlyph", "doubleparentabovecomb"];
        assert_eq!(names(&r), found);
        assert_eq!(r.glyphs.first().map(|w| w.code_points.clone()), Some(vec![0xC7]));
        assert!(r.glyphs.iter().any(|w| w.name == "myGlyph" && w.code_points.is_empty()));
        let reasons: Vec<&str> = r.skipped.iter().map(|s| s.item.as_str()).collect();
        assert_eq!(reasons, ["x+y=z", "1xyz"]);
        // Named endpoints: the code points between alpha and omega, unassigned ones left out.
        let greek = resolve(&d, &parse("alpha:omega").unwrap(), false).unwrap();
        assert_eq!(greek.glyphs.first().map(|w| w.name.as_str()), Some("alpha"));
        assert_eq!(greek.glyphs.last().map(|w| w.name.as_str()), Some("omega"));
        assert_eq!(greek.glyphs.len(), 25, "U+03B1 to U+03C9 with final sigma");
    }

    #[test]
    fn letters_typed_with_marks_and_sums_give_one_glyph_each() {
        let d = data();
        let glyphs = |text: &str| -> Vec<String> {
            let r = resolve(&d, &parse(text).unwrap(), false).unwrap();
            assert!(r.skipped.is_empty(), "{text}: {:?}", r.skipped);
            r.glyphs.into_iter().map(|w| w.name).collect()
        };
        for (text, want) in [
            ("a\u{30D}", "a_verticallineabovecomb"),
            // One with a character of its own stays that character, also with a mark more.
            ("e\u{301}", "eacute"),
            ("a\u{323}\u{30D}", "adotbelow_verticallineabovecomb"),
            ("\u{25CC}\u{30D}", "verticallineabovecomb"),
            ("a+acutecomb", "aacute"),
            ("a+verticallineabovecomb", "a_verticallineabovecomb"),
            ("=a+030D", "a_verticallineabovecomb"),
            ("a+uni030D", "a_verticallineabovecomb"),
            ("a+030d", "a_verticallineabovecomb"),
            ("a+uni030d", "a_verticallineabovecomb"),
            ("a+\u{30D}", "a_verticallineabovecomb"),
            ("a.sc+acutecomb", "aacute.sc"),
            ("f+b", "f_b"),
            ("lam-ar+meem-ar", "lam_meem-ar"),
            ("U+1E55", "pacute"),
            ("=", "equal"),
        ] {
            assert_eq!(glyphs(text), [want], "{text}");
        }
        assert_eq!(glyphs("la\u{30D}h"), ["l", "a_verticallineabovecomb", "h"]);
        let named = Sum { parts: vec!["a".into(), "verticallineabovecomb".into()], target: Some("a.poj".into()) };
        assert_eq!(sum(&d, "a+uni030d=a.poj"), Ok(named.clone()));
        assert_eq!(sum(&d, "a\u{30D}=a.poj"), Ok(named));
        let long = vec!["a"; MAX_PARTS + 1].join("+");
        for bad in ["a+", "+a", "a+b=", "a=b=c", "a=b+c", "a.sc+b", "a+b\u{e9}", "a+U+030D", "a+u+030d", long.as_str()] {
            let r = resolve(&d, &parse(bad).unwrap(), false).unwrap();
            assert!(r.glyphs.is_empty() && r.skipped.len() == 1 && !r.skipped.iter().any(|s| s.reason.contains("\\u")), "{bad}: {r:?}");
        }
    }

    #[test]
    fn custom_naming_keeps_typed_names() {
        let d = data();
        let r = resolve(&d, &parse("uni00E4 dotlessi ä").unwrap(), true).unwrap();
        assert_eq!(names(&r), ["uni00E4", "dotlessi"], "ä gives uni00E4 again, added once");
        assert_eq!(r.glyphs.first().map(|w| w.code_points.clone()), Some(vec![0xE4]));
    }

    #[test]
    fn ranges_are_capped() {
        let d = data();
        // Plane 14 spans exactly the cap; only its assigned code points become glyphs.
        let r = resolve(&d, &parse("uE0000:uEFFFF").unwrap(), false).unwrap();
        assert!(!r.glyphs.is_empty() && r.glyphs.len() < 1000, "{}", r.glyphs.len());
        assert!(matches!(resolve(&d, &parse("uE0000:uF0000").unwrap(), false), Err(Error::TooLarge { .. })));
        assert!(matches!(resolve(&d, &parse("uni0000:u10FFFF").unwrap(), false), Err(Error::TooLarge { .. })));
        let back = resolve(&d, &parse("z:a").unwrap(), false).unwrap();
        assert!(back.glyphs.is_empty() && back.skipped.len() == 1);
        let open = resolve(&d, &parse("a: :b myGlyph:z").unwrap(), false).unwrap();
        assert_eq!(open.skipped.len(), 3, "{:?}", open.skipped);
    }

    #[test]
    fn hostile_text_is_an_error() {
        assert!(matches!(parse(&"a ".repeat(500_000)), Err(Error::TooLarge { .. })));
        assert!(matches!(parse(&"a ".repeat(MAX_ITEMS + 1)), Err(Error::TooLarge { .. })));
        assert_eq!(parse(&"a ".repeat(MAX_ITEMS)).map(|i| i.len()), Ok(MAX_ITEMS));
        let d = data();
        let long = "x".repeat(10_000);
        let r = resolve(&d, &parse(&long).unwrap(), false).unwrap();
        assert!(r.glyphs.is_empty() && r.skipped.len() == 1);
    }
}
