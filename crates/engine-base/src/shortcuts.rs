//! The user's keyboard shortcuts: which key combination runs which command in place of its built-in one.
//!
//! The overrides are kept in the settings under `shortcuts.custom` ([`Reserved::Shortcuts`]), a list of
//! `{command, shortcut}` with an empty shortcut for a command that has none any more. A command without an entry keeps
//! its built-in shortcut. [`Custom::of`] reads the list; an entry that cannot be read is left out and reported, and one
//! for a command this build does not have is kept. The commands that change the list are in `cmd/shortcuts.rs`.
//!
//! An entry may also carry `params`, which name what the command runs ([`arg_key`]): a macro or a script module for
//! `script.run`, a filter module for `plugin.runFilter`. Each is a shortcut of its own, so two macros have different
//! keys.
//!
//! A custom shortcut is one key with at least one modifier, or F1 to F12 alone, written in Mac notation (`Cmd+Alt+K`).
//! Off macOS Cmd is Ctrl, so `Cmd+K` and `Ctrl+K` are one combination there ([`Chord::pressed`]), and a command whose built-in shortcut
//! would then be another command's has one of its own there ([`built_in`]).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::settings::{Reserved, UserSettings};

/// Most commands with a shortcut of the user's own.
pub const MAX_CUSTOM: usize = 2048;
/// Longest text read as a shortcut, in bytes.
pub const MAX_TEXT_BYTES: usize = 64;
/// Longest command id read, in bytes.
pub const MAX_COMMAND_BYTES: usize = 128;
/// Longest macro name or module id a shortcut entry holds, in bytes.
pub const MAX_ARG_BYTES: usize = 1024;

/// Marks an argument of `script.run` that names a script module (`{module}`) and not a macro. No macro
/// name read from `params` starts with a NUL.
const MODULE_MARK: &str = "\0module:";

/// The module id of the argument of a script module's shortcut; `None` for any other argument.
pub fn script_module(arg: &str) -> Option<&str> {
    arg.strip_prefix(MODULE_MARK)
}

/// What an argument is called in labels and messages.
pub fn arg_name(arg: &str) -> &str {
    script_module(arg).unwrap_or(arg)
}

/// The parameter a shortcut of `command` may carry: `script.run {macro}` (or `{module}`) and `plugin.runFilter {id}`.
pub fn arg_key(command: &str) -> Option<&'static str> {
    match command {
        "script.run" => Some("macro"),
        "plugin.runFilter" => Some("id"),
        _ => None,
    }
}

/// The argument in the `params` of an entry or a request for `command`.
pub fn read_arg(command: &str, params: &Value) -> Result<String, String> {
    let Some(key) = arg_key(command) else {
        return Err(format!("a shortcut of `{command}` takes no `params`: only script.run and plugin.runFilter do"));
    };
    let map = params.as_object().filter(|map| map.len() == 1);
    let text = |key: &str| map.and_then(|map| map.get(key)).and_then(Value::as_str).filter(|a| !a.is_empty() && a.len() <= MAX_ARG_BYTES);
    if command == "script.run"
        && let Some(id) = text("module")
    {
        return Ok(format!("{MODULE_MARK}{id}"));
    }
    match text(key).filter(|arg| !arg.starts_with('\0')) {
        Some(arg) => Ok(arg.to_string()),
        None => {
            let or = if command == "script.run" { " or {\"module\": id}" } else { "" };
            Err(format!("`params` of `{command}` is {{\"{key}\": string}}{or} of 1 to {MAX_ARG_BYTES} bytes"))
        }
    }
}

/// The `params` of the shortcut of `command` with `arg`.
pub fn arg_params(command: &str, arg: &str) -> Option<Value> {
    arg_key(command).map(|key| {
        let mut map = serde_json::Map::new();
        let key = if command == "script.run" && script_module(arg).is_some() { "module" } else { key };
        map.insert(key.to_string(), json!(arg_name(arg)));
        Value::Object(map)
    })
}

/// Most unreadable entries reported.
const MAX_PROBLEMS: usize = 16;

/// The keys a shortcut may end in, by the name it is stored under.
const KEYS: &[&str] = &[
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "F13",
    "F14",
    "F15",
    "F16",
    "F17",
    "F18",
    "F19",
    "F20",
    "Escape",
    "Tab",
    "Backspace",
    "Enter",
    "Space",
    "Insert",
    "Delete",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Up",
    "Down",
    "Left",
    "Right",
    "-",
    "=",
    "+",
    "[",
    "]",
    "\\",
    ";",
    "'",
    "`",
    ",",
    ".",
    "/",
];

