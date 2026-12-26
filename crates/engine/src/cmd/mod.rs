//! The command registry. Ids follow the reference app's menu structure (`file.*`, `edit.*`,
//! `glyph.*`, `path.*`…) and are listed with their planned parameters in `spec/inventory/*.toml`;
//! `cargo xtask parity` reports which inventory rows have a command here.
//!
//! To add a command: put it in the module for its menu (or a new module with a `specs()` function,
//! added to [`COMMAND_TABLES`]), with id, label, menu path, shortcut, a parameter description
//! agents can call it from, an `enabled` check and a `run` function, plus tests. `run` reads its
//! parameters through [`crate::params::Params`] and changes fonts only through
//! [`crate::Session::edit`], which makes the change one undo step.

pub mod all_layers;
mod all_masters;
mod anchor;
mod anchor_context;
mod annotation;
mod appearance;
mod arrange;
mod attributes;
pub(crate) mod audit;
mod autohint;
mod autohint_font;
mod autohint_marks;
mod autohint_reference;
mod autohint_report;
mod autohint_tt;
mod autohint_tt_font;
mod availability;
mod axes;
mod axis_ends;
mod axis_refs;
pub mod background;
pub mod bitmap_edit;
mod bitmap_region;
pub(crate) mod bitmap_strikes;
mod bitmap_view;
mod capital_marks;
mod cell_marks;
mod clipboard;
mod clipboard_hints;
mod clipboard_masters;
mod clipboard_route;
mod clipboard_scale;
mod close_plan;
mod color_export;
mod color_layer;
mod command_search;
mod common;
mod compare;
mod compat_view;
pub(crate) mod compile;
mod compile_cid;
mod compile_device;
mod compile_export;
mod compile_features;
mod compile_layout;
mod compile_masters;
mod compile_outlines;
mod compile_project;
mod compile_select;
mod component;
mod contour_order;
mod crash_reports;
mod custom_param_editor;
mod custom_params;
mod custom_params_effective;
mod decompose;
mod designspace_layout;
pub(crate) mod dialog;
mod dimensions;
#[cfg(test)]
mod drawing_fields_tests;
mod drawing_layers;
mod edit;
mod edit_view_input;
mod edit_view_layout;
mod edit_view_text;
mod feature_code_edit;
mod features;
pub mod features_check;
pub(crate) mod features_compile;
pub mod features_dots;
mod features_entries;
pub mod features_expand;
mod features_find;
mod features_highlight;
mod features_included;
pub mod features_io;
mod features_rules;
mod features_rules_edit;
pub mod features_targets;
mod file;
pub mod file_picker;
pub mod file_questions;
mod file_versions;
mod files_store;
pub mod filter;
pub mod fit_curve;
mod font;
mod font_fields;
mod font_info_rows;
pub mod font_view;
mod font_view_rows;
pub(crate) mod format_warnings;
mod glyph;
mod glyph_alternate;
mod glyph_info;
mod glyph_menu;
mod glyph_order;
mod glyph_properties;
mod glyph_search;
pub mod glyph_selector;
mod glyph_set;
pub mod glyph_sources;
mod glyph_sources_query;
mod glyph_unicode_swap;
pub mod guide;
mod help;
mod hint_describe;
mod hint_display;
mod hint_import;
mod hint_points;
mod hint_preview;
mod hint_ps;
mod hint_tt;
mod hint_tt_defs;
mod hint_tt_dialogs;
mod hint_tt_more;
mod hoi;
mod hoi_describe;
mod hold_parts;
mod holds;
mod holes;
pub(crate) mod host_steps;
mod image;
pub mod import_drawings;
mod import_naming;
mod info_edit_row;
mod inspect;
mod instance_masters;
pub mod instance_names;
mod instance_preview;
mod instances;
mod interpolation;
mod joined_forms;
pub(crate) mod keep_marks;
mod kern_carry;
mod kerning;
mod kerning_batch_plan;
mod kerning_context;
mod kerning_group_edits;
mod kerning_groups;
mod kerning_maintain;
mod kerning_views;
mod kerning_window;
mod language_list;
mod layer;
mod layer_copies;
pub use drawing_layers::{DRAWING_GROUP, DRAWING_LAYER, drawing_group, is_drawing_layer};
pub(crate) mod layers;
pub mod layers_menu;
pub mod layers_rows;
mod licences;
pub mod ligature;
mod loss_report;
mod made_names;
mod mark_decision;
mod mark_giving;
mod mark_onto;
mod mark_places;
mod mark_replace;
mod master_refs;
mod master_set;
pub mod master_values;
pub mod masters;
mod match_causes;
mod match_masters;
mod measure;
mod measure_line;
mod menu_bar;
mod menus;
mod meta;
mod metric_defs;
mod metrics_io;
pub(crate) mod metrics_keys;
mod mirror_attached;
mod new_document;
mod node;
mod numbers;
pub mod off_grid;
mod palette;
mod palette_dark;
mod palette_set;
pub(crate) mod paste_scale;
mod path;
mod pathops;
pub mod preview;
pub mod preview_compare;
pub mod preview_line;
mod project;
mod recent;
mod recovery;
mod reference_font;
mod rename_code;
mod replace_drawing;
mod replace_part;
mod result_notice;
mod same_look;
mod sample_strings;
mod scale_upm;
mod selection_describe;
mod selection_edits;
mod session;
mod settings;
mod shape_order_view;
mod shared;
pub mod sharing;
mod shortcuts;
pub mod smart;
mod snippets;
mod space_center;
mod spacing;
mod spacing_shared;
pub mod special_layers;
mod stamp;
pub mod stroke;
mod style_links;
mod targets;
mod text;
mod text_preview;
mod text_preview_find;
mod text_preview_fonts;
pub mod text_preview_lines;
mod text_preview_picture;
mod text_preview_waterfall;
mod tokens;
pub mod transform;
mod transform_layers;
mod transform_metrics;
mod vertical_metrics;
pub mod web_page;
mod weight_kinks;
mod weight_stems;
mod widths;
mod word_lists;
pub(crate) use widths::color_layers_follow_master;
// M12: whole-file tools and the audit services; file plumbing in `file_io`.
mod audit_config_file;
mod audit_fix_binary;
mod audit_fix_glyph;
mod audit_fix_info;
mod audit_fix_recalc;
mod audit_fix_source;
mod audit_profiles;
mod audit_reports;
pub mod audit_services;
pub mod collection;
mod collection_masters;
mod convert_file;
mod dehint;
mod diff;
mod dump;
pub mod file_io;
mod file_params;
mod freeze;
mod glyph_data_file;
mod glyph_order_file;
mod instance;
mod layout_file;
mod merge_file;
mod merge_masters;
pub(crate) mod merged_layers;
mod metrics_report;
mod optimize;
mod outlines_file;
pub mod proof;
mod proof_color;
mod proof_input;
mod proof_placed;
mod proof_print;
mod sources;
mod subset;
#[cfg(not(target_arch = "wasm32"))]
mod subset_source;
mod subset_source_fea;
mod table_tree;
mod tables_file;
mod tables_import;
mod take_from;
mod transform_file;
mod variation_sequences;
pub mod variation_tools;
mod variations_file;
// M13 command modules (M13.1 skeleton; each package fills its own file).
mod actions_plan;
mod add_shape;
mod attach_cap;
mod attach_clipboard;
mod attach_segment;
mod attachment_match;
mod attributes_clipboard;
mod autokern;
mod autospace;
mod autotrace;
mod cid;
mod component_describe;
mod component_instance;
mod console;
mod construction;
mod context_menu;
mod context_menu_rules;
mod corner;
pub mod corner_helpers;
pub mod corner_made;
pub mod corner_sizes;
pub mod cross_axis;
mod derived_glyphs;
mod detect;
mod display_aids;
mod display_strings;
mod drag_aids;
mod drawn_shape;
pub mod encodings;
pub mod every_master;
mod export_check;
pub mod export_profiles;
mod export_results;
pub mod export_settings;
pub mod export_setup;
mod expressions;
pub mod external_changes;
mod file_helpers;
mod find_outline;
mod font_record;
mod format_module;
mod geometry_helpers;
mod glyph_artwork;
mod glyph_outlines;
mod hint_view;
mod kerning_audit;
pub mod layer_display;
pub(crate) mod macro_chosen;
pub mod make_component;
pub mod make_shape;
pub mod math_base;
pub mod measurements;
pub(crate) mod metrics_files;
mod nonlinear;
mod overlay;
pub mod pair_list;
mod palette_settings;
mod pixel;
mod plugin;
mod plugin_manager;
mod power_guides;
pub mod registry;
pub mod related;
mod reporter_draw;
mod rules_schema;
mod script;
mod script_module;
mod segment_reshape;
pub(crate) mod selections;
mod shape_places;
mod stat_labels;
pub mod status;
pub(crate) mod stem_filters;
mod tab_previews;
mod tabs;
pub mod tension;
pub mod test_install;
mod thickness;
pub mod tt_assembly;
mod tt_debug;
mod tt_program_text;
mod ttvm;
mod url;
mod view_export;
mod view_switches;

