//! What Glyphs knows of the font beside its letters: how many carry which mark, what the followed languages lack, and
//! the person's own sets. Each is worked out when the font changes, never in a pass that changes nothing.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::cmd::font_view::{FONT_FILTERS, font_filters};
use glyphcraft_engine::language_list::Entry;
use glyphcraft_engine::settings::Reserved;
use glyphcraft_glyphquery::{Filter, default_filters};
use glyphcraft_model::{Font, FontInfo};
use serde_json::{Value, json};

use super::GlyphsWords;
use crate::app::sidebar::{path_value, unique_name};
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::languages::MAX_FOLLOWED;
use crate::places::shared::letters::{LetterWords, mark_of};
use crate::places::shared::mine::Shelf;
use crate::places::shared::order::{Kind, Order};
use crate::places::shared::scripts::is_drawn;

/// Most missing letters one list looks up and shows.
pub const MAX_WISHES: usize = 500;
/// Most languages suggested in the left pane until the person chooses.
pub const SUGGESTED: usize = 8;
/// How many of them, in each script, stand there for having the most letters.
const RICHEST: usize = 2;
/// A language the font nearly has lacks at most one letter in this many.
const NEARLY: usize = 6;
/// Most letters a search shows.
const FOUND: usize = 2_000;
/// Most own sets listed, and how deep folders of them are read.
const MAX_OWN: usize = 256;
const DEPTH: usize = 8;

/// A letter the font does not have.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub name: Arc<str>,
    pub code: Option<u32>,
    pub kind: Kind,
    /// The letters it is made of.
    pub parts: Vec<Arc<str>>,
    /// The font has every part.
    pub made: bool,
    /// The glyph data knows it: an unassigned code point is not known.
    pub known: bool,
}

impl Wish {
    /// The character, as the window's own font writes it.
    pub fn sign(&self) -> String {
        sign(self.code).unwrap_or_default()
    }
}

/// `code` as text that can be written on its own.
pub fn sign(code: Option<u32>) -> Option<String> {
    code.and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace()).map(String::from)
}

/// A letter in the grid.
#[derive(Clone, Debug)]
pub enum Item {
    Has(Arc<str>),
    Lacks(Rc<Wish>),
}

impl Item {
    pub fn name(&self) -> &Arc<str> {
        match self {
            Item::Has(name) => name,
            Item::Lacks(wish) => &wish.name,
        }
    }
}

/// A list of letters under a title that was asked for: letters like one, the ones another place sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub title: String,
    pub names: Vec<Arc<str>>,
}

/// Which letters the grid shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Set {
    #[default]
    All,
    Kind(Kind),
    Missing,
    Mark(usize),
    Noted,
    /// Changed on the last day anything was.
    Changed,
    Off,
    /// A language, by [`key_of`].
    Language(String),
    /// One of the person's own sets, by its path.
    Own(Vec<String>),
    Shown(Rc<Shown>),
}

impl Set {
    /// Whether the list changes with facts of the letters, not only with the letters there are.
    pub fn follows_facts(&self) -> bool {
        matches!(self, Set::Mark(_) | Set::Noted | Set::Changed | Set::Off)
    }
}

/// How the letters of a section are sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Alphabet,
    Width,
}

/// What the grid is asked to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Showing {
    pub set: Set,
    pub find: String,
    /// The accented letters stand beside the letter they are made of.
    pub beside: bool,
    pub sort: Sort,
}

/// Letters under a title.
#[derive(Clone, Debug)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
    /// How many of them the font has.
    pub has: usize,
}

impl Section {
    fn new(title: impl Into<String>, items: Vec<Item>) -> Section {
        let has = items.iter().filter(|i| matches!(i, Item::Has(_))).count();
        Section { title: title.into(), items, has }
    }
}

/// How many letters are in which state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub marks: [usize; 3],
    pub noted: usize,
    pub off: usize,
    /// The last day a letter changed, as `2026-12-24`, and how many did.
    pub day: Option<String>,
    pub changed: usize,
}

/// The day a glyph's last change names.
fn day_of(change: Option<&String>) -> Option<&str> {
    change.and_then(|t| t.get(..10)).filter(|t| t.chars().all(|c| c.is_ascii_digit() || c == '-'))
}

