//! Number value and glyph property tokens, replaced by text before compiling (M8.5;
//! `docs/spec/12-feature-code.md` § 3).
//!
//! Rows: `token.kinds`, `token.expansionTiming`, `token.numberValue.*`, `token.glyphProperty.*`,
//! `kerning.kernCodeTokens`, and the data of `font.features.evaluateToken`.
//!
//! `$name`, `${name * 2 + 10}`, `${glyph:width}`, `${glyph:anchors.top.x / 2}` are evaluated
//! against a [`TargetValues`]; predicate tokens `$[…]` go to [`crate::tokens_predicate`].
//! In the variable font, a token in a `pos` statement, an anchor or value record, or a table
//! field that can vary takes its value at every master ([`Place`]).
//!
//! Arithmetic: `+ - * /`, `*` and `/` first, parentheses, decimal and negative literals;
//! results rounded half away from zero; division by zero, a number that is not finite or a
//! result beyond ±[`MAX_TOKEN_VALUE`] is an error at the token.
//!
//! Reading the code:
//! - A `$` starts a token everywhere except in a comment (`#` to the end of the line) and in a
//!   double-quoted string. A `$` that starts no token is an error.
//! - `$name`: letters, digits and `_`. `${…}` closes at the first `}` and may not cross a line,
//!   a `{`, a `;` or another `$`. `$[…]` closes at the first `]` outside quotes and may not
//!   cross a `;`.
//! - Inside `${glyph:…}` the text after the first `:` is an expression whose names are glyph
//!   properties (`width`, `LSB`, `RSB`, `TSB`, `BSB`, `anchors.<name>.x` and `.y`) or, failing
//!   that, number values. Any name may come anywhere in an expression; literals may come first.
//! - Every error is reported at its token; expansion goes on to report the others, up to
//!   [`MAX_DIAGNOSTICS`].

use std::collections::HashMap;
use std::ops::Range;

use glyphcraft_fea::{Diagnostic, Severity};

use crate::source_map::{EntryKind, OffsetMap};
use glyphcraft_glyphquery::predicate::Predicate;

use crate::fea_variable::FeatureAxes;
use crate::target::{GlyphMetric, Target};
use crate::{MAX_ENTRY_BYTES, TargetValues};

/// Most tokens in one entry.
pub const MAX_TOKENS: usize = 100_000;
/// Most bytes of one token's expression.
pub const MAX_EXPRESSION_BYTES: usize = 4_096;
/// Largest magnitude a number token may give: font units fit 16 bits.
pub const MAX_TOKEN_VALUE: f64 = 32_767.0;
/// Deepest nesting of parentheses and signs in one expression.
pub const MAX_EXPRESSION_DEPTH: usize = 64;
/// Most bytes the expanded code of one entry may hold: the assembled text of one target.
pub const MAX_EXPANDED_BYTES: usize = 16 << 20;
/// Most glyph tests the predicate tokens of one entry may make together: each distinct
/// predicate tests every glyph of the target once.
pub const MAX_PREDICATE_WORK: usize = 50_000_000;
/// Most diagnostics one expansion reports.
pub const MAX_DIAGNOSTICS: usize = 1_000;

/// What one token evaluates to.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenValue {
    /// A number or property token, rounded.
    Number(i32),
    /// A predicate token: the glyphs it selects, in the font's order.
    Glyphs(Vec<String>),
}

