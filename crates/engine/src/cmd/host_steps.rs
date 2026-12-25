//! The steps of a run that the host runs itself ([`crate::HostSteps`]).
//!
//! A window keeps its tabs, the text and the master they show and the like itself. Sent by itself, such a command goes to
//! the window. A step of a batch, macro or script would run on what the engine keeps for hosts without a window, report
//! success, and the window would not follow. So the run is refused:
//!
//! - [`look_ahead`] walks the steps of the run, and of the batches and macros among them, before the first one runs;
//! - [`refuse`] is asked by whatever runs given or stored steps (`command.batch`, `font.addVariation`, and
//!   `script::run_steps` for macros, action sets, macro texts and script modules), for the steps that can't be seen ahead:
//!   those an earlier step's result fills in, those of a macro an earlier step writes, and those a script module works out
//!   from the font.
//!
//! What else is wrong with a step is left to its turn: the walk ends at the first thing that stops the run for certain, such
//! as a command that does not exist or a macro that runs itself. It also ends after as many steps, bytes and values as one
//! macro run may take, counted over all macros of a batch together, so that a batch of many large ones is not walked
//! without end; [`refuse`] sees the steps after that.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde_json::{Value, json};

use super::script::{call_args, read_file, read_text};
use crate::extensions::{LastRun, LoadedMacro};
use crate::macros::text::{ParsedText, parse_line};
use crate::macros::{
    BATCH, BUILT_IN_ARGS, MAX_MACRO_NESTING, MAX_MACRO_RUN_BYTES, MAX_MACRO_RUN_STEPS, MAX_PLACEHOLDER_DEPTH, MAX_RESOLVED_VALUES, Macro, MacroError,
    Step,
};
use crate::params::Params;
use crate::{EngineError, HostSteps, MAX_DEPTH, Result, Session, work};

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
    match look.inside(id, params, 0) {
        Ok(()) | Err(End::Stopped) => Ok(()),
        Err(End::Cancelled) => Err(EngineError::Cancelled),
        Err(End::Found(found)) => Err(EngineError::BadParams { command: id.into(), message: found.to_string() }),
    }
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

/// Why the walk ends before the last step.
enum End {
    Found(Found),
    /// The run stops here for certain, or the walk has seen as much as it may.
    Stopped,
    Cancelled,
}

type Walk = std::result::Result<(), End>;

/// `walk` with the place of the run it was in.
fn within(walk: Walk, place: impl FnOnce() -> String) -> Walk {
    walk.map_err(|end| match end {
        End::Found(found) => End::Found(found.within(place())),
        end => end,
    })
}

/// Whether `value` is one that the run fills in: an argument of its macro or an earlier step's result.
fn filled_later(value: &Value) -> bool {
    value.get("$arg").is_some() || value.get("$step").is_some()
}

/// The end of the walk at a step whose `params` can't be read. With a value in them that is filled in later they may be
/// right by then.
fn unreadable(params: &Value) -> Walk {
    if holds_later(params, 0) { Ok(()) } else { Err(End::Stopped) }
}

/// Whether [`filled_later`] holds for `value` or one in it, as deep as a run fills them in.
fn holds_later(value: &Value, depth: usize) -> bool {
    if depth > MAX_PLACEHOLDER_DEPTH {
        return false;
    }
    let within = |value: &Value| holds_later(value, depth + 1);
    filled_later(value)
        || match value {
            Value::Object(map) => map.values().any(within),
            Value::Array(list) => list.iter().any(within),
            _ => false,
        }
}

struct Look<'s> {
    s: &'s Session,
    host: HostSteps,
    /// The macros named so far; `None` for one that can't be read.
    read: HashMap<String, Option<LoadedMacro>>,
    /// The macros the walk is inside, as the run keeps them (`ExtensionState::running_macros`).
    running: Vec<String>,
    /// What the whole walk may still see, over all its macros.
    steps_left: usize,
    bytes_left: usize,
    values_left: usize,
}

