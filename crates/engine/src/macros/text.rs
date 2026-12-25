//! Macro text: a macro written one step per line, as the Command Console's input line takes a
//! command and the Macro Panel's editor holds a macro. `script.parseText` and `script.runText`
//! read it; any host can hand over a whole text or a range of its lines.
//!
//! A line is either a command id followed by its JSON parameters (`glyph.newGlyph {"name": "a"}`)
//! or by `key=value` pairs (`glyph.newGlyph name=a`), or a run-style line as the command-line
//! tool takes it (`run --cmd ID --params JSON`, the pair repeated; a leading `glyphcraft-cli` is
//! allowed), which gives one step per `--cmd`. Blank lines give no steps. Lines are counted from 1.
//!
//! The text is untrusted: it holds at most [`MAX_MACRO_BYTES`], a line [`MAX_LINE_BYTES`], a
//! run-style line [`MAX_LINE_COMMANDS`] commands, a command id [`MAX_COMMAND_ID_BYTES`], and the
//! steps of the lines read [`MAX_MACRO_STEPS`] in all.

use std::fmt;

use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{COMMAND_ALIASES, MAX_MACRO_BYTES, MAX_MACRO_STEPS, Macro, MacroError, Step, check_placeholders, step_command};

/// Longest line, in bytes.
pub const MAX_LINE_BYTES: usize = 1 << 20;
/// Most commands one run-style line names.
pub const MAX_LINE_COMMANDS: usize = 1_000;
/// Longest command id, in bytes.
pub const MAX_COMMAND_ID_BYTES: usize = 256;
/// Most line errors one reading reports; the reading stops at the next one.
pub const MAX_TEXT_ERRORS: usize = 100;

/// A step and the line it was written on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TextStep {
    pub line: usize,
    #[serde(flatten)]
    pub step: Step,
}

/// Why a line cannot be a step.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LineError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// What reading lines of a text gives: the steps of the lines that read, and an error for each
/// line that does not (at most [`MAX_TEXT_ERRORS`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedText {
    /// The text's line count.
    pub lines: usize,
    pub first: usize,
    pub last: usize,
    pub steps: Vec<TextStep>,
    pub errors: Vec<LineError>,
}

impl ParsedText {
    /// The macro the steps make, with `header`'s title, description, arguments and required
    /// modules; the first error when a line did not read.
    pub fn into_macro(self, header: &Macro) -> Result<(Macro, Vec<usize>), String> {
        if let Some(first) = self.errors.first() {
            let more = self.errors.len().saturating_sub(1);
            return Err(match more {
                0 => first.to_string(),
                1 => format!("{first} (and 1 more line)"),
                n => format!("{first} (and {n} more lines)"),
            });
        }
        if self.steps.is_empty() {
            return Err("those lines hold no steps: write a command id and its JSON parameters on a line".into());
        }
        let lines = self.steps.iter().map(|s| s.line).collect();
        let steps: Vec<Step> = self.steps.into_iter().map(|s| s.step).collect();
        let step_results = super::uses_step_results(&steps);
        let chosen = super::uses_chosen(&steps);
        Ok((
            Macro {
                title: header.title.clone(),
                description: header.description.clone(),
                args: header.args.clone(),
                requires: header.requires.clone(),
                steps,
                step_results,
                chosen,
                scope: header.scope.clone(),
            },
            lines,
        ))
    }
}

/// The number of lines of `text`: a last line without a line break counts, an empty text has none.
pub fn line_count(text: &str) -> usize {
    text.lines().count()
}

/// Checks the range `first`..=`last` (counted from 1; the first and the last line when left out)
/// against a text of `count` lines.
pub fn line_range(count: usize, first: Option<usize>, last: Option<usize>) -> Result<(usize, usize), String> {
    let (first, last) = (first.unwrap_or(1), last.unwrap_or(count));
    if first == 0 || first > last || last > count {
        return Err(format!("the lines run from 1 to {count}, first before last; got {first} to {last}"));
    }
    Ok((first, last))
}

/// Reads lines `first` to `last` of `text` into steps. Each step's command must exist and be
/// allowed as a step, and its placeholders must name an argument `header` declares or a built-in
/// one; a line that fails any of this gives an error naming it.
pub fn parse_text(text: &str, first: Option<usize>, last: Option<usize>, header: &Macro) -> Result<ParsedText, String> {
    if text.len() > MAX_MACRO_BYTES {
        return Err(format!("a macro text has at most {} MiB", MAX_MACRO_BYTES >> 20));
    }
    let lines = line_count(text);
    let (first, last) = line_range(lines, first, last)?;
    let mut out = ParsedText { lines, first, last, ..ParsedText::default() };
    let mut number = 0usize;
    for (at, line) in text.lines().enumerate().skip(first.saturating_sub(1)).take((last + 1).saturating_sub(first)) {
        let n = at + 1;
        if out.errors.len() >= MAX_TEXT_ERRORS {
            break;
        }
        let steps = match parse_line(line) {
            Ok(steps) => steps,
            Err(message) => {
                out.errors.push(LineError { line: n, message });
                continue;
            }
        };
        if out.steps.len() + steps.len() > MAX_MACRO_STEPS {
            out.errors.push(LineError { line: n, message: format!("a macro has at most {MAX_MACRO_STEPS} steps") });
            break;
        }
        let checked: Result<(), MacroError> = steps.iter().try_for_each(|step| {
            number += 1;
            let command = step_command(&step.command, n, COMMAND_ALIASES)?;
            check_placeholders(&step.params, &header.args, n, 0)?;
            // A reference counts the steps of the lines run, not their line numbers.
            super::step_references(command, &step.params, number)?;
            Ok(())
        });
        match checked {
            Ok(()) => out.steps.extend(steps.into_iter().map(|step| TextStep { line: n, step })),
            Err(e) => out.errors.push(LineError { line: n, message: line_message(e) }),
        }
    }
    Ok(out)
}

