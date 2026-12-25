//! What a person sets up for an export beside its formats: the settings of the variable fonts, filters kept with the
//! instances, and the folder design apps read fonts from. Rows: `font.instance.variableFontSettings`,
//! `font.instance.editVariableFontSetting`, `filter.addToExport`, `file.designAppsFontFolder`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use glyphcraft_compile::var::names::{FILE_NAME, VARIABLE_FILE_NAME, variable_names};
use glyphcraft_fontinfo::{MAX_FIELD_BYTES, MAX_FILTER_STRINGS, MAX_INSTANCES, target};
use glyphcraft_interp::designspace::variable_settings;
use glyphcraft_interp::params::{DISABLE_MASTERS, disabled_masters, names_master, set_disabled_masters};
use glyphcraft_model::{Font, Instance, Master, Param, Shape, plist};
use glyphcraft_pathops::filters::{self, Args, FilterString};
use serde_json::{Map, json};

use super::transform::{Transformations, matching_export, parse_transformations, transformations_from_params, write_transformations};
use super::transform_metrics::Shift;
use super::*;
use crate::file_access::may_tell;
use crate::params::Params;

const VARIABLE: &str = "variable";
/// The name of the setting a font without one exports, as `font.instance.addVariableFontSetting` gives it.
const DEFAULT_NAME: &str = "Regular";
const FILTER: &str = "Filter";
const PRE_FILTER: &str = "PreFilter";
/// Most glyphs a warning names.
const MAX_NAMED: usize = 8;
/// Most steps of one change that are turned into filter strings.
const MAX_STEPS: usize = MAX_FILTER_STRINGS * 4;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.instance.variableFontSettings",
            "Get Variable Font Settings",
            [],
            None,
            "{} the variable fonts an export of the font writes → {settings: [{instance: index|null, name, fileName (as stated for this setting, else empty), stem (the file's name without extension), masters: [{id, name, on}]}]}. A font without a setting lists those the export makes by itself, with instance null",
            has_doc,
            list_settings
        ),
        cmd!(
            "font.instance.editVariableFontSetting",
            "Edit Variable Font Setting",
            [],
            None,
            "{instance?: id|name|index, setting?: position in font.instance.variableFontSettings (one of instance and setting; for a font that has no setting yet: setting, and the settings its export makes are added first), name?: string, fileName?: string (empty: the file is named by the font), masters?: [id|name|index] (the masters that take part, at least one)} changes a variable font setting in one undo step → {instance: index, name, warnings: [string]}",
            has_doc,
            edit_setting
        ),
        cmd!(
            "filter.addToExport",
            "Add to Export",
            [],
            None,
            "{instances: [id|name|index], steps: [{command, params}], include?: [glyph names]} keeps filters for export: each step becomes a Filter parameter at the end of those of each instance, in one undo step. A step is a command with its parameters and without targets: path.transformations (string, or translate, scale, slant, cursivy, origin), spacing.increaseLeftSidebearing and spacing.increaseRightSidebearing (amount), path.addExtremes, path.removeOverlap, and the filter commands that have an export string. An instance whose last Filter parameters are these already stays as it is → {filters: [string], instances: [index], unchanged: [index], warnings: [string]}",
            has_doc,
            add_to_export
        ),
        cmd!(
            query "file.designAppsFontFolder",
            "Font Folder of Design Apps",
            [],
            None,
            "{} the folder that design apps on this computer read fonts from → {folder: path|null (null: none is known for this system, or it lies outside the folders of a confined request), exists: bool}. It is never created",
            always,
            design_folder
        ),
    ]
}

// ── Variable font settings ──────────────────────────────────────────────────────────────────────

/// `font` with the settings its export writes, and whether they are the font's own.
fn with_settings(font: &Font) -> Result<(Font, Vec<usize>, bool)> {
    let own = variable_settings(font);
    if !own.is_empty() {
        return Ok((font.clone(), own, true));
    }
    let mut out = match glyphcraft_compile::var::with_subspace_settings(font)? {
        Some(made) => made,
        None => {
            let mut out = font.clone();
            let setting = Instance { name: DEFAULT_NAME.to_string(), kind: Some(VARIABLE.to_string()), ..Instance::default() };
            std::sync::Arc::make_mut(&mut out.instances).push(setting);
            out
        }
    };
    let made = variable_settings(&out);
    if out.instances.len() > MAX_INSTANCES {
        std::sync::Arc::make_mut(&mut out.instances).truncate(MAX_INSTANCES);
    }
    Ok((out, made, false))
}

