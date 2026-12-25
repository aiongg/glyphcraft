//! The Script menu's commands over macros (`crate::macros`). Rows: `script.run`,
//! `script.rerunLast`, `script.openScriptsFolder`, `script.reloadScripts`, `script.runActionSet`,
//! `script.saveActionSet`, `script.repeatLastAction`, `script.recordMacro`, `script.parseText`,
//! `script.runText`. `script.runActionSet`
//! and `script.repeatLastAction` are aliases of the macro commands (decision D8).
//!
//! A macro runs as one transaction: its steps run inside the command, so the session's rollback
//! undoes all of them when one fails, and their edits become one undo step per document labelled
//! with the macro's title, as `command.batch` does.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::macro_chosen::{CHOSEN, On, named_letters};
use super::*;
use crate::extensions::{LastRun, LoadedMacro, MacroRun, for_log};
use crate::macros::text::{self as macro_text, ParsedText};
use crate::macros::{
    self, BATCH, BUILT_IN_ARGS, MACRO_EXTENSION, MAX_MACRO_NESTING, MAX_MACRO_RUN_BYTES, MAX_MACRO_RUN_STEPS, MAX_MACRO_TEXT, Macro, MacroError,
    Recording, Step, StepRef,
};
use crate::params::Params;
use crate::{EngineError, work};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "script.run",
            "(script name)",
            [],
            None,
            "{macro: name | path | {title?, description?, args?, requires?, steps: [{command: id, params?: object}]}, module?: id (in place of macro), args?: object, glyphs?: [name], layers?: [id] | \"active\" | \"visible\" | \"masters\", chosen?: {front, glyphs?, editedGlyph?, master?, layer?, side?, selection?, image?} (what the person has chosen, in the keys of commands.resolveTargets), dryRun?: bool} run a macro: `macro` is a macro of the Macros folder (its path there, with or without `.fcmacro`, or its title), a `.fcmacro` file, or the macro itself. Every step's command and every {\"$arg\": name} placeholder is checked first; `args` fill the declared arguments (defaults fill the rest), `glyphs` and `layers` fill the built-in arguments of the same names. In a macro of format version 2 (the version an inline macro has when it names none) a value {\"$step\": n, \"pointer\"?: JSON pointer} takes what step n, an earlier one, returned (the whole result without a pointer); it is filled in just before its step runs, a result with nothing at the pointer fails that step, and dryRun leaves it as written. In format version 3 a parameter {\"$chosen\": word} is what is chosen: `glyph` (the step runs once for each chosen letter), `glyphs`, `layer`, `layers`, `master`, or `points`, `segments`, `shapes`, `anchors` and the other parts chosen in the edited letter; `chosen` tells it, and without it `glyphs` and `layers` do. An action set saved with a `scope` takes its letters and layers from there, the selection from `chosen`; `glyphs` and `layers` given here come first. With nothing chosen, a macro that needs letters is refused. The steps then run in order as one undo step labeled with the title; if one fails, none takes effect and the error names it (steps counted from 1). A macro may run macros 8 deep and never itself. dryRun: return the filled-in steps without running them → {title, steps: count | [{command, params}], results: [value], changed: bool (whether the font did), named?: [name] (when steps name letters themselves: those of them the run changed)}. Or {module: id, args?, glyphs?, layers?, chosen?, dryRun?} run a script module: it reads the font's names, code points, categories, masters, metrics, the selection (`glyphs`, `layers`) and the layers it asks for, and returns the steps, which run the same way; `args` are its parameters. It must be turned on and may run only the commands its manifest lists, each allowed with script.allowCommands; a script that fails changes nothing → {title, module, steps, results, log: [line]}",
            always,
            run
        ).own_text(const { &["results"] }),
        cmd!(
            "script.runText",
            "(macro text)",
            [],
            None,
            "{text: string (at most 4 MiB), first?: line, last?: line, header?: {title?, description?, args?, requires?, scope?}, args?: object, glyphs?: [name], layers?: [id] | \"active\" | \"visible\" | \"masters\", chosen?: object, dryRun?: bool} run lines `first` to `last` of a macro text (counted from 1; default all of them) as one macro, as script.run runs one. A line is a command id then its JSON parameters, or a run-style line (`run --cmd ID --params JSON`, the pair repeated), one step per command; blank lines are skipped. A step reference counts the steps of the lines run. Every line is read and checked first: if one does not read, names an unknown command or an undeclared argument, nothing runs and the error names the line. `header` gives the macro's title (the undo label), description, declared arguments and required modules; `args`, `glyphs`, `layers` and `chosen` fill them as in script.run. The steps run as one undo step; if one fails, none takes effect and the error names its line → {title, steps: count | [{command, params}], results: [value], changed: bool, named?: [name]}",
            always,
            run_text
        ).own_text(const { &["results"] }),
        cmd!(
            query "script.parseText",
            "(read macro text)",
            [],
            None,
            "{text: string (at most 4 MiB), first?: line, last?: line, header?: {args?}} read lines `first` to `last` of a macro text (counted from 1; default all of them) into steps, as script.runText reads them, without running anything. Each line that does not read, names an unknown command or an undeclared argument (of `header.args` or the built-in glyphs and layers) gives an error naming it; at most 100 errors are listed → {lines: count, first, last, steps: [{line, command, params}], errors: [{line, message}]}",
            always,
            parse_text
        ).own_text(const { &["steps"] }),
        cmd!(
            query "script.readText",
            "(macro as text)",
            [],
            None,
            "{macro: name | path} a macro as editor text, the way back from script.parseText: `macro` as script.run names one, in the Macros folder or a `.fcmacro` file. Each step is one line, its command id then its parameters as JSON; `header` holds what the lines do not, to pass to script.parseText and script.runText → {text, header: {title, description, args, requires, scope?}, lines: count}",
            always,
            read_text_of
        ),
        cmd!(
            "script.rerunLast",
            "Re-run Last Script",
            ["Script"],
            Some("Cmd+Alt+R"),
            "{glyphs?: [name], layers?: [id], chosen?: object} run the macro or script module that ran last again with the same arguments; `chosen`, what is chosen now, or `glyphs` and `layers` replace the ones it ran with → as script.run",
            has_last_macro,
            rerun_last
        ).own_text(const { &["results"] }),
        cmd!(
            "script.repeatLastAction",
            "Repeat Actions",
            ["Script"],
            None,
            "{glyphs?: [name], layers?: [id], chosen?: object} the same as script.rerunLast: run the last macro, action set or script module again → as script.run",
            has_last_macro,
            repeat_last
        ).own_text(const { &["results"] }),
        cmd!(
            "script.runActionSet",
            "Run Action Set",
            ["Script"],
            None,
            "{set: name | path | [{command: id, params?: object}], args?: object, glyphs?: [name], layers?: [id] | \"active\" | \"visible\" | \"masters\", chosen?: object, dryRun?: bool} run an action set, which is a macro: a macro of the Macros folder, a `.fcmacro` file or the steps themselves; as script.run → as script.run",
            always,
            run_action_set
        ).own_text(const { &["results"] }),
        cmd!(
            "script.saveActionSet",
            "Save Action Set",
            ["Script"],
            None,
            "{name: string, steps: [{command: id, params?: object}], title?: string, description?: string, args?: object, requires?: [module id], scope?: {glyphs?: \"shown\" | \"selection\" | \"category\" | \"font\", category?: string, layers?: \"active\" | \"visible\" | \"masters\"} (the letters and drawings the set runs on when a run names none), path?: path, replace?: bool} write the steps as a macro file: `path`, or `name`.fcmacro in the Macros folder. Every step's command and placeholder is checked first; an existing file is replaced only with replace: true. A step that names the active document or project by its number is written without it; one for another is refused → {path}",
            always,
            save_action_set
        ).files(const { &[FileParam::write("path")] }).writes_files(),
        cmd!(
            "script.recordMacro",
            "Record Macro",
            ["Script"],
            None,
            "{action: \"start\" | \"stop\" | \"cancel\", name?: string, title?: string, description?: string, replace?: bool} start: record every font-changing command that succeeds from now on, from any surface (queries, undo and redo are left out); a letter, layer, master or part that is what the person has chosen in the window is recorded as {\"$chosen\": word}, so the macro works on what is chosen as it runs, and every other target by name; stop: end the recording and return it as a macro, written as `name`.fcmacro in the Macros folder when `name` is given; cancel: drop it. A recording keeps at most 100,000 steps and 64 MiB of step parameters; past either limit it stops taking steps and stop reports full: true with a message. A command that names an open document or project by its session id is recorded without the id when that was the active one, and is not recorded otherwise; one on the text of a tab in the window is not recorded: leftOut counts both → {recording: bool, macro?, steps?: count, full?: bool, leftOut?: count, message?: string, path?: path}",
            always,
            record_macro
        ).own_text(const { &["macro"] }).writes_files(),
        cmd!(
            "script.openScriptsFolder",
            "Open Scripts Folder",
            ["Script"],
            Some("Cmd+Shift+Y"),
            "{} create the Macros folder when it is missing and return its path; the desktop app then shows it in the file manager → {path}",
            has_macros_dir,
            open_folder
        ),
        cmd!(
            "script.reloadScripts",
            "Reload Scripts",
            ["Script"],
            Some("Cmd+Alt+Shift+Y"),
            "{} read the Macros folder again and rebuild the Script menu's list (the folder is also checked when the app gains focus and every 5 seconds) → {changed: bool, macros: [{path, title, description, error?}]}",
            has_macros_dir,
            reload
        ),
    ]
}

