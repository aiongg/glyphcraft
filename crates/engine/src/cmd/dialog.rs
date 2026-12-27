//! The dialog commands (`crate::dialog`), in two sets.
//!
//! `dialog.describe`, `dialog.check` and `dialog.params` are queries and keep no state: a UI shows the fields
//! `dialog.describe` gives, checks what the person types with `dialog.check`, and runs what `dialog.params` returns when
//! OK is pressed. Previewing while the dialog is open is the caller's: run the returned command inside
//! `Session::begin`/`preview`.
//!
//! `dialog.open`, `dialog.set`, `dialog.tab`, `dialog.confirm` and `dialog.cancel` work on a dialog the session keeps,
//! with its live preview (`crate::dialog::session`). [`session_command`] runs them: [`Session::execute`] hands them
//! over before it starts a command, since an interaction cannot begin inside one.

use serde_json::{Map, Value, json};

use super::*;
use crate::EngineError;
use crate::dialog::form::{self, Built, FieldErrors};
use crate::dialog::session::ConfirmDialog as _;
use crate::dialog::session::Opening;
use crate::dialog::spec::DialogSpec;
use crate::params::Params;

/// Most target sets `also` may give (the steps of one `command.batch`).
const MAX_TARGET_SETS: usize = 1024;
/// Most entries `values` may hold.
const MAX_VALUES: usize = 4 * crate::dialog::fields::MAX_FIELDS;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "dialog.describe",
            "Describe Dialog",
            [],
            None,
            "{dialog?: id | command?: id | after?: {command, request?, result}, tab?: id | position, params?: {}, glyphs?: [names], master?: id} (a filter module's form is command plugin.runFilter with params {id}; a macro's arguments are command script.run with params {macro: a name in the Macros folder, or the macro itself}) what a dialog shows → {id, title, command, through?: id (the command dialog.params names instead of `command`: kerning.batchPlan, whose reply is the run), mode: \"preview\" | \"runOnOk\", buttons: {ok, cancel}, message?, third?: {id, caption, key, ok, value} (a third button that answers field `key`), actions: [{id, label, command}], tabs?: {active, list: [{id, label, dialog}]}, fields: [{key, label, kind: \"number\" | \"integer\" | \"bool\" | \"lock\" | \"text\" | \"choice\" | \"multi\" | \"folder\" | \"openFile\" | \"saveFile\" | \"order\" | \"list\" | \"custom\", min?, max?, step?, max? (text length), lines?, choices?: [{value, label}], extensions?, labels?, rows?, select?, custom?: id (a kind the UI draws itself: \"ruleTree\", \"predicate\"…), default, doc, group?, sameAs?, lockedWith?: key (the lock that ties this field to others), links?: [keys] (on a lock: the fields it ties), readOnly?, required? (OK is refused while the value is null)}], values: {key: value} (what it opens with), targets: {…} (the given parameters that are no field's), needsDestination: [keys] (folder or save fields still empty), needsTargets: bool (a previewing dialog given nothing to act on)}; null when `after` names a result that asks nothing, or `command` runs without its dialog here (file.exportAll when every open document has its own export folder)",
            always,
            describe
        ),
        cmd!(
            query "dialog.check",
            "Check Dialog Values",
            [],
            None,
            "{dialog? | command? | after?, tab?, params?, glyphs?, master? (as dialog.describe), values: {key: value} (the fields that changed; the others keep what the dialog opens with), changed?: key (the field just typed into, which linked fields follow)} → {ok: bool, errors: [{key: field key | null (the dialog's own), text}], values: {key: value} (every field, checked and brought in step: a closed lock copies one field into another; fields whose value did not fit keep the opening value)}",
            always,
            check
        ),
        cmd!(
            query "dialog.params",
            "Dialog Command",
            [],
            None,
            "{dialog? | command? | after?, tab?, params?, glyphs?, master?, values?, changed? (as dialog.check), button?: \"ok\" | the third button's id, also?: [{targets}] (more sets of targets: the command runs on each as one step)} the run OK makes (for a dialog with `through`, a query to run first) → {command, params} (with `also`: command \"command.batch\", params {label, steps: [{command, params}]}); refused with the first error when a value does not fit",
            always,
            params
        ),
        cmd!(
            "dialog.open",
            "Open Dialog",
            [],
            None,
            "{dialog?: id (e.g. \"dialog.filterRoundCorners\") | command?: the id of the command it runs | after?: {command, request?, result}, tab?: id | position, params?: {} (first values of its fields; the rest, such as glyph, glyphs, layer or points, say what it acts on), glyphs?: [names], master?: id (as dialog.describe), also?: [{targets}] (more sets of targets: the command runs on each as one step)} opens a dialog and keeps it open: a previewing dialog shows its command's result on the font at once, without an undo step. One is open at a time, and until dialog.confirm or dialog.cancel a previewing one holds up the other editing commands. A filter dialog opens with the values of its last OK → {session: number (what the other dialog commands take), errors: [{key: field key | null, text}], preview?: {areas, glyphs, glyphsTruncated?, glyphOrder?} (what the preview changes against the font the dialog opened on), id, title, command, through?, mode, buttons, message?, third?, actions, tabs?, fields, values, targets, needsDestination, needsTargets (as dialog.describe gives them)} | null when `after` asks no question or the command runs without its dialog",
            always,
            in_a_command
        ),
        cmd!(
            "dialog.set",
            "Set Dialog Field",
            [],
            None,
            "{session: number, key: field key, value: the field's value (number fields take typed text)} gives a field of the open dialog a value, brings linked fields in step and previews the command on the font as it was when the dialog opened → {values: {key: value} (every field), errors: [{key: field key | null (the dialog's own, or a preview that failed), text}], preview?: {areas, glyphs, glyphsTruncated?, glyphOrder?}}. A value the field does not take is an error and changes nothing; values that do not fit together, or a command that fails, keep the preview before them on screen and dialog.confirm refuses until they are put right",
            always,
            in_a_command
        ),
        cmd!(
            "dialog.tab",
            "Show Dialog Tab",
            [],
            None,
            "{session: number, index: position | tab id} shows another tab of the open dialog. A tab shown before has its values back; one shown first takes the values of the fields it shares with the tab before it. The reply is dialog.open's, for that tab",
            always,
            in_a_command
        ),
        cmd!(
            "dialog.confirm",
            "Confirm Dialog",
            [],
            None,
            "{session: number, button?: \"ok\" (default) | the third button's id} OK: the preview becomes one undo step, or the command of a runOnOk dialog runs once, and the dialog closes → {confirmed: true, command, params (what ran), changed?: bool (preview: whether the font changed), result? (the command's: of a runOnOk dialog, or of a preview that ran once more for a check it had left out), next?: dialog.open's reply (the question the result asks, now open with a session of its own), nextError?: string (why that question could not open)}. An error keeps the dialog open",
            always,
            in_a_command
        ),
        cmd!(
            "dialog.cancel",
            "Cancel Dialog",
            [],
            None,
            "{session: number} closes the open dialog; the font is the very one the dialog opened on → {cancelled: true}",
            always,
            in_a_command
        ),
    ]
}

