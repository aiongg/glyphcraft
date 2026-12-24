//! Real words to look at letters in: the word lists of the settings (`glyphcraft_engine::word_lists`), which of them a
//! place uses, and the words that hold what one looks at.
//!
//! A place keeps one [`Words`], draws [`Words::picker`] in its options, asks [`Words::holding`] for a letter or a pair
//! and [`Words::text`] for words to read, and saves [`Words::choice`].

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::settings::UserSettings;
use glyphcraft_engine::word_lists::{ENGLISH, WordList, lists};
use serde_json::json;

use super::doc::Doc;
use super::order::Order;
use crate::places::{PlaceCx, kit};

/// The choice that takes the words from the languages the font can set.
pub const AUTOMATIC: &str = "auto";
/// The entry of the picker that opens the lists.
const EDIT: &str = "edit";
/// Most words given for a letter or a pair.
const GIVEN: usize = 24;
/// Most words of a list looked at for a letter or a pair.
const LOOKED_AT: usize = 400;
/// Most characters one looks for at once.
const MAX_LETTERS: usize = 8;
/// Longest id of a list taken from a saved window.
const MAX_ID: usize = 64;
/// The width of the picker, in points.
pub const PICKER: f32 = 190.0;

craft::ui::words! {
    /// The words of the picker.
    pub struct PickerWords {
        name: "glyphcraftWords.name" = "Words";
        closed: "glyphcraftWords.closed" = "Words: {list}";
        automatic: "glyphcraftWords.automatic" = "Automatic";
        edit: "glyphcraftWords.edit" = "Edit Lists…";
    }
}

/// The lists as the font can set them.
struct Read {
    /// What they were read from: the settings' revision and the letters of the font.
    settings: u64,
    order: Rc<Order>,
    /// The lists one can choose from, each with the words the font can set.
    lists: Vec<WordList>,
    /// The places in `lists` that Automatic takes words from: English, then the languages the font sets most of.
    automatic: Vec<usize>,
}

/// Which words a place shows, and the last ones it asked for.
#[derive(Default)]
pub struct Words {
    choice: Option<String>,
    read: Option<Read>,
    found: HashMap<String, Rc<Vec<String>>>,
    text: Option<Rc<Vec<String>>>,
}

/// Whether the font has every letter of `word`.
fn sets(doc: &Doc, word: &str) -> bool {
    word.chars().all(|c| doc.letter(c).is_some())
}

impl Words {
    /// The id of the chosen list, or [`AUTOMATIC`]: what a place saves.
    pub fn choice(&self) -> &str {
        self.choice.as_deref().unwrap_or(AUTOMATIC)
    }

    /// Takes the id of a list, or [`AUTOMATIC`]. A list that is gone counts as [`AUTOMATIC`].
    pub fn choose(&mut self, id: &str) {
        self.choice = Some(id).filter(|id| *id != AUTOMATIC && id.len() <= MAX_ID).map(str::to_string);
        self.found.clear();
        self.text = None;
    }

    /// Reads the lists again when they, or the letters of the font, changed.
    fn refresh(&mut self, settings: &UserSettings, doc: &Doc) {
        if self.read.as_ref().is_some_and(|r| r.settings == settings.revision() && Rc::ptr_eq(&r.order, &doc.order)) {
            return;
        }
        self.found.clear();
        self.text = None;
        let mut lists = lists(settings);
        // How many of a thousand words the font sets.
        let mut shares = Vec::with_capacity(lists.len());
        for list in &mut lists {
            let all = list.words.len().max(1);
            list.words.retain(|word| sets(doc, word));
            shares.push(list.words.len().saturating_mul(1000) / all);
        }
        let mut ranked: Vec<(usize, bool, usize)> = lists
            .iter()
            .zip(&shares)
            .enumerate()
            .map(|(at, (list, share))| (at, list.id == ENGLISH, *share))
            .filter(|(_, _, share)| *share > 0)
            .collect();
        ranked.sort_by_key(|(at, english, share)| (!*english, std::cmp::Reverse(*share), *at));
        let automatic = ranked.into_iter().map(|(at, _, _)| at).collect();
        self.read = Some(Read { settings: settings.revision(), order: Rc::clone(&doc.order), lists, automatic });
    }

    /// The chosen list; `None` for Automatic.
    fn chosen(&self) -> Option<&WordList> {
        let id = self.choice.as_deref()?;
        self.read.as_ref()?.lists.iter().find(|list| list.id == id)
    }

    /// Words of the chosen list that hold `letters`, one letter or a pair, as they are written: words with capitals for
    /// capitals, numbers for figures. The font can set each of them. Good words come first: short ones, with other
    /// letters beside it each time, and the letter at the start, inside and at the end. What no word holds stands
    /// between two plain letters.
    pub fn holding(&mut self, cx: &PlaceCx<'_>, letters: &str) -> Rc<Vec<String>> {
        self.look(cx.app.session.settings(), &cx.view.doc, letters)
    }