fn has_last_macro(s: &Session) -> std::result::Result<(), String> {
    if s.extensions().last_run.is_some() { Ok(()) } else { Err("no macro or script has run yet".into()) }
}

fn has_macros_dir(s: &Session) -> std::result::Result<(), String> {
    if s.extensions().macros_dir.is_some() { Ok(()) } else { Err("this session has no Macros folder".into()) }
}

/// A macro ready to run, and where it came from.
struct Loaded {
    /// What the self-reference check compares; `None` for a macro given inline.
    key: Option<String>,
    /// What `script.rerunLast` keeps: the macro's path in the Macros folder or its file.
    path: Option<String>,
    m: Arc<Macro>,
}

fn run(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.run", value)?;
    if p.get("module").is_some() {
        return run_module(s, value);
    }
    let spec = p
        .get("macro")
        .ok_or_else(|| p.bad("give `macro` (a macro's name, a path to a macro file or a macro object) or `module` (a script module's id)"))?;
    let loaded = load(s, &p, spec)?;
    let args = call_args(&p)?;
    run_loaded(s, loaded, args, p.get(CHOSEN).cloned(), p.bool_or("dryRun", false)?, None)
}

/// Runs a script module, which takes what is chosen as `glyphs` and `layers`.
fn run_module(s: &mut Session, value: &Value) -> Result<Value> {
    let mut params = value.as_object().cloned().unwrap_or_default();
    if let Some(chosen) = params.remove(CHOSEN).filter(|v| !v.is_null()) {
        On::of(s, &Macro::default(), &mut params, Some(chosen))?;
    }
    super::script_module::run(s, &Params::new("script.run", &Value::Object(params))?)
}

