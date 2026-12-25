//! The names of a character variant (cv01 to cv99), kept where the feature file syntax keeps them: in the
//! `cvParameters` block of the feature's code. Rows: `font.features.setVariantName`, `fea.cvParameters`.
//!
//! A variant has a name, a sample text and a name for each of its forms, each in several languages. The names of the
//! forms count by their place: the second `ParamUILabelNameID` group names the second form. A form before a named one
//! that has no name of its own holds a space, which [`read`] reports as no name.
//!
//! [`set`] changes one record and leaves the rest of the code as it stands, the tooltip, the characters and Macintosh
//! records included. [`kept`] carries the block over when Update writes the rules of an automatic feature anew.

use std::ops::Range;

use glyphcraft_model::feature_text::label_record;
use glyphcraft_model::{DEFAULT_LANGUAGE, Extra, LANGUAGES, Localized, language_id};

use crate::glyph_refs::{Kind, Tok, text, tokenize};

/// Most forms of one variant that have names.
pub const MAX_FORMS: usize = 99;
/// The word that opens the block.
const BLOCK: &str = "cvParameters";
/// What a form holds that has no name but stands before one that has.
const UNNAMED: &str = " ";
/// The Windows language a record without numbers stands for, and one that gives the platform alone.
const ENGLISH: u32 = 0x0409;
const WINDOWS: u32 = 3;

/// Whether `tag` is a character variant, cv01 to cv99.
pub fn is_variant(tag: &str) -> bool {
    tag.strip_prefix("cv").is_some_and(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()) && n != "00")
}

/// Which of a variant's texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// What programs call the variant.
    Name,
    /// The text programs may show it with.
    Sample,
    /// The name of one form, the first is 0.
    Form(usize),
}

/// One text in one language: `dflt` or an OpenType language tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub language: String,
    pub text: String,
}

/// What the block of a variant says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantNames {
    pub name: Vec<Name>,
    pub sample: Vec<Name>,
    /// Per form, its names; a form without one has none.
    pub forms: Vec<Vec<Name>>,
}

impl VariantNames {
    /// The names of `field`.
    pub fn of(&self, field: Field) -> &[Name] {
        match field {
            Field::Name => &self.name,
            Field::Sample => &self.sample,
            Field::Form(at) => self.forms.get(at).map_or(&[], Vec::as_slice),
        }
    }
}

/// Why the block could not be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The code has a block that does not close or has no `{`.
    Unreadable,
    /// A form past [`MAX_FORMS`].
    TooManyForms,
    /// A language that the name table has no id for.
    Language,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unreadable => f.write_str("the cvParameters block of the code can't be read: change it in the code"),
            Refusal::TooManyForms => write!(f, "at most {MAX_FORMS} forms of one variant have names"),
            Refusal::Language => write!(f, "the language is \"{DEFAULT_LANGUAGE}\" or an OpenType language tag such as \"DEU\""),
        }
    }
}

/// The groups of a block, in the order the syntax asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Name,
    Tooltip,
    Sample,
    Form,
    Character,
}

impl Part {
    fn of(word: &str) -> Option<Part> {
        match word {
            "FeatUILabelNameID" => Some(Part::Name),
            "FeatUITooltipTextNameID" => Some(Part::Tooltip),
            "SampleTextNameID" => Some(Part::Sample),
            "ParamUILabelNameID" => Some(Part::Form),
            "Character" => Some(Part::Character),
            _ => None,
        }
    }

    fn keyword(self) -> &'static str {
        match self {
            Part::Name => "FeatUILabelNameID",
            Part::Tooltip => "FeatUITooltipTextNameID",
            Part::Sample => "SampleTextNameID",
            Part::Form => "ParamUILabelNameID",
            Part::Character => "Character",
        }
    }
}

/// One `name …;` statement.
struct Record {
    span: Range<usize>,
    /// `None` for a record of another platform or of a language without a tag.
    language: Option<String>,
    text: String,
}

/// One statement of the block.
struct Group {
    part: Part,
    span: Range<usize>,
    /// Where its `}` stands; a `Character` has none.
    close: usize,
    records: Vec<Record>,
}

struct Block {
    span: Range<usize>,
    /// Where its `}` stands.
    close: usize,
    groups: Vec<Group>,
}

