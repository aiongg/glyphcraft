//! What an English text says by itself, without a catalog or the engine: which texts no language changes, what the placeholders of
//! a template stand for, and what of a message is for a person.
//!
//! The list of texts (`xtask/i18n-report`) compiles this file as a module of its own, so it uses the standard library alone.

use std::borrow::Cow;

/// The quotation marks of a language, as the row of its catalog has them.
pub const QUOTED: &str = "“{name}”";

/// What the value of a placeholder in a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// It stays as it is: a name out of the font, a path, a tag, a value.
    Kept,
    /// A name the app gives something.
    Name,
    /// The label of a command, or a name somebody gave: only one of ours is translated
    /// (`plain_text::is_ours`).
    Title,
    /// One of these words of the app; another text stays.
    Word(&'static [&'static str]),
    /// A message itself.
    Message,
    Number,
    /// Several messages, with commas between them.
    List,
}

/// The placeholders whose values do not stay as they are. What is not here stays, so that no name of the font is ever
/// translated by mistake: `{label}` is often the name of a style.
pub const KINDS: &[(&str, ValueKind)] = &[
    ("command", ValueKind::Name),
    ("what", ValueKind::Name),
    ("title", ValueKind::Title),
    ("why", ValueKind::Message),
    ("e", ValueKind::Message),
    ("err", ValueKind::Message),
    ("error", ValueKind::Message),
    ("reason", ValueKind::Message),
    ("message", ValueKind::Message),
    ("problem", ValueKind::Message),
    ("n", ValueKind::Number),
    ("count", ValueKind::Number),
    ("limit", ValueKind::Number),
    ("max", ValueKind::Number),
    ("min", ValueKind::Number),
    ("list", ValueKind::List),
];

/// Templates in which a placeholder is of another kind: the English template, the placeholder, its kind.
pub const EXCEPTIONS: &[(&str, &str, ValueKind)] = &[
    ("{label}: select a glyph first", "label", ValueKind::Name),
    ("{label}: the components it moved are placed by hand from now on", "label", ValueKind::Name),
    ("{label}: the layer scope names no layer", "label", ValueKind::Name),
    ("`{key}`: {label} is required", "label", ValueKind::Name),
    ("While closed, {label} takes the value of {label2}", "label", ValueKind::Name),
    ("While closed, {label} takes the value of {label2}", "label2", ValueKind::Name),
    ("Same as {label}", "label", ValueKind::Name),
    ("nothing to {list}", "list", ValueKind::Word(&["undo", "redo"])),
    ("only {n} {list} step is kept, not {n2}", "list", ValueKind::Word(&["undo", "redo"])),
    ("only {n} {list} steps are kept, not {n2}", "list", ValueKind::Word(&["undo", "redo"])),
];

/// What the value of `{key}` in the English `template` is.
pub fn kind(template: &str, key: &str) -> ValueKind {
    // A second value of a name has a number behind it: `{limit2}`.
    let bare = key.trim_end_matches(|c: char| c.is_ascii_digit());
    let own = EXCEPTIONS.iter().find(|(of, name, _)| *of == template && *name == key).map(|(.., kind)| *kind);
    own.or_else(|| KINDS.iter().find(|(name, _)| *name == bare).map(|(_, kind)| *kind)).unwrap_or(ValueKind::Kept)
}

/// The command in front of what it says: `Make Arc: the points are in one line`.
pub const OF_COMMAND: &str = "{command}: {why}";

/// Whether `text` is one no language changes: a number or a sign, a tag, a key, an abbreviation, an extension, a path.
/// The list of texts leaves these out (`cargo xtask i18n-report`).
pub fn kept(text: &str) -> bool {
    let text = text.trim();
    let mut letters = text.chars().filter(|c| c.is_alphabetic()).peekable();
    if letters.peek().is_none() || text.contains("://") {
        return true;
    }
    if text.contains(char::is_whitespace) || text == "OK" {
        return false;
    }
    let is_abbreviation = text.chars().count() > 1 && letters.all(char::is_uppercase);
    // `typoAscender` and `pt-BR`, but not `x-Height`.
    let is_word = text.split_once('-').is_some_and(|(_, after)| after.starts_with(char::is_uppercase) && after.contains(char::is_lowercase));
    let is_key = text.starts_with(char::is_lowercase) && text.contains(char::is_uppercase) && !is_word;
    let is_path = text.starts_with(['/', '.', '@', '#', '<']) || text.contains(['_', '=', '\\']);
    let has_extension = text.rsplit_once('.').is_some_and(|(before, after)| !before.is_empty() && after.starts_with(char::is_alphanumeric));
    is_abbreviation || is_key || is_path || has_extension
}

/// Words that only join what stands beside them.
const JOINING: &[&str] = &["and", "as", "at", "by", "for", "from", "in", "into", "of", "on", "or", "the", "to", "with"];

/// How many words `template` has beside its placeholders, without the [`JOINING`] ones: none in `{a} and {b}`, two in
/// `{name} is locked`. With none it fits any text that has such a word in it.
pub fn own_words(template: &str) -> usize {
    let mut depth = 0_usize;
    // Two braces are one that is written.
    let own: String = template
        .replace("{{", " ")
        .replace("}}", " ")
        .chars()
        .map(|c| {
            match c {
                '{' => depth = depth.saturating_add(1),
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth == 0 && c.is_alphabetic() { c } else { ' ' }
        })
        .collect();
    own.split_whitespace().filter(|word| word.chars().count() >= 2 && !JOINING.contains(&word.to_lowercase().as_str())).count()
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
pub const BATCH: &str = "command.batch: ";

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

/// `text` without what only a request can use. The window takes every message through this, and the list of texts to translate
/// its templates.
pub fn for_a_person(text: &str) -> Cow<'_, str> {
    match without_steps(text) {
        Cow::Borrowed(text) => without_parameters(text),
        Cow::Owned(text) => Cow::Owned(without_parameters(&text).into_owned()),
    }
}