fn run_action_set(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.runActionSet", value)?;
    let set = p.get("set").ok_or_else(|| p.bad("give `set`: an action set's name, a path to its file or its steps"))?;
    let loaded = match set {
        Value::Array(steps) => Loaded { key: None, path: None, m: Arc::new(Macro::from_value(&json!({ "title": "Action Set", "steps": steps }))?) },
        other => load(s, &p, other)?,
    };
    let args = call_args(&p)?;
    run_loaded(s, loaded, args, p.get(CHOSEN).cloned(), p.bool_or("dryRun", false)?, None)
}

fn rerun_last(s: &mut Session, value: &Value) -> Result<Value> {
    rerun(s, Params::new("script.rerunLast", value)?)
}

fn repeat_last(s: &mut Session, value: &Value) -> Result<Value> {
    rerun(s, Params::new("script.repeatLastAction", value)?)
}

fn rerun(s: &mut Session, p: Params) -> Result<Value> {
    let now = p.get(CHOSEN).cloned();
    let (path, m, args, chosen) = match s.extensions().last_run.clone() {
        None => return Err(p.bad("no macro or script has run yet")),
        Some(LastRun::Module(mut params)) => {
            if let Value::Object(map) = &mut params {
                if let Some(now) = now {
                    BUILT_IN_ARGS.iter().for_each(|key| _ = map.remove(*key));
                    map.insert(CHOSEN.into(), now);
                }
                for key in BUILT_IN_ARGS {
                    if let Some(v) = p.get(key) {
                        map.insert((*key).to_string(), v.clone());
                    }
                }
            }
            return run_module(s, &params);
        }
        Some(LastRun::Macro { path, m, args, chosen }) => (path, m, args, chosen),
    };
    let mut args = match args {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    if now.is_some() {
        BUILT_IN_ARGS.iter().for_each(|key| _ = args.remove(*key));
    }
    for key in BUILT_IN_ARGS {
        if let Some(v) = p.get(key) {
            args.insert((*key).to_string(), v.clone());
        }
    }
    run_loaded(s, Loaded { key: None, path, m: Arc::new(*m) }, Value::Object(args), now.or(chosen), false, None)
}

/// The macro `spec` names: one of the Macros folder, a macro file, or the macro itself. Inside a
/// run, each named macro is read once and kept in the run's [`MacroRun`], until it is saved anew or the listing of the
/// Macros folder changes.
fn load(s: &mut Session, p: &Params, spec: &Value) -> Result<Loaded> {
    match spec {
        Value::String(name) => {
            let in_run = !s.batch_is_idle() && !s.extensions().running_macros.is_empty();
            let by_name = format!("name:{name}");
            if in_run && let Some(hit) = s.extensions().macro_run.loaded.get(&by_name) {
                return Ok(Loaded { key: Some(hit.key.clone()), path: Some(hit.path.clone()), m: Arc::clone(&hit.m) });
            }
            let folder_key = s.extensions().find_macro(name).map(|(path, _)| format!("folder:{path}"));
            // A folder macro named by its path, its path without extension and its title is
            // copied once.
            let copied = folder_key.as_ref().filter(|_| in_run).and_then(|key| s.extensions().macro_run.loaded.get(key)).cloned();
            let loaded = match (copied, folder_key) {
                (Some(hit), _) => hit,
                (None, Some(key)) => {
                    let Some((path, m)) = s.extensions().find_macro(name) else { return Err(p.bad(format!("{name}: not found"))) };
                    let loaded = LoadedMacro { key: key.clone(), path: path.to_string(), m: Arc::new(m.clone()) };
                    if in_run {
                        s.extensions_mut().macro_run.loaded.insert(key, loaded.clone());
                    }
                    loaded
                }
                (None, None) => read_file(p, name, if in_run { Some(&mut s.extensions_mut().macro_run.bytes_left) } else { None })?,
            };
            if in_run {
                s.extensions_mut().macro_run.loaded.insert(by_name, loaded.clone());
            }
            Ok(Loaded { key: Some(loaded.key), path: Some(loaded.path), m: loaded.m })
        }
        Value::Object(_) => Ok(Loaded { key: None, path: None, m: Arc::new(Macro::from_value(spec)?) }),
        _ => Err(p.bad("`macro` is a macro's name, a path to a macro file or a macro object")),
    }
}

/// Reads the macro file `name`. Its bytes are taken from `left`, what a run may still read of its
/// [`MAX_MACRO_RUN_BYTES`]; once a file does not fit any more, none is read.
pub(super) fn read_file(p: &Params, name: &str, left: Option<&mut usize>) -> Result<LoadedMacro> {
    let over = || p.bad(format!("{name}: the macro reads more than {} MiB of macro files in all", MAX_MACRO_RUN_BYTES >> 20));
    if left.as_ref().is_some_and(|left| **left == 0) {
        return Err(over());
    }
    if name.len() > MAX_MACRO_TEXT || !(macros::is_macro_file(name) || name.contains(['/', '\\'])) {
        return Err(p.bad(format!("there is no macro named {name:?} in the Macros folder")));
    }
    let path = Path::new(name);
    // `macro` is a name or a path, so no file declaration covers it.
    crate::file_access::check_read(path).map_err(|e| p.bad(e))?;
    let bytes = macros::read_macro_file(path).map_err(|e| p.bad(format!("{name}: {e}")))?;
    if let Some(left) = left {
        let rest = left.checked_sub(bytes.len());
        *left = rest.unwrap_or(0);
        if rest.is_none() {
            return Err(over());
        }
    }
    let m = Macro::parse(&bytes).map_err(|e| p.bad(format!("{name}: {e}")))?;
    Ok(LoadedMacro { key: file_key(path), path: name.to_string(), m: Arc::new(m) })
}

/// The key of the macro file `path` ([`LoadedMacro::key`]).
fn file_key(path: &Path) -> String {
    format!("file:{}", std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).display())
}

