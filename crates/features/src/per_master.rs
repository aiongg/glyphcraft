//! Feature files that differ between the UFO masters of a designspace.
//!
//! Rows: `compile.featureCompilation`, `compile.instanceLayoutInterpolation`.
//!
//! The font's feature code is the default source's. A master whose `features.fea` differed keeps
//! its own file ([`UFO_FEATURES`]), which counts for as long as the font's code is the one read
//! beside it.
//!
//! - A static build of that master compiles its file ([`master_code`]).
//! - A variable font has one feature file. [`merge`] compares the masters' files token by token,
//!   without comments and white space. Where they differ only in the numbers of value records,
//!   anchors and ligature carets, each such number becomes a variable value with one number per
//!   master. Any other difference leaves the code of the variable font's origin, with a warning.
//!   The origin has a file of its own when it is not the font's default source: the italic one of
//!   a font with a discrete italic axis.

use std::collections::BTreeMap;

use glyphcraft_model::feature_text::{UFO_FEATURES, write};
use glyphcraft_model::{Family, Features, Font, Master, Snippet};
use glyphcraft_plist::Value;

use crate::var_layout::VarLayout;

/// The feature code of one master.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterCode<'a> {
    /// The font's.
    Shared,
    /// Its own file; empty when its source has none.
    Own(&'a str),
    /// It has its own file, but the font's code is no longer the one read beside it.
    Outdated,
}

/// The feature code `master` of `font` compiles.
pub fn master_code<'a>(font: &Font, master: &'a Master) -> MasterCode<'a> {
    let kept = master.extra.get(Family::Ufo, UFO_FEATURES).and_then(Value::as_array).map(|a| a.items.as_slice());
    let Some([theirs, own]) = kept else { return MasterCode::Shared };
    // As the UFO writer decides which text the master's file gets back.
    let text = write(&font.features);
    let current = (!text.is_empty() || !font.features.is_empty()).then_some(text);
    if theirs.as_str() != current.as_deref() {
        return MasterCode::Outdated;
    }
    MasterCode::Own(own.as_str().unwrap_or_default())
}

/// Makes `own` the file `master` keeps ([`MasterCode::Own`]) and `features` the font's code read
/// beside it. A master without a file of its own stays without one.
pub(crate) fn set_own(master: &mut Master, features: &Features, own: &str) {
    let Some(Value::Array(mut pair)) = master.extra.get(Family::Ufo, UFO_FEATURES).cloned() else { return };
    let [theirs, kept] = pair.items.as_mut_slice() else { return };
    let text = write(features);
    *theirs = if text.is_empty() && features.is_empty() { Value::Bool(false) } else { Value::String(text.into()) };
    if kept.as_str().is_some() {
        *kept = Value::String(own.into());
    }
    master.extra.insert(Family::Ufo, UFO_FEATURES, Value::Array(pair));
}

/// The warning for a master whose own file is [`MasterCode::Outdated`].
pub fn outdated_warning(font: &Font, master: &Master) -> String {
    format!("feature code: it has changed since the designspace was read, so the features.fea of master `{}` is not used", font.master_label(master))
}

/// A feature file as the model's feature data: the text kept as written.
pub fn features_of(code: &str) -> Features {
    if code.is_empty() {
        return Features::default();
    }
    Features { prefixes: vec![Snippet { code: code.to_string(), ..Default::default() }], ..Default::default() }
}

/// What [`merge`] makes of the masters' files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    /// The variable font's feature code; `None` to compile the font's own.
    pub code: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    text: &'a str,
    start: usize,
    line: usize,
}

fn is_punctuation(c: char) -> bool {
    matches!(c, ';' | ',' | '{' | '}' | '[' | ']' | '<' | '>' | '(' | ')' | '\'' | '=')
}

