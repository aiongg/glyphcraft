//! The language of the window (docs/decisions/0011-interface-languages.md): the catalogs the build embeds, which of
//! their languages shows, and the way from an English text of the app or the engine to the one that is drawn.
//!
//! Everything below the drawing code stays English. A view asks [`Tongue::of`] where it draws a text that is no word of
//! its own; the words of `craft::ui::words!` come translated by themselves.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use craft::host::Host;
use craft::i18n::{Digits, Direction, Format, I18n, Lang, MessageMatch, Region, WordSet, Words};
use craft::ui::fonts::{EmbeddedFace, I18nScripts, UiFonts};
use egui::{Context, Ui};
use glyphcraft_engine::settings::UserSettings;

use super::GlyphCraftApp;

include!(concat!(env!("OUT_DIR"), "/craft_i18n.rs"));

/// craft-fonts' faces for the scripts of the interface that craft's own face lacks.
static CRAFT_FONTS: &[EmbeddedFace] = include!(concat!(env!("OUT_DIR"), "/craft_fonts.rs"));

/// The setting with the language of the window: [`SYSTEM`], or the code of a language.
pub const SETTING: &str = "user.language";

/// The language of the computer, where there is a catalog for it.
pub const SYSTEM: &str = "system";

/// The largest catalog file read (`--language-file`), in bytes.
#[cfg(not(target_arch = "wasm32"))]
const MAX_FILE_BYTES: u64 = 8 << 20;

/// A catalog beside the embedded ones, to look at a translation without a build: the code of its language and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extra {
    pub code: String,
    pub text: String,
}

impl Extra {
    /// Reads `CODE=FILE`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(arg: &str) -> Result<Extra, String> {
        use std::io::Read as _;
        let (code, path) =
            arg.split_once('=').filter(|(code, path)| !code.is_empty() && !path.is_empty()).ok_or("give CODE=FILE, such as de=glyphcraft.tsv")?;
        let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let mut text = String::new();
        file.take(MAX_FILE_BYTES + 1).read_to_string(&mut text).map_err(|e| format!("{path}: {e}"))?;
        if text.len() as u64 > MAX_FILE_BYTES {
            return Err(format!("{path}: larger than {MAX_FILE_BYTES} bytes"));
        }
        Ok(Extra { code: code.to_ascii_lowercase(), text })
    }
}

/// The catalogs of the build and `extra`, which stands in for an embedded one with its code and is offered as well.
pub fn catalogs(extra: Vec<Extra>) -> I18n {
    let embedded = CRAFT_I18N.iter().filter(|(code, ..)| !extra.iter().any(|e| e.code == *code));
    let mut all: Vec<(String, String, String)> = embedded.map(|&(code, shared, app)| (code.to_owned(), shared.to_owned(), app.to_owned())).collect();
    let mut offered: Vec<&str> = CRAFT_I18N_OFFERED.to_vec();
    offered.extend(extra.iter().map(|e| e.code.as_str()));
    all.extend(extra.iter().map(|e| {
        let shared = CRAFT_I18N.iter().find(|(code, ..)| *code == e.code).map_or("", |(_, shared, _)| shared);
        (e.code.clone(), shared.to_owned(), e.text.clone())
    }));
    let (i18n, problems) = I18n::from_owned(all, &offered);
    for problem in problems {
        log::warn!("translation catalog: {problem}");
    }
    EXTRA.lock().unwrap_or_else(PoisonError::into_inner).extend(extra);
    write_numbers(&i18n, Lang::EN);
    i18n
}

/// Numbers in a window in `lang`: in English as the code writes them, without grouping, whatever the region of the computer
/// is; in every other language as the region writes them.
fn write_numbers(i18n: &I18n, lang: Lang) {
    if lang == Lang::EN {
        i18n.set_format(Format::new(&Region { grouping: Some(None), decimal: None, ..Region::from_tag("en-US") }, Digits::Latin));
    } else {
        i18n.reset_format();
    }
}

/// The language the settings choose among those of `i18n`. A code it has no catalog for counts as [`SYSTEM`].
pub fn chosen(i18n: &I18n, settings: &UserSettings) -> Lang {
    let stored = settings.get(SETTING).ok();
    let stored = stored.as_ref().and_then(|v| v.as_str()).unwrap_or(SYSTEM);
    i18n.from_code(stored).unwrap_or_else(|| i18n.system_lang())
}

/// Whether a face that ships or one of the system draws the language `code`; without one its texts would be boxes. A language
/// somebody tries with `--language-file` counts as drawn. Looked up once: a font installed later counts from the next start.
pub fn drawable(code: &str) -> bool {
    static KNOWN: Mutex<BTreeMap<String, bool>> = Mutex::new(BTreeMap::new());
    if [SYSTEM, "en"].contains(&code) || EXTRA.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|e| e.code == code) {
        return true;
    }
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    *known.entry(code.to_owned()).or_insert_with(|| has_faces(code, true))
}

