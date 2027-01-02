//! Messages as a person reads them: a failed command's message starts with the command's id, which the status line turns
//! into the command's name and a dialog leaves out, since its title says it.
//!
//! [`said`], [`refusal`] and [`reason`] give them in the language of a [`Tongue`], at the place that draws them; [`status`] in
//! English. All of them take a message apart in the same order. The engine writes names in backticks and begins with a
//! small letter; here a name stands in the quotation marks of the language, and a message on its own has a capital.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::model::Font;
use glyphcraft_engine::window_commands::{self, WINDOW_COMMANDS};

use crate::tongue::Tongue;

/// The name of the command `id`.
pub(crate) fn label_of(id: &str) -> Option<&'static str> {
    let label = glyphcraft_engine::find_command(id).map(|spec| spec.label).or_else(|| window_commands::find(id).map(|spec| spec.label));
    label.map(|label| label.trim_end_matches('…'))
}

/// Every name the app writes in front of a colon: the labels of all commands, without a final "…".
static OURS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let labels = glyphcraft_engine::command_specs().iter().map(|spec| spec.label);
    labels.chain(WINDOW_COMMANDS.iter().map(|spec| spec.label)).map(|label| label.trim_end_matches('…')).collect()
});

/// Whether `text` is the label of a command. Another word of the app, such as Bold, may be the name of something in a font.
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

/// Whether the backticks of `text` are pairs around names. In a name with a backtick of its own, or with one left open, they
/// are not: then nothing tells where a name ends.
fn has_whole_pairs(text: &str) -> bool {
    let letter = |c: char| c.is_ascii_alphanumeric();
    let last = text.matches('`').count();
    let mut around = text.split('`').enumerate().filter(|(at, _)| at % 2 == 0);
    last.is_multiple_of(2) && around.all(|(at, part)| (at == 0 || !part.starts_with(letter)) && (at == last || !part.ends_with(letter)))
}

/// `text` without the backticks around names: `known` writes those the app knows, `other` the rest, which stay as they are
/// unless the backticks are pairs ([`has_whole_pairs`]).
fn without_backticks(text: &str, known: impl Fn(&str) -> Option<String>, other: impl Fn(&str) -> String) -> String {
    let whole = has_whole_pairs(text);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, quoted)) = rest.split_once('`') {
        let Some((part, after)) = quoted.split_once('`') else { break };
        out.push_str(before);
        match known(part) {
            Some(name) => out.push_str(&name),
            None if whole => out.push_str(&other(part)),
            None => out.push_str(&format!("`{part}`")),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `text` with the names in backticks in English quotation marks, a command by its label: `\`path.makeArc\`` reads “Make Arc”.
fn named(text: &str) -> Cow<'_, str> {
    if !text.contains('`') {
        return Cow::Borrowed(text);
    }
    let marks = |name: &str| QUOTED.replace("{name}", name);
    Cow::Owned(without_backticks(text, |id| label_of(id).map(marks), marks))
}

/// What follows a name that an English message begins with: `n has no outline`.
const AFTER_A_NAME: [&str; 10] = ["is", "has", "was", "had", "does", "got", "and", "lacks", "needs", "breaks"];

/// The tables of a font and the operators of its outlines that are written in small letters.
#[rustfmt::skip]
const CODES: [&str; 39] = [
    "ankr", "avar", "blend", "bsln", "cmap", "cvar", "cvt", "fdsc", "feat", "fond", "fpgm", "fvar", "gasp", "glyf", "gvar", "hdmx", "head", "hhea",
    "hmtx", "just", "kern", "kerx", "lcar", "loca", "lsb", "ltag", "maxp", "meta", "mort", "morx", "name", "opbd", "post", "prep", "prop", "rsb",
    "sbix", "trak", "vsindex",
];

/// The codes of tables and features that are English words too.
const WORDS_TOO: [&str; 12] = ["case", "half", "head", "just", "mark", "name", "post", "prop", "rand", "salt", "size", "zero"];

/// Whether `word`, before `next` in an English message, is the code of a table or a feature. One that is a word too counts
/// where the message says what it is: `name table`.
fn is_code(word: &str, next: &str) -> bool {
    let known = CODES.contains(&word) || glyphcraft_engine::features::registry::lookup(word).is_some();
    known && (!WORDS_TOO.contains(&word) || ["table", "feature"].iter().any(|kind| next.starts_with(kind)))
}

/// The name that `english` begins with outside backticks: one with a colon or a comma behind it, a single letter such as `x`,
/// a code ([`is_code`]) or a glyph of `font`. An `a` is a name only where it is or has something.
fn name_in_front<'t>(english: &'t str, font: Option<&Font>) -> Option<&'t str> {
    let (word, rest) = english.split_once(' ')?;
    if let Some(name) = word.strip_suffix([':', ',']) {
        return Some(name);
    }
    let next = rest.split(' ').next().unwrap_or_default();
    let acts = AFTER_A_NAME.contains(&next);
    let is_glyph = || acts && font.is_some_and(|font| font.glyph(word).is_some());
    let named = if word == "a" { acts } else { word.chars().count() == 1 || is_code(word, next) || is_glyph() };
    named.then_some(word)
}

