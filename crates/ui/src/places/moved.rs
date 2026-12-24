//! Drawing, spacing and kerning had a place each before Edit did all three. What is kept or asked for under the name of
//! one of them opens Edit with the tool that does its work: a command, a key, an arrangement, the last place of a file.
//! So does the name of a place whose work a panel of Edit does; the command shows the panel.

use egui::Key;

use super::edit::panels;
use crate::shell::dock::PanelId;

/// The id of each of these places, the button of Edit's tool, and the plain key that goes there from every other place.
pub const MOVED: [(&str, &str, Key); 3] = [("draw", "select", Key::D), ("space", "space", Key::S), ("kern", "kern", Key::K)];

/// The places whose work a panel of Edit does, each with that panel.
pub const PANELS: [(&str, PanelId); 2] = [("change", panels::batch::DEF.panel()), ("compare", panels::compare::DEF.panel())];

/// The panel that does the work of the place `id`; `None` for every other place.
pub fn panel(id: &str) -> Option<PanelId> {
    PANELS.iter().find(|(moved, _)| *moved == id).map(|(_, panel)| *panel)
}

/// The button of the tool that does the work of the place `id`; `None` for a place there is.
pub fn tool(id: &str) -> Option<&'static str> {
    MOVED.iter().find(|(moved, ..)| *moved == id).map(|(_, tool, _)| *tool)
}

/// The button the plain `key` stands for outside Edit.
pub fn tool_of_key(key: Key) -> Option<&'static str> {
    MOVED.iter().find(|(.., of)| *of == key).map(|(_, tool, _)| *tool)
}