/// The arguments of a run: `args`, with `glyphs` and `layers` given beside it.
pub(super) fn call_args(p: &Params) -> Result<Value> {
    let mut args = p.opt_object("args")?.cloned().unwrap_or_default();
    for key in BUILT_IN_ARGS {
        if let Some(v) = p.get(key) {
            args.insert((*key).to_string(), v.clone());
        }
    }
    Ok(Value::Object(args))
}

/// The menu label and undo label of a macro.
fn label_of(m: &Macro, path: Option<&str>) -> String {
    match (m.title.trim(), path) {
        ("", Some(path)) => macros::file_stem(path).to_string(),
        ("", None) => "Macro".to_string(),
        (title, _) => title.to_string(),
    }
}

/// Runs a macro. `chosen`: what the person has chosen ([`On`]). `lines` gives each step's line in a macro text, which
/// errors name in place of the step number.
fn run_loaded(s: &mut Session, loaded: Loaded, args: Value, chosen: Option<Value>, dry_run: bool, lines: Option<&[usize]>) -> Result<Value> {
    let Loaded { key, path, m } = loaded;
    let label = label_of(&m, path.as_deref());
    if let Some(missing) = m.requires.iter().find(|id| s.extensions().registry.get(id).is_none()) {
        return Err(MacroError::MissingModule(missing.clone()).into());
    }
    // Outside a batch no macro is running: anything left on the stack is from a run that was
    // cut short.
    if s.batch_is_idle() {
        s.extensions_mut().running_macros.clear();
    }
    let outermost = s.extensions().running_macros.is_empty();
    if outermost {
        s.extensions_mut().macro_run = MacroRun::default();
    }
    let running = &s.extensions().running_macros;
    if running.len() >= MAX_MACRO_NESTING {
        return Err(MacroError::Nesting.into());
    }
    if let Some(key) = &key
        && running.iter().any(|r| r == key)
    {
        return Err(MacroError::SelfReference(label).into());
    }
    // A macro of a macro works on what the outer one does, unless its step says otherwise.
    let on_what = chosen.clone().or_else(|| s.extensions().macro_run.chosen.clone());
    let mut filled = args.as_object().cloned().unwrap_or_default();
    let on = On::of(s, &m, &mut filled, on_what).map_err(|e| titled(&label, e))?;
    let mut values_left = s.extensions().macro_run.values_left;
    let resolved = m.resolve_within(&Value::Object(filled), &mut values_left).map_err(|e| on.explain(e));
    let resolved = resolved.and_then(|steps| {
        let refs = m.references()?;
        if m.chosen { put_chosen(s.font().ok(), &m, &on, steps, refs, &mut values_left) } else { Ok((steps, refs)) }
    });
    s.extensions_mut().macro_run.values_left = values_left;
    let (steps, refs) = resolved.map_err(|e| titled(&label, e.into()))?;
    if dry_run {
        return Ok(json!({ "title": label, "steps": steps }));
    }
    if outermost {
        s.extensions_mut().macro_run.chosen = on.value().cloned();
    }
    let named = named_letters(&m.steps);
    let before = s.doc().ok().map(|doc| (doc.id, Arc::clone(&doc.font)));
    s.extensions_mut().running_macros.push(key.unwrap_or_default());
    // A panic is caught inside the step, so the batch it started ends with it.
    let ran = super::session::one_step_naming_files(s, &label, "script.run", |s| {
        crate::guard::catch_panic(|| run_steps(s, &steps, &refs, lines))
            .map_err(|panic| EngineError::Internal(format!("the macro `{label}` failed unexpectedly: {panic}")))
            .and_then(|r| r)
    });
    s.extensions_mut().running_macros.pop();
    if outermost {
        // Frees the macros read during the run.
        s.extensions_mut().macro_run = MacroRun::default();
    }
    // The steps filled each other in from the answers as they were. The reply does not say which command gave which.
    let results: Vec<Value> = ran?.into_iter().zip(&steps).map(|(result, step)| crate::file_access::told(&step.command, result)).collect();
    if outermost {
        work::seal()?;
        s.extensions_mut().last_run = Some(LastRun::Macro { path, m: Box::new(Arc::unwrap_or_clone(m)), args, chosen });
    }
    let mut out = json!({ "title": label, "steps": steps.len(), "results": results, "changed": true });
    if let (Some((id, before)), Value::Object(map), Ok(doc)) = (before, &mut out, s.doc())
        && doc.id == id
    {
        map.insert("changed".into(), json!(!Arc::ptr_eq(&before, &doc.font) && !doc.font.same_as(&before)));
        if !named.is_empty() {
            let changed = |name: &&String| before.glyph(name) != doc.font.glyph(name);
            map.insert("named".into(), json!(named.iter().filter(changed).collect::<Vec<_>>()));
        }
    }
    Ok(out)
}