/// Other names a key is written with.
const ALIASES: &[(&str, &str)] = &[
    ("Esc", "Escape"),
    ("Return", "Enter"),
    ("Del", "Delete"),
    ("ArrowUp", "Up"),
    ("ArrowDown", "Down"),
    ("ArrowLeft", "Left"),
    ("ArrowRight", "Right"),
    ("Minus", "-"),
    ("Equals", "="),
    ("Equal", "="),
    ("Plus", "+"),
    ("OpenBracket", "["),
    ("CloseBracket", "]"),
    ("Backslash", "\\"),
    ("Semicolon", ";"),
    ("Quote", "'"),
    ("Backtick", "`"),
    ("Comma", ","),
    ("Period", "."),
    ("Slash", "/"),
];

/// The platform a shortcut is written for. It decides the symbols and whether Cmd is Ctrl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
    Linux,
}

impl Platform {
    /// The platform of this build; a build for the browser counts as Linux, so a page passes the one it runs on.
    pub const fn here() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }

    /// `mac`, `windows` or `linux`.
    pub fn parse(text: &str) -> Option<Platform> {
        match text {
            "mac" => Some(Platform::Mac),
            "windows" => Some(Platform::Windows),
            "linux" => Some(Platform::Linux),
            _ => None,
        }
    }
}

/// The built-in shortcuts, in Mac notation, that commands have off macOS because their own one is another command's
/// there. In text mode the arrows with Ctrl are the left side's; Home stands for Left and End for Right on the right
/// side, and with Alt alone they shift the outline.
pub const OFF_MAC: &[(&str, &str)] = &[
    ("spacing.increaseRightSidebearing", "Cmd+End"),
    ("spacing.increaseRightSidebearingBy10", "Cmd+Shift+End"),
    ("spacing.decreaseRightSidebearing", "Cmd+Home"),
    ("spacing.decreaseRightSidebearingBy10", "Cmd+Shift+Home"),
    ("spacing.shiftOutlineLeft", "Alt+Home"),
    ("spacing.shiftOutlineLeftBy10", "Alt+Shift+Home"),
    ("spacing.shiftOutlineRight", "Alt+End"),
    ("spacing.shiftOutlineRightBy10", "Alt+Shift+End"),
    ("kerning.increaseRight", "Cmd+Alt+End"),
    ("kerning.increaseRightBy10", "Cmd+Alt+Shift+End"),
    ("kerning.decreaseRight", "Cmd+Alt+Home"),
    ("kerning.decreaseRightBy10", "Cmd+Alt+Shift+Home"),
    ("fitCurve.applyStep", "Cmd+Alt+Shift+1"),
    ("glyph.createComposite", "Cmd+Shift+K"),
    ("glyph.updateMetricsForAllMasters", "Cmd+Alt+Shift+M"),
    ("hint.tt.autohintGlyph", "Cmd+Alt+Shift+H"),
    ("path.reverseContours", "Cmd+Alt+Shift+V"),
    ("path.swapWithBackground", "Cmd+Shift+J"),
];

/// The built-in shortcut of `command` on `platform`; `shortcut` is the one of its row in the command table, which is
/// written for macOS.
pub fn built_in<'a>(command: &str, shortcut: &'a str, platform: Platform) -> &'a str {
    match OFF_MAC.iter().find(|(id, _)| platform != Platform::Mac && *id == command) {
        Some(&(_, own)) => own,
        None => shortcut,
    }
}

/// A key combination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chord {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The key, by its name in [`KEYS`].
    pub key: &'static str,
}

impl Chord {
    /// Reads `Cmd+Ctrl+Alt+Shift+Key`, the modifiers in any order; case does not matter.
    pub fn parse(text: &str) -> Result<Chord, String> {
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_TEXT_BYTES {
            return Err(format!("a shortcut is from 1 to {MAX_TEXT_BYTES} characters, such as Cmd+Alt+K"));
        }
        // The plus key is the last character after the modifiers' own plus signs.
        let (mods, key) = match text.strip_suffix('+') {
            Some("") => ("", "+"),
            Some(rest) => (rest.strip_suffix('+').ok_or_else(|| format!("`{text}` names no key"))?, "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        let mut chord =
            Chord { cmd: false, ctrl: false, alt: false, shift: false, key: key_named(key.trim()).ok_or_else(|| format!("`{text}` names no key"))? };
        for name in mods.split('+').map(str::trim).filter(|m| !m.is_empty()) {
            let held = match name.to_ascii_lowercase().as_str() {
                "cmd" | "command" => &mut chord.cmd,
                "ctrl" | "control" => &mut chord.ctrl,
                "alt" | "option" => &mut chord.alt,
                "shift" => &mut chord.shift,
                _ => return Err(format!("`{name}` is no modifier: they are Cmd, Ctrl, Alt and Shift")),
            };
            if std::mem::replace(held, true) {
                return Err(format!("`{text}` names {name} twice"));
            }
        }
        Ok(chord)
    }

    /// Reads a shortcut the user may give a command: a key with at least one modifier, or one of F1 to F12.
    pub fn custom(text: &str) -> Result<Chord, String> {
        let chord = Chord::parse(text)?;
        let function = chord.key.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n));
        if chord.cmd || chord.ctrl || chord.alt || chord.shift || function {
            Ok(chord)
        } else {
            Err(format!("`{}` needs Cmd, Ctrl, Alt or Shift with it", chord.key))
        }
    }

