//! Part of `cmd::custom_params_effective`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::custom_params_effective::*;

use glyphcraft_compile::information::Build;
use glyphcraft_fontinfo::catalog::{self};
use glyphcraft_fontinfo::{Scope, value as fv};
use glyphcraft_model::{Font, Target};
use serde_json::{Map, Value, json};

use super::custom_params::{describe_target, scope, slot, targets, where_};
use super::*;
use crate::params::Params as Args;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.customParameters.effective",
            "Show Effective Custom Parameters",
            [],
            None,
            "{scope: \"font\"|\"master\"|\"instance\", target?: id|name|index (needed when the font has more than one master or instance)} what the custom parameters do in one export: the static font of an instance, the variable font of a variable font setting, the static font of a master, or with scope font the variable font of the whole designspace. Linked fonts are read as an export reads them. Values are as they stand before Scale to UPM → {scope, target?: {index, id, name}, export: \"static\"|\"variable\"|\"master\", master: {index, id, name} (the master whose parameters count: the one an instance sits at, interpolated or not; the origin master for an instance away from the masters, for a variable font, and for an interpolated instance of a UFO or designspace), interpolated: bool (the masters are interpolated for this export), parameters: [{name (the catalog's spelling), spelling? (the row's own, when it differs), value, from: \"font\"|\"master\"|\"instance\"|\"masters\" (worked out from several masters, no one row)|\"default\" (the export's own value where no level sets one), row? (its place in that level's list), master?: {index, id, name} (when the row is of another master than `master`: an interpolated instance of a UFO or designspace runs the Filter, PreFilter and Scale to UPM of the master it sits at), effect, reason?, when? (the files it counts in), interpolated?: true (the value was worked out between the masters and is not the row's own), replaces?: [{from, row, value, master?}] (the rows of less specific levels it stands in for)}], warnings?: [text] (of the linked fonts)}. effect: \"applies\" (this export reads the value; one it cannot use is reported when the font is exported), \"switchedOff\", \"repeated\" (another row of the same level counts), \"unknown\" (not in the catalog), \"noEffect\" (this export does not read it from here; reason says why) or \"unsupported\" (no export does what it asks for yet; reason says what is missing). Names kept in the General fields are no rows and are not listed; font.customParameters.list gives the rows as stored",
            has_doc,
            effective_command
        ).own_text(const { &["value"] }),
        cmd!(
            "font.customParameters.move",
            "Move Custom Parameter",
            [],
            None,
            "{scope: \"font\"|\"master\"|\"instance\", target?: id|name|index (needed when the font has more than one master or instance), row: integer (the row to move, from 0, as font.customParameters.list counts them), toIndex: integer (the row it becomes)} move one custom parameter within its list, as one undo step; the rows between shift by one. The order counts for parameters that may repeat: Filter and PreFilter strings run from the first row to the last, and of a parameter that takes one value the first enabled row counts → {scope, target?: {index, id, name}, name, row: toIndex}",
            has_doc,
            move_row
        ),
    ]
}

// ---------- commands ----------

/// The one master or instance `target` names (0 for the font).
fn one_target(p: &Args, font: &Font, scope: Scope) -> Result<usize> {
    match targets(p, font, scope, "target")?.as_slice() {
        [one] => Ok(*one),
        many => Err(p.bad(format!("`target` names {} {}s; give one", many.len(), scope.name()))),
    }
}