/// `error` with the macro's name in front when it is about what the person chose, which needs no more than that.
fn titled(label: &str, error: EngineError) -> EngineError {
    match error {
        EngineError::BadParams { command, message }
            if message == MacroError::NothingChosen.to_string() || message.ends_with(crate::macros::CHOOSE_FIRST) =>
        {
            EngineError::BadParams { command, message: format!("{label}: {message}") }
        }
        other => other,
    }
}

/// The steps with what is chosen in place of their `$chosen`, and their references to earlier results.
fn put_chosen(
    font: Option<&crate::model::Font>,
    m: &Macro,
    on: &On,
    steps: Vec<Step>,
    mut refs: Vec<Vec<StepRef>>,
    values_left: &mut usize,
) -> std::result::Result<(Vec<Step>, Vec<Vec<StepRef>>), MacroError> {
    let mut out = Vec::with_capacity(steps.len());
    for (i, (raw, step)) in m.steps.iter().zip(steps).enumerate() {
        let n = i + 1;
        let Some((new, runs)) = on.expand(font, raw, &step, n)? else {
            out.push(step);
            continue;
        };
        *values_left = values_left
            .checked_sub(macros::count_values(&new.params, macros::MAX_RESOLVED_VALUES))
            .ok_or_else(|| MacroError::Limit(format!("values once what is chosen is filled in (at most {})", macros::MAX_RESOLVED_VALUES)))?;
        if let Some(refs) = refs.get_mut(i).filter(|refs| !refs.is_empty()) {
            if step.command == BATCH {
                return Err(MacroError::BadChosen { step: n, why: "a batch with `$chosen` in it takes no result of an earlier step".into() });
            }
            if runs > 0 {
                *refs = (0..runs).flat_map(|run| refs.iter().map(move |r| in_batch(r, run))).collect();
            }
        }
        out.push(new);
    }
    Ok((out, refs))
}

