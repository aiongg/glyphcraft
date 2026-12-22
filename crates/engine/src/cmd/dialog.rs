//! The dialog queries: `dialog.describe`, `dialog.check` and `dialog.params` (`crate::dialog`). They keep no state: a
//! UI shows the fields `dialog.describe` gives, checks what the person types with `dialog.check`, and runs what
//! `dialog.params` returns when OK is pressed. Previewing while the dialog is open is the caller's: run the returned
//! command inside `Session::begin`/`preview`.

use serde_json::{Map, Value, json};

use super::*;
use crate::dialog::form::{self, Built};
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
    ]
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

/// What is wrong with the values given: the field it is about, if one, and the message.
type FieldErrors = Vec<(Option<String>, String)>;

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
    let button = p.opt_str("button")?.unwrap_or("ok");
    let third = d.third();
    match third {
        Some(t) if button == t.id => {
            d.values.insert(t.key.into(), json!(t.value));
        }
        Some(t) if button == "ok" => {
            d.values.insert(t.key.into(), json!(t.ok));
        }
        None if button == "ok" => {}
        _ => return Err(p.bad(format!("`button` must be \"ok\"{}", third.map(|t| format!(" or \"{}\"", t.id)).unwrap_or_default()))),
    }
    if !d.spec.through.is_empty() && p.get("also").is_some() {
        return Err(p.bad(format!("`also` does not apply: {} takes one set of targets", d.spec.through)));
    }
    let mut also = Vec::new();
    for set in p.opt_array("also")?.map(Vec::as_slice).unwrap_or_default() {
        if also.len() >= MAX_TARGET_SETS {
            return Err(p.bad(format!("`also` lists at most {MAX_TARGET_SETS} target sets")));
        }
        also.push(set.as_object().cloned().ok_or_else(|| p.bad("each entry of `also` is an object of targets"))?);
    }
    Ok(d.run(&also))
}
