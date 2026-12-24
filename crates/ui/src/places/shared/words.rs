//! Real words to look at letters in: the word lists of the settings (`glyphcraft_engine::word_lists`), which of them a
//! place uses, and the words that hold what one looks at.
//!
//! A place keeps one [`Words`], draws [`Words::picker`] in its options, asks [`Words::holding`] for a letter or a pair,
//! [`Words::text`] or [`Words::text_with`] for words to read and [`Words::drawn`] for those in drawn letters, and saves
//! [`Words::choice`]. Where a person can type a text of their own, [`Words::first`] stands until they do.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::settings::UserSettings;
use glyphcraft_engine::word_lists::{WordList, lists};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::doc::{Doc, MAX_TEXT};
use super::language_list::key_of;
use super::order::Order;
use super::scripts::{is_drawn, is_joined_or_wide, main_of, plain_beside, plain_script_of, script_of, word_of};
use crate::places::proof::texts::story_in;
use crate::places::{PlaceCx, kit};

/// The choice that takes the words from the languages the font can set.
pub const AUTOMATIC: &str = "auto";
/// The entry of the picker that opens the lists.
const EDIT: &str = "edit";
/// Most words given for a letter or a pair, and most given to read.
const GIVEN: usize = 24;
const TEXT: usize = 600;
/// How many letters of a script without a list the rows to read are made of.
const ROW_LETTERS: usize = 60;
/// How many of a thousand words of a list the font sets when it counts as a language of the font.
const COVERED: usize = 900;
/// Most words of a list looked at for a letter or a pair.
const LOOKED_AT: usize = 400;
/// Most characters one looks for at once.
const MAX_LETTERS: usize = 8;
/// With fewer drawn words than this the text to look at has rows of drawn letters too.
const DRAWN: usize = 12;
/// Longest id of a list taken from a saved window.
const MAX_ID: usize = 64;
/// The different letters a word needs at least to be the first text, and the most characters it has.
const VARIED: usize = 4;
const LONGEST: usize = 15;
/// How many letters are the first text when no word is.
const LETTERS: usize = 8;
/// A text that saved windows can hold although nobody typed it.
const NOT_TYPED: &str = "hamburgefonstiv";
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
    /// The languages the person chose for the font.
    languages: Option<Vec<String>>,
    /// The lists one can choose from, each with the words the font can set.
    lists: Vec<WordList>,
    /// The scripts some list has words of, also of letters the font lacks.
    scripts: HashSet<&'static str>,
    /// The places in `lists` that Automatic takes words from, no language before the others: the ones the person chose
    /// for the font, else every one the font covers.
    automatic: Vec<usize>,
    /// The other lists the font sets words of, for letters none of those has: the ones it sets most of first.
    others: Vec<usize>,
}

/// The text a font is shown with until the person types one.
struct First {
    document: u64,
    font: Arc<Font>,
    languages: Option<Vec<String>>,
    text: String,
    /// It is a word of a list, not a row of letters.
    word: bool,
}

/// What is drawn of the font: its letters, or all of them while none is, and words that show nothing else.
pub struct Drawn {
    pub letters: HashSet<char>,
    /// The main script ([`main_of`]).
    pub main: Option<&'static str>,
    /// Words of the main script, of the chosen list or the languages of the font. Where they are few, rows of its letters
    /// follow; empty in a font without letters.
    pub words: Vec<String>,
}

