//! The one list of languages, for every place that shows one.
//!
//! There are about 2,000 languages, so a list by name is no use to anyone. At the top stand the ones the person used last,
//! those chosen for the font and the person's own; then the ones many people use, in the scripts of the font. The others
//! are behind one row, "More languages", and a search finds every one of them.
//!
//! A place takes the [`Listing`] from [`PlaceCx::language_list`], keeps one [`Finder`], and draws the rows of
//! [`Finder::rows`]: a language as it likes, [`Row::More`] with [`Finder::more`]. When the person picks a language it says so
//! with `cx.languages.used(key)`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::language_list::{Entry, finds, folded};
use glyphcraft_model::glyphdata::sets::Language;

use super::languages::First;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon};

craft::ui::words! {
    /// The words of the list of languages.
    pub struct LanguageListWords {
        /// The row that opens the languages below the usual ones.
        more: "glyphcraftLanguageList.more" = "More languages";
    }
}

/// How many people use a language that stands at the top; the second number holds for a script with fewer than [`FEW`]
/// languages of the first. A script with fewer than that of the second has all its languages there.
const USUAL: [u32; 2] = [10_000_000, 1_000_000];
const FEW: usize = 5;

/// How a language is named in what is kept: `latin/de`.
pub fn key_of(language: &Language) -> String {
    format!("{}/{}", language.script, language.id)
}

/// The id of a language without its script, region and variant: `sw-KE` is `sw`. One the person added stands for itself.
pub fn plain_id(id: &str) -> &str {
    if id.starts_with("own-") { id } else { id.split('-').next().unwrap_or(id) }
}

/// A row of a list of languages. A language is its place in [`Listing::all`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Language(usize),
    /// Opens and closes the languages below it: so many.
    More(usize),
    /// The last row of a search: so many languages it finds have nothing to show here.
    LeftOut(usize),
}

/// The languages in the order of the list.
#[derive(Debug, Default)]
pub struct Listing {
    pub all: Arc<Vec<Entry>>,
    /// Places in `all`.
    order: Vec<usize>,
    /// How many of `order` stand above "More languages".
    top: usize,
    keys: HashMap<String, usize>,
    /// The scripts the font is made for; none for a font without letters.
    scripts: HashSet<String>,
    /// The names of `all` in the language of the window; empty in English.
    named: Vec<String>,
}

/// The scripts a font with the characters `has` is made for: it has half the letters of one of their languages, or more
/// letters of it than of any other script. A Greek letter among the signs makes no Greek font.
fn scripts_of(all: &[Entry], has: impl Fn(char) -> bool) -> HashSet<&str> {
    let mut scripts = HashSet::new();
    let mut most = (0, "");
    for language in all {
        let letters = || language.characters.iter().filter_map(|c| char::from_u32(*c)).filter(|c| !c.is_whitespace() && !c.is_control());
        let there = letters().filter(|c| has(*c)).count();
        if there > 0 && there.saturating_mul(2) >= letters().count() {
            scripts.insert(language.script.as_str());
        }
        if there > most.0 {
            most = (there, language.script.as_str());
        }
    }
    if most.0 > 0 {
        scripts.insert(most.1);
    }
    scripts
}

/// The languages of one script that stand at the top. The variants of a language share one place there, unless the script
/// has so few languages that all of them do.
fn usual(all: &[Entry], script: &[usize]) -> Vec<usize> {
    let mut plain: BTreeMap<&str, (usize, &str, usize)> = BTreeMap::new();
    for (at, language) in script.iter().filter_map(|at| Some((*at, all.get(*at)?))) {
        let variant = (language.id.matches('-').count(), language.id.as_str(), at);
        let stands = plain.entry(plain_id(&language.id)).or_insert(variant);
        *stands = variant.min(*stands);
    }
    for least in USUAL {
        let many = |at: &usize| all.get(*at).is_some_and(|l| l.speakers >= least);
        let some: Vec<usize> = plain.values().map(|(_, _, at)| *at).filter(many).collect();
        if some.len() >= FEW {
            return some;
        }
    }
    script.to_vec()
}

impl Listing {
    /// The list for a font with the characters `has`. A font without letters is of every script.
    pub fn of(all: Arc<Vec<Entry>>, has: impl Fn(char) -> bool, first: &First) -> Listing {
        Listing::of_in(&Tongue::default(), all, has, first)
    }

