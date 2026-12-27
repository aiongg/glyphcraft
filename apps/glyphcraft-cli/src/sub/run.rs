//! `glyphcraft-cli run` (row `run`): engine commands by id, headless or in the open window, given on the command line or
//! read from a script file.

use super::Subcommand;
use super::run_session::{self, Host};
use crate::io::{self, Failure, Outcome, out, usage};
use crate::{agents, args, options_file, user_settings};
use glyphcraft_engine::file_access::AutomationRoots;
use glyphcraft_engine::format::output;
use glyphcraft_engine::{Session, settings_file};
use glyphcraft_mcp::{Headless, Window};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "run", summary: "Run engine commands on a source, or in the open window", usage: USAGE, options: &[], actions: &[], run };

const USAGE: &str = "\
  glyphcraft-cli run [--connect] [--in FILE]... [--cmd ID [--params JSON | --params-file FILE]]...
                    [--script FILE]... [--keep-going] [--undo-group LABEL] [--session]
                    [--automation-read-root DIR] [--automation-write-root DIR]
                    [--save [FILE]] [--export FILE]... [--settings-dir DIR]
      Headless batch: open FILE (a source) or start a new font, run the steps in order and print
      one JSON result line per engine command. --params - reads the parameters from standard
      input; --params-file reads them from a JSON file, or from a TOML file when its name ends
      in .toml.
      --in is repeatable: every file opens, the last one is the document the steps run on, and
      document.activate switches.
      --connect runs the steps in the open GlyphCraft window, which must let agents in (Settings ›
      AI Agents), inside the folders chosen there. Without --in they run on the font it shows.
      The person sees every step and can undo it. --in, --save and --export name files as from
      this folder; a relative path inside --params or a script is one of the app's own folder, so
      write whole paths there. A `glyphcraft-cli` line runs here as always. It opens no app, and
      does not go with --session, --settings-dir, --dry-run or --no-clobber.
      --undo-group LABEL runs all the engine steps as one command.batch: one undo step labeled
      LABEL, and when a step fails none of them takes effect. It cannot be combined with
      --keep-going or with subcommand lines in a script.
      --session reads requests from standard input after the steps, one JSON line each, and
      answers each on standard output with the same id: {\"id\": 1, \"method\":
      \"engine.execute\", \"params\": {\"command\": ID, \"params\": {...}}} as on the control
      channel (docs/control-protocol.md), or {\"id\": 1, \"command\": ID, \"params\": {...}}. The
      documents stay open between requests; end of input ends the session. Then --save and
      --export apply. No other option or script line can read standard input (-) beside it.
      --automation-read-root and --automation-write-root confine the files the requests read and
      write, as for `control`.
      --script FILE adds the steps of a file, one per line: `ID {JSON}` runs an engine command on
      the open document, `glyphcraft-cli SUBCOMMAND ARGS...` runs a subcommand on its own (not run
      or mcp, and not with -o -). It starts with the common options of the run; its own hold for
      that line only. Blank lines and lines starting with # are skipped.
      A failing step stops the run, and nothing after it runs; with --keep-going the other steps
      run and every failure is reported. Exit status 5 when some steps succeeded and one failed.
      --save writes the document (to FILE, a source such as .glyphcraft, .glyphs or .ufo, or back
      to the file it was opened from) and --export compiles it to a font, both only when every step succeeded.
      --settings-dir DIR: the settings folder whose settings, glyph data and groups apply, and
      where changed settings are written (default: GLYPHCRAFT_SETTINGS_DIR, else the app's
      folder; an empty DIR keeps them in memory).
";

/// The option spellings of `run`, which reads its own arguments.
const SPELLINGS: &[&str] = &[
    "--help",
    "--connect",
    "--in",
    "--cmd",
    "--params",
    "--params-file",
    "--script",
    "--keep-going",
    "--undo-group",
    "--session",
    "--automation-read-root",
    "--automation-write-root",
    "--save",
    "--export",
    "--settings-dir",
];

/// Those of them that take a value ([`args::own_args`]).
const VALUED: &[&str] = &[
    "--in",
    "--cmd",
    "--params",
    "--params-file",
    "--script",
    "--undo-group",
    "--automation-read-root",
    "--automation-write-root",
    "--save",
    "--export",
    "--settings-dir",
];

/// Label of the undo step of `--undo-group` when it is given as the empty string.
const DEFAULT_UNDO_LABEL: &str = "Run";

/// Most steps one script file holds.
pub const MAX_SCRIPT_STEPS: usize = 10_000;

/// One step of a run.
#[derive(Debug)]
enum Step {
    /// An engine command on the open document, with its parameters.
    Engine { id: String, params: Value },
    /// A subcommand and its arguments, from a script line.
    Cli(Vec<String>),
}

/// A step and where it came from: `script.txt:3` for a script line, nothing for `--cmd`.
type Planned = (Option<String>, Step);

fn run(args: &[String]) -> Outcome {
    let args = args::own_args(args, SPELLINGS, VALUED)?;
    let mut connect = false;
    let mut inputs: Vec<String> = Vec::new();
    let mut steps: Vec<Planned> = Vec::new();
    // The `--cmd` step that a `--params` would set.
    let mut last_cmd: Option<usize> = None;
    let mut save: Option<Option<String>> = None;
    let mut exports = Vec::new();
    let mut keep_going = false;
    let mut undo_group: Option<String> = None;
    let mut session = false;
    let (mut read_root, mut write_root): (Option<String>, Option<String>) = (None, None);
    let mut settings_dir: Option<String> = None;
    // Known before anything is read: reading standard input to its end here would leave the session no requests.
    let serves = args.iter().any(|a| a == "--session");
    let not_the_requests = |flag: &str, value: &str| {
        if serves && value == "-" {
            return Err(usage(format!("{flag} - reads standard input, which --session reads its requests from: give a file")));
        }
        Ok(())
    };
    let mut it = args.iter().peekable();
    while let Some(arg) = it.next() {
        let flag = arg.as_str();
        match flag {
            "-h" | "--help" => return out(&super::help(&SUBCOMMAND)),
            "--connect" => connect = true,
            "--in" => {
                let path = it.next().ok_or_else(|| usage("--in needs a file"))?;
                not_the_requests("--in", path)?;
                inputs.push(path.clone());
            }
            "--cmd" => {
                let id = it.next().ok_or_else(|| usage("--cmd needs a command id"))?.clone();
                last_cmd = Some(steps.len());
                steps.push((None, Step::Engine { id, params: json!({}) }));
            }
            "--params" => {
                let text = it.next().ok_or_else(|| usage("--params needs a JSON object, or - for standard input"))?;
                not_the_requests("--params", text)?;
                let value = if text == "-" {
                    serde_json::from_slice(&io::read_input("-")?)
                        .map_err(|e| usage(format!("the parameters on standard input are not valid JSON: {e}")))?
                } else {
                    serde_json::from_str(text).map_err(|e| usage(format!("--params is not valid JSON: {e}")))?
                };
                set_params(&mut steps, last_cmd, value, "--params")?;
            }
            "--params-file" => {
                let path = it.next().ok_or_else(|| usage("--params-file needs a file"))?;
                not_the_requests("--params-file", path)?;
                let value = options_file::read_params(path)?;
                set_params(&mut steps, last_cmd, value, "--params-file")?;
            }
            "--script" => {
                let path = it.next().ok_or_else(|| usage("--script needs a file"))?;
                not_the_requests("--script", path)?;
                steps.extend(read_script(path)?);
                last_cmd = None;
            }
            "--keep-going" => keep_going = true,
            "--undo-group" => {
                let label = it.next().ok_or_else(|| usage("--undo-group needs a label"))?;
                undo_group = Some(if label.is_empty() { DEFAULT_UNDO_LABEL.to_string() } else { label.clone() });
            }
            "--session" => session = true,
            "--automation-read-root" | "--automation-write-root" => {
                let dir = it.next().cloned().ok_or_else(|| usage(format!("{flag} needs a folder")))?;
                let slot = if flag == "--automation-read-root" { &mut read_root } else { &mut write_root };
                if slot.replace(dir).is_some() {
                    return Err(usage(format!("{flag} is given twice: it takes one folder")));
                }
            }
            "--save" => save = Some(it.next_if(|next| !next.starts_with("--")).cloned()),
            "--export" => exports.push(it.next().ok_or_else(|| usage("--export needs a file"))?.clone()),
            "--settings-dir" => settings_dir = Some(it.next().ok_or_else(|| usage("--settings-dir needs a folder"))?.clone()),
            other => return Err(usage(format!("unknown run option `{other}`"))),
        }
    }
    if connect {
        let headless = [
            (session, "--session"),
            (settings_dir.is_some(), "--settings-dir"),
            (output::dry_run(), "--dry-run"),
            (output::no_clobber(), "--no-clobber"),
        ];
        if let Some((_, option)) = headless.iter().find(|(given, _)| *given) {
            return Err(usage(format!("--connect runs the steps in the open window, where {option} does not apply")));
        }
    }
    if undo_group.is_some() {
        if keep_going {
            return Err(usage("--undo-group keeps nothing when a step fails; it cannot be combined with --keep-going"));
        }
        if let Some((origin, _)) = steps.iter().find(|(_, step)| matches!(step, Step::Cli(_))) {
            let place = origin.as_deref().unwrap_or("a step");
            return Err(usage(format!("{place}: --undo-group groups engine commands; a subcommand line cannot be part of it")));
        }
    }
    if session && let Some((origin, _)) = steps.iter().find(|(_, step)| matches!(step, Step::Cli(words) if words.iter().any(|w| w == "-"))) {
        let place = origin.as_deref().unwrap_or("a step");
        return Err(usage(format!("{place}: - reads standard input, which --session reads its requests from: give a file")));
    }
    if !session && (read_root.is_some() || write_root.is_some()) {
        return Err(usage("--automation-read-root and --automation-write-root confine the requests of --session"));
    }
    let roots = AutomationRoots::new(read_root.as_deref().map(Path::new), write_root.as_deref().map(Path::new)).map_err(Failure::Failed)?;
    if let Some(roots) = &roots {
        io::note(&roots.describe());
    }
    let will_write = save.is_some() || !exports.is_empty();
    // Said before the steps run: the save would refuse the name after them.
    if let Some(path) = save.iter().flatten().find(|path| is_finished_font(path)) {
        return Err(usage(format!("--save writes a source, not a finished font: use --export {path}")));
    }
    if connect {
        // The window works in a folder of its own.
        for path in inputs.iter_mut().chain(save.as_mut().and_then(Option::as_mut)).chain(&mut exports) {
            *path = whole_path(path)?;
        }
        let dir = settings_file::settings_dir().ok_or_else(|| Failure::Failed("there is no settings folder, by which the window is found".into()))?;
        let mut window = agents::open_window(&dir).map_err(Failure::Failed)?;
        run_steps(&mut window, &inputs, &steps, keep_going, undo_group.as_deref(), will_write)?;
        return finish(&mut window, save, exports);
    }
    // The session is shared so that --session can serve requests on it and the run can still save it.
    let host: Host = Rc::new(RefCell::new(Headless::new()));
    // Before the document opens, so the user's glyph data names its glyphs.
    let mut folder = user_settings::open(&mut host.borrow_mut().0, settings_dir.as_deref());
    let result = (|| {
        run_steps(&mut host.borrow_mut().0, &inputs, &steps, keep_going, undo_group.as_deref(), will_write)?;
        if session {
            run_session::serve(&host, roots)?;
        }
        finish(&mut host.borrow_mut().0, save, exports)
    })();
    user_settings::save(&mut folder, &host.borrow().0);
    result
}

/// What the steps run in.
trait Steps {
    /// Before the steps of a run that opens no file.
    fn begin(&mut self) -> Outcome;
    fn open(&mut self, path: &str) -> Outcome;
    fn execute(&mut self, id: &str, params: &Value) -> Result<Value, Failure>;
}

impl Steps for Session {
    fn begin(&mut self) -> Outcome {
        io::execute(self, "file.new", &json!({})).map(|_| ())
    }
    fn open(&mut self, path: &str) -> Outcome {
        io::open(self, path).map(|_| ())
    }
    fn execute(&mut self, id: &str, params: &Value) -> Result<Value, Failure> {
        io::execute(self, id, params)
    }
}

impl Steps for Window {
    /// The steps run on the font the window shows.
    fn begin(&mut self) -> Outcome {
        Ok(())
    }
    fn open(&mut self, path: &str) -> Outcome {
        io::detail(&format!("opening {path} in the window"));
        io::stage("file.open", || self.call("engine.execute", &json!({"command": "file.open", "params": io::open_params(path)})))
            .map(|opened| io::warn_of(path, &opened))
            .map_err(Failure::Input)
    }
    fn execute(&mut self, id: &str, params: &Value) -> Result<Value, Failure> {
        io::debug(&format!("running {id} in the window"));
        io::stage(id, || self.call("engine.execute", &json!({"command": id, "params": params}))).map_err(Failure::Failed)
    }
}

/// `path` as the window needs it, which has another working directory.
fn whole_path(path: &str) -> Result<String, Failure> {
    if path == "-" {
        return Err(usage("--connect: the window cannot use this command's standard input and output (-): give a file"));
    }
    let whole = std::path::absolute(path).map_err(|e| Failure::Input(format!("{path}: {e}")))?;
    whole.into_os_string().into_string().map_err(|_| Failure::Input(format!("{path}: the folder's name is not Unicode")))
}

/// Opens `inputs` (else what [`Steps::begin`] gives) in `session` and runs the steps on the last one opened. With
/// `undo_group` the engine steps are one `command.batch` of that label. `will_write` says whether a
/// save or export follows, for the message of a run that failed.
fn run_steps(session: &mut dyn Steps, inputs: &[String], steps: &[Planned], keep_going: bool, undo_group: Option<&str>, will_write: bool) -> Outcome {
    if inputs.is_empty() {
        session.begin()?;
    }
    for path in inputs {
        session.open(path)?;
    }
    if let Some(label) = undo_group {
        return run_group(session, steps, label);
    }
    let total = steps.len();
    let mut done = 0usize;
    let mut failed = 0usize;
    for (n, (origin, step)) in steps.iter().enumerate() {
        let result = match origin {
            Some(origin) => io::with_input(origin, || run_step(session, step)),
            None => run_step(session, step),
        };
        let Err(failure) = result else {
            done += 1;
            continue;
        };
        let place = origin.as_ref().map(|o| format!("{o}: ")).unwrap_or_default();
        let what = match step {
            Step::Engine { id, .. } => format!("step `{id}`"),
            Step::Cli(words) => format!("`glyphcraft-cli {}`", words.join(" ")),
        };
        if keep_going {
            io::error(&format!("{place}{what} failed: {}", failure.message()));
            failed += 1;
            continue;
        }
        let failure = prefixed(failure, &format!("{place}{what} failed, nothing after it ran: "));
        if done == 0 {
            return Err(failure);
        }
        io::error(failure.message());
        return Err(Failure::Partial(format!("step {} of {total} failed after {done} succeeded", n.saturating_add(1))));
    }
    if failed > 0 {
        let skipped = if will_write { "; nothing was saved or exported" } else { "" };
        return Err(if done == 0 {
            Failure::Failed(format!("all {total} steps failed{skipped}"))
        } else {
            Failure::Partial(format!("{failed} of {total} steps failed{skipped}"))
        });
    }
    Ok(())
}

/// Runs the engine `steps` as one `command.batch` and prints one result line per step. When a step
/// fails the batch takes none of them.
fn run_group(session: &mut dyn Steps, steps: &[Planned], label: &str) -> Outcome {
    let mut batch = Vec::with_capacity(steps.len());
    for (_, step) in steps {
        if let Step::Engine { id, params } = step {
            batch.push(json!({"command": id, "params": params}));
        }
    }
    if batch.is_empty() {
        return Ok(());
    }
    let result = session
        .execute("command.batch", &json!({"label": label, "steps": batch}))
        .map_err(|failure| prefixed(failure, "the steps were undone, nothing was kept: "))?;
    let results = result.get("results").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    for (step, result) in batch.iter().zip(results) {
        out(&json!({"command": step.get("command"), "result": result}).to_string())?;
    }
    Ok(())
}

/// Whether `path` has the ending of a font that --export compiles.
fn is_finished_font(path: &str) -> bool {
    let ending = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default();
    ["ttf", "otf", "woff", "woff2"].iter().any(|e| e.eq_ignore_ascii_case(ending))
}

/// Saves and exports the document after a run whose steps all succeeded.
fn finish(session: &mut dyn Steps, save: Option<Option<String>>, exports: Vec<String>) -> Outcome {
    if let Some(path) = save {
        let result = session.execute("file.save", &io::save_params(json!({"path": path})))?;
        out(&json!({"command": "file.save", "result": result}).to_string())?;
    }
    for path in exports {
        let result = session.execute("file.exportStatic", &json!({"destination": path}))?;
        out(&json!({"command": "file.exportStatic", "result": result}).to_string())?;
    }
    Ok(())
}

/// Gives the `--cmd` step `last_cmd` its parameters.
fn set_params(steps: &mut [Planned], last_cmd: Option<usize>, value: Value, option: &str) -> Outcome {
    match last_cmd.and_then(|i| steps.get_mut(i)) {
        Some((_, Step::Engine { params, .. })) => {
            *params = value;
            Ok(())
        }
        _ => Err(usage(format!("{option} must follow a --cmd"))),
    }
}

/// The steps of a script file. A line that cannot be read is a usage error naming it, before any
/// step runs.
fn read_script(path: &str) -> Result<Vec<Planned>, Failure> {
    let text = args::read_small(path)?;
    let mut steps = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if steps.len() >= MAX_SCRIPT_STEPS {
            return Err(usage(format!("{path}: more than {MAX_SCRIPT_STEPS} steps")));
        }
        let origin = format!("{path}:{}", n.saturating_add(1));
        let words = args::split_words(line);
        let step = if words.first().is_some_and(|w| w == "glyphcraft-cli") {
            let rest: Vec<String> = words.into_iter().skip(1).collect();
            let name = rest.first().ok_or_else(|| usage(format!("{origin}: a subcommand must follow glyphcraft-cli")))?;
            let sub = super::lookup(name).map_err(|e| usage(format!("{origin}: {}", e.message())))?;
            let Some(sub) = sub else { return Err(usage(format!("{origin}: unknown subcommand `{name}`"))) };
            if sub.name == "run" || sub.name == "mcp" {
                return Err(usage(format!("{origin}: a script cannot run `{}`", sub.name)));
            }
            Step::Cli(rest)
        } else {
            let (id, params) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let params = match params.trim() {
                "" => json!({}),
                text => serde_json::from_str(text).map_err(|e| usage(format!("{origin}: the parameters of `{id}` are not valid JSON: {e}")))?,
            };
            Step::Engine { id: id.to_string(), params }
        };
        steps.push((Some(origin), step));
    }
    Ok(steps)
}

/// Runs one step: an engine command prints its result line; a subcommand prints what it prints.
fn run_step(session: &mut dyn Steps, step: &Step) -> Outcome {
    match step {
        Step::Engine { id, params } => {
            let result = session.execute(id, params)?;
            out(&json!({"command": id, "result": result}).to_string())
        }
        Step::Cli(words) => {
            let Some((name, rest)) = words.split_first() else { return Err(usage("an empty command line")) };
            let sub = super::lookup(name)?.ok_or_else(|| usage(format!("unknown subcommand `{name}`")))?;
            match super::run(sub, rest) {
                Err(Failure::Done) => Ok(()),
                other => other,
            }
        }
    }
}

/// `failure` with `prefix` before its message.
fn prefixed(failure: Failure, prefix: &str) -> Failure {
    match failure {
        Failure::Usage(m) => Failure::Usage(format!("{prefix}{m}")),
        Failure::Input(m) => Failure::Input(format!("{prefix}{m}")),
        Failure::Failed(m) => Failure::Failed(format!("{prefix}{m}")),
        Failure::Found(m) => Failure::Found(format!("{prefix}{m}")),
        Failure::Partial(m) => Failure::Partial(format!("{prefix}{m}")),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_lines_become_steps_and_bad_lines_are_refused() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-cli-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("steps.txt");
        std::fs::write(&script, "# build a glyph\nglyph.newGlyph {\"name\": \"A.alt\"}\n\nfile.new\nglyphcraft-cli info \"My Font.ttf\"\n").unwrap();
        let path = script.to_str().unwrap();
        let steps = read_script(path).unwrap();
        assert_eq!(steps.len(), 3);
        assert!(
            matches!(&steps[0], (Some(o), Step::Engine { id, params }) if o.ends_with("steps.txt:2") && id == "glyph.newGlyph" && params["name"] == "A.alt")
        );
        assert!(matches!(&steps[1], (_, Step::Engine { params, .. }) if params == &json!({})), "no parameters is an empty object");
        assert!(matches!(&steps[2], (_, Step::Cli(words)) if words == &["info", "My Font.ttf"]), "quotes group words");

        for bad in ["glyph.newGlyph {not json", "glyphcraft-cli run --cmd x", "glyphcraft-cli nosuch", "glyphcraft-cli"] {
            std::fs::write(&script, format!("file.new\n{bad}\n")).unwrap();
            let e = read_script(path).unwrap_err();
            assert_eq!(e.exit_code(), 2, "{bad}");
            assert!(e.message().contains("steps.txt:2"), "the message names the line: {}", e.message());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