/// Which words a place shows, and the last ones it asked for.
#[derive(Default)]
pub struct Words {
    choice: Option<String>,
    read: Option<Read>,
    found: HashMap<String, Rc<Vec<String>>>,
    text: Option<Rc<Vec<String>>>,
    /// The same for one script each.
    of_script: HashMap<&'static str, Rc<Vec<String>>>,
    first: Option<First>,
    drawn: Option<(Arc<Font>, Rc<Drawn>)>,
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
        self.of_script.clear();
        self.drawn = None;
    }

    /// Reads the lists again when they, the letters of the font or the `languages` chosen for it changed.
    fn refresh(&mut self, settings: &UserSettings, doc: &Doc, languages: Option<&[String]>) {
        let same = |r: &Read| r.settings == settings.revision() && Rc::ptr_eq(&r.order, &doc.order) && r.languages.as_deref() == languages;
        if self.read.as_ref().is_some_and(same) {
            return;
        }
        self.found.clear();
        self.text = None;
        self.of_script.clear();
        self.drawn = None;
        let mut lists = lists(settings);
        let scripts = lists.iter().filter_map(|list| list.words.iter().flat_map(|word| word.chars()).find_map(script_of)).collect();
        // How many of a thousand words the font sets.
        let mut shares = Vec::with_capacity(lists.len());
        for list in &mut lists {
            let all = list.words.len().max(1);
            list.words.retain(|word| sets(doc, word));
            shares.push(list.words.len().saturating_mul(1000) / all);
        }
        let mut some: Vec<(usize, &WordList, usize)> =
            lists.iter().zip(shares).enumerate().map(|(at, (list, share))| (at, list, share)).filter(|(_, _, share)| *share > 0).collect();
        some.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.name.cmp(&b.1.name)));
        // A language is `latin/de`, its list `de`.
        let of = |list: &WordList, key: &String| list.built_in && key.split_once('/').is_some_and(|(_, id)| id == list.id);
        let chosen = |list: &WordList| languages.is_some_and(|l| l.iter().any(|key| of(list, key)));
        let (by_choice, covered) = (some.iter().any(|(_, l, _)| chosen(l)), some.iter().any(|(_, _, share)| *share >= COVERED));
        let (automatic, others): (Vec<_>, Vec<_>) = some.into_iter().partition(|(_, list, share)| match (by_choice, covered) {
            (true, _) => chosen(list),
            (false, true) => *share >= COVERED,
            (false, false) => true,
        });
        let places = |some: Vec<(usize, &WordList, usize)>| some.into_iter().map(|(at, _, _)| at).collect::<Vec<usize>>();
        let (automatic, others) = (places(automatic), places(others));
        let languages = languages.map(<[String]>::to_vec);
        self.read = Some(Read { settings: settings.revision(), order: Rc::clone(&doc.order), languages, lists, scripts, automatic, others });
    }

    /// The chosen list; `None` for Automatic.
    fn chosen(&self) -> Option<&WordList> {
        let id = self.choice.as_deref()?;
        self.read.as_ref()?.lists.iter().find(|list| list.id == id)
    }

    /// Words of the chosen list that hold `letters`, one letter or a pair, as they are written: words with capitals for
    /// capitals, numbers for figures. The font can set each of them. Good words come first: short ones, with other
    /// letters beside it each time, and the letter at the start, inside and at the end. With Automatic the
    /// languages that use the letters take turns. A script without a list has the words of our story in it. What no word
    /// holds stands between two plain letters of its script.
    pub fn holding(&mut self, cx: &PlaceCx<'_>, letters: &str) -> Rc<Vec<String>> {
        self.look(cx.app.session.settings(), &cx.view.doc, cx.languages.now(), letters)
    }

    fn look(&mut self, settings: &UserSettings, doc: &Doc, languages: Option<&[String]>, letters: &str) -> Rc<Vec<String>> {
        self.refresh(settings, doc, languages);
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
            words = best(vec![forms(doc, list, letters)], letters);
        } else if let Some(read) = &self.read {
            let using = |places: &[usize]| -> Vec<Vec<String>> {
                let all = places.iter().filter_map(|at| read.lists.get(*at)).map(|list| forms(doc, list, letters));
                all.filter(|words| !words.is_empty()).collect()
            };
            let mut lists = using(&read.automatic);
            if lists.is_empty() {
                lists = using(&read.others);
            }
            // The language that uses the letters most begins.
            lists.sort_by_key(|words| std::cmp::Reverse(words.len()));
            words = best(lists, letters);
        }
        words.retain(|word| sets(doc, word));
        if words.is_empty()
            && let Some(script) = letters.chars().find_map(script_of)
            && self.read.as_ref().is_some_and(|read| !read.scripts.contains(script))
        {
            words = best(vec![told(doc, script).into_iter().filter(|word| word.contains(letters)).collect()], letters);
        }
        if words.is_empty() {
            words = plain_beside(doc, letters).map(|plain| between(plain, letters)).unwrap_or_default();
            words.retain(|word| sets(doc, word));
        }
        words
    }

    /// Words to read, in an order that mixes them: of the chosen list, or of the languages of Automatic while none is
    /// chosen or the font sets no word of it. Those take turns, and so do their scripts.
    pub fn text(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<String>> {
        self.text_of(cx.app.session.settings(), &cx.view.doc, cx.languages.now())
    }

    fn text_of(&mut self, settings: &UserSettings, doc: &Doc, languages: Option<&[String]>) -> Rc<Vec<String>> {
        self.refresh(settings, doc, languages);
        if let Some(text) = &self.text {
            return Rc::clone(text);
        }
        let words = match (self.chosen().filter(|list| !list.words.is_empty()), &self.read) {
            (Some(list), _) => mixed(&list.words),
            (None, Some(read)) => several(read.automatic.iter().filter_map(|at| read.lists.get(*at))),
            (None, None) => Vec::new(),
        };
        let text = Rc::new(words);
        self.text = Some(Rc::clone(&text));
        text
    }

    /// Words to read beside `letters`: those of [`Words::text`] in their script. Without a list for the script they are the
    /// words of our story in it and, where those are few, rows of its letters, which say more about a letter than words of
    /// another script. Signs have the words of all scripts.
    pub fn text_with(&mut self, cx: &PlaceCx<'_>, letters: &str) -> Rc<Vec<String>> {
        self.text_beside(cx.app.session.settings(), &cx.view.doc, cx.languages.now(), letters)
    }

    fn text_beside(&mut self, settings: &UserSettings, doc: &Doc, languages: Option<&[String]>, letters: &str) -> Rc<Vec<String>> {
        self.refresh(settings, doc, languages);
        let script = letters.chars().find_map(script_of);
        let (Some(script), Some(read), false) = (script, &self.read, self.chosen().is_some_and(|list| !list.words.is_empty())) else {
            return self.text_of(settings, doc, languages);
        };
        if let Some(text) = self.of_script.get(script) {
            return Rc::clone(text);
        }
        let of = |list: &&WordList| list.words.iter().flat_map(|word| word.chars()).find_map(script_of) == Some(script);
        let find = |places: &[usize]| several(places.iter().filter_map(|at| read.lists.get(*at)).filter(of));
        let mut words = find(&read.automatic);
        if words.is_empty() {
            words = find(&read.others);
        }
        if words.is_empty() {
            words = told(doc, script);
            if words.len() < DRAWN {
                words.extend(rows(doc, |c| plain_script_of(c) == Some(script)));
            }
        }
        let text = Rc::new(words);
        self.of_script.insert(script, Rc::clone(&text));
        text
    }

    /// The text that stands where the person has typed none: a word in the main script of the font, whose letters are all
    /// drawn, with as many different ones as a word of its languages has, or one of our story or the one word of a script without lists.
    /// Without such a word it is the first drawn letters of the script. While nothing is drawn every letter of the font
    /// counts. A word stays as long as its letters are drawn, and nothing changes while a change is open.
    pub fn first(&mut self, cx: &PlaceCx<'_>) -> String {
        self.first_of(cx.app.session.settings(), &cx.view.doc, cx.languages.now(), cx.changing())
    }

    fn first_of(&mut self, settings: &UserSettings, doc: &Doc, languages: Option<&[String]>, changing: bool) -> String {
        if let Some(first) = self.first.as_mut().filter(|f| f.document == doc.id && f.languages.as_deref() == languages) {
            let drawn = |c: char| doc.letter(c).and_then(|name| doc.font.glyph(name)).is_some_and(|g| is_drawn(g));
            if changing || Arc::ptr_eq(&first.font, &doc.font) {
                return first.text.clone();
            }
            if first.word && first.text.chars().all(drawn) {
                first.font = Arc::clone(&doc.font);
                return first.text.clone();
            }
        }
        self.refresh(settings, doc, languages);
        let word = self.most_varied(doc);
        let first = First {
            document: doc.id,
            font: Arc::clone(&doc.font),
            languages: languages.map(<[String]>::to_vec),
            word: word.is_some(),
            text: word.unwrap_or_else(|| first_letters(doc)),
        };
        self.first.insert(first).text.clone()
    }

    /// The word with most different letters among those of the main script that are drawn; of several the shortest.
    fn most_varied(&self, doc: &Doc) -> Option<String> {
        let read = self.read.as_ref()?;
        let main = main_of(&doc.font)?;
        let letters = shown(doc);
        let pick = |words: &mut dyn Iterator<Item = &String>| {
            let some = words.filter(|word| word.chars().count() <= LONGEST && word.chars().all(|c| letters.contains(&c)));
            let some = some.map(|word| (word.chars().flat_map(char::to_lowercase).collect::<HashSet<char>>().len(), word));
            let some = some.filter(|(varied, word)| *varied >= VARIED && word.chars().find_map(script_of) == Some(main));
            some.min_by_key(|(varied, word)| (std::cmp::Reverse(*varied), word.chars().count(), *word)).map(|(_, word)| word.clone())
        };
        let find = |places: &[usize]| pick(&mut places.iter().filter_map(|at| read.lists.get(*at)).flat_map(|list| &list.words));
        let own = || word_of(main).filter(|word| word.chars().all(|c| letters.contains(&c))).map(str::to_string);
        find(&read.automatic).or_else(|| find(&read.others)).or_else(|| pick(&mut told(doc, main).iter())).or_else(own)
    }

    /// What to look at in the font as far as it is drawn. The same one is given until other letters are drawn, or other
    /// words are asked for.
    pub fn drawn(&mut self, cx: &PlaceCx<'_>) -> Rc<Drawn> {
        self.to_look_at(cx.app.session.settings(), &cx.view.doc, cx.languages.now())
    }

    #[allow(clippy::wrong_self_convention)]
    pub(in crate::places) fn to_look_at(&mut self, settings: &UserSettings, doc: &Doc, languages: Option<&[String]>) -> Rc<Drawn> {
        self.refresh(settings, doc, languages);
        if let Some((font, drawn)) = &self.drawn
            && Arc::ptr_eq(font, &doc.font)
        {
            return Rc::clone(drawn);
        }
        let letters = shown(doc);
        let drawn = match self.drawn.take() {
            Some((_, drawn)) if drawn.letters == letters => drawn,
            _ => {
                let main = main_of(&doc.font);
                Rc::new(Drawn { words: self.words_of(doc, &letters, main), letters, main })
            }
        };
        self.drawn = Some((Arc::clone(&doc.font), Rc::clone(&drawn)));
        drawn
    }

    /// The words of [`Drawn`].
    fn words_of(&self, doc: &Doc, letters: &HashSet<char>, main: Option<&'static str>) -> Vec<String> {
        let (Some(read), Some(main)) = (&self.read, main) else { return Vec::new() };
        let of = |lists: Vec<&WordList>| -> Vec<String> {
            let drawn = |list: &WordList| -> Vec<String> { list.words.iter().filter(|w| w.chars().all(|c| letters.contains(&c))).cloned().collect() };
            turns(lists.into_iter().map(|list| mixed(&drawn(list))).collect())
        };
        let script = |list: &&WordList| list.words.iter().flat_map(|word| word.chars()).find_map(script_of) == Some(main);
        let at = |places: &[usize]| -> Vec<&WordList> { places.iter().filter_map(|at| read.lists.get(*at)).filter(script).collect() };
        let mut words = match self.chosen() {
            Some(list) => of(vec![list]),
            None => of(at(&read.automatic)),
        };
        if words.len() < DRAWN && self.chosen().is_none() {
            words.extend(of(at(&read.others)));
        }
        if words.len() < DRAWN {
            words.extend(told(doc, main).into_iter().filter(|word| word.chars().all(|c| letters.contains(&c))));
        }
        if words.len() < DRAWN {
            words.extend(rows(doc, |c| plain_script_of(c) == Some(main) && letters.contains(&c)));
        }
        let mut seen = HashSet::new();
        words.into_iter().filter(|word| seen.insert(word.clone())).take(TEXT).collect()
    }

    /// The choice of the list, [`PICKER`] points wide: Automatic, the languages, the person's own lists, and the way to
    /// where one edits them. Returns whether another list was chosen.
    pub fn picker(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) -> bool {
        self.picker_in(ui, cx, PICKER)
    }

    /// [`Words::picker`], `width` points wide.
    pub fn picker_in(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, width: f32) -> bool {
        self.refresh(cx.app.session.settings(), &cx.view.doc, cx.languages.now());
        let words = Env::of(ui).words::<PickerWords>();
        let entry = |id: &str, name: &str| {
            let closed = words.closed.as_str().replace("{list}", name);
            Entry::new(id.to_string(), name.to_string()).closed_label(closed)
        };
        let mut entries = vec![entry(AUTOMATIC, words.automatic.as_str()), Entry::separator()];
        let now = self.chosen().map_or_else(|| AUTOMATIC.to_string(), |list| list.id.clone());
        let lists = self.read.as_ref().map(|read| read.lists.as_slice()).unwrap_or_default();
        // A language the font has no word of is no choice. The others stand as in every list of languages: the usual ones,
        // then the rest by name. They are few, so nothing is hidden.
        let order = cx.language_list();
        let languages = lists.iter().filter(|list| list.built_in && (!list.words.is_empty() || list.id == now));
        let mut languages: Vec<(Option<usize>, &WordList)> = languages.map(|list| (order.usual(&list.id), list)).collect();
        languages.sort_by(|(a, x), (b, y)| (a.is_none(), a, &x.name).cmp(&(b.is_none(), b, &y.name)));
        let usual = languages.iter().take_while(|(rank, _)| rank.is_some()).count();
        for (i, (_, list)) in languages.into_iter().enumerate() {
            if i == usual && i > 0 {
                entries.push(Entry::separator());
            }
            entries.push(entry(&list.id, &list.name));
        }
        if lists.iter().any(|list| !list.built_in) {
            entries.push(Entry::separator());
            entries.extend(lists.iter().filter(|list| !list.built_in).map(|list| entry(&list.id, &list.name)));
        }
        entries.push(Entry::separator());
        entries.push(Entry::new(EDIT.to_string(), words.edit.clone()));
        let Some(picked) = kit::pick(ui, words.name.as_str(), &now, &entries, width) else { return false };
        if picked == EDIT {
            let mut at = json!({ "section": crate::dialogs::word_lists::SECTION });
            if let (Some(list), Some(at)) = (self.chosen(), at.as_object_mut()) {
                at.insert("list".into(), json!(list.id));
            }
            cx.fire(CommandRef::with_params("app.settings", at));
            return false;
        }
        if let Some(language) = order.all.iter().find(|l| l.id == picked) {
            cx.languages.used(&key_of(language));
        }
        self.choose(&picked);
        picked != now
    }
}