    /// [`Listing::of`] with the names, and the order by them, in the language of `t`. A language the person added keeps its
    /// name.
    pub fn of_in(t: &Tongue, all: Arc<Vec<Entry>>, has: impl Fn(char) -> bool, first: &First) -> Listing {
        let name = |l: &Entry| if l.built_in { t.name(&l.name).into_owned() } else { l.name.clone() };
        let named: Vec<String> = if t.is_english() { Vec::new() } else { all.iter().map(name).collect() };
        let scripts = scripts_of(&all, has);
        let written = |language: &Entry| scripts.is_empty() || scripts.contains(language.script.as_str());
        let keys: HashMap<String, usize> = all.iter().enumerate().map(|(at, l)| (key_of(l), at)).collect();
        let places = |list: &[String]| list.iter().filter_map(|key| keys.get(key).copied()).collect::<Vec<usize>>();
        // What was used in another font is no use here when this one has none of its letters.
        let mut order = places(&first.used);
        order.retain(|at| all.get(*at).is_some_and(written));
        order.extend(places(&first.chosen));
        order.extend(all.iter().enumerate().filter(|(_, l)| !l.built_in).map(|(at, _)| at));

        let mut of_script: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, language) in all.iter().enumerate().filter(|(_, l)| written(l)) {
            of_script.entry(&language.script).or_default().push(at);
        }
        let mut many: Vec<usize> = if scripts.is_empty() {
            let every: Vec<usize> = of_script.into_values().flatten().collect();
            usual(&all, &every)
        } else {
            of_script.values().flat_map(|script| usual(&all, script)).collect()
        };
        many.sort_by_key(|at| all.get(*at).map(|l| (Reverse(l.speakers), l.name.as_str(), l.id.as_str())));
        order.extend(many);
        let mut seen = HashSet::new();
        order.retain(|at| seen.insert(*at));
        let top = order.len();

        let mut rest: Vec<usize> = (0..all.len()).filter(|at| !seen.contains(at)).collect();
        // `'Auhelawa` stands at A.
        let name = |at: usize, l: &Entry| folded(named.get(at).unwrap_or(&l.name).trim_start_matches(|c: char| !c.is_alphanumeric()));
        rest.sort_by_cached_key(|at| all.get(*at).map(|l| (!written(l), name(*at, l), l.id.clone())));
        order.extend(rest);
        let scripts = scripts.into_iter().map(str::to_string).collect();
        Listing { order, top, keys, scripts, named, all }
    }

    /// What the language at `place` of [`Listing::all`] is called in the language of the window.
    pub fn name(&self, place: usize) -> &str {
        self.named.get(place).or_else(|| self.all.get(place).map(|l| &l.name)).map_or("", String::as_str)
    }

    /// The scripts the font is made for, by the glyph data's ids; none for a font without letters.
    pub fn scripts(&self) -> &HashSet<String> {
        &self.scripts
    }

    /// The place of a language in [`Listing::all`], by its key.
    pub fn place(&self, key: &str) -> Option<usize> {
        self.keys.get(key).copied()
    }

    /// Whether `text` begins the name of a language, in the language of the window, in English or in its own words, with every accent as it is there:
    /// for a field that takes letters too.
    pub fn names(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let begins = |l: &Entry| l.name.to_lowercase().starts_with(&text) || l.own_name.to_lowercase().starts_with(&text);
        text.chars().count() > 1 && (self.all.iter().any(begins) || self.named.iter().any(|name| name.to_lowercase().starts_with(&text)))
    }

    /// The languages at the top.
    pub fn top(&self) -> &[usize] {
        self.order.get(..self.top).unwrap_or_default()
    }

    /// Where the language with the code `id` stands among the ones at the top, for a short list a place makes itself.
    pub fn usual(&self, id: &str) -> Option<usize> {
        self.top().iter().position(|at| self.all.get(*at).is_some_and(|l| l.id == id))
    }

    /// The same for a language by its English name.
    pub fn usual_name(&self, name: &str) -> Option<usize> {
        self.top().iter().position(|at| self.all.get(*at).is_some_and(|l| l.name == name))
    }

    /// The rows of the list. `held` stands among them even while it is one of the others and those are closed; `without`
    /// are the languages the place has nothing to show for.
    fn rows(&self, find: &str, open: bool, held: Option<&str>, without: Option<&HashSet<usize>>) -> Vec<Row> {
        let out = |at: &usize| without.is_some_and(|w| w.contains(at));
        let query = folded(find);
        let query = query.trim();
        if !query.is_empty() {
            let found =
                self.order.iter().copied().filter(|at| {
                    self.all.get(*at).is_some_and(|l| finds(l, query)) || self.named.get(*at).is_some_and(|n| folded(n).contains(query))
                });
            let (gone, mut found): (Vec<usize>, Vec<usize>) = found.partition(out);
            // `de` is German before it is Indonesian and Swedish.
            let begins = |l: &Entry| folded(&l.id) == query || folded(&l.name).starts_with(query) || folded(&l.own_name).starts_with(query);
            found.sort_by_cached_key(|at| {
                !self.all.get(*at).is_some_and(begins) && !self.named.get(*at).is_some_and(|n| folded(n).starts_with(query))
            });
            let more = (!gone.is_empty()).then_some(Row::LeftOut(gone.len()));
            return found.into_iter().map(Row::Language).chain(more).collect();
        }
        let (top, rest) = self.order.split_at(self.top.min(self.order.len()));
        let shown = |list: &[usize]| list.iter().copied().filter(|at| !out(at)).collect::<Vec<usize>>();
        let (mut top, rest) = (shown(top), shown(rest));
        if let Some(held) = held.and_then(|key| self.place(key)).filter(|at| !open && !top.contains(at)) {
            top.insert(0, held);
        }
        if top.is_empty() {
            return rest.into_iter().map(Row::Language).collect();
        }
        let more = (!rest.is_empty()).then_some(Row::More(rest.len()));
        let rest = if open { rest } else { Vec::new() };
        top.into_iter().map(Row::Language).chain(more).chain(rest.into_iter().map(Row::Language)).collect()
    }
}