/// `code`, the stored code of an entry of `kind`, with every token replaced by its value, and
/// the map back to `code`. Diagnostics have no file; their spans are in `code` (the token's
/// range).
pub fn expand(code: &str, values: &dyn TargetValues, kind: EntryKind) -> Result<(String, OffsetMap), Vec<Diagnostic>> {
    if code.len() > MAX_ENTRY_BYTES {
        return Err(vec![error(0..0, format!("the feature code is longer than {MAX_ENTRY_BYTES} bytes"))]);
    }
    let scanned = scan(code, MAX_TOKENS);
    if scanned.tokens.is_empty() && scanned.beyond.is_none() {
        return Ok((code.to_string(), OffsetMap::identity()));
    }

    let mut errors = Vec::new();
    if let Some(at) = scanned.beyond {
        errors.push(error(at..at.saturating_add(1), format!("the code has more than {MAX_TOKENS} tokens")));
    }
    let mut evaluator = Evaluator::new(values, Some(kind));
    let mut out = String::with_capacity(code.len());
    let mut map = OffsetMap::identity();
    let mut copied = 0;
    for (n, token) in scanned.tokens.iter().enumerate() {
        if errors.len() >= MAX_DIAGNOSTICS {
            break;
        }
        let place = scanned.places.get(n).copied().flatten();
        let text = match evaluator.text(code, token, place) {
            Ok(text) => text,
            Err(message) => {
                errors.push(error(token.range.clone(), message));
                continue;
            }
        };
        if !errors.is_empty() {
            continue;
        }
        let before = code.get(copied..token.range.start).unwrap_or_default();
        if out.len().saturating_add(before.len()).saturating_add(text.len()) > MAX_EXPANDED_BYTES {
            errors.push(error(token.range.clone(), format!("the expanded code is longer than {MAX_EXPANDED_BYTES} bytes")));
            break;
        }
        copy(&mut out, &mut map, before, copied);
        let start = out.len();
        out.push_str(&text);
        if !text.is_empty() {
            map.push(start..out.len(), token.range.clone());
        }
        copied = token.range.end;
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let rest = code.get(copied..).unwrap_or_default();
    if out.len().saturating_add(rest.len()) > MAX_EXPANDED_BYTES {
        return Err(vec![error(copied..code.len(), format!("the expanded code is longer than {MAX_EXPANDED_BYTES} bytes"))]);
    }
    copy(&mut out, &mut map, rest, copied);
    Ok((out, map))
}

/// Evaluates one token's text (`$name`, `${…}`, `$[…]`), for Option-click and
/// `font.features.evaluateToken`. The error is a message for the user.
pub fn evaluate(token: &str, values: &dyn TargetValues) -> Result<TokenValue, String> {
    let text = token.trim();
    if text.len() > MAX_EXPRESSION_BYTES.saturating_add(3) {
        return Err(format!("the token is longer than {MAX_EXPRESSION_BYTES} bytes"));
    }
    let scanned = scan(text, 2);
    let [one] = scanned.tokens.as_slice() else {
        return Err(format!("`{text}` is not one token"));
    };
    if one.range != (0..text.len()) {
        return Err(format!("`{text}` is not one token"));
    }
    let mut evaluator = Evaluator::new(values, None);
    match &one.body {
        Body::Predicate(inner) => evaluator.predicate(text, inner.clone()).map(TokenValue::Glyphs),
        _ => evaluator.number(text, one).map(TokenValue::Number),
    }
}

/// The glyph a property token's text (`${glyph:…}`) names.
pub fn token_glyph(token: &str) -> Option<&str> {
    let inner = token.trim().strip_prefix("${")?.strip_suffix('}')?;
    inner.split_once(':').map(|(glyph, _)| glyph.trim()).filter(|glyph| !glyph.is_empty())
}

/// The byte ranges of the tokens in `code`, in order, at most [`MAX_TOKENS`] (syntax colouring,
/// the token under the pointer).
pub fn token_ranges(code: &str) -> Vec<Range<usize>> {
    scan(code, MAX_TOKENS).tokens.into_iter().map(|t| t.range).collect()
}

/// What a name inside a token stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TokenName {
    /// The glyph of `${glyph:…}`.
    Glyph,
    /// A number value, in `$name` or an expression. `beside_glyph`: in a `${glyph:…}` token, where
    /// a property of the same name comes first.
    Number { beside_glyph: bool },
    /// The class of a predicate's `class(Name)`.
    Class,
}