/// The words of our story in `script` that the font sets, each once.
fn told(doc: &Doc, script: &str) -> Vec<String> {
    let sign = |c: char| c.is_numeric() || c.is_ascii_punctuation() || "“”״«»،؛।°".contains(c);
    let mut seen = HashSet::new();
    let words = story_in(script).unwrap_or_default().split(|c: char| c.is_whitespace() || c == '\u{5BE}').map(|word| word.trim_matches(sign));
    let words = words.filter(|word| word.chars().nth(1).is_some() && word.chars().any(char::is_alphabetic) && sets(doc, word));
    words.filter(|word| seen.insert(*word)).map(str::to_string).collect()
}

/// Rows of two to six of the letters `of` says, each letter beside others from row to row.
fn rows(doc: &Doc, of: impl Fn(char) -> bool) -> Vec<String> {
    let all = doc.order.entries.iter().filter_map(|e| e.code.and_then(char::from_u32));
    let letters: Vec<char> = all.filter(|c| of(*c)).take(ROW_LETTERS).collect();
    // Steps of 1, 2, 3 … through the letters: the neighbours differ in each round.
    let mut all =
        (1..=letters.len().min(8)).flat_map(|step| (0..step).flat_map(move |from| (from..ROW_LETTERS).step_by(step))).filter_map(|i| letters.get(i));
    let mut out = Vec::new();
    for length in [4, 3, 5, 2, 6].into_iter().cycle() {
        let row: String = all.by_ref().take(length).collect();
        if row.is_empty() {
            break;
        }
        out.push(row);
    }
    out
}