fn stated_file_name(setting: &Instance) -> String {
    let of = |key: &str| setting.params.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    of(VARIABLE_FILE_NAME).or_else(|| of(FILE_NAME)).unwrap_or_default().to_string()
}

/// A parameter that was turned off counts again once somebody gives it a value.
fn turn_on(setting: &mut Instance, name: &str) {
    if let Some(param) = setting.params.0.iter_mut().find(|p| p.name == name) {
        param.disabled = false;
    }
}

fn takes_part(disabled: &[String], master: &Master) -> bool {
    !disabled.iter().any(|entry| names_master(entry, master))
}

fn list_settings(s: &mut Session, _: &Value) -> Result<Value> {
    let (font, settings, own) = with_settings(s.font()?)?;
    let mut out = Vec::new();
    for index in settings {
        let Some(setting) = font.instances.get(index) else { continue };
        let disabled = disabled_masters(setting);
        let masters: Vec<Value> = font.masters.iter().map(|m| json!({"id": m.id, "name": m.name, "on": takes_part(&disabled, m)})).collect();
        out.push(json!({
            "instance": own.then_some(index),
            "name": target::instance_name(setting),
            "fileName": stated_file_name(setting),
            // A setting whose designspace cannot be built has no name yet; the export says why.
            "stem": variable_names(&font, Some(index)).map(|n| n.file_stem).unwrap_or_default(),
            "masters": masters,
        }));
    }
    Ok(json!({ "settings": out }))
}

/// The list Disable Masters holds for the masters that are not in `on`: by name where that means one master.
fn disabled_entries(font: &Font, on: &[usize]) -> Vec<String> {
    let alone = |name: &str| !name.is_empty() && name.trim() == name && font.masters.iter().filter(|m| m.name == name || m.id == name).count() == 1;
    let off = font.masters.iter().enumerate().filter(|(index, _)| !on.contains(index));
    off.map(|(_, m)| if alone(&m.name) { m.name.clone() } else { m.id.clone() }).collect()
}

fn text_field<'a>(p: &Params<'a>, key: &str) -> Result<Option<&'a str>> {
    match p.opt_str(key)? {
        Some(text) if text.len() > MAX_FIELD_BYTES => Err(p.bad(format!("`{key}` is longer than {MAX_FIELD_BYTES} bytes"))),
        other => Ok(other.map(str::trim)),
    }
}

