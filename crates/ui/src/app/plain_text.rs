//! Messages as the window shows them: a failed command's message starts with the command's id, which the status line
//! turns into the command's name and a dialog leaves out, since its title says it.

use std::borrow::Cow;

use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_model::Font;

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

/// The first place in `text` that names a parameter to give: what stands before it, and what follows it.
fn parameter(text: &str) -> Option<(&str, &str)> {
    text.match_indices("pass ").find_map(|(at, word)| {
        let (before, rest) = text.split_at_checked(at)?;
        let before = [", or ", "; ", ": ", ", "].iter().find_map(|link| before.strip_suffix(*link))?;
        let given = rest.strip_prefix(word)?;
        let value = given.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
        let after = value.strip_prefix(": true").filter(|_| value.len() < given.len())?;
        Some((before, after.split_once("; ").map_or("", |(_, next)| next)))
    })
}

/// `text` without the parameters a request can give, which a person cannot: `save it first, or pass discard: true`
/// reads `save it first`.
fn without_parameters(text: &str) -> Cow<'_, str> {
    if parameter(text).is_none() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, next)) = parameter(rest) {
        out.push_str(before);
        if !next.is_empty() {
            out.push_str("; ");
        }
        rest = next;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// What a failed `command.batch` begins its message with.
const BATCH: &str = "command.batch: ";

/// The first step of a batch that `text` names: what stands before it, the command of the step, and what went wrong.
fn failed_step(text: &str) -> Option<(&str, &str, &str)> {
    text.match_indices(BATCH).find_map(|(at, _)| {
        let (before, rest) = text.split_at_checked(at)?;
        let rest = rest.strip_prefix(BATCH)?.strip_prefix("step ")?;
        let (id, why) = rest.trim_start_matches(|c: char| c.is_ascii_digit()).strip_prefix(" (`")?.split_once("`) failed: ")?;
        Some((before, id, why))
    })
}

/// `text` without the steps of a batch, which the person who pressed its button did not count: what went wrong follows the
/// name of the batch, or of the command that failed where the batch has none.
fn without_steps(text: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(text);
    while let Some((before, id, why)) = failed_step(&text) {
        let before = before.trim_end_matches(BATCH);
        let own = format!("{id}: ");
        let why = why.trim_start_matches(own.as_str());
        // A batch in the batch tells of its own step next.
        let named = if before.is_empty() || own == BATCH { own.as_str() } else { "" };
        text = Cow::Owned(format!("{before}{named}{why}"));
    }
    text
}

/// `text` with the drawings of `font` by name: a layer or a master stands in the messages of commands by its id, as in
/// layer `m01`.
pub fn with_names<'t>(text: &'t str, font: &Font) -> Cow<'t, str> {
    let name = |id: &str| {
        let master = font.masters.iter().find(|m| m.id == id).map(|m| font.master_name(m).to_string());
        master.or_else(|| font.glyphs.iter().flat_map(|g| &g.layers).find(|l| l.id == id).map(|l| layer_title(font, l)))
    };
    let mut out = String::new();
    let mut rest = text;
    let mut changed = false;
    while let Some((before, quoted)) = rest.split_once('`') {
        let Some((id, after)) = quoted.split_once('`') else { break };
        out.push_str(before);
        match name(id).filter(|name| !name.is_empty() && ["layer ", "master "].iter().any(|word| before.ends_with(word))) {
            Some(name) => {
                changed = true;
                out.push_str(&format!("“{name}”"));
            }
            None => out.push_str(&format!("`{id}`")),
        }
        rest = after;
    }
    out.push_str(rest);
    if changed { Cow::Owned(out) } else { Cow::Borrowed(text) }
}

/// `text` as [`status`] and [`message`] go on with it: without what only a request can use.
fn for_a_person(text: &str) -> Cow<'_, str> {
    match without_steps(text) {
        Cow::Borrowed(text) => without_parameters(text),
        Cow::Owned(text) => Cow::Owned(without_parameters(&text).into_owned()),
    }
}

/// Whether `text` says that there is no such command: `toolOpacity.one: unknown command`.
fn names_no_command(text: &str) -> bool {
    let what = text.split_once(": ").filter(|(id, _)| !id.contains(' ')).map_or(text, |(_, rest)| rest);
    what.starts_with("unknown command")
}

/// `text` for the status line: `path.makeArc: …` reads `Make Arc: …`. No id of a command is left in it, no step of a batch
/// and no parameter to give.
pub fn status(text: &str) -> Cow<'_, str> {
    match for_a_person(text) {
        Cow::Borrowed(text) => status_of(text),
        Cow::Owned(text) => Cow::Owned(status_of(&text).into_owned()),
    }
}

