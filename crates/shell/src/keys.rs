//! The keys: what the list gives each menu row, and what the person gave it instead in Settings, which counts at once.
//! The engine keeps a person's own keys, finds clashes and knows the keys of the system; it lists the rows and fixed keys
//! handed over here ([`all`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft::keymap::Overrides;
use craft::ui::runtime::commands::{
    AppCatalog, Binding, CommandDef, CommandInput, CommandRef, CommandSet as _, EditCommands, Fired, ModalRule, Scope, take_key_fired,
};
use craft::ui::shell::ScreenModeCommands;
use glyphcraft_kit::Value;
use glyphcraft_kit::cx::FULL_SCREEN;
use glyphcraft_kit::engine::settings::{MAX_RECENT_DOCUMENTS, Reserved};
use glyphcraft_kit::engine::shortcuts::{Chord, Custom, WindowCommand};
use glyphcraft_kit::list::{self, MenuRow, Node};
use glyphcraft_state::Tool;

use crate::app::App;
use crate::commanded::held_rows;
use crate::workspaces::MAX_OWN;
use crate::{menus, rows, tools};

/// Off the Mac Cmd and Ctrl are one key, so a row with both there would have the key of another row. **F11** is the usual
/// key of full screen there.
const OFF_MAC: &[(&str, &str)] = &[
    ("glyph.create-composite", "Cmd+Shift+K"),
    ("path.background-from-file", "Cmd+Alt+Shift+I"),
    ("path.swap-with-background", "Cmd+Shift+J"),
    ("view.show-master-compatibility", "Cmd+Alt+Shift+C"),
    (FULL_SCREEN, "F11"),
];
/// The keys every text field has as well: nobody can change them.
const OF_FIELDS: &[&str] = &["edit.undo", "edit.redo", rows::CUT, rows::COPY, rows::PASTE, "edit.delete", rows::SELECT_ALL];
/// The first nine masters.
const MASTERS: std::ops::RangeInclusive<usize> = 1..=9;
/// 1.2.6: the eight steps of Fit Curve, on ⌃⌥1 to ⌃⌥8; rows of the canvas without a place in a menu.
const FIT_STEPS: std::ops::RangeInclusive<usize> = 1..=8;
const FIT_STEP: &str = "path.fit-step-";

/// What the person changed, as it was read last.
#[derive(Default)]
pub struct Own(Option<Value>);

/// The second key of Hide Panels, for keyboards that have no key for the backslash, and what it is called in Settings.
const HIDE_TOO: (&str, &str) = ("Cmd+.", "window.hide-panels.second");
/// The key every Mac app has for its help, beside **F1**.
const HELP_ON_MAC: &str = "Cmd+Shift+/";

/// The key a row has at the start, as text: `Cmd+Shift+Z`.
fn at_start(row: &MenuRow) -> Option<String> {
    let own = OFF_MAC.iter().find(|(id, _)| *id == row.id && !cfg!(target_os = "macos"));
    match own {
        Some((_, key)) => Some((*key).to_owned()),
        None => row.key.and_then(menus::chord).map(|chord| chord.portable()),
    }
}

/// The key a row has now: the person's own, or the one at the start.
fn key_of(own: &HashMap<&str, Option<Chord>>, row: &MenuRow) -> Option<Chord> {
    match own.get(row.id) {
        Some(chord) => *chord,
        None => at_start(row).and_then(|key| Chord::parse(&key).ok()),
    }
}

/// The keys the person gave to rows.
fn own_of(custom: &Custom) -> HashMap<&str, Option<Chord>> {
    custom.iter().filter(|(id, _)| list::rows().contains_key(id) && !OF_FIELDS.contains(id)).collect()
}

/// Where the key of a row of the list works, as the engine names it.
fn when(at: Option<&str>) -> Option<&'static str> {
    match at? {
        "letter" => Some("editView"),
        "line" => Some("textMode"),
        "glyphs" => Some("fontView"),
        _ => None,
    }
}

