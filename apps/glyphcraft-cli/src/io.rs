//! Inputs, outputs, exit statuses and logging, shared by every subcommand.
//!
//! Exit status (`cli.global.exitCodes`, `docs/plans/M12.md` § 3): 0 nothing to report, 1 it ran
//! and found something (differences, failed checks), 2 usage error, 3 an input could not be
//! read, 4 the operation failed, 5 some inputs of a batch failed, 130 interrupted. Results go to
//! stdout (JSON, one document or one line per input); messages go to stderr.
//!
//! Messages (`cli.global.logging`, `.color`, `.timing`): [`error`], [`warn`], [`note`],
//! [`detail`] and [`debug`] write one line each to stderr, filtered by the level the common
//! options set ([`Level`]), as `glyphcraft-cli: LEVEL: INPUT: message`. The input is the one
//! [`with_input`] (or [`batch`]) is working on. `--log-file` gets the same lines without colour.
//! Messages the libraries send through the `log` crate take the same path, with per-module
//! levels. [`stage`] times a stage for `--timing`.

use std::cell::RefCell;
use std::io::{IsTerminal as _, Read as _, Write as _};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use glyphcraft_engine::Session;
use glyphcraft_engine::format::{output, write_atomic};
use serde_json::{Value, json};

/// Largest input read from a file or stdin, in bytes.
pub const MAX_INPUT: usize = 256 << 20;
/// Most inputs one batch run takes.
pub const MAX_BATCH_INPUTS: usize = 100_000;
/// Most worker threads `--jobs` may ask for.
pub const MAX_JOBS: usize = 256;
/// Most distinct stages `--timing` keeps.
pub const MAX_STAGES: usize = 1_000;

/// Why a subcommand stopped; each maps to one exit status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The command line is wrong: exit status 2.
    Usage(String),
    /// An input file could not be read or is not a supported format: exit status 3.
    Input(String),
    /// A command failed: exit status 4.
    Failed(String),
    /// It ran and found something (differences, failed checks): exit status 1.
    Found(String),
    /// Some inputs of a batch failed and the others succeeded: exit status 5.
    Partial(String),
    /// Interrupted by the user: exit status 130.
    Interrupted,
    /// Nothing more to do and nothing more to say (`--version` printed the version): exit
    /// status 0.
    Done,
}

impl Failure {
    pub fn exit_code(&self) -> u8 {
        match self {
            Failure::Found(_) => 1,
            Failure::Usage(_) => 2,
            Failure::Input(_) => 3,
            Failure::Failed(_) => 4,
            Failure::Partial(_) => 5,
            Failure::Interrupted => 130,
            Failure::Done => 0,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Failure::Usage(m) | Failure::Input(m) | Failure::Failed(m) | Failure::Found(m) | Failure::Partial(m) => m,
            Failure::Interrupted => "interrupted",
            Failure::Done => "",
        }
    }
}

pub type Outcome = Result<(), Failure>;

pub fn usage(message: impl Into<String>) -> Failure {
    Failure::Usage(message.into())
}

/// Set once stdout is closed: nothing more is printed, but the work goes on.
static STDOUT_CLOSED: AtomicBool = AtomicBool::new(false);

/// Prints a line to stdout. A reader that stopped early (`glyphcraft-cli commands | head`) is not
/// an error, and must not stop work that was asked for: `run … --save x | head` still saves.
pub fn out(line: &str) -> Outcome {
    if STDOUT_CLOSED.load(Ordering::Relaxed) {
        return Ok(());
    }
    if STDOUT_TAKEN.load(Ordering::Relaxed) {
        note(line);
        return Ok(());
    }
    match writeln!(std::io::stdout(), "{line}") {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {
            STDOUT_CLOSED.store(true, Ordering::Relaxed);
            Ok(())
        }
        Err(e) => Err(Failure::Failed(format!("cannot write to stdout: {e}"))),
    }
}

/// Prints one JSON value on one line (JSON lines).
pub fn out_json_line(value: &Value) -> Outcome {
    out(&serde_json::to_string(&with_result_keys(value)).map_err(|e| Failure::Failed(e.to_string()))?)
}

/// Prints one JSON value, indented.
pub fn out_json(value: &Value) -> Outcome {
    out(&serde_json::to_string_pretty(&with_result_keys(value)).map_err(|e| Failure::Failed(e.to_string()))?)
}

/// How much goes to stderr. Each level shows itself and the levels before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Only errors (`-q`).
    Error,
    Warning,
    /// Warnings and notes, such as the files written: the default.
    Note,
    /// Also informational messages (`-v`).
    Info,
    /// Also debug output (`-vv`).
    Debug,
}

impl Level {
    /// The level a `--log` value names (`warn` and `trace` are accepted as well).
    pub fn parse(text: &str) -> Option<Level> {
        match text.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Level::Error),
            "warning" | "warn" => Some(Level::Warning),
            "note" => Some(Level::Note),
            "info" => Some(Level::Info),
            "debug" | "trace" => Some(Level::Debug),
            _ => None,
        }
    }

    /// The next level up, for each `-v`.
    pub fn louder(self) -> Level {
        match self {
            Level::Error => Level::Warning,
            Level::Warning => Level::Note,
            Level::Note => Level::Info,
            Level::Info | Level::Debug => Level::Debug,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Note => "note",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }

    /// The ANSI style of the level's name.
    fn style(self) -> &'static str {
        match self {
            Level::Error => "1;31",
            Level::Warning => "1;33",
            Level::Note => "1;36",
            Level::Info => "1;32",
            Level::Debug => "2",
        }
    }

    fn from_u8(value: u8) -> Level {
        match value {
            0 => Level::Error,
            1 => Level::Warning,
            2 => Level::Note,
            3 => Level::Info,
            _ => Level::Debug,
        }
    }
}

/// When diagnostics are coloured (`--color`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    /// When the stream is a terminal, `NO_COLOR` is unset or empty and `TERM` is not `dumb`.
    Auto,
    Always,
    Never,
}