/// What the rows were made for.
#[derive(Clone)]
struct Made {
    list: Arc<Listing>,
    find: String,
    open: bool,
    held: Option<String>,
    without: Option<Arc<HashSet<usize>>>,
    rows: Arc<Vec<Row>>,
}

/// A list of languages in a place: whether the ones behind "More languages" show, and its rows.
#[derive(Clone, Default)]
pub struct Finder {
    pub open: bool,
    made: Option<Made>,
}

impl Finder {
    /// The rows for a search, or of the whole list while `find` is empty; made once per change. `held` is the key of the
    /// language that shows, `without` the ones the place has nothing to show for (keep the set while it stays the same).
    pub fn rows(&mut self, list: &Arc<Listing>, find: &str, held: Option<&str>, without: Option<&Arc<HashSet<usize>>>) -> Arc<Vec<Row>> {
        let same = |a: &Option<Arc<HashSet<usize>>>| match (a, without) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if let Some(made) = &self.made
            && Arc::ptr_eq(&made.list, list)
            && made.find == find
            && made.open == self.open
            && made.held.as_deref() == held
            && same(&made.without)
        {
            return Arc::clone(&made.rows);
        }
        let rows = Arc::new(list.rows(find, self.open, held, without.map(|w| &**w)));
        self.made = Some(Made {
            list: Arc::clone(list),
            find: find.to_string(),
            open: self.open,
            held: held.map(str::to_string),
            without: without.cloned(),
            rows: Arc::clone(&rows),
        });
        rows
    }

    /// Draws the row of [`Row::More`], as high as [`kit::row`]; a press opens or closes the others.
    pub fn more(&mut self, ui: &mut Ui, count: usize) {
        let words = Env::of(ui).words::<LanguageListWords>();
        let icon = if self.open { Icon::Down } else { Icon::Fold };
        if kit::row(ui, Some(icon), words.more.as_str(), &Tongue::of(ui).count(count), false).clicked() {
            self.open = !self.open;
            ui.ctx().request_repaint();
        }
    }
}

