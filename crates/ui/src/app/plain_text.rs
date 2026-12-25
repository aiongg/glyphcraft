//! Messages as the window shows them: a failed command's message starts with the command's id, which the status line
//! turns into the command's name and a dialog leaves out, since its title says it.
//!
//! [`said`] and [`refusal`] give them in the language of the window, at the place that draws them; [`status`] and
//! [`message`] in English, as the control channel has them. All of them take a message apart in the same order.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_model::Font;

use super::names;
use super::tongue::Tongue;
use crate::shell::every_master;

/// The name of the command `id`.
pub(super) fn label_of(id: &str) -> Option<&'static str> {
    let label = glyphcraft_engine::find_command(id).map(|spec| spec.label).or_else(|| crate::shell::commands::find(id).map(|(_, c)| c.label));
    label.map(|label| label.trim_end_matches('…'))
}

/// Every name the app writes in front of a colon: the labels of all commands, the titles of the dialogs, those they take from
/// the button that opens them, and the labels of their actions; as the engine writes them and as the window does, without a final "…".
static OURS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let engine = glyphcraft_engine::command_specs().iter().map(|c| (c.id, c.label));
    let window = crate::shell::commands::MODULES.iter().flat_map(|module| module.commands).map(|c| (c.id, c.label));
    let labels = engine.chain(window).flat_map(|(id, label)| [label.to_owned(), names::label(id, label).into_owned()]);
    let titles = crate::dialogs::titles().into_iter().flat_map(|title| [title.to_owned(), names::step(title).into_owned()]);
    let buttons = crate::places::glyphs::dialog_titles();
    labels.chain(titles).chain(buttons).map(|name| name.trim_end_matches('…').to_owned()).collect()
});

/// Whether `text` is the label of a command, or the title or an action of a dialog. A word of the app that is neither, such as Bold, may
/// be the name of something in a font.
pub fn is_ours(text: &str) -> bool {
    OURS.contains(text.trim_end_matches('…'))
}

/// The id and the label of the command whose id `text` starts with, and the rest of `text`. No command when it starts with
/// none, and for one whose menu row has the name of what it runs (`(script name)`): the rest then says which.
fn split(text: &str) -> (Option<(&str, &'static str)>, &str) {
    let mut command = None;
    let mut rest = text;
    while let Some((id, after)) = rest.split_once(": ") {
        let Some(known) = label_of(id) else { break };
        command = Some((id, known)).filter(|(_, label)| !label.starts_with('('));
        rest = after;
    }
    (command, rest)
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
    replace_ids(text, font, |name| format!("“{name}”"))
}

fn replace_ids<'t>(text: &'t str, font: &Font, shown: impl Fn(&str) -> String) -> Cow<'t, str> {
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
                out.push_str(&shown(&name));
            }
            None => out.push_str(&format!("`{id}`")),
        }
        rest = after;
    }
    out.push_str(rest);
    if changed { Cow::Owned(out) } else { Cow::Borrowed(text) }
}

/// `text` as [`status`] and [`message`] go on with it: without what only a request can use. The list of texts to translate
/// takes its templates through this too.
pub fn for_a_person(text: &str) -> Cow<'_, str> {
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

/// Begins what a command says without its name in front: it tells what was not done.
const SAYS_ITSELF: &str = "Nothing pasted.";

fn status_of(text: &str) -> Cow<'_, str> {
    let (command, rest) = split(text);
    if names_no_command(rest) {
        return Cow::Borrowed(NOT_HERE);
    }
    match command {
        Some(_) if rest.starts_with(SAYS_ITSELF) => named(rest),
        Some((_, label)) => Cow::Owned(format!("{label}: {}", named(rest))),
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

/// Stands before a name that was put in place of an id, between the backticks of the id: a template of a translation still
/// fits, and [`in_quotes`] tells the name from a command.
const NAMED: char = '\u{F8F2}';

/// `text` with the names of layers and masters in place of their ids, still in backticks.
fn held_names<'t>(text: &'t str, font: Option<&Font>) -> Cow<'t, str> {
    let Some(font) = font else { return Cow::Borrowed(text) };
    // A backtick in the name would end it there.
    replace_ids(text, font, |name| format!("`{NAMED}{}`", name.replace('`', "'")))
}

/// The quotation marks of a language, as the row of its catalog has them.
pub const QUOTED: &str = "“{name}”";

/// `name` in the quotation marks of the language of `t`.
fn in_marks(t: &Tongue, name: &str) -> String {
    let template = t.name(QUOTED);
    if template.contains("{name}") { template.replace("{name}", name) } else { QUOTED.replace("{name}", name) }
}

