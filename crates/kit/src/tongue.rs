//! The language of the window (docs/decisions/0011-interface-languages.md). Everything that is kept is English; a text is looked up
//! where it is drawn, so a change of the language shows in the next frame of every window.
//!
//! | What | How |
//! |---|---|
//! | a text of the app, given to a control of the kit | `button(ui, "Cancel")`: a literal is a [`Label`] that is looked up |
//! | a name out of the font, given to a control | `menu_row(ui, own(&name), true)`: it stays as it is |
//! | a text of the app that a part draws itself | `t("Cancel")` |
//! | one with values in it | `fill!("Delete {name}", name)` |
//! | one with a count | `count!(n, "{n} glyph added", "{n} glyphs added")` |
//! | a name of the app that is known only while it runs, such as the label of a setting | [`ours`] |
//! | a message that was kept in English | [`told`] |

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use glyphcraft_i18n::plain_text;
pub use glyphcraft_i18n::tongue::{Extra, SETTING, SYSTEM, Tongue, catalogs, chosen, languages, write_numbers};

/// The language that shows, and the texts it was asked for.
#[derive(Default)]
struct Now {
    tongue: Tongue,
    /// Empty in English.
    names: RefCell<HashMap<&'static str, &'static str>>,
}

thread_local! {
    static NOW: RefCell<Rc<Now>> = RefCell::default();
}

thread_local! {
    static OFFERED: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Keeps the languages the app has, by code and name, for the list in Settings.
pub fn offer(languages: Vec<(String, String)>) {
    OFFERED.set(languages);
}

/// The languages the app has: the code of each, and its name in itself.
pub fn offered() -> Vec<(String, String)> {
    OFFERED.with_borrow(Clone::clone)
}

/// Draws in the language of `tongue` from now on. The shell calls it before a frame.
pub fn set(tongue: Tongue) {
    NOW.set(Rc::new(Now { tongue, names: RefCell::default() }));
}

fn now() -> Rc<Now> {
    NOW.with_borrow(Rc::clone)
}

/// Does something with the [`Tongue`] of the window.
pub fn with<R>(what: impl FnOnce(&Tongue) -> R) -> R {
    what(&now().tongue)
}

/// `text` for as long as the program runs. There are no more of them than rows in the catalogs.
fn kept(text: &str) -> &'static str {
    static KEPT: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_default();
    if let Some(text) = kept.get(text) {
        return text;
    }
    let text: &'static str = Box::leak(text.to_owned().into_boxed_str());
    kept.insert(text);
    text
}

/// A text of the app in the language of the window.
pub fn t(english: &'static str) -> &'static str {
    let now = now();
    if now.tongue.is_english() {
        return english;
    }
    if let Some(shown) = now.names.borrow().get(english) {
        return shown;
    }
    let shown = now.tongue.name(english);
    let shown = if *shown == *english { english } else { kept(&shown) };
    now.names.borrow_mut().insert(english, shown);
    shown
}

/// A message that was kept in English, such as why the engine refused something, in the language of the window.
pub fn told(english: &str) -> String {
    with(|tongue| plain_text::told(tongue, english))
}

/// The same for what takes a [`Label`], such as the title of a question.
pub fn told_as(english: &str) -> Label<'static> {
    Label { english: Cow::Owned(english.to_owned()), shown: Cow::Owned(told(english)) }
}

/// What a control shows and what it is known by: its English, which stays the same when the language changes. Make it where it is
/// drawn and don't keep it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label<'a> {
    english: Cow<'a, str>,
    shown: Cow<'a, str>,
}

impl<'a> Label<'a> {
    pub fn shown(&self) -> &str {
        &self.shown
    }

    pub fn english(&self) -> &str {
        &self.english
    }

    /// The same for longer than what it was made of.
    pub fn whole(self) -> Label<'static> {
        Label { english: Cow::Owned(self.english.into_owned()), shown: Cow::Owned(self.shown.into_owned()) }
    }
}