/// The reference `r` of a step in the parameters of step `run` (counted from 0) of the batch the step became.
fn in_batch(r: &StepRef, run: usize) -> StepRef {
    use crate::macros::PathPart::{Index, Key};
    let mut path = vec![Key("steps".into()), Index(run), Key("params".into())];
    path.extend(r.path.iter().cloned());
    StepRef { path, ..r.clone() }
}

/// Runs resolved steps in order. `refs` holds each step's references to earlier results (none for
/// a step past its end), filled in just before the step runs. A step the host runs itself fails ([`host_steps`]).
pub(super) fn run_steps(s: &mut Session, steps: &[Step], refs: &[Vec<StepRef>], lines: Option<&[usize]>) -> Result<Vec<Value>> {
    let mut results = Vec::with_capacity(steps.len());
    let mut ran = Ok(());
    for (i, step) in steps.iter().enumerate() {
        let run = &mut s.extensions_mut().macro_run;
        let Some(left) = run.steps_left.checked_sub(1) else {
            ran = Err(EngineError::BadParams {
                command: "script.run".into(),
                message: format!("the macro runs more than {MAX_MACRO_RUN_STEPS} steps in all, counting the steps of the macros it runs"),
            });
            break;
        };
        run.steps_left = left;
        let filled = match refs.get(i).filter(|r| !r.is_empty()) {
            None => Ok(Cow::Borrowed(&step.params)),
            Some(r) => macros::fill_references(&step.params, r, &results, &mut run.values_left, &mut run.result_bytes_left).map(Cow::Owned),
        };
        let params = filled.as_deref().unwrap_or(&step.params);
        s.note_target(&step.command, params);
        let ran_step = match &filled {
            Ok(params) => match host_steps::refuse(s, &step.command, params).and_then(|()| s.execute(&step.command, params)) {
                // A cancel stays a cancel, so the caller can tell it from a step that failed.
                Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
                Ok(v) => macros::hold_result(s.extensions_mut(), &v).map(|()| v),
                Err(e) => Err(e.to_string()),
            },
            Err(why) => Err(why.clone()),
        };
        if s.console_on() {
            let logged = for_log(&step.command, params);
            s.extensions().console.write(&crate::log::command_line(&step.command, &logged, ran_step.as_ref().map_err(Clone::clone)));
        }
        match ran_step {
            Ok(v) => results.push(v),
            Err(e) => {
                let at = match lines.and_then(|l| l.get(i)) {
                    Some(line) => format!("line {line}"),
                    None => format!("step {}", i + 1),
                };
                ran = Err(EngineError::BadParams { command: "script.run".into(), message: format!("{at} (`{}`) failed: {e}", step.command) });
                break;
            }
        }
    }
    ran.map(|()| results)
}

/// The macro text a `script.runText` or `script.parseText` call names, read with its header.
pub(super) fn read_text(p: &Params) -> Result<(ParsedText, Macro)> {
    let text = p.str("text")?;
    let line = |key: &str| -> Result<Option<usize>> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => {
                v.as_u64().and_then(|n| usize::try_from(n).ok()).map(Some).ok_or_else(|| p.bad(format!("`{key}` is a line number, counted from 1")))
            }
        }
    };
    let header = match p.opt_object("header")? {
        None => Macro::default(),
        Some(h) if h.contains_key("steps") => {
            return Err(p.bad("`header` holds the macro's title, description, args and requires; the steps come from `text`"));
        }
        Some(h) => Macro::from_value(&Value::Object(h.clone()))?,
    };
    let parsed = macro_text::parse_text(text, line("first")?, line("last")?, &header).map_err(|e| p.bad(e))?;
    Ok((parsed, header))
}

fn run_text(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.runText", value)?;
    let (parsed, header) = read_text(&p)?;
    let (m, lines) = parsed.into_macro(&header).map_err(|e| p.bad(e))?;
    let args = call_args(&p)?;
    let loaded = Loaded { key: None, path: None, m: Arc::new(m) };
    run_loaded(s, loaded, args, p.get(CHOSEN).cloned(), p.bool_or("dryRun", false)?, Some(&lines))
}