impl Color {
    pub fn parse(text: &str) -> Option<Color> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Color::Auto),
            "always" => Some(Color::Always),
            "never" => Some(Color::Never),
            _ => None,
        }
    }
}

/// What the common options ask for; `None` and `false` leave the current setting alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub level: Option<Level>,
    /// Per-module levels for library messages (`--log compile=debug`).
    pub modules: Vec<(String, Level)>,
    pub log_file: Option<String>,
    pub color: Option<Color>,
    pub timing: bool,
    pub backtrace: bool,
    /// The `--trace` file.
    pub trace: Option<String>,
}

static LEVEL: AtomicU8 = AtomicU8::new(Level::Note as u8);
static MODULES: Mutex<Vec<(String, Level)>> = Mutex::new(Vec::new());
/// 0 auto, 1 always, 2 never.
static COLOR: AtomicU8 = AtomicU8::new(0);
/// The `--log-file` path and the open file.
static LOG_FILE: Mutex<Option<(String, std::fs::File)>> = Mutex::new(None);
/// The `--log-file` path asked for and not opened yet.
static LOG_WANTED: Mutex<Option<String>> = Mutex::new(None);
static TIMING: AtomicBool = AtomicBool::new(false);
/// The `--trace` path.
static TRACE: Mutex<Option<String>> = Mutex::new(None);
static TRACING: AtomicBool = AtomicBool::new(false);
/// Each traced stage: name, start and length in microseconds, thread.
static EVENTS: Mutex<Vec<(String, u64, u64, u64)>> = Mutex::new(Vec::new());
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// The common `--jobs` value.
static JOBS: Mutex<Option<String>> = Mutex::new(None);
/// The UFO layer `--layer` names.
static LAYER: Mutex<Option<String>> = Mutex::new(None);
/// The UFO layer `--write-layer` names.
static WRITE_LAYER: Mutex<Option<String>> = Mutex::new(None);
/// The `--save-options` file, for the subcommands with their own parser.
static SAVE_OPTIONS: Mutex<Option<String>> = Mutex::new(None);
/// `--json` was given.
static JSON: AtomicBool = AtomicBool::new(false);
/// A JSON object was printed for every input already.
static REPORTED: AtomicBool = AtomicBool::new(false);
/// Standard output carries a font (`-o -`).
static STDOUT_TAKEN: AtomicBool = AtomicBool::new(false);
static STDIN_READ: AtomicBool = AtomicBool::new(false);
/// A line of a script runs, whose results share standard output with the other lines'.
static IN_SCRIPT: AtomicBool = AtomicBool::new(false);
/// The place `-o -` writes to.
static STDOUT_PLACE: Mutex<Option<String>> = Mutex::new(None);
/// The inputs of the last [`batch`].
static INPUTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Most stages `--trace` keeps.
pub const MAX_TRACE_EVENTS: usize = 1_000_000;

fn put<T>(slot: &Mutex<Option<T>>, value: Option<T>) {
    if let Ok(mut s) = slot.lock() {
        *s = value;
    }
}

fn get<T: Clone>(slot: &Mutex<Option<T>>) -> Option<T> {
    slot.lock().ok().and_then(|s| s.clone())
}

pub fn set_jobs(value: &str) {
    put(&JOBS, Some(value.to_string()));
}

/// The common `--jobs` value, when one was given.
pub fn given_jobs() -> Option<String> {
    get(&JOBS)
}

/// The worker threads the common `--jobs` asks for.
pub fn common_jobs() -> Result<usize, Failure> {
    jobs(get(&JOBS).as_deref())
}

pub fn set_layer(name: Option<String>) {
    put(&LAYER, name);
}

/// The UFO layer `--write-layer` names.
pub fn write_layer() -> Option<String> {
    get(&WRITE_LAYER)
}

/// The UFO layer `--layer` names.
pub fn layer() -> Option<String> {
    get(&LAYER)
}

pub fn set_write_layer(name: Option<String>) {
    put(&WRITE_LAYER, name);
}

/// `params` of a `file.save` or `file.saveAs`, with the `layer` `--write-layer` names. With a `path`, the output the
/// caller names, what is there is replaced.
pub fn save_params(mut params: Value) -> Value {
    if let Some(map) = params.as_object_mut().filter(|map| map.contains_key("path")) {
        map.insert("force".into(), json!("path"));
    }
    if let (Some(layer), Some(map)) = (get(&WRITE_LAYER), params.as_object_mut()) {
        map.insert("layer".into(), json!(layer));
    }
    params
}

pub fn set_save_options(file: &str) {
    put(&SAVE_OPTIONS, Some(file.to_string()));
}

/// Whether a `--save-options` file waits to be written.
pub fn wants_saved_options() -> bool {
    get(&SAVE_OPTIONS).is_some()
}

/// The `--save-options` file, once.
pub fn take_save_options() -> Option<String> {
    SAVE_OPTIONS.lock().ok().and_then(|mut s| s.take())
}

pub fn set_json(on: bool) {
    JSON.store(on, Ordering::Relaxed);
}

/// Whether `--json` was given.
pub fn wants_json() -> bool {
    JSON.load(Ordering::Relaxed)
}

/// What one command line sets for itself. A line of a script starts with the run's and leaves the
/// next line none of its own.
pub struct Switches {
    level: u8,
    color: u8,
    modules: Vec<(String, Level)>,
    jobs: Option<String>,
    layer: Option<String>,
    write_layer: Option<String>,
    json: bool,
    reported: bool,
    in_script: bool,
}

/// The switches as they are.
pub fn switches() -> Switches {
    Switches {
        level: LEVEL.load(Ordering::Relaxed),
        color: COLOR.load(Ordering::Relaxed),
        modules: MODULES.lock().map(|m| m.clone()).unwrap_or_default(),
        jobs: given_jobs(),
        layer: layer(),
        write_layer: write_layer(),
        json: wants_json(),
        reported: REPORTED.load(Ordering::Relaxed),
        in_script: IN_SCRIPT.load(Ordering::Relaxed),
    }
}

