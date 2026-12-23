//! Messages as the window shows them: a failed command's message starts with the command's id, which the status line
//! turns into the command's name and a dialog leaves out, since its title says it.

use std::borrow::Cow;

/// The label of the command whose id `text` starts with, and the rest of `text`; `None` when it starts with none.
fn split(text: &str) -> Option<(&'static str, &str)> {
    let mut label = None;
    let mut rest = text;
    while let Some((id, after)) = rest.split_once(": ") {
        let known = glyphcraft_engine::find_command(id).map(|spec| spec.label).or_else(|| crate::shell::commands::find(id).map(|(_, c)| c.label));
        let Some(known) = known else { break };
        label = Some(known.trim_end_matches('…'));
        rest = after;
    }
    label.map(|label| (label, rest))
}

/// `text` for the status line: `path.makeArc: …` reads `Make Arc: …`.
pub fn status(text: &str) -> Cow<'_, str> {
    match split(text) {
        Some((label, rest)) => Cow::Owned(format!("{label}: {rest}")),
        None => Cow::Borrowed(text),
    }
}

/// `text` for a dialog of the command that failed: without the command.
pub fn message(text: &str) -> &str {
    split(text).map_or(text, |(_, rest)| rest)
}

#[cfg(test)]
mod tests {
    use super::{message, status};

    #[test]
    fn a_failed_command_is_named_by_its_label() {
        assert_eq!(status("path.insertNodeAt: path.insertNodeAt: no"), "Insert Node at Coordinate: no");
        assert_eq!(message("path.insertNodeAt: the segment does not reach x = 5"), "the segment does not reach x = 5");
        assert_eq!(status("Saved: a.glyphs"), "Saved: a.glyphs");
    }
}
