//! The dialogs the app opens on the window's `DialogHost`.
//!
//! The shell's body calls [`run`] every pass with the host. Each module opens its dialog when the app state asks
//! for it, takes the answer on a later pass and turns it into messages or app state. A module adds one row to
//! [`ROWS`], which says whose font its dialog works on ([`Whose`]).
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
pub mod fonts;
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
pub(crate) mod lent;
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
pub mod proof_templates;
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

use self::fonts::{Kept, Row, Shown, Undo, Whose};
use self::spec::{DialogSpec, Fields};
use crate::app::GlyphCraftApp;
use crate::shell::font_info::InfoDialog;
use crate::shell::kerning_window::Question;

/// Opens and answers one kind of dialog.
pub type Module = fn(&mut DialogHost, &mut GlyphCraftApp);

/// Every dialog module, with the font its dialog works on.
pub const ROWS: &[Row] = &[
    row("unsaved", unsaved::run, Whose::Own),
    kept(
        "fieldPicker",
        field_picker::run,
        OPEN_INFO,
        |app| matches!(app.view.font_info.request, Some(InfoDialog::FieldPicker(_))),
        no_request,
        Shown::of::<field_picker::FieldPicker>(),
    ),
    kept(
        custom_parameter_picker::NAME,
        custom_parameter_picker::run,
        OPEN_INFO,
        |app| matches!(app.view.font_info.request, Some(InfoDialog::ParameterPicker(_))),
        no_request,
        Shown::of::<custom_parameter_picker::ParameterPicker>(),
    ),
    kept(
        "featurePicker",
        feature_picker::run,
        OPEN_INFO,
        |app| matches!(app.view.font_info.request, Some(InfoDialog::FeaturePicker)),
        no_request,
        Shown::of::<feature_picker::FeaturePicker>(),
    ),
    row("styleName", style_name::run, Whose::Own),
    kept(
        "os2Bits",
        os2_bits::run,
        OPEN_INFO,
        |app| matches!(app.view.font_info.request, Some(InfoDialog::Bits { .. })),
        no_request,
        Shown::of::<os2_bits::Os2BitsDialog>(),
    ),
    kept(
        "panose",
        panose::run,
        OPEN_INFO,
        |app| matches!(app.view.font_info.request, Some(InfoDialog::Panose { .. })),
        no_request,
        Shown::of::<panose::PanoseDialog>(),
    ),
    row("ttInstructions", tt::run, Whose::Front),
    kept(
        "ttDefinitions",
        tt::run_definitions,
        &["window.ttfZones", "window.ttfStems"],
        |app| app.tt.asks.iter().any(tt::is_definitions),
        |app| {
            let was = app.tt.asks.clone();
            app.tt.asks.retain(|ask| !tt::is_definitions(ask));
            Box::new(move |app| app.tt.asks = was)
        },
        Shown::of::<tt::zones::DefinitionsDialog>(),
    ),
    kept(
        "ttDebugger",
        tt::run_debugger,
        &[tt::debugger::ID],
        |app| app.tt.debugger.open,
        |app| {
            let was = app.tt.debugger.clone();
            let state = &mut app.tt.debugger;
            (state.open, state.glyph, state.result, state.error) = (false, None, None, None);
            state.breakpoints.clear();
            state.generation = state.generation.wrapping_add(1);
            Box::new(move |app| app.tt.debugger = was)
        },
        Shown::of::<tt::debugger::DebuggerDialog>(),
    ),
    kept(
        "ttPreviewAddress",
        tt::preview_address::run,
        &[tt::preview_address::ID],
        |app| app.tt.preview_address.open,
        |app| {
            app.tt.preview_address.open = false;
            Box::new(|app| app.tt.preview_address.open = true)
        },
        Shown::of::<tt::preview_address::PreviewAddressDialog>(),
    ),
    row("about", about::run, Whose::Window),
    row("specs", host::run, Whose::Own),
    kept(
        "renameKerningGroup",
        kerning_questions::run_rename,
        &["dialog.renameKerningGroup"],
        |app| matches!(app.view.kerning.question, Some(Question::Rename(_))),
        no_question,
        Shown::of::<kerning_questions::RenameGroup>(),
    ),
    kept(
        "pasteKerning",
        kerning_questions::run_paste,
        &["dialog.pasteKerningConflict"],
        |app| matches!(app.view.kerning.question, Some(Question::Paste { .. })),
        no_question,
        Shown::of::<kerning_questions::PasteConflict>(),
    ),
    kept(
        "kerningAudit",
        kerning_audit::run,
        &["dialog.auditKerningExceptions"],
        |app| app.view.kerning.audit.is_some(),
        |app| {
            let was = app.view.kerning.audit.take();
            Box::new(move |app| app.view.kerning.audit = was)
        },
        Shown::of::<kerning_audit::AuditDialog>(),
    ),
    kept(
        "matchKerning",
        kerning_audit::run_match,
        &["dialog.matchKerning"],
        |app| app.view.kerning.matching.is_some(),
        |app| {
            let was = app.view.kerning.matching.take();
            Box::new(move |app| app.view.kerning.matching = was)
        },
        Shown::of::<kerning_audit::MatchDialog>(),
    ),
    kept(
        "kerningBatch",
        kerning_batch::run,
        &["dialog.autoKern", "dialog.kernToDistance", "dialog.removeKerningPairs", "dialog.verticalKerning"],
        |app| app.view.kerning.batch.is_some(),
        |app| {
            let was = (app.view.kerning.batch.take(), std::mem::take(&mut app.view.kerning.batch_given));
            Box::new(move |app| (app.view.kerning.batch, app.view.kerning.batch_given) = was)
        },
        Shown::of::<kerning_batch::BatchDialog>(),
    ),
    row("overlayFonts", overlay_fonts::run, Whose::Own),
    row("start", start_window::run, Whose::Window),
    row("settings", settings::run_pressed, Whose::Window),
    row("shortcuts", settings_shortcuts::run, Whose::Window),
    row("changedOnDisk", changed_on_disk::run, Whose::Own),
    row("typed", typed_question::run, Whose::Own),
    row("include", include_question::run, Whose::Own),
    row("loss", loss_question::run, Whose::Own),
    row("collectionMembers", collection_members::run, Whose::Own),
    row("openReport", open_report::run, Whose::Own),
    row("exportResults", export_results::run, Whose::Own),
    row("recovery", crate::app::recovery::run_dialog, Whose::Window),
    kept(
        "reviewHints",
        review_hints::run,
        &["hint.ps.reviewHints"],
        |app| app.view.hinting.review.open,
        |app| {
            let was = std::mem::take(&mut app.view.hinting.review);
            Box::new(move |app| app.view.hinting.review = was)
        },
        Shown::of::<review_hints::ReviewDialog>(),
    ),
    row("actions", actions::run_dialog, Whose::Front),
    row("auditProfile", audit_profile::run, Whose::Window),
    kept(
        "glyphPicker",
        glyph_picker::run_dialog,
        &[glyph_picker::COMMAND],
        |app| app.view.components.picker.is_some(),
        |app| {
            let was = app.view.components.picker.take();
            Box::new(move |app| app.view.components.picker = was)
        },
        Shown::of::<glyph_picker::GlyphPicker>(),
    ),
    kept(
        "glyphList",
        glyph_list::run,
        OPEN_INFO,
        |app| matches!(app.view.font_info.request, Some(InfoDialog::Glyphs { .. })),
        no_request,
        Shown::of::<glyph_list::GlyphListDialog>(),
    ),
    kept(
        "recordTable",
        record_table::run,
        OPEN_INFO,
        |app| matches!(app.view.font_info.request, Some(InfoDialog::Records { .. })),
        no_request,
        Shown::of::<record_table::RecordTableDialog>(),
    ),
    kept(
        "smartGlyph",
        smart_settings::run_glyph,
        &["smartGlyph.showSettings"],
        |app| app.view.components.smart_glyph.is_some(),
        |app| {
            let was = app.view.components.smart_glyph.take();
            Box::new(move |app| app.view.components.smart_glyph = was)
        },
        Shown::of::<smart_settings::SmartGlyphDialog>(),
    ),
    kept(
        "smartComponent",
        smart_settings::run_component,
        &["smartComponent.showSettings"],
        |app| app.view.components.smart_component.is_some(),
        |app| {
            let was = app.view.components.smart_component.take();
            Box::new(move |app| app.view.components.smart_component = was)
        },
        Shown::of::<smart_settings::SmartComponentDialog>(),
    ),
    row("sampleStrings", sample_strings::run_dialog, Whose::Window),
    row("findGlyphs", find_glyphs::run_dialog, Whose::Front),
    row("importOutlines", import_outlines::run, Whose::Own),
    row("externalChanges", external_changes::run, Whose::Own),
    row("extensions", extension_manager::run, Whose::Window),
    row("axisMappings", axis_mappings::run_dialog, Whose::Held),
    kept(
        "crossAxis",
        cross_axis::run_dialog,
        &[cross_axis::ID],
        |app| app.view.cross_axis.open,
        |app| {
            app.view.cross_axis.open = false;
            Box::new(|app| app.view.cross_axis.open = true)
        },
        Shown::of::<cross_axis::CrossAxisDialog>(),
    ),
    kept(print::ID, print::run_dialog, &[print::ID], |app| app.printing.open, print::put_away, Shown::of::<print::PrintDialog>()),
];