/// Puts back what [`switches`] answered.
pub fn restore(before: Switches) {
    LEVEL.store(before.level, Ordering::Relaxed);
    COLOR.store(before.color, Ordering::Relaxed);
    if let Ok(mut modules) = MODULES.lock() {
        *modules = before.modules;
    }
    let threads = before.jobs.as_deref().and_then(|j| jobs(Some(j)).ok()).unwrap_or(0);
    glyphcraft_engine::parallel::set_default(threads);
    put(&JOBS, before.jobs);
    put(&LAYER, before.layer);
    put(&WRITE_LAYER, before.write_layer);
    set_json(before.json);
    REPORTED.store(before.reported, Ordering::Relaxed);
    IN_SCRIPT.store(before.in_script, Ordering::Relaxed);
}

/// Starts a line of a script, until [`restore`].
pub fn enter_script_line() {
    IN_SCRIPT.store(true, Ordering::Relaxed);
    REPORTED.store(false, Ordering::Relaxed);
}

/// Reads standard input into memory and answers the path that stands for it.
pub fn stdin_place() -> Result<String, Failure> {
    const PLACE: &str = "<stdin>";
    // A subcommand may read its arguments twice.
    if !STDIN_READ.swap(true, Ordering::Relaxed) {
        output::put_held(std::path::Path::new(PLACE), read_input("-")?).map_err(|e| Failure::Input(e.to_string()))?;
    }
    Ok(PLACE.to_string())
}

/// The path that stands for standard output, with `extension`: what is written there goes to
/// standard output when the run ends ([`flush_stdout`]), and messages go to stderr. Refused in a
/// script, whose standard output holds the results of all its lines.
pub fn stdout_place(extension: &str) -> Result<String, Failure> {
    if IN_SCRIPT.load(Ordering::Relaxed) {
        return Err(usage("-o - cannot be used in a script, whose results share standard output: give -o a file"));
    }
    let dot = if extension.is_empty() { "" } else { "." };
    let place = format!("<stdout>{dot}{extension}");
    output::hold(std::path::Path::new(&place));
    STDOUT_TAKEN.store(true, Ordering::Relaxed);
    put(&STDOUT_PLACE, Some(place.clone()));
    Ok(place)
}

/// Writes what the run left at [`stdout_place`] to standard output.
pub fn flush_stdout() -> Outcome {
    let Some(place) = get(&STDOUT_PLACE) else { return Ok(()) };
    if output::held_dir(std::path::Path::new(&place)) {
        return Err(Failure::Failed("the result is a folder, which cannot go to standard output: give -o a path".into()));
    }
    let Some(bytes) = output::held(std::path::Path::new(&place)) else { return Ok(()) };
    if output::dry_run() {
        note(&format!("would write {} bytes to standard output", bytes.len()));
        return Ok(());
    }
    write_stdout_binary(&bytes)
}

/// Reports what a dry run left undone, one note per change.
pub fn report_dry_run() {
    if !output::dry_run() {
        return;
    }
    let (planned, more) = output::planned();
    for p in &planned {
        let path = p.path.display();
        match (p.action, p.bytes) {
            (output::Action::Write, Some(n)) => note(&format!("would write {path} ({n} bytes)")),
            (output::Action::Write, None) => note(&format!("would write {path}")),
            (output::Action::CreateFolder, _) => note(&format!("would create the folder {path}")),
            (output::Action::Remove, _) => note(&format!("would remove {path}")),
        }
    }
    if more > 0 {
        note(&format!("and {more} more {changes}", changes = glyphcraft_engine::model::noun(more, "change", "changes")));
    }
    if planned.is_empty() && !STDOUT_TAKEN.load(Ordering::Relaxed) {
        note("would write nothing");
    }
}

/// `value`, an object, with the keys every `--json` result has (`cli.global.json`): `input`,
/// `ok`, `outputs`, `warnings` and `errors`. Keys it has stay, except that `warnings` and `errors`
/// are always lists: a command that counts them gives its `diagnostics` of that severity.
pub fn with_result_keys(value: &Value) -> Value {
    let Value::Object(given) = value else { return value.clone() };
    let mut map = given.clone();
    let path = |v: &Value| v.as_str().map(str::to_string).or_else(|| v.get("path").and_then(Value::as_str).map(str::to_string));
    let listed = |key: &str| -> Vec<String> { given.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(path).collect() };
    if !map.contains_key("outputs") {
        let mut outputs = listed("files");
        outputs.extend(given.get("output").and_then(path));
        map.insert("outputs".into(), json!(outputs));
    }
    if !map.contains_key("input") {
        let named = ["source", "font"].iter().find_map(|k| given.get(*k).and_then(Value::as_str).map(str::to_string));
        let input = named.or_else(|| INPUT.with(|i| i.borrow().clone()));
        map.insert("input".into(), json!(input));
    }
    map.entry("ok").or_insert(json!(true));
    for (key, severity) in [("warnings", "warning"), ("errors", "error")] {
        if matches!(given.get(key), None | Some(Value::Null | Value::Number(_))) {
            map.insert(key.into(), json!(diagnostics_of(given, severity)));
        }
    }
    Value::Object(map)
}

/// The messages of `severity` among the `diagnostics` of a result, each with its place.
fn diagnostics_of(result: &serde_json::Map<String, Value>, severity: &str) -> Vec<String> {
    result
        .get("diagnostics")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|d| d.get("severity").and_then(Value::as_str) == Some(severity))
        .map(|d| format!("{}{}", diagnostic_place(d), d.get("message").and_then(Value::as_str).unwrap_or_default()))
        .collect()
}

/// `file:line:column: ` of a diagnostic, as far as it says.
pub fn diagnostic_place(d: &Value) -> String {
    let number = |key: &str| d.get(key).and_then(Value::as_u64);
    match (d.get("file").and_then(Value::as_str), number("line"), number("column")) {
        (Some(file), Some(line), Some(column)) => format!("{file}:{line}:{column}: "),
        (Some(file), _, _) => format!("{file}: "),
        _ => String::new(),
    }
}