impl Facts {
    fn of(doc: &Doc) -> Facts {
        let mut facts = Facts::default();
        let glyphs = || doc.order.entries.iter().filter_map(|e| doc.font.glyph(&e.name));
        for glyph in glyphs() {
            if let Some(count) = mark_of(glyph.info.color.as_ref()).and_then(|m| facts.marks.get_mut(m)) {
                *count += 1;
            }
            facts.noted += usize::from(!glyph.info.note.trim().is_empty());
            facts.off += usize::from(!glyph.export);
        }
        facts.day = glyphs().filter_map(|g| day_of(g.info.last_change.as_ref())).max().map(str::to_string);
        if let Some(day) = &facts.day {
            facts.changed = glyphs().filter(|g| day_of(g.info.last_change.as_ref()) == Some(day.as_str())).count();
        }
        facts
    }
}

/// What the font has of a language.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub key: String,
    pub name: String,
    /// How many people use it; 0 when nobody counted them.
    pub speakers: u32,
    pub all: Vec<u32>,
    pub lack: Vec<u32>,
    /// How many of them are not drawn: not in the font, or empty there.
    pub undrawn: usize,
}

/// How a language is named in what is kept: `latin/de`.
pub fn key_of(language: &Entry) -> String {
    format!("{}/{}", language.script, language.id)
}

/// The language of a key without its script, region and variant: `latin/sw-KE` is `sw`. One the person added stands for
/// itself.
fn language_of(key: &str) -> &str {
    let id = key.split_once('/').map_or(key, |(_, id)| id);
    if id.starts_with("own-") { id } else { id.split('-').next().unwrap_or(id) }
}

fn cover(doc: &Doc, language: &Entry, drawn: &HashSet<u32>) -> Cover {
    let writes = |c: &u32| char::from_u32(*c).is_some_and(|c| !c.is_whitespace() && !c.is_control());
    let all: Vec<u32> = language.characters.iter().copied().filter(writes).collect();
    let lack = all.iter().copied().filter(|c| char::from_u32(*c).is_none_or(|c| doc.letter(c).is_none())).collect();
    let undrawn = all.iter().filter(|c| !drawn.contains(c)).count();
    Cover { key: key_of(language), name: language.name.clone(), speakers: language.speakers, all, lack, undrawn }
}

/// The code points of the letters with something in them. A new font has letters, all of them empty.
pub fn drawn_in(font: &Font) -> HashSet<u32> {
    font.glyphs.iter().filter(|g| is_drawn(g)).flat_map(|g| g.unicodes.iter().copied()).collect()
}

/// What the font has of each of `languages`: those it nearly has first, the ones it has last.
pub fn covers_of(doc: &Doc, languages: &[Entry], drawn: &HashSet<u32>) -> Vec<Cover> {
    let mut every: Vec<Cover> = languages.iter().map(|l| cover(doc, l, drawn)).filter(|c| !c.all.is_empty()).collect();
    let place = |c: &Cover| match c.undrawn {
        0 => (2, 0),
        few if few.saturating_mul(2) < c.all.len() => (0, few),
        _ => (1, 0),
    };
    every.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.name.cmp(&b.name)));
    every
}

/// The languages of one script that the font has or nearly has.
#[derive(Default)]
struct Script<'a> {
    /// The most letters of one of them that are drawn.
    drawn: usize,
    full: Vec<&'a Cover>,
    near: Vec<&'a Cover>,
}

impl<'a> Script<'a> {
    /// The language the font has that most people use, the [`RICHEST`] with more letters than that one, then one the font
    /// nearly has, one it has, and so on; the rest of the longer list ends it.
    fn in_turn(mut self) -> Vec<&'a Cover> {
        let more = |a: &Cover, b: &Cover| b.speakers.cmp(&a.speakers);
        self.full.sort_by(|a, b| more(a, b).then_with(|| b.all.len().cmp(&a.all.len())).then_with(|| a.name.cmp(&b.name)));
        self.near.sort_by(|a, b| more(a, b).then_with(|| a.undrawn.cmp(&b.undrawn)).then_with(|| a.name.cmp(&b.name)));
        let first = self.full.first().map_or(0, |c| c.all.len());
        let mut rich: Vec<&Cover> = self.full.iter().copied().filter(|c| c.all.len() > first).collect();
        // Of those with as many letters the one with more speakers stays before the other.
        rich.sort_by_key(|c| Reverse(c.all.len()));
        rich.truncate(RICHEST);
        self.full.retain(|c| rich.iter().all(|r| r.key != c.key));
        let (mut full, mut near) = (self.full.into_iter(), self.near.into_iter());
        let mut out: Vec<&Cover> = full.next().into_iter().chain(rich).collect();
        loop {
            let before = out.len();
            out.extend(near.next());
            out.extend(full.next());
            if out.len() == before {
                return out;
            }
        }
    }
}