/// The command that opens the dialogs of a Font Info row or heading.
const OPEN_INFO: &[&str] = &["font.info.openDialog"];

const fn row(name: &'static str, run: Module, whose: Whose) -> Row {
    Row { name, run, whose }
}

const fn kept(
    name: &'static str,
    run: Module,
    commands: &'static [&'static str],
    open: fn(&GlyphCraftApp) -> bool,
    put_away: fn(&mut GlyphCraftApp) -> Undo,
    dialog: Shown,
) -> Row {
    Row { name, run, whose: Whose::Kept(Kept { commands, open, put_away, dialog }) }
}

fn no_request(app: &mut GlyphCraftApp) -> Undo {
    let was = app.view.font_info.request.take();
    Box::new(move |app| app.view.font_info.request = was)
}

fn no_question(app: &mut GlyphCraftApp) -> Undo {
    let was = app.view.kerning.question.take();
    Box::new(move |app| app.view.kerning.question = was)
}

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
    proof_templates::SPECS,
];

/// Whether the command `id` waits for `GlyphCraftApp::drain`.
fn queued(app: &GlyphCraftApp, id: &str) -> bool {
    crate::app::front::waiting(app).any(|msg| msg.command_id() == Some(id))
}

/// Runs every dialog module for this pass.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    crate::app::kept_texts::closed(app);
    for row in ROWS {
        fonts::run(host, app, row);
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
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod fonts_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
pub(crate) mod whole_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod menu_questions_tests;