/// The names the tokens of `code` read, with their byte ranges, in code order; and the offset of
/// the first token past [`MAX_TOKENS`], from which nothing was read. Tokens that cannot be
/// expanded give no names.
pub(crate) fn token_names(code: &str) -> (Vec<(TokenName, Range<usize>)>, Option<usize>) {
    let scanned = scan(code, MAX_TOKENS);
    let mut out = Vec::new();
    for token in &scanned.tokens {
        match &token.body {
            Body::Name(name) => out.push((TokenName::Number { beside_glyph: false }, name.clone())),
            Body::Expression(inner) => {
                let text = code.get(inner.clone()).unwrap_or_default();
                let (glyph, expression) = text.split_once(':').map_or((None, text), |(g, e)| (Some(g), e));
                if let Some(glyph) = glyph {
                    let name = glyph.trim();
                    let start = inner.start + (glyph.len() - glyph.trim_start().len());
                    if !name.is_empty() {
                        out.push((TokenName::Glyph, start..start + name.len()));
                    }
                }
                let base = inner.end - expression.len();
                for (at, item) in lex_at(expression).unwrap_or_default() {
                    let Item::Name(name) = item else { continue };
                    let property = glyph.is_some() && GlyphMetric::from_name(name).is_some();
                    if !property && !name.contains('.') {
                        out.push((TokenName::Number { beside_glyph: glyph.is_some() }, base + at..base + at + name.len()));
                    }
                }
            }
            Body::Predicate(inner) => {
                let text = code.get(inner.clone()).unwrap_or_default();
                let classes = crate::tokens_predicate::class_names(text);
                out.extend(classes.into_iter().map(|r| (TokenName::Class, inner.start + r.start..inner.start + r.end)));
            }
            Body::Broken(_) => {}
        }
    }
    (out, scanned.beyond)
}

/// The end of the token whose `$` is at `start`.
pub(crate) fn token_end(code: &str, start: usize) -> usize {
    scan_token(code, start).range.end
}

/// Whether the token starting at byte `at` of `code` stands inside class brackets.
#[cfg(test)]
pub(crate) fn token_in_brackets(code: &str, at: usize) -> bool {
    scan(code, MAX_TOKENS).tokens.iter().any(|t| t.range.start == at && t.in_brackets)
}

fn error(span: Range<usize>, message: impl Into<String>) -> Diagnostic {
    Diagnostic::at(String::new(), span, Severity::Error, message)
}

/// Appends `text`, copied from `input_start` of the input, and records it byte for byte.
fn copy(out: &mut String, map: &mut OffsetMap, text: &str, input_start: usize) {
    if text.is_empty() {
        return;
    }
    let start = out.len();
    out.push_str(text);
    map.push(start..out.len(), input_start..input_start.saturating_add(text.len()));
}

// ---------------------------------------------------------------------------------------------
// Finding the tokens
// ---------------------------------------------------------------------------------------------

/// What a token holds, as ranges of the scanned text.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Body {
    /// `$name`: the name.
    Name(Range<usize>),
    /// `${…}`: the text between the braces.
    Expression(Range<usize>),
    /// `$[…]`: the text between the brackets.
    Predicate(Range<usize>),
    /// A `$` that starts no complete token, with the message.
    Broken(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Token {
    range: Range<usize>,
    body: Body,
    /// Whether the token stands inside class brackets, for where predicate tokens may stand.
    in_brackets: bool,
}

struct Scanned {
    tokens: Vec<Token>,
    /// Per token: where it stands, when its value may vary there.
    places: Vec<Option<Place>>,
    /// The offset of the first token past the limit.
    beyond: Option<usize>,
}

fn scan(code: &str, limit: usize) -> Scanned {
    let b = code.as_bytes();
    let mut tokens = Vec::new();
    let mut beyond = None;
    let mut places = Vec::new();
    // Brackets outside comments, quoted text and tokens.
    let mut depth = 0usize;
    // Where the current statement starts, what kind it is once known, and the parentheses open
    // in it.
    let mut statement = 0;
    let mut statement_place = None;
    let mut parens = 0usize;
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        match c {
            b';' | b'{' | b'}' => {
                statement = i.saturating_add(1);
                statement_place = None;
                parens = 0;
                i = i.saturating_add(1);
            }
            b'(' => {
                parens = parens.saturating_add(1);
                i = i.saturating_add(1);
            }
            b')' => {
                parens = parens.saturating_sub(1);
                i = i.saturating_add(1);
            }
            b'[' => {
                depth = depth.saturating_add(1);
                i = i.saturating_add(1);
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i = i.saturating_add(1);
            }
            b'#' => i = find(b, i, is_line_end).unwrap_or(b.len()),
            b'"' => i = find(b, i.saturating_add(1), |c| c == b'"').map_or(b.len(), |e| e.saturating_add(1)),
            b'$' => {
                if tokens.len() >= limit {
                    beyond = Some(i);
                    break;
                }
                let mut token = scan_token(code, i);
                token.in_brackets = depth > 0;
                let here = *statement_place.get_or_insert_with(|| statement_kind(b, statement, i));
                // Only a whole value can become a variable one: not a part of one already written
                // in parentheses, nor one side of the reference's `value (axis:coord) value`.
                // A bare name in a metric statement stays as written either way.
                places.push(here.filter(|&p| {
                    let name = p == Place::Metric && matches!(token.body, Body::Name(_));
                    name || (parens == 0 && !(p == Place::Metric && beside_alternative(b, &token.range)))
                }));
                i = token.range.end.max(i.saturating_add(1));
                tokens.push(token);
            }
            _ => i = i.saturating_add(1),
        }
    }
    Scanned { tokens, places, beyond }
}