impl PlaceCx<'_> {
    /// The languages in the order every place lists them, for this font.
    pub fn language_list(&mut self) -> Arc<Listing> {
        let all = self.app.session.languages().unwrap_or_default();
        self.languages.list(&self.app.tongue, all, &self.view.doc)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn entry(key: &str, name: &str, speakers: u32, letters: &str) -> Entry {
        let (script, id) = key.split_once('/').unwrap();
        let characters = letters.chars().map(u32::from).collect();
        let language = Language { id: id.into(), name: name.into(), script: script.into(), speakers, characters, ..Language::default() };
        Entry { language, built_in: !id.starts_with("own-"), changed: false }
    }

    /// Six large languages and a small one with the letters a to d, two of Greek and one of Thai.
    fn languages() -> Arc<Vec<Entry>> {
        let mut all: Vec<Entry> = (0..6).map(|i| entry(&format!("latin/l{i}"), &format!("Large {i}"), 20_000_000 + i, "abcd")).collect();
        all.extend([
            entry("latin/l5-XX", "Large 5 (Elsewhere)", 20_000_005, "abcd"),
            entry("latin/sm", "Small", 9_000_000, "abcd"),
            entry("greek/el", "Greek", 12_000_000, "αβγδ"),
            entry("greek/xx", "Uncounted", 0, "αβγδ"),
            entry("thai/th", "Thai", 60_000_000, "กขคง"),
        ]);
        Arc::new(all)
    }

    fn first(used: &[&str], chosen: &[&str]) -> First {
        let list = |l: &[&str]| l.iter().map(|k| (*k).to_string()).collect();
        First { used: list(used), chosen: list(chosen) }
    }

    /// The rows by their keys; `+` is "More languages" and `-` what a search left out, each with its count.
    fn shown(list: &Listing, rows: &[Row]) -> Vec<String> {
        let name = |row: &Row| match row {
            Row::Language(at) => key_of(list.all.get(*at).unwrap()),
            Row::More(count) => format!("+{count}"),
            Row::LeftOut(count) => format!("-{count}"),
        };
        rows.iter().map(name).collect()
    }

    #[test]
    fn many_speakers_stand_at_the_top_and_a_small_script_has_all_of_its_own_there() {
        let list = Listing::of(languages(), |c| "abcdαβ".contains(c), &First::default());
        let top = ["latin/l5", "latin/l4", "latin/l3", "latin/l2", "latin/l1", "latin/l0", "greek/el", "greek/xx"];
        let closed = shown(&list, &list.rows("", false, None, None));
        assert_eq!(closed, [&top[..], &["+3"]].concat());
        let open = shown(&list, &list.rows("", true, None, None));
        assert_eq!(open, [&top[..], &["+3", "latin/l5-XX", "latin/sm", "thai/th"]].concat(), "a script the font lacks is last");
        let latin = Listing::of(languages(), |c| "abcdβ".contains(c), &First::default());
        assert!(!shown(&latin, &latin.rows("", false, None, None)).iter().any(|k| k.starts_with("greek")), "one sign makes no script");
        let empty = Listing::of(languages(), |_| false, &First::default());
        assert_eq!(empty.all.get(empty.top()[0]).unwrap().name, "Thai", "a font without letters can become any");
    }

    #[test]
    fn what_was_used_chosen_or_added_comes_first() {
        let mut all = languages().to_vec();
        all.push(entry("latin/own-1", "Mine", 0, "ab"));
        let first = first(&["latin/sm", "thai/th", "latin/gone"], &["latin/l0", "greek/xx"]);
        let list = Listing::of(Arc::new(all), |c| "abcd".contains(c), &first);
        let rows = shown(&list, &list.rows("", false, None, None));
        assert_eq!(rows[..5], ["latin/sm", "latin/l0", "greek/xx", "latin/own-1", "latin/l5"], "Thai was used in another font");
        assert_eq!(rows.iter().filter(|k| *k == "latin/l0").count(), 1);
    }

    #[test]
    fn the_held_language_shows_and_a_search_finds_all_and_counts_what_has_nothing_to_show() {
        let list = Listing::of(languages(), |c| "abcd".contains(c), &First::default());
        let rows = |find: &str, held: Option<&str>, without: Option<&HashSet<usize>>| shown(&list, &list.rows(find, false, held, without));
        assert_eq!(rows("", Some("thai/th"), None)[0], "thai/th");
        assert_eq!(rows("", Some("latin/l0"), None), rows("", None, None), "one that shows anyway stays where it is");
        assert_eq!(rows("thai", None, None), ["thai/th"]);
        assert_eq!(rows("sm", None, None), ["latin/sm"], "by its code");
        let without: HashSet<usize> = ["thai/th", "latin/l5"].iter().filter_map(|k| list.place(k)).collect();
        assert_eq!(rows("thai", None, Some(&without)), ["-1"]);
        assert_eq!(rows("elsewhere", None, Some(&without)), ["latin/l5-XX"]);
        assert!(!rows("", None, Some(&without)).contains(&"latin/l5".to_string()));
        let every: HashSet<usize> = list.top().iter().copied().collect();
        assert_eq!(rows("", None, Some(&every)).len(), list.all.len() - every.len(), "with nothing at the top the others show");
    }
}