fn effective_command(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Args::new("font.customParameters.effective", p)?;
    let scope = scope(&p)?;
    let data = s.glyph_data()?;
    let doc = s.doc()?;
    let mut notes = Vec::new();
    let font = crate::export_steps::linked(&doc.font, doc.path.as_deref(), &data, &mut notes)?;
    let font: &Font = &font;
    let i = one_target(&p, font, scope)?;
    let (build, kind) = match scope {
        Scope::Font => (Build::Variable(None), "variable"),
        Scope::Master => {
            let id = font.masters.get(i).map(|m| m.id.clone()).ok_or_else(|| p.bad(format!("there is no master #{i}")))?;
            (Build::Static(Target::Master(id)), "master")
        }
        Scope::Instance if font.instances.get(i).is_some_and(|inst| inst.kind.is_some()) => (Build::Variable(Some(i)), "variable"),
        Scope::Instance => (Build::Static(Target::Instance(i)), "static"),
    };
    let found = effective(font, &marked(font), &build)?;
    let steps = found.steps.map(|m| describe_target(font, Scope::Master, m));
    let mut out = json!({
        "scope": scope.name(),
        "export": kind,
        "master": found.master.map_or(Value::Null, |m| describe_target(font, Scope::Master, m)),
        "interpolated": found.interpolated,
        "parameters": found.entries.iter().map(|e| entry_json(e, steps.as_ref())).collect::<Vec<_>>(),
    });
    if let Some(obj) = out.as_object_mut() {
        if scope != Scope::Font {
            obj.insert("target".into(), describe_target(font, scope, i));
        }
        if !notes.is_empty() {
            obj.insert("warnings".into(), json!(notes));
        }
    }
    Ok(out)
}

/// `steps`: the master of the rows of [`Effective::steps`].
fn entry_json(entry: &Entry<'_>, steps: Option<&Value>) -> Value {
    let place_json = |out: &mut Map<String, Value>, place: Place| {
        let (row, of_steps) = row_of(place);
        out.insert("row".into(), json!(row));
        if let Some(master) = steps.filter(|_| of_steps) {
            out.insert("master".into(), master.clone());
        }
    };
    let mut out = Map::new();
    out.insert("name".into(), json!(entry.name));
    if let Some(spelling) = entry.spelling {
        out.insert("spelling".into(), json!(spelling));
    }
    out.insert("value".into(), fv::to_json(&entry.value));
    out.insert("from".into(), json!(entry.from));
    if let Some(place) = entry.place {
        place_json(&mut out, place);
    }
    out.insert("effect".into(), json!(entry.effect.name()));
    if let Some(reason) = &entry.reason {
        out.insert("reason".into(), json!(reason));
    }
    if let Some(when) = entry.when {
        out.insert("when".into(), json!(when));
    }
    if entry.interpolated {
        out.insert("interpolated".into(), json!(true));
    }
    if !entry.replaces.is_empty() {
        let rows: Vec<Value> = entry
            .replaces
            .iter()
            .map(|(place, value)| {
                let mut row = Map::new();
                row.insert("from".into(), json!(place.0.name()));
                place_json(&mut row, *place);
                row.insert("value".into(), fv::to_json(value));
                Value::Object(row)
            })
            .collect();
        out.insert("replaces".into(), json!(rows));
    }
    Value::Object(out)
}

fn move_row(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Args::new("font.customParameters.move", p)?;
    let scope = scope(&p)?;
    let index = |key: &str| -> Result<usize> {
        let n = p.opt_int(key, 0, i64::from(u32::MAX))?.ok_or_else(|| p.bad(format!("`{key}` is required")))?;
        usize::try_from(n).map_err(|_| p.bad(format!("`{key}` is too large")))
    };
    let (from, to) = (index("row")?, index("toIndex")?);
    let i = one_target(&p, s.font()?, scope)?;
    let name = s.edit("Move Custom Parameter", |font| {
        let at = where_(scope, font, i);
        let (params, _) = slot(&p, font, scope, i)?;
        let rows = params.0.len();
        for (key, n) in [("row", from), ("toIndex", to)] {
            if n >= rows {
                return Err(p.bad(format!(
                    "{at} has {rows} {custom}, counted from 0; `{key}` {n} is past the last one",
                    custom = glyphcraft_model::noun(rows, "custom parameter row", "custom parameter rows")
                )));
            }
        }
        let param = params.0.remove(from);
        let name = param.name.clone();
        params.0.insert(to, param);
        Ok(name)
    })?;
    let mut out = json!({"scope": scope.name(), "name": name, "row": to});
    if scope != Scope::Font
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert("target".into(), describe_target(s.font()?, scope, i));
    }
    Ok(out)
}