/// Where a token stands whose value may vary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// A metric the feature compiler reads as it may vary ([`METRIC_STATEMENTS`]).
    Metric,
    /// A field of a `table` block that can vary ([`VARIABLE_TABLE_STATEMENTS`]): it takes a
    /// variable value in parentheses, not a number value's name.
    TableField,
}

/// The statements whose numbers the feature compiler reads as metrics that may vary: `pos`
/// rules and the anchors and value records they use.
const METRIC_STATEMENTS: [&[u8]; 7] = [b"pos", b"position", b"enum", b"enumerate", b"markClass", b"anchorDef", b"valueRecordDef"];

/// The `table` block statements whose values vary in a font file: the `hhea`, `vhea` and `OS/2`
/// fields with an `MVAR` tag, ligature carets, `BASE` coordinates and `vmtx` values.
const VARIABLE_TABLE_STATEMENTS: [&[u8]; 30] = [
    b"CaretOffset",
    b"CaretSlopeRise",
    b"CaretSlopeRun",
    b"VertTypoAscender",
    b"VertTypoDescender",
    b"VertTypoLineGap",
    b"TypoAscender",
    b"TypoDescender",
    b"TypoLineGap",
    b"winAscent",
    b"winDescent",
    b"XHeight",
    b"CapHeight",
    b"SubscriptXSize",
    b"SubscriptXOffset",
    b"SubscriptYSize",
    b"SubscriptYOffset",
    b"SuperscriptXSize",
    b"SuperscriptXOffset",
    b"SuperscriptYSize",
    b"SuperscriptYOffset",
    b"StrikeoutSize",
    b"StrikeoutPosition",
    b"LigatureCaretByPos",
    b"VertOriginY",
    b"VertAdvanceY",
    b"HorizAxis.BaseScriptList",
    b"VertAxis.BaseScriptList",
    b"HorizAxis.MinMax",
    b"VertAxis.MinMax",
];

/// The kind of the statement starting at `from` (white space and comments first) and running
/// past `to`, by its first word.
fn statement_kind(b: &[u8], from: usize, to: usize) -> Option<Place> {
    let mut i = from;
    while i < to {
        match b.get(i) {
            Some(c) if c.is_ascii_whitespace() => i = i.saturating_add(1),
            Some(b'#') => i = find(b, i, is_line_end).unwrap_or(to),
            _ => break,
        }
    }
    let start = i.min(to);
    let end = find(b, start, |c| !(c.is_ascii_alphanumeric() || c == b'.')).unwrap_or(b.len()).min(to);
    let word = b.get(start..end)?;
    if METRIC_STATEMENTS.contains(&word) { Some(Place::Metric) } else { VARIABLE_TABLE_STATEMENTS.contains(&word).then_some(Place::TableField) }
}

/// Whether the text at `range` is followed by a parenthesised location without `=`
/// (`(wght:700)`, which gives another value of it) or follows one (which makes it that value).
fn beside_alternative(b: &[u8], range: &Range<usize>) -> bool {
    let location = |group: Option<&[u8]>| group.is_some_and(|g| !g.contains(&b'='));
    let after = b.get(range.end..).unwrap_or_default().trim_ascii_start();
    let next = after.strip_prefix(b"(").and_then(|rest| {
        let rest = rest.get(..rest.len().min(MAX_EXPRESSION_BYTES)).unwrap_or_default();
        rest.iter().position(|&c| c == b')').and_then(|end| rest.get(..end))
    });
    let before = b.get(..range.start).unwrap_or_default().trim_ascii_end();
    let previous = before.strip_suffix(b")").and_then(|rest| {
        let rest = rest.get(rest.len().saturating_sub(MAX_EXPRESSION_BYTES)..).unwrap_or_default();
        rest.iter().rposition(|&c| c == b'(').and_then(|open| rest.get(open..))
    });
    location(next) || location(previous)
}