/// With `--json`, prints the result object of an input that failed.
pub fn report_failure(input: Option<&str>, failure: &Failure) {
    let shown = matches!(failure, Failure::Input(_) | Failure::Failed(_));
    if wants_json() && shown && !REPORTED.load(Ordering::Relaxed) {
        let mut value = json!({"input": input, "ok": false, "outputs": [], "warnings": [], "errors": [failure.message()]});
        if let Some(map) = value.as_object_mut() {
            map.extend(error_place(input, failure.message()));
        }
        let _ = out(&value.to_string());
    }
}

/// The place an error message names, as the `--json` keys `file`, `table`, `glyph` and `line`:
/// each only when the message says it (`file` falls back to the input). Messages name a place as
/// `path:12:`, `line 12`, glyph `A` and table `GPOS`, in the spellings the readers and the
/// compiler use.
fn error_place(input: Option<&str>, message: &str) -> serde_json::Map<String, Value> {
    let mut place = serde_json::Map::new();
    let numbers_after = |marker: &str| -> Option<u64> {
        let rest = message.split(marker).nth(1)?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let quoted_after = |marker: &str| -> Option<String> {
        let rest = message.split(marker).nth(1)?.trim_start();
        let mut chars = rest.chars();
        let open = chars.next().filter(|c| matches!(c, '`' | '\'' | '"'))?;
        let close = if open == '`' { '`' } else { open };
        let name: String = chars.take_while(|c| *c != close).collect();
        (!name.is_empty() && name.len() <= 255).then_some(name)
    };
    // `path:12:` or `path:12:3:`: the file and the line of a reader's message.
    let mut located = None;
    for (at, _) in message.match_indices(':') {
        let digits: String = message.get(at.saturating_add(1)..).unwrap_or_default().chars().take_while(char::is_ascii_digit).collect();
        let after = message.get(at.saturating_add(1).saturating_add(digits.len())..).unwrap_or_default();
        if !digits.is_empty() && (after.starts_with(':') || after.starts_with(' ')) && at > 0 {
            let head = message.get(..at).unwrap_or_default();
            let start = head.rfind(char::is_whitespace).map_or(0, |i| i.saturating_add(1));
            located = digits.parse::<u64>().ok().map(|line| (head.get(start..).unwrap_or_default().to_string(), line));
            break;
        }
    }
    if let Some((file, line)) = &located {
        place.insert("file".into(), json!(file));
        place.insert("line".into(), json!(line));
    } else {
        if let Some(input) = input {
            place.insert("file".into(), json!(input));
        }
        if let Some(line) = numbers_after("line ") {
            place.insert("line".into(), json!(line));
        }
    }
    if let Some(glyph) = quoted_after("glyph") {
        place.insert("glyph".into(), json!(glyph));
    }
    if let Some(table) = quoted_after("table") {
        place.insert("table".into(), json!(table));
    }
    place
}
/// Each stage `--timing` saw: its name, the time spent in it and how often it ran.
static STAGES: Mutex<Vec<(String, Duration, u32)>> = Mutex::new(Vec::new());

/// The number the next traced thread gets.
static NEXT_THREAD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

thread_local! {
    static THREAD: u64 = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
    /// The input the current thread works on, named on each message.
    static INPUT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The PostScript name of the font [`open`] last opened on this thread, named after the input.
    static FONT_NAME: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Applies what the common options asked for.
pub fn configure(setup: Setup) -> Outcome {
    if setup.log_file.is_some() {
        put(&LOG_WANTED, setup.log_file.clone());
    }
    if setup.trace.is_some() {
        put(&TRACE, setup.trace.clone());
        TRACING.store(true, Ordering::Relaxed);
    }
    if let Some(level) = setup.level {
        LEVEL.store(level as u8, Ordering::Relaxed);
    }
    if !setup.modules.is_empty()
        && let Ok(mut modules) = MODULES.lock()
    {
        *modules = setup.modules;
    }
    if let Some(color) = setup.color {
        COLOR.store(
            match color {
                Color::Auto => 0,
                Color::Always => 1,
                Color::Never => 2,
            },
            Ordering::Relaxed,
        );
    }
    if setup.timing {
        TIMING.store(true, Ordering::Relaxed);
    }
    if setup.backtrace {
        // A panic the engine recovers from is reported by the engine; this adds the stack.
        std::panic::set_hook(Box::new(|info| {
            let trace = std::backtrace::Backtrace::force_capture();
            emit("error", Level::Error.style(), &format!("panic: {info}\n{trace}"));
        }));
    }
    Ok(())
}

/// Opens the `--log-file` asked for, once every option that says whether this run writes files
/// has been read.
pub fn open_log_file() -> Outcome {
    let Some(path) = LOG_WANTED.lock().ok().and_then(|mut w| w.take()) else { return Ok(()) };
    if output::dry_run() {
        return output::plan_whole(std::path::Path::new(&path), None).map_err(|e| Failure::Failed(e.to_string()));
    }
    // A subcommand may read its arguments twice: the file opened the first time is kept.
    if let Ok(mut slot) = LOG_FILE.lock()
        && slot.as_ref().is_none_or(|(open, _)| *open != path)
    {
        output::check_clobber(std::path::Path::new(&path)).map_err(|e| Failure::Failed(e.to_string()))?;
        let file = std::fs::File::create(&path).map_err(|e| Failure::Failed(format!("cannot write the log file {path}: {e}")))?;
        *slot = Some((path, file));
    }
    Ok(())
}

/// The current level.
pub fn level() -> Level {
    Level::from_u8(LEVEL.load(Ordering::Relaxed))
}

/// Writes `message` at `level`, when the level is shown.
pub fn log(level: Level, message: &str) {
    if level <= self::level() {
        emit(level.name(), level.style(), message);
    }
}

/// The errors shown, for [`said`].
static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Most of them kept.
const MAX_SAID: usize = 1_000;

/// An error; always shown.
pub fn error(message: &str) {
    if let Ok(mut said) = SAID.lock()
        && said.len() < MAX_SAID
    {
        said.push(message.to_string());
    }
    log(Level::Error, message);
}

/// Whether [`error`] has shown `message`, by itself or after the name of its input: a batch whose
/// inputs all failed ends with the failure of the first.
pub fn said(message: &str) -> bool {
    SAID.lock().is_ok_and(|said| said.iter().any(|s| s.strip_suffix(message).is_some_and(|head| head.is_empty() || head.ends_with(": "))))
}

/// A warning; hidden by `-q`.
pub fn warn(message: &str) {
    log(Level::Warning, message);
}

/// A message shown unless quiet: what was written, what was skipped.
pub fn note(message: &str) {
    log(Level::Note, message);
}

/// An informational message, shown with `-v`.
pub fn detail(message: &str) {
    log(Level::Info, message);
}

/// Debug output, shown with `-vv`.
pub fn debug(message: &str) {
    log(Level::Debug, message);
}

/// Runs `work` with `input` named on every message it writes from this thread.
pub fn with_input<T>(input: &str, work: impl FnOnce() -> T) -> T {
    let previous = INPUT.with(|i| i.replace(Some(input.to_string())));
    let previous_name = FONT_NAME.with(|n| n.replace(None));
    let result = work();
    INPUT.with(|i| i.replace(previous));
    FONT_NAME.with(|n| n.replace(previous_name));
    result
}

/// Whether output written to stdout may carry colour (a diff on the terminal).
pub fn color_stdout() -> bool {
    use_color(std::io::stdout().is_terminal())
}

/// `line` in the ANSI `style`, when `color`.
pub fn paint(color: bool, style: &str, line: &str) -> String {
    if color { format!("\x1b[{style}m{line}\x1b[0m") } else { line.to_string() }
}

/// One line of a unified diff in its usual colour: added green, removed red, hunk headers cyan,
/// file headers bold.
pub fn paint_diff_line(color: bool, line: &str) -> String {
    let style = if line.starts_with("+++") || line.starts_with("---") {
        "1"
    } else if line.starts_with('+') {
        "32"
    } else if line.starts_with('-') {
        "31"
    } else if line.starts_with("@@") {
        "36"
    } else {
        return line.to_string();
    };
    paint(color, style, line)
}

fn use_color(terminal: bool) -> bool {
    match COLOR.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && std::env::var_os("TERM").is_none_or(|t| t != "dumb"),
    }
}

/// The text after the label: `INPUT (POSTSCRIPT-NAME): message`, each part left out when unknown;
/// the input is not repeated when the message already starts with it.
fn line_text(input: Option<&str>, font_name: Option<&str>, message: &str) -> String {
    let Some(input) = input else {
        return match font_name {
            Some(name) => format!("({name}): {message}"),
            None => message.to_string(),
        };
    };
    let who = match font_name {
        Some(name) => format!("{input} ({name})"),
        None => input.to_string(),
    };
    match message.strip_prefix(&format!("{input}:")) {
        Some(rest) => format!("{who}:{rest}"),
        None => format!("{who}: {message}"),
    }
}

/// Writes one line to stderr and to the log file: `glyphcraft-cli: LABEL: INPUT: message`. The
/// input is left out when the message already starts with it.
fn emit(label: &str, style: &str, message: &str) {
    let input = INPUT.with(|i| i.borrow().clone());
    let name = FONT_NAME.with(|n| n.borrow().clone());
    let text = line_text(input.as_deref(), name.as_deref(), message);
    if let Ok(mut slot) = LOG_FILE.lock()
        && let Some((_, file)) = slot.as_mut()
    {
        let _ = writeln!(file, "glyphcraft-cli: {label}: {text}");
    }
    let mut stderr = std::io::stderr().lock();
    let _ = if use_color(stderr.is_terminal()) {
        writeln!(stderr, "glyphcraft-cli: \x1b[{style}m{label}\x1b[0m: {text}")
    } else {
        writeln!(stderr, "glyphcraft-cli: {label}: {text}")
    };
}

/// Runs `work` as the stage `name`: with `--timing`, its time is added to the stage's total.
/// Stages may nest; each counts its own time.
pub fn stage<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let tracing = TRACING.load(Ordering::Relaxed);
    if !TIMING.load(Ordering::Relaxed) && !tracing {
        return work();
    }
    let start = Instant::now();
    let result = work();
    let spent = start.elapsed();
    if tracing
        && let Ok(mut events) = EVENTS.lock()
        && events.len() < MAX_TRACE_EVENTS
    {
        let at = start.saturating_duration_since(*START.get_or_init(Instant::now));
        let micros = |d: Duration| u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
        events.push((name.to_string(), micros(at), micros(spent), THREAD.with(|t| *t)));
    }
    if let Ok(mut stages) = STAGES.lock() {
        let len = stages.len();
        match stages.iter_mut().find(|(n, _, _)| n == name) {
            Some(entry) => {
                entry.1 = entry.1.saturating_add(spent);
                entry.2 = entry.2.saturating_add(1);
            }
            None if len < MAX_STAGES => stages.push((name.to_string(), spent, 1)),
            None => {}
        }
    }
    result
}

