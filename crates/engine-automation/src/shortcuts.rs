//! Part of `shortcuts`: what only this area uses of it.

pub use glyphcraft_engine_base::shortcuts::*;

use serde_json::Value;

/// `shortcut`, in Mac notation, as menus on `platform` show it ([`Chord::display`]); text that names no key is given
/// back as it is.
pub fn display(shortcut: &str, platform: Platform) -> String {
    Chord::parse(shortcut).map_or_else(|_| shortcut.to_string(), |chord| chord.display(platform))
}

/// What the operating system does with a combination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct System {
    pub reason: &'static str,
    /// No application receives it; otherwise it depends on the system's settings.
    pub blocked: bool,
}

/// What the operating system of this build does with `chord`, when it uses it.
pub fn system(chord: &Chord) -> Option<System> {
    let text = chord.pressed().text();
    if cfg!(target_os = "macos") {
        let (reason, blocked) = match text.as_str() {
            "Cmd+Tab" | "Cmd+Shift+Tab" => ("macOS uses it to switch applications.", true),
            "Cmd+Alt+Escape" => ("macOS uses it to force applications to quit.", true),
            "Cmd+`" | "Cmd+Shift+`" => ("macOS may use it to move between an application's windows.", false),
            "Cmd+Space" | "Cmd+Alt+Space" => ("macOS uses it for Spotlight unless the system's keyboard settings say otherwise.", false),
            "Ctrl+Left" | "Ctrl+Right" | "Ctrl+Up" | "Ctrl+Down" => {
                ("macOS uses it for Mission Control unless the system's keyboard settings say otherwise.", false)
            }
            _ => return None,
        };
        return Some(System { reason, blocked });
    }
    let blocked = match text.as_str() {
        "Alt+Tab" | "Alt+Shift+Tab" | "Alt+F4" | "Cmd+Alt+Delete" => true,
        "Cmd+Escape" | "Cmd+Shift+Escape" => cfg!(target_os = "windows"),
        _ => !cfg!(target_os = "windows") && text.strip_prefix("Cmd+Alt+F").is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n))),
    };
    blocked.then_some(System { reason: "The system uses it.", blocked: true })
}

/// Whether two commands can both get a key press, by where each one's shortcut works (`CommandSpec::when`). One that
/// works in a panel or dialog of its own shares no press with one that works everywhere: the panel that has the
/// keyboard keeps its keys.
pub fn meet(a: Option<&str>, b: Option<&str>) -> bool {
    let place = |when: &str| match when {
        "fontView" => Some((false, None)),
        "editView" => Some((true, None)),
        "textMode" => Some((true, Some("textMode".to_string()))),
        other => other.starts_with("tool:").then(|| (true, Some(other.to_string()))),
    };
    match (a, b) {
        (None, None) => true,
        (Some(one), None) | (None, Some(one)) => place(one).is_some(),
        (Some(a), Some(b)) => match (place(a), place(b)) {
            (Some((edit_a, in_a)), Some((edit_b, in_b))) => edit_a == edit_b && (in_a.is_none() || in_b.is_none() || in_a == in_b),
            _ => a == b,
        },
    }
}

/// Where a key press lands: what [`works_in`] compares a command's `when` with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    FontView,
    EditView,
    /// The edit view in text mode.
    TextMode,
}

impl Place {
    /// `fontView`, `editView` or `textMode`.
    pub fn parse(text: &str) -> Option<Place> {
        match text {
            "fontView" => Some(Place::FontView),
            "editView" => Some(Place::EditView),
            "textMode" => Some(Place::TextMode),
            _ => None,
        }
    }
}

/// Whether the shortcut of a command whose `when` (`CommandSpec::when`) is `when` works in `place` with the tool `tool`
/// current. `fontView` works only in Font View, `editView` in the edit view with or without text mode, `textMode` only
/// in text mode, and `tool:<id>` in the edit view with that tool. A command with no `when` works everywhere; one that
/// names a panel or a dialog works in none of these places, because its keys are pressed in that panel or dialog. The
/// window keeps its own rule (`shortcut_works` in the UI's catalog), which leaves panels to the widgets, until it is
/// replaced.
pub fn works_in(when: Option<&str>, place: Place, tool: &str) -> bool {
    let edit = place != Place::FontView;
    match when {
        Some("fontView") => !edit,
        Some("editView") => edit,
        Some("textMode") => place == Place::TextMode,
        Some(when) => when.strip_prefix("tool:").is_some_and(|own| edit && own == tool),
        None => true,
    }
}

/// The engine command a key combination runs ([`resolve`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub command: &'static str,
    /// The command's label, or for a shortcut with `params` the macro's or module's name as stored.
    pub label: String,
    /// What to run the command with.
    pub params: Option<Value>,
    /// Its shortcut, in Mac notation.
    pub shortcut: String,
    /// The shortcut is the user's own, not the built-in one.
    pub custom: bool,
}

/// The engine command whose shortcut, the user's own (`custom`) or else the built-in one, is `chord` as pressed on this
/// platform and works in `place` with `tool` current. When several do, a shortcut of the user's own comes first, then
/// the command whose `when` names the place most narrowly (a tool, text mode, a view, nowhere), then the first in the
/// registry.
pub fn resolve(chord: &Chord, custom: &Custom, place: Place, tool: &str) -> Option<Resolved> {
    let pressed = chord.pressed();
    let narrowness = |when: Option<&str>| match when {
        Some(w) if w.starts_with("tool:") => 3,
        Some("textMode") => 2,
        Some("editView" | "fontView") => 1,
        _ => 0,
    };
    let mut best: Option<(bool, u8, Resolved)> = None;
    for spec in crate::cmd::command_specs() {
        if !works_in(spec.when, place, tool) {
            continue;
        }
        let Some(text) = custom.shortcut(spec.id, spec.shortcut) else { continue };
        if Chord::parse(&text).ok().map(|c| c.pressed()) != Some(pressed) {
            continue;
        }
        let own = custom.get(spec.id).is_some();
        let rank = narrowness(spec.when);
        if best.as_ref().is_some_and(|(b_own, b_rank, _)| (*b_own, *b_rank) >= (own, rank)) {
            continue;
        }
        best = Some((own, rank, Resolved { command: spec.id, label: spec.label.to_string(), params: None, shortcut: text, custom: own }));
    }
    // A macro's or a filter's shortcut is the user's own and works everywhere.
    for (command, arg, chord) in custom.entries() {
        let (Some(arg), Some(chord)) = (arg, chord) else { continue };
        if chord.pressed() != pressed || best.as_ref().is_some_and(|(own, _, _)| *own) {
            continue;
        }
        let Some(spec) = crate::cmd::command_specs().iter().find(|spec| spec.id == command) else { continue };
        let found =
            Resolved { command: spec.id, label: arg_name(arg).to_string(), params: arg_params(spec.id, arg), shortcut: chord.text(), custom: true };
        best = Some((true, 0, found));
    }
    best.map(|(_, _, found)| found)
}