/// The names the code of a variant gives. A block that can't be read gives none.
pub fn read(code: &str) -> VariantNames {
    let mut out = VariantNames::default();
    let Ok(Some(block)) = parse(code) else { return out };
    // Of a group given twice the first counts.
    let (mut name, mut sample) = (None, None);
    for group in &block.groups {
        let names: Vec<Name> = group
            .records
            .iter()
            .filter(|r| !r.text.trim().is_empty())
            .filter_map(|r| Some(Name { language: r.language.clone()?, text: r.text.clone() }))
            .collect();
        match group.part {
            Part::Name => {
                name.get_or_insert(names);
            }
            Part::Sample => {
                sample.get_or_insert(names);
            }
            Part::Form if out.forms.len() < MAX_FORMS => out.forms.push(names),
            _ => {}
        }
    }
    out.name = name.unwrap_or_default();
    out.sample = sample.unwrap_or_default();
    out
}

/// `code` with the text of `field` in `language` set to `new`; an empty one takes it out.
pub fn set(code: &str, field: Field, language: &str, new: &str) -> Result<String, Refusal> {
    if language != DEFAULT_LANGUAGE && language_id(language).is_none() {
        return Err(Refusal::Language);
    }
    if matches!(field, Field::Form(at) if at >= MAX_FORMS) {
        return Err(Refusal::TooManyForms);
    }
    let new = if new.trim().is_empty() { "" } else { new };
    let block = parse(code)?;
    if new.is_empty() {
        return Ok(match block {
            Some(block) => without(code, &block, field, language),
            None => code.to_string(),
        });
    }
    let record = record(language, new)?;
    let Some(block) = block else {
        let (part, before) = match field {
            Field::Name => (Part::Name, 0),
            Field::Sample => (Part::Sample, 0),
            Field::Form(at) => (Part::Form, at),
        };
        let mut groups = unnamed(before)?;
        groups.push_str(&group_text(part, &record));
        return Ok(format!("{BLOCK} {{\n{groups}}};\n{code}"));
    };
    let part = match field {
        Field::Name => Part::Name,
        Field::Sample => Part::Sample,
        Field::Form(_) => Part::Form,
    };
    let nth = if let Field::Form(at) = field { at } else { 0 };
    let mut same = block.groups.iter().filter(|g| g.part == part);
    let there = same.clone().count();
    if let Some(group) = same.nth(nth) {
        // The record of the language, or the space that stood for a name.
        let at = group
            .records
            .iter()
            .position(|r| r.language.as_deref() == Some(language))
            .or_else(|| group.records.iter().position(|r| r.language.is_some() && r.text.trim().is_empty()));
        return Ok(match at.and_then(|at| group.records.get(at)) {
            Some(old) => splice(code, old.span.clone(), &record),
            None => line_before(code, group.close, &format!("    {record}")),
        });
    }
    let mut groups = unnamed(nth.saturating_sub(there))?;
    groups.push_str(&group_text(part, &record));
    let at = block.groups.iter().find(|g| g.part > part).map_or(block.close, |g| g.span.start);
    Ok(line_before(code, at, groups.trim_end_matches('\n')))
}

/// The block of `code`, from its first word to its `;`.
pub fn block(code: &str) -> Option<&str> {
    let block = parse(code).ok().flatten()?;
    code.get(block.span)
}

/// `code` without its block.
pub fn without_block(code: &str) -> String {
    match parse(code) {
        Ok(Some(block)) => cut(code, block.span),
        _ => code.to_string(),
    }
}

/// The code Update writes, `new`, with the block that `old` holds in front of it.
pub fn kept(old: &str, new: &str) -> String {
    match block(old) {
        Some(names) if block(new).is_none() => format!("{names}\n{new}"),
        _ => new.to_string(),
    }
}

/// The `name` statement for `text` in `language`.
fn record(language: &str, text: &str) -> Result<String, Refusal> {
    let label = Localized { language: language.to_string(), value: text.to_string(), extra: Extra::default() };
    label_record(&label).map(|line| line.trim_start().to_string()).ok_or(Refusal::Language)
}

fn group_text(part: Part, record: &str) -> String {
    format!("  {} {{\n    {record}\n  }};\n", part.keyword())
}

/// `count` forms without a name.
fn unnamed(count: usize) -> Result<String, Refusal> {
    let space = record(DEFAULT_LANGUAGE, UNNAMED)?;
    Ok(group_text(Part::Form, &space).repeat(count.min(MAX_FORMS)))
}