/// Writes the `--trace` file: one complete event per stage, as Chrome's trace viewer reads them.
pub fn write_trace() -> Outcome {
    let Some(path) = get(&TRACE) else { return Ok(()) };
    let events = EVENTS.lock().map(|e| e.clone()).unwrap_or_default();
    let events: Vec<Value> = events
        .iter()
        .map(|(name, ts, dur, tid)| json!({"name": name, "cat": "stage", "ph": "X", "ts": ts, "dur": dur, "pid": 1, "tid": tid}))
        .collect();
    let text = json!({"traceEvents": events, "displayTimeUnit": "ms"}).to_string();
    write_atomic(std::path::Path::new(&path), text.as_bytes()).map_err(|e| Failure::Failed(e.to_string()))
}

/// With `--timing`: one line per stage in the order they first ran, then the total since
/// `started`.
pub fn report_timing(started: Instant) {
    if !TIMING.load(Ordering::Relaxed) {
        return;
    }
    let ms = |d: Duration| format!("{:.1} ms", d.as_secs_f64() * 1000.0);
    let stages = STAGES.lock().map(|s| s.to_vec()).unwrap_or_default();
    for (name, spent, runs) in stages {
        let runs = if runs > 1 { format!(" ({runs} runs)") } else { String::new() };
        emit("timing", "1;34", &format!("{name}: {}{runs}", ms(spent)));
    }
    emit("timing", "1;34", &format!("total: {}", ms(started.elapsed())));
}