/// The first offset at or after `from` whose byte satisfies `stop`.
fn find(b: &[u8], from: usize, stop: impl Fn(u8) -> bool) -> Option<usize> {
    b.get(from..)?.iter().position(|&c| stop(c)).map(|p| p.saturating_add(from))
}

/// A line feed or a carriage return: either ends a comment, as the feature compiler reads it.
pub(crate) fn is_line_end(c: u8) -> bool {
    matches!(c, b'\n' | b'\r')
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The token whose `$` is at `start`.
fn scan_token(code: &str, start: usize) -> Token {
    let b = code.as_bytes();
    let open = start.saturating_add(1);
    let inner = open.saturating_add(1);
    match b.get(open) {
        Some(b'{') => match find(b, inner, |c| matches!(c, b'}' | b'\n' | b'{' | b';' | b'$')) {
            Some(end) if b.get(end) == Some(&b'}') => {
                let body = if end - inner > MAX_EXPRESSION_BYTES {
                    Body::Broken("the token's expression is longer than 4096 bytes")
                } else {
                    Body::Expression(inner..end)
                };
                Token { in_brackets: false, range: start..end.saturating_add(1), body }
            }
            stop => Token { in_brackets: false, range: start..stop.unwrap_or(b.len()), body: Body::Broken("the token is not closed with `}`") },
        },
        Some(b'[') => {
            if let Some(len) = crate::tokens_predicate::token_len(code, start) {
                let end = start.saturating_add(len);
                let body = if len.saturating_sub(3) > MAX_EXPRESSION_BYTES {
                    Body::Broken("the token's predicate is longer than 4096 bytes")
                } else {
                    Body::Predicate(inner..end.saturating_sub(1))
                };
                return Token { in_brackets: false, range: start..end, body };
            }
            // Not closed: the token ends where the statement does.
            let mut quote = None;
            let mut j = inner;
            let stop = loop {
                let Some(&c) = b.get(j) else { break None };
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => quote = Some(c),
                    None if c == b']' || c == b';' => break Some(j),
                    None => {}
                }
                j = j.saturating_add(1);
            };
            match stop {
                Some(end) if b.get(end) == Some(&b']') => {
                    let body = if end - inner > MAX_EXPRESSION_BYTES {
                        Body::Broken("the token's predicate is longer than 4096 bytes")
                    } else {
                        Body::Predicate(inner..end)
                    };
                    Token { in_brackets: false, range: start..end.saturating_add(1), body }
                }
                stop => Token { in_brackets: false, range: start..stop.unwrap_or(b.len()), body: Body::Broken("the token is not closed with `]`") },
            }
        }
        _ => {
            let rest = code.get(open..).unwrap_or_default();
            let len = rest.char_indices().find(|&(_, c)| !is_name_char(c)).map_or(rest.len(), |(i, _)| i);
            if len == 0 {
                Token { in_brackets: false, range: start..open, body: Body::Broken("a `$` must start a token: `$name`, `${…}` or `$[…]`") }
            } else if len > MAX_EXPRESSION_BYTES {
                Token { in_brackets: false, range: start..open + len, body: Body::Broken("the token's name is longer than 4096 bytes") }
            } else {
                Token { in_brackets: false, range: start..open + len, body: Body::Name(open..open + len) }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Evaluating
// ---------------------------------------------------------------------------------------------

struct Evaluator<'v> {
    values: &'v dyn TargetValues,
    /// The text each distinct predicate expanded to.
    predicates: HashMap<String, Result<String, String>>,
    /// Glyph tests spent on predicates ([`MAX_PREDICATE_WORK`]).
    work: usize,
    /// The kind of entry the code is from, for where predicate tokens may stand; `None` for a
    /// token evaluated on its own.
    kind: Option<EntryKind>,
    /// For a variable font with more than one master: its axes and each master's number values.
    axes: Option<FeatureAxes>,
}

/// A target's values on one master.
struct AtMaster<'a> {
    inner: &'a dyn TargetValues,
    /// The master's place in [`FeatureAxes::masters`].
    master: usize,
    numbers: &'a [(String, f64)],
}

impl TargetValues for AtMaster<'_> {
    fn target(&self) -> &Target {
        self.inner.target()
    }

    fn number_value(&self, name: &str) -> Option<f64> {
        self.numbers.iter().find(|(n, _)| n == name).map(|(_, v)| if v.is_finite() { *v } else { 0.0 })
    }

    fn glyph_metric(&self, glyph: &str, metric: GlyphMetric) -> Option<f64> {
        self.inner.master_glyph_metric(self.master, glyph, metric)
    }

    fn anchor(&self, glyph: &str, anchor: &str) -> Option<(f64, f64)> {
        self.inner.master_anchor(self.master, glyph, anchor)
    }

    fn glyphs(&self) -> &[String] {
        self.inner.glyphs()
    }

    fn select(&self, predicate: &Predicate) -> Result<Vec<String>, String> {
        self.inner.select(predicate)
    }
}

impl<'v> Evaluator<'v> {
    fn new(values: &'v dyn TargetValues, kind: Option<EntryKind>) -> Self {
        let axes = values.target().is_variable().then(|| values.feature_axes()).filter(|a| a.masters.len() > 1);
        Self { values, predicates: HashMap::new(), work: 0, kind, axes }
    }

    /// The text `token` of `code` is replaced by; `place`: where it stands, when its value may
    /// vary there.
    fn text(&mut self, code: &str, token: &Token, place: Option<Place>) -> Result<String, String> {
        match &token.body {
            Body::Predicate(inner) => {
                if let Some(kind) = self.kind {
                    crate::tokens_predicate::check_placement(token.in_brackets, kind)?;
                }
                let key = code.get(inner.clone()).unwrap_or_default().trim();
                if let Some(done) = self.predicates.get(key) {
                    return done.clone();
                }
                let result = self.predicate(code, inner.clone()).map(|names| names.join(" "));
                self.predicates.insert(key.to_string(), result.clone());
                result
            }
            _ => {
                if let Some(text) = self.variable_text(code, token, place)? {
                    return Ok(text);
                }
                self.number(code, token).map(|v| v.to_string())
            }
        }
    }

    /// For the variable font, a number or property token at a [`Place`] whose value differs
    /// between masters (`token.numberValue.variable`): in a metric statement `$name` stays as
    /// written, for the feature compiler to resolve at every master, unless the compiler would not
    /// read it as a name (a keyword such as `mark`, or one that starts with a digit); anything else
    /// is evaluated at each master and written as a variable value in user coordinates. `None`:
    /// expand it to its value at the origin, as everywhere else.
    fn variable_text(&self, code: &str, token: &Token, place: Option<Place>) -> Result<Option<String>, String> {
        let (Some(axes), Some(place)) = (self.axes.as_ref(), place) else { return Ok(None) };
        if !matches!(token.body, Body::Name(_) | Body::Expression(_)) {
            return Ok(None);
        }
        let mut values = Vec::with_capacity(axes.masters.len());
        for (index, master) in axes.masters.iter().enumerate() {
            let at = AtMaster { inner: self.values, master: index, numbers: &master.numbers };
            let value = Evaluator::new(&at, self.kind).number(code, token).map_err(|e| format!("in master `{}`: {e}", master.name))?;
            values.push(value);
        }
        if values.windows(2).all(|w| w.first() == w.get(1)) {
            return Ok(None);
        }
        match (&token.body, place) {
            (Body::Name(name), Place::Metric) if is_compiler_name(code.get(name.clone()).unwrap_or_default()) => {
                Ok(Some(code.get(token.range.clone()).unwrap_or_default().to_string()))
            }
            _ => axes.master_scalar(&values),
        }
    }

    fn predicate(&mut self, code: &str, inner: Range<usize>) -> Result<Vec<String>, String> {
        self.work = self.work.saturating_add(self.values.glyphs().len().max(1));
        if self.work > MAX_PREDICATE_WORK {
            return Err(format!("the predicate tokens test more than {MAX_PREDICATE_WORK} glyphs together"));
        }
        let text = code.get(inner).unwrap_or_default();
        crate::tokens_predicate::glyphs(text, self.values)
    }

    /// The value of a number or property token.
    fn number(&self, code: &str, token: &Token) -> Result<i32, String> {
        let value = match &token.body {
            Body::Name(name) => {
                let name = code.get(name.clone()).unwrap_or_default();
                number_value(self.values, name)?
            }
            Body::Expression(inner) => {
                let text = code.get(inner.clone()).unwrap_or_default();
                match text.split_once(':') {
                    Some((glyph, expression)) => {
                        let glyph = glyph.trim();
                        if glyph.is_empty() {
                            return Err("a glyph property token needs a glyph name before `:`".into());
                        }
                        if expression.trim().is_empty() {
                            return Err(format!("the token needs a property of `{glyph}` after `:`"));
                        }
                        if self.values.glyph_metric(glyph, GlyphMetric::Width).is_none() {
                            return Err(format!("there is no glyph `{glyph}` with a layer for this target"));
                        }
                        calculate(expression, &Names { values: self.values, glyph: Some(glyph) })?
                    }
                    None => calculate(text, &Names { values: self.values, glyph: None })?,
                }
            }
            Body::Predicate(_) => return Err("a predicate token gives glyph names, not a number".into()),
            Body::Broken(message) => return Err((*message).into()),
        };
        round(value)
    }
}

/// Whether the feature compiler reads `$name` as a number value of that name.
fn is_compiler_name(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit()) && !crate::edit::is_keyword(name)
}