    /// The combination in Mac notation, as it is stored.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (held, name) in [(self.cmd, "Cmd+"), (self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if held {
                out.push_str(name);
            }
        }
        out.push_str(self.key);
        out
    }

    /// The keys pressed for it on this platform: off macOS Cmd is Ctrl.
    pub fn pressed(&self) -> Chord {
        self.pressed_on(Platform::here())
    }

    /// The keys pressed for it on `platform`: off macOS Cmd is Ctrl, so a combination with both has one Ctrl.
    pub fn pressed_on(&self, platform: Platform) -> Chord {
        if platform == Platform::Mac { *self } else { Chord { cmd: self.cmd || self.ctrl, ctrl: false, ..*self } }
    }

    /// The combination as menus on `platform` show it: `⌥⌘K` on macOS, `Ctrl+Alt+K` elsewhere.
    pub fn display(&self, platform: Platform) -> String {
        let chord = self.pressed_on(platform);
        let mac = platform == Platform::Mac;
        // Off macOS `pressed_on` leaves Ctrl under `cmd`.
        let modifiers = if mac {
            [(chord.ctrl, "⌃"), (chord.alt, "⌥"), (chord.shift, "⇧"), (chord.cmd, "⌘")]
        } else {
            [(chord.cmd, "Ctrl+"), (chord.alt, "Alt+"), (chord.shift, "Shift+"), (false, "")]
        };
        let mut out: String = modifiers.iter().filter(|(held, _)| *held).map(|(_, name)| *name).collect();
        out.push_str(if mac { mac_symbol(chord.key) } else { key_text(chord.key) });
        out
    }
}

/// The key as macOS menus show it.
fn mac_symbol(key: &'static str) -> &'static str {
    match key {
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        "Enter" => "↩",
        "Backspace" => "⌫",
        "Delete" => "⌦",
        "Escape" => "⎋",
        "Tab" => "⇥",
        other => key_text(other),
    }
}

/// The key as Windows and Linux show it.
fn key_text(key: &'static str) -> &'static str {
    match key {
        "PageUp" => "Page Up",
        "PageDown" => "Page Down",
        other => other,
    }
}

fn key_named(name: &str) -> Option<&'static str> {
    let named = |name: &str| KEYS.iter().copied().find(|k| k.eq_ignore_ascii_case(name));
    named(name).or_else(|| ALIASES.iter().find(|(alias, _)| alias.eq_ignore_ascii_case(name)).and_then(|(_, key)| named(key)))
}

/// A command of the window, or a key the window keeps for itself, that the shortcut commands list with the engine's
/// own. The window hands them over when it starts (`Session::set_window_commands`); without a window the rows of
/// [`crate::window_commands`] are listed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowCommand {
    pub id: String,
    pub label: String,
    /// The group it is listed under.
    pub section: String,
    /// It has a menu row.
    pub menu: bool,
    /// Its built-in shortcut, in Mac notation.
    pub shortcut: Option<String>,
    /// Its key cannot be changed: a tool's letter, or a key an area takes.
    pub fixed: bool,
    /// Where the shortcut works, as `CommandSpec::when` names it; `None` is everywhere.
    pub when: Option<&'static str>,
}

/// The user's own shortcuts: a command id, with the argument of its `params` if it has one, to a combination or to
/// none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Custom {
    map: BTreeMap<(String, Option<String>), Option<Chord>>,
    problems: Vec<String>,
}

impl Custom {
    /// The stored overrides. Entries that cannot be read are left out and named in [`Self::problems`].
    pub fn of(settings: &UserSettings) -> Custom {
        match settings.reserved::<Value>(Reserved::Shortcuts) {
            Ok(None | Some(Value::Null)) => Custom::default(),
            Ok(Some(value)) => Custom::read(&value),
            Err(e) => Custom { map: BTreeMap::new(), problems: vec![e.to_string()] },
        }
    }