/// Sends the libraries' `log` messages through [`emit`], filtered by the level and the
/// per-module levels.
struct Bridge;

static BRIDGE: Bridge = Bridge;

impl log::Log for Bridge {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        let rule = MODULES
            .lock()
            .ok()
            .and_then(|m| m.iter().filter(|(name, _)| in_module(metadata.target(), name)).max_by_key(|(name, _)| name.len()).map(|(_, l)| *l));
        from_log(metadata.level()) <= rule.unwrap_or_else(level)
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let level = from_log(record.level());
            emit(level.name(), level.style(), &format!("{}: {}", record.target(), record.args()));
        }
    }

    fn flush(&self) {}
}

fn from_log(level: log::Level) -> Level {
    match level {
        log::Level::Error => Level::Error,
        log::Level::Warn => Level::Warning,
        log::Level::Info => Level::Info,
        log::Level::Debug | log::Level::Trace => Level::Debug,
    }
}

/// Whether a `log` target (`glyphcraft_engine::guard`) lies in `module` (`engine`,
/// `glyphcraft_engine` or `engine::guard`).
fn in_module(target: &str, module: &str) -> bool {
    let under = |t: &str| t.strip_prefix(module).is_some_and(|rest| rest.is_empty() || rest.starts_with("::"));
    under(target) || target.strip_prefix("glyphcraft_").is_some_and(under)
}

/// Installs the `log` bridge; called once at start.
pub fn init() {
    START.get_or_init(Instant::now);
    if log::set_logger(&BRIDGE).is_ok() {
        log::set_max_level(log::LevelFilter::Trace);
    }
}

/// The number of worker threads a `--jobs` value asks for (`cli.global.parallelism`): unset or 0
/// the number of cores, a negative N that many fewer than the cores (at least one), at most
/// [`MAX_JOBS`].
pub fn jobs(value: Option<&str>) -> Result<usize, Failure> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let n: i64 = match value.map(str::trim) {
        None | Some("") => 0,
        Some(v) => v.parse().map_err(|_| usage(format!("--jobs needs a whole number, not `{v}`")))?,
    };
    let jobs = match n {
        0 => cores,
        n if n > 0 => usize::try_from(n).unwrap_or(MAX_JOBS),
        n => cores.saturating_sub(usize::try_from(n.unsigned_abs()).unwrap_or(usize::MAX)).max(1),
    };
    Ok(jobs.clamp(1, MAX_JOBS))
}

/// Runs an engine command; an unknown id gets a hint about window commands.
pub fn execute(session: &mut Session, id: &str, params: &Value) -> Result<Value, Failure> {
    debug(&format!("running {id}"));
    stage(id, || session.execute(id, params)).map_err(|e| match e {
        // Commands that only change the window live in the app, not in the engine.
        glyphcraft_engine::EngineError::UnknownCommand(_) => Failure::Failed(format!(
            "{e} (if it is a window or view command, it needs the open window: `glyphcraft-cli run --connect`, or `glyphcraft-cli mcp`)"
        )),
        other => engine_failure(&other),
    })
}

/// The failure an engine error means (`cli.global.exitCodes`): exit status 3 for an input that
/// could not be read or is not a supported format, else 4. A subcommand that tells usage errors
/// apart looks for those first.
pub fn engine_failure(error: &glyphcraft_engine::EngineError) -> Failure {
    let message = with_causes(error);
    if error.is_input() { Failure::Input(message) } else { Failure::Failed(message) }
}

/// Most causes [`with_causes`] follows.
const MAX_CAUSES: usize = 16;

/// The message of `error` with the causes under it that it does not already name
/// (`cli.global.backtrace`).
fn with_causes(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    for _ in 0..MAX_CAUSES {
        let Some(e) = cause else { break };
        let message = e.to_string();
        if !text.contains(&message) {
            text.push_str(&format!("\n  caused by: {message}"));
        }
        cause = e.source();
    }
    text
}

/// The parameters of `file.open` for `path`. The command line keeps the glyph names the file
/// gives, as the reference compilers do: what it writes names glyphs as its input did.
pub fn open_params(path: &str) -> Value {
    let mut params = json!({"path": path, "keepGlyphNames": true});
    if let (Some(layer), Some(p)) = (layer(), params.as_object_mut()) {
        p.insert("layer".into(), json!(layer));
    }
    params
}

/// Opens `path` as the session's document, and says what the reader left out or replaced.
pub fn open(session: &mut Session, path: &str) -> Result<Value, Failure> {
    let opened = read(session, path)?;
    warn_of(path, &opened);
    Ok(opened)
}