impl std::ops::Deref for Label<'_> {
    type Target = str;

    fn deref(&self) -> &str {
        &self.shown
    }
}

impl fmt::Display for Label<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown)
    }
}

/// A `&'static str` is a text of the app. What was read, typed or put together is none: give it with [`own`] or `fill!`.
impl From<&'static str> for Label<'_> {
    fn from(english: &'static str) -> Self {
        Label { english: Cow::Borrowed(english), shown: Cow::Borrowed(t(english)) }
    }
}

impl<'a> From<&'a Label<'_>> for Label<'a> {
    fn from(label: &'a Label<'_>) -> Self {
        Label { english: Cow::Borrowed(&label.english), shown: Cow::Borrowed(&label.shown) }
    }
}

/// A text that no language changes: a name out of the font, a number, a path, what somebody typed.
pub fn own<'a>(text: impl Into<Cow<'a, str>>) -> Label<'a> {
    let text = text.into();
    Label { english: text.clone(), shown: text }
}

/// A text whose kind nobody has looked at yet: it shows as it is.
pub fn unsorted<'a>(text: impl Into<Cow<'a, str>>) -> Label<'a> {
    own(text)
}

/// Several of them.
pub fn all_unsorted<S: AsRef<str>>(texts: &[S]) -> Vec<Label<'_>> {
    texts.iter().map(|text| unsorted(text.as_ref())).collect()
}

/// Several names out of the font.
pub fn all_own<S: AsRef<str>>(texts: &[S]) -> Vec<Label<'_>> {
    texts.iter().map(|text| own(text.as_ref())).collect()
}

/// A name of the app that is known only while it runs, as the label of a setting.
pub fn ours<'a>(english: impl Into<Cow<'a, str>>) -> Label<'a> {
    let english = english.into();
    let shown = with(|tongue| tongue.name(&english).into_owned());
    Label { shown: Cow::Owned(shown), english }
}

/// What can stand in the place of a `{name}` in a text: how it reads in English, and in the language of the window.
pub trait Value {
    fn english(&self) -> Cow<'_, str>;

    fn shown(&self) -> Cow<'_, str> {
        self.english()
    }
}

impl<V: Value + ?Sized> Value for &V {
    fn english(&self) -> Cow<'_, str> {
        (**self).english()
    }

    fn shown(&self) -> Cow<'_, str> {
        (**self).shown()
    }
}

/// A name out of the font, a path, a number that is written already.
impl Value for str {
    fn english(&self) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl Value for String {
    fn english(&self) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl Value for Cow<'_, str> {
    fn english(&self) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl Value for char {
    fn english(&self) -> Cow<'_, str> {
        Cow::Owned(self.to_string())
    }
}

impl Value for Label<'_> {
    fn english(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.english)
    }

    fn shown(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.shown)
    }
}

/// A number with a fraction is a measure of the font: it is written as in a field, the same in every language.
impl Value for f64 {
    fn english(&self) -> Cow<'_, str> {
        Cow::Owned(self.to_string())
    }
}

/// Whole numbers show as the region writes them.
macro_rules! whole_numbers {
    ($($kind:ty),*) => {$(
        impl Value for $kind {
            fn english(&self) -> Cow<'_, str> {
                Cow::Owned(self.to_string())
            }

            fn shown(&self) -> Cow<'_, str> {
                let number = usize::try_from(*self).ok().map(|number| with(|tongue| tongue.count(number)));
                number.map_or_else(|| self.english(), Cow::Owned)
            }
        }
    )*};
}

whole_numbers!(usize, u64, u32, u16, u8, i64, i32);