/// What each row runs while Option is held: its id, its row, and the key of the row with Option. No key when the row has
/// none or one with Option already, or when that is the key of another row. `own` are the keys the person gave to rows.
fn held_keys(own: &HashMap<&str, Option<Chord>>) -> Vec<(String, &'static str, Option<String>)> {
    let of = |row: &MenuRow| key_of(own, row);
    let rows = list::rows();
    let taken: HashSet<String> = rows.values().filter(|row| is_command(row)).filter_map(|row| of(row)).map(|chord| chord.pressed().text()).collect();
    let with_option = |row: &'static str| {
        let chord = rows.get(row).and_then(|row| of(row)).filter(|chord| !chord.alt)?;
        let chord = Chord { alt: true, ..chord };
        (!taken.contains(&chord.pressed().text())).then(|| chord.text())
    };
    held_rows().map(|(id, row)| (id, row, with_option(row))).collect()
}

/// The rows that have a key of the app: a Mac has its own for the rows of the system, and one row can stand for many.
fn is_command(row: &MenuRow) -> bool {
    let of_app = !row.system || row.id == rows::QUIT || !cfg!(target_os = "macos") && row.id == FULL_SCREEN;
    of_app && !row.note.is_some_and(|note| note.starts_with("one row each"))
}

/// Every key of the menus. A key the keymap cannot read stays without effect; the row still works.
pub fn input() -> CommandInput {
    let binding = |key: String| Binding::parse(&key).inspect_err(|e| log::error!("the key {key}: {e:?}")).ok();
    let mut defs: Vec<CommandDef> = Vec::new();
    // craft has Select All itself, under another id (`menus::command`).
    for (id, row) in list::rows().iter().filter(|(id, _)| **id != rows::SELECT_ALL) {
        let mut def = CommandDef::new(CommandRef::new(*id), row.label, Scope::app());
        if let Some(binding) = Some(row).filter(|row| is_command(row)).and_then(|row| at_start(row)).and_then(binding) {
            def = def.with_default(binding);
        }
        if *id == rows::HIDE_PANELS
            && let Some(binding) = binding(HIDE_TOO.0.to_owned())
        {
            def = def.with_default(binding);
        }
        if *id == crate::help::ROW
            && cfg!(target_os = "macos")
            && let Some(binding) = binding(HELP_ON_MAC.to_owned())
        {
            def = def.with_default(binding);
        }
        if rows::anywhere(id) {
            def = def.with_modal(ModalRule::InDialogs);
        }
        defs.push(def);
    }
    defs.extend(MASTERS.map(|at| {
        let def = CommandDef::new(CommandRef::new(format!("{}{at}", rows::MASTER)), format!("Master {at}"), Scope::app());
        binding(format!("Cmd+{at}")).into_iter().fold(def, CommandDef::with_default)
    }));
    defs.extend(FIT_STEPS.map(|at| {
        let def = CommandDef::new(CommandRef::new(format!("{FIT_STEP}{at}")), format!("Fit Curve Step {at}"), Scope::app());
        binding(format!("Ctrl+Alt+{at}")).into_iter().fold(def, CommandDef::with_default)
    }));
    defs.extend(held_keys(&HashMap::new()).into_iter().map(|(id, row, key)| {
        let name = list::rows().get(row).map_or(row, |row| row.label);
        let def = CommandDef::new(CommandRef::new(id), name, Scope::app());
        key.and_then(binding).into_iter().fold(def, CommandDef::with_default)
    }));
    let numbered = [
        (rows::OPEN_RECENT, "Open Recent", MAX_RECENT_DOCUMENTS),
        (rows::OPEN_FONT, "Show Font", rows::MOST_FONTS),
        (rows::OWN_WORKSPACE, "Workspace", MAX_OWN),
        (rows::DELETE_OWN, "Delete Workspace", MAX_OWN),
    ];
    for (start, name, count) in numbered {
        defs.extend(
            (0..count).map(|at| CommandDef::new(CommandRef::new(format!("{start}{at}")), name, Scope::app()).with_modal(ModalRule::InDialogs)),
        );
    }
    for tool in Tool::ALL {
        defs.push(CommandDef::new(tools::command(tool), format!("{tool:?}"), tools::SCOPE.scope().unwrap_or_else(Scope::app)));
    }
    if cfg!(debug_assertions) {
        defs.extend(
            list::surfaces().iter().map(|part| CommandDef::new(CommandRef::new(format!("{}{}", rows::OPEN_PART, part.id)), part.name, Scope::app())),
        );
    }
    defs.sort_by(|a, b| a.command.id.cmp(&b.command.id));
    match AppCatalog::new(defs, 1) {
        Ok(catalog) => CommandInput::new().catalog(catalog).overrides(Arc::new(without_screen_modes())),
        Err(e) => {
            log::error!("the keys of the menus: {e:?}");
            CommandInput::new()
        }
    }
}