impl Look<'_> {
    /// Whether the host runs `id` itself. While the parameters are not filled in, that is known of every command but those that
    /// may name a tab of the engine's ([`crate::CommandSpec::showing_tab`]); [`refuse`] sees these filled in.
    fn is_own(&self, id: &str, params: &Value) -> bool {
        if !filled_later(params) {
            return (self.host)(id, params);
        }
        super::registry::find(id).is_none_or(|spec| spec.showing_tab.is_none()) && (self.host)(id, &json!({}))
    }

    fn step(&mut self, id: &str, params: &Value, depth: u32) -> Walk {
        work::check().map_err(|_| End::Cancelled)?;
        if self.is_own(id, params) {
            return Err(End::Found(Found::new(id)));
        }
        if filled_later(params) {
            return Ok(());
        }
        if matches!(id, "edit.undo" | "edit.redo") || super::registry::find(id).is_none() {
            return Err(End::Stopped);
        }
        self.inside(id, params, depth)
    }

    /// The steps that `id` runs, itself run by `depth` others.
    fn inside(&mut self, id: &str, params: &Value, depth: u32) -> Walk {
        if depth >= MAX_DEPTH {
            return Err(End::Stopped);
        }
        match id {
            BATCH => self.listed(params.get("steps"), depth, |i| format!("step {i}")),
            "font.addVariation" => self.listed(params.get("commands"), depth, |i| format!("`commands[{i}]`")),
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
                Ok(p) if p.get("module").is_none() => self.given(&p, p.get("macro"), params, depth),
                Ok(_) => Ok(()),
                Err(_) => unreadable(params),
            },
            "script.runActionSet" => match Params::new("script.runActionSet", params) {
                Ok(p) => match p.get("set") {
                    Some(Value::Array(steps)) => self.given(&p, Some(&json!({ "steps": steps })), params, depth),
                    set => self.given(&p, set, params, depth),
                },
                Err(_) => unreadable(params),
            },
            "script.runText" => self.text(params, depth),
            _ => Ok(()),
        }
    }

    /// Steps in a list of `{command, params}`.
    fn listed(&mut self, steps: Option<&Value>, depth: u32, place: impl Fn(usize) -> String) -> Walk {
        for (i, step) in steps.and_then(Value::as_array).into_iter().flatten().enumerate() {
            match step.get("command") {
                Some(Value::String(id)) => {
                    let params = step.get("params").unwrap_or(&Value::Null);
                    within(self.step(id, params, depth + 1), || place(i))?;
                }
                Some(id) if filled_later(id) => {}
                None if filled_later(step) => {}
                _ => return Err(End::Stopped),
            }
        }
        Ok(())
    }

    /// The macro `spec` of a step with the parameters `params`: a name, a path or the macro itself.
    fn given(&mut self, p: &Params, spec: Option<&Value>, params: &Value, depth: u32) -> Walk {
        let (key, m) = match spec {
            Some(Value::String(name)) => match self.named(p, name) {
                Some(loaded) => (Some(loaded.key), loaded.m),
                None if self.bytes_left == 0 => return Err(End::Stopped),
                // An earlier step may write it.
                None => return Ok(()),
            },
            Some(spec) if filled_later(spec) => return Ok(()),
            Some(spec @ Value::Object(_)) => match Macro::from_value(spec) {
                Ok(m) => (None, Arc::new(m)),
                Err(_) => return unreadable(params),
            },
            _ => return unreadable(params),
        };
        match call_args(p) {
            Ok(args) => self.steps(key, &m, &args, None, depth),
            Err(_) => unreadable(params),
        }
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

    fn text(&mut self, params: &Value, depth: u32) -> Walk {
        let Ok(p) = Params::new("script.runText", params) else { return unreadable(params) };
        let Ok((parsed, header)) = read_text(&p) else { return unreadable(params) };
        self.lines_not_read(p.opt_str("text").ok().flatten().unwrap_or_default(), &parsed)?;
        match (parsed.into_macro(&header), call_args(&p)) {
            (Ok((m, lines)), Ok(args)) => self.steps(None, &m, &args, Some(&lines), depth),
            _ => unreadable(params),
        }
    }

    /// The commands only the window has: the engine doesn't know them, so their lines did not read.
    fn lines_not_read(&self, text: &str, parsed: &ParsedText) -> Walk {
        // In the order of the lines.
        let mut errors = parsed.errors.iter().map(|error| error.line).peekable();
        for (i, line) in text.lines().enumerate() {
            if errors.peek().is_none() {
                break;
            }
            let number = i.saturating_add(1);
            if errors.next_if_eq(&number).is_none() {
                continue;
            }
            let steps = parse_line(line).unwrap_or_default();
            if let Some(step) = steps.iter().find(|step| self.is_own(&step.command, &step.params)) {
                return Err(End::Found(Found::new(&step.command).within(format!("line {number}"))));
            }
        }
        Ok(())
    }

    /// The steps of a macro run with `args`; `key` as the run names it, `lines` as in a macro text.
    fn steps(&mut self, key: Option<String>, m: &Macro, args: &Value, lines: Option<&[usize]>, depth: u32) -> Walk {
        if self.running.len() >= MAX_MACRO_NESTING {
            return Err(End::Stopped);
        }
        self.steps_left = self.steps_left.checked_sub(m.steps.len()).ok_or(End::Stopped)?;
        // As written: with a command only the window has, the macro does not resolve.
        if let Some((i, step)) = m.steps.iter().enumerate().find(|(_, step)| self.is_own(&step.command, &step.params)) {
            return Err(End::Found(Found::new(&step.command).within(place(lines, i))));
        }
        if key.as_ref().is_some_and(|key| self.running.contains(key)) {
            return Err(End::Stopped);
        }
        let mut args = args.as_object().cloned().unwrap_or_default();
        for name in BUILT_IN_ARGS {
            // The run fills in what is chosen, which says nothing about the commands.
            if args.get(*name).is_none_or(Value::is_null) {
                args.insert((*name).to_string(), json!([]));
            }
        }
        let steps = match m.resolve_within(&Value::Object(args), &mut self.values_left) {
            Ok(steps) => steps,
            // An earlier step's result may be what is given for it.
            Err(MacroError::BadArg(..)) => return Ok(()),
            Err(_) => return Err(End::Stopped),
        };
        self.running.push(key.unwrap_or_default());
        let mut steps = steps.iter().enumerate();
        let walk = steps.try_for_each(|(i, step)| within(self.step(&step.command, &step.params, depth + 1), || place(lines, i)));
        self.running.pop();
        walk
    }
}
