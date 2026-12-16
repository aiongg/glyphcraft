//! Macro text: a macro written one step per line, as the Command Console's input line takes a
//! command and the Macro Panel's editor holds a macro. `script.parseText` and `script.runText`
//! read it; any host can hand over a whole text or a range of its lines.
//!
//! A line is either a command id followed by its JSON parameters (`glyph.newGlyph {"name": "a"}`)
//! or a run-style line as the command-line tool takes it (`run --cmd ID --params JSON`, the pair
//! repeated; a leading `glyphcraft-cli` is allowed), which gives one step per `--cmd`. Blank lines
//! give no steps. Lines are counted from 1.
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
        let steps = self.steps.into_iter().map(|s| s.step).collect();
        Ok((
            Macro {
                title: header.title.clone(),
                description: header.description.clone(),
                args: header.args.clone(),
                requires: header.requires.clone(),
                steps,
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
            step_command(&step.command, n, COMMAND_ALIASES)?;
            check_placeholders(&step.params, &header.args, n, 0)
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

/// Reads one line into the steps it gives, in order. A blank line gives none.
pub fn parse_line(line: &str) -> Result<Vec<Step>, String> {
    if line.len() > MAX_LINE_BYTES {
        return Err(format!("a line has at most {MAX_LINE_BYTES} bytes"));
    }
    let line = line.trim();
    if line.is_empty() {
        return Ok(Vec::new());
    }
    let mut words = line.split_whitespace();
    let is_run = match words.next() {
        Some("run") => true,
        Some("glyphcraft-cli") => words.next() == Some("run"),
        _ => false,
    };
    if !is_run {
        let (id, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        let params = if rest.is_empty() { Value::Object(Map::new()) } else { parse_params(rest)? };
        return Ok(vec![Step { command: checked_id(id)?, params }]);
    }
    let mut steps: Vec<(Step, bool)> = Vec::new();
    let mut it = shell_words(line)?.into_iter().peekable();
    if it.peek().is_some_and(|w| w == "glyphcraft-cli") {
        it.next();
    }
    it.next(); // `run`
    while let Some(word) = it.next() {
        match word.as_str() {
            "--cmd" => {
                let id = it.next().ok_or("--cmd needs a command id")?;
                if steps.len() >= MAX_LINE_COMMANDS {
                    return Err(format!("a run line names at most {MAX_LINE_COMMANDS} commands"));
                }
                steps.push((Step { command: checked_id(&id)?, params: json!({}) }, false));
            }
            "--params" => {
                let text = it.next().ok_or("--params needs JSON parameters")?;
                let Some((step, given)) = steps.last_mut() else { return Err("--params comes after the --cmd it belongs to".into()) };
                if *given {
                    return Err(format!("`{}` has --params twice", step.command));
                }
                step.params = parse_params(&text)?;
                *given = true;
            }
            "--in" | "--save" | "--export" => {
                return Err(format!("a macro line does not take `{word}`: open, save and export with the file commands (file.open, file.save…)"));
            }
            other => {
                let shown: String = other.chars().take(64).collect();
                return Err(format!("unexpected `{shown}`: a run line holds --cmd ID and --params JSON pairs"));
            }
        }
    }
    if steps.is_empty() {
        return Err("the run line names no command (--cmd ID)".into());
    }
    Ok(steps.into_iter().map(|(step, _)| step).collect())
}

/// Splits a run-style line into words as a shell does: whitespace separates, single quotes keep
/// their text as it is, double quotes and backslashes escape.
fn shell_words(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if let Some(w) = word.take() {
                    out.push(w);
                }
            }
            '\'' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => w.push(c),
                        None => return Err("a single quote is not closed".into()),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => w.push(c),
                            Some(c) => {
                                w.push('\\');
                                w.push(c);
                            }
                            None => return Err("a double quote is not closed".into()),
                        },
                        Some(c) => w.push(c),
                        None => return Err("a double quote is not closed".into()),
                    }
                }
            }
            '\\' => {
                let w = word.get_or_insert_with(String::new);
                if let Some(c) = chars.next() {
                    w.push(c);
                }
            }
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    if let Some(w) = word {
        out.push(w);
    }
    Ok(out)
}

/// Reads a command's parameters: a JSON object.
fn parse_params(text: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("the parameters are not JSON: {e}"))?;
    if v.is_object() { Ok(v) } else { Err("the parameters must be a JSON object".into()) }
}

fn checked_id(id: &str) -> Result<String, String> {
    if id.len() > MAX_COMMAND_ID_BYTES {
        return Err(format!("a command id has at most {MAX_COMMAND_ID_BYTES} bytes"));
    }
    Ok(id.to_string())
}