fn edit_setting(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.editVariableFontSetting", v)?;
    let name = text_field(&p, "name")?;
    if name == Some("") {
        return Err(p.bad("`name` cannot be empty"));
    }
    let file = text_field(&p, "fileName")?;
    let font = s.font()?;
    let (mut made, settings, own) = with_settings(font)?;
    let index = match (p.get("instance"), p.get("setting")) {
        (Some(raw), None) if own => {
            let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
            let index = target::instance(&made, &r).map_err(|e| p.bad(e.to_string()))?;
            if !settings.contains(&index) {
                return Err(p.bad("`instance` is not a variable font setting"));
            }
            index
        }
        (None, Some(at)) => {
            let at = at.as_u64().and_then(|at| usize::try_from(at).ok());
            at.and_then(|at| settings.get(at).copied()).ok_or_else(|| p.bad("`setting` is not a position in the list of settings"))?
        }
        (Some(_), None) => return Err(p.bad("the font has no variable font setting yet: give `setting`")),
        _ => return Err(p.bad("give `instance` or `setting`")),
    };
    let on = match p.get("masters") {
        None => None,
        Some(Value::Array(list)) => {
            let mut on = Vec::new();
            for raw in list.iter().take(font.masters.len().saturating_add(1)) {
                let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
                on.push(target::master(font, &r).map_err(|e| p.bad(e.to_string()))?);
            }
            if on.is_empty() {
                return Err(p.bad("`masters` names no master: one at least takes part"));
            }
            Some(on)
        }
        Some(_) => return Err(p.bad("`masters` is a list of masters")),
    };
    let disabled = on.map(|on| disabled_entries(font, &on));
    let others: Vec<usize> = settings.iter().copied().filter(|&i| i != index).collect();
    let Some(setting) = std::sync::Arc::make_mut(&mut made.instances).get_mut(index) else {
        return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} instances and variable font settings")));
    };
    let before = setting.clone();
    if let Some(name) = name
        && name != target::instance_name(setting)
    {
        setting.name = name.to_string();
    }
    if let Some(file) = file
        && file != stated_file_name(setting)
    {
        if file.is_empty() {
            setting.params.remove(VARIABLE_FILE_NAME);
            setting.params.remove(FILE_NAME);
        } else {
            let key = if setting.params.get(VARIABLE_FILE_NAME).is_some() { VARIABLE_FILE_NAME } else { FILE_NAME };
            setting.params.set(key, plist::Value::String(plist::Str::new(file)));
            turn_on(setting, key);
        }
    }
    if let Some(disabled) = disabled {
        let same = font.masters.iter().all(|m| takes_part(&disabled, m) == takes_part(&disabled_masters(setting), m));
        if !same {
            setting.params = set_disabled_masters(&setting.params, &disabled);
            turn_on(setting, DISABLE_MASTERS);
        }
    }
    let changed = *setting != before;
    let now = target::instance_name(setting).to_string();
    let mut warnings = Vec::new();
    if others.iter().filter_map(|&i| made.instances.get(i)).any(|other| target::instance_name(other) == now) {
        warnings.push(format!(
            "another variable font setting is called `{now}`: give each a different name so their exports do not overwrite each other"
        ));
    }
    // A font that got nothing new keeps having no setting.
    if changed {
        let instances = made.instances;
        s.edit("Variable Font Settings", |font| {
            font.instances = instances;
            Ok(())
        })?;
    }
    Ok(json!({"instance": index, "name": now, "warnings": warnings}))
}

// ── Filters for export ──────────────────────────────────────────────────────────────────────────

/// A step as it stands in a filter string: a Transformations that later steps can add to, or a whole string.
enum Kept {
    Transform(Transformations),
    Text(String),
}

/// Parameters that name what a command changes: a filter string has its own scoping.
const TARGETS: [&str; 4] = ["glyph", "glyphs", "layer", "layers"];

fn translate(s: &Session, command: &str, params: &Value, only: Option<&HashSet<&str>>, warnings: &mut Vec<String>) -> Result<Kept> {
    let p = Params::new("filter.addToExport", params)?;
    let cannot = || p.bad(format!("`{command}` cannot run at export"));
    let sidebearing = |left: bool| -> Result<Kept> {
        let value = p.opt_f64("amount")?.ok_or_else(|| p.bad(format!("`{command}` needs `amount`")))?;
        let shift = Some(Shift { value, relative: true });
        let (lsb, rsb) = if left { (shift, None) } else { (None, shift) };
        Ok(Kept::Transform(Transformations { lsb, rsb, ..Transformations::default() }))
    };
    match command {
        "path.transformations" => {
            if let Some(text) = p.opt_str("string")? {
                return Ok(Kept::Transform(parse_transformations(text).map_err(|e| p.bad(e))?));
            }
            let (t, warning) = matching_export(s, &transformations_from_params(&p)?, only);
            warnings.extend(warning.map(str::to_string));
            Ok(Kept::Transform(t))
        }
        "spacing.increaseLeftSidebearing" => sidebearing(true),
        "spacing.increaseRightSidebearing" => sidebearing(false),
        "path.addExtremes" => Ok(Kept::Text("AddExtremes;".into())),
        "path.removeOverlap" => Ok(Kept::Text("RemoveOverlap;".into())),
        _ => {
            let filter = filters::registry().iter().find(|f| f.id() == command).filter(|f| f.has_string_form()).ok_or_else(cannot)?;
            let mut given = Vec::new();
            let of = params.as_object().into_iter().flatten().filter(|(key, _)| !TARGETS.contains(&key.as_str()));
            for (key, value) in of {
                given.push((key.as_str(), super::filter::input(&p, key, value)?));
            }
            let args = Args::new(filter.params(), given).map_err(|e| p.bad(e))?;
            Ok(Kept::Text(FilterString::write(*filter, &args, &[], &[])))
        }
    }
}

