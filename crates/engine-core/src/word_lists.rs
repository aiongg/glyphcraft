//! Word lists: ordinary words of each language, to look at letters in (Space, Kern, Proof; Settings › Word Lists).
//!
//! The built-in lists are the files of `data/words`, one per language: three lines `name:`, `own:` and `code:`, an
//! empty line, then the words. The settings keep only what the person changed (`words.lists`, [`Changes`]): words given
//! to a built-in list, built-in lists taken away, and lists of the person's own. So a built-in list that comes with a
//! later version shows beside them.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::settings::{Reserved, UserSettings};

/// Most lists of the person's own.
pub const MAX_OWN_LISTS: usize = 100;
/// Most words in one list.
pub const MAX_WORDS: usize = 5_000;
/// Longest word, in characters.
pub const MAX_WORD_CHARS: usize = 64;
/// Longest name of a list, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// The name of a list added without one.
pub const NEW_LIST: &str = "New List";

/// The files of the built-in lists, by the English name of the language.
const FILES: [&str; 31] = [
    include_str!("../data/words/bg.txt"),
    include_str!("../data/words/ca.txt"),
    include_str!("../data/words/hr.txt"),
    include_str!("../data/words/cs.txt"),
    include_str!("../data/words/da.txt"),
    include_str!("../data/words/nl.txt"),
    include_str!("../data/words/en.txt"),
    include_str!("../data/words/et.txt"),
    include_str!("../data/words/fi.txt"),
    include_str!("../data/words/fr.txt"),
    include_str!("../data/words/de.txt"),
    include_str!("../data/words/el.txt"),
    include_str!("../data/words/hu.txt"),
    include_str!("../data/words/is.txt"),
    include_str!("../data/words/it.txt"),
    include_str!("../data/words/lv.txt"),
    include_str!("../data/words/lt.txt"),
    include_str!("../data/words/no.txt"),
    include_str!("../data/words/pl.txt"),
    include_str!("../data/words/pt.txt"),
    include_str!("../data/words/ro.txt"),
    include_str!("../data/words/ru.txt"),
    include_str!("../data/words/sr.txt"),
    include_str!("../data/words/sk.txt"),
    include_str!("../data/words/sl.txt"),
    include_str!("../data/words/es.txt"),
    include_str!("../data/words/sv.txt"),
    include_str!("../data/words/nan-Latn-pehoeji.txt"),
    include_str!("../data/words/tr.txt"),
    include_str!("../data/words/uk.txt"),
    include_str!("../data/words/vi.txt"),
];

/// One list of words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordList {
    /// The language code of a built-in list; `own-1`, `own-2` … for the person's own.
    pub id: String,
    /// The English name of the language, or the name the person gave the list.
    pub name: String,
    /// The language's name in the language; empty for the person's own lists.
    pub own_name: String,
    pub words: Vec<String>,
    pub built_in: bool,
    /// The person gave this built-in list other words.
    pub changed: bool,
    /// The person took this built-in list away.
    pub removed: bool,
}

/// A list of the person's own, as the settings keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnList {
    pub id: String,
    pub name: String,
    pub words: Vec<String>,
}

/// What the person changed, as the settings keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    /// Other words for built-in lists, by id.
    pub words: BTreeMap<String, Vec<String>>,
    /// The ids of the built-in lists taken away.
    pub removed: Vec<String>,
    pub own: Vec<OwnList>,
    /// The ids of all lists in the order the person gave them; empty while they gave none. A list it lacks stands after them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
}

/// Most ids an order holds: every built-in list and every list of the person's own.
pub const MAX_ORDERED: usize = FILES.len() + MAX_OWN_LISTS;

/// Reads a file of `data/words`.
fn parse(file: &str) -> Option<WordList> {
    let mut lines = file.lines();
    let mut head = |key: &str| lines.next().and_then(|line| line.strip_prefix(key)).map(|value| value.trim().to_string());
    let name = head("name:")?;
    let own_name = head("own:")?;
    let id = head("code:")?;
    let words = lines.flat_map(str::split_whitespace).map(str::to_string).collect();
    Some(WordList { id, name, own_name, words, built_in: true, changed: false, removed: false })
}

/// The built-in lists as they come with the app.
pub fn built_in() -> &'static [WordList] {
    static LISTS: OnceLock<Vec<WordList>> = OnceLock::new();
    LISTS.get_or_init(|| FILES.iter().filter_map(|file| parse(file)).collect())
}

/// Whether `word` can stand in a list: no spaces, no control characters, not too long.
pub fn is_word(word: &str) -> bool {
    !word.is_empty() && word.chars().count() <= MAX_WORD_CHARS && !word.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether `name` can name a list.
pub fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= MAX_NAME_CHARS && !name.chars().any(char::is_control)
}

fn kept_words(words: &mut Vec<String>) {
    words.retain(|word| is_word(word));
    words.truncate(MAX_WORDS);
}

/// What the settings keep, within the limits; nothing while they hold something unreadable.
pub fn changes(settings: &UserSettings) -> Changes {
    let mut changes = settings.reserved::<Changes>(Reserved::WordLists).ok().flatten().unwrap_or_default();
    changes.words.values_mut().for_each(kept_words);
    changes.own.retain(|list| !list.id.is_empty() && is_name(&list.name));
    changes.own.truncate(MAX_OWN_LISTS);
    changes.own.iter_mut().for_each(|list| kept_words(&mut list.words));
    changes.order.truncate(MAX_ORDERED);
    changes
}

/// Every list with the person's changes: the built-in ones, also those taken away, then the person's own; in the order
/// the person gave them, if they did.
pub fn all(settings: &UserSettings) -> Vec<WordList> {
    let mut changes = changes(settings);
    let mut lists: Vec<WordList> = built_in()
        .iter()
        .map(|list| {
            let words = changes.words.remove(&list.id);
            WordList {
                changed: words.is_some(),
                removed: changes.removed.contains(&list.id),
                words: words.unwrap_or_else(|| list.words.clone()),
                id: list.id.clone(),
                name: list.name.clone(),
                own_name: list.own_name.clone(),
                built_in: true,
            }
        })
        .collect();
    lists.extend(changes.own.into_iter().map(|own| WordList { id: own.id, name: own.name, words: own.words, ..WordList::default() }));
    if !changes.order.is_empty() {
        let places: BTreeMap<&str, usize> = changes.order.iter().enumerate().map(|(at, id)| (id.as_str(), at)).collect();
        lists.sort_by_key(|list| places.get(list.id.as_str()).copied().unwrap_or(usize::MAX));
    }
    lists
}

/// The lists to choose from: [`all`] without those taken away.
pub fn lists(settings: &UserSettings) -> Vec<WordList> {
    let mut lists = all(settings);
    lists.retain(|list| !list.removed);
    lists
}
