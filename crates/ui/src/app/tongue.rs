//! The language of the window (docs/decisions/0011-interface-languages.md): the catalogs the build embeds, which of
//! their languages shows, and the way from an English text of the app or the engine to the one that is drawn.
//!
//! Everything below the drawing code stays English. A view asks [`Tongue::of`] where it draws a text that is no word of
//! its own; the words of `craft::ui::words!` come translated by themselves.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use craft::host::Host;
use craft::i18n::{Digits, Direction, Format, I18n, Lang, MessageMatch, Region, WordSet, Words};
use craft::ui::fonts::{EmbeddedFace, I18nScripts, UiFonts};
use craft::ui::runtime::env::Env;
use egui::{Context, Ui};
use glyphcraft_engine::settings::UserSettings;

use super::{GlyphCraftApp, names, plain_text};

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
    let i18n = made_of(all, &offered);
    EXTRA.lock().unwrap_or_else(PoisonError::into_inner).extend(extra);
    i18n
}

/// Only `extra`, for tests: they say the same whichever catalogs the build has and whatever language the computer speaks.
#[cfg(test)]
pub fn only(extra: Vec<Extra>) -> I18n {
    let offered: Vec<&str> = extra.iter().map(|e| e.code.as_str()).collect();
    let i18n = made_of(extra.iter().map(|e| (e.code.clone(), String::new(), e.text.clone())).collect(), &offered);
    EXTRA.lock().unwrap_or_else(PoisonError::into_inner).extend(extra);
    i18n
}