/// The place that is meant by `id`.
pub fn place(id: &str) -> &str {
    if tool(id).is_some() || panel(id).is_some() { super::edit::DEF.id } else { id }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::places::frame::Places;
    use crate::places::frame::arrange::{Arrangement, Setups, Visits};
    use crate::places::testing::{go, key, started};

    fn opened(kept: &Value) -> Places {
        let setups = Setups::read(kept);
        let window = setups.last.as_ref().map(Arrangement::read).unwrap_or_default();
        Places::of(window, setups)
    }

    fn state(made: &std::collections::BTreeMap<&'static str, Box<dyn super::super::Place>>) -> Value {
        made["edit"].save()
    }

    /// A window that was left in one of these places, on either side or in a workspace, opens in Edit with its tool, and
    /// all else in the file is there: the other side, the panes, what Edit shows, the languages.
    #[test]
    fn kept_windows_open_in_edit_with_the_tool() {
        for (old, tool, _) in MOVED {
            for with_edit in [false, true] {
                let mut states = json!({ old: { "size": 200.0 }, "proof": { "page": "text" } });
                if with_edit {
                    states["edit"] = json!({ "tool": "text", "faces": ["oval"], "styles": { "page": "axes" } });
                }
                let pane = json!({ "open": false, "width": 260.0 });
                let slot = json!({ "place": old, "left": pane, "states": states });
                let other = json!({ "place": "weights" });
                let kept = json!({
                    "last": { "first": slot, "second": other, "share": 0.3, "beside": "below", "folded": [format!("{old}/left"), "marks/left"] },
                    "named": [
                        { "name": "First", "window": { "first": slot, "share": 0.3 } },
                        { "name": "Second", "window": { "first": other, "second": slot } },
                    ],
                    "languages": { "fonts": [], "used": ["latin/de"] },
                    "places": [{ "file": "/a", "place": old }, { "file": "/b", "place": "marks" }],
                });
                let mut places = opened(&kept);
                assert_eq!((places.first.place, places.second.as_ref().unwrap().place), ("edit", "weights"), "{old}");
                assert_eq!((places.window.share, places.window.first.left.open, places.window.first.left.width), (0.3, false, 260.0), "{old}");
                assert!(!places.window.is_folded(old, "left") && places.window.is_folded("marks", "left"), "{old}");
                let edit = state(&places.first.made);
                assert_eq!(edit["tool"], tool, "{old}");
                if with_edit {
                    assert_eq!((&edit["faces"], &edit["styles"]["page"]), (&json!(["oval"]), &json!("axes")), "{old}");
                }
                assert!(places.first.made.contains_key("proof"), "{old}");
                let written = places.stored_value();
                assert_eq!(written["languages"]["used"], json!(["latin/de"]), "{old}");
                assert_eq!(written["places"], json!([{ "file": "/a", "place": "edit" }, { "file": "/b", "place": "marks" }]), "{old}");
                assert!(!written.to_string().contains(&format!("\"place\":\"{old}\"")), "{old}: {written}");

                places.arrange(places.setups.find("First").unwrap());
                assert_eq!((places.first.place, &state(&places.first.made)["tool"]), ("edit", &json!(tool)), "{old}");
                places.arrange(places.setups.find("Second").unwrap());
                let second = places.second.as_ref().unwrap();
                assert_eq!((places.first.place, second.place, &state(&second.made)["tool"]), ("weights", "edit", &json!(tool)), "{old}");
            }
        }
    }

    /// Who had taken Edit out of the bar beside one of these gets it back; the other places stay as they were chosen.
    #[test]
    fn the_bar_has_edit_when_it_had_one_of_these_places() {
        for (shown, edit) in [
            (json!({ "edit": false, "compare": true }), false),
            (json!({ "edit": false, "compare": true, "draw": true }), true),
            (json!({ "edit": false, "compare": true, "draw": false, "space": false, "kern": false }), true),
        ] {
            let window = Arrangement::read(&json!({ "first": { "place": "proof" }, "shown": shown }));
            assert_eq!(window.shown.get("edit").copied().unwrap_or(true), edit, "{shown}");
            assert_eq!(window.shown.get("compare"), Some(&true), "{shown}");
            assert!(MOVED.iter().all(|(old, ..)| !window.shown.contains_key(*old)), "{shown}");
        }
    }

    /// What one typed there is among one's own texts, once; the text Kern began with is not.
    #[test]
    fn typed_texts_become_own_texts() {
        let text = |place: &str, key: &str, words: &str| json!({ "last": { "first": { "place": place, "states": { place: { key: words } } } } });
        let cases = [
            (text("space", "own", "noh"), json!(["noh"])),
            (text("kern", "own", "Tomato"), json!(["Tomato"])),
            (text("kern", "own", "Tomorrow AVAILABLE Type"), Value::Null),
            (text("draw", "word", "zebra"), json!(["zebra"])),
            (text("draw", "word", " "), Value::Null),
            (text("draw", "word", "\u{5d0}\u{5d1}"), json!(["\u{5d0}\u{5d1}"])),
            (json!({ "work": { "edit.own": ["noh"], "space.own": "noh", "kern.own": "Tomato" } }), json!(["noh", "Tomato"])),
        ];
        for (kept, own) in cases {
            let written = Setups::read(&kept).write();
            assert_eq!(written["work"].get("edit.own").cloned().unwrap_or_default(), own, "{kept}");
            assert_eq!(Setups::read(&written).write(), written, "it moves once: {kept}");
        }
    }

    /// The word lists and the stems one had chosen there, unless Edit has a choice of its own.
    #[test]
    fn choices_go_over_where_edit_has_none() {
        let read = |states: Value| Arrangement::read(&json!({ "first": { "place": "glyphs", "states": states } })).first.states["edit"].clone();
        for (old, key, at) in
            [("draw", "stems", "/tools/outline/stems"), ("space", "words", "/tools/space/words"), ("kern", "words", "/tools/kern/words")]
        {
            let alone = read(json!({ old: { key: "chosen" } }));
            assert_eq!(alone.pointer(at), Some(&json!("chosen")), "{old}");
            assert_eq!(alone.get("tool"), None, "{old}: it did not show");
            let mut own = json!({ "tool": "text" });
            crate::places::frame::work::put(&mut own, at, json!("own"));
            assert_eq!(read(json!({ old: { key: "chosen" }, "edit": own })), own, "{old}");
        }
    }

    #[test]
    fn a_visit_leads_to_edit() {
        for (old, ..) in MOVED {
            assert_eq!(Visits::read(&json!([{ "file": "/a", "place": old }])).of("/a"), Some("edit"), "{old}");
        }
    }

    /// The names of the places that became panels open Edit with the panel: a command, and the last place of a file.
    #[test]
    fn places_that_became_panels_open_edit_with_the_panel() {
        for (old, panel) in PANELS {
            assert_eq!(Visits::read(&json!([{ "file": "/a", "place": old }])).of("/a"), Some("edit"), "{old}");
            let mut t = started();
            go(&mut t, json!({ "place": "proof", "glyph": "o" }));
            go(&mut t, json!({ "place": old }));
            t.frames(3);
            let places = t.app.places.as_ref().unwrap();
            assert_eq!((places.first.place, &*places.first.focus.glyph), ("edit", "o"), "{old}");
            assert!(places.dock.is_open(panel), "{old}");
        }
    }

    /// Commands and keys under the old names open Edit with the tool at the letter one holds.
    #[test]
    fn commands_and_keys_open_edit_with_the_tool() {
        for (old, tool, plain) in MOVED {
            for by_key in [false, true] {
                let mut t = started();
                go(&mut t, json!({ "place": "proof", "glyph": "o", "weight": 2 }));
                if by_key {
                    key(&mut t, plain.name(), json!({}));
                } else {
                    go(&mut t, json!({ "place": old }));
                }
                t.frames(3);
                let places = t.app.places.as_ref().unwrap();
                let first = &places.first;
                assert_eq!((first.place, first.made["edit"].held_tool(), &*first.focus.glyph, first.focus.weight), ("edit", tool, "o", 2), "{old}");
            }
        }
        // A tool that is named goes first.
        let mut t = started();
        go(&mut t, json!({ "place": "draw", "glyph": "n", "tool": "text" }));
        assert_eq!(t.app.places.as_ref().unwrap().first.made["edit"].held_tool(), "text");
    }
}
