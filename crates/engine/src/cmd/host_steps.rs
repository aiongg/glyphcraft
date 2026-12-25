//! The steps of a run that the host runs itself ([`crate::HostSteps`]).
//!
//! A window keeps its tabs, the text and the master they show and the like itself. Sent by itself, such a command goes to
//! the window. A step of a batch, macro or script would run on what the engine keeps for hosts without a window, report
//! success, and the window would not follow. So the run is refused:
//!
//! - [`look_ahead`] walks the steps of the run, and of the batches and macros among them, before the first one runs;
//! - [`refuse`] is asked by whatever runs given or stored steps (`command.batch`, and `script::run_steps` for macros,
//!   action sets, macro texts and script modules), for the steps that can't be seen ahead: those an earlier step's
//!   result fills in, those of a macro an earlier step writes, and those a script module works out from the font.
//!
//! What else is wrong with a step is left to its turn. The walk stops where the run would: at a macro that runs itself,
//! at the nesting limits, and after as many steps, bytes and values as one macro run may take.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde_json::{Value, json};

use super::script::{call_args, read_file, read_text};
use crate::extensions::{LastRun, LoadedMacro};
use crate::macros::text::{ParsedText, parse_line};
use crate::macros::{BATCH, BUILT_IN_ARGS, MAX_MACRO_NESTING, MAX_MACRO_RUN_BYTES, MAX_MACRO_RUN_STEPS, MAX_RESOLVED_VALUES, Macro, Step};
use crate::params::Params;
use crate::{EngineError, HostSteps, MAX_DEPTH, Result, Session};

const WHY: &str = "a window command: send it by itself, since a batch or macro runs engine commands only";

/// Refuses to run `id`, sent by itself, when a step it runs is one of the host's own.
pub(crate) fn look_ahead(s: &Session, id: &str, params: &Value) -> Result<()> {
    let Some(host) = s.host_steps else { return Ok(()) };
    let mut look = Look {
        s,
        host,
        read: HashMap::new(),
        running: Vec::new(),
        steps_left: MAX_MACRO_RUN_STEPS,
        bytes_left: MAX_MACRO_RUN_BYTES,
        values_left: MAX_RESOLVED_VALUES,
    };
    look.inside(id, params, 0).map_err(|found| EngineError::BadParams { command: id.into(), message: found.to_string() })
}

/// Refuses the step `id` when it is one of the host's own.
pub(super) fn refuse(s: &Session, id: &str, params: &Value) -> Result<()> {
    if s.host_steps.is_some_and(|host| host(id, params)) {
        return Err(EngineError::BadParams { command: id.into(), message: WHY.into() });
    }
    Ok(())
}

/// Refuses `steps`, which `command` is about to run, when one is the host's own.
pub(super) fn check(s: &Session, command: &str, steps: &[Step]) -> Result<()> {
    let Some(host) = s.host_steps else { return Ok(()) };
    match steps.iter().enumerate().find(|(_, step)| host(&step.command, &step.params)) {
        Some((i, step)) => {
            let found = Found::new(&step.command).within(place(None, i));
            Err(EngineError::BadParams { command: command.into(), message: found.to_string() })
        }
        None => Ok(()),
    }
}

/// Where step `i` of a macro stands, as its run's errors say it: its line in a macro text, else its number from 1.
fn place(lines: Option<&[usize]>, i: usize) -> String {
    match lines.and_then(|lines| lines.get(i)) {
        Some(line) => format!("line {line}"),
        None => format!("step {}", i.saturating_add(1)),
    }
}

/// A step of the host's own.
struct Found {
    id: String,
    /// Where it stands: its place in the run that holds it, then that run's place, up to the outermost.
    at: Vec<String>,
}

impl Found {
    fn new(id: &str) -> Found {
        Found { id: id.into(), at: Vec::new() }
    }

    fn within(mut self, place: String) -> Found {
        self.at.push(place);
        self
    }
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for place in self.at.iter().skip(1).rev() {
            write!(f, "in {place}, ")?;
        }
        write!(f, "{} runs `{}`, {WHY}", self.at.first().map_or("a step", String::as_str), self.id)
    }
}

struct Look<'s> {
    s: &'s Session,
    host: HostSteps,
    /// The macros named so far; `None` for one that can't be read.
    read: HashMap<String, Option<LoadedMacro>>,
    /// The macros the walk is inside, as the run keeps them (`ExtensionState::running_macros`).
    running: Vec<String>,
    steps_left: usize,
    bytes_left: usize,
    values_left: usize,
}