/// Whether `t` changes sidebearings and nothing else.
fn sides_only(t: &Transformations) -> bool {
    *t == Transformations { lsb: t.lsb, rsb: t.rsb, ..Transformations::default() }
}

/// The exported glyphs that are not in `include` and are drawn with one that is, through components or through corners,
/// caps and other parts.
fn built_from<'f>(font: &'f Font, include: &HashSet<&str>) -> Vec<&'f str> {
    let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        let drawn = glyph.layers.iter().filter(|l| l.is_master_layer() || crate::export_steps::is_special(l));
        for part in drawn.flat_map(crate::interp_cache::parts_of) {
            users.entry(part).or_default().push(glyph.name.as_str());
        }
    }
    let mut todo: Vec<&str> = include.iter().copied().collect();
    let mut reached: HashSet<&str> = HashSet::new();
    while let Some(name) = todo.pop() {
        for &user in users.get(name).into_iter().flatten() {
            if reached.insert(user) {
                todo.push(user);
            }
        }
    }
    let left = |name: &&str| reached.contains(name) && !include.contains(name);
    font.glyphs.iter().filter(|glyph| glyph.export).map(|glyph| glyph.name.as_str()).filter(left).collect()
}

/// The filter strings of `kept`: a change of the left sidebearing and one of the right that follow each other become one.
fn strings(mut kept: Vec<Kept>, include: &[String], p: &Params) -> Result<Vec<String>> {
    let mut merged: Vec<Kept> = Vec::new();
    for next in kept.drain(..) {
        if let (Some(Kept::Transform(last)), Kept::Transform(next)) = (merged.last_mut(), &next)
            && sides_only(last)
            && sides_only(next)
            && last.rsb.is_none()
            && next.lsb.is_none()
        {
            last.rsb = next.rsb;
            continue;
        }
        merged.push(next);
    }
    let mut out = Vec::new();
    for one in merged {
        let text = match one {
            Kept::Transform(mut t) => {
                if !include.is_empty() {
                    t.include = include.to_vec();
                    t.exclude = Vec::new();
                }
                write_transformations(&t).map_err(|e| p.bad(e))?
            }
            Kept::Text(text) if include.is_empty() => text,
            Kept::Text(text) => format!("{text}include:{};", include.join(",")),
        };
        // What export would refuse is refused now.
        super::filter::parse_filter_string(&text).map_err(|e| p.bad(e))?;
        out.push(text);
    }
    Ok(out)
}

fn filter_count(params: &glyphcraft_model::Params) -> usize {
    params.0.iter().filter(|param| param.name == FILTER || param.name == PRE_FILTER).count()
}

/// Whether the Filter parameters of `instance` end with `filters` already.
fn ends_with(instance: &Instance, filters: &[String]) -> bool {
    let kept: Vec<&str> = instance.params.0.iter().filter(|p| p.name == FILTER && !p.disabled).filter_map(|p| p.value.as_str()).collect();
    let from = kept.len().checked_sub(filters.len());
    from.and_then(|from| kept.get(from..)).is_some_and(|tail| tail.iter().copied().eq(filters.iter().map(String::as_str)))
}