/// `code` without the text of `field` in `language`. A group and a block that hold nothing any more go too.
fn without(code: &str, block: &Block, field: Field, language: &str) -> String {
    let (part, nth) = match field {
        Field::Name => (Part::Name, 0),
        Field::Sample => (Part::Sample, 0),
        Field::Form(at) => (Part::Form, at),
    };
    let Some(group) = block.groups.iter().filter(|g| g.part == part).nth(nth) else { return code.to_string() };
    let of_language = |r: &&Record| r.language.as_deref() == Some(language);
    if !group.records.iter().any(|r| of_language(&r)) {
        return code.to_string();
    }
    // What the group still says once the language is gone.
    let says = |g: &Group| g.records.iter().any(|r| r.language.is_none() || !r.text.trim().is_empty());
    let stays = group.records.iter().filter(|r| !of_language(r)).any(|r| r.language.is_none() || !r.text.trim().is_empty());
    if stays {
        let mut out = code.to_string();
        for r in group.records.iter().rev().filter(of_language) {
            out = cut(&out, r.span.clone());
        }
        return out;
    }
    if part == Part::Form {
        let forms: Vec<&Group> = block.groups.iter().filter(|g| g.part == Part::Form).collect();
        // Behind a named form, so the place stays: the next one keeps its number.
        if forms.iter().skip(nth + 1).any(|g| says(g)) {
            let mut out = code.to_string();
            let mine: Vec<&Record> = group.records.iter().filter(of_language).collect();
            let space = record(DEFAULT_LANGUAGE, UNNAMED).unwrap_or_default();
            for (at, r) in mine.iter().enumerate().rev() {
                out = if at == 0 { splice(&out, r.span.clone(), &space) } else { cut(&out, r.span.clone()) };
            }
            return out;
        }
    }
    // The group goes, and with a form those before it that only held its place.
    let mut gone: Vec<&Group> = vec![group];
    if part == Part::Form {
        let before: Vec<&Group> = block.groups.iter().filter(|g| g.part == Part::Form).take(nth).collect();
        gone.extend(before.into_iter().rev().take_while(|g| !says(g)));
    }
    let left = block.groups.iter().any(|g| !gone.iter().any(|x| x.span == g.span));
    if !left {
        return cut(code, block.span.clone());
    }
    gone.sort_by_key(|g| std::cmp::Reverse(g.span.start));
    let mut out = code.to_string();
    for g in gone {
        out = cut(&out, g.span.clone());
    }
    out
}

/// `code` with `range` replaced by `new`.
fn splice(code: &str, range: Range<usize>, new: &str) -> String {
    let head = code.get(..range.start).unwrap_or_default();
    let tail = code.get(range.end..).unwrap_or_default();
    format!("{head}{new}{tail}")
}

/// `code` without `range`, and without its lines where nothing else stands on them.
fn cut(code: &str, range: Range<usize>) -> String {
    let start = code.get(..range.start).and_then(|head| head.rfind('\n')).map_or(0, |at| at + 1);
    let end = code.get(range.end..).and_then(|tail| tail.find('\n')).map_or(code.len(), |at| range.end + at + 1);
    let blank = |r: Range<usize>| code.get(r).is_some_and(|s| s.trim().is_empty());
    if blank(start..range.start) && blank(range.end..end) { splice(code, start..end, "") } else { splice(code, range, "") }
}

/// `code` with `lines` on lines of their own before the `}` or the word at `at`.
fn line_before(code: &str, at: usize, lines: &str) -> String {
    let start = code.get(..at).and_then(|head| head.rfind('\n')).map_or(0, |n| n + 1);
    if code.get(start..at).is_some_and(|s| s.trim().is_empty()) {
        splice(code, start..start, &format!("{lines}\n"))
    } else {
        splice(code, at..at, &format!("\n{lines}\n"))
    }
}