/// What a session's dialog command runs as.
type Handler = fn(&mut Session, &Value) -> Result<Value>;

/// The dialog command `id` when it works on the open dialog.
pub(crate) fn session_command(id: &str) -> Option<Handler> {
    Some(match id {
        "dialog.open" => open,
        "dialog.set" => set,
        "dialog.tab" => tab,
        "dialog.confirm" => confirm,
        "dialog.cancel" => cancel,
        _ => return None,
    })
}

/// A dialog command as a step of a batch or a macro, or as a preview.
fn in_a_command(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Interaction("a dialog is opened and answered on its own, never as a step of another command or as a preview".into()))
}

/// The number of the dialog a request names.
fn session_of(p: &Params) -> Result<u64> {
    let number = p.opt_int("session", 1, 1 << 53)?.and_then(|n| u64::try_from(n).ok());
    number.ok_or_else(|| p.bad("`session` is required: the number dialog.open gave"))
}

fn open(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.open", v)?;
    let Some((spec, given)) = named(s, &p)? else { return Ok(Value::Null) };
    let (spec, tabs) = form::resolve(spec, p.get("tab")).map_err(|e| p.bad(e))?;
    let master = p.opt_str("master")?.map(str::to_string);
    let also = target_sets(&p)?;
    s.open_dialog_session("dialog.open", Opening { spec, tabs, given, master, also })
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.set", v)?;
    let (number, key) = (session_of(&p)?, p.str("key")?);
    let value = v.get("value").ok_or_else(|| p.bad("`value` is required"))?;
    s.set_dialog_value("dialog.set", number, key, value)
}

fn tab(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.tab", v)?;
    let number = session_of(&p)?;
    let index = p.get("index").ok_or_else(|| p.bad("`index` is required: a tab's position or id"))?;
    s.show_dialog_tab("dialog.tab", number, index)
}

fn confirm(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.confirm", v)?;
    let number = session_of(&p)?;
    s.confirm_dialog("dialog.confirm", number, p.opt_str("button")?.unwrap_or("ok"))
}

fn cancel(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.cancel", v)?;
    s.cancel_dialog(session_of(&p)?)
}