/// `shown`, which says `english` in the language of the window, with a capital, as a message on a line of its own has. What
/// begins with a name, a file or a number stays as it is, and so does a single word, which may be a name.
fn with_capital<'t>(shown: Cow<'t, str>, english: &str, font: Option<&Font>) -> Cow<'t, str> {
    let first = shown.split_once(char::is_whitespace).map_or("", |(first, _)| first).trim_end_matches([',', ';']);
    let is_word = !first.is_empty() && first.chars().all(|c| c.is_lowercase() || matches!(c, '-' | '\'' | '’'));
    // A translation can begin with a value that stands further back in the English.
    let mut words = english.split(|c: char| !c.is_alphanumeric());
    let is_value = words.next() != Some(first) && words.any(|word| word == first);
    if !is_word || is_value || is_of_the_font(english, font) || name_in_front(english, font) == Some(first) {
        return shown;
    }
    let mut letters = shown.chars();
    let capital = letters.next().map(char::to_uppercase);
    Cow::Owned(capital.into_iter().flatten().chain(letters).collect())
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

/// `text` as the functions below go on with it: without what only a request can use. The list of texts to translate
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
/// and no parameter to give. A glyph of `font` that it begins with keeps its small letter.
pub fn status<'t>(text: &'t str, font: Option<&Font>) -> Cow<'t, str> {
    match for_a_person(text) {
        Cow::Borrowed(text) => status_of(text, font),
        Cow::Owned(text) => Cow::Owned(status_of(&text, font).into_owned()),
    }
}

/// [`status`] with the names of `font` in place of its ids.
pub fn drawn_status(text: &str, font: Option<&Font>) -> String {
    // The names go in first: they are found by the backticks around the ids.
    let named = font.map_or(Cow::Borrowed(text), |font| with_names(text, font));
    status(&named, font).into_owned()
}

/// Begins what a command says without its name in front: it tells what was not done.
const SAYS_ITSELF: &str = "Nothing pasted.";

fn status_of<'t>(text: &'t str, font: Option<&Font>) -> Cow<'t, str> {
    let (command, rest) = split(text);
    if names_no_command(rest) {
        return Cow::Borrowed(NOT_HERE);
    }
    match command {
        Some(_) if rest.starts_with(SAYS_ITSELF) => named(rest),
        Some((_, label)) => Cow::Owned(format!("{label}: {}", named(rest))),
        None => with_capital(named(rest), rest, font),
    }
}

/// `text` without the command that failed, still as the engine writes it: for keeping it until [`refusal`] shows it.
pub fn without_command(text: &str) -> Cow<'_, str> {
    match for_a_person(text) {
        Cow::Borrowed(text) => Cow::Borrowed(split(text).1),
        Cow::Owned(text) => Cow::Owned(split(&text).1.to_owned()),
    }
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