/// Rounds half away from zero and checks the range.
fn round(value: f64) -> Result<i32, String> {
    let r = value.round();
    if !r.is_finite() || r.abs() > MAX_TOKEN_VALUE {
        return Err(format!("the token's value {value} is beyond ±{MAX_TOKEN_VALUE}"));
    }
    Ok(r as i32)
}

fn number_value(values: &dyn TargetValues, name: &str) -> Result<f64, String> {
    match values.number_value(name) {
        Some(v) if v.is_finite() => Ok(v),
        Some(_) => Err(format!("the number value `{name}` is not a finite number")),
        None => Err(format!("the font has no number value `{name}`")),
    }
}

/// What the names of an expression read: number values, and in a property token the glyph's
/// properties first.
struct Names<'a> {
    values: &'a dyn TargetValues,
    glyph: Option<&'a str>,
}

impl Names<'_> {
    fn get(&self, name: &str) -> Result<f64, String> {
        if let Some(glyph) = self.glyph {
            if let Some(metric) = GlyphMetric::from_name(name) {
                return self
                    .values
                    .glyph_metric(glyph, metric)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("`{glyph}` has no outline in this target, so it has no {name}"));
            }
            if let Some(path) = name.strip_prefix("anchors.") {
                let Some((anchor, axis)) = path.rsplit_once('.').filter(|(a, axis)| !a.is_empty() && (*axis == "x" || *axis == "y")) else {
                    return Err(format!("`{name}` is not an anchor property: write `anchors.<name>.x` or `anchors.<name>.y`"));
                };
                let (x, y) = self
                    .values
                    .anchor(glyph, anchor)
                    .filter(|(x, y)| x.is_finite() && y.is_finite())
                    .ok_or_else(|| format!("`{glyph}` has no anchor `{anchor}` in this target"))?;
                return Ok(if axis == "x" { x } else { y });
            }
            if name.contains('.') || self.values.number_value(name).is_none() {
                return Err(format!("`{name}` is not a glyph property (width, LSB, RSB, TSB, BSB, anchors.<name>.x or .y) or a number value"));
            }
        }
        if name.contains('.') {
            return Err(format!("`{name}` is not a number value name"));
        }
        number_value(self.values, name)
    }
}