/// The first `cvParameters` block that stands in no other block; `None` without one.
fn parse(code: &str) -> Result<Option<Block>, Refusal> {
    let toks = tokenize(code);
    let punct = |i: usize, c: u8| toks.get(i).is_some_and(|t| t.kind == Kind::Punct(c));
    let word = |i: usize| toks.get(i).filter(|t| t.kind == Kind::Word).map(|t| text(code, t));
    let mut depth = 0usize;
    let mut first = None;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            Kind::Punct(b'{') => depth += 1,
            Kind::Punct(b'}') => depth = depth.saturating_sub(1),
            Kind::Word if depth == 0 && text(code, t) == BLOCK => {
                first = Some(i);
                break;
            }
            _ => {}
        }
    }
    let Some(first) = first else { return Ok(None) };
    if !punct(first + 1, b'{') {
        return Err(Refusal::Unreadable);
    }
    let start = toks.get(first).map_or(0, |t| t.start);
    // A statement ends at its `;`. A brace before it means a `;` or a `}` is missing.
    let statement_end = |from: usize| {
        let end = (from..toks.len()).find(|&k| punct(k, b';') || punct(k, b'{') || punct(k, b'}'));
        end.filter(|&k| punct(k, b';')).ok_or(Refusal::Unreadable)
    };
    let mut groups = Vec::new();
    let mut i = first + 2;
    loop {
        let t = toks.get(i).ok_or(Refusal::Unreadable)?;
        if punct(i, b'}') {
            let end = toks.get(i + 1).filter(|_| punct(i + 1, b';')).map_or(t.end, |semi| semi.end);
            return Ok(Some(Block { span: start..end, close: t.start, groups }));
        }
        if punct(i, b';') {
            i += 1;
            continue;
        }
        // Anything else means the block was not closed and runs into what follows.
        let part = word(i).and_then(Part::of).ok_or(Refusal::Unreadable)?;
        if part != Part::Character && punct(i + 1, b'{') {
            let mut records = Vec::new();
            let mut j = i + 2;
            while !punct(j, b'}') {
                if !punct(j, b';') && word(j) != Some("name") {
                    return Err(Refusal::Unreadable);
                }
                let end = statement_end(j)?;
                let statement = toks.get(j..=end).ok_or(Refusal::Unreadable)?;
                if word(j) == Some("name") {
                    records.extend(as_record(code, statement));
                }
                j = end + 1;
            }
            let close = toks.get(j).ok_or(Refusal::Unreadable)?;
            let next = if punct(j + 1, b';') { j + 1 } else { j };
            let end = toks.get(next).map_or(close.end, |t| t.end);
            groups.push(Group { part, span: t.start..end, close: close.start, records });
            i = next + 1;
        } else {
            let end = statement_end(i)?;
            let stop = toks.get(end).map_or(t.end, |semi| semi.end);
            groups.push(Group { part, span: t.start..stop, close: stop, records: Vec::new() });
            i = end + 1;
        }
    }
}

/// The record of `name [platform [encoding language]] "text";`.
fn as_record(code: &str, statement: &[Tok]) -> Option<Record> {
    let (first, last) = (statement.first()?, statement.last()?);
    let string = statement.iter().find(|t| t.kind == Kind::Str)?;
    let numbers: Vec<u32> = statement.iter().skip(1).filter(|t| t.kind == Kind::Word).filter_map(|t| number(text(code, t))).collect();
    let platform = numbers.first().copied().unwrap_or(WINDOWS);
    let raw = text(code, string);
    let raw = raw.strip_prefix('"').unwrap_or(raw);
    let raw = raw.strip_suffix('"').unwrap_or(raw);
    let language = if numbers.is_empty() {
        Some(DEFAULT_LANGUAGE.to_string())
    } else if platform == WINDOWS {
        let id = numbers.get(2).copied().unwrap_or(ENGLISH);
        LANGUAGES.iter().find(|(_, of)| u32::from(*of) == id).map(|(tag, _)| (*tag).to_string())
    } else {
        None
    };
    let text = if platform == WINDOWS { unescaped(raw) } else { raw.to_string() };
    Some(Record { span: first.start..last.end, language, text })
}

/// A number as feature code writes it: decimal, `0x…` hexadecimal, or octal with a leading 0.
fn number(word: &str) -> Option<u32> {
    if let Some(hex) = word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else if word.len() > 1 && word.starts_with('0') {
        u32::from_str_radix(word, 8).ok()
    } else {
        word.parse().ok()
    }
}