    /// Reads a list of `{command, shortcut}`, as it is stored.
    pub fn read(value: &Value) -> Custom {
        let mut out = Custom::default();
        let Some(list) = value.as_array() else {
            out.problem("the stored shortcuts are not a list".into());
            return out;
        };
        if list.len() > MAX_CUSTOM {
            out.problem(format!("only the first {MAX_CUSTOM} of {} stored shortcuts are used", list.len()));
        }
        for entry in list.iter().take(MAX_CUSTOM) {
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            let (Some(command), Some(shortcut)) = (text("command"), text("shortcut")) else {
                out.problem("an entry without `command` and `shortcut`".into());
                continue;
            };
            if command.is_empty() || command.len() > MAX_COMMAND_BYTES {
                out.problem(format!("a command id is from 1 to {MAX_COMMAND_BYTES} bytes"));
                continue;
            }
            let arg = match entry.get("params").filter(|params| !params.is_null()) {
                None => None,
                Some(params) => match read_arg(command, params) {
                    Ok(arg) => Some(arg),
                    Err(why) => {
                        out.problem(format!("{command}: {why}"));
                        continue;
                    }
                },
            };
            let chord = match shortcut {
                "" => None,
                text => match Chord::custom(text) {
                    Ok(chord) => Some(chord),
                    Err(why) => {
                        out.problem(format!("{command}: {why}"));
                        continue;
                    }
                },
            };
            out.map.insert((command.to_string(), arg), chord);
        }
        out
    }

    fn problem(&mut self, text: String) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(text);
        }
    }

    /// What reading left out.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The override of `command` without `params`: `Some(None)` when its shortcut was removed, `None` without an
    /// override.
    pub fn get(&self, command: &str) -> Option<Option<Chord>> {
        self.get_for(command, None)
    }

    /// [`Self::get`] of the shortcut with `arg`.
    pub fn get_for(&self, command: &str, arg: Option<&str>) -> Option<Option<Chord>> {
        self.map.get(&(command.to_string(), arg.map(str::to_string))).copied()
    }

    /// The shortcut of `command` on this platform; `default` is the built-in one of its row in the command table
    /// ([`built_in`]).
    pub fn shortcut(&self, command: &str, default: Option<&str>) -> Option<String> {
        self.shortcut_for(command, None, default)
    }

    /// [`Self::shortcut`] of the shortcut with `arg`.
    pub fn shortcut_for(&self, command: &str, arg: Option<&str>, default: Option<&str>) -> Option<String> {
        match self.get_for(command, arg) {
            Some(chord) => chord.map(|c| c.text()),
            None => default.map(|text| built_in(command, text, Platform::here()).to_string()),
        }
    }

    /// Every override of a command without `params`, in the order of the command ids.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Option<Chord>)> {
        self.entries().filter(|(_, arg, _)| arg.is_none()).map(|(id, _, chord)| (id, chord))
    }

    /// Every override as `(command, argument, combination)`, in the order of the command ids.
    pub fn entries(&self) -> impl Iterator<Item = (&str, Option<&str>, Option<Chord>)> {
        self.map.iter().map(|((id, arg), chord)| (id.as_str(), arg.as_deref(), *chord))
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Sets an override; false when there are [`MAX_CUSTOM`] already.
    pub fn set(&mut self, command: &str, arg: Option<&str>, chord: Option<Chord>) -> bool {
        let key = (command.to_string(), arg.map(str::to_string));
        if command.len() > MAX_COMMAND_BYTES
            || arg.is_some_and(|a| a.len() > MAX_ARG_BYTES)
            || (self.map.len() >= MAX_CUSTOM && !self.map.contains_key(&key))
        {
            return false;
        }
        self.map.insert(key, chord);
        true
    }

    /// Removes an override; whether there was one.
    pub fn remove(&mut self, command: &str, arg: Option<&str>) -> bool {
        self.map.remove(&(command.to_string(), arg.map(str::to_string))).is_some()
    }

    /// The list as it is stored.
    pub fn to_value(&self) -> Value {
        let entry = |(id, arg, chord): (&str, Option<&str>, Option<Chord>)| {
            let mut out = json!({"command": id, "shortcut": chord.map(|c| c.text()).unwrap_or_default()});
            if let (Some(params), Some(map)) = (arg.and_then(|arg| arg_params(id, arg)), out.as_object_mut()) {
                map.insert("params".into(), params);
            }
            out
        };
        Value::Array(self.entries().map(entry).collect())
    }
}