/// The characters that are drawn, or all of the font while none is.
fn shown(doc: &Doc) -> HashSet<char> {
    let of = |every: bool| -> HashSet<char> {
        let glyphs = doc.font.glyphs.iter().filter(|g| every || is_drawn(g));
        glyphs.flat_map(|g| g.unicodes.iter().filter_map(|u| char::from_u32(*u))).collect()
    };
    let drawn = of(false);
    if drawn.is_empty() { of(true) } else { drawn }
}

/// The first letters of the main script that are drawn, in the order of Glyphs: small ones where there are some. A font
/// without letters gives its first signs.
fn first_letters(doc: &Doc) -> String {
    let (main, shown) = (main_of(&doc.font), shown(doc));
    // A stroke begins the name of a glyph in a text.
    let of_main = |c: &char| *c != '/' && !c.is_whitespace() && !c.is_control() && shown.contains(c) && plain_script_of(*c) == main;
    let all: Vec<char> = doc.order.entries.iter().filter_map(|e| e.code.and_then(char::from_u32)).filter(of_main).collect();
    let alone: Vec<char> = all.iter().copied().filter(|c| !is_joined_or_wide(*c)).collect();
    let all = if alone.is_empty() { all } else { alone };
    let small: String = all.iter().filter(|c| !c.is_uppercase()).take(LETTERS).collect();
    if small.is_empty() { all.iter().take(LETTERS).collect() } else { small }
}