/// The catalogs `all` (language, shared texts, the app's), with numbers as an English window has them.
fn made_of(all: Vec<(String, String, String)>, offered: &[&str]) -> I18n {
    let (i18n, problems) = I18n::from_owned(all, offered);
    for problem in problems {
        log::warn!("translation catalog: {problem}");
    }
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
    if let Some(ctx) = &app.window {
        app.tongue.share(ctx);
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

/// The host the frame gave the window of `ui`, with its catalogs and how its language writes numbers and dates. `None` in views
/// without an app. craft installs no host in the context, so `Host::try_of` finds none.
pub fn host_of(ui: &Ui) -> Option<Arc<Host>> {
    let env = Env::of(ui);
    env.view().host().cloned()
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
    /// The last text [`Self::of_command_whole`] was asked for, and its answer: the status line asks in every frame.
    last: Mutex<Option<(String, Option<String>)>>,
    /// The way back to English.
    back: OnceLock<Back>,
}

/// The catalogs of a language read backwards.
struct Back {
    /// The English of each translation.
    words: HashMap<String, Vec<String>>,
    /// The templates, from the translation to the English.
    templates: Option<(I18n, Lang)>,
}

/// craft's test language has no catalog: it puts these around every text.
const TEST_MARKS: [char; 2] = ['⟦', '⟧'];

/// The name of the place in a context where its [`Tongue`] is.
const IN_CONTEXT: &str = "glyphcraft tongue";

/// How many messages are kept; the next one starts over.
const KEPT: usize = 2048;

/// How deep a message is taken apart: a reason in a reason, a list in a line.
const DEPTH: usize = 6;

/// The longest message that is translated, in bytes. A longer one shows in English.
const MAX_MESSAGE: usize = 64 << 10;

/// A message that takes as many lookups shows in English: each piece is compared with every template of the catalogs.
const PIECES: usize = 400;

/// Stand around a value while the message it goes into is filled: craft takes marks of direction off the values.
const VALUE: [char; 2] = ['\u{F8F0}', '\u{F8F1}'];

/// What the value of a placeholder in a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// It stays as it is: a name out of the font, a path, a tag, a value.
    Kept,
    /// A name the app gives something.
    Name,
    /// The title of a dialog or the label of a command, or a name somebody gave: only one of ours is translated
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
    ("{title}: choose a file for {label} first", "label", ValueKind::Name),
    ("`{key}`: {label} is required", "label", ValueKind::Name),
    ("While closed, {label} takes the value of {what}", "label", ValueKind::Name),
    ("Same as {label}", "label", ValueKind::Name),
    ("Font, {label}: {old} → {new}", "label", ValueKind::Name),
    ("Font, {label}: {old} → {new}", "old", ValueKind::Word(NO_TEXT)),
    ("Font, {label}: {old} → {new}", "new", ValueKind::Word(NO_TEXT)),
    ("{target}, {label}: {old} → {new}", "label", ValueKind::Name),
    ("{target}, {label}: {old} → {new}", "old", ValueKind::Word(NO_TEXT)),
    ("{target}, {label}: {old} → {new}", "new", ValueKind::Word(NO_TEXT)),
    ("nothing to {list}", "list", ValueKind::Word(&["undo", "redo"])),
    ("only {n} {list} step is kept, not {n2}", "list", ValueKind::Word(&["undo", "redo"])),
    ("only {n} {list} steps are kept, not {n2}", "list", ValueKind::Word(&["undo", "redo"])),
];

/// What a clean-up dialog writes for a value of the font that is no text.
const NO_TEXT: &[&str] = &["none", "yes", "no"];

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

    /// The language of the windows of `ctx`: what [`follow`] shared, and English for views without an app.
    pub fn of_ctx(ctx: &Context) -> Arc<Tongue> {
        ctx.data_mut(|d| Arc::clone(d.get_temp_mut_or_default::<Arc<Tongue>>(egui::Id::unique(IN_CONTEXT))))
    }

    /// Has the views of `ctx` draw with this one, so that it knows what they drew ([`Self::english_of`]).
    fn share(self: &Arc<Self>, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(IN_CONTEXT), Arc::clone(self)));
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
        let shown = self.speaks.as_ref().and_then(|(i18n, lang)| name_in(i18n, *lang, id, english));
        shown.unwrap_or(Cow::Borrowed(english))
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
        let work = Work { i18n, lang: *lang, left: Cell::new(PIECES) };
        // A message with more parts than that shows as a whole in English, not half of it.
        let shown = work.translated(&english.replace(VALUE, ""), Whose::Ours, DEPTH).filter(|_| work.left.get() > 0);
        let shown = match shown {
            Some(shown) => isolated(&shown, i18n.rtl(*lang)),
            None => english.to_owned(),
        };
        if said.len() >= KEPT {
            said.clear();
        }
        said.insert(english.to_owned(), Arc::from(shown.as_str()));
        Cow::Owned(shown)
    }

    /// `english`, which starts with the name `command` and a colon, by a row for all of it. The row has the name there
    /// (`Paste: the clipboard holds no text`) or a placeholder that takes it (`{title}: done`), which then shows as `name`,
    /// whatever its kind: the caller knows that the name is the app's. `None` where there is no such row.
    pub fn of_command_whole(&self, command: &str, name: &str, english: &str) -> Option<String> {
        let (i18n, lang) = self.speaks.as_ref()?;
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((text, shown)) = &*last
            && text == english
        {
            return shown.clone();
        }
        let work = Work { i18n, lang: *lang, left: Cell::new(PIECES) };
        let head = Some((command, name));
        let shown = if english.len() > MAX_MESSAGE { None } else { work.by_row(&english.replace(VALUE, ""), Whose::Ours, head, DEPTH) };
        let shown = shown.filter(|_| work.left.get() > 0).map(|shown| isolated(&shown, i18n.rtl(*lang)));
        *last = Some((english.to_owned(), shown.clone()));
        shown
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
        if *lang == Lang::PSEUDO {
            return if shown.contains(TEST_MARKS) { vec![shown.replace(TEST_MARKS, "")] } else { Vec::new() };
        }
        let back = &self.back.get_or_init(|| backwards(i18n.code(*lang))).words;
        let mut english = back.get(shown).cloned().unwrap_or_default();
        if let Some(bare) = shown.strip_suffix('…') {
            english.extend(back.get(bare).into_iter().flatten().map(|text| format!("{text}…")));
        } else {
            // Some languages have a space before the "…" (`name_in`).
            let long = ["…", " …", "\u{a0}…", "\u{202f}…"].into_iter().filter_map(|end| back.get(&format!("{shown}{end}")));
            english.extend(long.flatten().map(|text| text.trim_end_matches('…').to_owned()));
        }
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        english.extend(said.iter().filter(|(_, as_shown)| as_shown.as_ref() == shown).map(|(text, _)| text.clone()));
        english
    }

    /// The English of `shown`, the name of a control, for its `Id`. A name with values in it (`Stem of {letter}`) is read back
    /// through its template, and the values stay as they are. `shown` itself where the catalogs do not have it.
    pub fn key_of(&self, shown: &str) -> String {
        if let Some(english) = self.english_of(shown).into_iter().min() {
            return english;
        }
        let templates = self.back.get().and_then(|back| back.templates.as_ref());
        let read = templates.map(|(i18n, lang)| i18n.message_with(*lang, shown, &|_, _, value| Some(value.to_owned())));
        read.unwrap_or_else(|| shown.to_owned())
    }
}