fn parse_text(_s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.parseText", value)?;
    let (parsed, _) = read_text(&p)?;
    Ok(json!({ "lines": parsed.lines, "first": parsed.first, "last": parsed.last, "steps": parsed.steps, "errors": parsed.errors }))
}

fn read_text_of(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.readText", value)?;
    let name = p.str("macro")?;
    let m = load(s, &p, &Value::String(name.to_string()))?.m;
    let text = m.steps.iter().map(macro_text::line_of).collect::<Vec<_>>().join("\n");
    // A step longer than a line may be would not read back.
    if let Some(line) = text.lines().position(|l| l.len() > macro_text::MAX_LINE_BYTES) {
        return Err(p.bad(format!("step {} is longer than the {} bytes a line may have", line + 1, macro_text::MAX_LINE_BYTES)));
    }
    if text.len() > macros::MAX_MACRO_BYTES {
        return Err(p.bad(format!("the macro's text is longer than {} MiB", macros::MAX_MACRO_BYTES >> 20)));
    }
    // Without the paths, a macro saved from this text would lose what follows them.
    if crate::file_access::names_outside(&text) {
        return Err(p.bad("the macro names files outside the folders this request may use, so its text is not told"));
    }
    let mut header = json!({ "title": m.title, "description": m.description, "args": m.args, "requires": m.requires });
    if let (Some(scope), Value::Object(map)) = (&m.scope, &mut header) {
        map.insert("scope".into(), json!(scope));
    }
    Ok(json!({ "text": text, "header": header, "lines": m.steps.len() }))
}

fn macros_dir(s: &Session, p: &Params) -> Result<PathBuf> {
    s.extensions().macros_dir.clone().ok_or_else(|| p.bad("this session has no Macros folder"))
}

/// Checks a macro file name given without its folder or extension.
fn check_name(p: &Params, name: &str) -> Result<()> {
    let bad = name.trim().is_empty()
        || name.len() > 255
        || name.starts_with('.')
        || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'));
    if bad {
        return Err(p.bad(format!("{name:?} cannot be a file name: give a name without folders or the characters / \\ : * ? \" < > |")));
    }
    Ok(())
}

/// Writes `m` to `target`; an existing file only when `replace`.
fn write_macro(p: &Params, target: &Path, m: &Macro, replace: bool) -> Result<()> {
    if !replace && target.exists() {
        return Err(p.bad(format!("{} exists: pass replace: true to overwrite it", target.display())));
    }
    if let Some(parent) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        glyphcraft_format::output::create_dir_all(parent).map_err(|e| EngineError::Io(format!("{}: {e}", parent.display())))?;
    }
    let text = serde_json::to_string_pretty(&m.to_json()).map_err(|e| EngineError::Io(e.to_string()))?;
    #[cfg(not(target_arch = "wasm32"))]
    glyphcraft_format::write_atomic(target, text.as_bytes())?;
    // The web build has no Macros folder; a plain write keeps it compiling.
    #[cfg(target_arch = "wasm32")]
    std::fs::write(target, text.as_bytes()).map_err(|e| EngineError::Io(format!("{}: {e}", target.display())))?;
    Ok(())
}

/// Writes `m` as `name`.fcmacro in the Macros folder and lists it there; returns the path.
fn save_in_folder(s: &mut Session, p: &Params, name: &str, m: &Macro, replace: bool) -> Result<PathBuf> {
    check_name(p, name)?;
    let file = format!("{name}.{MACRO_EXTENSION}");
    let target = macros_dir(s, p)?.join(&file);
    work::seal()?;
    write_macro(p, &target, m, replace)?;
    let ext = s.extensions_mut();
    // A run may have read it by its path, through a link to a file elsewhere too.
    ext.forget_loaded(&file_key(&target));
    ext.put_macro(file, m.clone());
    Ok(target)
}

