//! The catalogs the build embeds, which of their languages shows, and the way from an English text of the app or the
//! engine to the one that is drawn.
//!
//! Everything below the drawing code stays English. A view asks a [`Tongue`] where it draws a text; the words of
//! `craft::ui::words!` come translated by themselves.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use craft::host::Host;
use craft::i18n::{Digits, Format, I18n, Lang, MessageMatch, Region, WordSet, Words};
use glyphcraft_engine::settings::UserSettings;

pub use crate::english::{EXCEPTIONS, KINDS, OF_COMMAND, ValueKind, kept, kind, own_words};
use crate::plain_text;

include!(concat!(env!("OUT_DIR"), "/craft_i18n.rs"));

/// The setting with the language of the window: [`SYSTEM`], or the code of a language.
pub const SETTING: &str = "user.language";

/// The language of the computer, where there is a catalog for it.
pub const SYSTEM: &str = "system";

/// The largest catalog file read beside them, in bytes.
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
pub fn write_numbers(i18n: &I18n, lang: Lang) {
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

/// The languages of `i18n` by code, each in its own name, so that a person who cannot read the one that shows still finds theirs.
pub fn languages(i18n: &I18n) -> Vec<(String, String)> {
    i18n.languages().into_iter().map(|lang| (i18n.code(lang).to_owned(), i18n.name(lang).to_owned())).collect()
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

impl Tongue {
    /// The language of `host`.
    pub fn new(host: &Host) -> Tongue {
        let speaks = host.i18n_shared().filter(|_| host.lang() != Lang::EN).map(|i18n| (Arc::clone(i18n), host.lang()));
        Tongue { speaks, words: host.words(), generation: Some(host.generation()), ..Tongue::default() }
    }

    /// The language `lang` of `i18n`, without a host.
    pub fn of(i18n: Arc<I18n>, lang: Lang) -> Tongue {
        if lang == Lang::EN {
            return Tongue::default();
        }
        let words = Words::from_i18n(Arc::clone(&i18n), lang);
        Tongue { generation: Some(words.generation()), speaks: Some((i18n, lang)), words, ..Tongue::default() }
    }

    /// Whether the window reads from the right.
    pub fn from_right(&self) -> bool {
        self.speaks.as_ref().is_some_and(|(i18n, lang)| i18n.rtl(*lang))
    }

    /// The code of the language.
    pub fn code(&self) -> &str {
        self.speaks.as_ref().map_or("en", |(i18n, lang)| i18n.code(*lang))
    }

    /// The form for `n` things of the text with the English `one` and `many`, its `{n}` filled; `None` in English.
    pub fn counted(&self, n: usize, one: &str, many: &str) -> Option<String> {
        self.speaks.as_ref().map(|(i18n, lang)| i18n.trn(*lang, n as u64, one, many))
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
    /// the app, and then it stays. Only the rows of messages count that are surely no name ([`Work::whole_message`]). One that
    /// catches a name needs two words of its own, too ([`own_words`]): `Add {name}` fits a file called `Add on.json`.
    Unknown,
    /// A line of a text: as [`Whose::Unknown`], but one word of its own is enough for a sentence with its full stop
    /// (`{letter} follows {names}.`).
    Line,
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
        // `glyph not in font: a.sc`: a row for all of it has to start with the message in front of the colon, where that is one.
        let head = text.split_once(": ").and_then(|(head, _)| Some((head, self.whole_message(head)?)));
        if let Some(shown) = self.by_row(text, whose, head.as_ref().map(|(head, shown)| (*head, shown.as_str())), depth) {
            return Some(shown);
        }
        if text.contains('\n') {
            return self.parts(text, "\n", Whose::Line, depth);
        }
        if let Some(shown) = self.parts(text, "; ", Whose::Unknown, depth) {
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

    /// `text` by its own row, where it is surely a message of the app and no name out of a font or of a file: it has two words
    /// of its own or more, and the app has no name that reads like it.
    fn whole_message(&self, text: &str) -> Option<String> {
        let sure = own_words(text) >= 2 && name_in(self.i18n, self.lang, "", text).is_none();
        sure.then(|| self.i18n.message_exact(self.lang, text)).flatten()
    }

    /// `text` by one row for all of it. With a `head`, a name in front of the first colon and how it shows, the English of
    /// the row starts with that name, or with a placeholder that caught the name and nothing more.
    fn by_row(&self, text: &str, whose: Whose, head: Option<(&str, &str)>, depth: usize) -> Option<String> {
        let (i18n, lang) = (self.i18n, self.lang);
        let name = name_in(i18n, lang, "", text);
        let exact = i18n.message_exact(lang, text);
        if whose != Whose::Ours && (name.is_some() || exact.is_some()) {
            return self.whole_message(text);
        }
        if let Some(shown) = exact.or_else(|| name.map(Cow::into_owned)) {
            return Some(shown);
        }
        // A value that is a sentence, where a name belongs, comes of a template that fits by chance.
        let wrong = Cell::new(false);
        let value = |found: &MessageMatch<'_>, key: &str, value: &str| {
            // Each line is a message of its own.
            wrong.set(wrong.get() || value.contains('\n'));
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
            let enough = if whose == Whose::Line && found.english.ends_with('.') { 1 } else { 2 };
            wrong.set(wrong.get() || (whose != Whose::Ours && is_name && own_words(found.english) < enough));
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
                        return self.translated(value, Whose::Unknown, depth);
                    }
                    // `Clean Up {count}` is no template for a layer called Clean Up Stems. The engine has `2 links` and quoted keys in
                    // such places too.
                    let is_count = value.trim_start_matches(['-', '−', '+']).starts_with(|c: char| c.is_ascii_digit());
                    let fits = value.starts_with('`') || (is_count && !(alone && value.contains(char::is_alphabetic)));
                    wrong.set(wrong.get() || !fits || value.contains(": "));
                    None
                }),
                ValueKind::List => self.parts(value, if value.contains("; ") { "; " } else { ", " }, Whose::Unknown, depth),
            };
            Some(format!("{}{}{}", VALUE[0], shown.as_deref().unwrap_or(value), VALUE[1]))
        };
        let shown = i18n.message_with(lang, text, &value);
        // The marks around the values are no translation.
        (shown.replace(VALUE, "") != text && !wrong.get()).then_some(shown)
    }

    /// The parts of `text` that `between` joins, each translated; `None` when it has one part, or the catalogs have nothing for any
    /// of them.
    fn parts(&self, text: &str, between: &str, whose: Whose, depth: usize) -> Option<String> {
        // A list may have one entry.
        if between != ", " && !text.contains(between) {
            return None;
        }
        let found: Vec<Option<String>> = text.split(between).map(|part| self.translated(part, whose, depth)).collect();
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
                of_one.extend(plain_text::label_of(&row.source).map(|label| (row.translation, label.to_owned())));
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