/// The languages shown until the person chooses, by their keys, by one rule for all of them. Only a language the font has
/// or nearly has can stand here, by what is drawn. Those with the most speakers come first, then the ones nobody
/// counted: of the ones the font has those with the most letters, of the others those that lack the least. Both kinds
/// take turns, and so do the scripts. The variants of a language in one script share one place.
///
/// After the first language of a script stand the [`RICHEST`] the font has in full that need the most letters, if they
/// need more than the first: a font with every Czech letter also has English and Swahili, but it is Czech that says what
/// the font was drawn for.
///
/// Nowhere else does the number of speakers count: every list of languages goes by what the font has, then by name.
/// Here that order fails. Hundreds of languages need only the letters a to z, so the eight places would go to the first
/// names of the alphabet.
pub fn suggested(every: &[Cover]) -> Vec<String> {
    // Of the variants the font has, else nearly has, the plainest stands for the language.
    let variant = |c: &Cover| (c.undrawn > 0, c.key.matches('-').count(), Reverse(c.all.len()), c.undrawn);
    let mut languages: BTreeMap<(&str, &str), &Cover> = BTreeMap::new();
    for cover in every.iter().filter(|c| c.undrawn < c.all.len() && c.undrawn.saturating_mul(NEARLY) <= c.all.len()) {
        let script = cover.key.split('/').next().unwrap_or_default();
        let stands = languages.entry((script, language_of(&cover.key))).or_insert(cover);
        if variant(cover) < variant(stands) {
            *stands = cover;
        }
    }
    let mut scripts: BTreeMap<&str, Script<'_>> = BTreeMap::new();
    for ((script, _), cover) in languages {
        let script = scripts.entry(script).or_default();
        script.drawn = script.drawn.max(cover.all.len() - cover.undrawn);
        if cover.undrawn == 0 { script.full.push(cover) } else { script.near.push(cover) }
    }
    let mut scripts: Vec<Script<'_>> = scripts.into_values().collect();
    scripts.sort_by_key(|s| Reverse(s.drawn));
    let lists: Vec<Vec<&Cover>> = scripts.into_iter().map(Script::in_turn).collect();
    let mut picked: Vec<&Cover> = (0..SUGGESTED).flat_map(|turn| lists.iter().filter_map(move |l| l.get(turn).copied())).take(SUGGESTED).collect();
    picked.sort_by_key(|c| c.undrawn > 0);
    picked.into_iter().map(|c| c.key.clone()).collect()
}

/// A set of the person's own.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnSet {
    pub name: String,
    pub path: Vec<String>,
    pub names: Vec<String>,
}

/// The shelf of the own set at `path`.
pub fn shelf_of(path: &[String]) -> Shelf {
    if path.first().is_some_and(|s| s == FONT_FILTERS) { Shelf::Font } else { Shelf::Computer }
}

fn own_sets(filters: &[Filter], given: &[Filter], path: &[String], depth: usize, out: &mut Vec<OwnSet>) {
    if depth > DEPTH {
        return;
    }
    for filter in filters.iter().filter(|f| !given.contains(f)) {
        if out.len() >= MAX_OWN {
            return;
        }
        let mut here = path.to_vec();
        here.push(filter.name().to_string());
        match filter {
            Filter::List { name, glyphs } => out.push(OwnSet { name: name.clone(), path: here, names: glyphs.clone() }),
            Filter::Folder { children, .. } => own_sets(children, given, &here, depth + 1, out),
            Filter::Smart { .. } => {}
        }
    }
}