/// The text of a Windows name string: `\XXXX` is a UTF-16 unit.
fn unescaped(raw: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let escaped = rest.strip_prefix('\\').and_then(|r| r.get(..4)).filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()));
        match escaped.and_then(|hex| u16::from_str_radix(hex, 16).ok()) {
            Some(unit) => {
                units.push(unit);
                rest = rest.get(5..).unwrap_or_default();
            }
            None => {
                let mut two = [0; 2];
                units.extend_from_slice(c.encode_utf16(&mut two));
                rest = rest.get(c.len_utf8()..).unwrap_or_default();
            }
        }
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(language: &str, text: &str) -> Name {
        Name { language: language.into(), text: text.into() }
    }

    #[test]
    fn names_go_into_the_block_in_the_order_the_syntax_asks_for_and_read_back() {
        let rules = "sub a by a.cv01;\n";
        let code = set(rules, Field::Form(1), "dflt", "Open").unwrap();
        let code = set(&code, Field::Sample, "dflt", "a \"quoted\" \\ a").unwrap();
        let code = set(&code, Field::Name, "dflt", "Round a").unwrap();
        let code = set(&code, Field::Name, "DEU", "Rundes a").unwrap();
        let names = read(&code);
        assert_eq!(names.name, [one("dflt", "Round a"), one("DEU", "Rundes a")]);
        assert_eq!(names.sample, [one("dflt", "a \"quoted\" \\ a")]);
        assert_eq!(names.forms, [vec![], vec![one("dflt", "Open")]], "the first form keeps its place");
        let at = |word: &str| code.find(word).unwrap();
        assert!(at("FeatUILabelNameID") < at("SampleTextNameID") && at("SampleTextNameID") < at("ParamUILabelNameID"), "{code}");
        assert!(code.starts_with("cvParameters {") && code.ends_with(rules), "{code}");
    }

    #[test]
    fn taking_the_names_out_leaves_the_rules_as_they_were() {
        let rules = "sub a by a.cv01;\n";
        let mut code = set(rules, Field::Name, "dflt", "Round a").unwrap();
        code = set(&code, Field::Form(0), "dflt", "Round").unwrap();
        code = set(&code, Field::Form(1), "dflt", "Open").unwrap();
        code = set(&code, Field::Form(0), "dflt", "").unwrap();
        assert_eq!(read(&code).forms, [vec![], vec![one("dflt", "Open")]]);
        code = set(&code, Field::Form(1), "dflt", " ").unwrap();
        assert!(read(&code).forms.is_empty(), "{code}");
        assert_eq!(set(&code, Field::Name, "dflt", "").unwrap(), rules);
    }

    #[test]
    fn a_block_written_by_hand_keeps_what_is_not_changed() {
        let code = "cvParameters {\n  FeatUILabelNameID { name \"Old\"; name 1 \"Mac\"; };\n  Character 0x61;\n};\nsub a by a.cv01;\n";
        let code = set(code, Field::Name, "dflt", "New").unwrap();
        let code = set(&code, Field::Sample, "dflt", "aa").unwrap();
        assert!(code.contains("name 1 \"Mac\";") && code.contains("Character 0x61;") && !code.contains("Old"), "{code}");
        assert!(code.find("SampleTextNameID").unwrap() < code.find("Character").unwrap(), "{code}");
        assert_eq!(read(&code).name, [one("dflt", "New")]);
    }

    #[test]
    fn update_carries_the_block_over_once() {
        let old = set("sub a by a.cv01;\n", Field::Name, "dflt", "Round a").unwrap();
        let new = "sub a by a.cv01;\nsub b by b.cv01;\n";
        let merged = kept(&old, new);
        assert_eq!(read(&merged).name, [one("dflt", "Round a")]);
        assert!(merged.ends_with(new));
        assert_eq!(kept(&merged, new), merged);
        assert_eq!(kept("sub a by a.cv01;\n", new), new);
    }

    #[test]
    fn a_broken_block_is_refused_not_doubled() {
        assert_eq!(set("cvParameters { FeatUILabelNameID {", Field::Name, "dflt", "x"), Err(Refusal::Unreadable));
        // The block or a name is not closed: what follows are rules, and no name may take them along.
        for code in [
            "cvParameters {\n  FeatUILabelNameID { name \"A\"; };\nlookup x { sub a by b; } x;\n",
            "cvParameters {\n  FeatUILabelNameID { name \"A\" };\n};\nsub a by b;\n",
            "cvParameters {\nsub a by b;\n};\n",
        ] {
            assert_eq!(set(code, Field::Name, "dflt", ""), Err(Refusal::Unreadable), "{code}");
            assert_eq!(block(code), None, "{code}");
        }
        let twice = "cvParameters { FeatUILabelNameID { name \"A\"; }; FeatUILabelNameID { name \"B\"; }; };";
        assert_eq!(read(twice).name, [one("dflt", "A")]);
        assert_eq!(set("", Field::Name, "Klingon", "x"), Err(Refusal::Language));
        assert_eq!(set("", Field::Form(MAX_FORMS), "dflt", "x"), Err(Refusal::TooManyForms));
        assert!(is_variant("cv01") && is_variant("cv99") && !is_variant("cv00") && !is_variant("cv1") && !is_variant("ss01"));
    }
}