/// For `fill!`.
pub fn filled(english: &'static str, values: &[(&str, &dyn Value)]) -> Label<'static> {
    let in_english = with_values(english, values, |value| value.english());
    if with(Tongue::is_english) {
        return Label { shown: Cow::Owned(in_english.clone()), english: Cow::Owned(in_english) };
    }
    let shown: Vec<(&str, Cow<'_, str>)> = values.iter().map(|(name, value)| (*name, value.shown())).collect();
    let shown: Vec<(&str, &str)> = shown.iter().map(|(name, value)| (*name, &**value)).collect();
    Label { english: Cow::Owned(in_english), shown: Cow::Owned(craft::i18n::fmt(t(english), &shown)) }
}

/// For `count!`.
pub fn counted(n: usize, one: &'static str, many: &'static str, values: &[(&str, &dyn Value)]) -> Label<'static> {
    let english = with_values(if n == 1 { one } else { many }, values, |value| value.english());
    let english = craft::i18n::fmt_plain(&english, &[("n", &n.to_string())]);
    let shown = with(|tongue| tongue.counted(n, one, many));
    let Some(shown) = shown else { return Label { shown: Cow::Owned(english.clone()), english: Cow::Owned(english) } };
    let values: Vec<(&str, Cow<'_, str>)> = values.iter().map(|(name, value)| (*name, value.shown())).collect();
    let values: Vec<(&str, &str)> = values.iter().map(|(name, value)| (*name, &**value)).collect();
    Label { english: Cow::Owned(english), shown: Cow::Owned(craft::i18n::fmt(&shown, &values)) }
}

fn with_values(text: &str, values: &[(&str, &dyn Value)], read: impl for<'v> Fn(&'v dyn Value) -> Cow<'v, str>) -> String {
    let values: Vec<(&str, Cow<'_, str>)> = values.iter().map(|(name, value)| (*name, read(*value))).collect();
    let values: Vec<(&str, &str)> = values.iter().map(|(name, value)| (*name, &**value)).collect();
    craft::i18n::fmt_plain(text, &values)
}

/// A text of the app with values in it, as a [`Label`](crate::tongue::Label): `fill!("Delete {name}", name)`, or
/// `fill!("{a} of {all}", a = here, all = rows.len())`. A value that is a text of the app itself is given as `t("…")`. `cargo
/// xtask i18n-report` reads the text, so it is a literal.
#[macro_export]
macro_rules! fill {
    ($text:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::tongue::filled($text, &[$((stringify!($name), $crate::fill!(@ $name $($value)?))),*])
    };
    (@ $name:ident) => { &$name as &dyn $crate::tongue::Value };
    (@ $name:ident $value:expr) => { &$value as &dyn $crate::tongue::Value };
}

/// A text about `n` things, `{n}` in it, with its English singular and plural; further values as in [`fill!`]. The catalogs have as many
/// forms as a language needs.
#[macro_export]
macro_rules! count {
    ($n:expr, $one:literal, $many:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::tongue::counted($n, $one, $many, &[$((stringify!($name), $crate::fill!(@ $name $($value)?))),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speak(rows: &str) {
        let i18n = std::sync::Arc::new(catalogs(vec![Extra { code: "de".into(), text: rows.into() }]));
        let lang = i18n.from_code("de").unwrap();
        set(Tongue::of(i18n, lang));
    }

    /// A style called Bold keeps its name where the app has a word Bold; a control is known by its English in every language.
    #[test]
    fn a_name_of_the_font_is_never_translated() {
        speak("\tBold\tFett\n\tDelete {name}\t{name} löschen\n@plural\t{n} glyph|{n} glyphs\t{n} Glyphe|{n} Glyphen\n");
        let of_app: Label<'_> = "Bold".into();
        assert_eq!((of_app.shown(), of_app.english()), ("Fett", "Bold"));
        assert_eq!(own("Bold").shown(), "Bold");
        let name = "Bold".to_owned();
        let filled = crate::fill!("Delete {name}", name);
        assert_eq!((filled.shown(), filled.english()), ("Bold löschen", "Delete Bold"));
        let counts = [1, 2].map(|n| crate::count!(n, "{n} glyph", "{n} glyphs").shown().to_owned());
        assert_eq!(counts, ["1 Glyphe", "2 Glyphen"]);
        set(Tongue::default());
        assert_eq!(crate::count!(1, "{n} glyph", "{n} glyphs").shown(), "1 glyph");
    }
}