/// The name `english` of the command `id`, or with no `id` of another thing of the app, in `lang`. `None` where the
/// catalogs have no row for it. One row serves a name with and without a "…".
fn name_in<'a>(i18n: &'a I18n, lang: Lang, id: &str, english: &'a str) -> Option<Cow<'a, str>> {
    // The row of the whole name first: a shared catalog has some with their "…".
    let whole = if id.is_empty() { i18n.t(lang, english) } else { i18n.tid(lang, id, english) };
    if whole != english {
        return Some(Cow::Borrowed(whole));
    }
    if let Some(bare) = english.strip_suffix('…') {
        let shown = i18n.t(lang, bare);
        return (shown != bare).then(|| Cow::Owned(format!("{shown}…")));
    }
    let long = format!("{english}…");
    let shown = i18n.t(lang, &long);
    (shown != long).then(|| Cow::Owned(shown.trim_end_matches('…').trim_end().to_owned()))
}

/// Whose words a text is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// The app's: the name of a command or another thing of the app may stand for the whole of it.
    Ours,
    /// Nobody knows, as in a message taken apart at its colon or its commas: `Bold` may be the name of a style or a word of
    /// the app. Only the rows of messages count, and of those not the ones that are a name of the app too. One that catches a
    /// name needs two words of its own ([`own_words`]): `Add {name}` fits a file called `Add on.json` too.
    Unknown,
}

/// The work on one message.
struct Work<'a> {
    i18n: &'a I18n,
    lang: Lang,
    /// How many more pieces it may look up.
    left: Cell<usize>,
}

impl Work<'_> {
    /// `text` in the language, its values between the marks [`VALUE`]; `None` where the catalogs have nothing for any part
    /// of it.
    fn translated(&self, text: &str, whose: Whose, depth: usize) -> Option<String> {
        let depth = depth.checked_sub(1)?;
        self.left.set(self.left.get().checked_sub(1)?);
        if let Some(shown) = self.by_row(text, whose, None, depth) {
            return Some(shown);
        }
        if text.contains('\n') {
            return self.parts(text, "\n", depth);
        }
        if let Some(shown) = self.parts(text, "; ", depth) {
            return Some(shown);
        }
        let (head, why) = text.split_once(": ")?;
        let (command, reason) = (self.translated(head, Whose::Unknown, depth), self.translated(why, Whose::Unknown, depth));
        if command.is_none() && reason.is_none() {
            return None;
        }
        let args = [("command", command.as_deref().unwrap_or(head)), ("why", reason.as_deref().unwrap_or(why))];
        Some(craft::i18n::fmt_plain(self.i18n.t(self.lang, OF_COMMAND), &args))
    }

    /// `text` by one row for all of it. With a `head`, a name in front of the first colon and how it shows, the English of
    /// the row starts with that name, or with a placeholder that caught the name and nothing more.
    fn by_row(&self, text: &str, whose: Whose, head: Option<(&str, &str)>, depth: usize) -> Option<String> {
        let (i18n, lang) = (self.i18n, self.lang);
        let name = name_in(i18n, lang, "", text);
        if whose == Whose::Unknown && name.is_some() {
            return None;
        }
        if let Some(shown) = i18n.message_exact(lang, text).or_else(|| name.map(Cow::into_owned)) {
            return Some(shown);
        }
        // A value that is a sentence, where a name belongs, comes of a template that fits by chance.
        let wrong = Cell::new(false);
        let value = |found: &MessageMatch<'_>, key: &str, value: &str| {
            if let Some((command, name)) = head {
                let first =
                    |key: &str| found.english.strip_prefix('{').and_then(|rest| rest.strip_prefix(key)).is_some_and(|rest| rest.starts_with("}: "));
                if first(key) && value == command {
                    return Some(format!("{}{name}{}", VALUE[0], VALUE[1]));
                }
                let there = found.english.strip_prefix(command).is_some_and(|rest| rest.starts_with(": "));
                let fits = there || found.captures.iter().any(|&(key, value)| first(key) && value == command);
                wrong.set(wrong.get() || !fits);
            }
            let kind = kind(found.english, key);
            // `step {step}: {why}`, but not `Add {name}`: a file can be called Add 2.
            let alone = found.captures.len() < 2;
            let is_digits = !alone && value.bytes().all(|b| b.is_ascii_digit());
            let is_name = !is_digits && matches!(kind, ValueKind::Kept | ValueKind::Name | ValueKind::Title);
            wrong.set(wrong.get() || (whose == Whose::Unknown && is_name && own_words(found.english) < 2));
            let shown = match kind {
                ValueKind::Kept => {
                    wrong.set(wrong.get() || value.contains(": ") || value.contains("; "));
                    None
                }
                ValueKind::Name | ValueKind::Message => self.translated(value, Whose::Ours, depth),
                ValueKind::Title => plain_text::is_ours(value).then(|| self.translated(value, Whose::Ours, depth)).flatten(),
                ValueKind::Word(ours) => ours.contains(&value).then(|| self.translated(value, Whose::Ours, depth)).flatten(),
                ValueKind::Number => number(i18n, value).or_else(|| {
                    // `layer at {at}: {n}` has a note there.
                    if found.english.ends_with(&format!(": {{{key}}}")) {
                        return self.translated(value, Whose::Ours, depth);
                    }
                    // `Clean Up {count}` is no template for a layer called Clean Up Stems. The engine has `2 links` and quoted keys in
                    // such places too.
                    let is_count = value.trim_start_matches(['-', '−', '+']).starts_with(|c: char| c.is_ascii_digit());
                    let fits = value.starts_with('`') || (is_count && !(alone && value.contains(char::is_alphabetic)));
                    wrong.set(wrong.get() || !fits || value.contains(": "));
                    None
                }),
                ValueKind::List => self.parts(value, if value.contains("; ") { "; " } else { ", " }, depth),
            };
            Some(format!("{}{}{}", VALUE[0], shown.as_deref().unwrap_or(value), VALUE[1]))
        };
        let shown = i18n.message_with(lang, text, &value);
        // The marks around the values are no translation.
        (shown.replace(VALUE, "") != text && !wrong.get()).then_some(shown)
    }

    /// The parts of `text` that `between` joins, each translated; `None` when it has one part, or the catalogs have nothing for any
    /// of them.
    fn parts(&self, text: &str, between: &str, depth: usize) -> Option<String> {
        // A list may have one entry.
        if between != ", " && !text.contains(between) {
            return None;
        }
        let found: Vec<Option<String>> = text.split(between).map(|part| self.translated(part, Whose::Unknown, depth)).collect();
        if found.iter().all(Option::is_none) {
            return None;
        }
        let shown: Vec<&str> = found.iter().zip(text.split(between)).map(|(shown, part)| shown.as_deref().unwrap_or(part)).collect();
        Some(shown.join(between))
    }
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

