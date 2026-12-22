//! Dialogs as engine data: what a dialog shows, how its values are checked, and the command run its OK makes.
//!
//! A dialog over one command's parameters is a spec ([`spec::DialogSpec`]): a package lists its specs and adds one line
//! to [`SPECS`]. Every filter of the Filter menu that takes parameters gets a dialog from its `filter.list` schema
//! without a spec. The engine keeps no dialog state: `dialog.describe` gives the fields and the values a dialog opens
//! with, `dialog.check` checks values and brings linked fields in step, and `dialog.params` turns values into the
//! command run (`crate::cmd::dialog`). What a window supplies (the targets from its selection, the current master) is
//! given to them as parameters.

mod add_pixel_glyph;
mod cid;
pub mod color_palettes;
pub mod common;
mod component_name;
pub mod export;
pub mod fields;
mod filters;
pub mod font_data;
pub mod form;
mod glyph_set;
mod guide_properties;
mod guide_scope;
mod import;
pub mod interp;
mod kerning;
mod layers;
mod macro_args;
pub mod master_color;
mod module;
mod overlay;
mod path;
pub mod primitive_measurements;
pub mod rename_by_namelist;
mod shape_order;
mod sidebar_filters;
pub(crate) use sidebar_filters::MISSING as MISSING_GLYPHS;
pub(crate) use sidebar_filters::unique_name as unique_filter_name_among;
pub mod spec;
pub mod status_definitions;
pub mod strike_properties;

use serde_json::{Map, Value};

use self::spec::{DialogSpec, Fields, Tab};

/// Every package's dialog specs, one line each.
pub const SPECS: &[&[DialogSpec]] = &[
    filters::SPECS,
    glyph_set::SPECS,
    export::SPECS,
    import::SPECS,
    font_data::SPECS,
    shape_order::SPECS,
    strike_properties::SPECS,
    path::SPECS,
    guide_properties::SPECS,
    guide_scope::SPECS,
    color_palettes::SPECS,
    master_color::SPECS,
    sidebar_filters::SPECS,
    component_name::SPECS,
    interp::SPECS,
    cid::SPECS,
    primitive_measurements::SPECS,
    add_pixel_glyph::SPECS,
    rename_by_namelist::SPECS,
    status_definitions::SPECS,
    layers::SPECS,
    kerning::SPECS,
    overlay::SPECS,
    module::SPECS,
    macro_args::SPECS,
];

fn specs() -> impl Iterator<Item = &'static DialogSpec> {
    SPECS.iter().flat_map(|specs| specs.iter())
}

/// Every dialog: the specs, the tabs of those with tabs, and the generated filter dialogs.
pub fn all() -> Vec<DialogSpec> {
    let mut out = Vec::new();
    for d in specs() {
        out.push(*d);
        if let Fields::Tabs(list) = d.fields {
            out.extend(list.iter().map(|t| t.dialog));
        }
    }
    out.extend(filters_with_params().into_iter().map(|(command, title)| generated(command, title)));
    out
}

/// The dialog with this id: a spec or a tab of one, else one generated for a filter. Ids are not unique (Find and
/// Replace Outline share one): the first spec of the id is found.
pub fn find(id: &str) -> Option<DialogSpec> {
    if let Some(d) = specs().find(|d| d.id == id) {
        return Some(*d);
    }
    if let Some((list, at)) = tab_of(id) {
        return list.get(at).map(|t| t.dialog);
    }
    filters_with_params().into_iter().find(|(command, _)| generated_id(command) == id).map(|(command, title)| generated(command, title))
}

/// The tabs `id` is one of, and its position among them.
pub fn tab_of(id: &str) -> Option<(&'static [Tab], usize)> {
    specs().find_map(|d| match d.fields {
        Fields::Tabs(list) => list.iter().position(|t| t.dialog.id == id).map(|at| (list, at)),
        _ => None,
    })
}

/// The dialog of the command `command`, if it has one. Follow-up questions are not.
pub fn for_command(command: &str) -> Option<DialogSpec> {
    if let Some(d) = specs().find(|d| d.command == command && !d.follow_up) {
        return Some(*d);
    }
    filters_with_params().into_iter().find(|(c, _)| *c == command).map(|(command, title)| generated(command, title))
}

/// Whether the person's run of `command` without parameters goes ahead without the dialog [`for_command`] gives:
/// Export All when every open document has an export folder of its own.
pub fn runs_without_dialog(session: &crate::Session, command: &str) -> bool {
    export::runs_without_dialog(session, command)
}

/// Every command that has a dialog ([`for_command`]).
pub fn commands_with_dialogs() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = specs().filter(|d| !d.follow_up).map(|d| d.command).collect();
    out.extend(filters_with_params().into_iter().map(|(command, _)| command));
    out
}

/// The follow-up dialog that `command`, run with `request` and returning `result`, asks, with the parameters to open
/// it with; `None` when the result asks nothing.
pub fn after(command: &str, request: &Value, result: &Value) -> Option<(DialogSpec, Map<String, Value>)> {
    specs().find_map(|d| {
        let after = d.after.filter(|a| a.command == command)?;
        (after.params)(request, result).map(|given| (*d, given))
    })
}

/// The id a dialog answers to: its spec's, or for a generated filter dialog the one [`generated_id`] makes.
pub fn id_of(spec: &DialogSpec) -> String {
    if spec.id.is_empty() { generated_id(spec.command) } else { spec.id.to_string() }
}

fn generated(command: &'static str, title: &'static str) -> DialogSpec {
    DialogSpec::new("", title, command, Fields::Filter)
}

/// The id of a generated filter dialog: the command's, with `filter.` turned into `dialog.filter` and the next letter
/// capitalized (`filter.roundCorners` → `dialog.filterRoundCorners`).
pub fn generated_id(command: &str) -> String {
    let rest = command.strip_prefix("filter.").unwrap_or(command);
    let mut chars = rest.chars();
    chars.next().map_or_else(String::new, |c| format!("dialog.filter{}{}", c.to_ascii_uppercase(), chars.as_str()))
}

/// The filter commands in the Filter menu that take parameters, with their labels.
fn filters_with_params() -> Vec<(&'static str, &'static str)> {
    let entries = filter_list();
    crate::command_specs()
        .iter()
        .filter(|c| c.id.starts_with("filter.") && c.menu == ["Filter"])
        .filter(|c| {
            entries.iter().any(|e| {
                e.get("command").and_then(Value::as_str) == Some(c.id) && e.get("params").and_then(Value::as_array).is_some_and(|p| !p.is_empty())
            })
        })
        .map(|c| (c.id, c.label))
        .collect()
}

/// The entries of `filter.list`. It reads no document and no setting, so a scratch session answers it, once. A failure
/// (the running command was cancelled) is not kept.
fn filter_list() -> &'static [Value] {
    static LIST: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    if let Some(list) = LIST.get() {
        return list;
    }
    let mut scratch = crate::Session::new();
    let Ok(all) = scratch.execute("filter.list", &Value::Null) else { return &[] };
    let list = all.get("filters").and_then(Value::as_array).cloned().unwrap_or_default();
    LIST.get_or_init(|| list)
}

/// The `filter.list` entry of the filter command `command`.
pub fn filter_entry(command: &str) -> Option<Value> {
    filter_list().iter().find(|f| f.get("command").and_then(Value::as_str) == Some(command)).cloned()
}