/// What the glyph data says about a letter, asked by `{"unicode": …}` or `{"name": …}`.
fn look(cx: &mut PlaceCx<'_>, ask: &Value) -> Option<Rc<Wish>> {
    let reply = cx.query("glyphData.lookup", ask).ok()?;
    let value = |key: &str| reply.get(key).and_then(|v| v.get("value")).and_then(Value::as_str);
    let name: Arc<str> = reply.get("name")?.as_str()?.into();
    let given = ask.get("unicode").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok());
    let code = given.or_else(|| value("unicode").and_then(|u| u32::from_str_radix(u.trim_start_matches("U+"), 16).ok()));
    let list = reply.get("composition").and_then(Value::as_array);
    let parts: Vec<Arc<str>> = list.map(|l| l.iter().filter_map(Value::as_str).map(Arc::<str>::from).collect()).unwrap_or_default();
    let made = !parts.is_empty() && parts.iter().all(|p| cx.view.doc.font.glyph(p).is_some());
    let composed = parts.len() > 1;
    let kind = match (value("category"), value("case")) {
        (Some("Letter"), Some("upper")) if composed => Kind::UpperAccented,
        (Some("Letter"), Some("upper")) => Kind::Upper,
        (Some("Letter"), Some("lower")) if composed => Kind::LowerAccented,
        (Some("Letter"), Some("lower")) => Kind::Lower,
        (Some("Letter"), _) => Kind::Letter,
        (Some("Mark"), _) => Kind::Mark,
        (Some("Number"), _) => Kind::Figure,
        (Some("Punctuation"), _) => Kind::Punctuation,
        (Some("Symbol"), _) => Kind::Symbol,
        _ => Kind::Other,
    };
    let known = reply.get("found").is_some_and(|f| !f.is_null());
    Some(Rc::new(Wish { name, code, kind, parts, made, known }))
}

/// What Glyphs keeps of the font.
#[derive(Default)]
pub struct Known {
    font: Option<Arc<Font>>,
    order: Option<Rc<Order>>,
    /// The languages there are. The person can add some, so they may change while the font does not.
    sets: Option<Arc<Vec<Entry>>>,
    /// The code points that are drawn.
    drawn: HashSet<u32>,
    /// The languages shown, by their keys.
    followed: Vec<String>,
    codes: HashMap<u32, Option<Rc<Wish>>>,
    names: HashMap<String, Option<Rc<Wish>>>,
    every: Option<Rc<Vec<Cover>>>,
    suggested: Option<Rc<Vec<String>>>,
    pub facts: Rc<Facts>,
    pub covers: Rc<Vec<Cover>>,
    /// The letters the followed languages lack, each once.
    pub missing: Rc<Vec<Rc<Wish>>>,
    pub own: Rc<Vec<OwnSet>>,
    /// The sets on this computer that stand back for one of the font with the same name.
    hidden: Vec<OwnSet>,
    /// Every name at the top of the filters on this computer.
    taken: Vec<String>,
    /// The facts of the font the own sets were read from.
    info: Option<Arc<FontInfo>>,
    /// Counts what changes the lists without changing the font.
    pub epoch: u64,
}

impl Known {
    /// Brings everything in line with the font. `chosen` are the languages the person chose; without a choice the font
    /// suggests them, and `shown`, the one the grid shows, stays among them.
    pub fn refresh(&mut self, cx: &mut PlaceCx<'_>, chosen: Option<&[String]>, shown: Option<&str>) {
        let doc = Rc::clone(&cx.view.doc);
        let mut other = false;
        if !self.font.as_ref().is_some_and(|f| Arc::ptr_eq(f, &doc.font)) {
            self.facts = Rc::new(Facts::of(&doc));
            self.font = Some(Arc::clone(&doc.font));
            let drawn = drawn_in(&doc.font);
            other = self.drawn != drawn;
            self.drawn = drawn;
        }
        if !self.order.as_ref().is_some_and(|o| Rc::ptr_eq(o, &doc.order)) {
            other = true;
            // Which parts a letter is made of depends on the letters there are.
            self.codes.clear();
            self.names.clear();
            self.order = Some(Rc::clone(&doc.order));
        }
        let sets = cx.old_window().session.languages().ok();
        if self.sets.as_ref().map(Arc::as_ptr) != sets.as_ref().map(Arc::as_ptr) {
            other = true;
            self.sets = sets.clone();
        }
        if other {
            self.every = None;
            self.suggested = None;
        }
        let mut followed = match chosen {
            Some(chosen) => chosen.to_vec(),
            None => self.suggestions(cx).to_vec(),
        };
        if let (None, Some(shown)) = (chosen, shown)
            && !followed.iter().any(|f| f == shown)
        {
            followed.push(shown.to_string());
        }
        if !other && self.followed == followed {
            return;
        }
        self.followed = followed;
        let find = |key: &String| sets.iter().flat_map(|l| l.iter()).find(|l| key_of(l) == *key).map(|l| cover(&doc, l, &self.drawn));
        let covers: Vec<Cover> = self.followed.iter().take(MAX_FOLLOWED).filter_map(find).collect();
        let mut seen = HashSet::new();
        let lack: Vec<u32> = covers.iter().flat_map(|c| c.lack.iter().copied()).filter(|c| seen.insert(*c)).take(MAX_WISHES).collect();
        let missing: Vec<Rc<Wish>> = lack.into_iter().filter_map(|c| self.wish(cx, c)).filter(|w| doc.font.glyph(&w.name).is_none()).collect();
        self.covers = Rc::new(covers);
        self.missing = Rc::new(missing);
        self.epoch += 1;
    }