/// The tokens of a feature file: punctuation, strings and words. Comments and white space are
/// left out.
fn tokens(code: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut line = 1usize;
    let mut chars = code.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let first_line = line;
        let mut end = start.saturating_add(c.len_utf8());
        if c == '\n' {
            line = line.saturating_add(1);
            continue;
        } else if c.is_whitespace() {
            continue;
        } else if c == '#' {
            while chars.next_if(|&(_, c)| c != '\n').is_some() {}
            continue;
        } else if c == '"' {
            for (at, c) in chars.by_ref() {
                end = at.saturating_add(c.len_utf8());
                if c == '\n' {
                    line = line.saturating_add(1);
                } else if c == '"' {
                    break;
                }
            }
        } else if !is_punctuation(c) {
            while let Some((at, c)) = chars.next_if(|&(_, c)| !(c.is_whitespace() || is_punctuation(c) || c == '#' || c == '"')) {
                end = at.saturating_add(c.len_utf8());
            }
        }
        out.push(Token { text: code.get(start..end).unwrap_or_default(), start, line: first_line });
    }
    out
}

/// A value record, anchor or caret number.
fn number(text: &str) -> Option<i32> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Statement {
    /// `pos` and `valueRecordDef`: value records and anchors.
    Values,
    /// `markClass`: an anchor.
    MarkClass,
    /// `LigatureCaretByPos`.
    Carets,
    Other,
}

#[derive(Clone, Copy)]
enum Angle {
    Opened,
    Record,
    /// The numbers read so far; the two coordinates come first.
    Anchor(u8),
    Other,
}

/// For each token, whether it is a number that may vary between masters.
fn variable_positions(tokens: &[Token<'_>]) -> Vec<bool> {
    let mut statement: Option<Statement> = None;
    let mut angles: Vec<Angle> = Vec::new();
    let mut parentheses = 0usize;
    let mut out = Vec::with_capacity(tokens.len());
    for t in tokens {
        let mut varies = false;
        match t.text {
            ";" | "{" | "}" => {
                statement = None;
                angles.clear();
                parentheses = 0;
            }
            "<" => angles.push(Angle::Opened),
            ">" => {
                angles.pop();
            }
            "(" => parentheses = parentheses.saturating_add(1),
            ")" => parentheses = parentheses.saturating_sub(1),
            word => {
                let kind = *statement.get_or_insert(match word {
                    "pos" | "position" | "enum" | "enumerate" | "valueRecordDef" => Statement::Values,
                    "markClass" => Statement::MarkClass,
                    "LigatureCaretByPos" => Statement::Carets,
                    _ => Statement::Other,
                });
                let numeric = number(word).is_some();
                if let Some(angle @ Angle::Opened) = angles.last_mut() {
                    *angle = match word {
                        "anchor" => Angle::Anchor(0),
                        _ if numeric => Angle::Record,
                        _ => Angle::Other,
                    };
                }
                if numeric && parentheses == 0 {
                    varies = match (kind, angles.last_mut()) {
                        (Statement::Values | Statement::Carets, None) | (Statement::Values, Some(Angle::Record)) => true,
                        (Statement::Values | Statement::MarkClass, Some(Angle::Anchor(seen))) => {
                            *seen = seen.saturating_add(1);
                            *seen <= 2
                        }
                        _ => false,
                    };
                } else if word == "contourpoint"
                    && let Some(Angle::Anchor(seen)) = angles.last_mut()
                {
                    *seen = 2;
                }
            }
        }
        out.push(varies);
    }
    out
}

/// The token positions at which `own` holds another number than `base`, or the line of `own`
/// with the first difference of another kind.
fn differences(base: &[Token<'_>], varies: &[bool], own: &[Token<'_>]) -> Result<Vec<(usize, i32)>, usize> {
    let mut out = Vec::new();
    for (i, (b, o)) in base.iter().zip(own).enumerate() {
        if b.text == o.text {
            continue;
        }
        match (number(b.text), number(o.text), varies.get(i).copied()) {
            (Some(x), Some(y), _) if x == y => {}
            (Some(_), Some(y), Some(true)) => out.push((i, y)),
            _ => return Err(o.line),
        }
    }
    if base.len() != own.len() {
        let extra = own.get(base.len()).or_else(|| own.last());
        return Err(extra.map_or(1, |t| t.line));
    }
    Ok(out)
}

/// A place, the master there and the code of its own file; `None` for one that uses the font's.
type Placed<'a> = (&'a [f64], &'a Master, Option<&'a str>);