/// The further sets of targets a request lists in `also`.
fn target_sets(p: &Params) -> Result<Vec<Map<String, Value>>> {
    let sets = p.opt_array("also")?.map(Vec::as_slice).unwrap_or_default();
    if sets.len() > MAX_TARGET_SETS {
        return Err(p.bad(format!("`also` lists at most {MAX_TARGET_SETS} target sets")));
    }
    sets.iter().map(|set| set.as_object().cloned().ok_or_else(|| p.bad("each entry of `also` is an object of targets"))).collect()
}

/// The dialog a request names, and the parameters it opens with; `None` when `after` names a result that asks nothing,
/// or `command` runs without its dialog in this session.
fn named(s: &Session, p: &Params) -> Result<Option<(DialogSpec, Map<String, Value>)>> {
    let mut given = p.opt_object("params")?.cloned().unwrap_or_default();
    let spec = if let Some(after) = p.opt_object("after")? {
        let command = after.get("command").and_then(Value::as_str).ok_or_else(|| p.bad("`after.command` must be a command id"))?;
        let result = after.get("result").ok_or_else(|| p.bad("`after.result` is missing: the result the command returned"))?;
        let request = after.get("request").cloned().unwrap_or(Value::Null);
        let Some((spec, asked)) = crate::dialog::after(command, &request, result) else { return Ok(None) };
        for (key, value) in asked {
            given.entry(key).or_insert(value);
        }
        spec
    } else if let Some(id) = p.opt_str("dialog")? {
        crate::dialog::find(id).ok_or_else(|| p.bad(format!("there is no dialog `{id}`")))?
    } else if let Some(id) = p.opt_str("command")? {
        if crate::dialog::runs_without_dialog(s, id) {
            return Ok(None);
        }
        crate::dialog::for_command(id).ok_or_else(|| p.bad(format!("the command `{id}` has no dialog")))?
    } else {
        return Err(p.bad("give `dialog`, `command` or `after`"));
    };
    // The rows of this dialog's own `glyphs` field are glyphs the font lacks, never the chosen ones.
    if let Some(glyphs) = p.opt_array("glyphs")?.filter(|_| spec.id != crate::dialog::MISSING_GLYPHS)
        && !given.contains_key("glyph")
        && !given.contains_key("glyphs")
    {
        given.insert("glyphs".into(), Value::Array(glyphs.clone()));
    }
    Ok(Some((spec, given)))
}

/// The dialog a request names, built; `None` as for [`named`].
fn built(s: &mut Session, p: &Params) -> Result<Option<Built>> {
    let Some((spec, given)) = named(s, p)? else { return Ok(None) };
    let (spec, tabs) = form::resolve(spec, p.get("tab")).map_err(|e| p.bad(e))?;
    let master = p.opt_str("master")?;
    form::build(s, spec, tabs, &given, master).map(Some).map_err(|e| p.bad(e))
}

/// `built` with `values` applied → the dialog and the errors.
fn checked(s: &mut Session, p: &Params) -> Result<(Built, FieldErrors)> {
    let mut d = built(s, p)?.ok_or_else(|| p.bad("no dialog: the result asks no follow-up question, or the command runs without one"))?;
    let values = p.opt_object("values")?;
    if values.is_some_and(|v| v.len() > MAX_VALUES) {
        return Err(p.bad(format!("`values` holds at most {MAX_VALUES} entries")));
    }
    let values = values.cloned().unwrap_or_default();
    let changed = p.opt_str("changed")?;
    let errors = d.apply(s, &values, changed);
    Ok((d, errors))
}

fn describe(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.describe", v)?;
    Ok(built(s, &p)?.map_or(Value::Null, |d| d.describe()))
}

fn check(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.check", v)?;
    let (d, errors) = checked(s, &p)?;
    let errors: Vec<Value> = errors.into_iter().map(|(key, text)| json!({"key": key, "text": text})).collect();
    Ok(json!({"ok": errors.is_empty(), "errors": errors, "values": d.values}))
}

fn params(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("dialog.params", v)?;
    let (mut d, errors) = checked(s, &p)?;
    if let Some((_, text)) = errors.into_iter().next() {
        return Err(p.bad(text));
    }
    if let Some((key, value)) = d.answer(p.opt_str("button")?.unwrap_or("ok")).map_err(|e| p.bad(e))? {
        d.values.insert(key.into(), json!(value));
    }
    if !d.spec.through.is_empty() && p.get("also").is_some() {
        return Err(p.bad(format!("`also` does not apply: {} takes one set of targets", d.spec.through)));
    }
    Ok(d.run(&target_sets(&p)?))
}
