//! The commands every GlyphCraft window has and the engine cannot run: view and window state (zoom, tabs, the View
//! menu's switches, the panels and dialogs that are windows of their own). A UI builds its menus, command search and
//! shortcut list from these rows and the engine's together, and runs a row of this table itself.
//!
//! Each row is what a [`crate::cmd::CommandSpec`] says for people, without `enabled` and `run`: label, menu path,
//! shortcut, parameters, where the shortcut works, the command that takes its place while Option is held, and for an
//! on/off switch its key and its state in a new window. An id is here or in the engine's registry, never in both.
//!
//! Answered by `menus.bar {window: true}`, `commands.list {host: true}`, and, while no window has handed its own list
//! over (`Session::set_window_commands`), `commands.search` and `settings.listShortcuts`.
//!
//! The commands of one toolkit's docking (`window.togglePanel`, `window.resetLayout`) are not in the table. The window
//! in `crates/ui` keeps tables of its own until it is replaced; `cargo xtask parity` fails when the two disagree.

use serde_json::{Map, Value, json};

use crate::shortcuts::Custom;

mod table;

/// One window command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// Menu placement; empty: not in a menu.
    pub menu: &'static [&'static str],
    /// Built-in shortcut, in Mac notation.
    pub shortcut: Option<&'static str>,
    /// Parameters, readable by people and agents.
    pub params: &'static str,
    /// Where the shortcut works, as `CommandSpec::when` names it; `None` is everywhere.
    pub when: Option<&'static str>,
    /// The command its menu row runs while Option (Alt) is held; that command has no row of its own.
    pub alternate: Option<&'static str>,
    /// The menu row flips a switch and shows a check mark while it is on.
    pub switch: Option<Switch>,
    /// Its key belongs to one area or is the first of [`numbered_keys`], and cannot be changed. The user can still give
    /// the command a shortcut besides it.
    pub fixed: bool,
    /// Only reports view state.
    pub query: bool,
}

/// An on/off switch of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    /// Its name in `menus.bar`'s `switches`, and in `view.getDisplayOptions` where that lists it. Two rows may flip one
    /// switch (Show Nodes and In Foreground).
    pub key: &'static str,
    /// Whether it is on in a new window.
    pub default: bool,
}

const fn window(
    id: &'static str,
    label: &'static str,
    menu: &'static [&'static str],
    shortcut: Option<&'static str>,
    params: &'static str,
) -> WindowSpec {
    WindowSpec { id, label, menu, shortcut, params, when: None, alternate: None, switch: None, fixed: false, query: false }
}

impl WindowSpec {
    const fn when(mut self, when: &'static str) -> Self {
        self.when = Some(when);
        self
    }

    const fn alternate(mut self, id: &'static str) -> Self {
        self.alternate = Some(id);
        self
    }

    const fn switch(mut self, key: &'static str, default: bool) -> Self {
        self.switch = Some(Switch { key, default });
        self
    }

    const fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }

    const fn query(mut self) -> Self {
        self.query = true;
        self
    }

    /// The built-in shortcut the user can change.
    pub fn changeable_shortcut(&self) -> Option<&'static str> {
        if self.fixed { None } else { self.shortcut }
    }

    /// The shortcut it has now: the user's own, else the built-in one. A fixed key stays when the user's own is removed.
    pub fn shown_shortcut(&self, custom: &Custom) -> Option<String> {
        let own = custom.shortcut(self.id, self.changeable_shortcut());
        if self.fixed { own.or_else(|| self.shortcut.map(str::to_string)) } else { own }
    }

    /// The row as `commands.list` gives it; with `detail`, its help text and what its params doc lists as well. A window command is
    /// always `enabled`: whether it can run is the window's to say.
    pub fn info(&self, detail: bool) -> Value {
        let mut out = Map::new();
        out.insert("id".into(), json!(self.id));
        out.insert("label".into(), json!(self.label));
        out.insert("menu".into(), json!(self.menu));
        out.insert("shortcut".into(), json!(self.shortcut));
        out.insert("params".into(), json!(self.params));
        out.insert("query".into(), json!(self.query));
        out.insert("enabled".into(), json!(true));
        out.insert("host".into(), json!(true));
        if let Some(when) = self.when {
            out.insert("when".into(), json!(when));
        }
        if let Some(alternate) = self.alternate {
            out.insert("alternate".into(), json!(alternate));
        }
        if let Some(switch) = self.switch {
            out.insert("switch".into(), json!({"key": switch.key, "default": switch.default}));
        }
        if self.fixed {
            out.insert("fixed".into(), json!(true));
        }
        if detail {
            if let Some(help) = crate::help::text(self.id) {
                out.insert("help".into(), json!(help));
            }
            let doc = crate::params_doc::parse(self.params);
            out.insert("paramKeys".into(), Value::Array(doc.param_keys_json()));
            out.insert("resultKeys".into(), Value::Array(doc.result_keys_json()));
            out.insert("inputSchema".into(), doc.input_schema());
        }
        Value::Object(out)
    }
}

/// Every window command, in the order the window lists them.
pub const WINDOW_COMMANDS: &[WindowSpec] = table::ROWS;

/// The window command `id`.
pub fn find(id: &str) -> Option<&'static WindowSpec> {
    WINDOW_COMMANDS.iter().find(|c| c.id == id)
}

/// Whether `id` takes the place of another row while Option is held, and so has none of its own.
pub fn is_alternate(id: &str) -> bool {
    WINDOW_COMMANDS.iter().any(|c| c.alternate == Some(id))
}

/// Masters with a shortcut: Cmd+1 to Cmd+9.
const MASTER_KEYS: u64 = 9;
/// The tab positions with a shortcut, Cmd+Alt+2 to Cmd+Alt+9; Cmd+Alt+1 is Show Font View.
const TAB_KEYS: std::ops::RangeInclusive<u64> = 2..=9;

/// A shortcut that runs a window command with a number.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberedKey {
    pub command: &'static str,
    pub params: Value,
    pub label: String,
    /// In Mac notation.
    pub shortcut: String,
}

/// The shortcuts of the first nine masters and of tabs 2 to 9.
pub fn numbered_keys() -> Vec<NumberedKey> {
    let masters = (0..MASTER_KEYS).map(|master| NumberedKey {
        command: "view.selectMaster",
        params: json!({ "master": master }),
        label: format!("Select Master {}", master + 1),
        shortcut: format!("Cmd+{}", master + 1),
    });
    let tabs = TAB_KEYS.map(|index| NumberedKey {
        command: "view.showTab",
        params: json!({ "index": index }),
        label: format!("Show Tab {index}"),
        shortcut: format!("Cmd+Alt+{index}"),
    });
    masters.chain(tabs).collect()
}