/// One item of an expression.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item<'a> {
    Number(f64),
    Name(&'a str),
    Op(char),
    Open,
    Close,
}

impl Item<'_> {
    fn describe(&self) -> String {
        match self {
            Item::Number(v) => format!("`{v}`"),
            Item::Name(n) => format!("`{n}`"),
            Item::Op(c) => format!("`{c}`"),
            Item::Open => "`(`".into(),
            Item::Close => "`)`".into(),
        }
    }
}

fn lex(text: &str) -> Result<Vec<Item<'_>>, String> {
    Ok(lex_at(text)?.into_iter().map(|(_, item)| item).collect())
}

/// The items of an expression with their byte offsets.
fn lex_at(text: &str) -> Result<Vec<(usize, Item<'_>)>, String> {
    let mut items = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '+' | '-' | '*' | '/' => items.push((i, Item::Op(c))),
            '(' => items.push((i, Item::Open)),
            ')' => items.push((i, Item::Close)),
            c if c.is_ascii_digit() || c == '.' => {
                let mut end = i + c.len_utf8();
                while let Some(&(j, d)) = chars.peek() {
                    if !(d.is_ascii_digit() || d == '.') {
                        break;
                    }
                    end = j + d.len_utf8();
                    chars.next();
                }
                let literal = text.get(i..end).unwrap_or_default();
                let v: f64 = literal.parse().map_err(|_| format!("`{literal}` is not a number"))?;
                if !v.is_finite() || v.abs() > f64::from(i32::MAX) {
                    return Err(format!("the number `{literal}` is too large"));
                }
                items.push((i, Item::Number(v)));
            }
            c if is_name_char(c) => {
                let mut end = i + c.len_utf8();
                while let Some(&(j, d)) = chars.peek() {
                    if !(is_name_char(d) || d == '.') {
                        break;
                    }
                    end = j + d.len_utf8();
                    chars.next();
                }
                items.push((i, Item::Name(text.get(i..end).unwrap_or_default())));
            }
            c => return Err(format!("`{c}` cannot be used in a token's expression")),
        }
    }
    Ok(items)
}

