//! A catalog in a language nobody speaks: every text accented, about a third longer and in brackets. What shows without
//! brackets in the window is not translatable yet, and a message without them has no template.

use craft::i18n::{Direction, catalog::escape, direction, plural_forms};

use super::Entry;
use super::sources::Context;

/// How much longer a text gets: many languages need a third more room than English.
const LONGER: f64 = 0.35;

/// Stands at the start of every text of a language written from the right, which then runs from there.
const FROM_THE_RIGHT: &str = "نص ";

/// The catalog of the test language under the code `code`, with as many plural forms as that language has.
pub fn catalog(entries: &[Entry], code: &str) -> String {
    let forms = plural_forms(code);
    let rtl = direction(code) == Direction::Rtl;
    let mut out = format!("# A test language under the code {code}, made by cargo xtask i18n-report.\n@id\tlanguage.name\t[Test {code}]\n");
    for entry in entries {
        let shown = match &entry.context {
            Context::Plural | Context::MessagePlural => {
                let (one, many) = entry.source.split_once('|').unwrap_or((&entry.source, &entry.source));
                // The first form is the singular where a language has two; the forms of the others are told apart by a number.
                let form = |at: usize| marked(if at == 0 && forms == 2 { one } else { many }, rtl, (forms > 1).then_some(at));
                (0..forms).map(form).collect::<Vec<_>>().join("|")
            }
            Context::Plain(_) | Context::Message => marked(&entry.source, rtl, None),
        };
        out.push_str(&format!("{}\t{}\t{}\n", entry.context.column(), escape(&entry.source), escape(&shown)));
    }
    out
}

/// `text` in the test language. Placeholders and what stands in backticks stay as they are, and a final "…" stays last.
pub fn marked(text: &str, rtl: bool, form: Option<usize>) -> String {
    let (body, end) = text.strip_suffix('…').map_or((text, ""), |body| (body, "…"));
    let mut out = String::from("[");
    let mut due = 0.0;
    if rtl {
        out.push_str(FROM_THE_RIGHT);
        due -= FROM_THE_RIGHT.chars().count() as f64;
    }
    let mut until = None;
    for c in body.chars() {
        if until.is_some() || c == '{' || c == '`' {
            out.push(c);
            until = match until {
                None => Some(if c == '{' { '}' } else { '`' }),
                Some(end) if end == c => None,
                still => still,
            };
            continue;
        }
        let accented = accented(c);
        out.push(accented);
        if c.is_alphabetic() {
            due += LONGER;
        }
        if due >= 1.0 && "aeiouAEIOU".contains(c) {
            out.extend(accented.to_lowercase());
            due -= 1.0;
        }
    }
    // A text with few vowels gets the rest at its end.
    out.extend(std::iter::repeat_n('~', due.round().max(0.0) as usize));
    if let Some(form) = form {
        out.extend("¹²³⁴⁵⁶".chars().nth(form));
    }
    out.push(']');
    out.push_str(end);
    out
}

fn accented(c: char) -> char {
    const PLAIN: &str = "aceginorsuyzACEGINORSUYZ";
    const ACCENTED: &str = "åçéĝïñöŕšüýžÅÇÉĜÏÑÖŔŠÜÝŽ";
    PLAIN.chars().position(|plain| plain == c).and_then(|at| ACCENTED.chars().nth(at)).unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n_report::sources::Kind;

    #[test]
    fn a_text_gets_longer_and_keeps_its_values() {
        for (text, shown) in
            [("Save", "[Šåvéé]"), ("Export…", "[Éxpööŕt~]…"), ("run `path.makeArc` on {name}", "[ŕüñ `path.makeArc` ööñ {name}~]"), ("", "[]")]
        {
            assert_eq!(marked(text, false, None), shown);
        }
        assert_eq!(marked("Save", true, Some(1)), "[نص Šåvé²]");
    }

    /// craft takes every row, for a language with one plural form, with two and with six.
    #[test]
    fn every_row_is_a_good_one() {
        let entry = |context: Context, source: &str| Entry { kind: Kind::Message, context, source: source.into(), places: Vec::new(), old: false };
        let entries = [
            entry(Context::Plain(String::new()), "Two\nlines\tand a \\"),
            entry(Context::Plain("menu".into()), "Open…"),
            entry(Context::Plural, "{n} glyph|{n} glyphs"),
            entry(Context::Message, "give {{x, y}}, not `{value}`"),
            entry(Context::MessagePlural, "{n} glyph of {font}|{n} glyphs of {font}"),
        ];
        for code in ["ja", "de", "ar"] {
            let text = catalog(&entries, code);
            let (rows, problems) = craft::i18n::catalog::parse(&text, plural_forms(code));
            assert_eq!((rows.len(), problems), (entries.len() + 1, Vec::new()), "{code}");
        }
    }
}