use serde::Serialize;
use serde_json::Value;

pub use self::autokern::{GROUP_DEPTH_SHARE, GROUP_DIFFERENCE, copy_of, default_round as autokern_default_round};
pub use self::autotrace::{TRACE_SMOOTHNESS, TRACE_THRESHOLD};
pub(crate) use self::clipboard_masters::SessionMark;
pub use self::clipboard_route::over_another;
pub(crate) use self::edit::in_document;
pub(crate) use self::file::{keep_file_notes, of_active};
pub use self::file_params::{FileAccess, FileForm, FileParam};
pub use self::glyph_set::copied_names;
pub use self::image::file_pixel_size;
pub use self::metrics_io::groups_from;
pub use self::registry::{CommandTable, Hooks, Install, SlotInit};
pub(crate) use self::shared::source_feature_dir;
pub(crate) use self::text_preview_fonts::note_export;
use crate::params::TargetKind;
use crate::{Result, Session};

pub type Run = fn(&mut Session, &Value) -> Result<Value>;
pub type Enabled = fn(&Session) -> std::result::Result<(), String>;

/// One command: what menus, shortcut editors and agents need to know, and the code to run.
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// Menu placement, e.g. `["Path", "Nodes"]`. Empty: not in a menu. The row's place in that menu is its line in
    /// `crate::menu_layout`.
    pub menu: &'static [&'static str],
    /// Default shortcut in Mac notation (`Cmd+Shift+S`); the UI maps it per platform.
    pub shortcut: Option<&'static str>,
    /// Parameters and result, readable by people and agents.
    pub params: &'static str,
    pub enabled: Enabled,
    pub run: Run,
    /// Recorded in the journal and run inside a rollback snapshot. False only for queries:
    /// commands that read and change nothing, in the session or on disk.
    pub journal: bool,
    /// The target parameters the shell fills from its selection; empty for a command that
    /// takes none. The shell greys out the menu item when the selection has none of them.
    pub targets: &'static [TargetKind],
    /// Where the shortcut works (`editView`, `textMode`, `fontView`, `dialog`, `tool:<id>`,
    /// `panel:<id>`); `None` is everywhere. Matches the inventory row's `when`.
    pub when: Option<&'static str>,
    /// The context menus that show the command (`canvas`, `canvas.node`…). Matches the
    /// inventory row's `context`.
    pub context: &'static [&'static str],
    /// The parameters that name files or folders. Every parameter the command reads a path
    /// from is listed: surfaces that restrict file access check only these.
    pub files: &'static [FileParam],
    /// Writes to disk: through a write parameter in [`CommandSpec::files`], `inPlace`, or a
    /// place the parameters do not name (the document's own file, a stored destination).
    pub writes_files: bool,
    /// For a command that works on the Edit View tab that shows, or on the tabs beside it, when its parameters name none:
    /// whether these leave it to them. A command without this gets no tab from the engine (`Session::shown_tab`). A window
    /// goes by it to hand its own tab over, or to refuse.
    pub showing_tab: Option<fn(&Value) -> bool>,
    /// The names of the values in the command's answer that are the font's own text, such as code, a note or a parameter's
    /// value, and those that hold the answers of other commands, which were told already. A confined request gets them whole,
    /// with the files they name: one that hands a text back changed must not lose the rest (`file_access::told`).
    pub own_text: &'static [&'static str],
}