fn save_action_set(s: &mut Session, value: &Value) -> Result<Value> {
    // Another session gives the ids of the open fonts to other fonts.
    let mut settled = value.clone();
    if let Some(steps) = settled.get_mut("steps").and_then(Value::as_array_mut) {
        let (document, project) = (s.doc().ok().map(|d| d.id), s.active_project().map(|p| p.id));
        crate::extensions::settle_steps(steps, document, project, 1)
            .map_err(|e| Params::new("script.saveActionSet", value).map_or_else(|bad| bad, |p| p.bad(e)))?;
    }
    let value = crate::doc_ref::lasting(s.documents(), "script.saveActionSet", &settled);
    let p = Params::new("script.saveActionSet", &value)?;
    let name = p.str("name")?;
    check_name(&p, name)?;
    let mut set = Map::new();
    set.insert("title".into(), json!(p.opt_str("title")?.unwrap_or(name)));
    set.insert("description".into(), json!(p.opt_str("description")?.unwrap_or("")));
    set.insert("steps".into(), Value::Array(p.array("steps")?.clone()));
    if let Some(args) = p.opt_object("args")? {
        set.insert("args".into(), Value::Object(args.clone()));
    }
    if let Some(requires) = p.opt_strings("requires")? {
        set.insert("requires".into(), json!(requires));
    }
    if let Some(scope) = p.opt_object("scope")? {
        set.insert("scope".into(), Value::Object(scope.clone()));
    }
    let m = Macro::from_value(&Value::Object(set))?;
    m.check()?;
    let replace = p.bool_or("replace", false)?;
    let target = match p.opt_str("path")? {
        Some(path) => {
            let target = PathBuf::from(path);
            write_macro(&p, &target, &m, replace)?;
            let listed = s.extensions().macros_dir.as_ref().and_then(|dir| macros::path_in_folder(dir, &target));
            let ext = s.extensions_mut();
            ext.forget_loaded(&file_key(&target));
            // A file outside the folder that a link in it leads to is listed anew at the next poll only.
            if let Some(listed) = listed {
                ext.put_macro(listed, m);
            }
            target
        }
        None => save_in_folder(s, &p, name, &m, replace)?,
    };
    Ok(json!({ "path": target.display().to_string() }))
}

fn record_macro(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.recordMacro", value)?;
    match p.str("action")? {
        "start" => {
            if s.extensions().recording.is_some() {
                return Err(p.bad("a macro is already being recorded: stop or cancel it first"));
            }
            work::seal()?;
            let letters = s.font().ok().map(|font| font.glyphs.iter().map(|g| g.name.clone()).collect());
            s.extensions_mut().recording = Some(Recording { letters, ..Recording::new() });
            Ok(json!({ "recording": true }))
        }
        "cancel" => {
            let Some(dropped) = s.extensions().recording.as_ref().map(|r| r.steps.len()) else {
                return Err(p.bad("no macro is being recorded"));
            };
            work::seal()?;
            s.extensions_mut().recording = None;
            Ok(json!({ "recording": false, "steps": dropped }))
        }
        "stop" => {
            let Some(recording) = s.extensions().recording.clone() else {
                return Err(p.bad("no macro is being recorded"));
            };
            if !recording.reader.tells_here() {
                return Err(
                    p.bad("the macro being recorded holds steps of the person at the computer: they stop it, or `action` \"cancel\" drops it")
                );
            }
            let name = p.opt_str("name")?;
            let (full, left_out) = (recording.full, recording.left_out);
            let mut m = recording.finish(p.opt_str("title")?.or(name).unwrap_or("Recorded Macro"));
            if let Some(description) = p.opt_str("description")? {
                m.description = description.to_string();
            }
            // The recording is not put back when a command is undone.
            work::seal()?;
            let path = match name {
                Some(name) => Some(save_in_folder(s, &p, name, &m, p.bool_or("replace", false)?)?.display().to_string()),
                None => None,
            };
            s.extensions_mut().recording = None;
            let mut out =
                json!({ "recording": false, "macro": m.to_json(), "steps": m.steps.len(), "full": full, "leftOut": left_out, "path": path });
            let mut messages = Vec::new();
            if full {
                messages.push(format!(
                    "recording stopped taking steps at {} steps or {} MiB of parameters",
                    macros::MAX_RECORDED_STEPS,
                    macros::MAX_RECORDED_BYTES >> 20
                ));
            }
            if left_out > 0 {
                messages.push(format!(
                    "{left_out} {commands} for a document or project that was not the active one, or for the text of a tab in the window",
                    commands = glyphcraft_model::noun(left_out, "command was not recorded: it was", "commands were not recorded: they were")
                ));
            }
            if !messages.is_empty()
                && let Value::Object(map) = &mut out
            {
                map.insert("message".into(), json!(messages.join("; ")));
            }
            Ok(out)
        }
        other => Err(p.bad(format!("`action` is \"start\", \"stop\" or \"cancel\", not {other:?}"))),
    }
}

fn open_folder(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.openScriptsFolder", value)?;
    let dir = macros_dir(s, &p)?;
    crate::extensions::make_own_folder(&dir).map_err(EngineError::Io)?;
    Ok(json!({ "path": dir.display().to_string() }))
}

fn reload(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.reloadScripts", value)?;
    let dir = macros_dir(s, &p)?;
    let (stamps, files) = macros::read_folder(&dir);
    let changed = s.extensions_mut().sync_macros(files, stamps);
    Ok(json!({ "changed": changed, "macros": s.extensions().macros }))
}
