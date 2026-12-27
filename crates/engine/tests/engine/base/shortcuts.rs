//! `shortcuts`, with the commands installed.

use glyphcraft_engine::shortcuts::*;
use serde_json::json;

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