/// An on/off switch of the session, as `commands.list` names it.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct SwitchInfo {
    /// Its name in `view.getDisplayOptions`.
    pub key: &'static str,
    /// Whether it is on in a new session.
    pub default: bool,
}

/// What `commands.list` and the control channel return for a command.
#[derive(Clone, Debug, Serialize)]
pub struct CommandInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub menu: Vec<&'static str>,
    pub shortcut: Option<&'static str>,
    pub params: &'static str,
    pub query: bool,
    /// The on/off switch the command flips, one of the session's view switches: its key and its state in a new session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch: Option<SwitchInfo>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub targets: Vec<TargetKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<&'static str>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub context: Vec<&'static str>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub file_params: Vec<FileParam>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub writes_files: bool,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
    /// `[{name, optional, type, alternative?, choices?, default?}]` from the params doc; only in detailed listings.
    /// The command's text in `spec/help.toml`; only in detailed listings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<&'static str>,
    /// `[{name, optional, type, choices?, default?}]` from the params doc; only in detailed listings.
    #[serde(rename = "paramKeys", skip_serializing_if = "Option::is_none")]
    pub param_keys: Option<Vec<serde_json::Value>>,
    /// `[{name, optional}]`, the top-level keys of the result; only in detailed listings.
    #[serde(rename = "resultKeys", skip_serializing_if = "Option::is_none")]
    pub result_keys: Option<Vec<serde_json::Value>>,
    /// A JSON Schema (draft 2020-12) for the parameters; only in detailed listings.
    #[serde(rename = "inputSchema", skip_serializing_if = "Option::is_none")]
    pub input_schema: Option<serde_json::Value>,
}

