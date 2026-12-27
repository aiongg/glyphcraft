//! `shortcuts` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine_base::shortcuts::*;
use serde_json::json;

#[test]
fn chords_read_and_write_mac_notation() {
    for (text, written) in
        [("shift+cmd+k", "Cmd+Shift+K"), ("Cmd+Comma", "Cmd+,"), ("Cmd++", "Cmd++"), ("Option+Return", "Alt+Enter"), ("Ctrl+Left", "Ctrl+Left")]
    {
        assert_eq!(Chord::custom(text).unwrap().text(), written);
        assert_eq!(Chord::custom(written).unwrap().text(), written);
    }
    for bad in ["", "K", "Cmd+", "Cmd+Cmd+K", "Hyper+K", "Cmd+Nope", "+"] {
        assert!(Chord::custom(bad).is_err(), "{bad}");
    }
    assert!(Chord::custom(&"Cmd+".repeat(100)).is_err());
    assert_eq!(Chord::parse("+").unwrap().key, "+");
}

/// Modifiers in the platform's order, Cmd and Ctrl as one key off macOS, and the keys that have symbols.
#[test]
fn chords_display_as_the_platform_shows_them() {
    for (text, mac, other) in [
        ("Cmd+Alt+K", "⌥⌘K", "Ctrl+Alt+K"),
        ("Cmd+Ctrl+Alt+Shift+N", "⌃⌥⇧⌘N", "Ctrl+Alt+Shift+N"),
        ("Ctrl+Shift+Tab", "⌃⇧⇥", "Ctrl+Shift+Tab"),
        ("Cmd+Plus", "⌘+", "Ctrl++"),
        ("Cmd+Comma", "⌘,", "Ctrl+,"),
        ("Cmd+Down", "⌘↓", "Ctrl+Down"),
        ("Alt+Return", "⌥↩", "Alt+Enter"),
        ("Shift+PageUp", "⇧Page Up", "Shift+Page Up"),
        ("Escape", "⎋", "Escape"),
        ("V", "V", "V"),
    ] {
        assert_eq!(display(text, Platform::Mac), mac);
        assert_eq!(display(text, Platform::Windows), other);
        assert_eq!(display(text, Platform::Linux), other);
    }
    assert_eq!(display("Hyper+Q", Platform::Mac), "Hyper+Q", "what cannot be read is shown as it is");
    assert_eq!(Platform::parse("Mac"), None);
}

/// No two built-in shortcuts are one key press on a platform where both commands could get it. A tool's own key
/// comes before the edit view's ([`resolve`]), so those pairs are meant.
#[test]
fn no_built_in_shortcut_is_another_commands_on_any_platform() {
    use glyphcraft_engine_base::window_commands::{WINDOW_COMMANDS, numbered_keys};

    let specs = glyphcraft_engine::cmd::command_specs();
    for (id, own) in OFF_MAC {
        let spec = specs.iter().find(|c| c.id == *id).unwrap_or_else(|| panic!("no command {id}"));
        assert_eq!(Chord::custom(own).unwrap().text(), *own, "{id}");
        let table = Chord::parse(spec.shortcut.unwrap()).unwrap();
        assert_ne!(Chord::parse(own).unwrap().pressed_on(Platform::Linux), table.pressed_on(Platform::Linux), "{id}: no row needed");
    }
    for platform in [Platform::Mac, Platform::Windows, Platform::Linux] {
        let engine = specs.iter().filter_map(|c| Some((c.id.to_string(), c.when, built_in(c.id, c.shortcut?, platform).to_string())));
        let window = WINDOW_COMMANDS.iter().filter_map(|c| Some((c.id.to_string(), c.when, built_in(c.id, c.shortcut?, platform).to_string())));
        let numbered = numbered_keys().into_iter().map(|n| (n.label, None, n.shortcut));
        let keys: Vec<(String, Option<&str>, Chord)> = engine
            .chain(window)
            .chain(numbered)
            .map(|(id, when, text)| {
                let chord = Chord::parse(&text).unwrap_or_else(|e| panic!("{id}: {e}"));
                (id, when, chord.pressed_on(platform))
            })
            .collect();
        assert!(keys.len() > 100, "{}", keys.len());
        let tool = |when: Option<&str>| when.is_some_and(|w| w.starts_with("tool:"));
        let mut clashes = Vec::new();
        for (at, (a, a_when, a_chord)) in keys.iter().enumerate() {
            for (b, b_when, b_chord) in keys.iter().skip(at + 1) {
                if a_chord == b_chord && meet(*a_when, *b_when) && tool(*a_when) == tool(*b_when) {
                    clashes.push(format!("{}: {a} and {b}", a_chord.display(platform)));
                }
            }
        }
        assert!(clashes.is_empty(), "{platform:?}: {clashes:#?}");
    }
}

#[test]
fn a_command_has_the_built_in_shortcut_of_its_platform() {
    let of = |platform| built_in("kerning.increaseRight", "Cmd+Alt+Right", platform);
    assert_eq!([of(Platform::Mac), of(Platform::Windows), of(Platform::Linux)], ["Cmd+Alt+Right", "Cmd+Alt+End", "Cmd+Alt+End"]);
    assert_eq!(built_in("edit.undo", "Cmd+Z", Platform::Linux), "Cmd+Z");
    let own = Custom::read(&json!([{"command": "kerning.increaseRight", "shortcut": "Cmd+Alt+Right"}]));
    assert_eq!(own.shortcut("kerning.increaseRight", Some("Cmd+Alt+Right")).as_deref(), Some("Cmd+Alt+Right"), "the user's own stays as set");
}

#[test]
fn unreadable_entries_are_left_out_and_named() {
    let custom = Custom::read(&json!([
        {"command": "edit.undo", "shortcut": "Cmd+Alt+U"},
        {"command": "edit.redo", "shortcut": "Hyper+Q"},
        {"command": "edit.cut", "shortcut": ""},
        {"shortcut": "Cmd+K"},
        7,
    ]));
    assert_eq!((custom.len(), custom.problems().len()), (2, 3), "{:?}", custom.problems());
    assert_eq!(custom.shortcut("edit.undo", Some("Cmd+Z")).as_deref(), Some("Cmd+Alt+U"));
    assert_eq!(custom.shortcut("edit.cut", Some("Cmd+X")), None);
    assert_eq!(custom.shortcut("edit.redo", Some("Cmd+Shift+Z")).as_deref(), Some("Cmd+Shift+Z"), "an unreadable one keeps the built-in");
    assert_eq!(Custom::read(&custom.to_value()).iter().count(), 2);
}

#[test]
fn places_that_share_no_press_do_not_meet() {
    assert!(meet(None, None) && meet(None, Some("editView")) && meet(Some("editView"), Some("textMode")));
    assert!(!meet(Some("fontView"), Some("editView")) && !meet(Some("tool:a"), Some("tool:b")));
    assert!(!meet(None, Some("panel:fontInfo")) && meet(Some("panel:fontInfo"), Some("panel:fontInfo")));
}
