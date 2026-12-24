//! Messages as the window shows them: a failed command's message starts with the command's id, which the status line
//! turns into the command's name and a dialog leaves out, since its title says it.

use std::borrow::Cow;

/// The name of the command `id`.
fn label_of(id: &str) -> Option<&'static str> {
    let label = glyphcraft_engine::find_command(id).map(|spec| spec.label).or_else(|| crate::shell::commands::find(id).map(|(_, c)| c.label));
    label.map(|label| label.trim_end_matches('…'))
}

/// The label of the command whose id `text` starts with, and the rest of `text`. No label when it starts with none, and
/// for a command whose menu row has the name of what it runs (`(script name)`): the rest then says which.
fn split(text: &str) -> (Option<&'static str>, &str) {
    let mut label = None;
    let mut rest = text;
    while let Some((id, after)) = rest.split_once(": ") {
        let Some(known) = label_of(id) else { break };
        label = Some(known).filter(|label| !label.starts_with('('));
        rest = after;
    }
    (label, rest)
}

/// What stands for a command the app does not have.
const NOT_HERE: &str = "This cannot be done here";

/// `text` with every command id in backticks as the command's name: `\`path.makeArc\`` reads “Make Arc”.
fn named(text: &str) -> Cow<'_, str> {
    if !text.contains('`') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    let mut parts = text.split('`').enumerate().peekable();
    while let Some((at, part)) = parts.next() {
        // Every second part stands between two backticks, but for one the text never closes.
        let quoted = at % 2 == 1 && parts.peek().is_some();
        match label_of(part).filter(|_| quoted) {
            Some(label) => {
                changed = true;
                out.push_str(&format!("“{label}”"));
            }
            None if at % 2 == 1 => {
                out.push('`');
                out.push_str(part);
                if quoted {
                    out.push('`');
                }
            }
            None => out.push_str(part),
        }
    }
    if changed { Cow::Owned(out) } else { Cow::Borrowed(text) }
}

/// Whether `text` says that there is no such command: `toolOpacity.one: unknown command`.
fn names_no_command(text: &str) -> bool {
    let what = text.split_once(": ").filter(|(id, _)| !id.contains(' ')).map_or(text, |(_, rest)| rest);
    what.starts_with("unknown command")
}

/// `text` for the status line: `path.makeArc: …` reads `Make Arc: …`. No id of a command is left in it.
pub fn status(text: &str) -> Cow<'_, str> {
    let (label, rest) = split(text);
    if names_no_command(rest) {
        return Cow::Borrowed(NOT_HERE);
    }
    match label {
        Some(label) => Cow::Owned(format!("{label}: {}", named(rest))),
        None => named(rest),
    }
}

/// `text` for a dialog of the command that failed: without the command.
pub fn message(text: &str) -> Cow<'_, str> {
    let (_, rest) = split(text);
    if names_no_command(rest) { Cow::Borrowed(NOT_HERE) } else { named(rest) }
}

#[cfg(test)]
mod tests {
    use super::{message, status};

    #[test]
    fn a_failed_command_is_named_by_its_label() {
        assert_eq!(status("path.insertNodeAt: path.insertNodeAt: no"), "Insert Node at Coordinate: no");
        assert_eq!(message("path.insertNodeAt: the segment does not reach x = 5"), "the segment does not reach x = 5");
        assert_eq!(status("Saved: a.glyphs"), "Saved: a.glyphs");
        let nothing = "Mirror: nothing is chosen: choose letters first";
        assert_eq!(status(&format!("script.run: script.run: {nothing}")), nothing, "a macro has its own name");
    }

    /// No message shows the id of a command, neither one the app has nor one it lacks; other names stay as they are.
    #[test]
    fn no_message_shows_the_id_of_a_command() {
        for lacking in ["toolOpacity.second_seven: unknown command", "unknown command `blendMode.previous`"] {
            assert_eq!((status(lacking), message(lacking)), ("This cannot be done here".into(), "This cannot be done here".into()));
        }
        assert_eq!(status("`path.insertNodeAt` is not available: nothing is open"), "“Insert Node at Coordinate” is not available: nothing is open");
        assert_eq!(status("glyph `a.alt` is locked, and `b"), "glyph `a.alt` is locked, and `b");
    }
}
