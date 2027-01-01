//! The command registry. Ids follow the reference app's menu structure (`file.*`, `edit.*`,
//! `glyph.*`, `path.*`…).
//!
//! To add a command: put it in the module for its menu in the crate of its area, `crates/engine-<area>/src/cmd/` (or a new
//! module there with a `specs()` function, added to [`COMMAND_TABLES`]), with id, label, menu path, shortcut, a parameter description
//! agents can call it from, an `enabled` check and a `run` function, plus tests. `run` reads its
//! parameters through [`crate::params::Params`] and changes fonts only through
//! [`crate::Session::edit`], which makes the change one undo step.

pub mod all_layers;
pub(crate) use glyphcraft_engine_audit::cmd::audit;
use glyphcraft_engine_drawing::cmd::anchor;
use glyphcraft_engine_drawing::cmd::anchor_context;
use glyphcraft_engine_drawing::cmd::arrange;
use glyphcraft_engine_drawing::cmd::attributes;
use glyphcraft_engine_glyphs::cmd::appearance;
use glyphcraft_engine_hinting::cmd::autohint;
use glyphcraft_engine_hinting::cmd::autohint_font;
use glyphcraft_engine_hinting::cmd::autohint_reference;
use glyphcraft_engine_hinting::cmd::autohint_report;
use glyphcraft_engine_hinting::cmd::autohint_tt;
use glyphcraft_engine_hinting::cmd::autohint_tt_font;
use glyphcraft_engine_layers::cmd::all_masters;
use glyphcraft_engine_layers::cmd::annotation;
mod availability;
pub use glyphcraft_engine_color::cmd::bitmap_edit;
use glyphcraft_engine_color::cmd::bitmap_region;
pub(crate) use glyphcraft_engine_color::cmd::bitmap_strikes;
use glyphcraft_engine_color::cmd::bitmap_view;
use glyphcraft_engine_drawing::cmd::capital_marks;
pub use glyphcraft_engine_layers::cmd::background;
use glyphcraft_engine_layers::cmd::clear_layer;
use glyphcraft_engine_masters::cmd::axes;
mod cell_marks;
use glyphcraft_engine_glyphs::cmd::clipboard;
use glyphcraft_engine_glyphs::cmd::clipboard_route;
use glyphcraft_engine_glyphs::cmd::clipboard_scale;
mod close_plan;
use glyphcraft_engine_automation::cmd::command_search;
use glyphcraft_engine_color::cmd::color_export;
use glyphcraft_engine_color::cmd::color_layer;
use glyphcraft_engine_masters::cmd::compare;
mod compat_view;
pub(crate) use glyphcraft_engine_export::cmd::compile;
use glyphcraft_engine_export::cmd::compile_export;
use glyphcraft_engine_glyphs::cmd::component;
use glyphcraft_engine_glyphs::cmd::component_forms;
mod crash_reports;
use glyphcraft_engine_glyphs::cmd::decompose;
use glyphcraft_engine_masters::cmd::custom_param_editor;
use glyphcraft_engine_masters::cmd::custom_params;
use glyphcraft_engine_masters::cmd::custom_params_effective;
use glyphcraft_engine_masters::cmd::designspace_layout;
pub(crate) mod dialog;
use glyphcraft_engine_layers::cmd::dimension_cuts;
use glyphcraft_engine_layers::cmd::dimensions;
#[cfg(test)]
mod drawing_fields_tests;
use glyphcraft_engine_layers::cmd::drawing_layers;
mod edit;
mod edit_letter;
pub use edit_letter::newest_taking_back;
use glyphcraft_engine_features::cmd::feature_code_edit;
use glyphcraft_engine_features::cmd::features;
use glyphcraft_engine_features::cmd::features_changed;
pub use glyphcraft_engine_features::cmd::features_check;
pub(crate) use glyphcraft_engine_features::cmd::features_compile;
pub use glyphcraft_engine_features::cmd::features_dots;
use glyphcraft_engine_features::cmd::features_entries;
pub use glyphcraft_engine_features::cmd::features_expand;
use glyphcraft_engine_features::cmd::features_find;
use glyphcraft_engine_features::cmd::features_highlight;
use glyphcraft_engine_features::cmd::features_included;
pub use glyphcraft_engine_features::cmd::features_io;
use glyphcraft_engine_features::cmd::features_rules;
use glyphcraft_engine_features::cmd::features_rules_edit;
pub use glyphcraft_engine_features::cmd::features_targets;
pub use glyphcraft_engine_features::cmd::kern_from_code;
pub use glyphcraft_engine_features::cmd::turns as alternates_in_turn;
use glyphcraft_engine_glyphs::cmd::edit_view_input;
use glyphcraft_engine_glyphs::cmd::edit_view_text;
use glyphcraft_engine_spacing::cmd::edit_view_layout;
mod file;
pub mod file_picker;
pub mod file_questions;
use glyphcraft_engine_spacing::cmd::file_versions;
mod files_store;
use glyphcraft_engine_automation::cmd::help;
pub use glyphcraft_engine_drawing::cmd::filter;
pub use glyphcraft_engine_drawing::cmd::fit_curve;
use glyphcraft_engine_drawing::cmd::freehand;
use glyphcraft_engine_features::cmd::glyph_alternate;
pub use glyphcraft_engine_glyphs::cmd::font_view;
use glyphcraft_engine_glyphs::cmd::font_view_rows;
use glyphcraft_engine_glyphs::cmd::glyph;
use glyphcraft_engine_glyphs::cmd::glyph_find;
use glyphcraft_engine_glyphs::cmd::glyph_info;
use glyphcraft_engine_glyphs::cmd::glyph_menu;
use glyphcraft_engine_glyphs::cmd::glyph_order;
use glyphcraft_engine_glyphs::cmd::glyph_properties;
use glyphcraft_engine_glyphs::cmd::glyph_search;
use glyphcraft_engine_glyphs::cmd::glyph_set;
use glyphcraft_engine_glyphs::cmd::glyph_sets;
pub use glyphcraft_engine_glyphs::cmd::glyph_sources;
use glyphcraft_engine_glyphs::cmd::glyph_sources_query;
use glyphcraft_engine_glyphs::cmd::glyph_unicode_swap;
use glyphcraft_engine_hinting::cmd::hint_describe;
use glyphcraft_engine_hinting::cmd::hint_display;
use glyphcraft_engine_hinting::cmd::hint_import;
use glyphcraft_engine_hinting::cmd::hint_points;
use glyphcraft_engine_hinting::cmd::hint_preview;
use glyphcraft_engine_hinting::cmd::hint_ps;
use glyphcraft_engine_hinting::cmd::hint_remove;
use glyphcraft_engine_hinting::cmd::hint_tt;
use glyphcraft_engine_hinting::cmd::hint_tt_defs;
use glyphcraft_engine_hinting::cmd::hint_tt_dialogs;
use glyphcraft_engine_hinting::cmd::hint_tt_more;
pub use glyphcraft_engine_layers::cmd::guide;
use glyphcraft_engine_masters::cmd::font;
use glyphcraft_engine_masters::cmd::font_fields;
use glyphcraft_engine_masters::cmd::font_info_rows;
mod hoi;
mod hoi_describe;
pub use glyphcraft_engine_glyphs::cmd::import_drawings;
use glyphcraft_engine_layers::cmd::adjust;
use glyphcraft_engine_layers::cmd::image;
pub use glyphcraft_engine_layers::cmd::links;
mod import_naming;
use glyphcraft_engine_features::cmd::language_list;
use glyphcraft_engine_fonttools::cmd::inspect;
use glyphcraft_engine_layers::cmd::layer;
use glyphcraft_engine_layers::cmd::layer_copies;
pub(crate) use glyphcraft_engine_layers::cmd::layers;
pub use glyphcraft_engine_layers::cmd::layers_menu;
pub use glyphcraft_engine_layers::cmd::layers_rows;
use glyphcraft_engine_masters::cmd::info_edit_row;
use glyphcraft_engine_masters::cmd::instance_masters;
pub use glyphcraft_engine_masters::cmd::instance_names;
use glyphcraft_engine_masters::cmd::instance_preview;
use glyphcraft_engine_masters::cmd::instances;
use glyphcraft_engine_masters::cmd::interpolation;
use glyphcraft_engine_masters::cmd::name_particles;
use glyphcraft_engine_spacing::cmd::contextual_kerning;
use glyphcraft_engine_spacing::cmd::kerning;
use glyphcraft_engine_spacing::cmd::kerning_batch_plan;
use glyphcraft_engine_spacing::cmd::kerning_context;
use glyphcraft_engine_spacing::cmd::kerning_group_edits;
use glyphcraft_engine_spacing::cmd::kerning_groups;
use glyphcraft_engine_spacing::cmd::kerning_maintain;
use glyphcraft_engine_spacing::cmd::kerning_views;
use glyphcraft_engine_spacing::cmd::kerning_window;
mod licences;
pub use glyphcraft_engine_features::cmd::ligature;
mod loss_report;
pub use glyphcraft_engine_audit::cmd::match_masters;
use glyphcraft_engine_features::cmd::language_forms;
use glyphcraft_engine_features::cmd::mark_places;
use glyphcraft_engine_features::cmd::name_endings;
use glyphcraft_engine_layers::cmd::measure;
use glyphcraft_engine_layers::cmd::measure_line;
pub use glyphcraft_engine_masters::cmd::master_values;
pub use glyphcraft_engine_masters::cmd::masters;
mod menu_bar;
mod menus;
mod meta;
use glyphcraft_engine_automation::cmd::recent;
use glyphcraft_engine_color::cmd::palette;
use glyphcraft_engine_color::cmd::palette_dark;
use glyphcraft_engine_color::cmd::palette_set;
use glyphcraft_engine_drawing::cmd::node;
use glyphcraft_engine_drawing::cmd::path;
use glyphcraft_engine_drawing::cmd::pathops;
use glyphcraft_engine_export::cmd::project;
pub use glyphcraft_engine_glyphs::cmd::preview;
pub use glyphcraft_engine_glyphs::cmd::preview_compare;
pub use glyphcraft_engine_glyphs::cmd::preview_line;
use glyphcraft_engine_masters::cmd::metric_defs;
use glyphcraft_engine_masters::cmd::new_document;
use glyphcraft_engine_masters::cmd::numbers;
use glyphcraft_engine_spacing::cmd::metrics_io;
pub(crate) use glyphcraft_engine_spacing::cmd::metrics_keys;
mod recovery;
use glyphcraft_engine_glyphs::cmd::replace_part;
use glyphcraft_engine_layers::cmd::reference_font;
mod result_notice;
mod sample_strings;
use glyphcraft_engine_glyphs::cmd::selection_describe;
use glyphcraft_engine_glyphs::cmd::selection_edits;
use glyphcraft_engine_masters::cmd::scale_upm;
mod session;
mod settings;
use glyphcraft_engine_drawing::cmd::shape_order_view;
pub mod sharing;
use glyphcraft_engine_automation::cmd::shortcuts;
pub use glyphcraft_engine_drawing::cmd::stroke;
use glyphcraft_engine_features::cmd::snippets;
pub use glyphcraft_engine_glyphs::cmd::smart;
pub use glyphcraft_engine_masters::cmd::special_layers;
use glyphcraft_engine_spacing::cmd::space_center;
use glyphcraft_engine_spacing::cmd::spacing;
use glyphcraft_engine_spacing::cmd::spacing_shared;
mod targets;
mod text;
pub use glyphcraft_engine_drawing::cmd::transform;
use glyphcraft_engine_drawing::cmd::weight_kinks;
use glyphcraft_engine_drawing::cmd::weight_numbers;
use glyphcraft_engine_drawing::cmd::weight_stems;
pub use glyphcraft_engine_export::cmd::web_page;
use glyphcraft_engine_glyphs::cmd::text_preview;
use glyphcraft_engine_glyphs::cmd::text_preview_find;
use glyphcraft_engine_glyphs::cmd::text_preview_fonts;
pub use glyphcraft_engine_glyphs::cmd::text_preview_lines;
use glyphcraft_engine_glyphs::cmd::text_preview_picture;
use glyphcraft_engine_glyphs::cmd::text_preview_waterfall;
use glyphcraft_engine_glyphs::cmd::tokens;
use glyphcraft_engine_masters::cmd::vertical_metrics;
use glyphcraft_engine_spacing::cmd::transform_metrics;
mod word_lists;
use glyphcraft_engine_audit::cmd::audit_fix_binary;
use glyphcraft_engine_audit::cmd::audit_fix_glyph;
use glyphcraft_engine_audit::cmd::audit_fix_info;
use glyphcraft_engine_audit::cmd::audit_profiles;
use glyphcraft_engine_audit::cmd::audit_reports;
pub use glyphcraft_engine_audit::cmd::audit_services;
use glyphcraft_engine_automation::cmd::actions_plan;
use glyphcraft_engine_drawing::cmd::add_shape;
pub use glyphcraft_engine_drawing::cmd::add_traced;
use glyphcraft_engine_drawing::cmd::attach_cap;
use glyphcraft_engine_drawing::cmd::attach_segment;
use glyphcraft_engine_drawing::cmd::attachment_match;
use glyphcraft_engine_drawing::cmd::attributes_clipboard;
use glyphcraft_engine_drawing::cmd::autotrace;
use glyphcraft_engine_drawing::cmd::trace_pages;
pub use glyphcraft_engine_export::cmd::file_io;
use glyphcraft_engine_export::cmd::instance;
use glyphcraft_engine_export::cmd::merge_masters;
pub use glyphcraft_engine_export::cmd::proof;
use glyphcraft_engine_export::cmd::proof_print;
use glyphcraft_engine_fonttools::cmd::cid;
pub use glyphcraft_engine_fonttools::cmd::collection;
use glyphcraft_engine_fonttools::cmd::convert_file;
use glyphcraft_engine_fonttools::cmd::dehint;
use glyphcraft_engine_fonttools::cmd::diff;
use glyphcraft_engine_fonttools::cmd::dump;
use glyphcraft_engine_fonttools::cmd::freeze;
use glyphcraft_engine_fonttools::cmd::glyph_order_file;
use glyphcraft_engine_fonttools::cmd::layout_file;
use glyphcraft_engine_fonttools::cmd::merge_file;
use glyphcraft_engine_fonttools::cmd::metrics_report;
use glyphcraft_engine_fonttools::cmd::optimize;
use glyphcraft_engine_fonttools::cmd::outlines_file;
use glyphcraft_engine_fonttools::cmd::sources;
use glyphcraft_engine_fonttools::cmd::subset;
use glyphcraft_engine_fonttools::cmd::table_tree;
use glyphcraft_engine_fonttools::cmd::table_view;
use glyphcraft_engine_fonttools::cmd::tables_file;
use glyphcraft_engine_fonttools::cmd::tables_import;
use glyphcraft_engine_fonttools::cmd::transform_file;
use glyphcraft_engine_fonttools::cmd::variations_file;
use glyphcraft_engine_glyphs::cmd::component_describe;
use glyphcraft_engine_glyphs::cmd::component_instance;
use glyphcraft_engine_glyphs::cmd::glyph_data_file;
pub use glyphcraft_engine_glyphs::cmd::same_change;
use glyphcraft_engine_masters::cmd::variation_sequences;
pub use glyphcraft_engine_masters::cmd::variation_tools;
use glyphcraft_engine_spacing::cmd::autokern;
use glyphcraft_engine_spacing::cmd::autospace;
use glyphcraft_engine_spacing::cmd::take_from;
mod console;
use glyphcraft_engine_glyphs::cmd::construction;
mod context_menu;
mod context_menu_rules;
use glyphcraft_engine_drawing::cmd::corner;
pub use glyphcraft_engine_drawing::cmd::corner_helpers;
pub use glyphcraft_engine_drawing::cmd::corner_made;
pub use glyphcraft_engine_drawing::cmd::corner_sizes;
use glyphcraft_engine_drawing::cmd::detect;
use glyphcraft_engine_glyphs::cmd::derived_glyphs;
use glyphcraft_engine_layers::cmd::display_aids;
pub use glyphcraft_engine_masters::cmd::cross_axis;
mod display_strings;
use glyphcraft_engine_drawing::cmd::drag_aids;
pub use glyphcraft_engine_fonttools::cmd::encodings;
pub mod every_master;
pub use glyphcraft_engine_automation::cmd::external_changes;
use glyphcraft_engine_drawing::cmd::find_outline;
use glyphcraft_engine_export::cmd::export_check;
pub use glyphcraft_engine_export::cmd::export_profiles;
use glyphcraft_engine_export::cmd::export_results;
pub use glyphcraft_engine_export::cmd::export_settings;
pub use glyphcraft_engine_export::cmd::export_setup;
use glyphcraft_engine_glyphs::cmd::expressions;
use glyphcraft_engine_glyphs::cmd::file_helpers;
mod font_record;
mod format_module;
use glyphcraft_engine_automation::cmd::plugin;
use glyphcraft_engine_automation::cmd::plugin_manager;
use glyphcraft_engine_color::cmd::palette_settings;
use glyphcraft_engine_color::cmd::pixel;
use glyphcraft_engine_drawing::cmd::geometry_helpers;
pub use glyphcraft_engine_drawing::cmd::make_shape;
use glyphcraft_engine_drawing::cmd::nonlinear;
use glyphcraft_engine_glyphs::cmd::glyph_artwork;
use glyphcraft_engine_glyphs::cmd::glyph_outlines;
pub use glyphcraft_engine_glyphs::cmd::make_component;
use glyphcraft_engine_glyphs::cmd::overlay;
use glyphcraft_engine_glyphs::cmd::part_list;
pub use glyphcraft_engine_glyphs::cmd::related;
use glyphcraft_engine_glyphs::cmd::reporter_draw;
use glyphcraft_engine_hinting::cmd::hint_view;
pub use glyphcraft_engine_layers::cmd::layer_display;
pub use glyphcraft_engine_layers::cmd::measurements;
use glyphcraft_engine_layers::cmd::power_guides;
pub use glyphcraft_engine_masters::cmd::math_base;
use glyphcraft_engine_spacing::cmd::kerning_audit;
pub(crate) use glyphcraft_engine_spacing::cmd::metrics_files;
pub use glyphcraft_engine_spacing::cmd::pair_list;
mod rules_schema;
use glyphcraft_engine_automation::cmd::script;
use glyphcraft_engine_automation::cmd::script_module;
use glyphcraft_engine_drawing::cmd::segment_reshape;
pub(crate) mod selections;
use glyphcraft_engine_drawing::cmd::shape_places;
mod stat_labels;
pub(crate) use glyphcraft_engine_drawing::cmd::stem_filters;
pub use glyphcraft_engine_drawing::cmd::tension;
pub use glyphcraft_engine_glyphs::cmd::status;
use glyphcraft_engine_glyphs::cmd::tab_previews;
use glyphcraft_engine_glyphs::cmd::tabs;
pub mod test_install;
use glyphcraft_engine_automation::cmd::url;
use glyphcraft_engine_drawing::cmd::thickness;
use glyphcraft_engine_drawing::cmd::view_switches;
use glyphcraft_engine_drawing::cmd::width_points;
use glyphcraft_engine_glyphs::cmd::view_export;
pub use glyphcraft_engine_hinting::cmd::tt_assembly;
use glyphcraft_engine_hinting::cmd::tt_debug;
use glyphcraft_engine_hinting::cmd::tt_program_text;