/// A step error without the step number, which the line number replaces.
fn line_message(e: MacroError) -> String {
    match e {
        MacroError::UnknownCommand { command, .. } => format!("unknown command `{command}`"),
        MacroError::UnknownArg { arg, .. } => format!("unknown argument `{arg}`"),
        MacroError::NotAStep { command, .. } => format!("`{command}` cannot be a macro step"),
        MacroError::BadReference { why, .. } => why,
        other => other.to_string(),
    }
}

/// A step as one line: the command id, then its parameters as JSON unless it has none.
pub fn line_of(step: &Step) -> String {
    match &step.params {
        Value::Null => step.command.clone(),
        Value::Object(map) if map.is_empty() => step.command.clone(),
        params => format!("{} {params}", step.command),
    }
}

/// Several steps as one run-style line, which [`parse_line`] reads back as those steps.
pub(crate) fn run_line_of(steps: &[Step]) -> String {
    let quoted = |word: &str| format!("'{}'", word.replace('\'', r"'\''"));
    let mut out = String::from("run");
    for step in steps {
        out.push_str(&format!(" --cmd {}", quoted(&step.command)));
        if step.params.as_object().is_some_and(|map| !map.is_empty()) {
            out.push_str(&format!(" --params {}", quoted(&step.params.to_string())));
        }
    }
    out
}

/// Why a line cannot be read, and the byte position in the line where the trouble starts.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ParseError {
    pub message: String,
    pub at: usize,
}

impl ParseError {
    fn new(message: impl Into<String>, at: usize) -> Self {
        Self { message: message.into(), at }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at {}: {}", self.at, self.message)
    }
}

/// Reads one line into the steps it gives, in order. A blank line gives none.
pub fn parse_line(line: &str) -> Result<Vec<Step>, String> {
    parse_line_at(line).map_err(|e| e.message)
}

/// [`parse_line`] with the position of the trouble when the line cannot be read.
///
/// After the command id come either JSON parameters (an object) or `key=value` pairs. A value is
/// split off as a shell splits words (quotes group, backslashes escape) and is then read as JSON
/// when it is a number, `true`, `false`, `null`, a list, an object or a JSON string; otherwise it
/// is the text itself. `name=A.alt` gives `{"name": "A.alt"}`, `width=500` a number, and
/// `name='"true"'` the text `true`.
pub fn parse_line_at(line: &str) -> Result<Vec<Step>, ParseError> {
    if line.len() > MAX_LINE_BYTES {
        return Err(ParseError::new(format!("a line has at most {MAX_LINE_BYTES} bytes"), MAX_LINE_BYTES));
    }
    let lead = line.len() - line.trim_start().len();
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut words = trimmed.split_whitespace();
    let is_run = match words.next() {
        Some("run") => true,
        Some("glyphcraft-cli") => words.next() == Some("run"),
        _ => false,
    };
    if !is_run {
        let (id, rest) = trimmed.split_once(char::is_whitespace).unwrap_or((trimmed, ""));
        let command = checked_id(id).map_err(|m| ParseError::new(m, lead))?;
        let rest = rest.trim();
        let rest_at = lead + (trimmed.len() - rest.len());
        let params = if rest.is_empty() {
            Value::Object(Map::new())
        } else if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            key_values(rest, rest_at)?
        } else {
            parse_params(rest).map_err(|m| ParseError::new(m.message, rest_at + m.at))?
        };
        return Ok(vec![Step { command, params }]);
    }
    let mut steps: Vec<(Step, bool)> = Vec::new();
    let mut it = shell_words(trimmed).map_err(|e| ParseError::new(e.message, lead + e.at))?.into_iter().peekable();
    if it.peek().is_some_and(|w| w.1 == "glyphcraft-cli") {
        it.next();
    }
    it.next(); // `run`
    while let Some((at, word)) = it.next() {
        let at = lead + at;
        match word.as_str() {
            "--cmd" => {
                let (id_at, id) = it.next().ok_or_else(|| ParseError::new("--cmd needs a command id", at))?;
                if steps.len() >= MAX_LINE_COMMANDS {
                    return Err(ParseError::new(format!("a run line names at most {MAX_LINE_COMMANDS} commands"), at));
                }
                let command = checked_id(&id).map_err(|m| ParseError::new(m, lead + id_at))?;
                steps.push((Step { command, params: json!({}) }, false));
            }
            "--params" => {
                let (text_at, text) = it.next().ok_or_else(|| ParseError::new("--params needs JSON parameters", at))?;
                let Some((step, given)) = steps.last_mut() else {
                    return Err(ParseError::new("--params comes after the --cmd it belongs to", at));
                };
                if *given {
                    return Err(ParseError::new(format!("`{}` has --params twice", step.command), at));
                }
                // The word may have been quoted, so a position inside the JSON does not map onto the line.
                step.params = parse_params(&text).map_err(|m| ParseError::new(m.message, lead + text_at))?;
                *given = true;
            }
            "--in" | "--save" | "--export" => {
                return Err(ParseError::new(
                    format!("a macro line does not take `{word}`: open, save and export with the file commands (file.open, file.save…)"),
                    at,
                ));
            }
            other => {
                let shown: String = other.chars().take(64).collect();
                return Err(ParseError::new(format!("unexpected `{shown}`: a run line holds --cmd ID and --params JSON pairs"), at));
            }
        }
    }
    if steps.is_empty() {
        return Err(ParseError::new("the run line names no command (--cmd ID)", lead));
    }
    Ok(steps.into_iter().map(|(step, _)| step).collect())
}