/// The `warnings` of a command's result.
pub fn warnings_of(result: &Value) -> impl Iterator<Item = &str> {
    result.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

/// Says each of the `warnings` of `result`, with the name of its input.
pub fn warn_of(input: &str, result: &Value) {
    with_input(input, || warnings_of(result).for_each(warn));
}

/// Puts the warnings of `opened`, the answer to opening a source, before those of `result`, what
/// was made of it. One that `result` has already is not repeated.
pub fn add_read_warnings(result: &mut Value, opened: &Value) {
    let own: Vec<&str> = warnings_of(result).collect();
    let mut all: Vec<Value> = warnings_of(opened).filter(|w| !own.contains(w)).map(Value::from).collect();
    if all.is_empty() {
        return;
    }
    all.extend(own.into_iter().map(Value::from));
    if let Some(map) = result.as_object_mut() {
        map.insert("warnings".into(), Value::Array(all));
    }
}

/// [`open`] for a command that gives the reader's warnings itself: they are in the answer.
pub fn read(session: &mut Session, path: &str) -> Result<Value, Failure> {
    detail(&format!("opening {path}"));
    let result = stage("file.open", || session.execute("file.open", &open_params(path))).map_err(|e| Failure::Input(with_causes(&e)))?;
    FONT_NAME.with(|n| n.replace(postscript_name(session)));
    detail("opened");
    Ok(result)
}

/// The PostScript name (name ID 6) the open document would compile with, for the log lines.
fn postscript_name(session: &Session) -> Option<String> {
    use glyphcraft_engine::compile::{self, drawing, plan};
    let font = session.font().ok()?;
    let resolved = drawing::resolve(font, &font.default_target().ok()?).ok()?;
    plan::postscript_name_from(Some(font), &resolved, &compile::Options::default()).filter(|n| !n.is_empty())
}

/// The files already warned about, so that a command line read twice warns once.
static MISMATCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Warns when the name of the input `path` says one kind of font file and its first bytes another
/// (`cli.global.inputDetection`): the content decides how it is read. Only regular files are
/// looked at, so that a pipe keeps its bytes.
pub fn warn_mismatch(path: &str) {
    let file = std::path::Path::new(path);
    if !std::fs::metadata(file).is_ok_and(|m| m.is_file()) {
        return;
    }
    let mut head = [0u8; 4];
    if std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut head)).is_err() {
        return;
    }
    let Some(extension) = file.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase) else { return };
    let Some(found) = mismatch(&extension, &head) else { return };
    if let Ok(mut said) = MISMATCHED.lock() {
        if said.len() >= MAX_SAID || said.iter().any(|s| s == path) {
            return;
        }
        said.push(path.to_string());
    }
    warn(&format!("{path}: the name ends in .{extension} and the content is {found}; it is read as {found}"));
}

/// What `head` is, when a file with `extension` should not hold it. An `.otf` may hold either
/// kind of outline. `None` for an extension or a content that is not one of the font files.
fn mismatch(extension: &str, head: &[u8; 4]) -> Option<&'static str> {
    let (found, fits): (&str, &[&str]) = match head {
        [0, 1, 0, 0] | b"true" => ("a TrueType font", &["ttf", "otf"]),
        b"OTTO" => ("an OpenType font with CFF outlines", &["otf"]),
        b"ttcf" => ("a font collection", &["ttc", "otc"]),
        b"wOFF" => ("a WOFF file", &["woff"]),
        b"wOF2" => ("a WOFF2 file", &["woff2"]),
        _ => return None,
    };
    let known = ["ttf", "otf", "ttc", "otc", "woff", "woff2"];
    (known.contains(&extension) && !fits.contains(&extension)).then_some(found)
}

/// The first `N` bytes of an input, a file or what was read from standard input; `None` when it
/// cannot be read or is shorter.
pub fn head<const N: usize>(path: &std::path::Path) -> Option<[u8; N]> {
    let mut head = [0u8; N];
    if let Some(bytes) = output::held(path) {
        head.copy_from_slice(bytes.get(..N)?);
    } else {
        std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).ok()?;
    }
    Some(head)
}

/// Whether an input is there to be read as one file.
pub fn is_input_file(path: &std::path::Path) -> bool {
    output::held_file(path) || path.is_file()
}

/// The number of the collection member `face` names in `input`: a number as it is, else the
/// member with that PostScript name (`cli.global.faceSelection`). A file holding one font has the
/// member 0.
pub fn face_number(input: &str, face: &str) -> Result<u32, Failure> {
    if let Ok(n) = face.parse() {
        return Ok(n);
    }
    let listed = Session::new()
        .execute("collection.list", &json!({ "file": input }))
        .map_err(|e| Failure::Input(format!("--face {face}: the fonts of {input} cannot be listed: {e}")))?;
    let members = listed.get("members").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let named = members.iter().find(|m| m.get("postscriptName").and_then(Value::as_str) == Some(face));
    if let Some(n) = named.and_then(|m| m.get("index")).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()) {
        return Ok(n);
    }
    let names: Vec<&str> = members.iter().filter_map(|m| m.get("postscriptName").and_then(Value::as_str)).take(20).collect();
    Err(usage(format!("{input} has no font with the PostScript name `{face}` (it has: {})", names.join(", "))))
}

/// The bytes of an input: a file, or stdin for `-`. At most [`MAX_INPUT`] bytes.
pub fn read_input(path: &str) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    let limit = MAX_INPUT as u64 + 1;
    let read = if path == "-" {
        std::io::stdin().lock().take(limit).read_to_end(&mut bytes)
    } else {
        std::fs::File::open(path).and_then(|f| f.take(limit).read_to_end(&mut bytes))
    };
    read.map_err(|e| Failure::Input(format!("cannot read {path}: {e}")))?;
    if bytes.len() > MAX_INPUT {
        return Err(Failure::Input(format!("{path} is larger than {MAX_INPUT} bytes")));
    }
    Ok(bytes)
}

/// Writes binary output to stdout (`-o -`). Refused when stdout is a terminal, where it would
/// only garble the screen.
#[allow(dead_code)] // The M12 subcommands that write fonts to stdout.
pub fn write_stdout_binary(bytes: &[u8]) -> Outcome {
    let mut stdout = std::io::stdout().lock();
    if stdout.is_terminal() {
        return Err(usage("refusing to write a binary font to the terminal: redirect stdout or give -o FILE"));
    }
    stdout.write_all(bytes).and_then(|()| stdout.flush()).map_err(|e| Failure::Failed(format!("cannot write to stdout: {e}")))
}

/// Whether the paths name one existing file.
pub fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// With `--json`, prints the result object of the only input, which failed.
pub fn input_failed(input: &str, failure: &Failure) {
    report_failure(Some(input), failure);
    REPORTED.store(true, Ordering::Relaxed);
}