/// Whether the faces that ship, and with `system` those of the computer, have the letters of the language `code`.
fn has_faces(code: &str, system: bool) -> bool {
    UiFonts::new(&I18nScripts).languages(&[code]).ui_language(code).craft_faces(CRAFT_FONTS).stack().covers_language(code, system)
}

/// What Settings lists, as (value, name): the computer's language, then each language in its own name, so that a person
/// who cannot read the one that shows still finds theirs.
pub fn choices(i18n: Option<&I18n>, system: &str) -> Vec<(String, String)> {
    let first = (SYSTEM.to_owned(), system.to_owned());
    let Some(i18n) = i18n else { return vec![first, ("en".to_owned(), "English".to_owned())] };
    let languages = i18n.languages().into_iter().map(|lang| (i18n.code(lang).to_owned(), i18n.name(lang).to_owned()));
    std::iter::once(first).chain(languages).collect()
}

/// Puts the language the settings choose into the app before a frame: its words, its direction and its faces.
pub(super) fn follow(app: &mut GlyphCraftApp) {
    let Some(i18n) = app.host.i18n_shared().cloned() else { return };
    let lang = chosen(&i18n, app.session.settings());
    let lang = if drawable(i18n.code(lang)) { lang } else { i18n.from_code("en").unwrap_or(lang) };
    if lang != app.host.lang() {
        write_numbers(&i18n, lang);
        app.host = Arc::new(app.host.with_lang(lang));
        app.tongue = Arc::new(Tongue::new(&app.host));
        app.view_changed();
    }
    app.root.direction = if i18n.rtl(lang) { Direction::Rtl } else { Direction::Ltr };
    let code = app.host.language_code();
    if let Some(ctx) = &app.window
        && app.faces_for.as_deref() != Some(code)
    {
        // craft has put in the faces of an English window without faces of ours.
        if app.faces_for.is_some() || code != "en" || !CRAFT_FONTS.is_empty() {
            let offered: Vec<&str> = i18n.languages().into_iter().map(|lang| i18n.code(lang)).collect();
            UiFonts::new(&I18nScripts).languages(&offered).ui_language(code).craft_faces(CRAFT_FONTS).install(ctx);
        }
        app.faces_for = Some(code.to_owned());
    }
}

/// The way from English to the language of the window.
#[derive(Default)]
pub struct Tongue {
    /// `None` in English.
    speaks: Option<(Arc<I18n>, Lang)>,
    words: Words,
    generation: Option<u64>,
    /// The messages drawn so far, by their English.
    said: Mutex<HashMap<String, Arc<str>>>,
    /// The English of each translation in the catalogs.
    back: OnceLock<HashMap<String, Vec<String>>>,
}

/// How many messages are kept; the next one starts over.
const KEPT: usize = 2048;

/// How deep a message is taken apart: a reason in a reason, a list in a line.
const DEPTH: usize = 6;

/// The longest message taken apart, in bytes; the start of a longer one stands for it nowhere.
const MAX_MESSAGE: usize = 64 << 10;

/// Stand around a value while the message it goes into is filled: craft takes marks of direction off the values.
const VALUE: [char; 2] = ['\u{F8F0}', '\u{F8F1}'];

/// What the value of a placeholder in a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// It stays as it is: a name out of the font, a path, a tag, a value.
    Kept,
    /// A name the app gives something.
    Name,
    /// A message itself.
    Message,
    Number,
    /// Several messages, with commas between them.
    List,
}

/// The placeholders whose values do not stay as they are. What is not here stays, so that no name of the font is ever
/// translated by mistake.
pub const KINDS: &[(&str, ValueKind)] = &[
    ("command", ValueKind::Name),
    ("label", ValueKind::Name),
    ("what", ValueKind::Name),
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
pub const EXCEPTIONS: &[(&str, &str, ValueKind)] = &[];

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
    // `typoAscender`
    let is_key = text.starts_with(char::is_lowercase) && text.contains(char::is_uppercase);
    let is_path = text.starts_with(['/', '.', '@', '#', '<']) || text.contains(['_', '=', '\\']);
    let has_extension = text.rsplit_once('.').is_some_and(|(before, after)| !before.is_empty() && after.starts_with(char::is_alphanumeric));
    is_abbreviation || is_key || is_path || has_extension
}

impl Tongue {
    /// The language of `host`.
    pub fn new(host: &Host) -> Tongue {
        let speaks = host.i18n_shared().filter(|_| host.lang() != Lang::EN).map(|i18n| (Arc::clone(i18n), host.lang()));
        Tongue { speaks, words: host.words(), generation: Some(host.generation()), ..Tongue::default() }
    }