    /// Whether the font may keep other sets than the ones read.
    pub fn own_is_old(&self, cx: &PlaceCx<'_>) -> bool {
        !self.info.as_ref().is_some_and(|info| Arc::ptr_eq(info, &cx.view.doc.font.info))
    }

    /// Reads the own sets again, the font's first. The ones on this computer are in the settings, so they change without
    /// the font.
    pub fn read_own(&mut self, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let stored = cx.old_window().session.settings().reserved::<Vec<Filter>>(Reserved::Filters).ok().flatten().unwrap_or_default();
        let (mut own, mut computer) = (Vec::new(), Vec::new());
        own_sets(&font_filters(&font), &[], &[FONT_FILTERS.to_string()], 0, &mut own);
        own_sets(&stored, &default_filters(), &["filters".to_string()], 0, &mut computer);
        let named: HashSet<String> = own.iter().map(|o| o.name.clone()).collect();
        let (hidden, shown): (Vec<OwnSet>, Vec<OwnSet>) = computer.into_iter().partition(|o| named.contains(&o.name));
        own.extend(shown);
        self.hidden = hidden;
        self.taken = stored.iter().chain(&default_filters()).map(|f| f.name().to_string()).collect();
        self.info = Some(Arc::clone(&font.info));
        if *self.own != own {
            self.own = Rc::new(own);
            self.epoch += 1;
        }
    }