/// The value of an arithmetic expression, not rounded.
fn calculate(text: &str, names: &Names) -> Result<f64, String> {
    let items = lex(text)?;
    if items.is_empty() {
        return Err("the token is empty".into());
    }
    let mut parser = Parser { items: &items, pos: 0, names };
    let value = parser.sum(0)?;
    if let Some(item) = items.get(parser.pos) {
        return Err(format!("{} is not expected here", item.describe()));
    }
    Ok(value)
}

struct Parser<'i, 'n> {
    items: &'i [Item<'i>],
    pos: usize,
    names: &'n Names<'n>,
}

fn finite(v: f64) -> Result<f64, String> {
    if v.is_finite() { Ok(v) } else { Err("the token's value is too large".into()) }
}

impl<'i> Parser<'i, '_> {
    fn peek(&self) -> Option<Item<'i>> {
        self.items.get(self.pos).copied()
    }

    fn sum(&mut self, depth: usize) -> Result<f64, String> {
        let mut v = self.product(depth)?;
        while let Some(Item::Op(op @ ('+' | '-'))) = self.peek() {
            self.pos += 1;
            let r = self.product(depth)?;
            v = finite(if op == '+' { v + r } else { v - r })?;
        }
        Ok(v)
    }

    fn product(&mut self, depth: usize) -> Result<f64, String> {
        let mut v = self.signed(depth)?;
        while let Some(Item::Op(op @ ('*' | '/'))) = self.peek() {
            self.pos += 1;
            let r = self.signed(depth)?;
            v = if op == '*' {
                finite(v * r)?
            } else if r == 0.0 {
                return Err("the token divides by zero".into());
            } else {
                finite(v / r)?
            };
        }
        Ok(v)
    }

    fn signed(&mut self, depth: usize) -> Result<f64, String> {
        if depth >= MAX_EXPRESSION_DEPTH {
            return Err(format!("the token's expression nests more than {MAX_EXPRESSION_DEPTH} deep"));
        }
        match self.peek() {
            Some(Item::Op('-')) => {
                self.pos += 1;
                Ok(-self.signed(depth + 1)?)
            }
            Some(Item::Op('+')) => {
                self.pos += 1;
                self.signed(depth + 1)
            }
            _ => self.operand(depth),
        }
    }

    fn operand(&mut self, depth: usize) -> Result<f64, String> {
        let item = self.peek().ok_or_else(|| "the token's expression ends too early".to_string())?;
        self.pos += 1;
        match item {
            Item::Number(v) => Ok(v),
            Item::Name(name) => self.names.get(name),
            Item::Open => {
                let v = self.sum(depth + 1)?;
                match self.peek() {
                    Some(Item::Close) => {
                        self.pos += 1;
                        Ok(v)
                    }
                    Some(other) => Err(format!("{} is not expected here: a `)` is missing", other.describe())),
                    None => Err("a `)` is missing".into()),
                }
            }
            other => Err(format!("{} is not expected here", other.describe())),
        }
    }
}

#[cfg(test)]
#[path = "tokens_tests.rs"]
mod tests;