    fn look(&mut self, settings: &UserSettings, doc: &Doc, letters: &str) -> Rc<Vec<String>> {
        self.refresh(settings, doc);
        if let Some(found) = self.found.get(letters) {
            return Rc::clone(found);
        }
        let found = Rc::new(self.find(doc, letters));
        // One place looks at few letters between two changes of the font; a long walk starts anew.
        if self.found.len() > 256 {
            self.found.clear();
        }
        self.found.insert(letters.to_string(), Rc::clone(&found));
        found
    }

    fn find(&self, doc: &Doc, letters: &str) -> Vec<String> {
        if letters.is_empty() || letters.chars().count() > MAX_LETTERS {
            return Vec::new();
        }
        let mut words = Vec::new();
        if letters.chars().all(char::is_numeric) {
            words = numbers(letters);
        } else if let Some(list) = self.chosen() {
            words = best(forms(doc, list, letters), letters, GIVEN);
        } else if let Some(read) = &self.read {
            let mut lists: Vec<(usize, Vec<String>)> =
                read.automatic.iter().filter_map(|at| read.lists.get(*at)).map(|list| forms(doc, list, letters)).enumerate().collect();
            // English first; then the language that uses the letters most.
            let english = read.automatic.first().and_then(|at| read.lists.get(*at)).is_some_and(|list| list.id == ENGLISH);
            lists.sort_by_key(|(at, words)| {
                let first = english && *at == 0;
                (std::cmp::Reverse(first), std::cmp::Reverse(words.len()), *at)
            });
            for (_, more) in lists {
                let room = GIVEN.saturating_sub(words.len());
                if room == 0 {
                    break;
                }
                let more = more.into_iter().filter(|word| !words.contains(word)).collect();
                words.extend(best(more, letters, room));
            }
        }
        words.retain(|word| sets(doc, word));
        if words.is_empty() {
            words = between(letters);
            words.retain(|word| sets(doc, word));
        }
        words
    }

    /// Words to read, in an order that mixes them: of the chosen list, or of the first language the font can set while
    /// none is chosen or the font sets no word of it.
    pub fn text(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<String>> {
        self.refresh(cx.app.session.settings(), &cx.view.doc);
        if let Some(text) = &self.text {
            return Rc::clone(text);
        }
        let automatic = || {
            let read = self.read.as_ref()?;
            read.automatic.first().and_then(|at| read.lists.get(*at))
        };
        let words = self.chosen().filter(|list| !list.words.is_empty()).or_else(automatic).map(|list| mixed(&list.words)).unwrap_or_default();
        let text = Rc::new(words);
        self.text = Some(Rc::clone(&text));
        text
    }

    /// The choice of the list, [`PICKER`] points wide: Automatic, the languages, the person's own lists, and the way to
    /// where one edits them. Returns whether another list was chosen.
    pub fn picker(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) -> bool {
        self.refresh(cx.app.session.settings(), &cx.view.doc);
        let words = Env::of(ui).words::<PickerWords>();
        let entry = |id: &str, name: &str| {
            let closed = words.closed.as_str().replace("{list}", name);
            Entry::new(id.to_string(), name.to_string()).closed_label(closed)
        };
        let mut entries = vec![entry(AUTOMATIC, words.automatic.as_str()), Entry::separator()];
        let now = self.chosen().map_or_else(|| AUTOMATIC.to_string(), |list| list.id.clone());
        let lists = self.read.as_ref().map(|read| read.lists.as_slice()).unwrap_or_default();
        // A language the font has no word of is no choice.
        let languages = lists.iter().filter(|list| list.built_in && (!list.words.is_empty() || list.id == now));
        entries.extend(languages.map(|list| entry(&list.id, &list.name)));
        if lists.iter().any(|list| !list.built_in) {
            entries.push(Entry::separator());
            entries.extend(lists.iter().filter(|list| !list.built_in).map(|list| entry(&list.id, &list.name)));
        }
        entries.push(Entry::separator());
        entries.push(Entry::new(EDIT.to_string(), words.edit.clone()));
        let Some(picked) = kit::pick(ui, words.name.as_str(), &now, &entries, PICKER) else { return false };
        if picked == EDIT {
            let mut at = json!({ "section": crate::dialogs::word_lists::SECTION });
            if let (Some(list), Some(at)) = (self.chosen(), at.as_object_mut()) {
                at.insert("list".into(), json!(list.id));
            }
            cx.fire(CommandRef::with_params("app.settings", at));
            return false;
        }
        self.choose(&picked);
        picked != now
    }
}

/// `word` in capitals, as `list`'s language writes them.
fn capitals(word: &str, list: &WordList) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars() {
        match (c, list.id.as_str()) {
            ('i', "tr") => out.push('İ'),
            // Greek capitals have no accent inside a word of capitals.
            ('ά', "el") => out.push('Α'),
            ('έ', "el") => out.push('Ε'),
            ('ή', "el") => out.push('Η'),
            ('ί', "el") => out.push('Ι'),
            ('ό', "el") => out.push('Ο'),
            ('ύ', "el") => out.push('Υ'),
            ('ώ', "el") => out.push('Ω'),
            ('ΐ', "el") => out.push('Ϊ'),
            ('ΰ', "el") => out.push('Ϋ'),
            _ => out.extend(c.to_uppercase()),
        }
    }
    out
}