/// The language whose texts show where the region `code` has none: `pt` for `pt-br`, `zh-hant` for `zh-hant-hk`. As in craft, a
/// script has none.
fn parent(code: &str) -> Option<&str> {
    let (parent, region) = code.rsplit_once('-')?;
    let letters = region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic());
    (letters || region.len() == 3 && region.bytes().all(|b| b.is_ascii_digit())).then_some(parent)
}

/// The catalogs of `code` and of its [`parent`], embedded or given, from the translation to the English.
fn backwards(code: &str) -> Back {
    let mut back: HashMap<String, Vec<String>> = HashMap::new();
    let extra = EXTRA.lock().unwrap_or_else(PoisonError::into_inner);
    // The row for one command has its id in place of the English. It counts where no other row has its translation.
    let mut of_one = Vec::new();
    let mut templates = String::new();
    // What the region says itself, the texts of its language do not show for.
    let mut own = HashSet::new();
    for of in std::iter::once(code).chain(parent(code)) {
        let forms = craft::i18n::plural_forms(of);
        let given = extra.iter().filter(|e| e.code == of).map(|e| e.text.as_str());
        let embedded = CRAFT_I18N.iter().filter(|(code, ..)| *code == of).flat_map(|(_, shared, app)| [*shared, *app]);
        let mut rows: Vec<_> = embedded.chain(given).flat_map(|text| craft::i18n::catalog::parse(text, forms).0).collect();
        rows.retain(|row| !own.contains(&(row.context.clone(), row.source.clone())));
        own.extend(rows.iter().map(|row| (row.context.clone(), row.source.clone())));
        for row in rows {
            if row.context.starts_with("@id") {
                let label = plain_text::label_of(&row.source).map(|label| names::label(&row.source, label).into_owned());
                of_one.extend(label.map(|label| (row.translation, label)));
            } else if !row.context.contains("plural") {
                // A template without words of its own would fit a name out of the font.
                if row.source.contains('{') && own_words(&row.translation) > 0 {
                    let [shown, english] = [&row.translation, &row.source].map(|text| craft::i18n::catalog::escape(text));
                    templates.push_str(&format!("@msg\t{shown}\t{english}\n"));
                }
                let english = back.entry(row.translation).or_default();
                if !english.contains(&row.source) {
                    english.push(row.source);
                }
            }
        }
    }
    for (shown, english) in of_one {
        back.entry(shown).or_insert_with(|| vec![english]);
    }
    let (i18n, _) = I18n::from_owned([(code.to_owned(), String::new(), templates)], &[code]);
    let lang = i18n.from_code(code);
    Back { words: back, templates: lang.map(|lang| (i18n, lang)) }
}

/// The catalogs of the command line, kept to be read backwards.
static EXTRA: Mutex<Vec<Extra>> = Mutex::new(Vec::new());

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod leaks_tests;