/// Runs `work` on every input with up to `jobs` threads and returns the results in input order,
/// so `--jobs 1` and `--jobs 8` print the same thing.
pub fn batch<T: Send>(inputs: &[String], jobs: usize, work: impl Fn(&str) -> Result<T, Failure> + Sync) -> Result<Vec<Result<T, Failure>>, Failure> {
    if inputs.len() > MAX_BATCH_INPUTS {
        return Err(usage(format!("at most {MAX_BATCH_INPUTS} inputs in one run")));
    }
    if let Ok(mut last) = INPUTS.lock() {
        *last = inputs.to_vec();
    }
    let jobs = jobs.clamp(1, MAX_JOBS).min(inputs.len().max(1));
    // Inputs worked on at once each compile on their own thread only.
    let per_input = if jobs > 1 { 1 } else { 0 };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<Result<T, Failure>>>> = inputs.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let (Some(input), Some(slot)) = (inputs.get(i), slots.get(i)) else { break };
                    let result = with_input(input, || glyphcraft_engine::parallel::with(per_input, || work(input)));
                    if let Ok(mut s) = slot.lock() {
                        *s = Some(result);
                    }
                }
            });
        }
    });
    Ok(slots
        .into_iter()
        .map(|s| s.into_inner().ok().flatten().unwrap_or_else(|| Err(Failure::Failed("a worker stopped before finishing".into()))))
        .collect())
}

/// [`batch_outcome`] of work on `inputs` that did not go through [`batch`].
pub fn outcome_of<T>(inputs: &[String], results: &[Result<T, Failure>]) -> Outcome {
    if let Ok(mut last) = INPUTS.lock() {
        *last = inputs.to_vec();
    }
    batch_outcome(results)
}

/// The outcome of a batch: success when every input succeeded, [`Failure::Partial`] when some
/// failed, the failure itself when all failed.
pub fn batch_outcome<T>(results: &[Result<T, Failure>]) -> Outcome {
    if let Ok(inputs) = INPUTS.lock()
        && inputs.len() == results.len()
    {
        for (input, result) in inputs.iter().zip(results) {
            if let Err(e) = result {
                report_failure(Some(input), e);
            }
        }
        REPORTED.store(results.iter().any(Result::is_err), Ordering::Relaxed);
    }
    let failed: Vec<&Failure> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    match (failed.len(), results.len()) {
        (0, _) => Ok(()),
        (f, n) if f == n => Err(failed.first().map(|f| (*f).clone()).unwrap_or(Failure::Failed("no input".into()))),
        (f, n) => Err(Failure::Partial(format!("{f} of {n} inputs failed"))),
    }
}

#[cfg(test)]
mod place_tests {
    use super::{error_place, line_text};
    use serde_json::json;

    #[test]
    fn a_name_that_disagrees_with_the_content_is_noticed() {
        assert!(super::mismatch("ttf", b"OTTO").is_some());
        assert!(super::mismatch("woff", b"wOF2").is_some());
        assert!(super::mismatch("ttf", b"ttcf").is_some());
        assert_eq!(super::mismatch("otf", &[0, 1, 0, 0]), None, "TrueType outlines in .otf are allowed");
        assert_eq!(super::mismatch("otf", b"OTTO"), None);
        assert_eq!(super::mismatch("bin", b"OTTO"), None);
        assert_eq!(super::mismatch("ttf", b"abcd"), None);
    }

    #[test]
    fn the_warnings_of_opening_a_source_come_first_and_once() {
        let mut result = json!({"warnings": ["b", "c"]});
        super::add_read_warnings(&mut result, &json!({"warnings": ["a", "b"]}));
        assert_eq!(result["warnings"], json!(["a", "b", "c"]));
        let mut result = json!({"path": "x"});
        super::add_read_warnings(&mut result, &json!({"warnings": []}));
        assert_eq!(result, json!({"path": "x"}));
        super::add_read_warnings(&mut result, &json!({"warnings": ["a"]}));
        assert_eq!(result["warnings"], json!(["a"]));
    }

    #[test]
    fn warnings_and_errors_are_lists_of_messages() {
        let counted = json!({"errors": 1, "warnings": 2, "diagnostics": [
            {"severity": "error", "message": "unknown glyph", "file": "a.fea", "line": 3, "column": 7},
            {"severity": "warning", "message": "late statement", "file": "b.fea", "line": null, "column": null},
            {"severity": "warning", "message": "no place", "file": null, "line": null, "column": null},
            {"severity": "note", "message": "harmless", "file": null, "line": null, "column": null},
        ]});
        let v = super::with_result_keys(&counted);
        assert_eq!(v["errors"], json!(["a.fea:3:7: unknown glyph"]));
        assert_eq!(v["warnings"], json!(["b.fea: late statement", "no place"]));
        assert_eq!(v["diagnostics"], counted["diagnostics"]);
        let v = super::with_result_keys(&json!({"warnings": null, "errors": ["kept"]}));
        assert_eq!((&v["warnings"], &v["errors"]), (&json!([]), &json!(["kept"])));
    }

    #[test]
    fn a_line_names_the_input_and_the_font() {
        assert_eq!(line_text(Some("a.ufo"), Some("Foo-Bold"), "no GPOS"), "a.ufo (Foo-Bold): no GPOS");
        assert_eq!(line_text(Some("a.ufo"), None, "a.ufo: bad"), "a.ufo: bad");
        assert_eq!(line_text(Some("a.ufo"), Some("Foo-Bold"), "a.ufo: bad"), "a.ufo (Foo-Bold): bad");
        assert_eq!(line_text(None, Some("Foo-Bold"), "bad"), "(Foo-Bold): bad");
        assert_eq!(line_text(None, None, "bad"), "bad");
    }

    #[test]
    fn an_error_message_gives_its_place() {
        let p = error_place(Some("in.ufo"), "features.fea:12:4: unexpected token in glyph `A.alt`, table `GPOS`");
        assert_eq!(p.get("file"), Some(&json!("features.fea")));
        assert_eq!(p.get("line"), Some(&json!(12)));
        assert_eq!(p.get("glyph"), Some(&json!("A.alt")));
        assert_eq!(p.get("table"), Some(&json!("GPOS")));
        let p = error_place(Some("in.ufo"), "cannot read the font at line 7");
        assert_eq!((p.get("file"), p.get("line"), p.get("glyph")), (Some(&json!("in.ufo")), Some(&json!(7)), None));
        assert_eq!(error_place(None, "broken").len(), 0);
    }
}