impl Look<'_> {
    fn step(&mut self, id: &str, params: &Value, depth: u32) -> std::result::Result<(), Found> {
        if (self.host)(id, params) {
            return Err(Found::new(id));
        }
        self.inside(id, params, depth)
    }

    /// The steps that `id` runs, itself run by `depth` others.
    fn inside(&mut self, id: &str, params: &Value, depth: u32) -> std::result::Result<(), Found> {
        if depth >= MAX_DEPTH {
            return Ok(());
        }
        match id {
            BATCH => {
                let steps = params.get("steps").and_then(Value::as_array).into_iter().flatten();
                for (i, step) in steps.enumerate() {
                    let Some(id) = step.get("command").and_then(Value::as_str) else { continue };
                    let params = step.get("params").unwrap_or(&Value::Null);
                    self.step(id, params, depth + 1).map_err(|found| found.within(format!("step {i}")))?;
                }
                Ok(())
            }
            "script.rerunLast" | "script.repeatLastAction" => {
                let session = self.s;
                match &session.extensions().last_run {
                    Some(LastRun::Macro { m, args, .. }) => self.steps(None, m, args, None, depth),
                    _ => Ok(()),
                }
            }
            // It gives the steps back and runs none.
            "script.run" | "script.runActionSet" | "script.runText" if params.get("dryRun") == Some(&Value::Bool(true)) => Ok(()),
            "script.run" => match Params::new("script.run", params) {
                Ok(p) if p.get("module").is_none() => self.given(&p, p.get("macro"), depth),
                _ => Ok(()),
            },
            "script.runActionSet" => match Params::new("script.runActionSet", params) {
                Ok(p) => match p.get("set") {
                    Some(Value::Array(steps)) => self.given(&p, Some(&json!({ "steps": steps })), depth),
                    set => self.given(&p, set, depth),
                },
                Err(_) => Ok(()),
            },
            "script.runText" => self.text(params, depth),
            _ => Ok(()),
        }
    }

    /// The macro `spec`: a name, a path or the macro itself.
    fn given(&mut self, p: &Params, spec: Option<&Value>, depth: u32) -> std::result::Result<(), Found> {
        let (key, m) = match spec {
            Some(Value::String(name)) => match self.named(p, name) {
                Some(loaded) => (Some(loaded.key), loaded.m),
                None => return Ok(()),
            },
            Some(spec @ Value::Object(_)) => match Macro::from_value(spec) {
                Ok(m) => (None, Arc::new(m)),
                Err(_) => return Ok(()),
            },
            _ => return Ok(()),
        };
        let Ok(args) = call_args(p) else { return Ok(()) };
        self.steps(key, &m, &args, None, depth)
    }

    fn named(&mut self, p: &Params, name: &str) -> Option<LoadedMacro> {
        if let Some(read) = self.read.get(name) {
            return read.clone();
        }
        let read = match self.s.extensions().find_macro(name) {
            Some((path, m)) => Some(LoadedMacro { key: format!("folder:{path}"), path: path.to_string(), m: Arc::new(m.clone()) }),
            None => read_file(p, name, Some(&mut self.bytes_left)).ok(),
        };
        self.read.insert(name.to_string(), read.clone());
        read
    }

    fn text(&mut self, params: &Value, depth: u32) -> std::result::Result<(), Found> {
        let Ok(p) = Params::new("script.runText", params) else { return Ok(()) };
        let Ok((parsed, header)) = read_text(&p) else { return Ok(()) };
        self.lines_not_read(p.opt_str("text").ok().flatten().unwrap_or_default(), &parsed)?;
        let (Ok((m, lines)), Ok(args)) = (parsed.into_macro(&header), call_args(&p)) else { return Ok(()) };
        self.steps(None, &m, &args, Some(&lines), depth)
    }

    /// The commands only the window has: the engine doesn't know them, so their lines did not read.
    fn lines_not_read(&self, text: &str, parsed: &ParsedText) -> std::result::Result<(), Found> {
        for line in parsed.errors.iter().map(|error| error.line) {
            let steps = text.lines().nth(line.saturating_sub(1)).and_then(|line| parse_line(line).ok()).unwrap_or_default();
            if let Some(step) = steps.iter().find(|step| (self.host)(&step.command, &step.params)) {
                return Err(Found::new(&step.command).within(format!("line {line}")));
            }
        }
        Ok(())
    }

    /// The steps of a macro run with `args`; `key` as the run names it, `lines` as in a macro text.
    fn steps(&mut self, key: Option<String>, m: &Macro, args: &Value, lines: Option<&[usize]>, depth: u32) -> std::result::Result<(), Found> {
        if self.running.len() >= MAX_MACRO_NESTING || key.as_ref().is_some_and(|key| self.running.contains(key)) {
            return Ok(());
        }
        let Some(left) = self.steps_left.checked_sub(m.steps.len()) else {
            self.steps_left = 0;
            return Ok(());
        };
        self.steps_left = left;
        // As written: with a command only the window has, the macro does not resolve.
        if let Some((i, step)) = m.steps.iter().enumerate().find(|(_, step)| (self.host)(&step.command, &step.params)) {
            return Err(Found::new(&step.command).within(place(lines, i)));
        }
        let mut args = args.as_object().cloned().unwrap_or_default();
        for name in BUILT_IN_ARGS {
            // The run fills in what is chosen, which says nothing about the commands.
            if args.get(*name).is_none_or(Value::is_null) {
                args.insert((*name).to_string(), json!([]));
            }
        }
        let Ok(steps) = m.resolve_within(&Value::Object(args), &mut self.values_left) else { return Ok(()) };
        self.running.push(key.unwrap_or_default());
        let looked = steps
            .iter()
            .enumerate()
            .try_for_each(|(i, step)| self.step(&step.command, &step.params, depth + 1).map_err(|found| found.within(place(lines, i))));
        self.running.pop();
        looked
    }
}