impl CommandSpec {
    /// Sets [`CommandSpec::targets`].
    pub const fn targets(mut self, targets: &'static [TargetKind]) -> Self {
        self.targets = targets;
        self
    }

    /// Sets [`CommandSpec::when`].
    pub const fn when(mut self, when: &'static str) -> Self {
        self.when = Some(when);
        self
    }

    /// Sets [`CommandSpec::context`].
    pub const fn context(mut self, context: &'static [&'static str]) -> Self {
        self.context = context;
        self
    }

    /// Sets [`CommandSpec::files`]; pass `const { &[…] }`.
    pub const fn files(mut self, files: &'static [FileParam]) -> Self {
        self.files = files;
        self
    }

    /// Sets [`CommandSpec::writes_files`].
    pub const fn writes_files(mut self) -> Self {
        self.writes_files = true;
        self
    }

    /// Sets [`CommandSpec::showing_tab`].
    pub const fn on_showing_tab(mut self, leaves: fn(&Value) -> bool) -> Self {
        self.showing_tab = Some(leaves);
        self
    }

    /// Sets [`CommandSpec::own_text`]; pass `const { &[…] }`.
    pub const fn own_text(mut self, names: &'static [&'static str]) -> Self {
        self.own_text = names;
        self
    }

    pub fn info(&self, s: &Session) -> CommandInfo {
        let e = (self.enabled)(s);
        CommandInfo {
            id: self.id,
            label: self.label,
            menu: self.menu.to_vec(),
            shortcut: self.shortcut.map(|text| crate::shortcuts::built_in(self.id, text, crate::shortcuts::Platform::here())),
            params: self.params,
            query: !self.journal,
            switch: crate::view_state::switch_key(self.id)
                .and_then(|key| crate::view_state::ViewSwitches::default().get(key).map(|default| SwitchInfo { key, default })),
            targets: self.targets.to_vec(),
            when: self.when,
            context: self.context.to_vec(),
            file_params: self.files.to_vec(),
            writes_files: self.writes_files,
            enabled: e.is_ok(),
            disabled_reason: e.err(),
            help: None,
            param_keys: None,
            result_keys: None,
            input_schema: None,
        }
    }

    /// [`CommandSpec::info`] with the help text, and the parameter keys, result keys and JSON Schema read from the params doc.
    pub fn info_detailed(&self, s: &Session) -> CommandInfo {
        let mut info = self.info(s);
        info.help = crate::help::text(self.id);
        let doc = crate::params_doc::parse(self.params);
        let (mut keys, mut schema) = (doc.param_keys_json(), doc.input_schema());
        off_grid::describe(self.id, &mut keys, &mut schema);
        info.param_keys = Some(keys);
        info.result_keys = Some(doc.result_keys_json());
        info.input_schema = Some(schema);
        info
    }
}