/// The command craft knows a row by, for its menus and keys.
pub fn command(row: &str) -> CommandRef {
    if row == rows::SELECT_ALL { CommandRef::new(EditCommands::SelectAll.id()) } else { CommandRef::new(row.to_owned()) }
}

/// The row a command of craft stands for.
pub fn row(command: &str) -> &str {
    if command == EditCommands::SelectAll.id() { rows::SELECT_ALL } else { command }
}

/// Every row that can have a key, and the keys nobody can change: what Settings shows and where the engine looks for clashes.
pub fn all() -> Vec<WindowCommand> {
    fn walk(nodes: &[Node], section: &str, all: &mut Vec<WindowCommand>) {
        for node in nodes {
            let Node::Row(row) = node else { continue };
            // It has no place in the menus yet either.
            if row.later {
                continue;
            }
            // `Rerun: *last filter*` names what stands there once there is something.
            let label = row.label.split(": *").next().unwrap_or(row.label);
            if !row.rows.is_empty() {
                walk(&row.rows, &format!("{section} › {label}"), all);
            } else if is_command(row) {
                all.push(WindowCommand {
                    id: row.id.to_owned(),
                    label: label.to_owned(),
                    section: section.to_owned(),
                    menu: true,
                    shortcut: at_start(row),
                    fixed: OF_FIELDS.contains(&row.id),
                    when: when(row.at),
                });
            }
        }
    }
    let mut all = Vec::new();
    for menu in list::menus() {
        walk(&menu.rows, menu.name, &mut all);
    }
    let fixed = |id: String, label: &str, section: &str, key: &str, when| {
        let shortcut = menus::chord(key).map(|chord| chord.portable());
        WindowCommand { id, label: label.to_owned(), section: section.to_owned(), menu: false, shortcut, fixed: true, when }
    };
    all.push(fixed(HIDE_TOO.1.to_owned(), "Hide Panels", "Window", "⌘.", None));
    all.extend(MASTERS.map(|at| fixed(format!("{}{at}", rows::MASTER), &format!("Master {at}"), "Control Bar", &format!("⌘{at}"), None)));
    all.extend(FIT_STEPS.map(|at| fixed(format!("{FIT_STEP}{at}"), &format!("Fit Curve Step {at}"), "Path", &format!("⌃⌥{at}"), Some("editView"))));
    for tool in tools::Tools::new().listed() {
        if let Some(key) = tool.key {
            all.push(fixed(tools::command(tool.tool).id.to_string(), &format!("{:?}", tool.tool), "Tools", key, Some("editView")));
        }
    }
    for row in ["19.3.1", "19.3.2"].iter().filter_map(|id| list::entry(id)).flat_map(|entry| &entry.rows) {
        let (Some(label), Some(key)) = (&row.label, &row.key) else { continue };
        let Some(when) = when(row.at.as_deref()) else { continue };
        let section = match when {
            "editView" => "In the Letter",
            "textMode" => "In a Line",
            _ => "In Glyphs",
        };
        // A key alone can't be given to a row, so it is in nobody's way.
        for key in each(key, row.note.as_deref().unwrap_or("")).iter().filter(|key| key.starts_with(['⌃', '⌥', '⇧', '⌘'])) {
            all.push(fixed(format!("key.{key}.{when}"), label, section, key, Some(when)));
        }
    }
    all
}

/// The keys a line of the list names: `Arrows, ⇧Arrows` are eight, `⌃⌥1 to ⌃⌥8` are eight, and `with ⇧ 10` in its note
/// stands for the same ones with Shift.
fn each(text: &str, note: &str) -> Vec<String> {
    let mac = cfg!(target_os = "macos");
    if !mac && note.contains("only on a Mac") {
        return Vec::new();
    }
    let text = match note.split_once("on Windows and Linux ") {
        Some((_, there)) if !mac => there.replace("Alt", "⌥").replace(" and ", ", "),
        _ => text.to_owned(),
    };
    let mut keys = Vec::new();
    for part in text.split(", ") {
        if let Some((first, last)) = part.split_once(" to ") {
            let digit = |key: &str| key.chars().last().and_then(|key| key.to_digit(10));
            let held = first.trim_end_matches(|key: char| key.is_ascii_digit());
            if let (Some(first), Some(last)) = (digit(first), digit(last)) {
                keys.extend((first..=last).map(|key| format!("{held}{key}")));
            }
        } else if let Some(held) = part.strip_suffix("Arrows") {
            keys.extend(["←", "→", "↑", "↓"].map(|key| format!("{held}{key}")));
        } else {
            keys.push(part.to_owned());
        }
    }
    let mut more = Vec::new();
    for (words, held) in [("with ⇧ 10", '⇧'), ("with ⌘ 100", '⌘')] {
        if note.contains(words) {
            more.extend(keys.iter().map(|key| format!("{held}{key}")));
        }
    }
    keys.extend(more);
    keys
}