/// Splits a run-style line into words as a shell does: whitespace separates, single quotes keep
/// their text as it is, double quotes and backslashes escape. Each word comes with the byte
/// position where it starts.
fn shell_words(line: &str) -> Result<Vec<(usize, String)>, ParseError> {
    let mut out = Vec::new();
    let mut word: Option<(usize, String)> = None;
    let mut chars = line.char_indices();
    while let Some((i, c)) = chars.next() {
        if c.is_whitespace() {
            if let Some(w) = word.take() {
                out.push(w);
            }
            continue;
        }
        let w = &mut word.get_or_insert_with(|| (i, String::new())).1;
        match c {
            '\'' => loop {
                match chars.next() {
                    Some((_, '\'')) => break,
                    Some((_, c)) => w.push(c),
                    None => return Err(ParseError::new("a single quote is not closed", i)),
                }
            },
            '"' => loop {
                match chars.next() {
                    Some((_, '"')) => break,
                    Some((_, '\\')) => match chars.next() {
                        Some((_, c @ ('"' | '\\' | '$' | '`'))) => w.push(c),
                        Some((_, c)) => {
                            w.push('\\');
                            w.push(c);
                        }
                        None => return Err(ParseError::new("a double quote is not closed", i)),
                    },
                    Some((_, c)) => w.push(c),
                    None => return Err(ParseError::new("a double quote is not closed", i)),
                }
            },
            '\\' => {
                if let Some((_, c)) = chars.next() {
                    w.push(c);
                }
            }
            c => w.push(c),
        }
    }
    if let Some(w) = word {
        out.push(w);
    }
    Ok(out)
}

/// Reads `key=value` pairs (see [`parse_line_at`]) into a parameters object; `base` is the byte
/// position of `text` in the line.
fn key_values(text: &str, base: usize) -> Result<Value, ParseError> {
    let mut map = Map::new();
    for (at, word) in shell_words(text).map_err(|e| ParseError::new(e.message, base + e.at))? {
        let at = base + at;
        let Some((key, value)) = word.split_once('=') else {
            let shown: String = word.chars().take(64).collect();
            return Err(ParseError::new(format!("`{shown}` is not key=value: write key=value pairs or a JSON object after the command id"), at));
        };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
            let shown: String = key.chars().take(64).collect();
            return Err(ParseError::new(format!("`{shown}` is not a parameter name: use letters, digits, `_`, `-` and `.`"), at));
        }
        if map.contains_key(key) {
            return Err(ParseError::new(format!("`{key}` is given twice"), at));
        }
        let value = serde_json::from_str::<Value>(value).unwrap_or_else(|_| Value::String(value.to_string()));
        map.insert(key.to_string(), value);
    }
    Ok(Value::Object(map))
}

/// Reads a command's parameters: a JSON object. A failure's position is a byte position in `text`.
fn parse_params(text: &str) -> Result<Value, ParseError> {
    let v: Value = serde_json::from_str(text)
        .map_err(|e| ParseError::new(format!("the parameters are not JSON: {e}"), json_offset(text, e.line(), e.column())))?;
    if v.is_object() { Ok(v) } else { Err(ParseError::new("the parameters must be a JSON object", 0)) }
}

/// The byte position in `text` of a JSON reader's 1-based line and column, kept on a character
/// boundary inside the text.
fn json_offset(text: &str, line: usize, column: usize) -> usize {
    let line_start: usize = text.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum();
    let mut at = line_start.saturating_add(column.saturating_sub(1)).min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn checked_id(id: &str) -> Result<String, String> {
    if id.len() > MAX_COMMAND_ID_BYTES {
        return Err(format!("a command id has at most {MAX_COMMAND_ID_BYTES} bytes"));
    }
    Ok(id.to_string())
}