/// `word` with a capital at its start.
fn capitalised(word: &str, list: &WordList) -> String {
    // Dutch writes both letters of ij large.
    let first = if list.id == "nl" && word.starts_with("ij") { 2 } else { word.chars().next().map_or(0, char::len_utf8) };
    match word.split_at_checked(first) {
        Some((first, rest)) => capitals(first, list) + rest,
        None => word.to_string(),
    }
}

/// The words of `list` that hold `letters`: as they stand in the list, with a capital at the start, or in capitals.
fn forms(doc: &Doc, list: &WordList, letters: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in &list.words {
        let form = if word.contains(letters) {
            word.clone()
        } else {
            let first = capitalised(word, list);
            if first.contains(letters) {
                first
            } else if letters.contains('ẞ') {
                capitals(&word.replace('ß', "ẞ"), list)
            } else {
                capitals(word, list)
            }
        };
        if form.contains(letters) && sets(doc, &form) && !out.contains(&form) {
            out.push(form);
            if out.len() >= LOOKED_AT {
                break;
            }
        }
    }
    out
}

/// Where the letters stand in a word.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum At {
    Start,
    Inside,
    End,
}

/// Where the letters stand, and the letters before and after them.
type Place = (At, Option<char>, Option<char>);

/// Every place where `letters` stand in `word`.
fn around(word: &str, letters: &str) -> Vec<Place> {
    word.match_indices(letters)
        .map(|(at, found)| {
            let before = word.get(..at).and_then(|s| s.chars().next_back());
            let after = word.get(at.saturating_add(found.len())..).and_then(|s| s.chars().next());
            let place = match (before, after) {
                (None, _) => At::Start,
                (_, None) => At::End,
                _ => At::Inside,
            };
            (place, before, after)
        })
        .collect()
}

/// The `room` best of `words`: each time the one that shows `letters` beside most new letters and where they stood least
/// so far, and of those the shortest.
fn best(words: Vec<String>, letters: &str, room: usize) -> Vec<String> {
    let mut left: Vec<(String, Vec<Place>)> = words
        .into_iter()
        .map(|word| {
            let around = around(&word, letters);
            (word, around)
        })
        .collect();
    let mut beside: HashSet<(bool, char)> = HashSet::new();
    let mut stood: HashMap<At, i64> = HashMap::new();
    let mut out = Vec::new();
    while out.len() < room {
        let cost = |(word, around): &(String, Vec<Place>)| {
            let new = |side: bool, c: &Option<char>| c.is_some_and(|c| !beside.contains(&(side, c)));
            let fresh = around.iter().map(|(_, before, after)| i64::from(new(false, before)) + i64::from(new(true, after))).max().unwrap_or(0);
            let often = around.iter().filter_map(|(at, _, _)| stood.get(at)).min().copied().unwrap_or(0);
            let long = i64::try_from(word.chars().count()).unwrap_or(i64::MAX / 2);
            long + 3 * often - 4 * fresh
        };
        let Some(next) = left.iter().enumerate().min_by_key(|(_, word)| cost(word)).map(|(at, _)| at) else { break };
        let (word, around) = left.remove(next);
        for (at, before, after) in around {
            *stood.entry(at).or_default() += 1;
            beside.extend(before.map(|c| (false, c)));
            beside.extend(after.map(|c| (true, c)));
        }
        out.push(word);
    }
    out
}

/// Numbers that hold the figures `n`.
fn numbers(n: &str) -> Vec<String> {
    let other = if n.starts_with('0') { '8' } else { '0' };
    let mut out = vec![format!("{n}{other}{n}"), format!("19{n}4"), format!("2{n}75"), format!("{n}{n}"), format!("3{n}6"), format!("1{n}1")];
    if n.chars().count() > 1 {
        out.insert(0, format!("{n}{other}"));
    }
    out
}

/// `letters` between plain ones, for what no word holds.
fn between(letters: &str) -> Vec<String> {
    let first = letters.chars().next();
    let [a, b] = if first.is_some_and(char::is_uppercase) { ["H", "O"] } else { ["n", "o"] };
    vec![format!("{a}{letters}{a}"), format!("{b}{letters}{b}"), format!("{a}{b}{a}{letters}{a}{b}{a}")]
}

/// `words` so that words with the same beginning do not stand beside each other: the lists are in the alphabet's order.
fn mixed(words: &[String]) -> Vec<String> {
    let step = words.len().isqrt().max(1);
    (0..step).flat_map(|from| words.iter().skip(from).step_by(step)).cloned().collect()
}

#[cfg(test)]
mod tests;