/// craft gives F and ⇧F to screen modes, which the list has not; ⇧F is the key of the Ellipse tool.
fn without_screen_modes() -> Overrides {
    let mut overrides = Overrides::new();
    for command in [ScreenModeCommands::Cycle, ScreenModeCommands::CycleBack] {
        overrides.insert(command.id(), Vec::new());
    }
    overrides
}

impl App {
    /// Takes a key that runs a menu row out of the input, before the window is drawn: else the page hears it too, and ⌥↓ would
    /// show the next master and move the selected node. The rows run with the next frame, as all do.
    pub(crate) fn keep_row_keys(&mut self, ctx: &egui::Context) {
        let fired = take_key_fired(ctx);
        let used = |fired: &&Fired| {
            let row = row(&fired.command.id);
            // These are the page's and the fields' as well, which know what the key means there.
            !rows::OF_FIELDS.contains(&row) && !rows::CLIP.contains(&row) && self.row_of_key(row).is_some()
        };
        // A dialog or a field that has the keyboard hears every key.
        let page = self.apart().is_none() && !ctx.egui_wants_keyboard_input();
        let places: Vec<usize> = fired.iter().filter(|_| page).filter(used).filter_map(|fired| fired.place).collect();
        if !fired.is_empty() {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        self.key_rows.extend(fired);
        let down = &mut self.keys_down;
        if places.is_empty() && down.is_empty() {
            return;
        }
        ctx.input_mut(|input| {
            for (at, event) in input.events.iter_mut().enumerate() {
                let egui::Event::Key { key, pressed, repeat, .. } = event else { continue };
                if !*pressed {
                    down.retain(|held| held != key);
                } else if places.contains(&at) {
                    *pressed = false;
                    if !down.contains(key) {
                        down.push(*key);
                    }
                } else if *repeat && down.contains(key) {
                    // A key that is held stays with the row.
                    *pressed = false;
                } else {
                    down.retain(|held| held != key);
                }
            }
        });
    }

    /// The row a pressed key runs, when craft found the row `id` for it. A row whose key works only in one place leaves it
    /// elsewhere to the row that has the same key there; without one the key does nothing.
    pub(crate) fn row_of_key<'r>(&self, id: &'r str) -> Option<&'r str> {
        let in_tab = self.window.stand.front != glyphcraft_state::Front::Glyphs;
        let here = |row: &MenuRow| row.at.is_none_or(|at| (at != "glyphs") == in_tab);
        let Some(row) = list::rows().get(id).filter(|row| !here(row)) else { return Some(id) };
        let custom = Custom::of(self.session.settings());
        let own = own_of(&custom);
        let key = key_of(&own, row)?.pressed();
        let same = |other: &&&MenuRow| other.at.is_some() && here(other) && key_of(&own, other).is_some_and(|chord| chord.pressed() == key);
        list::rows().values().find(same).map(|row| row.id)
    }

    /// Takes over the keys the person changed in Settings since the last frame.
    pub(crate) fn take_keys(&mut self) {
        let settings = self.session.settings();
        let now = settings.reserved::<Value>(Reserved::Shortcuts).ok().flatten();
        if self.own_keys.0 == now {
            return;
        }
        let mut overrides = without_screen_modes();
        let custom = Custom::of(settings);
        let own = own_of(&custom);
        for (id, chord) in &own {
            overrides.insert(*id, chord.map(|chord| chord.text()).into_iter().collect());
        }
        if !own.is_empty() {
            for (id, _, key) in held_keys(&own) {
                overrides.insert(id, key.into_iter().collect());
            }
        }
        self.input = self.input.clone().overrides(Arc::new(overrides));
        self.own_keys = Own(now);
        self.ctx.request_repaint();
    }
}
