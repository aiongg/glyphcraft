//! The dialogs the app opens on the window's `DialogHost`.
//!
//! The shell's body calls [`run`] every pass with the host. Each module opens its dialog when the app state asks
//! for it, takes the answer on a later pass and turns it into messages or app state. A module adds one line to
//! [`MODULES`].
//!
//! A module whose app state says "open" for as long as its dialog shows keeps to three rules, or the dialog cannot be
//! closed (`closing_tests.rs` tries every dialog):
//! - It takes the answer before it opens anything: `DialogHost::open` drops an answer of the same type that waits.
//! - While the command that closes the dialog is [`queued`], the state still says "open": nothing opens until it ran.
//! - A dialog the app closed ends its next `show` with `DialogResult::Cancel`. A hidden one (`opened` bound to false)
//!   reports no close and stays on the host.
//!
//! Two modules that show the same dialog type (`StandardPrompt`) tell their answers apart by an instance: `take` hands
//! an answer to whichever asks first.
//!
//! Form dialogs over one command's parameters are specs ([`spec::DialogSpec`]): a package lists its specs and adds one
//! line to [`SPECS`]; `form.rs` keeps the open one in the app layer and `host.rs` shows it. `docs/ui.md` has the API.

pub mod about;
pub mod actions;
mod add_pixel_glyph;
pub mod after;
pub mod audit_profile;
pub mod auto_layer;
pub mod axis_mappings;
mod bitmap_strikes;
pub mod changed_on_disk;
mod check_outlines;
pub mod cid;
pub mod collection_members;
pub mod color_palettes;
mod component_name;
pub mod copy_to;
pub mod cross_axis;
pub mod custom_parameter_picker;
pub mod export;
pub mod export_results;
pub mod extension_indexes;
pub mod extension_manager;
pub mod external_changes;
mod feature_files;
pub mod feature_picker;
pub mod field_picker;
pub mod fields;
mod filters;
pub mod find_glyphs;
pub mod font_data;
pub mod font_info_tools;
pub mod font_questions;
pub mod form;
pub mod glyph_data_file;
mod glyph_dialogs;
pub mod glyph_list;
pub mod glyph_picker;
mod glyph_set;
mod guide_properties;
pub mod guide_scope;
mod hint_tools;
mod host;
pub mod import;
pub mod import_outlines;
pub mod include_question;
pub mod interp;
pub mod kerning_audit;
pub mod kerning_batch;
pub mod kerning_questions;
pub mod languages;
mod late_text;
pub mod layers;
pub mod loss_question;
pub mod macros;
pub mod master_color;
pub mod merge_version;
mod name_files;
mod node_dialogs;
pub mod open_report;
pub mod os2_bits;
pub mod overlay_fonts;
pub mod panose;
pub mod path;
pub mod prefs;
pub mod primitive_measurements;
pub mod print;
pub mod record_table;
pub mod rename_by_namelist;
pub mod report_list;
pub mod review_hints;
pub mod rule_tree;
pub mod sample_strings;
pub(crate) mod scope;
pub mod settings;
pub mod settings_appearance;
pub mod settings_look;
pub mod settings_rows;
pub mod settings_shortcuts;
pub mod settings_text;
pub mod shape_order;
pub mod sidebar_filters;
mod simplify;
pub mod smart_settings;
pub mod spec;
pub mod start_window;
pub mod status_definitions;
mod stem_width;
pub mod strike_properties;
pub mod style_name;
pub mod tt;
pub mod typed_question;
pub mod unsaved;
pub mod windows;
pub mod word_lists;
pub mod workspaces;

use craft::ui::dialog::DialogHost;
use serde_json::Value;

use self::spec::{DialogSpec, Fields};
use crate::app::GlyphCraftApp;

/// Opens and answers one kind of dialog.
pub type Module = fn(&mut DialogHost, &mut GlyphCraftApp);

/// Every dialog module.
pub const MODULES: &[Module] = &[
    unsaved::run,
    field_picker::run,
    custom_parameter_picker::run,
    feature_picker::run,
    style_name::run,
    os2_bits::run,
    panose::run,
    tt::run,
    about::run,
    host::run,
    kerning_questions::run,
    kerning_audit::run,
    kerning_batch::run,
    overlay_fonts::run,
    start_window::run,
    settings::run,
    settings_shortcuts::run,
    changed_on_disk::run,
    typed_question::run,
    include_question::run,
    loss_question::run,
    collection_members::run,
    open_report::run,
    export_results::run,
    crate::app::recovery::run_dialog,
    review_hints::run,
    actions::run_dialog,
    audit_profile::run,
    glyph_picker::run_dialog,
    glyph_list::run,
    record_table::run,
    smart_settings::run,
    sample_strings::run_dialog,
    find_glyphs::run_dialog,
    import_outlines::run,
    external_changes::run,
    extension_manager::run,
    axis_mappings::run_dialog,
    cross_axis::run_dialog,
    print::run_dialog,
];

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
    auto_layer::SPECS,
    interp::SPECS,
    cid::SPECS,
    primitive_measurements::SPECS,
    add_pixel_glyph::SPECS,
    rename_by_namelist::SPECS,
    status_definitions::SPECS,
    layers::SPECS,
    bitmap_strikes::SPECS,
    copy_to::SPECS,
    font_questions::SPECS,
    macros::SPECS,
    node_dialogs::SPECS,
    glyph_dialogs::SPECS,
    font_info_tools::SPECS,
    hint_tools::SPECS,
    stem_width::SPECS,
    check_outlines::SPECS,
    feature_files::SPECS,
    name_files::SPECS,
    merge_version::SPECS,
    settings_text::SPECS,
    glyph_data_file::SPECS,
    workspaces::SPECS,
];