    /// The commands that move the own set at `path` to the other shelf, and its path there. Into the font it is copied:
    /// the computer's stands back, so an undo loses nothing. Out of it, it becomes a set of this computer, unless the
    /// one that stood back is the same.
    pub fn moved(&self, path: &[String]) -> Option<(Value, Vec<String>)> {
        let own = self.own.iter().find(|o| o.path == path)?;
        let add = |name: &str, more: Value| {
            let mut params = json!({ "name": name, "glyphs": own.names });
            if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
                params.extend(more);
            }
            json!({ "command": "fontView.addListFilter", "params": params })
        };
        if shelf_of(path) == Shelf::Computer {
            let steps = json!([add(&own.name, json!({ "folder": FONT_FILTERS }))]);
            return Some((steps, vec![FONT_FILTERS.to_string(), own.name.clone()]));
        }
        let remove = json!({ "command": "fontView.removeFilter", "params": { "filter": path_value(path) } });
        if let Some(same) = self.hidden.iter().find(|h| h.name == own.name && h.names == own.names) {
            return Some((json!([remove]), same.path.clone()));
        }
        let name = unique_name(&self.taken, &own.name);
        Some((json!([add(&name, json!({})), remove]), vec!["filters".to_string(), name]))
    }

    /// The letter for a code point the font lacks.
    pub fn wish(&mut self, cx: &mut PlaceCx<'_>, code: u32) -> Option<Rc<Wish>> {
        if let Some(kept) = self.codes.get(&code) {
            return kept.clone();
        }
        let wish = look(cx, &json!({ "unicode": code }));
        self.codes.insert(code, wish.clone());
        wish
    }

    /// The letter for a name the font lacks.
    pub fn wish_named(&mut self, cx: &mut PlaceCx<'_>, name: &str) -> Option<Rc<Wish>> {
        if let Some(kept) = self.names.get(name) {
            return kept.clone();
        }
        let wish = look(cx, &json!({ "name": name }));
        self.names.insert(name.to_string(), wish.clone());
        wish
    }

    /// Every language there is, with what the font has of it: the nearly complete ones first ([`covers_of`]).
    pub fn languages(&mut self, cx: &mut PlaceCx<'_>) -> Rc<Vec<Cover>> {
        if let Some(every) = &self.every {
            return Rc::clone(every);
        }
        let doc = Rc::clone(&cx.view.doc);
        let sets = self.sets.as_ref().map(|s| s.as_slice()).unwrap_or_default();
        let every = Rc::new(covers_of(&doc, sets, &self.drawn));
        self.every = Some(Rc::clone(&every));
        every
    }

    fn suggestions(&mut self, cx: &mut PlaceCx<'_>) -> Rc<Vec<String>> {
        if let Some(suggested) = &self.suggested {
            return Rc::clone(suggested);
        }
        let list = Rc::new(suggested(&self.languages(cx)));
        self.suggested = Some(Rc::clone(&list));
        list
    }

    /// The languages shown, by their keys.
    pub fn followed(&self) -> &[String] {
        &self.followed
    }

    /// Whether the set can still be shown: a language no longer followed and an own set taken away cannot.
    pub fn has(&self, set: &Set) -> bool {
        match set {
            Set::Own(path) => self.own.iter().any(|o| o.path == *path),
            Set::Language(key) => self.covers.iter().any(|c| c.key == *key),
            _ => true,
        }
    }

    /// The letters of `show`, in sections. `master` is the drawing whose widths sort them.
    pub fn sections(&mut self, cx: &mut PlaceCx<'_>, show: &Showing, master: Option<&str>, words: &GlyphsWords, kinds: &LetterWords) -> Vec<Section> {
        let doc = Rc::clone(&cx.view.doc);
        let mut out = self.listed(cx, &doc, show, words, kinds);
        if show.sort == Sort::Width {
            let width = |i: &Item| match i {
                Item::Has(name) => width_of(&doc.font, name, master),
                Item::Lacks(_) => f64::INFINITY,
            };
            for section in &mut out {
                section.items.sort_by(|a, b| width(a).total_cmp(&width(b)));
            }
        }
        out
    }

    fn listed(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc, show: &Showing, words: &GlyphsWords, kinds: &LetterWords) -> Vec<Section> {
        let order = &doc.order;
        let has = |test: &dyn Fn(&glyphcraft_model::Glyph) -> bool| -> Vec<Item> {
            let entries = order.entries.iter().filter(|e| doc.font.glyph(&e.name).is_some_and(|g| test(g)));
            entries.map(|e| Item::Has(Arc::clone(&e.name))).collect()
        };
        let find = show.find.trim();
        if !find.is_empty() {
            let mut items: Vec<Item> =
                order.search(find, FOUND).into_iter().filter_map(|i| order.entries.get(i)).map(|e| Item::Has(Arc::clone(&e.name))).collect();
            // A sign the font lacks stands there pale, so it can be added.
            let mut chars = find.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && doc.letter(c).is_none()
                && let Some(wish) = self.wish(cx, u32::from(c)).filter(|w| doc.font.glyph(&w.name).is_none())
            {
                items.insert(0, Item::Lacks(wish));
            }
            let title = if items.is_empty() { &kinds.nothing } else { &kinds.found };
            return vec![Section::new(title.as_str(), items)];
        }
        let one = |title: &str, items: Vec<Item>| vec![Section::new(if items.is_empty() { kinds.empty.as_str() } else { title }, items)];
        match &show.set {
            Set::All => self.by_kind(doc, show.beside, None, kinds),
            Set::Kind(kind) => self.by_kind(doc, false, Some(*kind), kinds),
            Set::Missing => {
                let (made, drawn): (Vec<_>, Vec<_>) = self.missing.iter().cloned().partition(|w| w.made);
                let lacks = |l: Vec<Rc<Wish>>| -> Vec<Item> { l.into_iter().map(Item::Lacks).collect() };
                let mut out = vec![Section::new(words.from_parts.as_str(), lacks(made)), Section::new(words.to_draw.as_str(), lacks(drawn))];
                out.retain(|s| !s.items.is_empty());
                if out.is_empty() { one(words.nothing_missing.as_str(), Vec::new()) } else { out }
            }
            Set::Mark(mark) => one(kinds.mark(*mark), has(&|g| mark_of(g.info.color.as_ref()) == Some(*mark))),
            Set::Noted => one(words.noted.as_str(), has(&|g| !g.info.note.trim().is_empty())),
            Set::Off => one(words.off.as_str(), has(&|g| !g.export)),
            Set::Changed => {
                let day = self.facts.day.clone().unwrap_or_default();
                let title = words.changed_on.as_str().replace("{day}", &day);
                one(&title, has(&|g| day_of(g.info.last_change.as_ref()) == Some(day.as_str())))
            }
            Set::Language(key) => {
                let Some(cover) = self.covers.iter().find(|c| c.key == *key).cloned() else { return one("", Vec::new()) };
                let mut items = Vec::with_capacity(cover.all.len());
                let mut looked = 0;
                for code in cover.all {
                    if let Some(name) = char::from_u32(code).and_then(|c| doc.letter(c)) {
                        items.push(Item::Has(Arc::clone(name)));
                    } else if looked < MAX_WISHES {
                        looked += 1;
                        items.extend(self.wish(cx, code).filter(|w| doc.font.glyph(&w.name).is_none()).map(Item::Lacks));
                    }
                }
                one(&cover.name, once_each(items))
            }
            Set::Own(path) => {
                let Some(own) = self.own.iter().find(|o| o.path == *path).cloned() else { return one("", Vec::new()) };
                let mut items = Vec::with_capacity(own.names.len());
                let mut looked = 0;
                for name in &own.names {
                    if doc.font.glyph(name).is_some() {
                        items.push(Item::Has(name.as_str().into()));
                    } else if looked < MAX_WISHES {
                        looked += 1;
                        items.extend(self.wish_named(cx, name).map(Item::Lacks));
                    }
                }
                one(&own.name, once_each(items))
            }
            Set::Shown(shown) => {
                let there = shown.names.iter().filter(|n| doc.font.glyph(n).is_some());
                one(&shown.title, there.map(|n| Item::Has(Arc::clone(n))).collect())
            }
        }
    }

    /// The letters by kind, with the missing ones of each kind after its own.
    fn by_kind(&self, doc: &Doc, beside: bool, only: Option<Kind>, kinds: &LetterWords) -> Vec<Section> {
        let order = &doc.order;
        let range = |kind: Kind| order.sections.iter().find(|(k, _)| *k == kind).map(|(_, r)| r.clone()).unwrap_or(0..0);
        let accented = |kind: Kind| matches!(kind, Kind::UpperAccented | Kind::LowerAccented);
        let plain = |kind: Kind| matches!(kind, Kind::Upper | Kind::Lower);
        // The letter an accented one stands beside, when that has a section of its own.
        let stands_beside = |base: &str| beside && order.entry(base).is_some_and(|e| plain(e.kind));
        let mut out = Vec::new();
        for kind in order.kinds().into_iter().filter(|k| only.is_none_or(|o| o == *k)) {
            let mut items = Vec::new();
            for entry in order.entries.get(range(kind)).unwrap_or_default() {
                if accented(kind) && stands_beside(&entry.base) {
                    continue;
                }
                items.push(Item::Has(Arc::clone(&entry.name)));
                if beside && plain(kind) {
                    let family = order.family.get(&entry.name).into_iter().flatten();
                    items.extend(family.filter(|n| order.entry(n).is_some_and(|e| accented(e.kind))).map(|n| Item::Has(Arc::clone(n))));
                    let of_it = |w: &&Rc<Wish>| accented(w.kind) && w.parts.first() == Some(&entry.name);
                    items.extend(self.missing.iter().filter(of_it).map(|w| Item::Lacks(Rc::clone(w))));
                }
            }
            let own = |w: &&Rc<Wish>| w.kind == kind && !(accented(kind) && w.parts.first().is_some_and(|p| stands_beside(p)));
            items.extend(self.missing.iter().filter(own).map(|w| Item::Lacks(Rc::clone(w))));
            if !items.is_empty() {
                out.push(Section::new(kinds.kind(kind), items));
            }
        }
        if out.is_empty() {
            out.push(Section::new(kinds.empty.as_str(), Vec::new()));
        }
        out
    }
}

/// Each letter once, where it stands first: a glyph with two characters of a language would stand there twice.
fn once_each(items: Vec<Item>) -> Vec<Item> {
    let mut seen = HashSet::new();
    items.into_iter().filter(|i| seen.insert(Arc::clone(i.name()))).collect()
}

/// The width of a letter in the drawing `master`, or in its first one.
pub fn width_of(font: &Font, name: &str, master: Option<&str>) -> f64 {
    let glyph = font.glyph(name);
    let layer = glyph.and_then(|g| master.and_then(|m| g.layer(m)).or(g.layers.first()));
    layer.map_or(0.0, |l| l.width)
}