/// The variable font's feature code from the files of the masters of `layout`, whose first is the
/// origin. A master made of a UFO layer has no file of its own and takes no part in the values; nor
/// does one that gives the font only its glyphs ([`Font::gives_only_glyphs`]).
pub fn merge(font: &Font, layout: &VarLayout) -> Merged {
    let mut merged = Merged::default();
    // One master per location, with its own code where it has some.
    let mut masters: Vec<Placed> = Vec::new();
    // The origin's own code, which the others are compared with in place of the font's.
    let mut own_base: Option<&str> = None;
    for (i, m) in layout.masters().iter().enumerate() {
        let Ok(master) = font.master(&m.id) else { continue };
        let only_glyphs = master.extra.get(Family::Designspace, "layer").is_some() || i > 0 && font.gives_only_glyphs(master);
        if only_glyphs || masters.iter().any(|(at, ..)| *at == m.location.as_slice()) {
            continue;
        }
        let own = match master_code(font, master) {
            MasterCode::Own(code) => Some(code),
            MasterCode::Outdated => {
                merged.warnings.push(outdated_warning(font, master));
                None
            }
            MasterCode::Shared => None,
        };
        if i == 0 {
            own_base = own;
        }
        masters.push((&m.location, master, own));
    }
    if masters.iter().all(|(.., own)| own.is_none()) {
        return merged;
    }
    merged.code = own_base.map(str::to_string);

    let limit = glyphcraft_fea::Limits::default().text_bytes;
    let shared = write(&font.features);
    let base_code = own_base.unwrap_or(&shared);
    if base_code.len() > limit {
        return merged;
    }
    let base = tokens(base_code);
    let varies = variable_positions(&base);
    // Per differing token, each master's number where it is not the origin's.
    let mut changed: BTreeMap<usize, BTreeMap<usize, i32>> = BTreeMap::new();
    let mut refused = false;
    for (slot, (_, master, own)) in masters.iter().enumerate() {
        let code = own.unwrap_or(&shared);
        if code == base_code {
            continue;
        }
        let found = if code.len() > limit { Err(1) } else { differences(&base, &varies, &tokens(code)) };
        match found {
            Ok(found) => {
                for (token, value) in found {
                    changed.entry(token).or_default().insert(slot, value);
                }
            }
            Err(line) => {
                refused = true;
                merged.warnings.push(format!(
                    "feature code: the features.fea of master `{}` differs from the default source's at line {line} in more than the numbers of value records, anchors and carets, so the variable font uses the default source's code",
                    font.master_label(master)
                ));
            }
        }
    }
    if refused || changed.is_empty() {
        return merged;
    }

    let unit = layout.unit();
    let locations: Vec<String> = masters
        .iter()
        .map(|(at, ..)| {
            layout.axes().iter().zip(*at).map(|(tag, v)| format!("{}={v}{unit}", tag.to_string().trim_end())).collect::<Vec<_>>().join(",")
        })
        .collect();
    let mut code = String::with_capacity(base_code.len());
    let mut copied = 0usize;
    for (token, values) in changed {
        let Some(t) = base.get(token) else { continue };
        let Some(default) = number(t.text) else { continue };
        code.push_str(base_code.get(copied..t.start).unwrap_or_default());
        let each: Vec<String> = locations.iter().enumerate().map(|(slot, at)| format!("{at}:{}", values.get(&slot).unwrap_or(&default))).collect();
        code.push('(');
        code.push_str(&each.join(" "));
        code.push(')');
        copied = t.start.saturating_add(t.text.len());
        if code.len() > limit {
            merged.warnings.push(
                "feature code: the masters' numbers make the variable feature code too long, so the variable font uses the default source's code"
                    .into(),
            );
            return merged;
        }
    }
    code.push_str(base_code.get(copied..).unwrap_or_default());
    merged.code = Some(code);
    merged
}

#[cfg(test)]
#[path = "per_master_tests.rs"]
mod tests;
