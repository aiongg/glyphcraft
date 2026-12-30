//! Part of `cmd`: what more than one area uses of it.

pub mod add_shape;
pub mod anchor;
pub mod attach_cap;
pub mod attach_clipboard;
pub mod attach_segment;
pub mod attachment_match;
pub mod attributes;
pub mod attributes_clipboard;
pub mod audit;
pub mod audit_fix_glyph;
pub mod autospace;
pub mod axis_refs;
pub mod background;
pub mod bitmap_edit;
pub mod bitmap_region;
pub mod bitmap_strikes;
pub mod clipboard_hints;
pub mod clipboard_masters;
pub mod collection;
pub mod collection_masters;
pub mod color_follow;
pub mod common;
pub mod compile;
pub mod compile_select;
pub mod contour_order;
pub mod corner;
pub mod custom_params;
pub mod custom_params_effective;
pub mod detect;
pub mod display_strings;
pub mod drag_aids;
pub mod drawn_shape;
pub mod edit;
pub mod edit_view_layout;
pub mod encodings;
pub mod every_master;
pub mod export_check;
pub mod export_profiles;
pub mod export_setup;
pub mod features;
pub mod features_check;
pub mod features_compile;
pub mod features_entries;
pub mod features_io;
pub mod features_rules;
pub mod features_rules_edit;
pub mod features_targets;
pub mod file;
pub mod file_io;
pub mod file_params;
pub mod file_picker;
pub mod file_questions;
pub mod filter;
pub mod font;
pub mod font_view;
pub mod format_warnings;
pub mod glyph;
pub mod glyph_alternate;
pub mod glyph_info;
pub mod glyph_selector;
pub mod glyph_set;
pub mod guide;
pub mod hint_ps;
pub mod hold_parts;
pub mod holds;
pub mod holes;
pub mod host_steps;
pub mod image;
pub mod info_edit_row;
pub mod instance;
pub mod instance_masters;
pub mod instances;
pub mod joined_forms;
pub mod keep_marks;
pub mod keep_widths;
pub mod kern_carry;
pub mod kerning_group_edits;
pub mod layer_display;
pub mod layers;
pub mod layers_rows;
pub mod layout_file;
pub mod ligature;
pub mod loss_report;
pub mod macro_chosen;
pub mod made_names;
pub mod make_component;
pub mod make_shape;
pub mod mark_giving;
pub mod master_set;
pub mod masters;
pub mod match_masters;
pub mod merged_layers;
pub mod metric_defs;
pub mod metrics_files;
pub mod metrics_io;
pub mod metrics_keys;
pub mod new_parts;
pub mod node;
pub mod off_grid;
pub mod paste_scale;
pub mod path;
pub mod pathops;
pub mod power_guides;
pub mod preview_line;
pub mod project;
pub mod proof;
pub mod proof_color;
pub mod registry;
pub mod rename_code;
pub mod same_look;
pub mod script;
pub mod selections;
pub mod session;
pub mod shape_places;
pub mod shared;
pub mod sharing;
pub mod spacing;
pub mod spacing_shared;
pub mod stamp;
pub mod stem_filters;
pub mod stroke;
pub mod style_links;
pub mod subset_source_fea;
pub mod tables_file;
pub mod targets;
pub mod text;
pub mod text_preview_fonts;
pub mod transform;
pub mod transform_metrics;
pub mod variation_tools;
pub mod view_export;
pub mod widths;

pub use self::clipboard_masters::SessionMark;
pub use self::edit::in_document;
pub use self::file::keep_file_notes;
pub use self::file_params::{FileAccess, FileForm, FileParam};
pub use self::registry::{CommandTable, Hooks, Install, SlotInit, command_specs, find as find_command};
pub use self::shared::source_feature_dir;
pub use self::text_preview_fonts::note_export;
pub use crate::command_spec as cmd;
pub use color_follow::color_parts_follow;
pub use widths::color_layers_follow_master;

use serde::Serialize;
use serde_json::Value;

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
    /// `panel:<id>`); `None` is everywhere.
    pub when: Option<&'static str>,
    /// The context menus that show the command (`canvas`, `canvas.node`…).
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
    // An entry that took a step back can be done again while the redo list is empty.
    let redoable = |d: &&crate::DocState| {
        !d.history.redo.is_empty() || d.history.undo.iter().any(|e| e.takes_back.as_ref().is_some_and(|t| t.cancels.is_none()))
    };
    s.active().filter(redoable).map(|_| ()).ok_or_else(|| "nothing to redo".into())
}

/// `cmd!(id, label, [menu…], shortcut, params, enabled, run)`; `cmd!(query …)` for commands that
/// only read.
#[macro_export]
macro_rules! command_spec {
    ($id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec { id: $id, label: $label, menu: &[$($m),*], shortcut: $sc, params: $params, enabled: $en, run: $run, journal: true, targets: &[], when: None, context: &[], files: &[], writes_files: false, showing_tab: None, own_text: &[] }
    };
    (query $id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec { id: $id, label: $label, menu: &[$($m),*], shortcut: $sc, params: $params, enabled: $en, run: $run, journal: false, targets: &[], when: None, context: &[], files: &[], writes_files: false, showing_tab: None, own_text: &[] }
    };
}