/// `text` with the names in backticks in the quotation marks of the language of `t`, a command by its name there.
fn in_quotes(t: &Tongue, text: &str) -> String {
    let known = |part: &str| {
        // A right-to-left language has marks of direction around the value.
        let (open, inner, close) = match part.strip_prefix('\u{2068}').and_then(|inner| inner.strip_suffix('\u{2069}')) {
            Some(inner) => ("\u{2068}", inner, "\u{2069}"),
            None => ("", part, ""),
        };
        match inner.strip_prefix(NAMED) {
            Some(name) => Some(in_marks(t, &format!("{open}{name}{close}"))),
            None => label_of(inner).map(|label| in_marks(t, &t.command(inner, label))),
        }
    };
    without_backticks(text, known, |part| in_marks(t, part))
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

/// [`body`] on a line of its own.
fn line(t: &Tongue, text: &str, font: Option<&Font>) -> String {
    with_capital(Cow::Owned(body(t, text, font)), text, font).into_owned()
}

/// The name of an undo step, a batch or a dialog in the language of `t`, for its English `name`: a name of the app, or one with
/// a value in it (`Add SemiBold`).
pub fn step_name(t: &Tongue, name: &str) -> String {
    let shown = t.name(name);
    if *shown == *name { t.message(name).into_owned() } else { shown.into_owned() }
}

/// `text` for the line of the window that says what happened: the name of the command, then what it says, in the language of `t`. The names of `font` stand for its ids.
pub fn said(t: &Tongue, text: &str, font: Option<&Font>) -> String {
    // What a batch calls itself is no command's label. The app puts it in front of what the batch says.
    let batch = text.split_once(": ").filter(|(_, rest)| rest.starts_with(BATCH)).map(|(name, _)| name);
    let text = for_a_person(text);
    let (known, rest) = split(&text);
    let (command, why) = match known {
        Some((_, label)) => (label, rest),
        // A notice begins with the label itself, and one of a macro with its name.
        None => match rest.split_once(": ") {
            Some((head, why)) if !names_no_command(rest) => (head, why),
            _ => return line(t, rest, font),
        },
    };
    if names_no_command(why) || (known.is_some() && why.starts_with(SAYS_ITSELF)) {
        return line(t, why, font);
    }
    if known.is_none() && !t.is_english() {
        let ours = batch == Some(command) || is_ours(command);
        if !ours || is_of_the_font(command, font) {
            // No command: a sentence with a colon in it, or what a style of the font has to say.
            return line(t, rest, font);
        }
        let name = step_name(t, command);
        return match t.of_command_whole(command, &name, &held_names(rest, font)) {
            Some(whole) => in_quotes(t, &whole),
            None => t.of_command(&name, &body(t, why, font)),
        };
    }
    let command = known.map_or(Cow::Borrowed(command), |(id, _)| t.command(id, command));
    t.of_command(&command, &body(t, why, font))
}

/// `text` for the dialog or the field of the command that failed, in the language of `t`: without the command, as a line of
/// its own.
pub fn refusal(t: &Tongue, text: &str, font: Option<&Font>) -> String {
    line(t, &without_command(text), font)
}

/// The names the window puts in place of the engine's parameters, at the start of a message. `glyphcraft_kit::plain` writes them.
const FIELDS: [&str; 19] = [
    "The number",
    "The step",
    "Left",
    "Right",
    "Width",
    "Height",
    "Kerning",
    "W",
    "H",
    "X",
    "Y",
    "Unicode",
    "Name",
    "Group",
    "Angle",
    "Size",
    "Radius",
    "Position",
    "Tolerance",
];

/// A message as the window keeps it in English, with quotation marks around names and a capital at the start of each line, in
/// the language of `t`. What the catalogs have no row for stays English.
pub fn told(t: &Tongue, english: &str) -> String {
    if t.is_english() {
        return english.to_owned();
    }
    english.split('\n').map(|line| told_line(t, line)).collect::<Vec<_>>().join("\n")
}

fn told_line(t: &Tongue, line: &str) -> String {
    // The rows have the message as the engine writes it.
    let written = line.replace(['“', '”'], "`");
    let small = {
        let mut letters = written.chars();
        letters.next().map_or_else(String::new, |first| first.to_lowercase().chain(letters).collect())
    };
    for text in [&written, &small] {
        let shown = t.message(text);
        if *shown != **text {
            return capital(&in_quotes(t, &shown));
        }
    }
    for field in FIELDS {
        let Some(rest) = written.strip_prefix(field).filter(|rest| rest.starts_with(' ')) else { continue };
        let name = t.name(field);
        let text = format!("`{name}`{rest}");
        let shown = t.message(&text);
        if *shown != *text {
            let bare = shown.replace(&format!("`{name}`"), &name).replace(&format!("`\u{2068}{name}\u{2069}`"), &name);
            return capital(&in_quotes(t, &bare));
        }
    }
    line.to_owned()
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// [`refusal`] for a place inside a sentence, such as behind a colon: a small letter at its start stays.
pub fn reason(t: &Tongue, text: &str, font: Option<&Font>) -> String {
    body(t, &without_command(text), font)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::borrow::Cow;

    use super::{reason, refusal, with_names};
    use crate::tongue::Tongue;

    fn status(text: &str) -> Cow<'_, str> {
        super::status(text, None)
    }

    fn message(text: &str) -> String {
        refusal(&Tongue::default(), text, None)
    }

    #[test]
    fn a_failed_command_is_named_by_its_label() {
        assert_eq!(status("path.insertNodeAt: path.insertNodeAt: no"), "Insert Node at Coordinate: no");
        assert_eq!(message("path.insertNodeAt: the segment does not reach x = 5"), "The segment does not reach x = 5");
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
            ("module \"a\" is installed already: pass replace: true to replace it with a, b.toml", "Module \"a\" is installed already"),
            ("drops 3 keys; pass dropNewer: true to save without them; nothing was written", "Drops 3 keys; nothing was written"),
            ("`a` has unsaved changes: save it first, or pass discard: true", "“a” has unsaved changes: save it first"),
            ("The paths pass over: true", "The paths pass over: true"),
            ("draw the line, or pass : true", "Draw the line, or pass : true"),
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
            (format!("Begin again: {batch}"), "Begin again: layer “m02” of glyph “n”: no"),
            (format!("command.batch: {batch}"), "Re-Interpolate: layer “m02” of glyph “n”: no"),
            (format!("Begin again: command.batch: step 12 (`command.batch`) failed: {batch}"), "Begin again: layer “m02” of glyph “n”: no"),
            ("Begin again: command.batch: step 1 (`path.makeArc`) failed: cancelled".into(), "Begin again: cancelled"),
        ] {
            assert_eq!(status(&text), plain);
        }
        assert_eq!(message(&batch), "Layer “m02” of glyph “n”: no");
        // A macro has the steps its author wrote.
        assert!(status("script.run: step 2 (`path.makeArc`) failed: no").to_lowercase().contains("step 2"));
    }

    #[test]
    fn drawings_are_called_by_their_names() {
        let s = crate::font_with_bold();
        let font = s.font().unwrap();
        assert_eq!(with_names("layer `m02` of glyph `n`: no", font), "layer “Bold” of glyph `n`: no");
        for same in ["glyph `m02` is locked", "layer `m99` is not there", "layer `m02", "nothing"] {
            assert_eq!(with_names(same, font), same);
        }
    }

    /// No message shows the id of a command, neither one the app has nor one it lacks.
    #[test]
    fn no_message_shows_the_id_of_a_command() {
        for lacking in ["toolOpacity.second_seven: unknown command", "unknown command `blendMode.previous`"] {
            assert_eq!((status(lacking), message(lacking)), ("This cannot be done here".into(), "This cannot be done here".into()));
        }
        assert_eq!(status("`path.insertNodeAt` is not available: nothing is open"), "“Insert Node at Coordinate” is not available: nothing is open");
    }

    /// A pair of backticks reads as quotation marks and a message on its own begins with a capital. What is no pair stays, and so
    /// does the small letter of a name, a file or a message inside a sentence.
    #[test]
    fn a_message_has_quotation_marks_and_a_capital() {
        let s = crate::font_with_bold();
        let font = s.font().unwrap();
        let t = Tongue::default();
        for (text, shown) in [
            ("glyph `a.alt` is locked", "Glyph “a.alt” is locked"),
            ("a glyph needs a name", "A glyph needs a name"),
            ("layer `m02` of `n`: `x`, `y`", "Layer “Bold” of “n”: “x”, “y”"),
            ("glyph `a.alt` is locked, and `b", "Glyph `a.alt` is locked, and `b"),
            ("glyph `a`b` is locked", "Glyph `a`b` is locked"),
            ("glyphs `a`b` and `c`d` are locked", "Glyphs `a`b` and `c`d` are locked"),
            ("`n` is locked", "“n” is locked"),
            ("n is locked", "n is locked"),
            ("n, o and p are locked", "n, o and p are locked"),
            ("x must be a number", "x must be a number"),
            ("a.ufo is not there", "a.ufo is not there"),
            ("m02 is not there", "m02 is not there"),
            ("liga: no such glyph", "liga: no such glyph"),
            ("hhea and OS/2 disagree", "hhea and OS/2 disagree"),
            ("liga is not in the font", "liga is not in the font"),
            ("name table: 2 rows are damaged", "name table: 2 rows are damaged"),
            ("name the glyph first", "Name the glyph first"),
            ("locked", "locked"),
            ("2 glyphs are locked", "2 glyphs are locked"),
            ("", ""),
        ] {
            assert_eq!(refusal(&t, text, Some(font)), shown, "{text}");
        }
        assert_eq!(reason(&t, "glyph.rename: glyph `n` is locked", None), "glyph “n” is locked");
    }
}
