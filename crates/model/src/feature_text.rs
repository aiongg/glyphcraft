//! The model's feature data as one `features.fea` text, as glyphsLib 6.15.0 writes it
//! (`builder/features.py`, Apache-2.0; see `NOTICE`). `glyphcraft_io_ufo::features` documents the
//! layout and reads it back; the compiler compares a UFO master's own file against it
//! ([`UFO_FEATURES`]).

use std::iter::Peekable;
use std::str::Chars;

use crate::{DEFAULT_LANGUAGE, Features, Localized, Snippet, language_id};

/// The key, in a UFO master's kept data, of `[default master's features.fea, its own]`, written
/// when the two files differed as read; `false` stands for no file.
pub const UFO_FEATURES: &str = "features.fea";

/// glyphsLib's name for a prefix the text gives no name.
pub const ANONYMOUS: &str = "<anonymous>";
/// The line glyphsLib adds to a manual `kern` feature, where the automatic code goes.
pub const KERN_MARKER: &str = "# Automatic Code";

/// Whether the features are a text kept as written: one unnamed prefix and nothing else.
pub fn is_kept_text(f: &Features) -> bool {
    match (f.prefixes.as_slice(), f.classes.is_empty(), f.features.is_empty()) {
        ([p], true, true) => p.name.is_empty() && !p.automatic && !p.disabled && p.notes.is_empty() && p.labels.is_empty(),
        _ => false,
    }
}

/// Code behind `# disabled`, each line commented out, as glyphsLib writes a disabled feature's.
fn commented_out(code: &str) -> String {
    let mut out = String::from("# disabled\n");
    out.push_str(&code.lines().map(|l| format!("#{l}")).collect::<Vec<_>>().join("\n"));
    out
}

fn automatic(on: bool) -> &'static str {
    if on { "# automatic\n" } else { "" }
}

/// A label's text as a `name` record's string: `\` and `"` escaped.
fn escape(s: &str) -> String {
    s.replace('\\', "\\005c").replace('"', "\\0022")
}

/// The `name` record glyphsLib writes for a label, or `None` for a label it leaves out (no text,
/// or a language without a Windows language id).
pub fn label_record(l: &Localized) -> Option<String> {
    if l.value.is_empty() {
        return None;
    }
    if l.language == DEFAULT_LANGUAGE {
        return Some(format!("  name \"{}\";", escape(&l.value)));
    }
    let id = language_id(&l.language)?;
    Some(format!("  name 3 1 0x{id:X} \"{}\";", escape(&l.value)))
}

/// Most words and marks of a feature's code that are read for its name. A name stands first in a feature, and panels look
/// for it as they are drawn.
const NAME_PIECES: usize = 1_000;

/// The name a stylistic set or a character variant gives itself in its own code: `featureNames { … };`, or the
/// `FeatUILabelNameID { … };` of `cvParameters`. Of the names for Windows the English one, else the first. A name in an
/// included file is not seen.
pub fn written_name(code: &str) -> Option<String> {
    // Most code names nothing, and is not read further.
    if !code.contains("featureNames") && !code.contains("FeatUILabelNameID") {
        return None;
    }
    let mut chars = code.chars().peekable();
    let mut tokens = std::iter::from_fn(move || token(&mut chars)).take(NAME_PIECES);
    while let Some(found) = tokens.next() {
        if matches!(&found, Token::Word(w) if w == "featureNames" || w == "FeatUILabelNameID")
            && tokens.next() == Some(Token::Open)
            && let Some(name) = chosen(&mut tokens)
        {
            return Some(name);
        }
    }
    None
}

#[derive(PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Open,
    Close,
    End,
}

/// The next piece of feature code, comments left out.
fn token(chars: &mut Peekable<Chars<'_>>) -> Option<Token> {
    loop {
        let c = chars.next()?;
        return Some(match c {
            '#' => {
                chars.by_ref().find(|c| *c == '\n');
                continue;
            }
            c if c.is_whitespace() => continue,
            '"' => Token::Text(chars.by_ref().take_while(|c| *c != '"').collect()),
            '{' => Token::Open,
            '}' => Token::Close,
            ';' => Token::End,
            c => {
                let mut word = String::from(c);
                while let Some(c) = chars.next_if(|c| !c.is_whitespace() && !"{};\"#".contains(*c)) {
                    word.push(c);
                }
                Token::Word(word)
            }
        });
    }
}

/// The name to show of the `name` statements of a block, read up to its end.
fn chosen(tokens: impl Iterator<Item = Token>) -> Option<String> {
    let (mut other, mut text) = (None, None);
    // Platform, encoding and language, where the statement gives them.
    let mut ids: Vec<u32> = Vec::new();
    for found in tokens {
        match found {
            Token::Word(word) if word == "name" => ids.clear(),
            Token::Word(word) if ids.len() < 3 => ids.extend(number(&word)),
            Token::Text(raw) => text = Some(unescaped(&raw)),
            Token::End => {
                let windows = ids.first().is_none_or(|platform| *platform == 3);
                if let Some(name) = text.take().filter(|name: &String| windows && !name.trim().is_empty()) {
                    if ids.get(2).is_none_or(|language| *language == 0x409) {
                        return Some(name);
                    }
                    other.get_or_insert(name);
                }
                ids.clear();
            }
            Token::Close => break,
            Token::Word(_) | Token::Open => {}
        }
    }
    other
}