    /// The language of the window that draws `ui`.
    pub fn of(ui: &Ui) -> Arc<Tongue> {
        Tongue::of_ctx(ui.ctx())
    }

    /// The language of the windows of `ctx`.
    pub fn of_ctx(ctx: &Context) -> Arc<Tongue> {
        let host = Host::try_of_ctx(ctx);
        let generation = host.as_ref().map(|host| host.generation());
        let id = egui::Id::unique("glyphcraft tongue");
        if let Some(tongue) = ctx.data(|d| d.get_temp::<Arc<Tongue>>(id))
            && tongue.generation == generation
        {
            return tongue;
        }
        let tongue = Arc::new(host.map_or_else(Tongue::default, |host| Tongue::new(&host)));
        ctx.data_mut(|d| d.insert_temp(id, Arc::clone(&tongue)));
        tongue
    }

    /// Whether the texts show as they are written in the code.
    pub fn is_english(&self) -> bool {
        self.speaks.is_none()
    }

    /// Which language with which catalogs this is: another one after each switch.
    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// A table of `craft::ui::words!`, for code without a `Ui`.
    pub fn words<W: WordSet + Send + Sync + 'static>(&self) -> Arc<W> {
        self.words.set::<W>()
    }

    /// `n` as the region writes whole numbers.
    pub fn count(&self, n: usize) -> String {
        match &self.speaks {
            Some((i18n, _)) => i18n.format().integer(n as u64),
            None => n.to_string(),
        }
    }

    /// `english`, a name out of a table of the app or the engine. One row serves a name with and without a "…".
    pub fn name<'a>(&'a self, english: &'a str) -> Cow<'a, str> {
        self.command("", english)
    }

    /// The name `english` of the command `id`, which a catalog can translate for this command alone.
    pub fn command<'a>(&'a self, id: &str, english: &'a str) -> Cow<'a, str> {
        let Some((i18n, lang)) = &self.speaks else { return Cow::Borrowed(english) };
        // The row of the whole name first: a shared catalog has some with their "…".
        let whole = if id.is_empty() { i18n.t(*lang, english) } else { i18n.tid(*lang, id, english) };
        if whole != english {
            return Cow::Borrowed(whole);
        }
        let Some(bare) = english.strip_suffix('…') else { return Cow::Borrowed(english) };
        let shown = i18n.t(*lang, bare);
        if shown == bare { Cow::Borrowed(english) } else { Cow::Owned(format!("{shown}…")) }
    }

    /// `english`, a finished message of the app or the engine with its values in it.
    pub fn message<'a>(&self, english: &'a str) -> Cow<'a, str> {
        let Some((i18n, lang)) = &self.speaks else { return Cow::Borrowed(english) };
        if english.is_empty() || english.len() > MAX_MESSAGE {
            return Cow::Borrowed(english);
        }
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shown) = said.get(english) {
            return Cow::Owned(shown.to_string());
        }
        let shown = match translated(i18n, *lang, &english.replace(VALUE, ""), DEPTH) {
            Some(shown) => isolated(&shown, i18n.rtl(*lang)),
            None => english.to_owned(),
        };
        if said.len() >= KEPT {
            said.clear();
        }
        said.insert(english.to_owned(), Arc::from(shown.as_str()));
        Cow::Owned(shown)
    }

    /// What `command` says: its name and `why`, both in the language of the window already.
    pub fn of_command(&self, command: &str, why: &str) -> String {
        let template = self.name(OF_COMMAND);
        let template = if template.contains("{command}") && template.contains("{why}") { template } else { Cow::Borrowed(OF_COMMAND) };
        craft::i18n::fmt(&template, &[("command", command), ("why", why)])
    }

    /// The English texts that show as `shown`: rows of the catalogs, and messages drawn so far.
    pub fn english_of(&self, shown: &str) -> Vec<String> {
        let Some((i18n, lang)) = &self.speaks else { return vec![shown.to_owned()] };
        let back = self.back.get_or_init(|| backwards(i18n.code(*lang)));
        let mut english = back.get(shown).cloned().unwrap_or_default();
        if let Some(bare) = shown.strip_suffix('…') {
            english.extend(back.get(bare).into_iter().flatten().map(|text| format!("{text}…")));
        }
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        english.extend(said.iter().filter(|(_, as_shown)| as_shown.as_ref() == shown).map(|(text, _)| text.clone()));
        english
    }
}