/// [`crate::params_doc::add_detail`] for the entry of a command, with the parameter of [`off_grid`].
pub fn add_detail(entry: &mut Value) {
    if entry.get("inputSchema").is_some() {
        return;
    }
    crate::params_doc::add_detail(entry);
    let Some(id) = entry.get("id").and_then(Value::as_str).map(str::to_string) else { return };
    let (Some(Value::Array(mut keys)), Some(mut schema)) = (entry.get("paramKeys").cloned(), entry.get("inputSchema").cloned()) else {
        return;
    };
    off_grid::describe(&id, &mut keys, &mut schema);
    if let Some(entry) = entry.as_object_mut() {
        entry.insert("paramKeys".into(), Value::Array(keys));
        entry.insert("inputSchema".into(), schema);
    }
}

// ---------- enablement ----------

pub fn always(_: &Session) -> std::result::Result<(), String> {
    Ok(())
}
pub fn has_doc(s: &Session) -> std::result::Result<(), String> {
    s.active().map(|_| ()).ok_or_else(|| "no document open".into())
}
/// Why `spec` cannot run with `params` now. Undo and redo of a document named in `document` look at
/// that document themselves; `enabled` knows only the active one.
pub(crate) fn cannot_run(spec: &CommandSpec, s: &Session, params: &Value) -> Option<String> {
    let names_document = params.get("document").is_some_and(|d| !d.is_null());
    if names_document && matches!(spec.id, "edit.undo" | "edit.redo") {
        return None;
    }
    (spec.enabled)(s).err()
}

pub fn can_undo(s: &Session) -> std::result::Result<(), String> {
    s.active().filter(|d| !d.history.undo.is_empty()).map(|_| ()).ok_or_else(|| "nothing to undo".into())
}
pub fn can_redo(s: &Session) -> std::result::Result<(), String> {
    s.active().filter(|d| !d.history.redo.is_empty()).map(|_| ()).ok_or_else(|| "nothing to redo".into())
}

/// `cmd!(id, label, [menu…], shortcut, params, enabled, run)`; `cmd!(query …)` for commands that
/// only read.
macro_rules! cmd {
    ($id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec { id: $id, label: $label, menu: &[$($m),*], shortcut: $sc, params: $params, enabled: $en, run: $run, journal: true, targets: &[], when: None, context: &[], files: &[], writes_files: false, showing_tab: None, own_text: &[] }
    };
    (query $id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec { id: $id, label: $label, menu: &[$($m),*], shortcut: $sc, params: $params, enabled: $en, run: $run, journal: false, targets: &[], when: None, context: &[], files: &[], writes_files: false, showing_tab: None, own_text: &[] }
    };
}
pub(crate) use cmd;