fn status_of(text: &str) -> Cow<'_, str> {
    let (label, rest) = split(text);
    if names_no_command(rest) {
        return Cow::Borrowed(NOT_HERE);
    }
    match label {
        // Says itself what was not done.
        Some(_) if rest.starts_with("Nothing pasted.") => named(rest),
        Some(label) => Cow::Owned(format!("{label}: {}", named(rest))),
        None => named(rest),
    }
}

/// `text` for a dialog of the command that failed: without the command.
pub fn message(text: &str) -> Cow<'_, str> {
    match for_a_person(text) {
        Cow::Borrowed(text) => message_of(text),
        Cow::Owned(text) => Cow::Owned(message_of(&text).into_owned()),
    }
}

fn message_of(text: &str) -> Cow<'_, str> {
    let (_, rest) = split(text);
    if names_no_command(rest) { Cow::Borrowed(NOT_HERE) } else { named(rest) }
}

#[cfg(test)]
mod tests {
    use super::{message, status, with_names};

    #[test]
    fn a_failed_command_is_named_by_its_label() {
        assert_eq!(status("path.insertNodeAt: path.insertNodeAt: no"), "Insert Node at Coordinate: no");
        assert_eq!(message("path.insertNodeAt: the segment does not reach x = 5"), "the segment does not reach x = 5");
        assert_eq!(status("Saved: a.glyphs"), "Saved: a.glyphs");
        let unpasted = "Nothing pasted. The copied glyph has no drawing in Regular.";
        assert_eq!(status(&format!("edit.paste: {unpasted}")), unpasted);
        let nothing = "Mirror: nothing is chosen: choose glyphs first";
        assert_eq!(status(&format!("script.run: script.run: {nothing}")), nothing, "a macro has its own name");
    }

    /// The engine's refusals name the parameter that forces them. A person has no use for it.
    #[test]
    fn no_message_names_a_parameter_to_pass() {
        let cases = [
            (
                "file.save: a.ufo changed on disk since it was opened; save elsewhere, or pass force: true to overwrite",
                "a.ufo changed on disk since it was opened; save elsewhere",
            ),
            ("a.ufo was not read here: save elsewhere, or pass force: true to file.save", "a.ufo was not read here: save elsewhere"),
            ("b.ufo is already there: choose another folder, or pass force: true to replace it", "b.ufo is already there: choose another folder"),
            ("module \"a\" is installed already: pass replace: true to replace it with a, b.toml", "module \"a\" is installed already"),
            ("drops 3 keys; pass dropNewer: true to save without them; nothing was written", "drops 3 keys; nothing was written"),
            ("`a` has unsaved changes: save it first, or pass discard: true", "`a` has unsaved changes: save it first"),
            ("The paths pass over: true", "The paths pass over: true"),
            ("draw the line, or pass : true", "draw the line, or pass : true"),
        ];
        for (text, plain) in cases {
            assert_eq!(message(text), plain);
            assert!(!status(text).contains("force"), "{text}");
        }
        assert_eq!(status(cases[0].0), "Save: a.ufo changed on disk since it was opened; save elsewhere");
    }

    /// A button that takes several steps is one thing to the person who pressed it.
    #[test]
    fn no_message_counts_the_steps_of_a_button() {
        let why = "layers.reInterpolate: layer `m02` of glyph `n`: no";
        let batch = format!("command.batch: step 0 (`layers.reInterpolate`) failed: {why}");
        for (text, plain) in [
            (format!("Begin again: {batch}"), "Begin again: layer `m02` of glyph `n`: no"),
            (format!("command.batch: {batch}"), "Re-Interpolate: layer `m02` of glyph `n`: no"),
            (format!("Begin again: command.batch: step 12 (`command.batch`) failed: {batch}"), "Begin again: layer `m02` of glyph `n`: no"),
            ("Begin again: command.batch: step 1 (`path.makeArc`) failed: cancelled".into(), "Begin again: cancelled"),
        ] {
            assert_eq!(status(&text), plain);
        }
        assert_eq!(message(&batch), "layer `m02` of glyph `n`: no");
        // A macro has the steps its author wrote.
        assert!(status("script.run: step 2 (`path.makeArc`) failed: no").contains("step 2"));
    }

    #[test]
    fn drawings_are_called_by_their_names() {
        let s = crate::places::testing::font();
        let font = s.font().unwrap();
        assert_eq!(with_names("layer `m02` of glyph `n`: no", font), "layer “Bold” of glyph `n`: no");
        for same in ["glyph `m02` is locked", "layer `m99` is not there", "layer `m02", "nothing"] {
            assert_eq!(with_names(same, font), same);
        }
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
