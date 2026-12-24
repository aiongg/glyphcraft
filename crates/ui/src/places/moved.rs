//! Drawing, spacing and kerning had a place each before Edit did all three. What is kept or asked for under the name of
//! one of them opens Edit with the tool that does its work: a command, a key, an arrangement, the last place of a file.

use egui::Key;

/// The id of each of these places, the button of Edit's tool, and the plain key that goes there from every other place.
pub const MOVED: [(&str, &str, Key); 3] = [("draw", "select", Key::D), ("space", "space", Key::S), ("kern", "kern", Key::K)];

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
    if tool(id).is_some() { super::edit::DEF.id } else { id }
}