/// Whether the command `id` waits for `GlyphCraftApp::drain`.
fn queued(app: &GlyphCraftApp, id: &str) -> bool {
    app.sent.iter().any(|msg| msg.command_id() == Some(id))
}

/// Runs every dialog module for this pass.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    crate::app::kept_texts::closed(app);
    for module in MODULES {
        module(host, app);
    }
}

/// The dialog with this id: a spec or a tab of one, else one generated for a filter.
pub fn find(id: &str) -> Option<DialogSpec> {
    let specs = || SPECS.iter().flat_map(|specs| specs.iter());
    if let Some(d) = specs().find(|d| d.id == id) {
        return Some(*d);
    }
    let tab = |d: &DialogSpec| match d.fields {
        Fields::Tabs(list) => list.iter().find(|t| t.dialog.id == id).map(|t| t.dialog),
        _ => None,
    };
    if let Some(d) = specs().find_map(tab) {
        return Some(d);
    }
    filters_with_params().into_iter().find(|(command, _)| generated_id(command) == id).map(|(command, title)| generated(command, title))
}

/// The title of every dialog and the labels of its actions.
pub fn titles() -> Vec<&'static str> {
    let specs = SPECS.iter().flat_map(|specs| specs.iter());
    let with_tabs = specs.flat_map(|spec| {
        let tabs = if let Fields::Tabs(list) = spec.fields { list } else { &[] };
        let all = std::iter::once((spec.title, spec.actions)).chain(tabs.iter().map(|tab| (tab.dialog.title, tab.dialog.actions)));
        all.flat_map(|(title, actions)| std::iter::once(title).chain(actions.iter().map(|action| action.label)))
    });
    with_tabs.chain(filters_with_params().into_iter().map(|(_, title)| title)).collect()
}

/// The dialog of the command `command`, if it has one. Follow-up questions are not.
pub fn for_command(command: &str) -> Option<DialogSpec> {
    if let Some(d) = SPECS.iter().flat_map(|specs| specs.iter()).find(|d| d.command == command && !d.follow_up) {
        return Some(*d);
    }
    filters_with_params().into_iter().find(|(c, _)| *c == command).map(|(command, title)| generated(command, title))
}

/// Every command that has a dialog ([`for_command`]).
pub fn commands_with_dialogs() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = SPECS.iter().flat_map(|specs| specs.iter()).filter(|d| !d.follow_up).map(|d| d.command).collect();
    out.extend(filters_with_params().into_iter().map(|(command, _)| command));
    out
}

fn generated(command: &'static str, title: &'static str) -> DialogSpec {
    DialogSpec::new("", title, command, Fields::Filter)
}

/// The id of a generated filter dialog: the command's, with `filter.` turned into `dialog.filter` and the next letter
/// capitalized (`filter.roundCorners` → `dialog.filterRoundCorners`).
fn generated_id(command: &str) -> String {
    let rest = command.strip_prefix("filter.").unwrap_or(command);
    let mut chars = rest.chars();
    chars.next().map_or_else(String::new, |c| format!("dialog.filter{}{}", c.to_ascii_uppercase(), chars.as_str()))
}

/// The filter commands in the Filter menu that take parameters, with their labels.
fn filters_with_params() -> Vec<(&'static str, &'static str)> {
    let entries = filter_list();
    glyphcraft_engine::command_specs()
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

/// The entries of `filter.list`. It reads no document, so a scratch session answers it and the app's session (perhaps
/// inside an interaction) is left alone.
fn filter_list() -> Vec<Value> {
    let mut scratch = glyphcraft_engine::Session::new();
    let Ok(all) = scratch.execute("filter.list", &Value::Null) else { return Vec::new() };
    all.get("filters").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// The `filter.list` entry of the filter command `command`.
fn filter_entry(command: &str) -> Option<Value> {
    filter_list().into_iter().find(|f| f.get("command").and_then(Value::as_str) == Some(command))
}

#[cfg(test)]
pub(crate) mod closing_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
pub(crate) mod whole_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod menu_questions_tests;