pub use glyphcraft_engine_base::cmd::*;

pub use self::autokern::{GROUP_DEPTH_SHARE, GROUP_DIFFERENCE, copy_of, default_round as autokern_default_round};
pub use self::autotrace::{TRACE_SMOOTHNESS, TRACE_THRESHOLD};
pub use self::clipboard_route::{KERNING_GROUP_FORMAT, PDF_FORMAT, flavour_of, over_another};
pub(crate) use self::file::of_active;
pub use self::glyph_set::copied_names;
pub use self::image::file_pixel_size;
pub use self::metrics_io::groups_from;
pub use drawing_layers::{DRAWING_GROUP, DRAWING_LAYER, drawing_group, is_drawing_layer};

use serde_json::Value;

use crate::Result;
use crate::params::TargetKind;
use glyphcraft_engine_base::Session;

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

/// Every command module's table, in registry order: the order menus and listings show commands
/// in.
///
/// **A new command module registers with two lines**: `mod my_area;` in the module list above,
/// and `my_area::specs,` at the end of this list (or after the module whose menu neighbours it
/// should follow).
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
    glyph_sets::specs,
    glyph_alternate::specs,
    ligature::specs,
    glyph_unicode_swap::specs,
    path::specs,
    freehand::specs,
    spacing::specs,
    vertical_metrics::specs,
    metrics_keys::specs,
    spacing_shared::specs,
    glyph_properties::specs,
    selection_describe::specs,
    selection_edits::specs,
    transform_metrics::specs,
    kerning::specs,
    contextual_kerning::specs,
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
    clear_layer::specs,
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
    dimension_cuts::specs,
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
    glyph_find::specs,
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
    features_changed::specs,
    smart::specs,
    rules_schema::specs,
    actions_plan::specs,
    snippets::specs,
    anchor_context::specs,
    anchor::specs,
    features_io::specs,
    alternates_in_turn::specs,
    trace_pages::specs,
    kern_from_code::specs,
    features_rules::specs,
    features_rules_edit::specs,
    features_dots::specs,
    name_endings::specs,
    language_forms::specs,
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
    weight_numbers::specs,
    weight_kinks::specs,
    instance_masters::specs,
    name_particles::specs,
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
    hint_remove::specs,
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
    adjust::specs,
    links::specs,
    color_export::specs,
    tables_file::specs,
    table_tree::specs,
    table_view::specs,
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
    part_list::specs,
    derived_glyphs::specs,
    autospace::specs,
    autokern::specs,
    kerning_audit::specs,
    pair_list::specs,
    stem_filters::specs,
    tension::specs,
    thickness::specs,
    width_points::specs,
    corner_helpers::specs,
    corner_made::specs,
    geometry_helpers::specs,
    find_outline::specs,
    nonlinear::specs,
    autotrace::specs,
    add_traced::specs,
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
    same_change::specs,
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
    component_forms::specs,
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
    registry::install(Install {
        commands: COMMAND_TABLES.to_vec(),
        slots: vec![crate::feature_state::slot_init()],
        hooks: Hooks { session_command: Some(dialog::session_command) },
    })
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