/// Every command module's table, in registry order: the order menus and listings show commands
/// in, which `tests/engine/command_ids.txt` pins.
///
/// **A new command module registers with two lines**: `mod my_area;` in the module list above,
/// and `my_area::specs,` at the end of this list (or after the module whose menu neighbours it
/// should follow). Then rewrite the golden list with `GLYPHCRAFT_BLESS=1 cargo test -p
/// glyphcraft-engine --test engine registry::` and check that its diff only adds your ids.
pub const COMMAND_TABLES: &[CommandTable] = &[
    file::specs,
    recent::specs,
    loss_report::specs,
    file_questions::specs,
    compile_export::specs,
    export_check::specs,
    export_settings::specs,
    export_setup::specs,
    web_page::specs,
    test_install::specs,
    all_masters::specs,
    export_results::specs,
    edit::specs,
    clipboard::specs,
    import_drawings::specs,
    clipboard_route::specs,
    attributes_clipboard::specs,
    context_menu::specs,
    corner::specs,
    pixel::specs,
    glyph::specs,
    decompose::specs,
    glyph_set::specs,
    glyph_alternate::specs,
    ligature::specs,
    glyph_unicode_swap::specs,
    path::specs,
    spacing::specs,
    vertical_metrics::specs,
    metrics_keys::specs,
    spacing_shared::specs,
    glyph_properties::specs,
    selection_describe::specs,
    selection_edits::specs,
    transform_metrics::specs,
    kerning::specs,
    kerning_context::specs,
    kerning_groups::specs,
    kerning_maintain::specs,
    kerning_group_edits::specs,
    kerning_window::specs,
    kerning_batch_plan::specs,
    kerning_views::specs,
    metrics_io::specs,
    font::specs,
    compile::specs,
    meta::specs,
    command_search::specs,
    help::specs,
    session::specs,
    inspect::specs,
    layer::specs,
    annotation::specs,
    background::specs,
    layers::specs,
    drawing_layers::specs,
    layer_copies::specs,
    layers_rows::specs,
    layers_menu::specs,
    transform::specs,
    arrange::specs,
    guide::specs,
    measure::specs,
    measure_line::specs,
    text_preview::specs,
    text_preview_find::specs,
    text_preview_fonts::specs,
    text_preview_picture::specs,
    text_preview_waterfall::specs,
    bitmap_view::specs,
    dimensions::specs,
    node::specs,
    segment_reshape::specs,
    fit_curve::specs,
    filter::specs,
    stroke::specs,
    pathops::specs,
    audit::specs,
    recovery::specs,
    crash_reports::specs,
    file_versions::specs,
    settings::specs,
    appearance::specs,
    licences::specs,
    shortcuts::specs,
    sharing::specs,
    glyph_info::specs,
    glyph_order::specs,
    font_view::specs,
    font_view_rows::specs,
    new_document::specs,
    glyph_search::specs,
    glyph_data_file::specs,
    text::specs,
    edit_view_layout::specs,
    edit_view_input::specs,
    edit_view_text::specs,
    sample_strings::specs,
    word_lists::specs,
    language_list::specs,
    space_center::specs,
    custom_params::specs,
    custom_params_effective::specs,
    custom_param_editor::specs,
    font_fields::specs,
    font_info_rows::specs,
    info_edit_row::specs,
    scale_upm::specs,
    masters::specs,
    master_values::specs,
    metric_defs::specs,
    instances::specs,
    instance_names::specs,
    instance_preview::specs,
    clipboard_scale::specs,
    tokens::specs,
    project::specs,
    features::specs,
    features_entries::specs,
    features_find::specs,
    features_highlight::specs,
    feature_code_edit::specs,
    numbers::specs,
    variation_sequences::specs,
    features_compile::specs,
    features_check::specs,
    features_included::specs,
    smart::specs,
    rules_schema::specs,
    actions_plan::specs,
    snippets::specs,
    anchor_context::specs,
    anchor::specs,
    features_io::specs,
    features_rules::specs,
    features_rules_edit::specs,
    features_dots::specs,
    capital_marks::specs,
    axes::specs,
    shape_order_view::specs,
    menus::specs,
    availability::specs,
    glyph_menu::specs,
    menu_bar::specs,
    targets::specs,
    close_plan::specs,
    result_notice::specs,
    special_layers::specs,
    interpolation::specs,
    compat_view::specs,
    cell_marks::specs,
    match_masters::specs,
    hoi::specs,
    hoi_describe::specs,
    glyph_sources::specs,
    glyph_sources_query::specs,
    weight_stems::specs,
    weight_kinks::specs,
    instance_masters::specs,
    variation_tools::specs,
    compare::specs,
    preview::specs,
    preview_compare::specs,
    preview_line::specs,
    hint_ps::specs,
    hint_tt_defs::specs,
    hint_tt_dialogs::specs,
    hint_tt::specs,
    hint_tt_more::specs,
    hint_points::specs,
    hint_describe::specs,
    hint_display::specs,
    hint_import::specs,
    hint_preview::specs,
    autohint::specs,
    autohint_tt::specs,
    autohint_tt_font::specs,
    autohint_report::specs,
    autohint_font::specs,
    autohint_reference::specs,
    reference_font::specs,
    palette::specs,
    palette_dark::specs,
    palette_set::specs,
    color_layer::specs,
    attributes::specs,
    image::specs,
    color_export::specs,
    tables_file::specs,
    table_tree::specs,
    tables_import::specs,
    dump::specs,
    collection::specs,
    layout_file::specs,
    glyph_order_file::specs,
    bitmap_strikes::specs,
    bitmap_edit::specs,
    bitmap_region::specs,
    metrics_report::specs,
    convert_file::specs,
    subset::specs,
    instance::specs,
    merge_file::specs,
    merge_masters::specs,
    transform_file::specs,
    optimize::specs,
    dehint::specs,
    freeze::specs,
    outlines_file::specs,
    diff::specs,
    variations_file::specs,
    proof::specs,
    proof_print::specs,
    sources::specs,
    take_from::specs,
    audit_services::specs,
    audit_profiles::specs,
    audit_reports::specs,
    audit_fix_binary::specs,
    audit_fix_glyph::specs,
    audit_fix_info::specs,
    plugin::specs,
    plugin_manager::specs,
    reporter_draw::specs,
    script::specs,
    script_module::specs,
    format_module::specs,
    url::specs,
    detect::specs,
    shape_places::specs,
    add_shape::specs,
    make_shape::specs,
    expressions::specs,
    construction::specs,
    related::specs,
    derived_glyphs::specs,
    autospace::specs,
    autokern::specs,
    kerning_audit::specs,
    pair_list::specs,
    stem_filters::specs,
    tension::specs,
    thickness::specs,
    corner_helpers::specs,
    corner_made::specs,
    geometry_helpers::specs,
    find_outline::specs,
    nonlinear::specs,
    autotrace::specs,
    selections::specs,
    drag_aids::specs,
    measurements::specs,
    power_guides::specs,
    status::specs,
    attach_cap::specs,
    component_describe::specs,
    layer_display::specs,
    view_switches::specs,
    hint_view::specs,
    palette_settings::specs,
    tabs::specs,
    tab_previews::specs,
    glyph_artwork::specs,
    glyph_outlines::specs,
    display_aids::specs,
    all_layers::specs,
    display_strings::specs,
    component_instance::specs,
    attach_segment::specs,
    export_profiles::specs,
    view_export::specs,
    file_helpers::specs,
    external_changes::specs,
    encodings::specs,
    math_base::specs,
    cross_axis::specs,
    cid::specs,
    tt_assembly::specs,
    tt_program_text::specs,
    tt_debug::specs,
    metrics_files::specs,
    component::specs,
    replace_part::specs,
    mark_places::specs,
    overlay::specs,
    files_store::specs,
    file_picker::specs,
    console::specs,
    dialog::specs,
    stat_labels::specs,
    font_record::specs,
];

/// Installs every command table for this process; later calls do nothing. Sessions call it when
/// they are created, so a caller with a session never needs it.
pub fn install() -> Result<()> {
    registry::install(Install { commands: COMMAND_TABLES.to_vec(), slots: vec![crate::feature_state::slot_init()], ..Install::default() })
}

/// Every command, in registry order (the order menus and listings show them in). Installs the
/// command tables first when needed.
pub fn command_specs() -> &'static [CommandSpec] {
    ensure_installed();
    registry::command_specs()
}

/// The command `id`. Installs the command tables first when needed.
pub fn find_command(id: &str) -> Option<&'static CommandSpec> {
    ensure_installed();
    registry::find(id)
}

/// [`install`] where a failure cannot be returned, tried once per process. A failure is logged;
/// lookups then find nothing and [`registry::lookup`] reports the reason.
pub(crate) fn ensure_installed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Err(e) = install() {
            log::error!("{e}");
        }
    });
}