/// `text` with the names in backticks in quotation marks, those of commands in the language of `t`.
fn in_quotes(t: &Tongue, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, quoted)) = rest.split_once('`') {
        let Some((part, after)) = quoted.split_once('`') else { break };
        out.push_str(before);
        // A right-to-left language has marks of direction around the value.
        let (open, inner, close) = match part.strip_prefix('\u{2068}').and_then(|inner| inner.strip_suffix('\u{2069}')) {
            Some(inner) => ("\u{2068}", inner, "\u{2069}"),
            None => ("", part, ""),
        };
        match (inner.strip_prefix(NAMED), label_of(inner)) {
            (Some(name), _) => out.push_str(&in_marks(t, &format!("{open}{name}{close}"))),
            (None, Some(label)) => out.push_str(&in_marks(t, &t.command(inner, label))),
            (None, None) => out.push_str(&format!("`{part}`")),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Whether `text` is a name `font` has, of itself, a master, a style, an axis or a glyph: no language changes it, also where
/// the app has a word that reads the same, such as Bold.
fn is_of_the_font(text: &str, font: Option<&Font>) -> bool {
    font.is_some_and(|font| {
        font.family_name == text
            || font.masters.iter().any(|master| font.master_name(master) == text)
            || font.instances.iter().any(|style| style.name == text)
            || font.axes.iter().any(|axis| axis.name == text)
            || font.glyph(text).is_some()
    })
}

/// What went wrong, in the language of `t`, without the command it went wrong in.
fn body(t: &Tongue, text: &str, font: Option<&Font>) -> String {
    if is_of_the_font(text, font) {
        return text.to_owned();
    }
    if names_no_command(text) {
        return t.message(NOT_HERE).into_owned();
    }
    in_quotes(t, &t.message(&held_names(text, font)))
}

/// The name of an undo step, a batch or a dialog as `t` has it, for its English `name`: a name of the app, which the window
/// calls by `called`, such a name kept to one master, or a name with a value in it (`Add SemiBold`).
pub fn step_name(t: &Tongue, name: &str, called: fn(&str) -> Cow<'_, str>) -> String {
    if !t.is_english()
        && let Some((own, master)) = every_master::kept_to_one(name)
    {
        return every_master::only_in_drawn(t, &t.name(&called(own)), master);
    }
    let name = called(name);
    let shown = t.name(&name);
    if *shown == *name { t.message(&name).into_owned() } else { shown.into_owned() }
}

/// `text` for the line of the window that says what happened: the command as the window calls it (`called`), then what
/// it says, in the language of `t`. The names of `font` stand for its ids.
pub fn said(t: &Tongue, text: &str, font: Option<&Font>, called: fn(&str) -> Cow<'_, str>) -> String {
    // What a batch calls itself is no command's label. The app puts it in front of what the batch says.
    let batch = text.split_once(": ").filter(|(_, rest)| rest.starts_with(BATCH)).map(|(name, _)| name);
    let text = for_a_person(text);
    let (known, rest) = split(&text);
    let (command, why) = match known {
        Some((_, label)) => (label, rest),
        // A notice begins with the label itself, and one of a macro with its name.
        None => match rest.split_once(": ") {
            Some((head, why)) if !names_no_command(rest) => (head, why),
            _ => return body(t, rest, font),
        },
    };
    if names_no_command(why) || (known.is_some() && why.starts_with(SAYS_ITSELF)) {
        return body(t, why, font);
    }
    if known.is_none() && !t.is_english() {
        let ours = batch == Some(command) || is_ours(command) || every_master::kept_to_one(command).is_some();
        if !ours || is_of_the_font(command, font) {
            // No command: a sentence with a colon in it, or what a style of the font has to say.
            return body(t, rest, font);
        }
        let name = step_name(t, command, called);
        return match t.of_command_whole(command, &name, &held_names(rest, font)) {
            Some(whole) => in_quotes(t, &whole),
            None => t.of_command(&name, &body(t, why, font)),
        };
    }
    let command = called(command);
    let command = known.map_or(Cow::Borrowed(&*command), |(id, _)| t.command(id, &command));
    t.of_command(&command, &body(t, why, font))
}

/// `text` for the dialog or the field of the command that failed, in the language of `t`: without the command.
pub fn refusal(t: &Tongue, text: &str, font: Option<&Font>) -> String {
    let text = for_a_person(text);
    body(t, split(&text).1, font)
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