/// A number of a `name` statement: decimal, or hexadecimal after `0x`.
fn number(word: &str) -> Option<u32> {
    match word.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

/// A Windows `name` string as text: `\` and four hex digits are one UTF-16 unit, the reverse of [`escape`].
fn unescaped(raw: &str) -> String {
    let mut units = Vec::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let escaped = rest.strip_prefix('\\').and_then(|r| Some((u16::from_str_radix(r.get(..4)?, 16).ok()?, r.get(4..)?)));
        if let Some((unit, after)) = escaped {
            units.push(unit);
            rest = after;
        } else {
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            rest = rest.get(c.len_utf8()..).unwrap_or_default();
        }
    }
    String::from_utf16_lossy(&units)
}

/// The `featureNames` block that the notes of a feature without labels give, as lines, and the
/// notes without it. Files of format version 2 keep a stylistic set's name there: a whole
/// `featureNames { … };` block, else a first line `Name: …` (glyphsLib's `builder/features.py`;
/// fontc reads the second form).
pub fn noted_names(notes: &str) -> (Vec<String>, String) {
    let block = notes.find("featureNames {").and_then(|start| {
        let len = notes.get(start..)?.rfind("};")?;
        let end = start.saturating_add(len).saturating_add(2);
        Some((notes.get(start..end)?, notes.get(..start)?, notes.get(end..)?))
    });
    if let Some((block, before, after)) = block {
        return (block.lines().map(str::to_string).collect(), format!("{before}{after}").trim().to_string());
    }
    let (first, rest) = notes.split_once('\n').unwrap_or((notes, ""));
    let name = first.strip_prefix("Name:").map_or("", str::trim);
    if name.is_empty() {
        return (Vec::new(), notes.to_string());
    }
    (vec!["featureNames {".into(), format!("  name \"{}\";", escape(name)), "};".into()], rest.trim().to_string())
}

fn write_feature(f: &Snippet) -> String {
    let mut lines = vec![format!("feature {} {{", f.name)];
    let (noted, rest) = if f.labels.is_empty() { noted_names(&f.notes) } else { (Vec::new(), f.notes.clone()) };
    if !rest.is_empty() {
        lines.push("# notes:".into());
        lines.extend(rest.lines().map(|l| format!("# {l}")));
    }
    let names: Vec<String> = f.labels.iter().filter_map(label_record).collect();
    if !names.is_empty() {
        lines.push("featureNames {".into());
        lines.extend(names);
        lines.push("};".into());
    }
    lines.extend(noted);
    if f.automatic {
        lines.push("# automatic".into());
    }
    if f.disabled {
        lines.push("# disabled".into());
        lines.extend(f.code.lines().map(|l| format!("#{l}")));
    } else {
        lines.push(f.code.clone());
    }
    if f.name == "kern" && !f.automatic && !f.code.contains(KERN_MARKER) {
        lines.push(format!("{KERN_MARKER}\n"));
    }
    lines.push(format!("}} {};", f.name));
    lines.join("\n")
}

/// The features as one `features.fea` text.
pub fn write(f: &Features) -> String {
    if is_kept_text(f) {
        return f.prefixes.first().map(|p| p.code.clone()).unwrap_or_default();
    }
    let classes: Vec<String> = f
        .classes
        .iter()
        .map(|c| {
            let at = if c.name.starts_with('@') { "" } else { "@" };
            let definition = format!("{at}{} = [ {}\n];", c.name, c.code);
            format!("{}{}", automatic(c.automatic), if c.disabled { commented_out(&definition) } else { definition })
        })
        .collect();
    let prefixes: Vec<String> = f
        .prefixes
        .iter()
        .map(|p| {
            // A disabled prefix always names itself, so that it reads back as one.
            let name = if p.name == ANONYMOUS && !p.disabled { String::new() } else { format!("# Prefix: {}\n", p.name) };
            format!("{name}{}{}", automatic(p.automatic), if p.disabled { commented_out(&p.code) } else { p.code.clone() })
        })
        .collect();
    let features: Vec<String> = f.features.iter().map(write_feature).collect();
    let parts: Vec<String> = [classes, prefixes, features].into_iter().map(|p| p.join("\n\n")).filter(|p| !p.is_empty()).collect();
    let text = parts.join("\n\n") + "\n";
    if text.trim().is_empty() { String::new() } else { text }
}

#[cfg(test)]
mod tests {
    use super::{NAME_PIECES, written_name};

    #[test]
    fn a_name_written_in_the_code_is_read() {
        let cases = [
            ("featureNames { name \"Disambiguation\"; };\nsub l by l.ss02;", Some("Disambiguation")),
            ("cvParameters { FeatUILabelNameID { name \"Open four\"; }; };", Some("Open four")),
            ("featureNames {\n  name 3 1 0x407 \"Ziffern\";\n  name 3 1 0x409 \"Figures\";\n};", Some("Figures")),
            ("featureNames { name 3 1 1031 \"Ziffern\"; };", Some("Ziffern")),
            ("featureNames { name 1 0 0 \"Mac only\"; };", None),
            ("featureNames { name \"\\0022a\\0022 \\005c \\00e9\"; };", Some("\"a\" \\ é")),
            ("# featureNames { name \"Old\"; };\nsub a by a.ss01;", None),
            ("# don't use cvParameters here\nsub one by one.cv01;", None),
            ("featureNames { name \"\"; };", None),
            ("featureNames { name \"Cut off", None),
            ("featureNames", None),
            ("featureNames { name 1 0 0 \"Mac only\"; };\nfeatureNames { name \"Second\"; };", Some("Second")),
        ];
        for (code, name) in cases {
            assert_eq!(written_name(code).as_deref(), name, "{code}");
        }
        let late = "sub a by b;\n".repeat(NAME_PIECES) + "featureNames { name \"Late\"; };";
        assert_eq!(written_name(&late), None);
    }
}