/// `text` in `lang`, its values between the marks [`VALUE`]; `None` where the catalogs have nothing for any part of it.
fn translated(i18n: &I18n, lang: Lang, text: &str, depth: usize) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    if let Some(shown) = i18n.message_exact(lang, text) {
        return Some(shown);
    }
    let plain = i18n.t(lang, text);
    if plain != text {
        return Some(plain.to_owned());
    }
    // A value that is a sentence, where a name belongs, comes of a template that fits by chance.
    let wrong = Cell::new(false);
    let value = |found: &MessageMatch<'_>, key: &str, value: &str| {
        let shown = match kind(found.english, key) {
            ValueKind::Kept => {
                wrong.set(wrong.get() || value.contains(": ") || value.contains("; "));
                None
            }
            ValueKind::Name | ValueKind::Message => translated(i18n, lang, value, depth),
            ValueKind::Number => number(i18n, value),
            ValueKind::List => parts(i18n, lang, value, ", ", depth),
        };
        Some(format!("{}{}{}", VALUE[0], shown.as_deref().unwrap_or(value), VALUE[1]))
    };
    let shown = i18n.message_with(lang, text, &value);
    if shown != text && !wrong.get() {
        return Some(shown);
    }
    if text.contains('\n') {
        return parts(i18n, lang, text, "\n", depth);
    }
    if let Some(shown) = parts(i18n, lang, text, "; ", depth) {
        return Some(shown);
    }
    let (head, why) = text.split_once(": ")?;
    let (command, reason) = (translated(i18n, lang, head, depth), translated(i18n, lang, why, depth));
    if command.is_none() && reason.is_none() {
        return None;
    }
    let args = [("command", command.as_deref().unwrap_or(head)), ("why", reason.as_deref().unwrap_or(why))];
    Some(craft::i18n::fmt_plain(i18n.t(lang, OF_COMMAND), &args))
}

/// The parts of `text` that `between` joins, each translated; `None` when it has one part, or nothing for any of them.
fn parts(i18n: &I18n, lang: Lang, text: &str, between: &str, depth: usize) -> Option<String> {
    let found: Vec<Option<String>> = text.split(between).map(|part| translated(i18n, lang, part, depth)).collect();
    if found.iter().all(Option::is_none) || (found.len() < 2 && between != ", ") {
        return None;
    }
    let shown: Vec<&str> = found.iter().zip(text.split(between)).map(|(shown, part)| shown.as_deref().unwrap_or(part)).collect();
    Some(shown.join(between))
}

/// A number in a message as the region writes it, with the decimals it has.
fn number(i18n: &I18n, text: &str) -> Option<String> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let decimals = digits.split_once('.').map_or(0, |(_, after)| after.len());
    let plain = digits.starts_with(|c: char| c.is_ascii_digit()) && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let value = text.parse::<f64>().ok().filter(|n| plain && n.is_finite() && digits.len() <= 15)?;
    Some(i18n.format().number(value, decimals))
}

/// `text` with marks of direction in place of [`VALUE`], and around what stands in quotes, where the language runs from
/// the right; without them where it does not.
fn isolated(text: &str, rtl: bool) -> String {
    if !rtl {
        return text.replace(VALUE, "");
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut quoted = false;
    for c in text.chars() {
        match c {
            c if c == VALUE[0] => out.push('\u{2068}'),
            c if c == VALUE[1] => out.push('\u{2069}'),
            '`' if quoted => out.push_str("\u{2069}`"),
            '`' => out.push_str("`\u{2068}"),
            '“' => out.push_str("“\u{2068}"),
            '”' => out.push_str("\u{2069}”"),
            c => out.push(c),
        }
        quoted ^= c == '`';
    }
    out
}

/// The English of each translation in the catalogs of `code`, embedded or given.
fn backwards(code: &str) -> HashMap<String, Vec<String>> {
    let mut back: HashMap<String, Vec<String>> = HashMap::new();
    let forms = craft::i18n::plural_forms(code);
    let extra = EXTRA.lock().unwrap_or_else(PoisonError::into_inner);
    let given = extra.iter().filter(|e| e.code == code).map(|e| e.text.as_str());
    let embedded = CRAFT_I18N.iter().filter(|(of, ..)| *of == code).flat_map(|(_, shared, app)| [*shared, *app]);
    // A row for one command or one control counts where no other row has its translation.
    let mut of_one = Vec::new();
    for text in embedded.chain(given) {
        for row in craft::i18n::catalog::parse(text, forms).0 {
            if row.context.starts_with("@id") {
                of_one.push(row);
            } else if !row.context.contains("plural") {
                let english = back.entry(row.translation).or_default();
                if !english.contains(&row.source) {
                    english.push(row.source);
                }
            }
        }
    }
    for row in of_one {
        back.entry(row.translation).or_insert_with(|| vec![row.source]);
    }
    back
}

/// The catalogs of the command line, kept to be read backwards.
static EXTRA: Mutex<Vec<Extra>> = Mutex::new(Vec::new());

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod leaks_tests;