/// The text a person typed, from the state a place saved: `Some(None)` when they typed none, `None` when the state does
/// not say.
pub fn typed(saved: Option<&Value>) -> Option<Option<String>> {
    match saved? {
        Value::Null => Some(None),
        Value::String(text) => Some(Some(text.chars().take(MAX_TEXT).collect()).filter(|text: &String| text != NOT_TYPED)),
        _ => None,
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

/// The best words of `lists`, which take turns: each time the one that shows `letters` beside most new letters and where
/// they stood least so far, and of those the shortest.
fn best(lists: Vec<Vec<String>>, letters: &str) -> Vec<String> {
    let placed = |word: String| {
        let around = around(&word, letters);
        (word, around)
    };
    let mut lists: Vec<Vec<(String, Vec<Place>)>> = lists.into_iter().map(|words| words.into_iter().map(&placed).collect()).collect();
    let mut beside: HashSet<(bool, char)> = HashSet::new();
    let mut stood: HashMap<At, i64> = HashMap::new();
    let mut out: Vec<String> = Vec::new();
    let mut turn = 0;
    while out.len() < GIVEN {
        lists.retain(|left| !left.is_empty());
        let next = turn % lists.len().max(1);
        let Some(left) = lists.get_mut(next) else { break };
        turn = next + 1;
        let cost = |(word, around): &(String, Vec<Place>)| {
            let new = |side: bool, c: &Option<char>| c.is_some_and(|c| !beside.contains(&(side, c)));
            let fresh = around.iter().map(|(_, before, after)| i64::from(new(false, before)) + i64::from(new(true, after))).max().unwrap_or(0);
            let often = around.iter().filter_map(|(at, _, _)| stood.get(at)).min().copied().unwrap_or(0);
            let long = i64::try_from(word.chars().count()).unwrap_or(i64::MAX / 2);
            long + 3 * often - 4 * fresh
        };
        let Some(next) = left.iter().enumerate().min_by_key(|(_, word)| cost(word)).map(|(at, _)| at) else { break };
        let (word, around) = left.remove(next);
        if out.contains(&word) {
            continue;
        }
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

/// `letters` between a straight and a round one, for what no word holds.
fn between([a, b]: [char; 2], letters: &str) -> Vec<String> {
    vec![format!("{a}{letters}{a}"), format!("{b}{letters}{b}"), format!("{a}{b}{a}{letters}{a}{b}{a}")]
}

/// Whether `words`, given for `letters`, are no words of a language but the letters between plain ones.
pub fn made_up(words: &[String], letters: &str) -> bool {
    let first = |word: &String| word.chars().next();
    match words {
        [] => true,
        [a, b, _] => first(a).zip(first(b)).is_some_and(|(a, b)| words == between([a, b], letters)),
        _ => false,
    }
}

/// One of each list, then the next of each, to the end of the longest.
fn turns<T>(lists: Vec<Vec<T>>) -> Vec<T> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    loop {
        let before = out.len();
        out.extend(lists.iter_mut().filter_map(Iterator::next));
        if out.len() == before {
            return out;
        }
    }
}

/// Words of several lists, each once: the scripts take turns, and in each script its lists.
fn several<'l>(lists: impl Iterator<Item = &'l WordList>) -> Vec<String> {
    let mut scripts: Vec<(Option<&str>, Vec<Vec<String>>)> = Vec::new();
    for list in lists {
        let script = list.words.iter().flat_map(|word| word.chars()).find_map(script_of);
        let words = mixed(&list.words);
        match scripts.iter().position(|(s, _)| *s == script).and_then(|i| scripts.get_mut(i)) {
            Some((_, lists)) => lists.push(words),
            None => scripts.push((script, vec![words])),
        }
    }
    let words = turns(scripts.into_iter().map(|(_, lists)| turns(lists)).collect());
    let mut seen = HashSet::new();
    words.into_iter().filter(|word| seen.insert(word.clone())).take(TEXT).collect()
}

/// `words` so that words with the same beginning do not stand beside each other: the lists are in the alphabet's order.
fn mixed(words: &[String]) -> Vec<String> {
    let step = words.len().isqrt().max(1);
    (0..step).flat_map(|from| words.iter().skip(from).step_by(step)).cloned().collect()
}

#[cfg(test)]
mod tests;