fn add_to_export(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.addToExport", v)?;
    let Some(Value::Array(steps)) = p.get("steps") else { return Err(p.bad("`steps` is a list of {command, params}")) };
    if steps.is_empty() {
        return Err(p.bad("`steps` names no step"));
    }
    if steps.len() > MAX_STEPS {
        return Err(p.bad(format!("`steps` holds more than {MAX_STEPS} steps")));
    }
    let include: Vec<String> = p.opt_strings("include")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    if p.get("include").is_some() && include.is_empty() {
        return Err(p.bad("`include` names no glyph"));
    }
    let font = s.font()?;
    if let Some(name) = include.iter().find(|name| name.contains([';', ',']) || font.glyph(name).is_none()) {
        return Err(p.bad(format!("a filter cannot name the glyph `{}`", name.chars().take(64).collect::<String>())));
    }
    let raw = p.get("instances").ok_or_else(|| p.bad("`instances` is required"))?;
    let refs = target::parse_list(raw).map_err(|e| p.bad(e.to_string()))?;
    let mut instances = target::instances(font, &refs).map_err(|e| p.bad(e.to_string()))?;
    instances.sort_unstable();
    instances.dedup();
    let mut warnings = Vec::new();
    let mut kept = Vec::new();
    let none = Value::Object(Map::new());
    let only: Option<HashSet<&str>> = (!include.is_empty()).then(|| include.iter().map(String::as_str).collect());
    for step in steps {
        let command = step.get("command").and_then(Value::as_str).ok_or_else(|| p.bad("a step needs its `command`"))?;
        kept.push(translate(s, command, step.get("params").unwrap_or(&none), only.as_ref(), &mut warnings)?);
    }
    warnings.dedup();
    // A filter limited to some glyphs runs after components are drawn out, so a glyph built from one of them stays as
    // it was.
    if let Some(only) = &only {
        let font = s.font()?;
        let mut left = built_from(font, only);
        // Run by hand, a change of sidebearings reaches such a glyph only where it takes its width from its parts.
        if kept.iter().all(|one| matches!(one, Kept::Transform(t) if sides_only(t))) {
            let data = s.glyph_data()?;
            left.retain(|name| {
                font.glyph(name).is_some_and(|glyph| {
                    let mut drawn = glyph.layers.iter().filter(|l| l.is_master_layer() || crate::export_steps::is_special(l));
                    drawn.any(|layer| glyphcraft_spacing::derives_metrics(font, &data, glyph, layer))
                })
            });
        }
        if !left.is_empty() {
            let named: Vec<String> = left.iter().take(MAX_NAMED).map(|name| name.chars().take(64).collect()).collect();
            let more = left.len().saturating_sub(named.len());
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            warnings.push(format!("unchanged in the files, because the filter does not name them: {}{more}", named.join(", ")));
        }
    }
    let filters = strings(kept, &include, &p)?;
    let font = s.font()?;
    let (unchanged, changed): (Vec<usize>, Vec<usize>) =
        instances.iter().copied().partition(|&i| font.instances.get(i).is_some_and(|instance| ends_with(instance, &filters)));
    let shared = filter_count(&font.info.params).saturating_add(font.masters.iter().map(|m| filter_count(&m.params)).max().unwrap_or(0));
    let full = changed
        .iter()
        .filter_map(|&i| font.instances.get(i))
        .find(|instance| shared.saturating_add(filter_count(&instance.params)).saturating_add(filters.len()) > MAX_FILTER_STRINGS);
    if let Some(instance) = full {
        return Err(p.bad(format!("an export runs at most {MAX_FILTER_STRINGS} filters: `{}` would have more", target::instance_name(instance))));
    }
    if !changed.is_empty() {
        s.edit("Add to Export", |font| {
            let all = std::sync::Arc::make_mut(&mut font.instances);
            for &index in &changed {
                if let Some(instance) = all.get_mut(index) {
                    let added = filters.iter().map(|text| Param::new(FILTER, plist::Value::String(plist::Str::new(text.as_str()))));
                    instance.params.0.extend(added);
                }
            }
            Ok(())
        })?;
    }
    Ok(json!({"filters": filters, "instances": changed, "unchanged": unchanged, "warnings": warnings}))
}

// ── The folder of the design apps ───────────────────────────────────────────────────────────────

/// The folder in place of the system's. Hosts and tests set it through
/// [`Session::slot_mut`](crate::Session::slot_mut).
#[derive(Clone, Debug, Default)]
pub struct DesignFontFolder(pub Option<PathBuf>);

/// Where the design apps of the best known vendor look for fonts that need no installing. Public documentation of
/// those apps names these; none of it is current, and no app was watched.
pub(super) fn system_folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(PathBuf::from("/Library/Application Support/Adobe/Fonts")); // brand-ok
    }
    if cfg!(windows) {
        let common = std::env::var_os("CommonProgramFiles")?;
        return Some(PathBuf::from(common).join("Adobe").join("Fonts")); // brand-ok
    }
    None
}

fn design_folder(s: &mut Session, _: &Value) -> Result<Value> {
    let folder = s.slot_mut::<DesignFontFolder>().0.clone().or_else(system_folder);
    // Whether a folder is there that a request may not be told of is nothing to tell either.
    let folder = folder.filter(|folder| may_tell(folder));
    let exists = folder.as_deref().is_some_and(std::path::Path::is_dir);
    Ok(json!({"folder": folder.as_deref().and_then(std::path::Path::to_str), "exists": exists}))
}
